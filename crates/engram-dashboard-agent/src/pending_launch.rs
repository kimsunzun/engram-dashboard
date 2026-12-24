//! The pending launch table — one row per agent whose ACP launch waits for its runtime adapter. The manager owns it and
//!   settles every entry ([`crate::manager::AgentManager`], `manager/preparing.rs`); the reaper reads its rows so the list it
//!   broadcasts is the manager's list.
//! Lock order (ADR-0006 amended): this table's lock comes first — `pending → profiles` (memory only) and
//!   `pending → (turn table, waiting-list table, a core's replay lock) → sessions` for a publication, `pending → reservation
//!   table` for an ordinary launch's reservation. Nothing takes it while holding one of those. A section never runs a save itself; it may wait behind one (the profile lock is held across a save).
// ADR-0006
// ADR-0475

use std::collections::{HashMap, HashSet};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;

use crate::manager::LaunchOrigin;
use crate::profile::{ProfileRegistry, SpawnMode};
use crate::runtime::snapshot::RuntimeKey;
use crate::types::{AgentId, AgentInfo, AgentStatus, Capabilities, RuntimeRef};

/// Where a pending launch stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Waiting for its adapter — nothing of the launch exists.
    Waiting,
    /// An activation thread is opening it and settles it; `cancelled` = a stop won, so it settles as cancelled. `ticket` names
    ///   this opening — a settlement of an opener keys on it, so an opener that unwinds late never settles a later opening of
    ///   the same entry.
    Opening { cancelled: bool, ticket: u64 },
}

/// One pending launch.
pub(crate) struct PendingLaunch {
    /// The incarnation tag drawn at entry (`ProfileRegistry::epoch_for_spawn`) — the open reuses it.
    pub(crate) epoch: u32,
    pub(crate) key: RuntimeKey,
    pub(crate) mode: SpawnMode,
    /// Who asked for the launch — its open answers no caller, so it keeps a screen launch's block rows as the direct path does.
    pub(crate) origin: LaunchOrigin,
    pub(crate) phase: Phase,
    pub(crate) created: Instant,
    /// The row's material, fixed at entry.
    pub(crate) cwd: String,
    pub(crate) reads_messages: bool,
    pub(crate) capabilities: Capabilities,
}

/// The table's contents — read and changed only under [`PendingTable::lock`].
#[derive(Default)]
pub(crate) struct PendingState {
    pub(crate) entries: HashMap<AgentId, PendingLaunch>,
    /// Delete marks — the ids whose profile removal is being saved, counted (two deletes may overlap). A publication that sees
    ///   one backs off, so no session stands for a profile whose delete is committing (`AgentManager::try_delete_agent`).
    pub(crate) deleting: HashMap<AgentId, u32>,
    /// The agents whose pending launch a stop ended (or will end, for an opening one), until their next launch starts (an entry, or
    ///   an ordinary launch taking its reservation), a publication or a saved delete — a second stop of such an agent answers as the
    ///   first did.
    pub(crate) stopped: HashSet<AgentId>,
    /// The last ticket handed to an opening ([`Phase::Opening`]).
    pub(crate) last_ticket: u64,
    /// A wake-up for the `agent-preparing` thread that it has not taken yet.
    signalled: bool,
}

impl PendingState {
    /// Whether a delete of `id` is saving now.
    pub(crate) fn deleting(&self, id: AgentId) -> bool {
        self.deleting.contains_key(&id)
    }
}

/// The table and the doorbell of the thread that serves it.
#[derive(Default)]
pub struct PendingTable {
    state: Mutex<PendingState>,
    wake: Condvar,
}

impl PendingTable {
    /// The table's section — poison-tolerant: the state is plain maps whose every change is one statement.
    pub(crate) fn lock(&self) -> MutexGuard<'_, PendingState> {
        sync::lock(&self.state)
    }

    /// Rings the `agent-preparing` thread — a store change, a new entry, a cleared delete mark.
    pub(crate) fn signal(&self) {
        self.lock().signalled = true;
        self.wake.notify_one();
    }

    /// Waits for [`PendingTable::signal`] or `timeout`, whichever first, and takes the wake-up.
    pub(crate) fn wait(&self, timeout: Duration) {
        let guard = self.lock();
        let (mut guard, _) = self
            .wake
            .wait_timeout_while(guard, timeout, |state| !state.signalled)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.signalled = false;
    }

    /// Every pending row ([`AgentStatus::Preparing`]): the entries are copied under the lock, the names are read from the
    ///   profiles after it — the same name an asleep agent has in the roster (`AgentProfile::canonical_name_when_live`).
    pub(crate) fn rows(&self, profiles: &ProfileRegistry) -> Vec<AgentInfo> {
        let rows: Vec<AgentInfo> = {
            let state = self.lock();
            state.entries.iter().map(|(id, e)| row_of(*id, e)).collect()
        };
        rows.into_iter()
            .map(|mut row| {
                if let Some(profile) = profiles.get(row.id) {
                    row.name = profile.canonical_name_when_live();
                }
                row
            })
            .collect()
    }

    /// The pending row of `id`, if it has one.
    pub(crate) fn row(&self, id: AgentId, profiles: &ProfileRegistry) -> Option<AgentInfo> {
        let row = self.lock().entries.get(&id).map(|e| row_of(id, e))?;
        Some(named(row, profiles))
    }
}

/// A pending row with the name its profile gives it now — the row as copied when the profile is gone.
pub(crate) fn named(row: AgentInfo, profiles: &ProfileRegistry) -> AgentInfo {
    match profiles.get(row.id) {
        Some(profile) => AgentInfo {
            name: profile.canonical_name_when_live(),
            ..row
        },
        None => row,
    }
}

/// One row per agent: the pending rows read first, the session rows second — a session wins over a pending row of the same id
///   (the hand-over publishes the session and removes the entry in one section, so a list read between two lookups can hold
///   both).
// ADR-0475
pub(crate) fn one_row_per_agent(
    pending: Vec<AgentInfo>,
    sessions: Vec<AgentInfo>,
) -> Vec<AgentInfo> {
    let live: HashSet<AgentId> = sessions.iter().map(|info| info.id).collect();
    let mut rows: Vec<AgentInfo> = pending
        .into_iter()
        .filter(|row| !live.contains(&row.id))
        .collect();
    rows.extend(sessions);
    rows
}

/// A pending row before its name — the id stands in until the profile is read (as `name::canonical_name_or_id_fallback`).
pub(crate) fn row_of(id: AgentId, entry: &PendingLaunch) -> AgentInfo {
    AgentInfo {
        id,
        name: crate::name::canonical_name_or_id_fallback(None, &entry.cwd, id),
        cwd: entry.cwd.clone(),
        status: AgentStatus::Preparing {
            runtime: RuntimeRef {
                plugin: entry.key.plugin().to_owned(),
                adapter: entry.key.adapter().to_owned(),
            },
        },
        cols: crate::manager::DEFAULT_COLS,
        rows: crate::manager::DEFAULT_ROWS,
        epoch: entry.epoch,
        capabilities: entry.capabilities.clone(),
        reads_messages: entry.reads_messages,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{BackendCaps, ModelCaps, SessionCaps};

    fn entry(epoch: u32) -> PendingLaunch {
        PendingLaunch {
            epoch,
            key: RuntimeKey::new("p", "a").unwrap(),
            mode: SpawnMode::Fresh,
            origin: LaunchOrigin::Other,
            phase: Phase::Waiting,
            created: Instant::now(),
            cwd: "C:/work/x".into(),
            reads_messages: true,
            capabilities: Capabilities::compose(
                crate::acp::link::transport_caps(),
                BackendCaps {
                    session: SessionCaps {
                        resume: true,
                        snapshot: false,
                        cwd_env: true,
                    },
                    model: ModelCaps {
                        select: false,
                        temperature: false,
                        max_tokens: false,
                    },
                },
            ),
        }
    }

    /// ★A session wins over a pending row of the same id★ — the list reads the table and the sessions in two lookups, so the
    ///   hand-over can show both; one row per agent stays.
    #[test]
    fn a_session_wins_over_a_pending_row_of_the_same_id() {
        let (handed_over, waiting) = (AgentId::new_v4(), AgentId::new_v4());
        let session = AgentInfo {
            status: AgentStatus::Running,
            ..row_of(handed_over, &entry(7))
        };
        let rows = one_row_per_agent(
            vec![row_of(handed_over, &entry(7)), row_of(waiting, &entry(9))],
            vec![session],
        );
        assert_eq!(rows.len(), 2, "{rows:?}");
        let status = |id| {
            rows.iter()
                .find(|row| row.id == id)
                .map(|row| row.status.clone())
        };
        assert!(matches!(status(handed_over), Some(AgentStatus::Running)));
        assert!(matches!(
            status(waiting),
            Some(AgentStatus::Preparing { .. })
        ));
    }
}

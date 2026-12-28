//! The preparing phase of an ACP launch: the pending entry, the `agent-preparing` thread, the hand-over from a ready adapter to a
//!   published session, and every settlement of a pending entry. The table is [`crate::pending_launch`].
//! ★One settlement shape★: every outcome — publish, fail, back to waiting, a waiting entry the store failed, stop, delete,
//!   shutdown — is decided in one pending-lock section that first checks the entry is still the settler's (this epoch's, and for
//!   an opener its own opening's ticket) and reads, in this order, `shutting_down`, the stop flag, the delete mark and whether the
//!   profile still exists ([`AgentManager::earlier_winner`]). Whoever settles the entry there emits its one transition after the
//!   section: a stop or delete the list, a failure `Failed` with the entry's epoch plus the profile list and the list, a shutdown
//!   nothing, an open nothing (the session's own transitions follow, ADR-0005).
//! A section never runs a save itself; it may wait behind one (`pending → profiles` reads take the profile lock, which a save holds).
// ADR-0005
// ADR-0006
// ADR-0475

use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use super::activation::RESTORE_STAGGER;
use super::launch_notices::LaunchNotices;
use super::session_handle::fresh_spawn_release_session_id;
use super::spawn::{
    profile_vanished_mid_spawn, Entry, HeldLaunch, OpenFailure, ReservationHolder, SpawnReservation,
};
use super::{launch_budget, AgentManager, LaunchOrigin, NoticeDelivery, SpawnOutcome};
use crate::backend::{self, AgentHarness, CallCtx, TransportShape};
use crate::failure::AgentFailureKind;
use crate::launch::{escape_controls, BlockReason};
use crate::pending_launch::{named, row_of, PendingLaunch, PendingState, PendingTable, Phase};
use crate::profile::{AgentProfile, RestoreOutcome, SpawnMode};
use crate::runtime::snapshot::{EntryState, RuntimeKey};
use crate::types::{AgentId, AgentInfo, AgentStatus, Capabilities, Disposition, PtyError};

#[cfg(test)]
mod tests;

/// How often the `agent-preparing` thread looks at every waiting entry again without a change notice.
pub(super) const PENDING_RESCAN: Duration = Duration::from_secs(1);

/// Why a launch fails while the runtime store's worker or notifier has ended unplanned.
pub(super) const STORE_STOPPED: &str = "the runtime store stopped — restart the daemon";

/// The refusal of input to an agent whose launch waits for its runtime adapter — there is no session to hold it.
pub(super) const PREPARING_INPUT_REFUSAL: &str = "the agent is preparing its runtime";

/// How long an opener waits for the agent's reservation (a working-folder change holds it) and how often it asks again.
const RESERVE_PATIENCE: Duration = Duration::from_secs(5);
const RESERVE_RETRY: Duration = Duration::from_millis(100);

/// The longest failure reason recorded, in bytes — the record goes to every window and into `agent.list`.
const MAX_REASON_BYTES: usize = 1024;

/// One opening of a pending entry: the entry's epoch and the ticket [`AgentManager::scan_pending`] gave this opening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingOpen {
    pub(super) epoch: u32,
    pub(super) ticket: u64,
}

/// The earlier event a pending settlement yields to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Withheld {
    /// The daemon is shutting down — a pending launch's entry is dropped; nothing recorded, `auto_restore` kept.
    Shutdown,
    /// A delete of the agent is saving — a pending launch's entry goes back to waiting; the delete's last step removes it or clears
    ///   its mark.
    Deleting,
    /// A stop won or the profile is gone — a pending launch's entry is removed, nothing recorded; the agent is asleep (or gone).
    Cancelled,
    /// The entry is gone or another opening holds it — whoever settled it emitted its transition.
    Superseded,
}

/// What a stop did to a pending launch.
enum Stopped {
    /// A waiting entry of this epoch was removed.
    Removed(u32),
    /// An opening entry was marked cancelled for its opener.
    Handed,
    /// A stop already ended the agent's last pending launch.
    Already,
}

/// What the `agent-preparing` thread does with one waiting entry.
enum Verdict {
    Open,
    Fail(String),
    Wait,
}

/// What a pending launch's open does with its runtime adapter after re-reading the profile.
enum Reopen {
    /// Open with this adapter (`None` = the launch needs none now).
    Open(Option<crate::runtime::store::AdapterLaunch>),
    /// Back to waiting for this key.
    Wait(RuntimeKey),
    Fail(String),
}

impl AgentManager {
    /// Starts the `agent-preparing` thread and subscribes it to the runtime store's change notices — call once, after the
    ///   manager is shared. Until it runs, a launch whose adapter is not usable fails at once with the store's state (nothing
    ///   could open a waiting launch). The thread holds the manager weakly and ends with it, or at shutdown.
    // ADR-0475
    pub fn start_preparing(self: &Arc<Self>) {
        if self.preparing.get().is_some() {
            return;
        }
        let weak = Arc::downgrade(self);
        let table = self.pending_launches.clone();
        let rescan = self.pending_rescan;
        let spawned = std::thread::Builder::new()
            .name("agent-preparing".into())
            .spawn(move || preparing_loop(&weak, &table, rescan));
        if let Err(e) = spawned {
            tracing::error!(
                "agent-preparing thread did not start; preparing launches fail at once: {e}"
            );
            return;
        }
        let table = self.pending_launches.clone();
        self.runtime
            .subscribe(Box::new(move |_snapshot| table.signal()));
        let _ = self.preparing.set(());
    }

    pub(super) fn preparing_started(&self) -> bool {
        self.preparing.get().is_some()
    }

    /// Whether `id`'s launch is preparing — one look at the table, no profile read.
    pub(super) fn has_pending_launch(&self, id: AgentId) -> bool {
        self.pending_launches.lock().entries.contains_key(&id)
    }

    /// The incarnation tag of `id`'s pending launch, if it has one.
    pub(super) fn pending_epoch(&self, id: AgentId) -> Option<u32> {
        self.pending_launches
            .lock()
            .entries
            .get(&id)
            .map(|entry| entry.epoch)
    }

    /// The pending row of `id`, if its launch is preparing.
    pub(super) fn pending_row(&self, id: AgentId) -> Option<AgentInfo> {
        self.pending_launches.row(id, &self.profiles)
    }

    /// Enters `profile`'s launch as a pending row — the caller holds the agent's reservation and its runtime gate answered
    ///   `Prepare(key)`. The cheap checks come first (the harness resolved and the precheck passed before; here the working
    ///   folder), then the profile is registered and saved as a launch registers it, the incarnation tag is drawn and the entry is
    ///   inserted. The insert's section checks that the profile still exists and no shutdown began (`pending → profiles`, memory
    ///   only) and builds the row it answers, so a delete or a shutdown either refuses the entry or finds it, and a settlement
    ///   right after the insert cannot turn this answer into a failure. The thread is rung after the insert, so a store change
    ///   between the gate and the insert is read again — the lost wake-up. No session, no transport, no provision, no token; the
    ///   caller drops the reservation.
    /// ★A launch whose open will clear the stored session id is refused here when the store cannot be written (caller entries)★: the
    ///   open has no caller to answer, so a clearing that did not reach the file would bring the old conversation back after a daemon
    ///   restart. The id itself is cleared only at the publication ([`AgentManager::spawn_session`]) — an open an earlier event
    ///   withholds keeps it. A store that breaks later, while the launch waits, is not caught.
    // ADR-0291 R17 (E3)
    // ADR-0475
    pub(super) fn enter_pending(
        &self,
        harness: &dyn AgentHarness,
        profile: &AgentProfile,
        mode: SpawnMode,
        entry: Entry,
        origin: LaunchOrigin,
        key: RuntimeKey,
        call: &CallCtx,
    ) -> Result<AgentInfo, PtyError> {
        if !profile.cwd.is_dir() {
            return Err(PtyError::SpawnFailed(format!(
                "the working folder {} is not a folder that exists (agent {})",
                profile.cwd.display(),
                profile.id
            )));
        }
        // The entry's own launch scope, for the pre-create check of an agent made on the spot; its open runs in another
        //   (`open_reserved`). The merge below runs before any launch check — the open checks the merged roster values.
        let scope = self.launch.kits.begin_launch();
        if !self.ensure_registered(&scope, profile, entry, call)? {
            self.register_for_spawn(profile, entry)?;
        }
        let epoch = self
            .profiles
            .epoch_for_spawn(profile.id)
            .ok_or_else(|| profile_vanished_mid_spawn(profile.id, "drawing the preparing tag"))?;
        // After the tag, which shuts out a late record of the previous incarnation's id.
        if fresh_spawn_release_session_id(harness, &profile.command, mode)
            && self
                .profiles
                .get(profile.id)
                .is_some_and(|current| current.backend_session_id.is_some())
        {
            entry
                .require_a_save(&self.profiles)
                .map_err(PtyError::Store)?;
        }
        let mut transport = crate::acp::link::transport_caps();
        transport.input.message = false;
        let capabilities = Capabilities::compose(transport, harness.capabilities(&profile.command));
        let (plugin, adapter) = (key.plugin().to_owned(), key.adapter().to_owned());
        let row = {
            let mut state = self.pending_launches.lock();
            if self.shutting_down.load(Ordering::SeqCst) {
                return Err(PtyError::ShuttingDown(profile.id));
            }
            let current = self.profiles.get(profile.id).ok_or_else(|| {
                profile_vanished_mid_spawn(profile.id, "entering the preparing phase")
            })?;
            let launch = PendingLaunch {
                epoch,
                key,
                mode,
                origin,
                phase: Phase::Waiting,
                created: Instant::now(),
                // The registry's working folder, not the caller's copy — the registration keeps the roster's
                //   (`merge_preserving_live`).
                cwd: current.cwd.to_string_lossy().into_owned(),
                reads_messages: harness.reads_messages(),
                capabilities,
            };
            let row = AgentInfo {
                name: current.canonical_name_when_live(),
                ..row_of(profile.id, &launch)
            };
            state.stopped.remove(&profile.id);
            state.entries.insert(profile.id, launch);
            row
        };
        tracing::info!(agent = %profile.id, epoch, plugin, adapter, ?mode, "agent preparing");
        self.status_sink.agent_list_updated(self.list_agents());
        self.pending_launches.signal();
        Ok(row)
    }

    /// The publication section `spawn_session` runs — `publish` claims the turn slot and the handshake hold and inserts the
    ///   session. Any launch publishes only while no earlier event won ([`AgentManager::earlier_winner`]): `shutdown_all` sets its
    ///   flag before it takes this lock and lists the sessions after it, so a launch published here is stopped with the rest and a
    ///   later one is withheld; a delete marks the agent under this lock before it saves, so none is published for a profile that is
    ///   going or gone. An ordinary launch (`pending` = `None`) has no entry — no stop reaches it here. A pending launch's open also
    ///   publishes only while its entry is still its own opening, and its entry leaves in the same section, so a stop finds the entry
    ///   or the session, never neither. `Err` = withheld: nothing was published, and an opener's entry is already settled — it
    ///   settles nothing more.
    // ADR-0475
    pub(super) fn publish_in_pending_section(
        &self,
        id: AgentId,
        pending: Option<PendingOpen>,
        publish: impl FnOnce(),
    ) -> Result<(), Withheld> {
        let Some(open) = pending else {
            let withheld = {
                let mut state = self.pending_launches.lock();
                match self.earlier_winner(&mut state, id) {
                    Some(withheld) => withheld,
                    None => {
                        publish();
                        return Ok(());
                    }
                }
            };
            tracing::info!(agent = %id, ?withheld, "launch not published; an earlier event won");
            return Err(withheld);
        };
        let epoch = open.epoch;
        let withheld = {
            let mut state = self.pending_launches.lock();
            if !opened_by(&state, id, Some(open.ticket), epoch) {
                Withheld::Superseded
            } else {
                match self.earlier_winner(&mut state, id) {
                    Some(withheld) => withheld,
                    None => {
                        #[cfg(test)]
                        self.pending_point(PendingPoint::PublishChecked);
                        publish();
                        state.stopped.remove(&id);
                        if let Some(entry) = state.entries.remove(&id) {
                            tracing::info!(
                                agent = %id,
                                epoch,
                                waited_ms = entry.created.elapsed().as_millis() as u64,
                                "preparing launch published"
                            );
                        }
                        return Ok(());
                    }
                }
            }
        };
        self.after_withheld(id, epoch, withheld);
        #[cfg(test)]
        self.pending_point(PendingPoint::PublishWithheld);
        Err(withheld)
    }

    /// The earlier event this settlement yields to, already applied to `id`'s entry if it has one — checked in order: shutdown, a stop, a
    ///   delete saving, the profile gone (read under `pending → profiles`, memory only). A stop comes before a delete mark: the
    ///   mark sends the entry back to waiting, and a delete whose save is then refused would leave an acknowledged stop undone.
    ///   `None` = none; the caller's outcome stands.
    fn earlier_winner(&self, state: &mut PendingState, id: AgentId) -> Option<Withheld> {
        if self.shutting_down.load(Ordering::SeqCst) {
            state.entries.remove(&id);
            return Some(Withheld::Shutdown);
        }
        let stopped = state.entries.get(&id).is_some_and(|entry| {
            matches!(
                entry.phase,
                Phase::Opening {
                    cancelled: true,
                    ..
                }
            )
        });
        if stopped {
            state.entries.remove(&id);
            return Some(Withheld::Cancelled);
        }
        if state.deleting(id) {
            if let Some(entry) = state.entries.get_mut(&id) {
                entry.phase = Phase::Waiting;
            }
            return Some(Withheld::Deleting);
        }
        if self.profiles.get(id).is_none() {
            state.entries.remove(&id);
            return Some(Withheld::Cancelled);
        }
        None
    }

    /// The transition of an entry an earlier event settled — only a cancel changes what the list shows.
    fn after_withheld(&self, id: AgentId, epoch: u32, withheld: Withheld) {
        tracing::info!(agent = %id, epoch, ?withheld, "preparing launch settled by an earlier event");
        if withheld == Withheld::Cancelled {
            self.status_sink.agent_list_updated(self.list_agents());
        }
    }

    /// Settles the entry of `epoch` as failed — a waiting one (`opener` = `None`, a store failure) or the opening of ticket
    ///   `opener`: the entry is removed and the last-failure record written with `reason` (bounded and escaped,
    ///   [`failure_reason`]) inside the section; after it, `auto_restore` is lowered epoch-guarded (the reaper's downgrade) and the
    ///   transition is emitted. An entry no longer the settler's — settled by a withheld publication, a stop, another opening, a
    ///   newer entry — is left alone; an earlier event wins over the failure.
    // ADR-0084
    // ADR-0172
    pub(super) fn settle_pending_failure(
        &self,
        id: AgentId,
        epoch: u32,
        opener: Option<u64>,
        reason: &str,
    ) {
        self.settle_pending_refusal(id, epoch, opener, reason, None);
    }

    /// [`AgentManager::settle_pending_failure`] that also writes `refusal`, when given, as the agent's kept refusal rows
    ///   ([`AgentProfile::last_refusal`]) in the same section as the failure record — a screen launch's block.
    // ADR-0172
    fn settle_pending_refusal(
        &self,
        id: AgentId,
        epoch: u32,
        opener: Option<u64>,
        reason: &str,
        refusal: Option<Vec<BlockReason>>,
    ) {
        let reason = failure_reason(reason);
        let settled = {
            let mut state = self.pending_launches.lock();
            if !opened_by(&state, id, opener, epoch) {
                return;
            }
            match self.earlier_winner(&mut state, id) {
                Some(withheld) => Err(withheld),
                None => {
                    let entry = state.entries.remove(&id);
                    self.profiles.set_last_failure(
                        id,
                        Some(epoch),
                        Some(AgentFailureKind::RuntimeFailed),
                        Some(reason.clone()),
                    );
                    // A block refuses before any incarnation — no epoch to compare, as the direct path records it.
                    if let Some(rows) = refusal {
                        self.note_refusal(id, None, rows);
                    }
                    Ok(entry)
                }
            }
        };
        match settled {
            Err(withheld) => self.after_withheld(id, epoch, withheld),
            Ok(entry) => {
                #[cfg(test)]
                self.pending_point(PendingPoint::FailureSettled);
                crate::reaper::apply_disposition(
                    &self.profiles,
                    id,
                    epoch,
                    Disposition::KeepDisableAutoRestore,
                );
                tracing::warn!(
                    agent = %id,
                    epoch,
                    waited_ms = entry.map_or(0, |e| e.created.elapsed().as_millis() as u64),
                    "preparing launch failed: {reason}"
                );
                self.status_sink
                    .status_changed(id, AgentStatus::Failed { message: reason }, epoch);
                // The profile list before the agent list, as the roster fan-out sends them: a client that redraws the asleep
                //   agent from the list finds its failure record already there.
                self.status_sink.profiles_changed(self.profiles.list());
                self.status_sink.agent_list_updated(self.list_agents());
            }
        }
    }

    /// An opening entry goes back to waiting, for `key` — the profile now names another adapter, or the one it names is not
    ///   usable after all. The `agent-preparing` thread looks at it again.
    fn settle_back_to_waiting(&self, id: AgentId, open: PendingOpen, key: RuntimeKey) {
        let epoch = open.epoch;
        let withheld = {
            let mut state = self.pending_launches.lock();
            if !opened_by(&state, id, Some(open.ticket), epoch) {
                return;
            }
            match self.earlier_winner(&mut state, id) {
                Some(withheld) => Some(withheld),
                None => {
                    if let Some(entry) = state.entries.get_mut(&id) {
                        entry.key = key;
                        entry.phase = Phase::Waiting;
                    }
                    None
                }
            }
        };
        match withheld {
            Some(withheld) => self.after_withheld(id, epoch, withheld),
            None => {
                tracing::info!(agent = %id, epoch, "preparing launch waits again");
                self.status_sink.agent_list_updated(self.list_agents());
            }
        }
    }

    /// The pending half of a stop without an epoch (`stop_agent`). `true` = the stop is answered here: a waiting launch is removed (and the list emitted), an
    ///   opening one is marked cancelled for its opener to settle, and an agent whose last pending launch a stop already ended (no
    ///   launch of it started since — [`AgentManager::reserve_ordinary_launch`]) answers as that stop did — a stop of a pending agent
    ///   is idempotent.
    pub(super) fn stop_pending(&self, id: AgentId) -> bool {
        let stopped = {
            let mut guard = self.pending_launches.lock();
            let state = &mut *guard;
            let stopped = match state.entries.get_mut(&id) {
                Some(entry) => match entry.phase {
                    Phase::Waiting => Stopped::Removed(entry.epoch),
                    Phase::Opening { ticket, .. } => {
                        entry.phase = Phase::Opening {
                            cancelled: true,
                            ticket,
                        };
                        Stopped::Handed
                    }
                },
                None if state.stopped.contains(&id) => Stopped::Already,
                None => return false,
            };
            if let Stopped::Removed(_) = stopped {
                state.entries.remove(&id);
            }
            state.stopped.insert(id);
            stopped
        };
        match stopped {
            Stopped::Removed(epoch) => {
                tracing::info!(agent = %id, epoch, "preparing launch stopped");
                self.status_sink.agent_list_updated(self.list_agents());
            }
            Stopped::Handed => {
                tracing::info!(agent = %id, "preparing launch stop handed to its opener")
            }
            Stopped::Already => tracing::debug!(agent = %id, "preparing launch already stopped"),
        }
        true
    }

    /// An ordinary launch's reservation, taken in one pending-lock section with its look at `id`'s pending entry. `Ok` with no row =
    ///   no entry: the agent's stop mark (`PendingState::stopped`) leaves in that same section, so from the moment this launch holds
    ///   the reservation — before anything else can see it, a second start answering moot included — a stop answers for this launch
    ///   (its session, or `NotFound` before it publishes), never for a stop that ended an earlier pending launch. Nothing puts the
    ///   mark back before this launch ends: an entry enters only under this reservation, and a stop adds an id only beside its entry
    ///   or when the id is already there. `Ok` with a row = the launch is preparing: the mark stays (it answers for that launch) and
    ///   the caller answers moot with the row. `Err` = the holder of the reservation; nothing changed.
    pub(super) fn reserve_ordinary_launch(
        &self,
        id: AgentId,
    ) -> Result<(SpawnReservation, Option<AgentInfo>), ReservationHolder> {
        let (reservation, waiting) = {
            let mut state = self.pending_launches.lock();
            let reservation =
                SpawnReservation::reserve(self.spawning.clone(), id, ReservationHolder::Launch)?;
            let waiting = state.entries.get(&id).map(|entry| row_of(id, entry));
            if waiting.is_none() {
                state.stopped.remove(&id);
            }
            (reservation, waiting)
        };
        #[cfg(test)]
        self.pending_point(PendingPoint::LaunchReserved);
        Ok((reservation, waiting.map(|row| named(row, &self.profiles))))
    }

    /// Delete step 1 — the mark, so no publication can land between the profile check and the delete's commit.
    pub(super) fn mark_pending_delete(&self, id: AgentId) {
        #[cfg(test)]
        self.pending_point(PendingPoint::DeleteMarking);
        *self.pending_launches.lock().deleting.entry(id).or_insert(0) += 1;
    }

    /// Delete step 3 — after the save: the mark leaves; a saved removal also settles the pending launch as a stop does, a refused
    ///   one leaves the pending state exactly as before (a refused save stays non-destructive). The thread is rung: a waiting entry
    ///   a mark held back may open now.
    pub(super) fn finish_pending_delete(&self, id: AgentId, saved: bool) {
        let removed = {
            let mut state = self.pending_launches.lock();
            if let Some(count) = state.deleting.get_mut(&id) {
                *count -= 1;
                if *count == 0 {
                    state.deleting.remove(&id);
                }
            }
            if saved {
                state.stopped.remove(&id);
            }
            match state.entries.get_mut(&id) {
                Some(entry) if saved => match entry.phase {
                    Phase::Waiting => state.entries.remove(&id).is_some(),
                    Phase::Opening { ticket, .. } => {
                        entry.phase = Phase::Opening {
                            cancelled: true,
                            ticket,
                        };
                        false
                    }
                },
                _ => false,
            }
        };
        if removed {
            tracing::info!(agent = %id, "preparing launch removed with its profile");
            self.status_sink.agent_list_updated(self.list_agents());
        }
        self.pending_launches.signal();
    }

    /// `shutdown_all`'s pending half — after `shutting_down` is set: the waiting entries are dropped without touching
    ///   `auto_restore`, so they are restored on the next start; an opening one is left to its opener, which sees the flag.
    pub(super) fn drop_waiting_launches(&self) {
        let dropped = {
            let mut state = self.pending_launches.lock();
            let before = state.entries.len();
            state
                .entries
                .retain(|_, entry| entry.phase != Phase::Waiting);
            before - state.entries.len()
        };
        if dropped > 0 {
            tracing::info!(dropped, "waiting launches dropped at shutdown");
        }
    }

    /// One look at every waiting entry not held by a delete mark: a usable adapter flips it to opening and starts its opener (several
    ///   at once start `RESTORE_STAGGER` apart); a failed or unavailable adapter, or a dead store, settles it as failed; anything
    ///   else leaves it waiting. The store is asked outside the pending lock.
    fn scan_pending(self: &Arc<Self>) {
        let waiting: Vec<(AgentId, u32, RuntimeKey)> = {
            let state = self.pending_launches.lock();
            state
                .entries
                .iter()
                .filter(|(id, entry)| entry.phase == Phase::Waiting && !state.deleting(**id))
                .map(|(id, entry)| (*id, entry.epoch, entry.key.clone()))
                .collect()
        };
        if waiting.is_empty() {
            return;
        }
        let dead = self.runtime.dead();
        if let Some(why) = &dead {
            tracing::warn!("runtime store dead; failing the preparing launches: {why}");
        }
        let mut opened = 0usize;
        for (id, epoch, key) in waiting {
            let mut verdict = match dead {
                Some(_) => Verdict::Fail(STORE_STOPPED.to_owned()),
                None => match self.runtime.launch(&key) {
                    Ok(_) => Verdict::Open,
                    Err(EntryState::Failed { reason, .. }) => Verdict::Fail(format!(
                        "{}/{}: {reason} — start the agent again to retry",
                        key.plugin(),
                        key.adapter()
                    )),
                    Err(EntryState::Unavailable { reason }) => Verdict::Fail(format!(
                        "{}/{}: unavailable ({reason})",
                        key.plugin(),
                        key.adapter()
                    )),
                    Err(_) => Verdict::Wait,
                },
            };
            // A failed key may be stale: the profile edited while waiting can name another adapter, or none — judge what it
            //   names now, as the opener does.
            if matches!(verdict, Verdict::Fail(_)) && dead.is_none() {
                match self.launch_key_now(id) {
                    Some(Some(now)) if now != key => {
                        self.rekey_waiting(id, epoch, now);
                        continue;
                    }
                    Some(None) => verdict = Verdict::Open,
                    _ => {}
                }
            }
            match verdict {
                Verdict::Open => {
                    if opened > 0 {
                        std::thread::sleep(RESTORE_STAGGER);
                    }
                    if let Some(ticket) = self.begin_open(id, epoch) {
                        opened += 1;
                        self.spawn_opener(id, PendingOpen { epoch, ticket });
                    }
                }
                Verdict::Fail(reason) => self.settle_pending_failure(id, epoch, None, &reason),
                Verdict::Wait => {}
            }
        }
    }

    /// The runtime key `id`'s profile names now — `Some(None)` = its launch needs none; `None` = it cannot be told (the profile
    ///   is gone or its harness unavailable).
    fn launch_key_now(&self, id: AgentId) -> Option<Option<RuntimeKey>> {
        let profile = self.profiles.get(id)?;
        let harness = self.resolve_harness(&profile, &launch_budget()).ok()?;
        if backend::transport_shape(harness.harness(), &profile.command) != TransportShape::Acp {
            return Some(None);
        }
        Some(harness.harness().runtime_requirement(&profile.command))
    }

    /// A waiting entry of `epoch` waits for `key` from now on; the thread is rung to judge it at once.
    fn rekey_waiting(&self, id: AgentId, epoch: u32, key: RuntimeKey) {
        let moved = {
            let mut state = self.pending_launches.lock();
            match state.entries.get_mut(&id) {
                Some(entry) if entry.epoch == epoch && entry.phase == Phase::Waiting => {
                    entry.key = key;
                    true
                }
                _ => false,
            }
        };
        if moved {
            tracing::info!(agent = %id, epoch, "preparing launch waits for the adapter its profile names now");
            self.status_sink.agent_list_updated(self.list_agents());
            self.pending_launches.signal();
        }
    }

    /// Waiting → opening for an entry still this epoch's, not held by a delete mark, before any shutdown — the entry stays in the
    ///   table until its opener settles it. `Some` = the ticket of this opening.
    fn begin_open(&self, id: AgentId, epoch: u32) -> Option<u64> {
        let ticket = {
            let mut guard = self.pending_launches.lock();
            let state = &mut *guard;
            let held = state.deleting(id) || self.shutting_down.load(Ordering::SeqCst);
            match state.entries.get_mut(&id) {
                Some(entry) if !held && entry.epoch == epoch && entry.phase == Phase::Waiting => {
                    state.last_ticket += 1;
                    entry.phase = Phase::Opening {
                        cancelled: false,
                        ticket: state.last_ticket,
                    };
                    Some(state.last_ticket)
                }
                _ => None,
            }
        };
        if ticket.is_some() {
            self.status_sink.agent_list_updated(self.list_agents());
        }
        ticket
    }

    fn spawn_opener(self: &Arc<Self>, id: AgentId, open: PendingOpen) {
        let manager = Arc::clone(self);
        let spawned = std::thread::Builder::new()
            .name("agent-preparing-open".into())
            .spawn(move || manager.open_pending(id, open));
        if let Err(e) = spawned {
            self.settle_pending_failure(
                id,
                open.epoch,
                Some(open.ticket),
                &format!("the open thread did not start: {e}"),
            );
        }
    }

    /// The open of a pending launch whose adapter became usable — the split entry point "open with a held reservation and a given
    ///   epoch": ① take the reservation (a holder conflict is asked again every 100 ms for up to 5 s), ② re-resolve the key from
    ///   the current profile, ③ run the shared launch body with the entry's tag, ④ whose publication section settles the entry,
    ///   ⑤ then wait for the link verdict as the ordinary path does, with the reservation held until it — so a handshake that
    ///   fails writes the same launch-failure record, and a ready one clears a runtime-preparation failure
    ///   ([`AgentManager::clear_runtime_failure`]); a start clears the agent's kept refusal, as the direct path's start does. A failure anywhere before the publication settles the entry as failed; a
    ///   publication an earlier event withheld was settled in its section, so nothing more is settled here. Every settlement keys
    ///   on this opening's ticket, so an opener that unwinds after its entry went back to waiting and opened again touches nothing.
    fn open_pending(&self, id: AgentId, open: PendingOpen) {
        let opening = {
            let state = self.pending_launches.lock();
            opened_by(&state, id, Some(open.ticket), open.epoch)
                .then(|| {
                    state
                        .entries
                        .get(&id)
                        .map(|entry| (entry.key.clone(), entry.mode, entry.origin))
                })
                .flatten()
        };
        let Some((key, mode, origin)) = opening else {
            return;
        };
        let (epoch, ticket) = (open.epoch, Some(open.ticket));
        let Some(reservation) = self.reserve_patiently(id) else {
            self.settle_pending_failure(id, epoch, ticket, "the agent is busy");
            return;
        };
        // A profile gone now is a delete that won — the settlement reads it and cancels.
        let Some(profile) = self.profiles.get(id) else {
            self.settle_back_to_waiting(id, open, key);
            return;
        };
        let call = launch_budget();
        let harness = match self.resolve_harness(&profile, &call) {
            Ok(harness) => harness,
            Err(e) => {
                self.settle_pending_failure(id, epoch, ticket, &e.to_string());
                return;
            }
        };
        let adapter = match self.reopen_gate(harness.harness(), &profile, &key) {
            Reopen::Open(adapter) => adapter,
            Reopen::Wait(key) => {
                self.settle_back_to_waiting(id, open, key);
                return;
            }
            Reopen::Fail(reason) => {
                self.settle_pending_failure(id, epoch, ticket, &reason);
                return;
            }
        };
        // ADR-0226: a resume with no stored handle opens a new conversation — the head of `resume_no_fallback`.
        let mode = if mode == SpawnMode::Resume
            && backend::can_resume_stored_session(harness.harness(), &profile.command)
            && profile.backend_session_id.is_none()
        {
            SpawnMode::Fresh
        } else {
            mode
        };
        let opened = self.open_reserved(
            harness.harness(),
            harness.call,
            &profile,
            mode,
            Entry::Internal,
            HeldLaunch {
                reservation,
                pending: Some(open),
                adapter,
            },
        );
        #[cfg(test)]
        {
            if matches!(opened, Ok((SpawnOutcome::Started(_), _, _))) {
                self.pending_point(PendingPoint::OpenStarted);
            }
        }
        // ADR-0172: as the direct path (`spawn_fresh_settled`, `resume_verdict`) — a process started, so the checks a kept
        //   refusal holds passed; in every mode, whatever the verdict below.
        if let Ok((SpawnOutcome::Started(info), _, _)) = &opened {
            self.note_refusal(id, Some(info.epoch), Vec::new());
        }
        match opened {
            // The publication section settled the entry and logged why.
            Err(OpenFailure::Withheld(_)) => {}
            Err(OpenFailure::Failed(e)) => {
                // ADR-0172: a screen launch's block keeps its launch-only rows, as `activate_through` keeps them — the block
                //   window and the tree read them, since no reply carries this refusal.
                let refusal = match (&e, origin) {
                    (PtyError::LaunchBlocked(blocked), LaunchOrigin::Screen) => {
                        Some(blocked.launch_only.clone())
                    }
                    _ => None,
                };
                self.settle_pending_refusal(id, epoch, ticket, &e.to_string(), refusal)
            }
            // The verdicts record and log their outcome themselves; the opener has no caller to answer.
            Ok((SpawnOutcome::Started(info), Some(watch), launched)) => {
                let epoch = info.epoch;
                let (ready, started, launched) = match mode {
                    SpawnMode::Fresh => {
                        match self.settle_fresh_link(&profile, &info, &watch, launched) {
                            Ok((outcome, launched)) => (true, outcome.into_info(), launched),
                            Err(_) => (false, None, None),
                        }
                    }
                    SpawnMode::Resume => {
                        let (outcome, started, launched) =
                            self.resume_verdict(&harness, &profile, info, Some(&watch), launched);
                        match outcome {
                            RestoreOutcome::Resumed => (true, started, launched),
                            RestoreOutcome::Started => (false, started, launched),
                            _ => (false, None, None),
                        }
                    }
                };
                if ready {
                    self.clear_runtime_failure(id, epoch);
                }
                if let Some(started) = started {
                    self.deliver_unreplied(started, launched);
                }
            }
            // A launch without a connection axis (the profile switched to terminal mode while waiting) has no link verdict and
            //   records as the ordinary no-link launch of its mode does.
            Ok((SpawnOutcome::Started(info), None, launched)) => {
                match mode {
                    // ADR-0202: its start is its success — the record clears as the ordinary start clears it
                    //   (`note_spawn_result`); the opener announces it, as no caller does.
                    SpawnMode::Fresh => {
                        if self
                            .profiles
                            .set_last_failure(id, Some(info.epoch), None, None)
                        {
                            self.status_sink.profiles_changed(self.profiles.list());
                        }
                    }
                    // Its success is the early-exit window the ordinary resume waits for (`resume_verdict`), which this open
                    //   does not run — only the runtime-preparation failure is cleared.
                    SpawnMode::Resume => self.clear_runtime_failure(id, info.epoch),
                }
                self.deliver_unreplied(info, launched);
            }
            // The launch body answers `Started` only.
            Ok(_) => {}
        }
        #[cfg(test)]
        self.pending_point(PendingPoint::OpenEnded);
    }

    /// The notices of an open that ran after its caller was answered (`Preparing`) go through the delivery as a caller that does
    ///   not show them: no reply carries them, so nothing is recorded — the next launch whose reply carries them shows the set —
    ///   and a set an earlier launch handed out for acknowledgement is out of date (one a newer launch handed out stays,
    ///   [`AgentManager::deliver_notices`]). They were logged where they arose (`prelaunch`, the
    ///   run notices), as a boot restore's are; the screen's ⚠ rows read the agent's omissions from `agent.rosterSummary`.
    // ADR-0491
    fn deliver_unreplied(&self, info: AgentInfo, launched: Option<LaunchNotices>) {
        let _ = self.deliver_notices(info, launched, NoticeDelivery::Withheld);
    }

    /// ★A pending launch's open that stands clears a `RuntimeFailed` record★ (every failure
    ///   [`AgentManager::settle_pending_failure`] writes) — stands = its link answered ready, or, with no link, a resume started:
    ///   the runtime preparation that failed before has now carried a launch through. Only that kind — any other record stays as
    ///   ADR-0202 keeps it (readiness says nothing about what follows, and a resume without a link has not passed its early-exit
    ///   window). A Fresh open with no link does not come here: its start clears every kind, as the ordinary no-link Fresh start
    ///   does (`open_pending`). Scoped to `epoch`, the open's incarnation, so a newer incarnation's record is never touched; the
    ///   profile list goes out when the record changed.
    // ADR-0202
    // ADR-0475
    fn clear_runtime_failure(&self, id: AgentId, epoch: u32) {
        if self
            .profiles
            .clear_last_failure_of(id, epoch, AgentFailureKind::RuntimeFailed)
        {
            self.status_sink.profiles_changed(self.profiles.list());
        }
    }

    /// ① of the open: the agent's reservation, asked again while another holder has it (a working-folder change) — `None` after
    ///   [`RESERVE_PATIENCE`].
    fn reserve_patiently(&self, id: AgentId) -> Option<SpawnReservation> {
        let deadline = Instant::now() + RESERVE_PATIENCE;
        loop {
            match SpawnReservation::reserve(self.spawning.clone(), id, ReservationHolder::Launch) {
                Ok(reservation) => return Some(reservation),
                Err(holder) if Instant::now() >= deadline => {
                    tracing::warn!(agent = %id, ?holder, "preparing launch could not take the reservation");
                    return None;
                }
                Err(_) => std::thread::sleep(RESERVE_RETRY),
            }
        }
    }

    /// ② of the open: the runtime gate again on the current profile — it may name another harness, mode or adapter now.
    fn reopen_gate(
        &self,
        harness: &dyn AgentHarness,
        profile: &AgentProfile,
        waited: &RuntimeKey,
    ) -> Reopen {
        if backend::transport_shape(harness, &profile.command) != TransportShape::Acp {
            return Reopen::Open(None);
        }
        if let Err(e) = harness.chat_precheck(&profile.command, &profile.env, &profile.cwd) {
            return Reopen::Fail(format!("chat launch refused: {e}"));
        }
        let Some(key) = harness.runtime_requirement(&profile.command) else {
            return Reopen::Open(None);
        };
        if self.runtime.dead().is_some() {
            return Reopen::Fail(STORE_STOPPED.to_owned());
        }
        match self.runtime.launch(&key) {
            Ok(adapter) if &key == waited => Reopen::Open(Some(adapter)),
            Err(EntryState::Unavailable { reason }) => Reopen::Fail(format!(
                "{}/{}: unavailable ({reason})",
                key.plugin(),
                key.adapter()
            )),
            Err(EntryState::Failed { reason, .. }) if &key == waited => Reopen::Fail(format!(
                "{}/{}: {reason} — start the agent again to retry",
                key.plugin(),
                key.adapter()
            )),
            Err(EntryState::Failed { .. }) => {
                self.runtime.retry();
                Reopen::Wait(key)
            }
            _ => Reopen::Wait(key),
        }
    }
}

/// Whether `id`'s entry is the settler's: of `epoch`, and waiting (`opener` = `None`) or opening under ticket `opener`.
fn opened_by(state: &PendingState, id: AgentId, opener: Option<u64>, epoch: u32) -> bool {
    state.entries.get(&id).is_some_and(|entry| {
        entry.epoch == epoch
            && match (entry.phase, opener) {
                (Phase::Waiting, None) => true,
                (Phase::Opening { ticket, .. }, Some(opener)) => ticket == opener,
                _ => false,
            }
    })
}

/// A failure reason as it is recorded and logged — outside text (an adapter's error, a download's): secrets masked, control
///   characters escaped, cut to [`MAX_REASON_BYTES`] at a character boundary (masked before it is cut).
fn failure_reason(raw: &str) -> String {
    let text = escape_controls(&engram_dashboard_base::logging::mask_secrets(raw));
    if text.len() <= MAX_REASON_BYTES {
        return text;
    }
    let mut cut = MAX_REASON_BYTES - '…'.len_utf8();
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}…", &text[..cut])
}

/// A point of a delete or a pending settlement a test can hold — called with the pending lock held at `PublishChecked`.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PendingPoint {
    /// An ordinary launch took its reservation and left the section that did; it has not looked at the sessions yet.
    LaunchReserved,
    /// A pending launch's open started its process; nothing of its outcome is recorded yet.
    OpenStarted,
    /// A pending launch's open got past its publication and every record after it.
    OpenEnded,
    /// A delete is about to take the pending lock for its mark.
    DeleteMarking,
    /// A delete put its mark and has not saved yet.
    DeleteMarked,
    /// A delete's save returned and its last step has not run yet.
    DeleteSaved,
    /// A pending publication passed every earlier-event check and has not published yet.
    PublishChecked,
    /// A pending publication was withheld and its section left; the opener has not unwound yet.
    PublishWithheld,
    /// A pending failure left its section and has not lowered `auto_restore` yet.
    FailureSettled,
}

#[cfg(test)]
pub(super) type PointHook = Arc<dyn Fn(PendingPoint) + Send + Sync>;

#[cfg(test)]
impl AgentManager {
    pub(super) fn pending_point(&self, point: PendingPoint) {
        let hook = self.pending_points.lock().unwrap().clone();
        if let Some(hook) = hook {
            hook(point);
        }
    }

    pub(super) fn on_pending_point(&self, hook: PointHook) {
        *self.pending_points.lock().unwrap() = Some(hook);
    }

    /// A rescan period of its own — a test that must see an entry open without the periodic look sets it long.
    pub(super) fn with_pending_rescan(mut self, rescan: Duration) -> Self {
        self.pending_rescan = rescan;
        self
    }
}

/// The `agent-preparing` thread: waits for a change notice, a new entry or the rescan period, then looks at every waiting
///   entry. Ends when the manager is gone or shutting down.
fn preparing_loop(manager: &Weak<AgentManager>, table: &PendingTable, rescan: Duration) {
    loop {
        table.wait(rescan);
        let Some(manager) = manager.upgrade() else {
            break;
        };
        if manager.shutting_down.load(Ordering::SeqCst) {
            break;
        }
        manager.scan_pending();
    }
    tracing::debug!("agent-preparing thread stopped");
}

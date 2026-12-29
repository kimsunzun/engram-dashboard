//! AgentManager — binds backend/transport/output_core/session together to manage the agent lifecycle. Zero tauri imports: upper-layer
//! status notifications are injected through the StatusSink trait.
//!
//! ★Single owner of the roster (ADR-0119)★: "all agents + each one alive/asleep" is built only in `roster()`. The profile registry is
//! **inside** this type and no handle goes out; the outside uses narrow verbs (create/delete/rename/reparent/set-auto-restore/snapshot).
//! Canonical names are unique across the roster (ADR-0120), enforced at creation, new registration (spawn) and rename.
//!
//! Lock order (LLD §10 rule 1): `sessions` is lookup-only — clone the `Arc<AgentSession>`, release the lock, only then take
//! session-internal locks (core/transport). Taking them while holding `sessions` is forbidden (deadlock). The pending launch table
//! comes before all of them (`pending_launch.rs` header, ADR-0475).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

use engram_dashboard_base::sync;

use crate::acp::McpAttachWatch;
use crate::backend::native::NativeHarnesses;
use crate::harness_lookup::HarnessLookup;
use crate::inputs_pending::InputsPendingTable;
#[cfg(test)]
use crate::launch::LaunchArtifacts;
use crate::launch::LaunchPorts;
#[cfg(feature = "test-harness")]
use crate::output_core::{OutputCore, QueuedWiring, TurnWiring};
use crate::pending_launch::{one_row_per_agent, PendingTable};
use crate::profile::{AgentProfile, ProfileRegistry, StoreStatus};
#[cfg(feature = "test-harness")]
use crate::queued_input::QueuedInputs;
use crate::queued_input::QueuedListing;
use crate::reaper::{self, ReaperCmd, ReaperDeps};
use crate::runtime::port::{AdapterRuntime, NoRuntime};
use crate::session::AgentSession;
use crate::session_id::SessionId;
use crate::session_tracker::SessionTracker;
use crate::turn::TurnObservations;
#[cfg(test)]
use crate::types::CommandSpec;
use crate::types::{
    AgentId, AgentInfo, CancelError, CancelOutcome, ControlChannel, InputOrigin,
    NoopControlChannel, OutputChunk, OutputSink, PtyError, SinkId, StatusSink, SubmitOutcome,
    SubscribeReply, TerminationIntent,
};

mod acp_launch;
mod activation;
mod activation_verdict;
mod creation;
mod launch_notices;
mod prelaunch;
// ADR-0475
mod preparing;
mod profile_edit;
mod roster_edit;
mod session_handle;
mod spawn;
// ADR-0576
mod stop;
#[cfg(test)]
mod tests;

pub use activation::{launch_budget, Activated};
pub(crate) use activation_verdict::{EARLY_EXIT_WINDOW, LINK_RESOLUTION_BACKSTOP};
pub use creation::{NotStarted, RenameOutcome, MAX_ROSTER_SIZE};
pub use launch_notices::NoticeDelivery;
use launch_notices::PendingNotices;
pub use roster_edit::{WorkspaceRefusal, WorkspaceSet};
use spawn::Reservations;
pub use spawn::SpawnOutcome;
pub use stop::{StopCondition, StopOutcome};

pub(crate) const DEFAULT_COLS: u16 = 80;
pub(crate) const DEFAULT_ROWS: u16 = 24;

/// One roster entry = **one agent** (ADR-0119 decision 1); it removes consumers each merging "the live list" and "the profile list".
/// ★A corpse left in the map in a terminal state is not an entry★: with a profile it is asleep, ad-hoc it is not listed.
#[derive(Debug, Clone)]
pub struct RosterEntry {
    pub id: AgentId,
    pub canonical_name: String,
    /// `Some` = alive (a Running|Exiting session attached) · `None` = asleep (profile only).
    pub live: Option<AgentInfo>,
    /// The working folder. A live entry gives the session cwd (the launch's working folder — the canonical path when
    /// the canonicalize answered, the cwd as given otherwise), a sleeping one the stored raw cwd — **the same material
    /// the name derivation reads** (`roster()`'s "live and sleeping sources differ" rule). Empty when there is neither
    /// a session nor a profile.
    pub cwd: String,
    /// Tree parent. The stored hierarchy is the only source, so live entries also read it from the profile — `None` = top level.
    pub parent: Option<AgentId>,
    /// `Some` = its launch waits for the runtime adapter (the pending row, [`crate::types::AgentStatus::Preparing`]); `live` is then `None`.
    // ADR-0475
    pub pending: Option<AgentInfo>,
    /// The reason text of the profile's last failure, when it has one ([`AgentProfile::last_failure_reason`]) — asleep rows only.
    // ADR-0475
    pub failure: Option<String>,
}

pub struct AgentManager {
    sessions: Arc<RwLock<HashMap<AgentId, Arc<AgentSession>>>>,
    status_sink: Arc<dyn StatusSink>,
    // Single owner of profiles.
    profiles: Arc<ProfileRegistry>,
    tracker: Arc<SessionTracker>,

    // ── ADR-0019 reaper ──────────────────────────────────────
    /// Daemon/app shutdown global flag. shutdown_all sets it **before** each kill, so the finish hook of a session ending in between snapshots true and the reaper skips the disposition (boot
    /// restore kept).
    shutting_down: Arc<AtomicBool>,
    /// The channel through which the session/pump finish hook sends ReapMsg (consumed by the single supervisor).
    reaper_tx: Sender<ReaperCmd>,
    /// Reaper thread handle. On Drop, join (wait after sending Stop) — prevents test leaks.
    reaper_handle: Option<JoinHandle<()>>,

    /// ADR-0086 control channel provisioning seam: provision (token + mcp-config) on spawn, the reaper revokes (discard + delete file) at terminal. Only the daemon injects the real one
    /// (`DaemonControlChannel`); the default is `NoopControlChannel` (headless tests · shell-only paths). An `Arc`, shared with the reaper.
    control: Arc<dyn ControlChannel>,

    /// ADR-0086 provision race guard (FIX 6) — the AgentIds being spawned (reservations), each with who holds it. Without it, another connection spawning the same id in
    /// the TOCTOU window between the `contains_key` guard and `sessions.insert` would provision the same (AgentId,epoch) path and one reaper
    /// could delete the other's live session. Entry reserves atomically (immediate `Err` if present); `SpawnReservation` releases on drop.
    /// ★A leaf lock separate from the sessions map★: no sessions/status lock is taken while holding it (ADR-0006).
    spawning: Reservations,

    /// The name allocation gate — a stateless serializing lock guarding one invariant: **between observing the roster and committing a name
    /// from it, no other allocation slips in** (else two creations both take the same free name). Derivation · observation · commit all happen inside.
    ///
    /// ★Lock order = name_allocation → sessions/profiles, one-way★ — `try_create_agent` · `try_rename_agent` · `ensure_registered` · `try_set_workspace` ·
    /// `try_duplicate_agent` touch the roster only **after** taking it; no reverse order exists (ADR-0006).
    /// ★The critical section is not cheap★: the `roster()` observation pays **one `dunce::canonicalize` per asleep agent without an override** and
    /// the commit writes the whole the profile file (ADR-0071), so creation, rename, new-registration spawn, working-folder change and duplicate
    /// serialize globally — a dead network share stalls them all. ★Mail delivery must stay unblocked★: `DeliveryPort` never takes this lock (`roster()` works without it).
    // ADR-0006
    name_allocation: Arc<Mutex<()>>,

    /// The turn observation table (the ADR-0113 fact layer) — shared by every `OutputCore` this manager launched. Written by `OutputCore`
    /// (★several calling threads★ — turn.rs header) and by the publication in `spawn_session`, cleaned by
    /// `OutputCore::finish` (★not the reaper★: the late-emit race must close at the finalize flag — ADR-0127 decision 5), read by consumers (the
    /// mail idle gate). ★A leaf★: nothing takes sessions/profiles while holding it (ADR-0006).
    // ADR-0113
    // ADR-0127
    turns: Arc<TurnObservations>,

    /// The waiting-list table (「this incarnation's user waiting list is not empty」) — a leaf like the turn observation table; read by the mail busy adapter. ★Unrelated to the sessions lock★.
    // ADR-0231
    inputs_pending: Arc<InputsPendingTable>,

    /// The launch-material ports — default = [`LaunchPorts::noop`] (the same launch as today). Check · prepare are called holding none of
    /// the roster · reservation · session locks (asset-library lock → manager lock, one direction — ADR-0324).
    // ADR-0334
    launch: LaunchPorts,

    /// The harness registry port — default = [`NativeHarnesses`] (the native harnesses only); the daemon plugs its registry. An
    ///   activation resolves its harness here once and hands the handle down; profile-level questions (resume) ask here too.
    // ADR-0441
    harnesses: Arc<dyn HarnessLookup>,

    /// The runtime-store port an ACP launch asks for its adapter — default = [`NoRuntime`]; the daemon plugs its store.
    // ADR-0475 decision 2
    runtime: Arc<dyn AdapterRuntime>,

    /// The control plane's MCP attach evidence every ACP link reads — default = no binding ever seen; the daemon plugs its
    ///   control registry ([`AgentManager::with_attach_watch`]).
    // ADR-0475 decision 7
    attach: Arc<dyn McpAttachWatch>,

    /// The launches waiting for their runtime adapter — read by `list_agents` · `roster` and the reaper's list, consulted by
    ///   `kill_agent` · `try_delete_agent` · `shutdown_all`, settled only in `manager/preparing.rs`.
    // ADR-0475
    pending_launches: Arc<PendingTable>,

    /// Set once the `agent-preparing` thread runs ([`AgentManager::start_preparing`]) — until then nothing could open a pending
    ///   launch, so a launch whose adapter is not usable fails at once with the store's state.
    // ADR-0475
    preparing: OnceLock<()>,

    /// How often the `agent-preparing` thread looks at every waiting entry again without a change notice — a missed push or a
    ///   dead notifier cannot strand an entry.
    // ADR-0475
    pending_rescan: Duration,

    /// Test only — called at the named points of a delete and of a pending publication, so a test can hold one side of a race there.
    #[cfg(test)]
    pending_points: Mutex<Option<preparing::PointHook>>,

    /// The window the resume verdict waits on a link without a connection axis (the link branch waits [`LINK_RESOLUTION_BACKSTOP`]) —
    /// always [`EARLY_EXIT_WINDOW`] outside tests. A test seam: tests expecting a refusal widen it so the verdict rests on the child's
    /// death or evidence, not on machine speed. ★Production must not change it★: [`crate::types::LAUNCH_REPLY_BOUND_SECS`] sums the
    /// const, so another value here breaks the launch-wait chain (ADR-0360).
    // ADR-0172
    // ADR-0360
    early_exit_window: Duration,

    /// Per agent, the last notice set handed out with [`NoticeDelivery::OnAcknowledgement`] and not acknowledged yet. In
    /// memory only: a daemon restart forgets it, so the set shows again on the next launch. ★Lock order★: only the roster
    /// lock ([`ProfileRegistry`]) may be taken while it is held ([`AgentManager::deliver_notices`] checks the profile under
    /// it); it is never taken while the roster lock is held.
    // ADR-0491
    pending_notices: Mutex<HashMap<AgentId, PendingNotices>>,

    /// Test only — when filled, the spawn sends the command it assembled and the materials on it here and stops before launching the process
    /// (measures argv without a real CLI).
    #[cfg(test)]
    spec_probe: Mutex<Option<Sender<(CommandSpec, LaunchArtifacts)>>>,
}

impl AgentManager {
    /// Default constructor — no control channel (NoopControlChannel). For headless tests and paths not using a control channel.
    pub fn new(
        status_sink: Arc<dyn StatusSink>,
        profiles: Arc<ProfileRegistry>,
        tracker: Arc<SessionTracker>,
    ) -> Self {
        Self::new_with_control(status_sink, profiles, tracker, Arc::new(NoopControlChannel))
    }

    /// The control-channel-injected form (ADR-0086) — the daemon plugs in `DaemonControlChannel`; the reaper shares the same Arc and revokes at terminal (spawn=provision / terminal=revoke symmetry).
    pub fn new_with_control(
        status_sink: Arc<dyn StatusSink>,
        profiles: Arc<ProfileRegistry>,
        tracker: Arc<SessionTracker>,
        control: Arc<dyn ControlChannel>,
    ) -> Self {
        let sessions = Arc::new(RwLock::new(HashMap::new()));
        let turns = Arc::new(TurnObservations::new());
        let inputs_pending = Arc::new(InputsPendingTable::new());
        let pending_launches = Arc::new(PendingTable::default());

        let deps = ReaperDeps {
            sessions: sessions.clone(),
            profiles: profiles.clone(),
            status_sink: status_sink.clone(),
            control: control.clone(),
            pending: pending_launches.clone(),
        };
        let (reaper_tx, reaper_handle) = reaper::spawn_reaper(deps);

        Self {
            pending_launches,
            preparing: OnceLock::new(),
            pending_rescan: preparing::PENDING_RESCAN,
            sessions,
            status_sink,
            profiles,
            tracker,
            shutting_down: Arc::new(AtomicBool::new(false)),
            reaper_tx,
            reaper_handle: Some(reaper_handle),
            control,
            spawning: Arc::new(Mutex::new(HashMap::new())),
            name_allocation: Arc::new(Mutex::new(())),
            turns,
            inputs_pending,
            launch: LaunchPorts::noop(),
            harnesses: Arc::new(NativeHarnesses),
            runtime: Arc::new(NoRuntime),
            attach: Arc::new(acp_launch::NoAttachWatch),
            #[cfg(test)]
            pending_points: Mutex::new(None),
            early_exit_window: EARLY_EXIT_WINDOW,
            pending_notices: Mutex::new(HashMap::new()),
            #[cfg(test)]
            spec_probe: Mutex::new(None),
        }
    }

    /// Swaps the launch-material ports — call before sharing (`Arc`).
    // ADR-0334
    pub fn with_launch_ports(mut self, launch: LaunchPorts) -> Self {
        self.launch = launch;
        self
    }

    /// Swaps the harness registry port — call before sharing (`Arc`).
    // ADR-0441
    pub fn with_harnesses(mut self, harnesses: Arc<dyn HarnessLookup>) -> Self {
        self.harnesses = harnesses;
        self
    }

    /// Swaps the runtime-store port — call before sharing (`Arc`).
    // ADR-0475 decision 2
    pub fn with_runtime(mut self, runtime: Arc<dyn AdapterRuntime>) -> Self {
        self.runtime = runtime;
        self
    }

    /// Swaps the MCP attach watch every ACP link reads — call before sharing (`Arc`).
    // ADR-0475 decision 7
    pub fn with_attach_watch(mut self, attach: Arc<dyn McpAttachWatch>) -> Self {
        self.attach = attach;
        self
    }

    /// The harness registry port this manager resolves launches through.
    pub fn harnesses(&self) -> Arc<dyn HarnessLookup> {
        self.harnesses.clone()
    }

    /// Test seam — swaps the resume early-exit window (the branch without a link watch only); call before sharing (`Arc`).
    /// Production callers must not use it: [`crate::types::LAUNCH_REPLY_BOUND_SECS`] sums [`EARLY_EXIT_WINDOW`] (ADR-0360).
    // ADR-0172
    // ADR-0360
    #[doc(hidden)]
    pub fn with_early_exit_window(mut self, window: Duration) -> Self {
        self.early_exit_window = window;
        self
    }

    pub fn turns(&self) -> Arc<TurnObservations> {
        self.turns.clone()
    }

    pub fn inputs_pending(&self) -> Arc<InputsPendingTable> {
        self.inputs_pending.clone()
    }

    /// The current state of the agent roster store (the profile file).
    // ADR-0291 R17 (D6)
    pub fn agents_store_status(&self) -> StoreStatus {
        self.profiles.store_status()
    }

    /// "Preset attached to new agents" — every creation path applies it before registration
    /// ([`crate::profile::NewAgentPreset::apply_to`]).
    // ADR-0490
    pub fn new_agent_preset(&self) -> crate::profile::NewAgentPreset {
        self.profiles.new_agent_preset()
    }

    /// Whether the default preset is there for a new agent's Default slot — the launch-material source's judgement
    /// ([`crate::launch::LaunchKitSource::default_preset_present`]).
    // ADR-0520 decision 6
    pub fn default_preset_present(&self) -> bool {
        self.launch.kits.default_preset_present()
    }

    /// Sets "Preset attached to new agents" — a change with a caller (committed only if the save succeeds).
    // ADR-0490
    pub fn try_set_new_agent_preset(
        &self,
        next: crate::profile::NewAgentPreset,
    ) -> Result<(), crate::profile::StoreError> {
        self.profiles.try_set_new_agent_preset(next)
    }

    /// [`AgentManager::try_set_new_agent_preset`] only while `still` answers `true`, asked inside the registry lock —
    /// `Ok(None)` = it did not hold and nothing changed (`agent.setNewAgentPreset` compares the library's change number
    /// its judgement was made at — ADR-0400 decision 18); `Ok(Some(changed))` as
    /// [`ProfileRegistry::try_set_new_agent_preset_if`].
    // ADR-0490
    pub fn try_set_new_agent_preset_if(
        &self,
        next: crate::profile::NewAgentPreset,
        still: &dyn Fn() -> bool,
    ) -> Result<Option<bool>, crate::profile::StoreError> {
        self.profiles.try_set_new_agent_preset_if(next, still)
    }

    // ★No mail-eligibility query verb here (do not revert)★: consumers read `AgentInfo::reads_messages` of the list snapshot; an ask-back verb by id
    //   would revive TOCTOU and per-session locks. The source is the value the session received from the backend at spawn
    //   (`AgentSession::reads_messages`), **not the profile** — `DeleteProfile` does not kill a live session, so the profile axis fails open
    //   (that hole put a shell back on the list).

    // ── Roster — the single entry ────────────────────────────────────────────

    /// **The only place** building "all agents + each one alive/asleep" (ADR-0119 decision 2).
    ///
    /// ★One snapshot★: the roster and the live session id set come from **the same single `list_agents()` sheet** — two takes would let a
    /// spawn/exit/deletion slip in and two recipients of one send see different worlds (ADR-0111 decision 2).
    /// ★Asleep = the difference on **the id axis**★ (a profile's session launches with its profile id); subtracting by name would let one live
    /// same-name entry hide another asleep profile (sealed by the `messaging_host` tests). ★Asleep names are not folded★ (same-name decision axis).
    /// ★Live and asleep name sources **differ** (do not merge)★: live = `AgentInfo.name` from `list_agents()` (`resolve_canonical_name`, based on
    /// `session.cwd` — the launch's working folder, canonical when the canonicalize answered), asleep = `AgentProfile::canonical_name_when_live()` (raw `profile.cwd` + normalization) — merging
    /// changes the parking key behavior.
    /// ★fs access only for asleep profiles without an override★: do not defeat the `canonical_name_when_live()` shortcut (0 syscalls when
    /// `display_name` is non-blank) — this is the send critical path and a dead network share blocks one canonicalize for tens of seconds.
    /// ★Lock discipline (ADR-0006 · ADR-0071)★: `sessions` (RwLock) and the profile map (Mutex) are independent — `list_agents()` clones the Arcs
    /// and releases, then `profiles.list()` takes the profile lock, **sequential, not nested** (one lock would let profile saves block the
    /// envelope injection path — ADR-0119). ★Not atomic, not to be made atomic★: the residue between the two lookups was accepted by ADR-0116
    /// (bounded by a 24h TTL).
    /// ★Pending rows are read first, then the sessions, then the profiles — three lookups, none nested★: a session wins over a
    ///   pending row of the same id (`list_agents`'s rule), so the hand-over moment shows one entry.
    // ADR-0119
    // ADR-0475
    pub fn roster(&self) -> Vec<RosterEntry> {
        let mut pending: HashMap<AgentId, AgentInfo> = self
            .pending_launches
            .rows(&self.profiles)
            .into_iter()
            .map(|row| (row.id, row))
            .collect();
        // ★The profile snapshot is **one sheet**; live entries' names and hierarchy come from it too (load-bearing)★ — taken separately, a rename +
        //   hierarchy move committed in between would put a combination that never existed (old name + new parent) in one row. The sessions↔profiles
        //   non-atomicity remains (ADR-0116); what is closed is profile↔profile. Side effect: no per-session `profiles.get` clone on the mail-send
        //   critical path (ADR-0119 · messaging_host `addressing_sources`).
        let sessions: Vec<Arc<AgentSession>> = {
            let guard = self.sessions.read().expect("sessions poisoned");
            guard.values().cloned().collect()
        };
        // ADR-0485: the presented sheet — a parent this build cannot show reads as none.
        let mut profiles: HashMap<AgentId, AgentProfile> = self
            .profiles
            .list_presented()
            .into_iter()
            .map(|p| (p.id, p))
            .collect();
        let mut live_ids: HashSet<AgentId> = HashSet::with_capacity(sessions.len());
        let mut entries: Vec<RosterEntry> = Vec::with_capacity(sessions.len() + profiles.len());
        for session in &sessions {
            let info = self.agent_info_with(
                session,
                profiles
                    .get(&session.id)
                    .and_then(|p| p.display_name.as_deref()),
            );
            // A corpse (terminal) stays in the map until reaped — split by state, not existence (the ADR-0116 predicate). ★The profile is left in the map★: the corpse's profile must come up as an **asleep**
            //   entry in the loop below.
            if !info.status.is_live() {
                continue;
            }
            live_ids.insert(info.id);
            entries.push(RosterEntry {
                id: info.id,
                canonical_name: info.name.clone(),
                cwd: info.cwd.clone(),
                parent: profiles.get(&info.id).and_then(|p| p.parent_id),
                live: Some(info),
                pending: None,
                failure: None,
            });
        }
        for (_, p) in profiles.drain() {
            if live_ids.contains(&p.id) {
                continue;
            }
            let pending = pending.remove(&p.id);
            entries.push(RosterEntry {
                id: p.id,
                canonical_name: p.canonical_name_when_live(),
                failure: if pending.is_none() {
                    p.last_failure_reason.clone()
                } else {
                    None
                },
                pending,
                // It is an owned value, so it is **moved** — if valid UTF-8 the buffer is reused, otherwise a lossy copy only then.
                cwd: p
                    .cwd
                    .into_os_string()
                    .into_string()
                    .unwrap_or_else(|os| os.to_string_lossy().to_string()),
                parent: p.parent_id,
                live: None,
            });
        }
        entries
    }

    pub fn agent_snapshot(&self, id: AgentId) -> Option<AgentProfile> {
        self.profiles.get(id)
    }

    /// The wire `ProfileList` still carries the profile type as is, so the data crosses the boundary, but the registry
    /// handle does not. ★An outbound view★ — the registry's presented list, so it is not for writing back.
    // ADR-0485
    pub fn agent_snapshots(&self) -> Vec<AgentProfile> {
        self.profiles.list_presented()
    }

    pub fn agent_backend_session_id(&self, id: AgentId) -> Option<SessionId> {
        self.profiles.get(id).and_then(|p| p.backend_session_id)
    }

    /// Agent deletion (tree "delete") — a change with a caller: a save `Err` does not delete ([`PtyError::Store`]); a missing id also attempts a save, so in a refusal state it is `Err`.
    ///
    /// ★Three steps around the pending lock — the commit boundary it shares with a pending launch's publication★: ① mark the id,
    ///   ② save the removal outside any pending section, ③ on a saved removal drop the mark and the pending launch (a waiting one is
    ///   removed, an opening one is cancelled), on a refused save drop the mark only. `profiles.try_remove` commits in memory only
    ///   after its save, so the profile check alone cannot see a delete that is still saving; the mark makes a publication between
    ///   ① and ③ back off — a pending launch to waiting, an ordinary one to an error — instead of putting a session on a profile
    ///   being deleted.
    /// A deletion also drops the agent's unacknowledged notice set — there is no profile left to record it on.
    // ADR-0291 R17 (E4)
    // ADR-0475
    // ADR-0491
    pub fn try_delete_agent(&self, id: AgentId) -> Result<(), PtyError> {
        self.mark_pending_delete(id);
        #[cfg(test)]
        self.pending_point(preparing::PendingPoint::DeleteMarked);
        let saved = self.profiles.try_remove(id);
        #[cfg(test)]
        self.pending_point(preparing::PendingPoint::DeleteSaved);
        self.finish_pending_delete(id, saved.is_ok());
        saved.map_err(PtyError::Store)?;
        // The profile goes before this lock is taken: `deliver_notices` inserts a token only while the profile exists,
        //   under this lock, so a launch finishing around the delete leaves no token behind.
        sync::lock(&self.pending_notices).remove(&id);
        Ok(())
    }

    /// Tree hierarchy move (set/clear parent) — a change with a caller: a save `Err` leaves the hierarchy as is ([`PtyError::Store`]); a rule violation (`Ok(Reparent::Refused…)`) also attempts a save, so in a
    /// refusal state it is `Err`.
    // ADR-0291 R17 (E4)
    // ADR-0485
    pub fn try_reparent_agent(
        &self,
        child_id: AgentId,
        parent_id: Option<AgentId>,
    ) -> Result<crate::profile::Reparent, PtyError> {
        self.profiles
            .try_reparent(child_id, parent_id)
            .map_err(PtyError::Store)
    }

    /// Toggles the boot auto-restore target — a change with a caller: a save `Err` leaves it as is ([`PtyError::Store`]); a missing id (`Ok(false)`) also attempts a save.
    // ADR-0291 R17 (E4)
    pub fn try_set_agent_auto_restore(
        &self,
        id: AgentId,
        auto_restore: bool,
    ) -> Result<bool, PtyError> {
        self.profiles
            .try_update_with(id, |p| p.auto_restore = auto_restore)
            .map_err(PtyError::Store)
    }

    /// ★Harness-only roster injection seam (ADR-0012, same gate shape as `insert_test_session`)★ — plants a profile **bypassing** name uniqueness
    /// (ADR-0120), for tests reproducing states uniqueness forbids. Not compiled into production (feature OFF) — a production call would
    /// silently break uniqueness.
    #[cfg(feature = "test-harness")]
    #[doc(hidden)]
    pub fn seed_agent_bypassing_uniqueness(&self, profile: AgentProfile) {
        self.profiles.upsert(profile);
    }

    // ── Subscribe/IO ────────────────────────────────────────────────────────

    pub fn subscribe(
        &self,
        agent_id: AgentId,
        sink: Arc<dyn OutputSink>,
    ) -> Result<SinkId, PtyError> {
        let session = self.get_session(agent_id)?;
        Ok(session.subscribe(sink))
    }

    /// `requested_epoch` = the incarnation marker the subscriber last saw; the session compares it with its own.
    /// ★One session lookup — do not add a second★: the response's incarnation marker, resume marker and replay must come from the same session.
    ///
    /// ## ★Contract: `Err` ⟹ `on_ready` is never called (load-bearing — breaking it kills output)★
    /// The only failure is **the one session lookup**, structurally *before* `on_ready`. The daemon turns `Err` into `AgentEvent::SubscribeFailed`, advertising "neither
    /// `SubscribeAck` (= `on_ready`) nor `ReplayComplete` follows", and the client (src-tauri) releases its single-flight slot **immediately**. A failure branch added
    /// *after* `on_ready` would send refusal and Ack together and a late Ack/Complete would arrive over the released slot, attaching **a success marker to a generation
    /// where the replay did not run** (gen fence collapse). A new failure branch goes before `on_ready`, or fix the refusal notice contract together. Regression net =
    /// `subscribe_from_err_never_invokes_on_ready`.
    // ADR-0226
    pub fn subscribe_from(
        &self,
        agent_id: AgentId,
        sink: Arc<dyn OutputSink>,
        after_seq: Option<u64>,
        requested_epoch: Option<u32>,
        on_ready: impl FnOnce(&SubscribeReply),
    ) -> Result<SubscribeReply, PtyError> {
        let session = self.get_session(agent_id)?;
        Ok(session.subscribe_from(sink, after_seq, requested_epoch, on_ready))
    }

    pub fn unsubscribe(&self, agent_id: AgentId, sink_id: SinkId) -> Result<(), PtyError> {
        let session = self.get_session(agent_id)?;
        session.unsubscribe(sink_id);
        Ok(())
    }

    /// Keystroke and turn writes carrying the origin — human input (WS `WriteStdin`) is `User`, non-human callers `Mail`. ★The `*_observed` verbs take no origin — all `Mail`★ (the mail delivery path).
    // ADR-0231
    pub fn write_stdin(
        &self,
        agent_id: AgentId,
        data: &[u8],
        origin: InputOrigin,
    ) -> Result<(), PtyError> {
        self.input_session(agent_id)?
            .write_input_from(data, origin)
            .map(|_| ())
    }

    pub fn write_stdin_observed(
        &self,
        agent_id: AgentId,
        data: &[u8],
    ) -> Result<crate::types::WriteOutcome, PtyError> {
        self.input_session(agent_id)?.write_input_observed(data)
    }

    /// The session input goes to — an agent whose launch waits for its runtime adapter refuses it with that reason (there is no
    ///   session to hold it), any other absence is `NotFound`.
    // ADR-0475
    fn input_session(&self, agent_id: AgentId) -> Result<Arc<AgentSession>, PtyError> {
        self.get_session(agent_id).map_err(|e| {
            if self.pending_row(agent_id).is_some() {
                PtyError::Unsupported(preparing::PREPARING_INPUT_REFUSAL.to_owned())
            } else {
                e
            }
        })
    }

    /// The mail delivery verb: one completed message = one turn, for the one incarnation the caller asked about. If the backend requires submit bytes (terminal) they go out
    /// again as a separate write after the body (`AgentSession::submit_input_observed`); keystrokes, where a person types Enter, go through `write_stdin`.
    /// ★Another incarnation gets nothing (`Replaced`)★: it can be starting, and then the text stands in its input box and the Enter answers whatever question is open.
    /// ★Comparison and write use the same session★: `input_session` clones the `Arc<AgentSession>` and releases the map (ADR-0006), and `AgentSession.epoch` is immutable, so
    /// text, pause and Enter go to exactly the session that was compared, also when the agent restarts in between.
    /// The address of a letter stays the agent (ADR-0111): the caller queues a refused one again and asks about the new incarnation.
    // ADR-0111
    // ADR-0590
    pub fn submit_stdin_observed_if_epoch(
        &self,
        agent_id: AgentId,
        expected_epoch: u32,
        data: &[u8],
    ) -> Result<SubmitOutcome, PtyError> {
        let session = self.input_session(agent_id)?;
        if session.epoch != expected_epoch {
            return Ok(SubmitOutcome::Replaced {
                epoch: session.epoch,
            });
        }
        session
            .submit_input_observed(data)
            .map(SubmitOutcome::Submitted)
    }

    /// The agent of this incarnation called a tool of ours, which its model does only in a turn: its program has passed its start even if its output never said so. Does nothing for
    /// another incarnation, or one that is not starting. Non-blocking: the sessions lock, released, then the turn table's.
    // ADR-0006
    // ADR-0590
    pub fn input_ready(&self, agent_id: AgentId, epoch: u32) {
        if let Ok(session) = self.get_session(agent_id) {
            if session.epoch == epoch {
                session.input_ready();
            }
        }
    }

    /// ★Incarnation-conditional write★ — writes only when `expected_epoch` equals the epoch of the session the AgentId points at **now**; otherwise it touches nothing and
    /// returns `Err`. ★It sends no submit bytes★: mail goes through [`Self::submit_stdin_observed_if_epoch`].
    ///
    /// ★Why (check-then-write TOCTOU — load-bearing)★: deciding the recipient by `(id, epoch)` then calling `write_stdin_observed(id, ..)` lets a restart in between land the
    /// write on **the new incarnation**; the window closes only by pulling the decision into **the same unit as the write**.
    /// ★★No consumers★★: the only caller was the daemon messaging group broadcast ("only to the incarnation alive at sending"), abolished by ADR-0111 decision 6 — mail is
    /// addressed to the agent. A rule that drops mail for a new incarnation needs that decision reopened (a v2 personal mail option, spec §8).
    /// ★Why it really closes the window (ADR-0006)★: `get_session` clones the `Arc<AgentSession>` and **releases**; comparison and write use **the same Arc** and
    /// `AgentSession.epoch` is immutable, so `Ok` means "wrote to exactly the session with epoch == expected".
    /// ★Mismatch = `PtyError::Unsupported` (no dedicated variant)★: the caller only needs "could not be performed **on this target now**, nothing written"; the message carries
    /// requested/current epoch; a new variant would widen every caller's match.
    // ADR-0088
    // ADR-0111
    pub fn write_stdin_observed_if_epoch(
        &self,
        agent_id: AgentId,
        expected_epoch: u32,
        data: &[u8],
    ) -> Result<crate::types::WriteOutcome, PtyError> {
        let session = self.get_session(agent_id)?;
        // ★Zero side-effect guarantee★: a mismatch leaves **before** touching the transport, so the caller can settle this `Err` as "not sent" (reparking and skip decisions rely on it).
        if session.epoch != expected_epoch {
            return Err(PtyError::Unsupported(format!(
                "epoch mismatch: agent {agent_id} is now at epoch {}, caller required {expected_epoch} — nothing was written",
                session.epoch
            )));
        }
        session.write_input_observed(data)
    }

    /// The waiting list of the live incarnation — the bus `agent.listQueuedInputs` and the WS list query carry this value. `Err(NotFound)` = no live session (an asleep agent holds
    /// no list). ★Locks do not overlap★: registry (snapshot) → release → link (acceptance unknown) → turn observation table, one at a time.
    // ADR-0006
    // ADR-0231
    pub fn list_queued_inputs(&self, agent_id: AgentId) -> Result<QueuedListing, PtyError> {
        let session = self.get_session(agent_id)?;
        let (rows, as_of_seq) = session.list_queued_inputs();
        let stopped_after_error = self
            .turns
            .get(agent_id, session.epoch)
            .is_some_and(|observed| observed.last_end_failed);
        Ok(QueuedListing {
            rows,
            as_of_seq,
            epoch: session.epoch,
            stopped_after_error,
        })
    }

    /// Cancels one queued input of the live incarnation (outcome translation in `AgentSession::cancel_queued_input`). `NotFound` = no live session (an asleep agent has nothing to cancel).
    // ADR-0231
    pub fn cancel_queued_input(
        &self,
        agent_id: AgentId,
        input_id: &str,
    ) -> Result<CancelOutcome, CancelError> {
        self.get_session(agent_id)
            .map_err(|_| CancelError::NotFound)?
            .cancel_queued_input(input_id)
    }

    /// ★Harness-only session injection seam (ADR-0088 / ADR-0012)★ — registers a pre-assembled `AgentSession` (incl. a test transport) in the sessions map, to drive delivery-boundary
    /// observation tests **without binaries** (no PTY / claude), and this crate's own tests of a stop over a real ACP link. Gated by `test` and the `test-harness` feature, turned on only in the daemon's `[dev-dependencies]`; it must not compile into
    /// production (an arbitrary session bypasses spawn reservation, profile+epoch coordination, token issuing, pump/reaper wiring and tracker lifetime). Only `spawn_session` is the
    /// regular registration point.
    ///
    /// ★Invariants★: (a) no reaper — no pump, no finish hook, no `ReapMsg`; it stays in the map until the manager Drop (`kill_agent` does not remove it either; tests use a fresh manager).
    /// (b) ADR-0006 — takes the sessions write lock, inserts, releases, takes no internal lock. (c) profiles untouched (no auto_restore flip or persist). Reinjecting the same id replaces it.
    #[cfg(any(test, feature = "test-harness"))]
    #[doc(hidden)]
    pub fn insert_test_session(&self, session: Arc<AgentSession>) {
        self.sessions
            .write()
            .expect("sessions poisoned")
            .insert(session.id, session);
    }

    /// ★Harness only★ — the pair of `insert_test_session`: builds an `OutputCore` **connected to this manager's notification path and turn observation table** (spawn_session's wiring).
    /// ★Why★: an `OutputCore::new` session's emits would not reach the manager's table, making gate/doorbell wiring tests "pass because there is no observation"; tests needing none skip it.
    /// ★The waiting-list table is registered here (the turn observation table is not)★ — the observation table accepts unregistered writes, the waiting-list table drops them; unregistered,
    /// this core's list would never be visible to the manager's mail busy.
    #[cfg(feature = "test-harness")]
    #[doc(hidden)]
    pub fn wired_test_core(
        &self,
        id: AgentId,
        epoch: u32,
        classify: crate::backend::TurnClassifier,
    ) -> Arc<OutputCore> {
        self.inputs_pending.register(id, epoch);
        Arc::new(
            OutputCore::new(
                id,
                epoch,
                self.status_sink.clone(),
                TurnWiring::new(self.turns.clone(), classify),
            )
            .with_queued(QueuedWiring {
                registry: Arc::new(QueuedInputs::new()),
                pending: self.inputs_pending.clone(),
            }),
        )
    }

    /// `true` = the size is another one now ([`AgentSession::resize`]).
    pub fn resize(&self, agent_id: AgentId, cols: u16, rows: u16) -> Result<bool, PtyError> {
        self.get_session(agent_id)?.resize(cols, rows)
    }

    pub fn interrupt(&self, agent_id: AgentId) -> Result<(), PtyError> {
        self.get_session(agent_id)?.interrupt()
    }

    // ── kill (LLD §6 absolute order) ───────────────────────────────────────────────

    /// Agent termination (delegated to the ADR-0019 reaper). **No map removal, disposition or notification here** — the reaper singly consumes the pump's ReapMsg, so the session may remain in the map right
    /// after return; a caller asserting "gone" must poll (headless tests do).
    /// No condition: whatever stands for the agent is stopped ([`Self::stop_agent`]).
    pub fn kill_agent(&self, agent_id: AgentId) -> Result<(), PtyError> {
        self.stop_agent(agent_id, StopCondition::default())
            .map(|_| ())
    }

    /// Ends this one incarnation, in the order of ADR-0001.
    fn kill_session(&self, session: &AgentSession) {
        let agent_id = session.id;
        // ★The retreat notice is the first step — before the permission revoke · intent · `Exiting` · `session.kill`★: it narrows the window where the link's background work overlaps the termination. It collects no
        //   resources, so the ADR-0001 causality is unchanged; the roster lock was released by `get_session` (ADR-0006).
        session.begin_retire();
        let epoch = session.epoch;

        // 0. ★Discard the control channel token immediately — **before** the blocking kill (FIX 4)★: after `session.kill` (up to a 5s join) the dying agent's token would stay valid for that window
        //    and it could issue commands (TOCTOU). No lock held (registry is a leaf lock, §10 · ADR-0006); revoke is idempotent, so overlap with the reaper's terminal revoke is harmless (backstop).
        // ★Launch materials are not reclaimed next to this★ — the still-living child is using the volatile folder (instructions · junctions). The
        //   reaper that removed the session from the roster reclaims them (always one owner).
        // ADR-0086
        // TRD S25 §5-2 4 (c2) ④
        self.control.revoke(agent_id, epoch);

        session.set_intent(TerminationIntent::UserKill);

        let _ = session.enter_exiting();

        // 1~6. ★The revoke placement does not touch this causality (ADR-0001)★ — it touches only registry/files, not the shutdown chain, so it neither blocks nor reorders the kill; a join timeout just proceeds.
        session.kill(Duration::from_secs(5));

        // 7. Release session tracking (S9 — prevents zombie watcher entries). The reaper does not know the tracker.
        self.tracker.unwatch(agent_id);
    }

    // ── Lookup/termination ─────────────────────────────────────────────────────────────

    /// Sessions ∪ pending rows, one row per agent: the pending table is read first and the sessions second, never nested, and a session
    ///   wins over a pending row with the same id ([`one_row_per_agent`]). The reaper builds the same list (`reaper::list_agents`).
    // ADR-0475
    pub fn list_agents(&self) -> Vec<AgentInfo> {
        let pending = self.pending_launches.rows(&self.profiles);
        let sessions: Vec<Arc<AgentSession>> = {
            let guard = self.sessions.read().expect("sessions poisoned");
            guard.values().cloned().collect()
        };
        one_row_per_agent(
            pending,
            sessions.iter().map(|s| self.agent_info(s)).collect(),
        )
    }

    pub fn get_snapshot(&self, agent_id: AgentId) -> Result<Vec<OutputChunk>, PtyError> {
        let session = self.get_session(agent_id)?;
        Ok(session.snapshot())
    }

    /// A lightweight sibling looking only at the epoch (no full `list_agents` / AgentInfo assembly under the profiles lock). ★No production caller★ — the subscription response marker comes from the
    /// `subscribe_from` reply (ADR-0226); the remaining consumer is the daemon integration test (`tests/ws_e2e.rs`).
    pub fn agent_epoch(&self, agent_id: AgentId) -> Option<u32> {
        self.sessions
            .read()
            .expect("sessions poisoned")
            .get(&agent_id)
            .map(|s| s.epoch)
    }

    pub fn shutdown_all(&self) {
        // ★ADR-0019★: set shutting_down **before** each kill — later, a session exiting in the gap would snapshot shutting_down=false in its finish hook and get KeepDisableAutoRestore
        //   (dropped from boot restore). Set first, every later finish snapshots true → the reaper does KeepAsIs.
        self.shutting_down.store(true, Ordering::SeqCst);

        // S9: stop the session tracking thread first (so polling does not touch sessions being cleaned up).
        self.tracker.stop();

        // ADR-0475: after the flag, before the sessions are enumerated — waiting launches are dropped (`auto_restore` untouched, so they
        //   are restored next start) and an opening one is left to its opener, which sees the flag in its settlement; a publication
        //   that took the pending lock first — an ordinary launch's too — is in the sessions map below and is stopped with the rest.
        self.drop_waiting_launches();

        let ids: Vec<AgentId> = {
            let guard = self.sessions.read().expect("sessions poisoned");
            guard.keys().copied().collect()
        };
        std::thread::scope(|s| {
            for id in ids {
                s.spawn(move || {
                    let _ = self.kill_agent(id);
                });
            }
        });
    }

    // ── Internal helpers ─────────────────────────────────────────────

    /// §10 rule 1 — releases the read lock immediately and returns an Arc clone (the caller continues without holding the lock).
    fn get_session(&self, agent_id: AgentId) -> Result<Arc<AgentSession>, PtyError> {
        self.sessions
            .read()
            .expect("sessions poisoned")
            .get(&agent_id)
            .cloned()
            .ok_or(PtyError::NotFound(agent_id))
    }

    /// Used by `activate_profile` for the live session's info after a resume succeeds — `resume_no_fallback` returns only `RestoreOutcome`, so it looks up again by id.
    fn agent_info_by_id(&self, id: AgentId) -> Result<AgentInfo, PtyError> {
        let session = self.get_session(id)?;
        Ok(self.agent_info(&session))
    }

    /// The single source for callers not needing the whole AgentInfo (e.g. the envelope sender) to get a name **byte-identical to agent_info** — the session.cwd-based resolve lives here once.
    pub fn canonical_name(&self, id: AgentId) -> Option<String> {
        let session = self.get_session(id).ok()?;
        Some(self.resolve_canonical_name(&session))
    }

    /// The shared core of agent_info · canonical_name — one place for name derivation so it does not diverge from reaper/ingress/cli.
    ///
    /// ADR-0101 (WYSIWYA): AgentInfo.name is "the name a person sees in the tree"; routing (resolve_recipient) · roster · envelope sender · frontend tree must use **the same string**.
    /// ★The cwd source is session.cwd, not profile.cwd★: the frontend tree draws `display_name ?? basename(AgentInfo.cwd)`
    ///   and AgentInfo.cwd = session.cwd (the launch's working folder). profile.cwd may be raw (`.` · `..` · a link), so
    ///   deriving from it would split the basename and the tree label would differ from the routing address. So the
    ///   name derives from **the same value** (session.cwd).
    // ADR-0101
    fn resolve_canonical_name(&self, session: &Arc<AgentSession>) -> String {
        let cwd = session.cwd.to_string_lossy();
        // get() takes the profiles lock, clones and releases — this function is called without the sessions lock held, so the two are never held together (§10 lock order).
        let display_name = self.profiles.get(session.id).and_then(|p| p.display_name);
        crate::name::canonical_name_or_id_fallback(display_name.as_deref(), &cwd, session.id)
    }

    /// Called only without holding the sessions lock.
    fn agent_info(&self, session: &Arc<AgentSession>) -> AgentInfo {
        // get() takes the profiles lock, clones and releases — called without the sessions lock held, so the two are never held together (§10 lock order).
        let display_name = self.profiles.get(session.id).and_then(|p| p.display_name);
        self.agent_info_with(session, display_name.as_deref())
    }

    /// The **display-name-injected form** of `agent_info` — lets a caller already holding the profile snapshot (`roster`) skip a per-session profile fetch. The derivation rule exists only here
    /// (`canonical_name_or_id_fallback`, as `resolve_canonical_name`).
    fn agent_info_with(
        &self,
        session: &Arc<AgentSession>,
        display_name: Option<&str>,
    ) -> AgentInfo {
        let cwd = session.cwd.to_string_lossy().to_string();
        let name = crate::name::canonical_name_or_id_fallback(display_name, &cwd, session.id);
        AgentInfo {
            id: session.id,
            name,
            cwd,
            status: session.status(),
            cols: session.cols.load(Ordering::Relaxed),
            rows: session.rows.load(Ordering::Relaxed),
            epoch: session.epoch,
            capabilities: session.capabilities(),
            // Drawn from the same session Arc — so consumers do not have to ask back later (that field's doc).
            reads_messages: session.reads_messages(),
        }
    }
}

impl Drop for AgentManager {
    /// ★Why an explicit Stop★: dropping reaper_tx closes the channel, but the sessions' finish hook closures hold reaper_tx clones, so recv may not end at once. A send failure (reaper already ended) is ignored.
    fn drop(&mut self) {
        let _ = self.reaper_tx.send(ReaperCmd::Stop);
        if let Some(handle) = self.reaper_handle.take() {
            let _ = handle.join();
        }
    }
}

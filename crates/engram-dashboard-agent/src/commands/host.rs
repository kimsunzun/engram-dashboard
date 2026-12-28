use crate::backend::CallCtx;
use crate::launch::Notice;
use crate::manager::{
    Activated, AgentManager, LaunchOrigin, NotStarted, NoticeDelivery, RenameOutcome,
    WorkspaceRefusal, WorkspaceSet,
};
use crate::profile::{AgentProfile, NewAgentPreset, Reparent, SpawnMode, StoreError, StoreStatus};
use crate::queued_input::QueuedListing;
use crate::types::{AgentId, AgentStatus, CancelError, CancelOutcome, PtyError};

/// One roster row — only what this table sees from the manager. `live` = `Some(status)` means a session is attached, or the agent's
/// launch is preparing ([`AgentStatus::Preparing`]) (liveness = [`AgentStatus::is_live`] alone, ADR-0116).
pub struct AgentRosterRow {
    pub id: AgentId,
    pub canonical_name: String,
    pub cwd: String,
    pub parent: Option<AgentId>,
    pub live: Option<AgentStatus>,
    /// The reason of an asleep agent's last failure, when its record has one (`AgentProfile::last_failure_reason`).
    // ADR-0475
    pub failed: Option<String>,
}

/// The result of a start — the fields this table reads.
pub struct StartedAgent {
    pub id: AgentId,
    pub name: String,
    pub status: AgentStatus,
    /// The launch notices for the reply — [`crate::manager::Activated::notices`].
    pub notices: Vec<Notice>,
}

impl From<Activated> for StartedAgent {
    fn from(Activated { info, notices, .. }: Activated) -> Self {
        Self {
            id: info.id,
            name: info.name,
            status: info.status,
            notices,
        }
    }
}

/// **Everything** the `agent.*` handlers have the manager do.
///
/// ★Why a trait★: taking `AgentManager` as is would drag in a real PTY process to assert one handler — a violation of ADR-0012 「cut external dependencies with a seam」 (form rule T-1). With this seam the whole table is verified with a fake manager.
/// ★Implementations only translate★: the verb rules (target resolution · mode derivation · outcome translation) are held **by the handlers**; rules in implementations would make real and fake run different rules and the harness guard nothing.
// ADR-0155
// ADR-0012
pub trait AgentCommandHost: Send + Sync {
    fn roster(&self) -> Vec<AgentRosterRow>;
    /// The current state of the roster store (the profile file) — `agent.list` spreads it into [`RosterStoreRow`](super::RosterStoreRow).
    // ADR-0291 R17 (D6)
    fn store_status(&self) -> StoreStatus;
    /// "Preset attached to new agents" as the roster holds it.
    // ADR-0490
    fn new_agent_preset(&self) -> NewAgentPreset;
    /// Whether the default preset is there for a new agent's Default slot
    /// ([`crate::launch::LaunchKitSource::default_preset_present`]) — what a creation applying the setting hands
    /// [`NewAgentPreset::apply_to`].
    // ADR-0520 decision 6
    fn default_preset_present(&self) -> bool;
    /// Sets "Preset attached to new agents" while `still`, asked inside the registry lock just before the write, answers
    /// `true` — `Ok(None)` = it answered `false` and nothing changed; `Ok(Some(changed))` = it held, and whether the value
    /// changed ([`AgentManager::try_set_new_agent_preset_if`]). A change with a caller: a store refusal leaves it as it
    /// was.
    // ADR-0400 decision 18
    // ADR-0490
    fn set_new_agent_preset(
        &self,
        next: NewAgentPreset,
        still: &dyn Fn() -> bool,
    ) -> Result<Option<bool>, StoreError>;
    fn agent_snapshot(&self, id: AgentId) -> Option<AgentProfile>;
    /// ★The roster-changing methods (`create_agent` · `rename_agent` · `reparent_agent` · `create_and_activate` ·
    ///   `duplicate_agent` · `set_workspace`) are changes with a caller★ — if the store refuses the change the roster
    ///   stays as it was and the answer is [`PtyError::Store`] (`set_workspace`: [`WorkspaceRefusal::Store`]) (the
    ///   manager's `try_` variants · ADR-0291 R17). `create_and_activate` is partial: a refused add gives `created:
    ///   false`; a failure after the add gives `created: true` and the row stays.
    fn create_agent(&self, profile: AgentProfile) -> Result<AgentProfile, PtyError>;
    /// [`AgentCommandHost::create_agent`] whose registry insert first asks `still`, inside the registry's lock, with
    /// the registry's "Preset attached to new agents" — `Ok(None)` = it answered `false` and nothing was registered;
    /// every lock is released on return ([`AgentManager::try_create_agent_if`]). `agent.new {presets}` passes the
    /// library change-number comparison (ADR-0400 decision 18), `agent.new` without them the setting comparison
    /// (ADR-0490). No default: an implementation that asks `still` outside the lock its insert takes would let a
    /// library change land between the answer and the insert.
    fn create_agent_if(
        &self,
        profile: AgentProfile,
        still: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Option<AgentProfile>, PtyError>;
    /// The handler puts the returned notices on its success reply, so the activation counts as delivering them
    /// ([`crate::manager::NoticeDelivery::Delivered`] — a start marks the set as shown for this agent).
    /// `call` = the wake's launch budget ([`crate::manager::launch_budget`]) — the same one the mode decision used.
    fn activate_profile(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
        call: &CallCtx,
    ) -> Result<StartedAgent, PtyError>;
    /// The mode a wake of this stored profile starts in — `Resume` when its harness resumes the stored session
    /// ([`AgentManager::activation_mode`]), within the wake's launch budget `call`. `Err` = its harness is unavailable; the
    /// wake fails with that reason (recorded).
    // ADR-0441
    fn activation_mode(
        &self,
        profile: &AgentProfile,
        call: &CallCtx,
    ) -> Result<SpawnMode, PtyError>;
    /// Create-and-start for a profile whose id is not in the roster ([`AgentManager::create_and_activate`]) — the
    /// host call of [`create_and_start`](super::create_and_start). `delivery` = whether the caller shows the returned notices; `origin` = who
    /// asked.
    /// `Err(NotStarted { created: true, .. })` = the agent was registered and stays asleep.
    /// The add inserts only while `still`, asked inside the registry lock with the registry's "Preset attached to new
    /// agents", answers `true` — else nothing is registered (`created: false`).
    // ADR-0348
    // ADR-0490
    fn create_and_activate(
        &self,
        profile: &AgentProfile,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
        still: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Activated, NotStarted>;
    fn rename_agent(
        &self,
        id: AgentId,
        display_name: Option<String>,
    ) -> Result<RenameOutcome, PtyError>;
    /// ★`Reparent::Refused` does not tell absence from a structural conflict★ — the handler tells them apart **by re-querying the
    /// roster** (`verb_move`). The two refusals that come from kept agents have their own values (`ProfileRegistry::try_reparent`).
    fn reparent_agent(&self, child: AgentId, parent: Option<AgentId>)
        -> Result<Reparent, PtyError>;
    /// `agent.setWorkspace` ([`AgentManager::try_set_workspace`]) — `cwd` as typed; the manager normalizes and stats it.
    // ADR-0386
    fn set_workspace(&self, id: AgentId, cwd: &str) -> Result<WorkspaceSet, WorkspaceRefusal>;
    /// `agent.duplicate` ([`AgentManager::try_duplicate_agent`]) — the registered copy. The handler checks the original's
    /// launch before calling.
    // ADR-0386
    fn duplicate_agent(&self, id: AgentId) -> Result<AgentProfile, PtyError>;
    /// `agent.noticesShown` ([`AgentManager::notices_shown`]) — `true` = the record changed.
    // ADR-0491
    fn notices_shown(&self, id: AgentId, token: &str) -> bool;
    /// The waiting list of the live incarnation. `None` = no live session.
    // ADR-0231
    fn list_queued_inputs(&self, id: AgentId) -> Option<QueuedListing>;
    /// Cancels one queued input of the live incarnation. `CancelError::NotFound` if there is no live session.
    // ADR-0231
    fn cancel_queued_input(
        &self,
        id: AgentId,
        input_id: &str,
    ) -> Result<CancelOutcome, CancelError>;
    /// Interrupts the running turn of the live incarnation. `PtyError::NotFound` if no live session · `PtyError::Unsupported` if no turn to interrupt or the link cannot interrupt.
    // ADR-0237
    fn interrupt_agent(&self, id: AgentId) -> Result<(), PtyError>;
}

/// The exit (port) telling attached clients the roster changed.
///
/// ★Missing, the dashboard tree **shows the old roster until an unrelated event comes**★ (silent stale). A verb that changed the roster's **composition** must call it — that differs per verb (waking does not change composition), so the handler carries it.
/// ★A port, not a dependency of the table★: the real notification is an all-connection fan-out owned by the daemon; the consumer holds a narrow trait and the assembly provides the adapter (like daemon `control::RosterBroadcast`).
/// Must be non-blocking — the fan-out only does try_send to per-connection queues.
// ADR-0155
pub trait RosterChanged: Send + Sync {
    fn roster_changed(&self);
}

impl AgentCommandHost for AgentManager {
    fn roster(&self) -> Vec<AgentRosterRow> {
        AgentManager::roster(self)
            .into_iter()
            .map(|entry| AgentRosterRow {
                id: entry.id,
                canonical_name: entry.canonical_name,
                cwd: entry.cwd,
                parent: entry.parent,
                // ADR-0475: a preparing row is not live — its status says so (`state_of`).
                live: entry.live.or(entry.pending).map(|info| info.status),
                failed: entry.failure,
            })
            .collect()
    }

    fn store_status(&self) -> StoreStatus {
        self.agents_store_status()
    }

    fn new_agent_preset(&self) -> NewAgentPreset {
        AgentManager::new_agent_preset(self)
    }

    fn default_preset_present(&self) -> bool {
        AgentManager::default_preset_present(self)
    }

    fn set_new_agent_preset(
        &self,
        next: NewAgentPreset,
        still: &dyn Fn() -> bool,
    ) -> Result<Option<bool>, StoreError> {
        AgentManager::try_set_new_agent_preset_if(self, next, still)
    }

    fn agent_snapshot(&self, id: AgentId) -> Option<AgentProfile> {
        AgentManager::agent_snapshot(self, id)
    }

    // ADR-0291 R17
    fn create_agent(&self, profile: AgentProfile) -> Result<AgentProfile, PtyError> {
        AgentManager::try_create_agent(self, profile)
    }

    // ADR-0400 decision 18
    fn create_agent_if(
        &self,
        profile: AgentProfile,
        still: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Option<AgentProfile>, PtyError> {
        AgentManager::try_create_agent_if(self, profile, still)
    }

    fn activate_profile(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
        call: &CallCtx,
    ) -> Result<StartedAgent, PtyError> {
        AgentManager::activate_profile_within(
            self,
            profile,
            mode,
            NoticeDelivery::Delivered,
            LaunchOrigin::Other,
            call,
        )
        .map(StartedAgent::from)
    }

    fn activation_mode(
        &self,
        profile: &AgentProfile,
        call: &CallCtx,
    ) -> Result<SpawnMode, PtyError> {
        AgentManager::activation_mode(self, profile, false, call)
    }

    fn create_and_activate(
        &self,
        profile: &AgentProfile,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
        still: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Activated, NotStarted> {
        AgentManager::create_and_activate(self, profile, delivery, origin, still)
    }

    fn rename_agent(
        &self,
        id: AgentId,
        display_name: Option<String>,
    ) -> Result<RenameOutcome, PtyError> {
        AgentManager::try_rename_agent(self, id, display_name)
    }

    fn reparent_agent(
        &self,
        child: AgentId,
        parent: Option<AgentId>,
    ) -> Result<Reparent, PtyError> {
        AgentManager::try_reparent_agent(self, child, parent)
    }

    fn set_workspace(&self, id: AgentId, cwd: &str) -> Result<WorkspaceSet, WorkspaceRefusal> {
        AgentManager::try_set_workspace(self, id, cwd)
    }

    fn duplicate_agent(&self, id: AgentId) -> Result<AgentProfile, PtyError> {
        AgentManager::try_duplicate_agent(self, id)
    }

    fn notices_shown(&self, id: AgentId, token: &str) -> bool {
        AgentManager::notices_shown(self, id, token)
    }

    fn list_queued_inputs(&self, id: AgentId) -> Option<QueuedListing> {
        AgentManager::list_queued_inputs(self, id).ok()
    }

    fn cancel_queued_input(
        &self,
        id: AgentId,
        input_id: &str,
    ) -> Result<CancelOutcome, CancelError> {
        AgentManager::cancel_queued_input(self, id, input_id)
    }

    fn interrupt_agent(&self, id: AgentId) -> Result<(), PtyError> {
        AgentManager::interrupt(self, id)
    }
}

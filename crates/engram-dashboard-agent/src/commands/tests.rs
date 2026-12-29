use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use engram_dashboard_command::testing::block_on;
use engram_dashboard_command::{CommandError, CommandTable, ErrorCode, RetryMode};
use serde_json::json;

use super::harness_choice::output_format;
use super::launch_reply::{launch_blocked_reason, LAUNCH_RACED_CAUSE};
use super::resolve::{not_found_message, state_of};
use super::roster_queries::RESOLVE_TARGETS_MAX;
use super::spawn::spawn_create_refusal;
use super::*;
use crate::backend::CallCtx;
use crate::harness_lookup::{HarnessListState, HarnessListing, HarnessLookup, HarnessSource};
use crate::launch::{notice_row, BlockReason, LaunchBlocked, Notice, Reason};
use crate::manager::{
    Activated, AgentManager, LaunchOrigin, NotStarted, NoticeDelivery, RenameOutcome,
    WorkspaceRefusal, WorkspaceSet,
};
use crate::persistence::PROFILES_FILE;
use crate::profile::{
    fold_harness_id, AgentLaunch, AgentOutputFormat as CoreAgentOutputFormat, AgentProfile,
    NewAgentPreset, Refusal, Reparent, SpawnMode, StoreError, StoreStatus, KEPT_CHILDREN_REFUSAL,
    KEPT_PARENT_REFUSAL,
};
use crate::queued_input::{ListedState, QueuedListing};
use crate::runtime::snapshot::{EntryState, RuntimeSnapshot};
use crate::session_id::SessionId;
use crate::types::{
    AgentId, AgentStatus, CancelError, CancelOutcome, PtyError, AGENT_STATE_LIVE,
    AGENT_STATE_PREPARING, AGENT_STATE_SLEEPING,
};

/// Fake manager — ★neither a process nor a PTY★. If this harness does not stand, T-1 is broken.
#[derive(Default)]
struct FakeHost {
    rows: Mutex<Vec<AgentRosterRow>>,
    profiles: Mutex<HashMap<AgentId, AgentProfile>>,
    started: Mutex<Vec<(AgentId, bool)>>,
    rename_result: Mutex<Option<RenameOutcome>>,
    reparent_ok: Mutex<bool>,
    start_fails: Mutex<bool>,
    /// The next activation's error (taken once) — a launch block or race.
    start_error: Mutex<Option<PtyError>>,
    /// The notices every successful activation returns.
    start_notices: Mutex<Vec<Notice>>,
    /// The next create's error (taken once) — `create_agent`'s, and for `create_and_activate` a refusal before
    /// the add (nothing registered).
    create_fails: Mutex<Option<PtyError>>,
    /// Every `create_and_activate` call — the profile the body built, and the delivery and origin it asked for.
    creates: Mutex<Vec<(AgentProfile, NoticeDelivery, LaunchOrigin)>>,
    /// "Preset attached to new agents" as this roster holds it.
    new_agent_preset: Mutex<NewAgentPreset>,
    /// The default preset is missing — `default_preset_present` answers `false` (default: there).
    default_preset_missing: Mutex<bool>,
    /// A change of the setting landing between a create's read and its insert — taken once per guarded insert,
    /// before the guard is asked (as a rename's rewrite landing there would).
    setting_moves: Mutex<std::collections::VecDeque<NewAgentPreset>>,
    /// When on, the three that change the roster and activation come back with a save refusal (a file written by a newer edition) — the roster is unchanged.
    // ADR-0291 R17
    store_refuses: Mutex<bool>,
    /// The store state `agent.list` carries — writable by default.
    // ADR-0291 R17 (D6)
    store_status: Mutex<StoreStatus>,
    /// The target to delete from the roster **inside** the reparent call — reproduces 「vanished in the meantime」 (child or parent). ★Deleted regardless of apply success★: after a failure it exercises the reason branch, after success the response name's fallback;
    /// one side only would leave the other side's code unreached.
    vanish_on_reparent: Mutex<Option<AgentId>>,
    /// The state `activate_profile` returns. ★It must be possible to put a terminal one in★ — dying right after launching (ADR-0082 resume early exit) is the only way to measure whether the response state is made up; fixed at `Running`, baking `"live"` into
    ///   `started_payload` would keep the suite green.
    started_status: Mutex<Option<AgentStatus>>,
    /// The new name the child gets right after a reparent succeeds — reproduces 「a rename slipped in after applying」.
    rename_on_reparent: Mutex<Option<String>>,
    /// The answer of the waiting-list query. `None` = no live session.
    queued_listing: Mutex<Option<QueuedListing>>,
    /// The answer of the queued input cancellation (used once and emptied). `NotFound` if empty.
    cancel_answer: Mutex<Option<Result<CancelOutcome, CancelError>>>,
    /// The pointing the two verbs handed to the manager — measures whether the resolved id goes as is.
    queued_calls: Mutex<Vec<(AgentId, Option<String>)>>,
    /// The answer of the interrupt (used once and emptied). `Ok(())` if empty.
    interrupt_answer: Mutex<Option<Result<(), PtyError>>>,
    /// The pointing the interrupt handed to the manager.
    interrupt_calls: Mutex<Vec<AgentId>>,
    /// The next `set_workspace` answer (taken once). Empty = set: the agent's row name and the folder as given.
    workspace_answer: Mutex<Option<Result<WorkspaceSet, WorkspaceRefusal>>>,
    /// What the handler handed `set_workspace` — the resolved id and the folder as typed.
    workspace_calls: Mutex<Vec<(AgentId, String)>>,
    /// The next `duplicate_agent` answer (taken once). Empty = a copy named `<name>(1)`, not registered.
    duplicate_answer: Mutex<Option<Result<AgentProfile, PtyError>>>,
    /// What the handler handed `duplicate_agent`.
    duplicate_calls: Mutex<Vec<AgentId>>,
    /// The `notices_shown` answer.
    notices_shown_answer: Mutex<bool>,
    /// What the handler handed `notices_shown` — the resolved id and the token as given.
    notices_shown_calls: Mutex<Vec<(AgentId, String)>>,
}

/// Roster notification counter — the watcher of 「renamed but the tree shows the old roster」.
#[derive(Default)]
struct FakeNotify {
    calls: Mutex<usize>,
}

impl RosterChanged for FakeNotify {
    fn roster_changed(&self) {
        *self.calls.lock().expect("notify poisoned") += 1;
    }
}

/// The built-in rows as the daemon's registry lists them — the stand-ins' rows (terminal and chat).
fn builtin_rows() -> Vec<HarnessListing> {
    crate::backend::stand_in::stand_in_listings()
}

/// Fake harness registry port — answers the planted rows (the built-in ones by default); an id the doors accept is one
/// whose row is selectable, any other listed id is an untrusted third-party plugin harness.
struct FakeHarnesses(Vec<HarnessListing>);

impl Default for FakeHarnesses {
    fn default() -> Self {
        Self(builtin_rows())
    }
}

impl FakeHarnesses {
    /// The native rows plus a third-party plugin harness `gemini` that is listed but not trusted (`Untrusted`).
    fn with_an_untrusted_plugin() -> Self {
        let mut rows = builtin_rows();
        rows.push(HarnessListing {
            id: "gemini".to_owned(),
            name: "Gemini".to_owned(),
            source: HarnessSource::Plugin,
            selectable: false,
            selectable_why: Some("later".to_owned()),
            modes: vec![],
            plugin: Some("g".to_owned()),
            folder: Some("D:/plugins/g".to_owned()),
            state: HarnessListState::Ready,
            icon: None,
        });
        Self(rows)
    }
}

impl HarnessLookup for FakeHarnesses {
    fn get(
        &self,
        id: &str,
        ctx: &crate::backend::CallCtx,
    ) -> Result<crate::harness_lookup::HarnessHandle, crate::harness_lookup::HarnessUnavailable>
    {
        self.known(id)?;
        crate::backend::stand_in::StandInHarnesses.get(id, ctx)
    }

    fn known(&self, id: &str) -> Result<(), crate::harness_lookup::HarnessUnavailable> {
        match self.0.iter().find(|row| row.id == fold_harness_id(id)) {
            Some(row) if row.selectable => Ok(()),
            Some(_) => Err(crate::harness_lookup::HarnessUnavailable::Untrusted),
            None => Err(crate::harness_lookup::HarnessUnavailable::Unknown),
        }
    }

    fn list(&self) -> Vec<HarnessListing> {
        self.0.clone()
    }
}

/// `harness.list` maps each state to its word with the reason in `error`, and carries icons only when asked.
#[test]
fn harness_list_answers_the_port_rows_with_icons_only_on_request() {
    let listing = |id: &str, state| HarnessListing {
        id: id.to_owned(),
        name: id.to_uppercase(),
        source: HarnessSource::Plugin,
        selectable: false,
        selectable_why: Some("later".to_owned()),
        modes: vec!["terminal".to_owned()],
        plugin: Some("p".to_owned()),
        folder: Some("D:/plugins/p".to_owned()),
        state,
        icon: Some(Arc::from("data:image/svg+xml;base64,AA==")),
    };
    let table = make_table(
        FakeHost::new() as Arc<dyn AgentCommandHost>,
        Arc::new(FakeNotify::default()) as Arc<dyn RosterChanged>,
        Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
        crate::library_commands::fake::FakeLibrary::unplugged(),
        Arc::new(FakeHarnesses(vec![
            listing("a", HarnessListState::Loading),
            listing("b", HarnessListState::Ready),
            listing("c", HarnessListState::Error("bad manifest".to_owned())),
            listing("d", HarnessListState::Disabled("3 traps".to_owned())),
        ])) as Arc<dyn HarnessLookup>,
        Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
    );
    let out = call(&table, "harness.list", json!({})).expect("query succeeds");
    let rows = out["harnesses"].as_array().expect("rows");
    let states: Vec<_> = rows
        .iter()
        .map(|r| (r["state"].clone(), r["error"].clone()))
        .collect();
    assert_eq!(
        states,
        vec![
            (json!("Loading"), json!(null)),
            (json!("Ready"), json!(null)),
            (json!("Error"), json!("bad manifest")),
            (json!("Disabled"), json!("3 traps")),
        ]
    );
    assert!(
        rows.iter().all(|r| r["icon"].is_null()),
        "icons without asking: {out}"
    );
    assert_eq!(rows[1]["name"], "B");
    assert_eq!(rows[1]["modes"], json!(["terminal"]));
    assert_eq!(
        (
            &rows[1]["source"],
            &rows[1]["selectable"],
            &rows[1]["selectable_why"],
            &rows[1]["plugin"],
            &rows[1]["folder"],
        ),
        (
            &json!("Plugin"),
            &json!(false),
            &json!("later"),
            &json!("p"),
            &json!("D:/plugins/p"),
        )
    );
    let with_icons =
        call(&table, "harness.list", json!({ "icons": true })).expect("query succeeds");
    assert_eq!(
        with_icons["harnesses"][0]["icon"],
        "data:image/svg+xml;base64,AA=="
    );
}

/// Fake usage port — records the received backend and returns the planted row (`None` = no field).
#[derive(Default)]
struct FakeUsage {
    row: Mutex<Option<UsageVendorRow>>,
    calls: Mutex<Vec<(&'static str, String)>>,
}

impl UsageCommandHost for FakeUsage {
    fn get(&self, backend: &str) -> Option<UsageVendorRow> {
        self.calls.lock().unwrap().push(("get", backend.to_owned()));
        self.row.lock().unwrap().clone()
    }

    fn refresh(&self, backend: &str) -> Option<UsageVendorRow> {
        self.calls
            .lock()
            .unwrap()
            .push(("refresh", backend.to_owned()));
        self.row.lock().unwrap().clone()
    }
}

fn wiring(host: &Arc<FakeHost>) -> (CommandTable, Arc<FakeNotify>) {
    wiring_with_library(
        host,
        crate::library_commands::fake::FakeLibrary::unplugged(),
    )
}

fn wiring_with_harnesses(
    host: &Arc<FakeHost>,
    harnesses: FakeHarnesses,
) -> (CommandTable, Arc<FakeNotify>) {
    let notify = Arc::new(FakeNotify::default());
    let table = make_table(
        Arc::clone(host) as Arc<dyn AgentCommandHost>,
        Arc::clone(&notify) as Arc<dyn RosterChanged>,
        Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
        crate::library_commands::fake::FakeLibrary::unplugged(),
        Arc::new(harnesses) as Arc<dyn HarnessLookup>,
        Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
    );
    (table, notify)
}

fn wiring_with_library(
    host: &Arc<FakeHost>,
    library: Arc<dyn LibraryCommandHost>,
) -> (CommandTable, Arc<FakeNotify>) {
    let notify = Arc::new(FakeNotify::default());
    let table = make_table(
        Arc::clone(host) as Arc<dyn AgentCommandHost>,
        Arc::clone(&notify) as Arc<dyn RosterChanged>,
        Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
        library,
        Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
        Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
    );
    (table, notify)
}

impl FakeHost {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            reparent_ok: Mutex::new(true),
            ..Self::default()
        })
    }

    /// If save refusal is on, it returns before touching the roster, like the manager's `try_` versions.
    fn refuse_if_set(&self) -> Result<(), PtyError> {
        if *self.store_refuses.lock().unwrap() {
            return Err(PtyError::Store(StoreError::ReadOnly(
                crate::profile::Refusal::Newer { found: 2 },
            )));
        }
        Ok(())
    }

    fn with_agent(self: &Arc<Self>, name: &str, live: bool, resumable: bool) -> AgentId {
        self.with_status(name, live.then_some(AgentStatus::Running), resumable)
    }

    /// Plants the row's state **as is** — to measure what word a terminal-state row comes out as in `list`,
    /// something other than `Running` must be insertable too.
    fn with_status(
        self: &Arc<Self>,
        name: &str,
        live: Option<AgentStatus>,
        resumable: bool,
    ) -> AgentId {
        self.with_status_command(
            name,
            live,
            resumable,
            AgentLaunch::harness("claude", NEW_AGENT_OUTPUT_FORMAT, vec![]),
        )
    }

    /// The variant deciding even the row's **command** — to measure whether activation mode derivation looks at the backend axis, commands other than claude
    /// must be plantable too (planting only claude makes that decision always give the same answer, splitting nothing).
    fn with_status_command(
        self: &Arc<Self>,
        name: &str,
        live: Option<AgentStatus>,
        resumable: bool,
        command: AgentLaunch,
    ) -> AgentId {
        let profile = AgentProfile::new(
            format!("C:/work/{name}"),
            command,
            PathBuf::from(format!("C:/work/{name}")),
            vec![],
            false,
        );
        let id = profile.id;
        let mut profile = profile;
        profile.display_name = Some(name.to_string());
        if resumable {
            profile.backend_session_id = Some(SessionId::from(uuid::Uuid::new_v4()));
        }
        self.profiles.lock().unwrap().insert(id, profile);
        self.rows.lock().unwrap().push(AgentRosterRow {
            id,
            canonical_name: name.to_string(),
            cwd: format!("C:/work/{name}"),
            parent: None,
            live,
            failed: None,
        });
        id
    }
}

/// A fake's conditional create: the fakes hold no registry lock, so `still` is asked right before the create —
/// enough for a handler test on one thread.
fn ask_then_create(
    host: &dyn AgentCommandHost,
    profile: AgentProfile,
    still: &dyn Fn(&NewAgentPreset) -> bool,
) -> Result<Option<AgentProfile>, PtyError> {
    if !still(&host.new_agent_preset()) {
        return Ok(None);
    }
    host.create_agent(profile).map(Some)
}

impl FakeHost {
    /// A guarded insert's answer as the real registry gives it: a queued setting change lands first, then `still`
    /// is asked with the setting held now.
    fn guard_holds(&self, still: &dyn Fn(&NewAgentPreset) -> bool) -> bool {
        if let Some(next) = self.setting_moves.lock().unwrap().pop_front() {
            *self.new_agent_preset.lock().unwrap() = next;
        }
        let now = self.new_agent_preset.lock().unwrap().clone();
        still(&now)
    }
}

impl AgentCommandHost for FakeHost {
    fn roster(&self) -> Vec<AgentRosterRow> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .map(|r| AgentRosterRow {
                id: r.id,
                canonical_name: r.canonical_name.clone(),
                cwd: r.cwd.clone(),
                parent: r.parent,
                live: r.live.clone(),
                failed: r.failed.clone(),
            })
            .collect()
    }

    fn store_status(&self) -> StoreStatus {
        *self.store_status.lock().unwrap()
    }

    fn new_agent_preset(&self) -> NewAgentPreset {
        self.new_agent_preset.lock().unwrap().clone()
    }

    fn default_preset_present(&self) -> bool {
        !*self.default_preset_missing.lock().unwrap()
    }

    fn set_new_agent_preset(
        &self,
        next: NewAgentPreset,
        still: &dyn Fn() -> bool,
    ) -> Result<Option<bool>, StoreError> {
        if !still() {
            return Ok(None);
        }
        if *self.store_refuses.lock().unwrap() {
            return Err(StoreError::ReadOnly(crate::profile::Refusal::Newer {
                found: 2,
            }));
        }
        let mut setting = self.new_agent_preset.lock().unwrap();
        let changed = *setting != next;
        *setting = next;
        Ok(Some(changed))
    }

    fn agent_snapshot(&self, id: AgentId) -> Option<AgentProfile> {
        self.profiles.lock().unwrap().get(&id).cloned()
    }

    fn create_agent(&self, profile: AgentProfile) -> Result<AgentProfile, PtyError> {
        if let Some(failure) = self.create_fails.lock().unwrap().take() {
            return Err(failure);
        }
        self.refuse_if_set()?;
        let id = profile.id;
        let name = profile.canonical_name_when_live();
        self.profiles.lock().unwrap().insert(id, profile.clone());
        self.rows.lock().unwrap().push(AgentRosterRow {
            id,
            canonical_name: name,
            cwd: profile.cwd.to_string_lossy().to_string(),
            parent: None,
            live: None,
            failed: None,
        });
        Ok(profile)
    }

    fn create_agent_if(
        &self,
        profile: AgentProfile,
        still: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Option<AgentProfile>, PtyError> {
        if !self.guard_holds(still) {
            return Ok(None);
        }
        self.create_agent(profile).map(Some)
    }

    fn activate_profile(
        &self,
        profile: &AgentProfile,
        mode: SpawnMode,
        _: &CallCtx,
    ) -> Result<StartedAgent, PtyError> {
        if *self.start_fails.lock().unwrap() {
            return Err(PtyError::SpawnFailed("fake".to_string()));
        }
        if let Some(error) = self.start_error.lock().unwrap().take() {
            return Err(error);
        }
        self.refuse_if_set()?;
        let resumed = matches!(mode, SpawnMode::Resume);
        self.started.lock().unwrap().push((profile.id, resumed));
        let status = self
            .started_status
            .lock()
            .unwrap()
            .clone()
            .unwrap_or(AgentStatus::Running);
        Ok(StartedAgent {
            id: profile.id,
            name: profile.canonical_name_when_live(),
            status,
            notices: self.start_notices.lock().unwrap().clone(),
        })
    }

    fn activation_mode(&self, profile: &AgentProfile, _: &CallCtx) -> Result<SpawnMode, PtyError> {
        // The stand-in harness answers, as the manager's port would.
        let resumes = crate::backend::stand_in::harness_for(&profile.command)
            .is_some_and(|harness| crate::backend::can_resume_profile(harness, profile));
        Ok(if resumes {
            SpawnMode::Resume
        } else {
            SpawnMode::Fresh
        })
    }

    /// The real split: a refusal before the add registers nothing; after the add every start failure leaves the
    /// row (`created: true`).
    fn create_and_activate(
        &self,
        profile: &AgentProfile,
        delivery: NoticeDelivery,
        origin: LaunchOrigin,
        still: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Activated, NotStarted> {
        self.creates
            .lock()
            .unwrap()
            .push((profile.clone(), delivery, origin));
        if !self.guard_holds(still) {
            return Err(NotStarted {
                error: PtyError::LaunchRaced,
                created: false,
            });
        }
        self.create_agent(profile.clone())
            .map_err(|error| NotStarted {
                error,
                created: false,
            })?;
        let started = self
            .activate_profile(profile, SpawnMode::Fresh, &CallCtx::capped())
            .map_err(|error| NotStarted {
                error,
                created: true,
            })?;
        Ok(Activated {
            info: fake_info(&started),
            notices: started.notices,
            notices_changed: false,
            notice_token: None,
        })
    }

    fn rename_agent(
        &self,
        _id: AgentId,
        display_name: Option<String>,
    ) -> Result<RenameOutcome, PtyError> {
        self.refuse_if_set()?;
        Ok(self
            .rename_result
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| RenameOutcome::Renamed(display_name.unwrap_or_default())))
    }

    fn reparent_agent(
        &self,
        child: AgentId,
        _parent: Option<AgentId>,
    ) -> Result<Reparent, PtyError> {
        self.refuse_if_set()?;
        let ok = *self.reparent_ok.lock().unwrap();
        // ★It vanishes regardless of apply success★: the window vanishing **after** success is the only path that exercises the
        //   response name's fallback.
        //   Putting it only on the failure side leaves that fallback unreached by any test.
        if let Some(vanished) = *self.vanish_on_reparent.lock().unwrap() {
            self.rows.lock().unwrap().retain(|row| row.id != vanished);
        }
        // The window where a rename is committed between applying and responding — in reality another caller issues it.
        if let (true, Some(renamed)) = (ok, self.rename_on_reparent.lock().unwrap().take()) {
            for row in self.rows.lock().unwrap().iter_mut() {
                if row.id == child {
                    row.canonical_name = renamed.clone();
                }
            }
        }
        Ok(if ok {
            Reparent::Moved
        } else {
            Reparent::Refused
        })
    }

    fn set_workspace(&self, id: AgentId, cwd: &str) -> Result<WorkspaceSet, WorkspaceRefusal> {
        self.workspace_calls
            .lock()
            .unwrap()
            .push((id, cwd.to_string()));
        self.workspace_answer
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| {
                let name = self
                    .rows
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|row| row.id == id)
                    .map(|row| row.canonical_name.clone())
                    .unwrap_or_default();
                Ok(WorkspaceSet {
                    name,
                    cwd: cwd.to_string(),
                })
            })
    }

    fn notices_shown(&self, id: AgentId, token: &str) -> bool {
        self.notices_shown_calls
            .lock()
            .unwrap()
            .push((id, token.to_string()));
        *self.notices_shown_answer.lock().unwrap()
    }

    fn duplicate_agent(&self, id: AgentId) -> Result<AgentProfile, PtyError> {
        self.duplicate_calls.lock().unwrap().push(id);
        self.duplicate_answer
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| {
                let original = self.agent_snapshot(id).ok_or(PtyError::NotFound(id))?;
                let mut copy = original.clone();
                copy.id = uuid::Uuid::new_v4();
                copy.display_name = Some(format!("{}(1)", original.canonical_name_when_live()));
                Ok(copy)
            })
    }

    fn list_queued_inputs(&self, id: AgentId) -> Option<QueuedListing> {
        self.queued_calls.lock().unwrap().push((id, None));
        self.queued_listing.lock().unwrap().clone()
    }

    fn cancel_queued_input(
        &self,
        id: AgentId,
        input_id: &str,
    ) -> Result<CancelOutcome, CancelError> {
        self.queued_calls
            .lock()
            .unwrap()
            .push((id, Some(input_id.to_string())));
        self.cancel_answer
            .lock()
            .unwrap()
            .take()
            .unwrap_or(Err(CancelError::NotFound))
    }

    fn interrupt_agent(&self, id: AgentId) -> Result<(), PtyError> {
        self.interrupt_calls.lock().unwrap().push(id);
        self.interrupt_answer
            .lock()
            .unwrap()
            .take()
            .unwrap_or(Ok(()))
    }
}

fn call(
    table: &CommandTable,
    name: &str,
    mut args: serde_json::Value,
) -> Result<serde_json::Value, CommandError> {
    // Called through the table — the only place fitting the arguments to the declared schema (`CommandTable::call`).
    let future = table.call(name, &mut args).expect("a name in the table");
    block_on(future)
}

/// The `AgentInfo` of a fake start — only the fields this table reads come from `started`.
fn fake_info(started: &StartedAgent) -> crate::types::AgentInfo {
    use crate::types::{
        BackendCaps, Capabilities, ControlCaps, InputCaps, ModelCaps, OutputCaps, SessionCaps,
        TransportCaps,
    };
    crate::types::AgentInfo {
        id: started.id,
        name: started.name.clone(),
        cwd: String::new(),
        status: started.status.clone(),
        cols: 80,
        rows: 24,
        epoch: 1,
        capabilities: Capabilities::compose(
            TransportCaps {
                input: InputCaps {
                    raw: true,
                    message: false,
                    attachment: false,
                },
                output: OutputCaps {
                    terminal_bytes: true,
                    structured: false,
                    markdown: false,
                    tool_events: false,
                    usage: false,
                },
                control: ControlCaps {
                    resize: true,
                    interrupt: false,
                    cancel: false,
                    graceful_shutdown: false,
                },
            },
            BackendCaps {
                session: SessionCaps {
                    resume: false,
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
        reads_messages: false,
    }
}

#[test]
fn table_holds_exactly_the_declared_verbs() {
    let (table, _notify) = wiring(&FakeHost::new());
    let names: Vec<&str> = table.specs().map(|s| s.name).collect();
    assert_eq!(
        names,
        vec![
            "agent.attachPreset",
            "agent.cancelQueuedInput",
            "agent.detachPreset",
            "agent.duplicate",
            "agent.interrupt",
            "agent.launchBlocks",
            "agent.list",
            "agent.listQueuedInputs",
            "agent.move",
            "agent.new",
            "agent.newAgentPreset",
            "agent.newProgram",
            "agent.noticesShown",
            "agent.presets",
            "agent.rename",
            "agent.reorderPresets",
            "agent.resolve",
            "agent.rosterSummary",
            "agent.setNewAgentPreset",
            "agent.setWorkspace",
            "agent.spawn",
            "harness.list",
            "library.addMount",
            "library.copy",
            "library.delete",
            "library.deletePlan",
            "library.emptyTrash",
            "library.folders",
            "library.list",
            "library.listTrash",
            "library.move",
            "library.newFile",
            "library.newFolder",
            "library.read",
            "library.referenceGraph",
            "library.refresh",
            "library.relink",
            "library.relocateMount",
            "library.removeMount",
            "library.rename",
            "library.renameMount",
            "library.restore",
            "library.restoreDefault",
            "library.restoreDeletedDefaults",
            "library.skillMember",
            "library.skillMembers",
            "library.status",
            "preset.add",
            "preset.check",
            "preset.get",
            "preset.harnessTags",
            "preset.previewFolder",
            "preset.remove",
            "preset.reorder",
            "preset.save",
            "preset.setHarness",
            "runtime.status",
            "usage.get",
            "usage.refresh"
        ]
    );
    assert_eq!(names.len(), COMMAND_SPECS.len());
}

/// ADR-0369 · ADR-0419 · ADR-0515: `agent.spawn` launches and the library file writes — the two restores of the
/// built-in among them — can outlast the ordinary wait (a copy across volumes, emptying a large trash), so a shell-socket seat takes the launch bound and the CLI waits by
/// the launch budget; every other verb here — `library.listTrash` among them — keeps the shared waits.
#[test]
fn only_agent_spawn_and_the_library_file_writes_are_declared_with_the_launch_deadline() {
    let mut launches: Vec<&str> = COMMAND_SPECS
        .iter()
        .filter(|spec| spec.deadline == engram_dashboard_command::DeadlineClass::Launch)
        .map(|spec| spec.name)
        .collect();
    launches.sort_unstable();
    assert_eq!(
        launches,
        [
            "agent.spawn",
            "library.copy",
            "library.delete",
            "library.emptyTrash",
            "library.move",
            "library.rename",
            "library.restore",
            "library.restoreDefault",
            "library.restoreDeletedDefaults"
        ]
    );
}

#[test]
fn decls_carry_a_non_empty_json_shape_for_every_verb() {
    let (table, _notify) = wiring(&FakeHost::new());
    for decl in table.decls() {
        let item: serde_json::Value =
            serde_json::from_str(&decl.help).expect("help is one JSON item");
        assert_eq!(item["name"], decl.name.as_str());
        assert!(item["args"]["type"] == "object");
        assert!(item["ok"]["type"] == "object");
        assert!(item["errors"].as_array().is_some_and(|e| !e.is_empty()));
    }
}

#[test]
fn list_reports_live_and_sleeping_without_a_process() {
    let host = FakeHost::new();
    host.with_agent("alpha", true, false);
    host.with_agent("beta", false, false);
    let (table, _notify) = wiring(&host);

    let out = call(&table, "agent.list", json!({})).expect("query succeeds");
    let agents = out["agents"].as_array().expect("array");
    assert_eq!(agents.len(), 2);
    assert_eq!(agents[0]["name"], "alpha");
    assert_eq!(agents[0]["state"], "live");
    assert_eq!(agents[1]["state"], "sleeping");
    assert_eq!(agents[0]["parent"], serde_json::Value::Null);
}

/// ★The three store states are carried in `agent.list` with their reasons (D6)★ — without `Refusing`, a refusal during the run would look `Writable` while changes come back `CONFLICT`, leaving the error unexplained.
// ADR-0291 R17 (D6)
#[test]
fn list_reports_the_store_status_with_its_reason() {
    let host = FakeHost::new();
    let (table, _notify) = wiring(&host);

    let out = call(&table, "agent.list", json!({})).expect("query succeeds");
    assert_eq!(
        out["store"],
        json!({ "agents": { "state": "Writable", "reason": null, "file_version": null } })
    );

    for (status, expected) in [
        (
            StoreStatus::ReadOnly(Refusal::Newer { found: 3 }),
            json!({ "state": "ReadOnly", "reason": "Newer", "file_version": 3 }),
        ),
        (
            StoreStatus::Refusing(Refusal::Unreadable),
            json!({ "state": "Refusing", "reason": "Unreadable", "file_version": null }),
        ),
        (
            StoreStatus::Refusing(Refusal::Newer { found: 4 }),
            json!({ "state": "Refusing", "reason": "Newer", "file_version": 4 }),
        ),
        (
            StoreStatus::ReadOnly(Refusal::Unreadable),
            json!({ "state": "ReadOnly", "reason": "Unreadable", "file_version": null }),
        ),
    ] {
        *host.store_status.lock().unwrap() = status;
        let out = call(&table, "agent.list", json!({})).expect("query succeeds");
        assert_eq!(out["store"], json!({ "agents": expected }), "{status:?}");
    }
}

/// ★The real manager carries the roster store's state (D6)★ — the fake only returns planted fields, so a manager always leaving that state `Writable` is caught only with the real thing.
// ADR-0291 R17 (D6)
#[test]
fn a_real_manager_reports_its_store_status() {
    use crate::profile::{ProfileRegistry, ProfileStore, StoredProfiles};
    use crate::session_tracker::{SessionTracker, TrackerConfig};
    use crate::types::{AgentInfo, StatusSink};

    struct NoStatus;
    impl StatusSink for NoStatus {
        fn status_changed(&self, _id: AgentId, _s: AgentStatus, _e: u32) {}
        fn agent_list_updated(&self, _a: Vec<AgentInfo>) {}
    }
    struct NewerAgents;
    impl ProfileStore for NewerAgents {
        fn save(&self, _profiles: &StoredProfiles) -> Result<(), StoreError> {
            Err(StoreError::ReadOnly(Refusal::Newer { found: 9 }))
        }
        fn load(&self) -> StoredProfiles {
            vec![].into()
        }
        fn status(&self) -> StoreStatus {
            StoreStatus::ReadOnly(Refusal::Newer { found: 9 })
        }
    }

    let manager = Arc::new(
        AgentManager::new(
            Arc::new(NoStatus),
            Arc::new(ProfileRegistry::new(Arc::new(NewerAgents))),
            Arc::new(SessionTracker::new(
                TrackerConfig {
                    enabled: false,
                    poll_interval: std::time::Duration::from_secs(1),
                },
                Arc::new(|_, _| {}),
            )),
        )
        .with_harnesses(Arc::new(crate::backend::stand_in::StandInHarnesses)),
    );
    let table = make_table(
        manager as Arc<dyn AgentCommandHost>,
        Arc::new(FakeNotify::default()) as Arc<dyn RosterChanged>,
        Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
        crate::library_commands::fake::FakeLibrary::unplugged(),
        Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
        Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
    );

    let out = call(&table, "agent.list", json!({})).expect("query succeeds");
    assert_eq!(
        out["store"],
        json!({
            "agents": { "state": "ReadOnly", "reason": "Newer", "file_version": 9 },
        })
    );
}

#[test]
fn spawn_refuses_both_target_and_cwd() {
    let (table, _notify) = wiring(&FakeHost::new());
    let err = call(
        &table,
        "agent.spawn",
        json!({ "target": "alpha", "cwd": "C:/x" }),
    )
    .expect_err("giving both is rejected");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
}

#[test]
fn spawn_refuses_neither_target_nor_cwd() {
    let (table, _notify) = wiring(&FakeHost::new());
    let err = call(&table, "agent.spawn", json!({})).expect_err("giving nothing is rejected");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
}

#[test]
fn spawn_refuses_name_when_waking() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "target": "alpha", "name": "beta" }),
    )
    .expect_err("name can do nothing for waking");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
}

#[test]
fn waking_a_stored_session_resumes_it() {
    let host = FakeHost::new();
    let id = host.with_agent("alpha", false, true);
    let (table, notify) = wiring(&host);

    let out = call(&table, "agent.spawn", json!({ "target": "alpha" })).expect("wake");
    assert_eq!(out["created"], false);
    assert_eq!(out["state"], "live");
    assert_eq!(host.started.lock().unwrap().as_slice(), &[(id, true)]);
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "even if the composition is unchanged, activation changes the last failure (ADR-0172) — that axis flows only through the profile list"
    );
}

/// ★A failure from an LLM wake-up must reach the screen★: without this notification a human click (WS `SpawnProfile`) shows the failure marker but the command bus does not — the two handles would not move the same thing.
// ADR-0172
#[test]
fn waking_that_fails_still_announces_the_roster() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, true);
    *host.start_fails.lock().unwrap() = true;
    let (table, notify) = wiring(&host);

    call(&table, "agent.spawn", json!({ "target": "alpha" }))
        .expect_err("premise: activation fails");
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// ★Resume is not derived from a stored sid alone (ADR-0185)★ — a sid on a command that cannot resume exists today (a hand-edited profile file · a profile that switched backends); launching it as Resume **opens a new conversation but reports 「resumed」**, and the
/// wire has no marker for a new conversation, so neither screen nor LLM can tell. ★The WS entry has the same pair★ (CLAUDE.md 「LLM-first control」).
// ADR-0185
/// ★The sample being shell is intended — do not bring the codex terminal mode back here★: by ADR-0208 that mode uses `codex resume <id>` and its resume axis is **true**; shell is the only sample with the axis off, and replacing it would remove what this entry measures.
#[test]
fn waking_does_not_resume_a_profile_whose_backend_cannot_resume() {
    let host = FakeHost::new();
    let id = host.with_status_command(
        "shell-with-stale-sid",
        None,
        true,
        AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        },
    );
    let (table, _notify) = wiring(&host);

    call(
        &table,
        "agent.spawn",
        json!({ "target": "shell-with-stale-sid" }),
    )
    .expect("wake");
    assert_eq!(
        host.started.lock().unwrap().as_slice(),
        &[(id, false)],
        "even with a sid, a command that cannot resume must launch Fresh"
    );
}

/// ★The pair of the entry above — the codex terminal mode now stands **on the opposite side** (ADR-0208)★: with the handle in the roster it must also launch as Resume; without this the entry above would stay green even if the axis were turned off entirely.
// ADR-0208
#[test]
fn waking_a_codex_terminal_profile_with_a_stored_handle_resumes() {
    let host = FakeHost::new();
    let id = host.with_status_command(
        "codex-term",
        None,
        true,
        AgentLaunch::harness("codex", CoreAgentOutputFormat::Terminal, vec![]),
    );
    let (table, _notify) = wiring(&host);

    call(&table, "agent.spawn", json!({ "target": "codex-term" })).expect("wake");
    assert_eq!(
        host.started.lock().unwrap().as_slice(),
        &[(id, true)],
        "if it launched Fresh while a handle the hook recorded exists, that id would never be used"
    );
}

#[test]
fn waking_without_a_stored_session_starts_fresh() {
    let host = FakeHost::new();
    let id = host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    call(&table, "agent.spawn", json!({ "target": "alpha" })).expect("wake");
    assert_eq!(host.started.lock().unwrap().as_slice(), &[(id, false)]);
}

/// The bus create goes through the one body: one `create_and_activate` (the Fresh activation path) that delivers
/// the notices, with the normalized folder, the given name and the shared default launch command — and one roster
/// notify, after the activation.
// ADR-0348
#[test]
fn spawn_by_cwd_creates_then_starts() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.spawn",
        json!({ "harness": "claude", "cwd": r#"C:\work\gamma"#, "name": "gamma" }),
    )
    .expect("create + launch");
    assert_eq!(out["created"], true);
    assert_eq!(out["name"], "gamma");
    assert_eq!(host.started.lock().unwrap().len(), 1);
    let creates = host.creates.lock().unwrap();
    assert_eq!(creates.len(), 1, "one create-and-activate call");
    let (profile, delivery, _) = &creates[0];
    assert_eq!(*delivery, NoticeDelivery::Delivered);
    assert_eq!(profile.cwd, PathBuf::from("C:/work/gamma"));
    assert_eq!(profile.display_name.as_deref(), Some("gamma"));
    assert_eq!(
        profile.command,
        AgentLaunch::harness("claude", NEW_AGENT_OUTPUT_FORMAT, vec![])
    );
    assert_eq!(out["agent_id"], profile.id.to_string());
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "one notify after the activation (its last-failure outcome, ADR-0172) — none before it"
    );
}

#[test]
fn a_created_agent_that_fails_to_start_is_not_rolled_back() {
    let host = FakeHost::new();
    *host.start_fails.lock().unwrap() = true;
    let (table, notify) = wiring(&host);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "harness": "claude", "cwd": "C:/work/gamma" }),
    )
    .expect_err("start fails");
    assert_eq!(err.code(), ErrorCode::Internal);
    assert_eq!(
        host.rows.lock().unwrap().len(),
        1,
        "it remains in the roster"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "the asleep row is announced"
    );
}

// ── Launch answers (TRD S25 step 16) ──

fn blocked() -> LaunchBlocked {
    LaunchBlocked {
        reasons: vec![
            BlockReason::Missing {
                item: "rules/a.md".into(),
                via: vec!["team.yaml".into()],
                reason: Reason {
                    code: "not-found".into(),
                    args: json!({ "path": "rules/a.md" }),
                    line: Some(3),
                },
            },
            BlockReason::LibraryUnavailable {
                reason: Reason {
                    code: "library-unset".into(),
                    args: json!({}),
                    line: None,
                },
            },
        ],
        launch_only: Vec::new(),
    }
}

/// A wake refused before any process is a `CONFLICT` — the daemon then releases the request id
/// (`command_delivery::retains_the_id`), so the retry after the fix is not swallowed — and carries every reason in
/// `args`. The roster is still announced: on it the pages read the roster summary again (ADR-0582).
#[test]
fn a_blocked_wake_is_a_conflict_carrying_the_reasons() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    *host.start_error.lock().unwrap() = Some(PtyError::LaunchBlocked(blocked()));
    let (table, notify) = wiring(&host);

    let err = call(&table, "agent.spawn", json!({ "target": "alpha" }))
        .expect_err("the launch is blocked");

    let message = err.message();
    assert_eq!(err.code(), ErrorCode::Conflict, "{message}");
    assert_eq!(err.retry(), RetryMode::Never, "{message}");
    assert_eq!(err.args(), Some(&blocked().to_args()), "{message}");
    assert!(
        message.starts_with(&format!("{LAUNCH_REFUSAL} for agent 'alpha'"))
            && message.contains("2 reason(s)")
            && message.ends_with("fix the listed items, then start it again"),
        "{message}"
    );
    assert!(host.started.lock().unwrap().is_empty(), "nothing started");
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

#[test]
fn a_raced_wake_is_a_conflict_to_try_again() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    *host.start_error.lock().unwrap() = Some(PtyError::LaunchRaced);
    let (table, _notify) = wiring(&host);

    let err =
        call(&table, "agent.spawn", json!({ "target": "alpha" })).expect_err("the launch raced");

    let message = err.message();
    assert_eq!(err.code(), ErrorCode::Conflict, "{message}");
    assert_eq!(err.retry(), RetryMode::AfterCondition, "{message}");
    assert_eq!(err.args(), None, "{message}");
    assert!(
        message.starts_with(&format!("{LAUNCH_REFUSAL} for agent 'alpha'"))
            && message.ends_with("try again"),
        "{message}"
    );
}

/// A wake that lost the reservation to a working-folder change is a retryable `CONFLICT` launch refusal — not
/// `INTERNAL`, which would keep the request id and swallow the retry (ADR-0386).
#[test]
fn a_wake_during_a_working_folder_change_is_a_conflict_to_retry_after_it() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    *host.start_error.lock().unwrap() = Some(PtyError::WorkingFolderChanging);
    let (table, _notify) = wiring(&host);

    let err = call(&table, "agent.spawn", json!({ "target": "alpha" }))
        .expect_err("the working folder is being changed");

    let message = err.message();
    assert_eq!(err.code(), ErrorCode::Conflict, "{message}");
    assert_eq!(err.retry(), RetryMode::AfterCondition, "{message}");
    assert_eq!(err.args(), None, "{message}");
    assert!(
        message.starts_with(&format!("{LAUNCH_REFUSAL} for agent 'alpha'"))
            && message.ends_with("start it again once that change is done"),
        "{message}"
    );
}

// ── agent.setWorkspace · agent.duplicate (ADR-0386) ──

#[test]
fn set_workspace_hands_the_resolved_id_and_the_typed_folder_and_announces() {
    let host = FakeHost::new();
    let id = host.with_agent("alpha", false, false);
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.setWorkspace",
        json!({ "target": "alpha", "cwd": "C:/new" }),
    )
    .expect("set");

    assert_eq!(
        out,
        json!({ "agent_id": id.to_string(), "name": "alpha", "cwd": "C:/new" })
    );
    assert_eq!(
        *host.workspace_calls.lock().unwrap(),
        vec![(id, "C:/new".to_string())]
    );
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

#[test]
fn set_workspace_refusals_carry_their_code_and_args_and_announce_nothing() {
    let coded = |code: &str, args: serde_json::Value| Some(json!({ "code": code, "args": args }));
    let cases = vec![
        (
            WorkspaceRefusal::FolderNotFound {
                cwd: "C:/gone".into(),
                why: "timeout".into(),
            },
            ErrorCode::InvalidArgument,
            coded(
                WORKSPACE_NOT_FOUND,
                json!({ "cwd": "C:/gone", "why": "timeout" }),
            ),
        ),
        (
            WorkspaceRefusal::Locked(crate::profile_edit::WorkspaceLock::Running),
            ErrorCode::Conflict,
            coded(WORKSPACE_LOCKED, json!({ "reason": "running" })),
        ),
        (
            WorkspaceRefusal::Locked(crate::profile_edit::WorkspaceLock::Preparing),
            ErrorCode::Conflict,
            coded(WORKSPACE_LOCKED, json!({ "reason": "preparing" })),
        ),
        (
            WorkspaceRefusal::Locked(crate::profile_edit::WorkspaceLock::Conversed),
            ErrorCode::Conflict,
            coded(WORKSPACE_LOCKED, json!({ "reason": "conversed" })),
        ),
        (
            WorkspaceRefusal::Changing,
            ErrorCode::Conflict,
            coded(WORKSPACE_LOCKED, json!({ "reason": "changing" })),
        ),
        (WorkspaceRefusal::NotFound, ErrorCode::NotFound, None),
        (
            WorkspaceRefusal::Store(StoreError::Io(std::io::Error::other("disk full"))),
            ErrorCode::Internal,
            None,
        ),
        (
            WorkspaceRefusal::Store(StoreError::ReadOnly(crate::profile::Refusal::Newer {
                found: 2,
            })),
            ErrorCode::Conflict,
            None,
        ),
    ];
    for (refusal, code, args) in cases {
        let label = format!("{refusal:?}");
        let host = FakeHost::new();
        host.with_agent("alpha", false, false);
        *host.workspace_answer.lock().unwrap() = Some(Err(refusal));
        let (table, notify) = wiring(&host);

        let err = call(
            &table,
            "agent.setWorkspace",
            json!({ "target": "alpha", "cwd": "C:/gone" }),
        )
        .expect_err(&label);

        assert_eq!(err.code(), code, "{label}: {}", err.message());
        assert_eq!(
            err.args().cloned().map(serde_json::Value::Object),
            args,
            "{label}"
        );
        assert!(
            err.message().starts_with("agent.setWorkspace: ") || code == ErrorCode::NotFound,
            "{label}: {}",
            err.message()
        );
        assert_eq!(*notify.calls.lock().unwrap(), 0, "{label}");
    }
}

/// The refusals that clear by themselves — a stat that timed out, a share not reachable, a launch preparing,
/// another change — carry the retry directive and its words; the ones only a different call or state fixes do not
/// (ADR-0386 decision 14 · ADR-0387).
#[test]
fn set_workspace_refusals_that_clear_by_themselves_say_retry() {
    use crate::profile_edit::WorkspaceLock;
    let folder = |why: &str| WorkspaceRefusal::FolderNotFound {
        cwd: "C:/w".into(),
        why: why.into(),
    };
    let cases = vec![
        (folder(crate::launch::STAT_TIMED_OUT), true),
        (folder(crate::launch::SHARE_NOT_REACHABLE), true),
        (WorkspaceRefusal::Locked(WorkspaceLock::Preparing), true),
        (WorkspaceRefusal::Changing, true),
        (folder("missing"), false),
        (folder("not a folder"), false),
        (folder("not absolute"), false),
        (WorkspaceRefusal::Locked(WorkspaceLock::Running), false),
        (WorkspaceRefusal::Locked(WorkspaceLock::Conversed), false),
    ];
    for (refusal, clearable) in cases {
        let label = format!("{refusal:?}");
        let host = FakeHost::new();
        host.with_agent("alpha", false, false);
        *host.workspace_answer.lock().unwrap() = Some(Err(refusal));
        let (table, _notify) = wiring(&host);

        let err = call(
            &table,
            "agent.setWorkspace",
            json!({ "target": "alpha", "cwd": "C:/w" }),
        )
        .expect_err(&label);

        assert_eq!(
            err.retry() == RetryMode::AfterCondition,
            clearable,
            "{label}: {:?}",
            err.retry()
        );
        assert_eq!(
            err.message()
                .ends_with("clear the cause, then repeat the same call"),
            clearable,
            "{label}: {}",
            err.message()
        );
    }
}

#[test]
fn set_workspace_rejects_blanks_and_resolves_the_target_first() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);
    for args in [
        json!({ "target": "alpha", "cwd": "  " }),
        json!({ "target": " ", "cwd": "C:/new" }),
    ] {
        let err = call(&table, "agent.setWorkspace", args.clone()).expect_err("blank");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{args}");
    }
    let err = call(
        &table,
        "agent.setWorkspace",
        json!({ "target": "ghost", "cwd": "C:/new" }),
    )
    .expect_err("no such agent");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert!(host.workspace_calls.lock().unwrap().is_empty());
}

/// `agent.noticesShown` resolves its target, hands the token to the host as given and answers whether the record
/// changed — without a roster notification; an unknown target is NOT_FOUND before the host is asked.
// ADR-0491
#[test]
fn notices_shown_hands_the_token_to_the_host_and_announces_nothing() {
    let host = FakeHost::new();
    let id = host.with_agent("alpha", false, false);
    let (table, notify) = wiring(&host);

    for answer in [true, false] {
        *host.notices_shown_answer.lock().unwrap() = answer;
        let out = call(
            &table,
            "agent.noticesShown",
            json!({ "target": "alpha", "token": "t-1" }),
        )
        .expect("answered");
        assert_eq!(out, json!({ "recorded": answer }));
    }
    assert_eq!(
        *host.notices_shown_calls.lock().unwrap(),
        vec![(id, "t-1".to_string()), (id, "t-1".to_string())]
    );
    assert_eq!(*notify.calls.lock().unwrap(), 0);

    let err = call(
        &table,
        "agent.noticesShown",
        json!({ "target": "nobody", "token": "t-1" }),
    )
    .expect_err("unknown");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert_eq!(host.notices_shown_calls.lock().unwrap().len(), 2);
}

#[test]
fn duplicate_registers_through_the_host_and_announces() {
    let host = FakeHost::new();
    let id = host.with_agent("alpha", false, false);
    let (table, notify) = wiring(&host);

    let out = call(&table, "agent.duplicate", json!({ "target": "alpha" })).expect("copied");

    assert_eq!(out["name"], "alpha(1)");
    assert_eq!(out["state"], AGENT_STATE_SLEEPING);
    assert_ne!(out["agent_id"], id.to_string());
    assert_eq!(*host.duplicate_calls.lock().unwrap(), vec![id]);
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// A `Program` original is refused by its kind with a plain text, before the host is called — nothing registered or
/// announced (ADR-0448 decision 4: the removed policy used to refuse it).
// ADR-0448
#[test]
fn duplicate_refuses_a_program_original_by_its_kind() {
    let host = FakeHost::new();
    host.with_status_command(
        "sh",
        None,
        false,
        AgentLaunch::Program {
            program: "sh".into(),
            args: vec![],
        },
    );
    let (table, notify) = wiring(&host);
    let before = host.profiles.lock().unwrap().len();

    let err = call(&table, "agent.duplicate", json!({ "target": "sh" })).expect_err("a program");

    assert_eq!(
        (err.code(), err.message()),
        (
            ErrorCode::InvalidArgument,
            "agent 'sh' runs a plain program, not an agent harness, so it cannot be duplicated — nothing was created"
        )
    );
    assert!(host.duplicate_calls.lock().unwrap().is_empty());
    assert_eq!(
        host.profiles.lock().unwrap().len(),
        before,
        "no profile behind"
    );
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// The original's harness passes the door check: an unknown id and an untrusted third-party plugin harness are refused
/// with the unknown-harness wording before the host is called — no profile behind, nothing announced; a native original
/// is copied (ADR-0441 decision 3 · ADR-0448 decision 4).
// ADR-0448
#[test]
fn duplicate_refuses_an_unknown_or_untrusted_harness_like_an_unknown_id() {
    for (name, id) in [("gem", "gemini"), ("old", "retired")] {
        let host = FakeHost::new();
        host.with_status_command(
            name,
            None,
            false,
            AgentLaunch::harness(id, CoreAgentOutputFormat::Terminal, vec![]),
        );
        let (table, notify) =
            wiring_with_harnesses(&host, FakeHarnesses::with_an_untrusted_plugin());
        let before = host.profiles.lock().unwrap().len();

        let err = call(&table, "agent.duplicate", json!({ "target": name })).expect_err(id);

        assert_eq!(
            (err.code(), err.message()),
            (
                ErrorCode::InvalidArgument,
                format!("unknown variant `{id}`, expected `claude` or `codex`").as_str()
            ),
            "{id}"
        );
        assert!(host.duplicate_calls.lock().unwrap().is_empty(), "{id}");
        assert_eq!(
            host.profiles.lock().unwrap().len(),
            before,
            "{id}: no profile behind"
        );
        assert_eq!(*notify.calls.lock().unwrap(), 0, "{id}");
    }

    let host = FakeHost::new();
    host.with_status_command(
        "cx",
        None,
        false,
        AgentLaunch::harness("codex", CoreAgentOutputFormat::Terminal, vec![]),
    );
    let (table, notify) = wiring_with_harnesses(&host, FakeHarnesses::with_an_untrusted_plugin());
    call(&table, "agent.duplicate", json!({ "target": "cx" }))
        .expect("a native original is copied");
    assert_eq!(host.duplicate_calls.lock().unwrap().len(), 1);
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// The bus cwd arm creates the harness and mode it is given (any spelling of the id; no mode = the harness's default),
/// refuses an unknown id with the unknown-harness wording before the host, and refuses `harness` · `mode` on a
/// wake.
// ADR-0441
#[test]
fn the_bus_cwd_arm_creates_the_backend_and_mode_it_is_given() {
    for (args, expected) in [
        (
            json!({ "harness": "CLAUDE" }),
            AgentLaunch::harness("claude", NEW_AGENT_OUTPUT_FORMAT, vec![]),
        ),
        (
            json!({ "harness": " Codex ", "mode": "Terminal" }),
            AgentLaunch::harness("codex", CoreAgentOutputFormat::Terminal, vec![]),
        ),
        (
            json!({ "harness": "claude", "mode": "StreamJson" }),
            AgentLaunch::harness("claude", CoreAgentOutputFormat::StreamJson, vec![]),
        ),
    ] {
        let host = FakeHost::new();
        let (table, _notify) = wiring(&host);
        let mut request = json!({ "cwd": "C:/work/gamma" });
        for (key, value) in args.as_object().unwrap() {
            request[key] = value.clone();
        }
        call(&table, "agent.spawn", request.clone()).unwrap_or_else(|e| panic!("{request}: {e:?}"));
        let creates = host.creates.lock().unwrap();
        assert_eq!(creates[0].0.command, expected, "{request}");
    }

    let host = FakeHost::new();
    let (table, notify) = wiring(&host);
    let err = call(
        &table,
        "agent.spawn",
        json!({ "cwd": "C:/work/gamma", "harness": "gemini" }),
    )
    .expect_err("unknown");
    assert_eq!(
        (err.code(), err.message()),
        (
            ErrorCode::InvalidArgument,
            "unknown variant `gemini`, expected `claude` or `codex`"
        )
    );
    assert!(host.creates.lock().unwrap().is_empty());
    assert_eq!(*notify.calls.lock().unwrap(), 0);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "target": "gamma", "harness": "codex" }),
    )
    .expect_err("a wake takes no backend");
    assert_eq!(err.code(), ErrorCode::InvalidArgument, "{}", err.message());
}

/// ★Without `harness` the bus cwd arm creates nothing★ — the missing-harness refusal, before the registry or the host is
/// asked; a blank one is no choice either (the shell's `agent.spawnInto` answers it the same); no creation door picks a
/// harness for the caller (ADR-0448 decision 1).
// ADR-0448
#[test]
fn the_bus_cwd_arm_refuses_a_missing_backend_instead_of_defaulting() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);
    for request in [
        json!({ "cwd": "C:/work/gamma", "name": "gamma" }),
        json!({ "cwd": "C:/work/gamma", "name": "gamma", "harness": "" }),
        json!({ "cwd": "C:/work/gamma", "name": "gamma", "harness": "  " }),
    ] {
        let err = call(&table, "agent.spawn", request.clone())
            .expect_err("not choosing is not choosing a harness");
        assert_eq!(
            (err.code(), err.message()),
            (ErrorCode::InvalidArgument, MISSING_HARNESS),
            "{request}"
        );
    }
    assert!(
        host.creates.lock().unwrap().is_empty(),
        "the host was not called"
    );
    assert!(host.rows.lock().unwrap().is_empty(), "nothing registered");
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// The bus cwd arm refuses an untrusted third-party plugin harness exactly like an unknown id — no profile behind
/// (ADR-0441 decision 3 · ADR-0448 decision 4).
// ADR-0448
#[test]
fn the_bus_cwd_arm_refuses_an_untrusted_harness_like_an_unknown_id() {
    let host = FakeHost::new();
    let (table, notify) = wiring_with_harnesses(&host, FakeHarnesses::with_an_untrusted_plugin());
    for word in ["gemini", " Gemini ", "retired"] {
        let err = call(
            &table,
            "agent.spawn",
            json!({ "cwd": "C:/work/gamma", "harness": word }),
        )
        .expect_err(word);
        assert_eq!(
            (err.code(), err.message()),
            (
                ErrorCode::InvalidArgument,
                format!(
                    "unknown variant `{}`, expected `claude` or `codex`",
                    word.trim()
                )
                .as_str()
            ),
            "{word:?}"
        );
    }
    assert!(
        host.creates.lock().unwrap().is_empty(),
        "the host was not called"
    );
    assert!(host.rows.lock().unwrap().is_empty(), "no profile behind");
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// `agent.new` refuses an untrusted third-party plugin harness exactly like an unknown id — with the unknown-harness
/// wording, registering nothing (ADR-0441: no profile that could never wake).
#[test]
fn new_refuses_an_untrusted_harness_like_an_unknown_id() {
    let mut rows = builtin_rows();
    rows.push(HarnessListing {
        id: "gemini".into(),
        name: "Gemini".into(),
        source: HarnessSource::Plugin,
        selectable: false,
        selectable_why: Some("later".into()),
        modes: vec![],
        plugin: Some("g".into()),
        folder: Some("D:/plugins/g".into()),
        state: HarnessListState::Ready,
        icon: None,
    });
    let host = FakeHost::new();
    let (table, notify) = wiring_with_harnesses(&host, FakeHarnesses(rows));
    let err = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/x", "harness": "Gemini" }),
    )
    .expect_err("not yet");
    assert_eq!(
        (err.code(), err.message()),
        (
            ErrorCode::InvalidArgument,
            "unknown variant `Gemini`, expected `claude` or `codex`"
        )
    );
    assert!(host.rows.lock().unwrap().is_empty());
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// Both bus creation doors refuse a mode the harness does not launch in with one sentence in the caller's mode words —
/// nothing registered (ADR-0441).
#[test]
fn the_bus_doors_refuse_a_mode_in_the_callers_words() {
    for verb in ["agent.new", "agent.spawn"] {
        let mut rows = builtin_rows();
        rows.iter_mut()
            .find(|row| row.id == "claude")
            .unwrap()
            .modes = vec!["chat".to_owned()];
        let host = FakeHost::new();
        let (table, notify) = wiring_with_harnesses(&host, FakeHarnesses(rows));
        let err = call(
            &table,
            verb,
            json!({ "cwd": "C:/x", "harness": "claude", "mode": "Terminal" }),
        )
        .expect_err("claude launches only in chat here");
        assert_eq!(
            (err.code(), err.message()),
            (
                ErrorCode::InvalidArgument,
                "agent harness 'claude' does not launch in Terminal mode now (it launches in: StreamJson) — nothing was created."
            ),
            "{verb}"
        );
        assert!(host.rows.lock().unwrap().is_empty(), "{verb}");
        assert_eq!(*notify.calls.lock().unwrap(), 0, "{verb}");
    }
}

/// `agent.newProgram` registers a plain program asleep — no id check, a `Program` launch with its arguments.
// ADR-0441
#[test]
fn new_program_registers_a_program_asleep() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);
    let out = call(
        &table,
        "agent.newProgram",
        json!({ "cwd": r#"C:\work\p"#, "program": "cmd.exe", "args": ["/k", "echo hi"], "name": "tool" }),
    )
    .expect("registers");
    assert_eq!(out["state"], "sleeping");
    assert_eq!(out["name"], "tool");
    let id = AgentId::parse_str(out["agent_id"].as_str().unwrap()).unwrap();
    let stored = host.profiles.lock().unwrap()[&id].clone();
    assert_eq!(
        stored.command,
        AgentLaunch::program("cmd.exe", vec!["/k".into(), "echo hi".into()])
    );
    assert!(
        !stored.default_preset && stored.presets.is_empty(),
        "a program reads no presets — none is stored, as the window's create stores none"
    );
    assert_eq!(stored.cwd, PathBuf::from("C:/work/p"));
    assert_eq!(*notify.calls.lock().unwrap(), 1);

    let err = call(
        &table,
        "agent.newProgram",
        json!({ "cwd": "C:/x", "program": " " }),
    )
    .expect_err("a blank program");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
}

#[test]
fn duplicate_refusals_map_like_a_create_and_announce_nothing() {
    let cases = [
        (
            PtyError::RosterFull {
                current: 512,
                limit: 512,
            },
            ErrorCode::Conflict,
        ),
        (
            PtyError::Unsupported("name suffix space exhausted".into()),
            ErrorCode::Conflict,
        ),
        (
            PtyError::NotFound(uuid::Uuid::new_v4()),
            ErrorCode::NotFound,
        ),
        (
            PtyError::Store(StoreError::Io(std::io::Error::other("disk full"))),
            ErrorCode::Internal,
        ),
    ];
    for (error, code) in cases {
        let label = error.to_string();
        let host = FakeHost::new();
        host.with_agent("alpha", false, false);
        *host.duplicate_answer.lock().unwrap() = Some(Err(error));
        let (table, notify) = wiring(&host);

        let err = call(&table, "agent.duplicate", json!({ "target": "alpha" })).expect_err(&label);

        assert_eq!(err.code(), code, "{label}: {}", err.message());
        assert_eq!(*notify.calls.lock().unwrap(), 0, "{label}");
    }
}

/// With `cwd` the agent exists before its start fails, so the answer stays `INTERNAL` — a `CONFLICT` would release
/// the request id and the same id's retry would create a second agent (ADR-0122). Every such answer names the
/// created agent in `args.agent_id` (a block adds its reasons) so the recovery starts that one. The text carries
/// no instruction but its tail: no "try again" (it reads as "create again"), and a block says fix first — waiting
/// does not clear it.
#[test]
fn a_start_failure_after_the_create_stays_internal_and_names_the_created_agent() {
    const AGAIN: &str = "start it again by that name (in a moment) instead of creating another";
    const FIX_FIRST: &str =
        "fix the listed items first, then start it by that name instead of creating another";
    let cases = [
        (
            PtyError::LaunchBlocked(blocked()),
            blocked().to_args(),
            FIX_FIRST,
        ),
        (PtyError::LaunchRaced, serde_json::Map::new(), AGAIN),
        (
            PtyError::SpawnFailed("fake".into()),
            serde_json::Map::new(),
            AGAIN,
        ),
        (
            PtyError::Store(StoreError::Io(std::io::Error::other("disk full"))),
            serde_json::Map::new(),
            AGAIN,
        ),
    ];
    for (error, mut want, tail) in cases {
        let host = FakeHost::new();
        *host.start_error.lock().unwrap() = Some(error);
        let (table, notify) = wiring(&host);

        let err = call(
            &table,
            "agent.spawn",
            json!({ "harness": "claude", "cwd": "C:/work/gamma", "name": "gamma" }),
        )
        .expect_err("the launch is refused after the create");

        let message = err.message();
        assert_eq!(err.code(), ErrorCode::Internal, "{message}");
        let rows = host.rows.lock().unwrap();
        assert_eq!(rows.len(), 1, "the created agent stays");
        want.insert("agent_id".into(), rows[0].id.to_string().into());
        assert_eq!(err.args(), Some(&want), "{message}");
        assert!(
            message.contains("was created but did not start") && message.ends_with(tail),
            "{message}"
        );
        assert!(!message.contains("try again"), "{message}");
        assert_eq!(
            message.matches("fix the listed items").count(),
            usize::from(tail == FIX_FIRST),
            "{message}"
        );
        assert_eq!(
            *notify.calls.lock().unwrap(),
            1,
            "once, after the activation"
        );
    }
}

/// The success answer carries the activation's notices as rows of the [`notice_row`] shape (`line` is `null`
/// when the notice names none), and an empty list when there are none.
#[test]
fn the_spawn_answer_carries_the_launch_notices_as_rows() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    let quiet = call(&table, "agent.spawn", json!({ "target": "alpha" })).expect("wake");
    assert_eq!(quiet["notices"], json!([]), "{quiet}");

    let lined = Reason {
        code: "omitted".into(),
        args: json!({ "names": ["a.md"], "harness": "codex" }),
        line: Some(4),
    };
    let bare = Reason {
        code: "other".into(),
        args: json!({}),
        line: None,
    };
    *host.start_notices.lock().unwrap() = vec![lined.clone(), bare.clone()];
    let out = call(
        &table,
        "agent.spawn",
        json!({ "harness": "claude", "cwd": "C:/work/gamma" }),
    )
    .expect("create + start");

    let mut bare_row = notice_row(&bare);
    bare_row["line"] = serde_json::Value::Null;
    assert_eq!(
        out["notices"],
        json!([notice_row(&lined), bare_row]),
        "{out}"
    );
}

// ── The one creation body (TRD S25 step 20 — ADR-0348) ──

fn new_agent<'a>(backend: &str, harnesses: &'a FakeHarnesses) -> NewAgent<'a> {
    new_agent_in(backend, None, harnesses)
}

/// [`new_agent`] with a given mode.
fn new_agent_in<'a>(
    backend: &str,
    mode: Option<CoreAgentOutputFormat>,
    harnesses: &'a FakeHarnesses,
) -> NewAgent<'a> {
    NewAgent {
        cwd: "C:/work/gamma".into(),
        name: Some("gamma".into()),
        launch: NewLaunch::Harness {
            harness: backend.to_owned(),
            mode,
            extra_args: Vec::new(),
        },
        harnesses,
        delivery: NoticeDelivery::Delivered,
        origin: LaunchOrigin::Other,
        attach: NewAgentAttach::Setting,
    }
}

/// A block found before the add creates nothing, so it is a `CONFLICT` — the daemon releases the request id and the
/// fixed retry runs — carrying every reason, with no notify and no row.
#[test]
fn a_cwd_launch_blocked_before_the_add_is_a_conflict_that_creates_nothing() {
    let host = FakeHost::new();
    *host.create_fails.lock().unwrap() = Some(PtyError::LaunchBlocked(blocked()));
    let (table, notify) = wiring(&host);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "harness": "claude", "cwd": r#"C:\work\gamma"#, "name": "gamma" }),
    )
    .expect_err("the launch is blocked before the add");

    let message = err.message();
    assert_eq!(err.code(), ErrorCode::Conflict, "{message}");
    assert_eq!(err.retry(), RetryMode::Never, "{message}");
    assert_eq!(err.args(), Some(&blocked().to_args()), "{message}");
    assert!(
        message.starts_with(&format!(
            "{LAUNCH_REFUSAL} for a new agent in 'C:/work/gamma'"
        )) && message.contains("2 reason(s)")
            && message.contains("nothing was created")
            && message.ends_with("fix the listed items, then try again"),
        "{message}"
    );
    assert!(host.rows.lock().unwrap().is_empty(), "nothing registered");
    assert!(host.started.lock().unwrap().is_empty(), "nothing started");
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// *Defensive* — the real pre-create check returns only a block; the mapping stays total for a race.
#[test]
fn a_cwd_launch_raced_before_the_add_is_a_conflict_to_try_again() {
    let host = FakeHost::new();
    *host.create_fails.lock().unwrap() = Some(PtyError::LaunchRaced);
    let (table, notify) = wiring(&host);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "harness": "claude", "cwd": "C:/work/gamma" }),
    )
    .expect_err("the launch raced before the add");

    let message = err.message();
    assert_eq!(err.code(), ErrorCode::Conflict, "{message}");
    assert_eq!(err.retry(), RetryMode::AfterCondition, "{message}");
    assert_eq!(err.args(), None, "{message}");
    assert!(
        message.starts_with(&format!(
            "{LAUNCH_REFUSAL} for a new agent in 'C:/work/gamma'"
        )) && message.contains("nothing was created")
            && message.ends_with("try again"),
        "{message}"
    );
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// An id the registry does not accept — unknown, or an untrusted third-party plugin harness — is refused at the door
/// with the unknown-harness wording; the host is not called. Any spelling of a native id creates it.
// ADR-0441
#[test]
fn the_body_refuses_an_unknown_or_untrusted_id_at_the_door() {
    let mut rows = builtin_rows();
    rows.push(HarnessListing {
        id: "gemini".to_owned(),
        name: "Gemini".to_owned(),
        source: HarnessSource::Plugin,
        selectable: false,
        selectable_why: Some("later".to_owned()),
        modes: vec!["terminal".to_owned()],
        plugin: Some("g".to_owned()),
        folder: Some("D:/plugins/g".to_owned()),
        state: HarnessListState::Ready,
        icon: None,
    });
    let harnesses = FakeHarnesses(rows);
    for word in ["gemini", " Gemini ", "claud"] {
        let host = FakeHost::new();
        let refused = create_and_start(
            host.as_ref(),
            &FakeNotify::default(),
            new_agent(word, &harnesses),
        )
        .expect_err("refused at the door");
        let expected = format!(
            "unknown variant `{}`, expected `claude` or `codex`",
            word.trim()
        );
        assert!(
            matches!(&refused, CreateRefused::UnknownHarness { text, .. } if *text == expected),
            "{word:?}: {refused:?}"
        );
        assert!(host.creates.lock().unwrap().is_empty(), "{word:?}");
        let err = spawn_create_refusal(refused, "C:/work/gamma");
        assert_eq!(
            (err.code(), err.message()),
            (ErrorCode::InvalidArgument, expected.as_str())
        );
    }
    for word in ["claude", "CODEX", " Claude "] {
        let host = FakeHost::new();
        create_and_start(
            host.as_ref(),
            &FakeNotify::default(),
            new_agent(word, &harnesses),
        )
        .unwrap_or_else(|e| panic!("{word:?}: {e:?}"));
        assert_eq!(
            host.creates.lock().unwrap()[0].0.command.harness_id(),
            Some(word.trim().to_ascii_lowercase().as_str())
        );
    }
}

/// The body carries a harness launch's extra arguments into the stored launch, and creates a program by its kind with
/// no registry lookup (a registry that knows nothing still creates it); a blank program is refused before the host
/// with `agent.newProgram`'s words (ADR-0441).
// ADR-0441
#[test]
fn the_body_carries_extra_args_and_creates_a_program_by_its_kind() {
    let host = FakeHost::new();
    create_and_start(
        host.as_ref(),
        &FakeNotify::default(),
        NewAgent {
            launch: NewLaunch::Harness {
                harness: "codex".into(),
                mode: Some(CoreAgentOutputFormat::Terminal),
                extra_args: vec!["--foo".into()],
            },
            ..new_agent("codex", &FakeHarnesses::default())
        },
    )
    .expect("creates");
    assert_eq!(
        host.creates.lock().unwrap()[0].0.command,
        AgentLaunch::harness(
            "codex",
            CoreAgentOutputFormat::Terminal,
            vec!["--foo".into()]
        )
    );

    let nobody = FakeHarnesses(Vec::new());
    let host = FakeHost::new();
    create_and_start(
        host.as_ref(),
        &FakeNotify::default(),
        NewAgent {
            launch: NewLaunch::Program {
                program: "cmd.exe".into(),
                args: vec!["/k".into()],
            },
            ..new_agent("unused", &nobody)
        },
    )
    .expect("a program needs no registry");
    assert_eq!(
        host.creates.lock().unwrap()[0].0.command,
        AgentLaunch::program("cmd.exe", vec!["/k".into()])
    );

    let host = FakeHost::new();
    let notify = FakeNotify::default();
    let refused = create_and_start(
        host.as_ref(),
        &notify,
        NewAgent {
            launch: NewLaunch::Program {
                program: " ".into(),
                args: vec![],
            },
            ..new_agent("unused", &nobody)
        },
    )
    .expect_err("a blank program");
    match refused {
        CreateRefused::BlankProgram { text } => {
            assert_eq!(Some(text), blank_program_refusal(""));
        }
        other => panic!("a blank-program refusal expected: {other:?}"),
    }
    assert!(
        host.creates.lock().unwrap().is_empty(),
        "the host was not called"
    );
    assert_eq!(*notify.calls.lock().unwrap(), 0);
    assert!(blank_program_refusal("x").is_none());
}

/// A mode the harness does not launch in is refused before the host — nothing registered.
// ADR-0441
#[test]
fn the_body_refuses_a_mode_the_harness_does_not_launch_in() {
    let mut rows = builtin_rows();
    rows[0].modes = vec!["chat".to_owned()];
    let harnesses = FakeHarnesses(rows);
    let host = FakeHost::new();
    let refused = create_and_start(
        host.as_ref(),
        &FakeNotify::default(),
        new_agent_in("claude", Some(CoreAgentOutputFormat::Terminal), &harnesses),
    )
    .expect_err("claude launches only in chat here");
    assert!(
        matches!(&refused, CreateRefused::Mode { reason }
            if reason == "agent harness 'claude' does not launch in Terminal mode now (it launches in: StreamJson)"),
        "{refused:?}"
    );
    assert!(host.creates.lock().unwrap().is_empty());
}

/// One roster notify, after the activation, exactly when the agent was registered — a start (1), a start failure
/// after the add (1, the asleep row and its last failure reach the screen only this way), a refusal before the add
/// (0).
#[test]
fn the_body_announces_the_roster_once_exactly_when_it_registered_an_agent() {
    let started = FakeHost::new();
    let notify = FakeNotify::default();
    create_and_start(
        started.as_ref(),
        &notify,
        new_agent("claude", &FakeHarnesses::default()),
    )
    .expect("starts");
    assert_eq!(*notify.calls.lock().unwrap(), 1, "a start");

    let asleep = FakeHost::new();
    *asleep.start_fails.lock().unwrap() = true;
    let notify = FakeNotify::default();
    let refused = create_and_start(
        asleep.as_ref(),
        &notify,
        new_agent("claude", &FakeHarnesses::default()),
    )
    .expect_err("the start fails after the add");
    let rows = asleep.rows.lock().unwrap();
    match refused {
        CreateRefused::CreatedAsleep { id, name, .. } => {
            assert_eq!(id, rows[0].id, "the registered agent");
            assert_eq!(name, "gamma", "its registered name");
        }
        other => panic!("created asleep expected: {other:?}"),
    }
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "a start failure after the add"
    );

    let not_created = FakeHost::new();
    *not_created.create_fails.lock().unwrap() = Some(PtyError::RosterFull {
        current: 40,
        limit: 40,
    });
    let notify = FakeNotify::default();
    let refused = create_and_start(
        not_created.as_ref(),
        &notify,
        new_agent("claude", &FakeHarnesses::default()),
    )
    .expect_err("refused before the add");
    assert!(
        matches!(
            refused,
            CreateRefused::NotCreated(PtyError::RosterFull { .. })
        ),
        "{refused:?}"
    );
    assert_eq!(*notify.calls.lock().unwrap(), 0, "a refusal before the add");
}

/// The body hands the caller's delivery to the host as given — a withheld caller must not mark the set as shown.
#[test]
fn the_body_passes_the_callers_delivery_to_the_host() {
    for delivery in [NoticeDelivery::Withheld, NoticeDelivery::Delivered] {
        let host = FakeHost::new();
        create_and_start(
            host.as_ref(),
            &FakeNotify::default(),
            NewAgent {
                delivery,
                ..new_agent("claude", &FakeHarnesses::default())
            },
        )
        .expect("creates");
        let creates = host.creates.lock().unwrap();
        assert_eq!(creates.len(), 1);
        assert_eq!(creates[0].1, delivery);
    }
}

/// The body hands the caller's origin to the host as given — only a screen create keeps a launch refusal.
#[test]
fn the_body_passes_the_callers_origin_to_the_host() {
    for origin in [LaunchOrigin::Screen, LaunchOrigin::Other] {
        let host = FakeHost::new();
        let harnesses = FakeHarnesses::default();
        create_and_start(
            host.as_ref(),
            &FakeNotify::default(),
            NewAgent {
                origin,
                ..new_agent("claude", &harnesses)
            },
        )
        .expect("creates");
        let creates = host.creates.lock().unwrap();
        assert_eq!(creates.len(), 1);
        assert_eq!(creates[0].2, origin);
    }
}

/// A created-asleep answer names the agent by the name it was registered under, which can differ from the
/// requested one (roster uniqueness suffix) — the caller wakes it by that name.
#[test]
fn a_created_asleep_answer_names_the_registered_name_not_the_requested_one() {
    // Registers the agent under a suffixed name (as the real roster does when the name is taken), then fails to
    // start it.
    struct SuffixesThenFails(Arc<FakeHost>);
    impl AgentCommandHost for SuffixesThenFails {
        fn roster(&self) -> Vec<AgentRosterRow> {
            self.0.roster()
        }
        fn store_status(&self) -> StoreStatus {
            self.0.store_status()
        }
        fn new_agent_preset(&self) -> NewAgentPreset {
            self.0.new_agent_preset()
        }
        fn default_preset_present(&self) -> bool {
            self.0.default_preset_present()
        }
        fn set_new_agent_preset(
            &self,
            next: NewAgentPreset,
            still: &dyn Fn() -> bool,
        ) -> Result<Option<bool>, StoreError> {
            self.0.set_new_agent_preset(next, still)
        }
        fn agent_snapshot(&self, id: AgentId) -> Option<AgentProfile> {
            self.0.agent_snapshot(id)
        }
        fn create_agent(&self, profile: AgentProfile) -> Result<AgentProfile, PtyError> {
            self.0.create_agent(profile)
        }
        fn create_agent_if(
            &self,
            profile: AgentProfile,
            still: &dyn Fn(&NewAgentPreset) -> bool,
        ) -> Result<Option<AgentProfile>, PtyError> {
            ask_then_create(self, profile, still)
        }
        fn activate_profile(
            &self,
            profile: &AgentProfile,
            mode: SpawnMode,
            call: &CallCtx,
        ) -> Result<StartedAgent, PtyError> {
            self.0.activate_profile(profile, mode, call)
        }

        fn activation_mode(
            &self,
            profile: &AgentProfile,
            call: &CallCtx,
        ) -> Result<SpawnMode, PtyError> {
            self.0.activation_mode(profile, call)
        }
        fn create_and_activate(
            &self,
            profile: &AgentProfile,
            _delivery: NoticeDelivery,
            _origin: LaunchOrigin,
            _still: &dyn Fn(&NewAgentPreset) -> bool,
        ) -> Result<Activated, NotStarted> {
            let mut registered = profile.clone();
            registered.display_name = Some("gamma(2)".into());
            self.0
                .create_agent(registered)
                .map_err(|error| NotStarted {
                    error,
                    created: false,
                })?;
            Err(NotStarted {
                error: PtyError::SpawnFailed("fake".into()),
                created: true,
            })
        }
        fn rename_agent(
            &self,
            id: AgentId,
            display_name: Option<String>,
        ) -> Result<RenameOutcome, PtyError> {
            self.0.rename_agent(id, display_name)
        }
        fn reparent_agent(
            &self,
            child: AgentId,
            parent: Option<AgentId>,
        ) -> Result<Reparent, PtyError> {
            self.0.reparent_agent(child, parent)
        }
        fn set_workspace(&self, id: AgentId, cwd: &str) -> Result<WorkspaceSet, WorkspaceRefusal> {
            self.0.set_workspace(id, cwd)
        }
        fn duplicate_agent(&self, id: AgentId) -> Result<AgentProfile, PtyError> {
            self.0.duplicate_agent(id)
        }
        fn notices_shown(&self, id: AgentId, token: &str) -> bool {
            self.0.notices_shown(id, token)
        }
        fn list_queued_inputs(&self, id: AgentId) -> Option<QueuedListing> {
            self.0.list_queued_inputs(id)
        }
        fn cancel_queued_input(
            &self,
            id: AgentId,
            input_id: &str,
        ) -> Result<CancelOutcome, CancelError> {
            self.0.cancel_queued_input(id, input_id)
        }
        fn interrupt_agent(&self, id: AgentId) -> Result<(), PtyError> {
            self.0.interrupt_agent(id)
        }
    }

    let host = FakeHost::new();
    let refused = create_and_start(
        &SuffixesThenFails(Arc::clone(&host)),
        &FakeNotify::default(),
        new_agent("claude", &FakeHarnesses::default()),
    )
    .expect_err("the start fails after the add");
    let id = host.rows.lock().unwrap()[0].id;
    match &refused {
        CreateRefused::CreatedAsleep { id: got, name, .. } => {
            assert_eq!(*got, id);
            assert_eq!(
                name, "gamma(2)",
                "the registered name, not the requested 'gamma'"
            );
        }
        other => panic!("created asleep expected: {other:?}"),
    }
    let err = spawn_create_refusal(refused, "C:/work/gamma");
    assert!(
        err.message().starts_with(&format!(
            "agent 'gamma(2)' ({id}) was created but did not start"
        )),
        "{}",
        err.message()
    );
}

/// Door ③: the bus cwd arm hands the table's registry to the body — the id check and the modes are read through it.
/// Pinned in the source; the behaviour is `the_bus_cwd_arm_creates_the_backend_and_mode_it_is_given`.
// ADR-0348
// ADR-0441
#[test]
fn the_bus_cwd_arm_hands_the_production_registry_to_the_body() {
    let src = include_str!("spawn.rs");
    let production = src.split("mod tests {").next().expect("production part");
    let arm: String = production
        .split("fn verb_spawn(")
        .nth(1)
        .expect("`verb_spawn` body")
        .split("fn wake_existing(")
        .next()
        .expect("up to the next function")
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .collect::<String>()
        .split_whitespace()
        .collect();
    assert!(
        arm.contains("create_and_start(") && arm.contains("harnesses,"),
        "the bus cwd arm does not hand the registry to the body: {arm}"
    );
}

/// A bus wake runs on one launch budget: the mode decision and the activation get the same one (ADR-0441) — pinned in the
/// source, since the fake host does not read deadlines.
// ADR-0441
#[test]
fn a_bus_wake_hands_one_launch_budget_to_the_mode_decision_and_the_activation() {
    let src = include_str!("spawn.rs");
    let production = src.split("mod tests {").next().expect("production part");
    let wake: String = production
        .split("fn wake_existing(")
        .nth(1)
        .expect("`wake_existing` body")
        .split("pub struct NewAgent")
        .next()
        .expect("up to the next item")
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .collect::<String>()
        .split_whitespace()
        .collect();
    assert_eq!(wake.matches("launch_budget()").count(), 1, "{wake}");
    assert!(
        wake.contains(".activation_mode(&profile,&call)")
            && wake.contains("host.activate_profile(&profile,mode,&call)"),
        "the wake does not hand one budget to both calls: {wake}"
    );
}

/// Without a mode the body fills one shared default for every native harness — [`NEW_AGENT_OUTPUT_FORMAT`] is its only
/// home (its literal is pinned by `the_new_agent_default_output_format_is_pinned_to_a_literal`); a given mode is carried.
#[test]
fn the_body_builds_one_shared_default_launch_command_for_every_backend() {
    let harnesses = FakeHarnesses::default();
    for id in ["claude", "codex"] {
        for (given, built) in [
            (None, NEW_AGENT_OUTPUT_FORMAT),
            (
                Some(CoreAgentOutputFormat::Terminal),
                CoreAgentOutputFormat::Terminal,
            ),
            (
                Some(CoreAgentOutputFormat::StreamJson),
                CoreAgentOutputFormat::StreamJson,
            ),
        ] {
            let host = FakeHost::new();
            create_and_start(
                host.as_ref(),
                &FakeNotify::default(),
                new_agent_in(id, given, &harnesses),
            )
            .expect("creates");
            let creates = host.creates.lock().unwrap();
            assert_eq!(
                creates[0].0.command,
                AgentLaunch::harness(id, built, vec![]),
                "{id} {given:?}"
            );
        }
    }
}

/// The created-asleep text names the agent, carries the cause without an instruction, and ends with the one next
/// step — fix first for a block (waiting does not clear it), start it again by that name otherwise.
#[test]
fn created_but_not_started_names_the_agent_and_says_what_to_do_per_error_kind() {
    let id = AgentId::new_v4();
    let head = format!("agent 'gamma' ({id}) was created but did not start: ");
    const AGAIN: &str = " — it is registered and asleep, so start it again by that name (in a moment) instead of creating another";
    let cases = [
        (
            PtyError::LaunchBlocked(blocked()),
            format!(
                "{} — it is registered and asleep, so fix the listed items first, then start it by that name instead of creating another",
                launch_blocked_reason(&blocked())
            ),
        ),
        (
            PtyError::LaunchRaced,
            format!("{LAUNCH_RACED_CAUSE}{AGAIN}"),
        ),
        (
            PtyError::Store(StoreError::Refused(crate::profile::Refusal::Unreadable)),
            format!("{PROFILES_FILE} could not be read just now and was not overwritten{AGAIN}"),
        ),
        (
            PtyError::SpawnFailed("os error 267".into()),
            format!("spawn failed: os error 267{AGAIN}"),
        ),
    ];
    for (error, tail) in cases {
        assert_eq!(
            created_but_not_started("gamma", id, &error),
            format!("{head}{tail}"),
            "{error:?}"
        );
    }
}

#[test]
fn new_registers_a_sleeping_agent() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/work/delta", "harness": "Claude" }),
    )
    .expect("register");
    assert_eq!(out["state"], "sleeping");
    assert!(host.started.lock().unwrap().is_empty(), "does not launch");
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "announces the roster change"
    );
}

// ── `agent.new {presets}` (ADR-0386 decision 5) ────────────────────────────────────────────────────

/// With `presets`, the library judges them over the profile about to be created with nothing attached (the
/// Default slot off — the list is exactly what it gets, ADR-0490 decision 5) with the given root generation, before
/// anything is registered; the agent is created holding exactly the attachments the judgement accepted, and the
/// answer carries its skips as judged.
#[test]
fn new_with_presets_creates_the_agent_with_the_judged_attachments_and_answers_the_skips() {
    let host = FakeHost::new();
    let skipped = json!([{ "item": "M.yaml", "code": "not-found", "args": { "path": "M.yaml" }, "line": null }]);
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": false, "presets": ["team/P.yaml", "Q.yaml"], "skipped": skipped,
    })));
    let (table, notify) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.new",
        json!({
            "cwd": "C:/work/delta", "harness": "Claude",
            "presets": ["team/P.yaml", "M.yaml", "Q.yaml"], "root_generation": 41,
        }),
    )
    .expect("register");

    assert_eq!(
        library.calls(),
        vec![(
            "judge_new_presets",
            json!({
                "profile": { "default_preset": false, "presets": [] },
                "presets": ["team/P.yaml", "M.yaml", "Q.yaml"], "root_generation": 41,
            })
        )]
    );
    let id = AgentId::parse_str(out["agent_id"].as_str().expect("an id")).expect("a uuid");
    let created = host.profiles.lock().unwrap()[&id].clone();
    let attached: Vec<&str> = created.presets.iter().map(|p| p.path.as_str()).collect();
    assert_eq!(
        (created.default_preset, attached),
        (false, vec!["team/P.yaml", "Q.yaml"]),
        "created with the accepted list"
    );
    assert_eq!(out["skipped"], skipped);
    assert_eq!(out["state"], "sleeping");
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

// ── "Preset attached to new agents" (ADR-0490) ─────────────────────────────────────────────────────────

/// The attachments a created profile holds — the Default slot and the attached paths.
fn attachments_of(profile: &AgentProfile) -> (bool, Vec<String>) {
    let paths = profile.presets.iter().map(|p| p.path.clone()).collect();
    (profile.default_preset, paths)
}

/// ADR-0490 decisions 4 · 7: without `presets`, `agent.new` creates the agent with the setting — unset = the
/// Default slot only, a user preset = that one row with the Default slot off, none = nothing — and asks the
/// library nothing.
#[test]
fn new_without_presets_attaches_the_new_agent_preset_setting() {
    let cases = [
        (NewAgentPreset::Unset, (true, vec![])),
        (
            NewAgentPreset::Path("team/P.yaml".into()),
            (false, vec!["team/P.yaml".to_owned()]),
        ),
        (NewAgentPreset::None, (false, vec![])),
    ];
    for (setting, expected) in cases {
        let host = FakeHost::new();
        *host.new_agent_preset.lock().unwrap() = setting.clone();
        let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({})));
        let (table, _) =
            wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

        let out = call(
            &table,
            "agent.new",
            json!({ "cwd": "C:/work/delta", "harness": "Claude" }),
        )
        .expect("register");

        let id = AgentId::parse_str(out["agent_id"].as_str().unwrap()).unwrap();
        let created = host.profiles.lock().unwrap()[&id].clone();
        assert_eq!(attachments_of(&created), expected, "{setting:?}");
        assert!(library.calls().is_empty(), "{setting:?}: nothing judged");
    }
}

/// FIX 5 · ADR-0520 decision 6: `agent.new` and `agent.spawn --cwd` without `presets`, the setting unset, create
/// the agent with no Default slot while the host says the default preset is missing.
#[test]
fn new_and_spawn_cwd_give_no_default_slot_while_the_default_preset_is_missing() {
    for verb in ["agent.new", "agent.spawn"] {
        let host = FakeHost::new();
        *host.default_preset_missing.lock().unwrap() = true;
        let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({})));
        let (table, _) =
            wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

        let args = match verb {
            "agent.new" => json!({ "cwd": "C:/work/delta", "harness": "Claude" }),
            _ => json!({ "cwd": "C:/work/delta", "harness": "claude" }),
        };
        let out = call(&table, verb, args).expect("created");

        let created = match verb {
            "agent.new" => {
                let id = AgentId::parse_str(out["agent_id"].as_str().unwrap()).unwrap();
                host.profiles.lock().unwrap()[&id].clone()
            }
            _ => host.creates.lock().unwrap()[0].0.clone(),
        };
        assert_eq!(attachments_of(&created), (false, vec![]), "{verb}");
    }
}

/// ADR-0490 decision 4: `agent.spawn --cwd` without `presets` creates the agent with the setting, judges nothing
/// and answers `attached` null and no skips.
#[test]
fn spawn_cwd_without_presets_attaches_the_new_agent_preset_setting() {
    let host = FakeHost::new();
    *host.new_agent_preset.lock().unwrap() = NewAgentPreset::Path("team/P.yaml".into());
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({})));
    let (table, _) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.spawn",
        json!({ "cwd": "C:/work/gamma", "harness": "claude" }),
    )
    .expect("starts");

    let created = host.creates.lock().unwrap()[0].0.clone();
    assert_eq!(
        attachments_of(&created),
        (false, vec!["team/P.yaml".to_owned()])
    );
    assert_eq!(out["attached"], json!(null));
    assert_eq!(out["skipped"], json!([]));
    assert!(library.calls().is_empty());
}

/// ADR-0490 decision 5: `agent.spawn --cwd --presets` judges the list over the new profile with nothing attached
/// (no root generation) and creates exactly what was accepted — the setting plays no part; a mixed list answers
/// what was attached (the Default slot first) and the skips in `agent.new`'s shape.
#[test]
fn spawn_cwd_with_presets_attaches_exactly_the_accepted_ones_and_answers_the_skips() {
    let host = FakeHost::new();
    *host.new_agent_preset.lock().unwrap() = NewAgentPreset::Path("team/Other.yaml".into());
    let skipped = json!([{ "item": "M.yaml", "code": "not-found", "args": { "path": "M.yaml" }, "line": null }]);
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": true, "presets": ["team/P.yaml"], "skipped": skipped,
    })));
    let (table, _) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.spawn",
        json!({ "cwd": "C:/work/gamma", "harness": "claude", "presets": ["built-in/presets/default.yaml", "team/P.yaml", "M.yaml"] }),
    )
    .expect("starts");

    assert_eq!(
        library.calls(),
        vec![(
            "judge_new_presets",
            json!({
                "profile": { "default_preset": false, "presets": [] },
                "presets": ["built-in/presets/default.yaml", "team/P.yaml", "M.yaml"], "root_generation": null,
            })
        )]
    );
    let created = host.creates.lock().unwrap()[0].0.clone();
    assert_eq!(
        attachments_of(&created),
        (true, vec!["team/P.yaml".to_owned()])
    );
    assert_eq!(
        out["attached"],
        json!(["built-in/presets/default.yaml", "team/P.yaml"])
    );
    assert_eq!(out["skipped"], skipped);
    assert_eq!(out["created"], json!(true));
}

/// ADR-0490 decision 5: an empty list attaches nothing — not the setting, not the Default slot.
#[test]
fn spawn_cwd_with_an_empty_presets_list_attaches_nothing() {
    let host = FakeHost::new();
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": false, "presets": [], "skipped": [],
    })));
    let (table, _) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.spawn",
        json!({ "cwd": "C:/work/gamma", "harness": "claude", "presets": [] }),
    )
    .expect("starts");

    let created = host.creates.lock().unwrap()[0].0.clone();
    assert_eq!(attachments_of(&created), (false, vec![]));
    assert_eq!(out["attached"], json!([]));
}

/// ADR-0490 decision 5: `presets` with `target` (a wake) is INVALID_ARGUMENT — nothing judged, nothing started.
#[test]
fn spawn_refuses_presets_with_a_target() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({})));
    let (table, _) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "target": "alpha", "presets": ["team/P.yaml"] }),
    )
    .expect_err("refused");

    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert!(host.started.lock().unwrap().is_empty());
    assert!(library.calls().is_empty());
}

/// A library refusal of the list creates nothing — the host's create is never called.
#[test]
fn spawn_cwd_presets_refused_by_the_library_create_nothing() {
    let host = FakeHost::new();
    let library = crate::library_commands::fake::FakeLibrary::answering(Err(
        crate::library_commands::PortRefusal::Refused {
            class: crate::library_commands::PortClass::Unavailable,
            reason: Reason {
                code: "library-unavailable".to_owned(),
                args: json!({ "message": "no root" }),
                line: None,
            },
        },
    ));
    let (table, notify) = wiring_with_library(&host, library);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "cwd": "C:/work/gamma", "harness": "claude", "presets": ["team/P.yaml"] }),
    )
    .expect_err("refused");

    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(host.creates.lock().unwrap().is_empty());
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// ADR-0490 · ADR-0400 decision 18: a setting changed between `agent.new`'s read and its insert (a rename's rewrite)
/// inserts nothing; the setting is read again and the agent is created once, with the new value.
#[test]
fn new_without_presets_applies_the_setting_again_when_it_changed_before_the_insert() {
    let host = FakeHost::new();
    *host.new_agent_preset.lock().unwrap() = NewAgentPreset::Path("old/P.yaml".into());
    host.setting_moves
        .lock()
        .unwrap()
        .push_back(NewAgentPreset::Path("new/P.yaml".into()));
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/work/delta", "harness": "Claude" }),
    )
    .expect("register");

    let id = AgentId::parse_str(out["agent_id"].as_str().unwrap()).unwrap();
    let created = host.profiles.lock().unwrap()[&id].clone();
    assert_eq!(
        attachments_of(&created),
        (false, vec!["new/P.yaml".to_owned()])
    );
    assert_eq!(host.profiles.lock().unwrap().len(), 1, "created once");
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// ADR-0490 · ADR-0400 decision 18: `agent.spawn --cwd` with the setting — a change between the read and the
/// create's insert registers nothing, and the create is built again with the new value and started once.
#[test]
fn spawn_cwd_applies_the_setting_again_when_it_changed_before_the_insert() {
    let host = FakeHost::new();
    *host.new_agent_preset.lock().unwrap() = NewAgentPreset::Path("old/P.yaml".into());
    host.setting_moves
        .lock()
        .unwrap()
        .push_back(NewAgentPreset::None);
    let (table, notify) = wiring(&host);

    call(
        &table,
        "agent.spawn",
        json!({ "cwd": "C:/work/gamma", "harness": "claude" }),
    )
    .expect("starts");

    let creates = host.creates.lock().unwrap();
    assert_eq!(creates.len(), 2, "refused at the insert, then built again");
    assert_eq!(
        attachments_of(&creates[0].0),
        (false, vec!["old/P.yaml".to_owned()])
    );
    assert_eq!(attachments_of(&creates[1].0), (false, vec![]));
    assert_eq!(host.profiles.lock().unwrap().len(), 1, "registered once");
    assert_eq!(host.started.lock().unwrap().len(), 1);
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// ADR-0400 decision 18: `agent.spawn --cwd --presets` — a library change between the judgement and the create's
/// insert registers nothing; the list (as given) is judged again and the agent is created with that judgement.
#[test]
fn spawn_cwd_with_presets_judges_again_when_the_library_changed_before_the_insert() {
    let host = FakeHost::new();
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": false, "presets": ["old/P.yaml"], "skipped": [], "change": 5,
    })));
    let skipped = json!([{ "item": "old/P.yaml", "code": "not-found", "args": { "path": "old/P.yaml" }, "line": null }]);
    library.then.lock().unwrap().push_back(Ok(json!({
        "default_preset": false, "presets": [], "skipped": skipped, "change": 6,
    })));
    library.change_numbers.lock().unwrap().extend([6, 6]);
    let (table, notify) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.spawn",
        json!({ "cwd": "C:/work/gamma", "harness": "claude", "presets": ["old/P.yaml"] }),
    )
    .expect("starts");

    let methods: Vec<&str> = library.calls().iter().map(|(method, _)| *method).collect();
    assert_eq!(
        methods,
        [
            "judge_new_presets",
            "change_number",
            "judge_new_presets",
            "change_number"
        ],
        "judged, compared (moved), judged again, compared (equal)"
    );
    let creates = host.creates.lock().unwrap();
    assert_eq!(attachments_of(&creates[1].0), (false, vec![]));
    assert_eq!(host.profiles.lock().unwrap().len(), 1, "registered once");
    assert_eq!(out["attached"], json!([]));
    assert_eq!(out["skipped"], skipped);
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// ADR-0400 decision 18: a library change between `agent.setNewAgentPreset`'s judgement and its write writes
/// nothing; the path is judged again and the second judgement's answer is what is stored.
#[test]
fn set_new_agent_preset_judges_again_when_the_library_changed_before_the_write() {
    let host = FakeHost::new();
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": false, "presets": ["team/P.yaml"], "skipped": [], "change": 5,
    })));
    library.then.lock().unwrap().push_back(Ok(json!({
        "default_preset": false, "presets": [],
        "skipped": [{ "item": "team/P.yaml", "code": "not-found", "args": { "path": "team/P.yaml" }, "line": null }],
        "change": 6,
    })));
    library.change_numbers.lock().unwrap().push_back(6);
    let (table, _) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let err = call(
        &table,
        "agent.setNewAgentPreset",
        json!({ "preset": "team/P.yaml" }),
    )
    .expect_err("the rename took the path away");

    let methods: Vec<&str> = library.calls().iter().map(|(method, _)| *method).collect();
    assert_eq!(
        methods,
        ["judge_new_presets", "change_number", "judge_new_presets"]
    );
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert_eq!(
        *host.new_agent_preset.lock().unwrap(),
        NewAgentPreset::Unset,
        "the stale path was never written"
    );
}

/// `agent.newAgentPreset` answers the effective preset and whether it was set.
#[test]
fn new_agent_preset_reads_the_three_states() {
    let cases = [
        (
            NewAgentPreset::Unset,
            json!({ "preset": "built-in/presets/default.yaml", "set": false }),
        ),
        (NewAgentPreset::None, json!({ "preset": null, "set": true })),
        (
            NewAgentPreset::Path("team/P.yaml".into()),
            json!({ "preset": "team/P.yaml", "set": true }),
        ),
    ];
    for (setting, expected) in cases {
        let host = FakeHost::new();
        *host.new_agent_preset.lock().unwrap() = setting;
        let (table, _) = wiring(&host);
        assert_eq!(
            call(&table, "agent.newAgentPreset", json!({})).expect("reads"),
            expected
        );
    }
}

/// `agent.setNewAgentPreset`: `null` stores none without asking the library; a path is judged over an agent with
/// nothing attached and stored as accepted; `built-in/presets/default.yaml` (the Default slot) is stored as that path
/// unjudged — accepted while its file is missing too (ADR-0520 decision 6).
#[test]
fn set_new_agent_preset_stores_what_the_judgement_accepts() {
    let host = FakeHost::new();
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": false, "presets": ["team/P.yaml"], "skipped": [],
    })));
    // FIX 4 (round 2): what the library would answer for a missing default preset — never asked.
    library.then.lock().unwrap().push_back(Ok(json!({
        "default_preset": false, "presets": [], "skipped": [{ "item": "built-in/presets/default.yaml", "code": "not-found", "args": {}, "line": null }],
    })));
    let (table, notify) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.setNewAgentPreset",
        json!({ "preset": "team/P.yaml" }),
    )
    .expect("sets");
    assert_eq!(out, json!({ "preset": "team/P.yaml", "set": true }));
    assert_eq!(
        *host.new_agent_preset.lock().unwrap(),
        NewAgentPreset::Path("team/P.yaml".into())
    );
    assert_eq!(
        library.calls()[0],
        (
            "judge_new_presets",
            json!({
                "profile": { "default_preset": false, "presets": [] },
                "presets": ["team/P.yaml"], "root_generation": null,
            })
        )
    );

    call(
        &table,
        "agent.setNewAgentPreset",
        json!({ "preset": "built-in/presets/default.yaml" }),
    )
    .expect("sets");
    assert_eq!(
        *host.new_agent_preset.lock().unwrap(),
        NewAgentPreset::Path("built-in/presets/default.yaml".into())
    );

    let out = call(&table, "agent.setNewAgentPreset", json!({ "preset": null })).expect("sets");
    assert_eq!(out, json!({ "preset": null, "set": true }));
    assert_eq!(*host.new_agent_preset.lock().unwrap(), NewAgentPreset::None);
    assert_eq!(
        library.calls().len(),
        1,
        "neither the Default slot nor null is judged"
    );
    // R2: each write rings the roster trigger (`profile-list-updated`) once.
    assert_eq!(*notify.calls.lock().unwrap(), 3);
}

/// `agent.setNewAgentPreset` rings the roster trigger only when the value changed — setting the value it already
/// holds answers it and rings nothing.
#[test]
fn set_new_agent_preset_rings_only_when_the_value_changed() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);

    for _ in 0..2 {
        let out = call(&table, "agent.setNewAgentPreset", json!({ "preset": null })).expect("sets");
        assert_eq!(out, json!({ "preset": null, "set": true }));
    }
    assert_eq!(*host.new_agent_preset.lock().unwrap(), NewAgentPreset::None);
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "the second set changed nothing"
    );
}

/// A preset the judgement would skip refuses with its code (`not-found` = NOT_FOUND) and stores nothing; an
/// absent `preset` is INVALID_ARGUMENT.
#[test]
fn set_new_agent_preset_refuses_a_skipped_preset_and_an_absent_field() {
    let host = FakeHost::new();
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": false, "presets": [],
        "skipped": [{ "item": "M.yaml", "code": "not-found", "args": { "path": "M.yaml" }, "line": null }],
    })));
    let (table, notify) = wiring_with_library(&host, library);

    let err = call(
        &table,
        "agent.setNewAgentPreset",
        json!({ "preset": "M.yaml" }),
    )
    .expect_err("refused");
    assert_eq!(err.code(), ErrorCode::NotFound);
    let err = call(&table, "agent.setNewAgentPreset", json!({})).expect_err("refused");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert_eq!(
        *host.new_agent_preset.lock().unwrap(),
        NewAgentPreset::Unset
    );
    assert_eq!(*notify.calls.lock().unwrap(), 0, "a refusal rings nothing");
}

/// ADR-0400 decision 18: the insert compares the library's change number with the one the judgement was made at;
/// a library change in between inserts nothing and the request — its paths as given — is judged again, and the
/// agent is created with the second judgement's list and answers its skips.
#[test]
fn new_with_presets_judges_again_when_the_library_changed_before_the_insert() {
    let host = FakeHost::new();
    let library = crate::library_commands::fake::FakeLibrary::answering(Ok(json!({
        "default_preset": true, "presets": ["team/P.yaml"], "skipped": [], "change": 5,
    })));
    let skipped = json!([{ "item": "team/P.yaml", "code": "not-found", "args": { "path": "team/P.yaml" }, "line": null }]);
    library.then.lock().unwrap().push_back(Ok(json!({
        "default_preset": true, "presets": [], "skipped": skipped, "change": 6,
    })));
    library.change_numbers.lock().unwrap().extend([6, 6]);
    let (table, notify) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/work/delta", "harness": "Claude", "presets": ["team/P.yaml"] }),
    )
    .expect("register");

    let methods: Vec<&str> = library.calls().iter().map(|(method, _)| *method).collect();
    assert_eq!(
        methods,
        [
            "judge_new_presets",
            "change_number",
            "judge_new_presets",
            "change_number"
        ],
        "judged, compared (moved), judged again, compared (equal)"
    );
    let calls = library.calls();
    assert_eq!(
        calls[0].1, calls[2].1,
        "judged again with the paths as given"
    );
    let id = AgentId::parse_str(out["agent_id"].as_str().expect("an id")).expect("a uuid");
    let created = host.profiles.lock().unwrap()[&id].clone();
    assert!(created.presets.is_empty(), "the second judgement's list");
    assert_eq!(out["skipped"], skipped);
    assert_eq!(host.profiles.lock().unwrap().len(), 1, "created once");
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// A judgement that refuses — a library preset with no library, a stale root generation — refuses the whole call
/// with the library's code and creates nothing: no roster row, no notification.
#[test]
fn new_whose_presets_the_library_refuses_creates_nothing() {
    let cases = [
        (
            "library-unavailable",
            json!({ "message": "no root" }),
            RetryMode::AfterCondition,
        ),
        (
            "root-generation-stale",
            json!({ "given": 3, "current": 4 }),
            ErrorCode::Conflict.default_retry(),
        ),
    ];
    for (code, args, retry) in cases {
        let host = FakeHost::new();
        let library = crate::library_commands::fake::FakeLibrary::answering(Err(
            crate::library_commands::PortRefusal::Refused {
                class: if code == "library-unavailable" {
                    crate::library_commands::PortClass::Unavailable
                } else {
                    crate::library_commands::PortClass::Conflict
                },
                reason: Reason {
                    code: code.to_owned(),
                    args: args.clone(),
                    line: None,
                },
            },
        ));
        let (table, notify) = wiring_with_library(&host, library);

        let err = call(
            &table,
            "agent.new",
            json!({
                "cwd": "C:/work/delta", "harness": "Claude", "presets": ["P.yaml"],
                "root_generation": 3,
            }),
        )
        .expect_err("refused");

        assert_eq!(
            (err.code(), err.retry()),
            (ErrorCode::Conflict, retry),
            "{code}"
        );
        assert_eq!(
            serde_json::Value::Object(err.args().expect("args").clone()),
            json!({ "code": code, "args": args }),
            "{code}"
        );
        assert!(
            host.rows.lock().unwrap().is_empty(),
            "{code}: nothing created"
        );
        assert!(host.profiles.lock().unwrap().is_empty(), "{code}");
        assert_eq!(*notify.calls.lock().unwrap(), 0, "{code}");
    }
}

/// Without `presets` nothing is judged — the library is never asked, so `root_generation` is not read even when
/// given — and the agent is created as before, with the Default slot only and no skips.
#[test]
fn new_without_presets_asks_the_library_nothing() {
    let host = FakeHost::new();
    // Every call to this port refuses: a judgement would fail the create.
    let library = Arc::new(crate::library_commands::fake::FakeLibrary::default());
    let (table, _notify) =
        wiring_with_library(&host, Arc::clone(&library) as Arc<dyn LibraryCommandHost>);

    let out = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/work/delta", "harness": "Claude", "root_generation": 99 }),
    )
    .expect("register");

    assert!(library.calls().is_empty(), "the library was asked");
    assert_eq!(out["skipped"], json!([]));
    let id = AgentId::parse_str(out["agent_id"].as_str().expect("an id")).expect("a uuid");
    let created = host.profiles.lock().unwrap()[&id].clone();
    assert!(created.default_preset && created.presets.is_empty());
}

// ── Spelling of hand-typed words ───────────────────────────────────────────────────────────────

/// Backend words are case-insensitive — this helper calling through the table actually runs the place where that adjustment happens
/// (`CommandTable::call`).
#[test]
fn new_accepts_the_backend_word_in_any_casing() {
    for word in [
        "claude", "Claude", "CLAUDE", " claude ", "codex", "Codex", "CODEX", "codex\t",
    ] {
        let host = FakeHost::new();
        let (table, _notify) = wiring(&host);

        let out = call(
            &table,
            "agent.new",
            json!({ "cwd": "C:/work/delta", "harness": word }),
        )
        .unwrap_or_else(|e| panic!("backend '{word}' must be accepted: {e:?}"));
        assert_eq!(out["state"], "sleeping", "{word}");
        let id = AgentId::parse_str(out["agent_id"].as_str().unwrap()).unwrap();
        assert_eq!(
            host.profiles.lock().unwrap()[&id].command.harness_id(),
            Some(word.trim().to_ascii_lowercase().as_str()),
            "the stored id is folded (ADR-0441)"
        );
    }
}

/// Leniency applies only to **spelling** — an unknown word is rejected as is.
#[test]
fn new_still_refuses_a_backend_word_it_does_not_know() {
    let host = FakeHost::new();
    let (table, _notify) = wiring(&host);

    let err = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/work/delta", "harness": "codx" }),
    )
    .expect_err("an unknown word is rejected");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert_eq!(
        err.message(),
        "unknown variant `codx`, expected `claude` or `codex`",
        "the unknown-harness wording (ADR-0441)"
    );
    assert!(host.profiles.lock().unwrap().is_empty());
}

/// The `harness` fields take a harness id string — the generated schema carries no closed word list.
// ADR-0441
#[test]
fn the_harness_fields_take_a_harness_id_string() {
    for (name, field) in [
        ("agent.new", "harness"),
        ("agent.spawn", "harness"),
        ("usage.get", "harness"),
        ("usage.refresh", "harness"),
    ] {
        let spec = COMMAND_SPECS
            .iter()
            .find(|spec| spec.name == name)
            .unwrap_or_else(|| panic!("{name}"));
        let schema: serde_json::Value =
            serde_json::from_str(spec.args_schema).expect("schema JSON");
        let declared = &schema["properties"][field];
        assert!(
            declared["type"] == "string" || declared["anyOf"][0]["type"] == "string",
            "{name}.{field}: {declared}"
        );
    }
}

/// Both create doors (`agent.new` · `agent.spawn --cwd`) put the same normalized spelling in the roster.
#[test]
fn a_windows_path_in_quotes_is_registered_with_the_normalized_spelling() {
    for verb in ["agent.new", "agent.spawn"] {
        let host = FakeHost::new();
        let (table, _notify) = wiring(&host);

        call(
            &table,
            verb,
            json!({ "cwd": r#""C:\work\delta""#, "harness": "Claude" }),
        )
        .unwrap_or_else(|e| panic!("{verb}: {e:?}"));

        let rows = host.rows.lock().unwrap();
        assert_eq!(rows.len(), 1, "{verb}");
        assert_eq!(rows[0].cwd, "C:/work/delta", "{verb}");
    }
}

/// Registration failures go out with a different code and retry instruction per reason — because what the caller should do differs.
#[test]
fn registration_failures_map_to_distinct_codes() {
    use crate::profile::Refusal;
    let cases = [
        (
            PtyError::RosterFull {
                current: 40,
                limit: 40,
            },
            ErrorCode::Conflict,
            RetryMode::Never,
        ),
        (
            PtyError::CwdDenied,
            ErrorCode::InvalidArgument,
            RetryMode::Never,
        ),
        (
            PtyError::SpawnFailed("disk on fire".to_string()),
            ErrorCode::Internal,
            RetryMode::Never,
        ),
        // ADR-0291 R17 — a refusal is `CONFLICT`; the retry instruction depends on origin: load refusal = `never` (clears only by
        //   restarting the daemon) · re-decision newer edition = `never` · re-decision unreadable = `after-condition` (usually a
        //   briefly held lock). Write failure = `INTERNAL`.
        (
            PtyError::Store(StoreError::ReadOnly(Refusal::Newer { found: 2 })),
            ErrorCode::Conflict,
            RetryMode::Never,
        ),
        (
            PtyError::Store(StoreError::ReadOnly(Refusal::Unreadable)),
            ErrorCode::Conflict,
            RetryMode::Never,
        ),
        (
            PtyError::Store(StoreError::Refused(Refusal::Newer { found: 2 })),
            ErrorCode::Conflict,
            RetryMode::Never,
        ),
        (
            PtyError::Store(StoreError::Refused(Refusal::Unreadable)),
            ErrorCode::Conflict,
            RetryMode::AfterCondition,
        ),
        (
            PtyError::Store(StoreError::Io(std::io::Error::other("disk full"))),
            ErrorCode::Internal,
            RetryMode::Never,
        ),
    ];

    for (failure, expected, retry) in cases {
        let label = format!("{failure:?}");
        let from_store = matches!(failure, PtyError::Store(_));
        let host = FakeHost::new();
        *host.create_fails.lock().unwrap() = Some(failure);
        let (table, notify) = wiring(&host);

        let err = call(
            &table,
            "agent.new",
            json!({ "cwd": "C:/work/delta", "harness": "Claude" }),
        )
        .expect_err("registration fails");
        assert_eq!(err.code(), expected, "{label}");
        assert_eq!(err.retry(), retry, "{label}");
        assert_eq!(
            *notify.calls.lock().unwrap(),
            0,
            "if it failed, the roster did not change"
        );
        if from_store {
            // The text names which file did not accept and why — so the caller finds the place to fix.
            assert!(
                err.message().contains(PROFILES_FILE)
                    && err.message().contains("nothing was registered"),
                "{}",
                err.message()
            );
        }
    }
}

/// ★A store refusal's reason is English and names what to do★ — the LLM reads it. A load refusal says restart; a re-decision's unreadable says again a little later (the retry instruction is lowered at the daemon exit, so the text carries it).
// ADR-0291 R17
#[test]
fn store_refusal_reasons_are_english_and_name_the_way_out() {
    use crate::profile::Refusal;
    let at_load = store_error_reason("x.json", &StoreError::ReadOnly(Refusal::Unreadable));
    assert!(
        at_load.starts_with("x.json could not be read") && at_load.contains("restart the daemon"),
        "{at_load}"
    );
    let newer = store_error_reason("x.json", &StoreError::Refused(Refusal::Newer { found: 3 }));
    assert!(
        newer.starts_with("x.json was written by a newer build (version 3)")
            && newer.contains("retrying will not help"),
        "{newer}"
    );
    let transient = store_error_reason("x.json", &StoreError::Refused(Refusal::Unreadable));
    assert!(transient.contains("retry in a moment"), "{transient}");
    assert_eq!(
        store_error_reason(
            "x.json",
            &StoreError::Io(std::io::Error::other("disk full"))
        ),
        "writing x.json failed: disk full"
    );
}

/// ★No create without a working folder★ — an agent with no place to work sitting in the roster has no verb to remove it
/// (ADR-0122).
#[test]
fn new_without_a_cwd_is_refused_and_registers_nothing() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);

    let err =
        call(&table, "agent.new", json!({ "harness": "Claude" })).expect_err("no place to create");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert!(err.message().contains("cwd"), "{}", err.message());
    assert!(
        host.rows.lock().unwrap().is_empty(),
        "a rejection does not register"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a rejection does not notify"
    );
}

/// ★`preset` is not a field of `agent.new`★ — the entry check (`CommandTable::check_args`) rejects it as an unknown field.
///   Deserialization drops unknown fields (the additive rule), so without this check an old call carrying a path bookmark id
///   would lose that field and be created with `cwd`.
#[test]
fn preset_is_not_an_argument_of_new() {
    let (table, _notify) = wiring(&FakeHost::new());

    let err = table
        .check_args(
            "agent.new",
            &json!({ "cwd": "C:/work/x", "preset": "bookmark-1", "harness": "Claude" }),
        )
        .expect_err("a field not in the declaration");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert!(err.message().contains(r#""preset""#), "{}", err.message());
}

/// ★Unspecified is StreamJson, values outside the vocabulary are rejected★ — with a silent fallback it would become "created it, but the screen is different"
/// (ADR-0078) and the caller would never learn of their own typo.
#[test]
fn new_defaults_the_output_format_and_refuses_a_word_outside_the_vocabulary() {
    let host = FakeHost::new();
    let (table, _notify) = wiring(&host);

    let format_of = |name: &str| {
        let id = host
            .rows
            .lock()
            .unwrap()
            .iter()
            .find(|row| row.canonical_name == name)
            .expect("registered row")
            .id;
        match host.profiles.lock().unwrap()[&id].command.clone() {
            AgentLaunch::Harness { harness, mode, .. } if harness == "claude" => mode,
            other => panic!("must be a claude profile: {other:?}"),
        }
    };

    call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/x", "name": "silent", "harness": "Claude" }),
    )
    .expect("unspecified");
    assert_eq!(format_of("silent"), NEW_AGENT_OUTPUT_FORMAT);

    call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/x", "name": "typed", "mode": "Terminal", "harness": "Claude" }),
    )
    .expect("explicit");
    assert_eq!(format_of("typed"), CoreAgentOutputFormat::Terminal);

    // A spelling differing only in case is not outside the vocabulary — it is moved to the declared spelling and works.
    call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/x", "name": "folded", "mode": "terminal", "harness": "Claude" }),
    )
    .expect("a value differing only in spelling");
    assert_eq!(format_of("folded"), CoreAgentOutputFormat::Terminal);

    let err = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/x", "mode": "Ndjson", "harness": "Claude" }),
    )
    .expect_err("a value outside the vocabulary");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert!(
        err.message().contains("Terminal") && err.message().contains("StreamJson"),
        "must say what works: {}",
        err.message()
    );
}

/// ★That a rejection **touches nothing in the roster** is decision material for another crate★: the daemon uses 「failure answer = nothing remained」 to decide whether to block re-queries after the deadline (`command_delivery::retains_the_id`); if it breaks, that side
/// is **silently** wrong (holding a failed number blocks a normal retry; letting go of an applied number applies twice).
/// ★`agent.spawn` is **absent** here — only that verb differs★: if it cannot launch after creating it answers `INTERNAL` with the agent left in the roster (`a_created_agent_that_fails_to_start_is_not_rolled_back` pins that), so the daemon splits that one code off as an exception.
#[test]
fn a_rejection_from_the_mutating_verbs_leaves_the_roster_untouched() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    host.with_agent("lead", false, false);
    let (table, notify) = wiring(&host);
    let snapshot = || -> Vec<(AgentId, String, Option<AgentId>)> {
        host.roster()
            .into_iter()
            .map(|row| (row.id, row.canonical_name, row.parent))
            .collect()
    };
    let before = snapshot();

    // Sweeps the branches where rejections happen, per verb — the codes differ but all must be 「before touching anything」.
    let rejections = [
        ("agent.new", json!({ "cwd": "   ", "harness": "Claude" })),
        ("agent.new", json!({ "harness": "Claude" })),
        ("agent.rename", json!({ "target": "ghost", "name": "beta" })),
        ("agent.rename", json!({ "target": "alpha", "name": "  " })),
        ("agent.move", json!({ "target": "ghost", "parent": null })),
        ("agent.move", json!({ "target": "alpha" })),
    ];
    for (name, args) in rejections {
        let err = call(&table, name, args.clone()).expect_err("must be a rejection: {name} {args}");
        assert_ne!(
            err.code(),
            ErrorCode::Internal,
            "{name}: if this branch is INTERNAL, the daemon reads it as may-have-been-applied — {args}"
        );
        assert_eq!(
            snapshot(),
            before,
            "{name}: the rejection changed the roster — {args}"
        );
    }
    // ★The same holds for changes the store did not accept★ — the manager's `try_` versions commit only if the save succeeds, so the
    //   daemon's premise that `CONFLICT` is 「before touching anything」 stands.
    // ADR-0291 R17
    *host.store_refuses.lock().unwrap() = true;
    for (name, args) in [
        (
            "agent.new",
            json!({ "cwd": "C:/work/delta", "harness": "Claude" }),
        ),
        ("agent.rename", json!({ "target": "alpha", "name": "beta" })),
        ("agent.move", json!({ "target": "alpha", "parent": "lead" })),
    ] {
        let err =
            call(&table, name, args.clone()).expect_err("must be a save refusal: {name} {args}");
        assert_eq!(err.code(), ErrorCode::Conflict, "{name}: {args}");
        assert_eq!(
            snapshot(),
            before,
            "{name}: the save refusal changed the roster — {args}"
        );
    }
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a rejection does not notify"
    );
}

/// ★A rename or move the store did not accept is `CONFLICT` with no notification★ — name and hierarchy are unchanged, so nothing to announce; answering `Renamed` would make the caller type the next command with a changed name.
// ADR-0291 R17 (D3)
#[test]
fn a_rename_or_move_the_store_refuses_is_a_conflict_that_announces_nothing() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    host.with_agent("lead", false, false);
    *host.store_refuses.lock().unwrap() = true;
    let (table, notify) = wiring(&host);

    let err = call(
        &table,
        "agent.rename",
        json!({ "target": "alpha", "name": "beta" }),
    )
    .expect_err("the rename comes back as a save refusal — not Renamed");
    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(
        err.message().contains(PROFILES_FILE)
            && err.message().contains("the name was left as it is"),
        "{}",
        err.message()
    );

    let err = call(
        &table,
        "agent.move",
        json!({ "target": "alpha", "parent": "lead" }),
    )
    .expect_err("the move comes back as a save refusal");
    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(err.message().contains(PROFILES_FILE), "{}", err.message());

    assert_eq!(*notify.calls.lock().unwrap(), 0, "nothing changed");
}

/// ★Waking announces the roster even on a save refusal (E2)★ — the activation failure writes that entry's 「last failure」, which reaches the screen only through the roster notification (ADR-0172). The code is `CONFLICT`.
// ADR-0291 R17 (E2)
#[test]
fn a_wake_the_store_refuses_is_a_conflict_that_still_announces_the_roster() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    *host.store_refuses.lock().unwrap() = true;
    let (table, notify) = wiring(&host);

    let err = call(&table, "agent.spawn", json!({ "target": "alpha" }))
        .expect_err("waking comes back as a save refusal");

    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(
        err.message().contains("could not start agent 'alpha'")
            && err.message().contains(PROFILES_FILE),
        "{}",
        err.message()
    );
    assert!(host.started.lock().unwrap().is_empty(), "nothing launched");
    assert_eq!(*notify.calls.lock().unwrap(), 1);
}

/// ★If the create of create-and-launch is refused, it does not reach the launch (§3-9 ⓐ)★ — roster unchanged · 0 launch attempts · 0 notifications; a retry creates no duplicate.
// ADR-0291 R17
#[test]
fn a_create_and_start_whose_create_the_store_refuses_starts_nothing_and_announces_nothing() {
    let host = FakeHost::new();
    *host.store_refuses.lock().unwrap() = true;
    let (table, notify) = wiring(&host);

    let err = call(
        &table,
        "agent.spawn",
        json!({ "harness": "claude", "cwd": "C:/work/gamma", "name": "gamma" }),
    )
    .expect_err("the create comes back as a save refusal");

    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(
        err.message().contains("nothing was registered"),
        "{}",
        err.message()
    );
    assert!(host.rows.lock().unwrap().is_empty(), "roster unchanged");
    assert!(host.started.lock().unwrap().is_empty(), "0 launch attempts");
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// ★A store refusal of the launch after creating is `INTERNAL` (§3-9 ⓑ)★ — the created agent remains, so `CONFLICT` (「rejection before touching」) would let the daemon release the request number and a same-number retry create again. The text carries the recovery path
///   (launch again by that name) and the store's reason only the cause — mixed-in 「again a little later」 · 「retrying is useless」 would make the caller create again with the same `--cwd` or contradict the tail. Measured per refusal cause.
// ADR-0291 R17
#[test]
fn a_created_agent_whose_start_the_store_refuses_stays_internal_with_the_recovery_hint() {
    // *Defensive* — the add is stored, then the start's registry write is refused. The real manager does not write
    //   the registry after the add (`inserted` skips `register_for_spawn` · ADR-0348), so this pins the answer shape
    //   only.
    struct RefuseOnStart(Arc<FakeHost>, fn() -> StoreError);
    impl AgentCommandHost for RefuseOnStart {
        fn roster(&self) -> Vec<AgentRosterRow> {
            self.0.roster()
        }
        fn store_status(&self) -> StoreStatus {
            self.0.store_status()
        }
        fn new_agent_preset(&self) -> NewAgentPreset {
            self.0.new_agent_preset()
        }
        fn default_preset_present(&self) -> bool {
            self.0.default_preset_present()
        }
        fn set_new_agent_preset(
            &self,
            next: NewAgentPreset,
            still: &dyn Fn() -> bool,
        ) -> Result<Option<bool>, StoreError> {
            self.0.set_new_agent_preset(next, still)
        }
        fn agent_snapshot(&self, id: AgentId) -> Option<AgentProfile> {
            self.0.agent_snapshot(id)
        }
        fn create_agent(&self, profile: AgentProfile) -> Result<AgentProfile, PtyError> {
            let stored = self.0.create_agent(profile)?;
            *self.0.store_refuses.lock().unwrap() = true;
            Ok(stored)
        }
        fn create_agent_if(
            &self,
            profile: AgentProfile,
            still: &dyn Fn(&NewAgentPreset) -> bool,
        ) -> Result<Option<AgentProfile>, PtyError> {
            ask_then_create(self, profile, still)
        }
        fn activate_profile(
            &self,
            profile: &AgentProfile,
            mode: SpawnMode,
            call: &CallCtx,
        ) -> Result<StartedAgent, PtyError> {
            if *self.0.store_refuses.lock().unwrap() {
                return Err(PtyError::Store((self.1)()));
            }
            self.0.activate_profile(profile, mode, call)
        }

        fn activation_mode(
            &self,
            profile: &AgentProfile,
            call: &CallCtx,
        ) -> Result<SpawnMode, PtyError> {
            self.0.activation_mode(profile, call)
        }
        // The add is stored, then the start's own registry write is refused.
        fn create_and_activate(
            &self,
            profile: &AgentProfile,
            _delivery: NoticeDelivery,
            _origin: LaunchOrigin,
            _still: &dyn Fn(&NewAgentPreset) -> bool,
        ) -> Result<Activated, NotStarted> {
            self.0
                .create_agent(profile.clone())
                .map_err(|error| NotStarted {
                    error,
                    created: false,
                })?;
            Err(NotStarted {
                error: PtyError::Store((self.1)()),
                created: true,
            })
        }
        fn rename_agent(
            &self,
            id: AgentId,
            display_name: Option<String>,
        ) -> Result<RenameOutcome, PtyError> {
            self.0.rename_agent(id, display_name)
        }
        fn reparent_agent(
            &self,
            child: AgentId,
            parent: Option<AgentId>,
        ) -> Result<Reparent, PtyError> {
            self.0.reparent_agent(child, parent)
        }
        fn set_workspace(&self, id: AgentId, cwd: &str) -> Result<WorkspaceSet, WorkspaceRefusal> {
            self.0.set_workspace(id, cwd)
        }
        fn duplicate_agent(&self, id: AgentId) -> Result<AgentProfile, PtyError> {
            self.0.duplicate_agent(id)
        }
        fn notices_shown(&self, id: AgentId, token: &str) -> bool {
            self.0.notices_shown(id, token)
        }
        fn list_queued_inputs(&self, id: AgentId) -> Option<QueuedListing> {
            self.0.list_queued_inputs(id)
        }
        fn cancel_queued_input(
            &self,
            id: AgentId,
            input_id: &str,
        ) -> Result<CancelOutcome, CancelError> {
            self.0.cancel_queued_input(id, input_id)
        }
        fn interrupt_agent(&self, id: AgentId) -> Result<(), PtyError> {
            self.0.interrupt_agent(id)
        }
    }
    use crate::profile::Refusal;
    let causes: [(fn() -> StoreError, String); 3] = [
        (
            || StoreError::Refused(Refusal::Unreadable),
            format!("{PROFILES_FILE} could not be read just now"),
        ),
        (
            || StoreError::Refused(Refusal::Newer { found: 2 }),
            format!("{PROFILES_FILE} was written by a newer build (version 2)"),
        ),
        (
            || StoreError::Io(std::io::Error::other("disk full")),
            format!("writing {PROFILES_FILE} failed: disk full"),
        ),
    ];

    for (refusal, cause) in causes {
        let host = FakeHost::new();
        let notify = Arc::new(FakeNotify::default());
        let table = make_table(
            Arc::new(RefuseOnStart(Arc::clone(&host), refusal)) as Arc<dyn AgentCommandHost>,
            Arc::clone(&notify) as Arc<dyn RosterChanged>,
            Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
            crate::library_commands::fake::FakeLibrary::unplugged(),
            Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
            Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
        );

        let err = call(
            &table,
            "agent.spawn",
            json!({ "harness": "claude", "cwd": "C:/work/gamma", "name": "gamma" }),
        )
        .expect_err("the launch comes back as a save refusal");

        let message = err.message();
        assert_eq!(err.code(), ErrorCode::Internal, "{message}");
        assert!(
            message.contains("was created but did not start")
                && message.contains(&cause)
                && message.contains(
                    "start it again by that name (in a moment) instead of creating another"
                ),
            "{message}"
        );
        // Only the cause — the instruction of what to do is the one tail.
        assert!(
            !message.contains("retry in a moment")
                && !message.contains("retrying will not help")
                && !message.contains("restart the daemon"),
            "{message}"
        );
        assert_eq!(
            host.rows.lock().unwrap().len(),
            1,
            "the created agent remains"
        );
        assert!(host.started.lock().unwrap().is_empty());
        assert_eq!(
            *notify.calls.lock().unwrap(),
            1,
            "once, after the activation (E2) — the pre-activation frame is gone (ADR-0348)"
        );
    }
}

/// ★Through the bus with the real manager and a store that does not accept★ — the fake only imitates the `try_` versions, so whether the table really calls the manager's caller entry (an old version would stand in memory and be `Ok`) is measurable only with the real thing.
///   Decision refusal = `CONFLICT` · write failure = `INTERNAL`; either way roster unchanged · nothing launched · the only notification is the one after waking's activation (E2).
/// Waking `alpha` has nothing to save, so the store does not refuse it: that wake fails only because its program does not exist.
/// ★No process starts★ — the creating launch stops at its registration, and the program `alpha` names is a nonexistent one.
// ADR-0291 R17 (D3 · E2 · E3)
#[test]
fn a_real_manager_behind_the_bus_changes_nothing_while_its_store_does_not_save() {
    use crate::profile::scripted_store::{Outcome, ScriptedStore, FAILURES};
    use crate::profile::ProfileRegistry;
    use crate::session_tracker::{SessionTracker, TrackerConfig};
    use crate::types::{AgentInfo, StatusSink};

    struct NoStatus;
    impl StatusSink for NoStatus {
        fn status_changed(&self, _id: AgentId, _s: AgentStatus, _e: u32) {}
        fn agent_list_updated(&self, _a: Vec<AgentInfo>) {}
    }
    for failure in FAILURES {
        let expected = match failure {
            Outcome::FailsIo => ErrorCode::Internal,
            _ => ErrorCode::Conflict,
        };
        let store = ScriptedStore::new();
        let manager = Arc::new(
            AgentManager::new(
                Arc::new(NoStatus),
                Arc::new(ProfileRegistry::new(store.clone())),
                Arc::new(SessionTracker::new(
                    TrackerConfig {
                        enabled: false,
                        poll_interval: std::time::Duration::from_secs(1),
                    },
                    Arc::new(|_, _| {}),
                )),
            )
            .with_harnesses(Arc::new(crate::backend::stand_in::StandInHarnesses)),
        );
        let program = format!("engram-not-a-real-program-{}.exe", uuid::Uuid::new_v4());
        let shell = |name: &str| {
            let cwd = format!("C:/bus-store/{name}");
            let mut profile = AgentProfile::new(
                cwd.clone(),
                AgentLaunch::Program {
                    program: program.clone(),
                    args: vec![],
                },
                PathBuf::from(cwd),
                vec![],
                false,
            );
            profile.display_name = Some(name.to_string());
            profile
        };
        let alpha = manager
            .try_create_agent(shell("alpha"))
            .expect("register when saved");
        manager
            .try_create_agent(shell("lead"))
            .expect("register when saved");
        let roster = |m: &AgentManager| -> Vec<(AgentId, Option<String>, Option<AgentId>)> {
            let mut rows: Vec<_> = m
                .agent_snapshots()
                .into_iter()
                .map(|p| (p.id, p.display_name, p.parent_id))
                .collect();
            rows.sort();
            rows
        };
        let before = roster(&manager);
        store.set(failure);
        let notify = Arc::new(FakeNotify::default());
        let table = make_table(
            manager.clone() as Arc<dyn AgentCommandHost>,
            Arc::clone(&notify) as Arc<dyn RosterChanged>,
            Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
            crate::library_commands::fake::FakeLibrary::unplugged(),
            Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
            Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
        );

        for (name, args) in [
            (
                "agent.new",
                json!({ "cwd": "C:/bus-store/delta", "harness": "Claude" }),
            ),
            ("agent.rename", json!({ "target": "alpha", "name": "beta" })),
            ("agent.move", json!({ "target": "alpha", "parent": "lead" })),
            (
                "agent.spawn",
                json!({ "harness": "claude", "cwd": "C:/bus-store/gamma" }),
            ),
        ] {
            let err = call(&table, name, args.clone())
                .expect_err("an error if the store does not accept: {name} {args}");
            assert_eq!(err.code(), expected, "{failure:?} · {name} {args}");
            assert!(
                err.message().contains(PROFILES_FILE),
                "{failure:?} · {name}: {}",
                err.message()
            );
        }
        let saves = store.attempts();
        let err = call(&table, "agent.spawn", json!({ "target": "alpha" }))
            .expect_err("its program does not exist");
        assert_eq!(err.code(), ErrorCode::Internal, "{failure:?}");
        assert!(
            !err.message().contains(PROFILES_FILE),
            "{failure:?}: a wake with nothing to save is not refused by the store: {}",
            err.message()
        );
        assert_eq!(store.attempts(), saves, "{failure:?}: nothing to save");

        assert_eq!(roster(&manager), before, "{failure:?}: roster unchanged");
        assert!(
            manager.list_agents().is_empty(),
            "{failure:?}: nothing launched"
        );
        assert_eq!(
            *notify.calls.lock().unwrap(),
            1,
            "{failure:?}: only the notification after waking's activation (E2)"
        );
        assert_eq!(
            manager
                .agent_snapshot(alpha.id)
                .and_then(|p| p.last_failure),
            Some(crate::failure::AgentFailureKind::SpawnFailed),
            "{failure:?}: recorded as the launch failure it is"
        );
    }
}

/// AC1 · AC2 through the bus with the real manager over a seeded profile file: entries of a kind this build does not read are not
///   listed; a known child of a kept root is listed at the root (its `parent` exactly as `AgentRow` emits `None`); moving a root whose
///   only children are kept agents is a `CONFLICT` that says why.
// ADR-0485
#[test]
fn the_bus_hides_kept_agents_lists_their_known_children_at_the_root_and_says_why_a_move_is_refused()
{
    use crate::persistence::FileProfileStore;
    use crate::profile::ProfileRegistry;
    use crate::session_tracker::{SessionTracker, TrackerConfig};
    use crate::types::{AgentInfo, StatusSink};

    struct NoStatus;
    impl StatusSink for NoStatus {
        fn status_changed(&self, _id: AgentId, _s: AgentStatus, _e: u32) {}
        fn agent_list_updated(&self, _a: Vec<AgentInfo>) {}
    }
    let shell = |name: &str| {
        let cwd = format!("C:/bus-kept/{name}");
        let mut profile = AgentProfile::new(
            cwd.clone(),
            AgentLaunch::Program {
                program: "cmd.exe".into(),
                args: vec![],
            },
            PathBuf::from(cwd),
            vec![],
            false,
        );
        profile.display_name = Some(name.to_string());
        profile
    };
    let future = |id: AgentId, parent: Option<AgentId>| {
        json!({
            "id": id, "name": "future", "parent_id": parent,
            "command": { "kind": "NoSuchBackend" }, "cwd": "C:/bus-kept/future"
        })
    };
    let (kept_root, kept_child) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    let lead = shell("lead");
    let holder = shell("holder");
    let mut kid = shell("kid");
    kid.parent_id = Some(kept_root);
    let dir = std::env::temp_dir().join(format!(
        "engram-bus-kept-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({
        "schema_version": 1,
        "profiles": [
            lead, holder, kid,
            future(kept_root, None),
            future(kept_child, Some(holder.id)),
        ]
    });
    std::fs::write(dir.join(PROFILES_FILE), file.to_string()).unwrap();

    let manager = Arc::new(AgentManager::new(
        Arc::new(NoStatus),
        Arc::new(ProfileRegistry::new(Arc::new(FileProfileStore::new(
            dir.clone(),
        )))),
        Arc::new(SessionTracker::new(
            TrackerConfig {
                enabled: false,
                poll_interval: std::time::Duration::from_secs(1),
            },
            Arc::new(|_, _| {}),
        )),
    ));
    let table = make_table(
        manager.clone() as Arc<dyn AgentCommandHost>,
        Arc::new(FakeNotify::default()) as Arc<dyn RosterChanged>,
        Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
        crate::library_commands::fake::FakeLibrary::unplugged(),
        Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
        Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
    );

    let listed = call(&table, "agent.list", json!({})).expect("agent.list");
    let rows = listed["agents"].as_array().expect("rows");
    let mut ids: Vec<String> = rows
        .iter()
        .map(|r| r["id"].as_str().unwrap().to_string())
        .collect();
    ids.sort();
    let mut expected: Vec<String> = [lead.id, holder.id, kid.id]
        .iter()
        .map(|id| id.to_string())
        .collect();
    expected.sort();
    assert_eq!(ids, expected, "kept agents are not listed: {listed}");
    let root_row = serde_json::to_value(AgentRow {
        id: String::new(),
        name: String::new(),
        state: String::new(),
        cwd: String::new(),
        parent: None,
        failed: None,
    })
    .unwrap();
    let kid_row = rows.iter().find(|r| r["id"] == kid.id.to_string()).unwrap();
    assert_eq!(
        kid_row.get("parent"),
        root_row.get("parent"),
        "a known child of a kept root is listed at the root: {kid_row}"
    );

    let err = call(
        &table,
        "agent.move",
        json!({ "target": holder.id.to_string(), "parent": lead.id.to_string() }),
    )
    .expect_err("a root with kept children cannot become a child");
    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(
        err.message().contains(KEPT_CHILDREN_REFUSAL),
        "{}",
        err.message()
    );
    assert_eq!(
        manager.agent_snapshot(holder.id).unwrap().parent_id,
        None,
        "nothing moved"
    );

    // kid is listed at the root, but its stored parent is kept — moving under it says so.
    let err = call(
        &table,
        "agent.move",
        json!({ "target": lead.id.to_string(), "parent": kid.id.to_string() }),
    )
    .expect_err("a parent under a kept agent takes no child");
    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(
        err.message().contains(KEPT_PARENT_REFUSAL),
        "{}",
        err.message()
    );
    assert_eq!(manager.agent_snapshot(lead.id).unwrap().parent_id, None);
    let _ = std::fs::remove_dir_all(&dir);
}

/// ★Pins **the value itself** of [`NEW_AGENT_OUTPUT_FORMAT`] as a literal★ — every reader of the constant compares relatively (`assert_eq!(…, NEW_AGENT_OUTPUT_FORMAT)`), so flipping it to `Terminal` moves those assertions along and **the whole workspace stays green**
/// (no literal assertion existed). Relative comparison measures 「both branches look at the same home」, not 「what is in it」 — the latter is what the user sees (chat or terminal after creation). Changing the value is a decision (ADR-0078).
#[test]
fn the_new_agent_default_output_format_is_pinned_to_a_literal() {
    assert_eq!(NEW_AGENT_OUTPUT_FORMAT, CoreAgentOutputFormat::StreamJson);
}

/// The value list of that field the `agent.new` declaration advertised — **the list callers actually see**. If the test wrote this by hand,
/// it would become a third list and create the very divergence it meant to measure.
fn advertised(field: &str) -> Vec<String> {
    let schema: serde_json::Value =
        serde_json::from_str(AgentNewArgs::SPEC.args_schema).expect("args schema");
    // ★Both shapes are read★ — a required field spreads as `{"enum":[…]}`, an omittable one is wrapped as
    //   `{"anyOf":[{"enum":[…]},…]}`; reading one shape would make the sweep an **empty list** when the field switches
    //   required/optional, silently measuring nothing
    //   (the caller's `is_empty` assertion is the last defense).
    let property = &schema["properties"][field];
    let branches = match property.get("anyOf") {
        Some(any_of) => any_of.as_array().expect("anyOf is an array").clone(),
        None => vec![property.clone()],
    };
    branches
        .iter()
        .filter_map(|branch| branch.get("enum"))
        .flat_map(|values| values.as_array().expect("enum array").clone())
        .map(|value| value.as_str().expect("string").to_string())
        .collect()
}

/// ★The place where **the compiler** binds the declaration vocabulary and the core vocabulary★ — prose binding would leave the declaration silently narrow when the core gains a variant, and that word would be rejected at the entry with `INVALID_ARGUMENT` (no error or log).
///
/// ★Half is **compilation**★ — the two `match`es below have no wildcard, so a new core variant **fails to compile** here; do not put `_ =>` when filling branches.
/// ★The other half comes from **the value list the declaration advertised**★ — hand-written words would let an edit adding a variant but not the list bypass the spelling check. Drawn from the advertisement: core gains a variant → `match` breaks → variant added to the
/// declaration → enters the advertisement → this sweep covers it.
#[test]
fn the_declared_vocabularies_are_pinned_to_the_core_ones() {
    // ── Output format: declaration variants ↔ core variants are one-to-one, down to the wire notation ──
    // A core variant's own word; `Chat` is the one extra word an argument takes (T-290).
    fn declared_output_format(core: CoreAgentOutputFormat) -> AgentModeWord {
        match core {
            CoreAgentOutputFormat::Terminal => AgentModeWord::Terminal,
            CoreAgentOutputFormat::StreamJson => AgentModeWord::StreamJson,
        }
    }
    let formats = advertised("mode");
    assert!(
        !formats.is_empty(),
        "if the advertisement is empty, this sweep is disarmed"
    );
    for word in &formats {
        let spelled = serde_json::Value::String(word.clone());
        if word == "Chat" {
            let declared: AgentModeWord =
                serde_json::from_value(spelled).expect("the declaration reads its own word");
            assert_eq!(
                output_format(Some(declared)),
                Some(CoreAgentOutputFormat::StreamJson)
            );
            continue;
        }
        // The same word must be read **on both sides** — if only one side reads it, that place is exactly the point of divergence.
        let declared: AgentModeWord = serde_json::from_value(spelled.clone())
            .expect("the declaration vocabulary reads the advertisement");
        let answered: AgentOutputFormat = serde_json::from_value(spelled.clone())
            .expect("the answer vocabulary reads the same word");
        assert_eq!(AgentOutputFormat::from(declared.clone()), answered);
        let core: CoreAgentOutputFormat =
            serde_json::from_value(spelled).expect("the core vocabulary reads the same word");
        assert_eq!(
            declared_output_format(core),
            declared,
            "{word}: the two vocabularies read the same word as different variants"
        );
        assert_eq!(
            output_format(Some(declared)),
            Some(core),
            "{word}: the declaration → core mapping must be one-to-one"
        );
    }

    // ── Harness ids: every stand-in id builds a launch that stores and reads back under its own id ──
    // ADR-0441: the closed backend vocabulary is gone — the ids come from the registry, and the profile file stores the id
    //   as the `harness` field of a `Harness` launch (a changed field name would be an old build unable to read the file).
    for registration in crate::backend::stand_in::STAND_INS {
        let built = AgentLaunch::harness(registration.id, NEW_AGENT_OUTPUT_FORMAT, vec![]);
        let stored = serde_json::to_value(&built).expect("core serialization");
        assert_eq!(
            (&stored["kind"], &stored["harness"]),
            (&json!("Harness"), &json!(registration.id)),
            "{}: the stored launch shape",
            registration.id
        );
        assert_eq!(
            serde_json::from_value::<AgentLaunch>(stored).expect("reads back"),
            built,
            "{}",
            registration.id
        );
    }
}

/// ★The ids passing today are the native `claude` · `codex`, **each working in both modes**★ — any spelling of the id.
///
/// ★The mode axis is measured here too★ — whether the mode was carried is visible only in **the stored launch** (`AgentNewOk` has no
/// such field); otherwise the suite would stay green even if one harness were pinned to one mode.
// ADR-0441
#[test]
fn new_accepts_both_declared_backends_and_refuses_the_rest() {
    for (word, id) in [("Claude", "claude"), ("codex", "codex")] {
        for (spelled, expected) in [
            ("Terminal", CoreAgentOutputFormat::Terminal),
            ("StreamJson", CoreAgentOutputFormat::StreamJson),
            // The words `harness.list` answers in `modes`.
            ("terminal", CoreAgentOutputFormat::Terminal),
            ("chat", CoreAgentOutputFormat::StreamJson),
        ] {
            let host = FakeHost::new();
            let (table, _notify) = wiring(&host);

            call(
                &table,
                "agent.new",
                json!({ "cwd": "C:/x", "harness": word, "mode": spelled }),
            )
            .unwrap_or_else(|e| panic!("{word}/{spelled}: rejected — {}", e.message()));

            let profiles = host.profiles.lock().unwrap();
            let stored = profiles.values().next().expect("one registered profile");
            // ★This entry does not grow the argument surface★ — extra_args stays empty.
            assert_eq!(
                stored.command,
                AgentLaunch::harness(id, expected, vec![]),
                "{word}/{spelled}"
            );
        }
    }

    // ★An id the registry does not accept is rejected before registration — spelling is not that axis★: a word differing only
    //   in case or surrounding spaces reads as the same id (`new_accepts_the_backend_word_in_any_casing`).
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);
    for outside in ["Gemini", "Shell", "codx"] {
        let err = call(
            &table,
            "agent.new",
            json!({ "cwd": "C:/x", "harness": outside }),
        )
        .expect_err("an id the registry does not accept");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{outside}");
        // It must say **everything** that works — saying only one would make the guidance fall behind the day a harness is added.
        for accepted in ["claude", "codex"] {
            assert!(
                err.message().contains(accepted),
                "{outside}: does not say the working id '{accepted}' — {}",
                err.message()
            );
        }
    }
    assert!(
        host.rows.lock().unwrap().is_empty(),
        "a rejection does not register"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a rejection does not notify"
    );
}

/// ★Not giving the field at all is a rejection — it does not silently become claude★. Unspecified used to mean `Claude`; with two backends that default folds 「did not choose」 and 「chose claude」 into one value (already removed from the spawn packet — the daemon's
/// `MISSING_HARNESS`), and leaving only this door would split that decision per entry.
#[test]
fn new_refuses_an_unspecified_harness_instead_of_defaulting() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);

    let err = call(&table, "agent.new", json!({ "cwd": "C:/x" }))
        .expect_err("not choosing is not choosing claude");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert!(
        err.message().contains("harness"),
        "must say which field is empty: {}",
        err.message()
    );
    assert!(
        host.rows.lock().unwrap().is_empty(),
        "a rejection does not register"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a rejection does not notify"
    );
}

#[test]
fn rename_splits_renamed_from_unchanged() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    *host.rename_result.lock().unwrap() = Some(RenameOutcome::Unchanged("alpha".to_string()));
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.rename",
        json!({ "target": "alpha", "name": "alpha" }),
    )
    .expect("rename");
    assert_eq!(out["outcome"], "unchanged");

    let out = call(
        &table,
        "agent.rename",
        json!({ "target": "alpha", "name": "beta" }),
    )
    .expect("rename");
    assert_eq!(out["outcome"], "renamed");
    assert_eq!(out["name"], "beta");
    assert_eq!(
        *notify.calls.lock().unwrap(),
        2,
        "both outcomes change the roster display, so they announce"
    );
}

#[test]
fn rename_exhaustion_is_a_conflict() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    *host.rename_result.lock().unwrap() = Some(RenameOutcome::Exhausted);
    let (table, _notify) = wiring(&host);

    let err = call(
        &table,
        "agent.rename",
        json!({ "target": "alpha", "name": "beta" }),
    )
    .expect_err("name space exhausted");
    assert_eq!(err.code(), ErrorCode::Conflict);
}

/// ★`null` is an active instruction to 「detach to root」, and **absence is rejected**★ — folding them would make one typo field
/// silently run a hierarchy release.
#[test]
fn move_splits_an_absent_parent_from_an_explicit_null() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.move",
        json!({ "target": "alpha", "parent": null }),
    )
    .expect("null = to top level");
    assert_eq!(out["parent"], serde_json::Value::Null);
    assert_eq!(
        out["name"], "alpha",
        "the success response carries the name"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "announces the roster change"
    );

    let err =
        call(&table, "agent.move", json!({ "target": "alpha" })).expect_err("absence is rejected");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert!(
        err.message().contains("parent"),
        "says which field is missing: {}",
        err.message()
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "a rejection does not notify"
    );
}

#[test]
fn a_structural_rejection_is_conflict() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    host.with_agent("beta", false, false);
    *host.reparent_ok.lock().unwrap() = false;
    let (table, notify) = wiring(&host);

    let err = call(
        &table,
        "agent.move",
        json!({ "target": "alpha", "parent": "beta" }),
    )
    .expect_err("the tree structure refuses");
    assert_eq!(err.code(), ErrorCode::Conflict);
    assert_eq!(*notify.calls.lock().unwrap(), 0);
}

/// ★A single `false` is not read as a reason★ — vanished in the meantime and a structural conflict have different things for the caller to do.
#[test]
fn a_target_that_vanished_mid_move_is_not_found() {
    let host = FakeHost::new();
    let alpha = host.with_agent("alpha", false, false);
    *host.reparent_ok.lock().unwrap() = false;
    *host.vanish_on_reparent.lock().unwrap() = Some(alpha);
    let (table, _notify) = wiring(&host);

    let err = call(
        &table,
        "agent.move",
        json!({ "target": "alpha", "parent": null }),
    )
    .expect_err("the target vanished");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert!(err.message().contains("alpha"), "{}", err.message());
}

/// ★Name the side that vanished★ — if only the parent disappeared but the child's name were given, the caller would hear that an agent that is perfectly there
/// is missing and search in the wrong place.
#[test]
fn a_parent_that_vanished_mid_move_names_the_parent_not_the_child() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let beta = host.with_agent("beta", false, false);
    *host.reparent_ok.lock().unwrap() = false;
    *host.vanish_on_reparent.lock().unwrap() = Some(beta);
    let (table, _notify) = wiring(&host);

    let err = call(
        &table,
        "agent.move",
        json!({ "target": "alpha", "parent": "beta" }),
    )
    .expect_err("the new parent vanished");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert!(
        err.message().contains("beta") && !err.message().contains("alpha"),
        "must point at the side that vanished: {}",
        err.message()
    );
}

#[test]
fn unknown_target_is_not_found_and_ambiguous_target_is_conflict() {
    let host = FakeHost::new();
    host.with_agent("twin", false, false);
    host.with_agent("twin", false, false);
    let (table, _notify) = wiring(&host);

    let missing =
        call(&table, "agent.spawn", json!({ "target": "nope" })).expect_err("a missing name");
    assert_eq!(missing.code(), ErrorCode::NotFound);

    let ambiguous = call(&table, "agent.spawn", json!({ "target": "twin" }))
        .expect_err("two with the same name");
    assert_eq!(ambiguous.code(), ErrorCode::Conflict);
}

#[test]
fn an_id_is_matched_before_a_name() {
    let host = FakeHost::new();
    let id = host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    call(&table, "agent.spawn", json!({ "target": id.to_string() })).expect("id pointing");
    assert_eq!(host.started.lock().unwrap()[0].0, id);
}

#[test]
fn a_blank_value_is_refused_not_treated_as_absent() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    let err = call(
        &table,
        "agent.move",
        json!({ "target": "alpha", "parent": "   " }),
    )
    .expect_err("a whitespace-only value");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    // ★For the same field, whichever mistake was made, the same branch is told★: if the blank-value text hid the `null` (detach to top
    //   level)
    //   the absence text tells about, the caller would read that putting a value into that field is the only way.
    assert!(
        err.message().contains("null"),
        "must tell the null branch for a blank value too: {}",
        err.message()
    );
}

/// ★Doing as the rejection text says must work★: telling a caller who sent a required field blank "may be omitted" would get the omitting retry **rejected again** (as 「missing」) and the LLM circles the same place; a required field is told only to fill in a value.
#[test]
fn the_advice_for_a_blank_required_field_does_not_tell_the_caller_to_drop_it() {
    let host = FakeHost::new();
    let (table, notify) = wiring(&host);

    let required = call(
        &table,
        "agent.new",
        json!({ "cwd": "   ", "harness": "Claude" }),
    )
    .expect_err("the field deciding where to create is blank")
    .message()
    .to_string();
    assert!(
        required.contains("cwd needs a real value"),
        "must say to fill the value: {required}"
    );
    assert!(
        !required.contains("left out"),
        "saying to omit it gets the retry rejected again as 「missing」: {required}"
    );
    // ★A rejection creates nothing★ — if the check were pushed after registration, a call with blank arguments would create an agent
    //   and then
    //   answer with a rejection (the caller reads it as a failure and calls again — only the names grow one by one).
    assert!(
        host.rows.lock().unwrap().is_empty(),
        "a rejection does not register"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a rejection does not notify"
    );

    // An optional field is the opposite — omitting it is the way that actually works, so that way is told too.
    let optional = call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/x", "name": " ", "harness": "Claude" }),
    )
    .expect_err("an optional field is blank")
    .message()
    .to_string();
    assert!(
        optional.contains("name") && optional.contains("left out"),
        "saying an optional field may be omitted is true: {optional}"
    );
    assert!(
        host.rows.lock().unwrap().is_empty(),
        "a rejection does not register"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a rejection does not notify"
    );

    // The retry that omitted it as told actually works.
    call(
        &table,
        "agent.new",
        json!({ "cwd": "C:/x", "harness": "Claude" }),
    )
    .expect("following the omit guidance works");
}

/// ★Both fields of `rename` are **required**★ — telling either 「may be omitted」 would get the omitting retry rejected at the entry check with 「requires …」.
///
/// ★A property to look at **per call site**, not per field★: whether blank-value guidance is right depends on what that field must be in that verb, so checking the shared function once guards no verb.
#[test]
fn a_blank_rename_argument_is_told_to_fill_it_not_to_drop_it() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, notify) = wiring(&host);

    for (args, blank) in [
        (json!({ "target": "alpha", "name": "  " }), "name"),
        (json!({ "target": " ", "name": "beta" }), "target"),
    ] {
        let refusal = call(&table, "agent.rename", args.clone())
            .expect_err("blank value")
            .message()
            .to_string();

        assert!(
            refusal.contains(&format!("{blank} needs a real value")),
            "must say to fill in {blank}: {refusal}"
        );
        assert!(
            !refusal.contains("left out"),
            "saying to omit {blank} gets that retry rejected again with requires: {refusal}"
        );
        assert_eq!(
            *notify.calls.lock().unwrap(),
            0,
            "a rejection does not notify"
        );
    }

    // The retry that filled both fields as the text said works.
    let out = call(
        &table,
        "agent.rename",
        json!({ "target": "alpha", "name": "beta" }),
    )
    .expect("filling in as guided works");
    assert_eq!(out["name"], "beta", "{out}");
}

/// ★The constraint of `spawn` is **a combination**, not a field★: `cwd` is `Option` by declaration so 「may be omitted」 is true there, but omitting it is rejected again with 「either target or cwd must be given」; the text must state the combination in one go.
#[test]
fn a_blank_spawn_argument_is_told_what_actually_satisfies_the_verb() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, notify) = wiring(&host);
    let before = host.rows.lock().unwrap().len();

    let refusal = call(&table, "agent.spawn", json!({ "cwd": "  " }))
        .expect_err("blank cwd")
        .message()
        .to_string();

    assert!(
        refusal.contains("cwd"),
        "must point out which field: {refusal}"
    );
    assert!(
        !refusal.contains("left out"),
        "saying to omit it gets that retry rejected again: {refusal}"
    );
    assert!(
        refusal.contains("target") && refusal.contains("cwd"),
        "must say what to give for it to work (one of the two): {refusal}"
    );
    // ★In this verb the rejection must come **before anything irreversible**★: a blank-value check after the combination branch would
    //   let a blank `cwd` **create an agent and notify** and then answer with a rejection; the caller reads a failure, calls again,
    //   names grow
    //   one by one, and the created ones cannot be deleted (ADR-0122).
    assert_eq!(
        host.rows.lock().unwrap().len(),
        before,
        "the rejection created an agent"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a rejection does not notify"
    );

    // **Both** ways the text points at actually work.
    call(&table, "agent.spawn", json!({ "target": "alpha" })).expect("the wake way");
    call(
        &table,
        "agent.spawn",
        json!({ "harness": "claude", "cwd": "C:/work/new" }),
    )
    .expect("the create way");
}

/// ★`move` points out the two blank fields **at once**★ — rejecting only `parent` first would make the caller hear about `target` only on the next trip after fixing it
/// (two round trips for one mistyped call). And the `null` branch of `parent` still remains.
#[test]
fn a_move_with_two_blank_fields_names_both_in_one_trip() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    let refusal = call(
        &table,
        "agent.move",
        json!({ "target": " ", "parent": "  " }),
    )
    .expect_err("both blank")
    .message()
    .to_string();

    assert!(
        refusal.contains("target"),
        "the sibling field was hidden: {refusal}"
    );
    assert!(refusal.contains("parent"), "{refusal}");
    assert!(
        refusal.contains("null"),
        "points out at once without losing the null branch: {refusal}"
    );

    // The retry fixed as the text said works.
    call(
        &table,
        "agent.move",
        json!({ "target": "alpha", "parent": null }),
    )
    .expect("fixing as guided works");
}

/// ★With several blank fields, all of them come out★ — pointing one at a time would make a caller who sent three unset shell variables repeat rejection and fix
/// three times (the same discipline as the entry's unknown-field check).
#[test]
fn every_blank_field_is_named_not_just_the_first() {
    let (table, _notify) = wiring(&FakeHost::new());

    let err = call(
        &table,
        "agent.spawn",
        json!({ "target": " ", "cwd": "  ", "name": "\t" }),
    )
    .expect_err("all blank");

    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    for field in ["target", "cwd", "name"] {
        assert!(
            err.message().contains(field),
            "{field} is missing: {}",
            err.message()
        );
    }
}

// ── State honesty ──────────────────────────────────────────────────────────────

/// ★The change verbs and `list` must pass through the same function so the two answers cannot diverge★ — every state is pinned here.
///
/// ★Known blind spot (not fixed)★: the list below is **hand-written** and `state_of` emits asleep through a catch-all (`_ =>`), so a new 「live-natured」 variant would silently go out as asleep with this test green; filling the list automatically needs a shape change on the
/// `AgentStatus` side.
#[test]
fn every_status_maps_to_one_of_the_agent_state_words() {
    assert_eq!(
        state_of(None),
        AGENT_STATE_SLEEPING,
        "no session means asleep"
    );
    assert_eq!(state_of(Some(&AgentStatus::Running)), AGENT_STATE_LIVE);
    assert_eq!(
        state_of(Some(&AgentStatus::Exiting)),
        AGENT_STATE_LIVE,
        "going down is still alive"
    );
    for dead in [
        AgentStatus::Exited { code: Some(0) },
        AgentStatus::Exited { code: None },
        AgentStatus::Killed,
        AgentStatus::Failed {
            message: "boom".to_string(),
        },
    ] {
        assert_eq!(
            state_of(Some(&dead)),
            AGENT_STATE_SLEEPING,
            "a corpse is not alive: {dead:?}"
        );
    }
    // ADR-0475: a launch waiting for its runtime adapter is neither — a caller must not start it again as asleep.
    assert_eq!(
        state_of(Some(&AgentStatus::Preparing {
            runtime: crate::types::RuntimeRef {
                plugin: "p".into(),
                adapter: "a".into(),
            },
        })),
        AGENT_STATE_PREPARING
    );
    // Not mixed with the message outcome vocabulary (mixing the two axes once tangled decisions — ADR-0116).
    for message_word in ["delivered", "pending", "failed"] {
        assert_ne!(AGENT_STATE_LIVE, message_word);
        assert_ne!(AGENT_STATE_SLEEPING, message_word);
        assert_ne!(AGENT_STATE_PREPARING, message_word);
    }
}

/// ★`agent.list` names a preparing agent `preparing` and carries a sleeping agent's failure reason in `failed`★ (ADR-0475) —
/// `resolve` does not count a preparing agent as live.
#[test]
fn list_says_preparing_and_carries_the_failure_reason() {
    let host = FakeHost::new();
    host.with_status(
        "prep",
        Some(AgentStatus::Preparing {
            runtime: crate::types::RuntimeRef {
                plugin: "p".into(),
                adapter: "a".into(),
            },
        }),
        false,
    );
    host.with_agent("failed", false, false);
    host.rows.lock().unwrap().last_mut().unwrap().failed =
        Some("p/a: download failed — start the agent again to retry".into());
    let (table, _notify) = wiring(&host);

    let out = call(&table, "agent.list", json!({})).expect("query");
    let row = |name: &str| {
        out["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .cloned()
            .unwrap()
    };
    assert_eq!(row("prep")["state"], AGENT_STATE_PREPARING);
    assert_eq!(row("prep")["failed"], serde_json::Value::Null);
    assert_eq!(row("failed")["state"], AGENT_STATE_SLEEPING);
    assert_eq!(
        row("failed")["failed"],
        "p/a: download failed — start the agent again to retry"
    );
    let resolved = call(&table, "agent.resolve", json!({ "targets": ["prep"] })).expect("resolve");
    assert_eq!(resolved["agents"][0]["live"], false);
}

/// ★A wake that enters the preparing phase answers `preparing` with the adapter and its state at the answer★ (ADR-0475).
#[test]
fn a_spawn_that_starts_preparing_names_the_adapter_and_its_state() {
    struct Fixed(RuntimeSnapshot);
    impl RuntimeStatusHost for Fixed {
        fn runtime_snapshot(&self) -> RuntimeSnapshot {
            self.0.clone()
        }
    }
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    *host.started_status.lock().unwrap() = Some(AgentStatus::Preparing {
        runtime: crate::types::RuntimeRef {
            plugin: "p".into(),
            adapter: "a".into(),
        },
    });
    let notify = Arc::new(FakeNotify::default());
    let table = make_table(
        Arc::clone(&host) as Arc<dyn AgentCommandHost>,
        Arc::clone(&notify) as Arc<dyn RosterChanged>,
        Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
        crate::library_commands::fake::FakeLibrary::unplugged(),
        Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
        Arc::new(Fixed(RuntimeSnapshot {
            revision: 7,
            node: EntryState::Queued,
            adapters: vec![(
                crate::runtime::snapshot::RuntimeKey::new("p", "a").unwrap(),
                EntryState::Downloading {
                    bytes: 1,
                    total: Some(2),
                },
            )],
        })) as Arc<dyn RuntimeStatusHost>,
    );

    let out = call(&table, "agent.spawn", json!({ "target": "alpha" })).expect("wake");
    assert_eq!(out["state"], AGENT_STATE_PREPARING);
    assert_eq!(
        out["runtime"],
        json!({ "plugin": "p", "adapter": "a", "revision": 7, "state": "Downloading" })
    );
}

/// ★The response state is **derived**, not a literal★: if `spawn` answered alive for an agent that died right after launching (ADR-0082 resume early exit — no fresh fallback) the next `list` would say asleep and the caller would write mail to a corpse. Baking `"live"` into
/// `started_payload` dies here.
#[test]
fn a_spawn_whose_activation_lands_terminal_reports_sleeping() {
    for terminal in [
        AgentStatus::Exited { code: Some(1) },
        AgentStatus::Killed,
        AgentStatus::Failed {
            message: "resume died".to_string(),
        },
    ] {
        let host = FakeHost::new();
        host.with_agent("alpha", false, true);
        *host.started_status.lock().unwrap() = Some(terminal.clone());
        let (table, _notify) = wiring(&host);

        let woken = call(&table, "agent.spawn", json!({ "target": "alpha" })).expect("wake");
        assert_eq!(
            woken["state"], AGENT_STATE_SLEEPING,
            "something that died right after waking must not be reported as alive: {terminal:?}"
        );
        assert_eq!(woken["created"], false);

        let born = call(
            &table,
            "agent.spawn",
            json!({ "harness": "claude", "cwd": "C:/work/beta" }),
        )
        .expect("create and launch");
        assert_eq!(
            born["state"], AGENT_STATE_SLEEPING,
            "the create path uses the same derivation: {terminal:?}"
        );
        assert_eq!(born["created"], true);
    }
}

/// Terminal states held in the roster come out as the same words — the other half of the axis that change verbs and queries pass through one function.
#[test]
fn the_roster_reports_a_terminal_status_as_sleeping() {
    let host = FakeHost::new();
    host.with_status(
        "zombie",
        Some(AgentStatus::Failed {
            message: "died".to_string(),
        }),
        false,
    );
    host.with_status("alive", Some(AgentStatus::Running), false);
    let (table, _notify) = wiring(&host);

    let out = call(&table, "agent.list", json!({})).expect("query");
    let agents = out["agents"].as_array().expect("array");
    assert_eq!(agents[0]["state"], AGENT_STATE_SLEEPING, "{out}");
    assert_eq!(agents[1]["state"], AGENT_STATE_LIVE, "{out}");
}

/// ★The name of the move response is the value **after** applying★ — carrying the resolve-time value would, because of a rename committed in between, make the response
/// 「old name + new parent」, a combination that never existed, and the caller would type the next command with that old name.
#[test]
fn move_reports_the_name_the_agent_has_after_the_move() {
    let host = FakeHost::new();
    let helper = host.with_agent("helper", false, false);
    let lead = host.with_agent("lead", false, false);
    // ★The old parent is planted★: the only way to tell whether the response's `parent` is **the parent this call instructed** or the
    //   old value left in the roster (otherwise both carry the same value). ★The fake manager does not fix the parent field★, so the
    //   old value stays.
    let stale = AgentId::new_v4();
    for row in host.rows.lock().unwrap().iter_mut() {
        if row.id == helper {
            row.parent = Some(stale);
        }
    }
    *host.rename_on_reparent.lock().unwrap() = Some("renamed".to_string());
    let (table, _notify) = wiring(&host);

    let out = call(
        &table,
        "agent.move",
        json!({ "target": "helper", "parent": "lead" }),
    )
    .expect("move");
    assert_eq!(out["name"], "renamed", "{out}");
    assert_eq!(
        out["parent"],
        lead.to_string(),
        "carries the parent this call attached (not the old parent left in the roster): {out}"
    );
}

/// ★A target applied but vanished in the meantime★ — the response must not become **a nameless success row** (an empty name would make the caller's decider read the success as "an unreadable response" and record a move that happened as a failure).
///
/// ★Resolution must succeed to reach this branch★: an emptied roster would make `resolve` emit `NOT_FOUND` first, so the vanishing is caused **at apply time** (`vanish_on_reparent`).
#[test]
fn move_falls_back_to_the_resolved_name_when_the_agent_vanishes_after_the_move() {
    let host = FakeHost::new();
    let helper = host.with_agent("helper", false, false);
    // The apply succeeds (reparent_ok = true) but within that call it vanishes from the roster.
    *host.vanish_on_reparent.lock().unwrap() = Some(helper);
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.move",
        json!({ "target": "helper", "parent": null }),
    )
    .expect("the apply itself succeeded");

    // ★Without this assertion the test does not exercise the fallback★: if the row remained, `current_name` would give a value and
    //   the name assertion below would pass as is — that is, green even if the seam did not fire.
    assert!(
        host.roster().iter().all(|row| row.id != helper),
        "premise: it must have vanished from the roster during the apply for the fallback to run"
    );
    assert_eq!(
        out["name"], "helper",
        "if it cannot be read after applying, fall back to the resolve-time name (no empty name): {out}"
    );
    assert_eq!(out["agent_id"], helper.to_string(), "{out}");
    assert!(
        out["name"].as_str().is_some_and(|n| !n.is_empty()),
        "a nameless row must not be carried in a success response: {out}"
    );
    // Even if the target vanished, **the parent axis carries the value this call instructed** — an empty or missing `parent` would
    //   leave the caller unable to read what was applied. (The old-parent defect splits only while the roster remains; the neighboring
    //   test looks at it.)
    assert!(
        out["parent"].is_null(),
        "it was told to detach, so null: {out}"
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        1,
        "it was applied, so it announces"
    );
}

// ── Pointing resolution (the function the cross-check runs) ────────────────────────────────────────

/// ★This is the entry point the daemon's cross-check test runs★ — that this is the same function as the resolver the table's verbs use is
/// the premise of that check (`resolve` delegates to this function).
#[test]
fn resolve_in_matches_ids_first_then_exact_names_and_refuses_duplicates() {
    let host = FakeHost::new();
    let alpha = host.with_agent("alpha", false, false);
    let twin_a = host.with_agent("twin", false, false);
    let _twin_b = host.with_agent("twin", false, false);
    let roster = host.roster();

    assert_eq!(resolve_in(&roster, "alpha").expect("name match").id, alpha);
    assert_eq!(
        resolve_in(&roster, &twin_a.to_string())
            .expect("id match")
            .id,
        twin_a,
        "id pointing works even with the same name"
    );
    assert_eq!(
        resolve_in(&roster, "twin")
            .expect_err("two with the same name")
            .code(),
        ErrorCode::Conflict
    );
    for miss in ["ALPHA", "alph", " alpha", "alpha "] {
        assert_eq!(
            resolve_in(&roster, miss)
                .expect_err("exact match only")
                .code(),
            ErrorCode::NotFound,
            "{miss}"
        );
    }
}

/// ★Ids are accepted in every spelling `Uuid` reads — before names★: even if another agent carries the uppercase spelling as its name, the id
/// wins. An id-shaped value not in the roster falls through to the name and is absent.
#[test]
fn resolve_in_reads_every_uuid_spelling_as_the_id_before_names() {
    let alpha = AgentId::new_v4();
    let upper = alpha.to_string().to_uppercase();
    let row = |id: AgentId, name: &str| AgentRosterRow {
        id,
        canonical_name: name.to_string(),
        cwd: String::new(),
        parent: None,
        live: None,
        failed: None,
    };
    let roster = vec![row(alpha, "alpha"), row(AgentId::new_v4(), &upper)];

    for spelling in [
        upper.clone(),
        format!("{{{alpha}}}"),
        format!("{{{upper}}}"),
        alpha.simple().to_string(),
        alpha.simple().to_string().to_uppercase(),
        alpha.urn().to_string(),
    ] {
        assert_eq!(
            resolve_in(&roster, &spelling).expect("id spelling").id,
            alpha,
            "{spelling}"
        );
    }
    let ghost = AgentId::new_v4().to_string().to_uppercase();
    assert_eq!(
        resolve_in(&roster, &ghost)
            .expect_err("an id not in the roster")
            .code(),
        ErrorCode::NotFound
    );
    assert_eq!(
        resolve_in(&roster, &format!(" {alpha}"))
            .expect_err("no whitespace correction")
            .code(),
        ErrorCode::NotFound
    );
}

// ── Candidates of pointing failures (TRD S28 §6) ───────────────────────────────────────────────

/// Plants name lines into the roster as is — candidates look only at roster rows, so no profile is needed.
fn roster_of(names: &[&str]) -> Vec<AgentRosterRow> {
    names
        .iter()
        .map(|name| AgentRosterRow {
            id: AgentId::new_v4(),
            canonical_name: name.to_string(),
            cwd: format!("C:/work/{name}"),
            parent: None,
            live: None,
            failed: None,
        })
        .collect()
}

// ADR-0307
#[test]
fn a_missing_name_lists_the_names_that_contain_it_ignoring_case() {
    let roster = roster_of(&["alpha-main", "beta", "ALPHA-two", "gamma"]);

    let err = resolve_in(&roster, "alpha").expect_err("there is no exact match");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert!(
        err.message().starts_with(&not_found_message("alpha")),
        "the old text stays in front as is: {}",
        err.message()
    );
    // In name order (byte order — uppercase first).
    assert!(
        err.message()
            .ends_with(" — candidates: ALPHA-two, alpha-main"),
        "{}",
        err.message()
    );
}

/// Without containing names, the first five of all in name order — the same name once.
// ADR-0307
#[test]
fn with_no_containing_name_the_first_five_distinct_names_by_name_are_listed() {
    let roster = roster_of(&["f", "b", "d", "b", "a", "e", "c"]);

    let err = resolve_in(&roster, "zzz").expect_err("absent");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert!(
        err.message().ends_with(" — candidates: a, b, c, d, e"),
        "{}",
        err.message()
    );
}

/// ★The order of roster rows does not change the candidates★ — asleep rows of the production roster come in HashMap order.
// ADR-0307
#[test]
fn candidates_do_not_depend_on_roster_row_order() {
    let forward = roster_of(&["g", "f", "e", "d", "c", "b", "a", "twin", "twin"]);
    let mut backward: Vec<AgentRosterRow> = forward
        .iter()
        .map(|row| AgentRosterRow {
            id: row.id,
            canonical_name: row.canonical_name.clone(),
            cwd: row.cwd.clone(),
            parent: None,
            live: None,
            failed: None,
        })
        .collect();
    backward.reverse();

    for token in ["zzz", "twin"] {
        assert_eq!(
            resolve_in(&forward, token).expect_err("failure").message(),
            resolve_in(&backward, token).expect_err("failure").message(),
            "{token}"
        );
    }
}

/// An empty roster gives `none` — without the tail, 「no candidates」 and 「a text that carries no candidates」 look the same.
#[test]
fn an_empty_roster_says_there_are_no_candidates() {
    let err = resolve_in(&[], "alpha").expect_err("absent");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert_eq!(
        err.message(),
        format!("{} — candidates: none", not_found_message("alpha"))
    );
}

/// Candidates for the same name are ids, not names — giving the name again would be the same CONFLICT again.
// ADR-0307
#[test]
fn a_duplicate_name_lists_the_clashing_ids_up_to_five() {
    let roster = roster_of(&["other", "twin", "twin"]);
    let err = resolve_in(&roster, "twin").expect_err("two with the same name");
    assert_eq!(err.code(), ErrorCode::Conflict);
    assert!(
        err.message()
            .starts_with("more than one agent is called 'twin'"),
        "{}",
        err.message()
    );
    let mut pair = [roster[1].id.to_string(), roster[2].id.to_string()];
    pair.sort();
    assert!(
        err.message()
            .ends_with(&format!(" — candidates: {}, {}", pair[0], pair[1])),
        "{}",
        err.message()
    );

    let crowd = roster_of(&["twin"; 7]);
    let err = resolve_in(&crowd, "twin").expect_err("seven with the same name");
    let mut ids: Vec<String> = crowd.iter().map(|row| row.id.to_string()).collect();
    ids.sort();
    ids.truncate(5);
    assert!(
        err.message()
            .ends_with(&format!(" — candidates: {}", ids.join(", "))),
        "{}",
        err.message()
    );
}

/// Candidates come from the one resolver, so every verb taking `target` receives them together.
#[test]
fn a_target_verb_carries_the_candidates_too() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    let err = call(
        &table,
        "agent.rename",
        json!({ "target": "alp", "name": "x" }),
    )
    .expect_err("a missing name");
    assert_eq!(err.code(), ErrorCode::NotFound);
    assert!(
        err.message().ends_with(" — candidates: alpha"),
        "{}",
        err.message()
    );
}

// ── agent.resolve ────────────────────────────────────────────────────────────

// ADR-0307
#[test]
fn resolve_answers_every_target_in_order_with_name_id_and_liveness() {
    let host = FakeHost::new();
    let alpha = host.with_agent("alpha", true, false);
    let beta = host.with_agent("beta", false, false);
    let corpse = host.with_status("gamma", Some(AgentStatus::Killed), false);
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.resolve",
        json!({ "targets": ["beta", alpha.to_string(), "gamma", "alpha"] }),
    )
    .expect("all resolve");
    assert_eq!(
        out,
        json!({ "agents": [
            { "target": "beta", "id": beta.to_string(), "name": "beta", "live": false },
            { "target": alpha.to_string(), "id": alpha.to_string(), "name": "alpha", "live": true },
            { "target": "gamma", "id": corpse.to_string(), "name": "gamma", "live": false },
            { "target": "alpha", "id": alpha.to_string(), "name": "alpha", "live": true },
        ]})
    );
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "a query does not change the roster"
    );
}

/// ★`live` is one decision with the `state` of `agent.list`★ — even if the session remains, an ended incarnation (not yet collected by the reaper)
/// is not alive (ADR-0116).
#[test]
fn resolve_and_list_agree_on_liveness() {
    let host = FakeHost::new();
    host.with_status("exiting", Some(AgentStatus::Exiting), false);
    host.with_status("exited", Some(AgentStatus::Exited { code: Some(0) }), false);
    host.with_agent("asleep", false, false);
    let (table, _notify) = wiring(&host);

    let listed = call(&table, "agent.list", json!({})).expect("query");
    let resolved = call(
        &table,
        "agent.resolve",
        json!({ "targets": ["exiting", "exited", "asleep"] }),
    )
    .expect("query");
    for (row, answer) in listed["agents"]
        .as_array()
        .expect("array")
        .iter()
        .zip(resolved["agents"].as_array().expect("array"))
    {
        assert_eq!(
            answer["live"].as_bool(),
            Some(row["state"] == AGENT_STATE_LIVE),
            "{row} / {answer}"
        );
    }
}

/// Exactly the form the shell reads — `targets[` + decimal position + `]: `. `None` if the form does not match.
fn failing_position(message: &str) -> Option<usize> {
    let rest = message.strip_prefix("targets[")?;
    let (digits, after) = rest.split_once(']')?;
    after.strip_prefix(": ")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// ★A failure caused by one word keeps its code and its text starts with `targets[i]: ` — the shell reads this head★ (the declaration header comment). With several blank words the head is the first position.
// ADR-0307
#[test]
fn the_resolve_failure_prefix_is_a_stable_contract() {
    let host = FakeHost::new();
    host.with_agent("alpha", true, false);
    host.with_agent("twin", false, false);
    host.with_agent("twin", false, false);
    let (table, _notify) = wiring(&host);
    let fail = |targets: serde_json::Value| {
        call(&table, "agent.resolve", json!({ "targets": targets })).expect_err("failure")
    };

    let missing = fail(json!(["alpha", "ghost"]));
    assert_eq!(missing.code(), ErrorCode::NotFound);
    assert_eq!(
        failing_position(missing.message()),
        Some(1),
        "{}",
        missing.message()
    );
    assert!(
        missing
            .message()
            .starts_with("targets[1]: no agent called 'ghost'"),
        "{}",
        missing.message()
    );
    assert!(
        missing.message().ends_with(" — candidates: alpha, twin"),
        "{}",
        missing.message()
    );

    let ambiguous = fail(json!(["alpha", "alpha", "twin"]));
    assert_eq!(ambiguous.code(), ErrorCode::Conflict);
    assert_eq!(
        failing_position(ambiguous.message()),
        Some(2),
        "{}",
        ambiguous.message()
    );
    assert!(
        ambiguous
            .message()
            .starts_with("targets[2]: more than one agent is called 'twin'"),
        "{}",
        ambiguous.message()
    );

    // Blank words are checked before reaching the resolver — a later blank word is rejected before a missing name at an earlier
    //   position (0).
    let blank = fail(json!(["ghost", "alpha", "  ", ""]));
    assert_eq!(blank.code(), ErrorCode::InvalidArgument);
    assert_eq!(
        failing_position(blank.message()),
        Some(2),
        "{}",
        blank.message()
    );
    assert!(
        blank.message().starts_with("targets[2]: blank value"),
        "{}",
        blank.message()
    );
    assert!(
        blank.message().ends_with("(also blank: targets[3])"),
        "the remaining blank positions are named at once too: {}",
        blank.message()
    );
}

#[test]
fn resolve_takes_one_to_eight_targets() {
    let host = FakeHost::new();
    host.with_agent("alpha", false, false);
    let (table, _notify) = wiring(&host);

    for count in [0, RESOLVE_TARGETS_MAX + 1] {
        let err = call(
            &table,
            "agent.resolve",
            json!({ "targets": vec!["alpha"; count] }),
        )
        .expect_err("count out of range");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{count}");
        assert_eq!(
            failing_position(err.message()),
            None,
            "a count rejection is not one word's failure, so there is no head: {}",
            err.message()
        );
    }
    let out = call(
        &table,
        "agent.resolve",
        json!({ "targets": vec!["alpha"; RESOLVE_TARGETS_MAX] }),
    )
    .expect("up to the cap is accepted");
    assert_eq!(
        out["agents"].as_array().map(Vec::len),
        Some(RESOLVE_TARGETS_MAX)
    );
}

/// ★The answer shape is pinned to a file★ — the shell does not depend on this crate and reads the answer as untyped JSON, and the shell tests' fake daemon builds answers from the same file (TRD S28 §6); a changed field name turns either side red.
// ADR-0307
#[test]
fn the_resolve_reply_matches_the_golden_fixture() {
    let golden: serde_json::Value =
        serde_json::from_str(include_str!("../../tests/fixtures/agent_resolve_ok.json"))
            .expect("the golden is JSON");
    let host = FakeHost::new();
    for (id, name, live) in [
        ("11111111-1111-4111-8111-111111111111", "alpha", true),
        ("22222222-2222-4222-8222-222222222222", "beta", false),
    ] {
        host.rows.lock().unwrap().push(AgentRosterRow {
            id: id.parse().expect("fixed id"),
            canonical_name: name.to_string(),
            cwd: format!("C:/work/{name}"),
            parent: None,
            live: live.then_some(AgentStatus::Running),
            failed: None,
        });
    }
    let (table, _notify) = wiring(&host);

    let out = call(
        &table,
        "agent.resolve",
        json!({ "targets": ["alpha", "beta"] }),
    )
    .expect("resolves");
    assert_eq!(out, golden);
}

#[test]
fn a_wrong_argument_type_is_invalid_argument() {
    let (table, _notify) = wiring(&FakeHost::new());
    let err = call(&table, "agent.rename", json!({ "target": 5 })).expect_err("type mismatch");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
}

#[test]
fn the_list_schema_inlines_the_nested_row_type() {
    let spec = AgentListArgs::SPEC;
    let ok: serde_json::Value =
        serde_json::from_str(spec.ok_schema).expect("the ok schema is JSON");
    assert_eq!(ok["properties"]["agents"]["type"], "array");
    assert_eq!(
        ok["properties"]["agents"]["items"]["properties"]["state"]["type"], "string",
        "a struct declared inside the block is spread inline"
    );
}

// ── Waiting-list query and cancel (ADR-0231 · TRD §5-6) ──

fn listed(id: &str, state: ListedState) -> crate::queued_input::ListedRow {
    crate::queued_input::ListedRow {
        id: id.into(),
        text: format!("text of {id}"),
        state,
    }
}

#[test]
fn the_queued_listing_carries_every_row_state_the_seq_the_incarnation_and_the_halt() {
    let host = FakeHost::new();
    let id = host.with_agent("alpha", true, false);
    *host.queued_listing.lock().unwrap() = Some(QueuedListing {
        rows: vec![
            listed("q1", ListedState::Queued),
            listed("q2", ListedState::Unconfirmed),
            listed("q5", ListedState::Sent),
            listed(
                "q3",
                ListedState::Cancelling {
                    answer: crate::queued_input::CancelAnswer::NotRemoved,
                    vendor_closed: true,
                },
            ),
            listed(
                "q4",
                ListedState::Cancelling {
                    answer: crate::queued_input::CancelAnswer::Unanswered,
                    vendor_closed: false,
                },
            ),
        ],
        as_of_seq: Some(7),
        epoch: 4_000_000_000,
        stopped_after_error: true,
    });
    let (table, notify) = wiring(&host);

    let out = call(
        &table,
        "agent.listQueuedInputs",
        json!({ "target": "alpha" }),
    )
    .expect("query succeeds");
    assert_eq!(
        out,
        json!({
            "inputs": [
                { "id": "q1", "text": "text of q1", "state": "queued", "cancel": null },
                { "id": "q2", "text": "text of q2", "state": "unconfirmed", "cancel": null },
                { "id": "q5", "text": "text of q5", "state": "sent", "cancel": null },
                { "id": "q3", "text": "text of q3", "state": "cancelling",
                  "cancel": { "answer": "not_removed", "vendor_closed": true } },
                { "id": "q4", "text": "text of q4", "state": "cancelling",
                  "cancel": { "answer": "none", "vendor_closed": false } },
            ],
            "as_of_seq": 7,
            "epoch": 4_000_000_000u32,
            "stopped_after_error": true,
        })
    );
    assert_eq!(*host.queued_calls.lock().unwrap(), vec![(id, None)]);
    assert_eq!(
        *notify.calls.lock().unwrap(),
        0,
        "does not change the roster"
    );
}

#[test]
fn an_empty_queue_lists_no_rows_and_a_null_seq() {
    let host = FakeHost::new();
    host.with_agent("alpha", true, false);
    *host.queued_listing.lock().unwrap() = Some(QueuedListing {
        rows: vec![],
        as_of_seq: None,
        epoch: 0,
        stopped_after_error: false,
    });
    let (table, _notify) = wiring(&host);
    let out = call(
        &table,
        "agent.listQueuedInputs",
        json!({ "target": "alpha" }),
    )
    .expect("query succeeds");
    assert_eq!(
        out,
        json!({ "inputs": [], "as_of_seq": null, "epoch": 0, "stopped_after_error": false })
    );
}

#[test]
fn listing_the_queue_of_an_asleep_unknown_or_ambiguous_agent_is_refused() {
    let host = FakeHost::new();
    host.with_agent("asleep", false, false);
    host.with_agent("twin", true, false);
    host.with_agent("twin", true, false);
    let (table, _notify) = wiring(&host);

    let asleep = call(
        &table,
        "agent.listQueuedInputs",
        json!({ "target": "asleep" }),
    )
    .expect_err("there is no live session");
    assert_eq!(asleep.code(), ErrorCode::NotFound);
    assert!(
        asleep.message().contains("not running"),
        "does not say that an agent in the roster is missing: {}",
        asleep.message()
    );
    for (target, code) in [
        ("nobody", ErrorCode::NotFound),
        ("twin", ErrorCode::Conflict),
    ] {
        let err = call(
            &table,
            "agent.listQueuedInputs",
            json!({ "target": target }),
        )
        .expect_err("pointing fails");
        assert_eq!(err.code(), code, "{target}");
    }
    let blank =
        call(&table, "agent.listQueuedInputs", json!({ "target": " " })).expect_err("blank value");
    assert_eq!(blank.code(), ErrorCode::InvalidArgument);
    assert_eq!(
        host.queued_calls.lock().unwrap().len(),
        1,
        "if the pointing does not stand, it does not reach the manager (asked only once, for the asleep agent)"
    );
}

/// The 「cancel result」 of the daemon row of TRD §7-1 — the session's answer is translated line by line into the verb response.
#[test]
fn cancel_translates_every_session_answer() {
    let answers: Vec<(Result<CancelOutcome, CancelError>, Result<&str, ErrorCode>)> = vec![
        (Ok(CancelOutcome::Cancelled), Ok("cancelled")),
        (Ok(CancelOutcome::Requested), Ok("requested")),
        (Err(CancelError::NotFound), Err(ErrorCode::NotFound)),
        (
            Err(CancelError::Write(PtyError::WriteFailed(
                "pipe closed".into(),
            ))),
            Err(ErrorCode::Internal),
        ),
    ];
    for (answer, expected) in answers {
        let host = FakeHost::new();
        let id = host.with_agent("alpha", true, false);
        let label = format!("{answer:?}");
        *host.cancel_answer.lock().unwrap() = Some(answer);
        let (table, notify) = wiring(&host);

        let got = call(
            &table,
            "agent.cancelQueuedInput",
            json!({ "target": "alpha", "input_id": "q1" }),
        );
        match expected {
            Ok(word) => assert_eq!(got.expect(&label), json!({ "outcome": word }), "{label}"),
            Err(code) => {
                let err = got.expect_err(&label);
                assert_eq!(err.code(), code, "{label}");
                if code == ErrorCode::Internal {
                    assert!(
                        err.message().contains("stays in the cancelling state"),
                        "a write failure says the entry stays pending cancel: {}",
                        err.message()
                    );
                }
            }
        }
        assert_eq!(
            *host.queued_calls.lock().unwrap(),
            vec![(id, Some("q1".to_string()))],
            "{label}: the resolved id and input_id are handed over as is"
        );
        assert_eq!(
            *notify.calls.lock().unwrap(),
            0,
            "{label}: does not change the roster"
        );
    }
}

/// ★The failure text calls it by the roster name★ — the daemon's common entry rewrites `target` as the resolved id, so carrying the token as is
/// would make the caller read a UUID it did not type.
#[test]
fn cancel_failures_name_the_agent_by_its_roster_name_even_when_targeted_by_id() {
    for answer in [
        CancelError::NotFound,
        CancelError::Write(PtyError::WriteFailed("pipe closed".into())),
    ] {
        let host = FakeHost::new();
        let id = host.with_agent("alpha", true, false);
        let label = format!("{answer:?}");
        *host.cancel_answer.lock().unwrap() = Some(Err(answer));
        let (table, _notify) = wiring(&host);

        let err = call(
            &table,
            "agent.cancelQueuedInput",
            json!({ "target": id.to_string(), "input_id": "q1" }),
        )
        .expect_err(&label);
        assert!(
            err.message().contains("'alpha'"),
            "{label}: {}",
            err.message()
        );
        assert!(
            !err.message().contains(&id.to_string()),
            "{label}: does not carry the id in the name position: {}",
            err.message()
        );
    }
}

#[test]
fn cancel_requires_an_input_id_and_refuses_a_blank_one_before_touching_the_agent() {
    let host = FakeHost::new();
    host.with_agent("alpha", true, false);
    let (table, _notify) = wiring(&host);

    for args in [
        json!({ "target": "alpha" }),
        json!({ "target": "alpha", "input_id": "" }),
        json!({ "target": "alpha", "input_id": "   " }),
        json!({ "target": " ", "input_id": "q1" }),
    ] {
        let err = call(&table, "agent.cancelQueuedInput", args.clone()).expect_err("rejection");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{args}");
    }
    let unknown = call(
        &table,
        "agent.cancelQueuedInput",
        json!({ "target": "nobody", "input_id": "q1" }),
    )
    .expect_err("pointing fails");
    assert_eq!(unknown.code(), ErrorCode::NotFound);
    assert!(
        host.queued_calls.lock().unwrap().is_empty(),
        "if the arguments or pointing do not stand, it does not reach the manager"
    );
}

/// The link's answer is translated line by line into the verb outcome (TRD S21-chat-ux §3-3).
// ADR-0237
#[test]
fn interrupt_translates_every_transport_answer() {
    let answers: Vec<(Result<(), PtyError>, Result<&str, ErrorCode>)> = vec![
        (Ok(()), Ok("requested")),
        (
            Err(PtyError::NotFound(AgentId::new_v4())),
            Err(ErrorCode::NotFound),
        ),
        (
            Err(PtyError::Unsupported("no turn in flight".into())),
            Err(ErrorCode::Conflict),
        ),
        (
            Err(PtyError::WriteFailed("pipe closed".into())),
            Err(ErrorCode::Internal),
        ),
    ];
    for (answer, expected) in answers {
        let host = FakeHost::new();
        let id = host.with_agent("alpha", true, false);
        let label = format!("{answer:?}");
        *host.interrupt_answer.lock().unwrap() = Some(answer);
        let (table, notify) = wiring(&host);

        let got = call(
            &table,
            "agent.interrupt",
            json!({ "target": id.to_string() }),
        );
        match expected {
            Ok(word) => assert_eq!(got.expect(&label), json!({ "outcome": word }), "{label}"),
            Err(code) => {
                let err = got.expect_err(&label);
                assert_eq!(err.code(), code, "{label}");
                assert!(
                    err.message().contains("'alpha'"),
                    "{label}: calls it by the roster name: {}",
                    err.message()
                );
            }
        }
        assert_eq!(*host.interrupt_calls.lock().unwrap(), vec![id], "{label}");
        assert_eq!(
            *notify.calls.lock().unwrap(),
            0,
            "{label}: does not change the roster"
        );
    }
}

#[test]
fn interrupt_refuses_a_blank_or_unknown_target_before_touching_the_agent() {
    let host = FakeHost::new();
    host.with_agent("alpha", true, false);
    let (table, _notify) = wiring(&host);

    let blank = call(&table, "agent.interrupt", json!({ "target": " " })).expect_err("blank value");
    assert_eq!(blank.code(), ErrorCode::InvalidArgument);
    let unknown =
        call(&table, "agent.interrupt", json!({ "target": "nobody" })).expect_err("pointing fails");
    assert_eq!(unknown.code(), ErrorCode::NotFound);
    assert!(
        host.interrupt_calls.lock().unwrap().is_empty(),
        "if the arguments or pointing do not stand, it does not reach the manager"
    );
}

#[test]
fn the_queue_list_schema_inlines_the_row_and_the_cancel_pair() {
    let ok: serde_json::Value =
        serde_json::from_str(AgentListQueuedInputsArgs::SPEC.ok_schema).expect("ok schema");
    let row = &ok["properties"]["inputs"]["items"]["properties"];
    assert_eq!(row["state"]["type"], "string");
    assert_eq!(
        row["cancel"]["anyOf"][0]["properties"]["vendor_closed"]["type"],
        "boolean"
    );
    let required: Vec<&str> = ok["required"]
        .as_array()
        .expect("required")
        .iter()
        .map(|v| v.as_str().expect("string"))
        .collect();
    assert_eq!(required, vec!["inputs", "epoch", "stopped_after_error"]);
}

/// `runtime.status` answers the port's snapshot, each state spread into its word and the fields that word names.
// ADR-0469
#[test]
fn runtime_status_answers_the_ports_snapshot_as_words_and_fields() {
    struct Fixed(RuntimeSnapshot);
    impl RuntimeStatusHost for Fixed {
        fn runtime_snapshot(&self) -> RuntimeSnapshot {
            self.0.clone()
        }
    }
    let key = |adapter| crate::runtime::snapshot::RuntimeKey::new("p", adapter).unwrap();
    let snapshot = RuntimeSnapshot {
        revision: 4,
        node: EntryState::Ready {
            path: PathBuf::from("node-dir"),
        },
        adapters: vec![
            (
                key("a"),
                EntryState::Downloading {
                    bytes: 5,
                    total: None,
                },
            ),
            (
                key("b"),
                EntryState::Failed {
                    reason: "HTTP status 404".to_owned(),
                    url: Some("https://r.example".to_owned()),
                },
            ),
            (
                key("c"),
                EntryState::Unavailable {
                    reason: "prefetch off".to_owned(),
                },
            ),
        ],
    };
    let table = make_table(
        FakeHost::new() as Arc<dyn AgentCommandHost>,
        Arc::new(FakeNotify::default()) as Arc<dyn RosterChanged>,
        Arc::new(FakeUsage::default()) as Arc<dyn UsageCommandHost>,
        crate::library_commands::fake::FakeLibrary::unplugged(),
        Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
        Arc::new(Fixed(snapshot)) as Arc<dyn RuntimeStatusHost>,
    );
    let out = call(&table, "runtime.status", json!({})).expect("query succeeds");
    let entry = |state: &str| json!({ "state": state, "reason": null, "url": null, "path": null, "bytes": null, "total": null });
    let mut node = entry("Ready");
    node["path"] = json!("node-dir");
    let mut a = entry("Downloading");
    a["bytes"] = json!(5);
    let mut b = entry("Failed");
    b["reason"] = json!("HTTP status 404");
    b["url"] = json!("https://r.example");
    let mut c = entry("Unavailable");
    c["reason"] = json!("prefetch off");
    assert_eq!(
        out,
        json!({
            "revision": 4,
            "node": node,
            "adapters": [
                { "plugin": "p", "adapter": "a", "entry": a },
                { "plugin": "p", "adapter": "b", "entry": b },
                { "plugin": "p", "adapter": "c", "entry": c },
            ],
        })
    );
}

// ── Usage (`usage.*` — TRD S21 usage-limit-slot §1-6) ───────────────────────────────────────────

fn usage_table(usage: &Arc<FakeUsage>) -> CommandTable {
    make_table(
        FakeHost::new() as Arc<dyn AgentCommandHost>,
        Arc::new(FakeNotify::default()) as Arc<dyn RosterChanged>,
        Arc::clone(usage) as Arc<dyn UsageCommandHost>,
        crate::library_commands::fake::FakeLibrary::unplugged(),
        Arc::new(FakeHarnesses::default()) as Arc<dyn HarnessLookup>,
        Arc::new(NoRuntime::new("no store in this test")) as Arc<dyn RuntimeStatusHost>,
    )
}

fn usage_row() -> UsageVendorRow {
    UsageVendorRow {
        harness: "claude".to_owned(),
        account_key: "default".to_owned(),
        plan: Some("max".to_owned()),
        windows: vec![UsageWindowRow {
            window: UsageWindowWord::FiveHour,
            label: None,
            used_pct: Some(40.0),
            left_pct: Some(60),
            resets_at: Some(1_900_000_000),
            age_secs: 3,
            expired: false,
        }],
        in_flight: false,
        served: UsageServedWord::Fresh,
        state: UsageStateWord::Failed,
        next_attempt_in_secs: Some(70),
        retry_in_secs: None,
        detail_kind: Some("rpc_error".to_owned()),
        detail_code: Some(-32_603),
        upstream: Some("upstream text".to_owned()),
    }
}

/// The two verbs go to their own methods of the same port (with the folded id), the answer is a flat row without a layer, and the answer shapes of the two verbs
/// are the same — even though the return struct of `usage.refresh` is built separately, the JSON is one row.
#[test]
fn the_usage_verbs_answer_the_ports_row_flat_and_alike() {
    let usage = Arc::new(FakeUsage::default());
    *usage.row.lock().unwrap() = Some(usage_row());
    let table = usage_table(&usage);

    let got = call(&table, "usage.get", json!({ "harness": "Claude" })).expect("success");
    let refreshed = call(&table, "usage.refresh", json!({ "harness": "Codex" })).expect("success");

    assert_eq!(
        got,
        serde_json::to_value(usage_row()).expect("row serialization")
    );
    assert_eq!(got["state"], "Failed");
    assert_eq!(got["served"], "Fresh");
    assert_eq!(got["windows"][0]["window"], "FiveHour");
    assert_eq!(got["windows"][0]["left_pct"], 60);
    assert_eq!(got["detail_code"], -32_603);
    assert_eq!(
        refreshed, got,
        "the answers of the two verbs have the same row shape"
    );
    assert_eq!(
        *usage.calls.lock().unwrap(),
        vec![
            ("get", "claude".to_owned()),
            ("refresh", "codex".to_owned())
        ],
        "the port receives the folded id"
    );
}

/// A backend without a field fails **with a value** (no panic) — the same code and the same sentence as the same absence of wire ⟳.
#[test]
fn a_backend_without_a_usage_slot_fails_by_value_with_not_found() {
    let usage = Arc::new(FakeUsage::default());
    let table = usage_table(&usage);
    for name in ["usage.get", "usage.refresh"] {
        let err = call(&table, name, json!({ "harness": "Codex" })).expect_err("no field");
        assert_eq!(err.code(), ErrorCode::NotFound, "{name}");
        assert!(
            err.message()
                .contains("this daemon keeps no usage limits for harness 'codex'"),
            "{name}: {err}"
        );
        // ADR-0441: an id the registry does not accept keeps the unknown-harness refusal, before the port is asked.
        let err = call(&table, name, json!({ "harness": "gemini" })).expect_err("unknown");
        assert_eq!(
            (err.code(), err.message()),
            (
                ErrorCode::InvalidArgument,
                "unknown variant `gemini`, expected `claude` or `codex`"
            ),
            "{name}"
        );
    }
    assert!(usage
        .calls
        .lock()
        .unwrap()
        .iter()
        .all(|(_, id)| id == "codex"));
}

/// ★Any bus spelling of an id reaches the same field key as the wire word (lowercase)★ — every built-in harness id. Building the
/// key from the incoming spelling would have the two entries hit different fields (TRD §3 #43).
#[test]
fn every_declared_backend_reaches_the_usage_key_its_wire_word_reaches() {
    for id in crate::backend::builtin_harness_ids() {
        let wire = crate::backend::usage_vendor_key(&id)
            .unwrap_or_else(|| panic!("the usage key of {id}"));
        for spelling in [id.clone(), id.to_ascii_uppercase(), format!(" {id} ")] {
            let bus = usage_vendor_of(&spelling)
                .unwrap_or_else(|| panic!("the usage key of {spelling:?}"));
            assert_eq!(bus, wire, "{spelling:?}");
        }
    }
}

/// The return schemas of the two verbs are the same down to the bytes — with two return structs, a field could grow on only one side (`From` blocks it at compile
/// time, but the advertisement is carried by the schema).
#[test]
fn the_two_usage_verbs_advertise_one_row_schema() {
    assert_eq!(
        UsageGetArgs::SPEC.ok_schema,
        UsageRefreshArgs::SPEC.ok_schema
    );
    let ok: serde_json::Value =
        serde_json::from_str(UsageGetArgs::SPEC.ok_schema).expect("ok schema");
    let window = &ok["properties"]["windows"]["items"]["properties"];
    assert_eq!(
        window["window"]["enum"],
        json!(["FiveHour", "Weekly", "ModelWeekly"])
    );
    assert_eq!(
        ok["properties"]["state"]["enum"],
        json!([
            "Ready",
            "NotInstalled",
            "NeedsLogin",
            "Unavailable",
            "Failed",
            "Rejected"
        ])
    );
    assert_eq!(
        ok["properties"]["served"]["enum"],
        json!(["Fresh", "Cached"])
    );
    assert_eq!(
        ok["properties"]["detail_code"]["anyOf"][0]["type"], "integer",
        "upstream numbers are carried as JSON numbers"
    );
}

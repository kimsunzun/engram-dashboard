//! The manager's ACP branch against the fake ACP agent (`src/bin/fake_acp`): a test harness that serves its chat launches over
//!   ACP, real adapter processes, and doubles for the runtime port and the control channel. Every real-time limit is a hang guard
//!   ([`GUARD`]); a rule that must wait for the test waits on a gate file the test creates.
// ADR-0475

#[path = "../../../tests/support/fake_acp.rs"]
mod fake;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::testing::wait_until;
use serde_json::{json, Value};

use self::fake::*;
use crate::acp::{ChatLaunch, LaunchRoles};
use crate::backend::{AgentHarness, CallCtx, HarnessCallError, TransportShape};
use crate::failure::AgentFailureKind;
use crate::harness_lookup::{HarnessHandle, HarnessListing, HarnessLookup, HarnessUnavailable};
use crate::launch::{
    BlockReason, LaunchArtifacts, LaunchBlocked, LaunchKit, LaunchKitSource, LaunchPlan,
    LaunchPorts, NoopLaunchKits, Notice, PrepareError, Reason,
};
use crate::log_capture::capture;
use crate::manager::preparing::{PendingPoint, PREPARING_INPUT_REFUSAL, STORE_STOPPED};
use crate::manager::{AgentManager, NoticeDelivery, SpawnOutcome, StopCondition, StopOutcome};
use crate::pending_launch::Phase;
use crate::persistence::FileProfileStore;
use crate::profile::{
    AgentLaunch, AgentOutputFormat, AgentProfile, ProfileRegistry, ProfileStore, SpawnMode,
    StoreError, StoredProfiles,
};
use crate::runtime::port::{AdapterRuntime, RuntimeListener};
use crate::runtime::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};
use crate::runtime::store::AdapterLaunch;
use crate::session_id::SessionId;
use crate::session_tracker::{SessionTracker, TrackerConfig};
use crate::types::{
    AgentId, AgentInfo, AgentStatus, BackendCaps, CommandSpec, ControlChannel, ControlChannelNeeds,
    ControlEndpoint, InputOrigin, ModelCaps, NoopControlChannel, OutputEvent, OutputFrame,
    OutputPayload, OutputSink, ProvisionError, PtyError, RuntimeRef, SessionCaps, SinkError,
    SinkId, StatusSink,
};

/// Hang guard for one awaited condition.
const GUARD: Duration = Duration::from_secs(20);

const HARNESS: &str = "acp-test";

/// The adapter's session id — not a UUID, as an ACP adapter may answer.
const SID: &str = "sess/opaque:1";

/// A folder of its own per test (scripts, records, gates, the profile file), removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("engram-acp-manager-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn is_chat(command: &AgentLaunch) -> bool {
    command.mode() == Some(AgentOutputFormat::StreamJson)
}

/// What one `chat_launch` call was given.
#[derive(Clone, Debug, PartialEq)]
struct Given {
    adapter: Option<AdapterLaunch>,
    resume: Option<SessionId>,
}

/// A harness whose chat mode runs the fake ACP agent on `script` over ACP; its terminal mode is a PTY launch that never gets
///   past provisioning here. Its mail axes differ by mode, as a manifest whose `mcp_terminal` is a config file and whose
///   `mcp_chat` is none.
struct AcpHarness {
    program: PathBuf,
    script: PathBuf,
    runtime: Option<RuntimeKey>,
    /// Answers the two session axes the wrong way round for an ACP launch (draws the id, cannot resume) — the bridge's
    ///   contract must hold anyway.
    contrary_session_axes: bool,
    /// Set: `chat_launch` waits for this file after recording its call — a test holds an open there.
    chat_gate: Option<PathBuf>,
    /// Set: the runtime adapter is the launch's first extra argument, so a profile edit changes the key.
    key_from_args: bool,
    /// Set: a terminal launch runs the fake agent's program in a PTY (it waits there for input); unset: it is refused.
    terminal_runs: bool,
    given: Mutex<Vec<Given>>,
}

impl AcpHarness {
    fn new(dir: &Scratch, runtime: Option<RuntimeKey>) -> Arc<Self> {
        let program = locate_bin("engram-fake-acp").expect(
            "the fake ACP agent bin is not built — `cargo test -p engram-dashboard-agent` builds it with the integration tests",
        );
        Arc::new(Self {
            program,
            script: dir.path("script.json"),
            runtime,
            contrary_session_axes: false,
            chat_gate: None,
            key_from_args: false,
            terminal_runs: false,
            given: Mutex::new(Vec::new()),
        })
    }

    /// A harness whose `chat_launch` waits for `gate`; with `key_from_args` its adapter is the first extra argument.
    fn gated(
        dir: &Scratch,
        runtime: Option<RuntimeKey>,
        gate: PathBuf,
        key_from_args: bool,
    ) -> Arc<Self> {
        let mut harness = Arc::into_inner(Self::new(dir, runtime)).expect("one owner");
        harness.chat_gate = Some(gate);
        harness.key_from_args = key_from_args;
        Arc::new(harness)
    }

    /// A harness whose terminal launch runs ([`AcpHarness::terminal_runs`]).
    fn with_terminal(dir: &Scratch, runtime: Option<RuntimeKey>) -> Arc<Self> {
        let mut harness = Arc::into_inner(Self::new(dir, runtime)).expect("one owner");
        harness.terminal_runs = true;
        Arc::new(harness)
    }

    fn contrary(dir: &Scratch) -> Arc<Self> {
        let mut harness = Arc::into_inner(Self::new(dir, None)).expect("one owner");
        harness.contrary_session_axes = true;
        Arc::new(harness)
    }

    fn given(&self) -> Vec<Given> {
        self.given.lock().unwrap().clone()
    }
}

impl AgentHarness for AcpHarness {
    fn assigns_session_id(&self, _command: &AgentLaunch) -> bool {
        self.contrary_session_axes
    }

    fn can_resume_stored_session(&self, command: &AgentLaunch) -> bool {
        is_chat(command) && !self.contrary_session_axes
    }

    fn supports_control_channel(&self) -> bool {
        true
    }

    fn accepts_mcp_config(&self, command: &AgentLaunch) -> bool {
        !is_chat(command)
    }

    fn writes_mcp_config_file(&self, command: &AgentLaunch) -> bool {
        !is_chat(command)
    }

    fn build_spec(
        &self,
        _command: &AgentLaunch,
        _mode: SpawnMode,
        _session_id: Option<SessionId>,
        _resume_session_id: Option<SessionId>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        _control: Option<ControlEndpoint>,
        _artifacts: &LaunchArtifacts,
        _ctx: &CallCtx,
    ) -> Result<CommandSpec, HarnessCallError> {
        if !self.terminal_runs {
            return Err(HarnessCallError::Refused(
                "the test harness builds no terminal command".to_owned(),
            ));
        }
        Ok(CommandSpec {
            program: self.program.to_string_lossy().into_owned(),
            args: vec![self.script.to_string_lossy().into_owned()],
            console_line: None,
            env,
            env_remove: Vec::new(),
            cwd,
        })
    }

    fn capabilities(&self, command: &AgentLaunch) -> BackendCaps {
        BackendCaps {
            session: SessionCaps {
                resume: self.can_resume_stored_session(command),
                snapshot: false,
                cwd_env: true,
            },
            model: ModelCaps {
                select: false,
                temperature: false,
                max_tokens: false,
            },
        }
    }

    fn transport_shape(&self, command: &AgentLaunch) -> TransportShape {
        if is_chat(command) {
            TransportShape::Acp
        } else {
            TransportShape::Pty
        }
    }

    fn runtime_requirement(&self, command: &AgentLaunch) -> Option<RuntimeKey> {
        if self.key_from_args {
            if let AgentLaunch::Harness { extra_args, .. } = command {
                return extra_args
                    .first()
                    .and_then(|adapter| RuntimeKey::new("test-plugin", adapter).ok())
                    .filter(|_| is_chat(command));
            }
        }
        self.runtime.clone().filter(|_| is_chat(command))
    }

    fn chat_launch(
        &self,
        _command: &AgentLaunch,
        adapter: Option<AdapterLaunch>,
        resume: Option<&SessionId>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        _control: Option<&ControlEndpoint>,
        _artifacts: &LaunchArtifacts,
        _ctx: &CallCtx,
    ) -> Result<ChatLaunch, HarnessCallError> {
        self.given.lock().unwrap().push(Given {
            adapter,
            resume: resume.cloned(),
        });
        if let Some(gate) = &self.chat_gate {
            assert!(
                wait_until(GUARD, || gate.exists()),
                "the chat gate never opened"
            );
        }
        Ok(ChatLaunch {
            spec: CommandSpec {
                program: self.program.to_string_lossy().into_owned(),
                args: vec![self.script.to_string_lossy().into_owned()],
                console_line: None,
                env,
                env_remove: Vec::new(),
                cwd,
            },
            session_meta: None,
            additional_dirs: Vec::new(),
            additional_dirs_meta: None,
            config_options: Vec::new(),
            system_prompt: None,
            mcp: None,
            roles: LaunchRoles::default(),
        })
    }
}

/// The registry with the one test harness.
struct OneHarness(Arc<AcpHarness>);

impl HarnessLookup for OneHarness {
    fn get(&self, id: &str, _ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
        if id == HARNESS {
            Ok(HarnessHandle::new(
                HARNESS,
                self.0.clone() as Arc<dyn AgentHarness>,
            ))
        } else {
            Err(HarnessUnavailable::Unknown)
        }
    }

    fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
        if id == HARNESS {
            Ok(())
        } else {
            Err(HarnessUnavailable::Unknown)
        }
    }

    fn list(&self) -> Vec<HarnessListing> {
        Vec::new()
    }
}

/// The runtime port double: answers every key with one state, and records the keys asked.
struct FakeRuntime {
    answer: Result<AdapterLaunch, EntryState>,
    asked: Mutex<Vec<RuntimeKey>>,
}

impl AdapterRuntime for FakeRuntime {
    fn launch(&self, key: &RuntimeKey) -> Result<AdapterLaunch, EntryState> {
        self.asked.lock().unwrap().push(key.clone());
        self.answer.clone()
    }

    fn retry(&self) {}

    fn subscribe(&self, _listener: RuntimeListener) {}

    fn dead(&self) -> Option<String> {
        None
    }
}

/// The control channel double: records every provision's needs and refuses it, so the spawn stops right after provisioning.
#[derive(Default)]
struct RefusingControl(Mutex<Vec<ControlChannelNeeds>>);

impl ControlChannel for RefusingControl {
    fn provision(
        &self,
        _id: AgentId,
        _epoch: u32,
        needs: ControlChannelNeeds,
    ) -> Result<Option<ControlEndpoint>, ProvisionError> {
        self.0.lock().unwrap().push(needs);
        Err(ProvisionError("refused by the test".to_owned()))
    }

    fn revoke(&self, _id: AgentId, _epoch: u32) {}
}

struct NoopStatus;

impl StatusSink for NoopStatus {
    fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
    fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
}

#[derive(Default)]
struct Events(Mutex<Vec<OutputEvent>>);

impl Events {
    fn texts(&self) -> String {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                OutputEvent::TextDelta { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn turn_ended(&self) -> bool {
        self.0.lock().unwrap().iter().any(|event| {
            matches!(
                event,
                OutputEvent::TurnEnd { .. } | OutputEvent::MessageDone { .. }
            )
        })
    }
}

impl OutputSink for Events {
    fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
        if let OutputPayload::Event(event) = frame.payload {
            self.0.lock().unwrap().push(event.clone());
        }
        Ok(())
    }

    fn sink_id(&self) -> SinkId {
        SinkId::nil()
    }
}

fn profiles_in(dir: &Scratch) -> Arc<ProfileRegistry> {
    Arc::new(ProfileRegistry::new(Arc::new(FileProfileStore::new(
        dir.path("profiles"),
    ))))
}

fn manager(
    profiles: Arc<ProfileRegistry>,
    harness: &Arc<AcpHarness>,
    control: Arc<dyn ControlChannel>,
) -> AgentManager {
    let tracker = Arc::new(SessionTracker::new(
        TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    AgentManager::new_with_control(Arc::new(NoopStatus), profiles, tracker, control)
        .with_harnesses(Arc::new(OneHarness(harness.clone())))
}

fn profile(dir: &Scratch, mode: AgentOutputFormat) -> AgentProfile {
    AgentProfile::new(
        "acp".into(),
        AgentLaunch::harness(HARNESS, mode, vec![]),
        dir.0.clone(),
        vec![],
        true,
    )
}

/// `profile` on `manager`'s roster — a wake never registers an agent, so a test of one starts from a registered agent.
fn registered(manager: &AgentManager, profile: AgentProfile) -> AgentProfile {
    manager.profiles.upsert(profile.clone());
    profile
}

/// The incoming lines the fake recorded, as JSON-RPC messages.
fn recorded(dir: &Scratch) -> Vec<Value> {
    std::fs::read_to_string(dir.path("record.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["msg"].take())
        .collect()
}

fn sent(dir: &Scratch, method: &str) -> Vec<Value> {
    recorded(dir)
        .into_iter()
        .filter(|message| message["method"] == method)
        .collect()
}

/// A fresh launch's script: the handshake answers once `gate` exists, and every prompt streams one chunk and ends with tokens.
fn fresh_script(dir: &Scratch, gate: Option<&PathBuf>) -> Script {
    let mut initialize = vec![respond(initialize_result(capabilities(
        true, false, false, false, false,
    )))];
    if let Some(gate) = gate {
        initialize.insert(0, wait_file(gate));
    }
    Script::new()
        .on("initialize", initialize)
        .on("session/new", vec![respond(new_session_result(SID))])
        .on(
            "session/prompt",
            vec![
                update(message_chunk(json!("hi there"))),
                respond(prompt_result("end_turn", Some((3, 4)))),
            ],
        )
        .record(&dir.path("record.jsonl"))
}

/// Sends one user turn and waits for its answer and its end.
fn one_turn(manager: &AgentManager, id: AgentId, events: &Arc<Events>) {
    manager
        .write_stdin(id, b"hello", InputOrigin::User)
        .expect("the turn is taken");
    assert!(
        wait_until(GUARD, || events.texts().contains("hi there")
            && events.turn_ended()),
        "no answer to the turn"
    );
}

fn stop(manager: &AgentManager, id: AgentId) {
    manager.kill_agent(id).expect("stop");
    assert!(
        wait_until(GUARD, || manager.list_agents().iter().all(|a| a.id != id)),
        "the stopped session was never reaped"
    );
}

/// ★The whole ACP lifecycle through the manager★: the runtime gate hands the usable adapter to `chat_launch`; the session is
///   published holding the handshake (in a turn, so mail waits) before the adapter is asked anything; the activation returns
///   once the link is ready and the hold is released; a user turn goes to the adapter and its answer comes back; the
///   adapter's opaque session id reaches the profile through the commit port at the first turn; a stop ends the link.
#[test]
fn an_acp_launch_goes_from_spawn_through_handshake_and_a_turn_to_stop() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    fresh_script(&dir, Some(&gate)).write_to(&dir.path("script.json"));
    let key = RuntimeKey::new("test-plugin", "test-adapter").unwrap();
    let harness = AcpHarness::new(&dir, Some(key.clone()));
    let adapter = AdapterLaunch {
        node: dir.path("node.exe"),
        script: dir.path("adapter.js"),
    };
    let runtime = Arc::new(FakeRuntime {
        answer: Ok(adapter.clone()),
        asked: Mutex::new(Vec::new()),
    });
    let manager = Arc::new(
        manager(profiles_in(&dir), &harness, Arc::new(NoopControlChannel))
            .with_runtime(runtime.clone()),
    );
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;

    let activation = {
        let (manager, profile) = (manager.clone(), profile.clone());
        std::thread::spawn(move || manager.activate_profile(&profile, SpawnMode::Fresh))
    };
    assert!(
        wait_until(GUARD, || !sent(&dir, "initialize").is_empty()),
        "the handshake never started"
    );
    let epoch = manager
        .agent_epoch(id)
        .expect("published before the handshake");
    assert!(
        manager.turns().is_in_turn(id, epoch),
        "the session was published without the handshake hold"
    );
    let session = manager.get_session(id).unwrap();
    assert!(
        !manager.is_working(&session),
        "the handshake counts as work"
    );
    std::fs::write(&gate, b"").unwrap();
    activation
        .join()
        .unwrap()
        .expect("the activation succeeds once the link is ready");
    assert!(
        !manager.turns().is_in_turn(id, epoch),
        "the ready fold did not release the handshake hold"
    );
    assert_eq!(*runtime.asked.lock().unwrap(), vec![key]);
    assert_eq!(
        harness.given(),
        vec![Given {
            adapter: Some(adapter),
            resume: None
        }]
    );

    let events = Arc::new(Events::default());
    manager.subscribe(id, events.clone()).expect("subscribe");
    one_turn(&manager, id, &events);
    let prompt = sent(&dir, "session/prompt");
    assert_eq!(prompt.len(), 1);
    assert_eq!(prompt[0]["params"]["sessionId"], SID);
    assert_eq!(prompt[0]["params"]["prompt"][0]["text"], "hello");
    assert!(
        wait_until(GUARD, || manager
            .agent_backend_session_id(id)
            .is_some_and(|sid| sid.as_str() == SID)),
        "the adapter's session id never reached the profile"
    );

    stop(&manager, id);
    assert_eq!(
        manager
            .agent_backend_session_id(id)
            .map(|sid| sid.as_str().to_owned()),
        Some(SID.to_owned()),
        "the stop lost the stored session id"
    );
}

/// ★A non-UUID session id survives the profile file and reopens the conversation★: the commit port records the adapter's
///   id, a registry reading the same file back (a daemon restart) holds it, and a resume hands it to `chat_launch` and the
///   adapter gets `session/load` with it.
#[test]
fn a_non_uuid_session_id_round_trips_through_the_profile_file_into_a_resume() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let harness = AcpHarness::new(&dir, None);
    let profile = profile(&dir, AgentOutputFormat::StreamJson);
    let id = profile.id;
    {
        let manager = manager(profiles_in(&dir), &harness, Arc::new(NoopControlChannel));
        let profile = registered(&manager, profile);
        manager
            .activate_profile(&profile, SpawnMode::Fresh)
            .expect("the fresh launch");
        let events = Arc::new(Events::default());
        manager.subscribe(id, events.clone()).expect("subscribe");
        one_turn(&manager, id, &events);
        assert!(
            wait_until(GUARD, || manager.agent_backend_session_id(id).is_some()),
            "the commit port recorded nothing"
        );
        stop(&manager, id);
    }

    let reloaded = profiles_in(&dir);
    let stored = reloaded.get(id).expect("the profile file holds the agent");
    assert_eq!(
        stored.backend_session_id,
        Some(SessionId::parse(SID).unwrap()),
        "the profile file did not keep the opaque id"
    );

    let _ = std::fs::remove_file(dir.path("record.jsonl"));
    Script::new()
        .on(
            "initialize",
            vec![respond(initialize_result(capabilities(
                true, false, false, false, false,
            )))],
        )
        .on("session/load", vec![respond(json!({}))])
        .record(&dir.path("record.jsonl"))
        .write_to(&dir.path("script.json"));
    let manager = manager(reloaded, &harness, Arc::new(NoopControlChannel));
    manager
        .activate_profile(&stored, SpawnMode::Resume)
        .expect("the resume reopens the stored session");
    assert_eq!(
        harness
            .given()
            .last()
            .and_then(|given| given.resume.clone()),
        Some(SessionId::parse(SID).unwrap())
    );
    let load = sent(&dir, "session/load");
    assert_eq!(load.len(), 1);
    assert_eq!(load[0]["params"]["sessionId"], SID);
    assert!(
        sent(&dir, "session/new").is_empty(),
        "the resume opened a new session"
    );
    stop(&manager, id);
}

/// ★The session axes of an ACP launch are the bridge's, whatever the harness answers★: a harness that claims to draw the id
///   gets none handed over, so the adapter's own id is the one committed; one that claims it cannot resume still has its
///   stored session resumed.
// ADR-0475 decision 8
// ADR-0475 decision 9
#[test]
fn an_acp_launch_commits_the_adapters_id_and_resumes_it_whatever_the_harness_answers() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let harness = AcpHarness::contrary(&dir);
    let profile = profile(&dir, AgentOutputFormat::StreamJson);
    let id = profile.id;
    let profiles = profiles_in(&dir);
    let manager = manager(profiles.clone(), &harness, Arc::new(NoopControlChannel));
    let profile = registered(&manager, profile);
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("the fresh launch");
    let events = Arc::new(Events::default());
    manager.subscribe(id, events.clone()).expect("subscribe");
    one_turn(&manager, id, &events);
    assert!(
        wait_until(GUARD, || manager.agent_backend_session_id(id).is_some()),
        "the commit port recorded nothing"
    );
    assert_eq!(
        manager
            .agent_backend_session_id(id)
            .map(|sid| sid.as_str().to_owned()),
        Some(SID.to_owned()),
        "a drawn id took the adapter's place"
    );
    stop(&manager, id);

    let stored = profiles.get(id).expect("the profile");
    let mode = manager
        .activation_mode(&stored, false, &crate::manager::launch_budget())
        .expect("the harness resolves");
    assert_eq!(
        mode,
        SpawnMode::Resume,
        "the stored session would be dropped for Fresh"
    );

    let _ = std::fs::remove_file(dir.path("record.jsonl"));
    Script::new()
        .on(
            "initialize",
            vec![respond(initialize_result(capabilities(
                true, false, false, false, false,
            )))],
        )
        .on("session/load", vec![respond(json!({}))])
        .record(&dir.path("record.jsonl"))
        .write_to(&dir.path("script.json"));
    manager
        .activate_profile(&stored, mode)
        .expect("the wake reopens the stored session");
    let load = sent(&dir, "session/load");
    assert_eq!(load.len(), 1);
    assert_eq!(load[0]["params"]["sessionId"], SID);
    assert!(
        sent(&dir, "session/new").is_empty(),
        "the wake opened a new session"
    );
    stop(&manager, id);
}

/// ★A runtime adapter that is not usable fails the launch at once with the store's state★ when no `agent-preparing` thread runs
///   (the manager's default port answers `Unavailable`), before anything of the launch is made: no chat launch is built and no
///   session stands.
#[test]
fn an_unusable_runtime_adapter_fails_the_launch_with_its_state() {
    let dir = Scratch::new();
    let key = RuntimeKey::new("test-plugin", "test-adapter").unwrap();
    let harness = AcpHarness::new(&dir, Some(key));
    // The default port: an assembly without a runtime store.
    let manager = manager(profiles_in(&dir), &harness, Arc::new(NoopControlChannel));
    let profile = profile(&dir, AgentOutputFormat::StreamJson);

    let err = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect_err("no usable adapter");

    let PtyError::SpawnFailed(reason) = err else {
        panic!("not a spawn failure: {err:?}");
    };
    assert!(
        reason.contains("test-plugin/test-adapter is not ready: unavailable (prefetch off)"),
        "{reason}"
    );
    assert!(harness.given().is_empty(), "a chat launch was built");
    assert!(manager.list_agents().is_empty(), "a session stood");
}

/// ★The mail axes are asked per launch★: one harness whose chat and terminal launches answer differently gets each launch's
///   own values provisioned.
#[test]
fn the_mail_axes_are_provisioned_per_launch() {
    let dir = Scratch::new();
    let harness = AcpHarness::new(&dir, None);
    let control = Arc::new(RefusingControl::default());
    let manager = manager(profiles_in(&dir), &harness, control.clone());

    for mode in [AgentOutputFormat::StreamJson, AgentOutputFormat::Terminal] {
        let err = manager
            .activate_profile(&registered(&manager, profile(&dir, mode)), SpawnMode::Fresh)
            .expect_err("the provision is refused");
        assert!(err.to_string().contains("refused by the test"), "{err}");
    }

    let needs = control.0.lock().unwrap().clone();
    let axes: Vec<(bool, bool)> = needs
        .iter()
        .map(|n| (n.accepts_mcp_config, n.writes_mcp_config_file))
        .collect();
    assert_eq!(
        axes,
        vec![(false, false), (true, true)],
        "chat, then terminal"
    );
}

// ── The preparing phase (ADR-0475) ──────────────────────────────────────────────────────────────────────────────────

/// A rescan period no test waits for — an entry opens only on a change notice or the read right after its insert.
const NO_RESCAN: Duration = Duration::from_secs(3600);

fn key(adapter: &str) -> RuntimeKey {
    RuntimeKey::new("test-plugin", adapter).unwrap()
}

fn adapter(dir: &Scratch) -> AdapterLaunch {
    AdapterLaunch {
        node: dir.path("node.exe"),
        script: dir.path("adapter.js"),
    }
}

fn preparing_of(info: &AgentInfo) -> Option<&RuntimeRef> {
    match &info.status {
        AgentStatus::Preparing { runtime } => Some(runtime),
        _ => None,
    }
}

fn phase_of(manager: &AgentManager, id: AgentId) -> Option<Phase> {
    manager
        .pending_launches
        .lock()
        .entries
        .get(&id)
        .map(|entry| entry.phase)
}

/// The runtime port double the preparing tests drive: one state per key (`Queued` when unset), the listeners the manager
///   subscribed, a retry that queues every failed key again (as the store's `ensure`), a dead reason, and how many `launch` reads
///   answer `Queued` before the scripted state — a store change no push announces.
#[derive(Default)]
struct ScriptedRuntime {
    /// How many `launch` reads were answered.
    reads: AtomicUsize,
    states: Mutex<HashMap<RuntimeKey, Result<AdapterLaunch, EntryState>>>,
    listeners: Mutex<Vec<RuntimeListener>>,
    retries: AtomicUsize,
    dead: Mutex<Option<String>>,
    queued_reads: Mutex<usize>,
}

impl ScriptedRuntime {
    fn set(&self, key: &RuntimeKey, state: Result<AdapterLaunch, EntryState>) {
        self.states.lock().unwrap().insert(key.clone(), state);
    }

    /// A change notice, as the store's `runtime-notify` sends one.
    fn push(&self) {
        let snapshot = RuntimeSnapshot {
            revision: 0,
            node: EntryState::Queued,
            adapters: Vec::new(),
        };
        for listener in self.listeners.lock().unwrap().iter() {
            listener(&snapshot);
        }
    }
}

impl AdapterRuntime for ScriptedRuntime {
    fn launch(&self, key: &RuntimeKey) -> Result<AdapterLaunch, EntryState> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        {
            let mut queued = self.queued_reads.lock().unwrap();
            if *queued > 0 {
                *queued -= 1;
                return Err(EntryState::Queued);
            }
        }
        self.states
            .lock()
            .unwrap()
            .get(key)
            .cloned()
            .unwrap_or(Err(EntryState::Queued))
    }

    fn retry(&self) {
        self.retries.fetch_add(1, Ordering::SeqCst);
        for state in self.states.lock().unwrap().values_mut() {
            if matches!(state, Err(EntryState::Failed { .. })) {
                *state = Err(EntryState::Queued);
            }
        }
    }

    fn subscribe(&self, listener: RuntimeListener) {
        self.listeners.lock().unwrap().push(listener);
    }

    fn dead(&self) -> Option<String> {
        self.dead.lock().unwrap().clone()
    }
}

/// One notice the preparing tests' status sink heard.
#[derive(Debug, Clone)]
enum Heard {
    Status(AgentId, AgentStatus, u32),
    /// An agent list, by the ids it carried.
    Agents(Vec<AgentId>),
    /// A profile list, by each profile's last-failure kind.
    Profiles(Vec<(AgentId, Option<AgentFailureKind>)>),
}

/// The status sink of the preparing tests: every notice, in the order it went out.
#[derive(Default)]
struct Recorded(Mutex<Vec<Heard>>);

impl Recorded {
    fn heard(&self) -> Vec<Heard> {
        self.0.lock().unwrap().clone()
    }

    /// Whether `id` was reported `Failed` with `reason` under `epoch`, then the profile list went out, then an agent list
    ///   without it — in that order.
    fn failure_announced(&self, id: AgentId, epoch: u32, reason: &str) -> bool {
        let heard = self.heard();
        let Some(failed) = heard.iter().position(|h| {
            matches!(h, Heard::Status(sid, AgentStatus::Failed { message }, e)
                if *sid == id && *e == epoch && message == reason)
        }) else {
            return false;
        };
        let Some(profiles) = heard[failed..]
            .iter()
            .position(|h| matches!(h, Heard::Profiles(_)))
        else {
            return false;
        };
        heard[failed + profiles..]
            .iter()
            .any(|h| matches!(h, Heard::Agents(ids) if !ids.contains(&id)))
    }

    /// Whether any `Failed` went out for `id`.
    fn failed(&self, id: AgentId) -> bool {
        self.heard()
            .iter()
            .any(|h| matches!(h, Heard::Status(sid, AgentStatus::Failed { .. }, _) if *sid == id))
    }
}

impl StatusSink for Recorded {
    fn status_changed(&self, id: AgentId, status: AgentStatus, epoch: u32) {
        self.0
            .lock()
            .unwrap()
            .push(Heard::Status(id, status, epoch));
    }

    fn agent_list_updated(&self, agents: Vec<AgentInfo>) {
        let ids = agents.iter().map(|agent| agent.id).collect();
        self.0.lock().unwrap().push(Heard::Agents(ids));
    }

    fn profiles_changed(&self, profiles: Vec<AgentProfile>) {
        let failures = profiles.iter().map(|p| (p.id, p.last_failure)).collect();
        self.0.lock().unwrap().push(Heard::Profiles(failures));
    }
}

/// A profile store whose saves can be refused, as a read-only or refusing file is.
struct ToggleStore {
    inner: FileProfileStore,
    refuse: AtomicBool,
}

impl ProfileStore for ToggleStore {
    fn save(&self, profiles: &StoredProfiles) -> Result<(), StoreError> {
        if self.refuse.load(Ordering::SeqCst) {
            return Err(StoreError::Io(std::io::Error::other("refused by the test")));
        }
        self.inner.save(profiles)
    }

    fn load(&self) -> StoredProfiles {
        self.inner.load()
    }

    fn kept_agents(&self) -> Vec<crate::profile::KeptAgent> {
        self.inner.kept_agents()
    }
}

/// A shared manager running its `agent-preparing` thread over `runtime`.
fn preparing_manager(
    profiles: Arc<ProfileRegistry>,
    harness: &Arc<AcpHarness>,
    runtime: &Arc<ScriptedRuntime>,
    status: Arc<dyn StatusSink>,
) -> Arc<AgentManager> {
    preparing_manager_with(
        profiles,
        harness,
        runtime,
        status,
        Arc::new(NoopControlChannel),
    )
}

/// [`preparing_manager`] with a control channel of the test's.
fn preparing_manager_with(
    profiles: Arc<ProfileRegistry>,
    harness: &Arc<AcpHarness>,
    runtime: &Arc<ScriptedRuntime>,
    status: Arc<dyn StatusSink>,
    control: Arc<dyn ControlChannel>,
) -> Arc<AgentManager> {
    preparing_manager_on(
        profiles,
        harness,
        runtime,
        status,
        control,
        LaunchPorts::noop(),
    )
}

/// [`preparing_manager_with`] over launch materials of the test's.
fn preparing_manager_on(
    profiles: Arc<ProfileRegistry>,
    harness: &Arc<AcpHarness>,
    runtime: &Arc<ScriptedRuntime>,
    status: Arc<dyn StatusSink>,
    control: Arc<dyn ControlChannel>,
    launch: LaunchPorts,
) -> Arc<AgentManager> {
    let tracker = Arc::new(SessionTracker::new(
        TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    let manager = Arc::new(
        AgentManager::new_with_control(status, profiles, tracker, control)
            .with_harnesses(Arc::new(OneHarness(harness.clone())))
            .with_runtime(runtime.clone())
            .with_launch_ports(launch)
            .with_pending_rescan(NO_RESCAN),
    );
    manager.start_preparing();
    manager
}

/// Launch materials of the notice and block tests: the no-material plan carrying one notice, or — once `block` is set — a
///   block of the working folder's row, which is launch-only, and a mount's.
#[derive(Default)]
struct NoticeKits {
    block: AtomicBool,
    /// Every folder stat answers that it did not answer in time.
    stat_times_out: AtomicBool,
}

/// The block [`NoticeKits`] answers once armed.
fn kits_block() -> LaunchBlocked {
    let row = BlockReason::Broken {
        item: "working-folder:C:/w".into(),
        via: Vec::new(),
        reason: Reason {
            code: "working-folder-unusable".into(),
            args: json!({ "cwd": "C:/w" }),
            line: None,
        },
    };
    let mount = BlockReason::LibraryUnavailable {
        reason: Reason {
            code: "library-unavailable".into(),
            args: json!({ "mount": "team", "message": "timeout" }),
            line: None,
        },
    };
    LaunchBlocked {
        reasons: vec![row.clone(), mount],
        launch_only: vec![row],
    }
}

impl LaunchKitSource for NoticeKits {
    fn check(&self, profile: &AgentProfile) -> Result<LaunchPlan, LaunchBlocked> {
        if self.block.load(Ordering::SeqCst) {
            return Err(kits_block());
        }
        let mut plan = NoopLaunchKits.check(profile)?;
        plan.notices.push(Notice {
            code: "folder-listing-partial".into(),
            args: json!({ "folder": "D:/big" }),
            line: None,
        });
        Ok(plan)
    }

    fn prepare(
        &self,
        plan: LaunchPlan,
        id: AgentId,
        epoch: u32,
    ) -> Result<LaunchKit, PrepareError> {
        NoopLaunchKits.prepare(plan, id, epoch)
    }

    fn release(&self, id: AgentId, epoch: u32) {
        NoopLaunchKits.release(id, epoch)
    }

    fn stat_folder(&self, folder: &std::path::Path) -> Result<(), String> {
        if self.stat_times_out.load(Ordering::SeqCst) {
            return Err(crate::launch::STAT_TIMED_OUT.to_owned());
        }
        NoopLaunchKits.stat_folder(folder)
    }
}

/// [`preparing_manager_on`] over [`NoticeKits`].
fn notice_manager(
    dir: &Scratch,
    harness: &Arc<AcpHarness>,
    runtime: &Arc<ScriptedRuntime>,
    status: Arc<dyn StatusSink>,
    kits: &Arc<NoticeKits>,
) -> Arc<AgentManager> {
    preparing_manager_on(
        profiles_in(dir),
        harness,
        runtime,
        status,
        Arc::new(NoopControlChannel),
        LaunchPorts {
            kits: kits.clone(),
            ..LaunchPorts::noop()
        },
    )
}

/// ADR-0491: the notices of a launch that opens after its caller was answered `Preparing` go through the delivery as withheld — no
///   reply carried them, so nothing is recorded and the set an earlier launch handed out for acknowledgement is out of date; the
///   next launch whose reply carries them shows them again.
#[test]
fn a_launch_that_opens_after_preparing_withholds_its_notices_and_drops_an_older_token() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let kits = Arc::new(NoticeKits::default());
    let manager = notice_manager(&dir, &harness, &runtime, Arc::new(NoopStatus), &kits);
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let screen = || {
        manager.activate_profile_reporting(
            &profile,
            SpawnMode::Fresh,
            NoticeDelivery::OnAcknowledgement,
        )
    };

    runtime.set(&k, Ok(adapter(&dir)));
    let first = screen().expect("a ready adapter starts at once");
    assert_eq!(first.notices.len(), 1);
    let token = first
        .notice_token
        .clone()
        .expect("a changed set is handed out for acknowledgement");
    stop(&manager, id);

    runtime.set(&k, Err(EntryState::Queued));
    let waiting = screen().expect("the launch enters its preparing phase");
    assert!(preparing_of(&waiting.info).is_some());
    assert!(waiting.notices.is_empty() && waiting.notice_token.is_none());
    let (ended_tx, ended) = mpsc::channel();
    let ended_tx = Mutex::new(ended_tx);
    manager.on_pending_point(Arc::new(move |point| {
        if point == PendingPoint::OpenEnded {
            let _ = ended_tx.lock().unwrap().send(());
        }
    }));
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    ended.recv_timeout(GUARD).expect("the open never ended");
    assert_eq!(manager.agent_epoch(id), Some(waiting.info.epoch));
    assert!(
        !manager.pending_notices.lock().unwrap().contains_key(&id),
        "the earlier launch's token still records its set"
    );
    assert!(!manager.notices_shown(id, &token));
    assert_eq!(
        manager.profiles.get(id).unwrap().notice_fingerprint,
        None,
        "a set no reply carried was recorded as shown"
    );
    stop(&manager, id);

    let again = screen().expect("a ready adapter starts at once");
    assert_eq!(
        again.notices.len(),
        1,
        "the set nobody saw is not shown again"
    );
    assert!(again.notice_token.is_some());
    stop(&manager, id);
}

/// ADR-0172 · ADR-0497 · ADR-0583: a launch that opens after `Preparing` and meets a launch block fails with the block's reason and
///   keeps the block's launch-only rows for the block window and the tree, as the direct path keeps them.
#[test]
fn a_block_after_preparing_keeps_its_rows_and_fails_the_launch() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let kits = Arc::new(NoticeKits::default());
    let status = Arc::new(Recorded::default());
    let manager = notice_manager(&dir, &harness, &runtime, status.clone(), &kits);
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let waiting = manager
        .activate_profile_reporting(
            &profile,
            SpawnMode::Fresh,
            NoticeDelivery::OnAcknowledgement,
        )
        .expect("the launch enters its preparing phase");
    assert!(preparing_of(&waiting.info).is_some());

    kits.block.store(true, Ordering::SeqCst);
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || status.failed(id)),
        "the blocked open never failed the launch"
    );
    let stored = manager.profiles.get(id).unwrap();
    assert_eq!(stored.last_failure, Some(AgentFailureKind::RuntimeFailed));
    assert!(
        stored
            .last_failure_reason
            .as_deref()
            .is_some_and(|reason| reason.contains("launch blocked")),
        "{:?}",
        stored.last_failure_reason
    );
    assert_eq!(stored.last_refusal, kits_block().launch_only);
    assert!(
        harness.given().is_empty(),
        "a blocked launch built its chat launch"
    );
}

/// ADR-0583: a launch that would wait for its adapter is refused at once when its working folder is not there — with the row,
///   beside the other rows its check finds, no pending row, and nothing registered by a create. The folder is the roster's, not
///   the caller's copy's, and a folder that does not answer in time is not missing.
#[test]
fn a_launch_about_to_prepare_is_refused_when_its_working_folder_is_not_there() {
    let dir = Scratch::new();
    let harness = AcpHarness::new(&dir, Some(key("test-adapter")));
    let runtime = Arc::new(ScriptedRuntime::default());
    let kits = Arc::new(NoticeKits::default());
    let manager = notice_manager(&dir, &harness, &runtime, Arc::new(NoopStatus), &kits);
    let in_folder = |cwd: PathBuf| AgentProfile {
        cwd,
        ..profile(&dir, AgentOutputFormat::StreamJson)
    };
    let start = |profile: &AgentProfile, mode| {
        manager.activate_profile_reporting(profile, mode, NoticeDelivery::Withheld)
    };
    let blocked = |error: PtyError| match error {
        PtyError::LaunchBlocked(blocked) => blocked,
        other => panic!("a launch block expected: {other:?}"),
    };
    let gone = dir.path("gone");
    let row = crate::launch::working_folder_row(&gone, "missing").unwrap();

    let sleeping = registered(&manager, in_folder(gone.clone()));
    for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
        let refused = blocked(start(&sleeping, mode).expect_err("refused"));
        assert_eq!(refused.reasons, [row.clone()], "{mode:?}");
        assert_eq!(refused.launch_only, [row.clone()], "{mode:?}");
        assert!(phase_of(&manager, sleeping.id).is_none(), "{mode:?}");
        let kept = manager.profiles.get(sleeping.id).unwrap().last_refusal;
        assert_eq!(kept, [row.clone()], "{mode:?}");
    }

    let new = in_folder(gone.clone());
    let refused = manager
        .create_and_activate(&new, NoticeDelivery::Withheld, &|_| true)
        .expect_err("refused");
    assert!(!refused.created);
    assert_eq!(blocked(refused.error).reasons, [row.clone()]);
    assert!(manager.profiles.get(new.id).is_none());

    kits.block.store(true, Ordering::SeqCst);
    let lines = Arc::new(Mutex::new(Vec::new()));
    let refused = capture(lines.clone(), || start(&sleeping, SpawnMode::Fresh));
    let refused = blocked(refused.expect_err("refused"));
    let logged = lines
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, fields)| fields.contains_key("blocked"))
        .count();
    assert_eq!(logged, 1, "one refusal, one line");
    let [other, mount] = kits_block().reasons.try_into().expect("two rows");
    assert_eq!(
        refused.reasons,
        [other.clone(), row.clone(), mount],
        "the folder's row beside the check's, last of its kind"
    );
    assert_eq!(refused.launch_only, [other, row]);
    kits.block.store(false, Ordering::SeqCst);

    let moved = registered(&manager, in_folder(dir.0.clone()));
    let stale_copy = AgentProfile {
        cwd: gone.clone(),
        ..moved.clone()
    };
    let waiting = start(&stale_copy, SpawnMode::Fresh).expect("the roster's folder is there");
    assert!(preparing_of(&waiting.info).is_some());

    kits.stat_times_out.store(true, Ordering::SeqCst);
    let slow = registered(&manager, in_folder(gone));
    let waiting = start(&slow, SpawnMode::Fresh).expect("no answer in time is not missing");
    assert!(preparing_of(&waiting.info).is_some());
}

/// ADR-0583: a start that ends at its runtime adapter drops the rows of the refusal before it — a waiting launch whose adapter
///   fails, a waiting launch whose store dies, and one refused before it waits.
#[test]
fn a_start_that_ends_at_its_adapter_drops_the_rows_of_an_earlier_refusal() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Ends {
        AdapterFails,
        StoreDies,
        Unavailable,
    }
    for ends in [Ends::AdapterFails, Ends::StoreDies, Ends::Unavailable] {
        for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
            let dir = Scratch::new();
            let k = key("test-adapter");
            let harness = AcpHarness::new(&dir, Some(k.clone()));
            let runtime = Arc::new(ScriptedRuntime::default());
            let manager =
                preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
            let profile = registered(
                &manager,
                AgentProfile {
                    cwd: dir.path("gone"),
                    ..profile(&dir, AgentOutputFormat::StreamJson)
                },
            );
            let id = profile.id;
            manager
                .activate_profile(&profile, mode)
                .expect_err("the folder is not there");
            let kept = manager.agent_snapshot(id).unwrap();
            assert_eq!(kept.last_refusal.len(), 1, "premise: {ends:?} {mode:?}");
            std::fs::create_dir(&profile.cwd).unwrap();

            let failed = match ends {
                Ends::Unavailable => {
                    runtime.set(
                        &k,
                        Err(EntryState::Unavailable {
                            reason: "no build for this PC".into(),
                        }),
                    );
                    manager
                        .activate_profile(&profile, mode)
                        .expect_err("refused before it waits");
                    AgentFailureKind::SpawnFailed
                }
                Ends::AdapterFails | Ends::StoreDies => {
                    manager.activate_profile(&profile, mode).expect("preparing");
                    if ends == Ends::StoreDies {
                        *runtime.dead.lock().unwrap() = Some("a store thread ended".into());
                    } else {
                        runtime.set(
                            &k,
                            Err(EntryState::Failed {
                                reason: "download failed".into(),
                                url: None,
                            }),
                        );
                    }
                    runtime.push();
                    AgentFailureKind::RuntimeFailed
                }
            };

            assert!(
                wait_until(GUARD, || manager
                    .agent_snapshot(id)
                    .is_some_and(|p| p.last_failure == Some(failed))),
                "{ends:?} {mode:?}: the failure was not recorded"
            );
            let after = manager.agent_snapshot(id).unwrap();
            assert!(after.last_refusal.is_empty(), "{ends:?} {mode:?}");
        }
    }
}

/// ADR-0583: a refusal kept at a preparing launch's open — a `RuntimeFailed` record with its reason and rows — ends once a later
///   preparing launch of the agent starts a process, as the direct path's start ends it, and a profile list without it goes out.
#[test]
fn a_refusal_kept_at_an_open_leaves_once_a_later_preparing_launch_starts() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let kits = Arc::new(NoticeKits::default());
    let status = Arc::new(Recorded::default());
    let manager = notice_manager(&dir, &harness, &runtime, status.clone(), &kits);
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let screen = || {
        manager.activate_profile_reporting(
            &profile,
            SpawnMode::Fresh,
            NoticeDelivery::OnAcknowledgement,
        )
    };
    let (reached, go) = hold_at(&manager, &[PendingPoint::OpenEnded]);

    let blocked = screen().expect("the launch enters its preparing phase");
    assert!(preparing_of(&blocked.info).is_some());
    kits.block.store(true, Ordering::SeqCst);
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::OpenEnded),
        "the blocked open never ended"
    );
    assert!(
        status.failed(id),
        "the blocked open did not fail the launch"
    );
    let refused = manager.profiles.get(id).unwrap();
    assert_eq!(refused.last_refusal, kits_block().launch_only);
    assert_eq!(refused.last_failure, Some(AgentFailureKind::RuntimeFailed));
    go.send(()).unwrap();

    kits.block.store(false, Ordering::SeqCst);
    runtime.set(&k, Err(EntryState::Queued));
    let waiting = screen().expect("the next launch enters its preparing phase");
    assert!(preparing_of(&waiting.info).is_some());
    let before_open = status.heard().len();
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::OpenEnded),
        "the next open never ended"
    );
    assert_eq!(manager.agent_epoch(id), Some(waiting.info.epoch));
    let started = manager.profiles.get(id).unwrap();
    assert!(
        started.last_refusal.is_empty(),
        "the refusal stayed after a launch that started"
    );
    assert_eq!(
        (started.last_failure, started.last_failure_reason),
        (None, None)
    );
    assert!(
        status.heard()[before_open..]
            .iter()
            .any(|h| matches!(h, Heard::Profiles(failures) if failures.contains(&(id, None)))),
        "the ended record was never announced"
    );
    drop(go);
    stop(&manager, id);
}

/// ADR-0491 · ADR-0475: a deferred open completing after a newer launch of the agent handed out its notice token leaves that
///   token valid — here the profile switched to terminal mode while the launch waited (no link, so the opener lets the
///   reservation go before it settles its notices), the opened session ended and a screen launch started the agent again before
///   the opener delivered.
#[test]
fn a_deferred_open_completing_late_leaves_a_newer_launchs_notice_token() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::with_terminal(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let kits = Arc::new(NoticeKits::default());
    let manager = notice_manager(&dir, &harness, &runtime, Arc::new(NoopStatus), &kits);
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let screen = |profile: &AgentProfile| {
        manager.activate_profile_reporting(
            profile,
            SpawnMode::Fresh,
            NoticeDelivery::OnAcknowledgement,
        )
    };

    let waiting = screen(&profile).expect("the launch enters its preparing phase");
    assert!(preparing_of(&waiting.info).is_some());
    manager
        .profiles
        .try_update_with(id, |p| {
            p.command = AgentLaunch::harness(HARNESS, AgentOutputFormat::Terminal, vec![]);
        })
        .expect("the edit is saved");
    let (reached, go) = hold_at(
        &manager,
        &[PendingPoint::OpenStarted, PendingPoint::OpenEnded],
    );
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::OpenStarted),
        "the deferred open never started"
    );
    assert_eq!(manager.agent_epoch(id), Some(waiting.info.epoch));
    stop(&manager, id);

    let terminal = manager.profiles.get(id).unwrap();
    let restarted = screen(&terminal).expect("a terminal launch starts at once");
    assert_ne!(restarted.info.epoch, waiting.info.epoch);
    let token = restarted
        .notice_token
        .clone()
        .expect("a changed set is handed out for acknowledgement");

    go.send(()).unwrap();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::OpenEnded),
        "the deferred open never ended"
    );
    drop(go);
    assert!(
        manager.notices_shown(id, &token),
        "the late open dropped the newer launch's token"
    );
    stop(&manager, id);
}

/// A pending launch of `mode` over a kept refusal — `link` = it opens in chat mode, else its profile switched to terminal mode
///   while it waited: the open publishes under the entry's epoch — the kept rows and their failure as the open's end leaves them.
fn open_over_a_kept_refusal(
    mode: SpawnMode,
    link: bool,
) -> (Vec<BlockReason>, Option<AgentFailureKind>) {
    let dir = Scratch::new();
    open_script(&dir).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::with_terminal(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let mut profile = profile(&dir, AgentOutputFormat::StreamJson);
    if mode == SpawnMode::Resume {
        profile.backend_session_id = Some(SessionId::parse(SID).unwrap());
    }
    let id = profile.id;
    // On the roster first — a resume request finds its stored handle there, or opens a new conversation.
    manager
        .profiles
        .upsert_preserving_hierarchy(profile.clone());
    let row = manager.activate_profile(&profile, mode).expect("preparing");
    manager.profiles.set_last_refusal(
        id,
        None,
        AgentFailureKind::Other,
        None,
        kits_block().launch_only,
    );
    if !link {
        manager
            .profiles
            .try_update_with(id, |p| {
                p.command = AgentLaunch::harness(HARNESS, AgentOutputFormat::Terminal, vec![]);
            })
            .expect("the edit is saved");
    }

    let (reached, go) = hold_at(&manager, &[PendingPoint::OpenEnded]);
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::OpenEnded),
        "{mode:?} link {link}: the open never ended"
    );
    assert_eq!(
        manager.agent_epoch(id),
        Some(row.epoch),
        "{mode:?} link {link}"
    );
    let left = manager.profiles.get(id).unwrap();
    drop(go);
    stop(&manager, id);
    (left.last_refusal, left.last_failure)
}

/// ADR-0583: a pending launch that starts a process ends the record of the kept refusal in either mode, with a link or without one.
#[test]
fn a_pending_launch_that_starts_ends_the_kept_refusal_in_every_mode() {
    for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
        for link in [true, false] {
            assert_eq!(
                open_over_a_kept_refusal(mode, link),
                (Vec::new(), None),
                "{mode:?} link {link}: the refusal stayed"
            );
        }
    }
}

/// Asserts the record a start leaves on a link that answered ready — Fresh and Resume, with the adapter there and after a wait for it;
///   every case runs, so a failure names them all. `refused` = the record before it is a refusal for the working folder, else a
///   `SpawnFailed` without rows.
fn assert_record_after_a_ready_start(refused: bool, expected: Option<AgentFailureKind>) {
    let mut wrong = Vec::new();
    for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
        for waits in [false, true] {
            let case = format!("{mode:?}, waits {waits}");
            let dir = Scratch::new();
            open_script(&dir).write_to(&dir.path("script.json"));
            let k = key("test-adapter");
            let harness = AcpHarness::new(&dir, Some(k.clone()));
            let runtime = Arc::new(ScriptedRuntime::default());
            let manager =
                preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
            let mut profile = AgentProfile {
                cwd: dir.path("gone"),
                ..profile(&dir, AgentOutputFormat::StreamJson)
            };
            if mode == SpawnMode::Resume {
                profile.backend_session_id = Some(SessionId::parse(SID).unwrap());
            }
            let profile = registered(&manager, profile);
            let id = profile.id;
            if refused {
                manager
                    .activate_profile(&profile, mode)
                    .expect_err("the folder is not there");
                let kept = manager.agent_snapshot(id).unwrap();
                assert_eq!(kept.last_refusal.len(), 1, "premise: {case}");
                assert_eq!(kept.last_failure, Some(AgentFailureKind::Other), "{case}");
            } else {
                manager.profiles.set_last_failure(
                    id,
                    None,
                    Some(AgentFailureKind::SpawnFailed),
                    None,
                );
            }
            std::fs::create_dir(&profile.cwd).unwrap();

            let (reached, go) = hold_at(&manager, &[PendingPoint::OpenEnded]);
            if !waits {
                runtime.set(&k, Ok(adapter(&dir)));
            }
            let started = manager
                .activate_profile(&profile, mode)
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!(preparing_of(&started).is_some(), waits, "{case}");
            if waits {
                runtime.set(&k, Ok(adapter(&dir)));
                runtime.push();
                assert_eq!(
                    reached.recv_timeout(GUARD),
                    Ok(PendingPoint::OpenEnded),
                    "{case}: the open never ended"
                );
            }
            assert_eq!(manager.agent_epoch(id), Some(started.epoch), "{case}");
            let method = match mode {
                SpawnMode::Fresh => "session/new",
                SpawnMode::Resume => "session/load",
            };
            assert_eq!(sent(&dir, method).len(), 1, "{case}: opened another way");
            let left = manager.agent_snapshot(id).unwrap();
            if !left.last_refusal.is_empty() || left.last_failure != expected {
                wrong.push((case, left.last_refusal, left.last_failure));
            }
            drop(go);
            stop(&manager, id);
        }
    }
    assert!(
        wrong.is_empty(),
        "no rows and {expected:?} expected: {wrong:?}"
    );
}

/// ADR-0583: a start on a link that reports ready disproves the refusal before it — neither its rows nor its failure is left, so no
///   mark comes back when the agent ends.
#[test]
fn a_ready_start_leaves_nothing_of_the_refusal_before_it() {
    assert_record_after_a_ready_start(true, None);
}

/// ADR-0202: a ready link says nothing about a failure that kept no rows — it stays.
#[test]
fn a_ready_start_keeps_a_failure_that_was_no_refusal() {
    assert_record_after_a_ready_start(false, Some(AgentFailureKind::SpawnFailed));
}

/// ★A launch whose adapter is still being installed waits as a preparing row and opens with that row's epoch once the adapter is
///   ready★: the row is listed (status `Preparing` with its adapter, input off) and is the roster's `pending`, nothing of the launch is
///   built, input is refused with the reason, a second start answers with the same row; a change notice opens it, the session is
///   published under the entry's epoch and replaces the row, and it takes a turn.
#[test]
fn a_launch_waits_as_a_preparing_row_and_opens_under_its_epoch_once_the_adapter_is_ready() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;

    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("the launch enters its preparing phase");
    assert_eq!(
        preparing_of(&row),
        Some(&RuntimeRef {
            plugin: "test-plugin".into(),
            adapter: "test-adapter".into()
        })
    );
    let listed = manager.list_agents();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].epoch, row.epoch);
    assert!(preparing_of(&listed[0]).is_some());
    assert!(
        !listed[0].capabilities.input.message,
        "a preparing row takes no input"
    );
    let entry = manager.roster().into_iter().find(|e| e.id == id).unwrap();
    assert!(entry.live.is_none() && entry.pending.is_some(), "{entry:?}");
    assert!(
        harness.given().is_empty(),
        "a chat launch was built before the adapter was ready"
    );
    match manager.write_stdin(id, b"hi", InputOrigin::User) {
        Err(PtyError::Unsupported(reason)) => assert_eq!(reason, PREPARING_INPUT_REFUSAL),
        other => panic!("input to a preparing agent: {other:?}"),
    }
    let again = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("a second start is moot");
    assert_eq!(again.epoch, row.epoch);
    assert!(preparing_of(&again).is_some());
    assert!(matches!(
        manager.spawn_agent(&profile, SpawnMode::Fresh),
        Ok(SpawnOutcome::Moot(Some(info))) if info.epoch == row.epoch
    ));

    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || manager.agent_epoch(id) == Some(row.epoch)),
        "the session was never published under the entry's epoch"
    );
    assert!(
        wait_until(GUARD, || !manager.turns().is_in_turn(id, row.epoch)),
        "the handshake never finished"
    );
    let listed = manager.list_agents();
    assert_eq!(listed.len(), 1, "one row per agent: {listed:?}");
    assert!(listed[0].status.is_live());
    assert_eq!(
        harness.given(),
        vec![Given {
            adapter: Some(adapter(&dir)),
            resume: None
        }]
    );
    let events = Arc::new(Events::default());
    manager.subscribe(id, events.clone()).expect("subscribe");
    one_turn(&manager, id, &events);
    stop(&manager, id);
}

/// ★A store change between the gate and the entry is read again right after the insert★: the adapter becomes usable with no
///   change notice and the rescan never comes, so only the read after the insert can open it.
#[test]
fn a_store_change_no_notice_announces_is_read_again_right_after_the_entry() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    runtime.set(&k, Ok(adapter(&dir)));
    *runtime.queued_reads.lock().unwrap() = 1;
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));

    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("the gate read Queued");
    assert!(preparing_of(&row).is_some());
    assert!(
        wait_until(GUARD, || manager.agent_epoch(profile.id) == Some(row.epoch)),
        "the entry waited for a notice that never comes"
    );
    stop(&manager, profile.id);
}

/// ★A failed adapter is queued again once, and the launch waits★ — a start of an agent whose adapter failed is the retry.
#[test]
fn a_failed_adapter_is_queued_again_once_and_the_launch_waits() {
    let dir = Scratch::new();
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    runtime.set(
        &k,
        Err(EntryState::Failed {
            reason: "offline".into(),
            url: None,
        }),
    );
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));

    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("a failed adapter is retried, not refused");
    assert!(preparing_of(&row).is_some());
    assert_eq!(runtime.retries.load(Ordering::SeqCst), 1);
    // The gate's read, then the read the thread makes when the entry rings it — after which the scan does nothing more with a
    //   queued adapter.
    assert!(
        wait_until(GUARD, || runtime.reads.load(Ordering::SeqCst) >= 2),
        "the thread never read the entry's adapter"
    );
    assert_eq!(phase_of(&manager, profile.id), Some(Phase::Waiting));
    assert_eq!(runtime.retries.load(Ordering::SeqCst), 1, "retried again");
}

/// ★An adapter this run will not install, or a dead store, fails the launch at once★ — nothing is listed and nothing is retried.
#[test]
fn an_unavailable_adapter_or_a_dead_store_fails_the_launch_at_once() {
    let dir = Scratch::new();
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));

    runtime.set(
        &k,
        Err(EntryState::Unavailable {
            reason: "no build for this host".into(),
        }),
    );
    let err = manager
        .activate_profile(
            &profile(&dir, AgentOutputFormat::StreamJson),
            SpawnMode::Fresh,
        )
        .expect_err("an unavailable adapter");
    assert!(
        err.to_string().contains(
            "test-plugin/test-adapter is not ready: unavailable (no build for this host)"
        ),
        "{err}"
    );

    runtime.set(&k, Err(EntryState::Queued));
    *runtime.dead.lock().unwrap() = Some("1 of the runtime store's 2 threads ended".into());
    let err = manager
        .activate_profile(
            &profile(&dir, AgentOutputFormat::StreamJson),
            SpawnMode::Fresh,
        )
        .expect_err("a dead store");
    assert!(err.to_string().contains(STORE_STOPPED), "{err}");

    assert!(manager.list_agents().is_empty());
    assert_eq!(runtime.retries.load(Ordering::SeqCst), 0);
}

/// ★A waiting launch whose adapter fails goes to sleep with the reason recorded★: the row leaves, the profile's last failure is
///   `RuntimeFailed` with the reason, `auto_restore` is lowered, `Failed` goes out with the entry's epoch, then the profile list,
///   then an agent list without the row; the roster's asleep entry carries the reason.
#[test]
fn a_waiting_launch_whose_adapter_fails_sleeps_with_the_reason_recorded() {
    let dir = Scratch::new();
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let status = Arc::new(Recorded::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, status.clone());
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    runtime.set(
        &k,
        Err(EntryState::Failed {
            reason: "download failed".into(),
            url: None,
        }),
    );
    runtime.push();

    let reason = "test-plugin/test-adapter: download failed — start the agent again to retry";
    assert!(
        wait_until(GUARD, || status.failure_announced(id, row.epoch, reason)),
        "the failure was not announced in order: {:?}",
        status.heard()
    );
    assert!(manager.list_agents().is_empty(), "the row stayed");
    let stored = manager.agent_snapshot(id).expect("the profile stays");
    assert_eq!(stored.last_failure, Some(AgentFailureKind::RuntimeFailed));
    assert_eq!(stored.last_failure_reason.as_deref(), Some(reason));
    assert!(
        !stored.auto_restore,
        "a failed preparing launch is not restored at boot"
    );
    let entry = manager.roster().into_iter().find(|e| e.id == id).unwrap();
    assert_eq!(entry.failure.as_deref(), Some(reason));
}

/// ★A failure reason is recorded escaped and bounded★ — the store's reason is outside text: its control characters are escaped
///   and it is cut at a character boundary, so the record, the log line and every window get one bounded line.
#[test]
fn a_failure_reason_is_recorded_escaped_and_bounded() {
    let dir = Scratch::new();
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    runtime.set(
        &k,
        Err(EntryState::Failed {
            reason: format!("bad\n\u{1b}[31mline{}", "é".repeat(2000)),
            url: None,
        }),
    );
    runtime.push();
    assert!(
        wait_until(GUARD, || manager
            .agent_snapshot(id)
            .is_some_and(|p| p.last_failure_reason.is_some())),
        "no failure was recorded"
    );
    let reason = manager
        .agent_snapshot(id)
        .unwrap()
        .last_failure_reason
        .unwrap();
    assert!(!reason.chars().any(char::is_control), "{reason:?}");
    assert!(reason.len() <= 1024, "{} bytes", reason.len());
    assert!(
        reason.starts_with("test-plugin/test-adapter: bad\\n\\u{1b}[31mline"),
        "{reason:?}"
    );
    assert!(reason.ends_with('…'), "{reason:?}");
}

/// ★A dead store fails every waiting launch★ with the restart text.
#[test]
fn a_dead_store_fails_every_waiting_launch() {
    let dir = Scratch::new();
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let ids: Vec<AgentId> = (0..2)
        .map(|_| {
            let p = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
            manager
                .activate_profile(&p, SpawnMode::Fresh)
                .expect("preparing");
            p.id
        })
        .collect();

    *runtime.dead.lock().unwrap() = Some("1 of the runtime store's 2 threads ended".into());
    runtime.push();
    assert!(wait_until(GUARD, || manager.list_agents().is_empty()));
    for id in ids {
        let stored = manager.agent_snapshot(id).unwrap();
        assert_eq!(stored.last_failure, Some(AgentFailureKind::RuntimeFailed));
        assert_eq!(stored.last_failure_reason.as_deref(), Some(STORE_STOPPED));
    }
}

/// ★A stop removes a waiting launch★ — no failure, `auto_restore` untouched; a second stop answers as the first did (a stop of a
///   pending agent is idempotent), while an asleep agent no pending launch of which was stopped still answers `NotFound`.
#[test]
fn a_stop_removes_a_waiting_launch_without_a_failure() {
    let dir = Scratch::new();
    let harness = AcpHarness::new(&dir, Some(key("test-adapter")));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    manager
        .kill_agent(profile.id)
        .expect("a stop of a waiting launch");
    assert!(manager.list_agents().is_empty());
    let stored = manager.agent_snapshot(profile.id).unwrap();
    assert_eq!(stored.last_failure, None);
    assert!(stored.auto_restore);
    manager
        .kill_agent(profile.id)
        .expect("a second stop of the launch it stopped");

    let asleep = AgentProfile::new(
        "asleep".into(),
        AgentLaunch::harness(HARNESS, AgentOutputFormat::StreamJson, vec![]),
        dir.0.clone(),
        vec![],
        true,
    );
    manager.profiles.upsert_preserving_hierarchy(asleep.clone());
    assert!(matches!(
        manager.kill_agent(asleep.id),
        Err(PtyError::NotFound(_))
    ));
}

/// ★A pending launch is not the incarnation a question was about★: a stop with an epoch leaves it waiting; one without stops it, working or not.
// ADR-0576
#[test]
fn a_stop_with_an_epoch_leaves_a_waiting_launch_and_one_unless_working_stops_it() {
    let dir = Scratch::new();
    let harness = AcpHarness::new(&dir, Some(key("test-adapter")));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    let waiting = manager.pending_row(id).expect("a pending row").epoch;

    assert_eq!(
        manager
            .stop_agent(
                id,
                StopCondition {
                    unless_working: false,
                    epoch: Some(waiting.wrapping_add(1)),
                }
            )
            .unwrap(),
        StopOutcome::Replaced { epoch: waiting }
    );
    assert_eq!(phase_of(&manager, id), Some(Phase::Waiting));

    assert_eq!(
        manager
            .stop_agent(
                id,
                StopCondition {
                    unless_working: true,
                    epoch: None,
                }
            )
            .unwrap(),
        StopOutcome::Stopped
    );
    assert_eq!(phase_of(&manager, id), None);
}

/// ★A stop while the launch opens cancels it★ — the stop marks the entry (a second stop too) and the opener settles it: nothing
///   is published, nothing is recorded, the row leaves.
#[test]
fn a_stop_while_the_launch_opens_cancels_it() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let gate = dir.path("chat-gate");
    let harness = AcpHarness::gated(&dir, Some(k.clone()), gate.clone(), false);
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || !harness.given().is_empty()),
        "the open never began"
    );

    manager.kill_agent(id).expect("a stop while opening");
    manager.kill_agent(id).expect("a second stop while opening");
    assert!(matches!(
        phase_of(&manager, id),
        Some(Phase::Opening {
            cancelled: true,
            ..
        })
    ));
    std::fs::write(&gate, b"").unwrap();
    assert!(
        wait_until(GUARD, || phase_of(&manager, id).is_none()),
        "the opener never settled"
    );
    assert_eq!(
        manager.agent_epoch(id),
        None,
        "a stopped launch was published"
    );
    assert!(manager.list_agents().is_empty());
    assert_eq!(manager.agent_snapshot(id).unwrap().last_failure, None);
    manager
        .kill_agent(id)
        .expect("a stop after the opener settled the stopped launch");
}

/// ★A shutdown drops the waiting launches and an opening one publishes nothing★ — neither is recorded as failed and `auto_restore`
///   stays, so both are restored at the next start.
#[test]
fn a_shutdown_drops_waiting_launches_and_withholds_an_opening_one() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let gate = dir.path("chat-gate");
    let harness = AcpHarness::gated(&dir, None, gate.clone(), true);
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let launch = |adapter: &str| {
        let mut p = profile(&dir, AgentOutputFormat::StreamJson);
        p.command =
            AgentLaunch::harness(HARNESS, AgentOutputFormat::StreamJson, vec![adapter.into()]);
        registered(&manager, p)
    };
    let waiting = launch("slow");
    let opening = launch("ready");
    for p in [&waiting, &opening] {
        manager
            .activate_profile(p, SpawnMode::Fresh)
            .expect("preparing");
    }
    runtime.set(&key("ready"), Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || !harness.given().is_empty()),
        "the open never began"
    );

    manager.shutdown_all();
    assert_eq!(
        phase_of(&manager, waiting.id),
        None,
        "the waiting launch stayed"
    );
    assert!(
        phase_of(&manager, opening.id).is_some(),
        "the opening one is its opener's to settle"
    );
    std::fs::write(&gate, b"").unwrap();
    assert!(wait_until(GUARD, || phase_of(&manager, opening.id).is_none()));
    assert_eq!(
        manager.agent_epoch(opening.id),
        None,
        "published during shutdown"
    );
    for p in [&waiting, &opening] {
        let stored = manager.agent_snapshot(p.id).unwrap();
        assert!(stored.auto_restore, "a shutdown lowered auto_restore");
        assert_eq!(stored.last_failure, None);
    }
}

/// ★An ordinary launch still being built when the shutdown lists the sessions publishes nothing★ — its adapter was ready, so no
///   preparing entry stands for the shutdown to drop. The caller hears why, nothing is recorded as failed and `auto_restore` stays,
///   so the agent is restored at the next start.
#[test]
fn a_shutdown_withholds_an_ordinary_launch_that_finishes_after_it() {
    // A resume with no stored handle opens a new conversation — its own arm of the resume verb.
    for (mode, stored) in [
        (SpawnMode::Fresh, Some(SID)),
        (SpawnMode::Resume, Some(SID)),
        (SpawnMode::Resume, None),
    ] {
        let case = format!("{mode:?}, stored handle {stored:?}");
        let dir = Scratch::new();
        fresh_script(&dir, None).write_to(&dir.path("script.json"));
        let gate = dir.path("chat-gate");
        let k = key("test-adapter");
        let harness = AcpHarness::gated(&dir, Some(k.clone()), gate.clone(), false);
        let runtime = Arc::new(ScriptedRuntime::default());
        runtime.set(&k, Ok(adapter(&dir)));
        let manager =
            preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
        let mut profile = profile(&dir, AgentOutputFormat::StreamJson);
        profile.backend_session_id = stored.map(|sid| SessionId::parse(sid).unwrap());
        let id = profile.id;
        manager.profiles.upsert(profile.clone());
        let launch = {
            let manager = manager.clone();
            std::thread::spawn(move || manager.activate_profile(&profile, mode))
        };
        assert!(
            wait_until(GUARD, || !harness.given().is_empty()),
            "{case}: the launch never began"
        );

        manager.shutdown_all();
        std::fs::write(&gate, b"").unwrap();
        let answer = launch.join().unwrap();

        assert_eq!(
            manager.agent_epoch(id),
            None,
            "{case}: published during shutdown"
        );
        let err = answer.expect_err("nothing was started");
        assert!(
            matches!(err, PtyError::ShuttingDown(refused) if refused == id),
            "{case}: {err}"
        );
        assert!(
            err.to_string().contains("the daemon is shutting down"),
            "{case}: {err}"
        );
        let stored = manager.agent_snapshot(id).unwrap();
        assert_eq!(stored.last_failure, None, "{case}");
        assert!(
            stored.auto_restore,
            "{case}: a shutdown lowered auto_restore"
        );
    }
}

/// ★An agent deleted while an ordinary launch of it is being built gets no session★ — the delete landed whole before the
///   publication, or only its mark did (the profile still stands then). Every way in: both wakes, a create and the ad-hoc
///   `spawn_agent`; the last two register their agent and publish when nobody deletes it.
#[test]
fn a_delete_while_an_ordinary_launch_is_built_withholds_it() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Delete {
        Never,
        /// Its mark is up, its save still to come, when the launch reaches its publication.
        Marked,
        Done,
    }
    type Launch = fn(&AgentManager, &AgentProfile) -> Result<(), PtyError>;
    let launches: [(&str, bool, Launch); 4] = [
        ("fresh", true, |m, p| {
            m.activate_profile(p, SpawnMode::Fresh).map(|_| ())
        }),
        ("resume", true, |m, p| {
            m.activate_profile(p, SpawnMode::Resume).map(|_| ())
        }),
        ("create", false, |m, p| {
            m.create_and_activate(p, NoticeDelivery::Withheld, &|_| true)
                .map(|_| ())
                .map_err(|refused| refused.error)
        }),
        ("ad hoc", false, |m, p| {
            m.spawn_agent(p, SpawnMode::Fresh).map(|_| ())
        }),
    ];
    for (name, on_roster, launch) in launches {
        for delete in [Delete::Never, Delete::Marked, Delete::Done] {
            // A wake nobody deletes is every other test's.
            if on_roster && delete == Delete::Never {
                continue;
            }
            let case = format!("{name}, delete {delete:?}");
            let dir = Scratch::new();
            fresh_script(&dir, None).write_to(&dir.path("script.json"));
            let gate = dir.path("chat-gate");
            let k = key("test-adapter");
            let harness = AcpHarness::gated(&dir, Some(k.clone()), gate.clone(), false);
            let runtime = Arc::new(ScriptedRuntime::default());
            runtime.set(&k, Ok(adapter(&dir)));
            let status = Arc::new(Recorded::default());
            let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, status.clone());
            let mut profile = profile(&dir, AgentOutputFormat::StreamJson);
            let id = profile.id;
            if on_roster {
                profile.backend_session_id = Some(SessionId::parse(SID).unwrap());
                manager.profiles.upsert(profile.clone());
            }
            let launched = {
                let manager = manager.clone();
                std::thread::spawn(move || launch(&manager, &profile))
            };
            assert!(
                wait_until(GUARD, || !harness.given().is_empty()),
                "{case}: the launch never began"
            );

            let (reached, go) = hold_at(&manager, &[PendingPoint::DeleteMarked]);
            let deleting = (delete != Delete::Never).then(|| {
                let deleting = {
                    let manager = manager.clone();
                    std::thread::spawn(move || manager.try_delete_agent(id))
                };
                assert_eq!(
                    reached.recv_timeout(GUARD),
                    Ok(PendingPoint::DeleteMarked),
                    "{case}: the delete never put its mark"
                );
                deleting
            });
            let deleting = match delete {
                Delete::Done => {
                    go.send(()).unwrap();
                    deleting.unwrap().join().unwrap().expect("deleted");
                    None
                }
                Delete::Never | Delete::Marked => deleting,
            };
            std::fs::write(&gate, b"").unwrap();
            let answer = launched.join().unwrap();
            let published = manager.agent_epoch(id);
            if let Some(deleting) = deleting {
                go.send(()).unwrap();
                deleting.join().unwrap().expect("deleted");
            }

            if delete == Delete::Never {
                answer.unwrap_or_else(|e| panic!("{case}: {e}"));
                assert!(published.is_some(), "{case}: nothing was published");
                assert!(manager.agent_snapshot(id).is_some(), "{case}");
                stop(&manager, id);
                continue;
            }
            assert_eq!(published, None, "{case}: published an agent being deleted");
            let err = answer.expect_err("nothing was started");
            assert!(
                err.to_string().contains("vanished mid-spawn"),
                "{case}: {err}"
            );
            assert!(manager.agent_snapshot(id).is_none(), "{case}");
            assert!(manager.list_agents().is_empty(), "{case}");
            assert!(!status.failed(id), "{case}: {:?}", status.heard());
        }
    }
}

/// ★An agent deleted while it is being woken does not come back★ — every wake holds a copy taken before the delete: the caller's
///   activation (Fresh, Resume) and the boot restore, with a usable adapter and with one still being prepared.
#[test]
fn a_wake_of_an_agent_deleted_meanwhile_does_not_put_it_back() {
    type Wake = fn(&AgentManager, &AgentProfile) -> String;
    let wakes: [(&str, Wake); 3] = [
        ("fresh", |m, p| {
            format!("{:?}", m.activate_profile(p, SpawnMode::Fresh).map(|_| ()))
        }),
        ("resume", |m, p| {
            format!("{:?}", m.activate_profile(p, SpawnMode::Resume).map(|_| ()))
        }),
        ("boot restore", |m, p| format!("{:?}", m.restore_one(p))),
    ];
    for usable in [true, false] {
        for (name, wake) in wakes {
            let dir = Scratch::new();
            fresh_script(&dir, None).write_to(&dir.path("script.json"));
            let k = key("test-adapter");
            let harness = AcpHarness::new(&dir, Some(k.clone()));
            let runtime = Arc::new(ScriptedRuntime::default());
            if usable {
                runtime.set(&k, Ok(adapter(&dir)));
            }
            let manager =
                preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
            let profile = profile(&dir, AgentOutputFormat::StreamJson);
            let id = profile.id;
            manager.profiles.upsert(profile.clone());
            let copy = manager.agent_snapshot(id).expect("on the roster");
            manager.try_delete_agent(id).expect("deleted");

            let answer = wake(&manager, &copy);

            let case = format!("{name}, usable={usable}");
            assert!(
                manager.agent_snapshot(id).is_none(),
                "{case}: the wake registered the deleted agent again ({answer})"
            );
            assert!(
                manager.list_agents().is_empty(),
                "{case}: something launched"
            );
            assert!(harness.given().is_empty(), "{case}: a launch was built");
            assert!(answer.contains("vanished mid-spawn"), "{case}: {answer}");
        }
    }
}

/// ★A profile edited while its launch waits opens for its new adapter★: the opener re-reads the key from the profile, finds
///   another adapter and goes back to waiting for it — no chat launch is built for the old one.
#[test]
fn a_profile_edited_while_waiting_goes_back_to_waiting_for_its_new_adapter() {
    let dir = Scratch::new();
    let harness = AcpHarness::gated(&dir, None, dir.path("never"), true);
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let mut profile = profile(&dir, AgentOutputFormat::StreamJson);
    profile.command =
        AgentLaunch::harness(HARNESS, AgentOutputFormat::StreamJson, vec!["first".into()]);
    let profile = registered(&manager, profile);
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    manager
        .profiles
        .try_update_with(id, |p| {
            p.command = AgentLaunch::harness(
                HARNESS,
                AgentOutputFormat::StreamJson,
                vec!["second".into()],
            );
        })
        .expect("the edit is saved");
    runtime.set(&key("first"), Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || manager
            .list_agents()
            .first()
            .and_then(preparing_of)
            .is_some_and(|r| r.adapter == "second")),
        "the row never moved to the new adapter"
    );
    assert_eq!(phase_of(&manager, id), Some(Phase::Waiting));
    assert!(
        harness.given().is_empty(),
        "a chat launch was built for the old adapter"
    );
}

/// ★A delete of a waiting agent removes its row; a refused delete save leaves it as it was★.
#[test]
fn a_delete_removes_a_waiting_launch_and_a_refused_one_leaves_it() {
    let dir = Scratch::new();
    let harness = AcpHarness::new(&dir, Some(key("test-adapter")));
    let runtime = Arc::new(ScriptedRuntime::default());
    let store = Arc::new(ToggleStore {
        inner: FileProfileStore::new(dir.path("profiles")),
        refuse: AtomicBool::new(false),
    });
    let profiles = Arc::new(ProfileRegistry::new(store.clone()));
    let manager = preparing_manager(profiles, &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    store.refuse.store(true, Ordering::SeqCst);
    manager
        .try_delete_agent(id)
        .expect_err("the save is refused");
    assert_eq!(phase_of(&manager, id), Some(Phase::Waiting));
    assert!(
        manager.pending_launches.lock().deleting.is_empty(),
        "the mark stayed"
    );

    store.refuse.store(false, Ordering::SeqCst);
    manager.try_delete_agent(id).expect("deleted");
    assert_eq!(phase_of(&manager, id), None);
    assert!(manager.list_agents().is_empty());
    assert!(manager.agent_snapshot(id).is_none());
}

/// Holds every arrival at one of `points`: `reached` hears which point was reached, and each held arrival waits for one message
///   on the returned sender, first come first served (or until it is dropped).
fn hold_at(
    manager: &AgentManager,
    points: &[PendingPoint],
) -> (mpsc::Receiver<PendingPoint>, mpsc::Sender<()>) {
    let points = points.to_vec();
    let (reached_tx, reached) = mpsc::channel();
    let (go, go_rx) = mpsc::channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let reached_tx = Mutex::new(reached_tx);
    manager.on_pending_point(Arc::new(move |at| {
        if points.contains(&at) {
            let _ = reached_tx.lock().unwrap().send(at);
            let _ = go_rx.lock().unwrap().recv_timeout(GUARD);
        }
    }));
    (reached, go)
}

/// An opening launch held in its chat launch, with a delete started beside it and held at the first of `points` (every point
///   listed is held, [`hold_at`]).
struct OpeningWithDelete {
    dir: Scratch,
    manager: Arc<AgentManager>,
    status: Arc<Recorded>,
    id: AgentId,
    epoch: u32,
    gate: PathBuf,
    delete: std::thread::JoinHandle<Result<(), PtyError>>,
    reached: mpsc::Receiver<PendingPoint>,
    go: mpsc::Sender<()>,
}

fn opening_with_delete(points: &[PendingPoint], refuse_save: bool) -> OpeningWithDelete {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let gate = dir.path("chat-gate");
    let harness = AcpHarness::gated(&dir, Some(k.clone()), gate.clone(), false);
    let runtime = Arc::new(ScriptedRuntime::default());
    let store = Arc::new(ToggleStore {
        inner: FileProfileStore::new(dir.path("profiles")),
        refuse: AtomicBool::new(false),
    });
    let status = Arc::new(Recorded::default());
    let manager = preparing_manager(
        Arc::new(ProfileRegistry::new(store.clone())),
        &harness,
        &runtime,
        status.clone(),
    );
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || !harness.given().is_empty()),
        "the open never began"
    );

    store.refuse.store(refuse_save, Ordering::SeqCst);
    let (reached, go) = hold_at(&manager, points);
    let delete = {
        let manager = manager.clone();
        std::thread::spawn(move || manager.try_delete_agent(id))
    };
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(points[0]),
        "the delete never reached its hold"
    );
    OpeningWithDelete {
        dir,
        manager,
        status,
        id,
        epoch: row.epoch,
        gate,
        delete,
        reached,
        go,
    }
}

/// ★An opener whose publication meets a delete that has marked the agent and not saved yet backs off to waiting★ — the profile
///   still exists then, so only the mark keeps a session from standing on a profile about to be removed; the delete's last step
///   then removes the entry.
#[test]
fn an_opener_meeting_a_delete_before_its_save_backs_off_and_the_delete_removes_the_entry() {
    let held = opening_with_delete(&[PendingPoint::DeleteMarked], false);
    std::fs::write(&held.gate, b"").unwrap();
    assert!(
        wait_until(GUARD, || phase_of(&held.manager, held.id)
            == Some(Phase::Waiting)),
        "the opener did not back off to waiting"
    );
    assert_eq!(
        held.manager.agent_epoch(held.id),
        None,
        "published under a delete mark"
    );

    held.go.send(()).unwrap();
    held.delete.join().unwrap().expect("deleted");
    assert_eq!(phase_of(&held.manager, held.id), None);
    assert!(held.manager.list_agents().is_empty());
    assert!(held.manager.agent_snapshot(held.id).is_none());
    drop(held.dir);
}

/// ★A delete held between its save and its last step keeps the entry waiting★: the opener meets the mark and backs off (not
///   cancelled yet — the delete's last step owns the removal), then the delete removes it.
#[test]
fn a_delete_held_between_its_save_and_its_last_step_keeps_the_entry_until_that_step() {
    let held = opening_with_delete(&[PendingPoint::DeleteSaved], false);
    std::fs::write(&held.gate, b"").unwrap();
    assert!(
        wait_until(GUARD, || phase_of(&held.manager, held.id)
            == Some(Phase::Waiting)),
        "the opener did not back off to waiting"
    );
    assert_eq!(held.manager.agent_epoch(held.id), None);

    held.go.send(()).unwrap();
    held.delete.join().unwrap().expect("deleted");
    assert_eq!(phase_of(&held.manager, held.id), None);
    assert!(held.manager.agent_snapshot(held.id).is_none());
}

/// ★A refused delete save while the launch opens is non-destructive★: the opener backs off while the mark stands, and once the
///   delete's last step clears it the entry opens again and publishes — once, with no failure recorded or announced. The first
///   opener is held after its withheld publication until the second opening began, so it unwinds while the same entry, under
///   the same epoch, is opening again: it settles nothing of that opening.
#[test]
fn a_refused_delete_save_while_opening_publishes_after_the_mark_clears() {
    let held = opening_with_delete(
        &[PendingPoint::DeleteSaved, PendingPoint::PublishWithheld],
        true,
    );
    std::fs::write(&held.gate, b"").unwrap();
    assert_eq!(
        held.reached.recv_timeout(GUARD),
        Ok(PendingPoint::PublishWithheld),
        "the first opener's publication was not withheld"
    );
    assert_eq!(phase_of(&held.manager, held.id), Some(Phase::Waiting));
    assert_eq!(held.manager.agent_epoch(held.id), None);

    held.go.send(()).unwrap();
    held.delete
        .join()
        .unwrap()
        .expect_err("the save is refused");
    assert!(
        wait_until(GUARD, || matches!(
            phase_of(&held.manager, held.id),
            Some(Phase::Opening { .. })
        )),
        "the entry never opened again after the mark cleared"
    );
    held.go.send(()).unwrap();

    assert!(
        wait_until(GUARD, || held.manager.agent_epoch(held.id)
            == Some(held.epoch)),
        "the launch never opened after the mark cleared"
    );
    assert!(
        wait_until(GUARD, || !held
            .manager
            .turns()
            .is_in_turn(held.id, held.epoch)),
        "the handshake never finished"
    );
    assert_eq!(
        sent(&held.dir, "session/new").len(),
        1,
        "one publication runs one handshake"
    );
    assert_eq!(
        held.manager.agent_snapshot(held.id).unwrap().last_failure,
        None
    );
    assert!(!held.status.failed(held.id), "{:?}", held.status.heard());
    assert_eq!(held.manager.list_agents().len(), 1);
    stop(&held.manager, held.id);
}

/// ★A stop of an opening launch while a delete is marked survives the delete's refused save★: the opener's settlement reads the
///   stop before the mark, so the entry is cancelled, not sent back to waiting where the refused save would reopen it.
#[test]
fn a_stop_while_a_delete_is_marked_survives_a_refused_delete_save() {
    let held = opening_with_delete(&[PendingPoint::DeleteSaved], true);
    held.manager
        .kill_agent(held.id)
        .expect("a stop while opening");
    std::fs::write(&held.gate, b"").unwrap();
    assert!(
        wait_until(GUARD, || phase_of(&held.manager, held.id).is_none()),
        "the stop was not settled while the delete's mark stood"
    );

    held.go.send(()).unwrap();
    held.delete
        .join()
        .unwrap()
        .expect_err("the save is refused");
    assert_eq!(phase_of(&held.manager, held.id), None);
    assert_eq!(
        held.manager.agent_epoch(held.id),
        None,
        "a stopped launch was published"
    );
    assert!(held.manager.list_agents().is_empty());
    let stored = held
        .manager
        .agent_snapshot(held.id)
        .expect("the refused delete kept the profile");
    assert_eq!(stored.last_failure, None);
    assert!(!held.status.failed(held.id));
    held.manager
        .kill_agent(held.id)
        .expect("a stop after the stopped launch left answers as the first");
}

/// ★An opener whose publication holds the pending lock while a delete waits for it publishes first★: the delete marks only after
///   the session stands, so the delete is the ordinary delete of a live agent — the session stays, the profile goes, no entry or
///   mark is left.
#[test]
fn an_opener_publishing_while_a_delete_waits_for_the_lock_publishes_first() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    let (reached_tx, reached) = mpsc::channel();
    let (go, go_rx) = mpsc::channel::<()>();
    let (reached_tx, go_rx) = (Mutex::new(reached_tx), Mutex::new(go_rx));
    manager.on_pending_point(Arc::new(move |at| match at {
        PendingPoint::PublishChecked => {
            let _ = reached_tx.lock().unwrap().send(at);
            let _ = go_rx.lock().unwrap().recv_timeout(GUARD);
        }
        PendingPoint::DeleteMarking => {
            let _ = reached_tx.lock().unwrap().send(at);
        }
        _ => {}
    }));
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::PublishChecked)
    );
    let delete = {
        let manager = manager.clone();
        std::thread::spawn(move || manager.try_delete_agent(id))
    };
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::DeleteMarking),
        "the delete never came to the pending lock"
    );
    go.send(()).unwrap();

    delete.join().unwrap().expect("deleted");
    assert_eq!(
        manager.agent_epoch(id),
        Some(row.epoch),
        "the publication did not stand"
    );
    assert!(manager.agent_snapshot(id).is_none(), "the profile stayed");
    assert_eq!(phase_of(&manager, id), None);
    assert!(manager.pending_launches.lock().deleting.is_empty());
    stop(&manager, id);
}

/// ★A stale pending failure never lowers a newer activation's `auto_restore`★: the failure's downgrade, run after its section, finds
///   the profile under the newer incarnation's epoch and leaves its `auto_restore` raised.
#[test]
fn a_stale_pending_failure_does_not_lower_a_newer_activations_auto_restore() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let status = Arc::new(Recorded::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, status.clone());
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    let (reached, go) = hold_at(&manager, &[PendingPoint::FailureSettled]);

    runtime.set(
        &k,
        Err(EntryState::Failed {
            reason: "download failed".into(),
            url: None,
        }),
    );
    runtime.push();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::FailureSettled)
    );
    runtime.set(&k, Ok(adapter(&dir)));
    let newer = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("a newer activation starts");
    assert_ne!(newer.epoch, row.epoch);
    assert!(manager.agent_snapshot(id).unwrap().auto_restore);

    go.send(()).unwrap();
    // The downgrade runs right after the hold, and the stale `Failed` goes out after it.
    assert!(
        wait_until(GUARD, || status.failed(id)),
        "the stale failure was never announced"
    );
    assert!(
        manager.agent_snapshot(id).unwrap().auto_restore,
        "a stale pending failure lowered the newer activation's auto_restore"
    );
    stop(&manager, id);
}

/// ★An adapter refusing `session/new` on the pending path leaves the agent asleep with the failure recorded★ — the open waits
///   for the link verdict as an ordinary start does.
#[test]
fn an_adapter_refusing_session_new_after_the_wait_records_the_failure() {
    let dir = Scratch::new();
    Script::new()
        .on(
            "initialize",
            vec![respond(initialize_result(capabilities(
                true, false, false, false, false,
            )))],
        )
        .on("session/new", vec![error(-32603, "no session for you")])
        .write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || manager
            .agent_snapshot(id)
            .is_some_and(|p| p.last_failure.is_some())),
        "no failure was recorded"
    );
    assert!(
        wait_until(GUARD, || manager.list_agents().is_empty()),
        "the refused session stayed"
    );
    assert_eq!(phase_of(&manager, id), None);
}

/// ★An open that fails after the entry flipped to opening leaves the agent asleep with the reason★ — here the control channel
///   refuses the provision: the entry is removed, `RuntimeFailed` with the open's error is recorded, `auto_restore` is lowered and
///   the failure is announced with the entry's epoch.
#[test]
fn an_open_failing_after_the_flip_records_the_failure() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let status = Arc::new(Recorded::default());
    let manager = preparing_manager_with(
        profiles_in(&dir),
        &harness,
        &runtime,
        status.clone(),
        Arc::new(RefusingControl::default()),
    );
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");

    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || status.failed(id)),
        "the failed open was never announced"
    );
    let stored = manager.agent_snapshot(id).unwrap();
    assert_eq!(stored.last_failure, Some(AgentFailureKind::RuntimeFailed));
    let reason = stored.last_failure_reason.expect("the reason");
    assert!(reason.contains("refused by the test"), "{reason}");
    assert!(
        status.failure_announced(id, row.epoch, &reason),
        "{:?}",
        status.heard()
    );
    assert!(!stored.auto_restore);
    assert_eq!(phase_of(&manager, id), None);
    assert_eq!(manager.agent_epoch(id), None);
}

/// ★A Fresh open an earlier event withholds leaves the stored conversation handle as it was★ — the handle is retired only once the
///   open is published: a stop during the open keeps it for the next resume, a published Fresh open retires it.
#[test]
fn a_withheld_fresh_open_keeps_the_stored_handle_and_a_published_one_retires_it() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let gate = dir.path("chat-gate");
    let harness = AcpHarness::gated(&dir, Some(k.clone()), gate.clone(), false);
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    let stored = SessionId::parse("stored/conversation").unwrap();
    assert!(manager.profiles.update_with(id, |p| {
        p.backend_session_id = Some(stored.clone());
    }));

    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || !harness.given().is_empty()),
        "the open never began"
    );
    manager.kill_agent(id).expect("a stop while opening");
    std::fs::write(&gate, b"").unwrap();
    assert!(
        wait_until(GUARD, || phase_of(&manager, id).is_none()),
        "the opener never settled"
    );
    assert_eq!(manager.agent_epoch(id), None);
    assert_eq!(
        manager.agent_snapshot(id).unwrap().backend_session_id,
        Some(stored.clone()),
        "a withheld open retired the stored handle"
    );

    // The opener settled the entry in its publication section and holds the reservation until it has unwound.
    assert!(
        wait_until(GUARD, || !manager.activation_in_flight(id)),
        "the withheld opener never let the agent go"
    );
    runtime.set(&k, Err(EntryState::Queued));
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing again");
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || manager.agent_epoch(id) == Some(row.epoch)),
        "the second open was never published"
    );
    // Retired right after the publication, on the opener's thread — wait for it, not for the session.
    assert!(
        wait_until(GUARD, || manager
            .agent_snapshot(id)
            .is_some_and(|p| p.backend_session_id.as_ref() != Some(&stored))),
        "a published Fresh open kept the old handle"
    );
    stop(&manager, id);
}

/// ★A waiting entry whose old adapter fails while its profile names another waits for the new one★ — the failure is judged on
///   the key the profile names now, not the stale one: no failure is recorded and the row moves to the new adapter.
#[test]
fn a_failed_stale_key_moves_a_waiting_entry_to_the_adapter_its_profile_names() {
    let dir = Scratch::new();
    let harness = AcpHarness::gated(&dir, None, dir.path("never"), true);
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let mut profile = profile(&dir, AgentOutputFormat::StreamJson);
    profile.command =
        AgentLaunch::harness(HARNESS, AgentOutputFormat::StreamJson, vec!["first".into()]);
    let profile = registered(&manager, profile);
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    manager
        .profiles
        .try_update_with(id, |p| {
            p.command = AgentLaunch::harness(
                HARNESS,
                AgentOutputFormat::StreamJson,
                vec!["second".into()],
            );
        })
        .expect("the edit is saved");

    runtime.set(
        &key("first"),
        Err(EntryState::Failed {
            reason: "download failed".into(),
            url: None,
        }),
    );
    runtime.push();
    assert!(
        wait_until(GUARD, || manager
            .list_agents()
            .first()
            .and_then(preparing_of)
            .is_some_and(|r| r.adapter == "second")),
        "the row never moved to the new adapter: {:?}",
        manager.list_agents()
    );
    assert_eq!(phase_of(&manager, id), Some(Phase::Waiting));
    assert_eq!(manager.agent_snapshot(id).unwrap().last_failure, None);
}

/// ★A pending launch that starts with no connection to wait for clears a runtime-preparation failure★ — here the profile switched
///   to terminal mode while it waited.
#[test]
fn a_pending_launch_opening_without_a_link_clears_the_runtime_failure() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::with_terminal(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    manager.profiles.set_last_failure(
        id,
        None,
        Some(AgentFailureKind::RuntimeFailed),
        Some("an earlier failure".into()),
    );
    manager
        .profiles
        .try_update_with(id, |p| {
            p.command = AgentLaunch::harness(HARNESS, AgentOutputFormat::Terminal, vec![]);
        })
        .expect("the edit is saved");

    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert!(
        wait_until(GUARD, || manager.agent_epoch(id) == Some(row.epoch)),
        "the terminal launch was never published"
    );
    assert!(
        wait_until(GUARD, || manager
            .agent_snapshot(id)
            .is_some_and(|p| p.last_failure.is_none())),
        "the stale failure stayed"
    );
    assert_eq!(
        manager.agent_snapshot(id).unwrap().last_failure_reason,
        None
    );
    stop(&manager, id);
}

/// ★A stop answers for a stopped pending launch only until the agent's next launch★ — a stop ended the pending launch, then a start
///   opens the agent the ordinary way (its adapter is ready now): a stop while that launch opens is not acknowledged (`NotFound`:
///   nothing it reaches stands yet), and the launch publishes.
#[test]
fn a_stop_while_the_next_launch_of_a_stopped_pending_agent_opens_is_not_acknowledged() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let gate = dir.path("chat-gate");
    let harness = AcpHarness::gated(&dir, Some(k.clone()), gate.clone(), false);
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    manager
        .kill_agent(id)
        .expect("a stop of the waiting launch");

    runtime.set(&k, Ok(adapter(&dir)));
    let starting = {
        let (manager, profile) = (manager.clone(), profile.clone());
        std::thread::spawn(move || manager.activate_profile(&profile, SpawnMode::Fresh))
    };
    assert!(
        wait_until(GUARD, || !harness.given().is_empty()),
        "the ordinary launch never began"
    );
    let answer = manager.kill_agent(id);
    std::fs::write(&gate, b"").unwrap();
    let started = starting
        .join()
        .expect("the start thread")
        .expect("the launch");
    assert!(
        matches!(answer, Err(PtyError::NotFound(_))),
        "a stop during the next launch answered for the earlier one: {answer:?}"
    );
    assert_eq!(manager.agent_epoch(id), Some(started.epoch));
    stop(&manager, id);
}

/// ★A start that fails before it publishes leaves no stopped launch to answer for★ — after a stop ended the pending launch, a start
///   that fails at once (the adapter will not be installed) is the agent's next launch: a later stop answers `NotFound`.
#[test]
fn a_start_failing_before_it_publishes_leaves_no_stop_to_answer_for() {
    let dir = Scratch::new();
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    manager
        .kill_agent(id)
        .expect("a stop of the waiting launch");

    runtime.set(
        &k,
        Err(EntryState::Unavailable {
            reason: "not offered".into(),
        }),
    );
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect_err("an unavailable adapter fails the start");
    assert!(matches!(manager.kill_agent(id), Err(PtyError::NotFound(_))));
}

/// The script of a pending open in either mode: a fresh one creates a session, a resume loads the stored one.
fn open_script(dir: &Scratch) -> Script {
    fresh_script(dir, None).on("session/load", vec![respond(json!({}))])
}

/// A launch whose adapter failed, started again (the retry) and waiting — the failure recorded, the second entry's row returned.
fn retried_after_a_runtime_failure(
    manager: &AgentManager,
    runtime: &ScriptedRuntime,
    profile: &AgentProfile,
    mode: SpawnMode,
) -> AgentInfo {
    let k = key("test-adapter");
    manager.activate_profile(profile, mode).expect("preparing");
    runtime.set(
        &k,
        Err(EntryState::Failed {
            reason: "download failed".into(),
            url: None,
        }),
    );
    runtime.push();
    assert!(
        wait_until(GUARD, || manager.agent_snapshot(profile.id).is_some_and(
            |p| p.last_failure == Some(AgentFailureKind::RuntimeFailed)
        )),
        "the runtime failure was never recorded"
    );
    let row = manager
        .activate_profile(profile, mode)
        .expect("the retry waits again");
    assert!(preparing_of(&row).is_some(), "{row:?}");
    row
}

/// ★A pending open whose link answers ready clears a runtime-preparation failure★ — a launch whose adapter failed is started again
///   (the retry) and opens once the adapter is installed: the `RuntimeFailed` record and its reason leave and a profile list
///   without it goes out — for a fresh open and a resume open alike.
#[test]
fn a_ready_pending_open_clears_the_runtime_failure() {
    for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
        let dir = Scratch::new();
        open_script(&dir).write_to(&dir.path("script.json"));
        let k = key("test-adapter");
        let harness = AcpHarness::new(&dir, Some(k.clone()));
        let runtime = Arc::new(ScriptedRuntime::default());
        let status = Arc::new(Recorded::default());
        let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, status.clone());
        let mut profile = profile(&dir, AgentOutputFormat::StreamJson);
        if mode == SpawnMode::Resume {
            profile.backend_session_id = Some(SessionId::parse(SID).unwrap());
        }
        let profile = registered(&manager, profile);
        let id = profile.id;
        let row = retried_after_a_runtime_failure(&manager, &runtime, &profile, mode);

        // Before the open: the clear's profile list goes out after this point, and the failure's own list (which may come late)
        //   carries the failure, not its absence.
        let before_open = status.heard().len();
        runtime.set(&k, Ok(adapter(&dir)));
        runtime.push();
        assert!(
            wait_until(GUARD, || manager.agent_epoch(id) == Some(row.epoch)),
            "{mode:?}: the retried launch was never published"
        );
        assert!(
            wait_until(GUARD, || manager
                .agent_snapshot(id)
                .is_some_and(|p| p.last_failure.is_none())),
            "{mode:?}: the runtime failure stayed after a ready open"
        );
        assert_eq!(
            manager.agent_snapshot(id).unwrap().last_failure_reason,
            None
        );
        assert!(
            wait_until(GUARD, || status.heard()[before_open..].iter().any(
                |h| matches!(
                    h,
                    Heard::Profiles(failures) if failures.contains(&(id, None))
                )
            )),
            "{mode:?}: the cleared record was never announced"
        );
        let method = match mode {
            SpawnMode::Fresh => "session/new",
            SpawnMode::Resume => "session/load",
        };
        assert_eq!(sent(&dir, method).len(), 1, "{mode:?}: opened another way");
        stop(&manager, id);
    }
}

/// ★A ready pending open leaves a failure of another kind★ (ADR-0202) — only a runtime-preparation failure is the open's to clear.
#[test]
fn a_ready_pending_open_leaves_a_failure_of_another_kind() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    let row = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    manager
        .profiles
        .set_last_failure(id, None, Some(AgentFailureKind::Other), None);

    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    // The opener holds the reservation through the verdict and the clear after it — published and released = both ran.
    assert!(
        wait_until(GUARD, || manager.agent_epoch(id) == Some(row.epoch)
            && !manager.activation_in_flight(id)),
        "the open never settled"
    );
    assert_eq!(
        manager.agent_snapshot(id).unwrap().last_failure,
        Some(AgentFailureKind::Other)
    );
    stop(&manager, id);
}

/// ★A stop answers for an ordinary launch from the moment it holds its reservation★ — a stop ended the pending launch, then a
///   start takes the reservation and is held right after it: a second start already answers moot (the launch is visible), so a
///   stop now is not acknowledged (`NotFound`) on the strength of the earlier stop; the start then publishes.
#[test]
fn a_stop_once_a_start_holds_its_reservation_does_not_answer_for_an_earlier_stop() {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::new(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let id = profile.id;
    manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("preparing");
    manager
        .kill_agent(id)
        .expect("a stop of the waiting launch");

    runtime.set(&k, Ok(adapter(&dir)));
    let (reached, go) = hold_at(&manager, &[PendingPoint::LaunchReserved]);
    let starting = {
        let (manager, profile) = (manager.clone(), profile.clone());
        std::thread::spawn(move || manager.activate_profile(&profile, SpawnMode::Fresh))
    };
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::LaunchReserved),
        "the start never took its reservation"
    );
    let duplicate = manager.spawn_agent(&profile, SpawnMode::Fresh);
    let answer = manager.kill_agent(id);
    drop(go);
    let started = starting
        .join()
        .expect("the start thread")
        .expect("the launch");
    assert!(
        matches!(duplicate, Ok(SpawnOutcome::Moot(None))),
        "{duplicate:?}"
    );
    assert!(
        matches!(answer, Err(PtyError::NotFound(_))),
        "a stop of a reserved launch answered for the earlier stop: {answer:?}"
    );
    assert_eq!(manager.agent_epoch(id), Some(started.epoch));
    stop(&manager, id);
}

/// A pending launch of `mode` whose profile switched to terminal mode while it waited, with a stale `Other` record: the open
///   starts with no connection and publishes under the entry's epoch — the record as the open's end leaves it.
fn no_link_open_over_a_stale_failure(mode: SpawnMode) -> Option<AgentFailureKind> {
    let dir = Scratch::new();
    fresh_script(&dir, None).write_to(&dir.path("script.json"));
    let k = key("test-adapter");
    let harness = AcpHarness::with_terminal(&dir, Some(k.clone()));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    let mut profile = profile(&dir, AgentOutputFormat::StreamJson);
    if mode == SpawnMode::Resume {
        profile.backend_session_id = Some(SessionId::parse(SID).unwrap());
    }
    let id = profile.id;
    // On the roster first — a resume request finds its stored handle there, or opens a new conversation.
    manager
        .profiles
        .upsert_preserving_hierarchy(profile.clone());
    let row = manager.activate_profile(&profile, mode).expect("preparing");
    assert_eq!(
        manager
            .pending_launches
            .lock()
            .entries
            .get(&id)
            .map(|e| e.mode),
        Some(mode)
    );
    manager
        .profiles
        .set_last_failure(id, None, Some(AgentFailureKind::Other), None);
    manager
        .profiles
        .try_update_with(id, |p| {
            p.command = AgentLaunch::harness(HARNESS, AgentOutputFormat::Terminal, vec![]);
        })
        .expect("the edit is saved");

    let (reached, go) = hold_at(&manager, &[PendingPoint::OpenEnded]);
    runtime.set(&k, Ok(adapter(&dir)));
    runtime.push();
    assert_eq!(
        reached.recv_timeout(GUARD),
        Ok(PendingPoint::OpenEnded),
        "{mode:?}: the open never ended"
    );
    assert_eq!(manager.agent_epoch(id), Some(row.epoch), "{mode:?}");
    let left = manager.agent_snapshot(id).unwrap().last_failure;
    drop(go);
    stop(&manager, id);
    left
}

/// ★A pending Fresh launch that starts with no connection clears a stale failure of any kind★ (ADR-0202) — as the ordinary no-link
///   Fresh start does: its start is its success.
#[test]
fn a_pending_fresh_launch_opening_without_a_link_clears_a_failure_of_another_kind() {
    assert_eq!(no_link_open_over_a_stale_failure(SpawnMode::Fresh), None);
}

/// ★A pending resume that starts with no connection leaves a failure of another kind★ (ADR-0202) — its success is the early-exit
///   window this open does not run, so only a runtime-preparation failure is cleared.
#[test]
fn a_pending_resume_opening_without_a_link_leaves_a_failure_of_another_kind() {
    assert_eq!(
        no_link_open_over_a_stale_failure(SpawnMode::Resume),
        Some(AgentFailureKind::Other)
    );
}

/// ★A launch entering its preparing phase after the shutdown began is refused★ — the shutdown's sweep of waiting entries already
///   ran, so an entry inserted after it would stand with no thread to serve it. No failure is recorded.
#[test]
fn a_launch_entering_after_the_shutdown_began_is_refused() {
    let dir = Scratch::new();
    let harness = AcpHarness::new(&dir, Some(key("test-adapter")));
    let runtime = Arc::new(ScriptedRuntime::default());
    let manager = preparing_manager(profiles_in(&dir), &harness, &runtime, Arc::new(NoopStatus));
    manager.shutdown_all();

    let profile = registered(&manager, profile(&dir, AgentOutputFormat::StreamJson));
    let err = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect_err("no entry after the shutdown began");
    assert!(err.to_string().contains("shutting down"), "{err}");
    assert!(manager.list_agents().is_empty());
    assert_eq!(
        manager.agent_snapshot(profile.id).unwrap().last_failure,
        None
    );
}

//! The manager's ACP branch against the fake ACP agent (`src/bin/fake_acp`): a test harness that serves its chat launches over
//!   ACP, real adapter processes, and doubles for the runtime port and the control channel. Every real-time limit is a hang guard
//!   ([`GUARD`]); a rule that must wait for the test waits on a gate file the test creates.
// ADR-0475

#[path = "../../../tests/support/fake_acp.rs"]
mod fake;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::testing::wait_until;
use serde_json::{json, Value};

use self::fake::*;
use crate::acp::{ChatLaunch, LaunchRoles};
use crate::backend::{AgentHarness, CallCtx, HarnessCallError, TransportShape};
use crate::harness_lookup::{HarnessHandle, HarnessListing, HarnessLookup, HarnessUnavailable};
use crate::launch::LaunchArtifacts;
use crate::manager::AgentManager;
use crate::persistence::FileProfileStore;
use crate::profile::{AgentLaunch, AgentOutputFormat, AgentProfile, ProfileRegistry, SpawnMode};
use crate::runtime::port::{AdapterRuntime, RuntimeListener};
use crate::runtime::snapshot::{EntryState, RuntimeKey};
use crate::runtime::store::AdapterLaunch;
use crate::session_id::SessionId;
use crate::session_tracker::{SessionTracker, TrackerConfig};
use crate::types::{
    AgentId, AgentInfo, AgentStatus, BackendCaps, CommandSpec, ControlChannel, ControlChannelNeeds,
    ControlEndpoint, InputOrigin, ModelCaps, NoopControlChannel, OutputEvent, OutputFrame,
    OutputPayload, OutputSink, ProvisionError, PtyError, SessionCaps, SinkError, SinkId,
    StatusSink,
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
            given: Mutex::new(Vec::new()),
        })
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
        _cwd: PathBuf,
        _env: Vec<(String, String)>,
        _control: Option<ControlEndpoint>,
        _artifacts: &LaunchArtifacts,
        _ctx: &CallCtx,
    ) -> Result<CommandSpec, HarnessCallError> {
        Err(HarnessCallError::Refused(
            "the test harness builds no terminal command".to_owned(),
        ))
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
    let profile = profile(&dir, AgentOutputFormat::StreamJson);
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

/// ★A runtime adapter that is not usable fails the launch at once with the store's state★, before anything of the launch is
///   made: no chat launch is built and no session stands (the waiting phase is not built yet).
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
            .activate_profile(&profile(&dir, mode), SpawnMode::Fresh)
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

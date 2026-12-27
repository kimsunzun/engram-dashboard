//! A manifest-only plugin harness serving chat over ACP, end to end through the daemon's parts: its `chat.command` is the
//!   daemon's copy of the fake ACP agent (`src/bin/fake_acp.rs`), and the manager launches it through the daemon's harness
//!   lookup (`DaemonHarnesses`, the plugin installed as the built-in one), runtime port and attach watch. The adapter's
//!   opaque session id is committed at the first turn, survives a daemon restart (a new manager over the same profile
//!   file) and reopens the conversation with `session/load`. Real time appears only as hang guards.
// ADR-0475
#![cfg(feature = "test-harness")]

#[path = "../../engram-dashboard-agent/tests/support/fake_acp.rs"]
mod fake_acp;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::persistence::FileProfileStore;
use engram_dashboard_agent::profile::{
    AgentLaunch, AgentOutputFormat, AgentProfile, ProfileRegistry, SpawnMode,
};
use engram_dashboard_agent::runtime::store::PREFETCH_OFF;
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
use engram_dashboard_agent::types::{
    AgentId, AgentInfo, AgentStatus, InputOrigin, NoopControlChannel, OutputEvent, OutputFrame,
    OutputPayload, OutputSink, SinkError, SinkId, StatusSink,
};
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_daemon::control::registry::ControlRegistry;
use engram_dashboard_daemon::harnesses::{DaemonBearers, DaemonHarnesses, RESERVED_IDS};
use engram_dashboard_daemon::runtime_wiring::DaemonRuntime;
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, PluginFolders, Trust, BUILTIN_PLUGIN_FOLDER,
};
use fake_acp::{
    capabilities, initialize_result, message_chunk, new_session_result, prompt_result, respond,
    update, Script,
};
use serde_json::{json, Value};

/// Hang guard for one awaited condition.
const GUARD: Duration = Duration::from_secs(30);

const HARNESS: &str = "acp-e2e";

/// The adapter's session id — not a UUID, as an ACP adapter may answer.
const SID: &str = "sess/opaque:1";

/// A folder of its own (the install and data folders, the script, the record, the profile file), removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("engram-acp-e2e-{}", uuid::Uuid::new_v4()));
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

struct NoopSink;

impl StatusSink for NoopSink {
    fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
    fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
}

#[derive(Default)]
struct Events(Mutex<Vec<OutputEvent>>);

impl Events {
    fn answered(&self) -> bool {
        let events = self.0.lock().unwrap();
        let text: String = events
            .iter()
            .filter_map(|event| match event {
                OutputEvent::TextDelta { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        text.contains("hi there")
            && events
                .iter()
                .any(|event| matches!(event, OutputEvent::TurnEnd { .. }))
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

/// The plugin, installed as the built-in one (the daemon refuses any other plugin until a trust act exists, ADR-0453):
///   manifest-only, its chat a native ACP command — the fake agent on `script`.
fn installed(dir: &Scratch, script: &Path) -> Arc<HarnessRegistry> {
    let fake = Path::new(env!("CARGO_BIN_EXE_engram-daemon-fake-acp"));
    let folder = dir
        .path("install")
        .join("plugins")
        .join(BUILTIN_PLUGIN_FOLDER);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("plugin.toml"),
        format!(
            "id = \"builtin-agent-harnesses\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"{HARNESS}\"\n\
             name = \"ACP e2e\"\n[agent_harnesses.chat]\ncommand = '{}'\nargs = ['{}']\n",
            fake.display(),
            script.display()
        ),
    )
    .unwrap();
    let registry = Arc::new(HarnessRegistry::scan_reserving(
        &PluginFolders {
            install: Some(dir.path("install").join("plugins")),
            data: dir.path("data").join("plugins"),
            data_root: dir.path("data"),
        },
        &RESERVED_IDS,
        Trust::BuiltinOnly,
    ));
    // As `run` does: the secret rule checks a chat command line against the live bearers, and refuses it with none wired.
    assert!(registry.set_live_bearers(Arc::new(DaemonBearers::new(
        Arc::new(ControlRegistry::new()),
        String::new(),
    ))));
    registry.load_modules(&HostEngine::new(None).expect("engine"));
    registry
}

/// The production manager's ACP ports: the daemon's harness lookup, a runtime port without a store, the control registry
///   as the attach watch.
/// The profile file under `dir`, read as a starting daemon reads it.
fn profiles_in(dir: &Scratch) -> Arc<ProfileRegistry> {
    Arc::new(ProfileRegistry::new(Arc::new(FileProfileStore::new(
        dir.path("profiles"),
    ))))
}

fn manager(profiles: Arc<ProfileRegistry>, registry: &Arc<HarnessRegistry>) -> AgentManager {
    let tracker = Arc::new(SessionTracker::new(
        TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    AgentManager::new_with_control(
        Arc::new(NoopSink),
        profiles,
        tracker,
        Arc::new(NoopControlChannel),
    )
    .with_harnesses(Arc::new(DaemonHarnesses(registry.clone())))
    .with_runtime(DaemonRuntime::without_store(PREFETCH_OFF))
    .with_attach_watch(Arc::new(ControlRegistry::new()))
}

fn sent(dir: &Scratch, method: &str) -> Vec<Value> {
    std::fs::read_to_string(dir.path("record.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["msg"].take())
        .filter(|message| message["method"] == method)
        .collect()
}

fn stop(manager: &AgentManager, id: AgentId) {
    manager.kill_agent(id).expect("stop");
    assert!(
        wait_until(GUARD, || manager.list_agents().iter().all(|a| a.id != id)),
        "the stopped session was never reaped"
    );
}

/// ★A manifest-only ACP harness runs in the daemon, and its opaque session id comes back after a restart★: the launch goes
///   over ACP through the daemon's lookup, a turn commits the adapter's non-UUID id to the profile file, and a new manager
///   over that file resumes it with `session/load`.
#[test]
fn a_manifest_only_acp_harness_runs_and_its_opaque_session_id_resumes_after_a_restart() {
    let dir = Scratch::new();
    let script = dir.path("script.json");
    let registry = installed(&dir, &script);
    Script::new()
        .on(
            "initialize",
            vec![respond(initialize_result(capabilities(
                true, false, false, false, false,
            )))],
        )
        .on("session/new", vec![respond(new_session_result(SID))])
        .on(
            "session/prompt",
            vec![
                update(message_chunk(json!("hi there"))),
                respond(prompt_result("end_turn", Some((3, 4)))),
            ],
        )
        .record(&dir.path("record.jsonl"))
        .write_to(&script);
    let profile = AgentProfile::new(
        "acp".into(),
        AgentLaunch::harness(HARNESS, AgentOutputFormat::StreamJson, vec![]),
        dir.0.clone(),
        vec![],
        true,
    );
    let id = profile.id;
    {
        let manager = manager(profiles_in(&dir), &registry);
        let profile = manager.try_create_agent(profile).expect("registered");
        manager
            .activate_profile(&profile, SpawnMode::Fresh)
            .expect("the fresh launch, once the link is ready");
        let events = Arc::new(Events::default());
        manager.subscribe(id, events.clone()).expect("subscribe");
        manager
            .write_stdin(id, b"hello", InputOrigin::User)
            .expect("the turn is taken");
        assert!(
            wait_until(GUARD, || events.answered()),
            "no answer to the turn"
        );
        assert_eq!(sent(&dir, "session/prompt").len(), 1);
        assert!(
            wait_until(GUARD, || manager
                .agent_backend_session_id(id)
                .is_some_and(|sid| sid.as_str() == SID)),
            "the adapter's session id never reached the profile"
        );
        stop(&manager, id);
    }

    // The restart: a new manager over the same profile file.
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
        .write_to(&script);
    let profiles = profiles_in(&dir);
    let stored = profiles.get(id).expect("the profile file holds the agent");
    assert_eq!(
        stored.backend_session_id,
        Some(SessionId::parse(SID).unwrap()),
        "the profile file kept the opaque id"
    );
    let manager = manager(profiles, &registry);
    let mode = manager
        .activation_mode(
            &stored,
            false,
            &engram_dashboard_agent::manager::launch_budget(),
        )
        .expect("the harness resolves");
    assert_eq!(
        mode,
        SpawnMode::Resume,
        "the stored session is not dropped for Fresh"
    );
    manager
        .activate_profile(&stored, mode)
        .expect("the resume reopens the stored session");
    let load = sent(&dir, "session/load");
    assert_eq!(load.len(), 1);
    assert_eq!(load[0]["params"]["sessionId"], SID);
    assert!(
        sent(&dir, "session/new").is_empty(),
        "the resume opened a new session"
    );
    stop(&manager, id);
    registry.shutdown();
}

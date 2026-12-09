//! `RoutedHarness` — a built-in harness whose two modes live in two places until the ACP chat lands: terminal mode is the
//! plugin harness, chat mode the native chat path the manifest's chat table names (`legacy`). One id, one place per
//! concern (ADR-0441): a method that takes the launch goes by its mode — the two mail axes included, which are per launch
//! (ADR-0475 decision 4), so the native chat path keeps its own file axis; every mode-independent answer — the control
//! channel and mail-use axes, the resume-failure classification, the session-id source, the settings view, the usage
//! probe — comes from the plugin. Taking the whole id down (chat included) when the built-in plugin is disabled or not loaded is the daemon
//! lookup's job (`DaemonHarnesses::get` answers by the plugin state); a chat handle resolved before a disable keeps running.
//!
//! The mode-independent answers equal the native chat path's for both built-in ids today (the manifest declares the same
//! control and mail axes; the guest reproduces the native goldens) — the spy test below and `tests/builtin.rs` pin them. The turn classifier and
//! the input wrapping are the chat path's: only that path's structured streams carry what they read (a terminal session
//! has no decoder, so a classifier sees no signal there).
// ADR-0436
// ADR-0441

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::backend::{
    AgentHarness, CallCtx, FirstTurnSink, HarnessCallError, InputEncoder, SessionIdSink,
    SettingsView, SpawnParts, TransportShape, TurnClassifier,
};
use engram_dashboard_agent::failure::AgentFailureKind;
use engram_dashboard_agent::launch::{LaunchArtifacts, LaunchFs, LaunchKit};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::session_tracker::SessionIdSource;
use engram_dashboard_agent::transport::{LinkSink, OutputDecoder};
use engram_dashboard_agent::types::{
    AgentId, BackendCaps, CommandSpec, ControlEndpoint, OutputEvent, PtyError,
};
use engram_dashboard_agent::usage::UsageProbe;
use uuid::Uuid;

use crate::harness::PluginHarness;

pub struct RoutedHarness {
    plugin: PluginHarness,
    chat: Arc<dyn AgentHarness>,
}

impl RoutedHarness {
    pub(crate) fn new(plugin: PluginHarness, chat: Arc<dyn AgentHarness>) -> Self {
        Self { plugin, chat }
    }

    /// The harness that serves `command`: chat mode → the native chat path; terminal mode, or a launch that is not a
    ///   harness launch (the plugin refuses it), → the plugin.
    // ★Terminal never goes to `chat`★ — the native chat path refuses a terminal launch since S52.3b (agent
    //   `backend::refuse_native_terminal`, ADR-0458), so routing one there fails the launch instead of running it.
    fn by_mode(&self, command: &AgentLaunch) -> &dyn AgentHarness {
        match command.mode() {
            Some(AgentOutputFormat::StreamJson) => self.chat.as_ref(),
            Some(AgentOutputFormat::Terminal) | None => &self.plugin,
        }
    }
}

impl AgentHarness for RoutedHarness {
    fn assigns_session_id(&self, command: &AgentLaunch) -> bool {
        self.by_mode(command).assigns_session_id(command)
    }

    fn can_resume_stored_session(&self, command: &AgentLaunch) -> bool {
        self.by_mode(command).can_resume_stored_session(command)
    }

    fn supports_control_channel(&self) -> bool {
        self.plugin.supports_control_channel()
    }

    fn accepts_mcp_config(&self, command: &AgentLaunch) -> bool {
        self.by_mode(command).accepts_mcp_config(command)
    }

    fn writes_mcp_config_file(&self, command: &AgentLaunch) -> bool {
        self.by_mode(command).writes_mcp_config_file(command)
    }

    fn materialize(
        &self,
        command: &AgentLaunch,
        kit: &LaunchKit,
        cwd: &Path,
        fs: &dyn LaunchFs,
        ctx: &CallCtx,
    ) -> Result<LaunchArtifacts, HarnessCallError> {
        self.by_mode(command)
            .materialize(command, kit, cwd, fs, ctx)
    }

    fn build_spec(
        &self,
        command: &AgentLaunch,
        mode: SpawnMode,
        session_id: Option<SessionId>,
        resume_session_id: Option<SessionId>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        control: Option<ControlEndpoint>,
        artifacts: &LaunchArtifacts,
        ctx: &CallCtx,
    ) -> Result<CommandSpec, HarnessCallError> {
        self.by_mode(command).build_spec(
            command,
            mode,
            session_id,
            resume_session_id,
            cwd,
            env,
            control,
            artifacts,
            ctx,
        )
    }

    fn precheck_control_endpoint(
        &self,
        command: &AgentLaunch,
        control: Option<&ControlEndpoint>,
        ctx: &CallCtx,
    ) -> Result<(), HarnessCallError> {
        self.by_mode(command)
            .precheck_control_endpoint(command, control, ctx)
    }

    fn capabilities(&self, command: &AgentLaunch) -> BackendCaps {
        self.by_mode(command).capabilities(command)
    }

    fn transport_shape(&self, command: &AgentLaunch) -> TransportShape {
        self.by_mode(command).transport_shape(command)
    }

    fn declares_link(&self, command: &AgentLaunch) -> bool {
        self.by_mode(command).declares_link(command)
    }

    fn open_spawn(
        &self,
        command: &AgentLaunch,
        spec: &CommandSpec,
        cols: u16,
        rows: u16,
        sid_sink: Option<SessionIdSink>,
        first_turn_sink: Option<FirstTurnSink>,
        resume_session_id: Option<SessionId>,
        link_sink: Option<LinkSink>,
        control: Option<&ControlEndpoint>,
        artifacts: &LaunchArtifacts,
    ) -> Result<SpawnParts, PtyError> {
        self.by_mode(command).open_spawn(
            command,
            spec,
            cols,
            rows,
            sid_sink,
            first_turn_sink,
            resume_session_id,
            link_sink,
            control,
            artifacts,
        )
    }

    fn turn_classifier(&self) -> TurnClassifier {
        self.chat.turn_classifier()
    }

    fn resume_failure_kind(
        &self,
        evidence: &str,
        ctx: &CallCtx,
    ) -> Result<Option<AgentFailureKind>, HarnessCallError> {
        self.plugin.resume_failure_kind(evidence, ctx)
    }

    fn reads_messages(&self) -> bool {
        self.plugin.reads_messages()
    }

    fn uses_mail(&self) -> bool {
        self.plugin.uses_mail()
    }

    fn input_encoder(&self, command: &AgentLaunch) -> InputEncoder {
        self.by_mode(command).input_encoder(command)
    }

    fn wrap_input_turn(&self, text: &str, msg_uuid: Uuid) -> Vec<u8> {
        self.chat.wrap_input_turn(text, msg_uuid)
    }

    fn input_echo_event(&self, text: &str, msg_uuid: Uuid) -> Option<OutputEvent> {
        self.chat.input_echo_event(text, msg_uuid)
    }

    fn output_decoder(&self, command: &AgentLaunch) -> Option<Box<dyn OutputDecoder>> {
        self.by_mode(command).output_decoder(command)
    }

    fn resume_transcript_events(
        &self,
        command: &AgentLaunch,
        cwd: &Path,
        session_id: &SessionId,
    ) -> Vec<OutputEvent> {
        self.by_mode(command)
            .resume_transcript_events(command, cwd, session_id)
    }

    fn session_id_source(
        &self,
        agent_id: AgentId,
        child_pid: u32,
        expected_sid: SessionId,
    ) -> Option<Box<dyn SessionIdSource>> {
        self.plugin
            .session_id_source(agent_id, child_pid, expected_sid)
    }

    fn settings_view(
        &self,
        ctx: &CallCtx,
    ) -> Result<Option<Arc<dyn SettingsView>>, HarnessCallError> {
        self.plugin.settings_view(ctx)
    }

    fn usage_probe(&self, ctx: &CallCtx) -> Result<Option<Arc<dyn UsageProbe>>, HarnessCallError> {
        self.plugin.usage_probe(ctx)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use engram_dashboard_agent::backend::{no_turn_signals, ShellBackend};
    use engram_dashboard_agent::launch::{LaunchPlan, StdLaunchFs};

    use super::*;
    use crate::registry::{HarnessRegistry, PluginFolders, Trust};

    /// A chat path that records every call it gets.
    #[derive(Default)]
    struct Spy(Mutex<Vec<&'static str>>);

    impl Spy {
        fn took(&self, call: &'static str) {
            self.0.lock().unwrap().push(call);
        }
        fn calls(&self) -> Vec<&'static str> {
            std::mem::take(&mut *self.0.lock().unwrap())
        }
    }

    impl AgentHarness for Spy {
        fn assigns_session_id(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn can_resume_stored_session(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn supports_control_channel(&self) -> bool {
            false
        }
        fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
            false
        }
        fn materialize(
            &self,
            _: &AgentLaunch,
            _: &LaunchKit,
            _: &Path,
            _: &dyn LaunchFs,
            _: &CallCtx,
        ) -> Result<LaunchArtifacts, HarnessCallError> {
            self.took("materialize");
            Ok(LaunchArtifacts::default())
        }
        fn build_spec(
            &self,
            _: &AgentLaunch,
            _: SpawnMode,
            _: Option<SessionId>,
            _: Option<SessionId>,
            _: PathBuf,
            _: Vec<(String, String)>,
            _: Option<ControlEndpoint>,
            _: &LaunchArtifacts,
            _: &CallCtx,
        ) -> Result<CommandSpec, HarnessCallError> {
            self.took("build_spec");
            Err(HarnessCallError::Refused("spy".into()))
        }
        fn precheck_control_endpoint(
            &self,
            _: &AgentLaunch,
            _: Option<&ControlEndpoint>,
            _: &CallCtx,
        ) -> Result<(), HarnessCallError> {
            self.took("precheck_control_endpoint");
            Ok(())
        }
        fn capabilities(&self, command: &AgentLaunch) -> BackendCaps {
            ShellBackend.capabilities(command)
        }
        fn open_spawn(
            &self,
            _: &AgentLaunch,
            _: &CommandSpec,
            _: u16,
            _: u16,
            _: Option<SessionIdSink>,
            _: Option<FirstTurnSink>,
            _: Option<SessionId>,
            _: Option<LinkSink>,
            _: Option<&ControlEndpoint>,
            _: &LaunchArtifacts,
        ) -> Result<SpawnParts, PtyError> {
            self.took("open_spawn");
            Err(PtyError::SpawnFailed("spy".into()))
        }
        fn turn_classifier(&self) -> TurnClassifier {
            self.took("turn_classifier");
            no_turn_signals
        }
        fn resume_failure_kind(
            &self,
            _: &str,
            _: &CallCtx,
        ) -> Result<Option<AgentFailureKind>, HarnessCallError> {
            self.took("resume_failure_kind");
            Ok(None)
        }
        fn wrap_input_turn(&self, _: &str, _: Uuid) -> Vec<u8> {
            self.took("wrap_input_turn");
            Vec::new()
        }
        fn input_echo_event(&self, _: &str, _: Uuid) -> Option<OutputEvent> {
            self.took("input_echo_event");
            None
        }
        fn resume_transcript_events(
            &self,
            _: &AgentLaunch,
            _: &Path,
            _: &SessionId,
        ) -> Vec<OutputEvent> {
            self.took("resume_transcript_events");
            Vec::new()
        }
        fn session_id_source(
            &self,
            _: AgentId,
            _: u32,
            _: SessionId,
        ) -> Option<Box<dyn SessionIdSource>> {
            self.took("session_id_source");
            None
        }
        fn settings_view(
            &self,
            _: &CallCtx,
        ) -> Result<Option<Arc<dyn SettingsView>>, HarnessCallError> {
            self.took("settings_view");
            Ok(None)
        }
        fn usage_probe(
            &self,
            _: &CallCtx,
        ) -> Result<Option<Arc<dyn UsageProbe>>, HarnessCallError> {
            self.took("usage_probe");
            Ok(None)
        }
    }

    fn empty_kit() -> LaunchKit {
        LaunchKit {
            plan: LaunchPlan {
                backend: "h".into(),
                instructions: Vec::new(),
                skills: Vec::new(),
                raw_settings: Vec::new(),
                hooks: Vec::new(),
                include_priming: false,
                notices: Vec::new(),
                real: false,
                folders: Vec::new(),
                extra_skill_roots: Vec::new(),
                stamp: None,
            },
            volatile_dir: None,
            instructions_file: None,
            skills: Vec::new(),
            instructions_hash: None,
            last_applied_instructions_hash: None,
        }
    }

    /// The launch-shaped calls of every mode, then the mode-independent ones, against `routed`.
    fn launch_calls(routed: &RoutedHarness, command: &AgentLaunch, cwd: &Path) {
        let ctx = CallCtx::capped();
        let _ = routed.materialize(command, &empty_kit(), cwd, &StdLaunchFs, &ctx);
        let _ = routed.build_spec(
            command,
            SpawnMode::Fresh,
            None,
            None,
            cwd.to_path_buf(),
            Vec::new(),
            None,
            &LaunchArtifacts::default(),
            &ctx,
        );
        let _ = routed.precheck_control_endpoint(command, None, &ctx);
        // A folder that does not exist: a spawn that reaches the plugin fails before any process runs.
        let spec = CommandSpec {
            program: "C6F-no-such-program".into(),
            args: Vec::new(),
            console_line: None,
            env: Vec::new(),
            cwd: cwd.join("C6F-missing"),
            env_remove: Vec::new(),
        };
        let _ = routed.open_spawn(
            command,
            &spec,
            80,
            24,
            None,
            None,
            None,
            None,
            None,
            &LaunchArtifacts::default(),
        );
        let _ = routed.resume_transcript_events(command, cwd, &SessionId::from(Uuid::nil()));
    }

    /// Every launch-shaped call goes by the launch's mode — terminal to the plugin, chat to the chat path; the turn
    /// classifier and the input wrapping are the chat path's in any mode; the session-id source, the usage probe, the
    /// resume classification and the settings view are the plugin's even for a chat launch (ADR-0441).
    // ADR-0441
    #[test]
    fn each_call_reaches_the_side_that_serves_it() {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let root = std::env::temp_dir().join(format!(
            "engram-routed-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let plugin_dir = root.join("data").join("plugins").join("p");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"h\"\nname = \"H\"\ncli = \"C6F-no-such-cli\"\n[agent_harnesses.terminal]\nargs = []\n",
        )
        .unwrap();
        let registry = HarnessRegistry::scan(
            &PluginFolders {
                install: None,
                data: root.join("data").join("plugins"),
                data_root: root.join("data"),
            },
            Trust::All,
        );
        let spy = Arc::new(Spy::default());
        let routed = RoutedHarness::new(registry.get("h").expect("admitted"), spy.clone());
        let cwd = root.clone();

        launch_calls(
            &routed,
            &AgentLaunch::harness("h", AgentOutputFormat::Terminal, Vec::new()),
            &cwd,
        );
        assert_eq!(
            spy.calls(),
            Vec::<&str>::new(),
            "a terminal launch reached the chat path"
        );
        launch_calls(
            &routed,
            &AgentLaunch::harness("h", AgentOutputFormat::StreamJson, Vec::new()),
            &cwd,
        );
        assert_eq!(
            spy.calls(),
            [
                "materialize",
                "build_spec",
                "precheck_control_endpoint",
                "open_spawn",
                "resume_transcript_events"
            ]
        );

        let _ = routed.turn_classifier();
        let _ = routed.wrap_input_turn("hi", Uuid::nil());
        let _ = routed.input_echo_event("hi", Uuid::nil());
        assert_eq!(
            spy.calls(),
            ["turn_classifier", "wrap_input_turn", "input_echo_event"]
        );

        let ctx = CallCtx::capped();
        let _ = routed.session_id_source(AgentId::new_v4(), 1, SessionId::from(Uuid::nil()));
        let _ = routed.usage_probe(&ctx);
        let _ = routed.resume_failure_kind("evidence", &ctx);
        let _ = routed.settings_view(&ctx);
        assert_eq!(
            spy.calls(),
            Vec::<&str>::new(),
            "a plugin answer came from the chat path"
        );

        drop(routed);
        drop(registry);
        let _ = std::fs::remove_dir_all(&root);
    }
}

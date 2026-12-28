//! The adapter between the agent crate's `AgentHarness` and a plugin guest, against the `adapter` test plugin (built by
//! `node scripts/build-plugins.mjs`): manifest defaults for a harness the guest does not override, the guest's fs-ops
//! applied through the confined `LaunchFs`, the per-launch placeholders substituted after `terminal-launch`, the secret
//! rule's refusals, the settings view with a full-size folder listing, and the usage probe run by the host.
//! Tests against the built-in plugin's real module live with that module.
// ADR-0438
// ADR-0439
// ADR-0441

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_agent::acp::{
    ChatDeclarations, FirstTurnEvidence, InputTokens, RequestPermissionRequest, UsageCost,
};
use engram_dashboard_agent::backend::settings_check::{
    FolderEntry, InstructionLoad, NativePlaces, UnsureWhy,
};
use engram_dashboard_agent::backend::{
    self, AgentHarness, CallCtx, HarnessCallError, TransportShape,
};
use engram_dashboard_agent::failure::AgentFailureKind;
use engram_dashboard_agent::launch::{
    LaunchArtifacts, LaunchKit, LaunchPlan, SkillRef, StdLaunchFs,
};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;
use engram_dashboard_agent::runtime::store::AdapterLaunch;
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::types::{ControlEndpoint, ToolGrant};
use engram_dashboard_agent::usage::{
    ExitInfo, ProbeChild, ProbeCommand, ProbeEnv, ProbeError, ProbeSpawner, UsageProbe, UsageSource,
};
use engram_dashboard_platform::fs::same_path;
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, LiveBearers, PluginFolders, PluginHarness, PluginState,
    FOLDER_LISTING_CAP_BYTES, FOLDER_LISTING_PARTIAL, FUEL_PER_CALL,
};
use uuid::Uuid;

/// A fresh folder for one test's layout; [`Loaded`] removes it with everything a test put under it.
fn temp_root() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "engram-plugin-adapter-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The live bearer tokens a test registers.
#[derive(Default)]
struct Live(Mutex<Vec<String>>);

impl Live {
    fn token(&self) -> String {
        let token = format!("tok-{}", Uuid::new_v4().simple());
        self.0.lock().unwrap().push(token.clone());
        token
    }
}

impl LiveBearers for Live {
    fn appears_in(&self, text: &str) -> bool {
        self.0
            .lock()
            .unwrap()
            .iter()
            .any(|token| text.contains(token.as_str()))
    }
}

/// The `adapter` plugin loaded in a fresh install folder; `live` = the bearer source handed to the registry, if any.
struct Loaded {
    registry: HarnessRegistry,
    root: PathBuf,
}

impl Loaded {
    fn new(live: Option<Arc<Live>>) -> Self {
        let root = temp_root();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/plugins/adapter");
        let to = root.join("install/plugins/adapter");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(source.join("plugin.toml"), to.join("plugin.toml")).unwrap();
        let wasm = source.join("plugin.wasm");
        assert!(
            wasm.is_file(),
            "{} is missing — run: node scripts/build-plugins.mjs",
            wasm.display()
        );
        std::fs::copy(&wasm, to.join("plugin.wasm")).unwrap();
        let folders = PluginFolders {
            install: Some(root.join("install/plugins")),
            data: root.join("data/plugins"),
            data_root: root.join("data"),
        };
        std::fs::create_dir_all(&folders.data_root).unwrap();
        let registry = HarnessRegistry::scan(&folders, engram_dashboard_plugin_host::Trust::All);
        if let Some(live) = live {
            assert!(registry.set_live_bearers(live));
        }
        registry.load_modules(&HostEngine::new(None).expect("engine"));
        Self { registry, root }
    }

    /// A fresh folder under this layout.
    fn dir(&self, label: &str) -> PathBuf {
        let dir = self.root.join("t").join(label);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A directly executable program under the name `stem` in a folder of its own (a copy of this test binary).
    fn program(&self, stem: &str) -> PathBuf {
        let path = self
            .dir("bin")
            .join(format!("{stem}{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
        path
    }

    fn harness(&self, id: &str) -> PluginHarness {
        let harness = self.registry.get(id).expect("listed");
        assert_eq!(harness.state(), PluginState::Ready, "{id}");
        harness
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn ctx() -> CallCtx {
    CallCtx::until(Instant::now() + Duration::from_secs(20))
}

fn terminal(harness: &str, extra_args: &[&str]) -> AgentLaunch {
    AgentLaunch::harness(
        harness,
        AgentOutputFormat::Terminal,
        extra_args.iter().map(|a| (*a).to_owned()).collect(),
    )
}

fn kit(volatile: Option<PathBuf>) -> LaunchKit {
    LaunchKit {
        plan: LaunchPlan {
            backend: "full".into(),
            instructions: Vec::new(),
            skills: Vec::new(),
            raw_settings: Vec::new(),
            hooks: Vec::new(),
            include_priming: true,
            notices: Vec::new(),
            real: true,
            folders: vec![PathBuf::from("D:/rules")],
            extra_skill_roots: Vec::new(),
            stamp: None,
        },
        volatile_dir: volatile,
        instructions_file: None,
        skills: Vec::new(),
        instructions_hash: None,
        last_applied_instructions_hash: None,
    }
}

fn endpoint(token: &str) -> ControlEndpoint {
    ControlEndpoint {
        agent_id: Uuid::new_v4(),
        epoch: 3,
        url: "http://127.0.0.1:4000/mcp".into(),
        token: token.to_owned(),
        config_path: Some(PathBuf::from("D:/data/mcp/a.json")),
        send_exe: None,
        mail_allowed: false,
        grants: vec![ToolGrant::Mcp {
            server: "engram".into(),
            tool: "eg_send".into(),
        }],
    }
}

fn env_value<'a>(env: &'a [(String, String)], name: &str) -> Option<&'a str> {
    env.iter()
        .rev()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn unavailable<T: std::fmt::Debug>(result: Result<T, HarnessCallError>) -> String {
    match result {
        Err(HarnessCallError::Unavailable(reason)) => reason,
        other => panic!("expected Unavailable, got {other:?}"),
    }
}

// ── manifest defaults ──────────────────────────────────────────────────────────────

#[test]
fn a_harness_the_guest_does_not_override_answers_from_its_manifest() {
    let loaded = Loaded::new(None);
    let bare = loaded.harness("bare");
    let command = terminal("bare", &["--extra"]);
    assert!(
        !bare.assigns_session_id(&command),
        "no {{sid}} in new_session_args"
    );
    assert!(
        bare.can_resume_stored_session(&command),
        "resume_args present"
    );
    assert!(
        !bare.supports_control_channel()
            && !bare.accepts_mcp_config(&command)
            && !bare.writes_mcp_config_file(&command)
    );
    assert!(bare.reads_messages() && !bare.uses_mail());

    // No guest call is made, so no bearer source is needed.
    let volatile = loaded.dir("bare-volatile");
    let artifacts = backend::materialize(
        &bare,
        &command,
        &kit(Some(volatile.clone())),
        &volatile,
        &StdLaunchFs,
        &ctx(),
    )
    .expect("default materialize");
    assert_eq!(
        artifacts,
        LaunchArtifacts {
            real: true,
            ..LaunchArtifacts::default()
        }
    );
    assert_eq!(
        std::fs::read_dir(&volatile).unwrap().count(),
        0,
        "the default writes nothing"
    );

    let program = loaded.program("adapter-bare-cli");
    let path = program.parent().unwrap().to_string_lossy().into_owned();
    let sid = Uuid::new_v4();
    let cwd = loaded.dir("bare-cwd");
    let spec = bare
        .build_spec(
            &command,
            SpawnMode::Resume,
            None,
            Some(SessionId::from(sid)),
            cwd.clone(),
            vec![("PATH".into(), path)],
            None,
            &artifacts,
            &ctx(),
        )
        .expect("default spec");
    assert!(
        same_path(Path::new(&spec.program), &program),
        "{}",
        spec.program
    );
    assert_eq!(
        spec.args,
        ["--quiet", "--resume", &sid.to_string(), "--extra"]
    );
    assert_eq!(spec.console_line, None);
    assert_eq!(spec.cwd, cwd);

    assert_eq!(
        AgentHarness::resume_failure_kind(&bare, "gone", &ctx()),
        Ok(None)
    );
    assert!(bare.usage_probe(&ctx()).unwrap().is_none());
    assert!(bare
        .session_id_source(Uuid::new_v4(), 1, SessionId::from(Uuid::new_v4()))
        .is_none());
    let view = bare.settings_view(&ctx()).unwrap().expect("a view");
    assert_eq!(view.backend(), "bare");
    let loads = view.loads(AgentOutputFormat::Terminal, &ctx()).unwrap();
    assert_eq!(loads.instructions, InstructionLoad::BuiltinPrimingOnly);
    assert!(!loads.skills && !loads.hooks);
    assert_eq!(
        view.notice_codes(AgentOutputFormat::Terminal, &ctx())
            .unwrap(),
        Default::default()
    );
}

#[test]
fn an_overriding_harness_still_takes_the_manifest_default_for_an_export_it_does_not_list() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let view = full.settings_view(&ctx()).unwrap().expect("a view");
    // The guest answers skills: true / accepts no name — but lists neither export, so the defaults stand.
    assert!(
        !view
            .loads(AgentOutputFormat::Terminal, &ctx())
            .unwrap()
            .skills
    );
    assert!(view
        .accepts_skill_name("x", AgentOutputFormat::Terminal, &ctx())
        .unwrap());
    let codes = view
        .notice_codes(AgentOutputFormat::Terminal, &ctx())
        .unwrap();
    assert_eq!(
        (codes.omitted, codes.same_name),
        (Some("adapter-omitted"), Some("adapter-same-name"))
    );
    assert!(full.assigns_session_id(&terminal("full", &[])));
    assert!(
        full.supports_control_channel()
            && full.writes_mcp_config_file(&terminal("full", &[]))
            && full.uses_mail()
    );
}

// ── materialize ────────────────────────────────────────────────────────────────────

#[test]
fn materialize_applies_the_guest_fs_ops_inside_the_launch_folder_and_returns_its_artifacts() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let volatile = loaded.dir("volatile");
    let skill = loaded.dir("skill");
    let instructions = loaded.dir("instructions").join("merged.md");
    std::fs::write(&instructions, "be brief").unwrap();
    let mut kit = kit(Some(volatile.clone()));
    kit.instructions_file = Some(instructions);
    kit.skills = vec![SkillRef {
        name: "review".into(),
        dir: skill.clone(),
    }];
    let cwd = PathBuf::from("D:/work");
    let artifacts = backend::materialize(
        &full,
        &terminal("full", &[]),
        &kit,
        &cwd,
        &StdLaunchFs,
        &ctx(),
    )
    .expect("placed");
    let written = std::fs::read_to_string(volatile.join("settings.json")).unwrap();
    assert_eq!(
        written,
        format!("cwd={} instructions=be brief", cwd.display())
    );
    assert!(
        volatile.join("engram/skills/review").exists(),
        "the link op ran"
    );
    assert_eq!(
        artifacts.env,
        [("FROM_MATERIALIZE".to_owned(), "1".to_owned())]
    );
    assert_eq!(
        artifacts.hook_config,
        Some(serde_json::json!({"hooks": {}}))
    );
    assert_eq!(artifacts.add_dirs, [PathBuf::from("D:/rules")]);
    assert_eq!(artifacts.instructions_text.as_deref(), Some("be brief"));
    assert!(artifacts.real);
}

#[test]
fn a_guest_fs_op_outside_the_launch_folder_fails_the_launch_and_writes_nothing() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let volatile = loaded.dir("escape").join("launch");
    std::fs::create_dir_all(&volatile).unwrap();
    let result = backend::materialize(
        &full,
        &terminal("full", &["--escape"]),
        &kit(Some(volatile.clone())),
        Path::new("D:/work"),
        &StdLaunchFs,
        &ctx(),
    );
    assert!(
        matches!(result, Err(HarnessCallError::Refused(_))),
        "{result:?}"
    );
    assert!(!volatile.parent().unwrap().join("outside.json").exists());
}

#[test]
fn a_guest_link_to_a_folder_that_is_not_a_kit_skill_fails_the_launch() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let volatile = loaded.dir("link-outside");
    let cwd = loaded.dir("link-outside-cwd");
    let result = backend::materialize(
        &full,
        &terminal("full", &["--link-outside"]),
        &kit(Some(volatile.clone())),
        &cwd,
        &StdLaunchFs,
        &ctx(),
    );
    assert!(
        matches!(&result, Err(HarnessCallError::Refused(r)) if r.contains("not a skill folder")),
        "{result:?}"
    );
    assert!(!volatile.join("engram/skills/outside").exists());
}

#[test]
fn a_write_through_a_linked_skill_or_a_bad_op_after_good_ones_fails_before_anything_is_written() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let skill = loaded.dir("through-skill");
    for (label, extra) in [
        ("through", "--write-through-link"),
        ("valid-then-escape", "--valid-then-escape"),
    ] {
        let volatile = loaded.dir(label).join("launch");
        std::fs::create_dir_all(&volatile).unwrap();
        let mut kit = kit(Some(volatile.clone()));
        kit.skills = vec![SkillRef {
            name: "review".into(),
            dir: skill.clone(),
        }];
        let result = backend::materialize(
            &full,
            &terminal("full", &[extra]),
            &kit,
            Path::new("D:/work"),
            &StdLaunchFs,
            &ctx(),
        );
        assert!(
            matches!(result, Err(HarnessCallError::Refused(_))),
            "{label}: {result:?}"
        );
        assert_eq!(
            std::fs::read_dir(&volatile).unwrap().count(),
            0,
            "{label}: nothing was written or linked"
        );
        assert!(!volatile.parent().unwrap().join("outside.json").exists());
    }
    assert_eq!(
        std::fs::read_dir(&skill).unwrap().count(),
        0,
        "nothing was written into the skill folder"
    );
}

#[test]
fn a_guest_err_is_the_harness_refusal_and_chat_is_refused_typed() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let volatile = loaded.dir("refuse");
    let refused = backend::materialize(
        &full,
        &terminal("full", &["--refuse"]),
        &kit(Some(volatile.clone())),
        &volatile,
        &StdLaunchFs,
        &ctx(),
    );
    assert_eq!(
        refused,
        Err(HarnessCallError::Refused("refused by the guest".into()))
    );
    let chat = AgentLaunch::harness("full", AgentOutputFormat::StreamJson, Vec::new());
    let spec = full.build_spec(
        &chat,
        SpawnMode::Fresh,
        None,
        None,
        volatile.clone(),
        Vec::new(),
        None,
        &LaunchArtifacts::default(),
        &ctx(),
    );
    assert!(
        matches!(&spec, Err(HarnessCallError::Refused(r)) if r.contains("chat mode")),
        "{spec:?}"
    );
    assert!(full.precheck_control_endpoint(&chat, None, &ctx()).is_err());
}

// ── terminal-launch ────────────────────────────────────────────────────────────────

#[test]
fn terminal_launch_gets_placeholders_and_the_host_substitutes_them_and_adds_the_control_env() {
    let live = Arc::new(Live::default());
    let token = live.token();
    // A live bearer as a profile `ENGRAM_*` value: had the guest been sent it, the secret check would refuse the call.
    let profile_secret = live.token();
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let program = loaded.program("adapter-full-program");
    let sid = Uuid::new_v4();
    let cwd = loaded.dir("launch-cwd");
    let artifacts = LaunchArtifacts {
        real: true,
        args: vec!["--settings".into(), "D:/launch/settings.json".into()],
        ..LaunchArtifacts::default()
    };
    let spec = full
        .build_spec(
            &terminal("full", &["--extra"]),
            SpawnMode::Fresh,
            Some(SessionId::from(sid)),
            None,
            cwd.clone(),
            vec![
                (
                    "ADAPTER_PROGRAM".into(),
                    program.to_string_lossy().into_owned(),
                ),
                ("ENGRAM_FROM_PROFILE".into(), profile_secret.clone()),
            ],
            Some(endpoint(&token)),
            &artifacts,
            &ctx(),
        )
        .expect("spec");
    assert!(
        same_path(Path::new(&spec.program), &program),
        "{}",
        spec.program
    );
    assert_eq!(
        spec.args,
        [
            format!("--bearer={token}"),
            "--settings".into(),
            "D:/launch/settings.json".into(),
            "--extra".into()
        ]
    );
    assert_eq!(
        env_value(&spec.env, "TOKEN_VAR"),
        Some("ENGRAM_TOKEN"),
        "the variable-name placeholder"
    );
    assert_eq!(
        env_value(&spec.env, "ENGRAM_TOKEN"),
        Some(token.as_str()),
        "the host's control env"
    );
    assert_eq!(
        env_value(&spec.env, "ENGRAM_CONTROL_URL"),
        Some("http://127.0.0.1:4000")
    );
    assert_eq!(
        env_value(&spec.env, "MCP_CONFIG"),
        Some("D:/data/mcp/a.json")
    );
    assert_eq!(
        env_value(&spec.env, "SESSION"),
        Some(format!("assigned:{sid}").as_str())
    );
    assert_eq!(
        env_value(&spec.env, "ENGRAM_FROM_PROFILE"),
        Some(profile_secret.as_str()),
        "a profile ENGRAM_* entry never reaches the guest (the call passed the secret check) but reaches the child"
    );
    assert_eq!(
        spec.env
            .iter()
            .filter(|(name, _)| name == "ENGRAM_FROM_PROFILE")
            .count(),
        1
    );
    assert_eq!(spec.cwd, cwd);

    let resumed = full
        .build_spec(
            &terminal("full", &[]),
            SpawnMode::Resume,
            Some(SessionId::from(sid)),
            None,
            cwd,
            vec![(
                "ADAPTER_PROGRAM".into(),
                program.to_string_lossy().into_owned(),
            )],
            None,
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .expect("spec");
    assert_eq!(
        env_value(&resumed.env, "SESSION"),
        Some(format!("resume:{sid}").as_str())
    );
    assert!(
        resumed.args.iter().all(|a| !a.starts_with("--bearer")),
        "no channel, no placeholder"
    );
}

#[test]
fn engram_names_the_guest_sets_in_its_launch_env_are_dropped_before_the_host_adds_its_own() {
    let live = Arc::new(Live::default());
    let token = live.token();
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let program = loaded.program("adapter-engram-env-program");
    let spec = full
        .build_spec(
            &terminal("full", &["--engram-env"]),
            SpawnMode::Fresh,
            None,
            None,
            loaded.dir("engram-env-cwd"),
            vec![(
                "ADAPTER_PROGRAM".into(),
                program.to_string_lossy().into_owned(),
            )],
            Some(endpoint(&token)),
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .expect("spec");
    let control_urls: Vec<_> = spec
        .env
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("ENGRAM_CONTROL_URL"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(control_urls, ["http://127.0.0.1:4000"], "only the host's");
    assert!(
        spec.env.iter().all(|(k, _)| k != "engram_forged"),
        "{:?}",
        spec.env
    );
}

/// A script shim starts through a `cmd.exe` console line, whose check refuses an argument holding an unquoted `&`: the
///   check runs while the argument holds the placeholder, so its refusal never carries the token.
#[cfg(windows)]
#[test]
fn a_shim_launch_refusing_a_token_bearing_argument_never_names_the_token() {
    let live = Arc::new(Live::default());
    let token = live.token();
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let shim = loaded.dir("shim").join("adapter-shim.cmd");
    std::fs::write(&shim, "@echo off\r\n").unwrap();
    let cwd = loaded.dir("shim-cwd");
    let launch = |extra: &[&str]| {
        full.build_spec(
            &terminal("full", extra),
            SpawnMode::Fresh,
            None,
            None,
            cwd.clone(),
            vec![(
                "ADAPTER_PROGRAM".into(),
                shim.to_string_lossy().into_owned(),
            )],
            Some(endpoint(&token)),
            &LaunchArtifacts::default(),
            &ctx(),
        )
    };
    match launch(&["--bearer-amp"]) {
        Err(HarnessCallError::Refused(reason)) => {
            assert!(!reason.contains(&token), "{reason}");
            assert!(
                reason.contains("mcp_token"),
                "the refusal names the placeholder: {reason}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
    let spec = launch(&[]).expect("a console line");
    let line = spec.console_line.expect("a shim starts through cmd.exe");
    assert!(line.contains(&format!("--bearer={token}")), "{line}");
    assert!(!line.contains("mcp_token"), "{line}");
    // A line over cmd.exe's 8191 limit is refused by the host, naming lengths only.
    let long = "a".repeat(8_000);
    match launch(&[long.as_str()]) {
        Err(HarnessCallError::Refused(reason)) => {
            assert!(
                reason.contains("8191") && !reason.contains(&token),
                "{reason}"
            );
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// A nil resume id: a held-file harness (it discovers its own id) launches fresh, as the native held-file harness does; a
///   pid-json harness gets the id unchanged, so its guest refuses it as the native one does.
#[test]
fn a_nil_resume_id_is_fresh_only_for_a_held_file_harness() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let program = loaded.program("adapter-nil-resume-program");
    let session = |id: &str| {
        let harness = loaded.harness(id);
        let spec = harness
            .build_spec(
                &terminal(id, &[]),
                SpawnMode::Resume,
                None,
                Some(SessionId::from(Uuid::nil())),
                loaded.dir("nil-resume-cwd"),
                vec![(
                    "ADAPTER_PROGRAM".into(),
                    program.to_string_lossy().into_owned(),
                )],
                None,
                &LaunchArtifacts::default(),
                &ctx(),
            )
            .expect("spec");
        env_value(&spec.env, "SESSION").map(str::to_owned)
    };
    assert_eq!(session("held").as_deref(), Some("fresh"));
    assert_eq!(session("full"), Some(format!("resume:{}", Uuid::nil())));
}

// ── secret rule ────────────────────────────────────────────────────────────────────

#[test]
fn without_a_bearer_source_a_guest_launch_call_is_refused() {
    let loaded = Loaded::new(None);
    let full = loaded.harness("full");
    let volatile = loaded.dir("no-source");
    let reason = unavailable(backend::materialize(
        &full,
        &terminal("full", &[]),
        &kit(Some(volatile.clone())),
        &volatile,
        &StdLaunchFs,
        &ctx(),
    ));
    assert!(reason.contains("secret rule"), "{reason}");
    assert!(
        !volatile.join("settings.json").exists(),
        "the guest was not called"
    );
}

#[test]
fn a_live_token_in_any_guest_bound_launch_string_refuses_the_call_without_naming_it() {
    let live = Arc::new(Live::default());
    let token = live.token();
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");

    // In the kit (the merged instructions text).
    let volatile = loaded.dir("secret-kit");
    let instructions = volatile.join("instructions.md");
    std::fs::write(&instructions, format!("paste: {token}")).unwrap();
    let mut leaky_kit = kit(Some(volatile.clone()));
    leaky_kit.instructions_file = Some(instructions);
    let reason = unavailable(backend::materialize(
        &full,
        &terminal("full", &[]),
        &leaky_kit,
        &volatile,
        &StdLaunchFs,
        &ctx(),
    ));
    assert!(!reason.contains(&token), "{reason}");
    assert!(
        !volatile.join("settings.json").exists(),
        "the guest was not called"
    );

    let launch = |env: Vec<(String, String)>, artifacts: &LaunchArtifacts, extra: &[&str]| {
        full.build_spec(
            &terminal("full", extra),
            SpawnMode::Fresh,
            None,
            None,
            PathBuf::from("D:/work"),
            env,
            Some(endpoint(&token)),
            artifacts,
            &ctx(),
        )
    };
    // In the profile env, in the artifacts, in the pass-through args.
    unavailable(launch(
        vec![("LEAK".into(), token.clone())],
        &LaunchArtifacts::default(),
        &[],
    ));
    let leaky_artifacts = LaunchArtifacts {
        args: vec![token.clone()],
        ..LaunchArtifacts::default()
    };
    unavailable(launch(Vec::new(), &leaky_artifacts, &[]));
    unavailable(launch(Vec::new(), &LaunchArtifacts::default(), &[&token]));
}

#[test]
fn a_live_token_in_a_settings_input_refuses_and_an_env_import_withholds_it() {
    let live = Arc::new(Live::default());
    let token = live.token();
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let view = full.settings_view(&ctx()).unwrap().unwrap();
    let entries = [FolderEntry::File(PathBuf::from("a.md"))];
    let leaky = |_: &Path| Ok(format!("token {token}"));
    unavailable(view.folder_load_set(
        &entries,
        &leaky,
        &NoParser,
        AgentOutputFormat::Terminal,
        &ctx(),
    ));

    let secret_var = format!("ADAPTER_SECRET_{}", Uuid::new_v4().simple());
    let plain_var = format!("ADAPTER_PLAIN_{}", Uuid::new_v4().simple());
    std::env::set_var(&secret_var, format!("x{token}x"));
    std::env::set_var(&plain_var, "visible");
    let seen = |name: &str| {
        view.working_folder_blocks(
            &Path::new("D:/work").join(name),
            AgentOutputFormat::Terminal,
            &ctx(),
        )
        .unwrap()
        .expect("the guest answers")
        .code
    };
    assert_eq!(
        seen(&secret_var),
        "unset",
        "a value holding a live token is withheld"
    );
    assert_eq!(seen(&plain_var), "seen:visible");
    std::env::remove_var(&secret_var);
    std::env::remove_var(&plain_var);
}

// ── resume-failure-kind ────────────────────────────────────────────────────────────

#[test]
fn a_resume_failure_word_maps_to_its_kind_and_an_unknown_word_to_other() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let kind = |evidence: &str| AgentHarness::resume_failure_kind(&full, evidence, &ctx()).unwrap();
    assert_eq!(
        kind("session gone"),
        Some(AgentFailureKind::NoConversationToResume)
    );
    assert_eq!(kind("odd text"), Some(AgentFailureKind::Other));
    assert_eq!(kind("fine"), None);
}

// ── settings: the full-size folder listing ─────────────────────────────────────────

struct NoParser;

impl engram_dashboard_agent::backend::settings_check::FrontMatterParser for NoParser {
    fn paths(
        &self,
        _: &str,
    ) -> Result<
        engram_dashboard_agent::backend::settings_check::PathsFrontMatter,
        engram_dashboard_agent::backend::settings_check::FrontMatterError,
    > {
        unreachable!("the guest parses front matter itself")
    }
    fn subagent(
        &self,
        _: &str,
    ) -> Result<
        engram_dashboard_agent::backend::settings_check::SubagentFrontMatter,
        engram_dashboard_agent::backend::settings_check::FrontMatterError,
    > {
        unreachable!("the guest parses front matter itself")
    }
    fn skill(
        &self,
        _: &str,
    ) -> Result<
        engram_dashboard_agent::backend::settings_check::SkillFrontMatter,
        engram_dashboard_agent::backend::settings_check::FrontMatterError,
    > {
        unreachable!("the guest parses front matter itself")
    }
    fn is_yaml_value(&self, _: &str) -> bool {
        unreachable!("the guest parses front matter itself")
    }
}

#[test]
fn a_settings_call_with_a_full_size_listing_finishes_far_under_the_call_cap() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let view = full.settings_view(&ctx()).unwrap().unwrap();
    // About 4 MiB of entries, then twelve 1 MiB texts: some fit, the rest are named.
    let long = "d/".repeat(2_000);
    let links =
        |n: usize| (0..n).map(|i| FolderEntry::UnenteredLink(PathBuf::from(format!("{long}{i}"))));
    let mut entries: Vec<FolderEntry> = (0..12)
        .map(|i| FolderEntry::File(PathBuf::from(format!("rules/r{i}.md"))))
        .collect();
    entries.extend(links(1_000));
    let text = "r".repeat(1024 * 1024);
    let read = |_: &Path| Ok(text.clone());
    let started = Instant::now();
    let set = view
        .folder_load_set(
            &entries,
            &read,
            &NoParser,
            AgentOutputFormat::Terminal,
            &ctx(),
        )
        .expect("answered");
    let took = started.elapsed();
    assert!(
        took < Duration::from_millis(2_500),
        "took {took:?} of the 5 s cap"
    );
    let fuel = full.last_fuel_used();
    assert!(
        fuel > 0 && fuel < FUEL_PER_CALL / 2,
        "used {fuel} of {FUEL_PER_CALL} fuel"
    );
    let total: usize = set.skill_names[0].name.parse().unwrap();
    assert!(
        total <= FOLDER_LISTING_CAP_BYTES,
        "the guest received {total} bytes"
    );
    assert!(
        total > FOLDER_LISTING_CAP_BYTES / 2,
        "the listing was filled: {total} bytes"
    );
    assert!(!set.loads.is_empty(), "texts that fit were passed");
    let partial = UnsureWhy::Unreadable(FOLDER_LISTING_PARTIAL.to_owned());
    assert!(
        set.unsure
            .iter()
            .any(|u| u.why == partial && u.path.starts_with("rules")),
        "a file whose text did not fit is named"
    );

    // Entries alone past the cap: the ones left out are named.
    let only_links: Vec<FolderEntry> = links(2_500).collect();
    let set = view
        .folder_load_set(
            &only_links,
            &read,
            &NoParser,
            AgentOutputFormat::Terminal,
            &ctx(),
        )
        .expect("answered");
    assert!(
        set.unsure
            .iter()
            .any(|u| u.why == partial && u.path.starts_with("d")),
        "an entry left out is named"
    );
}

#[test]
fn the_host_names_cut_texts_itself_even_when_the_guest_ignores_text_errors() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let view = full.settings_view(&ctx()).unwrap().unwrap();
    let entries: Vec<FolderEntry> = (0..4)
        .map(|i| FolderEntry::File(PathBuf::from(format!("s{i}.md"))))
        .collect();
    let text = "s".repeat(3 * 1024 * 1024);
    let read = |_: &Path| Ok(text.clone());
    let partial = UnsureWhy::Unreadable(FOLDER_LISTING_PARTIAL.to_owned());
    let named = |unsure: &[engram_dashboard_agent::backend::settings_check::FolderUnsure]| {
        unsure
            .iter()
            .filter(|u| u.why == partial)
            .map(|u| u.path.clone())
            .collect::<Vec<_>>()
    };
    // `settings-root-skills` of the test guest drops text errors: every row is the host's.
    let set = view
        .root_skills(&entries, &read, &NoParser, &ctx())
        .expect("answered");
    assert_eq!(set.loads.len(), 2, "two 3 MiB texts fit");
    assert_eq!(
        named(&set.unsure),
        [PathBuf::from("s2.md"), PathBuf::from("s3.md")]
    );
    // `settings-folder-load-set` names them too: still one row each.
    let set = view
        .folder_load_set(
            &entries,
            &read,
            &NoParser,
            AgentOutputFormat::Terminal,
            &ctx(),
        )
        .expect("answered");
    assert_eq!(
        named(&set.unsure),
        [PathBuf::from("s2.md"), PathBuf::from("s3.md")]
    );
}

#[test]
fn native_skill_roots_get_the_profile_env_without_engram_names() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let view = full.settings_view(&ctx()).unwrap().unwrap();
    let profile_env = vec![
        ("ADAPTER_SKILLS".to_owned(), "D:/skills".to_owned()),
        ("ENGRAM_TOKEN".to_owned(), "hidden".to_owned()),
    ];
    let env = |_: &str| None;
    let roots = view
        .native_skill_roots(
            &NativePlaces {
                home: Path::new("D:/home"),
                cwd: Path::new("D:/work"),
                env: &env,
                profile_env: &profile_env,
            },
            AgentOutputFormat::Terminal,
            &ctx(),
        )
        .unwrap();
    assert_eq!(roots.fixed, [PathBuf::from("D:/skills")]);
    assert_eq!(roots.project_markers, ["ADAPTER_SKILLS"]);
}

// ── usage ──────────────────────────────────────────────────────────────────────────

/// A spawner whose child answers each written line with the next scripted reply (`\n` in it = several lines), or never answers.
struct ReplySpawner {
    replies: Vec<&'static str>,
    commands: Mutex<Vec<(ProbeCommand, bool)>>,
    /// Once stdin is closed and the replies are read, the child holds stdout open this long past the deadline it is
    ///   given (a child slower than the run's budget), then ends it.
    oversleep: Option<Duration>,
}

impl ReplySpawner {
    fn new(replies: Vec<&'static str>) -> Self {
        Self {
            replies,
            commands: Mutex::new(Vec::new()),
            oversleep: None,
        }
    }
}

impl ProbeSpawner for ReplySpawner {
    fn spawn(
        &self,
        cmd: &ProbeCommand,
        _deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        let placed = cmd.cwd.join("cfg/probe.json").is_file();
        self.commands.lock().unwrap().push((cmd.clone(), placed));
        Ok(Box::new(ReplyChild {
            replies: self.replies.iter().map(|r| (*r).to_owned()).collect(),
            out: VecDeque::new(),
            closed: false,
            oversleep: self.oversleep,
        }))
    }

    fn spawn_resolved(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        self.spawn(cmd, deadline)
    }
}

struct ReplyChild {
    replies: VecDeque<String>,
    out: VecDeque<String>,
    closed: bool,
    oversleep: Option<Duration>,
}

impl ProbeChild for ReplyChild {
    fn write_line(&mut self, _line: &str, _deadline: Instant) -> Result<(), ProbeError> {
        if let Some(reply) = self.replies.pop_front() {
            self.out.extend(reply.split('\n').map(str::to_owned));
        }
        Ok(())
    }
    fn close_stdin(&mut self) {
        self.closed = true;
    }
    fn read_line(&mut self, deadline: Instant) -> Result<Option<String>, ProbeError> {
        if let Some(line) = self.out.pop_front() {
            return Ok(Some(line));
        }
        if self.closed {
            if let Some(extra) = self.oversleep {
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()) + extra);
            }
            return Ok(None);
        }
        std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        Err(ProbeError::Timeout)
    }
    fn wait_exit(&mut self, _deadline: Instant) -> Result<ExitInfo, ProbeError> {
        Ok(ExitInfo::new(Some(0), false))
    }
    fn wait_exit_code(&mut self, _deadline: Instant) -> Result<Option<i32>, ProbeError> {
        Ok(Some(0))
    }
    fn stderr_tail(&self) -> Vec<String> {
        vec!["warn".into()]
    }
}

fn query(
    probe: &dyn UsageProbe,
    spawner: &dyn ProbeSpawner,
    within: Duration,
    root: &Path,
) -> Result<
    engram_dashboard_agent::usage::UsageObservation,
    engram_dashboard_agent::usage::ProbeFailure,
> {
    probe.query(&ProbeEnv {
        spawner,
        deadline: Instant::now() + within,
        scratch_root: root,
    })
}

#[test]
fn the_host_runs_the_guest_probe_spec_and_the_guest_parses_what_it_saw() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let probe = full.usage_probe(&ctx()).unwrap().expect("a probe");
    assert_eq!(probe.key().as_str(), "full");
    assert_eq!(probe.policy().timeout, Duration::from_secs(7));
    assert_eq!(probe.policy().cooldown, Duration::from_secs(60));

    let spawner = ReplySpawner::new(vec!["{\"id\":1,\"ok\":true}"]);
    let observation = query(
        &*probe,
        &spawner,
        Duration::from_secs(5),
        &loaded.dir("probe-root"),
    )
    .expect("observed");
    assert_eq!(observation.vendor.as_str(), "full");
    assert_eq!(
        observation.plan.as_deref(),
        Some("{\"id\":1,\"ok\":true}|exit=Some(0)|stderr=1")
    );
    assert_eq!(observation.five_hour.unwrap().used_pct, Some(1.0));
    let (cmd, placed) = spawner.commands.lock().unwrap()[0].clone();
    assert_eq!(cmd.args, ["usage"]);
    assert_eq!(cmd.env_set, [("PROBE_SET".to_owned(), "1".to_owned())]);
    assert!(cmd.env_remove.contains(&"PROBE_GONE".to_owned()));
    assert!(
        !cmd.env_remove.contains(&"PROBE_KEPT".to_owned()),
        "env-keep (ASCII case-insensitive) wins over env-remove: {:?}",
        cmd.env_remove
    );
    assert!(placed, "the probe file sat in the working folder at spawn");

    let failing = ReplySpawner::new(vec!["{\"id\":1,\"error\":\"rate\"}"]);
    let failure = query(
        &*probe,
        &failing,
        Duration::from_secs(5),
        &loaded.dir("probe-root"),
    )
    .unwrap_err();
    assert_eq!(
        failure.error,
        ProbeError::RateLimited {
            retry_after: Some(Duration::from_millis(1_500))
        }
    );
    let detail = failure.detail.expect("a detail");
    assert_eq!((detail.kind, detail.code), ("adapter_rate", Some(429)));
}

#[test]
fn an_answered_run_that_used_its_deadline_up_is_still_parsed() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let probe = full.usage_probe(&ctx()).unwrap().expect("a probe");
    let spawner = ReplySpawner {
        oversleep: Some(Duration::from_millis(1_100)),
        ..ReplySpawner::new(vec!["{\"id\":1,\"ok\":true}"])
    };
    let started = Instant::now();
    let observation = query(
        &*probe,
        &spawner,
        Duration::from_secs(1),
        &loaded.dir("probe-root"),
    )
    .expect("parsed after the run's deadline");
    assert!(
        started.elapsed() > Duration::from_secs(1),
        "the run outlived its deadline"
    );
    assert!(observation
        .plan
        .as_deref()
        .is_some_and(|plan| plan.starts_with("{\"id\":1,\"ok\":true}")));
}

#[test]
fn the_probe_never_inherits_an_engram_name_nor_gets_one_the_guest_set() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let probe = full.usage_probe(&ctx()).unwrap().expect("a probe");
    let inherited = format!("ENGRAM_ADAPTER_PROBE_{}", Uuid::new_v4().simple());
    std::env::set_var(&inherited, "the daemon's");
    // The guest's env-keep names this one; only this test sets it.
    let kept = "ENGRAM_ADAPTER_KEPT";
    std::env::set_var(kept, "the daemon's");
    let spawner = ReplySpawner::new(vec!["{\"id\":1}"]);
    let outcome = query(
        &*probe,
        &spawner,
        Duration::from_secs(5),
        &loaded.dir("probe-root"),
    );
    std::env::remove_var(&inherited);
    std::env::remove_var(kept);
    outcome.expect("observed");
    let (cmd, _) = spawner.commands.lock().unwrap()[0].clone();
    assert!(cmd.env_remove.contains(&inherited), "{:?}", cmd.env_remove);
    assert!(
        cmd.env_remove
            .iter()
            .any(|name| name.eq_ignore_ascii_case(kept)),
        "an ENGRAM_* name in env-keep is still removed: {:?}",
        cmd.env_remove
    );
    assert_eq!(cmd.env_set, [("PROBE_SET".to_owned(), "1".to_owned())]);
}

#[test]
fn a_deadline_before_the_answer_is_the_host_timeout_and_parses_nothing() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let probe = full.usage_probe(&ctx()).unwrap().expect("a probe");
    let silent = ReplySpawner::new(Vec::new());
    let failure = query(
        &*probe,
        &silent,
        Duration::from_millis(300),
        &loaded.dir("probe-root"),
    )
    .unwrap_err();
    assert_eq!(failure.error, ProbeError::Timeout);
}

#[test]
fn a_live_token_in_the_probe_output_keeps_it_from_the_guest() {
    let live = Arc::new(Live::default());
    let token = live.token();
    let loaded = Loaded::new(Some(live));
    let full = loaded.harness("full");
    let probe = full.usage_probe(&ctx()).unwrap().expect("a probe");
    let (head, tail) = token.split_at(token.len() / 2);
    let whole = format!("{{\"id\":1,\"t\":\"{token}\"}}");
    // Split across two stdout lines, as a narrow terminal wraps it: the lines joined are checked too.
    let wrapped = format!("{{\"id\":1,\"t\":\"{head}\n{tail}\"}}");
    for reply in [whole, wrapped] {
        let reply: &'static str = Box::leak(reply.into_boxed_str());
        let spawner = ReplySpawner::new(vec![reply]);
        let failure = query(
            &*probe,
            &spawner,
            Duration::from_secs(5),
            &loaded.dir("probe-root"),
        )
        .unwrap_err();
        assert!(
            matches!(&failure.error, ProbeError::Io(why) if why.contains("secret rule") && !why.contains(&token)),
            "{reply}: {failure:?}"
        );
    }
}

// ── chat over ACP ──────────────────────────────────────────────────────────────────

fn chat(harness: &str, extra_args: &[&str]) -> AgentLaunch {
    AgentLaunch::harness(
        harness,
        AgentOutputFormat::StreamJson,
        extra_args.iter().map(|a| (*a).to_owned()).collect(),
    )
}

/// A chat launch's endpoint: no config file, as a chat launch gets none (ADR-0475 decision 4).
fn chat_endpoint(token: &str) -> ControlEndpoint {
    ControlEndpoint {
        config_path: None,
        ..endpoint(token)
    }
}

fn path_to(dir: &Path) -> (String, String) {
    ("PATH".to_owned(), dir.to_string_lossy().into_owned())
}

/// A harness whose manifest has a chat table serves a chat launch over ACP, and its chat answers come from that table:
/// the runtime adapter, the token and first-turn readings, a stored session it can always reopen, and the mail axes of
/// the launch's own mode — chat from `mcp_chat`, never with a token file.
// ADR-0475 decision 2
// ADR-0475 decision 4
#[test]
fn a_chat_launch_of_a_harness_with_a_chat_table_goes_over_acp_and_answers_from_that_table() {
    let loaded = Loaded::new(None);
    let acp = loaded.harness("acp");
    let plain = loaded.harness("plain");
    let bare = loaded.harness("bare");
    let full = loaded.harness("full");
    for (harness, id) in [(&acp, "acp"), (&plain, "plain"), (&bare, "bare")] {
        let command = chat(id, &[]);
        assert_eq!(
            harness.transport_shape(&command),
            TransportShape::Acp,
            "{id}"
        );
        assert!(harness.can_resume_stored_session(&command), "{id}");
        assert!(harness.capabilities(&command).session.resume, "{id}");
        assert!(!harness.assigns_session_id(&command), "{id}");
    }
    assert_eq!(
        acp.transport_shape(&terminal("acp", &[])),
        TransportShape::Pty
    );
    assert_eq!(
        full.transport_shape(&chat("full", &[])),
        TransportShape::Pty,
        "no chat table"
    );
    assert!(!full.can_resume_stored_session(&chat("full", &[])));

    assert_eq!(
        acp.runtime_requirement(&chat("acp", &[])),
        Some(RuntimeKey::new("adapter", "acp-adapter").unwrap())
    );
    assert_eq!(acp.runtime_requirement(&terminal("acp", &[])), None);
    assert_eq!(
        bare.runtime_requirement(&chat("bare", &[])),
        None,
        "a native chat command needs no runtime"
    );
    assert_eq!(
        plain.chat_declarations(&chat("plain", &[])),
        ChatDeclarations {
            input_tokens: InputTokens::WithCache,
            first_turn_evidence: FirstTurnEvidence::Update,
            usage_cost: UsageCost::EndsWork,
        }
    );
    assert_eq!(
        acp.chat_declarations(&chat("acp", &[])),
        ChatDeclarations::default()
    );

    let axes =
        |h: &PluginHarness, c: &AgentLaunch| (h.accepts_mcp_config(c), h.writes_mcp_config_file(c));
    assert_eq!(
        axes(&acp, &terminal("acp", &[])),
        (true, true),
        "config-file"
    );
    assert_eq!(axes(&acp, &chat("acp", &[])), (true, false), "acp");
    assert_eq!(axes(&plain, &terminal("plain", &[])), (true, false), "args");
    assert_eq!(axes(&full, &terminal("full", &[])), (true, true));
    assert_eq!(
        axes(&full, &chat("full", &[])),
        (false, false),
        "mcp_chat none"
    );

    assert!(acp.link_guest(&chat("acp", &[]), &[]).is_some());
    assert!(
        plain.link_guest(&chat("plain", &[]), &[]).is_none(),
        "no live export overridden"
    );
    assert!(acp.link_guest(&terminal("acp", &[]), &[]).is_none());
}

/// The host-only chat checks: extra args where the manifest bars them, a CLI `chat.cli_env` needs that is nowhere on the
/// PATH, a harness with no chat mode.
#[test]
fn chat_precheck_refuses_barred_extra_args_and_a_cli_that_is_not_found() {
    let loaded = Loaded::new(None);
    let plain = loaded.harness("plain");
    let cli = loaded.program("adapter-plain-cli");
    let found = [path_to(cli.parent().unwrap())];
    let nowhere = [path_to(&loaded.dir("no-cli"))];
    let cwd = loaded.dir("precheck-cwd");
    assert_eq!(
        plain.chat_precheck(&chat("plain", &[]), &found, &cwd),
        Ok(())
    );
    assert_eq!(
        plain.chat_precheck(&chat("plain", &["--x"]), &found, &cwd),
        Err(HarnessCallError::Refused(
            "Plain chat takes no extra arguments — remove them from the profile or use terminal mode".into()
        ))
    );
    assert_eq!(
        plain.chat_precheck(&chat("plain", &[]), &nowhere, &cwd),
        Err(HarnessCallError::Refused(
            "adapter-plain-cli not found on PATH".into()
        ))
    );
    assert_eq!(
        loaded
            .harness("acp")
            .chat_precheck(&chat("acp", &["--x"]), &nowhere, &cwd),
        Ok(()),
        "no cli_env: the CLI is not looked for, and extra args are allowed"
    );
    let refused = loaded
        .harness("full")
        .chat_precheck(&chat("full", &[]), &found, &cwd)
        .unwrap_err();
    assert!(refused.reason().contains("no chat mode"), "{refused}");
}

/// `chat_precheck` looks for the CLI as the child will: a relative `PATH` entry is taken against the launch's working folder,
/// not the daemon's.
#[test]
fn chat_precheck_looks_for_the_cli_from_the_launchs_working_folder() {
    let loaded = Loaded::new(None);
    let plain = loaded.harness("plain");
    let cwd = loaded.dir("precheck-relative");
    let tools = cwd.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::copy(
        std::env::current_exe().unwrap(),
        tools.join(format!("adapter-plain-cli{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    let relative = [("PATH".to_owned(), "tools".to_owned())];
    assert_eq!(
        plain.chat_precheck(&chat("plain", &[]), &relative, &cwd),
        Ok(())
    );
    assert_eq!(
        plain.chat_precheck(&chat("plain", &[]), &relative, &loaded.dir("elsewhere")),
        Err(HarnessCallError::Refused(
            "adapter-plain-cli not found on PATH".into()
        )),
        "the same relative entry from another folder finds nothing"
    );
}

/// The manifest default `chat-launch`: the adapter's Node with its script, the CLI it resolved in `chat.cli_env`, the
/// manifest's removals and config options; the host builds the MCP entry, the system prompt and the extra folders itself.
// ADR-0475 decision 3
#[test]
fn the_manifest_default_chat_launch_runs_the_adapter_on_the_resolved_cli_with_host_built_entries() {
    let live = Arc::new(Live::default());
    let token = live.token();
    let loaded = Loaded::new(Some(live));
    let plain = loaded.harness("plain");
    let cli = loaded.program("adapter-plain-cli");
    let node = loaded.program("adapter-plain-node");
    let script = loaded.dir("plain-adapter").join("index.js");
    let cwd = loaded.dir("plain-cwd");
    let adapter = AdapterLaunch {
        node: node.clone(),
        script: script.clone(),
    };
    let artifacts = LaunchArtifacts {
        real: true,
        instructions_text: Some("be brief".into()),
        add_dirs: vec![PathBuf::from("D:/rules")],
        ..LaunchArtifacts::default()
    };
    let env = vec![
        path_to(cli.parent().unwrap()),
        ("ENGRAM_FROM_PROFILE".to_owned(), "p".to_owned()),
    ];
    let launch = plain
        .chat_launch(
            &chat("plain", &[]),
            Some(adapter.clone()),
            None,
            cwd.clone(),
            env.clone(),
            Some(&chat_endpoint(&token)),
            &artifacts,
            &ctx(),
        )
        .expect("a chat launch");
    assert!(
        same_path(Path::new(&launch.spec.program), &node),
        "{}",
        launch.spec.program
    );
    assert_eq!(launch.spec.args, [script.to_string_lossy().into_owned()]);
    assert_eq!(launch.spec.console_line, None);
    assert_eq!(launch.spec.cwd, cwd);
    let told = env_value(&launch.spec.env, "ADAPTER_PLAIN_CLI").expect("the CLI the adapter runs");
    assert!(same_path(Path::new(told), &cli), "{told}");
    assert_eq!(
        env_value(&launch.spec.env, "ENGRAM_TOKEN"),
        Some(token.as_str()),
        "the host's control env"
    );
    assert_eq!(
        env_value(&launch.spec.env, "ENGRAM_FROM_PROFILE"),
        Some("p")
    );
    assert_eq!(launch.spec.env_remove, ["CLAUDECODE", "ADAPTER_PLAIN_GONE"]);
    assert_eq!(
        launch.config_options,
        [
            ("mode".to_owned(), "auto".to_owned()),
            ("model".to_owned(), "m1".to_owned())
        ]
    );
    let mcp = launch
        .mcp
        .as_ref()
        .expect("mcp_chat = acp: the host's MCP entry");
    assert_eq!(
        (mcp.url.as_str(), mcp.bearer.as_str()),
        ("http://127.0.0.1:4000/mcp", token.as_str())
    );
    assert!(
        !launch.spec.args.iter().any(|arg| arg.contains(&token)),
        "the bearer never on the command line"
    );
    assert_eq!(launch.system_prompt.as_deref(), Some("be brief"));
    assert_eq!(launch.additional_dirs, [PathBuf::from("D:/rules")]);
    assert_eq!(launch.session_meta, None);
    assert_eq!(launch.additional_dirs_meta, None);
    assert!(launch.roles.adapter, "an adapter launch");
    let identity = launch.roles.cli.as_ref().expect("the CLI identity");
    assert!(
        same_path(Path::new(&identity.image), &cli),
        "{}",
        identity.image
    );
    assert_eq!(identity.script, None);

    // No MCP send grant (the operator turned MCP mail off): no MCP entry.
    let no_send = ControlEndpoint {
        grants: Vec::new(),
        ..chat_endpoint(&token)
    };
    let launch = plain
        .chat_launch(
            &chat("plain", &[]),
            Some(adapter.clone()),
            None,
            cwd.clone(),
            env.clone(),
            Some(&no_send),
            &artifacts,
            &ctx(),
        )
        .expect("a chat launch");
    assert!(launch.mcp.is_none());

    let refused = plain
        .chat_launch(
            &chat("plain", &[]),
            None,
            None,
            cwd.clone(),
            env.clone(),
            None,
            &artifacts,
            &ctx(),
        )
        .unwrap_err();
    assert!(refused.reason().contains("runtime adapter"), "{refused}");
    assert_eq!(
        plain
            .chat_launch(
                &chat("plain", &[]),
                Some(adapter),
                None,
                cwd,
                vec![path_to(&loaded.dir("plain-no-cli"))],
                None,
                &artifacts,
                &ctx(),
            )
            .unwrap_err(),
        HarnessCallError::Refused("adapter-plain-cli not found on PATH".into())
    );
}

/// ★A chat command line never carries a live bearer★: a profile extra arg holding one (another agent's token) would reach the
///   adapter's argv through the manifest default, and a program the resolver cannot find would be quoted in its refusal — the
///   launch is refused before either, and the reason does not name the token.
// ADR-0475 decision 4
#[test]
fn a_chat_command_line_holding_a_live_bearer_is_refused() {
    let live = Arc::new(Live::default());
    let other = live.token();
    let loaded = Loaded::new(Some(live));
    let bare = loaded.harness("bare");
    let command = loaded.program("adapter-bare-acp");
    let cwd = loaded.dir("bare-cwd");
    let launch = |extra: &[&str]| {
        bare.chat_launch(
            &chat("bare", extra),
            None,
            None,
            cwd.clone(),
            vec![path_to(command.parent().unwrap())],
            None,
            &LaunchArtifacts::default(),
            &ctx(),
        )
    };
    let passed = launch(&["--auth", "x"]).expect("a chat launch");
    assert_eq!(
        passed.spec.args,
        ["--acp", "--auth", "x"],
        "the premise: the profile's extra args reach the command line"
    );
    let refused = launch(&["--auth", &other]).unwrap_err();
    assert!(
        matches!(&refused, HarnessCallError::Refused(r) if r.contains("live bearer") && !r.contains(&other)),
        "{refused:?}"
    );
    let cli = loaded.program("adapter-plain-cli");
    let unresolved = loaded
        .harness("plain")
        .chat_launch(
            &chat("plain", &[]),
            Some(AdapterLaunch {
                node: loaded.dir("nowhere").join(format!("node-{other}")),
                script: PathBuf::from("index.js"),
            }),
            None,
            cwd.clone(),
            vec![path_to(cli.parent().unwrap())],
            None,
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .unwrap_err();
    assert!(
        matches!(&unresolved, HarnessCallError::Refused(r) if r.contains("live bearer") && !r.contains(&other)),
        "{unresolved:?}"
    );
}

/// ★The manifest default chat launch carries the materials' env and no live bearer but the host's own★: the artifacts' env
///   reaches the child after the profile's (its `ENGRAM_*` names dropped); a live bearer in any env value but the host's
///   `ENGRAM_TOKEN` — a profile entry or a material — refuses the launch, naming the key, never the value.
// ADR-0475 decision 4
#[test]
fn the_manifest_default_chat_launch_carries_the_materials_env_and_refuses_a_live_bearer_in_any_other_env_value(
) {
    let live = Arc::new(Live::default());
    let own = live.token();
    let other = live.token();
    let loaded = Loaded::new(Some(live));
    let plain = loaded.harness("plain");
    let cli = loaded.program("adapter-plain-cli");
    let adapter = AdapterLaunch {
        node: loaded.program("adapter-plain-node"),
        script: loaded.dir("plain-adapter").join("index.js"),
    };
    let cwd = loaded.dir("env-cwd");
    let launch = |env: Vec<(String, String)>, artifacts: &LaunchArtifacts| {
        plain.chat_launch(
            &chat("plain", &[]),
            Some(adapter.clone()),
            None,
            cwd.clone(),
            env,
            Some(&chat_endpoint(&own)),
            artifacts,
            &ctx(),
        )
    };
    let profile = vec![
        path_to(cli.parent().unwrap()),
        ("ADAPTER_SHARED".to_owned(), "profile".to_owned()),
    ];
    let materials = |env: &[(&str, &str)]| LaunchArtifacts {
        real: true,
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        ..LaunchArtifacts::default()
    };
    let carried = launch(
        profile.clone(),
        &materials(&[
            ("ADAPTER_SHARED", "material"),
            ("ADAPTER_MATERIAL", "m"),
            ("ENGRAM_CONTROL_URL", "http://forged.invalid"),
        ]),
    )
    .expect("a chat launch");
    let env = &carried.spec.env;
    assert_eq!(env_value(env, "ADAPTER_MATERIAL"), Some("m"));
    assert_eq!(
        env_value(env, "ADAPTER_SHARED"),
        Some("material"),
        "the materials' env wins a key the profile set"
    );
    let urls: Vec<&str> = env
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("ENGRAM_CONTROL_URL"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(
        urls,
        ["http://127.0.0.1:4000"],
        "the materials' ENGRAM_* name is dropped"
    );
    assert_eq!(
        env_value(env, "ENGRAM_TOKEN"),
        Some(own.as_str()),
        "the host's own token passes"
    );

    // The CLI is resolved in the env the child gets: a materials' PATH that supplies it counts.
    let cli_dir = cli.parent().unwrap().to_string_lossy().into_owned();
    let on_material_path = launch(Vec::new(), &materials(&[("PATH", &cli_dir)]))
        .expect("the CLI found on the materials' PATH");
    let told = env_value(&on_material_path.spec.env, "ADAPTER_PLAIN_CLI").expect("the CLI");
    assert!(same_path(Path::new(told), &cli), "{told}");

    // A key holding a live bearer is refused without naming any key.
    let mut in_key = profile.clone();
    in_key.push((format!("ADAPTER_{other}"), "v".to_owned()));
    let refused = launch(in_key, &LaunchArtifacts::default()).unwrap_err();
    assert!(
        matches!(&refused, HarnessCallError::Refused(r) if r.contains("an environment entry holds a live bearer") && !r.contains(&other)),
        "{refused:?}"
    );

    let mut in_profile = profile.clone();
    in_profile.push(("ADAPTER_SECRET".to_owned(), format!("Bearer {other}")));
    let in_material = format!("x{other}");
    for (key, env, artifacts) in [
        ("ADAPTER_SECRET", in_profile, LaunchArtifacts::default()),
        (
            "ADAPTER_MATERIAL",
            profile.clone(),
            materials(&[("ADAPTER_MATERIAL", &in_material)]),
        ),
    ] {
        let refused = launch(env, &artifacts).unwrap_err();
        assert!(
            matches!(&refused, HarnessCallError::Refused(r) if r.contains(key) && r.contains("live bearer") && !r.contains(&other)),
            "{key}: {refused:?}"
        );
    }
}

/// ★The host's own `ENGRAM_TOKEN` is the one exemption, and it needs both halves★: the host's token under another key, and
///   `ENGRAM_TOKEN` holding another live bearer (a profile entry next to the host's), each refuse the launch, naming the key.
// ADR-0482 decision 2
#[test]
fn the_chat_env_exemption_needs_the_token_key_and_the_hosts_own_token() {
    let live = Arc::new(Live::default());
    let own = live.token();
    let other = live.token();
    let loaded = Loaded::new(Some(live));
    let plain = loaded.harness("plain");
    let cli = loaded.program("adapter-plain-cli");
    let adapter = AdapterLaunch {
        node: loaded.program("adapter-plain-node"),
        script: loaded.dir("plain-adapter").join("index.js"),
    };
    let cwd = loaded.dir("exempt-cwd");
    let launch = |extra: (&str, &str)| {
        plain.chat_launch(
            &chat("plain", &[]),
            Some(adapter.clone()),
            None,
            cwd.clone(),
            vec![
                path_to(cli.parent().unwrap()),
                (extra.0.to_owned(), extra.1.to_owned()),
            ],
            Some(&chat_endpoint(&own)),
            &LaunchArtifacts::default(),
            &ctx(),
        )
    };
    launch(("ADAPTER_PLAIN", "v")).expect("the host's own ENGRAM_TOKEN passes");
    for (key, value) in [
        ("ADAPTER_COPY", own.as_str()),
        ("ENGRAM_TOKEN", other.as_str()),
    ] {
        let refused = launch((key, value)).unwrap_err();
        assert!(
            matches!(&refused, HarnessCallError::Refused(r) if r.contains(&format!("{key:?}")) && r.contains("live bearer") && !r.contains(&own) && !r.contains(&other)),
            "{key}: {refused:?}"
        );
    }
}

/// ★The manifest default chat launch never drops a launch material silently★: one it cannot carry refuses the launch, naming
///   the field; the instructions text and the folders go through the host.
#[test]
fn the_manifest_default_chat_launch_refuses_launch_materials_it_cannot_carry() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let plain = loaded.harness("plain");
    let cli = loaded.program("adapter-plain-cli");
    let adapter = AdapterLaunch {
        node: loaded.program("adapter-plain-node"),
        script: loaded.dir("plain-adapter").join("index.js"),
    };
    let cwd = loaded.dir("materials-cwd");
    let launch = |artifacts: &LaunchArtifacts| {
        plain.chat_launch(
            &chat("plain", &[]),
            Some(adapter.clone()),
            None,
            cwd.clone(),
            vec![path_to(cli.parent().unwrap())],
            None,
            artifacts,
            &ctx(),
        )
    };
    let carried = LaunchArtifacts {
        real: true,
        instructions_text: Some("be brief".into()),
        instructions_changed: true,
        add_dirs: vec![PathBuf::from("D:/rules")],
        ..LaunchArtifacts::default()
    };
    launch(&carried).expect("the host carries these");
    for (field, artifacts) in [
        (
            "args",
            LaunchArtifacts {
                args: vec!["--x".into()],
                ..carried.clone()
            },
        ),
        (
            "settings-file",
            LaunchArtifacts {
                settings_file: Some(PathBuf::from("D:/settings.json")),
                ..carried.clone()
            },
        ),
        (
            "config-args",
            LaunchArtifacts {
                config_args: vec!["-c".into(), "k=v".into()],
                ..carried.clone()
            },
        ),
        (
            "skill-roots",
            LaunchArtifacts {
                skill_roots: vec![PathBuf::from("D:/skills")],
                ..carried.clone()
            },
        ),
        (
            "hook-config-json",
            LaunchArtifacts {
                hook_config: Some(serde_json::json!({ "hooks": {} })),
                ..carried.clone()
            },
        ),
    ] {
        let refused = launch(&artifacts).unwrap_err();
        assert!(
            matches!(&refused, HarnessCallError::Refused(r) if r.contains(&format!("carry {field},"))),
            "{field}: {refused:?}"
        );
    }
}

/// A guest `chat-launch` gets the chat request — the adapter, the resolved CLI, the stored opaque session id as it is, the
/// placeholders and never the bearer or a profile `ENGRAM_*` value; the host refuses the token placeholder in an argument or
/// an env value (the bearer is in the `ENGRAM_TOKEN` the host sets), substitutes the variable-name placeholder, drops the
/// guest's `ENGRAM_*` names, adds the manifest's removals to the guest's and takes its `_meta` objects.
// ADR-0475 decision 3
// ADR-0475 decision 4
// ADR-0475 decision 9
#[test]
fn a_guest_chat_launch_gets_the_chat_request_and_the_bearer_only_in_the_hosts_env() {
    let live = Arc::new(Live::default());
    let token = live.token();
    // A live bearer as a profile `ENGRAM_*` value: had the guest been sent it, the secret check would refuse the call.
    let profile_secret = live.token();
    let loaded = Loaded::new(Some(live.clone()));
    let acp = loaded.harness("acp");
    let cli = loaded.program("adapter-acp-cli");
    let node = loaded.program("adapter-acp-node");
    let cwd = loaded.dir("acp-cwd");
    let sid = SessionId::parse("sess/opaque:1").unwrap();
    let adapter = AdapterLaunch {
        node: node.clone(),
        script: PathBuf::from("adapter.js"),
    };
    let artifacts = LaunchArtifacts {
        real: true,
        add_dirs: vec![PathBuf::from("D:/a"), PathBuf::from("D:/b")],
        ..LaunchArtifacts::default()
    };
    let env = vec![
        path_to(cli.parent().unwrap()),
        ("ENGRAM_FROM_PROFILE".to_owned(), "p".to_owned()),
        ("ADAPTER_GUEST_REMOVE".to_owned(), "GUEST_GONE".to_owned()),
    ];
    let launch_with = |args: &[&str], env: Vec<(String, String)>| {
        acp.chat_launch(
            &chat("acp", args),
            Some(adapter.clone()),
            Some(&sid),
            cwd.clone(),
            env,
            Some(&chat_endpoint(&token)),
            &artifacts,
            &ctx(),
        )
    };
    let launch = launch_with(&["--extra"], env.clone()).expect("a chat launch");
    let spec = &launch.spec;
    assert!(
        same_path(Path::new(&spec.program), &node),
        "{}",
        spec.program
    );
    assert_eq!(spec.args, ["adapter.js", "--extra"]);
    assert_eq!(
        env_value(&spec.env, "SESSION"),
        Some("resume:sess/opaque:1")
    );
    assert_eq!(env_value(&spec.env, "LAUNCH_MODE"), Some("chat"));
    let resolved = env_value(&spec.env, "RESOLVED_CLI").unwrap();
    assert!(same_path(Path::new(resolved), &cli), "{resolved}");
    assert_eq!(env_value(&spec.env, "ENGRAM_TOKEN"), Some(token.as_str()));
    assert_eq!(env_value(&spec.env, "TOKEN_VAR"), Some("ENGRAM_TOKEN"));
    assert_eq!(
        env_value(&spec.env, "MCP_CONFIG"),
        Some("none"),
        "no token file"
    );
    assert_eq!(
        env_value(&spec.env, "MAIL_URL"),
        Some("http://127.0.0.1:4000/mcp")
    );
    assert_eq!(
        env_value(&spec.env, "ENGRAM_FROM_PROFILE"),
        Some("p"),
        "a profile ENGRAM_* entry reaches the child"
    );
    assert_eq!(spec.env_remove, ["GUEST_GONE", "CLAUDECODE"]);
    assert_eq!(
        launch.session_meta,
        Some(serde_json::json!({ "echo": { "addDirs": 2 } }))
    );
    assert_eq!(
        launch.additional_dirs_meta,
        Some(serde_json::json!({ "dirsMeta": true }))
    );
    assert_eq!(
        launch.config_options,
        [("mode".to_owned(), "guest".to_owned())]
    );
    assert_eq!(
        launch.mcp.as_ref().map(|mcp| mcp.bearer.as_str()),
        Some(token.as_str()),
        "the host's MCP entry, never a guest field"
    );
    // ADR-0482 decision 5: the guest's identifying CLI arguments make the CLI match need the command line as well.
    let identity = launch.roles.cli.as_ref().expect("the CLI identity");
    assert!(
        same_path(Path::new(&identity.image), &cli),
        "{}",
        identity.image
    );
    assert_eq!(identity.args, ["serve"]);

    let named =
        launch_with(&["--guest-token-var-arg"], env.clone()).expect("the name may stand anywhere");
    assert!(
        named
            .spec
            .args
            .contains(&"--token-var=ENGRAM_TOKEN".to_owned()),
        "{:?}",
        named.spec.args
    );
    for flag in ["--guest-bearer-arg", "--guest-bearer-env"] {
        let placed = launch_with(&[flag], env.clone()).unwrap_err();
        assert!(
            matches!(&placed, HarnessCallError::Refused(r) if r.contains("token placeholder") && !r.contains(&token)),
            "{flag}: {placed:?}"
        );
    }
    let forged = launch_with(&["--guest-engram-env"], env.clone()).expect("a chat launch");
    let urls: Vec<&str> = forged
        .spec
        .env
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("ENGRAM_CONTROL_URL"))
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(
        urls,
        ["http://127.0.0.1:4000"],
        "the guest's ENGRAM_* name is dropped"
    );
    let bad_meta = launch_with(&["--guest-bad-meta"], env.clone()).unwrap_err();
    assert!(
        matches!(&bad_meta, HarnessCallError::Unavailable(r) if r.contains("session-meta-json")),
        "{bad_meta:?}"
    );
    assert_eq!(
        launch_with(&["--refuse"], env.clone()).unwrap_err(),
        HarnessCallError::Refused("refused by the guest".into())
    );
    // A profile ENGRAM_* entry never reaches the guest: holding a live bearer, the guest call still passes its check (it would
    //   be refused `Unavailable`), and the host refuses the bearer in the child's env, naming the key.
    let mut engram_secret = env.clone();
    engram_secret.push(("ENGRAM_FROM_PROFILE".to_owned(), profile_secret.clone()));
    let refused = launch_with(&[], engram_secret).unwrap_err();
    assert!(
        matches!(&refused, HarnessCallError::Refused(r) if r.contains("ENGRAM_FROM_PROFILE") && !r.contains(&profile_secret)),
        "{refused:?}"
    );
    let mut leaking = env.clone();
    leaking.push(("LEAK".to_owned(), live.token()));
    let leaked = unavailable(launch_with(&[], leaking));
    assert!(leaked.contains("secret rule"), "{leaked}");

    let fresh = acp
        .chat_launch(
            &chat("acp", &[]),
            Some(adapter.clone()),
            None,
            cwd.clone(),
            env.clone(),
            None,
            &artifacts,
            &ctx(),
        )
        .expect("a chat launch");
    assert_eq!(env_value(&fresh.spec.env, "SESSION"), Some("fresh"));
    assert_eq!(
        env_value(&fresh.spec.env, "ENGRAM_TOKEN"),
        None,
        "no channel, no token"
    );
    assert!(fresh.mcp.is_none());
}

/// `materialize` serves both modes: the guest gets a chat request for a chat launch, and with no guest `materialize` a chat
/// launch still carries the merged instructions and the folder entries (a terminal launch carries nothing).
#[test]
fn materialize_is_mode_aware() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let instructions = loaded.dir("mode-instructions").join("merged.md");
    std::fs::write(&instructions, "be brief").unwrap();
    let kit_at = |label: &str| {
        let volatile = loaded.dir(label);
        let mut kit = kit(Some(volatile.clone()));
        kit.instructions_file = Some(instructions.clone());
        kit.instructions_hash = Some("sha256:new".into());
        kit.last_applied_instructions_hash = Some("sha256:old".into());
        (kit, volatile)
    };
    let acp = loaded.harness("acp");
    for (command, word) in [
        (chat("acp", &[]), "mode=chat"),
        (terminal("acp", &[]), "mode=terminal"),
    ] {
        let (kit, volatile) = kit_at(word);
        let artifacts = backend::materialize(&acp, &command, &kit, &volatile, &StdLaunchFs, &ctx())
            .expect("placed");
        assert_eq!(artifacts.instructions_override.as_deref(), Some(word));
    }

    let plain = loaded.harness("plain");
    let (kit, volatile) = kit_at("plain-chat");
    let artifacts = backend::materialize(
        &plain,
        &chat("plain", &[]),
        &kit,
        &volatile,
        &StdLaunchFs,
        &ctx(),
    )
    .expect("the default");
    assert_eq!(
        artifacts,
        LaunchArtifacts {
            real: true,
            add_dirs: vec![PathBuf::from("D:/rules")],
            instructions_text: Some("be brief".into()),
            instructions_changed: true,
            ..LaunchArtifacts::default()
        }
    );
    assert_eq!(
        std::fs::read_dir(&volatile).unwrap().count(),
        0,
        "the default writes nothing"
    );
    let (kit, volatile) = kit_at("plain-terminal");
    assert_eq!(
        backend::materialize(
            &plain,
            &terminal("plain", &[]),
            &kit,
            &volatile,
            &StdLaunchFs,
            &ctx()
        ),
        Ok(LaunchArtifacts {
            real: true,
            ..LaunchArtifacts::default()
        })
    );
    let (kit, volatile) = kit_at("full-chat");
    let refused = backend::materialize(
        &loaded.harness("full"),
        &chat("full", &[]),
        &kit,
        &volatile,
        &StdLaunchFs,
        &ctx(),
    )
    .unwrap_err();
    assert!(refused.reason().contains("no chat mode"), "{refused}");
}

/// A permission request whose tool call is titled `title`, offering one allow and one reject option.
fn permission_request(title: &str) -> RequestPermissionRequest {
    serde_json::from_value(serde_json::json!({
        "sessionId": "s",
        "toolCall": { "toolCallId": "t1", "title": title },
        "options": [
            { "optionId": "a", "name": "Allow", "kind": "allow_once" },
            { "optionId": "r", "name": "Reject", "kind": "reject_once" }
        ]
    }))
    .expect("a permission request")
}

/// The link's guest calls go to the guest: a permission answer from the request it is shown, a usage reading from the
/// `_meta` with the profile env (`ENGRAM_*` names removed), passive.
// ADR-0475 decision 19
#[test]
fn the_link_guest_answers_permissions_and_reads_usage_through_the_guest() {
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let acp = loaded.harness("acp");
    let guest = acp
        .link_guest(
            &chat("acp", &[]),
            &[
                ("ENGRAM_X".to_owned(), "1".to_owned()),
                ("NAME".to_owned(), "v".to_owned()),
            ],
        )
        .expect("a link guest");
    assert!(guest.overrides_permission());
    assert_eq!(
        guest.permission_answer(&permission_request("deny it")),
        Ok(Some("r".into()))
    );
    assert_eq!(
        guest.permission_answer(&permission_request("fine")),
        Ok(None)
    );
    let usage = guest
        .usage_from_meta(&serde_json::json!({ "limits": 1 }))
        .expect("answered")
        .expect("an observation");
    assert_eq!(usage.source, UsageSource::Passive);
    assert_eq!(usage.plan.as_deref(), Some(r#"{"limits":1}|env=NAME"#));
    assert_eq!(
        guest.usage_from_meta(&serde_json::json!({ "other": 1 })),
        Ok(None)
    );
}

/// ★A live payload never carries a live bearer into the guest★: a permission request (its tool call or an option) or a usage
///   `_meta` holding another agent's token, or this launch's own token on a launch with no MCP entry — the host's check does not
///   lean on the link's screen — is refused before the guest call: `Unavailable` (the link settles it fail-closed), and the
///   reason never names the token.
// ADR-0475 decision 3
#[test]
fn the_link_guest_refuses_a_live_payload_holding_any_live_bearer() {
    let live = Arc::new(Live::default());
    let other = live.token();
    let own = live.token();
    let loaded = Loaded::new(Some(live));
    let acp = loaded.harness("acp");
    let no_send = ControlEndpoint {
        grants: Vec::new(),
        ..chat_endpoint(&own)
    };
    let launch = acp
        .chat_launch(
            &chat("acp", &[]),
            Some(AdapterLaunch {
                node: loaded.program("adapter-acp-node"),
                script: PathBuf::from("adapter.js"),
            }),
            None,
            loaded.dir("screen-cwd"),
            Vec::new(),
            Some(&no_send),
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .expect("a chat launch");
    assert!(launch.mcp.is_none(), "the premise: no MCP entry");
    assert_eq!(
        env_value(&launch.spec.env, "ENGRAM_TOKEN"),
        Some(own.as_str()),
        "the premise: the adapter holds its own token"
    );
    let guest = acp
        .link_guest(&chat("acp", &[]), &[])
        .expect("a link guest");
    let screened = |what: &str, token: &str, answer: Result<(), HarnessCallError>| {
        assert!(
            matches!(&answer, Err(HarnessCallError::Unavailable(r)) if r.contains("secret rule") && !r.contains(token)),
            "{what}: {answer:?}"
        );
    };
    for token in [&other, &own] {
        // Reached, the guest would reject a tool call naming `deny` and read a `_meta` holding `limits`.
        screened(
            "tool call",
            token,
            guest
                .permission_answer(&permission_request(&format!("deny {token}")))
                .map(drop),
        );
        let in_option: RequestPermissionRequest = serde_json::from_value(serde_json::json!({
            "sessionId": "s",
            "toolCall": { "toolCallId": "t1", "title": "deny" },
            "options": [{ "optionId": "r", "name": token, "kind": "reject_once" }]
        }))
        .unwrap();
        screened(
            "option",
            token,
            guest.permission_answer(&in_option).map(drop),
        );
        screened(
            "_meta",
            token,
            guest
                .usage_from_meta(&serde_json::json!({ "limits": token }))
                .map(drop),
        );
    }
}

/// The child of the env-removal test (a copy of this binary running this test alone): writes its environment's names to
/// the file `ADAPTER_ENV_PROBE` names. Without that variable it does nothing.
#[test]
fn env_probe_child() {
    if let Some(path) = std::env::var_os("ADAPTER_ENV_PROBE") {
        let path = PathBuf::from(path);
        let names: Vec<String> = std::env::vars_os()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        let partial = path.with_extension("partial");
        std::fs::write(&partial, names.join("\n")).unwrap();
        std::fs::rename(&partial, &path).unwrap();
    }
}

/// The names the probe child wrote, once it has.
fn probed(path: &Path) -> Option<Vec<String>> {
    std::fs::read_to_string(path)
        .ok()
        .map(|text| text.lines().map(str::to_owned).collect())
}

/// What the removal scenario's child prints once every assertion of it passed.
const REMOVAL_SCENARIO_DONE: &str = "removal scenario: every assertion passed";

/// ★A removal reaches the inherited environment on both spawn paths★: a daemon env holding `CLAUDECODE` is not in a chat
///   child (the piped spawn of the adapter — the manifest's removal joined to the guest's) nor in a terminal child (the PTY
///   spawn — the guest's removal). The daemon env is a child of this test's own (a copy of this binary running
///   [`removal_scenario_child`] alone), so this process's environment, shared by every test thread, is never changed.
// ADR-0475 decision 3
#[test]
fn a_removal_reaches_the_child_on_both_spawn_paths() {
    let loaded = Loaded::new(None);
    let scenario = loaded.program("adapter-removal-scenario");
    let out = std::process::Command::new(&scenario)
        .args([
            "removal_scenario_child",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("ADAPTER_REMOVAL_SCENARIO", "1")
        .env("CLAUDECODE", "1")
        .env("ADAPTER_TEST_GUEST_GONE", "1")
        .output()
        .expect("the scenario child runs");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "{printed}");
    assert!(
        printed.contains(REMOVAL_SCENARIO_DONE),
        "the scenario did not run: {printed}"
    );
}

/// The scenario of [`a_removal_reaches_the_child_on_both_spawn_paths`], run in the child whose environment holds the
///   variables the launches remove. Without `ADAPTER_REMOVAL_SCENARIO` it does nothing.
#[test]
fn removal_scenario_child() {
    use engram_dashboard_agent::transport::pty::PtyTransport;
    use engram_dashboard_agent::transport::spawn_piped_for_tests;
    use engram_dashboard_agent::transport::AgentTransport;
    use engram_dashboard_base::testing::wait_until;
    use engram_dashboard_platform::env::env_key_eq;

    if std::env::var_os("ADAPTER_REMOVAL_SCENARIO").is_none() {
        return;
    }
    for name in ["CLAUDECODE", "ADAPTER_TEST_GUEST_GONE"] {
        assert!(
            std::env::var_os(name).is_some(),
            "the premise: the daemon env holds {name}"
        );
    }
    let live = Arc::new(Live::default());
    let loaded = Loaded::new(Some(live));
    let probe = loaded.program("adapter-env-probe");
    let held = |names: &[String], name: &str| names.iter().any(|n| env_key_eq(n, name));

    let chat_out = loaded.dir("probe-chat").join("env.txt");
    let launch = loaded
        .harness("acp")
        .chat_launch(
            &chat("acp", &["--exact", "--nocapture", "--test-threads=1"]),
            Some(AdapterLaunch {
                node: probe.clone(),
                script: PathBuf::from("env_probe_child"),
            }),
            None,
            loaded.dir("probe-chat-cwd"),
            vec![
                (
                    "ADAPTER_ENV_PROBE".to_owned(),
                    chat_out.to_string_lossy().into_owned(),
                ),
                (
                    "ADAPTER_GUEST_REMOVE".to_owned(),
                    "ADAPTER_TEST_GUEST_GONE".to_owned(),
                ),
            ],
            None,
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .expect("a chat launch");
    let piped = spawn_piped_for_tests(&launch.spec).expect("the piped spawn");
    assert!(
        wait_until(Duration::from_secs(60), || probed(&chat_out).is_some()),
        "the chat child never wrote its environment"
    );
    drop(piped);
    let names = probed(&chat_out).unwrap();
    assert!(
        held(&names, "ADAPTER_ENV_PROBE"),
        "the premise: the child wrote its own env"
    );
    assert!(!held(&names, "CLAUDECODE"), "the manifest's removal");
    assert!(
        !held(&names, "ADAPTER_TEST_GUEST_GONE"),
        "the guest's removal"
    );

    let terminal_out = loaded.dir("probe-terminal").join("env.txt");
    let spec = loaded
        .harness("full")
        .build_spec(
            &terminal(
                "full",
                &[
                    "env_probe_child",
                    "--exact",
                    "--nocapture",
                    "--test-threads=1",
                ],
            ),
            SpawnMode::Fresh,
            None,
            None,
            loaded.dir("probe-terminal-cwd"),
            vec![
                (
                    "ADAPTER_PROGRAM".to_owned(),
                    probe.to_string_lossy().into_owned(),
                ),
                (
                    "ADAPTER_ENV_PROBE".to_owned(),
                    terminal_out.to_string_lossy().into_owned(),
                ),
                ("ADAPTER_ENV_REMOVE".to_owned(), "CLAUDECODE".to_owned()),
            ],
            None,
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .expect("a terminal spec");
    assert_eq!(spec.env_remove, ["CLAUDECODE"]);
    let (pty, _) = PtyTransport::open(&spec, 80, 24).expect("the PTY spawn");
    assert!(
        wait_until(Duration::from_secs(60), || probed(&terminal_out).is_some()),
        "the terminal child never wrote its environment"
    );
    pty.shutdown();
    let names = probed(&terminal_out).unwrap();
    assert!(
        held(&names, "ADAPTER_ENV_PROBE"),
        "the premise: the child wrote its own env"
    );
    assert!(!held(&names, "CLAUDECODE"), "the guest's removal");
    println!("{REMOVAL_SCENARIO_DONE}");
}

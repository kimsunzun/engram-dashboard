//! The built-in plugin's real module (`plugins/builtin-agent-harnesses`, built by `node scripts/build-plugins.mjs`) in a
//! registry laid out as the daemon lays it out: its load time with an empty and a filled module cache, its harnesses'
//! routing (terminal mode → the plugin, chat mode → the native chat path its manifest names, every mode-independent
//! answer → the plugin; `RoutedHarness`'s own unit test covers every routed method with a spy), and its guest's fuel on the largest inputs one call can get (a full 8 MiB folder listing, a full
//! probe output whose upstream text the guest masks).
// ADR-0436
// ADR-0439
// ADR-0441

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_agent::backend::native::{legacy_chat, RESERVED_IDS};
use engram_dashboard_agent::backend::settings_check::{
    FolderEntry, FrontMatterError, FrontMatterParser, PathsFrontMatter, SkillFrontMatter,
    SubagentFrontMatter,
};
use engram_dashboard_agent::backend::{AgentHarness, CallCtx, HarnessCallError};
use engram_dashboard_agent::launch::{LaunchArtifacts, LaunchKit, LaunchPlan, StdLaunchFs};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent_harness_api as api;
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, LiveBearers, PluginFolders, PluginState, BUILTIN_PLUGIN_FOLDER,
    FUEL_PER_CALL,
};

/// The two built-in ids and the chat mechanism each one's manifest names.
const BUILTIN: [(&str, &str); 2] = [
    ("claude", "claude-stream-json"),
    ("codex", "codex-app-server"),
];

fn temp_root(tag: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "engram-plugin-builtin-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct NoLiveTokens;

impl LiveBearers for NoLiveTokens {
    fn appears_in(&self, _: &str) -> bool {
        false
    }
}

/// The built-in plugin copied into a fresh install folder, scanned with the daemon's reserved ids.
struct Builtin {
    registry: HarnessRegistry,
    root: PathBuf,
}

impl Builtin {
    /// Loads it with the module cache in `cache` (`None` = no cache); the time `load_modules` took comes back with it.
    fn load(cache: Option<&Path>) -> (Self, Duration) {
        let root = temp_root("load");
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins")
            .join(BUILTIN_PLUGIN_FOLDER);
        let to = root.join("install/plugins").join(BUILTIN_PLUGIN_FOLDER);
        std::fs::create_dir_all(&to).unwrap();
        std::fs::copy(source.join("plugin.toml"), to.join("plugin.toml")).unwrap();
        let wasm = source.join("harnesses.wasm");
        assert!(
            wasm.is_file(),
            "{} is missing — run: node scripts/build-plugins.mjs",
            wasm.display()
        );
        std::fs::copy(&wasm, to.join("harnesses.wasm")).unwrap();
        let folders = PluginFolders {
            install: Some(root.join("install/plugins")),
            data: root.join("data/plugins"),
            data_root: root.join("data"),
        };
        std::fs::create_dir_all(&folders.data_root).unwrap();
        let registry = HarnessRegistry::scan_reserving(
            &folders,
            &RESERVED_IDS,
            engram_dashboard_plugin_host::Trust::All,
        );
        assert!(registry.set_live_bearers(Arc::new(NoLiveTokens)));
        let engine = HostEngine::new(cache).expect("engine");
        let started = Instant::now();
        registry.load_modules(&engine);
        let took = started.elapsed();
        for (id, _) in BUILTIN {
            assert_eq!(
                registry.get(id).expect("admitted").state(),
                PluginState::Ready,
                "{id}"
            );
        }
        (Self { registry, root }, took)
    }
}

impl Drop for Builtin {
    fn drop(&mut self) {
        self.registry.shutdown();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn ctx() -> CallCtx {
    CallCtx::until(Instant::now() + Duration::from_secs(20))
}

fn launch(id: &str, mode: AgentOutputFormat) -> AgentLaunch {
    AgentLaunch::harness(id, mode, Vec::new())
}

fn empty_kit(id: &str) -> LaunchKit {
    LaunchKit {
        plan: LaunchPlan {
            backend: id.into(),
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

fn spec_of(
    harness: &dyn AgentHarness,
    command: &AgentLaunch,
    cwd: &Path,
) -> Result<(String, Vec<String>), HarnessCallError> {
    harness
        .build_spec(
            command,
            SpawnMode::Fresh,
            None,
            None,
            cwd.to_path_buf(),
            Vec::new(),
            None,
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .map(|spec| (spec.program, spec.args))
}

/// The load of the built-in module with an empty cache (a first start, an update, a wiped cache) and again with the cache
/// it filled. Printed for the record (`--nocapture`); the wait the lookup gives a loading harness is `LOADING_WAIT`.
#[test]
fn the_builtin_plugin_loads_cold_and_warm() {
    let cache = temp_root("cache");
    let (cold, cold_took) = Builtin::load(Some(&cache));
    drop(cold);
    let (warm, warm_took) = Builtin::load(Some(&cache));
    drop(warm);
    eprintln!("built-in plugin load: cold {cold_took:?}, warm {warm_took:?}");
    let _ = std::fs::remove_dir_all(&cache);
}

/// A built-in harness serves chat mode from the native chat path its manifest names and terminal mode from the plugin:
/// each launch-shaped answer is the serving side's, chat launches (which the plugin refuses) are the native ones, and the
/// mode-independent answers are the plugin's — equal to the native chat path's today (ADR-0441).
#[test]
fn a_builtin_harness_routes_chat_to_the_native_path_and_terminal_to_the_plugin() {
    let (builtin, _) = Builtin::load(None);
    let cwd = builtin.root.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    for (id, word) in BUILTIN {
        let routed = builtin.registry.agent_harness(id).expect("admitted");
        let plugin = builtin.registry.get(id).expect("admitted");
        let native = legacy_chat(word).expect(word);
        assert_eq!(
            builtin.registry.launch_modes(id),
            ["terminal", "chat"],
            "{id}"
        );
        let chat = launch(id, AgentOutputFormat::StreamJson);
        let terminal = launch(id, AgentOutputFormat::Terminal);
        for (command, serving) in [
            (&chat, native.as_ref()),
            (&terminal, &plugin as &dyn AgentHarness),
        ] {
            let at = format!("{id} {:?}", command.mode());
            assert_eq!(
                routed.transport_shape(command),
                serving.transport_shape(command),
                "{at}"
            );
            assert_eq!(
                routed.input_encoder(command),
                serving.input_encoder(command),
                "{at}"
            );
            assert_eq!(
                routed.declares_link(command),
                serving.declares_link(command),
                "{at}"
            );
            assert_eq!(
                routed.output_decoder(command).is_some(),
                serving.output_decoder(command).is_some(),
                "{at}"
            );
            assert_eq!(
                routed.assigns_session_id(command),
                serving.assigns_session_id(command),
                "{at}"
            );
            assert_eq!(
                routed.can_resume_stored_session(command),
                serving.can_resume_stored_session(command),
                "{at}"
            );
            assert_eq!(
                format!("{:?}", routed.capabilities(command)),
                format!("{:?}", serving.capabilities(command)),
                "{at}"
            );
        }
        // Premise: the two modes differ for this id, so the answers above tell the two sides apart.
        assert_ne!(
            routed.transport_shape(&chat),
            routed.transport_shape(&terminal),
            "{id}"
        );

        // The plugin refuses chat; the routed harness launches and materializes it the native way.
        let refused = spec_of(&plugin, &chat, &cwd).expect_err("the plugin has no chat mode");
        assert!(refused.reason().contains("chat mode"), "{id}: {refused}");
        match (
            spec_of(routed.as_ref(), &chat, &cwd),
            spec_of(native.as_ref(), &chat, &cwd),
        ) {
            (Ok(routed), Ok(native)) => assert_eq!(routed, native, "{id}"),
            (Err(routed), Err(native)) => assert_eq!(routed, native, "{id}"),
            other => panic!("{id}: the routed chat launch is not the native one: {other:?}"),
        }
        let kit = empty_kit(id);
        assert!(
            AgentHarness::materialize(&plugin, &chat, &kit, &cwd, &StdLaunchFs, &ctx()).is_err(),
            "{id}: the plugin refuses a chat materialize"
        );
        assert_eq!(
            routed
                .materialize(&chat, &kit, &cwd, &StdLaunchFs, &ctx())
                .map(|a| a.real),
            native
                .materialize(&chat, &kit, &cwd, &StdLaunchFs, &ctx())
                .map(|a| a.real),
            "{id}"
        );

        // Mode-independent answers: the plugin's, which equal the native chat path's.
        let axes = |h: &dyn AgentHarness| {
            (
                h.supports_control_channel(),
                h.accepts_mcp_config(),
                h.writes_mcp_config_file(),
                h.reads_messages(),
                h.uses_mail(),
            )
        };
        assert_eq!(axes(routed.as_ref()), axes(&plugin), "{id}");
        assert_eq!(axes(routed.as_ref()), axes(native.as_ref()), "{id}");
        let evidence =
            "No conversation found with session ID: 8b1c — no rollout found for thread id";
        assert_eq!(
            routed.resume_failure_kind(evidence, &ctx()),
            AgentHarness::resume_failure_kind(&plugin, evidence, &ctx()),
            "{id}"
        );
        assert_eq!(
            routed.resume_failure_kind(evidence, &ctx()),
            native.resume_failure_kind(evidence, &ctx()),
            "{id}"
        );
        let view = routed
            .settings_view(&ctx())
            .expect("answered")
            .expect("a view");
        assert_eq!(view.backend(), id);
        // The guest's prober keeps the native one's policy — the daemon's default usage policy is tied to the native
        //   probers (daemon `harnesses` tests).
        let probe = routed
            .usage_probe(&ctx())
            .expect("answered")
            .expect("a prober");
        let native_probe =
            engram_dashboard_agent::backend::usage_probe_for(id).expect("a native prober");
        assert_eq!(probe.policy(), native_probe.policy(), "{id}");

        // Terminal mode: the routed launch and materialize are the plugin's.
        assert_eq!(
            spec_of(routed.as_ref(), &terminal, &cwd),
            spec_of(&plugin, &terminal, &cwd),
            "{id}"
        );
        assert_eq!(
            routed.materialize(&terminal, &kit, &cwd, &StdLaunchFs, &ctx()),
            AgentHarness::materialize(&plugin, &terminal, &kit, &cwd, &StdLaunchFs, &ctx()),
            "{id}"
        );
    }

    // With the plugin's queue shut every guest call fails: a terminal launch and materialize still reaching the plugin
    //   fail, while the chat ones — the native path's — answer as before.
    builtin.registry.shutdown();
    for (id, word) in BUILTIN {
        let routed = builtin.registry.agent_harness(id).expect("admitted");
        let native = legacy_chat(word).expect(word);
        let chat = launch(id, AgentOutputFormat::StreamJson);
        let terminal = launch(id, AgentOutputFormat::Terminal);
        let kit = empty_kit(id);
        assert!(
            spec_of(routed.as_ref(), &terminal, &cwd).is_err(),
            "{id}: the terminal launch did not reach the plugin"
        );
        assert!(
            routed
                .materialize(&terminal, &kit, &cwd, &StdLaunchFs, &ctx())
                .is_err(),
            "{id}: the terminal materialize did not reach the plugin"
        );
        assert_eq!(
            spec_of(routed.as_ref(), &chat, &cwd),
            spec_of(native.as_ref(), &chat, &cwd),
            "{id}"
        );
        assert_eq!(
            routed
                .materialize(&chat, &kit, &cwd, &StdLaunchFs, &ctx())
                .map(|a| a.real),
            native
                .materialize(&chat, &kit, &cwd, &StdLaunchFs, &ctx())
                .map(|a| a.real),
            "{id}"
        );
    }
}

struct NoParser;

impl FrontMatterParser for NoParser {
    fn paths(&self, _: &str) -> Result<PathsFrontMatter, FrontMatterError> {
        unreachable!("the guest parses front matter itself")
    }
    fn subagent(&self, _: &str) -> Result<SubagentFrontMatter, FrontMatterError> {
        unreachable!("the guest parses front matter itself")
    }
    fn skill(&self, _: &str) -> Result<SkillFrontMatter, FrontMatterError> {
        unreachable!("the guest parses front matter itself")
    }
    fn is_yaml_value(&self, _: &str) -> bool {
        unreachable!("the guest parses front matter itself")
    }
}

/// The guest's folder walk on a listing filled to the 8 MiB cap — many entries of the kinds both harnesses load, with
/// front matter to parse — stays under half the fuel of one call, in both modes.
#[test]
fn a_full_size_folder_listing_stays_well_within_the_builtin_guests_fuel() {
    let (builtin, _) = Builtin::load(None);
    let mut entries = Vec::new();
    for i in 0..2_000 {
        entries.push(FolderEntry::File(PathBuf::from(format!(
            ".claude/rules/r{i}.md"
        ))));
        entries.push(FolderEntry::File(PathBuf::from(format!(
            ".claude/skills/s{i}/SKILL.md"
        ))));
        entries.push(FolderEntry::File(PathBuf::from(format!(
            ".agents/skills/a{i}/SKILL.md"
        ))));
        entries.push(FolderEntry::File(PathBuf::from(format!(
            "sub{i}/AGENTS.md"
        ))));
    }
    entries.push(FolderEntry::File(PathBuf::from("CLAUDE.md")));
    entries.push(FolderEntry::File(PathBuf::from("AGENTS.md")));
    let body = "word ".repeat(200);
    let read = |path: &Path| -> std::io::Result<String> {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Ok(format!(
            "---\nname: {name}\ndescription: d\npaths: [\"src/**\", \"lib/**\"]\n---\n{body}"
        ))
    };
    for (id, _) in BUILTIN {
        let plugin = builtin.registry.get(id).expect("admitted");
        let view = plugin
            .settings_view(&ctx())
            .expect("answered")
            .expect("a view");
        for mode in [AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson] {
            let started = Instant::now();
            view.folder_load_set(&entries, &read, &NoParser, mode, &ctx())
                .unwrap_or_else(|e| panic!("{id} {mode:?}: {e}"));
            let fuel = plugin.last_fuel_used();
            eprintln!(
                "{id} {mode:?} folder-load-set: {fuel} fuel, {:?}",
                started.elapsed()
            );
            assert!(
                fuel > 0 && fuel < FUEL_PER_CALL / 2,
                "{id} {mode:?}: used {fuel} of {FUEL_PER_CALL} fuel"
            );
        }
    }
}

/// The guest's `usage-parse` on a probe output at the host's stdout cap, whose answer line carries an upstream text made of
/// repeated token heads (the masking path), stays under half the fuel of one call.
#[test]
fn a_full_size_probe_output_with_a_masked_upstream_text_stays_well_within_the_fuel() {
    let (builtin, _) = Builtin::load(None);
    let filler = "x".repeat(1_000);
    let mut lines: Vec<String> = (0..3_500).map(|_| filler.clone()).collect();
    let upstream = "AKIA".repeat(64 * 1024);
    // claude's answer line: an error response to its request, the error text upstream.
    lines.push(format!(
        "{{\"type\":\"control_response\",\"response\":{{\"subtype\":\"error\",\"request_id\":\"9d3f1c6e-2b7a-4e85-a0c4-6f1e8b2d7a53\",\"error\":\"{upstream}\"}}}}"
    ));
    for (id, _) in BUILTIN {
        let plugin = builtin.registry.get(id).expect("admitted");
        let output = api::ProbeOutput {
            stdout_lines: lines.clone(),
            exit: Some(api::ProbeExit {
                code: Some(1),
                not_installed: false,
            }),
            timed_out_step: None,
            eof_step: None,
            write_error: None,
            read_error: None,
            stderr_lines: 0,
        };
        let started = Instant::now();
        let answer = plugin
            .raw_usage_parse(output, Instant::now() + Duration::from_secs(20))
            .expect("the built-in guest answers usage-parse");
        assert!(answer.is_ok(), "{id}: the call ran: {answer:?}");
        let fuel = plugin.last_fuel_used();
        eprintln!("{id} usage-parse: {fuel} fuel, {:?}", started.elapsed());
        assert!(
            fuel > 0 && fuel < FUEL_PER_CALL / 2,
            "{id}: used {fuel} of {FUEL_PER_CALL} fuel"
        );
    }
}

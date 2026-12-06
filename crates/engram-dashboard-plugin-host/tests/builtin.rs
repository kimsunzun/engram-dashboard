//! The built-in plugin's real module (`plugins/builtin-agent-harnesses`, built by `node scripts/build-plugins.mjs`) in a
//! registry laid out as the daemon lays it out: its load time with an empty and a filled module cache, its harnesses'
//! routing (terminal mode → the plugin, chat mode → the native chat path its manifest names, every mode-independent
//! answer → the plugin; `RoutedHarness`'s own unit test covers every routed method with a spy), its guest's budgets —
//! fuel and the store limits (runtime `FUEL_PER_CALL`, `MEMORY_LIMIT`, `MAX_*`) — on the largest inputs one call can
//! get (folder listings at the 8 MiB cap, a full probe output whose upstream text the guest masks, a large real kit,
//! every settings export), the terminal argv golden replayed, codex's session-id capture on a real process tree, and
//! codex's working-folder check against its materialize.
// ADR-0436
// ADR-0439
// ADR-0441

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_agent::backend::hooks::HookRef;
use engram_dashboard_agent::backend::native::legacy_chat;
use engram_dashboard_agent::backend::settings_check::{
    CommandLine, FolderEntry, FrontMatterError, FrontMatterParser, NativePlaces, PathsFrontMatter,
    SkillFrontMatter, SubagentFrontMatter, UnsureWhy,
};
use engram_dashboard_agent::backend::{AgentHarness, CallCtx, HarnessCallError, SessionIdSink};
use engram_dashboard_agent::launch::{
    LaunchArtifacts, LaunchKit, LaunchPlan, RawSetting, SkillRef, StdLaunchFs,
};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::types::CommandSpec;
use engram_dashboard_agent_harness_api as api;
use engram_dashboard_platform::process::ProcessIdentity;
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, LiveBearers, PluginFolders, PluginHarness, PluginState,
    BUILTIN_PLUGIN_FOLDER, FOLDER_LISTING_PARTIAL, FUEL_PER_CALL, MAX_INSTANCES, MAX_MEMORIES,
    MAX_TABLES, MAX_TABLE_ELEMENTS, MEMORY_LIMIT,
};
use serde_json::{json, Value};

/// The ids the daemon reserves for the built-in plugin — daemon `harnesses::RESERVED_IDS`, which this crate cannot reach,
///   derived the way the daemon's own test pins that list: the built-in harness ids (the native registrations) and the
///   program word.
fn reserved_ids() -> Vec<&'static str> {
    engram_dashboard_agent::backend::native::registrations()
        .iter()
        .map(|r| r.id)
        .chain([engram_dashboard_agent::profile::PROGRAM_WORD])
        .collect()
}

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

/// The repo's built-in plugin folder (`plugins/builtin-agent-harnesses`).
fn builtin_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins")
        .join(BUILTIN_PLUGIN_FOLDER)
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
        let source = builtin_folder();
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
            &reserved_ids(),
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

/// The usage golden the built-in guest's tests replay (agent `tests/fixtures/harness-golden/usage-parse.json`).
fn usage_golden() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../engram-dashboard-agent/tests/fixtures/harness-golden/usage-parse.json"
    ))
    .expect("the usage golden")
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
        // The guest's prober reports the policy the usage golden pins (the daemon's default usage policy is tied to the
        //   same values — daemon `harnesses` tests) and the key the usage wire maps this id's word to (S52.6).
        let probe = routed
            .usage_probe(&ctx())
            .expect("answered")
            .expect("a prober");
        let spec = &usage_golden()["constants"]["probe_specs"][id];
        let ms = |field: &str| {
            Duration::from_millis(
                spec[field]
                    .as_u64()
                    .unwrap_or_else(|| panic!("{id} {field}")),
            )
        };
        assert_eq!(probe.policy().cooldown, ms("cooldown_ms"), "{id}");
        assert_eq!(probe.policy().timeout, ms("timeout_ms"), "{id}");
        assert_eq!(
            Some(probe.key()),
            engram_dashboard_agent::backend::usage_vendor_key(id),
            "{id}"
        );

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

/// Prints the fuel of `plugin`'s last guest call and its store's size after it, and asserts each stays within half its
///   limit (runtime `FUEL_PER_CALL`, `MEMORY_LIMIT`, `MAX_TABLE_ELEMENTS`). A store lives across the calls of one test
///   (as across a plugin's calls in the daemon), so its size is the high-water mark of every call it served so far.
fn assert_well_within_budgets(plugin: &PluginHarness, call: &str, took: Duration) {
    let fuel = plugin.last_fuel_used();
    let store = plugin.last_store_use();
    eprintln!(
        "{call}: {fuel} fuel, store {} bytes of linear memory, {} table elements, {took:?}",
        store.memory_bytes, store.table_elements
    );
    assert!(
        fuel > 0 && fuel < FUEL_PER_CALL / 2,
        "{call}: used {fuel} of {FUEL_PER_CALL} fuel"
    );
    assert!(
        store.memory_bytes > 0 && store.memory_bytes <= MEMORY_LIMIT / 2,
        "{call}: the store holds {} of {MEMORY_LIMIT} bytes",
        store.memory_bytes
    );
    assert!(
        store.table_elements > 0 && store.table_elements <= MAX_TABLE_ELEMENTS / 2,
        "{call}: a table holds {} of {MAX_TABLE_ELEMENTS} elements",
        store.table_elements
    );
}

/// The guest's folder walk on the largest listings one call gets, in both modes, stays within half of every budget: 8,002
///   entries of the kinds both harnesses load, each a file with front matter to parse (the 8 MiB cap cuts the last texts),
///   then five files whose texts fill the cap — every text passed whole.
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
    let read_many = |path: &Path| -> std::io::Result<String> {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Ok(format!(
            "---\nname: {name}\ndescription: d\npaths: [\"src/**\", \"lib/**\"]\n---\n{body}"
        ))
    };
    let large = [
        "CLAUDE.md",
        "AGENTS.md",
        ".claude/rules/large.md",
        ".claude/skills/large/SKILL.md",
        ".agents/skills/large/SKILL.md",
    ]
    .map(|path| FolderEntry::File(PathBuf::from(path)));
    // Five texts of 1.6 MB: 8.0 MB of text, the rest of the 8 MiB cap left for the record around them.
    let large_text = format!(
        "---\nname: large\ndescription: d\n---\n{}",
        "word ".repeat(320_000)
    );
    let read_large = |_: &Path| -> std::io::Result<String> { Ok(large_text.clone()) };
    // (name, entries, read, every text passes whole)
    type Listing<'a> = (
        &'a str,
        &'a [FolderEntry],
        &'a dyn Fn(&Path) -> std::io::Result<String>,
        bool,
    );
    let listings: [Listing; 2] = [
        ("8,002 entries", &entries, &read_many, false),
        ("five texts at the cap", &large, &read_large, true),
    ];
    for (listing, entries, read, whole) in listings {
        for (id, _) in BUILTIN {
            let plugin = builtin.registry.get(id).expect("admitted");
            let view = plugin
                .settings_view(&ctx())
                .expect("answered")
                .expect("a view");
            for mode in [AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson] {
                let started = Instant::now();
                let set = view
                    .folder_load_set(entries, read, &NoParser, mode, &ctx())
                    .unwrap_or_else(|e| panic!("{id} {mode:?}: {e}"));
                assert_well_within_budgets(
                    &plugin,
                    &format!("{id} {mode:?} folder-load-set ({listing})"),
                    started.elapsed(),
                );
                if whole {
                    let partial = UnsureWhy::Unreadable(FOLDER_LISTING_PARTIAL.to_owned());
                    assert!(
                        set.unsure.iter().all(|row| row.why != partial),
                        "{id} {mode:?}: the cap cut a text of the listing meant to fit: {:?}",
                        set.unsure
                    );
                }
            }
        }
    }
}

/// The guest's `usage-parse` on a probe output at the host's stdout cap, whose answer line carries an upstream text made of
/// repeated token heads (the masking path), stays within half of every budget.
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
        assert_well_within_budgets(&plugin, &format!("{id} usage-parse"), started.elapsed());
    }
}

/// The core instances, memories and tables instantiating `component` puts in a store, as wasmtime counts them against
///   the store limits: one instance per core module instantiation, with the memories and tables that module defines
///   (wasmtime `StoreOpaque::bump_resource_counts`). Read for a flat component — a nested component panics, its module
///   index space is not tracked here.
fn store_counts(component: &[u8]) -> (usize, usize, usize) {
    use wasmtime::wasmparser::{Encoding, Instance, Parser, Payload};
    // Each module defined so far, by module index: (memories, tables). `open` = the module or component being read
    //   (`None` = the component).
    let mut modules: Vec<(usize, usize)> = Vec::new();
    let mut open: Vec<Option<(usize, usize)>> = Vec::new();
    let (mut instances, mut memories, mut tables) = (0, 0, 0);
    for payload in Parser::new(0).parse_all(component) {
        match payload.expect("the built-in module parses") {
            Payload::Version {
                encoding: Encoding::Component,
                ..
            } => {
                assert!(open.is_empty(), "a nested component — count it by hand");
                open.push(None);
            }
            Payload::Version {
                encoding: Encoding::Module,
                ..
            } => open.push(Some((0, 0))),
            Payload::MemorySection(section) => {
                if let Some(Some(module)) = open.last_mut() {
                    module.0 += section.count() as usize;
                }
            }
            Payload::TableSection(section) => {
                if let Some(Some(module)) = open.last_mut() {
                    module.1 += section.count() as usize;
                }
            }
            Payload::InstanceSection(section) => {
                for instance in section {
                    if let Instance::Instantiate { module_index, .. } =
                        instance.expect("a core instance")
                    {
                        let (m, t) = modules[module_index as usize];
                        instances += 1;
                        memories += m;
                        tables += t;
                    }
                }
            }
            Payload::End(_) => {
                if let Some(Some(module)) = open.pop() {
                    modules.push(module);
                }
            }
            _ => {}
        }
    }
    (instances, memories, tables)
}

/// The built-in module's store counts stay within half of the limits (runtime `MAX_INSTANCES`, `MAX_MEMORIES`,
///   `MAX_TABLES`): wasmtime counts them once per instantiation, and a store instantiates the component once.
#[test]
fn the_builtin_module_instantiates_well_within_the_store_counts() {
    let wasm = std::fs::read(builtin_folder().join("harnesses.wasm"))
        .expect("harnesses.wasm — run: node scripts/build-plugins.mjs");
    let (instances, memories, tables) = store_counts(&wasm);
    eprintln!(
        "built-in module store counts: {instances} instances, {memories} memories, {tables} tables"
    );
    assert!(
        instances > 0 && instances <= MAX_INSTANCES / 2,
        "{instances} of {MAX_INSTANCES} instances"
    );
    assert!(
        memories > 0 && memories <= MAX_MEMORIES / 2,
        "{memories} of {MAX_MEMORIES} memories"
    );
    assert!(tables <= MAX_TABLES / 2, "{tables} of {MAX_TABLES} tables");
}

/// A folder holding a fake `claude` and `codex` to put on a launch's PATH — a script shim on Windows, so a launch is a
///   `cmd.exe /d /v:off /s /c` console line. OS-neutral without an OS `cfg` (CI platform gates 4 and 6): the OS answer
///   comes from the platform crate, and the execute bit from `chmod`.
fn fake_programs(root: &Path) -> PathBuf {
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let windows = engram_dashboard_platform::os::windows_paths();
    for (id, _) in BUILTIN {
        let name = if windows {
            format!("{id}.cmd")
        } else {
            id.to_string()
        };
        std::fs::write(bin.join(&name), "").unwrap();
        if !windows {
            let status = std::process::Command::new("chmod")
                .arg("755")
                .arg(bin.join(&name))
                .status()
                .expect("chmod");
            assert!(status.success(), "chmod {name}");
        }
    }
    bin
}

/// A hook component in its own folder under `root`: two events, one command each.
fn hook_component(root: &Path, i: usize) -> HookRef {
    let dir = root.join("hooks").join(format!("h{i}"));
    std::fs::create_dir_all(&dir).unwrap();
    let Value::Object(definition) = json!({
        "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": format!("echo pre-{i}"), "timeout": 30}]}],
        "Stop": [{"hooks": [{"type": "command", "command": format!("echo stop-{i}")}]}],
    }) else {
        unreachable!()
    };
    HookRef {
        path: format!("library/hooks/h{i}"),
        dir,
        definition,
    }
}

/// A real kit under `root`: `hooks` hook components, `skills` library skills, `settings` raw settings (each `raw`'s
///   value), `folders` folder entries, and the instructions file holding `instructions`.
fn real_kit(
    id: &str,
    root: &Path,
    hooks: usize,
    skills: usize,
    settings: Vec<Value>,
    folders: usize,
    instructions: &str,
) -> LaunchKit {
    let volatile = root.join("launch");
    std::fs::create_dir_all(&volatile).unwrap();
    let instructions_file = volatile.join("instructions.md");
    std::fs::write(&instructions_file, instructions).unwrap();
    let skills = (0..skills)
        .map(|i| {
            let dir = root.join("skills").join(format!("s{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("SKILL.md"),
                format!("---\nname: skill-{i}\ndescription: d\n---\n"),
            )
            .unwrap();
            SkillRef {
                name: format!("skill-{i}"),
                dir,
            }
        })
        .collect();
    let folders = (0..folders)
        .map(|i| {
            let dir = root.join("folders").join(format!("f{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            dir
        })
        .collect();
    let mut kit = empty_kit(id);
    kit.plan.real = true;
    kit.plan.include_priming = true;
    kit.plan.hooks = (0..hooks).map(|i| hook_component(root, i)).collect();
    kit.plan.raw_settings = settings
        .into_iter()
        .enumerate()
        .map(|(i, value)| RawSetting {
            preset: format!("library/p{i}.yaml"),
            source: format!("library/s{i}.json"),
            line: Some(1),
            value,
        })
        .collect();
    kit.plan.folders = folders;
    kit.volatile_dir = Some(volatile);
    kit.instructions_file = Some(instructions_file);
    kit.skills = skills;
    kit
}

/// `materialize` and the terminal launch (WIT `terminal-launch`) on a large real kit stay within half of every budget:
///   claude — 40 hook components, 200 skills, 20 settings assets, 20 folder entries and a 256 KiB instructions file;
///   codex — 64 hook components first (over its terminal line's budget: the guest assembles every line, then refuses),
///   then the most components, halving, whose line fits, launched.
#[test]
fn a_large_real_kit_stays_well_within_the_builtin_guests_budgets() {
    let (builtin, _) = Builtin::load(None);
    let bin = fake_programs(&builtin.root);
    let env = vec![(
        "PATH".to_string(),
        std::env::join_paths([&bin]).unwrap().into_string().unwrap(),
    )];
    let cwd = builtin.root.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let terminal_launch = |id: &str, kit: &LaunchKit| {
        let plugin = builtin.registry.get(id).expect("admitted");
        let command = launch(id, AgentOutputFormat::Terminal);
        let started = Instant::now();
        let artifacts =
            AgentHarness::materialize(&plugin, &command, kit, &cwd, &StdLaunchFs, &ctx());
        let took = started.elapsed();
        (plugin, command, artifacts, took)
    };

    let settings = (0..20)
        .map(|i| {
            let env: serde_json::Map<String, Value> = (0..50)
                .map(|j| (format!("ENGRAM_LIVE_{i}_{j}"), json!("value")))
                .collect();
            json!({ "env": env, "permissions": { "allow": [format!("Bash(echo {i})")] } })
        })
        .collect();
    let instructions = "You are an Engram agent.\n".repeat(10_486);
    let kit = real_kit(
        "claude",
        &builtin.root.join("claude-kit"),
        40,
        200,
        settings,
        20,
        &instructions,
    );
    let (plugin, command, artifacts, took) = terminal_launch("claude", &kit);
    let artifacts = artifacts.unwrap_or_else(|e| panic!("claude materialize: {e}"));
    assert_well_within_budgets(&plugin, "claude materialize (large kit)", took);
    let started = Instant::now();
    AgentHarness::build_spec(
        &plugin,
        &command,
        SpawnMode::Fresh,
        Some(GOLDEN_FRESH_SID),
        None,
        cwd.clone(),
        env.clone(),
        None,
        &artifacts,
        &ctx(),
    )
    .unwrap_or_else(|e| panic!("claude terminal-launch: {e}"));
    assert_well_within_budgets(
        &plugin,
        "claude terminal-launch (large kit)",
        started.elapsed(),
    );

    let codex_kit = |hooks: usize| {
        real_kit(
            "codex",
            &builtin.root.join(format!("codex-kit-{hooks}")),
            hooks,
            0,
            vec![json!(["model=o3", "model_reasoning_effort=low"])],
            0,
            "You are an Engram agent. Reply with eg_send.",
        )
    };
    let mut hooks = 64;
    let (plugin, command, refused, took) = terminal_launch("codex", &codex_kit(hooks));
    let refused = refused.expect_err("64 hook components overflow the codex terminal line");
    assert!(
        refused.reason().contains("command-line-too-long"),
        "codex: {refused}"
    );
    assert_well_within_budgets(
        &plugin,
        "codex materialize (64 hook components, refused)",
        took,
    );
    let artifacts = loop {
        hooks /= 2;
        assert!(
            hooks > 0,
            "no number of hook components fits the codex terminal line"
        );
        let (_, _, artifacts, took) = terminal_launch("codex", &codex_kit(hooks));
        if let Ok(artifacts) = artifacts {
            assert_well_within_budgets(
                &plugin,
                &format!("codex materialize ({hooks} hook components)"),
                took,
            );
            break artifacts;
        }
    };
    let started = Instant::now();
    AgentHarness::build_spec(
        &plugin,
        &command,
        SpawnMode::Fresh,
        None,
        None,
        cwd.clone(),
        env,
        None,
        &artifacts,
        &ctx(),
    )
    .unwrap_or_else(|e| panic!("codex terminal-launch: {e}"));
    assert_well_within_budgets(
        &plugin,
        &format!("codex terminal-launch ({hooks} hook components)"),
        started.elapsed(),
    );
}

/// Every `settings-*` export of the WIT (all 13) is answered by each built-in harness's guest and stays within half of
///   every budget, in both modes where the export takes one.
#[test]
fn every_builtin_settings_call_stays_well_within_the_budgets() {
    let (builtin, _) = Builtin::load(None);
    let cwd = builtin.root.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let entries = [
        "CLAUDE.md",
        "AGENTS.md",
        ".claude/rules/r.md",
        ".claude/skills/s/SKILL.md",
        ".agents/skills/a/SKILL.md",
    ]
    .map(|path| FolderEntry::File(PathBuf::from(path)));
    let skill = "---\nname: s\ndescription: d\npaths: [\"src/**\"]\n---\nbody\n";
    let read = |_: &Path| -> std::io::Result<String> { Ok(skill.to_owned()) };
    let no_env = |_: &str| -> Option<String> { None };
    for (id, _) in BUILTIN {
        let plugin = builtin.registry.get(id).expect("admitted");
        let view = plugin
            .settings_view(&ctx())
            .expect("answered")
            .expect("a view");
        let raw = match id {
            "claude" => json!({ "model": "opus", "env": { "A": "1" } }),
            _ => json!(["model=o3"]),
        };
        let mut answered = std::collections::BTreeSet::new();
        let mut measure =
            |export: &'static str, mode: Option<AgentOutputFormat>, call: &dyn Fn()| {
                assert!(
                    plugin.overrides(export),
                    "{id}: the guest does not answer {export}"
                );
                let started = Instant::now();
                call();
                let at = match mode {
                    Some(mode) => format!("{id} {mode:?} {export}"),
                    None => format!("{id} {export}"),
                };
                assert_well_within_budgets(&plugin, &at, started.elapsed());
                answered.insert(export);
            };
        for mode in [AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson] {
            let m = Some(mode);
            measure("settings-loads", m, &|| {
                view.loads(mode, &ctx()).expect("loads");
            });
            measure("settings-accepts-skill-name", m, &|| {
                view.accepts_skill_name("skill-a", mode, &ctx())
                    .expect("accepts-skill-name");
            });
            measure("settings-working-folder-blocks", m, &|| {
                view.working_folder_blocks(&cwd, mode, &ctx())
                    .expect("working-folder-blocks");
            });
            measure("settings-notice-codes", m, &|| {
                view.notice_codes(mode, &ctx()).expect("notice-codes");
            });
            measure("settings-folder-listing-at-launch", m, &|| {
                view.folder_listing_at_launch(mode, &ctx())
                    .expect("folder-listing-at-launch");
            });
            measure("settings-instructions-append", m, &|| {
                view.instructions_append(mode, &ctx())
                    .expect("instructions-append");
            });
            measure("settings-folder-load-set", m, &|| {
                view.folder_load_set(&entries, &read, &NoParser, mode, &ctx())
                    .expect("folder-load-set");
            });
            measure("settings-skill-format", m, &|| {
                view.skill_format("SKILL.md", "s", skill, &NoParser, mode, &ctx())
                    .expect("skill-format");
            });
            measure("settings-native-skill-roots", m, &|| {
                let places = NativePlaces {
                    home: &builtin.root,
                    cwd: &cwd,
                    env: &no_env,
                    profile_env: &[],
                };
                view.native_skill_roots(&places, mode, &ctx())
                    .expect("native-skill-roots");
            });
            measure("settings-command-line-fits", m, &|| {
                let line = CommandLine {
                    mode,
                    cwd: &cwd,
                    extra_args: &[],
                    config_args: &[],
                    config_origins: &[],
                    hooks: &[],
                    instructions: None,
                };
                view.command_line_fits(&line, &ctx())
                    .expect("command-line-fits")
                    .expect("an empty line fits");
            });
        }
        measure("settings-folder-entry-blocks", None, &|| {
            view.folder_entry_blocks(&cwd, &ctx())
                .expect("folder-entry-blocks");
        });
        measure("settings-command-line-args", None, &|| {
            view.command_line_args(&raw, &ctx())
                .expect("command-line-args")
                .expect("a plain setting");
        });
        measure("settings-root-skills", None, &|| {
            view.root_skills(&entries, &read, &NoParser, &ctx())
                .expect("root-skills");
        });
        assert_eq!(
            answered.len(),
            13,
            "{id}: every settings export: {answered:?}"
        );
    }
}

// ── The argv golden's terminal cases, replayed against the built-in plugin (S52.3b chunk 7) ─────────────────────────

/// One case of agent `tests/fixtures/launch_argv_golden.json` — recorded from the native terminal mode before it went, the
///   console wrapping taken off (`console`), PATH written with `;`.
#[derive(serde::Deserialize)]
struct ArgvCase {
    case: String,
    program: String,
    args: Vec<String>,
    env: Vec<(String, String)>,
    cwd: String,
}

const GOLDEN_FRESH_SID: uuid::Uuid =
    uuid::Uuid::from_u128(0x1111_1111_1111_4111_8111_1111_1111_1111);
const GOLDEN_STORED_SID: uuid::Uuid =
    uuid::Uuid::from_u128(0x2222_2222_2222_4222_8222_2222_2222_2222);

/// The control endpoint shapes of the golden (agent `tests/launch_argv_golden.rs` `full_endpoint` and its variants).
fn golden_endpoint(shape: &str) -> engram_dashboard_agent::types::ControlEndpoint {
    use engram_dashboard_agent::types::{ControlEndpoint, ToolGrant};
    let send = ToolGrant::Mcp {
        server: "engram".to_string(),
        tool: "eg_send".to_string(),
    };
    let full = ControlEndpoint {
        agent_id: uuid::Uuid::from_u128(0x3333_3333_3333_4333_8333_3333_3333_3333),
        epoch: 7,
        url: "http://127.0.0.1:47000/mcp".to_string(),
        token: "golden-token".to_string(),
        config_path: Some(PathBuf::from("/golden/mcp/agent.mcp.json")),
        send_exe: Some(PathBuf::from("/golden/bin/engram.exe")),
        mail_allowed: false,
        grants: vec![
            send.clone(),
            ToolGrant::Cli {
                exe: "engram".to_string(),
            },
        ],
    };
    match shape {
        "claude/endpoint" => full,
        "claude/endpoint-mcp-grant-only" => ControlEndpoint {
            grants: vec![send],
            ..full
        },
        "codex/endpoint" => ControlEndpoint {
            config_path: None,
            grants: vec![send],
            ..full
        },
        other => panic!("no golden endpoint shape {other}"),
    }
}

/// PATH as the golden writes it — entries joined with `;`, the fake-program folder `bin` left out.
fn golden_path(value: &str, bin: &Path) -> String {
    std::env::split_paths(value)
        .filter(|entry| entry != bin)
        .map(|entry| entry.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(";")
}

/// The built-in plugin reproduces every terminal case of the native argv golden through `build_spec` — program, arguments,
///   env and working folder — with the program resolved and wrapped the way every plugin launch is (a fake `claude` /
///   `codex` on PATH: a script shim on Windows, so the launch is a `cmd.exe /d /v:off /s /c` console line, the wrapping
///   the golden's unwrapped form does not show).
#[test]
fn the_builtin_terminal_launches_reproduce_the_native_argv_golden() {
    use engram_dashboard_platform::shell::{launch_command, resolve_program};
    let golden: Vec<ArgvCase> = serde_json::from_str(include_str!(
        "../../engram-dashboard-agent/tests/fixtures/launch_argv_golden.json"
    ))
    .expect("the argv golden");
    let (builtin, _) = Builtin::load(None);
    let bin = fake_programs(&builtin.root);
    let windows = engram_dashboard_platform::os::windows_paths();
    let mut replayed = 0;
    for case in golden
        .iter()
        .filter(|g| g.case.starts_with("claude-terminal/") || g.case.starts_with("codex-terminal/"))
    {
        let mut parts = case.case.split('/');
        let (head, mode, endpoint) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        let id = head.trim_end_matches("-terminal");
        let extra: Vec<String> = match id {
            "claude" => vec!["--model".into(), "golden-model".into()],
            _ => vec!["-c".into(), "model=golden-model".into()],
        };
        let command = AgentLaunch::harness(id, AgentOutputFormat::Terminal, extra);
        let plugin = builtin.registry.get(id).expect("admitted");
        let spawn_mode = if mode == "resume" {
            SpawnMode::Resume
        } else {
            SpawnMode::Fresh
        };
        let session_id = plugin
            .assigns_session_id(&command)
            .then_some(match spawn_mode {
                SpawnMode::Fresh => GOLDEN_FRESH_SID,
                SpawnMode::Resume => GOLDEN_STORED_SID,
            });
        let resume_session_id = (spawn_mode == SpawnMode::Resume
            && plugin.can_resume_stored_session(&command))
        .then_some(GOLDEN_STORED_SID);
        let control =
            (endpoint != "no-endpoint").then(|| golden_endpoint(&format!("{id}/{endpoint}")));
        let path = std::env::join_paths(
            std::iter::once(bin.clone()).chain(["/golden/sys", "/golden/tools"].map(PathBuf::from)),
        )
        .unwrap()
        .into_string()
        .unwrap();
        let env = vec![
            ("PATH".to_string(), path),
            ("GOLDEN_FLAG".to_string(), "1".to_string()),
        ];
        let spec = AgentHarness::build_spec(
            &plugin,
            &command,
            spawn_mode,
            session_id,
            resume_session_id,
            PathBuf::from("/golden/work"),
            env,
            control,
            &LaunchArtifacts::default(),
            &ctx(),
        )
        .unwrap_or_else(|e| panic!("{}: {e}", case.case));

        let neutral_env: Vec<(String, String)> = spec
            .env
            .iter()
            .map(|(k, v)| {
                if k.eq_ignore_ascii_case("PATH") {
                    (k.clone(), golden_path(v, &bin))
                } else {
                    (k.clone(), v.clone())
                }
            })
            .collect();
        // Order aside: the names are distinct, and the plugin's host adds the control-channel names after the guest's own
        //   (the native codex launch added its originator marker last) — the same child env.
        let sorted = |mut env: Vec<(String, String)>| {
            env.sort();
            env
        };
        assert_eq!(
            sorted(neutral_env),
            sorted(case.env.clone()),
            "{}: env",
            case.case
        );
        assert_eq!(spec.cwd, PathBuf::from(&case.cwd), "{}: cwd", case.case);
        let resolved = resolve_program(&case.program, &spec.env, &[], &spec.cwd)
            .unwrap_or_else(|e| panic!("{}: {e}", case.case));
        let expected = engram_dashboard_agent::types::CommandSpec::from_launch(
            launch_command(&resolved, case.args.clone()).expect("the golden line fits"),
            spec.env.clone(),
            spec.cwd.clone(),
        );
        assert_eq!(
            (&spec.program, &spec.args, &spec.console_line),
            (&expected.program, &expected.args, &expected.console_line),
            "{}: the launch",
            case.case
        );
        if windows {
            let line = spec
                .console_line
                .as_deref()
                .expect("a script shim runs as a console line");
            assert!(
                line.starts_with("/d /v:off /s /c \""),
                "{}: the console wrapping: {line}",
                case.case
            );
        }
        replayed += 1;
    }
    assert_eq!(
        replayed, 10,
        "every terminal case of the golden (claude 6, codex 4)"
    );
}

// ── The codex terminal session-id capture on a real process tree (S52.3b chunk 7) ──────────────────────────────────
//
// The manifest's `held-file-thread-id` mechanism as the plugin's `open_spawn` drives it (agent `mechanisms::held_file`):
//   a fresh spawn hands the id of the lock file its child's tree holds to the sink it was handed, a resume spawn starts no
//   capture. Windows only — the holder lookup is the Restart Manager (platform `file_holders`); elsewhere they return early.
// ADR-0218

/// The holder stands past the capture's sixth look (0.5 · 1.5 · 3.5 · 7.5 · 15.5 · 30.5 s, then every 15 s — agent
///   `held_file::MAX_DELAY`): on a loaded runner a missed early look leaves 30.5 s as the next chance.
const HOLD_SECONDS: u32 = 45;
/// The give-up line of the fresh-spawn test — past the 30.5 s round.
const CAPTURE_WAIT: Duration = Duration::from_secs(50);
const LOCK_PATH_ENV: &str = "ENGRAM_TEST_LOCK_PATH";

/// A `CODEX_HOME` under `root` with the manifest's lock folder (`thread-writer-locks`), and the lock path of `thread`.
fn codex_home_with_lock(root: &Path, thread: uuid::Uuid) -> (PathBuf, PathBuf) {
    let home = root.join("codex-home");
    let locks = home.join("thread-writer-locks");
    std::fs::create_dir_all(&locks).unwrap();
    (home, locks.join(format!("{thread}.lock")))
}

/// A terminal spawn whose **grandchild** holds `lock`: the PID the session holds is the `cmd.exe` wrapper, and the
///   powershell below it opens the file and keeps it for [`HOLD_SECONDS`]. `CODEX_HOME` is the child's, as the capture
///   resolves the lock folder from the child's env.
fn lock_holding_spec(home: &Path, lock: &Path, cwd: &Path) -> CommandSpec {
    CommandSpec {
        program: "cmd.exe".to_string(),
        args: vec![
            "/c".to_string(),
            "powershell".to_string(),
            "-NoProfile".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
            "-Command".to_string(),
            format!(
                "$f=[IO.File]::Create($env:{LOCK_PATH_ENV}); Start-Sleep -Seconds {HOLD_SECONDS}"
            ),
        ],
        console_line: None,
        env: vec![
            ("CODEX_HOME".to_string(), home.display().to_string()),
            (LOCK_PATH_ENV.to_string(), lock.display().to_string()),
        ],
        cwd: cwd.to_path_buf(),
    }
}

/// A terminal spawn whose child — the PID the session holds, with no descendant — stays up for [`HOLD_SECONDS`] and
///   holds no lock, under `home` as its `CODEX_HOME`: a capture started on it cannot find a lock, so it ends only with
///   the child (agent `held_file::run_capture`).
fn idle_spec(home: &Path, cwd: &Path) -> CommandSpec {
    CommandSpec {
        program: "ping.exe".to_string(),
        args: vec![
            "-n".to_string(),
            (HOLD_SECONDS + 1).to_string(),
            "127.0.0.1".to_string(),
        ],
        console_line: None,
        env: vec![("CODEX_HOME".to_string(), home.display().to_string())],
        cwd: cwd.to_path_buf(),
    }
}

/// The processes one spawn of the test started, by identity (PID + start time): the root the spawn returned and every
///   descendant [`Self::adopt_descendants`] saw under it. Dropped, it ends exactly those — never a process the test did
///   not start, such as another holder of the same lock — and waits (10 s at most) until none runs. The powershell holder
///   is a grandchild `cmd.exe` started before the PTY's job adopted the tree, so closing the terminal does not end it
///   (agent `transport::spawn` header) — left alone it keeps the lock open for [`HOLD_SECONDS`] and the temp folder
///   undeletable. A descendant is found only while the root runs, so adopt before the terminal closes.
struct OwnTree {
    root: ProcessIdentity,
    known: Vec<ProcessIdentity>,
}

impl OwnTree {
    fn new(root_pid: Option<u32>) -> Self {
        let pid = root_pid.expect("the terminal spawn names its child's PID");
        let start_time = engram_dashboard_platform::process::process_creation_time(pid)
            .expect("the spawned child's start time");
        let root = ProcessIdentity { pid, start_time };
        Self {
            root,
            known: vec![root],
        }
    }

    /// Adds the root's live descendants, polling until at least one is seen or `within` passes; `true` = one was seen.
    fn adopt_descendants(&mut self, within: Duration) -> bool {
        let started = Instant::now();
        loop {
            for member in
                engram_dashboard_platform::process::subtree(self.root.pid, self.root.start_time)
            {
                if !self.known.contains(&member) {
                    self.known.push(member);
                }
            }
            if self.known.len() > 1 || started.elapsed() >= within {
                return self.known.len() > 1;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for OwnTree {
    fn drop(&mut self) {
        use engram_dashboard_platform::process::{pid_alive_with_start_time, terminate_if_same};
        self.adopt_descendants(Duration::ZERO);
        for member in &self.known {
            if let Err(e) = terminate_if_same(member.pid, member.start_time) {
                eprintln!("OwnTree: could not end PID {}: {e}", member.pid);
            }
        }
        let started = Instant::now();
        while self
            .known
            .iter()
            .any(|member| pid_alive_with_start_time(member.pid, member.start_time))
        {
            if started.elapsed() > Duration::from_secs(10) {
                eprintln!(
                    "OwnTree: a process of the spawn still runs after 10 s: {:?}",
                    self.known
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn recording_sink() -> (SessionIdSink, Arc<std::sync::Mutex<Vec<String>>>) {
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let write = seen.clone();
    let sink: SessionIdSink =
        Arc::new(move |raw: &str| write.lock().unwrap().push(raw.to_string()));
    (sink, seen)
}

/// A fresh codex terminal spawn through the built-in plugin hands the thread id its child's tree holds the lock of to the
///   sink it was handed — the holder being the grandchild, not the wrapper whose PID the session holds.
#[test]
fn a_fresh_builtin_codex_terminal_spawn_hands_the_captured_id_to_the_sink() {
    if !engram_dashboard_platform::os::windows_paths() {
        eprintln!("skipped: the lock holder lookup is Windows-only");
        return;
    }
    let (builtin, _) = Builtin::load(None);
    let plugin = builtin.registry.get("codex").expect("admitted");
    let thread = uuid::Uuid::new_v4();
    let (home, lock) = codex_home_with_lock(&builtin.root, thread);
    let (sink, seen) = recording_sink();
    let parts = AgentHarness::open_spawn(
        &plugin,
        &launch("codex", AgentOutputFormat::Terminal),
        &lock_holding_spec(&home, &lock, &builtin.root),
        80,
        24,
        Some(sink),
        None,
        // A fresh incarnation: no resume handle.
        None,
        None,
        None,
        &LaunchArtifacts::default(),
    )
    .expect("the terminal spawn");
    let mut tree = OwnTree::new(parts.child_pid);
    let started = Instant::now();
    let mut got = Vec::new();
    while started.elapsed() < CAPTURE_WAIT {
        got = seen.lock().unwrap().clone();
        if !got.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    tree.adopt_descendants(Duration::from_secs(10));
    parts.transport.shutdown();
    assert_eq!(
        got,
        vec![thread.to_string()],
        "the id of the lock the grandchild holds ({}) did not reach the sink",
        lock.display()
    );
}

/// A resume spawn starts no capture — the launch already resumed that thread by argv. Both halves hold the same handle:
///   the built-in codex's terminal launch for it resumes by argv (`resume <id>`), and `open_spawn` with it has let go of
///   the sink it was handed by the time it returns. A started capture keeps its copy of the sink until it finds a lock or
///   its child ends (agent `held_file::run_capture`), and the idle child holds no lock, so the copy stands as long as the
///   child runs: the fresh spawn beside it shows that copy, which makes the check structural — no wait bounds it.
#[test]
fn a_resume_builtin_codex_terminal_spawn_starts_no_capture() {
    if !engram_dashboard_platform::os::windows_paths() {
        eprintln!("skipped: the lock holder lookup is Windows-only");
        return;
    }
    let (builtin, _) = Builtin::load(None);
    let plugin = builtin.registry.get("codex").expect("admitted");
    let command = launch("codex", AgentOutputFormat::Terminal);
    let thread = uuid::Uuid::new_v4();
    let bin = fake_programs(&builtin.root);
    let resumed = AgentHarness::build_spec(
        &plugin,
        &command,
        SpawnMode::Resume,
        None,
        Some(thread),
        builtin.root.clone(),
        vec![(
            "PATH".to_string(),
            std::env::join_paths([&bin]).unwrap().into_string().unwrap(),
        )],
        None,
        &LaunchArtifacts::default(),
        &ctx(),
    )
    .expect("the resume launch");
    let line = resumed
        .console_line
        .clone()
        .unwrap_or_else(|| resumed.args.join(" "));
    assert!(
        line.contains(&format!("resume {thread}")),
        "this handle does not resume by argv, so \"no capture\" below has no ground: {line}"
    );

    let (home, _) = codex_home_with_lock(&builtin.root, thread);
    // The sink copies outside the spawn after it returns: the test's own one, plus the capture's when one started.
    let copies_after_spawn = |resume_session_id: Option<uuid::Uuid>| {
        let (sink, _) = recording_sink();
        let parts = AgentHarness::open_spawn(
            &plugin,
            &command,
            &idle_spec(&home, &builtin.root),
            80,
            24,
            Some(sink.clone()),
            None,
            resume_session_id,
            None,
            None,
            &LaunchArtifacts::default(),
        )
        .expect("the terminal spawn");
        let tree = OwnTree::new(parts.child_pid);
        let copies = Arc::strong_count(&sink);
        let child_ran = engram_dashboard_platform::process::pid_alive_with_start_time(
            tree.root.pid,
            tree.root.start_time,
        );
        parts.transport.shutdown();
        assert!(
            child_ran,
            "the idle child ended before the count was read — a capture could have let go of the sink with it"
        );
        copies
    };
    assert_eq!(
        copies_after_spawn(None),
        2,
        "a fresh spawn's capture did not keep the sink — the count below proves nothing"
    );
    assert_eq!(
        copies_after_spawn(Some(thread)),
        1,
        "the resume spawn started a capture: it kept the sink"
    );
}

// ── codex's working-folder check against its materialize (S52.3b chunk 7) ─────────────────────────────────────────

/// The built-in codex harness's working-folder check and its materialize agree: fed the same folder, its settings view
///   blocks a mode exactly when that mode's materialize — terminal the plugin's, chat the native chat path's — fails on
///   the working folder, on every folder of the table. In the guest both call `cmdline::cwd_reaches_codex_unchanged`. A
///   folder whose path is not Unicode reaches no guest call (the host refuses it first), so the table has none.
// ADR-0353
#[test]
fn the_builtin_codex_working_folder_check_and_materialize_agree() {
    let (builtin, _) = Builtin::load(None);
    let routed = builtin.registry.agent_harness("codex").expect("admitted");
    let view = routed
        .settings_view(&ctx())
        .expect("answered")
        .expect("a view");
    let work = builtin.root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let folders = [
        PathBuf::from(r"C:\Work\R&D"),
        PathBuf::from(r"C:\Work\a^b"),
        PathBuf::from(r"C:\Work\a|b"),
        PathBuf::from(r"C:\Work\a<b>"),
        PathBuf::from(r"D:\%USERNAME% Projects"),
        PathBuf::from(r"C:\%A%\b"),
        PathBuf::from(r#"D:\a b"&calc"#),
        PathBuf::from("D:\\a b\u{7}"),
        PathBuf::from("D:\\a\nb"),
        PathBuf::from(r"D:\R&D Projects"),
        PathBuf::from(r"D:\a ^ | < > b"),
        PathBuf::from(r"C:\Work\100%"),
        PathBuf::from(r"D:\100% Projects"),
        PathBuf::from(r"D:\%"),
        work,
    ];
    let mut kit = empty_kit("codex");
    kit.plan.real = true;
    let mut blocked = 0;
    for cwd in &folders {
        for mode in [AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson] {
            let check = view
                .working_folder_blocks(cwd, mode, &ctx())
                .unwrap_or_else(|e| panic!("{cwd:?} {mode:?}: {e}"));
            let materialized =
                routed.materialize(&launch("codex", mode), &kit, cwd, &StdLaunchFs, &ctx());
            assert_eq!(
                check.is_some(),
                materialized.is_err(),
                "{cwd:?} {mode:?}: {materialized:?}"
            );
            if let (Some(reason), Err(error)) = (&check, &materialized) {
                assert_eq!(reason.code, "codex-working-folder-unsafe", "{cwd:?}");
                assert!(error.reason().contains("--cd"), "{cwd:?}: {error}");
                blocked += 1;
            }
        }
    }
    assert_eq!(
        blocked, 9,
        "every refused folder of the table blocks the terminal mode, and only that mode"
    );
}

//! The built-in plugin's real module (`plugins/builtin-agent-harnesses`, built by `node scripts/build-plugins.mjs`) in a
//! registry laid out as the daemon lays it out: its load time with an empty and a filled module cache, its harnesses (the
//! plugin harness in both modes, chat over ACP), its guest's budgets —
//! fuel and the store limits (runtime `FUEL_PER_CALL`, `MEMORY_LIMIT`, `MAX_*`) — on the largest inputs one call can
//! get (folder listings at the 8 MiB cap, a full probe output whose upstream text the guest masks, a large real kit,
//! every settings export), the terminal argv golden and the settings golden replayed, codex's session-id capture on a
//! real process tree, codex's working-folder check against its materialize, and the built-in views' rules a launch relies
//! on (the shipped priming on the codex terminal line, a mode without hooks naming them).
// ADR-0436
// ADR-0439
// ADR-0441

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_agent::backend::hooks::HookRef;
use engram_dashboard_agent::backend::settings_check::{
    CommandLine, FolderEntry, FrontMatterError, FrontMatterParser, NativePlaces, PathsFrontMatter,
    SkillFrontMatter, SubagentFrontMatter, UnsureWhy,
};
use engram_dashboard_agent::backend::{
    AgentHarness, CallCtx, HarnessCallError, SessionIdSink, SpawnParts, TransportShape,
};
use engram_dashboard_agent::failure::AgentFailureKind;
use engram_dashboard_agent::launch::{
    LaunchArtifacts, LaunchKit, LaunchPlan, RawSetting, SkillRef, StdLaunchFs,
};
use engram_dashboard_agent::output_core::{OutputCore, TurnWiring};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, SpawnMode};
use engram_dashboard_agent::runtime::store::AdapterLaunch;
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::transport::step_child::{StepChild, NEXT};
use engram_dashboard_agent::turn::TurnObservations;
use engram_dashboard_agent::types::{
    AgentId, AgentInfo, AgentStatus, CommandSpec, InputEvent, StatusSink,
};
use engram_dashboard_agent_harness_api as api;
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_platform::process::ProcessIdentity;
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, LiveBearers, PluginFolders, PluginHarness, PluginState,
    BUILTIN_PLUGIN_FOLDER, FOLDER_LISTING_PARTIAL, FUEL_PER_CALL, MAX_INSTANCES, MAX_MEMORIES,
    MAX_TABLES, MAX_TABLE_ELEMENTS, MEMORY_LIMIT,
};
use serde_json::{json, Value};

/// The ids the daemon reserves for the built-in plugin — daemon `harnesses::RESERVED_IDS`, which this crate cannot reach,
///   derived the way the daemon's own test pins that list: the built-in manifest's harness ids and the program word.
fn reserved_ids() -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins")
        .join(BUILTIN_PLUGIN_FOLDER)
        .join(engram_dashboard_plugin_host::manifest::MANIFEST_FILE);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    engram_dashboard_plugin_host::manifest::parse_manifest(&text)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .agent_harnesses
        .into_iter()
        .map(|h| h.id)
        .chain([engram_dashboard_agent::profile::PROGRAM_WORD.to_owned()])
        .collect()
}

/// The two built-in ids.
const BUILTIN: [&str; 2] = ["claude", "codex"];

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
            &reserved_ids()
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            engram_dashboard_plugin_host::Trust::All,
        );
        assert!(registry.set_live_bearers(Arc::new(NoLiveTokens)));
        let engine = HostEngine::new(cache).expect("engine");
        let started = Instant::now();
        registry.load_modules(&engine);
        let took = started.elapsed();
        for id in BUILTIN {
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

/// The terminal spawn the harness builds for `command`, with `bin` (a [`fake_programs`] folder) as the launch's PATH — the
///   guest resolves its CLI there, so the answer does not depend on what this machine has installed.
fn spec_of(
    harness: &dyn AgentHarness,
    command: &AgentLaunch,
    cwd: &Path,
    bin: &Path,
) -> Result<engram_dashboard_agent::types::CommandSpec, HarnessCallError> {
    let path = std::env::join_paths([bin]).unwrap().into_string().unwrap();
    harness.build_spec(
        command,
        SpawnMode::Fresh,
        None,
        None,
        cwd.to_path_buf(),
        vec![("PATH".to_string(), path)],
        None,
        &LaunchArtifacts::default(),
        &ctx(),
    )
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

/// A built-in harness serves both modes from the plugin (S52.5 U5b-2): chat goes over ACP with the ACP mail axes (no token
/// file) and terminal over the PTY, the guest places a chat launch's materials (none for an empty kit), the manifest's mail
/// axes and the guest's resume-failure word stand. Once the plugin's queue is shut, chat fails like terminal.
// ADR-0441
// ADR-0475
#[test]
fn a_builtin_harness_serves_both_modes_from_the_plugin() {
    let (builtin, _) = Builtin::load(None);
    let cwd = builtin.root.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let bin = fake_programs(&builtin.root);
    for id in BUILTIN {
        let harness = builtin.registry.agent_harness(id).expect("admitted");
        assert_eq!(
            builtin.registry.launch_modes(id),
            ["terminal", "chat"],
            "{id}"
        );
        let chat = launch(id, AgentOutputFormat::StreamJson);
        let terminal = launch(id, AgentOutputFormat::Terminal);
        assert_eq!(
            harness.transport_shape(&chat),
            TransportShape::Acp,
            "{id}: chat runs over ACP"
        );
        assert_eq!(
            harness.transport_shape(&terminal),
            TransportShape::Pty,
            "{id}: terminal runs on the PTY"
        );
        // ADR-0475 decision 4: the mail axes are per launch — chat's are the ACP ones (`mcp_chat`, never a token file).
        let mail =
            |h: &dyn AgentHarness| (h.accepts_mcp_config(&chat), h.writes_mcp_config_file(&chat));
        assert_eq!(mail(harness.as_ref()), (true, false), "{id}");

        // The plugin builds no terminal spawn for chat (its chat mode goes over ACP).
        let refused =
            spec_of(harness.as_ref(), &chat, &cwd, &bin).expect_err("no terminal spawn for chat");
        assert!(refused.reason().contains("chat mode"), "{id}: {refused}");
        let kit = empty_kit(id);
        // ADR-0475: the plugin's materialize is mode-aware — its guest answers a chat launch, and an empty kit carries nothing
        //   (the frozen `harness-golden/materialize.json` `<id>/chat/noop-kit` records the same empty artifacts).
        assert_eq!(
            harness.materialize(&chat, &kit, &cwd, &StdLaunchFs, &ctx()),
            Ok(LaunchArtifacts::default()),
            "{id}: the plugin's chat materialize"
        );

        // Mode-independent answers: the manifest's mail axes and the guest's resume-failure word (the evidence holds both
        //   harnesses' markers).
        assert_eq!(
            (
                harness.supports_control_channel(),
                harness.reads_messages(),
                harness.uses_mail(),
            ),
            (true, true, true),
            "{id}"
        );
        let evidence =
            "No conversation found with session ID: 8b1c — no rollout found for thread id";
        assert_eq!(
            harness.resume_failure_kind(evidence, &ctx()),
            Ok(Some(AgentFailureKind::NoConversationToResume)),
            "{id}"
        );
        let view = harness
            .settings_view(&ctx())
            .expect("answered")
            .expect("a view");
        assert_eq!(view.backend(), id);
        // The guest's prober reports the policy the usage golden pins (the daemon's default usage policy is tied to the
        //   same values — daemon `harnesses` tests) and the key the usage wire maps this id's word to (T-263).
        let probe = harness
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

        // Terminal mode: the guest builds the launch of the CLI it found on the launch's PATH and places the (empty)
        //   materials.
        let spec = spec_of(harness.as_ref(), &terminal, &cwd, &bin)
            .unwrap_or_else(|e| panic!("{id}: the terminal launch: {e}"));
        let line = format!(
            "{} {} {}",
            spec.program,
            spec.args.join(" "),
            spec.console_line.as_deref().unwrap_or_default()
        );
        assert!(
            line.contains(&*bin.to_string_lossy()),
            "{id}: the terminal launch runs the CLI on its PATH: {line}"
        );
        assert_eq!(
            harness.materialize(&terminal, &kit, &cwd, &StdLaunchFs, &ctx()),
            Ok(LaunchArtifacts::default()),
            "{id}: the plugin's terminal materialize"
        );
    }

    // With the plugin's queue shut every guest call fails — the chat materialize too.
    builtin.registry.shutdown();
    for id in BUILTIN {
        let harness = builtin.registry.agent_harness(id).expect("admitted");
        let chat = launch(id, AgentOutputFormat::StreamJson);
        let terminal = launch(id, AgentOutputFormat::Terminal);
        let kit = empty_kit(id);
        assert!(
            spec_of(harness.as_ref(), &terminal, &cwd, &bin).is_err(),
            "{id}: the terminal launch did not reach the plugin"
        );
        for command in [&terminal, &chat] {
            assert!(
                harness
                    .materialize(command, &kit, &cwd, &StdLaunchFs, &ctx())
                    .is_err(),
                "{id} {:?}: the materialize did not reach the plugin",
                command.mode()
            );
        }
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
        for id in BUILTIN {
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
    for id in BUILTIN {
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
    for id in BUILTIN {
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
        Some(SessionId::from(GOLDEN_FRESH_SID)),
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
    for id in BUILTIN {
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
            session_id.map(SessionId::from),
            resume_session_id.map(SessionId::from),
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

// ── Whether a terminal works, read from its output ──────────────────────────────────────────────────────────────────

struct NoStatus;

impl StatusSink for NoStatus {
    fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
    fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
}

/// The terminal the built-in harness `id` opens, with `child` in it.
fn builtin_terminal(builtin: &Builtin, id: &str, child: &StepChild) -> SpawnParts {
    let plugin = builtin.registry.get(id).expect("admitted");
    AgentHarness::open_spawn(
        &plugin,
        &launch(id, AgentOutputFormat::Terminal),
        &child.spec(),
        80,
        24,
        None,
        None,
        None,
        None,
        None,
        &LaunchArtifacts::default(),
    )
    .expect("the terminal spawn")
}

/// The manifest's rule reaches the terminal `open_spawn` starts, on a real child that prints what each CLI prints.
// ADR-0579
#[test]
fn a_builtin_terminal_works_while_its_output_says_so() {
    let (builtin, _) = Builtin::load(None);
    for (id, working, idle) in [
        (
            "claude",
            "\x1b]0;\u{25D0} Task\x07",
            "\x1b]0;\u{2733} Task\x07",
        ),
        (
            "codex",
            "\x1b]7501;state=working:app=codex\x1b\\",
            "\x1b]7501;state=done:app=codex\x1b\\",
        ),
    ] {
        let child = StepChild::new(&[working.as_bytes(), idle.as_bytes()]);
        let parts = builtin_terminal(&builtin, id, &child);
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            Arc::new(NoStatus),
            TurnWiring::detached(),
        ));
        parts.transport.start(core.clone());
        let guard = Duration::from_secs(60);
        let works = wait_until(guard, || parts.transport.holds_work());
        let typed = parts.transport.send_input(InputEvent::Raw(NEXT.to_vec()));
        let stops = wait_until(guard, || !parts.transport.holds_work());
        parts.transport.shutdown();
        core.join_pump(guard);
        assert!(typed.is_ok(), "{id}");
        assert!(works, "{id}: its working output was not read");
        assert!(stops, "{id}: its idle output was not read");
    }
}

/// A claude terminal starts unready and the same launch reads the sign that ends it; codex starts ready.
// ADR-0590
#[test]
fn a_builtin_claude_terminal_starts_unready_until_its_title_has_a_sign() {
    let (builtin, _) = Builtin::load(None);
    let guard = Duration::from_secs(60);
    for (sign, id) in [
        (Some("\u{2733}"), "claude"),
        (Some("\u{25D0}"), "claude"),
        (None, "codex"),
    ] {
        let title = format!("\x1b]0;{} Task\x07", sign.unwrap_or("x"));
        let child = StepChild::new(&[b"\x1b]0;tool\x07said-0", title.as_bytes()]);
        let parts = builtin_terminal(&builtin, id, &child);
        assert_eq!(parts.starts_unready, sign.is_some(), "{id}");
        let agent = uuid::Uuid::new_v4();
        let turns = Arc::new(TurnObservations::new());
        turns.register(agent, 0);
        if parts.starts_unready {
            turns.begin_starting(agent, 0);
        }
        let core = Arc::new(OutputCore::new(
            agent,
            0,
            Arc::new(NoStatus),
            TurnWiring::new(turns.clone(), parts.turn_classifier),
        ));
        let starting = || turns.get(agent, 0).is_some_and(|turn| turn.starting);
        parts.transport.start(core.clone());
        let printed = wait_until(guard, || {
            String::from_utf8_lossy(&core.terminal_tail(4096)).contains("said-0")
        });
        let unready = starting();
        let typed = parts.transport.send_input(InputEvent::Raw(NEXT.to_vec()));
        let ends = wait_until(guard, || !starting());
        parts.transport.shutdown();
        core.join_pump(guard);
        assert!(printed && typed.is_ok(), "{id}");
        assert_eq!(
            unready,
            sign.is_some(),
            "{id}: after a title without a sign"
        );
        assert!(ends, "{id}: its sign was not read");
    }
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
        env_remove: Vec::new(),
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
        env_remove: Vec::new(),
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
/// The command line of a built-in codex terminal resume launch handed `stored`.
fn codex_resume_line(plugin: &dyn AgentHarness, root: &Path, stored: SessionId) -> String {
    let bin = fake_programs(root);
    let resumed = AgentHarness::build_spec(
        plugin,
        &launch("codex", AgentOutputFormat::Terminal),
        SpawnMode::Resume,
        None,
        Some(stored),
        root.to_path_buf(),
        vec![(
            "PATH".to_string(),
            std::env::join_paths([&bin]).unwrap().into_string().unwrap(),
        )],
        None,
        &LaunchArtifacts::default(),
        &ctx(),
    )
    .expect("the resume launch");
    resumed
        .console_line
        .clone()
        .unwrap_or_else(|| resumed.args.join(" "))
}

/// The sink copies outside one built-in codex terminal spawn after it returns: the test's own one, plus the capture's when
///   one started. The idle child holds no lock, so a started capture keeps its copy as long as the child runs.
fn sink_copies_after_codex_spawn(
    plugin: &dyn AgentHarness,
    home: &Path,
    root: &Path,
    resume_session_id: Option<SessionId>,
) -> usize {
    let (sink, _) = recording_sink();
    let parts = AgentHarness::open_spawn(
        plugin,
        &launch("codex", AgentOutputFormat::Terminal),
        &idle_spec(home, root),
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
}

#[test]
fn a_resume_builtin_codex_terminal_spawn_starts_no_capture() {
    if !engram_dashboard_platform::os::windows_paths() {
        eprintln!("skipped: the lock holder lookup is Windows-only");
        return;
    }
    let (builtin, _) = Builtin::load(None);
    let plugin = builtin.registry.get("codex").expect("admitted");
    let thread = uuid::Uuid::new_v4();
    let line = codex_resume_line(&plugin, &builtin.root, SessionId::from(thread));
    assert!(
        line.contains(&format!("resume {thread}")),
        "this handle does not resume by argv, so \"no capture\" below has no ground: {line}"
    );

    let (home, _) = codex_home_with_lock(&builtin.root, thread);
    assert_eq!(
        sink_copies_after_codex_spawn(&plugin, &home, &builtin.root, None),
        2,
        "a fresh spawn's capture did not keep the sink — the count below proves nothing"
    );
    assert_eq!(
        sink_copies_after_codex_spawn(&plugin, &home, &builtin.root, Some(SessionId::from(thread))),
        1,
        "the resume spawn started a capture: it kept the sink"
    );
}

/// ★A stored nil spelled without hyphens launches fresh and the host captures the new id★ — the guest cannot resume it
///   (`resume_argument` takes only a canonical non-nil UUID), so the host must not count the launch as resumed by argv.
// ADR-0218
// ADR-0475 decision 9
#[test]
fn a_non_hyphenated_nil_on_the_builtin_codex_terminal_launches_fresh_and_is_captured() {
    if !engram_dashboard_platform::os::windows_paths() {
        eprintln!("skipped: the lock holder lookup is Windows-only");
        return;
    }
    let (builtin, _) = Builtin::load(None);
    let plugin = builtin.registry.get("codex").expect("admitted");
    let simple_nil = || SessionId::parse(uuid::Uuid::nil().simple().to_string()).unwrap();
    let line = codex_resume_line(&plugin, &builtin.root, simple_nil());
    assert!(
        !line.contains(" resume "),
        "the stored nil resumed by argv: {line}"
    );

    let (home, _) = codex_home_with_lock(&builtin.root, uuid::Uuid::new_v4());
    assert_eq!(
        sink_copies_after_codex_spawn(&plugin, &home, &builtin.root, Some(simple_nil())),
        2,
        "the launch with a stored nil started no capture — the new thread id would be lost"
    );
}

// ── codex's working-folder check against its materialize (S52.3b chunk 7) ─────────────────────────────────────────

/// The built-in codex harness's working-folder check and its materialize agree: fed the same folder, its settings view
///   blocks a mode exactly when that mode's materialize (the plugin's, both modes) fails on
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
        PathBuf::from(r"C:\Work\a<b"),
        PathBuf::from(r"C:\Work\a>b"),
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
        blocked, 11,
        "every refused folder of the table blocks the terminal mode, and only that mode"
    );
}

// ── The built-in views' own rules a launch relies on (S52.3b chunk 7c — were native-view tests) ──────────────────

/// The shipped priming, merged the way a launch merges it, passes the built-in codex terminal command-line check (its
///   characters and length) — on real launch materials a refusal there blocks every codex terminal launch. The built-in
///   settings carry no codex field, so the priming is the line's only instructions and nothing else is added for a plain
///   agent; the count form of the launch note fits after it too, so a codex terminal agent is told how many items were
///   left out even when no name can go on its line (ADR-0387). The texts are the asset-library's own output, pinned in
///   its fixture by its test `shipped_priming_launch_texts_match_the_fixture` (this crate cannot depend on it —
///   ADR-0439 decision 1).
// ADR-0353
// ADR-0361
#[test]
fn the_shipped_priming_fits_the_builtin_codex_terminal_command_line() {
    let (builtin, _) = Builtin::load(None);
    let view = builtin
        .registry
        .get("codex")
        .expect("admitted")
        .settings_view(&ctx())
        .expect("answered")
        .expect("a view");
    let pinned: Value = serde_json::from_str(include_str!(
        "../../engram-dashboard-asset-library/tests/fixtures/shipped-priming-launch-texts.json"
    ))
    .expect("the asset-library fixture parses");
    let texts: Vec<(&str, &str)> = pinned["texts"]
        .as_array()
        .expect("texts")
        .iter()
        .map(|t| {
            (
                t["id"].as_str().expect("an id"),
                t["text"].as_str().expect("a text"),
            )
        })
        .collect();
    assert_eq!(
        texts.iter().map(|(id, _)| *id).collect::<Vec<_>>(),
        ["merged", "count-note-1", "count-note-10000"]
    );
    let cwd = Path::new(r"C:\Users\someone\work\project");
    for (id, instructions) in texts {
        assert_eq!(
            view.command_line_fits(
                &CommandLine {
                    mode: AgentOutputFormat::Terminal,
                    cwd,
                    extra_args: &[],
                    config_args: &[],
                    config_origins: &[],
                    hooks: &[],
                    instructions: Some(instructions),
                },
                &ctx(),
            ),
            Ok(Ok(vec![])),
            "{id}"
        );
    }
}

/// The built-in guest answers `chat-launch` for both ids through the real module (the glue, the host imports and the host's
///   checks after it): the adapter's Node runs its script, claude gets its CLI — on Windows the package entry its npm shim
///   names, run under the adapter's Node — in `CLAUDE_CODE_EXECUTABLE` with project and local settings and the manifest's
///   removals of what the adapter reads at startup, codex gets `CODEX_PATH`, the system `ComSpec` on
///   Windows and the `app-server` CLI identity, and the manifest's removals join.
// ADR-0475 decision 20
// ADR-0475 decision 36
// ADR-0482 decision 5
#[test]
fn the_builtin_guest_answers_both_chat_launches_through_the_module() {
    let (builtin, _) = Builtin::load(None);
    let root = temp_root("chat");
    let bin = fake_programs(&root);
    let windows = engram_dashboard_platform::os::windows_paths();
    let entry = bin.join(r"node_modules\@anthropic-ai\claude-code\cli.js");
    if windows {
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "").unwrap();
        // The `.cmd` npm's cmd-shim writes for a script: only a generated shim is followed.
        std::fs::write(
            bin.join("claude.cmd"),
            "@ECHO off\r\nGOTO start\r\n:find_dp0\r\nSET dp0=%~dp0\r\nEXIT /b\r\n:start\r\nSETLOCAL\r\nCALL :find_dp0\r\n\r\nIF EXIST \"%dp0%\\node.exe\" (\r\n  SET \"_prog=%dp0%\\node.exe\"\r\n) ELSE (\r\n  SET \"_prog=node\"\r\n  SET PATHEXT=%PATHEXT:;.JS;=;%\r\n)\r\n\r\nendLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & \"%_prog%\"  \"%dp0%\\node_modules\\@anthropic-ai\\claude-code\\cli.js\" %*\r\n",
        )
        .unwrap();
    }
    let adapter = AdapterLaunch {
        node: std::env::current_exe().unwrap(),
        script: root.join("index.js"),
    };
    let env_value = |env: &[(String, String)], name: &str| {
        env.iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    };
    let chat = |id: &str| {
        builtin
            .registry
            .get(id)
            .expect("admitted")
            .chat_launch(
                &launch(id, AgentOutputFormat::StreamJson),
                Some(adapter.clone()),
                None,
                root.clone(),
                vec![("PATH".to_owned(), bin.to_string_lossy().into_owned())],
                None,
                &LaunchArtifacts::default(),
                &ctx(),
            )
            .unwrap_or_else(|e| panic!("{id}: {e}"))
    };

    let claude = chat("claude");
    assert_eq!(
        claude.spec.args,
        [root.join("index.js").to_string_lossy().into_owned()]
    );
    let told = env_value(&claude.spec.env, "CLAUDE_CODE_EXECUTABLE").expect("the CLI");
    let expected = if windows {
        entry.clone()
    } else {
        bin.join("claude")
    };
    assert!(
        engram_dashboard_platform::fs::same_path(Path::new(&told), &expected),
        "{told}"
    );
    let mut options = json!({ "settingSources": ["project", "local"] });
    if windows {
        options["executable"] = json!(adapter.node.to_string_lossy());
    }
    assert_eq!(
        claude.session_meta,
        Some(json!({ "claudeCode": { "options": options } }))
    );
    assert_eq!(
        claude.config_options,
        [("mode".to_owned(), "bypassPermissions".to_owned())]
    );
    for name in [
        "CLAUDECODE",
        "CLAUDE_AGENT_ACP_PROTOCOL",
        "CLAUDE_AGENT_LOGS",
        "CLAUDE_MODEL_CONFIG",
    ] {
        assert!(claude.spec.env_remove.iter().any(|n| n == name), "{name}");
    }

    let codex = chat("codex");
    let path = env_value(&codex.spec.env, "CODEX_PATH").expect("the CLI");
    let expected = bin.join(if windows { "codex.cmd" } else { "codex" });
    assert!(
        engram_dashboard_platform::fs::same_path(Path::new(&path), &expected),
        "{path}"
    );
    if windows {
        let comspec = env_value(&codex.spec.env, "ComSpec").expect("the system shell");
        assert!(
            comspec.to_ascii_lowercase().ends_with(r"\system32\cmd.exe"),
            "{comspec}"
        );
    }
    assert_eq!(
        codex.config_options,
        [("mode".to_owned(), "agent-full-access".to_owned())]
    );
    assert_eq!(
        codex.roles.cli.as_ref().map(|cli| cli.args.clone()),
        Some(vec!["app-server".to_owned()])
    );
    for name in [
        "MODEL_PROVIDER",
        "CODEX_CONFIG",
        "DEFAULT_AUTH_REQUEST",
        "ComSpec",
    ] {
        assert!(codex.spec.env_remove.iter().any(|n| n == name), "{name}");
    }
    // Fork F7: a codex chat profile with extra args is refused before the launch — by the harness production launches with.
    let refused = builtin
        .registry
        .agent_harness("codex")
        .expect("admitted")
        .chat_precheck(
            &AgentLaunch::harness(
                "codex",
                AgentOutputFormat::StreamJson,
                vec!["-m".to_owned()],
            ),
            &[("PATH".to_owned(), bin.to_string_lossy().into_owned())],
            &root,
        )
        .unwrap_err();
    assert!(
        matches!(&refused, HarnessCallError::Refused(r) if r == "Codex chat takes no extra arguments — remove them from the profile or use terminal mode"),
        "{refused:?}"
    );
    drop(builtin);
    let _ = std::fs::remove_dir_all(&root);
}

/// ★Tripwire — every built-in harness with a settings view is MCP-capable and uses mail★. Real launch materials add the
///   built-in priming whenever 「Default」 is attached, and that priming teaches the Engram MCP tools and mail — what the
///   priming teaches must be what the spawn has.
// ADR-0126
// ADR-0133
#[test]
fn every_builtin_harness_with_a_settings_view_takes_mcp_and_mail() {
    let (builtin, _) = Builtin::load(None);
    for id in BUILTIN {
        let harness = builtin.registry.agent_harness(id).expect("admitted");
        if harness.settings_view(&ctx()).expect("answered").is_none() {
            continue;
        }
        assert!(
            harness.accepts_mcp_config(&launch(id, AgentOutputFormat::Terminal)) && harness.uses_mail(),
            "{id} has a settings view, so its agents get the built-in priming, but it lacks MCP or mail"
        );
    }
}

/// ★Tripwire — a mode that does not load hook components names them★: every built-in harness · mode whose
///   `loads().hooks` is `false` has a non-empty `hooks_omitted` code, so the launch check can name the hooks it leaves
///   out (a guest answering `None` there would leave them out silently).
// ADR-0420
#[test]
fn every_builtin_mode_that_loads_no_hooks_names_them() {
    let (builtin, _) = Builtin::load(None);
    for id in BUILTIN {
        let view = builtin
            .registry
            .get(id)
            .expect("admitted")
            .settings_view(&ctx())
            .expect("answered")
            .expect("a view");
        for mode in [AgentOutputFormat::Terminal, AgentOutputFormat::StreamJson] {
            if view.loads(mode, &ctx()).expect("loads").hooks {
                continue;
            }
            let code = view
                .notice_codes(mode, &ctx())
                .expect("notice codes")
                .hooks_omitted;
            assert!(
                code.is_some_and(|code| !code.is_empty()),
                "{id} {mode:?} loads no hooks but names no hooks_omitted code: {code:?}"
            );
        }
    }
}

// ── The settings golden through the real module (S52.3b chunk 7c) ──────────────────────────────────────────────────

// The golden helpers the agent crate's goldens use (fixture paths under `<root>`, output normalization, the replay
//   assertion). Its `FIXTURE_DIR` names the agent crate's folder only when compiled there — read the fixture by
//   `include_str!` here, never through it.
#[path = "../../engram-dashboard-agent/tests/harness_golden/mod.rs"]
mod harness_golden;

mod settings_golden {
    //! agent `tests/fixtures/harness-golden/settings.json` — the native claude and codex settings views' answers, recorded
    //! before those views left (S52.3b chunk 7c; a frozen record now) — asked of the built-in plugin's real module through
    //! `PluginSettingsView`, the WIT and back. The guest crate's `tests/golden.rs` replays every case on its policy code
    //! with the recorded parser answers; this replay closes the gap between that and the module the daemon loads: the WIT
    //! records, their conversion both ways and the guest's export glue.
    //!
    //! Not replayed here: the few cases whose answer hangs on the stand-in parser the recording used ([`PARSER_DEPENDENT`]
    //! — the guest parses with its own); the guest crate runs those with the recorded parser answers. Neither replays the
    //! fixture's `native_cases` (the native app-server chat line, counted over ACP since S52.5 U5b-2).
    // ADR-0436
    // ADR-0441

    use super::harness_golden::{assert_replay, at, fill, fill_text, GoldenFile, Norm, Replay};
    use super::*;
    use engram_dashboard_agent::backend::settings_check::{
        ConfigOrigin, FolderLoad, FolderLoadKind, FolderLoadSet, InstructionLoad, SkillFormat,
    };
    use engram_dashboard_agent::backend::SettingsView;
    use engram_dashboard_agent::launch::Reason;
    use serde::Deserialize;
    use serde_json::Map;

    /// The cases whose recorded answer hangs on the stand-in parser's reading of a front matter, which differs from the
    ///   guest's own parser (`YamlFrontMatter`, serde-saphyr) — `name: 123` is an error to the stand-in and the text
    ///   `123` to serde-saphyr, and their error texts differ. The guest crate's `tests/golden.rs` replays them with the
    ///   recorded answers; every other case, front matter or not, is replayed here.
    const PARSER_DEPENDENT: &[&str] = &[
        "claude/folder-load-set/terminal/odd-folder",
        "claude/folder-load-set/chat/odd-folder",
        "codex/folder-load-set/chat/odd-folder",
        "codex/skill-format/chat/repair-no-change-error-line",
        "codex/skill-format/chat/repair-still-fails",
        "codex/skill-format/chat/name-not-a-string",
    ];

    /// The recording's OS-dependent cases (agent `settings_golden.rs` before it went): the terminal line counts the hook
    ///   trust keys, which name codex's session-flags source, spelled with a different length per OS.
    const OS_DEPENDENT: &[&str] = &[
        "codex/command-line-fits/terminal/hooks-over-budget",
        "codex/command-line-fits/terminal/hook-budget-edge-fits",
        "codex/command-line-fits/terminal/hook-budget-edge-over",
    ];

    #[derive(Debug, Clone, Deserialize)]
    struct Case {
        id: String,
        input: Input,
        expected: Value,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
    #[serde(rename_all = "kebab-case")]
    enum Mode {
        Terminal,
        Chat,
    }

    impl Mode {
        fn host(self) -> AgentOutputFormat {
            match self {
                Mode::Terminal => AgentOutputFormat::Terminal,
                Mode::Chat => AgentOutputFormat::StreamJson,
            }
        }
    }

    #[derive(Debug, Clone, Deserialize)]
    struct Input {
        harness: String,
        #[serde(flatten)]
        call: Call,
    }

    /// One settings call, named as its WIT export; the fields are the export's arguments.
    #[derive(Debug, Clone, Deserialize)]
    #[serde(tag = "call", rename_all = "kebab-case")]
    enum Call {
        SettingsLoads {
            mode: Mode,
        },
        SettingsAcceptsSkillName {
            name: String,
            mode: Mode,
        },
        SettingsFolderEntryBlocks {
            folder: String,
        },
        SettingsWorkingFolderBlocks {
            cwd: String,
            mode: Mode,
        },
        SettingsNoticeCodes {
            mode: Mode,
        },
        SettingsFolderListingAtLaunch {
            mode: Mode,
        },
        SettingsFolderLoadSet {
            folder: Listing,
            mode: Mode,
        },
        SettingsSkillFormat {
            file_name: String,
            folder_name: String,
            text: String,
            mode: Mode,
            #[serde(default)]
            front_matter: Vec<Value>,
        },
        SettingsCommandLineArgs {
            raw: Value,
        },
        SettingsCommandLineFits {
            line: Line,
        },
        SettingsInstructionsAppend {
            mode: Mode,
        },
        SettingsNativeSkillRoots {
            places: Places,
            mode: Mode,
        },
        SettingsRootSkills {
            root: Listing,
        },
    }

    impl Call {
        /// The front-matter answers the recording's view asked for — empty when it parsed nothing.
        fn front_matter(&self) -> &[Value] {
            match self {
                Call::SettingsFolderLoadSet { folder: l, .. }
                | Call::SettingsRootSkills { root: l } => &l.front_matter,
                Call::SettingsSkillFormat { front_matter, .. } => front_matter,
                _ => &[],
            }
        }
    }

    /// A folder as the host read it (WIT `folder-listing`).
    #[derive(Debug, Clone, Default, Deserialize)]
    struct Listing {
        entries: Vec<Entry>,
        texts: Vec<FileText>,
        #[serde(default)]
        front_matter: Vec<Value>,
    }

    #[derive(Debug, Clone, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Entry {
        File(String),
        UnenteredLink(String),
    }

    #[derive(Debug, Clone, Deserialize)]
    struct FileText {
        path: String,
        text: TextOrError,
    }

    #[derive(Debug, Clone, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum TextOrError {
        Ok(String),
        Err(String),
    }

    #[derive(Debug, Clone, Deserialize)]
    struct Line {
        mode: Mode,
        cwd: String,
        #[serde(default)]
        extra_args: Vec<String>,
        #[serde(default)]
        config_args: Vec<String>,
        #[serde(default)]
        config_origins: Vec<Origin>,
        #[serde(default)]
        hooks: Vec<Hook>,
        #[serde(default)]
        instructions: Option<String>,
    }

    #[derive(Debug, Clone, Deserialize)]
    struct Origin {
        source: String,
        line: Option<u32>,
    }

    #[derive(Debug, Clone, Deserialize)]
    struct Hook {
        path: String,
        dir: String,
        definition: Map<String, Value>,
    }

    #[derive(Debug, Clone, Deserialize)]
    struct Places {
        home: String,
        cwd: String,
        /// The env the agent's process would see; a name not listed is unset.
        env: Vec<(String, String)>,
    }

    fn kind(kind: FolderLoadKind) -> &'static str {
        match kind {
            FolderLoadKind::Instructions => "instructions",
            FolderLoadKind::Rule => "rule",
            FolderLoadKind::Skill => "skill",
            FolderLoadKind::Agent => "agent",
            FolderLoadKind::Command => "command",
            FolderLoadKind::SkillRoot => "skill-root",
        }
    }

    fn why(why: &UnsureWhy) -> Value {
        match why {
            UnsureWhy::Unreadable(message) => json!({ "unreadable": message }),
            UnsureWhy::FrontMatter(e) => {
                json!({ "front-matter": { "message": e.message, "line": e.line } })
            }
            UnsureWhy::Link => json!("link"),
            UnsureWhy::DashesInFrontMatter => json!("dashes-in-front-matter"),
            UnsureWhy::UnclearPaths => json!("unclear-paths"),
            UnsureWhy::EmptyBody => json!("empty-body"),
            UnsureWhy::HookKeys => json!("hook-keys"),
            UnsureWhy::SkillFileInCommandFolder => json!("skill-file-in-command-folder"),
        }
    }

    fn reason(reason: &Reason, norm: &Norm) -> Value {
        // A hook-path-unsafe reason names the hook folder as forward-slash text — kept as written.
        let args = if reason.code == "hook-path-unsafe" {
            Norm::hooks().json(&reason.args)
        } else {
            norm.json(&reason.args)
        };
        json!({ "code": reason.code, "args": args, "line": reason.line })
    }

    fn load_set(set: &FolderLoadSet, norm: &Norm) -> Value {
        let loads = |rows: &[FolderLoad]| {
            rows.iter()
                .map(|r| json!({ "path": norm.path(&r.path), "kind": kind(r.kind) }))
                .collect::<Vec<_>>()
        };
        json!({
            "loads": loads(&set.loads),
            "unsure": set.unsure.iter().map(|u| json!({
                "path": norm.path(&u.path),
                "kind": u.kind.map(kind),
                "why": why(&u.why),
            })).collect::<Vec<_>>(),
            "malformed": set.malformed.iter().map(|m| json!({ "path": norm.path(&m.path), "reason": reason(&m.reason, norm) })).collect::<Vec<_>>(),
            "skill_names": set.skill_names.iter().map(|n| json!({ "path": norm.path(&n.path), "name": n.name })).collect::<Vec<_>>(),
            "omitted": loads(&set.omitted),
            "carried": loads(&set.carried),
        })
    }

    fn entries(listing: &Listing) -> Vec<FolderEntry> {
        listing
            .entries
            .iter()
            .map(|e| match e {
                Entry::File(p) => FolderEntry::File(PathBuf::from(p)),
                Entry::UnenteredLink(p) => FolderEntry::UnenteredLink(PathBuf::from(p)),
            })
            .collect()
    }

    /// The text of one listed file, as the host read it; a path the listing holds no text for is an unreadable file.
    fn reader(listing: &Listing) -> impl Fn(&Path) -> std::io::Result<String> + '_ {
        move |path: &Path| {
            let key = path.to_string_lossy();
            match listing
                .texts
                .iter()
                .find(|t| t.path == key)
                .map(|t| &t.text)
            {
                Some(TextOrError::Ok(text)) => Ok(text.clone()),
                Some(TextOrError::Err(message)) => Err(std::io::Error::other(message.clone())),
                None => Err(std::io::Error::other(format!("no text for {key:?}"))),
            }
        }
    }

    fn hook_refs(hooks: &[Hook]) -> Vec<HookRef> {
        hooks
            .iter()
            .map(|h| HookRef {
                path: h.path.clone(),
                dir: at(&h.dir),
                definition: fill(&Value::Object(h.definition.clone()))
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// The built-in view's answer to one case, in the golden's shape.
    fn run(view: &dyn SettingsView, input: &Input) -> Value {
        let ctx = ctx();
        let norm = Norm::default();
        let ok = "the built-in view answers";
        match &input.call {
            Call::SettingsLoads { mode } => {
                let loads = view.loads(mode.host(), &ctx).expect(ok);
                json!({
                    "instructions": match loads.instructions {
                        InstructionLoad::All => "all",
                        InstructionLoad::BuiltinPrimingOnly => "builtin-priming-only",
                    },
                    "skills": loads.skills,
                    "hooks": loads.hooks,
                })
            }
            Call::SettingsAcceptsSkillName { name, mode } => {
                json!(view.accepts_skill_name(name, mode.host(), &ctx).expect(ok))
            }
            Call::SettingsFolderEntryBlocks { folder } => {
                json!(view.folder_entry_blocks(&at(folder), &ctx).expect(ok))
            }
            Call::SettingsWorkingFolderBlocks { cwd, mode } => {
                match view
                    .working_folder_blocks(&at(cwd), mode.host(), &ctx)
                    .expect(ok)
                {
                    Some(r) => reason(&r, &norm),
                    None => Value::Null,
                }
            }
            Call::SettingsNoticeCodes { mode } => {
                let codes = view.notice_codes(mode.host(), &ctx).expect(ok);
                json!({
                    "omitted": codes.omitted,
                    "folder_omitted": codes.folder_omitted,
                    "same_name": codes.same_name,
                    "hooks_omitted": codes.hooks_omitted,
                })
            }
            Call::SettingsFolderListingAtLaunch { mode } => {
                json!(view.folder_listing_at_launch(mode.host(), &ctx).expect(ok))
            }
            Call::SettingsFolderLoadSet { folder, mode } => {
                let set = view
                    .folder_load_set(
                        &entries(folder),
                        &reader(folder),
                        &NoParser,
                        mode.host(),
                        &ctx,
                    )
                    .expect(ok);
                load_set(&set, &norm)
            }
            Call::SettingsSkillFormat {
                file_name,
                folder_name,
                text,
                mode,
                ..
            } => match view
                .skill_format(file_name, folder_name, text, &NoParser, mode.host(), &ctx)
                .expect(ok)
            {
                SkillFormat::NotChecked => json!("not-checked"),
                SkillFormat::Valid { name, description } => {
                    json!({ "valid": { "name": name, "description": description } })
                }
                SkillFormat::Invalid(r) => json!({ "invalid": reason(&r, &norm) }),
            },
            Call::SettingsCommandLineArgs { raw } => {
                match view.command_line_args(&fill(raw), &ctx).expect(ok) {
                    Ok(args) => {
                        json!({ "ok": args.iter().map(|a| norm.text(a)).collect::<Vec<_>>() })
                    }
                    Err(r) => json!({ "err": reason(&r, &norm) }),
                }
            }
            Call::SettingsCommandLineFits { line } => {
                let cwd = at(&line.cwd);
                let config_args: Vec<String> =
                    line.config_args.iter().map(|a| fill_text(a)).collect();
                let config_origins: Vec<ConfigOrigin> = line
                    .config_origins
                    .iter()
                    .map(|o| ConfigOrigin {
                        source: o.source.clone(),
                        line: o.line,
                    })
                    .collect();
                let hooks = hook_refs(&line.hooks);
                let command_line = CommandLine {
                    mode: line.mode.host(),
                    cwd: &cwd,
                    extra_args: &line.extra_args,
                    config_args: &config_args,
                    config_origins: &config_origins,
                    hooks: &hooks,
                    instructions: line.instructions.as_deref(),
                };
                match view.command_line_fits(&command_line, &ctx).expect(ok) {
                    Ok(notices) => {
                        json!({ "ok": notices.iter().map(|n| reason(n, &norm)).collect::<Vec<_>>() })
                    }
                    Err(r) => json!({ "err": reason(&r, &norm) }),
                }
            }
            Call::SettingsInstructionsAppend { mode } => {
                json!(view.instructions_append(mode.host(), &ctx).expect(ok))
            }
            Call::SettingsNativeSkillRoots { places, mode } => {
                let home = at(&places.home);
                let cwd = at(&places.cwd);
                let env = |name: &str| {
                    places
                        .env
                        .iter()
                        .find(|(k, _)| k == name)
                        .map(|(_, v)| at(v).to_string_lossy().into_owned())
                };
                // The plugin view reads the agent's env from `profile_env` (the native view read `env`): both get the case's.
                let profile_env: Vec<(String, String)> = places
                    .env
                    .iter()
                    .map(|(k, v)| (k.clone(), at(v).to_string_lossy().into_owned()))
                    .collect();
                let roots = view
                    .native_skill_roots(
                        &NativePlaces {
                            home: &home,
                            cwd: &cwd,
                            env: &env,
                            profile_env: &profile_env,
                        },
                        mode.host(),
                        &ctx,
                    )
                    .expect(ok);
                json!({
                    "fixed": norm.paths(&roots.fixed),
                    "per_folder": norm.paths(&roots.per_folder),
                    "project_markers": roots.project_markers,
                })
            }
            Call::SettingsRootSkills { root } => {
                let set = view
                    .root_skills(&entries(root), &reader(root), &NoParser, &ctx)
                    .expect(ok);
                load_set(&set, &norm)
            }
        }
    }

    /// A load set's answer without the `unsure` rows the host adds for a listed path with a `..`, `.` or root component,
    ///   which it does not pass to the guest (`settings_view.rs` `folder_listing`) — the native views skipped such a row
    ///   unseen. The host's own lister never lists one; only the golden's odd-entry cases hold them.
    fn without_unpassed_odd_entries(mut answer: Value) -> Value {
        if let Some(unsure) = answer.get_mut("unsure").and_then(Value::as_array_mut) {
            unsure.retain(|row| {
                let path = row["path"].as_str().unwrap_or_default();
                // `..` / `.` / a root as the listing spells it (Norm writes `/`).
                let odd =
                    path.starts_with("../") || path.starts_with("./") || path.starts_with('/');
                !(odd && row["why"].get("unreadable").is_some())
            });
        }
        answer
    }

    /// Every case of the settings golden but [`PARSER_DEPENDENT`] and the fixture's `native_cases`, answered by the built-in plugin's real module, equals
    ///   the recording — and every one of the 13 exports is replayed for each built-in harness.
    #[test]
    fn the_builtin_settings_answers_reproduce_the_settings_golden() {
        let golden: GoldenFile<Case> = serde_json::from_str(include_str!(
            "../../engram-dashboard-agent/tests/fixtures/harness-golden/settings.json"
        ))
        .expect("the settings golden");
        let (builtin, _) = Builtin::load(None);
        let views: Vec<(&str, std::sync::Arc<dyn SettingsView>)> = BUILTIN
            .iter()
            .map(|id| {
                let view = builtin
                    .registry
                    .get(id)
                    .expect("admitted")
                    .settings_view(&ctx())
                    .expect("answered")
                    .expect("a view");
                (*id, view)
            })
            .collect();
        let mut exports = std::collections::BTreeSet::new();
        let results: Vec<Replay> = golden
            .cases
            .iter()
            .filter(|case| {
                let dependent = PARSER_DEPENDENT.contains(&case.id.as_str());
                assert!(
                    !dependent || !case.input.call.front_matter().is_empty(),
                    "{}: listed as parser-dependent but asks no parser",
                    case.id
                );
                !dependent && !golden.native_cases.ids.contains(&case.id)
            })
            .map(|case| {
                let (_, view) = views
                    .iter()
                    .find(|(id, _)| *id == case.input.harness)
                    .expect("a built-in harness");
                let export = case.id.split('/').nth(1).unwrap_or_default().to_owned();
                exports.insert((case.input.harness.clone(), export));
                Replay::plain(
                    case.id.clone(),
                    case.expected.clone(),
                    without_unpassed_odd_entries(run(&**view, &case.input)),
                )
            })
            .collect();
        for id in BUILTIN {
            let per = exports.iter().filter(|(h, _)| h == id).count();
            assert_eq!(per, 13, "{id}: exports replayed: {exports:?}");
        }
        assert_replay(
            "settings.json",
            "(frozen — no regenerate)",
            OS_DEPENDENT,
            results,
        );
    }
}

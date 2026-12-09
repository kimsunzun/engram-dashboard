//! ACP chat on the real adapters, live (TRD S52.5 §16 rows AC1–AC6, AC10): the built-in claude and codex harnesses launched over
//! ACP through the daemon's parts — the harness registry, the runtime store, the control plane (MCP server, control channel,
//! messaging) and the library service — while production still routes built-in chat to the native paths (`chat.legacy`).
//!
//! ★The seam★: each scene scans a copy of the built-in plugin folder whose manifest has no `legacy` key (`install_acp_plugin`), so
//!   the registry serves claude and codex as plain plugin harnesses and their chat goes over ACP; the module, the runtime lock
//!   and the guest are the repo's own (`node scripts/build-plugins.mjs` first). Nothing in production changes.
//! ★The runtime★ is the store over the shared live data folder (`engram-dashboard-agent/tests/support/live_data.rs`), filled by
//!   the first live lane that needs it and reused — no download per run.
//!
//! ★Every scene is `#[ignore]`★ — real model turns (claude: 4 + 1 in the meta scene, codex: 4, the near-limit scene none), auth
//!   needed. Each codex run leaves the threads it prints in `~/.codex/sessions/`. claude runs under a temporary
//!   `CLAUDE_CONFIG_DIR` (`ClaudeConfig`): its sessions are written there and go with the scene's folder, its credentials copy
//!   is deleted at the end (the `backend_contract.rs` pattern) and one a killed run left is swept at the next start. Windows
//!   only: the process-tree evidence is read with `Get-CimInstance Win32_Process`.
//!
//! Run: `cargo test -p engram-dashboard-daemon --test acp_chat_live -- --ignored --test-threads=1 --nocapture` (`claude_` /
//!   `codex_` select one lane).
// ADR-0475
// ADR-0483

#[path = "../../engram-dashboard-agent/tests/support/live_data.rs"]
mod live_data;
#[allow(dead_code)]
#[path = "support/obs_seam.rs"]
mod obs_seam;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use uuid::Uuid;

use engram_dashboard_base::logging::mask_secrets;

use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::launch::{LaunchPorts, StdLaunchFs};
use engram_dashboard_agent::manager::{launch_budget, AgentManager};
use engram_dashboard_agent::persistence::FileProfileStore;
use engram_dashboard_agent::profile::{
    AgentLaunch, AgentOutputFormat, AgentProfile, AttachedPreset, ProfileRegistry, SpawnMode,
};
use engram_dashboard_agent::runtime::port::AdapterRuntime;
use engram_dashboard_agent::runtime::store::AdapterLaunch;
use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
use engram_dashboard_agent::types::{
    AgentId, AgentInfo, AgentStatus, ControlChannel, InputOrigin, OutputEvent, OutputFrame,
    OutputPayload, OutputSink, SinkError, SinkId, StatusSink, TurnOutcome,
};
use engram_dashboard_agent::usage::UsageObservation;
use engram_dashboard_asset_library::backends::AgentBackends;
use engram_dashboard_asset_library::folder::{
    BoundedIo, LaunchWaits, StdFolderOps, ThreadSpawn, IO_LIMIT, LIST_CAP,
};
use engram_dashboard_asset_library::store::FsStore;
use engram_dashboard_asset_library::{LibraryService, LibraryValues};
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_daemon::conn_port::FrameFanout;
use engram_dashboard_daemon::control::ingress::{handle_send, ControlCommand};
use engram_dashboard_daemon::control::mcp_server::{
    start_mcp_server_without_help, CommandTableSlot, ManagerSlot, McpServerHandle, MessagingSlot,
};
use engram_dashboard_daemon::control::registry::{BoundIdentity, ControlRegistry};
use engram_dashboard_daemon::control::DaemonControlChannel;
use engram_dashboard_daemon::harnesses::{DaemonBearers, DaemonHarnesses, RESERVED_IDS};
use engram_dashboard_daemon::runtime_wiring::{
    start_runtime, DaemonRuntime, RuntimeBoot, RuntimeHandle, RuntimeNeeds, RuntimePaths,
};
use engram_dashboard_messaging::envelope::Entrance;
use engram_dashboard_messaging::service::MessagingService;
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, PluginFolders, PluginState, Trust, BUILTIN_PLUGIN_FOLDER,
};

/// How long a real model turn may take: a hang guard.
const TURN_DEADLINE: Duration = Duration::from_secs(240);
/// How long the store may take to make the adapters usable (a download on the first run): a hang guard.
const INSTALL_GUARD: Duration = Duration::from_secs(15 * 60);
/// AC4: a cancelled turn ends for the UI within this.
const CANCEL_END: Duration = Duration::from_secs(5);
/// AC4: a turn-born process is gone within this after the cancel (TRD §7.2: cleanup confirmed by cancel + 10 s).
const CANCEL_CLEAN: Duration = Duration::from_secs(10);

fn repo_root() -> PathBuf {
    dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .expect("the repository root")
}

// ── the log ──────────────────────────────────────────────────────────────────────────────

/// Every log line of this process (the link's `acp:` lines among them), once the capture is installed.
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct LogWriter;

impl std::io::Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let text = String::from_utf8_lossy(buf);
        let mut log = LOG.lock().unwrap();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            log.push(line.to_owned());
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Installs the capture once (the agent and daemon crates at `info`).
fn capture_log() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new(
                "engram_dashboard_agent=info,engram_dashboard_daemon=info,engram_dashboard_plugin_host=warn",
            ))
            .with_ansi(false)
            .with_writer(|| LogWriter)
            .try_init();
    });
}

/// The log lines from `from` on that hold `needle` and name `agent`.
fn log_lines(from: usize, agent: AgentId, needle: &str) -> Vec<String> {
    LOG.lock().unwrap()[from..]
        .iter()
        .filter(|l| l.contains(needle) && l.contains(&agent.to_string()))
        .cloned()
        .collect()
}

fn log_len() -> usize {
    LOG.lock().unwrap().len()
}

// ── processes ────────────────────────────────────────────────────────────────────────────

/// One process as `Win32_Process` lists it. Its `Debug` prints the command line [`masked`].
#[derive(Clone)]
struct Proc {
    pid: u32,
    ppid: u32,
    name: String,
    cmdline: String,
    created: u64,
}

impl std::fmt::Debug for Proc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proc")
            .field("pid", &self.pid)
            .field("ppid", &self.ppid)
            .field("name", &self.name)
            .field("cmdline", &masked(&self.cmdline))
            .finish()
    }
}

fn processes() -> Vec<Proc> {
    let script = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,CommandLine,@{n='Created';e={$_.CreationDate.ToFileTimeUtc()}} | ConvertTo-Json -Compress";
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()
        .expect("powershell");
    let all: Value =
        serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).unwrap_or_else(|e| {
            panic!(
                "the process list is not JSON ({e}): {}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
    all.as_array()
        .expect("an array")
        .iter()
        .map(|p| Proc {
            pid: p["ProcessId"].as_u64().unwrap_or(0) as u32,
            ppid: p["ParentProcessId"].as_u64().unwrap_or(0) as u32,
            name: p["Name"].as_str().unwrap_or_default().to_owned(),
            cmdline: p["CommandLine"].as_str().unwrap_or_default().to_owned(),
            created: p["Created"].as_u64().unwrap_or(0),
        })
        .collect()
}

/// The newest `node.exe` running the adapter's script — the launch's root.
fn adapter_root(all: &[Proc], launch: &AdapterLaunch) -> Option<Proc> {
    let script = launch.script.to_string_lossy().to_ascii_lowercase();
    all.iter()
        .filter(|p| {
            p.name.eq_ignore_ascii_case("node.exe")
                && p.cmdline.to_ascii_lowercase().contains(&script)
        })
        .max_by_key(|p| p.created)
        .cloned()
}

/// `root` and every descendant, parents first.
fn tree(all: &[Proc], root: &Proc) -> Vec<Proc> {
    let mut out = vec![root.clone()];
    let mut at = 0;
    while at < out.len() {
        let parent = out[at].clone();
        for p in all {
            if p.ppid == parent.pid
                && p.created >= parent.created
                && !out.iter().any(|o| o.pid == p.pid)
            {
                out.push(p.clone());
            }
        }
        at += 1;
    }
    out
}

/// The runs of at least 64 hex digits — the shape of an issued bearer — as byte ranges; with `digests` false, not one
///   right after `sha256:` (a codex hook trust entry).
fn hex_runs(text: &str, digests: bool) -> Vec<std::ops::Range<usize>> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_hexdigit() {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
            end += 1;
        }
        if end - start >= 64 && (digests || !text[..start].ends_with("sha256:")) {
            runs.push(start..end);
        }
        start = end;
    }
    runs
}

/// Whether a command line holds a bearer: a token-shaped run that is not a `sha256:` digest, or the word `Bearer`.
fn holds_bearer(cmdline: &str) -> bool {
    !hex_runs(cmdline, false).is_empty() || cmdline.contains("Bearer")
}

/// A command line as the test may print it: every 64-hex run masked — a `sha256:` digest too — and every `Bearer` value
///   (`mask_secrets`), cut to 240 characters — a regression that puts a bearer on a line must not print it.
fn masked(cmdline: &str) -> String {
    let mut out = String::with_capacity(cmdline.len());
    let mut copied = 0;
    for run in hex_runs(cmdline, true) {
        out.push_str(&cmdline[copied..run.start]);
        out.push_str("[64-hex]");
        copied = run.end;
    }
    out.push_str(&cmdline[copied..]);
    mask_secrets(&out).chars().take(240).collect()
}

/// The adapter's tree now (empty without an adapter root).
fn tree_of(launch: &AdapterLaunch) -> Vec<Proc> {
    let all = processes();
    adapter_root(&all, launch)
        .map(|root| tree(&all, &root))
        .unwrap_or_default()
}

/// Prints `members` (§19 evidence), each command line [`masked`].
fn print_tree(label: &str, members: &[Proc]) {
    if members.is_empty() {
        println!("§19 tree {label}: no adapter root");
        return;
    }
    println!("§19 tree {label}:");
    for p in members {
        println!(
            "  {} <- {} {} | {}",
            p.pid,
            p.ppid,
            p.name,
            masked(&p.cmdline)
        );
    }
}

/// The adapter's tree, printed ([`print_tree`]) and returned.
fn log_tree(label: &str, launch: &AdapterLaunch) -> Vec<Proc> {
    let members = tree_of(launch);
    print_tree(label, &members);
    members
}

fn named<'a>(members: &'a [Proc], name: &str) -> Vec<&'a Proc> {
    members
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case(name))
        .collect()
}

// ── the scene ────────────────────────────────────────────────────────────────────────────

/// A temporary root for one scene, outside this repository; removed on drop (best effort, printed).
struct SceneRoot(PathBuf);

impl std::ops::Deref for SceneRoot {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for SceneRoot {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.0) {
            eprintln!("could not remove {}: {e}", self.0.display());
        }
    }
}

/// The file in a scene root naming the process that owns it ([`sweep_stale_claude_scenes`] reads it).
const OWNER_PID_FILE: &str = "owner.pid";

/// A new scene root under the temp folder, its owner — this process — named in [`OWNER_PID_FILE`].
fn scene_root(tag: &str) -> SceneRoot {
    let root =
        std::env::temp_dir().join(format!("engram-acp-live-{tag}-{}", Uuid::new_v4().simple()));
    for folder in ["launch", "home", "store", "mcp", "work"] {
        std::fs::create_dir_all(root.join(folder)).expect("create the scene root");
    }
    put(&root.join(OWNER_PID_FILE), &std::process::id().to_string());
    SceneRoot(dunce::canonicalize(&root).expect("the scene root"))
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("create the parent folder");
    std::fs::write(path, text).expect("write the file");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create a folder");
    for entry in std::fs::read_dir(from).expect("read a folder").flatten() {
        let path = entry.path();
        let target = to.join(entry.file_name());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).expect("copy a file");
        }
    }
}

/// The seam: the built-in plugin folder copied under `root/install/plugins` with its manifest's `legacy` lines left out —
///   the registry then serves claude and codex chat over ACP. Its module and runtime lock are the repo's.
fn install_acp_plugin(root: &Path) -> PathBuf {
    let source = repo_root().join("plugins").join(BUILTIN_PLUGIN_FOLDER);
    let plugins = root.join("install").join("plugins");
    let folder = plugins.join(BUILTIN_PLUGIN_FOLDER);
    std::fs::create_dir_all(&folder).expect("the plugin folder");
    for file in ["harnesses.wasm", "runtime.lock.toml"] {
        std::fs::copy(source.join(file), folder.join(file))
            .unwrap_or_else(|e| panic!("copy {file} (run node scripts/build-plugins.mjs): {e}"));
    }
    copy_dir(&source.join("runtime"), &folder.join("runtime"));
    let manifest = std::fs::read_to_string(source.join("plugin.toml")).expect("plugin.toml");
    let without_legacy: String = manifest
        .lines()
        .filter(|line| !line.trim_start().starts_with("legacy"))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(
        manifest.lines().count() - without_legacy.lines().count(),
        2,
        "the built-in manifest names claude's and codex's legacy chat"
    );
    std::fs::write(folder.join("plugin.toml"), without_legacy).expect("write plugin.toml");
    plugins
}

fn acp_registry(root: &Path, control: &Arc<ControlRegistry>) -> Arc<HarnessRegistry> {
    let registry = Arc::new(HarnessRegistry::scan_reserving(
        &PluginFolders {
            install: Some(install_acp_plugin(root)),
            data: root.join("plugins"),
            data_root: root.to_path_buf(),
        },
        &RESERVED_IDS,
        Trust::BuiltinOnly,
    ));
    registry.set_live_bearers(Arc::new(DaemonBearers::new(control.clone(), String::new())));
    let cache = std::env::temp_dir().join("engram-acp-chat-live-wasm-cache");
    registry.load_modules(&HostEngine::new(Some(&cache)).expect("the wasm engine"));
    for id in ["claude", "codex"] {
        assert_eq!(
            registry.get(id).map(|h| h.state()),
            Some(PluginState::Ready),
            "the built-in {id} harness — run: node scripts/build-plugins.mjs"
        );
    }
    registry
}

struct NoFanout;

impl FrameFanout for NoFanout {
    fn broadcast_text(&self, _text: String) {}
}

/// The store over the shared live data folder as the daemon wires it, with every adapter the registry demands usable.
fn shared_runtime(registry: &HarnessRegistry) -> (Arc<DaemonRuntime>, RuntimeHandle) {
    let data = live_data::shared_data_dir();
    let port = DaemonRuntime::new();
    let handle = start_runtime(
        RuntimePaths {
            root: data.join("runtime"),
            logs: data.join("logs"),
        },
        RuntimeBoot {
            host_lock: Some(repo_root().join("runtime.lock.toml")),
            prefetch: true,
            ..RuntimeBoot::off()
        },
        &port,
        Arc::new(NoFanout),
    );
    let needs = RuntimeNeeds::of(registry);
    let keys: Vec<_> = needs.demands.iter().map(|d| d.key.clone()).collect();
    handle.prefetch(needs);
    assert!(
        wait_until(INSTALL_GUARD, || keys
            .iter()
            .all(|k| port.launch(k).is_ok())),
        "the shared runtime's adapters are not usable: {:?}",
        keys.iter()
            .map(|k| port.launch(k).err())
            .collect::<Vec<_>>()
    );
    (port, handle)
}

fn adapter_launch(
    port: &DaemonRuntime,
    registry: &HarnessRegistry,
    adapter: &str,
) -> AdapterLaunch {
    let key = RuntimeNeeds::of(registry)
        .demands
        .into_iter()
        .map(|d| d.key)
        .find(|k| k.adapter() == adapter)
        .unwrap_or_else(|| panic!("no demand for {adapter}"));
    port.launch(&key).expect("a usable adapter")
}

/// The status port: usage observations kept.
#[derive(Default)]
struct Status {
    usage: Mutex<Vec<UsageObservation>>,
}

impl StatusSink for Status {
    fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
    fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    fn usage_observed(&self, obs: UsageObservation) {
        self.usage.lock().unwrap().push(obs);
    }
}

/// Every event of one agent.
#[derive(Clone)]
struct Events {
    id: SinkId,
    seen: Arc<Mutex<Vec<OutputEvent>>>,
}

impl Events {
    fn new() -> Self {
        Events {
            id: Uuid::new_v4(),
            seen: Arc::new(Mutex::new(Vec::new())),
        }
    }
    fn len(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
    fn after(&self, from: usize) -> Vec<OutputEvent> {
        self.seen.lock().unwrap()[from..].to_vec()
    }
    fn end_after(&self, from: usize) -> Option<TurnOutcome> {
        self.after(from).into_iter().find_map(|e| match e {
            OutputEvent::TurnEnd { outcome, .. } => Some(outcome),
            _ => None,
        })
    }
    fn text_after(&self, from: usize) -> String {
        self.after(from)
            .into_iter()
            .filter_map(|e| match e {
                OutputEvent::TextDelta { text, .. } => Some(text),
                _ => None,
            })
            .collect()
    }
    fn usage_after(&self, from: usize) -> Vec<(u64, u64)> {
        self.after(from)
            .into_iter()
            .filter_map(|e| match e {
                OutputEvent::Usage {
                    input_tokens,
                    output_tokens,
                    ..
                } => Some((input_tokens, output_tokens)),
                _ => None,
            })
            .collect()
    }
}

impl OutputSink for Events {
    fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
        if let OutputPayload::Event(e) = frame.payload {
            self.seen.lock().unwrap().push(e.clone());
        }
        Ok(())
    }
    fn sink_id(&self) -> SinkId {
        self.id
    }
}

/// One daemon run: the control plane, the messaging host, the library service and the manager over the ACP registry and the
///   shared runtime. `profiles` survives a restart (a new `Live` over the same folder).
struct Live {
    manager: Arc<AgentManager>,
    profiles: Arc<ProfileRegistry>,
    control: Arc<ControlRegistry>,
    messaging: Arc<MessagingService>,
    status: Arc<Status>,
    mcp: McpServerHandle,
    registry: Arc<HarnessRegistry>,
    port: Arc<DaemonRuntime>,
    _runtime: RuntimeHandle,
    /// The relay collector of this run's command bus — held while the run lasts, stopped by [`Live::end`].
    sweeper: engram_dashboard_daemon::command_delivery::BusSweeper,
}

/// A daemon run over `root`; `library` = the one library mount.
async fn live(root: &Path, library: Option<&Path>) -> Live {
    capture_log();
    let control = Arc::new(ControlRegistry::new());
    let manager_slot = Arc::new(ManagerSlot::new());
    let messaging_slot = Arc::new(MessagingSlot::new());
    let (relay_bus, sweeper) =
        engram_dashboard_daemon::command_delivery::CommandBus::without_commands();
    let mcp = start_mcp_server_without_help(
        control.clone(),
        manager_slot.clone(),
        messaging_slot.clone(),
        Arc::new(CommandTableSlot::new()),
        relay_bus,
    )
    .await
    .expect("start the MCP server");
    let channel: Arc<dyn ControlChannel> = Arc::new(DaemonControlChannel::new(
        control.clone(),
        mcp.url.clone(),
        engram_dashboard_daemon::control::mcp_config::McpDir::new(root.join("mcp")),
        None,
    ));
    let profiles = Arc::new(ProfileRegistry::new(Arc::new(FileProfileStore::new(
        root.join("store"),
    ))));
    let registry = acp_registry(root, &control);
    let (port, runtime) = shared_runtime(&registry);
    let harnesses: Arc<dyn HarnessLookup> = Arc::new(DaemonHarnesses(registry.clone()));
    let state = root.join("state");
    std::fs::create_dir_all(&state).expect("the state folder");
    if let Some(library) = library {
        let config = json!({ "schema_version": 2, "mounts": [{ "name": "library", "path": library.to_str().unwrap() }] });
        std::fs::write(state.join("library.json"), config.to_string()).expect("library.json");
    }
    let kits = Arc::new(LibraryService::new(
        LibraryValues {
            registry: profiles.clone(),
            backends: Arc::new(AgentBackends::new(harnesses.clone())),
            config: engram_dashboard_asset_library::config::load(&state),
            default_root: root.join("default-library"),
            daemon_id: Uuid::new_v4().to_string(),
            root_generation_base: 1,
            builtin_dir: Some(repo_root().join("builtin")),
            launch_root: root.join("launch"),
            home: Some(root.join("home")),
            env: Arc::new(|name| std::env::var(name).ok()),
        },
        Arc::new(FsStore),
        BoundedIo::new(
            IO_LIMIT,
            LaunchWaits::LAUNCH,
            LIST_CAP,
            Arc::new(StdFolderOps),
            Arc::new(ThreadSpawn),
        ),
    ));
    let (flush_tx, flush_rx) =
        tokio::sync::mpsc::unbounded_channel::<engram_dashboard_daemon::messaging_host::FlushMsg>();
    let idle = Arc::new(engram_dashboard_daemon::messaging_host::IdleCoalescer::new());
    let status = Arc::new(Status::default());
    struct Forward(Arc<Status>);
    impl StatusSink for Forward {
        fn status_changed(&self, id: AgentId, status: AgentStatus, epoch: u32) {
            self.0.status_changed(id, status, epoch)
        }
        fn agent_list_updated(&self, agents: Vec<AgentInfo>) {
            self.0.agent_list_updated(agents)
        }
        fn usage_observed(&self, obs: UsageObservation) {
            self.0.usage_observed(obs)
        }
    }
    let sink: Arc<dyn StatusSink> = Arc::new(
        engram_dashboard_daemon::messaging_host::MessagingFlushSink::new_test(
            Box::new(Forward(status.clone())),
            flush_tx.clone(),
            idle.clone(),
        ),
    );
    let tracker = Arc::new(SessionTracker::new(
        TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    let manager = Arc::new(
        AgentManager::new_with_control(sink, profiles.clone(), tracker, channel)
            .with_harnesses(harnesses)
            .with_runtime(port.clone())
            .with_attach_watch(control.clone())
            .with_launch_ports(LaunchPorts {
                kits,
                fs: Arc::new(StdLaunchFs),
            }),
    );
    manager_slot.set(manager.clone());
    let notifier = Arc::new(
        engram_dashboard_daemon::messaging_host::ChannelIdleNotifier::new(flush_tx, idle.clone()),
    );
    let busy = Arc::new(
        engram_dashboard_daemon::messaging_host::busy_gate_for_manager(
            manager.clone(),
            notifier.clone(),
        ),
    );
    let messaging = Arc::new(
        engram_dashboard_daemon::messaging_host::messaging_for_manager_gated(
            manager.clone(),
            control.clone(),
            busy,
        )
        .with_flush_trigger(notifier),
    );
    messaging_slot.set(messaging.clone());
    drop(engram_dashboard_daemon::messaging_host::spawn_flush_worker(
        flush_rx,
        engram_dashboard_daemon::messaging_host::FlushWiring {
            messaging: messaging_slot.clone(),
            idle,
        },
    ));
    Live {
        manager,
        profiles,
        control,
        messaging,
        status,
        mcp,
        registry,
        port,
        _runtime: runtime,
        sweeper,
    }
}

impl Live {
    fn launch_of(&self, adapter: &str) -> AdapterLaunch {
        adapter_launch(&self.port, &self.registry, adapter)
    }

    /// Saves and starts `profile` in `mode` (the activation returns once the link is ready); its events and the time it took.
    fn start(&self, profile: &AgentProfile, mode: SpawnMode) -> (AgentInfo, Events, Duration) {
        self.profiles
            .try_upsert(profile.clone())
            .expect("save the profile");
        let started = Instant::now();
        let info = self
            .manager
            .activate_profile(profile, mode)
            .expect("the activation");
        let took = started.elapsed();
        let events = Events::new();
        self.manager
            .subscribe(profile.id, Arc::new(events.clone()))
            .expect("subscribe");
        (info, events, took)
    }

    fn user_turn(&self, id: AgentId, events: &Events, prompt: &str) -> usize {
        let from = events.len();
        self.manager
            .write_stdin(id, prompt.as_bytes(), InputOrigin::User)
            .expect("the turn is taken");
        self.wait_end(events, from);
        from
    }

    fn wait_end(&self, events: &Events, from: usize) {
        assert!(
            wait_until(TURN_DEADLINE, || events.end_after(from).is_some()),
            "no turn end within {TURN_DEADLINE:?}: {:?}",
            events.after(from)
        );
    }

    /// Mail from a sender identity outside the roster to agent `to`; the send's answer.
    fn mail(&self, to: &str, body: &str) -> Value {
        let sender = AgentId::new_v4();
        self.control
            .issue(sender, 0, format!("acp-live-sender-{sender}"), true);
        handle_send(
            &self.manager,
            &self.control,
            &self.messaging,
            Entrance::Cli,
            ControlCommand {
                from: BoundIdentity {
                    agent_id: sender,
                    epoch: 0,
                },
                to: vec![to.to_owned()],
                body: body.to_owned(),
                contract: Default::default(),
            },
        )
        .to_json()
    }

    fn kill(&self, id: AgentId) {
        self.manager.kill_agent(id).expect("kill_agent");
        assert!(
            wait_until(Duration::from_secs(20), || !self
                .manager
                .list_agents()
                .iter()
                .any(|a| a.id == id)),
            "the killed session was not reaped"
        );
    }

    async fn end(self) {
        let manager = self.manager.clone();
        tokio::task::spawn_blocking(move || manager.shutdown_all())
            .await
            .expect("shutdown_all");
        self.mcp.shutdown().await;
        self.sweeper.stop().await;
    }
}

fn agent(name: &str, harness: &str, cwd: &Path, extra_args: Vec<String>) -> AgentProfile {
    let mut profile = AgentProfile::new(
        name.to_owned(),
        AgentLaunch::harness(harness, AgentOutputFormat::StreamJson, extra_args),
        cwd.to_path_buf(),
        Vec::new(),
        false,
    );
    profile.display_name = Some(name.to_owned());
    profile
}

/// Polls `bound_session_count` from a thread: the time since `start` at which the first MCP binding appeared, if one did.
fn watch_binding(
    control: &Arc<ControlRegistry>,
    start: Instant,
) -> std::thread::JoinHandle<Option<Duration>> {
    let control = control.clone();
    std::thread::spawn(move || {
        while start.elapsed() < Duration::from_secs(30) {
            if control.bound_session_count() >= 1 {
                return Some(start.elapsed());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    })
}

/// The seam recipient of the outbound mail — a session that only captures what it is sent.
const PEER: &str = "acp-live-peer";

fn peer(live: &Live) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let (_, captured) =
        obs_seam::insert_seam_recipient_named(&live.manager, false, AgentId::new_v4(), PEER);
    captured
}

fn received(captured: &Arc<Mutex<Vec<Vec<u8>>>>, needle: &str) -> bool {
    captured
        .lock()
        .unwrap()
        .iter()
        .any(|bytes| String::from_utf8_lossy(bytes).contains(needle))
}

// ── the cancel ───────────────────────────────────────────────────────────────────────────

/// What one cancel showed.
struct Cancelled {
    ended_in: Duration,
    replacements: usize,
}

/// Polls `cond` until it holds by `deadline`: a hold observed after the deadline — `cond` returned past it — does not count.
fn holds_by(deadline: Instant, mut cond: impl FnMut() -> bool) -> bool {
    loop {
        let held = cond();
        if Instant::now() > deadline {
            return false;
        }
        if held {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The time a captured log line was written (its leading `YYYY-MM-DDTHH:MM:SS.fffffffZ`, UTC) as a Windows FILETIME — the
///   unit of [`Proc::created`].
fn log_filetime(line: &str) -> Option<u64> {
    let stamp = line.split_whitespace().next()?.strip_suffix('Z')?;
    let (date, time) = stamp.split_once('T')?;
    let mut ymd = date.split('-').map(|n| n.parse::<i64>());
    let (y, m, d) = (ymd.next()?.ok()?, ymd.next()?.ok()?, ymd.next()?.ok()?);
    let (clock, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let mut hms = clock.split(':').map(|n| n.parse::<i64>());
    let (h, min, s) = (hms.next()?.ok()?, hms.next()?.ok()?, hms.next()?.ok()?);
    // Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's days_from_civil).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + h * 3_600 + min * 60 + s;
    let digits: String = fraction
        .chars()
        .chain(std::iter::repeat('0'))
        .take(7)
        .collect();
    let ticks = seconds * 10_000_000 + digits.parse::<i64>().ok()? + 116_444_736_000_000_000;
    u64::try_from(ticks).ok()
}

#[test]
fn a_log_stamp_reads_as_the_filetime_of_its_instant() {
    // 1970-01-01T00:00:00Z is FILETIME 116444736000000000; 2026-12-09T16:00:37.2910670Z is 1796832037.291067 s after it.
    assert_eq!(
        log_filetime("1970-01-01T00:00:00Z  WARN x"),
        Some(116_444_736_000_000_000)
    );
    assert_eq!(
        log_filetime("2026-12-09T16:00:37.291067Z  WARN acp: link restart"),
        Some(116_444_736_000_000_000 + 17_968_320_372_910_670)
    );
    assert_eq!(log_filetime("not a stamp"), None);
}

/// AC4: a turn that runs a long command; once the command's process (`tool`, its command line holding `tool_arg`) is in the
///   adapter's tree the turn is cancelled. The turn ends for the UI within [`CANCEL_END`]; by [`CANCEL_CLEAN`] after the cancel
///   (TRD §7.2) the cancel hold has closed and no process born in the adapter's tree during the turn is alive — neither one
///   seen while the turn ran nor one in the tree after the hold closed — but the replacement generation of a link restart
///   logged done: the adapter root and the CLI born after the logged restart. An observation made after the deadline does not
///   count. Replacements are counted from the logged link restarts since before the turn; with none, the CLI (`cli`, its
///   command line holding `cli_arg`) is the one from before the turn and the tree's only one.
#[allow(clippy::too_many_arguments)]
fn cancel_scene(
    live: &Live,
    id: AgentId,
    events: &Events,
    launch: &AdapterLaunch,
    prompt: &str,
    tool: &[&str],
    tool_arg: &str,
    cli: &str,
    cli_arg: &str,
) -> Cancelled {
    let same = |a: &Proc, b: &Proc| a.pid == b.pid && a.created == b.created;
    let is_cli = |p: &Proc| p.name.eq_ignore_ascii_case(cli) && p.cmdline.contains(cli_arg);
    let is_tool = |p: &Proc| {
        tool.iter().any(|t| p.name.eq_ignore_ascii_case(t)) && p.cmdline.contains(tool_arg)
    };
    let mark = log_len();
    let before = tree_of(launch);
    let cli_before = before
        .iter()
        .find(|p| is_cli(p))
        .cloned()
        .unwrap_or_else(|| panic!("no CLI in the tree before the turn: {before:?}"));
    let turn_born = |p: &Proc| !before.iter().any(|b| same(b, p));
    let from = events.len();
    live.manager
        .write_stdin(id, prompt.as_bytes(), InputOrigin::User)
        .expect("the turn is taken");
    // Every process born in the tree while the turn runs, sampled until the long command shows.
    let mut born: Vec<Proc> = Vec::new();
    let mut last = Vec::new();
    let found = wait_until(TURN_DEADLINE, || {
        last = tree_of(launch);
        for p in last.iter().filter(|p| turn_born(p)) {
            if !born.iter().any(|b| same(b, p)) {
                born.push(p.clone());
            }
        }
        last.iter().any(|p| is_tool(p))
    });
    assert!(
        found,
        "the long command never ran: {:?}",
        events.after(from)
    );
    print_tree("before the cancel", &last);
    let cancelled = Instant::now();
    let deadline = cancelled + CANCEL_CLEAN;
    live.manager.interrupt(id).expect("the cancel");
    assert!(
        wait_until(CANCEL_END, || events.end_after(from).is_some()),
        "AC4: the cancelled turn did not end within {CANCEL_END:?}"
    );
    let ended_in = cancelled.elapsed();
    assert_eq!(events.end_after(from), Some(TurnOutcome::Interrupted));
    let closed = || {
        !log_lines(mark, id, "acp: cancel hold closed").is_empty()
            || !log_lines(mark, id, "acp: link restart done").is_empty()
    };
    let hold_closed = holds_by(deadline, closed);
    let replacements = || {
        log_lines(mark, id, "acp: link restart")
            .iter()
            .filter(|l| !l.contains("done") && !l.contains("abandoned") && !l.contains("failed"))
            .count()
    };
    // A link restart logged done: when it was logged (a process's creation time, FILETIME), so its new generation can be told.
    let replaced_since = || {
        if log_lines(mark, id, "acp: link restart done").is_empty() {
            return None;
        }
        log_lines(mark, id, "acp: link restart")
            .first()
            .and_then(|line| log_filetime(line))
    };
    let script = launch.script.to_string_lossy().to_ascii_lowercase();
    let replacement = |p: &Proc, since: Option<u64>| {
        since.is_some_and(|since| {
            p.created >= since
                && (is_cli(p)
                    || p.name.eq_ignore_ascii_case("node.exe")
                        && p.cmdline.to_ascii_lowercase().contains(&script))
        })
    };
    // Sampled once the hold closed, until the deadline: what of the turn is still alive.
    let mut alive: Vec<Proc> = Vec::new();
    let mut after = Vec::new();
    let clean = hold_closed
        && holds_by(deadline, || {
            let all = processes();
            after = adapter_root(&all, launch)
                .map(|root| tree(&all, &root))
                .unwrap_or_default();
            let since = replaced_since();
            alive.clear();
            let seen = born.iter().filter_map(|b| all.iter().find(|p| same(p, b)));
            for p in seen.chain(after.iter().filter(|p| turn_born(p))) {
                if !replacement(p, since) && !alive.iter().any(|a| same(a, p)) {
                    alive.push(p.clone());
                }
            }
            alive.is_empty()
        });
    print_tree("after the cancel", &after);
    for line in log_lines(mark, id, "acp: cancel") {
        println!("§19 log: {line}");
    }
    let replacements = replacements();
    println!(
        "§19 cancel: turn ended in {ended_in:?}; hold closed by cancel + {CANCEL_CLEAN:?}: {hold_closed}; turn-born processes seen: {}; alive after the hold: {alive:?}; replacements: {replacements}",
        born.len()
    );
    assert!(
        hold_closed,
        "AC4: the cancel hold did not close by cancel + {CANCEL_CLEAN:?}"
    );
    assert!(
        clean,
        "AC4: processes born in the turn outlived the cancel by {CANCEL_CLEAN:?}: {alive:?}"
    );
    if replacements == 0 {
        let clis: Vec<&Proc> = after.iter().filter(|p| is_cli(p)).collect();
        assert!(
            clis.len() == 1 && same(clis[0], &cli_before),
            "AC4: the CLI {} ({}) changed without a logged replacement: {clis:?}",
            cli_before.name,
            cli_before.pid
        );
    }
    Cancelled {
        ended_in,
        replacements,
    }
}

// ── claude ───────────────────────────────────────────────────────────────────────────────

/// Held by every scene that sets `CLAUDE_CONFIG_DIR` — a process-wide variable every child process inherits.
static CLAUDE_CONFIG_LOCK: Mutex<()> = Mutex::new(());

/// What every claude scene's root folder is named from (`scene_root("claude…")`).
const CLAUDE_SCENE_PREFIX: &str = "engram-acp-live-claude-";

/// A temporary `CLAUDE_CONFIG_DIR` for this process (so the adapter's CLI inherits it), set while [`CLAUDE_CONFIG_LOCK`] is
///   held: the user's credentials copied in, a user settings file with `allowedMcpServers: []`. On drop the copy goes first,
///   then the variable, then the lock. A claude scene folder a dead run left (its credentials copy in it) is removed first
///   ([`sweep_stale_claude_scenes`]).
struct ClaudeConfig {
    dir: PathBuf,
    previous: Option<std::ffi::OsString>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

/// How old a claude scene folder without an owner file must be before it counts as left behind.
const OWNERLESS_SCENE_AGE: Duration = Duration::from_secs(60 * 60);

/// Removes the claude scene folders under the temp folder that a dead run left (its credentials copy in it), never `current`
///   and never a live run's: a folder goes when its [`OWNER_PID_FILE`] names a process that is no longer alive, or when it
///   has none and is older than [`OWNERLESS_SCENE_AGE`].
fn sweep_stale_claude_scenes(current: &Path) {
    let temp = std::env::temp_dir();
    for entry in std::fs::read_dir(&temp).expect("the temp folder").flatten() {
        let path = entry.path();
        let candidate = entry
            .file_name()
            .to_string_lossy()
            .starts_with(CLAUDE_SCENE_PREFIX)
            && path.is_dir()
            && dunce::canonicalize(&path).ok().as_deref() != Some(current);
        if !candidate {
            continue;
        }
        let owner = std::fs::read_to_string(path.join(OWNER_PID_FILE))
            .ok()
            .and_then(|text| text.trim().parse::<u32>().ok());
        let stale = match owner {
            Some(pid) => !engram_dashboard_platform::process::pid_alive(pid),
            None => std::fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|modified| modified.elapsed().ok())
                .is_some_and(|age| age > OWNERLESS_SCENE_AGE),
        };
        if stale {
            match std::fs::remove_dir_all(&path) {
                Ok(()) => println!("swept the stale claude scene folder {}", path.display()),
                Err(e) => eprintln!("could not sweep {}: {e}", path.display()),
            }
        }
    }
}

impl ClaudeConfig {
    fn new(root: &Path) -> ClaudeConfig {
        let lock = CLAUDE_CONFIG_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        sweep_stale_claude_scenes(root);
        let home = engram_dashboard_platform::env::home_dir().expect("the home folder");
        let dir = root.join("claude-config");
        std::fs::create_dir_all(&dir).expect("the config folder");
        std::fs::copy(
            home.join(".claude").join(".credentials.json"),
            dir.join(".credentials.json"),
        )
        .expect("copy the claude credentials");
        put(&dir.join("settings.json"), r#"{ "allowedMcpServers": [] }"#);
        let previous = std::env::var_os("CLAUDE_CONFIG_DIR");
        std::env::set_var("CLAUDE_CONFIG_DIR", &dir);
        ClaudeConfig {
            dir,
            previous,
            _lock: lock,
        }
    }
}

impl Drop for ClaudeConfig {
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_file(self.dir.join(".credentials.json")) {
            eprintln!("the credentials copy {} is left: {e}", self.dir.display());
        }
        match &self.previous {
            Some(value) => std::env::set_var("CLAUDE_CONFIG_DIR", value),
            None => std::env::remove_var("CLAUDE_CONFIG_DIR"),
        }
    }
}

/// AC1 · AC3 · AC4 · AC5 · AC6 · AC10 for claude over ACP: the link attaches our MCP server (a binding before ready) though the
///   project and user settings hold `allowedMcpServers: []`; no bearer on any command line of the tree; mail in (a delivered
///   send starts a turn) and out (the agent's `send_message` reaches a peer); per-turn tokens; the rate-limit window observed;
///   a cancel of a running Bash tool; the session reopened after a daemon restart remembers the first turn.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 4 model turns"]
async fn claude_chat_over_acp_end_to_end() {
    let root = scene_root("claude");
    let _config = ClaudeConfig::new(&root);
    let work = root.join("work");
    put(
        &work.join(".claude").join("settings.json"),
        r#"{ "allowedMcpServers": [] }"#,
    );
    let live = live(&root, None).await;
    let launch = live.launch_of("claude-agent-acp");
    let captured = peer(&live);
    let profile = agent("acp-live-claude", "claude", &work, Vec::new());
    let id = profile.id;

    let mark = log_len();
    let binding = watch_binding(&live.control, Instant::now());
    let (_info, events, took) = live.start(&profile, SpawnMode::Fresh);
    let first_binding = binding.join().expect("the binding watcher");
    println!(
        "§19 claude: activation (spawn → ready) {took:?}; first MCP binding at {first_binding:?}"
    );
    for line in log_lines(mark, id, "acp: link ready") {
        println!("§19 log: {line}");
    }
    assert!(
        live.control.bound_session_count() >= 1,
        "AC1: no MCP binding at ready"
    );
    let ready = tree_of(&launch);
    assert!(
        ready.iter().all(|p| !holds_bearer(&p.cmdline)),
        "AC6: a bearer-shaped value on a command line of the tree"
    );
    print_tree("at ready", &ready);
    let cli = named(&ready, "claude.exe");
    assert_eq!(cli.len(), 1, "one claude CLI under the adapter: {ready:?}");

    let from = events.len();
    let sent = live.mail(
        "acp-live-claude",
        "Reply with exactly the word PONG and nothing else.",
    );
    assert_eq!(
        sent["results"][0]["status"], "delivered",
        "AC3: mail in: {sent}"
    );
    live.wait_end(&events, from);
    let answer = events.text_after(from);
    println!("claude answer to the mail: {answer}");
    assert!(answer.contains("PONG"), "AC3: {answer}");
    let usage = events.usage_after(from);
    println!("§19 claude turn usage (input, output): {usage:?}");
    assert!(
        usage.iter().any(|(i, o)| i + o > 0),
        "AC5: no per-turn tokens: {usage:?}"
    );
    log_tree("after the first prompt", &launch);

    let from = live.user_turn(
        id,
        &events,
        &format!("Use your engram send_message tool to send the text hello-from-acp to the agent named {PEER}, then reply DONE."),
    );
    println!("claude answer to the send: {}", events.text_after(from));
    assert!(
        wait_until(Duration::from_secs(30), || received(
            &captured,
            "hello-from-acp"
        )),
        "AC3: the agent's mail did not reach {PEER}: {:?}",
        events.after(from)
    );

    let cancel = cancel_scene(
        &live,
        id,
        &events,
        &launch,
        "Run the command `ping -n 60 127.0.0.1` with your Bash tool and tell me its last line.",
        &["PING.EXE"],
        "127.0.0.1",
        "claude.exe",
        "",
    );
    println!(
        "claude cancel: ended in {:?}, replacements {}",
        cancel.ended_in, cancel.replacements
    );

    assert!(
        wait_until(Duration::from_secs(10), || live
            .status
            .usage
            .lock()
            .unwrap()
            .iter()
            .any(|o| o.five_hour.is_some() || o.weekly.is_some())),
        "_claude/rateLimit: no usage window observed"
    );
    println!(
        "§19 claude usage observed: {:?}",
        live.status.usage.lock().unwrap().last()
    );
    let session = live
        .manager
        .agent_backend_session_id(id)
        .expect("the committed session id");
    live.end().await;

    // The daemon restarts: a new run over the same profile file reopens the session.
    let live = live_again(&root).await;
    let stored = live.profiles.get(id).expect("the stored agent");
    let mode = live
        .manager
        .activation_mode(&stored, false, &launch_budget())
        .expect("the harness resolves");
    assert_eq!(mode, SpawnMode::Resume, "the stored session is resumed");
    let mark = log_len();
    let (_info, events, took) = live.start(&stored, mode);
    println!("§19 claude reopen (spawn → ready) {took:?}");
    for line in log_lines(mark, id, "acp: link ready") {
        println!("§19 log: {line}");
    }
    let from = live.user_turn(
        id,
        &events,
        "What single word did you reply with to my first message? Answer with that word only.",
    );
    let answer = events.text_after(from);
    println!("claude answer after the restart: {answer}");
    assert!(
        answer.contains("PONG"),
        "resume: the history is not there: {answer}"
    );
    assert_eq!(
        live.manager.agent_backend_session_id(id),
        Some(session.clone())
    );
    live.end().await;
    println!(
        "claude session (under the temporary config dir, removed with the scene): {}",
        session.as_str()
    );
}

/// A second daemon run over the same scene root (its profile file and library state).
async fn live_again(root: &Path) -> Live {
    let library = root.join("lib");
    if library.is_dir() {
        live(root, Some(&library)).await
    } else {
        live(root, None).await
    }
}

/// The value the meta scene's settings asset gives `ENGRAM_ACP_LIVE`.
const SETTINGS_SENTINEL: &str = "acp-live-settings-7f3e";

/// The claude `_meta.claudeCode.options` live (ADR-0483 decision 6): the setting sources, a preset's library skill and folder
///   entry and a profile extra flag reach the CLI's command line; the preset's settings file reaches the CLI and is applied —
///   its `UserPromptSubmit` hook runs and sees the file's `env` value ([`SETTINGS_SENTINEL`]). One model turn.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 model turn"]
async fn claude_meta_options_reach_the_cli() {
    let root = scene_root("claude-meta");
    let _config = ClaudeConfig::new(&root);
    let lib = root.join("lib");
    let folder = root.join("folder-a");
    std::fs::create_dir_all(&folder).unwrap();
    put(
        &lib.join("skills").join("live-lib").join("SKILL.md"),
        "---\nname: live-lib\ndescription: A live-test skill. It does nothing.\n---\n\nThis skill does nothing.\n",
    );
    put(
        &lib.join("S.yaml"),
        &format!("kind: settings\nversion: 1\nclaude:\n  env:\n    ENGRAM_ACP_LIVE: \"{SETTINGS_SENTINEL}\"\n"),
    );
    let markers = root.join("markers.txt");
    let literal = serde_json::to_string(markers.to_str().unwrap()).unwrap();
    let hook = lib.join("hooks").join("mark");
    put(
        &hook.join("mark.js"),
        &format!(
            "require('fs').appendFileSync({literal}, process.argv[2] + ' ' + (process.env.ENGRAM_ACP_LIVE || '-') + '\\n');\n"
        ),
    );
    let definition = json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [
        { "type": "command", "command": "node \"${CLAUDE_PLUGIN_ROOT}/mark.js\" prompt" }
    ] }] } });
    put(&hook.join("hooks.json"), &definition.to_string());
    put(
        &lib.join("P.yaml"),
        &format!(
            "kind: preset\nversion: 1\nsettings:\n  - library/S.yaml\nskills:\n  - library/skills/live-lib\nhooks:\n  - library/hooks/mark\nfolders:\n  - '{}'\n",
            folder.display()
        ),
    );
    let live = live(&root, Some(&lib)).await;
    let launch = live.launch_of("claude-agent-acp");
    let mut profile = agent(
        "acp-live-claude-meta",
        "claude",
        &root.join("work"),
        vec!["--fallback-model".to_owned(), "sonnet".to_owned()],
    );
    profile.presets = vec![AttachedPreset {
        path: "library/P.yaml".to_owned(),
    }];
    let id = profile.id;
    let (_info, events, _took) = live.start(&profile, SpawnMode::Fresh);
    let members = log_tree("at ready", &launch);
    let cli = named(&members, "claude.exe");
    assert_eq!(cli.len(), 1, "{members:?}");
    let line = cli[0].cmdline.clone();
    println!("§19 claude CLI command line: {}", masked(&line));
    let from = live.user_turn(id, &events, "Reply with the word OK and nothing else.");
    println!("claude answer: {}", events.text_after(from));
    let expected = format!("prompt {SETTINGS_SENTINEL}");
    let applied = wait_until(Duration::from_secs(30), || {
        std::fs::read_to_string(&markers)
            .is_ok_and(|text| text.lines().any(|l| l.trim() == expected))
    });
    let marked = std::fs::read_to_string(&markers).unwrap_or_default();
    println!("§19 claude settings file applied (hook ran, env {SETTINGS_SENTINEL}): {applied} — markers: {marked:?}");
    let session = live.manager.agent_backend_session_id(id);
    live.kill(id);
    live.end().await;
    println!(
        "claude session (under the temporary config dir, removed with the scene): {:?}",
        session.as_ref().map(|s| s.as_str())
    );
    for flag in [
        "--settings",
        "--initialize-fields=settings",
        "--plugin-dir",
        "--add-dir",
        "--fallback-model",
        "--setting-sources",
    ] {
        println!("§19 claude CLI flag {flag}: {}", line.contains(flag));
    }
    // claude-agent-sdk hands the settings option to the CLI in its initialize request over stdin, not as `--settings`.
    assert!(
        line.contains("--initialize-fields=settings"),
        "settings: {}",
        masked(&line)
    );
    assert!(
        applied,
        "settings: the settings file's hook and env did not reach the CLI: {marked:?}"
    );
    assert!(
        line.contains("--setting-sources=project,local"),
        "setting sources: {}",
        masked(&line)
    );
    assert!(line.contains("--plugin-dir"), "plugins: {}", masked(&line));
    assert!(
        line.contains("--add-dir"),
        "additional directories: {}",
        masked(&line)
    );
    assert!(
        line.contains(&folder.to_string_lossy().to_string()),
        "the folder entry: {}",
        masked(&line)
    );
    assert!(
        line.contains("--fallback-model sonnet"),
        "extraArgs: {}",
        masked(&line)
    );
}

// ── codex ────────────────────────────────────────────────────────────────────────────────

/// The value the scene's dotted preset line gives `ENGRAM_DOTTED_KEY` in the shell commands codex runs.
const DOTTED_SENTINEL: &str = "dotted-7f3e";

/// A library whose preset attaches the hook component `hooks/mark` (`UserPromptSubmit`: node appends `prompt` to the scene's
///   `markers.txt`) and a settings asset with two `-c` lines (`CODEX_CONFIG` keys in chat): `model_reasoning_effort=low`
///   and the dotted `shell_environment_policy.set.ENGRAM_DOTTED_KEY` = [`DOTTED_SENTINEL`].
fn codex_library(root: &Path) -> (PathBuf, PathBuf) {
    let lib = root.join("lib");
    let hook = lib.join("hooks").join("mark");
    let markers = root.join("markers.txt");
    let literal = serde_json::to_string(markers.to_str().unwrap()).unwrap();
    put(
        &hook.join("mark.js"),
        &format!("require('fs').appendFileSync({literal}, process.argv[2] + '\\n');\n"),
    );
    let definition = json!({ "hooks": { "UserPromptSubmit": [{ "hooks": [
        { "type": "command", "command": "node \"${CLAUDE_PLUGIN_ROOT}/mark.js\" prompt" }
    ] }] } });
    put(&hook.join("hooks.json"), &definition.to_string());
    put(
        &lib.join("S.yaml"),
        &format!("kind: settings\nversion: 1\ncodex:\n  - model_reasoning_effort=low\n  - shell_environment_policy.set.ENGRAM_DOTTED_KEY={DOTTED_SENTINEL}\n"),
    );
    put(
        &lib.join("P.yaml"),
        "kind: preset\nversion: 1\nsettings:\n  - library/S.yaml\nhooks:\n  - library/hooks/mark\n",
    );
    (lib, markers)
}

fn marker_count(markers: &Path) -> usize {
    std::fs::read_to_string(markers)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.trim() == "prompt")
        .count()
}

/// The thread's rollout under the codex home (`CODEX_HOME`, else `~/.codex`): `sessions/…/rollout-…-<thread>.jsonl`.
fn rollout_of(thread: &str) -> Option<String> {
    fn find(dir: &Path, suffix: &str) -> Option<PathBuf> {
        for entry in std::fs::read_dir(dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(found) = find(&path, suffix) {
                    return Some(found);
                }
            } else if path.to_string_lossy().ends_with(suffix) {
                return Some(path);
            }
        }
        None
    }
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| engram_dashboard_platform::env::home_dir().map(|home| home.join(".codex")))?;
    let path = find(&home.join("sessions"), &format!("-{thread}.jsonl"))?;
    std::fs::read_to_string(path).ok()
}

/// The thread's rollout entries from line `from` on (0-based), each parsed.
fn rollout_entries(thread: &str, from: usize) -> Option<Vec<Value>> {
    let text = rollout_of(thread)?;
    Some(
        text.lines()
            .skip(from)
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect(),
    )
}

/// How many lines the thread's rollout holds now; a thread with no rollout fails.
fn rollout_len(thread: &str) -> usize {
    rollout_of(thread)
        .unwrap_or_else(|| panic!("no rollout for thread {thread} under the codex home"))
        .lines()
        .count()
}

/// The first rollout entry of the thread from line `from` on that satisfies `want` (30 s hang guard); a missing rollout, or
///   no such entry by then, fails.
fn rollout_entry(thread: &str, from: usize, what: &str, want: impl Fn(&Value) -> bool) -> Value {
    let mut found = None;
    let mut rollout = false;
    wait_until(Duration::from_secs(30), || {
        let entries = rollout_entries(thread, from);
        rollout = entries.is_some();
        found = entries.and_then(|entries| entries.into_iter().find(|e| want(e)));
        found.is_some()
    });
    assert!(
        rollout,
        "no rollout for thread {thread} under the codex home"
    );
    found.unwrap_or_else(|| {
        panic!("the rollout of thread {thread} holds no {what} after line {from}")
    })
}

/// AC2–AC6 for codex over ACP, and the ADR-0475 decision 20 gate: the npm `codex.cmd` is followed to `codex.exe`, started by the
///   adapter directly as `codex.exe app-server`; an attached hook runs, trusted, on a fresh chat and on the chat reopened after a
///   daemon restart; mail both ways; per-turn tokens; the preset's `-c` lines reach the thread (`CODEX_CONFIG`) — the rollout's
///   turn context has the effort the undotted one sets, and on the reopened chat a shell command prints the variable the
///   dotted one sets; a cancel of a running pwsh command kills it and keeps the app-server.
// ADR-0420
// ADR-0475 decision 20
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — 4 model turns, threads left in ~/.codex"]
async fn codex_chat_over_acp_end_to_end() {
    let root = scene_root("codex");
    let (lib, markers) = codex_library(&root);
    let live = live(&root, Some(&lib)).await;
    let launch = live.launch_of("codex-acp");
    let captured = peer(&live);
    let work = root.join("work");
    let mut profile = agent("acp-live-codex", "codex", &work, Vec::new());
    profile.presets = vec![AttachedPreset {
        path: "library/P.yaml".to_owned(),
    }];
    let id = profile.id;

    let mark = log_len();
    let binding = watch_binding(&live.control, Instant::now());
    let (_info, events, took) = live.start(&profile, SpawnMode::Fresh);
    let first_binding = binding.join().expect("the binding watcher");
    println!(
        "§19 codex: activation (spawn → ready) {took:?}; first MCP binding at {first_binding:?}"
    );
    for line in log_lines(mark, id, "acp: link ready") {
        println!("§19 log: {line}");
    }
    assert!(
        live.control.bound_session_count() >= 1,
        "AC2: no MCP binding at ready"
    );
    let ready = tree_of(&launch);
    assert!(
        ready.iter().all(|p| !holds_bearer(&p.cmdline)),
        "AC6: a bearer-shaped value on a command line of the tree"
    );
    print_tree("at ready", &ready);
    let root_pid = ready[0].pid;
    let app_server: Vec<&Proc> = ready
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case("codex.exe") && p.cmdline.contains("app-server"))
        .collect();
    assert_eq!(app_server.len(), 1, "one codex app-server: {ready:?}");
    assert_eq!(
        app_server[0].ppid, root_pid,
        "ADR-0483: the adapter starts codex.exe directly (the npm shim followed): {ready:?}"
    );

    let from = events.len();
    let sent = live.mail(
        "acp-live-codex",
        "Reply with exactly the word PONG and nothing else.",
    );
    assert_eq!(
        sent["results"][0]["status"], "delivered",
        "AC3: mail in: {sent}"
    );
    live.wait_end(&events, from);
    let answer = events.text_after(from);
    println!("codex answer to the mail: {answer}");
    assert!(answer.contains("PONG"), "AC3: {answer}");
    let usage = events.usage_after(from);
    println!("§19 codex turn usage (input with cache, output): {usage:?}");
    assert!(
        usage.iter().any(|(i, o)| i + o > 0),
        "AC5: no per-turn tokens: {usage:?}"
    );
    assert!(
        wait_until(Duration::from_secs(30), || marker_count(&markers) >= 1),
        "ADR-0475 decision 20: the attached hook did not run on the fresh chat: {:?}",
        std::fs::read_to_string(&markers)
    );
    println!(
        "§19 codex hook gate (fresh): ran, markers = {}",
        marker_count(&markers)
    );
    log_tree("after the first prompt", &launch);
    let thread = live
        .manager
        .agent_backend_session_id(id)
        .expect("the committed thread id");
    // This scene created the thread, so its first turn context is the turn this scene started first.
    let context = rollout_entry(thread.as_str(), 0, "turn context", |e| {
        e["type"] == "turn_context"
    });
    let effort = context["payload"]["effort"].clone();
    println!("§19 codex CODEX_CONFIG model_reasoning_effort=low: the first turn context's effort is {effort}");
    assert_eq!(
        effort, "low",
        "the preset line model_reasoning_effort=low did not reach the thread's first turn"
    );

    let from = live.user_turn(
        id,
        &events,
        &format!("Use your engram send_message tool to send the text hello-from-codex to the agent named {PEER}, then reply DONE."),
    );
    println!("codex answer to the send: {}", events.text_after(from));
    assert!(
        wait_until(Duration::from_secs(30), || received(
            &captured,
            "hello-from-codex"
        )),
        "AC3: the agent's mail did not reach {PEER}: {:?}",
        events.after(from)
    );

    let cancel = cancel_scene(
        &live,
        id,
        &events,
        &launch,
        "Run the shell command `Start-Sleep -Seconds 60` and then reply done.",
        &["pwsh.exe", "powershell.exe"],
        "Start-Sleep",
        "codex.exe",
        "app-server",
    );
    println!(
        "codex cancel: ended in {:?}, replacements {}",
        cancel.ended_in, cancel.replacements
    );
    live.end().await;

    let live = live_again(&root).await;
    let stored = live.profiles.get(id).expect("the stored agent");
    let mode = live
        .manager
        .activation_mode(&stored, false, &launch_budget())
        .expect("the harness resolves");
    assert_eq!(mode, SpawnMode::Resume, "the stored thread is resumed");
    let mark = log_len();
    let (_info, events, took) = live.start(&stored, mode);
    println!("§19 codex reopen (spawn → ready) {took:?}");
    for line in log_lines(mark, id, "acp: link ready") {
        println!("§19 log: {line}");
    }
    let before = marker_count(&markers);
    let reopened_at = rollout_len(thread.as_str());
    let from = live.user_turn(
        id,
        &events,
        "Run the shell command `echo $env:ENGRAM_DOTTED_KEY` and reply with its output only.",
    );
    println!(
        "codex answer after the restart: {}",
        events.text_after(from)
    );
    println!(
        "§19 codex turn usage after the restart (input with cache, output): {:?}",
        events.usage_after(from)
    );
    assert!(
        wait_until(Duration::from_secs(30), || marker_count(&markers) > before),
        "ADR-0475 decision 20: the attached hook did not run on the reopened chat: {:?}",
        std::fs::read_to_string(&markers)
    );
    println!(
        "§19 codex hook gate (reopened): ran, markers = {}",
        marker_count(&markers)
    );
    assert_eq!(
        live.manager.agent_backend_session_id(id),
        Some(thread.clone())
    );
    // The shell command's own output record of the reopened launch's turn — not the prompt or the model's answer.
    let output = rollout_entry(
        thread.as_str(),
        reopened_at,
        "tool output holding the dotted key's value",
        |e| {
            e["type"] == "response_item"
                && e["payload"]["type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("_call_output"))
                && e["payload"]["output"].to_string().contains(DOTTED_SENTINEL)
        },
    );
    println!(
        "§19 codex CODEX_CONFIG dotted key shell_environment_policy.set.ENGRAM_DOTTED_KEY in the reopened turn's {} record: true",
        output["payload"]["type"]
    );
    live.end().await;
    println!(
        "codex thread left under ~/.codex/sessions: {}",
        thread.as_str()
    );
}

/// A preset under `lib` named `name` attaching one hook component whose only command is `n` characters long.
fn sized_hook_preset(lib: &Path, name: &str, n: usize) -> String {
    let definition = json!({ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "x".repeat(n) }] }] } });
    put(
        &lib.join("hooks").join(name).join("hooks.json"),
        &definition.to_string(),
    );
    put(
        &lib.join(format!("{name}.yaml")),
        &format!("kind: preset\nversion: 1\nhooks:\n  - library/hooks/{name}\n"),
    );
    format!("library/{name}.yaml")
}

/// The (needed, limit) a refused chat launch names.
fn budget_of(refusal: &str) -> (usize, usize) {
    let at = refusal
        .find("needs ")
        .unwrap_or_else(|| panic!("not a budget refusal: {refusal}"));
    let words: Vec<&str> = refusal[at..].split_whitespace().collect();
    let number = |w: &str| {
        w.trim_matches(|c: char| !c.is_ascii_digit())
            .parse::<usize>()
            .expect("a number")
    };
    (number(words[1]), number(words[3]))
}

/// ADR-0420 decision 9 over ACP: a near-limit hook set with a provider override, through the `.exe` `CODEX_PATH` (the npm shim
///   followed) and through a `.cmd` one the launch cannot follow — each form's refusal names its count, a hook set sized to the
///   limit starts, and the command line the process really got is exactly that many UTF-16 units (the rendered line = the
///   launch's count). No model turn: the provider is a closed local port.
// ADR-0420
// ADR-0483
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — no model turn"]
async fn codex_near_limit_hooks_through_exe_and_cmd_with_a_provider_override() {
    let root = scene_root("codex-limit");
    let lib = root.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let wrapper = root.join("wrapper");
    let codex_exe = {
        let path = std::env::var_os("PATH").expect("PATH");
        std::env::split_paths(&path)
            .flat_map(|dir| {
                [
                    dir.join("codex.exe"),
                    dir.join(r"node_modules\@openai\codex\node_modules\@openai\codex-win32-x64\vendor\x86_64-pc-windows-msvc\bin\codex.exe"),
                ]
            })
            .find(|p| p.is_file())
            .expect("codex.exe on the PATH or behind its npm shim")
    };
    put(
        &wrapper.join("codex.cmd"),
        &format!("@echo off\r\n\"{}\" %*\r\n", codex_exe.display()),
    );
    let presets: Vec<String> = ["over-exe", "over-cmd"]
        .iter()
        .map(|name| sized_hook_preset(&lib, name, 40_000))
        .collect();
    let live = live(&root, Some(&lib)).await;
    let launch = live.launch_of("codex-acp");
    let provider = json!({ "model_providers": { "engram-live": {
        "name": "engram-live", "base_url": "http://127.0.0.1:9/v1", "wire_api": "responses", "http_headers": { "X-Live": "1" }
    } } })
    .to_string();
    let daemon_path = std::env::var("PATH").expect("PATH");
    for (form, over, path) in [
        (".exe", &presets[0], daemon_path.clone()),
        (
            ".cmd",
            &presets[1],
            format!("{};{daemon_path}", wrapper.display()),
        ),
    ] {
        let env = vec![
            ("PATH".to_owned(), path),
            ("MODEL_PROVIDER".to_owned(), "engram-live".to_owned()),
            ("CODEX_CONFIG".to_owned(), provider.clone()),
        ];
        let mut refused_profile = agent(
            &format!("acp-live-limit-{}", &form[1..]),
            "codex",
            &root.join("work"),
            Vec::new(),
        );
        refused_profile.env = env.clone();
        refused_profile.presets = vec![AttachedPreset { path: over.clone() }];
        live.profiles
            .try_upsert(refused_profile.clone())
            .expect("save");
        let refusal = live
            .manager
            .activate_profile(&refused_profile, SpawnMode::Fresh)
            .expect_err("a hook set over the budget is refused")
            .to_string();
        println!("§19 codex {form} refusal: {refusal}");
        let (needed, limit) = budget_of(&refusal);
        let fit = 40_000 - (needed - limit);
        let name = format!("fit-{}", &form[1..]);
        let fitting = sized_hook_preset(&lib, &name, fit);
        let mut profile = agent(
            &format!("acp-live-fit-{}", &form[1..]),
            "codex",
            &root.join("work"),
            Vec::new(),
        );
        profile.env = env;
        profile.presets = vec![AttachedPreset { path: fitting }];
        let id = profile.id;
        let (_info, _events, _took) = live.start(&profile, SpawnMode::Fresh);
        let members = log_tree(&format!("{form} near the limit"), &launch);
        let started = match form {
            ".exe" => members
                .iter()
                .find(|p| {
                    p.name.eq_ignore_ascii_case("codex.exe") && p.cmdline.contains("app-server")
                })
                .cloned(),
            _ => members
                .iter()
                .find(|p| {
                    p.name.eq_ignore_ascii_case("cmd.exe")
                        && p.cmdline.to_ascii_lowercase().contains("codex.cmd")
                })
                .cloned(),
        }
        .unwrap_or_else(|| panic!("{form}: the started command is not in the tree: {members:?}"));
        let real = started.cmdline.encode_utf16().count();
        println!("§19 codex {form}: the real startup line is {real} UTF-16 units; the launch counted {limit} (limit {limit})");
        live.kill(id);
        assert_eq!(
            real, limit,
            "{form}: the rendered line is not the line the process got"
        );
        assert!(
            started.cmdline.contains("model_provider"),
            "{form}: no provider override on the line"
        );
    }
    live.end().await;
}

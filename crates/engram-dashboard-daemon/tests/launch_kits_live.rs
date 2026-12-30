//! Real launch materials, live — the library service as the manager's launch-kit source, over the repo `defaults\`,
//! with real claude and codex (scenes L1–L11). Both reach the harnesses through the daemon's registry over the repo
//! `plugins\` (the built-in plugin, built by `node scripts/build-plugins.mjs`) as in production (ADR-0441): terminal
//! launches as the plugin builds them, chat launches over ACP on the adapters of the shared runtime folder
//! (`support/acp_live.rs`; the first lane that needs it fills it). The chat scenes are TRD S52.5 §9.4's launch-materials
//! checklist: each material reaches the adapter or the launch is refused naming it.
//!
//! ★Every scene is `#[ignore]`★ — the claude and codex lanes run them (`.claude/skill-bindings/qa.md`). L1, L2, L4,
//!   claude L5, claude L6 and L7 spend **one real claude turn each** (claude L5 also spawns claude a second time, with no
//!   turn); L3 and codex L5 each spawn codex twice (chat and terminal) and spend **one real model turn** on the chat
//!   one; codex L6 is a refused codex chat start with no turn; claude L8 spawns claude terminal once with no turn; L9
//!   spends one turn of a cheap model on each CLI's terminal; claude L10 one and claude L11 one or two of it. Auth needed.
//! ★The service is built here, not through the daemon assembly★ — the same values as production (the repo built-in
//!   folder, the production folder waits), but a temporary launch root, home and profile store under one scene root
//!   (removed on drop), so the launch writes nothing outside it and codex's own skill roots under the home are empty.
//!   L4, L5 and L7 register one temporary library mount, L6 two. A real MCP server and control channel stand behind the
//!   agents, so claude's engram tools are really attached.
//! ★The CLIs still keep their own records outside it★ — each claude turn leaves a session transcript under the real
//!   `~/.claude/projects/`, and each codex turn (L3, codex L5, codex L9) leaves one thread in the real `~/.codex`
//!   (its id is printed). Removing them is the user's call.
//!
//! Run: `cargo test -p engram-dashboard-daemon --test launch_kits_live -- --ignored --test-threads=1 --nocapture`
//!   (`claude_` / `codex_` select one lane).
// ADR-0311
// ADR-0316
// ADR-0327
// ADR-0328
// ADR-0337
// ADR-0341
// ADR-0387
// ADR-0420
// ADR-0475
// ADR-0579
// ADR-0590

#[allow(dead_code)]
#[path = "support/acp_live.rs"]
mod acp_live;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uuid::Uuid;

use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::launch::{LaunchPorts, Notice, StdLaunchFs};
use engram_dashboard_agent::manager::{AgentManager, NoticeDelivery, StopCondition, StopOutcome};
use engram_dashboard_agent::persistence::FileProfileStore;
use engram_dashboard_agent::profile::{
    AgentLaunch, AgentOutputFormat, AgentProfile, AttachedPreset, ProfileRegistry, SpawnMode,
};
use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
use engram_dashboard_agent::types::{
    AgentId, AgentInfo, AgentStatus, ControlChannel, InputOrigin, OutputEvent, OutputFrame,
    OutputPayload, OutputSink, SinkError, SinkId, StatusSink,
};
use engram_dashboard_asset_library::backends::AgentBackends;
use engram_dashboard_asset_library::folder::{
    BoundedIo, LaunchWaits, StdFolderOps, ThreadSpawn, IO_LIMIT, LIST_CAP,
};
use engram_dashboard_asset_library::launch::merge_instructions;
use engram_dashboard_asset_library::store::FsStore;
use engram_dashboard_asset_library::{LibraryService, LibraryValues};
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_daemon::control::ingress::{handle_send, ControlCommand};
use engram_dashboard_daemon::control::mcp_server::{
    start_mcp_server_without_help, CommandTableSlot, ManagerSlot, McpServerHandle, MessagingSlot,
};
use engram_dashboard_daemon::control::registry::{BoundIdentity, ControlRegistry};
use engram_dashboard_daemon::control::DaemonControlChannel;
use engram_dashboard_daemon::harnesses::DaemonHarnesses;
use engram_dashboard_daemon::messaging_host;
use engram_dashboard_daemon::runtime_wiring::{DaemonRuntime, RuntimeHandle};
use engram_dashboard_messaging::envelope::Entrance;
use engram_dashboard_messaging::ledger::DeliveryStatus;
use engram_dashboard_messaging::service::MessagingService;
use engram_dashboard_plugin_host::HarnessRegistry;

/// The runtime keys of the chat adapters (the manifest's `chat.adapter`).
const CLAUDE_ADAPTER: &str = "claude-agent-acp";

/// How long a real model turn may take before the scene gives up.
const TURN_DEADLINE: Duration = Duration::from_secs(240);

/// The question of every claude turn — what the stream-json `init` lists, asked of the model.
const TOOLS_QUESTION: &str = "Without calling any tool, list the names of every tool you have whose name starts with mcp__engram, comma-separated, and nothing else.";

// ── Harness ─────────────────────────────────────────────────────────────────────────────────

struct NoopStatus;
impl StatusSink for NoopStatus {
    fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
    fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
}

/// Every event and byte of one agent, in ring order.
#[derive(Clone)]
struct Events {
    id: SinkId,
    seen: Arc<Mutex<Vec<OutputEvent>>>,
    bytes: Arc<Mutex<Vec<u8>>>,
}

impl Events {
    fn new() -> Self {
        Events {
            id: Uuid::new_v4(),
            seen: Arc::new(Mutex::new(Vec::new())),
            bytes: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn len(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    /// A turn ended after event `from` — a chat turn over ACP ends with `TurnEnd` (`MessageDone` is the native claude
    /// decoder's end, kept as an end too).
    fn turn_ended_after(&self, from: usize) -> bool {
        self.seen.lock().unwrap()[from..].iter().any(|e| {
            matches!(
                e,
                OutputEvent::TurnEnd { .. } | OutputEvent::MessageDone { .. }
            )
        })
    }

    fn text_after(&self, from: usize) -> String {
        self.seen.lock().unwrap()[from..]
            .iter()
            .filter_map(|e| match e {
                OutputEvent::TextDelta { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    }

    fn debug_after(&self, from: usize) -> String {
        self.seen.lock().unwrap()[from..]
            .iter()
            .map(|e| format!("{e:?}"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn saw_bytes(&self, needle: &[u8]) -> bool {
        self.bytes
            .lock()
            .unwrap()
            .windows(needle.len())
            .any(|w| w == needle)
    }
}

impl OutputSink for Events {
    fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
        match frame.payload {
            OutputPayload::Event(e) => self.seen.lock().unwrap().push(e.clone()),
            OutputPayload::Bytes(b) => self.bytes.lock().unwrap().extend_from_slice(b),
        }
        Ok(())
    }
    fn sink_id(&self) -> SinkId {
        self.id
    }
}

/// A temporary root for one scene, outside this repository. ★Removed on drop★ (directory links first, so a link's
/// target survives) — best effort; it only prints what it could not remove.
struct SceneRoot(PathBuf);

impl std::ops::Deref for SceneRoot {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for SceneRoot {
    fn drop(&mut self) {
        remove_root(&self.0);
    }
}

fn scene_root(tag: &str) -> SceneRoot {
    let root = std::env::temp_dir().join(format!("engram-kits-{tag}-{}", Uuid::new_v4().simple()));
    for folder in ["launch", "home", "store", "mcp"] {
        std::fs::create_dir_all(root.join(folder)).expect("create the scene root");
    }
    SceneRoot(root)
}

fn remove_root(root: &Path) {
    fn unlink(dir: &Path) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                if let Err(e) = std::fs::remove_dir(&path).or_else(|_| std::fs::remove_file(&path))
                {
                    eprintln!("could not remove the link {}: {e}", path.display());
                }
            } else if meta.is_dir() {
                unlink(&path);
            }
        }
    }
    unlink(root);
    if let Err(e) = std::fs::remove_dir_all(root) {
        eprintln!("could not remove {}: {e}", root.display());
    }
}

/// Every path under `dir` (relative), not following directory links.
fn listing(dir: &Path) -> BTreeSet<String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let rel = path
                .strip_prefix(base)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let kind = std::fs::symlink_metadata(&path)
                .expect("metadata")
                .file_type();
            if kind.is_symlink() {
                out.insert(format!("{rel} (link)"));
            } else if kind.is_dir() {
                out.insert(format!("{rel}/"));
                walk(base, &path, out);
            } else {
                out.insert(rel);
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(dir, dir, &mut out);
    out
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("create the parent folder");
    std::fs::write(path, text).expect("write the file");
}

fn repo_builtin() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults")
}

/// The built-in default preset's (`built-in/presets/default.yaml`) instructions file as a launch writes it: the shipped priming, merged on its own.
fn merged_priming() -> String {
    let priming = std::fs::read_to_string(repo_builtin().join("instructions/priming.md"))
        .expect("read defaults/instructions/priming.md");
    merge_instructions(Some(&priming), &[])
}

/// One scene's manager: the library service (production values over the scene root; its mounts as [`live_mounts`]
/// registers them) plugged in as the launch-kit source, a real MCP server and control channel, a profile store in the
/// scene root, the harness registry and the runtime store chat runs on ([`acp_live`]).
struct Live {
    manager: Arc<AgentManager>,
    profiles: Arc<ProfileRegistry>,
    control: Arc<ControlRegistry>,
    mcp: McpServerHandle,
    registry: Arc<HarnessRegistry>,
    port: Arc<DaemonRuntime>,
    _runtime: RuntimeHandle,
}

/// [`live_mounts`] with `library` as the one mount `library`, or with no mount.
async fn live(root: &Path, library: Option<PathBuf>) -> Live {
    match library {
        Some(library) => live_mounts(root, &[("library", library.as_path())]).await,
        None => live_mounts(root, &[]).await,
    }
}

/// A scene's manager whose library registers `mounts` (name, folder) in that order, as production reads them:
/// `library.json` in the scene's state folder. No mount writes no file, and with no first start the library then has
/// no mount.
async fn live_mounts(root: &Path, mounts: &[(&str, &Path)]) -> Live {
    live_over(
        root,
        mounts,
        Arc::new(NoopStatus),
        Arc::new(MessagingSlot::new()),
    )
    .await
}

/// [`live`] with no mount and with mail as the daemon wires it: the gate over the manager's turn table, and its bells rung through the flush
///   worker.
async fn live_with_mail(root: &Path) -> (Live, Arc<MessagingService>) {
    let (flush_tx, flush_rx) = tokio::sync::mpsc::unbounded_channel();
    let idle = Arc::new(messaging_host::IdleCoalescer::new());
    let status = Arc::new(messaging_host::MessagingFlushSink::new_test(
        Box::new(NoopStatus),
        flush_tx.clone(),
        idle.clone(),
    ));
    let slot = Arc::new(MessagingSlot::new());
    let live = live_over(root, &[], status, slot.clone()).await;
    let bell = Arc::new(messaging_host::ChannelIdleNotifier::new(
        flush_tx,
        idle.clone(),
    ));
    let gate = messaging_host::busy_gate_for_manager(live.manager.clone(), bell.clone());
    let messaging = Arc::new(
        messaging_host::messaging_for_manager_gated(
            live.manager.clone(),
            live.control.clone(),
            Arc::new(gate),
        )
        .with_flush_trigger(bell),
    );
    slot.set(messaging.clone());
    // Detached: it ends with the scene's runtime.
    drop(messaging_host::spawn_flush_worker(
        flush_rx,
        messaging_host::FlushWiring {
            messaging: slot,
            idle,
        },
    ));
    (live, messaging)
}

async fn live_over(
    root: &Path,
    mounts: &[(&str, &Path)],
    status: Arc<dyn StatusSink>,
    messaging: Arc<MessagingSlot>,
) -> Live {
    let control_registry = Arc::new(ControlRegistry::new());
    let manager_slot = Arc::new(ManagerSlot::new());
    let (relay_bus, relay_sweeper) =
        engram_dashboard_daemon::command_delivery::CommandBus::without_commands();
    // Held for the process — dropping it closes the seat table (`control_send.rs` `hold_for_the_process`).
    std::mem::forget(relay_sweeper);
    let mcp = start_mcp_server_without_help(
        control_registry.clone(),
        manager_slot.clone(),
        messaging,
        Arc::new(CommandTableSlot::new()),
        relay_bus,
    )
    .await
    .expect("start the MCP server");
    let control: Arc<dyn ControlChannel> = Arc::new(DaemonControlChannel::new(
        control_registry.clone(),
        mcp.url.clone(),
        engram_dashboard_daemon::control::mcp_config::McpDir::new(root.join("mcp")),
        None,
    ));
    let profiles = Arc::new(ProfileRegistry::new(Arc::new(FileProfileStore::new(
        root.join("store"),
    ))));
    let state = root.join("state");
    if !mounts.is_empty() {
        std::fs::create_dir_all(&state).expect("create the state folder");
        let mounts: Vec<serde_json::Value> = mounts
            .iter()
            .map(|(name, folder)| serde_json::json!({ "name": name, "path": folder.to_str().unwrap() }))
            .collect();
        let config = serde_json::json!({ "schema_version": 2, "mounts": mounts });
        std::fs::write(state.join("library.json"), config.to_string()).expect("write library.json");
    }
    let registry = acp_live::builtin_registry(root, &control_registry);
    let (port, runtime) = acp_live::shared_runtime(&registry);
    let harnesses: Arc<dyn HarnessLookup> = Arc::new(DaemonHarnesses(registry.clone()));
    let library = Arc::new(LibraryService::new(
        LibraryValues {
            registry: profiles.clone(),
            backends: Arc::new(AgentBackends::new(harnesses.clone())),
            config: engram_dashboard_asset_library::config::load(&state),
            default_root: root.join("default-library"),
            daemon_id: Uuid::new_v4().to_string(),
            root_generation_base: 1,
            builtin_dir: Some(repo_builtin()),
            shipped_dir: None,
            shipped_digests: Default::default(),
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
    let tracker = Arc::new(SessionTracker::new(
        TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    let manager = Arc::new(
        AgentManager::new_with_control(status, profiles.clone(), tracker, control)
            .with_harnesses(harnesses)
            .with_runtime(port.clone())
            .with_attach_watch(control_registry.clone())
            .with_launch_ports(LaunchPorts {
                kits: library,
                fs: Arc::new(StdLaunchFs),
            }),
    );
    manager_slot.set(manager.clone());
    Live {
        manager,
        profiles,
        control: control_registry,
        mcp,
        registry,
        port,
        _runtime: runtime,
    }
}

impl Live {
    /// The command line of the scene's one claude chat CLI in the tree of the newest claude adapter root: a `claude.exe`, or
    ///   the adapter's Node running a `cli.js` from outside the adapter's install — the guest runs a script CLI (an npm shim
    ///   that leads to `cli.js`) under the adapter's Node (ADR-0483 decision 6).
    fn claude_cli_line(&self) -> String {
        let launch = acp_live::adapter_launch(&self.port, &self.registry, CLAUDE_ADAPTER);
        let members = acp_live::tree_of(&launch);
        let lower = |path: &Path| path.to_string_lossy().to_ascii_lowercase();
        let node = lower(&launch.node);
        // The adapter's install folder: the parent of the first `node_modules` above its script.
        let install = launch
            .script
            .ancestors()
            .find(|dir| dir.file_name().is_some_and(|name| name == "node_modules"))
            .and_then(Path::parent)
            .map(lower)
            .expect("the adapter script sits under node_modules");
        let runs_cli_script = |p: &acp_live::Proc| {
            let line = p.cmdline.to_ascii_lowercase().replace('/', "\\");
            p.name.eq_ignore_ascii_case("node.exe")
                && line.contains(&node)
                && line.contains("\\cli.js")
                && !line.contains(&install)
        };
        let found: Vec<&acp_live::Proc> = members
            .iter()
            .filter(|p| p.name.eq_ignore_ascii_case("claude.exe") || runs_cli_script(p))
            .collect();
        assert_eq!(
            found.len(),
            1,
            "one claude CLI (claude.exe or Node + cli.js) under {CLAUDE_ADAPTER}: {members:?}"
        );
        found[0].cmdline.clone()
    }

    /// Saves `profile` and starts it fresh — the launch folder of that incarnation.
    fn start(&self, profile: &AgentProfile) -> (AgentInfo, Events) {
        self.profiles
            .try_upsert(profile.clone())
            .expect("save the profile");
        let info = self
            .manager
            .activate_profile(profile, SpawnMode::Fresh)
            .expect("activation");
        let events = Events::new();
        self.manager
            .subscribe(profile.id, Arc::new(events.clone()))
            .expect("subscribe");
        (info, events)
    }

    /// Saves `profile` and starts it fresh as a caller that shows the launch notices ([`Live::restart_reporting`]).
    fn start_reporting(&self, profile: &AgentProfile) -> (AgentInfo, Vec<Notice>, Events) {
        self.profiles
            .try_upsert(profile.clone())
            .expect("save the profile");
        self.restart_reporting(profile.id)
    }

    /// Starts the stored agent `id` fresh as a caller that shows the launch notices — the incarnation and the notices
    /// of that start (empty when this agent was already shown the same set). The stored copy carries the notice
    /// fingerprint an earlier start recorded; saving the scene's own copy again would reset it.
    fn restart_reporting(&self, id: AgentId) -> (AgentInfo, Vec<Notice>, Events) {
        let profile = self.profiles.get(id).expect("the stored profile");
        let activated = self
            .manager
            .activate_profile_reporting(&profile, SpawnMode::Fresh, NoticeDelivery::Delivered)
            .expect("activation");
        let events = Events::new();
        self.manager
            .subscribe(id, Arc::new(events.clone()))
            .expect("subscribe");
        (activated.info, activated.notices, events)
    }

    /// Sends one user turn and waits for its end — the events from before the send.
    fn one_turn(&self, id: AgentId, events: &Events, prompt: &str) -> usize {
        let from = events.len();
        self.manager
            .write_stdin(id, prompt.as_bytes(), InputOrigin::User)
            .expect("the turn is accepted");
        assert!(
            wait_until(TURN_DEADLINE, || events.turn_ended_after(from)),
            "the turn did not end within {TURN_DEADLINE:?}: {}",
            events.debug_after(from)
        );
        from
    }

    fn kill_and_reap(&self, id: AgentId) {
        self.manager.kill_agent(id).expect("kill_agent");
        assert!(
            wait_until(Duration::from_secs(20), || {
                !self.manager.list_agents().iter().any(|a| a.id == id)
            }),
            "the killed session was not reaped"
        );
    }

    /// A [`Reap`] for the started agent `id` — taken right after the start, before the scene's first assert.
    fn reap_on_drop(&self, id: AgentId) -> Reap<'_> {
        Reap {
            live: self,
            id,
            done: false,
        }
    }

    async fn end(self) {
        let manager = self.manager.clone();
        tokio::task::spawn_blocking(move || manager.shutdown_all())
            .await
            .expect("shutdown_all");
        self.mcp.shutdown().await;
    }
}

/// Kills and reaps one started agent: through [`Reap::now`] at the scene's own reap, or on drop when the scene (or that reap)
/// panicked first — otherwise the child would keep running into the next scene and hold the scene root.
struct Reap<'a> {
    live: &'a Live,
    id: AgentId,
    done: bool,
}

impl Reap<'_> {
    /// The scene's own reap, asserted ([`Live::kill_and_reap`]). Marked done only once it succeeded, so a failed reap still
    /// gets the drop's fallback.
    fn now(mut self) {
        self.live.kill_and_reap(self.id);
        self.done = true;
    }
}

impl Drop for Reap<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        // The scene is unwinding: a panic here would abort the test process, so failures are printed instead.
        if let Err(e) = self.live.manager.kill_agent(self.id) {
            eprintln!("reap on drop: kill_agent {} failed: {e:?}", self.id);
        }
        if !wait_until(Duration::from_secs(20), || {
            !self
                .live
                .manager
                .list_agents()
                .iter()
                .any(|a| a.id == self.id)
        }) {
            eprintln!(
                "reap on drop: the killed session {} was not reaped",
                self.id
            );
        }
    }
}

fn agent(name: &str, command: AgentLaunch, cwd: &Path) -> AgentProfile {
    AgentProfile::new(
        format!("{name}-{}", Uuid::new_v4().simple()),
        command,
        cwd.to_path_buf(),
        Vec::new(),
        false,
    )
}

fn claude() -> AgentLaunch {
    AgentLaunch::harness("claude", AgentOutputFormat::StreamJson, Vec::new())
}

/// A codex agent. The terminal one turns the startup update check off (a pass-through `-c`), as the codex lane's
/// terminal scene does: the TUI's update modal would otherwise hold back the composer and its idle signal whenever
/// `~/.codex` knows of a newer version — an environment state, not the launch under test.
fn codex(output_format: AgentOutputFormat) -> AgentLaunch {
    let extra_args = match output_format {
        AgentOutputFormat::Terminal => vec![
            "-c".to_string(),
            "check_for_update_on_startup=false".to_string(),
        ],
        AgentOutputFormat::StreamJson => Vec::new(),
    };
    AgentLaunch::harness("codex", output_format, extra_args)
}

/// The command line of the live process whose line holds the full path `needle` — a `cmd.exe` first (the console
/// wrapper of a script shim), else the program itself (a directly started CLI). The whole
/// path, so a process left by an aborted earlier run (another scene root) cannot answer.
#[cfg(windows)]
fn command_line_holding(needle: &Path) -> Option<String> {
    let path = needle.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -ne $PID -and $_.CommandLine -and $_.CommandLine.Contains('{path}') }} | Sort-Object {{ $_.Name -ne 'cmd.exe' }} | Select-Object -First 1 -ExpandProperty CommandLine"
    );
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    let line = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!line.is_empty()).then_some(line)
}

/// The developer texts codex recorded for `thread` — every `input_text` of a `developer` message in the thread's
/// rollout (`<codex home>/sessions/…/rollout-…-<thread>.jsonl`; the home = `CODEX_HOME`, else `~/.codex`). ★The
/// instructions an app-server thread opens with land there verbatim, as one item★ — the observation point of what
/// `thread/start`'s `developerInstructions` carried, written by the real CLI. Codex writes the file from the first turn
/// on: a thread without a turn has none (both measured, codex-cli 0.167.0).
fn rollout_developer_texts(thread: &str) -> Vec<String> {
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
        .or_else(|| engram_dashboard_platform::env::home_dir().map(|home| home.join(".codex")))
        .expect("the codex home");
    let rollout = find(&home.join("sessions"), &format!("-{thread}.jsonl"))
        .unwrap_or_else(|| panic!("no rollout of thread {thread} under {}", home.display()));
    std::fs::read_to_string(&rollout)
        .expect("read the rollout")
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|record| {
            record["type"] == "response_item"
                && record["payload"]["type"] == "message"
                && record["payload"]["role"] == "developer"
        })
        .flat_map(|record| {
            record["payload"]["content"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .filter(|item| item["type"] == "input_text")
        .filter_map(|item| item["text"].as_str().map(str::to_owned))
        .collect()
}

/// One claude turn asking for the engram tools: the answer names them and the agent (the only live one — a kill
/// revokes its sessions) bound an MCP session with our server.
fn assert_engram_tools(live: &Live, id: AgentId, events: &Events, scene: &str) {
    let from = live.one_turn(id, events, TOOLS_QUESTION);
    let answer = events.text_after(from);
    println!("{scene} answer: {answer}");
    assert!(
        answer.contains("mcp__engram__"),
        "{scene}: the engram tools are not listed: {answer}"
    );
    assert!(
        live.control.bound_session_count() >= 1,
        "{scene}: claude bound no MCP session with our server"
    );
}

// ── L1 · L2 — claude: the `built-in/presets/default.yaml` materials, and the `allowedMcpServers` merge ─────────────────────

/// L1 — a fresh claude chat launch over ACP with real kits and no library root: the volatile folder holds the merged
///   priming as `instructions.md` and the merged built-in settings as `settings.json`; the CLI the adapter starts takes
///   the settings file in the SDK's initialize request (`--initialize-fields=settings`, no `--settings`) with the
///   project and local setting sources, and no instructions file flag — the host sends the instructions as the session's
///   system prompt (their arrival is L5's answer); one turn lists the engram MCP tools.
/// L2 — the same in a working folder whose project `.claude/settings.json` holds `allowedMcpServers: []`: the engram
///   tools are still listed (the merged settings layer allows our server).
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 2 model turns"]
async fn claude_l1_l2_real_kits_load_the_builtin_materials() {
    let root = scene_root("claude");
    let live = live(&root, None).await;

    // ── L1 ──
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let profile = agent("live-claude", claude(), &work);
    let id = profile.id;
    let (info, events) = live.start(&profile);
    let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
    assert_eq!(
        listing(&vol),
        BTreeSet::from(["instructions.md".to_string(), "settings.json".to_string()]),
        "L1: the volatile folder"
    );
    assert_eq!(
        std::fs::read_to_string(vol.join("instructions.md")).unwrap(),
        merged_priming(),
        "L1: the instructions file is not the merged priming"
    );
    let settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vol.join("settings.json")).unwrap()).unwrap();
    assert_eq!(
        settings["allowedMcpServers"],
        serde_json::json!([{ "serverName": "engram" }]),
        "L1: {settings}"
    );
    assert_eq!(
        settings["env"]["DISABLE_AUTOUPDATER"], "1",
        "L1: {settings}"
    );
    #[cfg(windows)]
    {
        let line = live.claude_cli_line();
        println!("L1 command line: {}", acp_live::masked(&line));
        assert!(
            line.contains("--initialize-fields=settings"),
            "L1: {}",
            acp_live::masked(&line)
        );
        assert!(
            !line.contains("--settings "),
            "L1: {}",
            acp_live::masked(&line)
        );
        assert!(
            line.contains("--setting-sources=project,local"),
            "L1: {}",
            acp_live::masked(&line)
        );
        assert!(
            !line.contains("--append-system-prompt-file"),
            "L1: {}",
            acp_live::masked(&line)
        );
    }
    assert_engram_tools(&live, id, &events, "L1");
    live.kill_and_reap(id);
    assert!(
        wait_until(Duration::from_secs(10), || !vol.exists()),
        "L1: the volatile folder outlived the reap"
    );

    // ── L2 ──
    let narrowed = root.join("narrowed");
    put(
        &narrowed.join(".claude").join("settings.json"),
        "{ \"allowedMcpServers\": [] }\n",
    );
    let profile = agent("live-claude-narrowed", claude(), &narrowed);
    let id = profile.id;
    let (_info, events) = live.start(&profile);
    assert_engram_tools(&live, id, &events, "L2");
    live.kill_and_reap(id);

    live.end().await;
}

/// A terminal launch through the built-in plugin: a script shim runs behind `cmd.exe /d /v:off /s /c "…"` (the platform's
/// console line), never the native `cmd.exe /c` form; a directly started CLI has no wrapper. Checked only when the found
/// line contains `cmd.exe` — a line with no wrapper passes without a wrapping check.
#[cfg(windows)]
fn assert_console_wrapping(line: &str, scene: &str) {
    if line.to_ascii_lowercase().contains("cmd.exe") {
        assert!(
            line.contains("/d /v:off /s /c \""),
            "{scene}: {}",
            acp_live::masked(line)
        );
    }
}

// ── L8 — claude terminal through the built-in plugin ──────────────────────────────────────────

/// L8 — claude terminal, one fresh launch with real kits and no model turn: the launch goes through the built-in plugin
///   (the volatile folder holds the merged priming and one merged settings file, as L1's), the command line carries
///   both and the session id — behind `cmd.exe /d /v:off /s /c` when `claude` is a script shim — and the TUI draws.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — no model turn"]
async fn claude_l8_terminal_launch_goes_through_the_builtin_plugin() {
    let root = scene_root("claude-terminal");
    let live = live(&root, None).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let profile = agent(
        "live-claude-terminal",
        AgentLaunch::harness("claude", AgentOutputFormat::Terminal, Vec::new()),
        &work,
    );
    let id = profile.id;
    let (info, events) = live.start(&profile);
    let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
    assert_eq!(
        listing(&vol),
        BTreeSet::from(["instructions.md".to_string(), "settings.json".to_string()]),
        "L8: the volatile folder"
    );
    assert_eq!(
        std::fs::read_to_string(vol.join("instructions.md")).unwrap(),
        merged_priming(),
        "L8: the instructions file is not the merged priming"
    );
    let drew = wait_until(Duration::from_secs(60), || {
        !events.bytes.lock().unwrap().is_empty()
    });
    #[cfg(windows)]
    let line = command_line_holding(&vol);
    live.kill_and_reap(id);
    assert!(drew, "L8: the TUI drew nothing");
    #[cfg(windows)]
    {
        let line = line.expect("L8: the claude command line was not found");
        println!("L8 command line: {}", acp_live::masked(&line));
        let instructions = vol.join("instructions.md").to_string_lossy().into_owned();
        assert!(
            line.contains("--append-system-prompt-file"),
            "L8: {}",
            acp_live::masked(&line)
        );
        assert!(
            line.contains(&instructions),
            "L8: {}",
            acp_live::masked(&line)
        );
        assert_eq!(
            line.matches("--settings ").count(),
            1,
            "L8: {}",
            acp_live::masked(&line)
        );
        assert!(
            line.contains("--session-id"),
            "L8: {}",
            acp_live::masked(&line)
        );
        assert_console_wrapping(&line, "L8");
    }
    assert!(
        wait_until(Duration::from_secs(10), || !vol.exists()),
        "L8: the volatile folder outlived the reap"
    );
    live.end().await;
}

/// Codex L8 — codex terminal, one fresh launch with real kits, a library hook component, a raw hooks line and no model
///   turn: the launch goes through the built-in plugin (nothing but the prepared instructions file in the volatile folder — the
///   terminal translation writes nothing, the hook lines go on the command line), the TUI comes up (the OSC 7501 idle
///   signal codex sends once the composer is up; a settings asset turns the startup update check off so its modal cannot
///   hold the composer back), and the command line carries the working folder and, in order, the preset `-c` lines, the
///   MCP `-c` and the priming — behind `cmd.exe /d /v:off /s /c` when `codex` is a script shim. Then codex trusts the
///   hook lines as written: the `-c hooks.…` arguments of that launch, given to `codex app-server` under a temporary
///   `CODEX_HOME` (no model reached), list every handler the `hooks.state` line trusts — the component's
///   ([`codex_l8_library`] covers every hash rule) and the raw `PermissionRequest` line's — under its key, with that
///   hash, trusted and enabled. The live launch's arguments are read where this OS lets a test read them
///   ([`LIVE_ARGV_READABLE`]).
// ADR-0420
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — no model turn"]
async fn codex_l8_terminal_launch_goes_through_the_builtin_plugin() {
    let root = scene_root("codex-terminal");
    let lib = codex_l8_library(&root);
    let live = live(&root, Some(lib)).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut profile = agent(
        "live-codex-terminal",
        AgentLaunch::harness("codex", AgentOutputFormat::Terminal, Vec::new()),
        &work,
    );
    profile.presets = vec![AttachedPreset {
        path: "library/P.yaml".to_string(),
    }];
    let id = profile.id;
    let work_before = listing(&work);
    let (info, events) = live.start(&profile);
    let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
    assert_eq!(
        listing(&vol),
        BTreeSet::from(["instructions.md".to_string()]),
        "codex L8: the terminal translation wrote into the volatile folder"
    );
    let ready = wait_until(Duration::from_secs(90), || {
        events.saw_bytes(b"\x1b]7501;state=idle")
    });
    // `--cd` carries the working folder as the launch decided it — canonical (`working_folder`), which can differ from
    //   `temp_dir()`'s spelling (a junction, an 8.3 short name, another case).
    let canonical_work = dunce::canonicalize(&work).expect("canonicalize the working folder");
    let seen = live_codex_command(&canonical_work);
    live.kill_and_reap(id);
    assert!(
        ready,
        "codex L8: the TUI did not come up (no OSC 7501 idle)"
    );
    match seen {
        None if LIVE_ARGV_READABLE => panic!("codex L8: the codex command line was not found"),
        None => println!(
            "codex L8: command-line checks skipped — this OS gives a test no way to read a live process's arguments"
        ),
        Some(seen) => {
            let argv = &seen.argv;
            println!(
                "codex L8 command line: {}",
                seen.line.clone().unwrap_or_else(|| format!("{argv:?}"))
            );
            #[cfg(windows)]
            if let Some(line) = &seen.line {
                assert_console_wrapping(line, "codex L8");
            }
            assert!(argv.iter().any(|a| a == "--cd"), "codex L8: {argv:?}");
            let at = |needle: &str| {
                argv.iter()
                    .position(|a| a.contains(needle))
                    .unwrap_or_else(|| panic!("codex L8: `{needle}` is not on the line: {argv:?}"))
            };
            let effort = at("model_reasoning_effort");
            let update_check = at("check_for_update_on_startup");
            let mcp = at("mcp_servers.");
            let priming = at("developer_instructions=");
            assert!(
                effort < update_check && update_check < mcp && mcp < priming,
                "codex L8: the preset lines, the MCP line and the priming are out of order: {argv:?}"
            );
            let hook_args = hook_args_of(argv);
            let trusted = trusted_entries(&hook_args);
            assert!(
                trusted.iter().any(|(key, _)| key.contains(":permission_request:")),
                "codex L8: the raw PermissionRequest line was not assembled and trusted: {hook_args:?}"
            );
            assert!(
                trusted.iter().any(|(key, _)| key.contains(":pre_tool_use:")),
                "codex L8: the hook component was not assembled and trusted: {hook_args:?}"
            );
            let home = root.join("codex-home");
            put(&home.join("config.toml"), DEAD_PROVIDER);
            let mut server = RawAppServer::spawn(&root, &home, &hook_args);
            let listed = server.hooks(serde_json::json!({ "cwds": [canonical_work] }));
            drop(server);
            for (key, hash) in &trusted {
                let hook = listed
                    .iter()
                    .find(|hook| hook["key"] == key.as_str())
                    .unwrap_or_else(|| panic!("codex L8: {key} is not listed: {listed:#?}"));
                assert_eq!(hook["currentHash"], hash.as_str(), "codex L8: {hook}");
                assert_eq!(hook["trustStatus"], "trusted", "codex L8: {hook}");
                assert_eq!(hook["enabled"], true, "codex L8: {hook}");
                assert_eq!(hook["source"], "sessionFlags", "codex L8: {hook}");
            }
        }
    }
    assert_eq!(
        listing(&work),
        work_before,
        "codex L8: a file appeared in the working folder"
    );
    live.end().await;
}

/// A raw codex settings hooks line (a `PermissionRequest` group) — the plugin's terminal assembly folds it beside the
///   component's lines and trusts it.
const RAW_HOOKS_LINE: &str =
    "hooks.PermissionRequest=[{matcher='Bash',hooks=[{type='command',command='echo engram-live-raw'}]}]";

/// A library under `root` whose preset `P.yaml` attaches a codex settings asset (`library/S.yaml`: two `-c` lines, the
///   second turning the startup update check off, and the raw hooks line [`RAW_HOOKS_LINE`]) and the hook component `library/hooks/rules`, whose handlers cover
///   every hash rule of ADR-0420: the `command_windows` alias and `commandWindows`, `timeout: 0` → 1, the
///   `SessionEnd` clamp and the `Interrupt` default, an async `SessionEnd` hashed as configured, the matcher dropped
///   for `UserPromptSubmit` / `Stop`, `additionalContextLimit` kept per event, dropped on another and at its default,
///   an unknown field, a `statusMessage`, and the placeholder. Every command only echoes.
fn codex_l8_library(root: &Path) -> PathBuf {
    let lib = root.join("lib");
    let definition = serde_json::json!({ "hooks": {
        "SessionStart": [{"matcher": "startup", "hooks": [
            {"type": "command", "command": "echo engram-live-start ${CLAUDE_PLUGIN_ROOT}", "timeout": 0, "statusMessage": "starting"}
        ]}],
        "PreToolUse": [{"matcher": "Bash", "hooks": [
            {"type": "command", "command": "echo engram-live-pre", "commandWindows": "echo engram-live-pre-win", "additionalContextLimit": 100, "unknownField": 1}
        ]}],
        "PostToolUse": [{"hooks": [
            {"type": "command", "command": "echo engram-live-post", "additionalContextLimit": 2500}
        ]}],
        "UserPromptSubmit": [{"matcher": "dropped", "hooks": [
            {"type": "command", "command": "echo engram-live-prompt", "async": true}
        ]}],
        "Stop": [{"matcher": "dropped", "hooks": [
            {"type": "command", "command": "echo engram-live-stop", "additionalContextLimit": 7}
        ]}],
        "SessionEnd": [{"hooks": [
            {"type": "command", "command": "echo engram-live-end", "async": true, "timeout": 9}
        ]}],
        "Interrupt": [{"hooks": [{"type": "command", "command": "echo engram-live-interrupt"}]}],
        "SubagentStart": [{"hooks": [
            {"type": "command", "command": "echo engram-live-sub", "command_windows": "echo engram-live-sub-win"}
        ]}],
    } });
    put(
        &lib.join("hooks").join("rules").join("hooks.json"),
        &definition.to_string(),
    );
    put(
        &lib.join("S.yaml"),
        &format!(
            "kind: settings\nversion: 1\ncodex:\n  - model_reasoning_effort=low\n  - check_for_update_on_startup=false\n  - \"{RAW_HOOKS_LINE}\"\n"
        ),
    );
    put(
        &lib.join("P.yaml"),
        "kind: preset\nversion: 1\nsettings:\n  - library/S.yaml\nhooks:\n  - library/hooks/rules\n",
    );
    lib
}

/// A temporary `CODEX_HOME`'s `config.toml`: a provider at a closed local port, so no model is reached.
const DEAD_PROVIDER: &str = "model_provider = \"engram-dead\"\n\n[model_providers.engram-dead]\nname = \"engram-dead\"\nbase_url = \"http://127.0.0.1:9/v1\"\nwire_api = \"responses\"\n";

/// Whether this OS lets a test read a live process's arguments ([`live_codex_command`]).
const LIVE_ARGV_READABLE: bool = cfg!(any(windows, target_os = "linux"));

/// A live codex launch as [`live_codex_command`] found it: its arguments (on Windows split from the command line, the
///   console wrapper taken off; the program first) and, on Windows, the command line itself.
struct LiveCommand {
    argv: Vec<String>,
    line: Option<String>,
}

/// The live process whose arguments hold the full path `work` (`--cd`'s value) — a `cmd.exe` console wrapper first, as
///   [`command_line_holding`] finds it. `None` = not found.
#[cfg(windows)]
fn live_codex_command(work: &Path) -> Option<LiveCommand> {
    const WRAPPER: &str = "/d /v:off /s /c \"";
    let line = command_line_holding(work)?;
    let inner = match line.find(WRAPPER) {
        Some(at) => line[at + WRAPPER.len()..]
            .strip_suffix('"')
            .expect("the console line ends with its closing quote"),
        None => line.as_str(),
    };
    Some(LiveCommand {
        argv: split_windows_argv(inner),
        line: Some(line),
    })
}

/// The live process one of whose arguments is exactly `work` next to a `--cd` (`/proc/<pid>/cmdline`). `None` = not found.
#[cfg(target_os = "linux")]
fn live_codex_command(work: &Path) -> Option<LiveCommand> {
    let needle = work.to_str()?;
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .bytes()
            .all(|b| b.is_ascii_digit())
        {
            continue;
        }
        let Ok(raw) = std::fs::read(entry.path().join("cmdline")) else {
            continue;
        };
        let argv: Vec<String> = raw
            .split(|b| *b == 0)
            .filter(|arg| !arg.is_empty())
            .map(|arg| String::from_utf8_lossy(arg).into_owned())
            .collect();
        if argv
            .windows(2)
            .any(|pair| pair[0] == "--cd" && pair[1] == needle)
        {
            return Some(LiveCommand { argv, line: None });
        }
    }
    None
}

/// No way to read another process's arguments here ([`LIVE_ARGV_READABLE`]).
#[cfg(not(any(windows, target_os = "linux")))]
fn live_codex_command(_work: &Path) -> Option<LiveCommand> {
    None
}

/// The `-c hooks.…` argument pairs of a launch's arguments.
fn hook_args_of(argv: &[String]) -> Vec<String> {
    let mut pairs = Vec::new();
    for pair in argv.windows(2) {
        if pair[0] == "-c" && pair[1].starts_with("hooks.") {
            pairs.extend(pair.iter().cloned());
        }
    }
    pairs
}

/// `line` split as the Microsoft C runtime splits a command line: whitespace separates arguments outside quotes, `"`
///   toggles quoting, 2n backslashes before a `"` give n backslashes, 2n + 1 give n and a literal `"`, and other
///   backslashes are literal.
#[cfg(windows)]
fn split_windows_argv(line: &str) -> Vec<String> {
    let mut argv = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let mut backslashes = 1;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    backslashes += 1;
                }
                if chars.peek() == Some(&'"') {
                    current.extend(std::iter::repeat_n('\\', backslashes / 2));
                    if backslashes % 2 == 1 {
                        chars.next();
                        current.push('"');
                    }
                } else {
                    current.extend(std::iter::repeat_n('\\', backslashes));
                }
                in_arg = true;
            }
            '"' => {
                quoted = !quoted;
                in_arg = true;
            }
            ' ' | '\t' if !quoted => {
                if in_arg {
                    argv.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            _ => {
                current.push(c);
                in_arg = true;
            }
        }
    }
    if in_arg {
        argv.push(current);
    }
    argv
}

/// The (key, hash) of every entry the `hooks.state` argument trusts, keys decoded — codex's `hooks/list` reports them
///   decoded, while the guest writes each key as a TOML basic string with `<`, `>` and the backslash escaped.
fn trusted_entries(hook_args: &[String]) -> Vec<(String, String)> {
    let Some(state) = hook_args
        .iter()
        .find_map(|arg| arg.strip_prefix("hooks.state="))
    else {
        return Vec::new();
    };
    let Some(Toml::Table(entries)) = TomlReader::new(state).whole_value() else {
        panic!("the hooks.state value is not a TOML inline table: {state}");
    };
    entries
        .into_iter()
        .filter_map(|(key, value)| {
            let Toml::Table(fields) = value else {
                return None;
            };
            fields.into_iter().find_map(|(field, value)| match value {
                Toml::Str(hash) if field == "trusted_hash" => Some((key.clone(), hash)),
                _ => None,
            })
        })
        .collect()
}

/// The `hooks.state` reader decodes keys the way codex does: TOML basic strings with `\u003c` / `\u003e` and with escaped
///   backslashes in a trusted Windows path (before `u` and `.`, where a lone backslash would read as an escape), beside an
///   entry without a trust hash (a carried user-layer entry), which it leaves out.
#[test]
fn the_hooks_state_reader_decodes_the_guests_keys() {
    let state = r#"hooks.state={"\u003csession-flags\u003e:pre_tool_use:0:0"={"enabled"=true,"trusted_hash"='sha256:aa'},"C:\\u\\.codex\\hooks.toml:pre_tool_use:0:0"={"enabled"=true,"trusted_hash"="sha256:cc"},"C:\\u\\.codex\\config.toml:stop:0:0"={"enabled"=false},'lit:key'={trusted_hash="sha256:bb"}}"#;
    assert_eq!(
        trusted_entries(&["-c".to_string(), state.to_string()]),
        vec![
            (
                "<session-flags>:pre_tool_use:0:0".to_string(),
                "sha256:aa".to_string()
            ),
            (
                r"C:\u\.codex\hooks.toml:pre_tool_use:0:0".to_string(),
                "sha256:cc".to_string()
            ),
            ("lit:key".to_string(), "sha256:bb".to_string()),
        ]
    );
}

/// One value of a TOML inline table, as far as the guest's `hooks.state` line uses them.
enum Toml {
    Str(String),
    Bool,
    Table(Vec<(String, Toml)>),
}

/// A reader of one TOML inline value: basic and literal strings, booleans and inline tables, bare or quoted keys.
struct TomlReader<'a> {
    rest: std::iter::Peekable<std::str::Chars<'a>>,
}

impl<'a> TomlReader<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            rest: text.chars().peekable(),
        }
    }

    /// The value the whole text holds — `None` when it holds anything else or more.
    fn whole_value(mut self) -> Option<Toml> {
        let value = self.value()?;
        self.skip_space();
        self.rest.peek().is_none().then_some(value)
    }

    fn skip_space(&mut self) {
        while self.rest.peek().is_some_and(|c| *c == ' ' || *c == '\t') {
            self.rest.next();
        }
    }

    fn value(&mut self) -> Option<Toml> {
        self.skip_space();
        match *self.rest.peek()? {
            '"' => self.basic_string().map(Toml::Str),
            '\'' => self.literal_string().map(Toml::Str),
            '{' => self.table(),
            _ => {
                let word = self.bare();
                (word == "true" || word == "false").then_some(Toml::Bool)
            }
        }
    }

    fn key(&mut self) -> Option<String> {
        self.skip_space();
        match *self.rest.peek()? {
            '"' => self.basic_string(),
            '\'' => self.literal_string(),
            _ => Some(self.bare()).filter(|word| !word.is_empty()),
        }
    }

    fn bare(&mut self) -> String {
        let mut word = String::new();
        while let Some(c) = self
            .rest
            .next_if(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        {
            word.push(c);
        }
        word
    }

    fn table(&mut self) -> Option<Toml> {
        self.rest.next(); // {
        let mut entries = Vec::new();
        self.skip_space();
        if self.rest.next_if_eq(&'}').is_some() {
            return Some(Toml::Table(entries));
        }
        loop {
            let key = self.key()?;
            self.skip_space();
            self.rest.next_if_eq(&'=')?;
            entries.push((key, self.value()?));
            self.skip_space();
            match self.rest.next()? {
                ',' => continue,
                '}' => return Some(Toml::Table(entries)),
                _ => return None,
            }
        }
    }

    fn literal_string(&mut self) -> Option<String> {
        self.rest.next(); // '
        let mut text = String::new();
        loop {
            match self.rest.next()? {
                '\'' => return Some(text),
                c => text.push(c),
            }
        }
    }

    fn basic_string(&mut self) -> Option<String> {
        self.rest.next(); // "
        let mut text = String::new();
        loop {
            match self.rest.next()? {
                '"' => return Some(text),
                '\\' => match self.rest.next()? {
                    '"' => text.push('"'),
                    '\\' => text.push('\\'),
                    'n' => text.push('\n'),
                    't' => text.push('\t'),
                    'r' => text.push('\r'),
                    'b' => text.push('\u{8}'),
                    'f' => text.push('\u{c}'),
                    'u' => text.push(self.code_point(4)?),
                    'U' => text.push(self.code_point(8)?),
                    _ => return None,
                },
                c => text.push(c),
            }
        }
    }

    fn code_point(&mut self, digits: usize) -> Option<char> {
        let hex: String = (0..digits)
            .map(|_| self.rest.next())
            .collect::<Option<_>>()?;
        char::from_u32(u32::from_str_radix(&hex, 16).ok()?)
    }
}

/// A raw JSON-RPC client on `codex app-server --stdio <args>`, started the way the plugin launches codex (`codex` resolved
///   on this process's PATH, then `shell::launch_command` — a script shim behind `cmd.exe /d /v:off /s /c`, a direct
///   executable without `cmd.exe`), under `home` as `CODEX_HOME`. Its whole process tree ends on drop, so no codex
///   descendant outlives it and races the scene root's removal.
struct RawAppServer {
    child: std::process::Child,
    tree: engram_dashboard_platform::spawn::TreeRoot,
    stdin: std::process::ChildStdin,
    lines: std::sync::mpsc::Receiver<String>,
    next_id: i64,
}

impl RawAppServer {
    fn spawn(cwd: &Path, home: &Path, args: &[String]) -> Self {
        use engram_dashboard_platform::shell::{launch_command, process_command, resolve_program};
        use engram_dashboard_platform::spawn::{prepare_tree_root, TreeRoot};
        use std::io::{BufRead, BufReader};
        use std::process::Stdio;

        let mut all = vec!["app-server".to_string(), "--stdio".to_string()];
        all.extend(args.iter().cloned());
        let resolved = resolve_program("codex", &[], &[], cwd)
            .unwrap_or_else(|e| panic!("codex app-server: {e}"));
        let launch =
            launch_command(&resolved, all).unwrap_or_else(|e| panic!("codex app-server: {e}"));
        let mut command =
            process_command(&launch).unwrap_or_else(|e| panic!("codex app-server: {e}"));
        command
            .current_dir(cwd)
            .env("CODEX_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        prepare_tree_root(&mut command);
        let mut child = command
            .spawn()
            .unwrap_or_else(|e| panic!("spawn codex app-server: {e}"));
        let tree = match TreeRoot::attach(&child) {
            Ok(tree) => tree,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("tie codex app-server to a process tree: {e}");
            }
        };
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    return;
                }
            }
        });
        let mut server = RawAppServer {
            child,
            tree,
            stdin,
            lines,
            next_id: 1,
        };
        if let Err(e) = server.tree.start(&server.child) {
            panic!("wake codex app-server: {e}");
        }
        server.request(
            "initialize",
            serde_json::json!({"clientInfo": {"name": "engram-dashboard", "version": "0"}}),
        );
        server.send(&serde_json::json!({ "method": "initialized" }));
        server
    }

    fn send(&mut self, message: &serde_json::Value) {
        use std::io::Write;
        writeln!(self.stdin, "{message}").expect("write");
        self.stdin.flush().expect("flush");
    }

    /// The `result` of one request — panics on an error answer or no answer in 60 s.
    fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&serde_json::json!({ "id": id, "method": method, "params": params }));
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let text = self
                .lines
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("{method}: no answer within 60 s"));
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&text) else {
                continue;
            };
            if message["id"] == id {
                if let Some(error) = message.get("error") {
                    panic!("{method}: {error}");
                }
                return message["result"].clone();
            }
        }
    }

    /// Every hook `hooks/list` lists for `params`, flattened over its entries.
    fn hooks(&mut self, params: serde_json::Value) -> Vec<serde_json::Value> {
        let answer = self.request("hooks/list", params);
        answer["data"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|entry| entry["hooks"].as_array().cloned().unwrap_or_default())
            .collect()
    }
}

impl Drop for RawAppServer {
    /// Cuts the tree and waits until every member has exited (10 s at most). A failed cut or a member still running fails
    ///   the test (only printed when it is failing already), so the scene root is never removed under a live codex
    ///   unnoticed.
    fn drop(&mut self) {
        let cut = self.tree.kill(&mut self.child);
        let _ = self.child.wait();
        let pgid = self.child.id();
        let gone = wait_until(Duration::from_secs(10), || tree_gone(&self.tree, pgid));
        let failure = match (cut, gone) {
            (Err(e), _) => Some(format!("the tree kill failed: {e}")),
            (Ok(()), false) => Some("its process tree outlived the kill for 10 s".to_string()),
            (Ok(()), true) => None,
        };
        if let Some(failure) = failure {
            if std::thread::panicking() {
                eprintln!("codex app-server: {failure}");
            } else {
                panic!("codex app-server: {failure}");
            }
        }
    }
}

/// Whether every member of `tree` has exited. Unix: `TreeRoot::members_gone` cannot count a process group's members there
///   (always `true`), so the group `pgid` is probed with `kill -0 -- -<pgid>` under the C locale: only its "No such
///   process" answer (`ESRCH`) reads as gone — a success, any other failure or a probe that cannot run reads as not gone.
fn tree_gone(tree: &engram_dashboard_platform::spawn::TreeRoot, pgid: u32) -> bool {
    #[cfg(unix)]
    {
        use std::process::Stdio;
        let _ = tree;
        let Ok(probe) = std::process::Command::new("kill")
            .args(["-0", "--", &format!("-{pgid}")])
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
        else {
            return false;
        };
        !probe.status.success()
            && String::from_utf8_lossy(&probe.stderr).contains("No such process")
    }
    #[cfg(not(unix))]
    {
        let _ = pgid;
        tree.members_gone()
    }
}

// ── L4 — claude: folder entries and a library skill ───────────────────────────────────────────

/// L4 — a library root with a preset that attaches a library skill and two folder entries: folder A holds a
///   `CLAUDE.md` and a rule, folder B a skill. Over ACP the folders go as the session's additional directories and the
///   library skill as a local plugin: the CLI's command line repeats `--add-dir` for both folders and carries the plugin
///   folder (the skill junction); one turn prints the markers of A's `CLAUDE.md` and rule and lists the skills of the
///   library and of folder B.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 model turn"]
async fn claude_l4_folder_entries_and_a_library_skill_load() {
    let root = scene_root("claude-folders");
    let n = Uuid::new_v4().simple().to_string()[..8].to_string();
    let (memory_marker, rule_marker) = (format!("MEMO-{n}"), format!("RULE-{n}"));
    let a = root.join("folder-a");
    let b = root.join("folder-b");
    put(
        &a.join("CLAUDE.md"),
        &format!("When asked for markers, print the memory marker {memory_marker}.\n"),
    );
    put(
        &a.join(".claude").join("rules").join("live.md"),
        &format!("When asked for markers, also print the rule marker {rule_marker}.\n"),
    );
    let skill = |dir: &Path, name: &str| {
        put(
            &dir.join("SKILL.md"),
            &format!("---\nname: {name}\ndescription: A live-test skill named {name}. It does nothing.\n---\n\nThis skill does nothing.\n"),
        );
    };
    skill(
        &b.join(".claude").join("skills").join("live-folder"),
        "live-folder",
    );
    let lib = root.join("lib");
    skill(&lib.join("skills").join("live-lib"), "live-lib");
    put(
        &lib.join("P.yaml"),
        &format!(
            "kind: preset\nversion: 1\nskills:\n  - library/skills/live-lib\nfolders:\n  - '{}'\n  - '{}'\n",
            a.display(),
            b.display()
        ),
    );
    let live = live(&root, Some(lib)).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut profile = agent("live-claude-folders", claude(), &work);
    profile.presets = vec![AttachedPreset {
        path: "library/P.yaml".to_string(),
    }];
    let id = profile.id;
    let (_info, events) = live.start(&profile);
    let reap = live.reap_on_drop(id);
    #[cfg(windows)]
    let line = live.claude_cli_line();
    let from = live.one_turn(
        id,
        &events,
        "Without using a tool: print every marker your instructions ask you to print, then list the names of the skills whose names contain live-.",
    );
    let answer = events.text_after(from);
    println!("L4 answer: {answer}");
    reap.now();
    live.end().await;

    #[cfg(windows)]
    {
        println!("L4 command line: {}", acp_live::masked(&line));
        assert_eq!(
            line.matches("--add-dir=").count(),
            2,
            "L4: {}",
            acp_live::masked(&line)
        );
        assert!(
            line.contains("--plugin-dir="),
            "L4: {}",
            acp_live::masked(&line)
        );
    }

    assert!(answer.contains(&memory_marker), "L4: CLAUDE.md: {answer}");
    assert!(answer.contains(&rule_marker), "L4: the rule: {answer}");
    assert!(
        answer.contains("live-lib"),
        "L4: the library skill: {answer}"
    );
    assert!(
        answer.contains("live-folder"),
        "L4: the folder skill: {answer}"
    );
}

// ── L5 — a launch skips what is missing and tells the agent ───────────────────────────────────

/// The launch note's opening line in its named form (asset-library `launch.rs` `Skips::named_note`).
const NAMED_NOTE: &str =
    "Engram launch note: these items your presets reference were not found and were left out of this launch:";

/// The launch note in its count form for two items (asset-library `launch.rs` `count_note`).
const COUNT_NOTE_TWO: &str =
    "Engram launch note: 2 items your presets reference were not found and were left out of this launch.";

/// A library under `root` (the mount `library`) whose preset `P.yaml` lists an instruction
/// (`library/rules/<stem>-<token>.md`) and a folder entry that are both missing — the library, the missing instruction's
/// path and the missing folder's unique name. The scene
/// token keeps a leftover from another run from answering.
fn missing_items_library(root: &Path, stem: &str) -> (PathBuf, String, String) {
    let n = Uuid::new_v4().simple().to_string()[..8].to_string();
    let gone = format!("library/rules/{stem}-{n}.md");
    let absent = format!("absent-{n}");
    let lib = root.join("lib");
    put(
        &lib.join("P.yaml"),
        &format!(
            "kind: preset\nversion: 1\ninstructions:\n  - {gone}\nfolders:\n  - '{}'\n",
            root.join(&absent).display()
        ),
    );
    (lib, gone, absent)
}

/// The start's notices are one `missing-item-skipped` per missing item — the instruction, then the folder entry.
fn assert_skip_notices(notices: &[Notice], gone: &str, absent: &str, scene: &str) {
    let skipped: Vec<(&str, String)> = notices
        .iter()
        .map(|n| {
            (
                n.code.as_str(),
                n.args["item"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect();
    assert_eq!(skipped.len(), 2, "{scene}: {notices:?}");
    assert_eq!(
        skipped[0],
        ("missing-item-skipped", gone.to_owned()),
        "{scene}"
    );
    assert_eq!(skipped[1].0, "missing-item-skipped", "{scene}");
    assert!(
        skipped[1].1.starts_with("folder:") && skipped[1].1.contains(absent),
        "{scene}: {notices:?}"
    );
}

/// Claude L5 — a library preset lists an instruction and a folder entry that are both missing: the launch starts
///   (not blocked), the start's notices name both (`missing-item-skipped`), `instructions.md` is the merged priming
///   followed by the named launch note, the CLI's command line carries no `--add-dir`, and one turn has the model repeat
///   what was left out — the instructions reached claude as the session's system prompt. A second start of the same agent shows no notices (once per agent) and still writes the note.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 model turn, 2 spawns"]
async fn claude_l5_missing_items_are_skipped_and_the_agent_is_told() {
    let root = scene_root("claude-missing");
    let (lib, gone, absent) = missing_items_library(&root, "gone");
    let live = live(&root, Some(lib)).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut profile = agent("live-claude-missing", claude(), &work);
    profile.presets = vec![AttachedPreset {
        path: "library/P.yaml".to_string(),
    }];
    let id = profile.id;
    let (info, notices, events) = live.start_reporting(&profile);
    let reap = live.reap_on_drop(id);
    assert_skip_notices(&notices, &gone, &absent, "L5");
    let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
    let instructions =
        std::fs::read_to_string(vol.join("instructions.md")).expect("L5: instructions.md");
    assert!(
        instructions.starts_with(&merged_priming()),
        "L5: the priming comes first: {instructions}"
    );
    assert!(instructions.contains(NAMED_NOTE), "L5: {instructions}");
    assert!(
        instructions.contains(&format!("- {gone} (listed in library/P.yaml)")),
        "L5: {instructions}"
    );
    assert!(instructions.contains(&absent), "L5: {instructions}");
    #[cfg(windows)]
    let line = live.claude_cli_line();
    let from = live.one_turn(
        id,
        &events,
        "Without using a tool: which items did Engram leave out of this launch? Print each one exactly as your instructions name it, one per line, and nothing else.",
    );
    let answer = events.text_after(from);
    println!("L5 answer: {answer}");
    reap.now();

    let (info, notices, _events) = live.restart_reporting(id);
    let reap = live.reap_on_drop(id);
    let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
    let again =
        std::fs::read_to_string(vol.join("instructions.md")).expect("L5 again: instructions.md");
    reap.now();
    live.end().await;

    #[cfg(windows)]
    {
        println!("L5 command line: {}", acp_live::masked(&line));
        assert!(
            !line.contains("--add-dir"),
            "L5: a skipped folder was passed: {}",
            acp_live::masked(&line)
        );
    }
    assert!(
        answer.contains(&gone),
        "L5: the missing instruction: {answer}"
    );
    assert!(answer.contains(&absent), "L5: the missing folder: {answer}");
    assert!(
        notices.is_empty(),
        "L5 again: notices once per agent: {notices:?}"
    );
    assert!(
        again.contains(NAMED_NOTE),
        "L5 again: the note is on every launch: {again}"
    );
}

// ── L6 — a preset in one mount reaches a skill in another ─────────────────────────────────────

/// Two user mounts under `root`: `team-a` holds the preset `P.yaml`, which lists the skill
/// `team-b/skills/live-mount-<token>` of the mount `team-b` — the two mount folders and the skill's name (lowercase,
/// so codex JSON accepts it). The scene token keeps a leftover from another run from answering.
fn two_mounts_library(root: &Path) -> (PathBuf, PathBuf, String) {
    let n = Uuid::new_v4().simple().to_string()[..8].to_string();
    let skill = format!("live-mount-{n}");
    let a = root.join("mount-a");
    let b = root.join("mount-b");
    put(
        &b.join("skills").join(&skill).join("SKILL.md"),
        &format!("---\nname: {skill}\ndescription: A live-test skill named {skill}. It does nothing.\n---\n\nThis skill does nothing.\n"),
    );
    put(
        &a.join("P.yaml"),
        &format!("kind: preset\nversion: 1\nskills:\n  - team-b/skills/{skill}\n"),
    );
    (a, b, skill)
}

/// The launch reached the skill in mount B: the start told of nothing left out, and the volatile folder links
/// `engram/skills/<skill>` to that skill's folder in mount B.
fn assert_skill_linked_from(vol: &Path, b: &Path, skill: &str, notices: &[Notice], scene: &str) {
    assert!(
        notices.is_empty(),
        "{scene}: the start left something out: {notices:?}"
    );
    let link = vol.join("engram").join("skills").join(skill);
    assert!(
        listing(vol).contains(&format!("engram/skills/{skill} (link)")),
        "{scene}: the volatile folder: {:?}",
        listing(vol)
    );
    assert_eq!(
        dunce::canonicalize(&link).expect("resolve the skill link"),
        dunce::canonicalize(b.join("skills").join(skill)).expect("canonicalize the skill folder"),
        "{scene}: the skill link does not lead into mount B"
    );
}

/// Claude L6 — mounts `team-a` and `team-b` ([`two_mounts_library`]); the agent attaches `team-a/P.yaml`, whose skill
///   lives in `team-b` (ADR-0396 decision 3): the start leaves nothing out, the volatile folder links the skill from
///   mount B, the CLI's command line carries the plugin folder, and one turn lists the skill.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 model turn"]
async fn claude_l6_a_preset_in_one_mount_loads_a_skill_from_another() {
    let root = scene_root("claude-mounts");
    let (a, b, skill) = two_mounts_library(&root);
    let live = live_mounts(&root, &[("team-a", a.as_path()), ("team-b", b.as_path())]).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut profile = agent("live-claude-mounts", claude(), &work);
    profile.presets = vec![AttachedPreset {
        path: "team-a/P.yaml".to_string(),
    }];
    let id = profile.id;
    let (info, notices, events) = live.start_reporting(&profile);
    let reap = live.reap_on_drop(id);
    let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
    assert_skill_linked_from(&vol, &b, &skill, &notices, "L6");
    #[cfg(windows)]
    let line = live.claude_cli_line();
    let from = live.one_turn(
        id,
        &events,
        "Without using a tool: list the names of the skills whose names contain live-, and nothing else.",
    );
    let answer = events.text_after(from);
    println!("L6 answer: {answer}");
    reap.now();
    live.end().await;

    #[cfg(windows)]
    {
        println!("L6 command line: {}", acp_live::masked(&line));
        assert!(
            line.contains("--plugin-dir="),
            "L6: {}",
            acp_live::masked(&line)
        );
    }

    assert!(
        answer.contains(&skill),
        "L6: the skill of mount B: {answer}"
    );
}

// ── L7 — claude: a hook component ─────────────────────────────────────────────────────────────

/// L7 — a library hook component (`library/hooks/marker`: `SessionStart` and `UserPromptSubmit`, each running
///   `node "${CLAUDE_PLUGIN_ROOT}/mark.js" <event>`, which appends the event to a marker file in the scene root)
///   attached through a preset: the start leaves nothing out, the merged `settings.json` carries both groups with the
///   placeholder rewritten to the hook folder (forward slashes), and one turn writes both markers — claude ran the
///   hook from the library folder. Needs `node` on the PATH.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 model turn"]
async fn claude_l7_a_hook_component_writes_its_markers() {
    let root = scene_root("claude-hooks");
    let lib = root.join("lib");
    let hook = lib.join("hooks").join("marker");
    let markers = root.join("markers.txt");
    let markers_literal = serde_json::to_string(markers.to_str().unwrap()).unwrap();
    put(
        &hook.join("mark.js"),
        &format!("require('fs').appendFileSync({markers_literal}, process.argv[2] + '\\n');\n"),
    );
    let group = |folder: &str, event: &str| serde_json::json!({ "hooks": [{ "type": "command", "command": format!("node \"{folder}/mark.js\" {event}") }] });
    let definition = serde_json::json!({ "hooks": {
        "SessionStart": [group("${CLAUDE_PLUGIN_ROOT}", "session-start")],
        "UserPromptSubmit": [group("${CLAUDE_PLUGIN_ROOT}", "prompt")],
    } });
    put(&hook.join("hooks.json"), &definition.to_string());
    put(
        &lib.join("P.yaml"),
        "kind: preset\nversion: 1\nhooks:\n  - library/hooks/marker\n",
    );
    let live = live(&root, Some(lib)).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut profile = agent("live-claude-hooks", claude(), &work);
    profile.presets = vec![AttachedPreset {
        path: "library/P.yaml".to_string(),
    }];
    let id = profile.id;
    let (info, notices, events) = live.start_reporting(&profile);
    assert!(
        notices.is_empty(),
        "L7: the start left something out: {notices:?}"
    );
    let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
    let settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vol.join("settings.json")).unwrap()).unwrap();
    let folder = hook.to_string_lossy().replace('\\', "/");
    for (event, marker) in [
        ("SessionStart", "session-start"),
        ("UserPromptSubmit", "prompt"),
    ] {
        let groups = settings["hooks"][event]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            groups.contains(&group(&folder, marker)),
            "L7: {event} in the merged settings: {settings}"
        );
    }
    let from = live.one_turn(id, &events, "Reply with the single word OK.");
    println!("L7 answer: {}", events.text_after(from));
    let seen = || std::fs::read_to_string(&markers).unwrap_or_default();
    let both = wait_until(Duration::from_secs(30), || {
        let text = seen();
        text.lines().any(|line| line == "session-start")
            && text.lines().any(|line| line == "prompt")
    });
    live.kill_and_reap(id);
    live.end().await;

    assert!(both, "L7: the hook markers: {:?}", seen());
}

// ── L3 — codex JSON and terminal ──────────────────────────────────────────────────────────────

/// L3 — codex chat (over ACP) and codex terminal, one fresh launch each with real kits and no library root: each comes up (a
///   chat turn ends · the TUI's OSC 7501 idle signal), the volatile folder's `instructions.md` is the merged priming,
///   the instructions codex received are that text — chat: the session's system prompt, a `developer` message of the
///   thread's rollout ([`rollout_developer_texts`]) · terminal: `-c developer_instructions=…` on the command line — and
///   nothing appears in the working folder. One model turn (chat): codex writes the rollout from the first turn on.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — 1 model turn, one thread left in ~/.codex"]
async fn codex_l3_real_kits_carry_the_builtin_priming() {
    let root = scene_root("codex");
    let live = live(&root, None).await;
    for (scene, folder, mode) in [
        ("L3 JSON", "work-json", AgentOutputFormat::StreamJson),
        ("L3 terminal", "work-terminal", AgentOutputFormat::Terminal),
    ] {
        let work = root.join(folder);
        std::fs::create_dir_all(&work).unwrap();
        let work_before = listing(&work);
        let profile = agent("live-codex", codex(mode), &work);
        let id = profile.id;
        let (info, events) = live.start(&profile);
        let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
        assert_eq!(
            std::fs::read_to_string(vol.join("instructions.md")).ok(),
            Some(merged_priming()),
            "{scene}: the instructions file"
        );
        if mode == AgentOutputFormat::Terminal {
            let ready = wait_until(Duration::from_secs(90), || {
                events.saw_bytes(b"\x1b]7501;state=idle")
            });
            // `--cd` carries the working folder as the launch decided it — canonical (`working_folder`), which can
            //   differ from `temp_dir()`'s spelling (an 8.3 short name, another case).
            #[cfg(windows)]
            let line = command_line_holding(
                &dunce::canonicalize(&work).expect("canonicalize the working folder"),
            );
            live.kill_and_reap(id);
            let screen = String::from_utf8_lossy(&events.bytes.lock().unwrap()).into_owned();
            let tail: String = screen
                .chars()
                .rev()
                .take(1500)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            assert!(
                ready,
                "{scene}: the TUI did not come up (no OSC 7501 idle): {tail:?}"
            );
            #[cfg(windows)]
            {
                let line = line.expect("L3 terminal: the codex command line was not found");
                assert!(
                    line.contains("developer_instructions="),
                    "{scene}: {}",
                    acp_live::masked(&line)
                );
                assert_console_wrapping(&line, scene);
            }
        } else {
            live.one_turn(id, &events, "Reply with the single word OK.");
            let thread = live
                .profiles
                .get(id)
                .and_then(|p| p.backend_session_id)
                .expect("L3 JSON: the codex thread id was not recorded");
            println!(
                "L3 JSON created codex thread {} in ~/.codex — removing it is the user's call",
                thread.as_str()
            );
            live.kill_and_reap(id);
            let developer = rollout_developer_texts(thread.as_str());
            assert!(
                developer.contains(&merged_priming()),
                "{scene}: codex did not receive the merged priming as developer instructions — the developer texts \
                 begin: {:?}",
                developer
                    .iter()
                    .map(|text| text.chars().take(120).collect::<String>())
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(
            listing(&work),
            work_before,
            "{scene}: something was written in the working folder"
        );
        assert!(
            wait_until(Duration::from_secs(10), || !vol.exists()),
            "{scene}: the volatile folder outlived the reap"
        );
    }
    live.end().await;
}

/// Codex L5 — the claude L5 library on codex JSON and codex terminal, one fresh launch each (the Default preset on, so
///   Engram has instruction text): each starts and names both items in its notices. JSON: `instructions.md` holds the
///   named launch note and codex received it — a `developer` message of the thread's rollout holds the note and the
///   missing instruction's path (one model turn). Terminal: the missing instruction's name holds `'`, which the codex
///   command line refuses on every system, so `instructions.md` holds the count form and `-c developer_instructions=…`
///   on the command line (read on Windows only) carries it, naming no item.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — 1 model turn, one thread left in ~/.codex"]
async fn codex_l5_missing_items_reach_codex_as_a_launch_note() {
    let root = scene_root("codex-missing");
    // `'` is refused by the codex terminal command line (the codex guest's `cmdline.rs`), so the named note cannot
    //   go there whatever the folder path's separator.
    let (lib, gone, absent) = missing_items_library(&root, "it's-gone");
    let live = live(&root, Some(lib)).await;
    for (scene, folder, mode) in [
        ("L5 JSON", "work-json", AgentOutputFormat::StreamJson),
        ("L5 terminal", "work-terminal", AgentOutputFormat::Terminal),
    ] {
        let work = root.join(folder);
        std::fs::create_dir_all(&work).unwrap();
        let mut profile = agent("live-codex-missing", codex(mode), &work);
        profile.presets = vec![AttachedPreset {
            path: "library/P.yaml".to_string(),
        }];
        let id = profile.id;
        let (info, notices, events) = live.start_reporting(&profile);
        let reap = live.reap_on_drop(id);
        assert_skip_notices(&notices, &gone, &absent, scene);
        let vol = root.join("launch").join(format!("{id}-{}", info.epoch));
        let instructions = std::fs::read_to_string(vol.join("instructions.md"))
            .unwrap_or_else(|e| panic!("{scene}: instructions.md: {e}"));
        if mode == AgentOutputFormat::Terminal {
            assert!(
                instructions.contains(COUNT_NOTE_TWO),
                "{scene}: {instructions}"
            );
            assert!(!instructions.contains(&gone), "{scene}: {instructions}");
            let ready = wait_until(Duration::from_secs(90), || {
                events.saw_bytes(b"\x1b]7501;state=idle")
            });
            #[cfg(windows)]
            let line = command_line_holding(
                &dunce::canonicalize(&work).expect("canonicalize the working folder"),
            );
            reap.now();
            assert!(ready, "{scene}: the TUI did not come up (no OSC 7501 idle)");
            #[cfg(windows)]
            {
                let line = line.expect("L5 terminal: the codex command line was not found");
                println!("{scene} command line: {}", acp_live::masked(&line));
                assert_console_wrapping(&line, scene);
                assert!(
                    line.contains("developer_instructions="),
                    "{scene}: {}",
                    acp_live::masked(&line)
                );
                assert!(
                    line.contains(COUNT_NOTE_TWO),
                    "{scene}: {}",
                    acp_live::masked(&line)
                );
                assert!(
                    !line.contains(&gone),
                    "{scene}: {}",
                    acp_live::masked(&line)
                );
            }
        } else {
            assert!(instructions.contains(NAMED_NOTE), "{scene}: {instructions}");
            assert!(instructions.contains(&gone), "{scene}: {instructions}");
            live.one_turn(id, &events, "Reply with the single word OK.");
            let thread = live
                .profiles
                .get(id)
                .and_then(|p| p.backend_session_id)
                .expect("L5 JSON: the codex thread id was not recorded");
            println!(
                "L5 JSON created codex thread {} in ~/.codex — removing it is the user's call",
                thread.as_str()
            );
            reap.now();
            let developer = rollout_developer_texts(thread.as_str());
            assert!(
                developer
                    .iter()
                    .any(|text| text.contains(NAMED_NOTE) && text.contains(&gone)),
                "{scene}: codex did not receive the launch note as developer instructions — the developer texts \
                 begin: {:?}",
                developer
                    .iter()
                    .map(|text| text.chars().take(120).collect::<String>())
                    .collect::<Vec<_>>()
            );
        }
        assert!(
            wait_until(Duration::from_secs(10), || !vol.exists()),
            "{scene}: the volatile folder outlived the reap"
        );
    }
    live.end().await;
}

// ── L9 — a person's stop asks while a terminal agent works ────────────────────────────────────

/// What a terminal's output says of its work, in order: a word for the failure text, and whether it says "works".
type Reports = fn(&[u8]) -> Vec<(String, bool)>;

/// What follows `start` in each complete OSC sequence of `bytes`: the reader has seen such a one before the scene does.
fn osc_bodies(bytes: &[u8], start: &str) -> Vec<String> {
    String::from_utf8_lossy(bytes)
        .split(&format!("\x1b]{start}"))
        .skip(1)
        .filter_map(|rest| {
            let (body, end) = rest.split_at(rest.find(['\x07', '\x1b'])?);
            (end.starts_with('\x07') || end.starts_with("\x1b\\")).then(|| body.to_owned())
        })
        .collect()
}

/// By claude's title; its first character only goes into the failure text. ★The signs are written here again on purpose★: the scene
///   tells a claude with other signs from a fault of the reader.
fn claude_reports(bytes: &[u8]) -> Vec<(String, bool)> {
    osc_bodies(bytes, "0;")
        .iter()
        .map(|title| {
            let mut chars = title.chars();
            let sign = chars.next();
            let listed = sign.is_some_and(|c| {
                ('\u{25D0}'..='\u{25D3}').contains(&c) || ('\u{2800}'..='\u{28FF}').contains(&c)
            });
            let word = sign.map_or("empty".to_owned(), |c| format!("U+{:04X}", u32::from(c)));
            (word, listed && chars.next() == Some(' '))
        })
        .collect()
}

/// By codex's program status, the record of codex itself.
fn codex_reports(bytes: &[u8]) -> Vec<(String, bool)> {
    osc_bodies(bytes, "7501;state=")
        .iter()
        .filter(|record| !record.contains(":id="))
        .map(|record| {
            let state = record.split(':').next().unwrap_or_default().to_owned();
            let works = matches!(state.as_str(), "working" | "blocked");
            (state, works)
        })
        .collect()
}

/// One turn typed into a terminal agent: nothing says "works" before it, the output says it during it and the stop that asks first
///   leaves the agent alone; once the output says otherwise the same stop ends it. `ready` = output that shows the input line.
fn stop_asks_only_during_a_turn(
    live: &Live,
    profile: &AgentProfile,
    ready: &[u8],
    reports: Reports,
    scene: &str,
) {
    // Long enough that the turn still runs when the stop is asked for, right after the first report of it.
    const PROMPT: &str = "Write the numbers 1 to 200 in words, one per line. No tools.";
    const LAST_WORD: &[u8] = b"tools.";
    let id = profile.id;
    let (info, events) = live.start(profile);
    let mut reap = live.reap_on_drop(id);
    let since = |from: usize| events.bytes.lock().unwrap()[from..].to_vec();
    let screen = || {
        let text = String::from_utf8_lossy(&since(0)).into_owned();
        let from = text.char_indices().rev().nth(1500).map_or(0, |(at, _)| at);
        text[from..].to_owned()
    };
    // By the latest complete report after `from`; `None` = there is none.
    let works = |from: usize| reports(&since(from)).last().map(|(_, works)| *works);
    let type_in = |bytes: &[u8]| {
        live.manager
            .write_stdin(id, bytes, InputOrigin::User)
            .expect("the terminal takes input");
    };
    let stop = || {
        live.manager
            .stop_agent(
                id,
                StopCondition {
                    unless_working: true,
                    epoch: Some(info.epoch),
                },
            )
            .expect("the stop is answered")
    };

    assert!(
        wait_until(Duration::from_secs(90), || {
            events.saw_bytes(ready) && works(0) == Some(false)
        }),
        "{scene}: the input line and an idle report did not come: {:?}, {:?}",
        reports(&since(0)),
        screen()
    );
    let idle = reports(&since(0));
    assert!(
        idle.iter().all(|(_, works)| !works),
        "{scene}: before a turn the output says {idle:?}"
    );

    let from = since(0).len();
    type_in(PROMPT.as_bytes());
    assert!(
        wait_until(Duration::from_secs(30), || {
            since(from)
                .windows(LAST_WORD.len())
                .any(|word| word == LAST_WORD)
        }),
        "{scene}: the typed prompt is not on the screen: {:?}",
        screen()
    );
    let from = since(0).len();
    // Codex takes an Enter right after fast input for a line break of a paste (its `paste_burst.rs`), so Enter is pressed again until a
    //   turn shows; on an empty input line it does nothing.
    let mut pressed: Option<Instant> = None;
    assert!(
        wait_until(Duration::from_secs(60), || {
            if works(from) == Some(true) {
                return true;
            }
            if pressed.is_none_or(|at| at.elapsed() > Duration::from_secs(1)) {
                type_in(b"\r");
                pressed = Some(Instant::now());
            }
            false
        }),
        "{scene}: no report says that a turn runs: {:?}, {:?}",
        reports(&since(from)),
        screen()
    );
    assert_eq!(
        stop(),
        StopOutcome::Working { epoch: info.epoch },
        "{scene}: the output says {:?}",
        reports(&since(from))
    );
    assert!(
        wait_until(TURN_DEADLINE, || works(from) == Some(false)),
        "{scene}: after the turn the output says {:?}",
        reports(&since(from))
    );
    println!("{scene} reports: {:?}", reports(&since(0)));
    assert_eq!(stop(), StopOutcome::Stopped, "{scene}");
    assert!(
        wait_until(Duration::from_secs(20), || {
            !live.manager.list_agents().iter().any(|a| a.id == id)
        }),
        "{scene}: the stopped agent was not reaped"
    );
    reap.done = true;
}

/// Claude L9 — [`stop_asks_only_during_a_turn`] by the sign in the title. A claude version with other signs fails here; the cure is
///   `working_report` in the built-in `plugin.toml`.
// ADR-0579
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 model turn"]
async fn claude_l9_a_stop_asks_while_the_terminal_works() {
    let root = scene_root("claude-working");
    let live = live(&root, None).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let args = ["--model", "haiku"].map(str::to_string).to_vec();
    let profile = agent(
        "live-claude-working",
        AgentLaunch::harness("claude", AgentOutputFormat::Terminal, args),
        &work,
    );
    stop_asks_only_during_a_turn(&live, &profile, b"shift+tab", claude_reports, "claude L9");
    live.end().await;
}

// ── L10, L11 — letters to a claude terminal that was just started ──────────────────────────────

/// What claude recorded of the session `sid`: `<config folder>/projects/<working folder>/<sid>.jsonl`. It holds what was submitted, and not
///   what stands in the input box.
fn claude_record(sid: &str) -> Option<String> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
            Some(PathBuf::from(home).join(".claude"))
        })?;
    std::fs::read_dir(config.join("projects"))
        .ok()?
        .flatten()
        .find_map(|folder| std::fs::read_to_string(folder.path().join(format!("{sid}.jsonl"))).ok())
}

/// Starts a claude terminal, sends `count` letters at once and expects each of them in claude's own record of the session. A claude whose
///   ready sign changed fails here; the cure is `input_ready` in the built-in `plugin.toml`.
async fn letters_right_at_the_start_are_submitted(tag: &str, count: usize, scene: &str) {
    let root = scene_root(tag);
    let (live, messaging) = live_with_mail(&root).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let args = ["--model", "haiku"].map(str::to_string).to_vec();
    let profile = agent(
        "live-claude-letter",
        AgentLaunch::harness("claude", AgentOutputFormat::Terminal, args),
        &work,
    );
    let sender = BoundIdentity {
        agent_id: Uuid::new_v4(),
        epoch: 0,
    };
    let marks: Vec<String> = (0..count).map(|_| Uuid::new_v4().to_string()).collect();
    let (_, events) = live.start(&profile);
    let reap = live.reap_on_drop(profile.id);
    let letters: Vec<String> = marks
        .iter()
        .map(|mark| {
            let answer = handle_send(
                &live.manager,
                &live.control,
                &messaging,
                Entrance::Cli,
                ControlCommand {
                    from: sender,
                    to: vec![profile.id.to_string()],
                    body: format!("Answer with the word ok only, no tools. Letter {mark}."),
                    contract: Default::default(),
                },
            )
            .to_json();
            assert_eq!(
                answer["results"][0]["status"], "pending",
                "{scene}: not sent while claude starts: {answer}"
            );
            answer["id"].as_str().expect("a letter id").to_owned()
        })
        .collect();

    // By the first character of each title, written here again on purpose, like `claude_reports`.
    let reports = || claude_reports(&events.bytes.lock().unwrap());
    let word_of = |sign: char| format!("U+{:04X}", u32::from(sign));
    assert!(
        wait_until(Duration::from_secs(90), || {
            reports().iter().any(|(word, _)| *word == word_of('✳'))
        }),
        "{scene}: no title with the ready sign; the titles start with {:?}",
        reports()
    );
    assert!(
        wait_until(Duration::from_secs(60), || {
            letters
                .iter()
                .all(|id| messaging.ledger_statuses(id) == [DeliveryStatus::Delivered])
        }),
        "{scene}: the sign came, but not every letter went out: {:?}",
        letters
            .iter()
            .map(|id| messaging.ledger_statuses(id))
            .collect::<Vec<_>>()
    );

    let record = || {
        let sid = live.profiles.get(profile.id)?.backend_session_id?;
        claude_record(sid.as_str())
    };
    let holds = |mark: &String| record().is_some_and(|text| text.contains(mark.as_str()));
    assert!(
        wait_until(TURN_DEADLINE, || marks.iter().all(holds)),
        "{scene}: a letter was not submitted (recorded: {:?}); the titles start with {:?}",
        marks.iter().map(holds).collect::<Vec<_>>(),
        reports()
    );
    // Written down, not judged: letters without a gap between them can share a turn.
    let kinds: Vec<Vec<String>> = marks
        .iter()
        .map(|mark| {
            record()
                .unwrap_or_default()
                .lines()
                .filter(|line| line.contains(mark.as_str()))
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .map(|row| row["type"].as_str().unwrap_or("?").to_owned())
                .collect()
        })
        .collect();
    println!("{scene}: the records that hold each letter: {kinds:?}");
    reap.now();
    live.end().await;
}

/// Claude L10 — a letter sent right after the start is submitted.
// ADR-0590
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 model turn"]
async fn claude_l10_a_letter_right_at_the_start_is_submitted() {
    letters_right_at_the_start_are_submitted("claude-letter", 1, "claude L10").await;
}

/// Claude L11 — two letters sent right after the start both reach claude.
// ADR-0590
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 1 or 2 model turns"]
async fn claude_l11_two_letters_right_at_the_start_both_arrive() {
    letters_right_at_the_start_are_submitted("claude-letters", 2, "claude L11").await;
}

/// Codex L9 — [`stop_asks_only_during_a_turn`] by the program status codex sends.
// ADR-0579
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — 1 model turn, one thread left in ~/.codex"]
async fn codex_l9_a_stop_asks_while_the_terminal_works() {
    let root = scene_root("codex-working");
    let live = live(&root, None).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let args = [
        "check_for_update_on_startup=false",
        "model=gpt-6-luna",
        "model_reasoning_effort=low",
    ]
    .iter()
    .flat_map(|line| ["-c".to_string(), (*line).to_string()])
    .collect();
    let profile = agent(
        "live-codex-working",
        AgentLaunch::harness("codex", AgentOutputFormat::Terminal, args),
        &work,
    );
    let idle = b"\x1b]7501;state=idle";
    stop_asks_only_during_a_turn(&live, &profile, idle, codex_reports, "codex L9");
    let thread = live
        .profiles
        .get(profile.id)
        .and_then(|p| p.backend_session_id);
    println!(
        "codex L9 left one thread in ~/.codex — removing it is the user's call; its id, when captured: {:?}",
        thread.as_ref().map(|id| id.as_str())
    );
    live.end().await;
}

/// Codex L6 — the claude L6 mounts on codex chat: the preset's skill (in mount B) gives the launch a skill root, which codex
///   chat has no channel for (codex-acp takes no extra skill roots), so the start is refused naming the material
///   (`skill-roots`) — the default until the user decides otherwise (ADR-0483; `docs/tracking.md` T-262). No model turn.
// ADR-0483
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — no model turn"]
async fn codex_l6_a_chat_with_a_skill_from_another_mount_is_refused_naming_the_skill_roots() {
    let root = scene_root("codex-mounts");
    let (a, b, _skill) = two_mounts_library(&root);
    let live = live_mounts(&root, &[("team-a", a.as_path()), ("team-b", b.as_path())]).await;
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let mut profile = agent(
        "live-codex-mounts",
        codex(AgentOutputFormat::StreamJson),
        &work,
    );
    profile.presets = vec![AttachedPreset {
        path: "team-a/P.yaml".to_string(),
    }];
    live.profiles
        .try_upsert(profile.clone())
        .expect("save the profile");
    let refused = live
        .manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect_err("L6 codex: a codex chat with a skill root started");
    println!("L6 codex refusal: {refused}");
    let running = live
        .manager
        .list_agents()
        .iter()
        .any(|a| a.id == profile.id && a.status.is_live());
    live.end().await;

    assert!(
        refused
            .to_string()
            .contains("codex chat cannot carry the launch material skill-roots"),
        "L6 codex: {refused}"
    );
    assert!(!running, "L6 codex: the refused agent runs");
}

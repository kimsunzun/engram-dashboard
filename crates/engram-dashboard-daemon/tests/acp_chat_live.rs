//! ACP chat on the real adapters, live (TRD S52.5 §16 rows AC1–AC6, AC10): the built-in claude and codex harnesses launched over
//! ACP through the daemon's parts — the harness registry over the repo's built-in plugin, the runtime store, the control plane
//! (MCP server, control channel, messaging) and the library service — as production runs built-in chat since S52.5 U5b-2.
//! The registry and the shared runtime are `support/acp_live.rs` (`node scripts/build-plugins.mjs` first).
//!
//! ★Every scene is `#[ignore]`★ — real model turns (claude: 4 + 1 in the meta scene + 2 in the native-session scene, codex: 4 + 2 in the
//!   helper scene + 2 in the native-thread scene, the near-limit scene none), auth
//!   needed. Each codex run leaves the threads it prints in `~/.codex/sessions/`. claude runs under a temporary
//!   `CLAUDE_CONFIG_DIR` (`ClaudeConfig`): its sessions are written there and go with the scene's folder, its credentials copy
//!   is deleted at the end and one a killed run left is swept at the next start. Windows
//!   only: the process-tree evidence is read with `Get-CimInstance Win32_Process`.
//!
//! Run: `cargo test -p engram-dashboard-daemon --test acp_chat_live -- --ignored --test-threads=1 --nocapture` (`claude_` /
//!   `codex_` select one lane).
// ADR-0475
// ADR-0483
// ADR-0488

#[path = "support/acp_live.rs"]
mod acp_live;
#[allow(dead_code)]
#[path = "support/obs_seam.rs"]
mod obs_seam;
#[path = "../../engram-dashboard-agent/tests/support/process_tree.rs"]
mod process_tree;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use uuid::Uuid;

use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::launch::{BlockReason, LaunchPorts, StdLaunchFs};
use engram_dashboard_agent::manager::{launch_budget, AgentManager};
use engram_dashboard_agent::persistence::FileProfileStore;
use engram_dashboard_agent::profile::{
    AgentLaunch, AgentOutputFormat, AgentProfile, AttachedPreset, ProfileRegistry, SpawnMode,
};
use engram_dashboard_agent::runtime::store::AdapterLaunch;
use engram_dashboard_agent::session_id::SessionId;
use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
use engram_dashboard_agent::types::{
    AgentId, AgentInfo, AgentStatus, ControlChannel, InputOrigin, OutputEvent, OutputFrame,
    OutputPayload, OutputSink, PtyError, SinkError, SinkId, StatusSink, TurnOutcome,
};
use engram_dashboard_agent::usage::UsageObservation;
use engram_dashboard_asset_library::backends::AgentBackends;
use engram_dashboard_asset_library::folder::{
    BoundedIo, LaunchWaits, StdFolderOps, ThreadSpawn, IO_LIMIT, LIST_CAP,
};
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
use engram_dashboard_daemon::runtime_wiring::{DaemonRuntime, RuntimeHandle};
use engram_dashboard_messaging::envelope::Entrance;
use engram_dashboard_messaging::service::MessagingService;
use engram_dashboard_plugin_host::HarnessRegistry;

use acp_live::{
    adapter_launch, adapter_root, adapter_roots, ancestors, builtin_registry, filetime_now,
    hex_runs, in_job, masked, named, repo_root, shared_runtime, snapshot, tree, tree_of, Proc,
    Snapshot,
};

/// How long a real model turn may take: a hang guard.
const TURN_DEADLINE: Duration = Duration::from_secs(240);
/// AC4: a cancelled turn ends for the UI within this.
const CANCEL_END: Duration = Duration::from_secs(5);
/// AC4: a turn-born process is gone within this after the cancel (TRD §7.2: cleanup confirmed by cancel + 10 s).
const CANCEL_CLEAN: Duration = Duration::from_secs(10);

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

/// Whether a command line holds a bearer: a token-shaped run that is not a `sha256:` digest, or the word `Bearer`.
fn holds_bearer(cmdline: &str) -> bool {
    !hex_runs(cmdline, false).is_empty() || cmdline.contains("Bearer")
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
    /// First, so it drops first: a panicking scene skips [`Live::end`].
    stop_on_panic: StopOnPanic,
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
    live_over(root, library).await
}

/// [`live`]: the manager's harness port is the daemon's registry over the built-in plugin.
async fn live_over(root: &Path, library: Option<&Path>) -> Live {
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
    let registry = builtin_registry(root, &control);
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
            // The built-in mount reads the repo's shipped folder itself — no copy, so no shipped originals beside it.
            builtin_dir: Some(repo_root().join("defaults")),
            shipped_dir: None,
            shipped_digests: None,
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
        stop_on_panic: StopOnPanic(Some(manager.clone())),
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

/// Stops every agent of a run whose scene panics before [`Live::end`] — so the scene folder their processes hold can be
///   removed ([`SceneRoot`]'s drop comes after); nothing on a normal drop. [`Live::end`] disarms it first, so a panic in its
///   own stop is not tried again while unwinding; a panic of the stop here is caught and printed — one escaping a drop that
///   runs while unwinding would abort the test binary.
struct StopOnPanic(Option<Arc<AgentManager>>);

impl Drop for StopOnPanic {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }
        if let Some(manager) = self.0.take() {
            let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                tokio::task::block_in_place(move || manager.shutdown_all())
            }));
            if stopped.is_err() {
                eprintln!(
                    "the scene's agents were not stopped: shutdown_all panicked while unwinding"
                );
            }
        }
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

    async fn end(mut self) {
        self.stop_on_panic.0 = None;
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

/// What one cancel showed: `born` = every process born in the adapter's tree while the turn ran, seen before the cancel;
///   `at_cancel` = the tree sampled right before the cancel was sent.
struct Cancelled {
    ended_in: Duration,
    replacements: usize,
    born: Vec<Proc>,
    at_cancel: Vec<Proc>,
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
    let ticks =
        seconds * 10_000_000 + digits.parse::<i64>().ok()? + acp_live::FILETIME_UNIX_EPOCH as i64;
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

/// The first stamp, as a FILETIME, of the log lines from `mark` on that hold `needle` and name `agent`.
fn first_logged(mark: usize, agent: AgentId, needle: &str) -> Option<u64> {
    log_lines(mark, agent, needle)
        .iter()
        .filter_map(|line| log_filetime(line))
        .min()
}

/// When the cancel hold closed: its own line, or a link restart logged done (the restart closes the hold).
fn hold_closed_at(mark: usize, agent: AgentId) -> Option<u64> {
    [
        first_logged(mark, agent, "acp: cancel hold closed"),
        first_logged(mark, agent, "acp: link restart done"),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// When a link restart began, from its log lines (`acp: link restart`, all of them): the first one's stamp — logged before
///   the old tree is ended and the next adapter spawned, so the restart's generation is created at or after it, whether or not
///   `done` is logged yet. None when a restart is logged failed or abandoned: what such a restart left alive is not exempt.
fn restart_began(lines: &[String]) -> Option<u64> {
    let gave_up = lines.iter().any(|l| {
        l.contains("acp: link restart failed") || l.contains("acp: link restart abandoned")
    });
    if gave_up {
        return None;
    }
    lines
        .iter()
        .filter(|l| l.contains("acp: link restart"))
        .filter_map(|l| log_filetime(l))
        .min()
}

/// `at` in milliseconds from `origin` (both FILETIMEs).
fn ms_from(at: u64, origin: u64) -> i64 {
    (at as i64 - origin as i64) / 10_000
}

/// What tells the turn's processes in a snapshot: the adapter's root before the turn and its tree then (`before`), when the
///   turn began (FILETIME), every process born in the tree while it ran (`born`), and the process that spawns adapters
///   (`spawner`: this test process — the link spawns its adapter as a direct child, `transport/spawn.rs` `spawn_piped`).
struct Watch<'a> {
    old_root: &'a Proc,
    before: &'a [Proc],
    began: u64,
    born: &'a [Proc],
    spawner: u32,
}

/// What of the turn is alive in the process list `procs`, whose adapter roots (at any depth) are `roots`: a process seen in
///   the tree while the turn ran, or one in the tree of the old root or of a root created since the turn began that was not
///   in the tree before the turn — created before the hold closed at `hold_at`, if it did: a process born after the hold is
///   not the turn's. Not the generation of a link restart that began at `since` ([`restart_began`]): a root the spawner
///   started directly at or after it, with its whole subtree — a matching `node.exe` nested in the old tree is no new
///   generation.
fn alive_in(
    procs: &[Proc],
    roots: &[Proc],
    w: &Watch<'_>,
    since: Option<u64>,
    hold_at: Option<u64>,
) -> Vec<Proc> {
    let same = |a: &Proc, b: &Proc| a.pid == b.pid && a.created == b.created;
    let replacement: Vec<Proc> = roots
        .iter()
        .filter(|r| r.ppid == w.spawner && since.is_some_and(|since| r.created >= since))
        .flat_map(|r| tree(procs, r))
        .collect();
    let trees: Vec<Proc> = roots
        .iter()
        .filter(|r| same(r, w.old_root) || r.created >= w.began)
        .flat_map(|r| tree(procs, r))
        .collect();
    let seen = w
        .born
        .iter()
        .filter_map(|b| procs.iter().find(|p| same(p, b)));
    let in_trees = trees
        .iter()
        .filter(|p| !w.before.iter().any(|b| same(b, p)));
    let mut alive: Vec<Proc> = Vec::new();
    for p in seen.chain(in_trees) {
        let turns = hold_at.is_none_or(|h| p.created < h);
        if turns && !replacement.iter().any(|r| same(r, p)) && !alive.iter().any(|a| same(a, p)) {
            alive.push(p.clone());
        }
    }
    alive
}

/// AC4's two verdicts over the snapshots sampled from the cancel, fed in order ([`Verdicts::observe`]).
///   `by_deadline`: the latest snapshot taken whole by the deadline held nothing of the turn alive — settled early by a clean
///   snapshot begun after the hold closed and taken whole by the deadline (the turn is over then), else by the first
///   snapshot that ends after the deadline. `after_hold`: every snapshot begun at or after the hold closed held nothing of
///   the turn alive, deadline or not — in by the first such snapshot, and false from any that held something; false too
///   when a snapshot begins after the deadline with the hold not logged closed.
#[derive(Default)]
struct Verdicts {
    latest_by_deadline: Option<bool>,
    by_deadline: Option<bool>,
    after_hold: Option<bool>,
}

impl Verdicts {
    /// One snapshot taken from `from` to `to`, `clean` when it held nothing of the turn alive; `hold_at` = when the hold
    ///   closed as logged by the time it returned.
    fn observe(&mut self, from: u64, to: u64, clean: bool, hold_at: Option<u64>, deadline: u64) {
        let after_the_hold = hold_at.is_some_and(|h| from >= h);
        if self.by_deadline.is_none() {
            if to <= deadline {
                self.latest_by_deadline = Some(clean);
                if clean && after_the_hold {
                    self.by_deadline = Some(true);
                }
            } else {
                self.by_deadline = Some(self.latest_by_deadline == Some(true));
            }
        }
        if after_the_hold {
            self.after_hold = Some(self.after_hold != Some(false) && clean);
        } else if from > deadline && hold_at.is_none() {
            self.after_hold = Some(false);
        }
    }

    /// Both verdicts, once both are in: (`by_deadline`, `after_hold`).
    fn settled(&self) -> Option<(bool, bool)> {
        Some((self.by_deadline?, self.after_hold?))
    }
}

/// What the cancel's sampler judges a snapshot by: the log from `mark` on, the turn's [`Watch`], the cancel and its deadline
///   (FILETIMEs).
struct Turn<'a> {
    mark: usize,
    id: AgentId,
    launch: &'a AdapterLaunch,
    watch: Watch<'a>,
    cancel: u64,
    deadline: u64,
}

/// One snapshot the sampler judged: its stamps in ms from the cancel and how many of the turn's processes it held alive.
struct Sample {
    from_ms: i64,
    to_ms: i64,
    alive: usize,
}

/// What the sampler showed: [`Verdicts`]' two, when the hold closed, every snapshot judged, the adapter trees of the last
///   snapshot (`trees`), and the last snapshot that held something of the turn with what it held (`unclean`).
struct Sampled {
    by_deadline: bool,
    after_hold: bool,
    hold_at: Option<u64>,
    samples: Vec<Sample>,
    trees: Vec<Proc>,
    unclean: Option<(Snapshot, Vec<Proc>)>,
}

/// Samples the process list from the cancel until both [`Verdicts`] are in, each snapshot judged by [`alive_in`].
fn sample_cancel(t: &Turn<'_>) -> Sampled {
    let same = |a: &Proc, b: &Proc| a.pid == b.pid && a.created == b.created;
    let mut verdicts = Verdicts::default();
    let mut samples = Vec::new();
    let mut unclean = None;
    loop {
        let snap = snapshot();
        let hold_at = hold_closed_at(t.mark, t.id);
        let since = restart_began(&log_lines(t.mark, t.id, "acp: link restart"));
        let roots = adapter_roots(&snap.procs, t.launch);
        let alive = alive_in(&snap.procs, &roots, &t.watch, since, hold_at);
        let trees: Vec<Proc> = roots
            .iter()
            .filter(|r| same(r, t.watch.old_root) || r.created >= t.watch.began)
            .flat_map(|r| tree(&snap.procs, r))
            .collect();
        let clean = alive.is_empty();
        verdicts.observe(snap.from, snap.to, clean, hold_at, t.deadline);
        samples.push(Sample {
            from_ms: ms_from(snap.from, t.cancel),
            to_ms: ms_from(snap.to, t.cancel),
            alive: alive.len(),
        });
        if !clean {
            unclean = Some((snap, alive));
        }
        if let Some((by_deadline, after_hold)) = verdicts.settled() {
            return Sampled {
                by_deadline,
                after_hold,
                hold_at,
                samples,
                trees,
                unclean,
            };
        }
    }
}

// The judging, over made-up process lists and stamps (no process, no adapter).

/// A FILETIME `ms` after an arbitrary cancel.
fn at(ms: u64) -> u64 {
    acp_live::FILETIME_UNIX_EPOCH + 17_968_320_370_000_000 + ms * 10_000
}

fn proc_at(pid: u32, ppid: u32, name: &str, created_ms: u64) -> Proc {
    Proc {
        pid,
        ppid,
        name: name.to_owned(),
        cmdline: String::new(),
        created: at(created_ms),
    }
}

/// Feeds `(from ms, to ms, clean)` snapshots with the hold closed at `hold_ms` to [`Verdicts`] until both are in.
fn judge(snapshots: &[(u64, u64, bool)], hold_ms: Option<u64>) -> Option<(bool, bool)> {
    let mut verdicts = Verdicts::default();
    for &(from, to, clean) in snapshots {
        let hold_at = hold_ms.map(at).filter(|h| *h <= at(to));
        verdicts.observe(at(from), at(to), clean, hold_at, at(10_000));
        if let Some(settled) = verdicts.settled() {
            return Some(settled);
        }
    }
    None
}

#[test]
fn a_clean_snapshot_begun_after_the_hold_closed_settles_both_verdicts() {
    assert_eq!(
        judge(&[(700, 900, true), (2_000, 2_200, true)], Some(100)),
        Some((true, true))
    );
}

#[test]
fn a_turn_process_alive_in_the_latest_snapshot_by_the_deadline_fails_though_an_earlier_one_was_clean(
) {
    // Clean at 3 s; a process of the turn appears, the hold closes at 8 s, the 8.2–8.4 s snapshot holds it alive; it is gone
    //   by the next snapshot, begun after the deadline.
    assert_eq!(
        judge(
            &[
                (2_800, 3_000, true),
                (8_200, 8_400, false),
                (10_200, 10_400, true)
            ],
            Some(8_000)
        ),
        Some((false, false))
    );
}

#[test]
fn a_turn_process_alive_after_the_hold_closed_fails_though_the_last_snapshot_by_the_deadline_was_clean(
) {
    // The hold closes at 9.7 s; clean at 9.0–9.2 s, alive in the 9.9–10.1 s snapshot, clean again at 11.5–11.7 s.
    assert_eq!(
        judge(
            &[
                (9_000, 9_200, true),
                (9_900, 10_100, false),
                (11_500, 11_700, true)
            ],
            Some(9_700)
        ),
        Some((true, false))
    );
    // Before the deadline too: alive in the first snapshot after the hold, clean in the next.
    assert_eq!(
        judge(&[(700, 900, false), (2_000, 2_200, true)], Some(100)),
        Some((true, false))
    );
}

#[test]
fn a_survivor_fails_both_verdicts() {
    assert_eq!(
        judge(
            &[
                (900, 1_100, false),
                (5_000, 5_200, false),
                (9_000, 9_200, false),
                (10_400, 10_600, false)
            ],
            Some(100)
        ),
        Some((false, false))
    );
}

#[test]
fn a_hold_that_did_not_close_by_the_deadline_fails_the_verdict_after_it() {
    assert_eq!(
        judge(&[(900, 1_100, true), (10_400, 10_600, true)], None),
        Some((true, false))
    );
}

#[test]
fn the_replacement_path_passes_when_the_old_tree_is_gone_by_the_deadline() {
    // The restart ends the old tree at about 7.1 s and logs done (the hold closes) at 9.7 s.
    assert_eq!(
        judge(
            &[
                (900, 1_100, false),
                (7_500, 7_700, true),
                (9_000, 9_200, true),
                (10_400, 10_600, true)
            ],
            Some(9_700)
        ),
        Some((true, true))
    );
}

/// The spawner of [`Replaced`]: this test process in the made-up lists.
const SPAWNER: u32 = 100;

/// A codex-shaped replacement under [`SPAWNER`]: the old root (1) with codex (2) and the turn's tool (3, under codex), and
///   the new root (10) spawned at 7.2 s with its conhost, codex and `node_repl.exe` — the restart began (logged) at 7.09 s,
///   `done` not logged yet. `procs` holds the new generation only; a case adds what else is alive.
struct Replaced {
    procs: Vec<Proc>,
    old_root: Proc,
    before: Vec<Proc>,
    born: Vec<Proc>,
    new_root: Proc,
}

impl Replaced {
    fn new() -> Replaced {
        let old_root = proc_at(1, SPAWNER, "node.exe", 10);
        let old_cli = proc_at(2, 1, "codex.exe", 20);
        let new_root = proc_at(10, SPAWNER, "node.exe", 7_200);
        Replaced {
            procs: vec![
                proc_at(SPAWNER, 0, "test.exe", 0),
                new_root.clone(),
                proc_at(11, 10, "conhost.exe", 7_210),
                proc_at(12, 10, "codex.exe", 7_300),
                proc_at(13, 12, "node_repl.exe", 7_400),
            ],
            before: vec![old_root.clone(), old_cli],
            old_root,
            born: vec![proc_at(3, 2, "pwsh.exe", 1_000)],
            new_root,
        }
    }

    fn watch(&self) -> Watch<'_> {
        Watch {
            old_root: &self.old_root,
            before: &self.before,
            began: at(500),
            born: &self.born,
            spawner: SPAWNER,
        }
    }

    /// The pids alive of the turn, sorted, with `roots` as the adapter roots and the restart's begin line logged.
    fn alive(&self, roots: &[Proc], hold_at: Option<u64>) -> Vec<u32> {
        let since = restart_began(&[RESTART_BEGAN.to_owned()]);
        let mut pids: Vec<u32> = alive_in(&self.procs, roots, &self.watch(), since, hold_at)
            .iter()
            .map(|p| p.pid)
            .collect();
        pids.sort_unstable();
        pids
    }
}

/// The restart's begin line, stamped 7.09 s after [`at`]'s cancel.
const RESTART_BEGAN: &str = "2026-12-09T16:00:44.090000Z  WARN acp: link restart agent=a gen=1";

#[test]
fn the_generation_a_link_restart_spawns_is_not_the_turns_before_done_is_logged() {
    let r = Replaced::new();
    let roots = [r.new_root.clone()];
    assert_eq!(restart_began(&[RESTART_BEGAN.to_owned()]), Some(at(7_090)));
    assert!(r.alive(&roots, None).is_empty());
    // Before the restart is logged at all, the new generation counts as the turn's.
    let unlogged = alive_in(&r.procs, &roots, &r.watch(), None, None);
    assert_eq!(unlogged.len(), 4);
}

#[test]
fn a_turn_process_that_outlived_a_replacement_is_alive() {
    let mut r = Replaced::new();
    r.procs.push(r.born[0].clone());
    assert_eq!(r.alive(&[r.new_root.clone()], None), [3]);
}

#[test]
fn a_script_node_nested_in_the_old_tree_after_the_restart_began_is_no_new_generation() {
    // The old tree lives on: under its codex, a node.exe that runs the adapter script (so it is one of the roots), created
    //   after the restart began, with a child of its own.
    let mut r = Replaced::new();
    let nested = proc_at(14, 2, "node.exe", 7_300);
    r.procs.extend([
        r.old_root.clone(),
        r.before[1].clone(),
        nested.clone(),
        proc_at(15, 14, "conhost.exe", 7_310),
    ]);
    let roots = [r.old_root.clone(), nested, r.new_root.clone()];
    assert_eq!(r.alive(&roots, None), [14, 15]);
}

#[test]
fn a_process_born_after_the_hold_closed_is_not_the_turns() {
    let mut r = Replaced::new();
    r.procs.extend([
        r.old_root.clone(),
        r.before[1].clone(),
        proc_at(16, 2, "node_repl.exe", 9_000),
    ]);
    let roots = [r.old_root.clone(), r.new_root.clone()];
    assert_eq!(r.alive(&roots, Some(at(8_000))), Vec::<u32>::new());
    assert_eq!(r.alive(&roots, Some(at(9_500))), [16]);
}

#[test]
fn a_restart_logged_failed_or_abandoned_exempts_nothing() {
    for gave_up in [
        "2026-12-09T16:00:47.000000Z  WARN acp: link restart failed: the handshake did not finish",
        "2026-12-09T16:00:47.000000Z  INFO acp: link restart abandoned; the link closed",
    ] {
        assert_eq!(
            restart_began(&[RESTART_BEGAN.to_owned(), gave_up.to_owned()]),
            None
        );
    }
}

/// Prints each survivor of `snap` (§19 evidence): pid, parent, image, creation time from the cancel, whether it is in a job
///   object (any job; this test process's own answer printed first, for comparison), its ancestors and its command line
///   [`masked`].
fn print_survivors(snap: &Snapshot, alive: &[Proc], cancel: u64) {
    let me = std::process::id();
    let pids: Vec<u32> = std::iter::once(me)
        .chain(alive.iter().map(|p| p.pid))
        .collect();
    let jobs = in_job(&pids);
    let job = |pid: u32| match jobs.iter().find(|(p, _)| *p == pid).and_then(|(_, j)| *j) {
        Some(true) => "yes",
        Some(false) => "no",
        None => "unknown",
    };
    println!(
        "§19 survivors in the snapshot taken at cancel + {}..{} ms (this test process {me} in a job: {}):",
        ms_from(snap.from, cancel),
        ms_from(snap.to, cancel),
        job(me)
    );
    for p in alive {
        let chain: Vec<String> = ancestors(&snap.procs, p)
            .iter()
            .map(|a| format!("{} ({})", a.name, a.pid))
            .collect();
        println!(
            "  {} <- {} {} | created at cancel {:+} ms | in a job: {} | ancestors: {} | {}",
            p.pid,
            p.ppid,
            p.name,
            ms_from(p.created, cancel),
            job(p.pid),
            chain.join(" <- "),
            masked(&p.cmdline)
        );
    }
}

/// AC4: a turn that runs a long command; once the command's process (`tool`, its command line holding `tool_arg`) is in the
///   adapter's tree — the tree of this test process's adapter root ([`adapter_root`]) — the turn is cancelled. The turn ends
///   for the UI within [`CANCEL_END`]. From the cancel on the process list is sampled ([`sample_cancel`] says what of the turn
///   counts as alive in a snapshot — the replacement generation of a logged link restart does not), each snapshot judged by
///   when it was taken. By [`CANCEL_CLEAN`] after the cancel (TRD §7.2) the cancel hold closed (by its log line's stamp) and a
///   snapshot taken whole by then held nothing of the turn alive; and a snapshot begun after the hold closed holds nothing of
///   the turn alive — one begun after the deadline that holds something fails. Every snapshot's stamps are printed, and on
///   failure each survivor ([`print_survivors`]). Replacements are counted from the logged link restarts since before the
///   turn; with none, the CLI (`cli`, its command line holding `cli_arg`) is the one from before the turn and the trees' only
///   one.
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
    let all = snapshot().procs;
    let old_root = adapter_root(&all, launch)
        .unwrap_or_else(|| panic!("no adapter root under this test process before the turn"));
    let before = tree(&all, &old_root);
    let cli_before = before
        .iter()
        .find(|p| is_cli(p))
        .cloned()
        .unwrap_or_else(|| panic!("no CLI in the tree before the turn: {before:?}"));
    let turn_born = |p: &Proc| !before.iter().any(|b| same(b, p));
    let began = filetime_now();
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
    let cancel = filetime_now();
    let deadline = cancel + (CANCEL_CLEAN.as_nanos() / 100) as u64;
    let cancelled = Instant::now();
    live.manager.interrupt(id).expect("the cancel");
    let turn = Turn {
        mark,
        id,
        launch,
        watch: Watch {
            old_root: &old_root,
            before: &before,
            began,
            born: &born,
            spawner: std::process::id(),
        },
        cancel,
        deadline,
    };
    // The sampler runs from the cancel while the turn's end is awaited.
    let (ended, ended_in, sampled) = std::thread::scope(|scope| {
        let sampler = scope.spawn(|| sample_cancel(&turn));
        let ended = wait_until(CANCEL_END, || events.end_after(from).is_some());
        let ended_in = cancelled.elapsed();
        let sampled = sampler
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (ended, ended_in, sampled)
    });
    assert!(
        ended,
        "AC4: the cancelled turn did not end within {CANCEL_END:?}"
    );
    assert_eq!(events.end_after(from), Some(TurnOutcome::Interrupted));
    let hold_closed = sampled.hold_at.is_some_and(|h| h <= deadline);
    let clean = sampled.by_deadline && sampled.after_hold;
    let replacements = log_lines(mark, id, "acp: link restart")
        .iter()
        .filter(|l| !l.contains("done") && !l.contains("abandoned") && !l.contains("failed"))
        .count();
    let after = &sampled.trees;
    print_tree("after the cancel", after);
    for line in log_lines(mark, id, "acp: cancel") {
        println!("§19 log: {line}");
    }
    let samples: Vec<String> = sampled
        .samples
        .iter()
        .map(|s| format!("{}..{} ms: {} alive", s.from_ms, s.to_ms, s.alive))
        .collect();
    println!("§19 cancel samples (ms from the cancel): {samples:?}");
    let survivors = sampled
        .unclean
        .as_ref()
        .map(|(_, alive)| alive.clone())
        .unwrap_or_default();
    println!(
        "§19 cancel: turn ended in {ended_in:?}; hold closed at cancel + {:?} ms (by cancel + {CANCEL_CLEAN:?}: {hold_closed}); turn-born processes seen: {}; clean by the deadline: {}; clean after the hold: {}; replacements: {replacements}",
        sampled.hold_at.map(|h| ms_from(h, cancel)),
        born.len(),
        sampled.by_deadline,
        sampled.after_hold
    );
    if !clean {
        if let Some((snap, alive)) = &sampled.unclean {
            print_survivors(snap, alive, cancel);
        }
    }
    assert!(
        hold_closed,
        "AC4: the cancel hold did not close by cancel + {CANCEL_CLEAN:?}"
    );
    assert!(
        clean,
        "AC4: processes born in the turn outlived the cancel by {CANCEL_CLEAN:?} (clean by the deadline: {}, after the hold: {}): {survivors:?}",
        sampled.by_deadline,
        sampled.after_hold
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
        born,
        at_cancel: last,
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

/// What the pre-switch turn of a native-session scene asks the model to remember.
const NATIVE_TOKEN: &str = "engram-native-4b2d";

/// The `acp: link ready` lines of `agent` since log mark `mark`, printed, and whether one says the session opened by
///   `session/load`.
fn reopened_by_load(mark: usize, agent: AgentId) -> bool {
    let ready = log_lines(mark, agent, "acp: link ready");
    for line in &ready {
        println!("§19 log: {line}");
    }
    ready.iter().any(|line| line.contains("opened=\"load\""))
}

/// How long the pipe readers of [`run_native_turn`] may take once the CLI's process tree is gone — a hang guard.
const NATIVE_READ_GUARD: Duration = Duration::from_secs(10);

/// Runs one turn of the real CLI `program` in `cwd` as a released build's native chat ran it (wrapped for the console as the
///   native spawn was), `stdin` written and closed; its stdout. The CLI runs as the root of a process tree, and the whole
///   tree is cut when the turn ends or passes [`TURN_DEADLINE`] — on Windows a kill of the `cmd.exe` wrapper alone leaves
///   the CLI running (`platform::shell::console_command`). A failed exit fails, with the CLI's stderr masked; a run past the
///   deadline fails, and so does a pipe still open [`NATIVE_READ_GUARD`] after the cut.
fn run_native_turn(program: &str, args: Vec<String>, cwd: &Path, stdin: &str) -> String {
    use std::io::{Read, Write};
    let (wrapped, wrapped_args) = engram_dashboard_platform::shell::console_command(program, args);
    let mut command = std::process::Command::new(&wrapped);
    command
        .args(&wrapped_args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let (mut child, tree) = process_tree::spawn_tree(&mut command, program);
    let mut input = child.stdin.take().expect("stdin");
    input.write_all(stdin.as_bytes()).expect("write the turn");
    drop(input);
    let read = |mut pipe: Box<dyn Read + Send>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = pipe.read_to_string(&mut text);
            let _ = tx.send(text);
        });
        rx
    };
    let out = read(Box::new(child.stdout.take().expect("stdout")));
    let err = read(Box::new(child.stderr.take().expect("stderr")));
    let mut status = None;
    let ended = wait_until(TURN_DEADLINE, || {
        status = child.try_wait().expect("the CLI's status");
        status.is_some()
    });
    process_tree::end_tree(&tree, &mut child, program);
    let out = out.recv_timeout(NATIVE_READ_GUARD).unwrap_or_else(|_| {
        panic!("{program}: stdout still open {NATIVE_READ_GUARD:?} after the cut")
    });
    let err = err.recv_timeout(NATIVE_READ_GUARD).unwrap_or_else(|_| {
        panic!("{program}: stderr still open {NATIVE_READ_GUARD:?} after the cut")
    });
    assert!(ended, "{program}: no exit within {TURN_DEADLINE:?}");
    let status = status.expect("the exit status");
    assert!(
        status.success(),
        "{program} exited {status:?}: {}",
        masked(&err)
    );
    out
}

/// An agent saved by a released build before built-in chat went over ACP: its claude chat conversation was made by the native
///   stream-json path, which this scene reruns directly with the real CLI — `--session-id` with the id the profile stores, one
///   stream-json turn asking the model to remember [`NATIVE_TOKEN`]. The agent wakes in chat mode over ACP from that stored
///   id — the link opens it by `session/load` and the model names the token. Prints the load time (spawn → ready). 2 model
///   turns.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real claude — 2 model turns"]
async fn claude_a_session_made_on_the_native_path_reopens_over_acp_by_load() {
    let root = scene_root("claude-native");
    let _config = ClaudeConfig::new(&root);
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let session = Uuid::new_v4();
    let turn = json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": [{
                "type": "text",
                "text": format!("Remember the token {NATIVE_TOKEN}. Reply with OK and nothing else."),
            }],
        },
    });
    let stdout = run_native_turn(
        "claude",
        [
            "--permission-mode",
            "bypassPermissions",
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--session-id",
        ]
        .iter()
        .map(|a| (*a).to_owned())
        .chain([session.to_string()])
        .collect(),
        &work,
        &format!("{turn}\n"),
    );
    let result = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|v| v["type"] == "result")
        .unwrap_or_else(|| panic!("no result line from the native turn: {}", masked(&stdout)));
    println!("claude native result: {}", result["result"]);
    assert_eq!(
        result["is_error"], false,
        "the native turn failed: {result}"
    );

    let live = live(&root, None).await;
    let mut profile = agent("acp-live-claude-native", "claude", &work, Vec::new());
    profile.backend_session_id = Some(SessionId::from(session));
    let id = profile.id;
    let mode = live
        .manager
        .activation_mode(&profile, false, &launch_budget())
        .expect("the harness resolves");
    assert_eq!(
        mode,
        SpawnMode::Resume,
        "the stored native session is resumed"
    );
    let mark = log_len();
    let (_info, events, took) = live.start(&profile, mode);
    println!("§19 claude native session reopened over ACP (spawn → ready) {took:?}");
    let loaded = reopened_by_load(mark, id);
    let from = live.user_turn(
        id,
        &events,
        "What token did I ask you to remember? Answer with the token only.",
    );
    let answer = events.text_after(from);
    println!("claude answer over ACP: {answer}");
    let reopened = live.manager.agent_backend_session_id(id);
    live.kill(id);
    live.end().await;
    println!("claude session (under the temporary config dir, removed with the scene): {session}");
    assert!(loaded, "the native session did not open by session/load");
    assert!(
        answer.contains(NATIVE_TOKEN),
        "the native turn is not in the reopened session: {answer}"
    );
    assert_eq!(reopened, Some(SessionId::from(session)));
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

/// The helper processes codex starts mid-session.
const CODEX_HELPERS: [&str; 2] = ["node_repl.exe", "codex-code-mode-host.exe"];

fn is_codex_helper(p: &Proc) -> bool {
    CODEX_HELPERS
        .iter()
        .any(|helper| p.name.eq_ignore_ascii_case(helper))
}

/// The codex helper question (ADR-0488): codex starts helper processes mid-session ([`CODEX_HELPERS`]). A turn that runs a
///   shell command is cancelled while the command runs; at least one helper born in that turn is alive when the cancel goes
///   out (the tree sampled right before it) and the cancel's own sweep ends it — no link restart replaced the tree ([`cancel_scene`] asserts that nothing born in the turn is alive by
///   cancel + 10 s). The next turn runs a shell command again: a helper is born again in it, the turn completes, the
///   command's own output is in the thread's rollout and is the OUT body of its tool row (codex-acp streams it in
///   `_meta.terminal_output_delta` only) — the marker is computed by the command, so neither the prompt nor the call's input
///   holds it. Prints the helpers of both turns, the turn's tool texts and the tree after the next turn.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — 2 model turns, a thread left in ~/.codex"]
async fn codex_a_command_turn_after_a_cancel_that_swept_its_helpers_completes() {
    let root = scene_root("codex-helper");
    let live = live(&root, None).await;
    let launch = live.launch_of("codex-acp");
    let profile = agent(
        "acp-live-codex-helper",
        "codex",
        &root.join("work"),
        Vec::new(),
    );
    let id = profile.id;
    let (_info, events, _took) = live.start(&profile, SpawnMode::Fresh);
    log_tree("at ready", &launch);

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
    let same = |a: &Proc, b: &Proc| a.pid == b.pid && a.created == b.created;
    let label = |p: &Proc| format!("{} ({})", p.name, p.pid);
    let born: Vec<String> = cancel
        .born
        .iter()
        .filter(|p| is_codex_helper(p))
        .map(label)
        .collect();
    // Born in the turn and still alive when the cancel went out — so what ends it is the cancel's sweep.
    let swept: Vec<String> = cancel
        .at_cancel
        .iter()
        .filter(|p| is_codex_helper(p) && cancel.born.iter().any(|b| same(b, p)))
        .map(label)
        .collect();
    println!(
        "§19 codex helpers born in the cancelled turn: {born:?}; alive at the cancel: {swept:?}; every process born in the turn ended by cancel + {CANCEL_CLEAN:?}; replacements: {}",
        cancel.replacements
    );
    assert_eq!(
        cancel.replacements, 0,
        "the cancel restarted the link {} time(s): the helpers went with the replaced tree, not by the sweep",
        cancel.replacements
    );
    assert!(
        !swept.is_empty(),
        "no codex helper ({CODEX_HELPERS:?}) born in the cancelled turn was alive at the cancel: born {born:?}, tree at the cancel {:?}",
        cancel.at_cancel
    );

    let thread = live
        .manager
        .agent_backend_session_id(id)
        .expect("the committed thread id");
    let before = rollout_len(thread.as_str());
    let alive_before = tree_of(&launch);
    let from = events.len();
    let mark = "engram-helper-42";
    live.manager
        .write_stdin(
            id,
            b"Run the shell command `Write-Output ('engram-helper-' + (40 + 2))` and reply with its output only.",
            InputOrigin::User,
        )
        .expect("the turn is taken");
    // The helpers born in the next turn, sampled until it ends.
    let mut reborn: Vec<Proc> = Vec::new();
    let ended = wait_until(TURN_DEADLINE, || {
        for p in tree_of(&launch) {
            let new = is_codex_helper(&p)
                && !alive_before.iter().any(|b| same(b, &p))
                && !reborn.iter().any(|r| same(r, &p));
            if new {
                reborn.push(p);
            }
        }
        events.end_after(from).is_some()
    });
    let answer = events.text_after(from);
    let outcome = events.end_after(from);
    let tool_texts: Vec<String> = events
        .after(from)
        .into_iter()
        .filter_map(|e| match e {
            OutputEvent::ToolOutput { text, .. } => Some(text),
            _ => None,
        })
        .collect();
    println!("§19 codex next turn tool texts (ToolOutput): {tool_texts:?}");
    log_tree("after the next turn", &launch);
    println!(
        "§19 codex next turn after the cancel: outcome {outcome:?}, answer {answer:?}, helpers born in it: {:?}",
        reborn
            .iter()
            .map(|p| format!("{} ({})", p.name, p.pid))
            .collect::<Vec<_>>()
    );
    live.kill(id);
    live.end().await;
    println!(
        "codex thread left under ~/.codex/sessions: {}",
        thread.as_str()
    );
    assert!(ended, "no end of the next turn within {TURN_DEADLINE:?}");
    assert_eq!(
        outcome,
        Some(TurnOutcome::Completed),
        "the next turn: {answer:?}"
    );
    assert!(
        !reborn.is_empty(),
        "no codex helper ({CODEX_HELPERS:?}) was born in the next turn"
    );
    assert!(
        tool_texts.iter().any(|text| text.contains(mark)),
        "the command's output is not the OUT body of its tool row: {tool_texts:?}"
    );
    // The command's own output record of the next turn — not the prompt or the model's answer.
    rollout_entry(
        thread.as_str(),
        before,
        "the next turn's shell command output",
        |e| {
            e["type"] == "response_item"
                && e["payload"]["type"]
                    .as_str()
                    .is_some_and(|kind| kind.ends_with("_call_output"))
                && e["payload"]["output"].to_string().contains(mark)
        },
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

/// The (needed, limit) of the attach-time check's `command-line-too-long` a blocked launch names.
fn blocked_budget_of(refusal: &PtyError) -> (usize, usize) {
    let PtyError::LaunchBlocked(blocked) = refusal else {
        panic!("not a blocked launch: {refusal}");
    };
    blocked
        .reasons
        .iter()
        .find_map(|reason| match reason {
            BlockReason::Broken { reason, .. } if reason.code == "command-line-too-long" => Some((
                reason.args["needed"].as_u64().expect("needed") as usize,
                reason.args["limit"].as_u64().expect("limit") as usize,
            )),
            _ => None,
        })
        .unwrap_or_else(|| panic!("not a budget refusal: {refusal}"))
}

/// The (needed, limit) a chat launch refused at spawn names ("… needs N of M characters").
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

/// The program token a command line starts with — a quoted one with its quotes.
fn program_token(line: &str) -> &str {
    match line.strip_prefix('"') {
        Some(rest) => rest.find('"').map_or(line, |end| &line[..end + 2]),
        None => line.split(' ').next().unwrap_or(line),
    }
}

/// A local HTTP endpoint that answers every request `404 Not Found` and closes — the model provider of the near-limit scene. codex
///   retries a provider it cannot reach: a closed port made its `session/new` take about 10 s of the handshake budget (agent `ACP_HANDSHAKE_BUDGET`).
///   Stopped on drop.
struct NotFoundServer {
    url: String,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl NotFoundServer {
    fn start() -> NotFoundServer {
        use std::io::{Read, Write};
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("bind the provider endpoint");
        listener
            .set_nonblocking(true)
            .expect("a non-blocking listener");
        let url = format!("http://{}/v1", listener.local_addr().expect("its address"));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let thread = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let Ok((mut stream, _)) = listener.accept() else {
                        std::thread::sleep(Duration::from_millis(20));
                        continue;
                    };
                    // The request head (at most 2 s, the stop flag checked between short reads), then the answer; the
                    //   body (if any) is not read. A connection whose read timeout cannot be set is closed unread.
                    if stream.set_nonblocking(false).is_err()
                        || stream
                            .set_read_timeout(Some(Duration::from_millis(100)))
                            .is_err()
                    {
                        continue;
                    }
                    let until = Instant::now() + Duration::from_secs(2);
                    let mut head = Vec::new();
                    let mut buf = [0u8; 4096];
                    while head.len() < 64 * 1024 && !head.windows(4).any(|w| w == b"\r\n\r\n") {
                        if stop.load(std::sync::atomic::Ordering::Relaxed)
                            || Instant::now() >= until
                        {
                            break;
                        }
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => head.extend_from_slice(&buf[..n]),
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) => {}
                            Err(_) => break,
                        }
                    }
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                }
            })
        };
        NotFoundServer {
            url,
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for NotFoundServer {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// ADR-0420 decision 9 over ACP, the two counts of ADR-0488 decision 2: the attach-time check counts the `.exe` form (a
///   `codex.exe` path bounded at 260 quoted characters, 32,766), and the chat launch counts the line of the form it starts.
///   A hook set over 32,766 is refused by the check through the `.exe` `CODEX_PATH` (the npm shim followed) and through a
///   `.cmd` the launch cannot follow alike. A set sized to the check's limit starts on the `.exe`: `codex.exe app-server` is a
///   child of the adapter's Node itself (no `cmd.exe` between them), and the line it got is the check's rendering but for the
///   real path. The same set passes the check through the `.cmd` and is refused at spawn by that launch's count (8,191 − 300); a
///   set sized to that count starts through `cmd.exe` and the line the shell got is exactly that many UTF-16 units. With the
///   provider override (a profile `MODEL_PROVIDER` + `CODEX_CONFIG` naming a local endpoint that answers, [`NotFoundServer`]),
///   which only the launch counts, both forms carry the override on the line. No model turn.
// ADR-0420
// ADR-0483
// ADR-0488
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — no model turn"]
async fn codex_near_limit_hooks_through_exe_and_cmd_with_a_provider_override() {
    /// The check's `codex.exe` path: `MAX_PATH` (260) holding a space, so quoted.
    const CHECKED_PATH: usize = 262;
    /// A set this much under the check's limit leaves room for the provider override the check does not count.
    const PROVIDER_ROOM: usize = 2_000;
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
    let over = sized_hook_preset(&lib, "over", 40_000);
    let live = live(&root, Some(&lib)).await;
    let launch = live.launch_of("codex-acp");
    let endpoint = NotFoundServer::start();
    let provider = json!({ "model_providers": { "engram-live": {
        "name": "engram-live", "base_url": endpoint.url, "wire_api": "responses", "http_headers": { "X-Live": "1" }
    } } })
    .to_string();
    let daemon_path = std::env::var("PATH").expect("PATH");
    let cmd_path = format!("{};{daemon_path}", wrapper.display());
    let with_provider = |path: &str| {
        vec![
            ("PATH".to_owned(), path.to_owned()),
            ("MODEL_PROVIDER".to_owned(), "engram-live".to_owned()),
            ("CODEX_CONFIG".to_owned(), provider.clone()),
        ]
    };
    let profile_with = |name: &str, env: Vec<(String, String)>, preset: &str| {
        let mut profile = agent(name, "codex", &root.join("work"), Vec::new());
        profile.env = env;
        profile.presets = vec![AttachedPreset {
            path: preset.to_owned(),
        }];
        profile
    };

    // Over 32,766: the check refuses both forms with the same count.
    let mut counted = Vec::new();
    for (form, env) in [
        (".exe", with_provider(&daemon_path)),
        (".cmd", with_provider(&cmd_path)),
    ] {
        let refused = profile_with(&format!("acp-live-limit-{}", &form[1..]), env, &over);
        live.profiles.try_upsert(refused.clone()).expect("save");
        let refusal = live
            .manager
            .activate_profile(&refused, SpawnMode::Fresh)
            .expect_err("a hook set over the check's budget is refused");
        println!("§19 codex {form} attach refusal: {refusal}");
        let (needed, limit) = blocked_budget_of(&refusal);
        assert_eq!(limit, 32_766, "{form}: the check's limit is the .exe one");
        counted.push((needed, limit));
    }
    assert_eq!(
        counted[0], counted[1],
        "the check counts one form whatever the install"
    );
    let (needed, limit) = counted[0];
    let at_limit = 40_000 - (needed - limit);
    let fit = sized_hook_preset(&lib, "fit", at_limit);
    let roomy = sized_hook_preset(&lib, "roomy", at_limit - PROVIDER_ROOM);

    // The `.exe`: started by the adapter's Node directly; returns the app-server's line.
    let start_exe = |label: &str, env: Vec<(String, String)>, preset: &str| {
        let profile = profile_with(&format!("acp-live-exe-{label}"), env, preset);
        let id = profile.id;
        let (_info, _events, _took) = live.start(&profile, SpawnMode::Fresh);
        let members = log_tree(&format!(".exe ({label})"), &launch);
        let root_pid = members.first().expect("the adapter root").pid;
        let app_server: Vec<&Proc> = members
            .iter()
            .filter(|p| {
                p.name.eq_ignore_ascii_case("codex.exe") && p.cmdline.contains("app-server")
            })
            .collect();
        assert_eq!(
            app_server.len(),
            1,
            ".exe ({label}): one app-server: {members:?}"
        );
        assert_eq!(
            app_server[0].ppid, root_pid,
            ".exe ({label}): the app-server is not the adapter Node's own child: {members:?}"
        );
        assert!(
            named(&members, "cmd.exe").is_empty(),
            ".exe ({label}): a cmd.exe in the adapter's tree: {members:?}"
        );
        let line = app_server[0].cmdline.clone();
        live.kill(id);
        line
    };
    let bare = start_exe("bare", vec![("PATH".to_owned(), daemon_path.clone())], &fit);
    let real = bare.encode_utf16().count();
    let path = program_token(&bare).encode_utf16().count();
    println!("§19 codex .exe at the check's limit (no provider): the real startup line is {real} UTF-16 units, its path {path}; the check counted {limit} with a {CHECKED_PATH}-unit path");
    assert_eq!(
        real,
        limit - CHECKED_PATH + path,
        ".exe: the check's rendering is not the line the app-server got (but for the path)"
    );
    let line = start_exe("provider", with_provider(&daemon_path), &roomy);
    println!(
        "§19 codex .exe (provider override): the real startup line is {} UTF-16 units",
        line.encode_utf16().count()
    );
    assert!(
        line.contains("model_provider"),
        ".exe: no provider override on the line"
    );

    // The `.cmd` the launch cannot follow: the set the check passed is refused at spawn by the `.cmd` count.
    let refused = profile_with("acp-live-cmd-over", with_provider(&cmd_path), &fit);
    live.profiles.try_upsert(refused.clone()).expect("save");
    let refusal = live
        .manager
        .activate_profile(&refused, SpawnMode::Fresh)
        .expect_err("the .cmd launch refuses a set over its budget");
    println!("§19 codex .cmd spawn refusal: {refusal}");
    assert!(
        matches!(refusal, PtyError::SpawnFailed(_)),
        ".cmd: refused at spawn, not by the check: {refusal}"
    );
    let (needed, limit) = budget_of(&refusal.to_string());
    assert_eq!(
        limit,
        8_191 - 300,
        ".cmd: the launch's limit is the .cmd budget"
    );
    let cmd_fit = sized_hook_preset(&lib, "cmd-fit", at_limit - (needed - limit));
    let profile = profile_with("acp-live-cmd-fit", with_provider(&cmd_path), &cmd_fit);
    let id = profile.id;
    let (_info, _events, _took) = live.start(&profile, SpawnMode::Fresh);
    let members = log_tree(".cmd at the launch's limit (provider)", &launch);
    let shell = members
        .iter()
        .find(|p| {
            p.name.eq_ignore_ascii_case("cmd.exe")
                && p.cmdline.to_ascii_lowercase().contains("codex.cmd")
        })
        .cloned()
        .unwrap_or_else(|| panic!(".cmd: the started command is not in the tree: {members:?}"));
    live.kill(id);
    let real = shell.cmdline.encode_utf16().count();
    println!("§19 codex .cmd (provider override): the real startup line is {real} UTF-16 units; the launch counted {limit}");
    assert_eq!(
        real, limit,
        ".cmd: the rendered line is not the line the shell got"
    );
    assert!(
        shell.cmdline.contains("model_provider"),
        ".cmd: no provider override on the line"
    );
    live.end().await;
}

/// An agent saved by a released build before built-in chat went over ACP, codex: the thread its chat held is made here by a
///   direct `codex exec` run of the real CLI (one turn asking the model to remember [`NATIVE_TOKEN`]; `--json` prints the
///   thread id, stored on the profile). The agent wakes in chat mode over ACP from that stored id — the link opens it by
///   `session/load` and the model names the token. Prints the load time (spawn → ready). 2 model turns.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "real codex — 2 model turns, a thread left in ~/.codex"]
async fn codex_a_thread_made_on_the_native_path_reopens_over_acp_by_load() {
    let root = scene_root("codex-native");
    let work = root.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let stdout = run_native_turn(
        "codex",
        [
            "exec",
            "--json",
            "--skip-git-repo-check",
            &format!("Remember the token {NATIVE_TOKEN}. Reply with OK and nothing else."),
        ]
        .iter()
        .map(|a| (*a).to_owned())
        .collect(),
        &work,
        "",
    );
    let thread = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|v| v["thread_id"].as_str().map(str::to_owned))
        .unwrap_or_else(|| panic!("no thread id from codex exec: {}", masked(&stdout)));
    assert!(
        rollout_of(&thread).is_some(),
        "no rollout for thread {thread} under the codex home"
    );
    println!("codex thread left under ~/.codex/sessions: {thread}");

    let live = live(&root, None).await;
    let mut profile = agent("acp-live-codex-native", "codex", &work, Vec::new());
    profile.backend_session_id =
        Some(SessionId::parse(thread.clone()).expect("a usable thread id"));
    let id = profile.id;
    let mode = live
        .manager
        .activation_mode(&profile, false, &launch_budget())
        .expect("the harness resolves");
    assert_eq!(
        mode,
        SpawnMode::Resume,
        "the stored native thread is resumed"
    );
    let mark = log_len();
    let (_info, events, took) = live.start(&profile, mode);
    println!("§19 codex native thread reopened over ACP (spawn → ready) {took:?}");
    let loaded = reopened_by_load(mark, id);
    let from = live.user_turn(
        id,
        &events,
        "What token did I ask you to remember? Answer with the token only.",
    );
    let answer = events.text_after(from);
    println!("codex answer over ACP: {answer}");
    let reopened = live.manager.agent_backend_session_id(id);
    live.kill(id);
    live.end().await;
    assert!(loaded, "the native thread did not open by session/load");
    assert!(
        answer.contains(NATIVE_TOKEN),
        "the native turn is not in the reopened thread: {answer}"
    );
    assert_eq!(reopened.map(|s| s.as_str().to_owned()), Some(thread));
}

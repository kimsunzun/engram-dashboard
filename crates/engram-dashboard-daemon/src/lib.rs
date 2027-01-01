//! engram-dashboard-daemon — the library surface.
//!
//! Server assembly and the accept loop live here so `main.rs` (one line, `run()`) and the isolation harness (`tests/ws_e2e.rs`, via
//! `start_test_server()` behind the `test-support` feature, absent from production builds) share the same startup flow.
//!
//! Scope of this crate (ADR-0130): the application layer, assembly (`run()` decides the call order of the parts), and process
//! housekeeping — the single-instance guard (`instance`) and `daemon.json` (`portfile`). The accepting side runs on the transport crate
//! (`link`) and meets the upper layers through the connection port contract (`conn_port`).
//!
//! Other OS accounts (ADR-0395): the shell token is written to this account's owner-only `daemon-token.<account>` under the held lock and
//! before `daemon.json` (which carries the owner account but no token); the shell link and the control listener refuse a client of another
//! account before any handshake (`account_gate`).
//!
//! The peer link to this user's daemons on other PCs (`link::peer`, ADR-0389) starts on its own task after `daemon.json` is published —
//! loading this account's identity and trusted list (disk, DPAPI, the identity lock) never holds up the accept loop — and stops at the
//! start of shutdown, before the agents, within its own deadline. It runs its endpoint only while PCs or phones may link and a connection method is on (ADR-0463, ADR-0552); a failure to start it leaves the daemon running
//! without it. The endpoint also takes the links of this user's phones, which are served by the same connection server as the shell's (`link::client`). Mail between agents on different PCs and the agent directory ride on it: the messaging kernel is assembled with the
//! remote side (`messaging_host::messaging_with_peers` — addresses resolve across the listed PCs, read from `peer_slot` at send time)
//! and the same adapter is the link's mail host; the profile store and the status chain ring the directory bell the link's publisher
//! listens to (ADR-0390, ADR-0391).
//!
//! Trust changes need a human (ADR-0394): the daemon's own `peer.*` table joins the command table behind its one entrance
//! (`control::commands::call_daemon_command`), which takes a typed caller — the PC app's connection is a human, an agent token an agent, a phone a
//! third kind with a rights table of its own (`phone::rights`, ADR-0553) — and an agent's trust change becomes a pending request (`link::peer::approvals`). A human answers in the app or in the native dialog
//! of the shared "ask the user" seam (`ask_user`), whose thread the approvals own; questions the peer state raises (accept a changed
//! trusted list, adopt an identity) go the same way. The app's side of that seam is `peer_state`: the shell says per connection whether its
//! UI is built; the subscribed connections get the peer state on every change, and the questions go to the app while any connection of the PC's app is
//! subscribed, its windows on screen or not (ADR-0468).

mod account_gate;
pub mod agent_conn;
mod ask_user;
pub mod command_delivery;
pub mod command_roster;
pub mod conn_port;
pub mod connection_core;
pub mod control;
pub mod data_dir;
#[cfg(feature = "test-harness")]
pub mod experiment;
mod file_hooks;
pub mod harnesses;
mod host_folders;
pub mod identity;
pub mod instance;
mod link;
#[cfg(test)]
mod log_capture;
pub mod messaging_host;
// ADR-0562
mod output_backlog;
#[cfg(test)]
mod panic_hook_tests;
pub mod peer_state;
mod phone;
pub mod portfile;
pub mod runtime_wiring;
pub mod status_fanout;
#[cfg(test)]
mod test_doubles;
pub mod usage_service;

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use engram_dashboard_agent::acp::McpAttachWatch;
use engram_dashboard_agent::commands::LibraryCommandHost;
use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::launch::{LaunchPorts, StdLaunchFs};
use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::persistence::FileProfileStore;
use engram_dashboard_agent::profile::{ProfileRegistry, ProfileStore, StoreError, StoreStatus};
use engram_dashboard_agent::runtime::port::AdapterRuntime;
use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
use engram_dashboard_agent::terminal::{
    FileTerminalStore, StoredTerminal, TerminalManager, TerminalStore,
};
use engram_dashboard_agent::types::{AgentId, CLI_EXE_NAME};
use engram_dashboard_base::logging;
use engram_dashboard_protocol::PROTOCOL_VERSION;

use tokio::sync::watch;

use crate::conn_port::FrameFanout;
use connection_core::MultiViewState;
use data_dir::{ensure_data_dir_writable, DataLayout};
use engram_dashboard_agent::usage::{OsProbeSpawner, ProbeSpawner, UsageProbe};
use engram_dashboard_asset_library::backends::AgentBackends;
use engram_dashboard_asset_library::config::LibraryConfig;
use engram_dashboard_asset_library::defaults::ShippedDigests;
use engram_dashboard_asset_library::folder::{
    BoundedIo, LaunchWaits, StdFolderOps, ThreadSpawn, IO_LIMIT, LIST_CAP,
};
use engram_dashboard_asset_library::store::FsStore;
use engram_dashboard_asset_library::{LibraryService, LibraryValues};
use link::server::{ConnRegistry, Listening};
use status_fanout::DaemonStatusSink;
use usage_service::clock::OsUsageClock;
use usage_service::observe::UsageObserveSink;
use usage_service::{OsProbeThreads, ProbeThreads, UsageParts, UsageService};

// The link's keepalive settings appear in this crate's public signature (`start_test_server_with_keepalive`), so the type is
//   re-exported, not the module; that signature is behind feature `test-support`, so the re-export is too (ADR-0286).
#[cfg(feature = "test-support")]
pub use link::server::KeepaliveConfig;
#[cfg(not(feature = "test-support"))]
use link::server::KeepaliveConfig;
// ADR-0129 0-4: the handshake frame (protocol `handshake::AuthFrame`) is not re-exported — it is absent from this crate's public
//   signatures, so one type would get two import paths; `tests/ws_e2e.rs` calls protocol directly.

// Do not assemble the path here: the file the daemon holds and the file it writes must be the same for the single instance to hold
//   (ADR-0135). The path comes from `data_dir::DataLayout` alone, written only through the held guard; this name is for log wording.
use crate::portfile::DAEMON_FILE;

// ── data dir / token ──────────────────────────────────────────────────────────────

/// Security: do not print the return value to logs (it is written only to the owner-only token file — ADR-0395).
pub fn generate_token() -> Result<String, getrandom::Error> {
    let mut buf = [0u8; 32];
    getrandom::getrandom(&mut buf)?;
    Ok(engram_dashboard_base::text::hex_lower(&buf))
}

/// The root generation a run's library service starts at ([`LibraryStart::root_generation_base`]): random below 2^52,
/// so the base plus a run's mount changes stays an exact JSON number and a generation kept from an earlier run does not
/// match. Should the OS source fail (the boot token draws from it first and stops the daemon then), std's per-process
/// random hash keys stand in — never the clock.
// ADR-0381
pub fn root_generation_base() -> u64 {
    const BELOW: u64 = 1 << 52;
    let mut buf = [0u8; 8];
    let drawn = match getrandom::getrandom(&mut buf) {
        Ok(()) => u64::from_le_bytes(buf),
        Err(e) => {
            tracing::warn!(
                "root generation base: OS random source failed; using std hash keys: {e}"
            );
            use std::hash::{BuildHasher, Hasher};
            std::collections::hash_map::RandomState::new()
                .build_hasher()
                .finish()
        }
    };
    drawn % BELOW
}

// ── control plane CLI location search (ADR-0086 step 2 · F1) ─────────────────────────────────
//
// An agent of a backend that cannot use MCP must call the control CLI (`CLI_EXE_NAME` + platform extension) from a shell, but the binary
// is not on PATH. So the daemon finds the absolute path among the siblings of its own exe folder (rule = platform `env::sibling_exe`, the
// same function as the first candidate of the shell `discovery` module's `locate_daemon_exe`; the three exes deploy together), and
// provision carries it as ControlEndpoint.send_exe. The backend injects it as ENGRAM_CLI_EXE·PATH into every spawn with a control
// endpoint — control verbs are open to everyone (ADR-0132 decision 5), not just mail.
//
// Best-effort (fail-open): if not found (a partial dev build), it returns None and the daemon keeps starting — an MCP-capable backend
// (claude) only loses the control CLI, and a non-MCP backend spawn has 0 mail entrances so provision blocks it fail-closed. A warn log records the cause.

/// Returns the path value without setting env (env injection is the backend's).
///
/// Do not delete it even with one caller: this value is the only mail entrance of non-MCP backends and the control entrance of every
/// spawn; without it non-MCP provision blocks spawns fail-closed. This stretch has no test (passing None at the call site keeps the suite
/// green), so this anchor is the only defense; the later stretch (provision→endpoint→spawn env) is caught by the daemon control tests
/// `provision_*_wires_the_*_cli_*`.
// ADR-0133
fn locate_send_exe() -> Option<PathBuf> {
    // The file name derives from the constant — a separate literal could diverge from the deployed executable and silently disable the CLI entrance.
    if let Some(send_exe) = engram_dashboard_platform::env::sibling_exe(CLI_EXE_NAME) {
        if send_exe.is_file() {
            tracing::info!(path = %send_exe.display(), "control plane CLI location settled (ADR-0086 F1)");
            return Some(send_exe);
        }
    }
    tracing::warn!(
        name = %engram_dashboard_platform::env::exe_file_name(CLI_EXE_NAME),
        "could not find the control plane CLI sibling exe — CLI entrance disabled (MCP entrance normal, ADR-0086 F1)"
    );
    None
}

// ── file log · panic hook ───────────────────────────────────────────────────────────

/// After this, every panic leaves a reason line (thread · sentence · location) in this log, and a panic outside the containment mark
/// (base `panic::contain`) ends the daemon process on the spot — only contained places (the three agent pumps · input writer drain) fold
/// into that place's failure surface. Bus command execution is not contained (ADR-0293). The hook ends things before unwinding, so
/// tokio does not contain a task panic in that task.
///
/// Even with no log place openable (`None`) the hook still ends things. An unwritable data folder stops startup (`ensure_data_dir_writable`),
/// so this case is: the folder is writable but both its `logs` and the `%TEMP%` fallback cannot be opened. Then the reason line goes only
/// to stdout (and the previous hook's stderr) — nowhere to remain for a shell-launched daemon (release has no console). No other fallback
/// (TRD S21-panic-policy §7).
// ADR-0292
fn init_logging_and_panic_hook(layout: &DataLayout) -> Option<PathBuf> {
    let log_file = logging::init_logging_with_file(&layout.logs_dir(), logging::LogKind::Daemon);
    engram_dashboard_base::panic::install_hook();
    log_file
}

// ── AgentManager wiring ───────────────────────────────

/// The daemon wiring the assembly carries as one lump — ties `AgentManager` with the very connection registry its status sink fans out to.
///
/// Why tie them (load-bearing): the manager carries `DaemonStatusSink` → `Arc<dyn FrameFanout>` inside it, so a manager made with
/// `build_daemon_wiring(A)` passed into `run_accept_loop(.., registry B)` compiles. Connections register in B while state · list · restore
/// notifications go to A and reach no client — an empty map is 0 iterations, with not even a failure log, and the frontend decides terminal by
/// list events (ADR-0005), so every agent looks alive forever. Lease/profile broadcasts vanish the same way.
/// A mismatched pair is representable at every place that takes both a parameter receiving the registry and a parameter carrying the
/// fanout, directly or transitively (`manager` → status sink; `handlers` → factory → `AgentConnections.fanout`). Enumerating paths always
/// missed one, so "it does not take the fanout type" is not a criterion. Today the rule catches the entry points outside the assembly
/// (`link::server::Server::new` · `AgentConnections::new` · `ConnectionCore::new`) and the `link::server` test harness; none inside the
/// assembly, which is why this struct exists. Hand-assembling it with someone else's registry is within one module, so the type cannot block it.
/// Those entry points are not fixed here: `Server::new` legitimately needs the registry and must not know how the factory was assembled.
/// The fix is slice 3's projection (`impl ConnRegistry { pub fn fanout(&self) -> Arc<dyn FrameFanout> }`), deferred by ADR-0130 — the
/// prescription for when it resumes, not planned work.
/// The usage service is the same pair: the service the `manager`'s status sink chain (`UsageObserveSink`) feeds and the one the connection
/// layer subscribes and ⟳s on must be one; otherwise observations pile up in one while subscribers get no sheet, quietly.
// ADR-0129
struct DaemonWiring {
    manager: Arc<AgentManager>,
    /// The plain terminals, beside `manager`; their list goes out to the same connections.
    // ADR-0603
    terminals: Arc<TerminalManager>,
    /// The map connections are registered in — the same as the map the status sink inside `manager` fans out to (`ConnRegistry` is an Arc inside).
    registry: ConnRegistry,
    /// The service the `manager`'s status sink chain feeds — the connection layer subscribes and ⟳s on the same one.
    usage: Arc<UsageService>,
    /// The peer-state subscriptions — the connection layer records them, `run()` plugs the approvals in as their source and as the
    ///   app route of the "ask the user" seam (ADR-0394).
    peer_state: Arc<peer_state::PeerStateHub>,
    /// Every phone link's admission: cut when a stop begins (the PC app's `StopDaemon`, or the server's own end); whoever changes the list of phones admits and cuts through the same book.
    // ADR-0552
    phones: phone::admission::AdmissionBook,
    /// Where the peer link hands over the phones' links it accepts; bound to the connection server as soon as that exists.
    phone_door: link::client::DoorSlot,
    /// The library service plugged in as `manager`'s launch-kit source — the same one answers the library commands
    /// ([`DaemonWiring::library_commands`]) — with `manager` plugged into it as its profile-edit port. `None` = the
    /// Noop kits (the test server). Production also reads it for the first-start step and the boot scan
    /// ([`build_daemon_wiring`]).
    // ADR-0311
    library: Option<Arc<LibraryService>>,
}

impl DaemonWiring {
    /// The fanout adapter the control route (`/control/agent`) uses to announce roster changes (ADR-0132).
    ///
    /// Made here from the struct's own two fields: taking fanout and manager out separately would make the mismatched pair above representable again.
    fn roster_broadcast(&self) -> Arc<dyn control::agent::RosterBroadcast> {
        Arc::new(connection_core::RosterFanout::new(
            Arc::new(self.registry.clone()),
            self.manager.clone(),
        ))
    }

    /// The library port of the command table — the service `manager` launches through, so the bus edits the library
    /// the launches read; with no service (the test server), [`control::commands::NoLibrary`].
    // ADR-0386
    fn library_commands(&self) -> Arc<dyn LibraryCommandHost> {
        match &self.library {
            Some(library) => library.clone(),
            None => Arc::new(control::commands::NoLibrary),
        }
    }
}

/// What the daemon asks again once its plugin modules have loaded (the module load's own thread runs it): what the
/// library answered while the built-in harnesses were loading named them unavailable. First every view is told to read again
/// at once (`library_changed`; what a view pulled during the load is pulled again), then — after the first scan, which may
/// itself have checked during the load — only the settings files whose verdict was answered while loading are re-read;
/// a re-read that changes one tells the views again through the library's own changed port. Nothing answered while
/// loading = no library walk at all.
// ADR-0441
fn after_plugin_load(library: Option<&LibraryService>, library_changed: &dyn Fn()) {
    library_changed();
    let Some(library) = library else {
        return;
    };
    if let Err(why) = library.first_scan_join() {
        tracing::warn!(
            "settings recheck after plugin load skipped; first library scan failed: {}",
            engram_dashboard_agent::launch::escape_controls(&why)
        );
        return;
    }
    let rechecked = library.recheck_settings_answered_while_loading();
    tracing::debug!(rechecked, "settings recheck after plugin load done");
}

/// What an ACP chat launch reads from the daemon: the runtime store's port and the MCP attach watch (the control registry).
// ADR-0475
struct AcpPorts {
    runtime: Arc<dyn AdapterRuntime>,
    attach: Arc<dyn McpAttachWatch>,
}

impl AcpPorts {
    /// An assembly with no runtime store: every adapter is unavailable ("prefetch off"); `control` is its registry.
    #[cfg(any(test, feature = "test-support"))]
    fn storeless(control: Arc<control::registry::ControlRegistry>) -> AcpPorts {
        AcpPorts {
            runtime: runtime_wiring::DaemonRuntime::without_store(
                engram_dashboard_agent::runtime::store::PREFETCH_OFF,
            ),
            attach: control,
        }
    }
}

fn build_daemon_wiring(
    layout: &DataLayout,
    harnesses: Arc<dyn HarnessLookup>,
    control: Arc<dyn engram_dashboard_agent::types::ControlChannel>,
    acp: AcpPorts,
    flush_tx: tokio::sync::mpsc::UnboundedSender<messaging_host::FlushMsg>,
    idle_coalescer: Arc<messaging_host::IdleCoalescer>,
    directory: link::peer::directory::DirectoryBell,
) -> DaemonWiring {
    let state_dir = layout.daemon_state_dir();
    let profile_store = Arc::new(DirectoryRingingStore {
        inner: FileProfileStore::new(state_dir.clone()),
        bell: directory.clone(),
    });
    let scratch_root = layout.usage_probe_dir();
    // The safety of this sweep depends on timing: after taking the instance lock (no other daemon can be querying in the folder) and before any
    //   scheduler or query starts. Moved before the lock or after [`build_usage_service`], it could delete a live query's folder.
    engram_dashboard_agent::usage::sweep_stale_scratch(&scratch_root);
    // The launch folders left by an earlier daemon go on the same timing: after the instance lock, and before the
    //   library service is plugged in below (boot restore is off, so nothing launches before). Plugged first, a launch
    //   could have its fresh folder removed.
    let launch_root = layout.launch_dir();
    engram_dashboard_asset_library::launch::sweep_launch_dir(&launch_root);
    // ADR-0515: the built-in copy is synced before the service is made, which reads the copy as this sync left it. The
    //   sync never blocks the start (ADR-0361 decision 2).
    let builtin_copy = layout.builtin_copy_dir();
    let shipped = data_dir::find_builtin_dir();
    let shipped_digests = engram_dashboard_asset_library::defaults::sync(
        shipped.as_deref(),
        &builtin_copy,
        &state_dir,
    );
    let start = LibraryStart {
        config: engram_dashboard_asset_library::config::load(&state_dir),
        shipped_digests,
        default_root: layout.default_library_root(),
        daemon_id: identity::load_or_create(&state_dir),
        root_generation_base: root_generation_base(),
    };
    let wiring = build_daemon_wiring_with_store(
        profile_store,
        Arc::new(FileTerminalStore::new(state_dir)),
        UsageInputs {
            probes: harnesses::usage_probes(&harnesses),
            spawner: Arc::new(OsProbeSpawner),
            threads: Arc::new(OsProbeThreads),
            scratch_root,
        },
        Some(LaunchInputs {
            launch_root,
            builtin_dir: Some(builtin_copy),
            shipped_dir: shipped,
            start,
        }),
        harnesses,
        control,
        acp,
        flush_tx,
        idle_coalescer,
        directory,
    );
    // After the service is built and before `run()` sets the command table, so no command meets a first start
    //   halfway; production only — the test server builds no service. The step logs its own failure or unsaved root.
    //   Then the boot scan starts on every start, whatever the first start answered, and is never waited for: the
    //   daemon does not walk the library before it is reachable (catalog readers wait for the walk at the entrance).
    // ADR-0375
    // ADR-0381
    // ADR-0382
    if let Some(library) = &wiring.library {
        let outcome = library.first_start();
        tracing::debug!(?outcome, "library first start");
        library.start_boot_scan();
    }
    wiring
}

/// What the launch kits take from outside the assembly — production passes it ([`build_daemon_wiring`]); the test
/// server passes none and keeps the Noop kits.
struct LaunchInputs {
    /// The volatile launch folder (`DataLayout::launch_dir`).
    launch_root: PathBuf,
    /// The built-in copy folder (`DataLayout::builtin_copy_dir`); `None` = there is none.
    builtin_dir: Option<PathBuf>,
    /// The shipped originals (`data_dir::find_builtin_dir`); `None` = none known.
    shipped_dir: Option<PathBuf>,
    start: LibraryStart,
}

/// The mount setting, the shipped digests, the default place, the identity and the root generation base a library service
/// starts with ([`LibraryValues::config`] · [`LibraryValues::shipped_digests`] · [`LibraryValues::default_root`] ·
/// [`LibraryValues::daemon_id`] · [`LibraryValues::root_generation_base`]).
pub struct LibraryStart {
    /// `asset_library::config::load` over the daemon state folder — read before the service is built.
    pub config: LibraryConfig,
    /// What `asset_library::defaults::sync` answered over the same state folder — the shipped files' digests; `None` =
    /// not known (no shipped folder, or it could not be read).
    pub shipped_digests: Option<ShippedDigests>,
    /// `DataLayout::default_library_root`.
    pub default_root: PathBuf,
    /// `identity::load_or_create`.
    pub daemon_id: String,
    /// [`root_generation_base`], drawn once per run.
    pub root_generation_base: u64,
}

/// The home folder and environment a library service reads the native skill roots through
/// ([`LibraryValues::home`] · [`LibraryValues::env`]).
pub struct LibraryHost {
    pub home: Option<PathBuf>,
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
}

impl LibraryHost {
    /// The daemon process's own home folder and environment — what production launches read.
    pub fn process() -> Self {
        LibraryHost {
            home: engram_dashboard_platform::env::home_dir(),
            env: Arc::new(|name| std::env::var(name).ok()),
        }
    }
}

/// The library service the daemon launches through, over the production folder waits. `builtin_dir` = the built-in
/// mount's folder (`None` = there is none), `shipped_dir` = the shipped originals it is copied from, never a mount
/// (`None` = none known), `launch_root` = the volatile launch folder, `start` = the root setting read
/// from `library.json` and the daemon identity. Building it does no disk work; the first-start
/// step is the caller's ([`build_daemon_wiring`]). The one builder for production wiring and the harness bin
/// `roundtrip-smoke`, so the two cannot drift.
// ADR-0311
// ADR-0360
// ADR-0368
// ADR-0370
// ADR-0375
pub fn build_library_service(
    registry: Arc<ProfileRegistry>,
    builtin_dir: Option<PathBuf>,
    shipped_dir: Option<PathBuf>,
    launch_root: PathBuf,
    host: LibraryHost,
    start: LibraryStart,
    harnesses: Arc<dyn HarnessLookup>,
) -> LibraryService {
    LibraryService::new(
        LibraryValues {
            registry,
            // ADR-0441: the library asks the same harness registry as the manager.
            backends: Arc::new(AgentBackends::new(harnesses)),
            config: start.config,
            default_root: start.default_root,
            daemon_id: start.daemon_id,
            root_generation_base: start.root_generation_base,
            builtin_dir,
            shipped_dir,
            shipped_digests: start.shipped_digests,
            launch_root,
            home: host.home,
            env: host.env,
        },
        Arc::new(FsStore),
        BoundedIo::new(
            IO_LIMIT,
            LaunchWaits::LAUNCH,
            LIST_CAP,
            Arc::new(StdFolderOps),
            Arc::new(ThreadSpawn),
        ),
    )
}

/// Rings the peer directory's bell on every save of the profile list — the one point every roster-composition change (create, delete,
///   rename) passes, from the command path and the shell's profile messages alike.
// ADR-0391
struct DirectoryRingingStore {
    inner: FileProfileStore,
    bell: link::peer::directory::DirectoryBell,
}

impl ProfileStore for DirectoryRingingStore {
    fn save(
        &self,
        stored: &engram_dashboard_agent::profile::StoredProfiles,
    ) -> Result<(), engram_dashboard_agent::profile::StoreError> {
        let saved = self.inner.save(stored);
        self.bell.ring();
        saved
    }

    fn load(&self) -> engram_dashboard_agent::profile::StoredProfiles {
        self.inner.load()
    }

    fn status(&self) -> engram_dashboard_agent::profile::StoreStatus {
        self.inner.status()
    }

    // ADR-0485: without this the registry treats the kept agents as absent and clears the links that point at them.
    fn kept_agents(&self) -> Vec<engram_dashboard_agent::profile::KeptAgent> {
        self.inner.kept_agents()
    }
}

/// The terminal store as the daemon starts from it: ★an id is an agent's or a terminal's★ (`connection_core` `StreamOwners`), so a stored
/// terminal under an agent's id is not taken up — the agent would lose its output and its input to it. Only a file somebody edited has one.
// ADR-0603
struct WithoutAgentsIds {
    inner: Arc<dyn TerminalStore>,
    agents: std::collections::HashSet<AgentId>,
}

impl TerminalStore for WithoutAgentsIds {
    fn save(&self, terminals: &[StoredTerminal]) -> Result<(), StoreError> {
        self.inner.save(terminals)
    }

    fn load(&self) -> Vec<StoredTerminal> {
        let mut stored = self.inner.load();
        stored.retain(|terminal| {
            let taken = self.agents.contains(&terminal.id.0);
            if taken {
                tracing::warn!(terminal = %terminal.id, "stored terminal dropped: an agent has its id");
            }
            !taken
        });
        stored
    }

    fn status(&self) -> StoreStatus {
        self.inner.status()
    }
}

/// The parts the usage service receives from outside the assembly — production has the real ones ([`build_daemon_wiring`]), the test server 0 probers.
struct UsageInputs {
    probes: Vec<Arc<dyn UsageProbe>>,
    spawner: Arc<dyn ProbeSpawner>,
    threads: Arc<dyn ProbeThreads>,
    scratch_root: PathBuf,
}

/// The store-injecting form of build_daemon_wiring — tests slot in an in-memory store to isolate from disk/Embedded.
fn build_daemon_wiring_with_store(
    store: Arc<dyn ProfileStore>,
    terminal_store: Arc<dyn TerminalStore>,
    usage_inputs: UsageInputs,
    launch_inputs: Option<LaunchInputs>,
    harnesses: Arc<dyn HarnessLookup>,
    control: Arc<dyn engram_dashboard_agent::types::ControlChannel>,
    acp: AcpPorts,
    flush_tx: tokio::sync::mpsc::UnboundedSender<messaging_host::FlushMsg>,
    idle_coalescer: Arc<messaging_host::IdleCoalescer>,
    directory: link::peer::directory::DirectoryBell,
) -> DaemonWiring {
    // ADR-0129: the only place in the production assembly that makes the connection registry and its fanout face — a concrete `ConnRegistry`
    //   used to make a pair mismatch impossible by type, so creation is gathered in one place to keep that guarantee (ADR-0129 decision 3).
    let registry = ConnRegistry::new();
    let fanout: Arc<dyn FrameFanout> = Arc::new(registry.clone());
    let usage = build_usage_service(usage_inputs);
    let status_sink = Arc::new(
        status_chain(fanout, usage.clone(), flush_tx, idle_coalescer).with_directory(directory),
    );
    let profiles = Arc::new(ProfileRegistry::new(store));

    let profiles_cb = profiles.clone();
    let tracker = Arc::new(SessionTracker::new(
        TrackerConfig::default(),
        Arc::new(move |agent_id, new_sid| {
            // `None` in the incarnation marker place — this observer (`SessionTracker`) does not carry that axis.
            profiles_cb.observe_session_id(agent_id, None, new_sid);
        }),
    ));
    tracker.start();

    // ADR-0441: one harness registry for the manager's activations and the library's settings answers.
    // ADR-0475: an ACP chat launch asks the runtime store for its adapter and the control registry for its MCP binding.
    let manager = AgentManager::new_with_control(status_sink, profiles.clone(), tracker, control)
        .with_harnesses(harnesses.clone())
        .with_runtime(acp.runtime)
        .with_attach_watch(acp.attach);
    let (manager, library) = match launch_inputs {
        Some(inputs) => {
            let library = Arc::new(build_library_service(
                profiles,
                inputs.builtin_dir,
                inputs.shipped_dir,
                inputs.launch_root,
                LibraryHost::process(),
                inputs.start,
                harnesses,
            ));
            let manager = manager.with_launch_ports(LaunchPorts {
                kits: library.clone(),
                fs: Arc::new(StdLaunchFs),
            });
            (manager, Some(library))
        }
        None => (manager, None),
    };
    let manager = Arc::new(manager);
    let terminals = Arc::new(TerminalManager::new(
        Arc::new(WithoutAgentsIds {
            inner: terminal_store,
            agents: manager.agent_snapshots().iter().map(|a| a.id).collect(),
        }),
        Arc::new(connection_core::TerminalListFanout(Arc::new(
            registry.clone(),
        ))),
    ));
    // ADR-0475: the `agent-preparing` thread holds the shared manager weakly, so it starts once the manager is wrapped — until it
    //   runs, a chat launch whose runtime adapter is not usable yet fails at once instead of waiting.
    manager.start_preparing();
    // ADR-0380: the manager goes into the service as its profile-edit port right here, before any command table can
    //   reach the service; weak, as the manager already holds the service as its launch-kit source.
    if let Some(library) = &library {
        let port: Weak<AgentManager> = Arc::downgrade(&manager);
        library.plug_profile_edit(port);
        // ADR-0426: the library's changed signal goes out through the same registry the connections register in
        //   (ADR-0129 — one pair).
        library.plug_changed(connection_core::library_changed_port(Arc::new(
            registry.clone(),
        )));
    }
    DaemonWiring {
        manager,
        terminals,
        registry,
        usage,
        peer_state: peer_state::PeerStateHub::new(),
        phones: phone::admission::AdmissionBook::new(),
        phone_door: link::client::DoorSlot::default(),
        library,
    }
}

/// Sets up the usage service and launches the scheduler thread.
///
/// The daemon starts even if the scheduler cannot launch: requests (⟳) · pickup · subscription replacement keep running; only time-driven work
/// (automatic queries · deadline emits) stops. The thread holds the service weakly and ends when it is dropped — ownership is carried by the
/// `manager`'s status sink chain and the connection layer.
fn build_usage_service(inputs: UsageInputs) -> Arc<UsageService> {
    let UsageInputs {
        probes,
        spawner,
        threads,
        scratch_root,
    } = inputs;
    let (usage, wakes) = UsageService::new(UsageParts {
        probes,
        spawner,
        scratch_root,
        threads,
        clock: Arc::new(OsUsageClock::new()),
        encoder: Arc::new(agent_conn::UsageEventEncoder),
    });
    match usage_service::schedule::spawn_scheduler(&usage, wakes) {
        Ok(_) => tracing::info!(thread = "usage-scheduler", "usage scheduler thread started"),
        Err(e) => tracing::warn!(
            error = %e,
            "could not launch the usage scheduler thread — running without automatic queries and deadline emits"
        ),
    }
    usage
}

/// The production status sink chain — `MessagingFlushSink(UsageObserveSink(DaemonStatusSink))`.
/// ★Each decorator must forward every `StatusSink` callback★ — most have a default no-op body (agent `types.rs` `StatusSink`), so a new
///   callback a decorator does not override is silently swallowed for the rest of the chain.
fn status_chain(
    fanout: Arc<dyn FrameFanout>,
    usage: Arc<UsageService>,
    flush_tx: tokio::sync::mpsc::UnboundedSender<messaging_host::FlushMsg>,
    idle_coalescer: Arc<messaging_host::IdleCoalescer>,
) -> messaging_host::MessagingFlushSink {
    messaging_host::MessagingFlushSink::new(
        UsageObserveSink::new(Box::new(DaemonStatusSink::new(fanout)), usage),
        flush_tx,
        idle_coalescer,
    )
}

// ── accept loop (shared by main + tests) ──────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
async fn run_accept_loop(
    listening: Listening,
    wiring: DaemonWiring,
    multiview: MultiViewState,
    control_registry: Arc<control::registry::ControlRegistry>,
    messaging_slot: Arc<control::mcp_server::MessagingSlot>,
    // Command bus (ADR-0155/0156/0160) — the one copy binding the roster · seat table · stage-1 table. Not made here because the two control
    //   plane routes (discovery · call) use the same copy (`control::mcp_server::start_mcp_server_with_help`); separate copies would silently
    //   hide client-registered names from discovery and give relay another seat table.
    bus: command_delivery::CommandBus,
    // Expiry reaper — takes the one launched where the bus was made and stops it here (`CommandBus::new` produces it as a pair).
    sweeper: command_delivery::BusSweeper,
    expected_token: Arc<String>,
    shutdown_tx: watch::Sender<bool>,
    mut shutdown_rx: watch::Receiver<bool>,
    enable_ctrl_c: bool,
    keepalive: KeepaliveConfig,
    // The accept-time account check of the shell link (ADR-0395).
    gate: account_gate::AccountGate,
) {
    // The fanout port is pulled from the very value the accept branch below registers, so "broadcast target ≠ registration target" cannot be
    //   written inside this function (ADR-0129); remaining representable places and the rule are in the `DaemonWiring` comment.
    let DaemonWiring {
        manager,
        terminals,
        registry,
        usage,
        peer_state,
        phones,
        phone_door,
        library: _,
    } = wiring;
    let fanout: Arc<dyn FrameFanout> = Arc::new(registry.clone());
    let stopping = terminals.clone();
    let handlers: Arc<dyn crate::conn_port::ConnectionHandlerFactory> =
        Arc::new(agent_conn::AgentConnections::new(
            manager,
            terminals,
            multiview,
            fanout,
            control_registry,
            messaging_slot,
            bus.roster().clone(),
            bus.deliveries().clone(),
            Arc::clone(bus.locals()),
            usage,
            peer_state,
            shutdown_tx,
            phones.clone(),
        ));
    let server = link::server::Server::new(
        listening.clock(),
        registry,
        handlers,
        &expected_token,
        PROTOCOL_VERSION,
        keepalive,
        gate,
        phones,
    );
    // From here on a phone's link is served; until now the accept gate closed it with "going away".
    phone_door.bind(server.clone());

    let stop = async move {
        loop {
            tokio::select! {
                // StopDaemon command received — exit when the watch changes to true.
                res = shutdown_rx.changed() => {
                    match res {
                        Ok(()) if *shutdown_rx.borrow() => {
                            tracing::info!("shutdown signal (watch=true) received — leaving the accept loop");
                            break;
                        }
                        Ok(()) => {} // a change to false is ignored (does not happen now)
                        Err(_) => break, // all senders dropped — exit
                    }
                }
                _ = tokio::signal::ctrl_c(), if enable_ctrl_c => {
                    tracing::info!("Ctrl-C received — leaving the accept loop");
                    break;
                }
            }
        }
        // ADR-0603: whatever ended the loop - the links are still to be flushed, and the programs are ended long after that.
        stopping.begin_stop();
    };
    // Returns after every connection was closed with its queue flushed (the stop `Ack` · a last `Error`), or the flush deadline passed. The
    //   process ends soon after `run()` returns, so without this wait those frames could die with it (TRD trd-3 §3-0 ④).
    server.run(listening, stop).await;

    // ── command round trip cleanup (ADR-0154) ───────────────────────────────────────────────────
    // ★Waiting for the sweeper is what bounds the shutdown★: on its way out it answers every remaining seat
    //   (`CommandDeliveries::drain`) and those answers free the delivery tasks **at once**. Without the wait the seats
    //   and tasks live on after "stopped" is logged, until each seat's own deadline (7 s ordinary, up to
    //   `command_delivery::LAUNCH_RELAY_SEAT` for a launch — ADR-0360).
    // It comes here once regardless of the exit reason — three exit branches (StopDaemon · Ctrl-C · sender gone), and Ctrl-C does not touch the daemon shutdown watch.
    sweeper.stop().await;
}

// ── main body (production) ──────────────────────────────────────────────────────────────

/// The daemon body. `Err(code)` makes the caller (main) exit with that code; a normal exit (including already running) is Ok.
pub async fn run() -> Result<(), i32> {
    // 0) data_dir resolution comes before logging because the file log lives in that folder. It is pure (env lookup + path assembly), so no
    //    lines are lost; reversing it would send the startup failures of 1)~2) to stdout only, which goes nowhere in release.
    let layout = DataLayout::resolve();
    let data_dir = layout.root().to_path_buf();

    // 0.1) file log → panic hook.
    //    Masking is not included: init_logging does not hide keys; mask_secrets is only a helper and the caller applies it
    //    (docs/conventions/logging-conventions.md).
    // ADR-0292
    let log_file = init_logging_and_panic_hook(&layout);
    runtime_wiring::keep_fixture_marker();
    data_dir::keep_release_marker();
    // ADR-0516: which runtime rules this daemon runs under — release anchors and bundled built-ins, or checkout downloads.
    if data_dir::RELEASE_BUILD {
        tracing::info!("runtime: release build");
    } else {
        tracing::info!("runtime: checkout build");
    }

    // 1) data_dir creation + writability check.
    //    No fallback (ADR-0134 decision 4): an unwritable folder stops here; flowing elsewhere would give "I deleted the folder but the roster is alive".
    //    This line is all that remains of this failure: the file log is blocked in the same folder too, so the sink that fell back under `%TEMP%`
    //    receives it (base `logging` header). If even that fails, the owner is the client's pre-spawn check (ADR-0135) — the daemon has no screen.
    if let Err(e) = ensure_data_dir_writable(&data_dir) {
        // e already holds the folder path and the remedy (`data_dir::DataDirUnwritable`).
        tracing::error!(
            "cannot start the daemon because the data folder could not be prepared: {e}"
        );
        return Err(1);
    }
    if let Err(e) = layout.ensure_daemon_dirs() {
        tracing::error!(
            data_dir = %data_dir.display(),
            "cannot start because the daemon folders (daemon/state · daemon/run) could not be created: {e}"
        );
        return Err(1);
    }
    // ADR-0134 §Impact: the lock has no name, so this is the only means for a person to check which folder was taken.
    tracing::info!(
        data_dir = %data_dir.display(),
        log_file = ?log_file,
        "data folder decided"
    );

    // 2) Single instance guard = holding that data folder's connection file (`daemon\run\daemon.json`) (ADR-0135 decision 1 — the locked file
    //    and the file clients read are the same; the scope is the folder).
    //    The handle obtained here writes the connection info in 8) — acquire → write is the invariant. Released on Drop = singleness ends.
    //    Do not lump the three branches: duplicate (normal yield) · third-party obstruction · system error ask the user for different things.
    // ADR-0264
    // ADR-0487: the guard lasts for run()'s life, not the process's — a create still in `spawn_blocking` when run() returns can write the
    //   roster after the guard is released (known gap, T-98).
    use crate::instance::{AcquireError, Acquired};
    let daemon_path = layout.daemon_file();
    let mut guard = match crate::instance::acquire(&daemon_path) {
        Ok(Acquired::Held(g)) => g,
        Ok(Acquired::AlreadyRunning { pid }) => {
            // Which folder was held is the reason this line exists — without it "why does it not start" cannot be traced.
            tracing::info!(
                data_dir = %data_dir.display(),
                owner_pid = pid,
                "a daemon for this data folder is already running — exiting"
            );
            return Ok(());
        }
        // Do not conclude "not a duplicate daemon": if the first daemon got the lock and has not published yet (until 8), the diagnostic read sees an empty file and comes here.
        Err(e @ AcquireError::FileBusy { .. }) => {
            tracing::error!(
                lock_file = %daemon_path.display(),
                "cannot start because another program, or another daemon that has not published yet, holds {DAEMON_FILE} (check antivirus · indexers · backup): {e}"
            );
            return Err(1);
        }
        // A restart does not clear this state, so the wording must differ: FileBusy is "clears if you wait", this is "fix the permissions or extract elsewhere".
        Err(e @ AcquireError::AccessDenied { .. }) => {
            tracing::error!(
                lock_file = %daemon_path.display(),
                "cannot start because {DAEMON_FILE} cannot be written: {e}"
            );
            return Err(1);
        }
        Err(e) => {
            tracing::error!(
                lock_file = %daemon_path.display(),
                "failed to acquire the single instance guard: {e}"
            );
            return Err(1);
        }
    };

    // 2.5) Diagnostic log before overwriting the existing contents.
    //
    // PID liveness is no longer a veto (ADR-0134 decision 3): reaching here means we already hold this folder's file, proving no other daemon owns
    //   it. A PID check on top would make the daemon permanently unable to start when an unrelated process reused the old PID. Holding is
    //   the authority — do not revert.
    if let Some(prev) = crate::portfile::read(&daemon_path) {
        tracing::info!(
            pid = prev.pid,
            stale = crate::portfile::is_stale(&prev),
            "overwriting the existing daemon.json (the folder lock is ours)"
        );
    }

    // 2.6) The OS account this daemon runs under — names the token file, goes into daemon.json as the owner hint, and is what the two
    //   listeners compare a client's account with (ADR-0395). Without it none of those can be done, so the start is refused.
    let own_account = match engram_dashboard_platform::account::current_account_id() {
        Ok(account) => account,
        Err(e) => {
            tracing::error!(
                "cannot start because this process's OS account could not be read: {e}"
            );
            return Err(1);
        }
    };

    // 3) bind → get the actual port.
    let listening = match Listening::bind_loopback() {
        Ok(l) => l,
        Err(e) => {
            tracing::error!("WS listener bind failed: {e}");
            return Err(1);
        }
    };
    let port = listening.port();

    // 4) Generate the WS auth token.
    let token = match generate_token() {
        Ok(t) => t,
        Err(e) => {
            tracing::error!("token generation failed: {e}");
            return Err(1);
        }
    };
    // 4.1) Replace this account's token file — under the held lock (only the guard can) and before daemon.json is published in 8), so a
    //   reader that takes the record first never pairs it with an older token. A failure refuses the start: an undeletable previous file
    //   (another account's) or a file that cannot be made owner-only (a volume without file ACLs — ADR-0399).
    // ADR-0395
    let token_path = layout.token_file(&own_account);
    if let Err(e) = guard.write_token_file(&token_path, &token) {
        tracing::error!(
            path = %token_path.display(),
            "cannot start because the shell-token file could not be written owner-only: {e}"
        );
        return Err(1);
    }

    // ADR-0086: control channel token registry — a different concern from the shell token in 4) (no mixing — ADR-0086 §Context).
    let control_registry = Arc::new(control::registry::ControlRegistry::new());

    // 5b) Multi-viewer negotiation state — shared by all connections.
    let multiview = MultiViewState::new();

    // 5b.5) Boot sweep (FIX 5). Must come before the MCP server and provision start: `control_registry` was just made empty, so every existing
    //   mcp-config now is a dead credential.
    let mcp_dir = control::mcp_config::McpDir::new(layout.mcp_config_dir());
    control::mcp_config::sweep_stale_configs(&mcp_dir);

    // 5c) Start the control channel MCP server.
    //     Fail-closed (FIX 1): a bind/start failure is fatal — keeping the daemon up with NoopControlChannel (the old behavior) would fake health
    //     without a control channel. It drops the made resources (WS listener · control_registry) and aborts startup with Err(1); agent
    //     orchestration is the foundation of §5 LLM-first control. Must come before any agent spawn.
    let manager_slot = Arc::new(control::mcp_server::ManagerSlot::new());
    let messaging_slot = Arc::new(control::mcp_server::MessagingSlot::new());
    let roster_broadcast_slot = Arc::new(control::mcp_server::RosterBroadcastSlot::new());
    let command_table_slot = Arc::new(control::mcp_server::CommandTableSlot::new());
    // Command bus (ADR-0155/0156/0160) — one copy of roster · seat table · stage-1 table. It comes before the MCP server: the two control routes
    //   use it (discovery the roster half, call the delivery machine). The same copy goes into the accept loop below — different copies would
    //   hide client-registered names from discovery only or keep the two entrances from seeing each other's round trips, with no runtime signal.
    // The stage-1 table goes in as a slot, not a value: the table is created after the manager assembly (stage 6), so it is empty now; capturing
    //   the value would freeze that empty table as "not my command" for the process lifetime, and `agent.*` would come back as unknown commands
    //   (that property of `command_delivery::LocalCommands`).
    // The reaper comes out paired with the bus: launched separately, an assembly deferring it to the accept loop becomes representable and control
    //   route calls in between hang with no eye on the deadline (`CommandBus::new`). The accept loop below stops it.
    let (command_bus, command_sweeper) = command_delivery::CommandBus::new(
        command_roster::CommandRoster::new(),
        command_delivery::CommandDeliveries::new(),
        Arc::new(control::commands::DaemonLocalCommands::new(
            command_table_slot.clone(),
        )),
    );
    let (flush_tx, flush_rx) = tokio::sync::mpsc::unbounded_channel::<messaging_host::FlushMsg>();
    let idle_coalescer = Arc::new(messaging_host::IdleCoalescer::new());

    // The handle must live for the process lifetime (drop = server shutdown).
    let (control, mut mcp_server_handle): (
        Arc<dyn engram_dashboard_agent::types::ControlChannel>,
        Option<control::mcp_server::McpServerHandle>,
    ) = match control::mcp_server::start_mcp_server_gated(
        control_registry.clone(),
        manager_slot.clone(),
        messaging_slot.clone(),
        command_table_slot.clone(),
        command_bus.clone(),
        // ADR-0285: the help body source is anchored at the install location — it is built here so the server does not
        //   build it inside (a test passes a known body).
        control::help::HelpSource::from_install_root(),
        account_gate::AccountGate::os(&own_account),
    )
    .await
    {
        Ok(handle) => {
            let url = handle.url.clone();
            let send_exe = locate_send_exe();
            let channel = Arc::new(control::DaemonControlChannel::new(
                control_registry.clone(),
                url,
                mcp_dir,
                send_exe,
            ));
            (channel, Some(handle))
        }
        Err(e) => {
            // This is all of the fail-closed cleanup — the connection registry does not exist yet (stage 6, `build_daemon_wiring`).
            // The record has not been written to daemon.json yet (stage 8), but the acquire in 2) already opened (existing) or created (new folder) the
            //   file; dropping the guard leaves the old daemon's record as is, or a 0-byte file in a new folder. Both are overwritten by the next startup
            //   (the reader sees 0 bytes as "not ready yet").
            tracing::error!(
                "MCP server startup failed — the daemon is not started without the control channel (fail-closed): {e}"
            );
            drop(listening);
            return Err(1);
        }
    };

    // 5d) Agent harness plugins: read the manifests only — fast, so it may come before the publish; the modules compile
    //   after the publish (8.5). ADR-0439
    let harness_registry = Arc::new(harnesses::scan_plugins(&layout));
    // ADR-0438: the secret rule must know the live bearers before any guest call — the module load (8.5) runs one, and so
    //   may the first library or launch question after the wiring below.
    harness_registry.set_live_bearers(Arc::new(harnesses::DaemonBearers::new(
        control_registry.clone(),
        token.clone(),
    )));
    // ADR-0441: the one registry the stack reaches harnesses through — the built-in plugin first, then the other plugins.
    let harness_port: Arc<dyn HarnessLookup> =
        Arc::new(harnesses::DaemonHarnesses(harness_registry.clone()));

    // 6) AgentManager wiring. The runtime port is given its store at 6.1: the store's pushes need the connection registry
    //   this wiring makes. The directory bell is rung by the profile store and the status chain whenever this PC's agent
    //   directory may have changed; the peer link's publisher (8.7) listens to it (ADR-0391).
    let runtime_port = runtime_wiring::DaemonRuntime::new();
    let directory_bell = link::peer::directory::DirectoryBell::new();
    let wiring = build_daemon_wiring(
        &layout,
        harness_port.clone(),
        control,
        AcpPorts {
            runtime: runtime_port.clone(),
            attach: control_registry.clone(),
        },
        flush_tx.clone(),
        idle_coalescer.clone(),
        directory_bell.clone(),
    );
    // ADR-0441: every harness state change tells every connection to read `harness.list` again — set before the modules
    //   start loading (8.5), so no change goes unannounced.
    harness_registry.on_change(connection_core::harnesses_changed_port(Arc::new(
        wiring.registry.clone(),
    )));
    // 6.1) The plugin runtime store (ADR-0469): started now — after the logging of 0.1), which its threads log through,
    //   and with its pushes plugged into every connection before anything is installed — and given its work after the
    //   publish (8.6). Starting it is cheap (one small file, two threads); the override folder is checked on its worker.
    let runtime = runtime_wiring::start_runtime(
        runtime_wiring::RuntimePaths::of(&layout),
        runtime_wiring::RuntimeBoot::production(&layout),
        &runtime_port,
        Arc::new(wiring.registry.clone()),
    );
    // `wiring` keeps holding the registry and hands it to the accept loop together — untying it would allow a mismatched pair (ADR-0129 `DaemonWiring`).
    let manager = wiring.manager.clone();
    let terminals = wiring.terminals.clone();
    manager_slot.set(manager.clone());
    // The wiring that lets attached clients see the roster the control route changed (ADR-0132). Without this line, `engram agent rename/new/move`
    //   succeeds yet the dashboard tree shows the old roster until an unrelated event (no error, no log).
    roster_broadcast_slot.set(wiring.roster_broadcast());
    // This table is the real entrance of control verbs (ADR-0155) — without it `/control/agent` is 503 on every request. It does not depend on
    //   the order relative to the fanout set above: the table holds the slot, read at notification time (`control::commands::make_daemon_table`).
    // The lease port is that `multiview` passed to the accept loop below (ADR-0231): `clone()` is a handle on the same shared state. A new
    //   `MultiViewState::new()` is wrong — an empty table would make bus · CLI cancels silently ignore the viewer's input lease.
    // The peer link (8.7) starts after this table, so the `peer.*` table reads it from `peer_slot` at call time; until it lands those
    //   commands answer that it is not running. Approvals own the "ask the user" seam (its dialog thread, and its app picker on this
    //   runtime); its app route is the connection layer's peer-state hub (any connection of the PC's app subscribed — ADR-0468), which then gets the
    //   approvals as its state source.
    // ADR-0394
    let peer_slot: Arc<std::sync::OnceLock<link::peer::runtime::PeerLink>> =
        Arc::new(std::sync::OnceLock::new());
    let peer_hub = wiring.peer_state.clone();
    let approvals = link::peer::approvals::Approvals::start(
        peer_slot.clone(),
        Arc::new(ask_user::OsDialogs),
        peer_hub.clone(),
        // ADR-0372: the dialogs speak the `ui.language` the shell last sent (`AgentCommand::SetUiLanguage`).
        control_registry.clone(),
        Arc::new(engram_dashboard_transport::SystemClock),
        &tokio::runtime::Handle::current(),
    );
    command_table_slot.set(Arc::new(
        control::commands::make_daemon_table(
            manager.clone(),
            roster_broadcast_slot.clone(),
            Arc::new(multiview.clone()),
            wiring.usage.clone(),
            wiring.library_commands(),
            harness_port.clone(),
            runtime.status_port(),
        )
        .with_terminals(terminals.clone())
        .with_peer(link::peer::commands::PeerCommands::new(approvals.clone())),
    ));
    // The app's view of the peer area: built from the same answer as `peer.list`, sent on every change of the requests here and of the
    //   peer link once it runs (8.7). Both tasks are aborted at shutdown.
    peer_hub.bind(Arc::new(link::peer::commands::AppPeerState::new(
        approvals.clone(),
    )));
    let peer_state_tasks = [
        tokio::spawn(peer_hub.clone().run()),
        tokio::spawn(peer_state::forward(peer_hub.clone(), approvals.changes())),
    ];

    // 6.4) idle gate assembly — turn observation is loaded directly by the core from the output pump, so nothing to wire here.
    let idle_notifier = Arc::new(messaging_host::ChannelIdleNotifier::new(
        flush_tx,
        idle_coalescer.clone(),
    ));
    let busy = Arc::new(messaging_host::busy_gate_for_manager(
        manager.clone(),
        idle_notifier.clone(),
    ));

    // 6.5) MessagingService assembly — with mail to and from other PCs: addresses resolve across the listed PCs (read from `peer_slot`
    //   at send time — before the link lands no PC is listed, so every address resolves locally and `name@pc` is `RECIPIENT_NOT_FOUND`), and the same adapter is the
    //   peer link's mail host (8.7).
    // ADR-0390
    let (messaging, peer_mail) = messaging_host::messaging_with_peers(
        manager.clone(),
        control_registry.clone(),
        busy.clone(),
        idle_notifier.clone(),
        peer_slot.clone(),
        approvals.clone(),
    );
    messaging_slot.set(messaging.clone());

    // 6.6) Maintenance sweep task (a long-lived tokio task for the daemon's lifetime).
    //    Period = 60s (internal choice): dense against the TTL (24h) so expiry is not delayed much, negligible load at a low message rate.
    //    An async task without `spawn_blocking`: neither sweep does a blocking write to child stdin (injection is the flush lane's job — messaging
    //    service/notices.rs `deliver_notice` comment), so abort takes effect at once.
    //    Coupling: the overdue decision's resolution is this period — ingress's `MIN_REPLY_BY_SECS` (1 minute) pairs with it; change both together.
    //    It is also the receiving side's overdue sweep for other PCs' requests, which the kernel's overdue grace counts as 60 s
    //    (`RECEIVER_SWEEP_PERIOD`, ADR-0404 d2) — keep them equal.
    const SWEEP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(60);
    let sweep_messaging = messaging.clone();
    let sweep_busy = busy.clone();
    let sweep_task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(SWEEP_INTERVAL);
        // Skip the immediate first tick (no parking right after boot).
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let now = std::time::Instant::now();
            // A panic in the tick body is outside the containment mark, so the panic hook of 0.1) ends the daemon (ADR-0292).
            sweep_messaging.sweep(now);
            sweep_busy.sweep_stale_busy(now);
        }
    });

    // 6.7) flush worker task (next to the sweep task — aborted on shutdown).
    let flush_worker = messaging_host::spawn_flush_worker(
        flush_rx,
        messaging_host::FlushWiring {
            messaging: messaging_slot.clone(),
            idle: idle_coalescer.clone(),
        },
    );

    // 7) Keep the token for auth comparison in an Arc.
    let expected_token = Arc::new(token);

    // 8) Write daemon.json — no token (it is in the token file of 4.1); the owner account is a hint only (ADR-0395).
    //   ★Everything before this publish counts against the shell's start wait★ (src-tauri `pc/daemon/start.rs` `START_TIMEOUT`) — put
    //   slow work after the publish or leave it unawaited.
    let start_time = engram_dashboard_platform::process::current_process_start_time().unwrap_or(0);
    let info = crate::portfile::DaemonInfo {
        pid: std::process::id(),
        // The address `Listening::bind_loopback` binds — the shell dials this.
        host: "127.0.0.1".to_string(),
        port,
        protocol_version: PROTOCOL_VERSION,
        start_time,
        owner_account: own_account.clone(),
    };
    // Write with the handle obtained in 2) (ADR-0135): a temp file + rename is refused because we hold the file with delete sharing closed, and
    //   writing before acquisition would mix two daemons' writes.
    if let Err(e) = guard.publish(&info) {
        tracing::error!("{DAEMON_FILE} write failed: {e}");
        return Err(1);
    }
    tracing::info!(
        port,
        pid = info.pid,
        protocol_version = PROTOCOL_VERSION,
        path = %daemon_path.display(),
        "daemon started — {DAEMON_FILE} written"
    );

    // 8.5) Compile the plugin modules off the start-up path, with wasmtime's cache in the data folder (ADR-0439), then ask
    //   again what the library answered while the built-in harnesses were loading ([`after_plugin_load`]).
    let loaded_library = wiring.library.clone();
    let library_changed = connection_core::library_changed_port(Arc::new(wiring.registry.clone()));
    harnesses::spawn_module_load(
        harness_registry.clone(),
        layout.wasm_cache_dir(),
        Box::new(move || after_plugin_load(loaded_library.as_deref(), &library_changed)),
    );

    // 8.6) The runtime store's work, after the publish (the rule of 8): one GC over the scan's keep set — it removes
    //   nothing unless the scan was complete and every lock was read (`HarnessRegistry::gc_blocker`) —, then install
    //   what the plugins demand. Both run on the store's worker; reading the plugins' locks is the only work here.
    // ADR-0469
    runtime.prefetch(runtime_wiring::RuntimeNeeds::of(&harness_registry));

    // Do not revive a periodic job that republishes a vanished file (ADR-0135 decision 4): the file cannot be deleted while we hold it, and an app
    //   silently rewriting a file the user just deleted is reported as a bug in every precedent.

    // 8.7) The peer link (daemon ↔ daemon): this account's identity and trusted list, loaded on the blocking pool; the endpoint comes up only
    //   while PCs or phones may link, a connection method is on and the identity allows it. A phone's link it accepts goes to the server of 11. Started on its own task so a slow load (disk, DPAPI) never holds up the accept loop;
    //   the started link lands in `peer_slot`. Its failure does not stop the daemon — this PC then has no links to other PCs and no phone can connect. The same task
    //   then keeps the approvals in step with the peer state (the questions it raises, request expiry) until shutdown aborts it.
    // ADR-0389
    let peer_start = {
        let slot = peer_slot.clone();
        let approvals = approvals.clone();
        let peer_hub = peer_hub.clone();
        let state_dir = layout.daemon_state_dir();
        let host = link::peer::runtime::Host {
            mail: peer_mail,
            bell: directory_bell,
        };
        let phones = link::client::Phones {
            admissions: wiring.phones.clone(),
            door: wiring.phone_door.clone(),
        };
        tokio::spawn(async move {
            match link::peer::runtime::PeerLink::start(
                state_dir,
                link::peer::runtime::LinkSettings::daemon(),
                Some(host),
                phones,
            )
            .await
            {
                Ok(peer_link) => {
                    let _ = slot.set(peer_link.clone());
                    // A shell that subscribed while the link was still loading saw "not started" — it gets the started state now (the
                    //   link's own change counter may have ticked before anyone listened).
                    peer_hub.nudge();
                    let changes = peer_link.changes();
                    tokio::join!(
                        link::peer::approvals::follow(peer_link, approvals),
                        peer_state::forward(peer_hub, changes),
                    );
                }
                Err(e) => tracing::error!(
                    "the peer link could not start — this PC runs without links to other PCs, and no phone can connect: {e}"
                ),
            }
        })
    };

    // 9) Automatic boot resume default OFF (2026-07-09, user decision): `mgr.restore_all()`, which revived every auto_restore=true profile at boot,
    //   is not called. The auto_restore field · reaper disposition · restore_all() implementation stay; event-driven restore of specific agents will
    //   call restore_all() from an explicit command in the future. `handle` is a no-op kept for the abort/await contract below.
    //   (This stopgap reverses the ADR-0016 "boot restore" default — record it in an ADR when designing the proper opt-in.)
    let restore_handle = tokio::task::spawn_blocking(|| {});

    // 10) Shutdown signal channel (watch); the StopDaemon command triggers shutdown through it.
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // 11) accept loop.
    tracing::info!("accept loop started (WS handling active)");
    run_accept_loop(
        listening,
        wiring,
        multiview,
        control_registry,
        messaging_slot.clone(),
        command_bus,
        command_sweeper,
        expected_token,
        shutdown_tx,
        shutdown_rx,
        true, // production: Ctrl-C graceful shutdown enabled
        KeepaliveConfig::default(),
        account_gate::AccountGate::os(&own_account),
    )
    .await;

    // 12) graceful shutdown.
    // ADR-0469: the runtime store is told to stop first, without waiting, so a stalled download winds down while the peer
    //   links and the agents are cleaned up; its bounded wait comes after the plugin host's shutdown below.
    runtime.cancel();
    // The peer links close next — they tell the other PCs this one is going away. A start still loading is
    //   aborted (its actor never spawned; the blocking load itself cannot be cancelled and finishes on its own — a hung load can delay
    //   process exit, which the shell's graceful window bounds); a started link stops within its own deadline (`PeerLink::stop`).
    peer_start.abort();
    let _ = peer_start.await;
    for task in peer_state_tasks {
        task.abort();
    }
    // No new answer or request gets through from here on. `Approvals::stop` waits at most 3 s for an answer being applied, then at most
    //   3 s for the dialog thread to end (`AskUser::stop`) — about 6 s in the worst case; the wait runs off the async workers.
    {
        let approvals = approvals.clone();
        if let Err(e) = tokio::task::spawn_blocking(move || approvals.stop()).await {
            tracing::warn!("stopping the approval dialogs failed: {e}");
        }
    }
    if let Some(peer_link) = peer_slot.get() {
        peer_link.stop().await;
    }
    restore_handle.abort();
    let _ = restore_handle.await;

    // No remaining expiry processing: parking is in-memory, so process exit = state gone (spec §0 "no persistence"); the sweep does no blocking
    //    writes (6.6), so abort takes effect at once — unlike the flush worker.
    sweep_task.abort();
    let _ = sweep_task.await;

    // Shutdown order (BLOCK): the end of every program comes before ending the flush worker. A live child that does not drain stdin keeps the
    //   flush's blocking write uncut by abort, so the reverse order would hang shutdown forever (`FlushWorkerHandles::shutdown`).
    connection_core::end_all_programs(manager.clone(), terminals).await;

    flush_worker.shutdown().await;
    // Queued plugin calls answer Stopped; a running call finishes; plugin threads end by themselves (nobody joins them).
    harness_registry.shutdown();
    // ADR-0469: a download or an npm install in progress stops at its next cancel check (asked at the start of 12); at
    //   most `STOP_WAIT` is waited for it here, and the store's threads never hold the process exit.
    runtime.stop().await;

    // ADR-0086: graceful shutdown of the control channel MCP server (after agent cleanup — remaining sessions are cleaned up with it).
    if let Some(handle) = mcp_server_handle.take() {
        handle.shutdown().await;
        tracing::info!("MCP server shutdown complete");
    }

    // daemon.json is left behind; the next daemon overwrites it in place at boot (`InstanceGuard::publish`).
    tracing::info!("daemon shutdown complete");
    Ok(())
}

// ── test server startup helpers ───────────────────────────────────────────────────────
// Every item in this section is behind the `test-support` feature (not shipped in production builds) — new items get the same cfg, or
//   unused-code warnings appear without the feature and test scaffolding leaks as public API.
// ADR-0286

/// The handle of a test server launched in-process. Tests must call `shutdown().await` at the end — drop only ends the accept loop and
/// does not clean up children (zombie PTYs).
///
/// The single instance guard · daemon.json are intentionally omitted (real-process-only); that path is verified with a real .exe by the
/// #[ignore]/harness of `tests/ws_e2e.rs`.
///
/// Exists only with the `test-support` feature — tests of other packages turn it on in their daemon dev dependency.
#[cfg(feature = "test-support")]
pub struct TestServerHandle {
    pub port: u16,
    pub token: String,
    pub manager: Arc<AgentManager>,
    pub terminals: Arc<TerminalManager>,
    accept_handle: tokio::task::JoinHandle<()>,
    shutdown_tx: watch::Sender<bool>,
    flush_worker: messaging_host::FlushWorkerHandles,
}

#[cfg(feature = "test-support")]
impl TestServerHandle {
    /// Brings the server down gracefully. The order end every program → end the flush worker is load-bearing (basis = the run() shutdown
    /// comment); it waits synchronously through shutdown_all to prevent zombie PTYs.
    pub async fn shutdown(self) {
        self.terminals.begin_stop();
        let _ = self.shutdown_tx.send(true);
        let _ = self.accept_handle.await;
        connection_core::end_all_programs(self.manager.clone(), self.terminals.clone()).await;
        self.flush_worker.shutdown().await;
    }

    /// Whether the daemon's shutdown trigger has fired — by a `StopDaemon` or by [`Self::shutdown`].
    pub fn shutdown_signalled(&self) -> bool {
        *self.shutdown_tx.borrow()
    }
}

#[cfg(all(feature = "test-support", feature = "test-harness"))]
pub async fn start_test_server() -> std::io::Result<TestServerHandle> {
    let store: Arc<dyn ProfileStore> = Arc::new(MemProfileStore::default());
    start_test_server_with_store(store).await
}

/// The keepalive-injecting form — keepalive (half-open detection) tests slot in short ping/idle values (production defaults would take tens of seconds).
#[cfg(all(feature = "test-support", feature = "test-harness"))]
pub async fn start_test_server_with_keepalive(
    keepalive: KeepaliveConfig,
) -> std::io::Result<TestServerHandle> {
    let store: Arc<dyn ProfileStore> = Arc::new(MemProfileStore::default());
    start_test_server_inner(
        store,
        Arc::new(NoKeptTerminals),
        keepalive,
        Arc::new(TestServerHarnesses),
    )
    .await
}

/// The harness-port-injecting form — a test whose agent needs a harness of its own (a chat launch over ACP) slots it in.
#[cfg(feature = "test-support")]
pub async fn start_test_server_with_harnesses(
    harnesses: Arc<dyn engram_dashboard_agent::harness_lookup::HarnessLookup>,
) -> std::io::Result<TestServerHandle> {
    let store: Arc<dyn ProfileStore> = Arc::new(MemProfileStore::default());
    start_test_server_inner(
        store,
        Arc::new(NoKeptTerminals),
        KeepaliveConfig::default(),
        harnesses,
    )
    .await
}

/// The store-injecting form — restore · persist tests slot in the store directly.
#[cfg(all(feature = "test-support", feature = "test-harness"))]
pub async fn start_test_server_with_store(
    store: Arc<dyn ProfileStore>,
) -> std::io::Result<TestServerHandle> {
    start_test_server_inner(
        store,
        Arc::new(NoKeptTerminals),
        KeepaliveConfig::default(),
        Arc::new(TestServerHarnesses),
    )
    .await
}

/// The state-folder form — the plain terminals are kept in `state_dir`, so a second server over the same folder is a daemon that was restarted.
#[cfg(all(feature = "test-support", feature = "test-harness"))]
pub async fn start_test_server_over(state_dir: PathBuf) -> std::io::Result<TestServerHandle> {
    start_test_server_inner(
        Arc::new(MemProfileStore::default()),
        Arc::new(FileTerminalStore::new(state_dir)),
        KeepaliveConfig::default(),
        Arc::new(TestServerHarnesses),
    )
    .await
}

/// The test server's harness port: the stand-in harnesses (agent `backend::stand_in`, there only under agent `test-harness` —
///   so this port and the doors that default to it need this crate's `test-harness` too) answer the built-in ids in both modes,
///   in a PTY — unlike production, where the built-in plugin serves terminal mode and chat over ACP — and the rows list
///   terminal and chat as the daemon's registry lists the built-in ids, so the creation doors accept what production accepts
///   without loading the plugin module.
#[cfg(all(feature = "test-support", feature = "test-harness"))]
pub struct TestServerHarnesses;

#[cfg(all(feature = "test-support", feature = "test-harness"))]
impl engram_dashboard_agent::harness_lookup::HarnessLookup for TestServerHarnesses {
    fn get(
        &self,
        id: &str,
        ctx: &engram_dashboard_agent::backend::CallCtx,
    ) -> Result<
        engram_dashboard_agent::harness_lookup::HarnessHandle,
        engram_dashboard_agent::harness_lookup::HarnessUnavailable,
    > {
        engram_dashboard_agent::backend::stand_in::StandInHarnesses.get(id, ctx)
    }

    fn known(
        &self,
        id: &str,
    ) -> Result<(), engram_dashboard_agent::harness_lookup::HarnessUnavailable> {
        engram_dashboard_agent::backend::stand_in::StandInHarnesses.known(id)
    }

    fn list(&self) -> Vec<engram_dashboard_agent::harness_lookup::HarnessListing> {
        engram_dashboard_agent::backend::stand_in::stand_in_listings()
    }
}

// Same assembly functions as `run()` except, on purpose (ADR-0286): no instance guard, no daemon.json, `NoopControlChannel`, no library
//   service, zero usage probers, the given harness port (`TestServerHarnesses` unless a test slots in its own), no runtime store (prefetch off — ADR-0469). A part added to `run()` goes here too
//   unless it is one of those.
#[cfg(feature = "test-support")]
async fn start_test_server_inner(
    store: Arc<dyn ProfileStore>,
    terminal_store: Arc<dyn TerminalStore>,
    keepalive: KeepaliveConfig,
    harnesses: Arc<dyn engram_dashboard_agent::harness_lookup::HarnessLookup>,
) -> std::io::Result<TestServerHandle> {
    let listening = Listening::bind_loopback().map_err(std::io::Error::other)?;
    let port = listening.port();
    // The same account check as production: the harness's clients are this test process, so the real lookup admits them.
    let gate =
        account_gate::AccountGate::os(&engram_dashboard_platform::account::current_account_id()?);

    // getrandom::Error does not implement std::error::Error, so it is converted to a message and wrapped in io::Error.
    let token =
        generate_token().map_err(|e| std::io::Error::other(format!("token gen failed: {e}")))?;
    let expected_token = Arc::new(token.clone());

    let multiview = MultiViewState::new();
    // ADR-0096: the home of the envelope format global state used by WS dispatch (SetEnvelopeFormat). The test server wires no MCP server ·
    //   control channel (Noop below), so a new standalone registry serves only the accept loop — the same Arc, so the value dispatch wrote
    //   is observable for that server's lifetime (production shares control_registry).
    let control_registry = Arc::new(control::registry::ControlRegistry::new());
    // WS tests do not use the control channel → Noop (control channel integration tests are on the control::mcp_server side).
    let control: Arc<dyn engram_dashboard_agent::types::ControlChannel> =
        Arc::new(engram_dashboard_agent::types::NoopControlChannel);
    // WS tests do not verify send/flush, but the status sink wrapper requires the channel, so the messaging wiring is set up with it.
    let messaging_slot = Arc::new(control::mcp_server::MessagingSlot::new());
    let (flush_tx, flush_rx) = tokio::sync::mpsc::unbounded_channel::<messaging_host::FlushMsg>();
    let idle_coalescer = Arc::new(messaging_host::IdleCoalescer::new());
    // 0 probers — on this server no real CLI starts by any path (subscription · ⟳ have no cells, so no query can start). The connection-layer
    //   tests of the usage wire are in `agent_conn` with a service carrying fake probers.
    let wiring = build_daemon_wiring_with_store(
        store,
        terminal_store,
        UsageInputs {
            probes: Vec::new(),
            spawner: Arc::new(OsProbeSpawner),
            threads: Arc::new(OsProbeThreads),
            scratch_root: std::env::temp_dir(),
        },
        // ADR-0311: real kits stay out of the WS tests — tests that need them build `LibraryService` themselves.
        None,
        harnesses.clone(),
        control,
        AcpPorts::storeless(control_registry.clone()),
        flush_tx.clone(),
        idle_coalescer.clone(),
        // No peer link on this server — nothing listens to the bell.
        link::peer::directory::DirectoryBell::new(),
    );
    let manager = wiring.manager.clone();
    let terminals = wiring.terminals.clone();
    // Plug the real entrance of control verbs in the same place as production (ADR-0155): this table is stage 1 of bus delivery and the discovery
    //   list's own part. Unplugged, `agent.*` would come back as "unknown command" only on this server, and the WS integration tests would read
    //   that as production behavior.
    let command_table_slot = Arc::new(control::mcp_server::CommandTableSlot::new());
    let roster_broadcast_slot = Arc::new(control::mcp_server::RosterBroadcastSlot::new());
    roster_broadcast_slot.set(wiring.roster_broadcast());
    // Lease port = a handle (`clone()`) of the same shared state as the accept loop — a new `MultiViewState::new()` is wrong (see production assembly).
    let table = control::commands::make_daemon_table(
        manager.clone(),
        roster_broadcast_slot,
        Arc::new(multiview.clone()),
        wiring.usage.clone(),
        wiring.library_commands(),
        harnesses,
        // ADR-0469: no runtime store — `runtime.status` answers `Unavailable("prefetch off")`, and no folder or request is made.
        runtime_wiring::RuntimeHandle::prefetch_off().status_port(),
    );
    command_table_slot.set(Arc::new(table.with_terminals(terminals.clone())));
    // This server does not wire the MCP control plane (Noop above), so the accept loop is the only consumer of the bus; the assembly uses the same function as production.
    let (command_bus, command_sweeper) = command_delivery::CommandBus::new(
        command_roster::CommandRoster::new(),
        command_delivery::CommandDeliveries::new(),
        Arc::new(control::commands::DaemonLocalCommands::new(
            command_table_slot,
        )),
    );
    // Keep the wiring the same as production run() — no branch "with no gate only on the test server".
    let idle_notifier = Arc::new(messaging_host::ChannelIdleNotifier::new(
        flush_tx,
        idle_coalescer.clone(),
    ));
    let busy = Arc::new(messaging_host::busy_gate_for_manager(
        manager.clone(),
        idle_notifier.clone(),
    ));
    messaging_slot.set(Arc::new(
        messaging_host::messaging_for_manager_gated(
            manager.clone(),
            control_registry.clone(),
            busy.clone(),
        )
        .with_flush_trigger(idle_notifier),
    ));
    let flush_worker = messaging_host::spawn_flush_worker(
        flush_rx,
        messaging_host::FlushWiring {
            messaging: messaging_slot.clone(),
            idle: idle_coalescer,
        },
    );

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let accept_handle = {
        let shutdown_tx = shutdown_tx.clone();
        tokio::spawn(async move {
            run_accept_loop(
                listening,
                wiring,
                multiview,
                control_registry,
                messaging_slot,
                command_bus,
                command_sweeper,
                expected_token,
                shutdown_tx,
                shutdown_rx,
                false, // test: Ctrl-C not installed (shutdown only via watch)
                keepalive,
                gate,
            )
            .await;
        })
    };

    Ok(TestServerHandle {
        port,
        token,
        manager,
        terminals,
        accept_handle,
        shutdown_tx,
        flush_worker,
    })
}

/// Stands in for production's `FileTerminalStore`: nothing is kept.
#[cfg(feature = "test-support")]
struct NoKeptTerminals;

#[cfg(feature = "test-support")]
impl TerminalStore for NoKeptTerminals {
    fn save(
        &self,
        _terminals: &[engram_dashboard_agent::terminal::StoredTerminal],
    ) -> Result<(), engram_dashboard_agent::profile::StoreError> {
        Ok(())
    }
    fn load(&self) -> Vec<engram_dashboard_agent::terminal::StoredTerminal> {
        Vec::new()
    }
    fn status(&self) -> engram_dashboard_agent::profile::StoreStatus {
        engram_dashboard_agent::profile::StoreStatus::Writable
    }
}

/// Stands in for production's `FileProfileStore` for test isolation (no disk/Embedded pollution).
#[cfg(feature = "test-support")]
#[derive(Default)]
struct MemProfileStore {
    saved: std::sync::Mutex<engram_dashboard_agent::profile::StoredProfiles>,
}

#[cfg(feature = "test-support")]
impl ProfileStore for MemProfileStore {
    fn save(
        &self,
        stored: &engram_dashboard_agent::profile::StoredProfiles,
    ) -> Result<(), engram_dashboard_agent::profile::StoreError> {
        *self.saved.lock().expect("mem store poisoned") = stored.clone();
        Ok(())
    }
    fn load(&self) -> engram_dashboard_agent::profile::StoredProfiles {
        self.saved.lock().expect("mem store poisoned").clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR-0391: every profile-list save — the one point create, delete and rename pass — rings the directory bell, and the save's
    ///   answer is the store's.
    #[tokio::test]
    async fn a_profile_list_save_rings_the_directory_bell() {
        let dir = std::env::temp_dir().join(format!("engram-ring-{}", uuid::Uuid::new_v4()));
        let bell = link::peer::directory::DirectoryBell::new();
        let store = DirectoryRingingStore {
            inner: FileProfileStore::new(dir.clone()),
            bell: bell.clone(),
        };
        assert!(store.save(&Default::default()).is_ok());
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(5), bell.rung())
                .await
                .is_ok(),
            "the save rang"
        );
        assert!(store.load().profiles.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// ADR-0485: the production store wrapper passes the kept agents through — a known child of an agent of a kind this build does
    ///   not read keeps its `parent_id` in the file across a save. A wrapper that dropped `kept_agents` would leave the registry
    ///   treating that parent as absent, and the save would clear the link.
    #[test]
    fn the_ringing_store_carries_the_kept_agents_to_the_registry() {
        use engram_dashboard_agent::profile::{
            AgentLaunch, AgentProfile, KeptAgent, ProfileRegistry,
        };

        let dir = std::env::temp_dir().join(format!("engram-ring-kept-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let future = uuid::Uuid::new_v4();
        let mut kid = AgentProfile::new(
            "kid".into(),
            AgentLaunch::Program {
                program: "cmd.exe".into(),
                args: vec![],
            },
            dir.clone(),
            vec![],
            false,
        );
        kid.parent_id = Some(future);
        let file = serde_json::json!({
            "schema_version": 1,
            "profiles": [
                kid,
                { "id": future, "parent_id": null, "command": { "kind": "NoSuchBackend" } },
            ]
        });
        std::fs::write(
            dir.join(engram_dashboard_agent::persistence::PROFILES_FILE),
            file.to_string(),
        )
        .unwrap();
        let store = Arc::new(DirectoryRingingStore {
            inner: FileProfileStore::new(dir.clone()),
            bell: link::peer::directory::DirectoryBell::new(),
        });
        let registry = ProfileRegistry::new(store.clone());
        assert_eq!(
            store.kept_agents(),
            vec![KeptAgent {
                id: future,
                parent_id: None
            }]
        );

        registry.update_with(kid.id, |p| p.auto_restore = true);
        let saved = FileProfileStore::new(dir.clone()).load();
        assert_eq!(
            saved
                .profiles
                .iter()
                .find(|p| p.id == kid.id)
                .unwrap()
                .parent_id,
            Some(future),
            "the save kept the link to the kept agent"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// All three links are in the production status sink chain — usage observations go as far as the service and the subscribed connections (not
    /// all connections), state events as far as the fanout — a preparing launch's profile list (ADR-0475) included. Link order is tied by type in
    /// the constructors (`MessagingFlushSink::new` takes a `UsageObserveSink`).
    #[test]
    fn the_status_chain_feeds_the_usage_service_and_the_fanout() {
        use crate::conn_port::{Frame, FrameSink};
        use engram_dashboard_agent::types::{AgentStatus, StatusSink};
        use engram_dashboard_agent::usage::{UsageObservation, UsageSource, WindowObs};

        let vendor = usage_service::fakes::vendors()[0].0;
        let (probe, _gate) = usage_service::fakes::gated_probe(vendor, 10.0, 2_000_000_000);
        let usage = usage_service::fakes::service(vec![probe], Arc::new(OsUsageClock::new()));
        let (tx, mut rx) = test_doubles::frame_channel(8);
        let frames: Arc<dyn FrameSink> = Arc::new(test_doubles::FakeFrameSink::new(tx));
        usage.attach(1, agent_conn::ConnUsageOutlet::new(frames));
        usage.replace_subscription(1, [vendor].into());
        assert!(rx.try_recv().is_ok(), "the first sheet");

        let fanout = Arc::new(test_doubles::RecordingFanout::new());
        let (flush_tx, _flush_rx) = tokio::sync::mpsc::unbounded_channel();
        let chain = status_chain(
            fanout.clone(),
            usage,
            flush_tx,
            Arc::new(messaging_host::IdleCoalescer::new()),
        );

        chain.usage_observed(UsageObservation {
            vendor,
            five_hour: Some(WindowObs {
                used_pct: Some(40.0),
                resets_at: None,
            }),
            weekly: None,
            model_scoped: None,
            plan: None,
            source: UsageSource::Passive,
            limits_unavailable: None,
        });
        let Ok(Frame::Text(text)) = rx.try_recv() else {
            panic!("the observation must reach the subscribed connection through the service");
        };
        assert!(text.contains("UsageLimitsUpdated"), "{text}");
        assert!(fanout.texts().is_empty(), "{:?}", fanout.texts());

        chain.status_changed(uuid::Uuid::new_v4(), AgentStatus::Killed, 1);
        assert!(fanout.sole_text().contains("StatusChanged"));

        chain.profiles_changed(Vec::new());
        assert_eq!(fanout.texts().len(), 2, "{:?}", fanout.texts());
        assert!(
            fanout.texts()[1].contains("ProfileListUpdated"),
            "{:?}",
            fanout.texts()
        );
    }

    #[test]
    fn token_is_64_hex_chars() {
        let t = generate_token().expect("token gen");
        assert_eq!(t.len(), 64, "256-bit = 32B → 64 hex chars");
        assert!(
            t.chars().all(|c| c.is_ascii_hexdigit()),
            "must contain only hex characters"
        );
    }

    #[test]
    fn root_generation_bases_are_random_below_2_pow_52() {
        let bases: Vec<u64> = (0..4).map(|_| root_generation_base()).collect();
        assert!(bases.iter().all(|&base| base < 1 << 52), "{bases:?}");
        assert!(bases.windows(2).any(|pair| pair[0] != pair[1]), "{bases:?}");
    }

    #[test]
    fn tokens_are_unique() {
        let a = generate_token().unwrap();
        let b = generate_token().unwrap();
        assert_ne!(a, b);
    }

    /// The production text of `lib.rs` up to its test module.
    fn production_source() -> &'static str {
        include_str!("lib.rs")
            .split("mod tests {")
            .next()
            .expect("production part")
    }

    /// The production text of one function — from its signature to the next top-level `fn`.
    fn body_of(signature: &str) -> &'static str {
        let production = production_source();
        let start = production
            .find(signature)
            .unwrap_or_else(|| panic!("`{signature}` is not in the production part"));
        let rest = &production[start + signature.len()..];
        let end = rest.find("\nfn ").unwrap_or(rest.len());
        &rest[..end]
    }

    /// ★The boot sweep runs before the library service is plugged in★ — moved after it, a launch could have its fresh
    /// folder removed; no runtime test sees that (boot restore is off, so nothing launches at boot), only this one.
    #[test]
    fn the_boot_sweeps_before_the_plug() {
        let boot = body_of("fn build_daemon_wiring(");
        let sweep = boot
            .find("sweep_launch_dir(&launch_root)")
            .expect("the boot sweep of the launch folder");
        let plug = boot
            .find("build_daemon_wiring_with_store(")
            .expect("the assembly that plugs the library");
        assert!(sweep < plug, "the sweep runs after the plug");
        assert!(
            body_of("fn build_daemon_wiring_with_store(").contains(".with_launch_ports("),
            "the assembly no longer plugs the launch kits"
        );
    }

    /// ★The boot path never walks the library★ (ADR-0382): neither `build_daemon_wiring` nor the assembly it calls,
    /// `build_daemon_wiring_with_store`, calls a catalog reader (each would run or wait for the first scan before the
    /// daemon is reachable), and the boot scan starts right after the first start, unconditionally — not only when the
    /// first start published. `build_daemon_wiring` hard-codes the real store, so only the source shows this; the runtime
    /// side is the production-wiring tests below.
    #[test]
    fn the_boot_scan_starts_after_the_first_start_and_the_boot_path_reads_no_catalog() {
        let boot = body_of("fn build_daemon_wiring(");
        let assembly = body_of("fn build_daemon_wiring_with_store(");
        for reader in [
            ".first_scan_join(",
            ".refresh(",
            ".list(",
            ".folders(",
            ".read(",
            ".resolve_",
        ] {
            assert!(!boot.contains(reader), "the boot path calls `{reader}`");
            assert!(!assembly.contains(reader), "the assembly calls `{reader}`");
        }
        let first = boot.find(".first_start()").expect("the first-start step");
        let scan = boot.find(".start_boot_scan()").expect("the boot scan");
        assert!(first < scan, "the boot scan starts before the first start");
        let between = &boot[first..scan];
        for branch in ["if ", "match ", "else"] {
            assert!(
                !between.contains(branch),
                "the boot scan depends on the first start's outcome: {between}"
            );
        }
    }

    /// ★The manager is plugged into the library as its profile-edit port before any command table is set★
    /// (ADR-0380): the assembly plugs it right after it wraps the manager, and `run` builds the wiring before it sets
    /// the command table. Plugged after the table, an early agent-preset command would answer
    /// `profile-edit-unavailable`; no runtime test orders the two, only this one.
    #[test]
    fn the_profile_edit_port_is_plugged_before_the_command_table_is_set() {
        let assembly = body_of("fn build_daemon_wiring_with_store(");
        let wrapped = assembly
            .find("Arc::new(manager)")
            .expect("the assembly wraps the manager");
        let plugged = assembly
            .find(".plug_profile_edit(")
            .expect("the assembly plugs the profile-edit port");
        assert!(
            wrapped < plugged,
            "the port is plugged before the manager is wrapped"
        );
        let run = body_of("pub async fn run(");
        let wiring = run
            .find("build_daemon_wiring(")
            .expect("`run` builds the wiring");
        let table = run
            .find("command_table_slot.set(")
            .expect("`run` sets the command table");
        assert!(
            wiring < table,
            "the command table is set before the wiring is built"
        );
    }

    /// ★The library's changed port goes out through the wiring's own registry★ (ADR-0426 · ADR-0129): the assembly plugs
    /// it beside the profile-edit port, over the registry the connections register in. Plugged over another fanout, or not
    /// at all, no viewer would hear a library change and nothing at runtime would say so; only the source shows which
    /// fanout (the port itself is measured in `connection_core`).
    #[test]
    fn the_library_changed_port_is_plugged_over_the_wirings_registry() {
        let assembly = body_of("fn build_daemon_wiring_with_store(");
        let plugged = assembly
            .find(".plug_changed(connection_core::library_changed_port(Arc::new(")
            .expect("the assembly plugs the changed port over the fanout");
        let call = &assembly[plugged..];
        let call = call[..call.find(';').expect("the call ends")]
            .split_whitespace()
            .collect::<String>()
            .replace(',', "");
        assert_eq!(
            call,
            ".plug_changed(connection_core::library_changed_port(Arc::new(registry.clone())))",
            "the changed port is plugged over another fanout"
        );
        let profile_edit = assembly
            .find(".plug_profile_edit(")
            .expect("the assembly plugs the profile-edit port");
        assert!(
            profile_edit < plugged,
            "plugged where the profile-edit port is — before any command table"
        );
    }

    /// ★Both assemblies give the command table the wiring's library port★ (ADR-0386): production `run` and the test
    /// server pass `DaemonWiring::library_commands` — the kept service, or `NoLibrary` when there is none. A table
    /// built with another port would edit a library the launches do not read; only the source shows which port `run`
    /// passes (the runtime side is the test below).
    #[test]
    fn both_assemblies_give_the_command_table_the_wirings_library_port() {
        for signature in ["pub async fn run(", "async fn start_test_server_inner("] {
            let body = body_of(signature);
            let table = body
                .find("make_daemon_table(")
                .unwrap_or_else(|| panic!("`{signature}` builds the command table"));
            let call = &body[table..table + body[table..].find(")));").expect("the call ends")];
            assert!(
                call.contains("wiring.library_commands()"),
                "`{signature}` passes another library port: {call}"
            );
        }
    }

    /// A stored terminal under the id of an agent is not taken up, and the others are.
    // ADR-0603
    #[test]
    fn a_stored_terminal_with_the_id_of_an_agent_is_dropped_at_the_start() {
        use engram_dashboard_agent::profile::{AgentLaunch, AgentProfile};
        use engram_dashboard_agent::terminal::{ShellKind, TerminalId};

        let temp = std::env::temp_dir().join(format!("engram-wiring-{}", uuid::Uuid::new_v4()));
        let layout = DataLayout::new(&temp);
        let state = layout.daemon_state_dir();
        std::fs::create_dir_all(&state).unwrap();
        let agent = AgentProfile::new(
            "asleep".into(),
            AgentLaunch::program("nothing-runs-this", vec![]),
            temp.clone(),
            vec![],
            false,
        );
        let roster = ProfileRegistry::new(Arc::new(FileProfileStore::new(state.clone())));
        roster
            .try_upsert(agent.clone())
            .expect("the roster is written");
        let mine = TerminalId(uuid::Uuid::new_v4());
        let stored = [TerminalId(agent.id), mine].map(|id| StoredTerminal {
            id,
            shell: ShellKind::Cmd,
            cwd: "C:/work".into(),
            app_shows: true,
        });
        FileTerminalStore::new(state).save(&stored).unwrap();

        let wiring = production_wiring_over(
            &layout,
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
        );
        let agents = wiring.manager.agent_snapshots().len();
        let listed = wiring.terminals.list().terminals;
        drop(wiring);
        let _ = std::fs::remove_dir_all(&temp);
        assert_eq!(agents, 1, "the agent is there");
        assert_eq!(listed.iter().map(|row| row.id).collect::<Vec<_>>(), [mine]);
    }

    /// Both assemblies join the `terminal.*` commands over the manager the connections open terminals in — left out, the names would be unknown
    /// and nothing at runtime would say so.
    // ADR-0603
    #[test]
    fn both_assemblies_join_the_terminal_commands_over_the_wirings_terminals() {
        for signature in ["pub async fn run(", "async fn start_test_server_inner("] {
            let body = body_of(signature);
            assert!(
                body.contains("let terminals = wiring.terminals.clone();")
                    && body.contains(".with_terminals(terminals.clone())"),
                "`{signature}` does not join them"
            );
        }
    }

    /// ★The runtime store's pushes go out through the wiring's own registry★ (ADR-0469): `run` starts the store over the
    /// registry the connections register in, and `start_runtime` plugs the store's `on_change` into that fanout. Started
    /// over another fanout no viewer would hear a runtime change, and nothing at runtime would say so; only the source shows
    /// which fanout `run` passes (the port itself is measured in `tests/runtime_status.rs`).
    #[test]
    fn run_plugs_the_runtime_stores_pushes_into_the_wirings_registry() {
        let run = body_of("pub async fn run(");
        let start = run
            .find("runtime_wiring::start_runtime(")
            .expect("`run` starts the runtime store");
        let call = &run[start..start + run[start..].find(");").expect("the call ends")];
        let call: String = call.split_whitespace().collect();
        assert!(
            call.trim_end_matches(',')
                .ends_with(",Arc::new(wiring.registry.clone())"),
            "the store is started over another fanout: {call}"
        );
        // A CRLF checkout (core.autocrlf) ends the lines with \r\n.
        let wiring_source = include_str!("runtime_wiring.rs").replace("\r\n", "\n");
        let start_runtime = &wiring_source[wiring_source
            .find("pub fn start_runtime(")
            .expect("start_runtime")..];
        let start_runtime = &start_runtime[..start_runtime.find("\n}\n").expect("its end")];
        let connections = start_runtime
            .find("let connections = crate::connection_core::runtime_changed_port(fanout);")
            .expect("start_runtime makes the push to the fanout it is given");
        let plugged = start_runtime
            .find("store.on_change(move |snapshot| {\n                connections(snapshot);")
            .expect("the store's one listener calls that push first");
        assert!(
            connections < plugged,
            "the push is made before it is plugged"
        );
    }

    /// ★The production assembly gives the manager both ACP ports★ (ADR-0475): `run` makes the runtime port, hands it to the
    /// wiring with the control registry as the attach watch, and starts the store over that same port; the assembly plugs both
    /// into the manager. The end-to-end chat test (`tests/acp_plugin_chat.rs`) builds its manager by hand, so only the source
    /// shows the production plug (each port itself is measured in `tests/runtime_status.rs` and `control::registry`).
    #[test]
    fn run_gives_the_manager_the_runtime_port_and_the_control_registry_as_its_attach_watch() {
        let squash = |text: &str| text.split_whitespace().collect::<String>();
        let run = squash(body_of("pub async fn run("));
        let at = |needle: &str| {
            run.find(needle)
                .unwrap_or_else(|| panic!("`run` has `{needle}`"))
        };
        let made = at("letruntime_port=runtime_wiring::DaemonRuntime::new();");
        let wiring = at("letwiring=build_daemon_wiring(");
        let ports = at("AcpPorts{runtime:runtime_port.clone(),attach:control_registry.clone(),},");
        let started = at("letruntime=runtime_wiring::start_runtime(");
        assert!(
            made < wiring && wiring < ports && ports < started,
            "the port is made, then handed to the wiring with the control registry, then the store starts"
        );
        let start_call = &run[started..started + run[started..].find(");").expect("the call ends")];
        assert!(
            start_call.contains(",&runtime_port,"),
            "the store starts over another port: {start_call}"
        );
        let boot = squash(body_of("fn build_daemon_wiring("));
        let assembly_call = &boot[boot
            .find("build_daemon_wiring_with_store(")
            .expect("the boot path calls the assembly")..];
        assert!(
            assembly_call[..assembly_call.find(");").expect("the call ends")].contains(",acp,"),
            "the boot path drops the ACP ports"
        );
        assert!(
            squash(body_of("fn build_daemon_wiring_with_store("))
                .contains(".with_runtime(acp.runtime).with_attach_watch(acp.attach);"),
            "the assembly does not plug both ports into the manager"
        );
        // ADR-0475: without the preparing thread a chat launch whose adapter is still installing fails at once.
        assert!(
            squash(body_of("fn build_daemon_wiring_with_store("))
                .contains("manager.start_preparing();"),
            "the assembly does not start the preparing thread"
        );
    }

    /// ★The runtime store is told to stop before the agents are cleaned up and awaited after★ (ADR-0469): a stalled
    /// download then winds down during agent cleanup instead of adding its wait after it. Only the source shows the order.
    #[test]
    fn run_cancels_the_runtime_store_before_agent_cleanup_and_awaits_it_after() {
        let run = body_of("pub async fn run(");
        let at = |needle: &str| {
            run.find(needle)
                .unwrap_or_else(|| panic!("`run` has `{needle}`"))
        };
        let cancel = at("runtime.cancel();");
        let cleanup = at("end_all_programs(");
        let stop = at("runtime.stop().await;");
        assert!(
            at("// 12) graceful shutdown.") < cancel,
            "cancelled in the shutdown step"
        );
        assert!(cancel < cleanup, "cancelled before agent cleanup");
        assert!(cleanup < stop, "awaited after agent cleanup");
    }

    /// ★The library port of the production wiring is the kept service★: a mount added through the port is a mount the
    /// service the manager launches through reports. Only mounts are judged for overlap, so a folder inside the data
    /// folder is a mount like any other (ADR-0400 decision 10).
    #[test]
    fn the_production_library_port_is_the_kept_service() {
        let temp = std::env::temp_dir().join(format!("engram-wiring-{}", uuid::Uuid::new_v4()));
        let layout = DataLayout::new(&temp);
        let wiring = production_wiring(&layout);
        let library = wiring
            .library
            .clone()
            .expect("production plugs the library");
        wait_boot_scan(&library);
        let team = std::env::temp_dir().join(format!("engram-team-{}", uuid::Uuid::new_v4()));
        let port = wiring.library_commands();

        let answer = port
            .add_mount("team", &team.display().to_string(), true)
            .expect("add a mount through the port");
        let inside = temp.join("inside");
        port.add_mount("inside", &inside.display().to_string(), true)
            .expect("a folder inside the data folder is a mount like any other");

        let kept = library.status();
        drop(wiring);
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&team);
        let named: Vec<(&str, &std::path::Path)> = kept
            .mounts
            .iter()
            .map(|mount| (mount.name.as_str(), mount.folder.as_path()))
            .collect();
        assert!(named.contains(&("team", team.as_path())), "{named:?}");
        assert!(named.iter().any(|(name, _)| *name == "inside"), "{named:?}");
        assert_eq!(answer.root_generation + 1, kept.root_generation);
    }

    /// The native harnesses behind a port that answers `Loading` until `loaded` is set — the daemon's registry while its
    /// plugin modules load, waiting as it waits: up to the shorter of `LOADING_WAIT` and the caller's deadline.
    struct LoadingUntil {
        loaded: std::sync::atomic::AtomicBool,
    }

    impl HarnessLookup for LoadingUntil {
        fn get(
            &self,
            id: &str,
            ctx: &engram_dashboard_agent::backend::CallCtx,
        ) -> Result<
            engram_dashboard_agent::harness_lookup::HarnessHandle,
            engram_dashboard_agent::harness_lookup::HarnessUnavailable,
        > {
            if self.loaded.load(std::sync::atomic::Ordering::SeqCst) {
                return engram_dashboard_agent::backend::stand_in::StandInHarnesses.get(id, ctx);
            }
            let until = (std::time::Instant::now()
                + engram_dashboard_agent::harness_lookup::LOADING_WAIT)
                .min(ctx.deadline());
            std::thread::sleep(until.saturating_duration_since(std::time::Instant::now()));
            Err(engram_dashboard_agent::harness_lookup::HarnessUnavailable::Loading)
        }
        fn known(
            &self,
            id: &str,
        ) -> Result<(), engram_dashboard_agent::harness_lookup::HarnessUnavailable> {
            engram_dashboard_agent::backend::stand_in::StandInHarnesses.known(id)
        }
        fn list(&self) -> Vec<engram_dashboard_agent::harness_lookup::HarnessListing> {
            engram_dashboard_agent::backend::stand_in::StandInHarnesses.list()
        }
    }

    /// ★The production wiring around the plugin load★: the library is made while the harnesses load — without waiting for
    /// them (the wiring runs before `daemon.json` is published); a claude launch with the built-in default preset is
    /// refused while they load; once the load is over [`after_plugin_load`] tells the views once and the same launch
    /// passes. Without a library the views are still told. (That the kept built-in verdict is replaced only by a real
    /// answer: asset-library `builtin` tests; that a loading verdict never refuses after the load: `launch` tests.)
    // ADR-0441
    #[test]
    fn after_the_plugin_load_the_library_asks_again_what_it_was_answered_while_loading() {
        use engram_dashboard_agent::backend::CallCtx;
        use engram_dashboard_agent::launch::LaunchKitSource;
        use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, AgentProfile};

        let temp = std::env::temp_dir().join(format!("engram-wiring-{}", uuid::Uuid::new_v4()));
        let layout = DataLayout::new(&temp);
        let work = temp.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let port = Arc::new(LoadingUntil {
            loaded: std::sync::atomic::AtomicBool::new(false),
        });
        let (flush_tx, _flush_rx) = tokio::sync::mpsc::unbounded_channel();
        let started = std::time::Instant::now();
        let (wiring, _logged) = log_capture::capture_loud(|| {
            build_daemon_wiring(
                &layout,
                port.clone(),
                Arc::new(engram_dashboard_agent::types::NoopControlChannel),
                AcpPorts::storeless(Arc::new(control::registry::ControlRegistry::new())),
                flush_tx,
                Arc::new(messaging_host::IdleCoalescer::new()),
                link::peer::directory::DirectoryBell::new(),
            )
        });
        let wired_in = started.elapsed();
        let library = wiring
            .library
            .clone()
            .expect("production plugs the library");
        let profile = AgentProfile::new(
            "wired".into(),
            AgentLaunch::harness("claude", AgentOutputFormat::StreamJson, Vec::new()),
            work.clone(),
            Vec::new(),
            false,
        );
        let check = |ctx: CallCtx| library.check_in(&library.begin_launch(), &profile, &ctx);
        let loading = check(CallCtx::until(
            std::time::Instant::now() + std::time::Duration::from_millis(100),
        ));
        port.loaded.store(true, std::sync::atomic::Ordering::SeqCst);
        let told = std::sync::atomic::AtomicUsize::new(0);
        after_plugin_load(Some(&library), &|| {
            told.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        let after = check(CallCtx::capped());
        after_plugin_load(None, &|| {
            told.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        });
        wiring.manager.shutdown_all();
        let _ = std::fs::remove_dir_all(&temp);

        assert!(
            wired_in < engram_dashboard_agent::harness_lookup::LOADING_WAIT / 2,
            "the wiring waited for the loading harness: {wired_in:?}"
        );
        assert!(
            loading.is_err(),
            "a launch while the harness loads is refused: {loading:?}"
        );
        assert!(after.is_ok(), "{after:?}");
        assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    /// The debug launch-block hook is gone with the real kits (its env vars included).
    #[test]
    fn the_debug_launch_block_hook_is_gone() {
        let production = production_source();
        for symbol in ["qa_block", "QaBlockKits", "ENGRAM_QA_BLOCK"] {
            assert!(!production.contains(symbol), "{symbol}");
        }
    }

    /// ★The production assembly plugs the real kits★ (WS tests run the Noop kits, so nothing else sees this): built
    /// over a temp data folder, it sweeps what an earlier daemon left in the launch folder, and the plugged service
    /// syncs the built-in copy from the repo `defaults\` into the data folder — every shipped file copied, the digest record
    /// written with an entry each — and launches a plain claude agent with the default preset
    /// (`built-in/presets/default.yaml`) from it — a real plan whose merged instructions file, in this launch's volatile
    /// folder, is the shipped priming. No process is spawned.
    #[test]
    fn the_production_wiring_plugs_the_library_with_the_builtin_priming() {
        use engram_dashboard_agent::backend::CallCtx;
        use engram_dashboard_agent::launch::LaunchKitSource;
        use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, AgentProfile};

        let temp = std::env::temp_dir().join(format!("engram-wiring-{}", uuid::Uuid::new_v4()));
        let layout = DataLayout::new(&temp);
        let leftover = layout.launch_dir().join("stale-0");
        std::fs::create_dir_all(&leftover).unwrap();
        std::fs::write(leftover.join("instructions.md"), "old").unwrap();
        let work = temp.join("work");
        std::fs::create_dir_all(&work).unwrap();

        let wiring = production_wiring_with_builtin(&layout);
        let leftover_gone = !leftover.exists();
        let library = wiring
            .library
            .clone()
            .expect("production plugs the library");
        wait_boot_scan(&library);
        let shipped_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults");
        let mut shipped = Vec::new();
        let mut folders = vec![std::path::PathBuf::new()];
        while let Some(rel) = folders.pop() {
            for entry in std::fs::read_dir(shipped_dir.join(&rel)).unwrap() {
                let entry = entry.unwrap();
                let rel = rel.join(entry.file_name());
                match entry.file_type().unwrap().is_dir() {
                    true => folders.push(rel),
                    false => shipped.push(rel),
                }
            }
        }
        let copied: Vec<(std::path::PathBuf, bool)> = shipped
            .iter()
            .map(|rel| {
                let copy = std::fs::read(layout.builtin_copy_dir().join(rel)).ok();
                (
                    rel.clone(),
                    copy == Some(std::fs::read(shipped_dir.join(rel)).unwrap()),
                )
            })
            .collect();
        let record: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(
                layout
                    .daemon_state_dir()
                    .join(engram_dashboard_asset_library::defaults::DIGEST_RECORD_FILE),
            )
            .expect("the digest record is written"),
        )
        .unwrap();

        let profile = AgentProfile::new(
            "wired".into(),
            AgentLaunch::harness("claude", AgentOutputFormat::StreamJson, Vec::new()),
            work.clone(),
            Vec::new(),
            false,
        );
        let scope = library.begin_launch();
        let plan = library
            .check_in(&scope, &profile, &CallCtx::capped())
            .expect("the built-in default preset passes");
        let kit = library
            .prepare_in(&scope, plan, profile.id, 1)
            .expect("prepared");
        let written = kit
            .instructions_file
            .as_deref()
            .map(std::fs::read_to_string)
            .transpose()
            .unwrap();
        let volatile = kit.volatile_dir.clone();
        library.release(profile.id, 1);
        wiring.manager.shutdown_all();
        let _ = std::fs::remove_dir_all(&temp);

        assert!(leftover_gone, "the boot sweep did not run");
        assert!(!shipped.is_empty());
        assert!(copied.iter().all(|(_, same)| *same), "{copied:?}");
        assert_eq!(
            record["files"].as_object().map(|files| files.len()),
            Some(shipped.len()),
            "{record}"
        );
        assert!(kit.plan.real && kit.plan.include_priming, "{:?}", kit.plan);
        assert_eq!(
            volatile,
            Some(layout.launch_dir().join(format!("{}-1", profile.id)))
        );
        let priming = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../defaults/instructions/priming.md"),
        )
        .unwrap();
        assert_eq!(
            written,
            Some(engram_dashboard_asset_library::launch::merge_instructions(
                Some(&priming),
                &[]
            ))
        );
        assert!(kit.instructions_hash.is_some());
    }

    /// ★The production assembly reads the mount setting and the identity from the state folder and runs the first
    /// start★: over a fresh data folder the default place `<data>\default_library` is created, `library.json` holds the
    /// mount `default_library` at `default`, the kept service publishes it, and its status carries the id
    /// `identity.json` holds. A second assembly over the same folder keeps both, and starts at another root generation
    /// base: after the same number of mount changes, the first run's generation is stale.
    #[test]
    fn the_production_wiring_runs_the_first_start_over_the_state_folder() {
        use engram_dashboard_asset_library::{MountRow, MountState};

        let temp = std::env::temp_dir().join(format!("engram-wiring-{}", uuid::Uuid::new_v4()));
        let layout = DataLayout::new(&temp);
        let state = layout.daemon_state_dir();
        let extra = std::env::temp_dir().join(format!("engram-extra-{}", uuid::Uuid::new_v4()));
        // `kept` = a generation from an earlier run, tried after one mount change of this run (the first run's
        //   first start made one).
        let status_of = |layout: &DataLayout, kept: Option<u64>| {
            let wiring = production_wiring(layout);
            let library = wiring
                .library
                .as_ref()
                .expect("production plugs the library");
            // The first run's boot scan follows its first start; the second run's is a normal start's.
            wait_boot_scan(library);
            let kept_accepted = kept.map(|kept| {
                library
                    .add_mount("extra", &extra, true)
                    .expect("add a mount");
                library
                    .change_at(Some(kept), |_, _, _| ((), Vec::new()))
                    .is_ok()
            });
            let status = library.status();
            wiring.manager.shutdown_all();
            (status, kept_accepted)
        };
        let (first, _) = status_of(&layout, None);
        let config: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(state.join("library.json")).unwrap())
                .unwrap();
        let identity: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(state.join("identity.json")).unwrap())
                .unwrap();
        let library_made = temp.join("default_library").is_dir();
        let (second, kept_accepted) = status_of(&layout, Some(first.root_generation));
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&extra);

        assert!(library_made);
        assert_eq!(
            config,
            serde_json::json!({ "schema_version": 2, "mounts": [{ "name": "default_library", "path": "default" }] })
        );
        assert_eq!(layout.default_library_root(), temp.join("default_library"));
        assert_eq!(
            first.mounts.first(),
            Some(&MountRow {
                name: "default_library".to_owned(),
                folder: temp.join("default_library"),
                default: true,
                builtin: false,
                state: MountState::Ok,
                deleted_defaults: None,
            })
        );
        assert_eq!(
            first
                .mounts
                .last()
                .map(|row| (row.name.as_str(), row.builtin)),
            Some(("built-in", true))
        );
        assert_eq!(
            identity["daemon_id"].as_str(),
            Some(first.daemon_id.as_str())
        );
        assert_ne!(second.root_generation, first.root_generation);
        assert_eq!(
            kept_accepted,
            Some(false),
            "a generation kept from the earlier run is stale"
        );
        assert_eq!(
            (second.mounts.first(), second.daemon_id),
            (first.mounts.first(), first.daemon_id),
            "the next start reads both back"
        );
    }

    /// ★The production library writes agent attachments through the very manager the wiring keeps★ (ADR-0380): with
    /// the cell empty the body would refuse `profile-edit-unavailable`, and a port over another registry would leave the
    /// wiring's roster unmoved. A Default-slot detach needs no library root.
    #[test]
    fn the_production_wiring_plugs_the_manager_as_the_profile_edit_port() {
        use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, AgentProfile};

        let temp = std::env::temp_dir().join(format!("engram-wiring-{}", uuid::Uuid::new_v4()));
        let layout = DataLayout::new(&temp);
        let work = temp.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let wiring = production_wiring(&layout);
        let library = wiring
            .library
            .as_ref()
            .expect("production plugs the library");
        wait_boot_scan(library);
        let created = wiring
            .manager
            .try_create_agent(AgentProfile::new(
                "port".into(),
                AgentLaunch::harness("claude", AgentOutputFormat::StreamJson, Vec::new()),
                work,
                Vec::new(),
                false,
            ))
            .expect("create the agent");
        let before = wiring
            .manager
            .agent_snapshot(created.id)
            .map(|p| p.default_preset);
        let detached = library.detach_preset(
            created.id,
            &["built-in/presets/default.yaml".to_owned()],
            true,
            None,
        );
        let after = wiring
            .manager
            .agent_snapshot(created.id)
            .map(|p| p.default_preset);
        wiring.manager.shutdown_all();
        let _ = std::fs::remove_dir_all(&temp);

        let view = detached.expect("the detach goes through the plugged port");
        assert!(!view.default_preset);
        assert_eq!((before, after), (Some(true), Some(false)));
    }

    /// Waits (at most 10 s, then fails) until the boot scan `build_daemon_wiring` started has applied the first scan —
    /// nothing else scans in these tests — so no detached walk outlives the test's temp folder.
    fn wait_boot_scan(library: &LibraryService) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while library.numbers().swap_ins == 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "the boot scan never applied a scan"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// The production assembly over `layout`. ★Built inside a log capture★ — a boot log callsite is then hit only inside
    /// one ([`log_capture`] "Observation conditions" ①).
    fn production_wiring(layout: &DataLayout) -> DaemonWiring {
        production_wiring_over(
            layout,
            Arc::new(engram_dashboard_agent::backend::stand_in::StandInHarnesses),
        )
    }

    /// [`production_wiring`] over the harness port `run()` builds: the daemon's registry of the repo's built-in plugin
    ///   (`plugins\`), its module loaded — the built-in ids' settings views, which a real launch plan needs, are the
    ///   plugin's since S52.3b chunk 7c. Needs `node scripts/build-plugins.mjs`; the wasm cache lives under the temp
    ///   folder across runs, so a debug build compiles the module cold once.
    fn production_wiring_with_builtin(layout: &DataLayout) -> DaemonWiring {
        use engram_dashboard_plugin_host::{
            HarnessRegistry, HostEngine, PluginFolders, PluginState, Trust,
        };
        let registry = Arc::new(HarnessRegistry::scan_reserving(
            &PluginFolders {
                install: Some(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"),
                ),
                data: layout.plugins_dir(),
                data_root: layout.root().to_path_buf(),
            },
            &harnesses::RESERVED_IDS,
            Trust::BuiltinOnly,
        ));
        registry.set_live_bearers(Arc::new(harnesses::DaemonBearers::new(
            Arc::new(control::registry::ControlRegistry::new()),
            String::new(),
        )));
        let cache = std::env::temp_dir().join("engram-daemon-wiring-wasm-cache");
        registry.load_modules(&HostEngine::new(Some(&cache)).expect("the wasm engine"));
        for id in ["claude", "codex"] {
            assert_eq!(
                registry.get(id).map(|h| h.state()),
                Some(PluginState::Ready),
                "the built-in {id} harness — run: node scripts/build-plugins.mjs"
            );
        }
        production_wiring_over(layout, Arc::new(harnesses::DaemonHarnesses(registry)))
    }

    fn production_wiring_over(
        layout: &DataLayout,
        harnesses: Arc<dyn engram_dashboard_agent::harness_lookup::HarnessLookup>,
    ) -> DaemonWiring {
        let (flush_tx, _flush_rx) = tokio::sync::mpsc::unbounded_channel();
        let (wiring, _logged) = log_capture::capture_loud(|| {
            build_daemon_wiring(
                layout,
                harnesses,
                Arc::new(engram_dashboard_agent::types::NoopControlChannel),
                AcpPorts::storeless(Arc::new(control::registry::ControlRegistry::new())),
                flush_tx,
                Arc::new(messaging_host::IdleCoalescer::new()),
                link::peer::directory::DirectoryBell::new(),
            )
        });
        wiring
    }

    /// ★The production manager launches through the very library service the wiring keeps★ (the Noop kits, or a
    /// second service, would pass every other non-ignored test): a claude terminal agent (chat would first need the ACP
    /// adapter runtime, which this wiring does not prefetch) with a library preset whose mount is
    /// not registered (a corrupt `library.json` leaves the mounts unknown) is not refused for it — the preset
    /// is skipped (ADR-0387 · ADR-0400 decision 19) and the one row is the library's for the missing working folder
    /// (ADR-0583); once the kept service registers the mounts `team` and then `library` (`addMount`), a preset in
    /// `library` nesting a broken preset in `team` is refused with the library's row for that file — the
    /// manager resolves across the two mounts of the kept service. A cwd that does not exist — no process is spawned.
    #[test]
    fn the_production_manager_launches_through_the_kept_library_service() {
        use engram_dashboard_agent::launch::BlockReason;
        use engram_dashboard_agent::manager::NoticeDelivery;
        use engram_dashboard_agent::profile::{
            AgentLaunch, AgentOutputFormat, AgentProfile, AttachedPreset,
        };

        let temp = std::env::temp_dir().join(format!("engram-wiring-{}", uuid::Uuid::new_v4()));
        let layout = DataLayout::new(&temp);
        let library_root = temp.join("library");
        let team_root = std::env::temp_dir().join(format!("engram-team-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&library_root).unwrap();
        std::fs::create_dir_all(&team_root).unwrap();
        std::fs::create_dir_all(layout.daemon_state_dir()).unwrap();
        std::fs::write(layout.daemon_state_dir().join("library.json"), "not json").unwrap();
        std::fs::write(
            library_root.join("P.yaml"),
            "kind: preset\nversion: 1\npresets:\n  - team/bad.yaml\n",
        )
        .unwrap();
        std::fs::write(team_root.join("bad.yaml"), "kind: preset\nversion: [\n").unwrap();
        let wiring = production_wiring_with_builtin(&layout);
        let profile = || {
            let mut profile = AgentProfile::new(
                "wired-preset".into(),
                AgentLaunch::harness("claude", AgentOutputFormat::Terminal, Vec::new()),
                temp.join("no-such-folder"),
                Vec::new(),
                false,
            );
            profile.presets = vec![AttachedPreset {
                path: "library/P.yaml".to_string(),
            }];
            profile
        };

        let without_mounts = wiring
            .manager
            .create_and_activate(&profile(), NoticeDelivery::Withheld, &|_| true)
            .expect_err("the launch is refused for the working folder");
        let added = wiring.library.as_ref().map(|l| {
            l.add_mount("team", &team_root, false)
                .and_then(|_| l.add_mount("library", &library_root, false))
                .map(|added| added.status.mounts.len())
        });
        let refused = wiring
            .manager
            .create_and_activate(&profile(), NoticeDelivery::Withheld, &|_| true)
            .expect_err("the launch is refused");
        let listed = wiring.manager.list_agents().len();
        wiring.manager.shutdown_all();
        let _ = std::fs::remove_dir_all(&temp);
        let _ = std::fs::remove_dir_all(&team_root);

        assert!(
            matches!(
                &without_mounts.error,
                engram_dashboard_agent::types::PtyError::LaunchBlocked(blocked)
                    if matches!(blocked.reasons.as_slice(), [BlockReason::Broken { reason, .. }]
                        if reason.code == engram_dashboard_agent::launch::WORKING_FOLDER_NOT_FOUND)
            ),
            "a preset in no known mount does not block (its items are skipped); only the missing working folder does: {:?}",
            without_mounts.error
        );
        assert_eq!(listed, 0, "no process was spawned");
        assert!(
            matches!(added, Some(Ok(3))),
            "the kept service did not take both mounts (two plus the built-in): {added:?}"
        );
        assert!(!refused.created, "the refused launch was added");
        let with_mounts = match refused.error {
            engram_dashboard_agent::types::PtyError::LaunchBlocked(blocked) => blocked.reasons,
            other => panic!("not the library's block: {other:?}"),
        };
        assert!(
            with_mounts.iter().any(|reason| matches!(
                reason,
                BlockReason::Broken { item, reason, .. }
                    if item == "team/bad.yaml" && reason.code == "yaml-syntax"
            )),
            "{with_mounts:?}"
        );
        assert!(
            !with_mounts
                .iter()
                .any(|reason| matches!(reason, BlockReason::LibraryUnavailable { .. })),
            "the manager does not see the kept service's mounts: {with_mounts:?}"
        );
    }
}

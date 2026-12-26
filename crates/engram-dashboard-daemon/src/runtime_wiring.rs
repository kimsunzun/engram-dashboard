//! The plugin runtime store in the daemon (ADR-0469): what the store is told at start ([`RuntimeBoot`] — the install's host
//! lock and `<data>/daemon/config/runtime.toml` in production), starting it with its pushes to every connection
//! ([`start_runtime`]), the background install after `daemon.json` is published ([`RuntimeHandle::prefetch`] — one GC, then
//! `ensure`), the bounded stop ([`RuntimeHandle::stop`]), and the store as the manager reads it ([`DaemonRuntime`], the
//! agent's runtime port). The store takes one change listener: the connections' push and the port's subscribers share it
//! through the port's fan-out. A release's boot also hands the store the install's bundle ([`BUNDLE_DIR`] beside the
//! exe) as the only install source of the built-ins (never a download), and a data folder that overlaps it does not
//! start the store (ADR-0516).
//!
//! The test seam lives here too, behind the `runtime-fixtures` feature only (`Cargo.toml`): `base_url_override` and
//! `demands_override`, the environment variables [`PREFETCH_ENV`] and [`TEST_LOCK_ENV`] — read only by a daemon built with that
//! feature, and reaching only a daemon spawned with an inherited environment, never the WMI launch — and [`FIXTURE_MARKER`],
//! the bytes a test finds in such an exe before it runs one.
// ADR-0469

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use engram_dashboard_agent::commands::{NoRuntime, RuntimeStatusHost};
use engram_dashboard_agent::runtime::demand::RuntimeDemand;
use engram_dashboard_agent::runtime::fetch::{HttpFetcher, ProxySettings};
use engram_dashboard_agent::runtime::layout::LockHash;
use engram_dashboard_agent::runtime::port::{AdapterRuntime, RuntimeListener};
use engram_dashboard_agent::runtime::settings::read_runtime_settings;
use engram_dashboard_agent::runtime::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};
use engram_dashboard_agent::runtime::store::{
    AdapterLaunch, NpmInstaller, RuntimeStore, StoreConfig, StoreSeams, PREFETCH_OFF,
};
use engram_dashboard_base::sync;
use engram_dashboard_base::time::SystemClock;
use engram_dashboard_platform::fs::{is_within, normalize_folder};
use engram_dashboard_plugin_host::HarnessRegistry;

use crate::conn_port::FrameFanout;
use crate::data_dir::{install_root_of, DataLayout, RELEASE_BUILD};

/// The host lock's name in the install folder (`scripts/build-release.ps1` `$HostLockName`).
// ADR-0469
pub const HOST_LOCK_FILE: &str = "runtime.lock.toml";

/// The release's built-in runtime bundle folder in the install folder (`scripts/build-release.ps1` `$RuntimeDirName`).
// ADR-0516
pub const BUNDLE_DIR: &str = "runtime";

/// The daemon's runtime preference file in [`DataLayout::daemon_config_dir`].
pub const RUNTIME_TOML: &str = "runtime.toml";

/// How long the daemon's stop waits for the store's threads before it exits without them.
pub const STOP_WAIT: Duration = Duration::from_secs(5);

/// The start of Node's `Failed` reason when the store could not start; the error's kind follows, never a path or a setting's
/// value (a proxy URL may hold a password).
pub const NOT_STARTED: &str = "the runtime store did not start";

/// `off` = install nothing (every entry `Unavailable("prefetch off")`) — read only under `runtime-fixtures`.
pub const PREFETCH_ENV: &str = "ENGRAM_RUNTIME_PREFETCH";

/// A host lock path that replaces the install's — read only under `runtime-fixtures`; its lock may name a loopback `http`
/// server.
pub const TEST_LOCK_ENV: &str = "ENGRAM_RUNTIME_TEST_LOCK";

/// The bytes a `runtime-fixtures` daemon exe holds and a plain one does not: a test that launches a separately built daemon
/// finds them in the file before it runs it (`src-tauri/tests/stop_smoke.rs`), and `scripts/build-release.ps1` reads this
/// value from this file and refuses to package a daemon that holds it. A `const`: a build that never reads it
/// (every build without the feature) emits no copy.
pub const FIXTURE_MARKER: &str =
    "engram-runtime-fixtures-marker:5d0e7a1c-93b2-4f6e-b8aa-2c41d7f09e63";

/// [`FIXTURE_MARKER`] as a static, read through `black_box` at start ([`keep_fixture_marker`]) so the linker keeps it.
#[cfg(feature = "runtime-fixtures")]
static KEPT_MARKER: &str = FIXTURE_MARKER;

/// Keeps [`FIXTURE_MARKER`] in a `runtime-fixtures` exe; nothing in a plain one. Called once at start.
pub fn keep_fixture_marker() {
    #[cfg(feature = "runtime-fixtures")]
    std::hint::black_box(KEPT_MARKER.as_bytes());
}

/// What the runtime store is told at start.
#[derive(Debug, Clone)]
pub struct RuntimeBoot {
    /// The host lock (`<install>/runtime.lock.toml`); `None` = the install folder is unknown — a build without one.
    pub host_lock: Option<PathBuf>,
    /// The release's built-in runtime bundle (`<install>/runtime`, the store's `StoreConfig::bundle`); `None` = a checkout
    /// run, which downloads.
    pub bundle: Option<PathBuf>,
    /// False = install nothing: every entry is `Unavailable("prefetch off")` and no GC runs.
    pub prefetch: bool,
    /// `runtime.toml`'s `override_dir` — a copy of a store, checked by the store.
    pub override_dir: Option<PathBuf>,
    /// `runtime.toml`'s proxy values; the store's downloader puts them over the environment's.
    pub proxy: ProxySettings,
    /// Replaces the host lock's `base_url` (a loopback `http` server passes).
    #[cfg(feature = "runtime-fixtures")]
    pub base_url_override: Option<url::Url>,
    /// Replaces the plugins' demands; their lock-hash folders join the GC keep set.
    #[cfg(feature = "runtime-fixtures")]
    pub demands_override: Option<Vec<RuntimeDemand>>,
    /// True = the proxy environment variables are ignored (read, then dropped; `proxy` still applies): the lock names a test's loopback
    /// server, which a proxy the test runner's environment names would not reach, or prefetch is off and nothing is
    /// downloaded.
    #[cfg(feature = "runtime-fixtures")]
    pub ignore_env_proxy: bool,
}

impl RuntimeBoot {
    /// Production: [`RuntimeBoot::installed`] for this exe and [`RELEASE_BUILD`]; under `runtime-fixtures` the test
    /// environment variables too ([`RuntimeBoot::with_test_env`]).
    pub fn production(layout: &DataLayout) -> RuntimeBoot {
        let exe = std::env::current_exe().ok();
        let boot = RuntimeBoot::installed(layout, exe.as_deref(), RELEASE_BUILD);
        #[cfg(feature = "runtime-fixtures")]
        let boot = boot.with_test_env();
        boot
    }

    /// The boot of a daemon at `exe` (`None` = its path is unknown): the host lock on its install root
    /// ([`install_root_of`] — the exe's folder for a release), `layout`'s `runtime.toml` (a broken one = one warning and the
    /// defaults), and for a release (`release`) the bundle beside the exe.
    // ADR-0516
    pub fn installed(layout: &DataLayout, exe: Option<&Path>, release: bool) -> RuntimeBoot {
        let settings = read_runtime_settings(&layout.daemon_config_dir().join(RUNTIME_TOML));
        let root = exe.and_then(|exe| install_root_of(exe, release));
        let mut boot = RuntimeBoot::off();
        boot.host_lock = root.as_ref().map(|root| root.join(HOST_LOCK_FILE));
        if release {
            boot.bundle = root.map(|root| root.join(BUNDLE_DIR));
        }
        boot.prefetch = true;
        boot.override_dir = settings.override_dir;
        boot.proxy = settings.proxy;
        boot
    }

    /// Installs nothing, from no lock.
    pub fn off() -> RuntimeBoot {
        RuntimeBoot {
            host_lock: None,
            bundle: None,
            prefetch: false,
            override_dir: None,
            proxy: ProxySettings::default(),
            #[cfg(feature = "runtime-fixtures")]
            base_url_override: None,
            #[cfg(feature = "runtime-fixtures")]
            demands_override: None,
            #[cfg(feature = "runtime-fixtures")]
            ignore_env_proxy: false,
        }
    }

    /// [`PREFETCH_ENV`] = `off` turns prefetch off; [`TEST_LOCK_ENV`] replaces the host lock. Either turns
    /// [`RuntimeBoot::ignore_env_proxy`] on: with prefetch off nothing is downloaded, so a proxy variable the test runner
    /// holds must not be able to fail the store's start.
    #[cfg(feature = "runtime-fixtures")]
    pub fn with_test_env(mut self) -> RuntimeBoot {
        if std::env::var_os(PREFETCH_ENV).is_some_and(|value| value == "off") {
            self.prefetch = false;
            self.ignore_env_proxy = true;
        }
        if let Some(lock) = std::env::var_os(TEST_LOCK_ENV) {
            self.host_lock = Some(PathBuf::from(lock));
            self.ignore_env_proxy = true;
        }
        self
    }
}

/// The folders the store uses.
#[derive(Debug, Clone)]
pub struct RuntimePaths {
    /// `<data>/runtime`.
    pub root: PathBuf,
    /// `<data>/logs` — the npm install logs.
    pub logs: PathBuf,
}

impl RuntimePaths {
    pub fn of(layout: &DataLayout) -> RuntimePaths {
        RuntimePaths {
            root: layout.runtime_dir(),
            logs: layout.logs_dir(),
        }
    }
}

/// What the plugins need from the store: the adapters to install, the lock-hash folders GC keeps, and why GC must not run
/// (`None` = it may) — all from the harness registry ([`RuntimeNeeds::of`]).
#[derive(Debug, Clone, Default)]
pub struct RuntimeNeeds {
    pub demands: Vec<RuntimeDemand>,
    pub keep: BTreeMap<RuntimeKey, LockHash>,
    pub gc_blocker: Option<String>,
}

impl RuntimeNeeds {
    /// Reads the admitted plugins' runtime locks (the registry reads them on the first ask).
    pub fn of(registry: &HarnessRegistry) -> RuntimeNeeds {
        RuntimeNeeds {
            demands: registry.runtime_demands().to_vec(),
            keep: registry.runtime_keep_set().clone(),
            gc_blocker: registry.gc_blocker(),
        }
    }
}

/// The store as the daemon holds it — or, when it could not start, the port that says why.
pub struct RuntimeHandle {
    store: Option<Arc<RuntimeStore>>,
    status: Arc<dyn RuntimeStatusHost>,
    prefetch: bool,
    /// The manager's port over this store, told the demand set [`RuntimeHandle::prefetch`] used.
    port: Option<Arc<DaemonRuntime>>,
    #[cfg(feature = "runtime-fixtures")]
    demands_override: Option<Vec<RuntimeDemand>>,
}

/// The runtime store as the manager reads it — the agent's [`AdapterRuntime`]. Made before the manager, given its store by
///   [`start_runtime`]: the manager is built before the connection registry the store's pushes need exists.
// ADR-0475
pub struct DaemonRuntime {
    /// The started store, or why there is none (`Err` = the reason every adapter is unavailable).
    store: OnceLock<Result<Arc<RuntimeStore>, String>>,
    /// The subscribers of the store's change notices, after the connections' push.
    listeners: Mutex<Vec<Arc<dyn Fn(&RuntimeSnapshot) + Send + Sync>>>,
    /// The demand set [`RuntimeHandle::prefetch`] gave `ensure` — what a retry asks again, so no adapter is dropped.
    demands: Mutex<Option<Vec<RuntimeDemand>>>,
}

/// Why an adapter is unavailable before [`start_runtime`] gave the port its store.
const NOT_STARTED_YET: &str = "the runtime store is not started yet";

impl DaemonRuntime {
    pub fn new() -> Arc<DaemonRuntime> {
        Arc::new(DaemonRuntime {
            store: OnceLock::new(),
            listeners: Mutex::new(Vec::new()),
            demands: Mutex::new(None),
        })
    }

    /// A port with no store at all: every adapter is unavailable for `reason` (the in-process test server's
    ///   [`PREFETCH_OFF`]).
    pub fn without_store(reason: impl Into<String>) -> Arc<DaemonRuntime> {
        let port = DaemonRuntime::new();
        port.give(Err(reason.into()));
        port
    }

    /// The first call wins: a daemon run starts one store.
    fn give(&self, store: Result<Arc<RuntimeStore>, String>) {
        if self.store.set(store).is_err() {
            tracing::warn!("runtime port given a second store; the first is kept");
        }
    }

    /// Hands `snapshot` to every subscriber, none of them called under the list's lock.
    fn notify(&self, snapshot: &RuntimeSnapshot) {
        let listeners = sync::lock(&self.listeners).clone();
        for listener in listeners {
            listener(snapshot);
        }
    }
}

impl AdapterRuntime for DaemonRuntime {
    fn launch(&self, key: &RuntimeKey) -> Result<AdapterLaunch, EntryState> {
        match self.store.get() {
            Some(Ok(store)) => store.adapter_launch(key),
            Some(Err(reason)) => Err(EntryState::Unavailable {
                reason: reason.clone(),
            }),
            None => Err(EntryState::Unavailable {
                reason: NOT_STARTED_YET.to_owned(),
            }),
        }
    }

    fn retry(&self) {
        let Some(Ok(store)) = self.store.get() else {
            return;
        };
        // Before the prefetch there is nothing to retry: the prefetch's `ensure` queues everything.
        if let Some(demands) = sync::lock(&self.demands).as_ref() {
            store.ensure(demands);
        }
    }

    fn subscribe(&self, listener: RuntimeListener) {
        sync::lock(&self.listeners).push(Arc::from(listener));
    }

    fn dead(&self) -> Option<String> {
        match self.store.get() {
            Some(Ok(store)) => store.ended_unplanned(),
            _ => None,
        }
    }
}

/// Starts the store and plugs its pushes into `fanout` (`connection_core::runtime_changed_port`) and `port`'s subscribers —
/// before any install, so no push is missed; nothing is installed until [`RuntimeHandle::prefetch`]. Cheap enough to run
/// before the publish: creating `paths.root`, reading the host lock and starting two threads (the override folder is
/// checked on the worker). Call after the global tracing subscriber is set — the store's threads log through the subscriber
/// current here. A store that cannot start (a bad proxy setting, an unusable `paths.root`) is one warning and a handle
/// whose `runtime.status` answers Node `Failed` with [`NOT_STARTED`] and the error's kind; nothing is pushed, and `port`
/// answers every adapter unavailable with that reason.
pub fn start_runtime(
    paths: RuntimePaths,
    boot: RuntimeBoot,
    port: &Arc<DaemonRuntime>,
    fanout: Arc<dyn FrameFanout>,
) -> RuntimeHandle {
    let prefetch = boot.prefetch;
    #[cfg(feature = "runtime-fixtures")]
    let demands_override = boot.demands_override.clone();
    let root = paths.root.clone();
    match build_store(paths, boot) {
        Ok(store) => {
            let store = Arc::new(store);
            // Plugged before any `ensure` (`RuntimeHandle::prefetch`), so no push is missed (`RuntimeStore::on_change`). The
            //   store takes one listener: the connections' push, then the port's subscribers. The port holds the store, so the
            //   listener holds the port weakly — a strong one would keep the store from ever dropping (its `Drop` cancels).
            let connections = crate::connection_core::runtime_changed_port(fanout);
            let subscribers: Weak<DaemonRuntime> = Arc::downgrade(port);
            store.on_change(move |snapshot| {
                connections(snapshot);
                if let Some(subscribers) = subscribers.upgrade() {
                    subscribers.notify(snapshot);
                }
            });
            port.give(Ok(store.clone()));
            RuntimeHandle {
                status: store.clone(),
                store: Some(store),
                prefetch,
                port: Some(port.clone()),
                #[cfg(feature = "runtime-fixtures")]
                demands_override,
            }
        }
        Err(why) => {
            tracing::warn!(root = %root.display(), "runtime store not started: {why}");
            port.give(Err(format!("{NOT_STARTED}: {why}")));
            RuntimeHandle::not_started(&why)
        }
    }
}

/// The error is its kind only: a [`FetchError`](engram_dashboard_agent::runtime::fetch::FetchError) names no value, and
/// an I/O error is cut to its kind.
fn build_store(paths: RuntimePaths, boot: RuntimeBoot) -> Result<RuntimeStore, String> {
    // ADR-0516: the bundle is a source the store copies from and never writes into; a data folder that is the install
    //   folder (or one placing the store inside the bundle, or the bundle inside the store) would make them share files.
    if boot
        .bundle
        .as_deref()
        .is_some_and(|bundle| overlapping(bundle, &paths.root))
    {
        return Err(STORE_OVERLAPS_BUNDLE.to_owned());
    }
    let env_proxy = ProxySettings::from_env();
    #[cfg(feature = "runtime-fixtures")]
    let env_proxy = if boot.ignore_env_proxy {
        ProxySettings::default()
    } else {
        env_proxy
    };
    let proxy = ProxySettings::effective(&boot.proxy, &env_proxy);
    let fetcher = fetcher(&proxy).map_err(|e| e.to_string())?;
    let config = StoreConfig {
        root: paths.root,
        host_lock: boot.host_lock,
        log_dir: paths.logs,
        override_dir: boot.override_dir,
        prefetch: boot.prefetch,
        fetcher: Arc::new(fetcher.clone()),
        installer: Arc::new(NpmInstaller::new(fetcher)),
        clock: Arc::new(SystemClock),
        parent_env: std::env::vars_os().collect::<Vec<(OsString, OsString)>>(),
        bundle: boot.bundle,
    };
    #[allow(unused_mut)]
    let mut seams = StoreSeams::default();
    #[cfg(feature = "runtime-fixtures")]
    {
        seams.base_url = boot.base_url_override;
    }
    start_store(config, seams).map_err(|e| e.kind().to_string())
}

/// Why a release's store does not start when its store and its bundle overlap — the data folder is the install folder, or
/// one of the two folders holds the other.
pub const STORE_OVERLAPS_BUNDLE: &str = "the data folder overlaps this install's runtime folder";

/// Whether `a` and `b` are one folder or one holds the other — both spelled by [`spelled`], compared whole components with
/// case folded ([`is_within`]).
fn overlapping(a: &Path, b: &Path) -> bool {
    let (a, b) = (spelled(a), spelled(b));
    is_within(&a, &b) || is_within(&b, &a)
}

/// One spelling for `path` whether or not it exists: made absolute against the working folder, its nearest existing ancestor
/// resolved by the OS (links, case) with the missing rest appended, then the verbatim prefix the OS resolution adds dropped
/// ([`normalize_folder`]) — so a path resolved through the OS and one that could not be compare in one form.
fn spelled(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut rest = Vec::new();
    let mut existing = absolute.as_path();
    let resolved = loop {
        if let Ok(found) = std::fs::canonicalize(existing) {
            break rest.iter().rev().fold(found, |dir, name| dir.join(name));
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name.to_owned());
                existing = parent;
            }
            _ => break absolute.clone(),
        }
    };
    normalize_folder(&resolved).unwrap_or(resolved)
}

/// The production downloader: `https` only, the OS trust store.
#[cfg(not(feature = "runtime-fixtures"))]
fn fetcher(
    proxy: &ProxySettings,
) -> Result<HttpFetcher, engram_dashboard_agent::runtime::fetch::FetchError> {
    HttpFetcher::new(proxy)
}

/// Under `runtime-fixtures`: the production limits and trust store, plus `http` on a loopback IP when the lock names one
/// (the lock parser takes that only from a loopback IP — the agent crate's `test-support`).
#[cfg(feature = "runtime-fixtures")]
fn fetcher(
    proxy: &ProxySettings,
) -> Result<HttpFetcher, engram_dashboard_agent::runtime::fetch::FetchError> {
    HttpFetcher::for_tests(
        proxy,
        engram_dashboard_agent::runtime::fetch::FetchLimits::default(),
        None,
    )
}

#[cfg(not(feature = "runtime-fixtures"))]
fn start_store(config: StoreConfig, _seams: StoreSeams) -> std::io::Result<RuntimeStore> {
    RuntimeStore::new(config)
}

#[cfg(feature = "runtime-fixtures")]
fn start_store(config: StoreConfig, seams: StoreSeams) -> std::io::Result<RuntimeStore> {
    RuntimeStore::new_with_seams(config, seams)
}

impl RuntimeHandle {
    /// A handle without a store: `runtime.status` answers Node `Unavailable(reason)`; [`RuntimeHandle::prefetch`] and
    /// [`RuntimeHandle::stop`] do nothing. The in-process test server uses it with [`PREFETCH_OFF`].
    pub fn without_store(reason: impl Into<String>) -> RuntimeHandle {
        RuntimeHandle::storeless(NoRuntime::new(reason))
    }

    /// The in-process test server's handle: no store, `runtime.status` = `Unavailable("prefetch off")`.
    pub fn prefetch_off() -> RuntimeHandle {
        RuntimeHandle::without_store(PREFETCH_OFF)
    }

    /// A store that could not start: `runtime.status` answers Node `Failed` with [`NOT_STARTED`] and `why`.
    fn not_started(why: &str) -> RuntimeHandle {
        RuntimeHandle::storeless(NoRuntime::failed(format!("{NOT_STARTED}: {why}")))
    }

    fn storeless(status: NoRuntime) -> RuntimeHandle {
        RuntimeHandle {
            store: None,
            status: Arc::new(status),
            prefetch: false,
            port: None,
            #[cfg(feature = "runtime-fixtures")]
            demands_override: None,
        }
    }

    /// `runtime.status`'s port.
    pub fn status_port(&self) -> Arc<dyn RuntimeStatusHost> {
        self.status.clone()
    }

    /// The store, when it started.
    pub fn store(&self) -> Option<&Arc<RuntimeStore>> {
        self.store.as_ref()
    }

    /// Queues one GC — removing nothing unless `needs.gc_blocker` is `None` (a complete scan, every lock read) — then
    /// `ensure(needs.demands)`; both run on the store's worker, so this returns at once. With prefetch off only the
    /// `ensure` (every entry `Unavailable("prefetch off")`): the test seam removes nothing either. Call after `daemon.json` is
    /// published (`lib.rs` 8.6) and once per start.
    /// ★A second GC trigger in one daemon run must first add the in-use set★ (`RuntimeStore::gc`); the bundle copy is not
    ///   one (ADR-0516).
    pub fn prefetch(&self, needs: RuntimeNeeds) {
        let Some(store) = &self.store else {
            return;
        };
        #[allow(unused_mut)]
        let mut needs = needs;
        #[cfg(feature = "runtime-fixtures")]
        if let Some(demands) = &self.demands_override {
            use engram_dashboard_agent::runtime::demand::DemandLock;
            for demand in demands {
                if let DemandLock::Locked { lock_hash, .. } = &demand.lock {
                    needs.keep.insert(demand.key.clone(), *lock_hash);
                }
            }
            needs.demands = demands.clone();
        }
        if self.prefetch {
            // The worker answers on this channel and logs the outcome; nobody waits for it.
            drop(store.gc(needs.gc_blocker, needs.keep));
        } else {
            tracing::info!("runtime gc skipped: prefetch off");
        }
        // Told to the port after the GC is queued (a retry never runs ahead of it) and before `ensure` (a subscriber that hears
        //   of a failure and retries asks for this same set).
        if let Some(port) = &self.port {
            *sync::lock(&port.demands) = Some(needs.demands.clone());
        }
        store.ensure(&needs.demands);
    }

    /// Tells the store's threads to stop and returns at once ([`RuntimeStore::cancel`]); a download or an npm install in
    /// progress winds down while the caller does other work. Calling it again, or [`RuntimeHandle::stop`] after it, is
    /// harmless.
    pub fn cancel(&self) {
        if let Some(store) = &self.store {
            store.cancel();
        }
    }

    /// Stops the store's threads, waiting at most [`STOP_WAIT`]: `cancel()`, then `wait_exit` on a plain std thread
    /// the caller awaits — not `spawn_blocking`, whose task the tokio runtime would wait for when it drops at the end of
    /// `main`. On a timeout one warning, and the daemon exits anyway: neither that thread nor the store's own (detached)
    /// threads hold the process.
    pub async fn stop(&self) {
        let Some(store) = &self.store else {
            return;
        };
        store.cancel();
        let (done, waited) = tokio::sync::oneshot::channel();
        let waiter = store.clone();
        let spawned = std::thread::Builder::new()
            .name("runtime-stop".into())
            .spawn(move || {
                // The receiver may be gone (the daemon's stop moved on); nothing to tell then.
                let _ = done.send(waiter.wait_exit(STOP_WAIT));
            });
        if let Err(e) = spawned {
            tracing::warn!("runtime store stop not awaited: {e}");
            return;
        }
        match waited.await {
            Ok(true) => tracing::debug!("runtime store stopped"),
            Ok(false) | Err(_) => tracing::warn!(
                "runtime store still busy after {}s; exiting without it",
                STOP_WAIT.as_secs()
            ),
        }
    }
}

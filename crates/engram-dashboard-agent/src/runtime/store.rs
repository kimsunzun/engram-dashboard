//! The runtime store (ADR-0469): the pinned Node.js and the demanded adapters, kept installed under `<data>/runtime/` by a
//! worker thread and reported to one listener by a second thread.
//!
//! - The worker (`runtime-store`) empties `.tmp/` first, then does one job at a time: a GC, then Node, then each
//!   demanded adapter in demand order. [`RuntimeStore::ensure`] only queues; a `Failed` entry is tried again only by a
//!   later `ensure` naming it, and an `Unavailable` one only when its demand changed.
//! - An entry is taken from the first place that has it ready: the user's override copy (read-only, contents not
//!   re-hashed), the store's own folder, then an install — a download, or with [`StoreConfig::bundle`] a copy from the
//!   release's bundle for Node and each bundled-only demand, which never falls back to a download (ADR-0516). A folder is
//!   ready only with a ready marker that names this host's pins, and only the store writes one; a store folder without
//!   one is moved into `.tmp/` before the install renames the new one in.
//! - The listener runs on `runtime-notify`, never on the worker, as `notify::Coalescer` says; so a push and the settle
//!   push go out while the worker is blocked in a download.
//! - Both threads are detached: process exit never waits for them. [`RuntimeStore::cancel`] stops both without waiting,
//!   and [`RuntimeStore::wait_exit`] waits until both have ended. The worker first finishes the step it is in: a download
//!   request or read (bounded as the `fetch.rs` header says), one npm poll (`npm.rs`), one archive chunk or one removal
//!   of a file or folder. Removals stop at the cancel and leave the rest of `.tmp/` to the next start's sweep.
//! - The override folder is checked on the worker, so a slow or dead path there never holds the caller.
//!
//! Caller's part: one store per `<data>/runtime/` (one daemon per data folder), and nothing else writes there.
// ADR-0469

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use engram_dashboard_base::file::read_capped_bytes;
use engram_dashboard_base::sync::{lock, wait_timeout};
use engram_dashboard_base::time::{now_epoch_ms, Clock};
use engram_dashboard_platform::fs::{is_within, open_final, rename_no_replace};
use engram_dashboard_platform::os::runtime_platform_key;

use super::bundle::{
    bundle_path, damaged, mismatched, missing, stage_archive, tree_count, BundleManifest,
    StageError, TreeCount, TreeError,
};
use super::cancel::Cancel;
use super::demand::{DemandLock, DemandSource, RuntimeDemand};
use super::fetch::{FetchError, FetchFailure, FetchTarget, HttpFetcher};
use super::gc::{self, GcOutcome, Halt, Keep, RENAME_RETRY};
use super::layout::{LockHash, ReadyMarker, StoreLayout};
use super::lock::{check_base_url, shown, AdapterLock, HostLock, NodeArtifact, NpmHost, Registry};
use super::notify::{Coalescer, Entry};
use super::npm::{NpmError, NpmJob, NpmSeams, NpmTool};
use super::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot, SnapshotCell};
use super::unpack::{unpack, ArchiveFormat, UnpackError};

/// Why an entry is `Unavailable` when the build ships no lock for it (a release packaged without its locks).
pub const NO_LOCK: &str = "no runtime.lock.toml in this build";

/// Why every entry is `Unavailable` when the store was told to install nothing.
pub const PREFETCH_OFF: &str = "prefetch off";

/// The largest host lock and ready marker read.
const MAX_SMALL_FILE_BYTES: u64 = 64 * 1024;

/// Downloads the pinned Node.js archive — [`HttpFetcher`] in production, whose contract the store relies on: the
/// destination appears only after its hash matched, and a failure leaves no file behind.
pub trait Fetcher: Send + Sync {
    fn fetch(
        &self,
        target: &FetchTarget,
        dest: &Path,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<u64, FetchError>;
}

impl Fetcher for HttpFetcher {
    fn fetch(
        &self,
        target: &FetchTarget,
        dest: &Path,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<u64, FetchError> {
        HttpFetcher::fetch(self, target, dest, progress, cancel)
    }
}

/// Installs one adapter — [`NpmInstaller`] in production, whose contract the store relies on: `Ok` is
/// `job.layout.adapter_dir(job.key, job.expected_lock)`, holding the `bin` and the ready marker.
pub trait Installer: Send + Sync {
    fn install(
        &self,
        job: &NpmJob<'_>,
        cancel: &Cancel,
        progress: &mut dyn FnMut(EntryState),
    ) -> Result<PathBuf, NpmError>;
}

/// The production installer: the offline npm install (`npm::npm_install`) over the store's downloader.
pub struct NpmInstaller {
    fetcher: HttpFetcher,
    seams: NpmSeams,
}

impl NpmInstaller {
    pub fn new(fetcher: HttpFetcher) -> NpmInstaller {
        NpmInstaller {
            fetcher,
            seams: NpmSeams::default(),
        }
    }

    /// With the npm install's test seams.
    #[cfg(feature = "test-support")]
    pub fn with_seams(fetcher: HttpFetcher, seams: NpmSeams) -> NpmInstaller {
        NpmInstaller { fetcher, seams }
    }
}

impl Installer for NpmInstaller {
    fn install(
        &self,
        job: &NpmJob<'_>,
        cancel: &Cancel,
        progress: &mut dyn FnMut(EntryState),
    ) -> Result<PathBuf, NpmError> {
        super::npm::install(job, &self.fetcher, cancel, progress, &self.seams)
    }
}

pub struct StoreConfig {
    /// `<data>/runtime`; created when missing, then resolved to its final path once (`gc.rs` header) — the paths the
    /// snapshot shows are under that.
    pub root: PathBuf,
    /// `<install>/runtime.lock.toml`, read once when the store starts; a missing file, or `None` (the install folder is
    /// unknown), is a build without one.
    pub host_lock: Option<PathBuf>,
    /// `<data>/logs` — each adapter install rewrites `runtime-<plugin>+<adapter>.log` there.
    pub log_dir: PathBuf,
    /// `runtime.toml`'s `override_dir` (`settings::read_runtime_settings`).
    pub override_dir: Option<PathBuf>,
    /// False = install nothing: every entry is `Unavailable("prefetch off")` — the daemon's test seam.
    pub prefetch: bool,
    pub fetcher: Arc<dyn Fetcher>,
    pub installer: Arc<dyn Installer>,
    /// The clock of the coalescing and settle timers and of npm's deadline.
    pub clock: Arc<dyn Clock>,
    /// What npm's environment allow-list picks from — this process's environment in production.
    pub parent_env: Vec<(OsString, OsString)>,
    /// `Some(<install>/runtime)` = a release: Node and every [`DemandSource::BundledOnly`] demand come from this bundle
    /// and never from a download, and a missing host lock fails Node with the reinstall reason instead of leaving it
    /// `Unavailable`. `None` = a checkout run: everything downloads as before.
    // ADR-0516
    pub bundle: Option<PathBuf>,
}

/// The store's test seams; production uses none.
// ADR-0469: every field exists only under `test-support`, which no production graph turns on.
#[derive(Default, Clone)]
pub struct StoreSeams {
    /// Replaces unpacking an archive — the Node.js archive, downloaded or bundled, and a bundled adapter's: (archive,
    /// empty staging folder, cancel).
    #[cfg(feature = "test-support")]
    pub unpack: Option<Arc<UnpackFn>>,
    /// Stops each GC delete after its rename into `.tmp/`, as a crash there would.
    #[cfg(feature = "test-support")]
    pub gc_stop_after_rename: bool,
    /// Every state the snapshot took, in order: `None` = Node.
    #[cfg(feature = "test-support")]
    pub journal: Journal,
    /// Called at the named points of a thread — `"notify-before-check"`: `runtime-notify` holds a due snapshot and has
    /// not yet re-checked the cancel; `"adapter-before-finish"`: the worker has an adapter's outcome and has not yet
    /// published it; `"bundle-copy-chunk"`: the worker has staged one more chunk of a bundled archive. A test parks the
    /// thread there.
    #[cfg(feature = "test-support")]
    pub pause: Option<Arc<PauseFn>>,
    /// Replaces the host lock's `base_url` — the daemon's `runtime-fixtures` seam that points a lock at a local server. Checked
    /// as the lock's own `base_url` is (a loopback `http` passes under `test-support`); a refused one makes the lock invalid.
    #[cfg(feature = "test-support")]
    pub base_url: Option<url::Url>,
}

#[cfg(feature = "test-support")]
pub type PauseFn = dyn Fn(&'static str) + Send + Sync;

#[cfg(feature = "test-support")]
pub type UnpackFn = dyn Fn(&Path, &Path, &Cancel) -> Result<(), UnpackError> + Send + Sync;

#[cfg(feature = "test-support")]
pub type Journal = Arc<Mutex<Vec<(Option<RuntimeKey>, EntryState)>>>;

impl StoreSeams {
    fn base_url(&self) -> Option<&url::Url> {
        #[cfg(feature = "test-support")]
        return self.base_url.as_ref();
        #[cfg(not(feature = "test-support"))]
        None
    }

    fn unpack(
        &self,
        format: ArchiveFormat,
        archive: &Path,
        staging: &Path,
        cancel: &Cancel,
    ) -> Result<(), UnpackError> {
        #[cfg(feature = "test-support")]
        if let Some(unpack) = &self.unpack {
            return unpack(archive, staging, cancel);
        }
        unpack(format, archive, staging, cancel)
    }

    fn gc_stop_after_rename(&self) -> bool {
        #[cfg(feature = "test-support")]
        return self.gc_stop_after_rename;
        #[cfg(not(feature = "test-support"))]
        false
    }

    fn pause(&self, point: &'static str) {
        #[cfg(feature = "test-support")]
        if let Some(pause) = &self.pause {
            pause(point);
        }
        let _ = point;
    }

    fn record(&self, entry: &Entry, state: &EntryState) {
        #[cfg(feature = "test-support")]
        lock(&self.journal).push((
            match entry {
                Entry::Node => None,
                Entry::Adapter(key) => Some(key.clone()),
            },
            state.clone(),
        ));
        let _ = (entry, state);
    }
}

/// What a launch of a ready adapter needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterLaunch {
    /// The Node.js executable.
    pub node: PathBuf,
    /// The adapter's entry script (its lock's `bin` inside its install folder).
    pub script: PathBuf,
}

type Listener = dyn Fn(&RuntimeSnapshot) + Send + Sync;

/// The pinned Node.js the host lock names for this host, or why there is none.
// One per store, held for its lifetime: boxing the large variant would save nothing.
#[allow(clippy::large_enum_variant)]
enum HostState {
    /// No `runtime.lock.toml` in this build.
    Missing,
    /// The file could not be read or is not a valid lock: the reason.
    Invalid(String),
    /// A valid lock with no archive for this host: its version (GC keeps it) and the `Unavailable` reason.
    NoBuild { version: String, reason: String },
    Pinned {
        lock: HostLock,
        key: String,
        artifact: NodeArtifact,
        npm_host: NpmHost,
    },
}

impl HostState {
    /// `base_url` = [`StoreSeams::base_url`].
    fn read(path: Option<&Path>, base_url: Option<&url::Url>) -> HostState {
        let Some(path) = path else {
            return HostState::Missing;
        };
        let text = match fs::File::open(path)
            .and_then(|file| engram_dashboard_base::file::read_capped(file, MAX_SMALL_FILE_BYTES))
        {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return HostState::Missing,
            Err(e) => return HostState::Invalid(format!("runtime.lock.toml: {}", e.kind())),
        };
        let mut lock = match HostLock::parse(&text) {
            Ok(lock) => lock,
            Err(e) => return HostState::Invalid(format!("runtime.lock.toml: {e}")),
        };
        if let Some(url) = base_url {
            match check_base_url("the base_url override", url.as_str(), true) {
                Ok(url) => lock.base_url = url,
                Err(e) => return HostState::Invalid(format!("runtime.lock.toml: {e}")),
            }
        }
        let pinned = lock
            .artifact_for_host(
                runtime_platform_key(),
                std::env::consts::OS,
                std::env::consts::ARCH,
            )
            .map(|(key, artifact)| (key.to_owned(), artifact.clone()));
        let version = lock.version.clone();
        match pinned {
            Ok((key, artifact)) => match NpmHost::for_platform_key(&key) {
                Some(npm_host) => HostState::Pinned {
                    lock,
                    key,
                    artifact,
                    npm_host,
                },
                None => HostState::NoBuild {
                    version,
                    reason: format!("the platform key {key} names no OS and arch"),
                },
            },
            Err(state) => HostState::NoBuild {
                version,
                reason: match state {
                    EntryState::Unavailable { reason } => reason,
                    _ => "no Node build for this host".to_owned(),
                },
            },
        }
    }

    /// Node's state before any job: `Queued` when there is something to install. `bundled` = [`StoreConfig::bundle`] is
    /// set.
    fn first_state(&self, bundled: bool) -> EntryState {
        match self {
            // ADR-0516: a release ships its host lock; without it the install is incomplete.
            HostState::Missing if bundled => EntryState::Failed {
                reason: missing("runtime.lock.toml"),
                url: None,
            },
            HostState::Missing => EntryState::Unavailable {
                reason: NO_LOCK.to_owned(),
            },
            HostState::Invalid(reason) => EntryState::Failed {
                reason: reason.clone(),
                url: None,
            },
            HostState::NoBuild { reason, .. } => EntryState::Unavailable {
                reason: reason.clone(),
            },
            HostState::Pinned { .. } => EntryState::Queued,
        }
    }
}

struct GcJob {
    blocker: Option<String>,
    keep: BTreeMap<RuntimeKey, LockHash>,
    reply: mpsc::Sender<GcOutcome>,
}

struct State {
    cell: SnapshotCell,
    coalescer: Coalescer,
    /// Set by the first `ensure`: Node is installed only once something asked.
    requested: bool,
    /// The last `ensure`'s demands, in order.
    demands: Vec<RuntimeDemand>,
    gc_jobs: VecDeque<GcJob>,
    /// The Node.js the adapters install and run with, once Node is usable.
    node_tool: Option<NpmTool>,
    /// Each usable adapter's entry script.
    scripts: BTreeMap<RuntimeKey, PathBuf>,
    /// Store folders made ready or found ready in this process — GC keeps them whatever its keep set says.
    used: BTreeSet<PathBuf>,
    listener: Option<Arc<Listener>>,
    /// The worker ended (cancelled, or panicked): a GC asked now is answered at once.
    worker_gone: bool,
    seams: StoreSeams,
    /// [`RuntimeStore::turn_notifier`]: turns asked and turns `runtime-notify` finished.
    #[cfg(feature = "test-support")]
    turns_asked: u64,
    #[cfg(feature = "test-support")]
    turns_done: u64,
}

impl State {
    fn state_of(&self, entry: &Entry) -> Option<&EntryState> {
        let snapshot = self.cell.snapshot();
        match entry {
            Entry::Node => Some(&snapshot.node),
            Entry::Adapter(key) => snapshot
                .adapters
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, state)| state),
        }
    }

    /// True when the state changed; the caller then wakes `runtime-notify`.
    fn set(&mut self, entry: Entry, state: EntryState, now: Instant) -> bool {
        let old = self.state_of(&entry).cloned();
        let changed = match &entry {
            Entry::Node => self.cell.set_node(state.clone()),
            Entry::Adapter(key) => self.cell.set_adapter(key.clone(), state.clone()),
        };
        if changed {
            self.seams.record(&entry, &state);
            let old = old.unwrap_or(EntryState::Queued);
            self.coalescer.changed(entry, &old, &state, now);
        }
        changed
    }

    /// Answers every queued GC: the worker will not run it.
    fn answer_gc_jobs(&mut self, reason: &str) {
        for job in self.gc_jobs.drain(..) {
            // The caller need not wait for it.
            let _ = job.reply.send(GcOutcome::Skipped {
                reason: reason.to_owned(),
            });
        }
    }

    fn demand(&self, key: &RuntimeKey) -> Option<&RuntimeDemand> {
        self.demands.iter().find(|d| d.key == *key)
    }

    fn downloading(&self) -> Vec<Entry> {
        let snapshot = self.cell.snapshot();
        let node = matches!(snapshot.node, EntryState::Downloading { .. }).then_some(Entry::Node);
        node.into_iter()
            .chain(
                snapshot
                    .adapters
                    .iter()
                    .filter(|(_, state)| matches!(state, EntryState::Downloading { .. }))
                    .map(|(key, _)| Entry::Adapter(key.clone())),
            )
            .collect()
    }
}

struct Inner {
    state: Mutex<State>,
    /// Wakes the worker: new work or the cancel.
    work: Condvar,
    /// Wakes `runtime-notify`: a change or the cancel.
    wake_notify: Condvar,
    #[cfg(feature = "test-support")]
    turned: Condvar,
    cancel: Cancel,
    clock: Arc<dyn Clock>,
}

/// How many of the two threads have ended.
#[derive(Default)]
struct Exits {
    ended: Mutex<usize>,
    changed: Condvar,
    /// [`RuntimeStore::exit_waiters`]: callers inside [`RuntimeStore::wait_exit`].
    #[cfg(feature = "test-support")]
    waiters: std::sync::atomic::AtomicUsize,
}

/// One caller inside [`RuntimeStore::wait_exit`], counted until it returns.
#[cfg(feature = "test-support")]
struct ExitWaiter<'a>(&'a Exits);

#[cfg(feature = "test-support")]
impl ExitWaiter<'_> {
    fn enter(exits: &Exits) -> ExitWaiter<'_> {
        exits
            .waiters
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        ExitWaiter(exits)
    }
}

#[cfg(feature = "test-support")]
impl Drop for ExitWaiter<'_> {
    fn drop(&mut self) {
        self.0
            .waiters
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Counts its thread as ended on drop — a panic included.
struct ExitSignal(Arc<Exits>);

impl Drop for ExitSignal {
    fn drop(&mut self) {
        *lock(&self.0.ended) += 1;
        self.0.changed.notify_all();
    }
}

/// The worker's end: answers the GCs it will not run, then counts the thread as ended — on a panic too.
struct WorkerEnd {
    inner: Arc<Inner>,
    _exit: ExitSignal,
}

impl Drop for WorkerEnd {
    fn drop(&mut self) {
        let mut s = lock(&self.inner.state);
        s.worker_gone = true;
        let reason = if self.inner.cancel.is_cancelled() {
            "cancelled"
        } else {
            "the runtime store worker ended"
        };
        s.answer_gc_jobs(reason);
    }
}

pub struct RuntimeStore {
    inner: Arc<Inner>,
    prefetch: bool,
    exits: Arc<Exits>,
}

impl RuntimeStore {
    /// Reads the host lock, checks the override folder and starts both threads. The no-lock, no-build, prefetch-off and
    /// refused-override lines are logged here, once.
    pub fn new(config: StoreConfig) -> io::Result<RuntimeStore> {
        RuntimeStore::start(config, StoreSeams::default())
    }

    /// [`RuntimeStore::new`] with test seams.
    #[cfg(feature = "test-support")]
    pub fn new_with_seams(config: StoreConfig, seams: StoreSeams) -> io::Result<RuntimeStore> {
        RuntimeStore::start(config, seams)
    }

    fn start(config: StoreConfig, seams: StoreSeams) -> io::Result<RuntimeStore> {
        fs::create_dir_all(&config.root)?;
        // ADR-0469: resolved once, so a root that is a link (a store moved to another drive) is used at its target and
        //   the link checks of GC and the sweep start below it.
        let layout = StoreLayout::new(dunce::canonicalize(&config.root)?);
        let host = HostState::read(config.host_lock.as_deref(), seams.base_url());
        let bundled = config.bundle.is_some();
        match &host {
            HostState::Missing if bundled => {
                tracing::warn!(path = ?config.host_lock, "runtime lock missing from this release")
            }
            HostState::Missing => {
                tracing::info!(path = ?config.host_lock, "runtime lock missing; nothing to install")
            }
            HostState::Invalid(reason) => {
                tracing::warn!(path = ?config.host_lock, "runtime lock not valid: {reason}")
            }
            HostState::NoBuild { reason, .. } => {
                tracing::info!("runtime has no Node build for this host: {reason}")
            }
            HostState::Pinned { .. } => {}
        }
        let first = if config.prefetch {
            host.first_state(bundled)
        } else {
            tracing::info!("runtime prefetch off");
            EntryState::Unavailable {
                reason: PREFETCH_OFF.to_owned(),
            }
        };
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                cell: SnapshotCell::new(first),
                coalescer: Coalescer::default(),
                requested: false,
                demands: Vec::new(),
                gc_jobs: VecDeque::new(),
                node_tool: None,
                scripts: BTreeMap::new(),
                used: BTreeSet::new(),
                listener: None,
                worker_gone: false,
                seams: seams.clone(),
                #[cfg(feature = "test-support")]
                turns_asked: 0,
                #[cfg(feature = "test-support")]
                turns_done: 0,
            }),
            work: Condvar::new(),
            wake_notify: Condvar::new(),
            #[cfg(feature = "test-support")]
            turned: Condvar::new(),
            cancel: Cancel::new(),
            clock: config.clock.clone(),
        });
        let worker = Worker {
            inner: inner.clone(),
            layout,
            override_dir: config.override_dir,
            overlay: None,
            host,
            bundle: config.bundle,
            log_dir: config.log_dir,
            fetcher: config.fetcher,
            installer: config.installer,
            parent_env: config.parent_env,
            seams,
        };
        let exits = Arc::new(Exits::default());
        // The threads log through the caller's subscriber (a test's scoped one); in production that is the global one.
        let dispatch = tracing::dispatcher::get_default(|d| d.clone());
        {
            let end = WorkerEnd {
                inner: inner.clone(),
                _exit: ExitSignal(exits.clone()),
            };
            let dispatch = dispatch.clone();
            std::thread::Builder::new()
                .name("runtime-store".into())
                .spawn(move || {
                    let _end = end;
                    tracing::dispatcher::with_default(&dispatch, || worker.run());
                })?;
        }
        let notifier = {
            let exit = ExitSignal(exits.clone());
            let inner = inner.clone();
            std::thread::Builder::new()
                .name("runtime-notify".into())
                .spawn(move || {
                    let _exit = exit;
                    tracing::dispatcher::with_default(&dispatch, || run_notifier(&inner));
                })
        };
        let store = RuntimeStore {
            inner,
            prefetch: config.prefetch,
            exits,
        };
        // Dropping the store cancels the worker, which already runs.
        notifier?;
        Ok(store)
    }

    /// Makes sure Node and `demands` are installed, in the background; idempotent. Adapters missing from `demands` leave
    /// the snapshot. A `Failed` entry is tried again; an entry being installed is not started twice.
    pub fn ensure(&self, demands: &[RuntimeDemand]) {
        let now = self.inner.clock.now();
        let mut s = lock(&self.inner.state);
        let mut changed = false;
        let wanted: BTreeSet<&RuntimeKey> = demands.iter().map(|d| &d.key).collect();
        let dropped: Vec<RuntimeKey> = s
            .cell
            .snapshot()
            .adapters
            .iter()
            .map(|(key, _)| key.clone())
            .filter(|key| !wanted.contains(key))
            .collect();
        if s.cell.retain_adapters(|key| wanted.contains(key)) {
            for key in dropped {
                s.scripts.remove(&key);
                s.coalescer.dropped(&Entry::Adapter(key));
            }
            changed = true;
        }
        if self.prefetch {
            s.requested = true;
            if matches!(s.cell.snapshot().node, EntryState::Failed { .. }) {
                changed |= s.set(Entry::Node, EntryState::Queued, now);
            }
        }
        for demand in demands {
            let entry = Entry::Adapter(demand.key.clone());
            let next = if !self.prefetch {
                Some(EntryState::Unavailable {
                    reason: PREFETCH_OFF.to_owned(),
                })
            } else {
                let same = s.demand(&demand.key) == Some(demand);
                match s.state_of(&entry) {
                    None | Some(EntryState::Failed { .. }) => Some(EntryState::Queued),
                    Some(EntryState::Ready { .. })
                    | Some(EntryState::Override { .. })
                    | Some(EntryState::Unavailable { .. })
                        if !same =>
                    {
                        Some(EntryState::Queued)
                    }
                    // Queued, or being installed: the worker picks up a changed demand when it finishes.
                    _ => None,
                }
            };
            if let Some(next) = next {
                if next == EntryState::Queued {
                    s.scripts.remove(&demand.key);
                }
                changed |= s.set(entry, next, now);
            }
        }
        s.demands = demands.to_vec();
        if changed {
            self.inner.wake_notify.notify_one();
        }
        self.inner.work.notify_one();
    }

    pub fn snapshot(&self) -> RuntimeSnapshot {
        lock(&self.inner.state).cell.snapshot().clone()
    }

    /// Calls `listener` on `runtime-notify`, never on the worker, with the store's latest snapshot whenever a push is due
    /// (`notify::Coalescer`). Each push carries the latest snapshot, not every state in between: states a burst of changes
    /// passed through may never be pushed, and the 250 ms rule limits how often a download count is pushed, not what a
    /// push holds. The latest snapshot always holds each entry's current state — its terminal state once reached, its
    /// latest count while downloading — and a receiver that needs it now asks [`RuntimeStore::snapshot`]. Register before
    /// the first [`RuntimeStore::ensure`] so no push is missed. After [`RuntimeStore::cancel`] a call whose cancel check
    /// had passed may still start, and one in progress may still finish; none starts after [`RuntimeStore::wait_exit`]
    /// returned true. One listener per store; `false` = one was already set.
    pub fn on_change(&self, listener: impl Fn(&RuntimeSnapshot) + Send + Sync + 'static) -> bool {
        let mut s = lock(&self.inner.state);
        if s.listener.is_some() {
            return false;
        }
        s.listener = Some(Arc::new(listener));
        true
    }

    /// The Node.js and entry script of `key` when both are usable; otherwise its state (`Unavailable` when no demand
    /// names it).
    pub fn adapter_launch(&self, key: &RuntimeKey) -> Result<AdapterLaunch, EntryState> {
        let s = lock(&self.inner.state);
        let state = s
            .state_of(&Entry::Adapter(key.clone()))
            .cloned()
            .unwrap_or_else(|| EntryState::Unavailable {
                reason: "no plugin demands it".to_owned(),
            });
        match (&s.node_tool, s.scripts.get(key)) {
            (Some(tool), Some(script)) if state.usable() => Ok(AdapterLaunch {
                node: tool.node.clone(),
                script: script.clone(),
            }),
            _ => Err(state),
        }
    }

    /// Queues a GC ahead of any install not yet begun. It removes nothing unless `blocker` is `None` (the plugin side
    /// allows it: `HarnessRegistry::gc_blocker`) and the host lock is present and valid; then it keeps `keep` (the
    /// lock-hash folder of each adapter key of every admitted plugin — `HarnessRegistry::runtime_keep_set`), the pinned
    /// Node and every store folder this process found or made ready. One info line names what it removed or why it
    /// skipped; the outcome also goes to the receiver. A GC not yet begun is answered without running after a cancel —
    /// `Skipped("cancelled")` — and once the worker ended otherwise (a panic) — `Skipped("the runtime store worker
    /// ended")`. A cancel during the GC's planning walk answers `Skipped("cancelled")` too.
    /// ★A second GC trigger in one daemon run must first add the in-use set★: a running agent's adapter is safe today only
    ///   because this process's folders are always kept. The bundle copy is a step of the Node and adapter jobs, not a
    ///   trigger (ADR-0516).
    pub fn gc(
        &self,
        blocker: Option<String>,
        keep: BTreeMap<RuntimeKey, LockHash>,
    ) -> mpsc::Receiver<GcOutcome> {
        let (reply, outcome) = mpsc::channel();
        let mut s = lock(&self.inner.state);
        s.gc_jobs.push_back(GcJob {
            blocker,
            keep,
            reply,
        });
        if self.inner.cancel.is_cancelled() {
            s.answer_gc_jobs("cancelled");
        } else if s.worker_gone {
            s.answer_gc_jobs("the runtime store worker ended");
        }
        drop(s);
        self.inner.work.notify_one();
        outcome
    }

    /// Stops both threads and returns at once, never waiting for a listener: the worker at its next cancel check,
    /// `runtime-notify` at its cancel check right before each listener call. A call whose check passed before this may
    /// still start after it returns, and one in progress may still finish; no call starts after
    /// [`RuntimeStore::wait_exit`] returned true. A listener may call it.
    pub fn cancel(&self) {
        self.inner.cancel.cancel();
        {
            // Under the state lock, so a thread between its cancel check and its wait cannot miss the wake-up.
            let _s = lock(&self.inner.state);
            self.inner.work.notify_all();
            self.inner.wake_notify.notify_all();
            #[cfg(feature = "test-support")]
            self.inner.turned.notify_all();
        }
    }

    /// Why the store stopped working on its own — the worker or `runtime-notify` ended without a [`RuntimeStore::cancel`]
    ///   (a panic); `None` while both run, and after a cancel whatever ended before it.
    pub fn ended_unplanned(&self) -> Option<String> {
        // Read before the cancel flag: a thread that ends because of a cancel ends after the flag is set.
        let ended = *lock(&self.exits.ended);
        if ended == 0 || self.inner.cancel.is_cancelled() {
            return None;
        }
        Some(format!("{ended} of the runtime store's 2 threads ended"))
    }

    /// Waits up to `timeout` for both threads to end — a listener call in progress included; true once both have. Call
    /// after [`RuntimeStore::cancel`]. Callers on several threads each wait their own `timeout`.
    pub fn wait_exit(&self, timeout: Duration) -> bool {
        let ended = lock(&self.exits.ended);
        // Counted under the lock the wait releases: a test that sees the count knows this caller is waiting or about to.
        #[cfg(feature = "test-support")]
        let _waiting = ExitWaiter::enter(&self.exits);
        let (ended, _) = self
            .exits
            .changed
            .wait_timeout_while(ended, timeout, |ended| *ended < 2)
            .unwrap_or_else(PoisonError::into_inner);
        *ended >= 2
    }

    /// Callers inside [`RuntimeStore::wait_exit`] now — lets a test call it beside one that is already waiting.
    #[cfg(feature = "test-support")]
    pub fn exit_waiters(&self) -> usize {
        self.exits.waiters.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Threads inside a cancellable wait now (a download's backoff, a busy-rename pause) — lets a test cancel once one
    /// began.
    #[cfg(feature = "test-support")]
    pub fn cancel_waiters(&self) -> usize {
        self.inner.cancel.waiters()
    }

    /// Wakes `runtime-notify` and returns once it has run a whole turn after the wake-up: delivered what was due on the
    /// store's clock and gone back to waiting — the checkpoint a test asserts "nothing was pushed" at after moving a
    /// manual clock. Returns at once after a cancel.
    #[cfg(feature = "test-support")]
    pub fn turn_notifier(&self) {
        let mut s = lock(&self.inner.state);
        s.turns_asked += 1;
        let asked = s.turns_asked;
        self.inner.wake_notify.notify_all();
        while s.turns_done < asked && !self.inner.cancel.is_cancelled() {
            s = self
                .inner
                .turned
                .wait(s)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// [`RuntimeStore::cancel`]: returns at once and the threads end on their own — a listener call whose cancel check had
/// passed may still start or run after the drop.
impl Drop for RuntimeStore {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The override folder as the store uses it: absolute, and outside `root` — both compared as the final paths the OS
/// reports for open handles, so a link, junction or short name cannot hide that it is inside.
// ADR-0469
fn check_override(dir: &Path, root: &Path) -> Result<StoreLayout, String> {
    if !dir.is_absolute() {
        return Err("not an absolute path".to_owned());
    }
    let (_, dir_final) = open_final(dir).map_err(|e| format!("not opened: {}", e.kind()))?;
    let (_, root_final) =
        open_final(root).map_err(|e| format!("the store folder not opened: {}", e.kind()))?;
    if is_within(&dir_final, &root_final) {
        return Err("inside the store folder".to_owned());
    }
    Ok(StoreLayout::new(dir_final))
}

/// `runtime-notify`: pushes the snapshot whenever [`Coalescer`] says one is due, waiting on the store's clock otherwise.
fn run_notifier(inner: &Inner) {
    loop {
        let (snapshot, listener, seams) = {
            let mut s = lock(&inner.state);
            loop {
                if inner.cancel.is_cancelled() {
                    return;
                }
                let now = inner.clock.now();
                if s.coalescer.is_due(now) {
                    let downloading = s.downloading();
                    s.coalescer.pushed(now, downloading);
                    break;
                }
                #[cfg(feature = "test-support")]
                {
                    s.turns_done = s.turns_asked;
                    inner.turned.notify_all();
                }
                s = match s.coalescer.next_due() {
                    Some(due) => {
                        wait_timeout(&inner.wake_notify, s, due.saturating_duration_since(now)).0
                    }
                    None => inner
                        .wake_notify
                        .wait(s)
                        .unwrap_or_else(PoisonError::into_inner),
                };
            }
            (
                s.cell.snapshot().clone(),
                s.listener.clone(),
                s.seams.clone(),
            )
        };
        seams.pause("notify-before-check");
        if let Some(listener) = listener {
            // A cancel right after this check still sees this call start (`RuntimeStore::cancel`).
            if inner.cancel.is_cancelled() {
                return;
            }
            listener(&snapshot);
        }
    }
}

enum Job {
    Gc(GcJob),
    Node,
    Adapter(RuntimeDemand),
}

/// Why a job step stopped.
enum Stop {
    Cancelled,
    Failed {
        reason: String,
        /// The origin (`scheme://host[:port]`) of the download that failed — never its path.
        url: Option<String>,
    },
}

impl Stop {
    fn failed(reason: impl Into<String>) -> Stop {
        Stop::Failed {
            reason: reason.into(),
            url: None,
        }
    }

    fn fetch(e: FetchError) -> Stop {
        match e.failure() {
            FetchFailure::Cancelled => Stop::Cancelled,
            _ => Stop::Failed {
                url: e.origin().map(str::to_owned),
                reason: e.to_string(),
            },
        }
    }
}

fn halt_stop(halt: Halt, what: &str) -> Stop {
    match halt {
        Halt::Cancelled => Stop::Cancelled,
        Halt::Failed(e) => Stop::failed(format!("{what}: {}", e.kind())),
    }
}

/// A job that stopped because of the cancel.
struct Cancelled;

struct Worker {
    inner: Arc<Inner>,
    layout: StoreLayout,
    /// `runtime.toml`'s `override_dir`, checked when the worker starts into [`Worker::overlay`].
    override_dir: Option<PathBuf>,
    overlay: Option<StoreLayout>,
    host: HostState,
    /// [`StoreConfig::bundle`].
    bundle: Option<PathBuf>,
    log_dir: PathBuf,
    fetcher: Arc<dyn Fetcher>,
    installer: Arc<dyn Installer>,
    parent_env: Vec<(OsString, OsString)>,
    seams: StoreSeams,
}

impl Worker {
    fn run(mut self) {
        self.overlay = self.override_dir.take().and_then(|dir| {
            match check_override(&dir, self.layout.root()) {
                Ok(overlay) => Some(overlay),
                Err(why) => {
                    tracing::warn!(path = ?dir, "runtime override refused: {why}");
                    None
                }
            }
        });
        gc::sweep_tmp(&self.layout, &self.inner.cancel);
        while let Some(job) = self.next_job() {
            let done = match job {
                Job::Gc(job) => {
                    self.gc(job);
                    Ok(())
                }
                Job::Node => self.node(),
                Job::Adapter(demand) => self.adapter(&demand),
            };
            if done.is_err() {
                break;
            }
        }
        tracing::debug!("runtime store worker ended");
    }

    /// The next job, waiting for one; `None` once cancelled. GC jobs go ahead of queued installs. The GCs still queued
    /// then are answered by [`WorkerEnd`].
    fn next_job(&self) -> Option<Job> {
        let mut s = lock(&self.inner.state);
        loop {
            if self.inner.cancel.is_cancelled() {
                return None;
            }
            if let Some(job) = s.gc_jobs.pop_front() {
                return Some(Job::Gc(job));
            }
            if s.requested {
                if s.cell.snapshot().node == EntryState::Queued {
                    return Some(Job::Node);
                }
                let queued = s.demands.iter().find(|d| {
                    s.state_of(&Entry::Adapter(d.key.clone())) == Some(&EntryState::Queued)
                });
                if let Some(demand) = queued {
                    return Some(Job::Adapter(demand.clone()));
                }
            }
            s = self
                .inner
                .work
                .wait(s)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn publish(&self, entry: Entry, state: EntryState) {
        let now = self.inner.clock.now();
        let mut s = lock(&self.inner.state);
        // An adapter a later `ensure` dropped stays out of the snapshot.
        if let Entry::Adapter(key) = &entry {
            if s.demand(key).is_none() {
                return;
            }
        }
        if s.set(entry, state, now) {
            self.inner.wake_notify.notify_one();
        }
    }

    fn gc(&self, job: GcJob) {
        let version = match (&job.blocker, &self.host) {
            (Some(reason), _) => Err(reason.clone()),
            (None, HostState::Missing) => Err(NO_LOCK.to_owned()),
            (None, HostState::Invalid(reason)) => Err(reason.clone()),
            (None, HostState::NoBuild { version, .. }) => Ok(version.as_str()),
            (None, HostState::Pinned { lock, .. }) => Ok(lock.version.as_str()),
        };
        let outcome = match version {
            Err(reason) => GcOutcome::Skipped { reason },
            Ok(node_version) => {
                let used = lock(&self.inner.state).used.clone();
                let keep = Keep {
                    node_version,
                    adapters: &job.keep,
                    used: &used,
                };
                gc::run(
                    &self.layout,
                    &keep,
                    &self.inner.cancel,
                    self.seams.gc_stop_after_rename(),
                )
            }
        };
        match &outcome {
            GcOutcome::Skipped { reason } => tracing::info!("runtime gc skipped: {reason}"),
            GcOutcome::Done { removed, failed } => {
                tracing::info!(removed = ?removed, failed = failed.len(), "runtime gc done")
            }
        }
        // The caller need not wait for it.
        let _ = job.reply.send(outcome);
    }

    /// Makes Node usable or failed.
    fn node(&self) -> Result<(), Cancelled> {
        let HostState::Pinned {
            lock: host_lock,
            key,
            artifact,
            ..
        } = &self.host
        else {
            // Only an invalid lock — or a missing one under a bundle — leaves Node `Failed`, so only it is queued again; it
            //   stays failed.
            self.publish(Entry::Node, self.host.first_state(self.bundle.is_some()));
            return Ok(());
        };
        let want = NodeWant {
            version: &host_lock.version,
            key,
            artifact,
        };
        if let Some(overlay) = &self.overlay {
            let dir = overlay.node_dir(&host_lock.version);
            if let Some(tool) = in_override(want.ready_in(&dir), &dir) {
                tracing::info!(version = %host_lock.version, path = ?dir, "runtime node from override");
                self.node_usable(tool, EntryState::Override { path: dir });
                return Ok(());
            }
        }
        let dir = self.layout.node_dir(&host_lock.version);
        match want.ready_in(&dir) {
            Ok(Some(tool)) => {
                self.node_usable(tool, EntryState::Ready { path: dir });
                return Ok(());
            }
            Ok(None) => {}
            Err(e) => {
                let reason = marker_unreadable(&e);
                tracing::warn!(version = %host_lock.version, "runtime node not checked: {reason}");
                self.publish(Entry::Node, EntryState::Failed { reason, url: None });
                return Ok(());
            }
        }
        match &self.bundle {
            None => {
                tracing::info!(version = %host_lock.version, "runtime node install started");
                match self.install_node(host_lock, &want, &dir) {
                    Ok(tool) => {
                        tracing::info!(version = %host_lock.version, "runtime node installed");
                        self.node_usable(tool, EntryState::Ready { path: dir });
                        Ok(())
                    }
                    Err(Stop::Cancelled) => Err(Cancelled),
                    Err(Stop::Failed { reason, url }) => {
                        tracing::warn!(version = %host_lock.version, "runtime node install failed: {reason}");
                        self.publish(Entry::Node, EntryState::Failed { reason, url });
                        Ok(())
                    }
                }
            }
            // ADR-0516: a release never downloads Node.
            Some(bundle) => match self.copy_node(bundle, &want, &dir) {
                Ok(tool) => {
                    tracing::info!(version = %host_lock.version, "runtime node from bundle");
                    self.node_usable(tool, EntryState::Ready { path: dir });
                    Ok(())
                }
                Err(Stop::Cancelled) => Err(Cancelled),
                Err(Stop::Failed { reason, url }) => {
                    tracing::warn!(version = %host_lock.version, "runtime node bundle copy failed: {reason}");
                    self.publish(Entry::Node, EntryState::Failed { reason, url });
                    Ok(())
                }
            },
        }
    }

    fn node_usable(&self, tool: NpmTool, state: EntryState) {
        {
            let mut s = lock(&self.inner.state);
            if let EntryState::Ready { path } = &state {
                s.used.insert(path.clone());
            }
            s.node_tool = Some(tool);
        }
        self.publish(Entry::Node, state);
    }

    fn install_node(
        &self,
        host_lock: &HostLock,
        want: &NodeWant<'_>,
        dir: &Path,
    ) -> Result<NpmTool, Stop> {
        let cancel = &self.inner.cancel;
        let local = |what: &str, e: io::Error| Stop::failed(format!("{what}: {}", e.kind()));
        let staging = Staging::create(&self.layout.tmp_dir(), "node", cancel)
            .map_err(|e| local("create the staging folder", e))?;
        let target = FetchTarget::node_archive(host_lock, want.artifact).map_err(Stop::fetch)?;
        // ADR-0469: the local name is ours, never the lock's file name.
        let archive = staging.path().join("archive");
        self.publish(
            Entry::Node,
            EntryState::Downloading {
                bytes: 0,
                total: None,
            },
        );
        self.fetcher
            .fetch(
                &target,
                &archive,
                &mut |bytes, total| {
                    self.publish(Entry::Node, EntryState::Downloading { bytes, total })
                },
                cancel,
            )
            .map_err(Stop::fetch)?;
        self.unpack_node(&staging, target.label(), want, dir, None)
    }

    /// Node from the release's bundle: the archive staged and hashed against the host lock's SHA-256, then unpacked from
    /// that staged copy only, its count and bytes compared with the manifest's.
    // ADR-0516
    fn copy_node(&self, bundle: &Path, want: &NodeWant<'_>, dir: &Path) -> Result<NpmTool, Stop> {
        let manifest = BundleManifest::read(bundle).map_err(Stop::failed)?;
        if let Some(what) = manifest.node_mismatch(want.key, want.version, &want.artifact.file) {
            return Err(Stop::failed(mismatched(what)));
        }
        let label = shown(&want.artifact.file);
        let staging = self.stage_bundled(
            Entry::Node,
            &bundle_path(bundle, &want.artifact.file),
            &label,
            &want.artifact.sha256,
        )?;
        self.unpack_node(&staging, &label, want, dir, Some(manifest.node.tree.count))
    }

    /// Unpacks `<staging>/archive` and moves the Node.js in it into `dir` with its ready marker. `bundled` = the count the
    /// bundle's manifest gives the unpacked tree.
    fn unpack_node(
        &self,
        staging: &Staging,
        label: &str,
        want: &NodeWant<'_>,
        dir: &Path,
        bundled: Option<TreeCount>,
    ) -> Result<NpmTool, Stop> {
        let cancel = &self.inner.cancel;
        let local = |what: &str, e: io::Error| Stop::failed(format!("{what}: {}", e.kind()));
        self.publish(Entry::Node, EntryState::Unpacking);
        // The host lock allows only a .zip or a .tar.gz file name.
        let format = ArchiveFormat::of_file(&want.artifact.file)
            .ok_or_else(|| Stop::failed("the Node.js archive is not a .zip or .tar.gz"))?;
        let unpacked = staging.path().join("node");
        fs::create_dir(&unpacked).map_err(|e| local("create the staging folder", e))?;
        self.seams
            .unpack(format, &staging.path().join("archive"), &unpacked, cancel)
            .map_err(|e| match e {
                UnpackError::Cancelled => Stop::Cancelled,
                e => Stop::failed(format!("{label}: {e}")),
            })?;
        // ADR-0516: from a bundle, a missing file or a marker of its own is install damage, as a wrong count is.
        let incomplete = |what: String| match bundled {
            Some(_) => Stop::failed(damaged(&what)),
            None => Stop::failed(what),
        };
        if let Some(expected) = bundled {
            self.check_count(&unpacked, expected, label)?;
        }
        for path in [&want.artifact.node, &want.artifact.npm_cli] {
            if !unpacked.join(path).is_file() {
                return Err(incomplete(format!("{label} has no {}", shown(path))));
            }
        }
        let npm_version = npm_version(&unpacked.join(&want.artifact.npm_cli))
            .ok_or_else(|| Stop::failed(format!("{label}: npm's package.json names no version")))?;
        let marker = ReadyMarker::Node {
            node_version: want.version.to_owned(),
            npm_version: npm_version.clone(),
            artifact_key: want.key.to_owned(),
            archive_sha256: hex(&want.artifact.sha256),
            written_at_ms: u64::try_from(now_epoch_ms()).unwrap_or(0),
        };
        write_marker(&unpacked, &marker).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => {
                incomplete(format!("{label} holds its own ready marker"))
            }
            _ => local("write the ready marker", e),
        })?;
        self.replace(&unpacked, dir)?;
        Ok(want.tool(dir, npm_version))
    }

    /// Stages the bundled archive `source` as `<staging>/archive` under `Verifying`, hashed in the same read, and checks it
    /// against `expected`. `label` names it in a reason.
    // ADR-0516
    fn stage_bundled(
        &self,
        entry: Entry,
        source: &Path,
        label: &str,
        expected: &[u8; 32],
    ) -> Result<Staging, Stop> {
        let cancel = &self.inner.cancel;
        self.publish(entry, EntryState::Verifying);
        let staging = Staging::create(&self.layout.tmp_dir(), "bundle", cancel)
            .map_err(|e| Stop::failed(format!("create the staging folder: {}", e.kind())))?;
        let sha256 = stage_archive(source, &staging.path().join("archive"), cancel, &mut || {
            self.seams.pause("bundle-copy-chunk")
        })
        .map_err(|e| match e {
            StageError::Cancelled => Stop::Cancelled,
            StageError::Missing => Stop::failed(missing(label)),
            StageError::Unreadable(_) | StageError::NotAFile => {
                Stop::failed(damaged(&format!("{label}: {e}")))
            }
            StageError::Local { .. } => Stop::failed(e.to_string()),
        })?;
        if sha256 != *expected {
            return Err(Stop::failed(damaged(&format!(
                "{label}: the bytes do not match the pinned hash"
            ))));
        }
        Ok(staging)
    }

    /// The unpacked tree `dir` holds the files and bytes the bundle's manifest says.
    // ADR-0516
    fn check_count(&self, dir: &Path, expected: TreeCount, label: &str) -> Result<(), Stop> {
        let count = tree_count(dir, &self.inner.cancel).map_err(|e| match e {
            TreeError::Cancelled => Stop::Cancelled,
            e => Stop::failed(format!("{label}: {e}")),
        })?;
        if count != expected {
            return Err(Stop::failed(damaged(&format!(
                "{label}: {} files and {} bytes unpacked, the manifest says {} and {}",
                count.files, count.bytes, expected.files, expected.bytes
            ))));
        }
        Ok(())
    }

    /// Renames `staged` to `dir`, first moving a stale `dir` into `.tmp/`: the rename never replaces.
    fn replace(&self, staged: &Path, dir: &Path) -> Result<(), Stop> {
        self.move_stale(dir)?;
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| Stop::failed(format!("create the store folder: {}", e.kind())))?;
        }
        gc::retry_busy_or_cancel(RENAME_RETRY, &self.inner.cancel, || {
            rename_no_replace(staged, dir)
        })
        .map_err(|halt| halt_stop(halt, "move the install into the store"))
    }

    /// A store folder that is there without a matching marker is moved into `.tmp/` before an install takes its name.
    // ADR-0469: `rename_no_replace` refuses an existing target.
    fn move_stale(&self, dir: &Path) -> Result<(), Stop> {
        match fs::symlink_metadata(dir) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Stop::failed(format!(
                "inspect the store folder: {}",
                e.kind()
            ))),
            Ok(_) => {
                gc::discard(&self.layout, dir, &self.inner.cancel, false)
                    .map_err(|halt| halt_stop(halt, "move the stale folder aside"))?;
                tracing::info!(path = %dir.display(), "runtime folder not ready; moved aside for a reinstall");
                Ok(())
            }
        }
    }

    /// Makes one adapter usable, failed or unavailable.
    fn adapter(&self, demand: &RuntimeDemand) -> Result<(), Cancelled> {
        let (node, tool) = {
            let s = lock(&self.inner.state);
            (s.cell.snapshot().node.clone(), s.node_tool.clone())
        };
        let mut needs_node = false;
        let (state, script) = match (node, tool) {
            // ADR-0516: whatever Node's state, a bundled-only demand without its plugin lock is an incomplete install.
            _ if demand.source == DemandSource::BundledOnly
                && matches!(demand.lock, DemandLock::Missing) =>
            {
                let key = &demand.key;
                tracing::warn!(plugin = %key.plugin(), adapter = %key.adapter(), "runtime adapter lock missing from this release");
                let reason = missing("the plugin's runtime.lock.toml");
                (EntryState::Failed { reason, url: None }, None)
            }
            (EntryState::Unavailable { reason }, _) => (EntryState::Unavailable { reason }, None),
            (node, Some(tool)) if node.usable() => self.adapter_with(demand, &tool)?,
            // Node's job runs before any adapter's, so here it is failed.
            (node, _) => {
                needs_node = true;
                let reason = format!("needs Node: {}", node_reason(&node));
                (EntryState::Failed { reason, url: None }, None)
            }
        };
        self.seams.pause("adapter-before-finish");
        self.finish_adapter(demand, state, script, needs_node);
        Ok(())
    }

    /// The adapter's final state and, when usable, its entry script.
    fn adapter_with(
        &self,
        demand: &RuntimeDemand,
        tool: &NpmTool,
    ) -> Result<(EntryState, Option<PathBuf>), Cancelled> {
        let key = &demand.key;
        let (registry, adapter, lock_hash) = match &demand.lock {
            // A bundled-only demand never gets here without its lock (`Worker::adapter`).
            DemandLock::Missing => {
                let reason = NO_LOCK.to_owned();
                return Ok((EntryState::Unavailable { reason }, None));
            }
            DemandLock::Failed(reason) => {
                tracing::warn!(plugin = %key.plugin(), adapter = %key.adapter(), "runtime adapter lock refused: {reason}");
                let reason = reason.clone();
                return Ok((EntryState::Failed { reason, url: None }, None));
            }
            DemandLock::Locked {
                registry,
                adapter,
                lock_hash,
            } => (registry, adapter, lock_hash),
        };
        // Node is usable only with a pinned host, so this always matches.
        let HostState::Pinned {
            npm_host,
            key: platform,
            ..
        } = &self.host
        else {
            let reason = "needs Node: none pinned for this host".to_owned();
            return Ok((EntryState::Failed { reason, url: None }, None));
        };
        let want = AdapterWant {
            lock_hash,
            adapter,
            npm_host,
        };
        if let Some(overlay) = &self.overlay {
            let dir = overlay.adapter_dir(key, lock_hash);
            if let Some(script) = in_override(want.ready_in(&dir), &dir) {
                tracing::info!(plugin = %key.plugin(), adapter = %key.adapter(), path = ?dir, "runtime adapter from override");
                return Ok((EntryState::Override { path: dir }, Some(script)));
            }
        }
        let dir = self.layout.adapter_dir(key, lock_hash);
        match want.ready_in(&dir) {
            Ok(Some(script)) => return Ok((EntryState::Ready { path: dir }, Some(script))),
            Ok(None) => {}
            Err(e) => {
                let reason = marker_unreadable(&e);
                tracing::warn!(plugin = %key.plugin(), adapter = %key.adapter(), "runtime adapter not checked: {reason}");
                return Ok((EntryState::Failed { reason, url: None }, None));
            }
        }
        let installed = match (demand.source, &self.bundle) {
            (DemandSource::MayDownload, _) => {
                self.install_adapter(demand, registry, &want, tool, &dir)
            }
            (DemandSource::BundledOnly, Some(bundle)) => self
                .copy_adapter(bundle, key, &want, platform, tool, &dir)
                .map(|()| dir.clone()),
            (DemandSource::BundledOnly, None) => Err(Stop::failed(missing("runtime/"))),
        };
        match installed {
            Ok(path) => {
                if demand.source == DemandSource::BundledOnly {
                    tracing::info!(plugin = %key.plugin(), adapter = %key.adapter(), "runtime adapter from bundle");
                }
                let script = path.join(&adapter.bin);
                Ok((EntryState::Ready { path }, Some(script)))
            }
            Err(Stop::Cancelled) => Err(Cancelled),
            Err(Stop::Failed { reason, url }) => {
                match demand.source {
                    DemandSource::MayDownload => {
                        tracing::warn!(plugin = %key.plugin(), adapter = %key.adapter(), "runtime adapter install failed: {reason}")
                    }
                    DemandSource::BundledOnly => {
                        tracing::warn!(plugin = %key.plugin(), adapter = %key.adapter(), "runtime adapter bundle copy failed: {reason}")
                    }
                }
                Ok((EntryState::Failed { reason, url }, None))
            }
        }
    }

    /// The download and offline npm install of one adapter into `dir`.
    fn install_adapter(
        &self,
        demand: &RuntimeDemand,
        registry: &Registry,
        want: &AdapterWant<'_>,
        tool: &NpmTool,
        dir: &Path,
    ) -> Result<PathBuf, Stop> {
        let key = &demand.key;
        let (adapter, npm_host, lock_hash) = (want.adapter, want.npm_host, want.lock_hash);
        self.move_stale(dir).and_then(|()| {
            tracing::info!(plugin = %key.plugin(), adapter = %key.adapter(), "runtime adapter install started");
            let log_path = self.log_dir.join(log_file_name(key));
            let job = NpmJob {
                key,
                plugin_dir: &demand.plugin_dir,
                registry,
                adapter,
                host: npm_host,
                tool,
                layout: &self.layout,
                expected_lock: lock_hash,
                log_path: &log_path,
                parent_env: &self.parent_env,
                clock: &*self.inner.clock,
            };
            let entry = Entry::Adapter(key.clone());
            self.installer
                .install(&job, &self.inner.cancel, &mut |state| {
                    self.publish(entry.clone(), state)
                })
                .map_err(|e| match e {
                    NpmError::Cancelled => Stop::Cancelled,
                    NpmError::Fetch(e) => Stop::fetch(e),
                    e => Stop::failed(e.to_string()),
                })
        })
    }

    /// One adapter from the release's bundle into `dir`: its manifest entry matched against this run first, the archive
    /// staged and hashed against the manifest, unpacked from that staged copy only, its count and bytes compared, then
    /// the ready marker the store writes itself.
    // ADR-0516
    fn copy_adapter(
        &self,
        bundle: &Path,
        key: &RuntimeKey,
        want: &AdapterWant<'_>,
        platform: &str,
        tool: &NpmTool,
        dir: &Path,
    ) -> Result<(), Stop> {
        let cancel = &self.inner.cancel;
        let manifest = BundleManifest::read(bundle).map_err(Stop::failed)?;
        let entry = manifest.adapter(key).ok_or_else(|| {
            Stop::failed(missing(&format!(
                "adapter {}/{}",
                key.plugin(),
                key.adapter()
            )))
        })?;
        let npm_host = want.npm_host.id();
        if let Some(what) = entry.mismatch(
            &manifest,
            platform,
            want.lock_hash,
            want.adapter.omit_optional,
            &npm_host,
            &tool.node_version,
        ) {
            return Err(Stop::failed(mismatched(what)));
        }
        // The file name, short enough for `shown`'s cut; the folders are `adapters/<plugin>/`.
        let label = shown(entry.archive.rsplit('/').next().unwrap_or_default());
        let staging = self.stage_bundled(
            Entry::Adapter(key.clone()),
            &bundle_path(bundle, &entry.archive),
            &label,
            &entry.sha256,
        )?;
        self.publish(Entry::Adapter(key.clone()), EntryState::Unpacking);
        let unpacked = staging.path().join("adapter");
        fs::create_dir(&unpacked)
            .map_err(|e| Stop::failed(format!("create the staging folder: {}", e.kind())))?;
        self.seams
            .unpack(
                ArchiveFormat::TarGz,
                &staging.path().join("archive"),
                &unpacked,
                cancel,
            )
            .map_err(|e| match e {
                UnpackError::Cancelled => Stop::Cancelled,
                e => Stop::failed(format!("{label}: {e}")),
            })?;
        self.check_count(&unpacked, entry.tree.count, &label)?;
        // ADR-0516: a missing entry script or a marker of its own is install damage, as a wrong count is.
        if !unpacked.join(&want.adapter.bin).is_file() {
            return Err(Stop::failed(damaged(&format!(
                "{label} has no {}",
                shown(&want.adapter.bin)
            ))));
        }
        let marker = ReadyMarker::Adapter {
            node_version: entry.node_version.clone(),
            npm_version: entry.npm_version.clone(),
            lock_hash: want.lock_hash.hex(),
            omit_optional: want.adapter.omit_optional,
            platform: npm_host,
            written_at_ms: u64::try_from(now_epoch_ms()).unwrap_or(0),
        };
        write_marker(&unpacked, &marker).map_err(|e| match e.kind() {
            io::ErrorKind::AlreadyExists => {
                Stop::failed(damaged(&format!("{label} holds its own ready marker")))
            }
            kind => Stop::failed(format!("write the ready marker: {kind}")),
        })?;
        self.replace(&unpacked, dir)
    }

    /// Publishes an adapter's final state — unless a later `ensure` dropped it (then nothing), changed its demand, or
    /// queued Node again (or Node got ready) after this adapter failed for want of it (then it is queued again).
    fn finish_adapter(
        &self,
        demand: &RuntimeDemand,
        state: EntryState,
        script: Option<PathBuf>,
        needs_node: bool,
    ) {
        let now = self.inner.clock.now();
        let entry = Entry::Adapter(demand.key.clone());
        let mut s = lock(&self.inner.state);
        if let EntryState::Ready { path } = &state {
            s.used.insert(path.clone());
        }
        let changed = match s.demand(&demand.key) {
            None => false,
            Some(current) if current != demand => s.set(entry, EntryState::Queued, now),
            // An `ensure` that retried Node while this job ran left this adapter queued; it must not end failed.
            Some(_)
                if needs_node && {
                    let node = &s.cell.snapshot().node;
                    *node == EntryState::Queued || node.usable()
                } =>
            {
                s.set(entry, EntryState::Queued, now)
            }
            Some(_) => {
                match script {
                    Some(script) => s.scripts.insert(demand.key.clone(), script),
                    None => s.scripts.remove(&demand.key),
                };
                s.set(entry, state, now)
            }
        };
        if changed {
            self.inner.wake_notify.notify_one();
        }
    }
}

/// Why Node is not usable, for an adapter's `needs Node: …`.
fn node_reason(node: &EntryState) -> String {
    match node {
        EntryState::Failed { reason, .. } | EntryState::Unavailable { reason } => reason.clone(),
        _ => "not installed".to_owned(),
    }
}

/// The pinned Node.js a folder must hold.
struct NodeWant<'a> {
    version: &'a str,
    key: &'a str,
    artifact: &'a NodeArtifact,
}

impl NodeWant<'_> {
    /// The Node.js in `dir` when its marker names this version, host key and archive SHA-256 and both the `node` and
    /// the `npm_cli` files are there — a Node without its npm CLI is not used. `Err` = [`read_marker`]'s.
    fn ready_in(&self, dir: &Path) -> io::Result<Option<NpmTool>> {
        let Some(ReadyMarker::Node {
            node_version,
            npm_version,
            artifact_key,
            archive_sha256,
            ..
        }) = read_marker(dir)?
        else {
            return Ok(None);
        };
        let pins = node_version == self.version
            && artifact_key == self.key
            && archive_sha256 == hex(&self.artifact.sha256);
        let tool = self.tool(dir, npm_version);
        Ok((pins && tool.node.is_file() && tool.npm_cli.is_file()).then_some(tool))
    }

    fn tool(&self, dir: &Path, npm_version: String) -> NpmTool {
        NpmTool {
            node: dir.join(&self.artifact.node),
            npm_cli: dir.join(&self.artifact.npm_cli),
            node_version: self.version.to_owned(),
            npm_version,
        }
    }
}

/// The adapter install a folder must hold.
struct AdapterWant<'a> {
    lock_hash: &'a LockHash,
    adapter: &'a AdapterLock,
    npm_host: &'a NpmHost,
}

impl AdapterWant<'_> {
    /// The entry script in `dir` when its marker names this lock hash, `omit_optional` and host, and the `bin` is a file.
    /// `Err` = [`read_marker`]'s.
    fn ready_in(&self, dir: &Path) -> io::Result<Option<PathBuf>> {
        let Some(ReadyMarker::Adapter {
            lock_hash,
            omit_optional,
            platform,
            ..
        }) = read_marker(dir)?
        else {
            return Ok(None);
        };
        let script = dir.join(&self.adapter.bin);
        Ok((lock_hash == self.lock_hash.hex()
            && omit_optional == self.adapter.omit_optional
            && platform == self.npm_host.id()
            && script.is_file())
        .then_some(script))
    }
}

/// A folder's ready marker; `Ok(None)` = "not ready": missing (on Unix also a file where the folder should be — not a
/// directory), over the size cap or not a marker. Any other read error says nothing about the folder and is `Err` — a
/// good install is not moved aside for it.
fn read_marker(dir: &Path) -> io::Result<Option<ReadyMarker>> {
    let read = fs::File::open(StoreLayout::ready_marker(dir))
        .and_then(|file| read_capped_bytes(file, MAX_SMALL_FILE_BYTES));
    match read {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes).ok()),
        // `read_capped_bytes`' answer for a file over the cap.
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory | io::ErrorKind::InvalidData
            ) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The failure reason of a store entry whose marker could not be read; a later `ensure` tries again.
fn marker_unreadable(e: &io::Error) -> String {
    format!("the ready marker could not be read: {}", e.kind())
}

/// An override entry: one whose marker cannot be read is not used (the store falls back to its own).
fn in_override<T>(ready: io::Result<Option<T>>, dir: &Path) -> Option<T> {
    ready.unwrap_or_else(|e| {
        tracing::debug!(path = ?dir, "runtime override marker not read: {e}");
        None
    })
}

/// The npm log of `key` in the log folder. `+` is outside the key charset (and allowed in file names on every OS), so
/// two keys never share a file.
fn log_file_name(key: &RuntimeKey) -> String {
    format!("runtime-{}+{}.log", key.plugin(), key.adapter())
}

fn write_marker(dir: &Path, marker: &ReadyMarker) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(marker).map_err(io::Error::other)?;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(StoreLayout::ready_marker(dir))
        .and_then(|mut file| io::Write::write_all(&mut file, &bytes))
}

/// The `version` of the npm package whose CLI script is `npm_cli` — npm's layout puts it at `<package>/bin/<script>`.
fn npm_version(npm_cli: &Path) -> Option<String> {
    let manifest = npm_cli.parent()?.parent()?.join("package.json");
    let bytes = fs::File::open(manifest)
        .and_then(|file| read_capped_bytes(file, MAX_SMALL_FILE_BYTES))
        .ok()?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let version = value.get("version")?.as_str()?;
    // It goes into the marker; npm's own versions are plain SemVer.
    (!version.is_empty()
        && version.len() <= 64
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
    .then(|| version.to_owned())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `.tmp/<prefix>-<12 hex>/`, removed on drop — best effort, stopping at the cancel: what is not removed is left for the
/// next start's sweep.
struct Staging {
    dir: PathBuf,
    cancel: Cancel,
}

impl Staging {
    fn create(tmp: &Path, prefix: &str, cancel: &Cancel) -> io::Result<Staging> {
        Ok(Staging {
            dir: gc::unique_dir(tmp, prefix)?,
            cancel: cancel.clone(),
        })
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        match gc::remove_tree(&self.dir, &self.cancel) {
            Ok(()) => {}
            Err(Halt::Cancelled) => {
                tracing::debug!(path = %self.dir.display(), "runtime staging removal cancelled; left for the sweep")
            }
            Err(e) => {
                tracing::warn!(path = %self.dir.display(), "runtime staging folder not removed: {e}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::log_capture::Capture;
    use engram_dashboard_base::time::SystemClock;
    use tracing::Level;

    struct NoFetch;

    impl Fetcher for NoFetch {
        fn fetch(
            &self,
            _: &FetchTarget,
            _: &Path,
            _: &mut dyn FnMut(u64, Option<u64>),
            _: &Cancel,
        ) -> Result<u64, FetchError> {
            panic!("no download expected")
        }
    }

    struct NoInstall;

    impl Installer for NoInstall {
        fn install(
            &self,
            _: &NpmJob<'_>,
            _: &Cancel,
            _: &mut dyn FnMut(EntryState),
        ) -> Result<PathBuf, NpmError> {
            panic!("no install expected")
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("engram-store-unit-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A store over `dir` whose build ships no host lock.
    fn lockless_store(dir: &Path) -> RuntimeStore {
        RuntimeStore::new(StoreConfig {
            root: dir.join("runtime"),
            host_lock: Some(dir.join("runtime.lock.toml")),
            log_dir: dir.join("logs"),
            override_dir: None,
            prefetch: true,
            fetcher: Arc::new(NoFetch),
            installer: Arc::new(NoInstall),
            clock: Arc::new(SystemClock),
            parent_env: Vec::new(),
            bundle: None,
        })
        .unwrap()
    }

    fn captured(run: impl FnOnce()) -> Vec<(Level, String)> {
        let lines = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::with_default(Capture(lines.clone()), run);
        let lines = lines.lock().unwrap();
        lines
            .iter()
            .filter(|(level, _)| *level <= Level::INFO)
            .map(|(level, fields)| (*level, fields["message"].clone()))
            .collect()
    }

    #[test]
    fn a_missing_host_lock_logs_one_info_line_and_no_warning_however_often_it_is_ensured() {
        let dir = scratch("no-lock");
        let key = RuntimeKey::new("p", "a").unwrap();
        let lines = captured(|| {
            let store = lockless_store(&dir);
            for _ in 0..3 {
                store.ensure(&[RuntimeDemand {
                    key: key.clone(),
                    plugin_dir: dir.join("plugin"),
                    lock: DemandLock::Missing,
                    source: DemandSource::MayDownload,
                }]);
                assert!(engram_dashboard_base::testing::wait_until(
                    Duration::from_secs(60),
                    || store.snapshot().adapters
                        == [(
                            key.clone(),
                            EntryState::Unavailable {
                                reason: NO_LOCK.into()
                            }
                        )]
                ));
            }
            store.cancel();
            assert!(store.wait_exit(Duration::from_secs(60)));
        });
        assert_eq!(
            lines,
            [(
                Level::INFO,
                "runtime lock missing; nothing to install".to_owned()
            )]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn two_keys_never_share_an_npm_log_file() {
        let name =
            |plugin: &str, adapter: &str| log_file_name(&RuntimeKey::new(plugin, adapter).unwrap());
        assert_ne!(name("a-b", "c"), name("a", "b-c"));
        assert_ne!(name("a_b", "c"), name("a", "b_c"));
        assert_eq!(name("p", "a"), "runtime-p+a.log");
    }

    #[test]
    fn a_skipped_gc_logs_one_info_line_naming_the_reason() {
        let dir = scratch("gc-skip");
        let lines = captured(|| {
            let store = lockless_store(&dir);
            let outcome = store
                .gc(
                    Some("plugin folder x was in error at the scan".into()),
                    BTreeMap::new(),
                )
                .recv_timeout(Duration::from_secs(60))
                .unwrap();
            assert!(matches!(outcome, GcOutcome::Skipped { .. }));
            store.cancel();
            assert!(store.wait_exit(Duration::from_secs(60)));
        });
        assert_eq!(
            lines[1..],
            [(
                Level::INFO,
                "runtime gc skipped: plugin folder x was in error at the scan".to_owned()
            )]
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

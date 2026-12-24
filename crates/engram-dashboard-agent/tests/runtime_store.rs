//! The runtime store (ADR-0469) over fake ports — a fetcher and an installer each test scripts — with a manual clock and the
//! store's test seams. The cancel tests use the real downloader over the local file server where a real wait is the point
//! (a body read, a backoff) and the real npm install with a hanging npm CLI; the end-to-end tests at the bottom run the
//! whole pipeline over local servers with a Node.js archive built here from the runner's Node.js (on PATH, or the one
//! `ENGRAM_TEST_NODE` names). The release bundle tests (ADR-0516) build their fixture bundles here, and the builder test runs
//! the `runtime-bundle` bin over the same local servers. Real time appears only as hang guards.

// `file_server` is shared with tests/runtime_fetch.rs and tests/runtime_npm.rs (this file uses its plain HTTP server only),
// `store_snapshot` with tests/runtime_real_hosts.rs.
#[allow(dead_code)]
mod support {
    pub mod file_server;
    pub mod store_snapshot;
}

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use base64::Engine as _;
use engram_dashboard_agent::runtime::bundle::{
    bundle_path, damaged, mismatched, missing, tree_count, tree_summary, BundleManifest,
    BundledAdapter, BundledNode, TreeCount, TreeSummary, BUNDLE_MANIFEST,
};
use engram_dashboard_agent::runtime::cancel::Cancel;
use engram_dashboard_agent::runtime::demand::{DemandLock, DemandSource, RuntimeDemand};
use engram_dashboard_agent::runtime::fetch::{
    FetchError, FetchFailure, FetchLimits, FetchTarget, HttpFetcher, ProxySettings,
};
use engram_dashboard_agent::runtime::gc::GcOutcome;
use engram_dashboard_agent::runtime::layout::{LockHash, ReadyMarker, StoreLayout};
use engram_dashboard_agent::runtime::lock::{NpmHost, PluginLock};
use engram_dashboard_agent::runtime::npm::{NpmError, NpmJob, NpmSeams};
use engram_dashboard_agent::runtime::settings::{read_runtime_settings, RuntimeSettings};
use engram_dashboard_agent::runtime::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};
use engram_dashboard_agent::runtime::store::{
    Fetcher, Installer, NpmInstaller, RuntimeStore, StoreConfig, StoreSeams, NO_LOCK, PREFETCH_OFF,
};
use engram_dashboard_agent::runtime::unpack::{unpack_tar_gz, unpack_zip, UnpackError};
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_base::time::{Clock, ManualClock, SystemClock};
use engram_dashboard_platform::os::runtime_platform_key;
use engram_dashboard_platform::process::pid_alive;
use engram_dashboard_platform::testing::{make_executable, symlink_file, HAS_EXECUTABLE_BIT};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::json;
use sha2::{Digest, Sha256, Sha512};
use support::file_server::{FileServer, Reply};
use support::store_snapshot::adapter_state;

/// A hang guard for what a test waits on; never a pass condition by itself.
const HANG_GUARD: Duration = Duration::from_secs(120);

const VERSION: &str = "1.2.3";
const NPM_CLI: &str = "lib/node_modules/npm/bin/npm-cli.js";
const NPM_MANIFEST: &str = "lib/node_modules/npm/package.json";
const BIN: &str = "dist/index.js";
/// Never contacted: the fake fetcher ignores it, and a loopback http base passes the lock check under `test-support`.
const UNUSED_BASE: &str = "http://127.0.0.1:9/";

fn node_path() -> String {
    format!("bin/node{}", std::env::consts::EXE_SUFFIX)
}

fn host_key() -> &'static str {
    runtime_platform_key().expect("a pinned platform")
}

fn npm_host() -> NpmHost {
    NpmHost::for_platform_key(host_key()).expect("npm host")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "engram-store-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch folder");
        // The store resolves its root to the final path; the paths a test builds compare with the snapshot's.
        Scratch(dunce::canonicalize(&dir).expect("scratch folder path"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A one-way switch: opened once, waited on by another thread.
#[derive(Clone, Default)]
struct Latch(Arc<(Mutex<bool>, Condvar)>);

impl Latch {
    fn open(&self) {
        *self.0 .0.lock().unwrap() = true;
        self.0 .1.notify_all();
    }

    fn is_open(&self) -> bool {
        *self.0 .0.lock().unwrap()
    }

    fn wait(&self) -> bool {
        let guard = self.0 .0.lock().unwrap();
        let (guard, _) = self
            .0
             .1
            .wait_timeout_while(guard, HANG_GUARD, |open| !*open)
            .unwrap();
        *guard
    }
}

/// A Node.js archive for this host's key: the files under the single top folder, a zip for `win-*` keys and a tar.gz
/// otherwise (the host lock's rule). `stored` = a zip without compression.
fn archive_of(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let key = host_key();
    let top = format!("node-v{VERSION}-{key}");
    if key.starts_with("win-") {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true);
        for (path, body) in files {
            writer
                .start_file(format!("{top}/{path}"), options)
                .expect("zip file");
            writer.write_all(body).expect("zip body");
        }
        writer.finish().expect("zip").into_inner()
    } else {
        let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for (path, body) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o755);
            header.set_mtime(0);
            builder
                .append_data(&mut header, format!("{top}/{path}"), body.as_slice())
                .expect("tar entry");
        }
        builder.into_inner().expect("tar").finish().expect("gzip")
    }
}

/// The fake Node.js: files where the lock says, and npm's version.
fn fake_archive() -> Vec<u8> {
    archive_of(&fake_node_files())
}

fn fake_node_files() -> Vec<(String, Vec<u8>)> {
    vec![
        (node_path(), b"node".to_vec()),
        (NPM_CLI.to_owned(), b"// npm".to_vec()),
        (NPM_MANIFEST.to_owned(), br#"{"version":"9.8.7"}"#.to_vec()),
    ]
}

fn archive_name() -> String {
    let key = host_key();
    let ending = if key.starts_with("win-") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("node-v{VERSION}-{key}.{ending}")
}

fn lock_text(base: &str, archive: &[u8]) -> String {
    format!(
        "[node]\nversion = \"{VERSION}\"\nbase_url = \"{base}\"\n\n[node.artifacts.{key}]\nfile = \"{file}\"\nsha256 = \"{sha}\"\nnode = \"{node}\"\nnpm_cli = \"{NPM_CLI}\"\n",
        key = host_key(),
        file = archive_name(),
        sha = hex(&Sha256::digest(archive)),
        node = node_path(),
    )
}

/// One scripted fetch.
enum FetchStep {
    Serve(Vec<u8>),
    Fail(FetchFailure),
    /// Holds until `release` opens whatever the cancel says — a step the downloader cannot interrupt, as name resolution —
    /// then fails as cancelled when the cancel came, as the downloader's next check would.
    Uninterruptible {
        entered: Latch,
        release: Latch,
    },
    /// Reports the counts the test sends, each acknowledged once the store took it, then serves `archive` on `Finish`.
    Scripted {
        commands: mpsc::Receiver<Cmd>,
        taken: mpsc::Sender<()>,
        archive: Vec<u8>,
    },
}

enum Cmd {
    Progress(u64),
    Finish,
}

/// What every fetch beyond the scripted steps does.
#[derive(Clone)]
enum Fallback {
    Serve(Vec<u8>),
    Fail(FetchFailure),
}

struct FakeFetcher {
    steps: Mutex<VecDeque<FetchStep>>,
    fallback: Mutex<Fallback>,
    calls: AtomicUsize,
}

impl FakeFetcher {
    fn serving(archive: Vec<u8>) -> FakeFetcher {
        FakeFetcher {
            steps: Mutex::new(VecDeque::new()),
            fallback: Mutex::new(Fallback::Serve(archive)),
            calls: AtomicUsize::new(0),
        }
    }

    fn then(&self, step: FetchStep) {
        self.steps.lock().unwrap().push_back(step);
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

fn serve(dest: &Path, bytes: &[u8], progress: &mut dyn FnMut(u64, Option<u64>)) -> u64 {
    let len = bytes.len() as u64;
    progress(len, Some(len));
    std::fs::write(dest, bytes).expect("fake download");
    len
}

impl Fetcher for FakeFetcher {
    fn fetch(
        &self,
        target: &FetchTarget,
        dest: &Path,
        progress: &mut dyn FnMut(u64, Option<u64>),
        cancel: &Cancel,
    ) -> Result<u64, FetchError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let step = self.steps.lock().unwrap().pop_front();
        let step = step.unwrap_or_else(|| match self.fallback.lock().unwrap().clone() {
            Fallback::Serve(bytes) => FetchStep::Serve(bytes),
            Fallback::Fail(failure) => FetchStep::Fail(failure),
        });
        match step {
            FetchStep::Serve(bytes) => Ok(serve(dest, &bytes, progress)),
            FetchStep::Fail(failure) => Err(FetchError::for_tests(target, failure)),
            FetchStep::Uninterruptible { entered, release } => {
                entered.open();
                assert!(release.wait(), "released");
                if cancel.is_cancelled() {
                    return Err(FetchError::for_tests(target, FetchFailure::Cancelled));
                }
                Ok(serve(dest, &fake_archive(), progress))
            }
            FetchStep::Scripted {
                commands,
                taken,
                archive,
            } => loop {
                match commands.recv_timeout(HANG_GUARD).expect("a command") {
                    Cmd::Progress(bytes) => {
                        progress(bytes, None);
                        taken.send(()).unwrap();
                    }
                    Cmd::Finish => return Ok(serve(dest, &archive, progress)),
                }
            },
        }
    }
}

/// One scripted install.
enum InstallStep {
    Land,
    Fail,
    /// Holds until `release` opens or the cancel comes.
    Hold {
        entered: Latch,
        release: Latch,
    },
}

#[derive(Default)]
struct FakeInstaller {
    steps: Mutex<VecDeque<InstallStep>>,
    /// Each call's key and the Node.js it was given.
    calls: Mutex<Vec<(RuntimeKey, PathBuf)>>,
}

impl FakeInstaller {
    fn then(&self, step: InstallStep) {
        self.steps.lock().unwrap().push_back(step);
    }

    fn calls(&self) -> Vec<(RuntimeKey, PathBuf)> {
        self.calls.lock().unwrap().clone()
    }
}

/// What the real install leaves: the final folder — which must not exist yet — with the bin and the ready marker.
fn land(job: &NpmJob<'_>) -> Result<PathBuf, NpmError> {
    let dir = job.layout.adapter_dir(job.key, job.expected_lock);
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::create_dir(&dir).map_err(|e| NpmError::Io {
        what: "fake install: the final folder",
        kind: e.kind(),
    })?;
    let bin = dir.join(&job.adapter.bin);
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(&bin, "module.exports = 1;\n").unwrap();
    write_marker(
        &dir,
        &ReadyMarker::Adapter {
            node_version: job.tool.node_version.clone(),
            npm_version: job.tool.npm_version.clone(),
            lock_hash: job.expected_lock.hex(),
            omit_optional: job.adapter.omit_optional,
            platform: job.host.id(),
            written_at_ms: 0,
        },
    );
    Ok(dir)
}

impl Installer for FakeInstaller {
    fn install(
        &self,
        job: &NpmJob<'_>,
        cancel: &Cancel,
        progress: &mut dyn FnMut(EntryState),
    ) -> Result<PathBuf, NpmError> {
        self.calls
            .lock()
            .unwrap()
            .push((job.key.clone(), job.tool.node.clone()));
        progress(EntryState::Downloading {
            bytes: 0,
            total: None,
        });
        progress(EntryState::Installing);
        let step = self.steps.lock().unwrap().pop_front();
        match step.unwrap_or(InstallStep::Land) {
            InstallStep::Land => land(job),
            InstallStep::Fail => Err(NpmError::Exit {
                phase: "ci",
                exit: "exit 1".into(),
                codes: vec!["E404".into()],
                entries: Vec::new(),
            }),
            InstallStep::Hold { entered, release } => {
                entered.open();
                while !release.is_open() {
                    if cancel.wait(Duration::from_millis(20)) {
                        return Err(NpmError::Cancelled);
                    }
                }
                land(job)
            }
        }
    }
}

fn write_marker(dir: &Path, marker: &ReadyMarker) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        StoreLayout::ready_marker(dir),
        serde_json::to_vec_pretty(marker).unwrap(),
    )
    .unwrap();
}

fn key(adapter: &str) -> RuntimeKey {
    RuntimeKey::new("p", adapter).unwrap()
}

/// A locked demand for `p/<adapter>` whose lockfile hashes as `lock`.
fn demand(adapter: &str, lock: &[u8]) -> RuntimeDemand {
    let plugin_lock = PluginLock::parse(&format!(
        "registry = \"https://registry.example/\"\n[adapters.{adapter}]\ndir = \"runtime/{adapter}\"\nbin = \"{BIN}\"\n"
    ))
    .unwrap();
    RuntimeDemand {
        key: key(adapter),
        plugin_dir: PathBuf::from("unused-by-the-fake"),
        lock: DemandLock::Locked {
            registry: plugin_lock.registry,
            adapter: plugin_lock.adapters[adapter].clone(),
            lock_hash: LockHash::of(lock),
        },
        source: DemandSource::MayDownload,
    }
}

/// A copy of a store's Node.js under `root`, as the store writes one: the node file, the npm CLI unless `with_npm` is
/// false, and a marker naming `key` and `sha`.
fn node_copy(root: &Path, key: &str, sha: &str, with_npm: bool) -> PathBuf {
    let dir = StoreLayout::new(root).node_dir(VERSION);
    let mut files = vec![node_path()];
    if with_npm {
        files.push(NPM_CLI.to_owned());
    }
    for file in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "copy").unwrap();
    }
    write_marker(
        &dir,
        &ReadyMarker::Node {
            node_version: VERSION.into(),
            npm_version: "9.8.7".into(),
            artifact_key: key.into(),
            archive_sha256: sha.into(),
            written_at_ms: 0,
        },
    );
    dir
}

/// A copy of a store's adapter install under `root`: the bin and a marker for `lock` on `platform`.
fn adapter_copy(root: &Path, adapter: &str, lock: &[u8], platform: &str) -> PathBuf {
    let dir = StoreLayout::new(root).adapter_dir(&key(adapter), &LockHash::of(lock));
    let bin = dir.join(BIN);
    std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
    std::fs::write(bin, "copy").unwrap();
    write_marker(
        &dir,
        &ReadyMarker::Adapter {
            node_version: VERSION.into(),
            npm_version: "9.8.7".into(),
            lock_hash: LockHash::of(lock).hex(),
            omit_optional: true,
            platform: platform.into(),
            written_at_ms: 0,
        },
    );
    dir
}

/// A data folder, an install folder holding the fake host lock, the fake ports and the store's seams.
struct Rig {
    scratch: Scratch,
    fetcher: Arc<FakeFetcher>,
    installer: Arc<FakeInstaller>,
    clock: Arc<ManualClock>,
    seams: StoreSeams,
    override_dir: Option<PathBuf>,
    prefetch: bool,
    /// [`StoreConfig::bundle`].
    bundle: Option<PathBuf>,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let rig = Rig {
            scratch: Scratch::new(tag),
            fetcher: Arc::new(FakeFetcher::serving(fake_archive())),
            installer: Arc::new(FakeInstaller::default()),
            clock: Arc::new(ManualClock::new()),
            seams: StoreSeams::default(),
            override_dir: None,
            prefetch: true,
            bundle: None,
        };
        rig.write_lock(&lock_text(UNUSED_BASE, &fake_archive()));
        rig
    }

    fn write_lock(&self, text: &str) {
        std::fs::create_dir_all(self.scratch.0.join("install")).unwrap();
        std::fs::write(self.lock_path(), text).unwrap();
    }

    fn lock_path(&self) -> PathBuf {
        self.scratch.0.join("install").join("runtime.lock.toml")
    }

    fn root(&self) -> PathBuf {
        self.scratch.0.join("data").join("runtime")
    }

    fn layout(&self) -> StoreLayout {
        StoreLayout::new(self.root())
    }

    fn pinned_sha(&self) -> String {
        hex(&Sha256::digest(fake_archive()))
    }

    fn start(&self) -> RuntimeStore {
        self.start_with(self.fetcher.clone(), self.installer.clone())
    }

    fn start_with(&self, fetcher: Arc<dyn Fetcher>, installer: Arc<dyn Installer>) -> RuntimeStore {
        let clock: Arc<dyn Clock> = self.clock.clone();
        RuntimeStore::new_with_seams(
            StoreConfig {
                root: self.root(),
                host_lock: Some(self.lock_path()),
                log_dir: self.scratch.0.join("data").join("logs"),
                override_dir: self.override_dir.clone(),
                prefetch: self.prefetch,
                fetcher,
                installer,
                clock,
                parent_env: std::env::vars_os().collect(),
                bundle: self.bundle.clone(),
            },
            self.seams.clone(),
        )
        .expect("store")
    }

    /// The names left in the store's `.tmp/`.
    fn tmp_left(&self) -> Vec<String> {
        match std::fs::read_dir(self.layout().tmp_dir()) {
            Ok(entries) => entries
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    fn journal(&self, entry: Option<&RuntimeKey>) -> Vec<EntryState> {
        self.seams
            .journal
            .lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.as_ref() == entry)
            .map(|(_, state)| state.clone())
            .collect()
    }
}

/// Waits until the snapshot passes `done`, and returns it.
fn wait_for(
    store: &RuntimeStore,
    what: &str,
    done: impl Fn(&RuntimeSnapshot) -> bool,
) -> RuntimeSnapshot {
    assert!(
        wait_until(HANG_GUARD, || done(&store.snapshot())),
        "{what}: {:?}",
        store.snapshot()
    );
    store.snapshot()
}

fn settled(snapshot: &RuntimeSnapshot, keys: &[RuntimeKey]) -> bool {
    let terminal = |state: &EntryState| {
        matches!(
            state,
            EntryState::Ready { .. }
                | EntryState::Override { .. }
                | EntryState::Failed { .. }
                | EntryState::Unavailable { .. }
        )
    };
    terminal(&snapshot.node)
        && keys
            .iter()
            .all(|k| adapter_state(snapshot, k).is_some_and(|s| terminal(&s)))
}

fn same_file(a: &Path, b: &Path) -> bool {
    dunce::canonicalize(a).ok() == dunce::canonicalize(b).ok() && a.exists()
}

/// Every snapshot the listener was called with.
fn record(store: &RuntimeStore) -> Arc<Mutex<Vec<RuntimeSnapshot>>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    assert!(store.on_change(move |snapshot| sink.lock().unwrap().push(snapshot.clone())));
    seen
}

fn stop(store: &RuntimeStore) {
    store.cancel();
    assert!(store.wait_exit(HANG_GUARD), "both threads ended");
}

// ---- states, order and retries ----

#[test]
fn node_then_an_adapter_go_through_their_states_in_order() {
    let rig = Rig::new("order");
    let store = rig.start();
    let a = key("a");
    store.ensure(&[demand("a", b"lock-a")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    let node_dir = rig.layout().node_dir(VERSION);
    let adapter_dir = rig.layout().adapter_dir(&a, &LockHash::of(b"lock-a"));
    assert_eq!(
        snapshot.node,
        EntryState::Ready {
            path: node_dir.clone()
        }
    );
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Ready {
            path: adapter_dir.clone()
        })
    );
    let size = fake_archive().len() as u64;
    assert_eq!(
        rig.journal(None),
        [
            EntryState::Downloading {
                bytes: 0,
                total: None
            },
            EntryState::Downloading {
                bytes: size,
                total: Some(size)
            },
            EntryState::Unpacking,
            EntryState::Ready {
                path: node_dir.clone()
            },
        ]
    );
    assert_eq!(
        rig.journal(Some(&a)),
        [
            EntryState::Queued,
            EntryState::Downloading {
                bytes: 0,
                total: None
            },
            EntryState::Installing,
            EntryState::Ready {
                path: adapter_dir.clone()
            },
        ]
    );
    // Serial: the adapter's install starts after Node is ready.
    let journal = rig.seams.journal.lock().unwrap().clone();
    let node_ready = journal
        .iter()
        .position(|(k, s)| k.is_none() && s.usable())
        .unwrap();
    let adapter_started = journal
        .iter()
        .position(|(k, s)| k.is_some() && *s != EntryState::Queued)
        .unwrap();
    assert!(node_ready < adapter_started, "{journal:?}");
    // The Node.js marker names this host's artifact key and the pinned SHA-256; the install got that Node.js.
    let marker: ReadyMarker =
        serde_json::from_slice(&std::fs::read(StoreLayout::ready_marker(&node_dir)).unwrap())
            .unwrap();
    match marker {
        ReadyMarker::Node {
            node_version,
            npm_version,
            artifact_key,
            archive_sha256,
            ..
        } => {
            assert_eq!(node_version, VERSION);
            assert_eq!(npm_version, "9.8.7");
            assert_eq!(artifact_key, host_key());
            assert_eq!(archive_sha256, rig.pinned_sha());
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        rig.installer.calls(),
        [(a.clone(), node_dir.join(node_path()))]
    );
    let launch = store.adapter_launch(&a).expect("launch");
    assert_eq!(launch.node, node_dir.join(node_path()));
    assert_eq!(launch.script, adapter_dir.join(BIN));
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

#[test]
fn an_adapter_being_installed_is_not_started_twice() {
    let rig = Rig::new("once");
    let (entered, release) = (Latch::default(), Latch::default());
    rig.installer.then(InstallStep::Hold {
        entered: entered.clone(),
        release: release.clone(),
    });
    let store = rig.start();
    let a = key("a");
    let demands = [demand("a", b"lock-a")];
    store.ensure(&demands);
    assert!(entered.wait(), "the install began");
    store.ensure(&demands);
    store.ensure(&demands);
    assert_eq!(
        adapter_state(&store.snapshot(), &a),
        Some(EntryState::Installing),
        "still the one install"
    );
    release.open();
    wait_for(&store, "ready", |s| {
        adapter_state(s, &a).is_some_and(|s| s.usable())
    });
    // A ready entry is not queued again by the same demand.
    store.ensure(&demands);
    assert!(adapter_state(&store.snapshot(), &a).unwrap().usable());
    assert_eq!(rig.installer.calls().len(), 1);
    assert_eq!(rig.fetcher.calls(), 1);
    stop(&store);
}

#[test]
fn adapters_behind_a_failed_node_fail_with_needs_node() {
    let rig = Rig::new("needs-node");
    *rig.fetcher.fallback.lock().unwrap() = Fallback::Fail(FetchFailure::Status(404));
    let store = rig.start();
    let (a, b) = (key("a"), key("b"));
    store.ensure(&[demand("a", b"lock-a"), demand("b", b"lock-b")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, &[a.clone(), b.clone()]));
    let EntryState::Failed { reason, url } = &snapshot.node else {
        panic!("{snapshot:?}");
    };
    assert!(reason.contains("HTTP status 404"), "{reason}");
    assert!(reason.contains(&archive_name()), "{reason}");
    assert_eq!(url.as_deref(), Some("http://127.0.0.1:9"));
    for k in [&a, &b] {
        let Some(EntryState::Failed { reason: why, url }) = adapter_state(&snapshot, k) else {
            panic!("{snapshot:?}");
        };
        assert_eq!(why, format!("needs Node: {reason}"));
        assert_eq!(url, None);
    }
    assert!(rig.installer.calls().is_empty());
    stop(&store);
}

#[test]
fn a_failed_entry_is_retried_by_the_next_ensure_and_not_before() {
    let rig = Rig::new("retry");
    rig.fetcher.then(FetchStep::Fail(FetchFailure::Network(
        "host not found".into(),
    )));
    let store = rig.start();
    let a = key("a");
    let demands = [demand("a", b"lock-a")];
    store.ensure(&demands);
    let snapshot = wait_for(&store, "failed", |s| settled(s, std::slice::from_ref(&a)));
    assert!(
        matches!(snapshot.node, EntryState::Failed { .. }),
        "{snapshot:?}"
    );
    // A GC's reply is the checkpoint: the worker has gone round its queue.
    rig_checkpoint(&store);
    assert_eq!(rig.fetcher.calls(), 1, "no retry without an ensure");
    store.ensure(&demands);
    let snapshot = wait_for(&store, "ready", |s| {
        s.node.usable() && adapter_state(s, &a).is_some_and(|s| s.usable())
    });
    assert!(matches!(snapshot.node, EntryState::Ready { .. }));
    assert_eq!(rig.fetcher.calls(), 2);
    assert_eq!(rig.installer.calls().len(), 1);
    stop(&store);
}

#[test]
fn a_failed_adapter_install_shows_its_reason_and_the_next_ensure_retries_only_it() {
    let rig = Rig::new("adapter-retry");
    rig.installer.then(InstallStep::Fail);
    let store = rig.start();
    let a = key("a");
    let demands = [demand("a", b"lock-a")];
    store.ensure(&demands);
    let snapshot = wait_for(&store, "failed", |s| settled(s, std::slice::from_ref(&a)));
    assert!(snapshot.node.usable());
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Failed {
            reason: "npm ci failed (exit 1); codes: E404".into(),
            url: None
        })
    );
    assert!(matches!(
        store.adapter_launch(&a),
        Err(EntryState::Failed { .. })
    ));
    store.ensure(&demands);
    wait_for(&store, "ready", |s| {
        adapter_state(s, &a).is_some_and(|s| s.usable())
    });
    assert_eq!(rig.installer.calls().len(), 2);
    assert_eq!(rig.fetcher.calls(), 1, "Node was not fetched again");
    stop(&store);
}

/// A blocked GC removes nothing, and the worker takes it only between jobs, ahead of queued installs: its reply means the
/// start sweep and the job the worker was on are done — and, when nothing else is queued, that the worker is idle.
fn rig_checkpoint(store: &RuntimeStore) {
    let outcome = store
        .gc(Some("checkpoint".into()), BTreeMap::new())
        .recv_timeout(HANG_GUARD)
        .expect("gc reply");
    assert_eq!(
        outcome,
        GcOutcome::Skipped {
            reason: "checkpoint".into()
        }
    );
}

/// What a cancel left in `.tmp/` is gone once the next store over the same folder has started: its sweep runs before its
/// first job.
fn assert_swept_by_next_start(rig: &Rig) {
    let store = rig.start();
    rig_checkpoint(&store);
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

#[test]
fn an_ensure_that_retries_node_while_an_adapter_is_failing_for_want_of_it_queues_that_adapter_again(
) {
    let mut rig = Rig::new("needs-node-race");
    rig.fetcher.then(FetchStep::Fail(FetchFailure::Network(
        "host not found".into(),
    )));
    let (parked, release) = (Latch::default(), Latch::default());
    {
        let (parked, release) = (parked.clone(), release.clone());
        let first = Arc::new(AtomicUsize::new(0));
        rig.seams.pause = Some(Arc::new(move |point| {
            if point == "adapter-before-finish" && first.fetch_add(1, Ordering::SeqCst) == 0 {
                parked.open();
                assert!(release.wait(), "released");
            }
        }));
    }
    let store = rig.start();
    let a = key("a");
    let demands = [demand("a", b"lock-a")];
    store.ensure(&demands);
    // The adapter job saw Node failed and is about to publish "needs Node".
    assert!(parked.wait(), "parked");
    store.ensure(&demands);
    assert_eq!(store.snapshot().node, EntryState::Queued);
    release.open();
    wait_for(&store, "ready", |s| {
        s.node.usable() && adapter_state(s, &a).is_some_and(|s| s.usable())
    });
    assert_eq!(rig.installer.calls().len(), 1);
    stop(&store);
}

#[test]
fn an_unreadable_marker_fails_the_entry_without_moving_its_folder_and_a_later_ensure_retries() {
    let rig = Rig::new("marker-unreadable");
    let node_dir = rig.layout().node_dir(VERSION);
    // A folder where the marker file belongs: opening or reading it fails with neither "missing" nor bad content.
    std::fs::create_dir_all(StoreLayout::ready_marker(&node_dir)).unwrap();
    std::fs::write(node_dir.join("kept"), "x").unwrap();
    let store = rig.start();
    store.ensure(&[]);
    let snapshot = wait_for(&store, "failed", |s| settled(s, &[]));
    let EntryState::Failed { reason, url: None } = &snapshot.node else {
        panic!("{snapshot:?}");
    };
    assert!(
        reason.starts_with("the ready marker could not be read: "),
        "{reason}"
    );
    assert!(node_dir.join("kept").exists(), "the folder stayed in place");
    assert_eq!(rig.fetcher.calls(), 0);
    std::fs::remove_dir(StoreLayout::ready_marker(&node_dir)).unwrap();
    store.ensure(&[]);
    let snapshot = wait_for(&store, "ready", |s| s.node.usable());
    assert_eq!(snapshot.node, EntryState::Ready { path: node_dir });
    stop(&store);
}

#[test]
fn a_file_where_a_store_folder_should_be_is_not_ready_and_is_moved_aside_for_the_install() {
    let rig = Rig::new("file-as-folder");
    let node_dir = rig.layout().node_dir(VERSION);
    std::fs::create_dir_all(node_dir.parent().unwrap()).unwrap();
    std::fs::write(&node_dir, "x").unwrap();
    let store = rig.start();
    store.ensure(&[]);
    let snapshot = wait_for(&store, "node settled", |s| settled(s, &[]));
    assert_eq!(
        snapshot.node,
        EntryState::Ready {
            path: node_dir.clone()
        }
    );
    assert!(node_dir.is_dir());
    stop(&store);
}

#[test]
fn an_adapter_dropped_from_the_demands_leaves_the_snapshot() {
    let rig = Rig::new("dropped");
    let store = rig.start();
    let (a, b) = (key("a"), key("b"));
    store.ensure(&[demand("a", b"lock-a"), demand("b", b"lock-b")]);
    wait_for(&store, "settled", |s| settled(s, &[a.clone(), b.clone()]));
    store.ensure(&[demand("b", b"lock-b")]);
    let snapshot = store.snapshot();
    assert_eq!(adapter_state(&snapshot, &a), None);
    assert!(adapter_state(&snapshot, &b).unwrap().usable());
    assert!(matches!(
        store.adapter_launch(&a),
        Err(EntryState::Unavailable { .. })
    ));
    stop(&store);
}

#[test]
fn a_missing_host_lock_leaves_everything_unavailable_and_retries_nothing() {
    let rig = Rig::new("no-lock");
    std::fs::remove_file(rig.lock_path()).unwrap();
    let store = rig.start();
    let unavailable = EntryState::Unavailable {
        reason: NO_LOCK.into(),
    };
    assert_eq!(store.snapshot().node, unavailable);
    let a = key("a");
    for _ in 0..2 {
        store.ensure(&[demand("a", b"lock-a")]);
        let snapshot = wait_for(&store, "unavailable", |s| {
            adapter_state(s, &a).is_some_and(|s| s != EntryState::Queued)
        });
        assert_eq!(adapter_state(&snapshot, &a), Some(unavailable.clone()));
        assert_eq!(snapshot.node, unavailable);
    }
    rig_checkpoint(&store);
    assert_eq!(rig.fetcher.calls(), 0);
    assert!(rig.installer.calls().is_empty());
    stop(&store);
}

#[test]
fn a_demand_without_a_plugin_lock_is_unavailable_and_a_refused_one_failed() {
    let rig = Rig::new("plugin-lock");
    let store = rig.start();
    let (a, b) = (key("a"), key("b"));
    let mut missing = demand("a", b"lock-a");
    missing.lock = DemandLock::Missing;
    let mut refused = demand("b", b"lock-b");
    refused.lock = DemandLock::Failed("runtime.lock.toml: line 1, column 1: syntax error".into());
    store.ensure(&[missing, refused]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, &[a.clone(), b.clone()]));
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Unavailable {
            reason: NO_LOCK.into()
        })
    );
    assert_eq!(
        adapter_state(&snapshot, &b),
        Some(EntryState::Failed {
            reason: "runtime.lock.toml: line 1, column 1: syntax error".into(),
            url: None
        })
    );
    assert!(rig.installer.calls().is_empty());
    stop(&store);
}

#[test]
fn prefetch_off_makes_every_entry_unavailable_and_installs_nothing() {
    let mut rig = Rig::new("prefetch-off");
    rig.prefetch = false;
    let store = rig.start();
    let off = EntryState::Unavailable {
        reason: PREFETCH_OFF.into(),
    };
    assert_eq!(store.snapshot().node, off);
    store.ensure(&[demand("a", b"lock-a")]);
    assert_eq!(
        adapter_state(&store.snapshot(), &key("a")),
        Some(off.clone())
    );
    rig_checkpoint(&store);
    assert_eq!(store.snapshot().node, off);
    assert_eq!(rig.fetcher.calls(), 0);
    assert!(rig.installer.calls().is_empty());
    stop(&store);
}

// ---- the override folder ----

#[test]
fn an_override_copy_is_used_with_the_network_down() {
    let mut rig = Rig::new("override");
    *rig.fetcher.fallback.lock().unwrap() =
        Fallback::Fail(FetchFailure::Network("host not found".into()));
    let copy = rig.scratch.0.join("copy");
    let node_dir = node_copy(&copy, host_key(), &rig.pinned_sha(), true);
    let adapter_dir = adapter_copy(&copy, "a", b"lock-a", &npm_host().id());
    rig.override_dir = Some(copy);
    let store = rig.start();
    let a = key("a");
    store.ensure(&[demand("a", b"lock-a")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    let EntryState::Override { path } = &snapshot.node else {
        panic!("{snapshot:?}");
    };
    assert!(same_file(path, &node_dir), "{path:?}");
    let Some(EntryState::Override { path }) = adapter_state(&snapshot, &a) else {
        panic!("{snapshot:?}");
    };
    assert!(same_file(&path, &adapter_dir), "{path:?}");
    assert_eq!(rig.fetcher.calls(), 0);
    assert!(rig.installer.calls().is_empty());
    let launch = store.adapter_launch(&a).expect("launch");
    assert!(same_file(&launch.node, &node_dir.join(node_path())));
    assert!(same_file(&launch.script, &adapter_dir.join(BIN)));
    stop(&store);
}

#[test]
fn an_override_without_the_current_lock_hash_folder_falls_back_to_an_install() {
    let mut rig = Rig::new("override-hash");
    let copy = rig.scratch.0.join("copy");
    let node_dir = node_copy(&copy, host_key(), &rig.pinned_sha(), true);
    adapter_copy(&copy, "a", b"an older lock", &npm_host().id());
    // The right hash folder, installed on another OS.
    adapter_copy(&copy, "b", b"lock-b", "another-os");
    rig.override_dir = Some(copy);
    let store = rig.start();
    let (a, b) = (key("a"), key("b"));
    store.ensure(&[demand("a", b"lock-a"), demand("b", b"lock-b")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, &[a.clone(), b.clone()]));
    assert!(matches!(snapshot.node, EntryState::Override { .. }));
    for k in [&a, &b] {
        assert!(
            matches!(adapter_state(&snapshot, k), Some(EntryState::Ready { .. })),
            "{snapshot:?}"
        );
    }
    let calls = rig.installer.calls();
    assert_eq!(calls.len(), 2);
    for (_, node) in calls {
        assert!(same_file(&node, &node_dir.join(node_path())), "{node:?}");
    }
    stop(&store);
}

#[test]
fn a_node_only_override_is_ignored_and_the_managed_node_is_installed_and_used() {
    let mut rig = Rig::new("node-only");
    let copy = rig.scratch.0.join("copy");
    node_copy(&copy, host_key(), &rig.pinned_sha(), false);
    rig.override_dir = Some(copy);
    let store = rig.start();
    let a = key("a");
    store.ensure(&[demand("a", b"lock-a")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    let managed = rig.layout().node_dir(VERSION);
    assert_eq!(
        snapshot.node,
        EntryState::Ready {
            path: managed.clone()
        }
    );
    assert_eq!(rig.fetcher.calls(), 1);
    assert_eq!(rig.installer.calls(), [(a, managed.join(node_path()))]);
    stop(&store);
}

#[test]
fn a_node_copy_whose_receipt_names_another_artifact_key_or_sha_is_not_reused() {
    let other_sha = "00".repeat(32);
    let cases: [(&str, &str, &str); 2] = [("key", "another-key", ""), ("sha", "", &other_sha)];
    for (what, key_override, sha_override) in cases {
        // In the override folder…
        let mut rig = Rig::new("receipt-override");
        let copy = rig.scratch.0.join("copy");
        let marker_key = if key_override.is_empty() {
            host_key()
        } else {
            key_override
        };
        let pinned = rig.pinned_sha();
        let marker_sha = if sha_override.is_empty() {
            pinned.as_str()
        } else {
            sha_override
        };
        node_copy(&copy, marker_key, marker_sha, true);
        rig.override_dir = Some(copy);
        let store = rig.start();
        store.ensure(&[]);
        let snapshot = wait_for(&store, "settled", |s| settled(s, &[]));
        assert_eq!(
            snapshot.node,
            EntryState::Ready {
                path: rig.layout().node_dir(VERSION)
            },
            "{what}: override"
        );
        assert_eq!(rig.fetcher.calls(), 1, "{what}: override");
        stop(&store);

        // …and in the store's own folder.
        let rig = Rig::new("receipt-managed");
        let stale = node_copy(&rig.root(), marker_key, marker_sha, true);
        std::fs::write(stale.join("from-the-old-install"), "x").unwrap();
        let store = rig.start();
        store.ensure(&[]);
        let snapshot = wait_for(&store, "settled", |s| settled(s, &[]));
        assert_eq!(
            snapshot.node,
            EntryState::Ready {
                path: stale.clone()
            },
            "{what}: managed"
        );
        assert_eq!(rig.fetcher.calls(), 1, "{what}: managed");
        assert!(
            !stale.join("from-the-old-install").exists(),
            "{what}: the old folder went"
        );
        stop(&store);
    }
}

/// ADR-0469: `rename_no_replace` refuses an existing target, so a folder without a matching marker is moved into `.tmp/`
/// first; the fake installer, like npm's, refuses to land on an existing folder.
#[test]
fn a_store_folder_with_a_mismatched_marker_is_moved_aside_and_reinstalled() {
    let rig = Rig::new("reinstall");
    let node_dir = rig.layout().node_dir(VERSION);
    std::fs::create_dir_all(&node_dir).unwrap();
    std::fs::write(node_dir.join("half-written"), "x").unwrap();
    let stale = adapter_copy(&rig.root(), "a", b"lock-a", "another-os");
    let store = rig.start();
    let a = key("a");
    store.ensure(&[demand("a", b"lock-a")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert_eq!(
        snapshot.node,
        EntryState::Ready {
            path: node_dir.clone()
        }
    );
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Ready {
            path: stale.clone()
        })
    );
    assert!(!node_dir.join("half-written").exists());
    let marker: ReadyMarker =
        serde_json::from_slice(&std::fs::read(StoreLayout::ready_marker(&stale)).unwrap()).unwrap();
    assert!(
        matches!(&marker, ReadyMarker::Adapter { platform, .. } if *platform == npm_host().id()),
        "{marker:?}"
    );
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

#[test]
fn an_override_inside_the_store_is_refused_also_through_a_link() {
    for through_link in [false, true] {
        let mut rig = Rig::new("override-inside");
        let inside = rig.root().join("copy");
        node_copy(&inside, host_key(), &rig.pinned_sha(), true);
        rig.override_dir = Some(if through_link {
            let link = rig.scratch.0.join("link");
            engram_dashboard_platform::fs::link_dir(&inside, &link).expect("link");
            link
        } else {
            inside
        });
        let store = rig.start();
        store.ensure(&[]);
        let snapshot = wait_for(&store, "settled", |s| settled(s, &[]));
        assert_eq!(
            snapshot.node,
            EntryState::Ready {
                path: rig.layout().node_dir(VERSION)
            },
            "through a link: {through_link}"
        );
        assert_eq!(rig.fetcher.calls(), 1);
        stop(&store);
    }
    // A link to a copy outside the store is used.
    let mut rig = Rig::new("override-link-outside");
    let outside = rig.scratch.0.join("copy");
    node_copy(&outside, host_key(), &rig.pinned_sha(), true);
    let link = rig.scratch.0.join("link");
    engram_dashboard_platform::fs::link_dir(&outside, &link).expect("link");
    rig.override_dir = Some(link);
    let store = rig.start();
    store.ensure(&[]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, &[]));
    assert!(
        matches!(snapshot.node, EntryState::Override { .. }),
        "{snapshot:?}"
    );
    assert_eq!(rig.fetcher.calls(), 0);
    stop(&store);
}

#[test]
fn a_broken_runtime_toml_gives_the_defaults() {
    let scratch = Scratch::new("runtime-toml");
    let path = scratch.0.join("runtime.toml");
    std::fs::write(&path, "[runtime]\noverride_dir = [\n").unwrap();
    assert_eq!(read_runtime_settings(&path), RuntimeSettings::default());
    std::fs::write(&path, "[runtime]\noverride_dir = \"D:/copy\"\n").unwrap();
    assert_eq!(
        read_runtime_settings(&path).override_dir,
        Some(PathBuf::from("D:/copy"))
    );
}

// ---- GC ----

/// The folders GC is shown, by path relative to the store.
fn gc_tree(rig: &Rig) -> BTreeMap<RuntimeKey, LockHash> {
    let root = rig.root();
    for dir in ["node/1.2.3", "node/0.9.0", "adapters/gone/a/abcdefabcdef"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    for (adapter, lock) in [("a", &b"lock-a"[..]), ("a", b"old lock"), ("b", b"lock-b")] {
        std::fs::create_dir_all(rig.layout().adapter_dir(&key(adapter), &LockHash::of(lock)))
            .unwrap();
    }
    let disabled = RuntimeKey::new("disabled", "a").unwrap();
    std::fs::create_dir_all(
        rig.layout()
            .adapter_dir(&disabled, &LockHash::of(b"lock-d")),
    )
    .unwrap();
    BTreeMap::from([
        (key("a"), LockHash::of(b"lock-a")),
        (disabled, LockHash::of(b"lock-d")),
    ])
}

fn gc(
    store: &RuntimeStore,
    blocker: Option<&str>,
    keep: BTreeMap<RuntimeKey, LockHash>,
) -> GcOutcome {
    store
        .gc(blocker.map(str::to_owned), keep)
        .recv_timeout(HANG_GUARD)
        .expect("gc reply")
}

#[test]
fn gc_keeps_every_named_folder_and_removes_the_rest() {
    let rig = Rig::new("gc");
    let keep = gc_tree(&rig);
    let store = rig.start();
    let GcOutcome::Done {
        mut removed,
        failed,
    } = gc(&store, None, keep)
    else {
        panic!("gc skipped");
    };
    removed.sort();
    let old = LockHash::of(b"old lock").folder_name();
    assert_eq!(
        removed,
        [
            "adapters/gone".to_owned(),
            format!("adapters/p/a/{old}"),
            "adapters/p/b".to_owned(),
            "node/0.9.0".to_owned(),
        ]
    );
    assert!(failed.is_empty());
    let root = rig.root();
    assert!(root.join("node/1.2.3").is_dir());
    assert!(rig
        .layout()
        .adapter_dir(&key("a"), &LockHash::of(b"lock-a"))
        .is_dir());
    // A disabled plugin is in the keep set the plugin host builds; its folder stays.
    assert!(rig
        .layout()
        .adapter_dir(
            &RuntimeKey::new("disabled", "a").unwrap(),
            &LockHash::of(b"lock-d")
        )
        .is_dir());
    for gone in ["node/0.9.0", "adapters/gone", "adapters/p/b"] {
        assert!(!root.join(gone).exists(), "{gone}");
    }
    assert!(!root.join(format!("adapters/p/a/{old}")).exists());
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

#[test]
fn gc_removes_nothing_when_the_plugin_side_blocks_it_or_the_host_lock_is_missing_or_invalid() {
    for case in ["blocked", "no lock", "invalid lock"] {
        let rig = Rig::new("gc-blocked");
        let keep = gc_tree(&rig);
        match case {
            "no lock" => std::fs::remove_file(rig.lock_path()).unwrap(),
            "invalid lock" => rig.write_lock("[node]\nversion = 1\n"),
            _ => {}
        }
        let store = rig.start();
        let blocker = (case == "blocked").then_some("the plugin scan was incomplete");
        let GcOutcome::Skipped { reason } = gc(&store, blocker, keep) else {
            panic!("{case}: gc ran");
        };
        match case {
            "blocked" => assert_eq!(reason, "the plugin scan was incomplete"),
            "no lock" => assert_eq!(reason, NO_LOCK),
            _ => assert!(reason.starts_with("runtime.lock.toml: "), "{reason}"),
        }
        for kept in ["node/0.9.0", "adapters/gone", "adapters/p/b"] {
            assert!(rig.root().join(kept).exists(), "{case}: {kept}");
        }
        stop(&store);
    }
}

#[test]
fn a_crash_between_the_gc_rename_and_the_delete_leaves_only_tmp_debris_that_the_next_start_sweeps()
{
    let mut rig = Rig::new("gc-crash");
    std::fs::create_dir_all(rig.root().join("node/0.9.0/lib")).unwrap();
    std::fs::write(rig.root().join("node/0.9.0/lib/file"), "x").unwrap();
    rig.seams.gc_stop_after_rename = true;
    let store = rig.start();
    assert_eq!(
        gc(&store, None, BTreeMap::new()),
        GcOutcome::Done {
            removed: vec!["node/0.9.0".into()],
            failed: Vec::new()
        }
    );
    stop(&store);
    drop(store);
    assert!(!rig.root().join("node/0.9.0").exists());
    assert_eq!(rig.tmp_left().len(), 1, "{:?}", rig.tmp_left());

    rig.seams.gc_stop_after_rename = false;
    let store = rig.start();
    // The sweep runs before the worker's first job.
    rig_checkpoint(&store);
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

/// ★A running agent's adapter survives a GC whose keep set no longer names it★ — the one GC of a daemon run keeps what this
///   process made ready, so the Node and script an `AdapterLaunch` handed out still exist (there is no in-use set).
#[test]
fn gc_keeps_what_this_process_made_ready_even_when_the_keep_set_omits_it() {
    let rig = Rig::new("gc-used");
    let store = rig.start();
    let a = key("a");
    store.ensure(&[demand("a", b"lock-a")]);
    wait_for(&store, "ready", |s| settled(s, std::slice::from_ref(&a)));
    let launch = store
        .adapter_launch(&a)
        .expect("a ready adapter hands out its launch");
    let GcOutcome::Done { removed, .. } = gc(&store, None, BTreeMap::new()) else {
        panic!("gc skipped");
    };
    assert!(removed.is_empty(), "{removed:?}");
    assert!(rig
        .layout()
        .adapter_dir(&a, &LockHash::of(b"lock-a"))
        .is_dir());
    assert!(
        launch.node.exists(),
        "the launch's Node is gone: {launch:?}"
    );
    assert!(
        launch.script.exists(),
        "the launch's script is gone: {launch:?}"
    );
    stop(&store);
}

/// Makes `link` a directory link (a junction on Windows) to `target`; `false` = this machine cannot, and the test is
/// skipped with a line saying so.
fn try_link(target: &Path, link: &Path) -> bool {
    std::fs::create_dir_all(target).unwrap();
    match engram_dashboard_platform::fs::link_dir(target, link) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("skipped: no directory link here: {e}");
            false
        }
    }
}

// `adapters/q/a`: an adapter folder under a plugin no keep names, which GC would otherwise remove whole.
#[test]
fn a_link_below_the_store_root_stops_gc_and_the_sweep_never_deletes_through_one() {
    let p = key("a");
    for linked in [
        "node",
        "adapters",
        "adapters/p",
        "adapters/p/a",
        "adapters/q/a",
        ".tmp",
    ] {
        let rig = Rig::new("gc-link");
        let outside = rig.scratch.0.join("outside");
        // What a delete through the link would reach.
        let bait = outside.join("0.9.0").join("bait");
        std::fs::create_dir_all(&bait).unwrap();
        let link = rig.root().join(linked);
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        if !try_link(&outside, &link) {
            return;
        }
        let debris = rig.layout().tmp_dir().join("debris");
        if linked != "node" && linked != ".tmp" {
            std::fs::create_dir_all(rig.root().join("node/0.9.0")).unwrap();
        }
        if linked != ".tmp" {
            std::fs::create_dir_all(&debris).unwrap();
        }
        let store = rig.start();
        // The sweep ran before this reply.
        rig_checkpoint(&store);
        if linked != ".tmp" {
            assert!(
                !debris.exists(),
                "{linked:?}: the sweep checks only the root and .tmp"
            );
        }
        let mut keep = BTreeMap::new();
        keep.insert(p.clone(), LockHash::of(b"lock-a"));
        let outcome = gc(&store, None, keep);
        let GcOutcome::Skipped { reason } = &outcome else {
            panic!("{linked:?}: {outcome:?}");
        };
        assert!(reason.ends_with("is a link"), "{linked:?}: {reason}");
        assert!(
            bait.exists(),
            "{linked:?}: nothing deleted through the link"
        );
        if linked != "node" && linked != ".tmp" {
            assert!(rig.root().join("node/0.9.0").exists(), "{linked:?}");
        }
        stop(&store);
        engram_dashboard_platform::fs::unlink_dir(&link).unwrap();
    }
}

#[test]
fn a_store_root_that_is_a_link_is_used_at_its_target_and_a_link_below_it_still_stops_gc() {
    let rig = Rig::new("root-link");
    let target = rig.scratch.0.join("moved");
    std::fs::create_dir_all(target.join("node/0.9.0")).unwrap();
    std::fs::create_dir_all(target.join(".tmp/debris")).unwrap();
    std::fs::create_dir_all(rig.root().parent().unwrap()).unwrap();
    if !try_link(&target, &rig.root()) {
        return;
    }
    let store = rig.start();
    rig_checkpoint(&store);
    assert!(
        !target.join(".tmp/debris").exists(),
        "the sweep ran at the target"
    );
    assert_eq!(
        gc(&store, None, BTreeMap::new()),
        GcOutcome::Done {
            removed: vec!["node/0.9.0".into()],
            failed: Vec::new()
        }
    );
    assert!(!target.join("node/0.9.0").exists());
    let outside = rig.scratch.0.join("outside");
    let bait = outside.join("p").join("bait");
    std::fs::create_dir_all(&bait).unwrap();
    assert!(try_link(&outside, &target.join("adapters")));
    assert_eq!(
        gc(&store, None, BTreeMap::new()),
        GcOutcome::Skipped {
            reason: "adapters is a link".into()
        }
    );
    assert!(bait.exists());
    stop(&store);
    engram_dashboard_platform::fs::unlink_dir(&target.join("adapters")).unwrap();
    engram_dashboard_platform::fs::unlink_dir(&rig.root()).unwrap();
}

// T-131: on Unix a 0555 folder keeps its entries until it gets its owner write bit back; on Windows the folder's
//   read-only attribute keeps nothing, so there the test passes either way.
#[test]
fn the_start_sweep_removes_what_a_read_only_folder_holds() {
    let rig = Rig::new("sweep-read-only");
    let held = rig.layout().tmp_dir().join("npm-x").join("held");
    std::fs::create_dir_all(held.join("sub")).unwrap();
    std::fs::write(held.join("file"), "x").unwrap();
    let mut perms = std::fs::metadata(&held).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&held, perms).unwrap();
    let store = rig.start();
    rig_checkpoint(&store);
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

#[test]
fn gc_keeps_a_kept_folder_spelled_in_another_letter_case() {
    let rig = Rig::new("gc-case");
    let hash = LockHash::of(b"lock-a").folder_name().to_ascii_uppercase();
    let upper = rig.root().join("adapters").join("P").join("A").join(&hash);
    std::fs::create_dir_all(&upper).unwrap();
    let node = rig.root().join("node").join(VERSION);
    std::fs::create_dir_all(&node).unwrap();
    let store = rig.start();
    let keep = BTreeMap::from([(key("a"), LockHash::of(b"lock-a"))]);
    assert_eq!(
        gc(&store, None, keep),
        GcOutcome::Done {
            removed: Vec::new(),
            failed: Vec::new()
        }
    );
    assert!(upper.is_dir());
    assert!(node.is_dir());
    stop(&store);
}

// ---- pushes ----

fn downloading_pushes(seen: &Mutex<Vec<RuntimeSnapshot>>) -> Vec<u64> {
    seen.lock()
        .unwrap()
        .iter()
        .filter_map(|s| match s.node {
            EntryState::Downloading { bytes, .. } => Some(bytes),
            _ => None,
        })
        .collect()
}

#[test]
fn a_download_count_is_pushed_at_most_once_per_250_ms_and_every_state_change_at_once() {
    let rig = Rig::new("coalesce");
    let (commands, receive) = mpsc::channel();
    let (taken_send, taken) = mpsc::channel();
    rig.fetcher.then(FetchStep::Scripted {
        commands: receive,
        taken: taken_send,
        archive: fake_archive(),
    });
    let store = rig.start();
    let seen = record(&store);
    store.ensure(&[]);
    // The first Downloading is a state change: pushed without the clock moving.
    assert!(wait_until(HANG_GUARD, || downloading_pushes(&seen) == [0]));
    let progress = |bytes| {
        commands.send(Cmd::Progress(bytes)).unwrap();
        taken.recv_timeout(HANG_GUARD).unwrap();
    };
    progress(10);
    store.turn_notifier();
    assert_eq!(downloading_pushes(&seen), [0], "held");
    progress(20);
    rig.clock.advance(Duration::from_millis(249));
    store.turn_notifier();
    assert_eq!(downloading_pushes(&seen), [0], "still held at 249 ms");
    rig.clock.advance(Duration::from_millis(1));
    store.turn_notifier();
    assert_eq!(
        downloading_pushes(&seen),
        [0, 20],
        "the last count, at 250 ms"
    );
    progress(30);
    store.turn_notifier();
    assert_eq!(downloading_pushes(&seen), [0, 20], "held again");
    // The download ends inside the held span: the new states go out at once, the clock unmoved.
    commands.send(Cmd::Finish).unwrap();
    wait_for(&store, "ready", |s| s.node.usable());
    assert!(wait_until(HANG_GUARD, || seen
        .lock()
        .unwrap()
        .last()
        .is_some_and(|s| s.node.usable())));
    stop(&store);
}

#[test]
fn the_settle_push_resends_the_snapshot_once_a_second_after_a_terminal_state_while_the_worker_is_blocked(
) {
    let mut rig = Rig::new("settle");
    let copy = rig.scratch.0.join("copy");
    node_copy(&copy, host_key(), &rig.pinned_sha(), true);
    rig.override_dir = Some(copy);
    let (entered, release) = (Latch::default(), Latch::default());
    rig.installer.then(InstallStep::Hold {
        entered: entered.clone(),
        release: release.clone(),
    });
    let store = rig.start();
    let seen = record(&store);
    let a = key("a");
    store.ensure(&[demand("a", b"lock-a")]);
    assert!(entered.wait(), "the worker is blocked in the install");
    // Everything up to the blocked install has gone out: Node's Override (terminal) armed the settle push.
    assert!(wait_until(HANG_GUARD, || seen
        .lock()
        .unwrap()
        .last()
        .is_some_and(|s| matches!(s.node, EntryState::Override { .. })
            && adapter_state(s, &a) == Some(EntryState::Installing))));
    store.turn_notifier();
    let before = seen.lock().unwrap().len();
    let revision = store.snapshot().revision;
    rig.clock.advance(Duration::from_millis(999));
    store.turn_notifier();
    assert_eq!(seen.lock().unwrap().len(), before, "not before a second");
    rig.clock.advance(Duration::from_millis(1));
    store.turn_notifier();
    {
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), before + 1, "the settle push");
        assert_eq!(
            seen.last().unwrap().revision,
            revision,
            "the same snapshot again"
        );
    }
    rig.clock.advance(Duration::from_secs(10));
    store.turn_notifier();
    assert_eq!(seen.lock().unwrap().len(), before + 1, "once");
    release.open();
    wait_for(&store, "ready", |s| settled(s, std::slice::from_ref(&a)));
    stop(&store);
}

// ---- cancel and exit ----

#[test]
fn cancel_returns_while_a_listener_call_is_in_flight_and_wait_exit_waits_for_that_call() {
    let rig = Rig::new("cancel-listener");
    let store = Arc::new(rig.start());
    let (inside, release) = (Latch::default(), Latch::default());
    let calls = Arc::new(AtomicUsize::new(0));
    {
        let (inside, release, calls) = (inside.clone(), release.clone(), calls.clone());
        assert!(store.on_change(move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            inside.open();
            assert!(release.wait(), "released");
        }));
    }
    store.ensure(&[demand("a", b"lock-a")]);
    assert!(inside.wait(), "a listener call is in progress");
    let (returned, cancelled) = mpsc::channel();
    {
        let store = store.clone();
        std::thread::spawn(move || {
            store.cancel();
            returned.send(()).unwrap();
        });
    }
    cancelled
        .recv_timeout(HANG_GUARD)
        .expect("cancel returned with the listener still blocked");
    // runtime-notify is inside the listener, so not both threads have ended — whatever the worker does.
    assert!(!store.wait_exit(Duration::ZERO));
    release.open();
    assert!(store.wait_exit(HANG_GUARD));
    assert_eq!(calls.load(Ordering::SeqCst), 1, "only the call in flight");
}

#[test]
fn a_push_whose_cancel_check_comes_after_cancel_is_never_delivered() {
    let mut rig = Rig::new("cancel-no-call");
    let (parked, release) = (Latch::default(), Latch::default());
    {
        let (parked, release) = (parked.clone(), release.clone());
        rig.seams.pause = Some(Arc::new(move |point| {
            if point == "notify-before-check" {
                parked.open();
                assert!(release.wait(), "released");
            }
        }));
    }
    let store = rig.start();
    let calls = Arc::new(AtomicUsize::new(0));
    {
        let calls = calls.clone();
        assert!(store.on_change(move |_| {
            calls.fetch_add(1, Ordering::SeqCst);
        }));
    }
    store.ensure(&[demand("a", b"lock-a")]);
    // runtime-notify holds a due snapshot and has not checked the cancel yet.
    assert!(parked.wait(), "parked before the check");
    store.cancel();
    release.open();
    assert!(store.wait_exit(HANG_GUARD));
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn wait_exit_callers_wait_side_by_side_each_with_its_own_timeout() {
    let rig = Rig::new("wait-exit");
    let (entered, release) = (Latch::default(), Latch::default());
    rig.fetcher.then(FetchStep::Uninterruptible {
        entered: entered.clone(),
        release: release.clone(),
    });
    let store = Arc::new(rig.start());
    store.ensure(&[]);
    assert!(entered.wait(), "the worker is held");
    store.cancel();
    let long = {
        let store = store.clone();
        std::thread::spawn(move || store.wait_exit(HANG_GUARD))
    };
    assert!(
        wait_until(HANG_GUARD, || store.exit_waiters() == 1),
        "the long caller is inside wait_exit"
    );
    // A zero timeout answers at once although the other caller is waiting (the worker is held).
    let (answer, answered) = mpsc::channel();
    {
        let store = store.clone();
        std::thread::spawn(move || answer.send(store.wait_exit(Duration::ZERO)).unwrap());
    }
    assert!(!answered.recv_timeout(HANG_GUARD).expect("answered at once"));
    assert!(!long.is_finished());
    release.open();
    assert!(long.join().unwrap());
}

/// A fetch step the cancel cannot interrupt stands in for a blocking request step (name resolution — whose bound is
/// ureq's resolve timeout, not this store's): the worker ends right after the step returns.
#[test]
fn cancel_during_a_blocked_fetch_step_ends_the_worker_right_after_it() {
    let rig = Rig::new("cancel-blocked");
    let (entered, release) = (Latch::default(), Latch::default());
    rig.fetcher.then(FetchStep::Uninterruptible {
        entered: entered.clone(),
        release: release.clone(),
    });
    let store = rig.start();
    store.ensure(&[demand("a", b"lock-a")]);
    assert!(entered.wait(), "the worker is in the step");
    store.cancel();
    // The step does not see the cancel: the worker is still in it.
    assert!(!store.wait_exit(Duration::ZERO));
    release.open();
    assert!(store.wait_exit(HANG_GUARD));
    assert!(!rig.journal(None).contains(&EntryState::Unpacking));
    assert!(rig.installer.calls().is_empty());
    assert_swept_by_next_start(&rig);
}

#[test]
fn a_gc_queued_or_asked_after_a_cancel_is_answered_cancelled() {
    let rig = Rig::new("gc-cancel");
    std::fs::create_dir_all(rig.root().join("node/0.9.0")).unwrap();
    let (entered, release) = (Latch::default(), Latch::default());
    rig.fetcher.then(FetchStep::Uninterruptible {
        entered: entered.clone(),
        release: release.clone(),
    });
    let store = rig.start();
    store.ensure(&[]);
    assert!(entered.wait(), "the worker is held");
    let queued = store.gc(None, BTreeMap::new());
    store.cancel();
    let cancelled = GcOutcome::Skipped {
        reason: "cancelled".into(),
    };
    // Nothing asks a GC again before this reply: the worker's end answers the queued one.
    release.open();
    assert_eq!(
        queued.recv_timeout(HANG_GUARD).unwrap(),
        cancelled,
        "queued before it"
    );
    assert!(store.wait_exit(HANG_GUARD));
    assert_eq!(
        gc(&store, None, BTreeMap::new()),
        cancelled,
        "asked after the cancel"
    );
    assert!(rig.root().join("node/0.9.0").exists());
}

#[test]
fn a_gc_queued_or_asked_after_the_worker_panicked_is_answered_that_the_worker_ended() {
    let mut rig = Rig::new("worker-panic");
    std::fs::create_dir_all(rig.root().join("node/0.9.0")).unwrap();
    let (parked, release) = (Latch::default(), Latch::default());
    {
        let (parked, release) = (parked.clone(), release.clone());
        rig.seams.pause = Some(Arc::new(move |point| {
            if point == "adapter-before-finish" {
                parked.open();
                assert!(release.wait(), "released");
                panic!("test: the worker panics");
            }
        }));
    }
    let store = rig.start();
    store.ensure(&[demand("a", b"lock-a")]);
    assert!(parked.wait(), "the worker is parked");
    assert_eq!(store.ended_unplanned(), None, "both threads run");
    let queued = store.gc(None, BTreeMap::new());
    release.open();
    let ended = GcOutcome::Skipped {
        reason: "the runtime store worker ended".into(),
    };
    assert_eq!(queued.recv_timeout(HANG_GUARD).unwrap(), ended, "queued");
    assert_eq!(gc(&store, None, BTreeMap::new()), ended, "asked after");
    assert!(rig.root().join("node/0.9.0").exists());
    // ADR-0475: the unplanned end is what the manager's runtime port reports as the store being dead; a cancel is not.
    assert!(
        wait_until(HANG_GUARD, || store.ended_unplanned().is_some()),
        "the worker's panic reads as an unplanned end"
    );
    stop(&store);
    assert_eq!(store.ended_unplanned(), None, "after a cancel, never");
}

fn real_fetcher(retries: u32, backoff: Duration) -> HttpFetcher {
    HttpFetcher::for_tests(
        &ProxySettings::default(),
        FetchLimits {
            resolve: Duration::from_secs(5),
            connect: Duration::from_secs(5),
            per_read: HANG_GUARD,
            total: HANG_GUARD * 4,
            retries,
            backoff,
            ..FetchLimits::default()
        },
        None,
    )
    .expect("fetcher")
}

#[test]
fn cancel_during_a_body_read_ends_the_worker() {
    let rig = Rig::new("cancel-read");
    let server = FileServer::http(|_| Reply::Trickle {
        chunk: vec![0; 16],
        every: Duration::from_millis(20),
    });
    rig.write_lock(&lock_text(&server.base(), &fake_archive()));
    let fetcher = real_fetcher(0, Duration::from_secs(1));
    let store = rig.start_with(Arc::new(fetcher.clone()), rig.installer.clone());
    store.ensure(&[]);
    assert!(
        wait_until(HANG_GUARD, || fetcher.reads_started() > 2),
        "reading the body"
    );
    store.cancel();
    assert!(store.wait_exit(HANG_GUARD));
    assert!(matches!(
        store.snapshot().node,
        EntryState::Downloading { .. }
    ));
    assert_swept_by_next_start(&rig);
}

#[test]
fn cancel_during_a_backoff_wait_ends_the_worker() {
    let rig = Rig::new("cancel-backoff");
    let server = FileServer::http(|_| Reply::Status(503));
    rig.write_lock(&lock_text(&server.base(), &fake_archive()));
    // An hour's backoff: only the cancel's wake-up ends it within the guard.
    let store = rig.start_with(
        Arc::new(real_fetcher(3, Duration::from_secs(3600))),
        rig.installer.clone(),
    );
    store.ensure(&[]);
    assert!(
        wait_until(HANG_GUARD, || store.cancel_waiters() == 1),
        "in the backoff"
    );
    store.cancel();
    assert!(store.wait_exit(HANG_GUARD));
    assert_eq!(server.connections(), 1);
}

#[test]
fn cancel_during_extraction_ends_the_worker_and_leaves_the_staging_folder_to_the_next_sweep() {
    let mut rig = Rig::new("cancel-unpack");
    let entered = Latch::default();
    {
        let entered = entered.clone();
        rig.seams.unpack = Some(Arc::new(move |_, staging: &Path, cancel: &Cancel| {
            std::fs::write(staging.join("partial"), "x").unwrap();
            entered.open();
            // As the real unpack: the cancel is seen between entries.
            assert!(cancel.wait(HANG_GUARD), "cancelled");
            Err(UnpackError::Cancelled)
        }));
    }
    let store = rig.start();
    store.ensure(&[]);
    assert!(entered.wait(), "unpacking");
    store.cancel();
    assert!(store.wait_exit(HANG_GUARD));
    assert_eq!(store.snapshot().node, EntryState::Unpacking);
    assert!(!rig.layout().node_dir(VERSION).exists());
    assert_swept_by_next_start(&rig);
}

/// The Node.js on PATH (or `ENGRAM_TEST_NODE`) and the npm package folder beside it — `node_modules/npm` next to it on
/// Windows, `../lib/node_modules/npm` elsewhere.
fn runner_node() -> (PathBuf, PathBuf) {
    let exe = format!("node{}", std::env::consts::EXE_SUFFIX);
    let node = std::env::var_os("ENGRAM_TEST_NODE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?)
                .map(|dir| dir.join(&exe))
                .find(|p| p.is_file())
        })
        .expect("Node.js on PATH (or ENGRAM_TEST_NODE)");
    let node = dunce::canonicalize(node).expect("node path");
    let dir = node.parent().expect("node folder").to_owned();
    let npm = [
        dir.join("node_modules").join("npm"),
        dir.join("..").join("lib").join("node_modules").join("npm"),
    ]
    .into_iter()
    .find(|p| p.join("bin").join("npm-cli.js").is_file())
    .expect("npm beside the runner's Node.js");
    (node, npm)
}

/// An adapter folder in `plugin` with an empty dependency tree: npm runs only `ci`, with nothing to fetch.
fn empty_adapter(plugin: &Path) -> Vec<u8> {
    let dir = plugin.join("runtime").join("a");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("package.json"),
        json!({ "name": "x", "version": "1.0.0", "private": true }).to_string(),
    )
    .unwrap();
    let lock = json!({ "name": "x", "version": "1.0.0", "lockfileVersion": 3, "requires": true,
        "packages": { "": { "name": "x", "version": "1.0.0" } } })
    .to_string()
    .into_bytes();
    std::fs::write(dir.join("package-lock.json"), &lock).unwrap();
    lock
}

#[test]
fn cancel_during_npm_ends_the_worker_and_leaves_no_process() {
    let mut rig = Rig::new("cancel-npm");
    // A store copy whose Node.js is the runner's and whose npm CLI hangs.
    let copy = rig.scratch.0.join("copy");
    let node_dir = node_copy(&copy, host_key(), &rig.pinned_sha(), true);
    let (runner, _) = runner_node();
    let node = node_dir.join(node_path());
    std::fs::remove_file(&node).unwrap();
    if std::fs::hard_link(&runner, &node).is_err() {
        std::fs::copy(&runner, &node).expect("copy the runner's Node.js");
    }
    std::fs::write(node_dir.join(NPM_CLI), "setInterval(() => {}, 1000);\n").unwrap();
    rig.override_dir = Some(copy);
    let plugin = rig.scratch.0.join("plugin");
    let lock = empty_adapter(&plugin);
    let mut demand = demand("a", &lock);
    demand.plugin_dir = plugin;
    let seams = NpmSeams::default();
    let installer =
        NpmInstaller::with_seams(real_fetcher(0, Duration::from_secs(1)), seams.clone());
    let store = rig.start_with(rig.fetcher.clone(), Arc::new(installer));
    store.ensure(&[demand]);
    assert!(
        wait_until(HANG_GUARD, || !seams.spawns.lock().unwrap().is_empty()),
        "npm started: {:?}",
        store.snapshot()
    );
    store.cancel();
    assert!(store.wait_exit(HANG_GUARD));
    for spawn in seams.spawns.lock().unwrap().iter() {
        assert!(!pid_alive(spawn.pid), "npm {} ended", spawn.pid);
    }
    assert_eq!(
        adapter_state(&store.snapshot(), &key("a")),
        Some(EntryState::Installing)
    );
    assert_swept_by_next_start(&rig);
}

// ---- the whole pipeline over local servers ----

fn files_under(dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let name = format!("{prefix}/{}", entry.file_name().to_string_lossy());
        if kind.is_dir() {
            files_under(&entry.path(), &name, out);
        } else if kind.is_file() {
            out.push((name, std::fs::read(entry.path()).unwrap()));
        }
    }
}

/// A Node.js archive of the runner's Node.js and npm, in the layout the fake lock pins.
fn runner_archive() -> Vec<u8> {
    let (node, npm) = runner_node();
    let mut files = vec![(node_path(), std::fs::read(&node).unwrap())];
    files_under(&npm, "lib/node_modules/npm", &mut files);
    archive_of(&files)
}

/// The adapter package (`dist/index.js`) as a registry tarball.
fn adapter_tgz() -> Vec<u8> {
    adapter_tgz_with(&[])
}

/// [`adapter_tgz`] with `extra` files under `package/`.
fn adapter_tgz_with(extra: &[(&str, &str)]) -> Vec<u8> {
    adapter_tgz_of("console.log('adapter');\n", extra)
}

/// The adapter package with `index` as its `dist/index.js` and `extra` files under `package/`.
fn adapter_tgz_of(index: &str, extra: &[(&str, &str)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let extra: Vec<(String, &str)> = extra
        .iter()
        .map(|(path, body)| (format!("package/{path}"), *body))
        .collect();
    for (path, body) in [
        (
            "package/package.json",
            r#"{"name":"adapter","version":"1.0.0"}"#,
        ),
        ("package/dist/index.js", index),
    ]
    .into_iter()
    .chain(extra.iter().map(|(path, body)| (path.as_str(), *body)))
    {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(0);
        builder
            .append_data(&mut header, path, body.as_bytes())
            .unwrap();
    }
    builder.into_inner().unwrap().finish().unwrap()
}

/// The plugin folder's adapter `a` on the registry at `base`, as a demand.
fn registry_demand(plugin: &Path, base: &str, tgz: &[u8]) -> RuntimeDemand {
    let dir = plugin.join("runtime").join("a");
    std::fs::create_dir_all(&dir).unwrap();
    let deps = json!({ "adapter": "^1.0.0" });
    std::fs::write(
        dir.join("package.json"),
        json!({ "name": "x", "version": "1.0.0", "private": true, "dependencies": deps })
            .to_string(),
    )
    .unwrap();
    let integrity = format!(
        "sha512-{}",
        base64::engine::general_purpose::STANDARD.encode(Sha512::digest(tgz))
    );
    let lock = serde_json::to_vec_pretty(&json!({
        "name": "x", "version": "1.0.0", "lockfileVersion": 3, "requires": true,
        "packages": {
            "": { "name": "x", "version": "1.0.0", "dependencies": deps },
            "node_modules/adapter": {
                "version": "1.0.0",
                "resolved": format!("{base}adapter/-/adapter-1.0.0.tgz"),
                "integrity": integrity,
            },
        },
    }))
    .unwrap();
    std::fs::write(dir.join("package-lock.json"), &lock).unwrap();
    let plugin_lock = PluginLock::parse(&format!(
        "registry = \"{base}\"\n[adapters.a]\ndir = \"runtime/a\"\nbin = \"node_modules/adapter/dist/index.js\"\n"
    ))
    .unwrap();
    RuntimeDemand {
        key: key("a"),
        plugin_dir: plugin.to_owned(),
        lock: DemandLock::Locked {
            registry: plugin_lock.registry,
            adapter: plugin_lock.adapters["a"].clone(),
            lock_hash: LockHash::of(&lock),
        },
        source: DemandSource::MayDownload,
    }
}

fn real_store(rig: &Rig) -> RuntimeStore {
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    RuntimeStore::new(StoreConfig {
        root: rig.root(),
        host_lock: Some(rig.lock_path()),
        log_dir: rig.scratch.0.join("data").join("logs"),
        override_dir: None,
        prefetch: true,
        fetcher: Arc::new(real_fetcher(0, Duration::from_secs(1))),
        installer: Arc::new(NpmInstaller::new(real_fetcher(0, Duration::from_secs(1)))),
        clock,
        parent_env: std::env::vars_os().collect::<Vec<(OsString, OsString)>>(),
        bundle: None,
    })
    .expect("store")
}

#[test]
fn the_whole_pipeline_installs_node_and_an_adapter_over_local_servers() {
    let rig = Rig::new("e2e");
    let archive = runner_archive();
    let tgz = adapter_tgz();
    let node_path_url = format!("/v{VERSION}/{}", archive_name());
    let server = {
        let (archive, tgz) = (archive.clone(), tgz.clone());
        FileServer::http(move |path| {
            if path == node_path_url {
                Reply::Ok(archive.clone())
            } else if path == "/adapter/-/adapter-1.0.0.tgz" {
                Reply::Ok(tgz.clone())
            } else {
                Reply::Status(404)
            }
        })
    };
    rig.write_lock(&lock_text(&server.base(), &archive));
    let demand = registry_demand(&rig.scratch.0.join("plugin"), &server.base(), &tgz);
    let store = real_store(&rig);
    store.ensure(&[demand]);
    let a = key("a");
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert!(
        matches!(snapshot.node, EntryState::Ready { .. }),
        "{snapshot:?}"
    );
    assert!(
        matches!(adapter_state(&snapshot, &a), Some(EntryState::Ready { .. })),
        "{snapshot:?}"
    );
    let launch = store.adapter_launch(&a).expect("launch");
    assert!(launch.script.is_file());
    let output = std::process::Command::new(&launch.node)
        .arg(&launch.script)
        .output()
        .expect("the installed Node.js runs");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "adapter");
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

#[test]
fn a_404_on_the_node_archive_fails_with_its_origin_and_file_name_but_not_its_path() {
    let rig = Rig::new("e2e-404");
    let server = FileServer::http(|_| Reply::Status(404));
    rig.write_lock(&lock_text(&server.base(), &fake_archive()));
    let store = real_store(&rig);
    let a = key("a");
    store.ensure(&[demand("a", b"lock-a")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    let EntryState::Failed { reason, url } = &snapshot.node else {
        panic!("{snapshot:?}");
    };
    let origin = server.base().trim_end_matches('/').to_owned();
    assert_eq!(url.as_deref(), Some(origin.as_str()));
    assert!(reason.contains(&origin), "{reason}");
    assert!(reason.contains(&archive_name()), "{reason}");
    assert!(reason.contains("HTTP status 404"), "{reason}");
    assert!(
        !reason.contains(&format!("/v{VERSION}/")),
        "no URL path: {reason}"
    );
    assert!(
        matches!(adapter_state(&snapshot, &a), Some(EntryState::Failed { reason, .. }) if reason.starts_with("needs Node: ")),
        "{snapshot:?}"
    );
    assert_eq!(server.paths(), [format!("/v{VERSION}/{}", archive_name())]);
    stop(&store);
}

// ---- the release bundle (ADR-0516) ----

/// A path past the 100 bytes a plain tar header holds once it is under an archive's top folder.
const LONG_PATH: &str =
    "lib/a-folder-name-long-enough-for-ustar/another-folder-name-to-pass-one-hundred/file-with-a-long-name.js";

/// The lockfile the fixture bundle's adapter `p/a` was installed from.
const ADAPTER_LOCK: &[u8] = b"lock-a";

/// One entry of a fixture tree.
enum Fixture {
    /// The content and whether the unpacked file carries an executable bit.
    File(Vec<u8>, bool),
    Link(String),
}

/// The tree summary by the rule in `runtime::bundle`'s header, worked out here from the fixture's own description — every
/// folder the paths imply plus `folders`, each file's size, SHA-256 and executable bit, each link's target — not by the
/// store's code.
fn rule_summary(entries: &[(String, Fixture)], folders: &[&str]) -> TreeSummary {
    let record = |fields: &[&[u8]]| -> Vec<u8> {
        fields
            .iter()
            .flat_map(|f| f.iter().copied().chain([0u8]))
            .collect()
    };
    let mut records: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for folder in folders {
        records.insert((*folder).to_owned(), record(&[b"d", folder.as_bytes()]));
    }
    let (mut files, mut bytes) = (0, 0);
    for (path, kind) in entries {
        for (end, _) in path.match_indices('/') {
            let folder = &path[..end];
            records.insert(folder.to_owned(), record(&[b"d", folder.as_bytes()]));
        }
        let entry = match kind {
            Fixture::File(body, executable) => {
                files += 1;
                bytes += body.len() as u64;
                record(&[
                    b"f",
                    path.as_bytes(),
                    body.len().to_string().as_bytes(),
                    hex(&Sha256::digest(body)).as_bytes(),
                    if *executable { b"x" } else { b"-" },
                ])
            }
            Fixture::Link(target) => {
                files += 1;
                record(&[b"l", path.as_bytes(), target.as_bytes()])
            }
        };
        records.insert(path.clone(), entry);
    }
    let mut hasher = Sha256::new();
    for entry in records.values() {
        hasher.update(entry);
    }
    TreeSummary {
        count: TreeCount { files, bytes },
        digest: hasher.finalize().into(),
    }
}

/// The fake Node.js as unpacked: a tar's `0o755` keeps its executable bit; a zip (`win-*` keys) carries none.
fn node_fixture() -> Vec<(String, Fixture)> {
    let executable = !host_key().starts_with("win-");
    fake_node_files()
        .into_iter()
        .map(|(path, body)| (path, Fixture::File(body, executable)))
        .collect()
}

/// The fixture adapter install: (path, content, tar mode). The long-name file is `0o755`.
fn adapter_files() -> Vec<(&'static str, &'static [u8], u32)> {
    vec![
        (BIN, b"module.exports = 1;\n", 0o644),
        ("package.json", b"{}", 0o644),
        (LONG_PATH, b"long", 0o755),
    ]
}

fn adapter_fixture() -> Vec<(String, Fixture)> {
    adapter_files()
        .into_iter()
        .map(|(path, body, mode)| {
            // The bit survives only where the OS has one (`platform::fs::is_executable`).
            let executable = HAS_EXECUTABLE_BIT && mode & 0o111 != 0;
            (path.to_owned(), Fixture::File(body.to_vec(), executable))
        })
        .collect()
}

/// A tar.gz of `files` under the single top folder `top`, written here and not by the builder; a name past 100 bytes
/// goes in as a GNU long-name entry.
fn tgz_of(top: &str, files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (path, body, mode) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(*mode);
        header.set_mtime(0);
        builder
            .append_data(&mut header, format!("{top}/{path}"), *body)
            .expect("tar entry");
    }
    builder.into_inner().expect("tar").finish().expect("gzip")
}

enum ManifestFile {
    Written,
    Text(String),
    Absent,
}

/// A bundle as a release of the rig's pins ships it: the fake Node.js and adapter `p/a` (lock [`ADAPTER_LOCK`]). A test
/// edits the parts before [`BundleParts::write`].
struct BundleParts {
    manifest: BundleManifest,
    manifest_file: ManifestFile,
    /// `None` = the file is left out.
    node_archive: Option<Vec<u8>>,
    adapter_archive: Option<Vec<u8>>,
    /// Where the adapter archive is written, whatever the manifest says.
    adapter_rel: String,
}

fn bundle_parts() -> BundleParts {
    let lock = LockHash::of(ADAPTER_LOCK);
    let adapter_archive = tgz_of(&lock.folder_name(), &adapter_files());
    let adapter_rel = format!("adapters/p/a-{}.tar.gz", lock.folder_name());
    BundleParts {
        manifest: BundleManifest {
            platform: host_key().into(),
            node: BundledNode {
                version: VERSION.into(),
                file: archive_name(),
                tree: rule_summary(&node_fixture(), &[]),
            },
            adapters: vec![BundledAdapter {
                plugin: "p".into(),
                adapter: "a".into(),
                lock_hash: lock.hex(),
                omit_optional: true,
                npm_host: npm_host().id(),
                node_version: VERSION.into(),
                npm_version: "9.8.7".into(),
                archive: adapter_rel.clone(),
                sha256: Sha256::digest(&adapter_archive).into(),
                tree: rule_summary(&adapter_fixture(), &[]),
            }],
        },
        manifest_file: ManifestFile::Written,
        node_archive: Some(fake_archive()),
        adapter_archive: Some(adapter_archive),
        adapter_rel,
    }
}

impl BundleParts {
    fn write(&self, dir: &Path) {
        std::fs::create_dir_all(dir.join("adapters").join("p")).unwrap();
        if let Some(archive) = &self.node_archive {
            std::fs::write(dir.join(archive_name()), archive).unwrap();
        }
        if let Some(archive) = &self.adapter_archive {
            std::fs::write(bundle_path(dir, &self.adapter_rel), archive).unwrap();
        }
        let manifest = match &self.manifest_file {
            ManifestFile::Written => Some(self.manifest.to_toml()),
            ManifestFile::Text(text) => Some(text.clone()),
            ManifestFile::Absent => None,
        };
        if let Some(text) = manifest {
            std::fs::write(dir.join(BUNDLE_MANIFEST), text).unwrap();
        }
    }
}

/// A rig whose store is a release's — `parts` written as its bundle — with every download failing.
fn release_rig(tag: &str, parts: &BundleParts) -> Rig {
    let mut rig = Rig::new(tag);
    *rig.fetcher.fallback.lock().unwrap() =
        Fallback::Fail(FetchFailure::Network("the network is down".into()));
    let dir = rig.scratch.0.join("install").join("runtime");
    parts.write(&dir);
    rig.bundle = Some(dir);
    rig
}

fn bundled(adapter: &str, lock: &[u8]) -> RuntimeDemand {
    RuntimeDemand {
        source: DemandSource::BundledOnly,
        ..demand(adapter, lock)
    }
}

fn assert_no_download_or_npm(rig: &Rig) {
    assert_eq!(rig.fetcher.calls(), 0, "downloads");
    assert!(
        rig.installer.calls().is_empty(),
        "npm installs: {:?}",
        rig.installer.calls()
    );
}

fn reinstall(reason: &str) -> bool {
    reason.ends_with(" — reinstall Engram")
}

#[test]
fn a_bundle_manifest_reads_back_as_written_and_refuses_unknown_keys_and_bad_values() {
    let manifest = bundle_parts().manifest;
    let text = manifest.to_toml();
    assert_eq!(BundleManifest::parse(&text), Ok(manifest.clone()));
    for (at, insert) in [
        ("platform = ", "extra = 1\n"),
        ("[node]\n", "[node]\nextra = 1\n"),
        ("[[adapters]]\n", "[[adapters]]\nextra = 1\n"),
    ] {
        let broken = if at.starts_with('[') {
            text.replacen(at, insert, 1)
        } else {
            text.replacen(at, &format!("{insert}{at}"), 1)
        };
        let err = BundleManifest::parse(&broken).expect_err("an unknown key");
        assert!(err.to_string().contains("unknown key"), "{err}");
    }
    let secret = "secret-token-value";
    type Edit = Box<dyn Fn(&mut BundleManifest)>;
    let cases: Vec<(&str, Edit)> = vec![
        (
            "adapters[0].sha256",
            Box::new(|m| m.adapters[0].sha256 = [0; 32]),
        ),
        (
            "platform key",
            Box::new(|m| m.platform = "Not A Key".into()),
        ),
        (
            "node.file",
            Box::new(|m| m.node.file = "sub/node.zip".into()),
        ),
        (
            "adapters[0].archive",
            Box::new(|m| m.adapters[0].archive = "../escape.tar.gz".into()),
        ),
        (
            "adapters[0].archive",
            Box::new(|m| m.adapters[0].archive = "adapters/p/a.zip".into()),
        ),
        (
            "adapters[0].npm_version",
            Box::new(move |m| m.adapters[0].npm_version = secret.into()),
        ),
        (
            "adapters[1].adapter",
            Box::new(|m| m.adapters.push(m.adapters[0].clone())),
        ),
    ];
    for (field, edit) in cases {
        let mut bad = manifest.clone();
        edit(&mut bad);
        let mut text = bad.to_toml();
        if field == "adapters[0].sha256" {
            text = text.replacen(
                &format!("sha256 = \"{}\"", hex(&[0; 32])),
                "sha256 = \"not-hex\"",
                1,
            );
        }
        let err = BundleManifest::parse(&text).expect_err(field).to_string();
        assert!(err.contains(field), "{field}: {err}");
        assert!(!err.contains(secret), "the value is not repeated: {err}");
    }
}

#[test]
fn a_release_copies_node_and_a_bundled_adapter_from_its_bundle_with_no_download_or_npm() {
    let parts = bundle_parts();
    let rig = release_rig("bundle-copy", &parts);
    let store = rig.start();
    let a = key("a");
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    let node_dir = rig.layout().node_dir(VERSION);
    let adapter_dir = rig.layout().adapter_dir(&a, &LockHash::of(ADAPTER_LOCK));
    assert_eq!(
        snapshot.node,
        EntryState::Ready {
            path: node_dir.clone()
        }
    );
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Ready {
            path: adapter_dir.clone()
        })
    );
    assert_no_download_or_npm(&rig);
    assert_eq!(
        rig.journal(None),
        [
            EntryState::Verifying,
            EntryState::Unpacking,
            EntryState::Ready {
                path: node_dir.clone()
            }
        ]
    );
    assert_eq!(
        rig.journal(Some(&a)),
        [
            EntryState::Queued,
            EntryState::Verifying,
            EntryState::Unpacking,
            EntryState::Ready {
                path: adapter_dir.clone()
            }
        ]
    );
    // The store wrote both markers itself, naming this host's pins.
    let marker = |dir: &Path| -> ReadyMarker {
        serde_json::from_slice(&std::fs::read(StoreLayout::ready_marker(dir)).unwrap()).unwrap()
    };
    let ReadyMarker::Node {
        node_version,
        npm_version,
        artifact_key,
        archive_sha256,
        ..
    } = marker(&node_dir)
    else {
        panic!("not a Node marker");
    };
    assert_eq!(
        (
            node_version.as_str(),
            npm_version.as_str(),
            artifact_key.as_str()
        ),
        (VERSION, "9.8.7", host_key())
    );
    assert_eq!(archive_sha256, rig.pinned_sha());
    let ReadyMarker::Adapter {
        node_version,
        npm_version,
        lock_hash,
        omit_optional,
        platform,
        ..
    } = marker(&adapter_dir)
    else {
        panic!("not an adapter marker");
    };
    assert_eq!(
        (node_version.as_str(), npm_version.as_str(), omit_optional),
        (VERSION, "9.8.7", true)
    );
    assert_eq!(
        (lock_hash, platform),
        (LockHash::of(ADAPTER_LOCK).hex(), npm_host().id())
    );
    // The copies hold what the manifest describes by the one rule — the marker on disk counted out of both.
    let cancel = Cancel::new();
    assert_eq!(
        tree_summary(&node_dir, &cancel).unwrap(),
        parts.manifest.node.tree
    );
    assert_eq!(
        tree_summary(&adapter_dir, &cancel).unwrap(),
        parts.manifest.adapters[0].tree
    );
    assert_eq!(
        std::fs::read(bundle_path(&adapter_dir, LONG_PATH)).unwrap(),
        b"long"
    );
    let launch = store.adapter_launch(&a).expect("launch");
    assert_eq!(launch.node, node_dir.join(node_path()));
    assert_eq!(launch.script, adapter_dir.join(BIN));
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

#[test]
fn the_override_and_a_ready_store_folder_come_before_the_bundle() {
    // The bundle folder does not exist: reaching it would fail the entry.
    let mut rig = Rig::new("bundle-order");
    *rig.fetcher.fallback.lock().unwrap() =
        Fallback::Fail(FetchFailure::Network("the network is down".into()));
    rig.bundle = Some(rig.scratch.0.join("install").join("runtime"));
    let node_dir = node_copy(&rig.root(), host_key(), &rig.pinned_sha(), true);
    let stored_b = adapter_copy(&rig.root(), "b", b"lock-b", &npm_host().id());
    let copy = rig.scratch.0.join("copy");
    let override_a = adapter_copy(&copy, "a", b"lock-a", &npm_host().id());
    rig.override_dir = Some(copy);
    let store = rig.start();
    let (a, b) = (key("a"), key("b"));
    store.ensure(&[bundled("a", b"lock-a"), bundled("b", b"lock-b")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, &[a.clone(), b.clone()]));
    assert_eq!(snapshot.node, EntryState::Ready { path: node_dir });
    let Some(EntryState::Override { path }) = adapter_state(&snapshot, &a) else {
        panic!("{snapshot:?}");
    };
    assert!(same_file(&path, &override_a), "{path:?}");
    assert_eq!(
        adapter_state(&snapshot, &b),
        Some(EntryState::Ready { path: stored_b })
    );
    assert_no_download_or_npm(&rig);
    stop(&store);
}

#[test]
fn a_may_download_demand_in_a_release_is_installed_not_copied() {
    let rig = release_rig("bundle-third-party", &bundle_parts());
    let store = rig.start();
    let q = key("q");
    store.ensure(&[demand("q", b"lock-q")]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&q)));
    let node_dir = rig.layout().node_dir(VERSION);
    assert_eq!(
        snapshot.node,
        EntryState::Ready {
            path: node_dir.clone()
        }
    );
    assert!(
        matches!(adapter_state(&snapshot, &q), Some(EntryState::Ready { .. })),
        "{snapshot:?}"
    );
    assert_eq!(rig.fetcher.calls(), 0, "Node came from the bundle");
    assert_eq!(rig.installer.calls(), [(q, node_dir.join(node_path()))]);
    stop(&store);
}

/// Runs a release over `parts` with `p/a` bundled-only and returns its settled snapshot; nothing was downloaded or
/// installed and no staging folder is left.
fn settle_release(
    tag: &str,
    parts: &BundleParts,
    setup: impl FnOnce(&Rig),
) -> (Rig, RuntimeSnapshot) {
    let rig = release_rig(tag, parts);
    setup(&rig);
    let store = rig.start();
    let a = key("a");
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert_no_download_or_npm(&rig);
    assert!(rig.tmp_left().is_empty(), "{tag}: {:?}", rig.tmp_left());
    stop(&store);
    (rig, snapshot)
}

#[test]
fn a_missing_or_damaged_bundle_fails_node_with_the_reinstall_reason_and_never_downloads() {
    let file = archive_name();
    type Edit = Box<dyn Fn(&mut BundleParts)>;
    let cases: Vec<(&str, Edit, String)> = vec![
        (
            "no manifest",
            Box::new(|p| p.manifest_file = ManifestFile::Absent),
            missing(BUNDLE_MANIFEST),
        ),
        (
            "unreadable manifest",
            Box::new(|p| p.manifest_file = ManifestFile::Text("not = [toml".into())),
            "(bundle.toml: line 1".into(),
        ),
        (
            "no archive",
            Box::new(|p| p.node_archive = None),
            missing(&file),
        ),
        (
            "changed archive",
            Box::new(|p| p.node_archive.as_mut().unwrap()[0] ^= 1),
            damaged(&format!("{file}: the bytes do not match the pinned hash")),
        ),
        (
            "one file more",
            Box::new(|p| p.manifest.node.tree.count.files += 1),
            "the manifest says".into(),
        ),
        (
            "one byte more",
            Box::new(|p| p.manifest.node.tree.count.bytes += 1),
            "the manifest says".into(),
        ),
        (
            "another platform",
            Box::new(|p| p.manifest.platform = "zz-other".into()),
            mismatched("platform key"),
        ),
        (
            "another Node",
            Box::new(|p| p.manifest.node.version = "9.9.9".into()),
            mismatched("Node version"),
        ),
    ];
    for (name, edit, expected) in cases {
        let mut parts = bundle_parts();
        edit(&mut parts);
        let (rig, snapshot) = settle_release("bundle-node-damage", &parts, |_| {});
        let EntryState::Failed { reason, url: None } = &snapshot.node else {
            panic!("{name}: {snapshot:?}");
        };
        assert!(
            reason.contains(&expected) && reinstall(reason),
            "{name}: {reason}"
        );
        assert!(
            matches!(adapter_state(&snapshot, &key("a")), Some(EntryState::Failed { reason, .. }) if reason.starts_with("needs Node: ")),
            "{name}: {snapshot:?}"
        );
        assert!(!rig.layout().node_dir(VERSION).exists(), "{name}");
    }
}

/// Hash and count hold, yet the unpacked Node.js lacks its `node` or brings its own ready marker: install damage, with
/// the reinstall reason.
#[test]
fn a_bundled_node_without_its_executable_or_with_its_own_marker_fails_with_the_reinstall_reason() {
    let file = archive_name();
    let executable = !host_key().starts_with("win-");
    let without_node: Vec<(String, Vec<u8>)> = fake_node_files()
        .into_iter()
        .filter(|(path, _)| *path != node_path())
        .collect();
    let mut with_marker = fake_node_files();
    with_marker.push((READY_MARKER_NAME.to_owned(), b"{}".to_vec()));
    // The tree the manifest describes leaves out the top-level marker, as the store's count does.
    let summary_of = |files: &[(String, Vec<u8>)]| {
        let fixture: Vec<(String, Fixture)> = files
            .iter()
            .filter(|(path, _)| path != READY_MARKER_NAME)
            .map(|(path, body)| (path.clone(), Fixture::File(body.clone(), executable)))
            .collect();
        rule_summary(&fixture, &[])
    };
    for (name, files, expected) in [
        (
            "no node",
            without_node,
            damaged(&format!("{file} has no {}", node_path())),
        ),
        (
            "own marker",
            with_marker,
            damaged(&format!("{file} holds its own ready marker")),
        ),
    ] {
        let archive = archive_of(&files);
        let mut parts = bundle_parts();
        parts.manifest.node.tree = summary_of(&files);
        parts.node_archive = Some(archive.clone());
        let (rig, snapshot) = settle_release("bundle-node-incomplete", &parts, |rig| {
            rig.write_lock(&lock_text(UNUSED_BASE, &archive))
        });
        assert_eq!(
            snapshot.node,
            EntryState::Failed {
                reason: expected,
                url: None
            },
            "{name}"
        );
        assert!(!rig.layout().node_dir(VERSION).exists(), "{name}");
    }
}

#[test]
fn a_missing_damaged_or_mismatched_bundled_adapter_fails_with_its_reason_and_never_downloads() {
    let lock = LockHash::of(ADAPTER_LOCK);
    // Reasons name the archive by its file name.
    let file = format!("a-{}.tar.gz", lock.folder_name());
    let smuggled = {
        let mut files = adapter_files();
        files.push((READY_MARKER_NAME, b"{\"kind\":\"adapter\"}", 0o644));
        tgz_of(&lock.folder_name(), &files)
    };
    let binless_files: Vec<_> = adapter_files()
        .into_iter()
        .filter(|(path, _, _)| *path != BIN)
        .collect();
    let binless = tgz_of(&lock.folder_name(), &binless_files);
    let binless_tree = rule_summary(
        &adapter_fixture()
            .into_iter()
            .filter(|(path, _)| path.as_str() != BIN)
            .collect::<Vec<_>>(),
        &[],
    );
    type Edit = Box<dyn Fn(&mut BundleParts)>;
    let cases: Vec<(&str, Edit, bool, String)> = vec![
        (
            "not in the manifest",
            Box::new(|p| p.manifest.adapters.clear()),
            false,
            missing("adapter p/a"),
        ),
        (
            "no archive",
            Box::new(|p| p.adapter_archive = None),
            false,
            missing(&file),
        ),
        (
            "changed archive",
            Box::new(|p| p.adapter_archive.as_mut().unwrap()[20] ^= 1),
            false,
            damaged(&format!("{file}: the bytes do not match the pinned hash")),
        ),
        (
            "one file more",
            Box::new(|p| p.manifest.adapters[0].tree.count.files += 1),
            false,
            "the manifest says".into(),
        ),
        (
            "one byte more",
            Box::new(|p| p.manifest.adapters[0].tree.count.bytes += 1),
            false,
            "the manifest says".into(),
        ),
        (
            "another lock",
            Box::new(|p| p.manifest.adapters[0].lock_hash = LockHash::of(b"other").hex()),
            false,
            mismatched("lock hash"),
        ),
        (
            "optional kept",
            Box::new(|p| p.manifest.adapters[0].omit_optional = false),
            false,
            mismatched("omit_optional"),
        ),
        (
            "another npm host",
            Box::new(|p| p.manifest.adapters[0].npm_host = "zz-other".into()),
            false,
            mismatched("npm host"),
        ),
        (
            "another Node",
            Box::new(|p| p.manifest.adapters[0].node_version = "9.9.9".into()),
            false,
            mismatched("Node version"),
        ),
        // Node from the store folder, so the platform check is the adapter's own.
        (
            "another platform",
            Box::new(|p| p.manifest.platform = "zz-other".into()),
            true,
            mismatched("platform key"),
        ),
        // The archive brings its own ready marker: counted out, and never taken — the store writes the marker.
        (
            "a marker in the archive",
            Box::new(move |p| {
                p.manifest.adapters[0].sha256 = Sha256::digest(&smuggled).into();
                p.adapter_archive = Some(smuggled.clone());
            }),
            false,
            damaged(&format!("{file} holds its own ready marker")),
        ),
        // Hash and counts agree with the manifest, but the entry script is not there.
        (
            "no entry script",
            Box::new(move |p| {
                p.manifest.adapters[0].sha256 = Sha256::digest(&binless).into();
                p.manifest.adapters[0].tree = binless_tree;
                p.adapter_archive = Some(binless.clone());
            }),
            false,
            damaged(&format!("{file} has no {BIN}")),
        ),
    ];
    for (name, edit, node_in_store, expected) in cases {
        let mut parts = bundle_parts();
        edit(&mut parts);
        let (rig, snapshot) = settle_release("bundle-adapter-damage", &parts, |rig| {
            if node_in_store {
                node_copy(&rig.root(), host_key(), &rig.pinned_sha(), true);
            }
        });
        assert!(snapshot.node.usable(), "{name}: {snapshot:?}");
        let Some(EntryState::Failed { reason, url: None }) = adapter_state(&snapshot, &key("a"))
        else {
            panic!("{name}: {snapshot:?}");
        };
        assert!(
            reason.contains(&expected) && reinstall(&reason),
            "{name}: {reason}"
        );
        assert!(
            !rig.layout().adapter_dir(&key("a"), &lock).exists(),
            "{name}"
        );
    }
}

/// The ready marker's file name, as `layout::READY_MARKER`.
const READY_MARKER_NAME: &str = ".engram-ready.json";

#[test]
fn a_release_missing_a_lock_fails_with_the_reinstall_reason_where_a_checkout_leaves_it_unavailable()
{
    // Release, no host lock: Node fails at once, and the adapter for want of it.
    let rig = release_rig("bundle-no-host-lock", &bundle_parts());
    std::fs::remove_file(rig.lock_path()).unwrap();
    let store = rig.start();
    let no_host_lock = EntryState::Failed {
        reason: missing("runtime.lock.toml"),
        url: None,
    };
    assert_eq!(store.snapshot().node, no_host_lock);
    let a = key("a");
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert_eq!(snapshot.node, no_host_lock);
    assert!(
        matches!(adapter_state(&snapshot, &a), Some(EntryState::Failed { reason, .. }) if reason.starts_with("needs Node: ") && reinstall(&reason)),
        "{snapshot:?}"
    );
    assert_no_download_or_npm(&rig);
    stop(&store);

    // Release, a bundled-only demand without its plugin lock.
    let rig = release_rig("bundle-no-plugin-lock", &bundle_parts());
    let store = rig.start();
    let mut lockless = bundled("a", ADAPTER_LOCK);
    lockless.lock = DemandLock::Missing;
    store.ensure(&[lockless]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Failed {
            reason: missing("the plugin's runtime.lock.toml"),
            url: None
        })
    );
    assert_no_download_or_npm(&rig);
    stop(&store);

    // Release whose host lock pins no Node for this host (Node `Unavailable`): a bundled-only demand without its plugin
    //   lock still fails as an incomplete install.
    let rig = release_rig("bundle-no-node-build", &bundle_parts());
    rig.write_lock(&format!(
        "[node]\nversion = \"{VERSION}\"\nbase_url = \"{UNUSED_BASE}\"\n\n[node.artifacts.zz-other]\nfile = \"node-v{VERSION}-zz-other.tar.gz\"\nsha256 = \"{}\"\nnode = \"bin/node\"\nnpm_cli = \"{NPM_CLI}\"\n",
        hex(&[0; 32])
    ));
    let store = rig.start();
    assert!(
        matches!(store.snapshot().node, EntryState::Unavailable { .. }),
        "{:?}",
        store.snapshot()
    );
    let mut lockless = bundled("a", ADAPTER_LOCK);
    lockless.lock = DemandLock::Missing;
    store.ensure(&[lockless]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Failed {
            reason: missing("the plugin's runtime.lock.toml"),
            url: None
        })
    );
    assert_no_download_or_npm(&rig);
    stop(&store);

    // A bundled-only demand with no bundle at all.
    let rig = Rig::new("bundle-none");
    let store = rig.start();
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Failed {
            reason: missing("runtime/"),
            url: None
        })
    );
    assert!(rig.installer.calls().is_empty());
    stop(&store);

    // Checkout: both stay `Unavailable` as before.
    let rig = Rig::new("checkout-no-locks");
    std::fs::remove_file(rig.lock_path()).unwrap();
    let store = rig.start();
    let mut lockless = demand("a", ADAPTER_LOCK);
    lockless.lock = DemandLock::Missing;
    store.ensure(&[lockless]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    let unavailable = EntryState::Unavailable {
        reason: NO_LOCK.into(),
    };
    assert_eq!(snapshot.node, unavailable);
    assert_eq!(adapter_state(&snapshot, &a), Some(unavailable));
    stop(&store);
}

#[test]
fn unpack_reads_only_the_staged_copy_of_a_bundled_archive() {
    let parts = bundle_parts();
    let mut rig = release_rig("bundle-staged", &parts);
    let bundle = rig.bundle.clone().unwrap();
    let tmp = rig.layout().tmp_dir();
    let unpacked = Arc::new(Mutex::new(Vec::new()));
    {
        let unpacked = unpacked.clone();
        let (node_file, adapter_file) = (
            bundle.join(archive_name()),
            bundle_path(&bundle, &parts.adapter_rel),
        );
        rig.seams.unpack = Some(Arc::new(
            move |archive: &Path, staging: &Path, cancel: &Cancel| {
                unpacked.lock().unwrap().push(archive.to_owned());
                // The bundled file changes under its own unpack: the unpack must not read it.
                let adapter = staging.file_name() == Some("adapter".as_ref());
                std::fs::write(
                    if adapter { &adapter_file } else { &node_file },
                    b"replaced",
                )
                .unwrap();
                if adapter || !host_key().starts_with("win-") {
                    unpack_tar_gz(archive, staging, cancel)
                } else {
                    unpack_zip(archive, staging, cancel)
                }
            },
        ));
    }
    let store = rig.start();
    let a = key("a");
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert!(snapshot.node.usable(), "{snapshot:?}");
    assert!(
        matches!(adapter_state(&snapshot, &a), Some(EntryState::Ready { .. })),
        "{snapshot:?}"
    );
    let unpacked = unpacked.lock().unwrap().clone();
    assert_eq!(unpacked.len(), 2, "{unpacked:?}");
    for archive in &unpacked {
        assert!(
            archive.starts_with(&tmp),
            "unpacked from the staged copy: {archive:?}"
        );
    }
    let cancel = Cancel::new();
    let adapter_dir = rig.layout().adapter_dir(&a, &LockHash::of(ADAPTER_LOCK));
    assert_eq!(
        tree_summary(&adapter_dir, &cancel).unwrap(),
        parts.manifest.adapters[0].tree
    );
    stop(&store);
}

#[test]
fn cancel_during_the_staged_copy_ends_the_worker_and_leaves_the_staging_folder_to_the_next_sweep() {
    let mut rig = release_rig("bundle-cancel-copy", &bundle_parts());
    let (entered, release) = (Latch::default(), Latch::default());
    {
        let (entered, release) = (entered.clone(), release.clone());
        rig.seams.pause = Some(Arc::new(move |point| {
            if point == "bundle-copy-chunk" && !entered.is_open() {
                entered.open();
                assert!(release.wait(), "released");
            }
        }));
    }
    let store = rig.start();
    store.ensure(&[]);
    assert!(entered.wait(), "copying");
    store.cancel();
    release.open();
    assert!(store.wait_exit(HANG_GUARD));
    assert_eq!(store.snapshot().node, EntryState::Verifying);
    assert!(!rig.layout().node_dir(VERSION).exists());
    assert!(
        !rig.tmp_left().is_empty(),
        "the staging folder waits for the sweep"
    );
    assert_no_download_or_npm(&rig);
    rig.seams.pause = None;
    assert_swept_by_next_start(&rig);
}

#[test]
fn cancel_during_a_bundled_adapter_unpack_ends_the_worker_and_leaves_the_staging_folder_to_the_next_sweep(
) {
    let mut rig = release_rig("bundle-cancel-unpack", &bundle_parts());
    let entered = Latch::default();
    {
        let entered = entered.clone();
        rig.seams.unpack = Some(Arc::new(
            move |archive: &Path, staging: &Path, cancel: &Cancel| {
                if staging.file_name() != Some("adapter".as_ref()) {
                    return if host_key().starts_with("win-") {
                        unpack_zip(archive, staging, cancel)
                    } else {
                        unpack_tar_gz(archive, staging, cancel)
                    };
                }
                std::fs::write(staging.join("partial"), "x").unwrap();
                entered.open();
                // As the real unpack: the cancel is seen between entries.
                assert!(cancel.wait(HANG_GUARD), "cancelled");
                Err(UnpackError::Cancelled)
            },
        ));
    }
    let store = rig.start();
    let a = key("a");
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    assert!(entered.wait(), "unpacking");
    store.cancel();
    assert!(store.wait_exit(HANG_GUARD));
    assert_eq!(
        adapter_state(&store.snapshot(), &a),
        Some(EntryState::Unpacking)
    );
    assert!(!rig
        .layout()
        .adapter_dir(&a, &LockHash::of(ADAPTER_LOCK))
        .exists());
    assert!(
        !rig.tmp_left().is_empty(),
        "the staging folder waits for the sweep"
    );
    assert_no_download_or_npm(&rig);
    rig.seams.unpack = None;
    assert_swept_by_next_start(&rig);
}

/// The staged copy is hashed as it is written: bytes of the bundled archive that change after the first chunk was read
/// fail the hash, so what is unpacked is what was checked.
#[test]
fn the_staged_copy_is_hashed_in_the_same_read_that_writes_it() {
    let mut parts = bundle_parts();
    let lock = LockHash::of(ADAPTER_LOCK);
    // Incompressible content, so the archive spans several 64 KiB chunks.
    let mut noise = Vec::new();
    let mut block: [u8; 32] = Sha256::digest(b"seed").into();
    while noise.len() < 256 * 1024 {
        block = Sha256::digest(block).into();
        noise.extend_from_slice(&block);
    }
    let mut files: Vec<(&str, &[u8], u32)> = adapter_files();
    files.push(("noise.bin", &noise, 0o644));
    let archive = tgz_of(&lock.folder_name(), &files);
    assert!(archive.len() > 128 * 1024, "{}", archive.len());
    parts.manifest.adapters[0].sha256 = Sha256::digest(&archive).into();
    parts.adapter_archive = Some(archive.clone());
    let mut rig = release_rig("bundle-same-read", &parts);
    let source = bundle_path(rig.bundle.as_ref().unwrap(), &parts.adapter_rel);
    let node_dir = rig.layout().node_dir(VERSION);
    let changed = Arc::new(AtomicUsize::new(0));
    {
        let (source, changed) = (source.clone(), changed.clone());
        rig.seams.pause = Some(Arc::new(move |point| {
            // Node's archive is a single chunk; once Node is in place, the first chunk is the adapter's.
            if point == "bundle-copy-chunk"
                && node_dir.is_dir()
                && changed.load(Ordering::SeqCst) == 0
            {
                let mut bytes = std::fs::read(&source).unwrap();
                for byte in &mut bytes[128 * 1024..] {
                    *byte ^= 0xff;
                }
                std::fs::write(&source, bytes).unwrap();
                changed.fetch_add(1, Ordering::SeqCst);
            }
        }));
    }
    let store = rig.start();
    let a = key("a");
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    let snapshot = wait_for(&store, "settled", |s| settled(s, std::slice::from_ref(&a)));
    assert_eq!(
        changed.load(Ordering::SeqCst),
        1,
        "the source changed mid-copy"
    );
    let file = format!("a-{}.tar.gz", lock.folder_name());
    assert_eq!(
        adapter_state(&snapshot, &a),
        Some(EntryState::Failed {
            reason: damaged(&format!("{file}: the bytes do not match the pinned hash")),
            url: None
        })
    );
    assert!(!rig.layout().adapter_dir(&a, &lock).exists());
    assert!(rig.tmp_left().is_empty(), "{:?}", rig.tmp_left());
    stop(&store);
}

/// A bundle path that is a folder is never opened as a file: the manifest's fails Node, an archive's fails its entry.
#[test]
fn a_bundled_path_that_is_not_a_regular_file_fails_as_damage() {
    let mut parts = bundle_parts();
    parts.manifest_file = ManifestFile::Absent;
    let (_, snapshot) = settle_release("bundle-manifest-folder", &parts, |rig| {
        std::fs::create_dir(rig.bundle.as_ref().unwrap().join(BUNDLE_MANIFEST)).unwrap();
    });
    assert_eq!(
        snapshot.node,
        EntryState::Failed {
            reason: damaged(&format!("{BUNDLE_MANIFEST}: not a regular file")),
            url: None
        }
    );

    let mut parts = bundle_parts();
    let rel = parts.adapter_rel.clone();
    parts.adapter_archive = None;
    let (_, snapshot) = settle_release("bundle-archive-folder", &parts, |rig| {
        std::fs::create_dir(bundle_path(rig.bundle.as_ref().unwrap(), &rel)).unwrap();
    });
    let file = rel.rsplit('/').next().unwrap();
    assert!(snapshot.node.usable(), "{snapshot:?}");
    assert_eq!(
        adapter_state(&snapshot, &key("a")),
        Some(EntryState::Failed {
            reason: damaged(&format!("{file}: not a regular file")),
            url: None
        })
    );
}

/// The S52.5 §9.6 regression with bundle-sourced entries: the one GC of a daemon run keeps what this process copied from
/// the bundle, so the launch it handed out still runs.
#[test]
fn gc_keeps_the_bundle_copies_this_process_made_even_when_the_keep_set_omits_them() {
    let rig = release_rig("bundle-gc-used", &bundle_parts());
    let store = rig.start();
    let a = key("a");
    store.ensure(&[bundled("a", ADAPTER_LOCK)]);
    wait_for(&store, "ready", |s| settled(s, std::slice::from_ref(&a)));
    let launch = store
        .adapter_launch(&a)
        .expect("a bundle copy hands out its launch");
    let GcOutcome::Done { removed, .. } = gc(&store, None, BTreeMap::new()) else {
        panic!("gc skipped");
    };
    assert!(removed.is_empty(), "{removed:?}");
    assert!(
        launch.node.exists(),
        "the launch's Node is gone: {launch:?}"
    );
    assert!(
        launch.script.exists(),
        "the launch's script is gone: {launch:?}"
    );
    stop(&store);
}

/// Makes `link` a symbolic link to the file `target` (relative); `false` = this machine cannot (Windows without the
/// privilege), and the link part is skipped with a line saying so.
fn try_file_link(target: &str, link: &Path) -> bool {
    match symlink_file(target, link) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("skipped: no symbolic link here ({e})");
            false
        }
    }
}

#[test]
fn the_tree_digest_follows_the_one_rule_for_folders_files_and_links_and_leaves_out_the_marker() {
    let scratch = Scratch::new("digest-rule");
    let dir = scratch.0.join("tree");
    let mut fixture = vec![
        (
            "a/b/file.js".to_owned(),
            Fixture::File(b"one".to_vec(), false),
        ),
        ("top.txt".to_owned(), Fixture::File(Vec::new(), false)),
    ];
    for (path, kind) in &fixture {
        if let Fixture::File(body, _) = kind {
            let path = bundle_path(&dir, path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
    }
    std::fs::create_dir_all(dir.join("empty")).unwrap();
    if try_file_link("a/b/file.js", &dir.join("link")) {
        fixture.push(("link".to_owned(), Fixture::Link("a/b/file.js".into())));
    }
    let cancel = Cancel::new();
    let summary = tree_summary(&dir, &cancel).unwrap();
    assert_eq!(summary, rule_summary(&fixture, &["empty"]));
    // The marker at the top is not part of the tree; one deeper is.
    std::fs::write(dir.join(READY_MARKER_NAME), b"{}").unwrap();
    assert_eq!(tree_summary(&dir, &cancel).unwrap(), summary);
    assert_eq!(tree_count(&dir, &cancel).unwrap(), summary.count);
    std::fs::write(dir.join("a").join(READY_MARKER_NAME), b"{}").unwrap();
    assert_ne!(tree_summary(&dir, &cancel).unwrap(), summary);
    std::fs::remove_file(dir.join("a").join(READY_MARKER_NAME)).unwrap();
    // Content of the same size changes the digest but not the count; so does the executable bit where the OS has one.
    std::fs::write(dir.join("a").join("b").join("file.js"), b"two").unwrap();
    let changed = tree_summary(&dir, &cancel).unwrap();
    assert_eq!(changed.count, summary.count);
    assert_ne!(changed.digest, summary.digest);
    if HAS_EXECUTABLE_BIT {
        make_executable(&dir.join("top.txt")).unwrap();
        assert_ne!(tree_summary(&dir, &cancel).unwrap().digest, changed.digest);
    }
}

// ---- the bundle builder (ADR-0516) ----

/// Runs the `runtime-bundle` bin with no proxy taken from the environment (the local servers are on loopback).
fn runtime_bundle(args: &[&std::ffi::OsStr]) -> std::process::Output {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_runtime-bundle"));
    command.args(args);
    for name in [
        "https_proxy",
        "HTTPS_PROXY",
        "all_proxy",
        "ALL_PROXY",
        "no_proxy",
        "NO_PROXY",
    ] {
        command.env_remove(name);
    }
    command.output().expect("runtime-bundle runs")
}

#[test]
fn the_builder_bundles_node_and_an_adapter_over_local_servers_and_its_check_refuses_a_changed_archive(
) {
    let scratch = Scratch::new("builder");
    let BuilderFixture {
        server,
        archive,
        host_lock,
        plugin,
        demand,
    } = builder_fixture(&scratch, adapter_tgz_with(&[(LONG_PATH, "// long\n")]));
    // A parent folder that does not exist yet: the builder creates it.
    let out = scratch.0.join("out").join("bundle");
    let locks = [
        "--host-lock".as_ref(),
        host_lock.as_os_str(),
        "--plugin".as_ref(),
        plugin.as_os_str(),
    ];
    let mut args: Vec<&std::ffi::OsStr> = vec!["build".as_ref(), "--out".as_ref(), out.as_os_str()];
    args.extend(locks);
    let built = runtime_bundle(&args);
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );

    let manifest = BundleManifest::read(&out).expect("bundle.toml");
    assert_eq!(manifest.platform, host_key());
    assert_eq!(manifest.node.version, VERSION);
    assert_eq!(manifest.node.file, archive_name());
    assert_eq!(
        std::fs::read(out.join(archive_name())).unwrap(),
        archive,
        "the pinned archive, byte for byte"
    );
    let DemandLock::Locked { lock_hash, .. } = &demand.lock else {
        panic!("a locked demand");
    };
    let [entry] = manifest.adapters.as_slice() else {
        panic!("{manifest:?}");
    };
    assert_eq!((entry.plugin.as_str(), entry.adapter.as_str()), ("p", "a"));
    assert_eq!(entry.lock_hash, lock_hash.hex());
    assert_eq!(
        entry.archive,
        format!("adapters/p/a-{}.tar.gz", lock_hash.folder_name())
    );
    assert!(entry.omit_optional);
    assert_eq!(entry.npm_host, npm_host().id());
    assert_eq!(entry.node_version, VERSION);
    // The packed install unpacks by the store's own rules — its long name included — to the tree the manifest describes.
    let cancel = Cancel::new();
    let unpacked = scratch.0.join("unpacked");
    std::fs::create_dir(&unpacked).unwrap();
    let packed = bundle_path(&out, &entry.archive);
    unpack_tar_gz(&packed, &unpacked, &cancel).expect("the packed install unpacks");
    assert!(bundle_path(&unpacked, &format!("node_modules/adapter/{LONG_PATH}")).is_file());
    assert_eq!(tree_summary(&unpacked, &cancel).unwrap(), entry.tree);

    let building = |scratch: &Path| -> Vec<String> {
        std::fs::read_dir(scratch)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("bundle.building"))
            .collect()
    };
    let parent = out.parent().unwrap();
    assert!(building(parent).is_empty(), "{:?}", building(parent));

    // The check compares each copied tree's digest, which the store does not: hashes and counts that hold with a wrong
    //   digest fail it.
    let manifest_path = out.join(BUNDLE_MANIFEST);
    let written = std::fs::read_to_string(&manifest_path).unwrap();
    for (what, edit) in [
        (
            "node",
            Box::new(|m: &mut BundleManifest| m.node.tree.digest = [0; 32])
                as Box<dyn Fn(&mut BundleManifest)>,
        ),
        (
            "p/a",
            Box::new(|m: &mut BundleManifest| m.adapters[0].tree.digest = [0; 32]),
        ),
    ] {
        let mut wrong = manifest.clone();
        edit(&mut wrong);
        std::fs::write(&manifest_path, wrong.to_toml()).unwrap();
        let mut args: Vec<&std::ffi::OsStr> = vec!["check".as_ref(), out.as_os_str()];
        args.extend(locks);
        let checked = runtime_bundle(&args);
        let stderr = String::from_utf8_lossy(&checked.stderr);
        assert!(!checked.status.success(), "{what}: {stderr}");
        assert!(
            stderr.contains(&format!("{what}: the copied tree is")),
            "{what}: {stderr}"
        );
    }
    std::fs::write(&manifest_path, &written).unwrap();

    // One changed byte: the check refuses the bundle, without a request.
    let requests = server.paths().len();
    let mut bytes = std::fs::read(&packed).unwrap();
    bytes[20] ^= 1;
    std::fs::write(&packed, bytes).unwrap();
    let mut args: Vec<&std::ffi::OsStr> = vec!["check".as_ref(), out.as_os_str()];
    args.extend(locks);
    let checked = runtime_bundle(&args);
    let stderr = String::from_utf8_lossy(&checked.stderr);
    assert!(!checked.status.success(), "{stderr}");
    assert!(
        stderr.contains("damaged") && stderr.contains("reinstall Engram"),
        "{stderr}"
    );
    assert_eq!(server.paths().len(), requests);
}

#[test]
fn a_failed_build_leaves_no_output_folder() {
    let scratch = Scratch::new("builder-fails");
    let server = FileServer::http(|_| Reply::Status(404));
    let host_lock = scratch.0.join("runtime.lock.toml");
    std::fs::write(&host_lock, lock_text(&server.base(), &fake_archive())).unwrap();
    let plugin = scratch.0.join("plugin");
    registry_demand(&plugin, &server.base(), &adapter_tgz());
    std::fs::write(plugin.join("plugin.toml"), "id = \"p\"\n").unwrap();
    std::fs::write(
        plugin.join("runtime.lock.toml"),
        format!(
            "registry = \"{}\"\n[adapters.a]\ndir = \"runtime/a\"\nbin = \"node_modules/adapter/dist/index.js\"\n",
            server.base()
        ),
    )
    .unwrap();
    let out = scratch.0.join("bundle");
    // An `--out` that leaves and re-enters its folder is refused before any folder is made (checked below).
    let refused = runtime_bundle(&[
        "build".as_ref(),
        "--out".as_ref(),
        out.join("..").join("bundle").as_os_str(),
    ]);
    assert_eq!(
        refused.status.code(),
        Some(2),
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    let built = runtime_bundle(&[
        "build".as_ref(),
        "--out".as_ref(),
        out.as_os_str(),
        "--host-lock".as_ref(),
        host_lock.as_os_str(),
        "--plugin".as_ref(),
        plugin.as_os_str(),
    ]);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(!built.status.success(), "{stderr}");
    assert!(stderr.contains("HTTP status 404"), "{stderr}");
    let left: Vec<String> = std::fs::read_dir(&scratch.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("bundle"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// A host lock and plugin `p` with adapter `a`, both served by one local server: the runner's Node.js archive and `tgz`.
struct BuilderFixture {
    server: FileServer,
    archive: Vec<u8>,
    host_lock: PathBuf,
    plugin: PathBuf,
    demand: RuntimeDemand,
}

fn builder_fixture(scratch: &Scratch, tgz: Vec<u8>) -> BuilderFixture {
    let archive = runner_archive();
    let node_url = format!("/v{VERSION}/{}", archive_name());
    let server = {
        let (archive, tgz) = (archive.clone(), tgz.clone());
        FileServer::http(move |path| {
            if path == node_url {
                Reply::Ok(archive.clone())
            } else if path == "/adapter/-/adapter-1.0.0.tgz" {
                Reply::Ok(tgz.clone())
            } else {
                Reply::Status(404)
            }
        })
    };
    let host_lock = scratch.0.join("runtime.lock.toml");
    std::fs::write(&host_lock, lock_text(&server.base(), &archive)).unwrap();
    let plugin = scratch.0.join("plugin");
    let demand = registry_demand(&plugin, &server.base(), &tgz);
    std::fs::write(plugin.join("plugin.toml"), "id = \"p\"\n").unwrap();
    std::fs::write(
        plugin.join("runtime.lock.toml"),
        format!(
            "registry = \"{}\"\n[adapters.a]\ndir = \"runtime/a\"\nbin = \"node_modules/adapter/dist/index.js\"\n",
            server.base()
        ),
    )
    .unwrap();
    BuilderFixture {
        server,
        archive,
        host_lock,
        plugin,
        demand,
    }
}

/// The build gets through the install and the packing, and its self-check's `node --check` refuses the entry script: the
/// build fails naming that check, and neither `--out` nor its staging folder is left.
#[test]
fn a_build_whose_self_check_fails_leaves_no_output_folder() {
    let scratch = Scratch::new("builder-check-fails");
    let fixture = builder_fixture(&scratch, adapter_tgz_of("console.log(\n", &[]));
    let out = scratch.0.join("bundle");
    let built = runtime_bundle(&[
        "build".as_ref(),
        "--out".as_ref(),
        out.as_os_str(),
        "--host-lock".as_ref(),
        fixture.host_lock.as_os_str(),
        "--plugin".as_ref(),
        fixture.plugin.as_os_str(),
    ]);
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(!built.status.success(), "{stderr}");
    assert!(
        stderr.contains("build failed: p/a:") && stderr.contains("--check"),
        "{stderr}"
    );
    let left: Vec<String> = std::fs::read_dir(&scratch.0)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("bundle"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

//! `runtime-bundle` (ADR-0516 decision 11): builds the release's built-in runtime bundle with the production store, and
//! checks one. A build-time tool: `build-release.ps1` builds and runs it; it is never shipped.
//!
//! - `runtime-bundle build --out <dir> [--host-lock <file>] [--plugin <dir>]`: installs Node and every adapter the plugin's
//!   lock names into a scratch store (verified downloads, npm offline), fetches the pinned Node archive with the same
//!   downloader, packs each install folder minus its ready marker into `adapters/<plugin>/<adapter>-<12 hex>.tar.gz`
//!   (entries sorted, names past 100 bytes as GNU long-name entries), writes `bundle.toml`, then runs `check` on it. All
//!   of it happens in a fresh folder beside `<dir>`, renamed to `<dir>` only once the check passed: a failed run leaves no
//!   `<dir>`, which is never replaced. `<dir>` must not exist yet — the caller removes an earlier output; its missing parent
//!   folders are created.
//! - `runtime-bundle check <dir> [--host-lock <file>] [--plugin <dir>]`: a fresh scratch store whose only source is the
//!   bundle — a fetcher and an installer that refuse every call — must reach `Ready` for Node and every bundled adapter
//!   with neither called; each copied tree's count, bytes and digest equal the manifest's; the copied `node --version`
//!   and `node --check <bin>` succeed.
//! - Defaults: the repository's `runtime.lock.toml` and `plugins/builtin-agent-harnesses`. The scratch stores live in
//!   freshly created folders under the system temp folder and are removed at the end; no folder this run did not create is
//!   removed.
//!
//! Exit 0 = done; 1 = failed, the reason on stderr; 2 = bad arguments.
// ADR-0516

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::BufWriter;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use engram_dashboard_agent::runtime::bundle::{
    bundle_path, file_sha256, tree_entries, tree_summary, BundleManifest, BundledAdapter,
    BundledNode, TreeEntryKind, BUNDLE_MANIFEST,
};
use engram_dashboard_agent::runtime::cancel::Cancel;
use engram_dashboard_agent::runtime::demand::{DemandLock, DemandSource, RuntimeDemand};
use engram_dashboard_agent::runtime::fetch::{FetchError, FetchTarget, HttpFetcher, ProxySettings};
use engram_dashboard_agent::runtime::gc::RENAME_RETRY;
use engram_dashboard_agent::runtime::layout::{LockHash, ReadyMarker, StoreLayout};
use engram_dashboard_agent::runtime::lock::{
    validate_npm_pair, HostLock, NodeArtifact, PluginLock,
};
use engram_dashboard_agent::runtime::npm::{NpmError, NpmJob};
use engram_dashboard_agent::runtime::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};
use engram_dashboard_agent::runtime::store::{
    Fetcher, Installer, NpmInstaller, RuntimeStore, StoreConfig,
};
use engram_dashboard_base::time::SystemClock;
use engram_dashboard_platform::fs::{rename_no_replace, retry_busy};
use engram_dashboard_platform::os::runtime_platform_key;
use flate2::write::GzEncoder;
use flate2::Compression;

/// The repository this binary was built from — the default host lock and plugin.
const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// How long one scratch store may take to settle: two adapter installs, each bounded by npm's own 10 minutes, plus the
/// downloads. A hang guard, not a pace.
const SETTLE_GUARD: Duration = Duration::from_secs(60 * 60);

/// How long a cancelled scratch store may take to end.
const EXIT_GUARD: Duration = Duration::from_secs(60);

struct Args {
    command: String,
    bundle: PathBuf,
    host_lock: PathBuf,
    plugin: PathBuf,
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args_os().skip(1).collect()) {
        Ok(args) => args,
        Err(why) => {
            eprintln!("runtime-bundle: {why}");
            eprintln!(
                "usage: runtime-bundle build --out <dir> [--host-lock <file>] [--plugin <dir>]"
            );
            eprintln!("       runtime-bundle check <dir> [--host-lock <file>] [--plugin <dir>]");
            return ExitCode::from(2);
        }
    };
    let done = match args.command.as_str() {
        "build" => build(&args),
        _ => check(&args.bundle, &args),
    };
    match done {
        Ok(()) => {
            eprintln!(
                "runtime-bundle: {} ok: {}",
                args.command,
                args.bundle.display()
            );
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("runtime-bundle: {} failed: {why}", args.command);
            ExitCode::FAILURE
        }
    }
}

fn parse_args(raw: Vec<OsString>) -> Result<Args, String> {
    let mut raw = raw.into_iter();
    let command = raw
        .next()
        .and_then(|c| c.into_string().ok())
        .ok_or("no command")?;
    let mut bundle = None;
    let mut host_lock = Path::new(REPO).join("runtime.lock.toml");
    let mut plugin = Path::new(REPO)
        .join("plugins")
        .join("builtin-agent-harnesses");
    while let Some(arg) = raw.next() {
        let mut value = || {
            raw.next()
                .map(PathBuf::from)
                .ok_or("a flag without its value")
        };
        match arg.to_str() {
            Some("--out") if command == "build" => bundle = Some(value()?),
            Some("--host-lock") => host_lock = value()?,
            Some("--plugin") => plugin = value()?,
            Some(flag) if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            _ if command == "check" && bundle.is_none() => bundle = Some(PathBuf::from(arg)),
            _ => return Err("an unexpected argument".into()),
        }
    }
    if command != "build" && command != "check" {
        return Err(format!("unknown command {command}"));
    }
    let bundle = bundle.ok_or("no bundle folder")?;
    // `build` checks, creates and publishes beside `--out` by its spelled parent: `bundle/..` would make that parent
    //   `--out` itself. An interior `.` never reaches this check (`components()` drops it) and moves nothing.
    if command == "build"
        && bundle
            .components()
            .skip(1)
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err("--out may not hold a '..' past its first part".into());
    }
    Ok(Args {
        bundle,
        command,
        host_lock,
        plugin,
    })
}

/// The pinned Node.js archive the host lock names for this host.
fn read_host_lock(path: &Path) -> Result<(HostLock, String, NodeArtifact), String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lock = HostLock::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let (key, artifact) = lock
        .artifact_for_host(
            runtime_platform_key(),
            std::env::consts::OS,
            std::env::consts::ARCH,
        )
        .map(|(key, artifact)| (key.to_owned(), artifact.clone()))
        .map_err(|state| format!("{}: {state:?}", path.display()))?;
    Ok((lock, key, artifact))
}

/// One demand per adapter of the plugin's lock, built as the plugin host builds it: the npm pair validated against the
/// lock's registry, the folder named after the lockfile's hash.
fn read_plugin(plugin: &Path, source: DemandSource) -> Result<Vec<RuntimeDemand>, String> {
    let read = |path: PathBuf| fs::read(&path).map_err(|e| format!("{}: {e}", path.display()));
    let manifest: toml::Table = String::from_utf8_lossy(&read(plugin.join("plugin.toml"))?)
        .parse()
        .map_err(|_| "plugin.toml is not TOML".to_owned())?;
    let id = manifest
        .get("id")
        .and_then(toml::Value::as_str)
        .ok_or("plugin.toml has no id")?;
    let lock_path = plugin.join("runtime.lock.toml");
    let lock = PluginLock::parse(&String::from_utf8_lossy(&read(lock_path.clone())?))
        .map_err(|e| format!("{}: {e}", lock_path.display()))?;
    let mut demands = Vec::new();
    for (name, adapter) in &lock.adapters {
        let dir = bundle_path(plugin, &adapter.dir);
        let package_json = read(dir.join("package.json"))?;
        let package_lock = read(dir.join("package-lock.json"))?;
        validate_npm_pair(&package_json, &package_lock, &lock.registry)
            .map_err(|e| format!("{name}: {e}"))?;
        demands.push(RuntimeDemand {
            key: RuntimeKey::new(id, name).map_err(|e| e.to_string())?,
            plugin_dir: plugin.to_owned(),
            lock: DemandLock::Locked {
                registry: lock.registry.clone(),
                adapter: adapter.clone(),
                lock_hash: LockHash::of(&package_lock),
            },
            source,
        });
    }
    Ok(demands)
}

/// The production downloader; under `test-support` the tests' client (`http` on a loopback IP for the local servers).
fn downloader() -> Result<HttpFetcher, String> {
    #[cfg(not(feature = "test-support"))]
    let fetcher = HttpFetcher::new(&ProxySettings::from_env());
    #[cfg(feature = "test-support")]
    let fetcher = HttpFetcher::for_tests(
        &ProxySettings::from_env(),
        engram_dashboard_agent::runtime::fetch::FetchLimits::default(),
        None,
    );
    fetcher.map_err(|e| e.to_string())
}

/// A folder this run created under a fresh random name — never one that was there before —, removed on drop unless
/// [`OwnedDir::keep`] took it.
struct OwnedDir(Option<PathBuf>);

impl OwnedDir {
    /// `<parent>/<prefix>-<random>`.
    fn create(parent: &Path, prefix: &str) -> Result<OwnedDir, String> {
        let mut attempts = 0;
        loop {
            let dir = parent.join(format!("{prefix}-{}", uuid::Uuid::new_v4().simple()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(OwnedDir(Some(dir))),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && attempts < 3 => {
                    attempts += 1
                }
                Err(e) => return Err(format!("{}: {e}", dir.display())),
            }
        }
    }

    /// A scratch folder under the system temp folder.
    fn scratch(tag: &str) -> Result<OwnedDir, String> {
        OwnedDir::create(
            &std::env::temp_dir(),
            &format!("engram-runtime-bundle-{tag}"),
        )
    }

    fn path(&self) -> &Path {
        self.0
            .as_deref()
            .expect("kept only by `keep`, which consumes it")
    }

    /// Keeps the folder: no removal on drop.
    fn keep(mut self) -> PathBuf {
        self.0.take().expect("kept once")
    }
}

impl Drop for OwnedDir {
    fn drop(&mut self) {
        if let Some(dir) = &self.0 {
            if let Err(e) = fs::remove_dir_all(dir) {
                eprintln!("runtime-bundle: folder {} not removed: {e}", dir.display());
            }
        }
    }
}

/// A store over `scratch`, cancelled and awaited on drop.
struct ScratchStore(RuntimeStore);

impl ScratchStore {
    fn start(
        scratch: &OwnedDir,
        host_lock: &Path,
        fetcher: Arc<dyn Fetcher>,
        installer: Arc<dyn Installer>,
        bundle: Option<PathBuf>,
    ) -> Result<ScratchStore, String> {
        RuntimeStore::new(StoreConfig {
            root: scratch.path().join("runtime"),
            host_lock: Some(host_lock.to_owned()),
            log_dir: scratch.path().join("logs"),
            override_dir: None,
            prefetch: true,
            fetcher,
            installer,
            clock: Arc::new(SystemClock),
            parent_env: std::env::vars_os().collect(),
            bundle,
        })
        .map(ScratchStore)
        .map_err(|e| format!("the scratch store did not start: {e}"))
    }

    /// Ensures `demands` and waits until Node and each of them is `Ready`; `Err` names every entry that is not.
    fn ready(&self, demands: &[RuntimeDemand]) -> Result<RuntimeSnapshot, String> {
        let store = &self.0;
        let (tx, rx) = mpsc::channel();
        store.on_change(move |_| {
            // The receiver may be gone after a timeout.
            let _ = tx.send(());
        });
        store.ensure(demands);
        let keys: Vec<&RuntimeKey> = demands.iter().map(|d| &d.key).collect();
        let deadline = std::time::Instant::now() + SETTLE_GUARD;
        loop {
            let snapshot = store.snapshot();
            if settled(&snapshot, &keys) {
                let not_ready: Vec<String> = std::iter::once(("node".to_owned(), &snapshot.node))
                    .chain(
                        snapshot
                            .adapters
                            .iter()
                            .map(|(k, s)| (format!("{}/{}", k.plugin(), k.adapter()), s)),
                    )
                    .filter(|(_, state)| !matches!(state, EntryState::Ready { .. }))
                    .map(|(name, state)| format!("{name}: {state:?}"))
                    .collect();
                return if not_ready.is_empty() {
                    Ok(snapshot)
                } else {
                    Err(not_ready.join("; "))
                };
            }
            if let Some(why) = store.ended_unplanned() {
                return Err(why);
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            if left.is_zero() {
                return Err(format!("not settled within {SETTLE_GUARD:?}: {snapshot:?}"));
            }
            // Each push carries the latest snapshot; a timeout re-reads it anyway.
            let _ = rx.recv_timeout(left.min(Duration::from_secs(5)));
        }
    }
}

impl Drop for ScratchStore {
    fn drop(&mut self) {
        self.0.cancel();
        if !self.0.wait_exit(EXIT_GUARD) {
            eprintln!("runtime-bundle: the scratch store did not end within {EXIT_GUARD:?}");
        }
    }
}

fn settled(snapshot: &RuntimeSnapshot, keys: &[&RuntimeKey]) -> bool {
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
        && keys.iter().all(|key| {
            snapshot
                .adapters
                .iter()
                .any(|(k, state)| k == *key && terminal(state))
        })
}

fn ready_path(state: Option<&EntryState>) -> Result<&Path, String> {
    match state {
        Some(EntryState::Ready { path }) => Ok(path),
        state => Err(format!("not ready: {state:?}")),
    }
}

fn adapter_state<'a>(snapshot: &'a RuntimeSnapshot, key: &RuntimeKey) -> Option<&'a EntryState> {
    snapshot
        .adapters
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, state)| state)
}

/// Builds into a fresh folder beside `--out`, checks it there and only then renames it to `--out`: a failed run leaves no
/// `--out`.
fn build(args: &Args) -> Result<(), String> {
    let out = &args.bundle;
    // The caller removes an earlier output (build-release.ps1); this tool deletes no folder it did not create.
    if out.exists() {
        return Err(format!(
            "{} already exists; the builder writes a new folder",
            out.display()
        ));
    }
    let (parent, name) = match (out.parent(), out.file_name()) {
        (Some(parent), Some(name)) => (parent, name.to_string_lossy()),
        _ => return Err(format!("{} names no folder", out.display())),
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let staging = OwnedDir::create(parent, &format!("{name}.building"))?;
    build_into(staging.path(), args)?;
    check(staging.path(), args)?;
    // Never replaces: an `--out` that appeared since the check above fails the publish. A scanner may still hold the
    //   tree just written, so a busy rename is retried as the store retries its own.
    retry_busy(RENAME_RETRY, || rename_no_replace(staging.path(), out))
        .map_err(|e| format!("{}: {e}", out.display()))?;
    staging.keep();
    Ok(())
}

fn build_into(out: &Path, args: &Args) -> Result<(), String> {
    let (host_lock, platform, artifact) = read_host_lock(&args.host_lock)?;
    let demands = read_plugin(&args.plugin, DemandSource::MayDownload)?;
    let fetcher = downloader()?;
    let cancel = Cancel::new();
    let scratch = OwnedDir::scratch("build")?;
    eprintln!(
        "runtime-bundle: installing Node {} and {} adapter(s)",
        host_lock.version,
        demands.len()
    );
    let store = ScratchStore::start(
        &scratch,
        &args.host_lock,
        Arc::new(fetcher.clone()),
        Arc::new(NpmInstaller::new(fetcher.clone())),
        None,
    )?;
    let snapshot = store.ready(&demands)?;

    let node_dir = ready_path(Some(&snapshot.node))?;
    let node_tree = tree_summary(node_dir, &cancel).map_err(|e| format!("node: {e}"))?;
    let target = FetchTarget::node_archive(&host_lock, &artifact).map_err(|e| e.to_string())?;
    fetcher
        .fetch(&target, &out.join(&artifact.file), &mut |_, _| {}, &cancel)
        .map_err(|e| e.to_string())?;

    let mut adapters = Vec::new();
    for demand in &demands {
        let key = &demand.key;
        let name = format!("{}/{}", key.plugin(), key.adapter());
        let dir = ready_path(adapter_state(&snapshot, key)).map_err(|e| format!("{name}: {e}"))?;
        let marker = fs::read(StoreLayout::ready_marker(dir))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<ReadyMarker>(&bytes).ok());
        let Some(ReadyMarker::Adapter {
            node_version,
            npm_version,
            lock_hash,
            omit_optional,
            platform: npm_host,
            ..
        }) = marker
        else {
            return Err(format!("{name}: no adapter ready marker"));
        };
        let DemandLock::Locked {
            lock_hash: demanded,
            ..
        } = &demand.lock
        else {
            return Err(format!("{name}: not locked"));
        };
        if lock_hash != demanded.hex() {
            return Err(format!("{name}: installed from another lockfile"));
        }
        let tree = tree_summary(dir, &cancel).map_err(|e| format!("{name}: {e}"))?;
        let folder = demanded.folder_name();
        let archive = format!(
            "adapters/{}/{}-{folder}.tar.gz",
            key.plugin(),
            key.adapter()
        );
        let archive_path = bundle_path(out, &archive);
        pack(dir, &folder, &archive_path, &cancel).map_err(|e| format!("{name}: {e}"))?;
        let sha256 = file_sha256(&archive_path, &cancel).map_err(|e| format!("{name}: {e}"))?;
        adapters.push(BundledAdapter {
            plugin: key.plugin().to_owned(),
            adapter: key.adapter().to_owned(),
            lock_hash,
            omit_optional,
            npm_host,
            node_version,
            npm_version,
            archive,
            sha256,
            tree,
        });
    }
    let manifest = BundleManifest {
        platform,
        node: BundledNode {
            version: host_lock.version.clone(),
            file: artifact.file.clone(),
            tree: node_tree,
        },
        adapters,
    };
    let text = manifest.to_toml();
    if BundleManifest::parse(&text).as_ref() != Ok(&manifest) {
        return Err(format!("{BUNDLE_MANIFEST} does not read back as written"));
    }
    write_new(&out.join(BUNDLE_MANIFEST), text.as_bytes())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    std::io::Write::write_all(&mut file, bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// `dir`'s tree minus its ready marker as a tar.gz under the single top folder `top`, entries in path order.
fn pack(dir: &Path, top: &str, out: &Path, cancel: &Cancel) -> Result<(), String> {
    let entries = tree_entries(dir, cancel).map_err(|e| e.to_string())?;
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(out)
        .map_err(|e| format!("{}: {e}", out.display()))?;
    let mut tar = tar::Builder::new(GzEncoder::new(BufWriter::new(file), Compression::default()));
    let failed = |e: std::io::Error| format!("{}: {e}", out.display());
    let header = |kind: tar::EntryType, size: u64, mode: u32| {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(size);
        header.set_mode(mode);
        header.set_mtime(0);
        header
    };
    tar.append_data(
        &mut header(tar::EntryType::Directory, 0, 0o755),
        format!("{top}/"),
        std::io::empty(),
    )
    .map_err(failed)?;
    for entry in &entries {
        let name = format!("{top}/{}", entry.path);
        match &entry.kind {
            TreeEntryKind::Folder => tar.append_data(
                &mut header(tar::EntryType::Directory, 0, 0o755),
                format!("{name}/"),
                std::io::empty(),
            ),
            TreeEntryKind::File { size, executable } => {
                let source = File::open(bundle_path(dir, &entry.path)).map_err(failed)?;
                let mode = if *executable { 0o755 } else { 0o644 };
                tar.append_data(
                    &mut header(tar::EntryType::Regular, *size, mode),
                    &name,
                    source,
                )
            }
            TreeEntryKind::Link { target } => tar.append_link(
                &mut header(tar::EntryType::Symlink, 0, 0o777),
                &name,
                target,
            ),
        }
        .map_err(failed)?;
    }
    let buffered = tar
        .into_inner()
        .and_then(GzEncoder::finish)
        .map_err(failed)?;
    let file = buffered.into_inner().map_err(|e| failed(e.into_error()))?;
    file.sync_all().map_err(failed)
}

/// Fails every call and counts them.
#[derive(Default)]
struct Refuse(AtomicUsize);

impl Fetcher for Refuse {
    fn fetch(
        &self,
        target: &FetchTarget,
        _: &Path,
        _: &mut dyn FnMut(u64, Option<u64>),
        _: &Cancel,
    ) -> Result<u64, FetchError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(FetchError::refused(
            target,
            "the bundle check allows no download",
        ))
    }
}

impl Installer for Refuse {
    fn install(
        &self,
        _: &NpmJob<'_>,
        _: &Cancel,
        _: &mut dyn FnMut(EntryState),
    ) -> Result<PathBuf, NpmError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(NpmError::Start(
            "the bundle check allows no npm install".into(),
        ))
    }
}

fn check(bundle: &Path, args: &Args) -> Result<(), String> {
    let manifest = BundleManifest::read(bundle)?;
    let (_, _, artifact) = read_host_lock(&args.host_lock)?;
    let demands = read_plugin(&args.plugin, DemandSource::BundledOnly)?;
    if let Some(extra) = manifest.adapters.iter().find(|a| {
        !demands
            .iter()
            .any(|d| d.key.plugin() == a.plugin && d.key.adapter() == a.adapter)
    }) {
        return Err(format!(
            "{BUNDLE_MANIFEST} lists {}/{}, which the plugin's lock does not name",
            extra.plugin, extra.adapter
        ));
    }
    let cancel = Cancel::new();
    let scratch = OwnedDir::scratch("check")?;
    let fetcher = Arc::new(Refuse::default());
    let installer = Arc::new(Refuse::default());
    let store = ScratchStore::start(
        &scratch,
        &args.host_lock,
        fetcher.clone(),
        installer.clone(),
        Some(dunce::canonicalize(bundle).map_err(|e| format!("{}: {e}", bundle.display()))?),
    )?;
    let settled = store.ready(&demands);
    // Read whatever the outcome: a call is the failure to name, whether or not an entry also failed for it.
    let calls = fetcher.0.load(Ordering::SeqCst) + installer.0.load(Ordering::SeqCst);
    if calls != 0 {
        return Err(format!("{calls} download or npm call(s) during the check"));
    }
    let snapshot = settled?;

    let node_dir = ready_path(Some(&snapshot.node))?;
    let tree = tree_summary(node_dir, &cancel).map_err(|e| format!("node: {e}"))?;
    if tree != manifest.node.tree {
        return Err(format!(
            "node: the copied tree is {tree:?}, the manifest says {:?}",
            manifest.node.tree
        ));
    }
    let node = bundle_path(node_dir, &artifact.node);
    let version = run(Command::new(&node).arg("--version"))?;
    eprintln!("runtime-bundle: copied node --version: {}", version.trim());
    for demand in &demands {
        let key = &demand.key;
        let name = format!("{}/{}", key.plugin(), key.adapter());
        let entry = manifest
            .adapter(key)
            .ok_or_else(|| format!("{name}: not in {BUNDLE_MANIFEST}"))?;
        let dir = ready_path(adapter_state(&snapshot, key)).map_err(|e| format!("{name}: {e}"))?;
        let tree = tree_summary(dir, &cancel).map_err(|e| format!("{name}: {e}"))?;
        if tree != entry.tree {
            return Err(format!(
                "{name}: the copied tree is {tree:?}, the manifest says {:?}",
                entry.tree
            ));
        }
        let launch = store
            .0
            .adapter_launch(key)
            .map_err(|state| format!("{name}: no launch: {state:?}"))?;
        run(Command::new(&launch.node)
            .arg("--check")
            .arg(&launch.script))
        .map_err(|e| format!("{name}: {e}"))?;
    }
    Ok(())
}

/// Runs `command` to its end; `Ok` = its stdout when it exited 0.
fn run(command: &mut Command) -> Result<String, String> {
    let output = command
        .output()
        .map_err(|e| format!("{:?} did not start: {e}", command.get_program()))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "{:?} {:?} failed ({}): {}",
            command.get_program(),
            command.get_args().collect::<Vec<_>>(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

//! The offline adapter install (ADR-0469): an adapter's `package.json` and `package-lock.json` are staged and validated, every
//! tarball npm will need is downloaded and checked by the store's own downloader, a fresh per-install npm cache is seeded
//! from those files (`npm cache add`), and `npm ci --offline` installs from that cache into the staging folder, which is
//! then renamed into the store.
//!
//! npm never goes online. The four layers that keep it so:
//! 1. the staged pair's validation ([`validate_npm_pair`]) — git, URL, file and directory specs never reach npm;
//! 2. npm's own `--allow-git`, `--allow-remote` and `--allow-directory` at `none` (`--allow-file` is `root` for
//!    `cache add`, which takes local files, and `none` for `ci`);
//! 3. a git command that does not exist;
//! 4. a tripwire registry: a listener on 127.0.0.1 named as npm's registry, which no install should ever reach — any
//!    connection to it fails the install.
//!
//! Both phases also get an empty user and global npmrc, `--replace-registry-host=always` (so a tarball on any registry
//! is registry-mediated for npm and looked up in the seeded cache by its integrity), the staged folder as npm's prefix
//! with workspaces off, no debug log of npm's own, and the child environment allow-list ([`CHILD_ENV`]). Each phase runs
//! as the root of a process tree that ends whole before the phase returns — after a normal exit too — and that a timeout
//! ([`NPM_TIMEOUT`]) or a cancel cuts.
//!
//! npm's own text never leaves this module and never reaches the disk: both output streams are read through pipes into
//! memory (the last [`MAX_STREAM_BYTES`] of each), and all that is kept of them is npm's error codes (whole lines of
//! exactly `npm error code <CODE>` / `npm ERR! code <CODE>`) and the lock entries whose tarball path the output names.
//! Each stream is searched on its own, from its first whole line on. The log file, a failure reason and tracing carry
//! only the phase, the exit, those codes and those entry labels.
//!
//! Caller's part: the final folder does not exist yet (a stale one is moved into `.tmp/` first), and the log file's
//! folder is the caller's to name.
// ADR-0469

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use engram_dashboard_base::file::read_capped_bytes;
use engram_dashboard_base::time::{now_epoch_ms, Clock};
use engram_dashboard_platform::env::env_key_eq;
use engram_dashboard_platform::fs::{
    self as pfs, is_busy, make_removable, rename_no_replace, retry_busy, Retry,
};
use engram_dashboard_platform::spawn::{prepare_tree_root, TreeRoot};

use super::cancel::Cancel;
use super::fetch::{FetchError, FetchFailure, FetchTarget, HttpFetcher};
use super::layout::{LockHash, ReadyMarker, StoreLayout};
use super::lock::{
    shown, validate_npm_pair, AdapterLock, NpmHost, NpmRefusal, Registry, MAX_NPM_FILE_BYTES,
};
use super::snapshot::{EntryState, RuntimeKey};

/// How long npm may run for one install, all its phases together.
// ADR-0469
pub const NPM_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How often a running npm is checked for its exit, the tripwire, the deadline and the cancel.
const POLL: Duration = Duration::from_millis(100);

/// How long the rest of a phase's process tree may take to end once its root has exited or been cut.
const TREE_END_BOUND: Duration = Duration::from_secs(5);

/// The only variables the npm child gets from the parent environment (names compared as the OS does). No proxy, no
/// `npm_config_*`, no `NODE_OPTIONS` or other preload variable, no `GIT_*`, no `ENGRAM_*`.
// ADR-0469
pub const CHILD_ENV: [&str; 10] = [
    "SystemRoot",
    "windir",
    "ComSpec",
    "TEMP",
    "TMP",
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "PATH",
];

/// The longest command line one `npm cache add` batch may build — half of Windows' 32,767-character `CreateProcess` limit.
const COMMAND_LINE_BUDGET: usize = 16 * 1024;

/// The most bytes kept of each npm output stream; earlier bytes are dropped, as npm prints its error codes last.
const MAX_STREAM_BYTES: usize = 256 * 1024;

/// The most error codes and entry labels one phase reports.
const MAX_FINDINGS: usize = 8;

/// The final rename's budget: right after npm wrote them, a virus scanner can hold files in the folder (about 5 s).
const RENAME_RETRY: Retry = Retry {
    retries: 20,
    pause: Duration::from_millis(250),
};

/// Removing the staging folder: a scanner can still hold a file npm just wrote (about 200 ms).
const REMOVE_RETRY: Retry = Retry {
    retries: 19,
    pause: Duration::from_millis(10),
};

/// The Node.js and npm one install runs: the Node executable, the npm CLI script inside its folder, and the versions the
/// ready marker records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmTool {
    pub node: PathBuf,
    pub npm_cli: PathBuf,
    pub node_version: String,
    pub npm_version: String,
}

/// One adapter install.
pub struct NpmJob<'a> {
    pub key: &'a RuntimeKey,
    /// The plugin's folder; `adapter.dir` is relative to it.
    pub plugin_dir: &'a Path,
    pub registry: &'a Registry,
    pub adapter: &'a AdapterLock,
    pub host: &'a NpmHost,
    pub tool: &'a NpmTool,
    pub layout: &'a StoreLayout,
    /// `<data>/logs/runtime-<plugin>-<adapter>.log`, rewritten by each install with one line per npm phase: its exit, npm's
    /// error codes and the lock entries npm named. Its folder is created when missing.
    pub log_path: &'a Path,
    /// The environment [`CHILD_ENV`] picks from — the process's own in production.
    pub parent_env: &'a [(OsString, OsString)],
    /// The clock the npm deadline is read on.
    pub clock: &'a dyn Clock,
}

/// Why an adapter install failed. No variant carries a URL path, a server's text or npm's own text.
#[derive(Debug, thiserror::Error)]
pub enum NpmError {
    /// The adapter folder or one of its two files could not be read as the rule says: what, and a fixed phrase or an I/O
    /// error kind.
    #[error("{what}: {why}")]
    Source { what: String, why: String },
    #[error("{0}")]
    Refused(#[from] NpmRefusal),
    #[error("{0}")]
    Fetch(FetchError),
    #[error("npm tried the network")]
    Network,
    /// `codes` = npm's error codes, `entries` = the labels of the lock entries whose tarball path npm's output names —
    /// nothing else of npm's output.
    #[error("npm {phase} failed ({exit}){}", findings(.codes, .entries))]
    Exit {
        phase: &'static str,
        exit: String,
        codes: Vec<String>,
        entries: Vec<String>,
    },
    #[error("npm did not finish within {} minutes", NPM_TIMEOUT.as_secs() / 60)]
    Timeout,
    #[error("npm's processes did not end within {} seconds", TREE_END_BOUND.as_secs())]
    TreeLeft,
    #[error("cancelled")]
    Cancelled,
    #[error("npm could not start: {0}")]
    Start(String),
    /// The adapter lock's `bin` (through `shown`) is not a file after npm finished.
    #[error("the install has no {0}")]
    MissingBin(String),
    #[error("{what}: {kind}")]
    Io {
        what: &'static str,
        kind: io::ErrorKind,
    },
}

/// The test seams of an install; production uses none.
// ADR-0469: every field exists only under `test-support`, which no production graph turns on.
#[derive(Debug, Default, Clone)]
pub struct NpmSeams {
    /// npm's `--git` instead of the missing path — a recording fake.
    #[cfg(feature = "test-support")]
    pub git: Option<PathBuf>,
    /// The `package.json` and lock npm reads instead of the validated pair — a spec that slipped past the validation.
    ///   The validated pair still decides what is fetched and seeded, and names the folder.
    #[cfg(feature = "test-support")]
    pub npm_reads: Option<(Vec<u8>, Vec<u8>)>,
    /// Leaves the fetched tarball at this position out of the cache.
    #[cfg(feature = "test-support")]
    pub unseeded: Option<usize>,
    /// Fails tying npm to its process tree, or waking it, right after the spawn.
    #[cfg(feature = "test-support")]
    pub tree_fault: Option<TreeFault>,
    /// Leaves the staging folder in place, as a removal that failed would.
    #[cfg(feature = "test-support")]
    pub keep_staging: bool,
    /// Every npm process started, in order, with all its arguments after the npm CLI script.
    #[cfg(feature = "test-support")]
    pub spawns: std::sync::Arc<std::sync::Mutex<Vec<NpmSpawn>>>,
}

#[cfg(feature = "test-support")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeFault {
    Attach,
    Start,
}

/// One npm process an install started: its pid and the arguments after the npm CLI script.
#[cfg(feature = "test-support")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NpmSpawn {
    pub pid: u32,
    pub args: Vec<OsString>,
}

impl NpmSeams {
    fn keep_staging(&self) -> bool {
        #[cfg(feature = "test-support")]
        return self.keep_staging;
        #[cfg(not(feature = "test-support"))]
        false
    }

    fn git(&self, missing: PathBuf) -> PathBuf {
        #[cfg(feature = "test-support")]
        if let Some(git) = &self.git {
            return git.clone();
        }
        missing
    }

    fn npm_reads<'p>(&'p self, validated: (&'p [u8], &'p [u8])) -> (&'p [u8], &'p [u8]) {
        #[cfg(feature = "test-support")]
        if let Some((package_json, package_lock)) = &self.npm_reads {
            return (package_json, package_lock);
        }
        validated
    }

    fn seeded<'f>(&self, files: &'f [PathBuf]) -> Vec<&'f PathBuf> {
        #[cfg(feature = "test-support")]
        if let Some(left_out) = self.unseeded {
            return files
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != left_out)
                .map(|(_, f)| f)
                .collect();
        }
        files.iter().collect()
    }

    fn spawned(&self, child: &Child, args: &[OsString]) {
        #[cfg(feature = "test-support")]
        engram_dashboard_base::sync::lock(&*self.spawns).push(NpmSpawn {
            pid: child.id(),
            args: args.to_vec(),
        });
        let _ = (child, args);
    }

    fn attach(&self, child: &Child) -> io::Result<TreeRoot> {
        #[cfg(feature = "test-support")]
        if self.tree_fault == Some(TreeFault::Attach) {
            return Err(io::Error::other("attach fault (test seam)"));
        }
        TreeRoot::attach(child)
    }

    fn start(&self, tree: &TreeRoot, child: &Child) -> io::Result<()> {
        #[cfg(feature = "test-support")]
        if self.tree_fault == Some(TreeFault::Start) {
            return Err(io::Error::other("start fault (test seam)"));
        }
        tree.start(child)
    }
}

/// Installs one adapter and returns its final folder: `<store>/adapters/<plugin>/<adapter>/<12 hex of the staged lock>/`,
/// holding the install and its ready marker. `progress` gets `Downloading` while the tarballs come in and `Installing`
/// once npm runs. The staging folder is removed on every path, best effort: one that cannot be removed is left for a
/// sweep of `.tmp/` (the store's job, chunk 4 — none exists yet).
pub fn npm_install(
    job: &NpmJob<'_>,
    fetcher: &HttpFetcher,
    cancel: &Cancel,
    progress: &mut dyn FnMut(EntryState),
) -> Result<PathBuf, NpmError> {
    install(job, fetcher, cancel, progress, &NpmSeams::default())
}

/// [`npm_install`] with test seams.
#[cfg(feature = "test-support")]
pub fn npm_install_with(
    job: &NpmJob<'_>,
    fetcher: &HttpFetcher,
    cancel: &Cancel,
    progress: &mut dyn FnMut(EntryState),
    seams: &NpmSeams,
) -> Result<PathBuf, NpmError> {
    install(job, fetcher, cancel, progress, seams)
}

fn install(
    job: &NpmJob<'_>,
    fetcher: &HttpFetcher,
    cancel: &Cancel,
    progress: &mut dyn FnMut(EntryState),
    seams: &NpmSeams,
) -> Result<PathBuf, NpmError> {
    go_on(cancel)?;
    let mut staging = Staging::create(&job.layout.tmp_dir())?;
    staging.keep = seams.keep_staging();
    let (package_json, package_lock) = read_adapter_pair(job.plugin_dir, &job.adapter.dir)?;
    // ADR-0469: only these two files are staged — never a .npmrc or npm-shrinkwrap.json beside them — and from here on
    //   only these bytes are read: the validation, the folder name and the marker all see what npm installs from.
    let (npm_json, npm_lock) = seams.npm_reads((&package_json[..], &package_lock[..]));
    write_new(&staging.pkg().join("package.json"), npm_json)?;
    write_new(&staging.pkg().join("package-lock.json"), npm_lock)?;
    let lock_hash = LockHash::of(&package_lock);
    let tarballs = validate_npm_pair(&package_json, &package_lock, job.registry)?
        .fetch_set(job.adapter.omit_optional, job.host);

    progress(EntryState::Downloading {
        bytes: 0,
        total: None,
    });
    let files = fetcher
        .fetch_tarballs(
            job.registry,
            &tarballs,
            &staging.tarballs(),
            &mut |bytes| progress(EntryState::Downloading { bytes, total: None }),
            cancel,
        )
        .map_err(|e| match e.failure() {
            FetchFailure::Cancelled => NpmError::Cancelled,
            _ => NpmError::Fetch(e),
        })?;

    progress(EntryState::Installing);
    let labels = tarballs
        .iter()
        .map(|t| {
            let label = FetchTarget::npm_tarball(job.registry, t).label().to_owned();
            (t.url.path().to_owned(), label)
        })
        .collect();
    let mut npm = NpmRun::new(job, &staging, cancel, seams, labels)?;
    let seeded = seams.seeded(&files);
    let add_flag = OsString::from("--allow-file=root");
    let fixed = command_line_len(
        [
            job.tool.node.as_os_str(),
            job.tool.npm_cli.as_os_str(),
            OsStr::new("cache"),
            OsStr::new("add"),
            &add_flag,
        ]
        .into_iter()
        .chain(npm.shared.iter().map(OsString::as_os_str)),
    );
    let batches = batches(&seeded, fixed, COMMAND_LINE_BUDGET);
    for (index, batch) in batches.iter().enumerate() {
        let mut args: Vec<OsString> = vec!["cache".into(), "add".into()];
        args.extend(batch.iter().map(|f| f.as_os_str().to_owned()));
        args.push(add_flag.clone());
        npm.phase(
            "cache add",
            &format!("{}/{}", index + 1, batches.len()),
            args,
        )?;
    }
    let mut args: Vec<OsString> = vec!["ci".into(), "--ignore-scripts".into()];
    // ADR-0469: honoured as the lock says — without it the bundled CLI packages the adapters do not use are installed.
    if job.adapter.omit_optional {
        args.push("--omit=optional".into());
    }
    args.extend(
        ["--allow-file=none", "--no-audit", "--no-fund"]
            .into_iter()
            .map(OsString::from),
    );
    npm.phase("ci", "", args)?;
    drop(npm);

    let bin = staging.pkg().join(&job.adapter.bin);
    if !fs::metadata(&bin).is_ok_and(|m| m.is_file()) {
        return Err(NpmError::MissingBin(shown(&job.adapter.bin)));
    }
    let marker = ReadyMarker::Adapter {
        node_version: job.tool.node_version.clone(),
        npm_version: job.tool.npm_version.clone(),
        lock_hash: lock_hash.hex(),
        omit_optional: job.adapter.omit_optional,
        written_at_ms: u64::try_from(now_epoch_ms()).unwrap_or(0),
    };
    let marker = serde_json::to_vec_pretty(&marker).map_err(|_| NpmError::Io {
        what: "write the ready marker",
        kind: io::ErrorKind::InvalidData,
    })?;
    write_new(&StoreLayout::ready_marker(&staging.pkg()), &marker)?;
    let target = job.layout.adapter_dir(job.key, &lock_hash);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(io_error("create the adapter's store folder"))?;
    }
    rename_with_retry(RENAME_RETRY, cancel, || {
        rename_no_replace(&staging.pkg(), &target)
    })?;
    tracing::info!(plugin = %job.key.plugin(), adapter = %job.key.adapter(), lock = %lock_hash.folder_name(), "runtime adapter installed");
    Ok(target)
}

/// [`retry_busy`]'s rule — a busy failure is tried again after `retry.pause`, at most `retry.retries` times — with the cancel
/// checked before each attempt and waking each pause. The cancel check right before the attempt that succeeds is the
/// last one: after it the install is published.
fn rename_with_retry(
    retry: Retry,
    cancel: &Cancel,
    mut attempt: impl FnMut() -> io::Result<()>,
) -> Result<(), NpmError> {
    let mut retries = 0;
    loop {
        go_on(cancel)?;
        match attempt() {
            Err(e) if is_busy(&e) && retries < retry.retries => {
                retries += 1;
                if cancel.wait(retry.pause) {
                    return Err(NpmError::Cancelled);
                }
            }
            outcome => return outcome.map_err(io_error("move the install into the store")),
        }
    }
}

fn go_on(cancel: &Cancel) -> Result<(), NpmError> {
    if cancel.is_cancelled() {
        Err(NpmError::Cancelled)
    } else {
        Ok(())
    }
}

fn io_error(what: &'static str) -> impl Fn(io::Error) -> NpmError {
    move |e| NpmError::Io {
        what,
        kind: e.kind(),
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), NpmError> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(io_error("write a staging file"))
}

/// Reads `<plugin_dir>/<dir>/package.json` and `package-lock.json` through handles whose final paths were checked, the
/// plugin host's file rule (ADR-0439): the adapter folder must resolve inside the plugin folder, and each file inside the
/// adapter folder — so a junction or link cannot redirect either — and each must be a regular file of at most
/// [`MAX_NPM_FILE_BYTES`].
// ADR-0469
fn read_adapter_pair(plugin_dir: &Path, dir: &str) -> Result<(Vec<u8>, Vec<u8>), NpmError> {
    let shown_dir = shown(dir);
    let source = |what: String, why: String| NpmError::Source { what, why };
    let (_, plugin_final) = pfs::open_final(plugin_dir)
        .map_err(|e| source("the plugin folder".into(), e.kind().to_string()))?;
    let folder_what = || format!("the adapter folder {shown_dir:?}");
    let (folder, folder_final) = pfs::open_final(&plugin_dir.join(dir))
        .map_err(|e| source(folder_what(), e.kind().to_string()))?;
    if !pfs::is_within(&folder_final, &plugin_final) {
        return Err(source(
            folder_what(),
            "resolves outside the plugin folder".into(),
        ));
    }
    if !folder.metadata().is_ok_and(|m| m.is_dir()) {
        return Err(source(folder_what(), "is not a folder".into()));
    }
    let read = |name: &str| {
        let what = || format!("{shown_dir}/{name}");
        let (file, final_path) = pfs::open_final(&folder_final.join(name))
            .map_err(|e| source(what(), e.kind().to_string()))?;
        if !pfs::is_within(&final_path, &folder_final) {
            return Err(source(what(), "resolves outside the adapter folder".into()));
        }
        if !file.metadata().is_ok_and(|m| m.is_file()) {
            return Err(source(what(), "is not a regular file".into()));
        }
        read_capped_bytes(&file, MAX_NPM_FILE_BYTES).map_err(|e| {
            let why = if e.kind() == io::ErrorKind::InvalidData {
                format!("is over the {MAX_NPM_FILE_BYTES}-byte limit")
            } else {
                e.kind().to_string()
            };
            source(what(), why)
        })
    };
    Ok((read("package.json")?, read("package-lock.json")?))
}

/// `<store>/.tmp/npm-<12 hex>/` with `pkg/` (where npm installs), `tarballs/` and, once npm runs, the cache, the empty
/// npmrc files and npm's output while a phase runs. Removed on drop, whatever is left in it — best effort: a folder that
/// cannot be removed is left for the store's `.tmp/` sweep at start.
struct Staging {
    root: PathBuf,
    /// The test seam that leaves the folder in place.
    keep: bool,
}

impl Staging {
    fn create(tmp: &Path) -> Result<Staging, NpmError> {
        fs::create_dir_all(tmp).map_err(io_error("create the staging folder"))?;
        let mut attempts = 0;
        let root = loop {
            let mut name = uuid::Uuid::new_v4().simple().to_string();
            name.truncate(12);
            let root = tmp.join(format!("npm-{name}"));
            match fs::create_dir(&root) {
                Ok(()) => break root,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempts < 3 => attempts += 1,
                Err(e) => return Err(io_error("create the staging folder")(e)),
            }
        };
        let staging = Staging { root, keep: false };
        for dir in [staging.pkg(), staging.tarballs()] {
            fs::create_dir(&dir).map_err(io_error("create the staging folder"))?;
        }
        Ok(staging)
    }

    fn pkg(&self) -> PathBuf {
        self.root.join("pkg")
    }

    fn tarballs(&self) -> PathBuf {
        self.root.join("tarballs")
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        let remove = || match fs::remove_dir_all(&self.root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
        let mut outcome = retry_busy(REMOVE_RETRY, remove);
        // A read-only file (an npm cache entry, say) refuses the removal on Windows until its attribute is cleared.
        if outcome.is_err() && make_removable(&self.root).is_ok() {
            outcome = retry_busy(REMOVE_RETRY, remove);
        }
        if let Err(e) = outcome {
            tracing::warn!(path = %self.root.display(), "runtime npm staging folder not removed: {e}");
        }
    }
}

/// The npm phases of one install: the flags they share, the child environment, the tripwire, the deadline and the log.
struct NpmRun<'a> {
    job: &'a NpmJob<'a>,
    cancel: &'a Cancel,
    seams: &'a NpmSeams,
    cwd: PathBuf,
    shared: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    tripwire: Tripwire,
    log: Option<File>,
    deadline: Instant,
    /// A fetched tarball's URL path and its lock entry label, for [`NpmRun::entries_named`].
    labels: Vec<(String, String)>,
}

impl<'a> NpmRun<'a> {
    fn new(
        job: &'a NpmJob<'a>,
        staging: &Staging,
        cancel: &'a Cancel,
        seams: &'a NpmSeams,
        labels: Vec<(String, String)>,
    ) -> Result<NpmRun<'a>, NpmError> {
        let tripwire = Tripwire::bind()?;
        // Two files: npm refuses one file loaded as both the user and the global config.
        let (user, global) = (staging.path("user-npmrc"), staging.path("global-npmrc"));
        write_new(&user, b"")?;
        write_new(&global, b"")?;
        let flag = |name: &str, path: &Path| {
            let mut flag = OsString::from(name);
            flag.push(path);
            flag
        };
        // ADR-0469: the flags every npm phase gets — the four offline layers' npm part.
        let shared = vec![
            "--offline".into(),
            format!("--registry=http://127.0.0.1:{}/", tripwire.port()).into(),
            // With `--allow-remote=none` npm takes a tarball only when it is registry-mediated, and its default rewrites only
            //   registry.npmjs.org URLs: a lock on any other registry would fail before the cache is read. The cache is keyed by
            //   integrity, so the rewrite does not change the lookup (measured on npm 11.19.1 and 11.21.3).
            "--replace-registry-host=always".into(),
            flag("--userconfig=", &user),
            flag("--globalconfig=", &global),
            flag("--git=", &seams.git(staging.path("no-git.exe"))),
            "--allow-git=none".into(),
            "--allow-remote=none".into(),
            "--allow-directory=none".into(),
            flag("--cache=", &staging.path("cache")),
            // npm looks for its project root by walking up from the working folder; an ancestor holding a workspace
            //   root, a `node_modules` or an `.npmrc` would be taken for it. Both pin it to the staged folder.
            flag("--prefix=", &staging.pkg()),
            "--workspaces=false".into(),
            // npm writes a debug log of its own output into the cache folder otherwise.
            "--logs-max=0".into(),
            // Without it `cache add` asks the registry for npm's latest version, even with `--offline` (measured: the
            //   tripwire fired on npm 11.19.1).
            "--no-update-notifier".into(),
        ];
        let log = open_log(job.log_path);
        Ok(NpmRun {
            job,
            cancel,
            seams,
            cwd: staging.pkg(),
            shared,
            env: child_env(job.parent_env),
            tripwire,
            log,
            deadline: job.clock.now() + NPM_TIMEOUT,
            labels,
        })
    }

    /// Runs one npm phase to its end; `Ok` only for exit 0 within the deadline, with the whole process tree ended and the
    /// tripwire untouched.
    fn phase(
        &mut self,
        phase: &'static str,
        batch: &str,
        args: Vec<OsString>,
    ) -> Result<(), NpmError> {
        go_on(self.cancel)?;
        let (ended, streams) = self.run(phase, batch, args);
        let lines: Vec<&[u8]> = streams.iter().map(Kept::whole_lines).collect();
        let codes = npm_error_codes(&lines);
        let entries = self.entries_named(&lines);
        drop(streams);
        let exit = match &ended {
            Ok(status) => exit_text(status),
            Err(e) => e.to_string(),
        };
        self.log_phase(phase, batch, &exit, &codes, &entries);
        let status = ended?;
        self.tripwire.check()?;
        if !status.success() {
            return Err(NpmError::Exit {
                phase,
                exit,
                codes,
                entries,
            });
        }
        Ok(())
    }

    /// Starts npm, waits for its whole process tree to end and answers its exit with what was kept of each output stream
    /// read to its end — stdout, then stderr — on every outcome.
    fn run(
        &self,
        phase: &'static str,
        batch: &str,
        args: Vec<OsString>,
    ) -> (Result<ExitStatus, NpmError>, Vec<Kept>) {
        let args: Vec<OsString> = args
            .into_iter()
            .chain(self.shared.iter().cloned())
            .collect();
        let mut cmd = Command::new(&self.job.tool.node);
        cmd.arg(&self.job.tool.npm_cli)
            .args(&args)
            .current_dir(&self.cwd)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        prepare_tree_root(&mut cmd);
        // The deadline is read again right before the spawn, after everything else this phase did first.
        if self.job.clock.now() >= self.deadline {
            return (Err(NpmError::Timeout), Vec::new());
        }
        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                return (
                    Err(NpmError::Start(format!("{phase}: {}", e.kind()))),
                    Vec::new(),
                )
            }
        };
        self.seams.spawned(&child, &args);
        let pid = child.id();
        tracing::debug!(plugin = %self.job.key.plugin(), adapter = %self.job.key.adapter(), phase, batch, pid, "runtime npm started");
        // The spawn.rs contract: launched suspended, tied to its tree, then woken. A child that cannot be tied or woken is
        //   ended and reaped here, so no suspended process is left behind.
        let tree = match self.seams.attach(&child) {
            Ok(tree) => tree,
            Err(e) => {
                if let Err(kill) = child.kill() {
                    tracing::debug!(pid, "runtime npm kill after a failed attach failed: {kill}");
                }
                let reaped = wait_exit(&mut child, Instant::now() + TREE_END_BOUND);
                let start = Err(NpmError::Start(format!(
                    "{phase}: could not tie npm to its process tree: {}",
                    e.kind()
                )));
                return (reaped.and(start), Vec::new());
            }
        };
        // A stderr reader that cannot start leaves the stdout one in `readers`: npm is then not woken, `end_tree` kills its
        //   tree, which closes the pipe, and that reader is joined within the bound below like any other.
        let mut readers = Vec::with_capacity(2);
        let read = match (child.stdout.take(), child.stderr.take()) {
            (Some(out), Some(err)) => drain("runtime-npm-stdout", out).and_then(|reader| {
                readers.push(reader);
                readers.push(drain("runtime-npm-stderr", err)?);
                Ok(())
            }),
            _ => Err(io::Error::other("no output pipes")),
        };
        let ended = match &read {
            Err(e) => Err(NpmError::Start(format!(
                "{phase}: could not read npm's output: {}",
                e.kind()
            ))),
            Ok(_) => match self.seams.start(&tree, &child) {
                Ok(()) => self.watch(&mut child),
                Err(e) => Err(NpmError::Start(format!(
                    "{phase}: could not wake npm: {}",
                    e.kind()
                ))),
            },
        };
        // ADR-0469: on every outcome, success included, nothing npm started outlives the phase — a descendant still
        //   running could reach the tripwire after its last check.
        let tree_ended = end_tree(&tree, &mut child);
        // The tree has ended, so every pipe is at its end; the bound only guards a pipe some other process holds.
        let until = Instant::now() + TREE_END_BOUND;
        let mut kept = Vec::with_capacity(readers.len());
        for reader in readers {
            let left = until.saturating_duration_since(Instant::now());
            match reader.done.recv_timeout(left) {
                // Past the bound a process npm started still holds this pipe — only when `end_tree` failed with
                //   `TreeLeft`, so the install has already failed. The reader is not joined: it ends on its own once that
                //   pipe closes, holding at most its capped buffer until then.
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    tracing::warn!(pid, "runtime npm output pipe still open")
                }
                _ => match reader.thread.join() {
                    Ok(stream) => kept.push(stream),
                    Err(_) => tracing::warn!(pid, "runtime npm output reader panicked"),
                },
            }
        }
        (ended.and_then(|status| tree_ended.map(|()| status)), kept)
    }

    /// Polls the child until it exits within the deadline; a tripwire hit, the deadline or a cancel ends the wait first.
    fn watch(&self, child: &mut Child) -> Result<ExitStatus, NpmError> {
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    // An exit seen only after the deadline is not taken.
                    if self.job.clock.now() >= self.deadline {
                        return Err(NpmError::Timeout);
                    }
                    return Ok(status);
                }
                Ok(None) => {}
                Err(e) => return Err(io_error("read npm's exit status")(e)),
            }
            self.tripwire.check()?;
            if self.job.clock.now() >= self.deadline {
                return Err(NpmError::Timeout);
            }
            if self.cancel.wait(POLL) {
                return Err(NpmError::Cancelled);
            }
        }
    }

    /// The labels of the fetched tarballs whose URL path one of npm's output streams holds — a lookup of the store's own
    /// strings; nothing of the output is kept.
    fn entries_named(&self, streams: &[&[u8]]) -> Vec<String> {
        let texts: Vec<_> = streams.iter().map(|s| String::from_utf8_lossy(s)).collect();
        self.labels
            .iter()
            .filter(|(path, _)| texts.iter().any(|text| text.contains(path.as_str())))
            .map(|(_, label)| label.clone())
            .take(MAX_FINDINGS)
            .collect()
    }

    fn log_phase(
        &mut self,
        phase: &str,
        batch: &str,
        exit: &str,
        codes: &[String],
        entries: &[String],
    ) {
        let Some(log) = self.log.as_mut() else {
            return;
        };
        let name = if batch.is_empty() {
            phase.to_owned()
        } else {
            format!("{phase} {batch}")
        };
        let written = writeln!(log, "## npm {name}: {exit}{}", findings(codes, entries));
        if let Err(e) = written {
            tracing::warn!(path = %self.job.log_path.display(), "runtime npm log not written: {e}");
            self.log = None;
        }
    }
}

/// `; codes: A, B; entries: x` — empty when there are none.
fn findings(codes: &[String], entries: &[String]) -> String {
    let mut text = String::new();
    if !codes.is_empty() {
        text.push_str(&format!("; codes: {}", codes.join(", ")));
    }
    if !entries.is_empty() {
        text.push_str(&format!("; entries: {}", entries.join(", ")));
    }
    text
}

/// npm's error codes: the `<CODE>` of each line that is exactly `npm error code <CODE>` or `npm ERR! code <CODE>` (a line
/// end's `\r` aside), where `<CODE>` is 1–40 of `A-Z 0-9 _`. Each stream is split into lines on its own, so no line
/// spans two streams. Each code once, in order, at most [`MAX_FINDINGS`].
// ADR-0469: the only part of npm's output this module keeps.
fn npm_error_codes(streams: &[&[u8]]) -> Vec<String> {
    let mut codes: Vec<String> = Vec::new();
    for stream in streams {
        let text = String::from_utf8_lossy(stream);
        for line in text.lines() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let Some(code) = line
                .strip_prefix("npm error code ")
                .or_else(|| line.strip_prefix("npm ERR! code "))
            else {
                continue;
            };
            let well_formed = (1..=40).contains(&code.len())
                && code
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_');
            if well_formed && !codes.iter().any(|c| c == code) && codes.len() < MAX_FINDINGS {
                codes.push(code.to_owned());
            }
        }
    }
    codes
}

/// What was kept of one output stream: its last bytes, and whether earlier ones were dropped.
struct Kept {
    bytes: Vec<u8>,
    cut: bool,
}

impl Kept {
    /// The kept bytes from the first whole line on: after a cut the first line is only the end of one.
    fn whole_lines(&self) -> &[u8] {
        if !self.cut {
            return &self.bytes;
        }
        match self.bytes.iter().position(|&b| b == b'\n') {
            Some(end) => &self.bytes[end + 1..],
            None => &[],
        }
    }
}

/// A thread reading one npm output stream to its end; `done` hears from it once the stream has ended.
struct Reader {
    thread: std::thread::JoinHandle<Kept>,
    done: mpsc::Receiver<()>,
}

/// Starts a thread that reads `source` to its end and keeps its last [`MAX_STREAM_BYTES`].
fn drain(name: &str, mut source: impl Read + Send + 'static) -> io::Result<Reader> {
    let (send, done) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            let kept = read_last(&mut source, MAX_STREAM_BYTES);
            // Nobody listens once the phase has stopped waiting for this stream.
            let _ = send.send(());
            kept
        })?;
    Ok(Reader { thread, done })
}

/// Everything `source` gives up to its end or a read error, keeping only the last `max` bytes.
fn read_last(source: &mut impl Read, max: usize) -> Kept {
    let mut bytes = Vec::new();
    let mut cut = false;
    let mut buf = [0u8; 8 * 1024];
    loop {
        match source.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                bytes.extend_from_slice(&buf[..n]);
                if bytes.len() > 2 * max {
                    bytes.drain(..bytes.len() - max);
                    cut = true;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    if bytes.len() > max {
        bytes.drain(..bytes.len() - max);
        cut = true;
    }
    Kept { bytes, cut }
}

/// Ends the child's whole tree and waits up to [`TREE_END_BOUND`] for the child to be reaped and every member to be gone.
/// A child still unreaped is killed with its tree; after a reaped exit only the rest of the tree is ended (no signal to
/// a group whose leader is gone — see [`TreeRoot::end_after_exit`]).
fn end_tree(tree: &TreeRoot, child: &mut Child) -> Result<(), NpmError> {
    let until = Instant::now() + TREE_END_BOUND;
    // Asked again: std keeps the status of a child it has reaped, so this reaps nothing twice.
    match child.try_wait() {
        Ok(Some(_)) => {
            if let Err(e) = tree.end_after_exit() {
                tracing::debug!(pid = child.id(), "runtime npm tree end: {e}");
            }
        }
        _ => {
            if let Err(e) = tree.kill(child) {
                tracing::debug!(pid = child.id(), "runtime npm tree kill: {e}");
            }
            wait_exit(child, until)?;
        }
    }
    while !tree.members_gone() {
        if Instant::now() >= until {
            tracing::warn!(pid = child.id(), "runtime npm tree still has members");
            return Err(NpmError::TreeLeft);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Polls until the child is reaped; past `until` that is [`NpmError::TreeLeft`].
fn wait_exit(child: &mut Child, until: Instant) -> Result<(), NpmError> {
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) if Instant::now() >= until => {
                tracing::warn!(pid = child.id(), "runtime npm child not reaped");
                return Err(NpmError::TreeLeft);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(io_error("read npm's exit status")(e)),
        }
    }
}

fn exit_text(status: &ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit {code}"),
        None => "ended without an exit code".to_owned(),
    }
}

/// Creates (or empties) the log file, creating its folder; `None` after a warning when that fails.
fn open_log(path: &Path) -> Option<File> {
    let opened = match path.parent() {
        Some(parent) => fs::create_dir_all(parent),
        None => Ok(()),
    }
    .and_then(|()| File::create(path));
    match opened {
        Ok(file) => Some(file),
        Err(e) => {
            tracing::warn!(path = %path.display(), "runtime npm log not opened: {e}");
            None
        }
    }
}

/// The child's environment: the [`CHILD_ENV`] names found in `parent`, nothing else.
// ADR-0469
fn child_env(parent: &[(OsString, OsString)]) -> Vec<(OsString, OsString)> {
    parent
        .iter()
        .filter(|(name, _)| {
            name.to_str()
                .is_some_and(|name| CHILD_ENV.iter().any(|allowed| env_key_eq(allowed, name)))
        })
        .cloned()
        .collect()
}

/// A listener on 127.0.0.1 that npm is given as its registry and that no install should reach: npm runs offline from the
/// seeded cache. It is never served — a pending connection found by [`Tripwire::check`] fails the install.
// ADR-0469
struct Tripwire {
    listener: TcpListener,
    port: u16,
}

impl Tripwire {
    fn bind() -> Result<Tripwire, NpmError> {
        let bound = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).and_then(|listener| {
            listener.set_nonblocking(true)?;
            let port = listener.local_addr()?.port();
            Ok(Tripwire { listener, port })
        });
        bound.map_err(io_error("bind the tripwire registry"))
    }

    fn port(&self) -> u16 {
        self.port
    }

    /// `Err(Network)` once anything has connected; an accept failure other than "none pending" fails closed too.
    fn check(&self) -> Result<(), NpmError> {
        match self.listener.accept() {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(()),
            Ok(_) => Err(NpmError::Network),
            // A client that connected and gave up before the accept still tried the network.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::ConnectionAborted | io::ErrorKind::ConnectionReset
                ) =>
            {
                Err(NpmError::Network)
            }
            Err(e) => Err(io_error("watch the tripwire registry")(e)),
        }
    }
}

/// Splits `files` into runs whose command line — `fixed` characters plus each file's length and 3 more (a space
/// and quotes) — stays within `budget`; every run holds at least one file.
fn batches<P: AsRef<Path>>(files: &[P], fixed: usize, budget: usize) -> Vec<&[P]> {
    let mut runs = Vec::new();
    let mut start = 0;
    let mut len = fixed;
    for (i, file) in files.iter().enumerate() {
        let add = file.as_ref().as_os_str().len() + 3;
        if i > start && len + add > budget {
            runs.push(&files[start..i]);
            start = i;
            len = fixed;
        }
        len += add;
    }
    if start < files.len() {
        runs.push(&files[start..]);
    }
    runs
}

/// The length a command line of these arguments reaches, counting a space and quotes for each (an upper bound: the OS
/// string's byte length is at least its UTF-16 length).
fn command_line_len<'s>(args: impl Iterator<Item = &'s OsStr>) -> usize {
    args.map(|a| a.len() + 3).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batching_splits_a_long_file_list_within_the_budget_and_keeps_the_order() {
        let files: Vec<PathBuf> = (0..400)
            .map(|i| {
                PathBuf::from(format!(
                    "C:/data/runtime/.tmp/npm-0123456789ab/tarballs/{i:04}.tgz"
                ))
            })
            .collect();
        let fixed = 2_000;
        let runs = batches(&files, fixed, COMMAND_LINE_BUDGET);
        assert!(runs.len() > 1, "{} runs", runs.len());
        for run in &runs {
            let len = fixed + run.iter().map(|f| f.as_os_str().len() + 3).sum::<usize>();
            assert!(len <= COMMAND_LINE_BUDGET, "{len}");
        }
        let joined: Vec<&PathBuf> = runs.iter().flat_map(|r| r.iter()).collect();
        assert_eq!(joined, files.iter().collect::<Vec<_>>());
    }

    #[test]
    fn batching_keeps_a_short_list_whole_and_gives_an_oversized_file_its_own_run() {
        let files = [PathBuf::from("a.tgz"), PathBuf::from("b.tgz")];
        assert_eq!(batches(&files, 10, 100), vec![&files[..]]);
        let empty: [PathBuf; 0] = [];
        assert!(batches(&empty, 10, 100).is_empty());
        let long = [PathBuf::from("x".repeat(200)), PathBuf::from("y.tgz")];
        let runs = batches(&long, 10, 100);
        assert_eq!(runs, vec![&long[..1], &long[1..]]);
    }

    #[test]
    fn the_child_env_keeps_only_the_allow_list() {
        let parent: Vec<(OsString, OsString)> = [
            ("Path", "C:/bin"),
            ("SystemRoot", "C:/Windows"),
            ("HOME", "/home/u"),
            ("ENGRAM_TOKEN", "secret"),
            ("NODE_OPTIONS", "--require x"),
            ("npm_config_registry", "http://evil/"),
            ("HTTPS_PROXY", "http://proxy"),
            ("http_proxy", "http://proxy"),
            ("NODE_EXTRA_CA_CERTS", "ca.pem"),
            ("GIT_SSH_COMMAND", "x"),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
        let names: Vec<String> = child_env(&parent)
            .into_iter()
            .map(|(k, _)| k.to_string_lossy().into_owned())
            .collect();
        let path_kept = cfg!(windows);
        let mut want = vec!["SystemRoot", "HOME"];
        if path_kept {
            want.insert(0, "Path");
        }
        assert_eq!(names, want);
    }

    #[test]
    fn a_rename_retry_stops_at_a_cancel_and_never_tries_after_it() {
        let busy = || io::Error::from(io::ErrorKind::PermissionDenied);
        let retry = Retry {
            retries: 20,
            pause: Duration::from_secs(3600),
        };
        let cancel = Cancel::new();
        let mut attempts = 0;
        let outcome = rename_with_retry(retry, &cancel, || {
            attempts += 1;
            // A cancel while the attempt runs: the one-hour pause after it must wake at once.
            cancel.cancel();
            Err(busy())
        });
        assert!(matches!(outcome, Err(NpmError::Cancelled)), "{outcome:?}");
        assert_eq!(attempts, 1);

        let mut attempts = 0;
        let outcome = rename_with_retry(retry, &cancel, || {
            attempts += 1;
            Ok(())
        });
        assert!(matches!(outcome, Err(NpmError::Cancelled)));
        assert_eq!(attempts, 0, "nothing is published after a cancel");

        let mut attempts = 0;
        let outcome = rename_with_retry(
            Retry {
                retries: 2,
                pause: Duration::ZERO,
            },
            &Cancel::new(),
            || {
                attempts += 1;
                Err(busy())
            },
        );
        assert!(matches!(outcome, Err(NpmError::Io { .. })), "{outcome:?}");
        assert_eq!(attempts, 3, "the first try and two retries");
    }

    #[test]
    fn only_well_formed_npm_error_code_lines_are_kept() {
        let output = concat!(
            "npm error code ENOTCACHED\r\n",
            "npm error request to http://h/SECRET failed\n",
            "npm ERR! code E401\n",
            "npm error code ENOTCACHED\n",
            "npm error code lower\n",
            "npm error code TOKEN with spaces\n",
            "  npm error code EINDENTED\n",
            "prefix npm error code EPREFIX\n",
        )
        .as_bytes();
        assert_eq!(npm_error_codes(&[output]), ["ENOTCACHED", "E401"]);
        let long = format!("npm error code {}", "A".repeat(41));
        assert!(npm_error_codes(&[long.as_bytes()]).is_empty());
    }

    #[test]
    fn a_cut_streams_partial_first_line_yields_no_code() {
        // The cut lands inside `xnpm error code EPART`: what is left of that line reads as a code line.
        let tail = b"npm error code EPART\nnpm error code EWHOLE\n";
        let mut source: &[u8] = b"xnpm error code EPART\nnpm error code EWHOLE\n";
        let kept = read_last(&mut source, tail.len());
        assert!(kept.cut);
        assert_eq!(kept.bytes, tail);
        assert_eq!(npm_error_codes(&[kept.whole_lines()]), ["EWHOLE"]);
        // A cut stream with no line end in what is left holds no whole line.
        let mut source: &[u8] = b"xnpm error code EPART";
        let kept = read_last(&mut source, 20);
        assert!(kept.cut);
        assert!(kept.whole_lines().is_empty());
        // An uncut stream is whole from its first byte.
        let mut source: &[u8] = b"npm error code EFIRST";
        assert_eq!(
            npm_error_codes(&[read_last(&mut source, 100).whole_lines()]),
            ["EFIRST"]
        );
    }

    #[test]
    fn a_stdout_line_without_its_end_and_the_stderr_after_it_make_no_code() {
        let stdout: &[u8] = b"npm error code ";
        let stderr: &[u8] = b"ENOTCACHED\n";
        assert!(npm_error_codes(&[stdout, stderr]).is_empty());
    }

    #[test]
    fn a_stream_keeps_only_its_last_bytes() {
        let mut source: &[u8] = &[b'a'; 50_000];
        let mut tail = source.to_vec();
        tail.extend_from_slice(b"npm error code ELAST\n");
        let mut whole: &[u8] = &tail;
        let kept = read_last(&mut whole, 1_000);
        assert_eq!(kept.bytes.len(), 1_000);
        assert!(kept.cut);
        assert!(kept.bytes.ends_with(b"npm error code ELAST\n"));
        let all = read_last(&mut source, 100_000);
        assert_eq!(all.bytes.len(), 50_000);
        assert!(!all.cut);
    }
}

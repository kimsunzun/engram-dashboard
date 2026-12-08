//! The runtime store against the real hosts (ADR-0469): the production pipeline — [`RuntimeStore::new`] with the production
//! downloader ([`HttpFetcher::new`]: the OS trust store through the platform verifier, rustls with ring) and the offline npm
//! install ([`NpmInstaller`]) — downloads the Node.js the repo root's `runtime.lock.toml` pins from nodejs.org and installs
//! the built-in plugin's adapters (`plugins/builtin-agent-harnesses/runtime.lock.toml` and each `runtime/<key>/` npm
//! pair) from registry.npmjs.org. The data folder is padded to at least [`MIN_DATA_ROOT_CHARS`] characters, so staging, the
//! per-install tarball folder and npm cache, `npm ci --offline`, the rename into place and the launch all run under a deep
//! root, with store paths past 260 characters. The test prints Windows' `LongPathsEnabled`: a pass with it on proves those
//! deep-root mechanics only, not that Node.js and npm work within the 260-character limit; a run with it off needs an
//! administrator to change the setting and is left to the user.
//!
//! Each adapter's entry is then launched with the store's Node.js, from [`RuntimeStore::adapter_launch`] as ACP chat will,
//! and must answer an ACP `initialize` request over stdio with one reply line; the process tree is cut afterwards.
//! codex-acp starts Codex's app server to answer it, and the store installs no Codex binary of its own, so that launch
//! needs the user's `codex` on PATH (run with a temporary `CODEX_HOME`). claude-agent-acp answers it without starting the
//! Claude CLI, so this lane does not cover the Claude SDK's platform binary the store leaves out (an optional package) or
//! a launch through the user's CLI (`CLAUDE_CODE_EXECUTABLE`).
//!
//! ★Every test is `#[ignore]`★ — it needs the network (the proxy comes from the environment, as the daemon reads it) and
//!   about 120 MB of downloads into a temporary folder. At the end it tries to remove that folder; when that fails it prints
//!   what is left and the processes holding it, without a retry. Never part of normal runs or CI.
//!
//! Run: `cargo test -p engram-dashboard-agent --test runtime_real_hosts -- --ignored --nocapture`
//!   (`--nocapture` shows the path lengths, each entry's state changes with their times and the launch replies).
// ADR-0469
// ADR-0472

mod support {
    pub mod process_tree;
    pub mod store_snapshot;
}

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_agent::runtime::demand::{DemandLock, RuntimeDemand};
use engram_dashboard_agent::runtime::fetch::{HttpFetcher, ProxySettings};
use engram_dashboard_agent::runtime::layout::{LockHash, StoreLayout};
use engram_dashboard_agent::runtime::lock::{validate_npm_pair, HostLock, PluginLock};
use engram_dashboard_agent::runtime::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};
use engram_dashboard_agent::runtime::store::{NpmInstaller, RuntimeStore, StoreConfig};
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_base::time::{Clock, SystemClock};
use engram_dashboard_platform::file_holders::holders_of;
use serde_json::{json, Value};
use support::process_tree::{end_tree, spawn_tree};
use support::store_snapshot::adapter_state;

/// The shortest data folder the test runs in, in characters.
const MIN_DATA_ROOT_CHARS: usize = 120;

/// How long Node.js and both adapters may take to become usable: a hang guard sized for a slow network.
const INSTALL_GUARD: Duration = Duration::from_secs(15 * 60);

/// How long an adapter may take to answer `initialize`: a hang guard.
const REPLY_GUARD: Duration = Duration::from_secs(60);

/// How long the store's threads may take to end after a cancel: a hang guard.
const STOP_GUARD: Duration = Duration::from_secs(60);

/// The ACP protocol version the `initialize` request offers.
const ACP_PROTOCOL_VERSION: u64 = 1;

fn repo_root() -> PathBuf {
    dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .expect("the repository root")
}

fn builtin_plugin_dir() -> PathBuf {
    repo_root().join("plugins").join("builtin-agent-harnesses")
}

/// A temporary folder removed on drop; its data folder is padded to [`MIN_DATA_ROOT_CHARS`].
struct DeepScratch {
    top: PathBuf,
    data: PathBuf,
}

impl DeepScratch {
    fn new() -> DeepScratch {
        let top = std::env::temp_dir().join(format!("engram-real-hosts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(&top).expect("scratch folder");
        // The store resolves its root to the final path; the length that counts is that one's.
        let top = dunce::canonicalize(&top).expect("scratch folder path");
        let mut data = top.clone();
        while chars(&data.join("data")) < MIN_DATA_ROOT_CHARS {
            data.push("deep-path-padding");
        }
        data.push("data");
        std::fs::create_dir_all(&data).expect("deep data folder");
        DeepScratch { top, data }
    }
}

impl Drop for DeepScratch {
    // ADR-0038: a failed removal is reported with what is left and who holds it, never retried or waited out.
    fn drop(&mut self) {
        if let Err(e) = std::fs::remove_dir_all(&self.top) {
            eprintln!("left {}: {e}", self.top.display());
            let mut refused = Vec::new();
            refused_files(&self.top, &mut refused);
            if refused.is_empty() {
                eprintln!("  no file under it refused removal on the walk that looked for holders");
            }
            for (path, e) in refused {
                let holders = match holders_of(&path) {
                    Ok(holders) => {
                        format!("{:?}", holders.iter().map(|h| h.pid).collect::<Vec<_>>())
                    }
                    Err(e) => format!("not read ({e})"),
                };
                eprintln!("  {}: {e}; holder pids: {holders}", path.display());
            }
        }
    }
}

/// How many refused files [`refused_files`] reports.
const MAX_REFUSED: usize = 5;

/// Removes the files under `dir` and collects the first [`MAX_REFUSED`] that refuse, with the error.
fn refused_files(dir: &Path, refused: &mut Vec<(PathBuf, std::io::Error)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if refused.len() >= MAX_REFUSED {
            return;
        }
        let path = entry.path();
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
            refused_files(&path, refused);
        } else if let Err(e) = std::fs::remove_file(&path) {
            refused.push((path, e));
        }
    }
}

/// Ends the store's threads before the scratch folder (declared before this) is removed, on every path — a failed wait
/// included, where the worker or an npm child may still write there.
struct StopOnDrop<'a>(&'a RuntimeStore);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.cancel();
        if !self.0.wait_exit(STOP_GUARD) {
            let message = format!("the store's threads outlived the cancel for {STOP_GUARD:?}");
            if std::thread::panicking() {
                eprintln!("{message}");
            } else {
                panic!("{message}");
            }
        }
    }
}

/// Windows' `LongPathsEnabled` as `reg query` prints it (`0x1` = on), "absent (= off)" when the value is not set, "not read
/// (...)" when `reg` cannot start or fails (every system but Windows).
fn long_paths_enabled() -> String {
    // The whole key, not `/v`: `reg` exits 1 both for an absent value and for a failure, and its message is localized; the
    //   key always exists, so a listing without the value is the absent case, which Windows treats as off.
    let out = Command::new("reg")
        .args(["query", r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem"])
        .output();
    match out {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|line| line.trim().strip_prefix("LongPathsEnabled "))
            .map(|rest| {
                rest.split_whitespace()
                    .last()
                    .unwrap_or("unreadable")
                    .to_owned()
            })
            .unwrap_or_else(|| "absent (= off)".to_owned()),
        Ok(out) => format!("not read (reg exit {:?})", out.status.code()),
        Err(e) => format!("not read ({e})"),
    }
}

fn chars(path: &Path) -> usize {
    path.to_string_lossy().chars().count()
}

/// The longest path under `dir`, in characters.
fn longest_path(dir: &Path) -> (usize, PathBuf) {
    let mut longest = (chars(dir), dir.to_owned());
    let mut pending = vec![dir.to_owned()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).expect("read a store folder") {
            let path = entry.expect("a store folder entry").path();
            if chars(&path) > longest.0 {
                longest = (chars(&path), path.clone());
            }
            if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) {
                pending.push(path);
            }
        }
    }
    longest
}

/// One demand per adapter of the built-in plugin's lock, built as the plugin host builds it: the lock parsed, the npm
/// pair validated against the lock's registry, the folder named after the lockfile's hash.
fn builtin_demands() -> Vec<RuntimeDemand> {
    let plugin_dir = builtin_plugin_dir();
    let manifest: toml::Table = std::fs::read_to_string(plugin_dir.join("plugin.toml"))
        .expect("read plugin.toml")
        .parse()
        .expect("plugin.toml is TOML");
    let plugin_id = manifest["id"].as_str().expect("plugin.toml id");
    let lock = PluginLock::parse(
        &std::fs::read_to_string(plugin_dir.join("runtime.lock.toml"))
            .expect("read the plugin lock"),
    )
    .expect("the plugin lock is valid");
    lock.adapters
        .iter()
        .map(|(name, adapter)| {
            let dir = plugin_dir.join(&adapter.dir);
            let package_json = std::fs::read(dir.join("package.json")).expect("package.json");
            let package_lock =
                std::fs::read(dir.join("package-lock.json")).expect("package-lock.json");
            if let Err(refusal) = validate_npm_pair(&package_json, &package_lock, &lock.registry) {
                panic!("{name}: npm pair refused: {refusal}");
            }
            RuntimeDemand {
                key: RuntimeKey::new(plugin_id, name).expect("an adapter key"),
                plugin_dir: plugin_dir.clone(),
                lock: DemandLock::Locked {
                    registry: lock.registry.clone(),
                    adapter: adapter.clone(),
                    lock_hash: LockHash::of(&package_lock),
                },
            }
        })
        .collect()
}

/// Every entry usable, or one of them stopped short of it for this run.
fn settled(snapshot: &RuntimeSnapshot, keys: &[RuntimeKey]) -> bool {
    let terminal = |state: &EntryState| {
        state.usable()
            || matches!(
                state,
                EntryState::Failed { .. } | EntryState::Unavailable { .. }
            )
    };
    let states: Vec<Option<EntryState>> = keys.iter().map(|k| adapter_state(snapshot, k)).collect();
    let all_usable = snapshot.node.usable()
        && states
            .iter()
            .all(|s| s.as_ref().is_some_and(EntryState::usable));
    let any_stopped = terminal(&snapshot.node) && !snapshot.node.usable()
        || states.iter().flatten().any(|s| terminal(s) && !s.usable());
    all_usable || any_stopped
}

/// The variant name of a state — what the progress lines print, without the byte counts.
fn kind(state: &EntryState) -> &'static str {
    match state {
        EntryState::Unavailable { .. } => "Unavailable",
        EntryState::Queued => "Queued",
        EntryState::Downloading { .. } => "Downloading",
        EntryState::Verifying => "Verifying",
        EntryState::Unpacking => "Unpacking",
        EntryState::Installing => "Installing",
        EntryState::Ready { .. } => "Ready",
        EntryState::Override { .. } => "Override",
        EntryState::Failed { .. } => "Failed",
    }
}

/// Prints each entry's state changes with the time since `start`.
fn print_progress(store: &RuntimeStore, start: Instant) {
    let seen: Mutex<BTreeMap<String, &'static str>> = Mutex::new(BTreeMap::new());
    assert!(store.on_change(move |snapshot| {
        let mut seen = seen.lock().unwrap();
        let entries = std::iter::once(("node".to_owned(), &snapshot.node)).chain(
            snapshot
                .adapters
                .iter()
                .map(|(key, state)| (key.adapter().to_owned(), state)),
        );
        for (name, state) in entries {
            if seen.get(&name) != Some(&kind(state)) {
                seen.insert(name.clone(), kind(state));
                println!(
                    "[{:>7.1}s] {name}: {}",
                    start.elapsed().as_secs_f64(),
                    kind(state)
                );
            }
        }
    }));
}

/// The npm install logs the store wrote under `logs`, for a failure message.
fn install_logs(logs: &Path) -> String {
    let Ok(entries) = std::fs::read_dir(logs) else {
        return format!("no {}", logs.display());
    };
    entries
        .flatten()
        .map(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap_or_else(|e| e.to_string());
            format!("--- {}\n{text}", e.file_name().to_string_lossy())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What a launch adds to the environment of `adapter`. codex-acp runs the bundled `@openai/codex` unless `CODEX_PATH`
/// names a Codex executable, and the store leaves out that package's platform binary (the plugin lock's `omit_optional`):
/// the launch names the user's own `codex`, which the adapter looks up on PATH, and a `CODEX_HOME` under `data`, so the
/// user's `~/.codex` is not touched.
fn launch_env(adapter: &str, data: &Path) -> Vec<(&'static str, OsString)> {
    match adapter {
        "codex-acp" => {
            let home = data.join("codex-home");
            std::fs::create_dir_all(&home).expect("CODEX_HOME folder");
            vec![
                ("CODEX_PATH", OsString::from("codex")),
                ("CODEX_HOME", home.into_os_string()),
            ]
        }
        _ => Vec::new(),
    }
}

/// Launches `script` with `node` and `env` as the root of a process tree in `cwd`, sends one ACP `initialize` line and returns the
/// first line it answers on stdout; the tree is cut before this returns. A missing or late reply panics with the
/// process's stderr.
fn initialize_reply(
    node: &Path,
    script: &Path,
    cwd: &Path,
    env: &[(&str, OsString)],
    what: &str,
) -> Value {
    let mut command = Command::new(node);
    command
        .arg(script)
        .current_dir(cwd)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, tree) = spawn_tree(&mut command, what);
    let stdout = child.stdout.take().expect("stdout pipe");
    let mut stderr = child.stderr.take().expect("stderr pipe");
    let (line_tx, line_rx) = mpsc::channel();
    // Both readers end at EOF once the tree is cut.
    let reader = std::thread::spawn(move || {
        let mut line = String::new();
        let read = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = line_tx.send(read);
    });
    let err_reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stderr.read_to_end(&mut text);
        String::from_utf8_lossy(&text).into_owned()
    });
    let request = json!({
        "jsonrpc": "2.0",
        "id": 0,
        "method": "initialize",
        "params": {
            "protocolVersion": ACP_PROTOCOL_VERSION,
            "clientCapabilities": {
                "fs": { "readTextFile": false, "writeTextFile": false },
                "terminal": false,
            },
        },
    });
    let mut stdin = child.stdin.take().expect("stdin pipe");
    let sent = writeln!(stdin, "{request}").and_then(|()| stdin.flush());
    let reply = line_rx.recv_timeout(REPLY_GUARD);
    end_tree(&tree, &mut child, what);
    drop(stdin);
    let _ = reader.join();
    let stderr = err_reader.join().unwrap_or_default();
    if let Err(e) = sent {
        panic!("{what}: send initialize: {e}\nstderr:\n{stderr}");
    }
    let line = match reply {
        Ok(Ok(line)) if !line.trim().is_empty() => line,
        Ok(Ok(_)) => panic!("{what}: stdout closed with no reply\nstderr:\n{stderr}"),
        Ok(Err(e)) => panic!("{what}: read stdout: {e}\nstderr:\n{stderr}"),
        Err(_) => panic!("{what}: no reply in {REPLY_GUARD:?}\nstderr:\n{stderr}"),
    };
    serde_json::from_str(line.trim())
        .unwrap_or_else(|e| panic!("{what}: reply is not JSON ({e}): {line}\nstderr:\n{stderr}"))
}

#[test]
#[ignore = "network — nodejs.org and registry.npmjs.org, about 120 MB"]
fn real_hosts_install_node_and_the_builtin_adapters_at_a_deep_path_and_each_adapter_answers_initialize(
) {
    let scratch = DeepScratch::new();
    let root = scratch.data.join("runtime");
    let logs = scratch.data.join("logs");
    let long_paths = long_paths_enabled();
    println!(
        "data folder: {} characters (LongPathsEnabled: {long_paths}): {}",
        chars(&scratch.data),
        scratch.data.display()
    );
    assert!(chars(&scratch.data) >= MIN_DATA_ROOT_CHARS);

    let host_lock_path = repo_root().join("runtime.lock.toml");
    let host_lock = HostLock::parse(&std::fs::read_to_string(&host_lock_path).expect("host lock"))
        .expect("the host lock is valid");
    let demands = builtin_demands();
    let keys: Vec<RuntimeKey> = demands.iter().map(|d| d.key.clone()).collect();
    assert!(
        !keys.is_empty(),
        "the built-in plugin's lock names adapters"
    );

    // The daemon's wiring with no proxy in runtime.toml: the environment's proxy, the production client.
    let proxy = ProxySettings::effective(&ProxySettings::default(), &ProxySettings::from_env());
    let fetcher = HttpFetcher::new(&proxy).expect("the production downloader");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let store = RuntimeStore::new(StoreConfig {
        root: root.clone(),
        host_lock: Some(host_lock_path),
        log_dir: logs.clone(),
        override_dir: None,
        prefetch: true,
        fetcher: Arc::new(fetcher.clone()),
        installer: Arc::new(NpmInstaller::new(fetcher)),
        clock,
        parent_env: std::env::vars_os().collect::<Vec<(OsString, OsString)>>(),
    })
    .expect("store");
    let _stop = StopOnDrop(&store);
    let start = Instant::now();
    print_progress(&store, start);
    store.ensure(&demands);

    let done = wait_until(INSTALL_GUARD, || settled(&store.snapshot(), &keys));
    let snapshot = store.snapshot();
    let all_usable = snapshot.node.usable()
        && keys
            .iter()
            .all(|k| adapter_state(&snapshot, k).is_some_and(|s| s.usable()));
    assert!(
        done && all_usable,
        "after {:.1}s: {snapshot:#?}\n{}",
        start.elapsed().as_secs_f64(),
        install_logs(&logs)
    );
    println!("usable after {:.1}s", start.elapsed().as_secs_f64());

    let layout = StoreLayout::new(&root);
    assert_eq!(
        snapshot.node,
        EntryState::Ready {
            path: layout.node_dir(&host_lock.version)
        }
    );
    for demand in &demands {
        let DemandLock::Locked { lock_hash, .. } = &demand.lock else {
            unreachable!("built locked above");
        };
        assert_eq!(
            adapter_state(&snapshot, &demand.key),
            Some(EntryState::Ready {
                path: layout.adapter_dir(&demand.key, lock_hash)
            })
        );
    }
    let (longest, path) = longest_path(&root);
    println!(
        "longest store path: {longest} characters (LongPathsEnabled: {long_paths}): {}",
        path.display()
    );

    for key in &keys {
        let launch = store
            .adapter_launch(key)
            .unwrap_or_else(|state| panic!("{}: not launchable: {state:?}", key.adapter()));
        println!(
            "{}: {} {} ({} characters)",
            key.adapter(),
            launch.node.display(),
            launch.script.display(),
            chars(&launch.script)
        );
        let reply = initialize_reply(
            &launch.node,
            &launch.script,
            &scratch.data,
            &launch_env(key.adapter(), &scratch.data),
            key.adapter(),
        );
        println!("{}: initialize reply: {reply}", key.adapter());
        assert_eq!(reply["id"], 0, "{}: {reply}", key.adapter());
        assert!(
            reply["result"]["protocolVersion"].is_u64(),
            "{}: {reply}",
            key.adapter()
        );
    }
}

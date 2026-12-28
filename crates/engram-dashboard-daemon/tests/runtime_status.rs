//! The runtime store as the daemon wires it (ADR-0469, S52.4 chunk 6): [`runtime_wiring::RuntimeBoot`] over a clean data folder and a
//! local HTTP server — a Node.js archive built here from the runner's Node.js (on PATH, or the one `ENGRAM_TEST_NODE` names) and
//! a test plugin whose lock resolves a tiny package on the same server, demanded through `demands_override` (the daemon's own
//! scan never demands a test plugin). The built-in adapters' full install is the real-host lane's, not this file's.
//!
//! The last tests run the real daemon exe (`CARGO_BIN_EXE_…`, built with `runtime-fixtures` by this crate's
//! self-dev-dependency) through the test environment variables. Real time appears only as hang guards and as the stop bound
//! the stop test measures.
// ADR-0469

#[cfg(feature = "test-harness")]
#[path = "../../engram-dashboard-agent/tests/support/fake_acp.rs"]
mod fake_acp;

use std::io::{BufRead, BufReader, Cursor, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use engram_dashboard_agent::commands::runtime_status_ok;
use engram_dashboard_agent::runtime::demand::{DemandLock, DemandSource, RuntimeDemand};
use engram_dashboard_agent::runtime::fetch::ProxySettings;
use engram_dashboard_agent::runtime::layout::LockHash;
use engram_dashboard_agent::runtime::lock::PluginLock;
use engram_dashboard_agent::runtime::port::AdapterRuntime;
use engram_dashboard_agent::runtime::snapshot::EntryState;
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;
use engram_dashboard_agent::runtime::store::{NO_LOCK, PREFETCH_OFF};
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_daemon::conn_port::FrameFanout;
use engram_dashboard_daemon::data_dir::DataLayout;
use engram_dashboard_daemon::runtime_wiring::{
    start_runtime, DaemonRuntime, RuntimeBoot, RuntimeHandle, RuntimeNeeds, RuntimePaths,
    BUNDLE_DIR, FIXTURE_MARKER, HOST_LOCK_FILE, NOT_STARTED, PREFETCH_ENV, RUNTIME_TOML,
    STORE_OVERLAPS_BUNDLE, TEST_LOCK_ENV,
};
use engram_dashboard_platform::os::runtime_platform_key;
use engram_dashboard_protocol::{AgentEvent, RuntimeEntry, RuntimeSnapshot, RuntimeState};
use serde_json::json;
use sha2::{Digest, Sha256, Sha512};

/// A hang guard for what a test waits on; never a pass condition by itself.
const HANG_GUARD: Duration = Duration::from_secs(120);

const VERSION: &str = "1.2.3";
const NPM_CLI: &str = "lib/node_modules/npm/bin/npm-cli.js";
/// Never contacted: [`RuntimeBoot::base_url_override`] replaces it.
const UNUSED_BASE: &str = "http://127.0.0.1:9/";

fn node_path() -> String {
    format!("bin/node{}", std::env::consts::EXE_SUFFIX)
}

fn host_key() -> &'static str {
    runtime_platform_key().expect("a pinned platform")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key(adapter: &str) -> RuntimeKey {
    RuntimeKey::new("test-plugin", adapter).unwrap()
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "engram-runtime-wiring-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch folder");
        Scratch(dunce::canonicalize(&dir).expect("scratch folder path"))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ── a local HTTP server ──────────────────────────────────────────────────────────────────────────

enum Reply {
    Ok(Arc<Vec<u8>>),
    Status(u16),
    /// Announces a large body, sends a few bytes, then nothing until the server is dropped.
    Stall,
}

/// A plain HTTP/1.1 server on 127.0.0.1 that counts every request it reads.
struct Server {
    port: u16,
    requests: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
}

impl Server {
    fn start(route: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(AtomicUsize::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let route = Arc::new(route);
        {
            let (requests, stop) = (requests.clone(), stop.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        return;
                    }
                    let Ok(stream) = stream else { continue };
                    let (route, requests, stop) = (route.clone(), requests.clone(), stop.clone());
                    std::thread::spawn(move || serve(stream, &*route, &requests, &stop));
                }
            });
        }
        Server {
            port,
            requests,
            stop,
        }
    }

    fn base(&self) -> String {
        format!("http://127.0.0.1:{}/", self.port)
    }

    fn origin(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop so it sees the stop.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn serve(
    stream: TcpStream,
    route: &dyn Fn(&str) -> Reply,
    requests: &AtomicUsize,
    stop: &AtomicBool,
) {
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" {
            break;
        }
    }
    if stop.load(Ordering::SeqCst) {
        return;
    }
    requests.fetch_add(1, Ordering::SeqCst);
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut stream = stream;
    match route(&path) {
        Reply::Ok(body) => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
        Reply::Status(code) => {
            let _ = write!(
                stream,
                "HTTP/1.1 {code} Nope\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
        }
        Reply::Stall => {
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 50000000\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(&[0u8; 1024]);
            let _ = stream.flush();
            while !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let _ = stream.flush();
}

// ── the pinned files ─────────────────────────────────────────────────────────────────────────────

fn archive_name() -> String {
    let key = host_key();
    let ending = if key.starts_with("win-") {
        "zip"
    } else {
        "tar.gz"
    };
    format!("node-v{VERSION}-{key}.{ending}")
}

fn archive_url_path() -> String {
    format!("/v{VERSION}/{}", archive_name())
}

/// A host lock pinning `archive` for this host.
fn lock_text(base: &str, archive: &[u8]) -> String {
    format!(
        "[node]\nversion = \"{VERSION}\"\nbase_url = \"{base}\"\n\n[node.artifacts.{key}]\nfile = \"{file}\"\nsha256 = \"{sha}\"\nnode = \"{node}\"\nnpm_cli = \"{NPM_CLI}\"\n",
        key = host_key(),
        file = archive_name(),
        sha = hex(&Sha256::digest(archive)),
        node = node_path(),
    )
}

/// The runner's Node.js and the npm beside it.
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

/// The files under one top folder: a zip for `win-*` keys, a tar.gz otherwise (the host lock's rule).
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
        let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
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

/// The runner's Node.js and npm in the layout the lock pins.
fn runner_archive() -> Vec<u8> {
    let (node, npm) = runner_node();
    let mut files = vec![(node_path(), std::fs::read(&node).unwrap())];
    files_under(&npm, "lib/node_modules/npm", &mut files);
    archive_of(&files)
}

/// A tiny package (`dist/index.js`) as a registry tarball.
fn adapter_tgz() -> Vec<u8> {
    let mut builder = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::default(),
    ));
    for (path, body) in [
        (
            "package/package.json",
            r#"{"name":"adapter","version":"1.0.0"}"#,
        ),
        ("package/dist/index.js", "console.log('adapter');\n"),
    ] {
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

const ADAPTER_TGZ_PATH: &str = "/adapter/-/adapter-1.0.0.tgz";

/// A test plugin folder whose adapter `a` resolves the tiny package on the registry at `base`, as a demand.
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

// ── the pushes ───────────────────────────────────────────────────────────────────────────────────

/// Two connections over one fanout: `a` gets every push, `b` loses the first push whose Node entry and adapter `a` are
/// both terminal — as a connection whose queue was full at that moment.
#[derive(Default)]
struct TwoConnections {
    a: Mutex<Vec<RuntimeSnapshot>>,
    b: Mutex<Vec<RuntimeSnapshot>>,
    dropped_for_b: Mutex<Option<u64>>,
}

impl FrameFanout for TwoConnections {
    fn broadcast_text(&self, text: String) {
        let event: AgentEvent = serde_json::from_str(&text).expect("an event");
        let AgentEvent::RuntimeChanged { snapshot } = event else {
            panic!("only runtime pushes here: {text}");
        };
        let adapter_terminal = snapshot
            .adapters
            .iter()
            .any(|row| row.adapter == "a" && terminal(&row.entry));
        // Decided before `a` records the push, so a test that sees the push on `a` also sees the drop.
        let for_b = {
            let mut dropped = self.dropped_for_b.lock().unwrap();
            if dropped.is_none() && terminal(&snapshot.node) && adapter_terminal {
                *dropped = Some(snapshot.revision);
                false
            } else {
                true
            }
        };
        if for_b {
            self.b.lock().unwrap().push(snapshot.clone());
        }
        self.a.lock().unwrap().push(snapshot);
    }
}

impl TwoConnections {
    fn last_a(&self) -> Option<RuntimeSnapshot> {
        self.a.lock().unwrap().last().cloned()
    }
}

fn terminal(entry: &RuntimeEntry) -> bool {
    matches!(
        entry.state,
        RuntimeState::Ready
            | RuntimeState::Override
            | RuntimeState::Failed
            | RuntimeState::Unavailable
    )
}

fn wire_status(handle: &RuntimeHandle) -> serde_json::Value {
    serde_json::to_value(runtime_status_ok(&handle.status_port().runtime_snapshot())).unwrap()
}

fn adapter_state(snapshot: &serde_json::Value, adapter: &str) -> String {
    snapshot["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["adapter"] == adapter)
        .map(|row| row["entry"]["state"].as_str().unwrap().to_owned())
        .unwrap_or_default()
}

/// Waits until `runtime.status` has both entries out of progress, and returns it.
fn wait_settled(handle: &RuntimeHandle, what: &str) -> serde_json::Value {
    let settled = |status: &serde_json::Value| {
        let done = |state: &str| ["Ready", "Override", "Failed", "Unavailable"].contains(&state);
        done(status["node"]["state"].as_str().unwrap()) && done(&adapter_state(status, "a"))
    };
    assert!(
        wait_until(HANG_GUARD, || settled(&wire_status(handle))),
        "{what}: {}",
        wire_status(handle)
    );
    wire_status(handle)
}

fn stop(handle: &RuntimeHandle) {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(handle.stop());
    if let Some(store) = handle.store() {
        assert!(store.wait_exit(HANG_GUARD), "the store's threads ended");
    }
}

/// A boot over `lock` with the server's base and the test plugin's demand, deaf to the runner's proxy variables.
fn fixture_boot(lock: &Path, base: &str, demand: &RuntimeDemand) -> RuntimeBoot {
    RuntimeBoot {
        host_lock: Some(lock.to_owned()),
        prefetch: true,
        base_url_override: Some(url::Url::parse(base).unwrap()),
        demands_override: Some(vec![demand.clone()]),
        ignore_env_proxy: true,
        ..RuntimeBoot::off()
    }
}

/// The whole path on one pair of pinned files (building the Node.js archive is the slow part): a clean data folder reaches
/// Node and adapter `Ready` with no command and the pushes' revisions only grow (how often a download count is pushed is
/// the agent crate's `runtime_store` test, on a fake clock); a restart over the complete store is `Ready` without a request (and its GC kept the overridden demand's folder); a
/// fresh data folder whose `runtime.toml` names a copy of that store takes both from the copy.
#[test]
fn a_clean_data_folder_installs_node_and_an_adapter_then_restarts_and_overrides_without_the_network(
) {
    let scratch = Scratch::new("e2e");
    let archive = Arc::new(runner_archive());
    let tgz = Arc::new(adapter_tgz());
    let server = {
        let (archive, tgz) = (archive.clone(), tgz.clone());
        let node = archive_url_path();
        Server::start(move |path| {
            if path == node {
                Reply::Ok(archive.clone())
            } else if path == ADAPTER_TGZ_PATH {
                Reply::Ok(tgz.clone())
            } else {
                Reply::Status(404)
            }
        })
    };
    let lock = scratch.path("runtime.lock.toml");
    std::fs::write(&lock, lock_text(UNUSED_BASE, &archive)).unwrap();
    let demand = registry_demand(&scratch.path("plugin"), &server.base(), &tgz);
    let data = DataLayout::new(scratch.path("data"));

    // 1. A clean data folder.
    let pushes = Arc::new(TwoConnections::default());
    let port = DaemonRuntime::new();
    assert_eq!(
        port.launch(&key("a")),
        Err(EntryState::Unavailable {
            reason: "the runtime store is not started yet".to_owned()
        }),
        "the manager's port before the store starts"
    );
    let noticed: Arc<Mutex<Vec<u64>>> = Arc::default();
    port.subscribe(Box::new({
        let noticed = noticed.clone();
        move |snapshot| noticed.lock().unwrap().push(snapshot.revision)
    }));
    let handle = start_runtime(
        RuntimePaths::of(&data),
        fixture_boot(&lock, &server.base(), &demand),
        &port,
        pushes.clone(),
    );
    handle.prefetch(RuntimeNeeds::default());
    let status = wait_settled(&handle, "first install");
    assert_eq!(status["node"]["state"], "Ready", "{status}");
    assert_eq!(adapter_state(&status, "a"), "Ready", "{status}");
    // ADR-0475: the manager's port reads the same store, and its subscribers share the store's one listener with the
    //   connections' push.
    let launch = port.launch(&key("a")).expect("a usable adapter");
    assert!(
        launch.node.is_file() && launch.script.is_file(),
        "{launch:?}"
    );
    let settled = status["revision"].as_u64().unwrap();
    assert!(
        wait_until(HANG_GUARD, || noticed.lock().unwrap().contains(&settled)),
        "a subscriber of the port is told the settled snapshot"
    );
    assert_eq!(port.dead(), None, "the store runs");
    assert!(
        server.requests() >= 2,
        "Node.js and the tarball were fetched"
    );
    let revision = status["revision"].as_u64().unwrap();
    assert!(
        wait_until(HANG_GUARD, || pushes
            .last_a()
            .is_some_and(|s| s.revision == revision)),
        "the last push carries the settled snapshot"
    );
    let seen = pushes.a.lock().unwrap().clone();
    // A push repeats a revision only as the settle push, which re-sends the same snapshot.
    for pair in seen.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        assert!(
            after.revision > before.revision || after == before,
            "revisions only grow: {} then {}",
            before.revision,
            after.revision
        );
    }
    assert!(
        seen.len() < revision as usize,
        "pushes carry the latest snapshot, not every change: {} pushes for {revision} revisions",
        seen.len()
    );
    stop(&handle);

    // 2. A restart over the complete store: no request, and the GC kept the demanded folder.
    let before = server.requests();
    let handle = start_runtime(
        RuntimePaths::of(&data),
        fixture_boot(&lock, &server.base(), &demand),
        &DaemonRuntime::new(),
        Arc::new(TwoConnections::default()),
    );
    handle.prefetch(RuntimeNeeds::default());
    let status = wait_settled(&handle, "restart");
    assert_eq!(status["node"]["state"], "Ready", "{status}");
    assert_eq!(adapter_state(&status, "a"), "Ready", "{status}");
    assert_eq!(server.requests(), before, "no request after a restart");
    stop(&handle);

    // 3. A fresh data folder whose runtime.toml names a copy of that store, with the server gone.
    let copy = scratch.path("copy");
    copy_tree(&data.runtime_dir(), &copy);
    drop(server);
    let fresh = DataLayout::new(scratch.path("fresh"));
    std::fs::create_dir_all(fresh.daemon_config_dir()).unwrap();
    std::fs::write(
        fresh.daemon_config_dir().join(RUNTIME_TOML),
        format!("[runtime]\noverride_dir = {}\n", toml_string(&copy)),
    )
    .unwrap();
    let mut boot = fixture_boot(&lock, UNUSED_BASE, &demand);
    let production = RuntimeBoot::production(&fresh);
    assert_eq!(production.override_dir.as_deref(), Some(copy.as_path()));
    boot.override_dir = production.override_dir;
    let handle = start_runtime(
        RuntimePaths::of(&fresh),
        boot,
        &DaemonRuntime::new(),
        Arc::new(TwoConnections::default()),
    );
    handle.prefetch(RuntimeNeeds::default());
    let status = wait_settled(&handle, "override");
    assert_eq!(status["node"]["state"], "Override", "{status}");
    assert_eq!(adapter_state(&status, "a"), "Override", "{status}");
    stop(&handle);
}

fn toml_string(path: &Path) -> String {
    format!("'{}'", path.display())
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target);
        } else if kind.is_file() {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// A 404 on the Node.js archive is `Failed` with the server's origin in `runtime.status` and in the push; the adapter
/// behind it fails with "needs Node"; and a connection that lost the push where both became terminal gets that same
/// revision again — nothing changes after it, so only the settle push a second later can bring it.
#[test]
fn a_404_is_failed_with_its_origin_in_the_status_and_the_push_and_a_lost_terminal_push_comes_again()
{
    let scratch = Scratch::new("404");
    let server = Server::start(|_| Reply::Status(404));
    let lock = scratch.path("runtime.lock.toml");
    std::fs::write(&lock, lock_text(UNUSED_BASE, b"never served")).unwrap();
    let demand = registry_demand(&scratch.path("plugin"), &server.base(), b"tgz");
    let pushes = Arc::new(TwoConnections::default());
    let port = DaemonRuntime::new();
    let handle = start_runtime(
        RuntimePaths::of(&DataLayout::new(scratch.path("data"))),
        fixture_boot(&lock, &server.base(), &demand),
        &port,
        pushes.clone(),
    );
    handle.prefetch(RuntimeNeeds::default());
    let status = wait_settled(&handle, "404");
    assert_eq!(status["node"]["state"], "Failed", "{status}");
    assert_eq!(status["node"]["url"], server.origin().as_str(), "{status}");
    let reason = status["node"]["reason"].as_str().unwrap();
    assert!(reason.contains("404"), "{reason}");
    assert!(
        !reason.contains(&format!("/v{VERSION}/")),
        "no URL path: {reason}"
    );
    assert_eq!(adapter_state(&status, "a"), "Failed", "{status}");
    let revision = status["revision"].as_u64().unwrap();
    assert!(
        wait_until(HANG_GUARD, || pushes
            .last_a()
            .is_some_and(|s| s.revision == revision)),
        "the push reaches the settled snapshot"
    );
    let pushed = pushes.last_a().unwrap();
    assert_eq!(pushed.node.state, RuntimeState::Failed);
    assert_eq!(pushed.node.url.as_deref(), Some(server.origin().as_str()));
    assert_eq!(pushed.node.reason.as_deref(), Some(reason));
    let dropped = pushes
        .dropped_for_b
        .lock()
        .unwrap()
        .expect("b lost a terminal push");
    assert_eq!(dropped, revision, "the lost push was the settled snapshot");
    assert!(
        wait_until(HANG_GUARD, || pushes
            .b
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.revision == dropped)),
        "the settle push brings b the revision it lost"
    );
    let again = pushes
        .b
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.revision == dropped)
        .cloned()
        .unwrap();
    assert_eq!(again, pushed, "the same snapshot");
    // ADR-0475: the port's retry asks again for the demand set the prefetch used (the seam's override here) — the failed
    //   entries are queued and fetched again, the adapter not dropped.
    assert!(
        matches!(port.launch(&key("a")), Err(EntryState::Failed { .. })),
        "the port reads the failure"
    );
    let before = server.requests();
    port.retry();
    assert!(
        wait_until(HANG_GUARD, || server.requests() > before),
        "the retry fetched again"
    );
    let status = wait_settled(&handle, "404 again");
    assert_eq!(adapter_state(&status, "a"), "Failed", "{status}");
    stop(&handle);
    assert_eq!(port.dead(), None, "a stop is not an unplanned end");
}

/// A build without the host lock is `Unavailable` everywhere, with one info line and no warning.
#[test]
fn a_missing_host_lock_is_unavailable_without_a_warning() {
    let scratch = Scratch::new("no-lock");
    let lines = Arc::new(Mutex::new(Vec::new()));
    let handle = tracing::subscriber::with_default(capture(lines.clone()), || {
        let demand = RuntimeDemand {
            key: key("a"),
            plugin_dir: scratch.path("plugin"),
            lock: DemandLock::Missing,
            source: DemandSource::MayDownload,
        };
        let boot = RuntimeBoot {
            host_lock: Some(scratch.path("absent.lock.toml")),
            prefetch: true,
            demands_override: Some(vec![demand]),
            ..RuntimeBoot::off()
        };
        let handle = start_runtime(
            RuntimePaths::of(&DataLayout::new(scratch.path("data"))),
            boot,
            &DaemonRuntime::new(),
            Arc::new(TwoConnections::default()),
        );
        handle.prefetch(RuntimeNeeds::default());
        handle
    });
    let status = wait_settled(&handle, "no lock");
    assert_eq!(status["node"]["state"], "Unavailable", "{status}");
    assert_eq!(status["node"]["reason"], NO_LOCK, "{status}");
    assert_eq!(adapter_state(&status, "a"), "Unavailable", "{status}");
    stop(&handle);
    let lines = lines.lock().unwrap();
    assert!(
        !lines
            .iter()
            .any(|(level, _)| *level <= tracing::Level::WARN),
        "no warning: {lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|(_, text)| text.contains("runtime lock missing")),
        "one info line: {lines:?}"
    );
}

fn adapter_reason(snapshot: &serde_json::Value, adapter: &str) -> String {
    snapshot["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["adapter"] == adapter)
        .and_then(|row| row["entry"]["reason"].as_str())
        .unwrap_or_default()
        .to_owned()
}

/// The exe path of a daemon unpacked into `install` (the folder is created; nothing else is put there).
fn install_exe(install: &Path) -> PathBuf {
    std::fs::create_dir_all(install).unwrap();
    install.join("engram-dashboard-daemon.exe")
}

/// `RuntimeBoot` sets the bundle from the release flag (ADR-0516): a release whose install has no host lock fails Node, and
/// a bundled-only adapter whose plugin lock is missing, with the reinstall reason; a checkout build in the same place
/// leaves both `Unavailable` as before. Neither asks the server for anything.
#[test]
fn a_release_missing_its_locks_fails_with_the_reinstall_reason_where_a_checkout_build_is_unavailable(
) {
    let scratch = Scratch::new("release-no-lock");
    let server = Server::start(|_| Reply::Status(404));
    let exe = install_exe(&scratch.path("install"));
    for (release, source, want) in [
        (true, DemandSource::BundledOnly, "Failed"),
        (false, DemandSource::MayDownload, "Unavailable"),
    ] {
        let layout = DataLayout::new(scratch.path(&format!("data-{release}")));
        let mut boot = RuntimeBoot::installed(&layout, Some(&exe), release);
        assert_eq!(boot.bundle.is_some(), release);
        boot.base_url_override = Some(url::Url::parse(&server.base()).unwrap());
        boot.ignore_env_proxy = true;
        boot.demands_override = Some(vec![RuntimeDemand {
            key: key("a"),
            plugin_dir: scratch.path("plugin"),
            lock: DemandLock::Missing,
            source,
        }]);
        let handle = start_runtime(
            RuntimePaths::of(&layout),
            boot,
            &DaemonRuntime::new(),
            Arc::new(TwoConnections::default()),
        );
        handle.prefetch(RuntimeNeeds::default());
        let status = wait_settled(&handle, &format!("release {release}"));
        stop(&handle);
        assert_eq!(status["node"]["state"], want, "{status}");
        assert_eq!(adapter_state(&status, "a"), want, "{status}");
        let node_reason = status["node"]["reason"].as_str().unwrap().to_owned();
        let adapter_reason = adapter_reason(&status, "a");
        if release {
            assert!(node_reason.contains("reinstall"), "{status}");
            assert!(adapter_reason.contains("reinstall"), "{status}");
        } else {
            assert_eq!(node_reason, NO_LOCK, "{status}");
            assert_eq!(adapter_reason, NO_LOCK, "{status}");
        }
    }
    assert_eq!(server.requests(), 0, "nothing downloaded");
}

/// A release whose `runtime/` folder is missing (an incomplete extraction) fails Node and its bundled-only adapter with the
/// reinstall reason and never downloads them, though the host lock and the plugin lock are there.
#[test]
fn a_release_without_its_bundle_fails_the_built_ins_with_the_reinstall_reason_and_downloads_nothing(
) {
    let scratch = Scratch::new("release-no-bundle");
    let server = Server::start(|_| Reply::Status(404));
    let install = scratch.path("install");
    let exe = install_exe(&install);
    std::fs::write(
        install.join(HOST_LOCK_FILE),
        lock_text(&server.base(), b"never served"),
    )
    .unwrap();
    let mut demand = registry_demand(&scratch.path("plugin"), &server.base(), b"never served");
    demand.source = DemandSource::BundledOnly;
    let layout = DataLayout::new(install.join("data"));
    let mut boot = RuntimeBoot::installed(&layout, Some(&exe), true);
    assert_eq!(
        boot.bundle.as_deref(),
        Some(install.join(BUNDLE_DIR).as_path())
    );
    assert!(!install.join(BUNDLE_DIR).exists());
    boot.base_url_override = Some(url::Url::parse(&server.base()).unwrap());
    boot.ignore_env_proxy = true;
    boot.demands_override = Some(vec![demand]);
    let handle = start_runtime(
        RuntimePaths::of(&layout),
        boot,
        &DaemonRuntime::new(),
        Arc::new(TwoConnections::default()),
    );
    handle.prefetch(RuntimeNeeds::default());
    let status = wait_settled(&handle, "no bundle");
    stop(&handle);
    assert_eq!(status["node"]["state"], "Failed", "{status}");
    assert!(
        status["node"]["reason"]
            .as_str()
            .unwrap()
            .contains("reinstall"),
        "{status}"
    );
    assert_eq!(adapter_state(&status, "a"), "Failed", "{status}");
    assert!(
        adapter_reason(&status, "a").contains("reinstall"),
        "{status}"
    );
    assert_eq!(server.requests(), 0, "nothing downloaded");
}

/// A release whose store would share files with its bundle does not start its store, and Node says why: the data folder is
/// the install folder — with the bundle folder there or missing, or named relative to the working folder — or the data
/// folder sits inside the bundle folder, missing (its install there, so one side resolves through the OS and the other
/// cannot) or there with no store yet. The store never creates its root then.
#[test]
fn a_release_whose_store_overlaps_its_bundle_does_not_start_its_store() {
    let scratch = Scratch::new("release-data-is-install");
    let with_bundle = scratch.path("with-bundle");
    std::fs::create_dir_all(with_bundle.join(BUNDLE_DIR)).unwrap();
    let without_bundle = scratch.path("without-bundle");
    let nested = scratch.path("nested");
    let in_missing = scratch.path("in-missing-bundle");
    std::fs::create_dir_all(&in_missing).unwrap();
    let in_present = scratch.path("in-present-bundle");
    std::fs::create_dir_all(in_present.join(BUNDLE_DIR).join("data")).unwrap();
    // Relative to the working folder (the test's crate folder): created only if the guard failed, and removed below.
    let relative = format!("engram-release-guard-{}", std::process::id());
    let cwd = std::env::current_dir().unwrap();
    let cases = [
        (
            "data = install, bundle there",
            with_bundle.clone(),
            DataLayout::new(&with_bundle),
        ),
        (
            "data = install, bundle missing",
            without_bundle.clone(),
            DataLayout::new(&without_bundle),
        ),
        (
            "store inside the bundle",
            nested.clone(),
            DataLayout::new(nested.join(BUNDLE_DIR)),
        ),
        (
            "data inside the missing bundle of an existing install",
            in_missing.clone(),
            DataLayout::new(in_missing.join(BUNDLE_DIR).join("data")),
        ),
        (
            "data inside the bundle, no store yet",
            in_present.clone(),
            DataLayout::new(in_present.join(BUNDLE_DIR).join("data")),
        ),
        (
            "relative data = install",
            cwd.join(&relative),
            DataLayout::new(&relative),
        ),
    ];
    for (what, install, layout) in cases {
        let exe = install.join("engram-dashboard-daemon.exe");
        let boot = RuntimeBoot::installed(&layout, Some(&exe), true);
        let root = RuntimePaths::of(&layout).root;
        let existed = root.exists();
        let handle = start_runtime(
            RuntimePaths::of(&layout),
            RuntimeBoot {
                ignore_env_proxy: true,
                ..boot
            },
            &DaemonRuntime::new(),
            Arc::new(TwoConnections::default()),
        );
        let exists = root.exists();
        let _ = std::fs::remove_dir_all(cwd.join(&relative));
        assert!(handle.store().is_none(), "{what}: no store");
        let status = wire_status(&handle);
        assert_eq!(status["node"]["state"], "Failed", "{what}: {status}");
        assert_eq!(
            status["node"]["reason"],
            format!("{NOT_STARTED}: {STORE_OVERLAPS_BUNDLE}"),
            "{what}: {status}"
        );
        assert_eq!(exists, existed, "{what}: the store made {root:?}");
    }
}

/// A store that cannot start — a proxy setting the downloader refuses, a runtime folder that cannot be made — answers Node
/// `Failed` with the fixed text and the error's kind, never the setting's value or the path, and no adapter.
#[test]
fn a_store_that_cannot_start_is_failed_with_the_error_kind_only() {
    let scratch = Scratch::new("not-started");
    let data = DataLayout::new(scratch.path("data"));
    let secret_proxy = "socks5://someone:hunter2@proxy.example:1080";
    let bad_proxy = RuntimeBoot {
        prefetch: true,
        proxy: ProxySettings {
            https_proxy: Some(secret_proxy.to_owned()),
            no_proxy: None,
        },
        ..RuntimeBoot::off()
    };
    let root_is_a_file = scratch.path("runtime-is-a-file");
    std::fs::write(&root_is_a_file, b"not a folder").unwrap();
    let unusable_root = RuntimePaths {
        root: root_is_a_file.clone(),
        ..RuntimePaths::of(&data)
    };
    for (what, paths, boot, kept_out) in [
        (
            "bad proxy",
            RuntimePaths::of(&data),
            bad_proxy,
            vec!["hunter2", "someone", "proxy.example"],
        ),
        (
            "unusable root",
            unusable_root,
            RuntimeBoot {
                prefetch: true,
                ..RuntimeBoot::off()
            },
            vec!["runtime-is-a-file"],
        ),
    ] {
        let port = DaemonRuntime::new();
        let handle = start_runtime(paths, boot, &port, Arc::new(TwoConnections::default()));
        assert!(handle.store().is_none(), "{what}: no store");
        let Err(EntryState::Unavailable { reason }) = port.launch(&key("a")) else {
            panic!("{what}: the port answers every adapter unavailable");
        };
        assert!(reason.starts_with(NOT_STARTED), "{what}: {reason}");
        let status = wire_status(&handle);
        assert_eq!(status["node"]["state"], "Failed", "{what}: {status}");
        assert_eq!(
            status["node"]["url"],
            serde_json::Value::Null,
            "{what}: {status}"
        );
        assert_eq!(status["adapters"], json!([]), "{what}: {status}");
        let reason = status["node"]["reason"].as_str().unwrap();
        let kind = reason
            .strip_prefix(&format!("{NOT_STARTED}: "))
            .unwrap_or_else(|| panic!("{what}: the fixed text first: {reason}"));
        assert!(!kind.is_empty(), "{what}: the error's kind follows");
        for word in kept_out {
            assert!(!reason.contains(word), "{what}: {reason} names {word}");
        }
    }
    assert!(
        !data.runtime_dir().exists(),
        "the refused proxy made no runtime folder"
    );
}

/// ★The daemon-wired store drops★: the store's one listener holds the manager's port weakly, so once its handle and the port
/// are gone the store drops — its `Drop` cancels its threads (`RuntimeStore`). A strong hold would be a cycle (the port
/// holds the store) that never drops.
#[test]
fn the_daemon_wired_store_drops_once_its_handle_and_port_are_gone() {
    let scratch = Scratch::new("drop");
    let data = DataLayout::new(scratch.path("data"));
    let port = DaemonRuntime::new();
    let handle = start_runtime(
        RuntimePaths::of(&data),
        RuntimeBoot::off(),
        &port,
        Arc::new(TwoConnections::default()),
    );
    let store = Arc::downgrade(handle.store().expect("the store starts"));
    drop(handle);
    assert!(
        store.upgrade().is_some(),
        "the premise: the port still holds the store"
    );
    drop(port);
    assert!(
        store.upgrade().is_none(),
        "the store is still held after its handle and the port are gone"
    );
}

/// Records every event's level and message.
fn capture(
    lines: Arc<Mutex<Vec<(tracing::Level, String)>>>,
) -> impl tracing::Subscriber + Send + Sync {
    use tracing_subscriber::layer::SubscriberExt;
    struct Lines(Arc<Mutex<Vec<(tracing::Level, String)>>>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Lines {
        fn on_event(
            &self,
            event: &tracing::Event<'_>,
            _: tracing_subscriber::layer::Context<'_, S>,
        ) {
            struct Message(String);
            impl tracing::field::Visit for Message {
                fn record_debug(
                    &mut self,
                    field: &tracing::field::Field,
                    value: &dyn std::fmt::Debug,
                ) {
                    if field.name() == "message" {
                        self.0 = format!("{value:?}");
                    }
                }
            }
            let mut message = Message(String::new());
            event.record(&mut message);
            self.0
                .lock()
                .unwrap()
                .push((*event.metadata().level(), message.0));
        }
    }
    tracing_subscriber::registry().with(Lines(lines))
}

// ── the real daemon exe ──────────────────────────────────────────────────────────────────────────

const DAEMON_EXE: &str = env!("CARGO_BIN_EXE_engram-dashboard-daemon");

/// The exe these tests run is the `runtime-fixtures` build — else the test environment variables would be ignored.
#[test]
fn the_daemon_exe_cargo_builds_for_these_tests_carries_the_fixture_marker() {
    let bytes = std::fs::read(DAEMON_EXE).expect("the daemon exe");
    assert!(
        bytes
            .windows(FIXTURE_MARKER.len())
            .any(|window| window == FIXTURE_MARKER.as_bytes()),
        "{DAEMON_EXE} lacks the runtime-fixtures marker"
    );
}

/// The daemon exe on a temp data folder with the given environment; killed on drop.
struct Daemon {
    child: std::process::Child,
    data: PathBuf,
}

impl Daemon {
    fn spawn(data: &Path, env: &[(&str, &std::ffi::OsStr)]) -> Daemon {
        let mut command = std::process::Command::new(DAEMON_EXE);
        command
            .env("ENGRAM_DATA_DIR", data)
            .env("RUST_LOG", "info")
            .env_remove(PREFETCH_ENV)
            .env_remove(TEST_LOCK_ENV)
            // A runner's no_proxy could exempt the loopback server and hide what a proxy test measures.
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        for (name, value) in env {
            command.env(name, value);
        }
        Daemon {
            child: command.spawn().expect("spawn the daemon"),
            data: data.to_owned(),
        }
    }

    /// The published record and this account's token file (ADR-0395 — the token left `daemon.json`).
    fn info(&self) -> Published {
        let layout = DataLayout::new(&self.data);
        let path = layout.daemon_file();
        let account =
            engram_dashboard_platform::account::current_account_id().expect("the account id");
        let token_path = layout.token_file(&account);
        let mut published = None;
        assert!(
            wait_until(Duration::from_secs(60), || {
                let info = std::fs::read(&path)
                    .ok()
                    .and_then(|bytes| engram_dashboard_protocol::DaemonInfo::parse(&bytes).ok());
                let token = std::fs::read_to_string(&token_path).ok();
                published = info
                    .zip(token)
                    .map(|(info, token)| Published { info, token });
                published.is_some()
            }),
            "the daemon published daemon.json and its token file"
        );
        published.unwrap()
    }
}

/// What a client attaches with: the published record and the token from this account's token file.
struct Published {
    info: engram_dashboard_protocol::DaemonInfo,
    token: String,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

mod ws {
    use super::*;
    use engram_dashboard_protocol::handshake::AuthFrame;
    use engram_dashboard_protocol::{AgentCommand, RequestId, Secret, PROTOCOL_VERSION};
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;

    type Socket = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    pub async fn connect(info: &super::Published) -> Socket {
        let (mut ws, _) = tokio::time::timeout(
            Duration::from_secs(10),
            tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{}", info.info.port)),
        )
        .await
        .expect("connect in time")
        .expect("connect");
        let auth = AuthFrame::Auth {
            token: Secret::new(info.token.trim()),
            protocol_version: PROTOCOL_VERSION,
        };
        ws.send(Message::Text(serde_json::to_string(&auth).unwrap().into()))
            .await
            .unwrap();
        ws
    }

    /// Sends `runtime.status` on the command bus and returns its answer.
    pub async fn runtime_status(ws: &mut Socket) -> serde_json::Value {
        let request_id = uuid::Uuid::new_v4().to_string();
        let command = json!({ "Command": { "envelope": {
            "name": "runtime.status", "request_id": request_id, "owner": "daemon", "proto_ver": 1, "args": {}
        } } });
        ws.send(Message::Text(command.to_string().into()))
            .await
            .unwrap();
        loop {
            let message = tokio::time::timeout(Duration::from_secs(30), ws.next())
                .await
                .expect("an answer in time")
                .expect("the connection stays open")
                .expect("a frame");
            let Message::Text(text) = message else {
                continue;
            };
            let event: serde_json::Value = serde_json::from_str(&text).unwrap();
            if let Some(reply) = event.get("CommandReply") {
                let reply = &reply["reply"];
                assert_eq!(reply["request_id"], request_id.as_str());
                return reply["outcome"]["Ok"].clone();
            }
        }
    }

    pub async fn stop_daemon(ws: &mut Socket) {
        let stop = AgentCommand::StopDaemon {
            force: true,
            kill_agents: true,
            request_id: RequestId::new(),
        };
        ws.send(Message::Text(serde_json::to_string(&stop).unwrap().into()))
            .await
            .unwrap();
    }
}

fn block_on<T>(body: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(body)
}

/// `ENGRAM_RUNTIME_PREFETCH=off` reaches a daemon spawned with an inherited environment: `runtime.status` answers
/// `Unavailable("prefetch off")` and the server its test lock names gets no request.
#[test]
fn prefetch_off_in_the_environment_sends_no_request() {
    let scratch = Scratch::new("exe-off");
    let server = Server::start(|_| Reply::Status(404));
    let lock = scratch.path("runtime.lock.toml");
    std::fs::write(&lock, lock_text(&server.base(), b"never served")).unwrap();
    let daemon = Daemon::spawn(
        &scratch.path("data"),
        &[
            (PREFETCH_ENV, "off".as_ref()),
            (TEST_LOCK_ENV, lock.as_os_str()),
        ],
    );
    let info = daemon.info();
    let status = block_on(async {
        let mut ws = ws::connect(&info).await;
        let status = ws::runtime_status(&mut ws).await;
        ws::stop_daemon(&mut ws).await;
        status
    });
    assert_eq!(status["node"]["state"], "Unavailable", "{status}");
    assert_eq!(status["node"]["reason"], PREFETCH_OFF, "{status}");
    assert_eq!(server.requests(), 0, "no request reached the server");
}

/// With [`PREFETCH_ENV`] = `off` a malformed proxy variable in the daemon's environment cannot fail the store's start:
/// nothing is downloaded, the variables are ignored (read, then dropped), and `runtime.status` answers `Unavailable("prefetch off")`.
#[test]
fn prefetch_off_in_the_environment_ignores_a_malformed_proxy_variable() {
    let scratch = Scratch::new("exe-off-proxy");
    let malformed: &std::ffi::OsStr = ":: not a proxy ::".as_ref();
    let daemon = Daemon::spawn(
        &scratch.path("data"),
        &[
            (PREFETCH_ENV, "off".as_ref()),
            ("https_proxy", malformed),
            ("HTTPS_PROXY", malformed),
            ("ALL_PROXY", malformed),
        ],
    );
    let info = daemon.info();
    let status = block_on(async {
        let mut ws = ws::connect(&info).await;
        let status = ws::runtime_status(&mut ws).await;
        ws::stop_daemon(&mut ws).await;
        status
    });
    assert_eq!(status["node"]["state"], "Unavailable", "{status}");
    assert_eq!(status["node"]["reason"], PREFETCH_OFF, "{status}");
}

/// A daemon whose host lock comes from [`TEST_LOCK_ENV`] reaches the loopback server the lock names even with proxy variables
/// in its environment that point nowhere: the fixture build does not read them then. The 404 it gets is `Failed` with the
/// server's origin — a request through the bogus proxy would fail to connect, and the server would count nothing.
#[test]
fn a_test_lock_daemon_reaches_its_loopback_server_past_proxy_variables_in_its_environment() {
    let scratch = Scratch::new("exe-proxy");
    let server = Server::start(|_| Reply::Status(404));
    let lock = scratch.path("runtime.lock.toml");
    std::fs::write(&lock, lock_text(&server.base(), b"never served")).unwrap();
    let nowhere: &std::ffi::OsStr = "http://127.0.0.1:9".as_ref();
    let daemon = Daemon::spawn(
        &scratch.path("data"),
        &[
            (TEST_LOCK_ENV, lock.as_os_str()),
            ("https_proxy", nowhere),
            ("HTTPS_PROXY", nowhere),
            ("ALL_PROXY", nowhere),
        ],
    );
    let info = daemon.info();
    assert!(
        wait_until(HANG_GUARD, || server.requests() > 0),
        "the download reached the loopback server"
    );
    let status = block_on(async {
        let mut ws = ws::connect(&info).await;
        let deadline = Instant::now() + HANG_GUARD;
        let status = loop {
            let status = ws::runtime_status(&mut ws).await;
            if status["node"]["state"] != "Downloading" && status["node"]["state"] != "Queued" {
                break status;
            }
            assert!(Instant::now() < deadline, "Node settles: {status}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        };
        ws::stop_daemon(&mut ws).await;
        status
    });
    assert_eq!(status["node"]["state"], "Failed", "{status}");
    assert_eq!(status["node"]["url"], server.origin().as_str(), "{status}");
}

/// A stop while the Node.js download is stalled (the server holds the body for as long as the test runs, far past the
/// 5 s stop bound): the OS process exits within that bound plus a margin, measured from the stop request.
#[test]
fn a_stop_during_a_stalled_download_ends_the_process_within_the_bound() {
    let scratch = Scratch::new("exe-stall");
    let server = Server::start(|_| Reply::Stall);
    let lock = scratch.path("runtime.lock.toml");
    std::fs::write(&lock, lock_text(&server.base(), b"never served")).unwrap();
    let mut daemon = Daemon::spawn(&scratch.path("data"), &[(TEST_LOCK_ENV, lock.as_os_str())]);
    let info = daemon.info();
    assert!(
        wait_until(HANG_GUARD, || server.requests() > 0),
        "the download started"
    );
    let asked = block_on(async {
        let mut ws = ws::connect(&info).await;
        let status = ws::runtime_status(&mut ws).await;
        assert_eq!(status["node"]["state"], "Downloading", "{status}");
        let asked = Instant::now();
        ws::stop_daemon(&mut ws).await;
        asked
    });
    let mut exited = None;
    assert!(
        wait_until(Duration::from_secs(60), || {
            exited = daemon.child.try_wait().ok().flatten();
            exited.is_some()
        }),
        "the daemon exited"
    );
    let took = asked.elapsed();
    assert!(
        took <= Duration::from_secs(5) + Duration::from_secs(5),
        "the process exited {took:?} after the stop request"
    );
}

/// A preparing launch through the daemon's runtime port over a real store (ADR-0475): the manager's port is the one the store
///   was started with, under the `runtime-fixtures` seam (`demands_override`). The chat harness is the test's own, opening the
///   fake ACP agent (this crate's `engram-daemon-fake-acp`) whatever adapter it is handed — the tiny package is no ACP agent.
#[cfg(feature = "test-harness")]
mod preparing_over_the_store {
    use super::*;

    use engram_dashboard_agent::acp::{ChatLaunch, LaunchRoles};
    use engram_dashboard_agent::backend::{
        AgentHarness, CallCtx, HarnessCallError, TransportShape,
    };
    use engram_dashboard_agent::harness_lookup::{
        HarnessHandle, HarnessListing, HarnessLookup, HarnessUnavailable,
    };
    use engram_dashboard_agent::launch::LaunchArtifacts;
    use engram_dashboard_agent::manager::AgentManager;
    use engram_dashboard_agent::persistence::FileProfileStore;
    use engram_dashboard_agent::profile::{
        AgentLaunch, AgentOutputFormat, AgentProfile, ProfileRegistry, SpawnMode,
    };
    use engram_dashboard_agent::runtime::store::AdapterLaunch;
    use engram_dashboard_agent::session_id::SessionId;
    use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};
    use engram_dashboard_agent::types::{
        AgentId, AgentInfo, AgentStatus, BackendCaps, CommandSpec, ControlEndpoint, ModelCaps,
        NoopControlChannel, SessionCaps, StatusSink,
    };

    use super::fake_acp::{capabilities, Script};

    const HARNESS: &str = "store-test";

    /// A chat harness needing the test plugin's adapter `a`; its chat launch records the adapter it is handed and runs the fake
    ///   agent on `script`.
    struct StoreHarness {
        script: PathBuf,
        given: Mutex<Vec<Option<AdapterLaunch>>>,
    }

    impl AgentHarness for StoreHarness {
        fn assigns_session_id(&self, _command: &AgentLaunch) -> bool {
            false
        }

        fn can_resume_stored_session(&self, _command: &AgentLaunch) -> bool {
            true
        }

        fn supports_control_channel(&self) -> bool {
            false
        }

        fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
            false
        }

        fn build_spec(
            &self,
            _command: &AgentLaunch,
            _mode: SpawnMode,
            _session_id: Option<SessionId>,
            _resume_session_id: Option<SessionId>,
            _cwd: PathBuf,
            _env: Vec<(String, String)>,
            _control: Option<ControlEndpoint>,
            _artifacts: &LaunchArtifacts,
            _ctx: &CallCtx,
        ) -> Result<CommandSpec, HarnessCallError> {
            Err(HarnessCallError::Refused("chat only".to_owned()))
        }

        fn capabilities(&self, _command: &AgentLaunch) -> BackendCaps {
            BackendCaps {
                session: SessionCaps {
                    resume: true,
                    snapshot: false,
                    cwd_env: true,
                },
                model: ModelCaps {
                    select: false,
                    temperature: false,
                    max_tokens: false,
                },
            }
        }

        fn transport_shape(&self, _command: &AgentLaunch) -> TransportShape {
            TransportShape::Acp
        }

        fn runtime_requirement(&self, _command: &AgentLaunch) -> Option<RuntimeKey> {
            Some(key("a"))
        }

        fn chat_launch(
            &self,
            _command: &AgentLaunch,
            adapter: Option<AdapterLaunch>,
            _resume: Option<&SessionId>,
            cwd: PathBuf,
            env: Vec<(String, String)>,
            _control: Option<&ControlEndpoint>,
            _artifacts: &LaunchArtifacts,
            _ctx: &CallCtx,
        ) -> Result<ChatLaunch, HarnessCallError> {
            self.given.lock().unwrap().push(adapter);
            Ok(ChatLaunch {
                spec: CommandSpec {
                    program: env!("CARGO_BIN_EXE_engram-daemon-fake-acp").to_owned(),
                    args: vec![self.script.to_string_lossy().into_owned()],
                    console_line: None,
                    env,
                    env_remove: Vec::new(),
                    cwd,
                },
                session_meta: None,
                additional_dirs: Vec::new(),
                additional_dirs_meta: None,
                config_options: Vec::new(),
                system_prompt: None,
                mcp: None,
                roles: LaunchRoles::default(),
            })
        }
    }

    struct OneHarness(Arc<StoreHarness>);

    impl HarnessLookup for OneHarness {
        fn get(&self, id: &str, _ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            if id == HARNESS {
                Ok(HarnessHandle::new(
                    HARNESS,
                    self.0.clone() as Arc<dyn AgentHarness>,
                ))
            } else {
                Err(HarnessUnavailable::Unknown)
            }
        }

        fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
            if id == HARNESS {
                Ok(())
            } else {
                Err(HarnessUnavailable::Unknown)
            }
        }

        fn list(&self) -> Vec<HarnessListing> {
            Vec::new()
        }
    }

    struct Quiet;

    impl StatusSink for Quiet {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    /// ★A launch whose adapter failed waits for its retry and opens with the store's adapter once it is installed★: the first
    ///   install fails (the tarball answers 404); a start of the agent retries it through the port — the retry re-queues the
    ///   override's fixture demand, not the daemon's own scan — and answers a `Preparing` row; once the install is `Ready` the
    ///   store's push wakes the manager's thread, which opens the launch under the row's epoch with the store's Node and
    ///   script.
    #[test]
    fn a_launch_waits_for_its_failed_adapter_to_be_retried_and_opens_with_the_installed_one() {
        let scratch = Scratch::new("preparing");
        let archive = Arc::new(runner_archive());
        let tgz = Arc::new(adapter_tgz());
        let serve_tgz = Arc::new(AtomicBool::new(false));
        let server = {
            let (archive, tgz, serve_tgz) = (archive.clone(), tgz.clone(), serve_tgz.clone());
            let node = archive_url_path();
            Server::start(move |path| {
                if path == node {
                    Reply::Ok(archive.clone())
                } else if path == ADAPTER_TGZ_PATH && serve_tgz.load(Ordering::SeqCst) {
                    Reply::Ok(tgz.clone())
                } else {
                    Reply::Status(404)
                }
            })
        };
        let lock = scratch.path("runtime.lock.toml");
        std::fs::write(&lock, lock_text(UNUSED_BASE, &archive)).unwrap();
        let demand = registry_demand(&scratch.path("plugin"), &server.base(), &tgz);
        let data = DataLayout::new(scratch.path("data"));
        let port = DaemonRuntime::new();
        let handle = start_runtime(
            RuntimePaths::of(&data),
            fixture_boot(&lock, &server.base(), &demand),
            &port,
            Arc::new(TwoConnections::default()),
        );
        handle.prefetch(RuntimeNeeds::default());
        let status = wait_settled(&handle, "the failing install");
        assert_eq!(adapter_state(&status, "a"), "Failed", "{status}");

        let script = scratch.path("script.json");
        Script::new()
            .handshake(capabilities(true, false, false, false, false), "sess/1")
            .write_to(&script);
        let harness = Arc::new(StoreHarness {
            script,
            given: Mutex::new(Vec::new()),
        });
        let tracker = Arc::new(SessionTracker::new(
            TrackerConfig {
                enabled: false,
                poll_interval: Duration::from_secs(1),
            },
            Arc::new(|_, _| {}),
        ));
        let profiles = Arc::new(ProfileRegistry::new(Arc::new(FileProfileStore::new(
            scratch.path("profiles"),
        ))));
        let manager = Arc::new(
            AgentManager::new_with_control(
                Arc::new(Quiet),
                profiles,
                tracker,
                Arc::new(NoopControlChannel),
            )
            .with_harnesses(Arc::new(OneHarness(harness.clone())))
            .with_runtime(port.clone()),
        );
        manager.start_preparing();

        serve_tgz.store(true, Ordering::SeqCst);
        let work = scratch.path("work");
        std::fs::create_dir_all(&work).unwrap();
        let profile = AgentProfile::new(
            "preparing".into(),
            AgentLaunch::harness(HARNESS, AgentOutputFormat::StreamJson, vec![]),
            work,
            vec![],
            true,
        );
        let profile = manager.try_create_agent(profile).expect("registered");
        let id = profile.id;
        let row = manager
            .activate_profile(&profile, SpawnMode::Fresh)
            .expect("a failed adapter is retried and the launch waits");
        assert!(
            matches!(&row.status, AgentStatus::Preparing { runtime } if runtime.adapter == "a"),
            "{row:?}"
        );

        assert!(
            wait_until(HANG_GUARD, || manager.agent_epoch(id) == Some(row.epoch)),
            "the launch never opened: {}",
            wire_status(&handle)
        );
        assert_eq!(adapter_state(&wire_status(&handle), "a"), "Ready");
        let given = harness.given.lock().unwrap().clone();
        assert_eq!(given.len(), 1, "{given:?}");
        let adapter = given[0].as_ref().expect("the store's adapter");
        assert!(
            adapter.node.is_file() && adapter.script.is_file(),
            "{adapter:?}"
        );
        assert_eq!(Some(adapter.clone()), port.launch(&key("a")).ok());

        manager.kill_agent(id).expect("stop");
        assert!(
            wait_until(HANG_GUARD, || manager.list_agents().is_empty()),
            "the stopped session was never reaped"
        );
        manager.shutdown_all();
        stop(&handle);
    }
}

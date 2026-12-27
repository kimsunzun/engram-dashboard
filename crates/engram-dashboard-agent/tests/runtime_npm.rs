//! The offline adapter install (ADR-0469) over a local registry server, with the Node.js on PATH — or the one
//! `ENGRAM_TEST_NODE` names, for a re-run on another npm. The package tarballs are built here. Where npm must misbehave, a
//! fake npm CLI script stands in (the npm the install runs is a parameter). Real time appears only as hang guards; the
//! timeout test moves a manual clock.

// Shared with tests/runtime_fetch.rs, which uses the TLS server and the proxies this file does not.
#[allow(dead_code)]
mod support {
    pub mod file_server;
}

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use engram_dashboard_agent::runtime::cancel::Cancel;
use engram_dashboard_agent::runtime::fetch::{
    FetchFailure, FetchLimits, HttpFetcher, ProxySettings,
};
use engram_dashboard_agent::runtime::layout::{LockHash, ReadyMarker, StoreLayout};
use engram_dashboard_agent::runtime::lock::{NpmHost, NpmRefusal, PluginLock};
use engram_dashboard_agent::runtime::npm::{
    npm_install_with, NpmError, NpmJob, NpmSeams, NpmTool, TreeFault, CHILD_ENV, NPM_TIMEOUT,
};
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_base::time::{Clock, ManualClock, SystemClock};
use engram_dashboard_platform::process::{pid_alive, process_creation_time, terminate_if_same};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha512};
use support::file_server::{FileServer, Reply};

/// A hang guard for what a test waits on; never a pass condition by itself.
const HANG_GUARD: Duration = Duration::from_secs(60);

const BIN: &str = "node_modules/adapter/dist/index.js";

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "engram-npm-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("scratch folder");
        Scratch(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One package of the local registry, version 1.0.0.
#[derive(Clone)]
struct Pkg {
    name: &'static str,
    bytes: Vec<u8>,
    deps: Vec<(&'static str, &'static str)>,
    optional_deps: Vec<(&'static str, &'static str)>,
    /// The lock entry's `optional`, `os` and `cpu`.
    optional: bool,
    os: Vec<String>,
    cpu: Vec<String>,
}

fn pkg(name: &'static str, deps: &[(&'static str, &'static str)], files: &[(&str, &str)]) -> Pkg {
    Pkg {
        name,
        bytes: tgz(name, deps, &[], files),
        deps: deps.to_vec(),
        optional_deps: Vec::new(),
        optional: false,
        os: Vec::new(),
        cpu: Vec::new(),
    }
}

fn deps_object(deps: &[(&str, &str)]) -> Value {
    Value::Object(
        deps.iter()
            .map(|(n, r)| ((*n).to_owned(), Value::String((*r).to_owned())))
            .collect(),
    )
}

/// An npm package tarball: `package/package.json` and `files` under `package/`.
fn tgz(
    name: &str,
    deps: &[(&str, &str)],
    optional_deps: &[(&str, &str)],
    files: &[(&str, &str)],
) -> Vec<u8> {
    let mut manifest = json!({ "name": name, "version": "1.0.0", "main": "index.js" });
    if !deps.is_empty() {
        manifest["dependencies"] = deps_object(deps);
    }
    if !optional_deps.is_empty() {
        manifest["optionalDependencies"] = deps_object(optional_deps);
    }
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut add = |path: &str, body: &[u8]| {
        let mut header = tar::Header::new_gnu();
        header.set_size(body.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(0);
        builder
            .append_data(&mut header, format!("package/{path}"), body)
            .expect("tar entry");
    };
    add("package.json", manifest.to_string().as_bytes());
    add(
        "index.js",
        format!("module.exports = {name:?};\n").as_bytes(),
    );
    for (path, body) in files {
        add(path, body.as_bytes());
    }
    builder.into_inner().expect("tar").finish().expect("gzip")
}

fn url_path(name: &str) -> String {
    format!("/{name}/-/{name}-1.0.0.tgz")
}

fn sri(bytes: &[u8]) -> String {
    format!(
        "sha512-{}",
        base64::engine::general_purpose::STANDARD.encode(Sha512::digest(bytes))
    )
}

/// The adapter (with `dist/index.js`) and the helper it depends on.
fn standard() -> Vec<Pkg> {
    vec![
        pkg(
            "adapter",
            &[("helper", "^1.0.0")],
            &[("dist/index.js", "module.exports = 1;\n")],
        ),
        pkg("helper", &[], &[]),
    ]
}

/// Serves each package at [`url_path`]; anything else is a 404.
fn serve(pkgs: &[Pkg]) -> FileServer {
    let files: BTreeMap<String, Vec<u8>> = pkgs
        .iter()
        .map(|p| (url_path(p.name), p.bytes.clone()))
        .collect();
    FileServer::http(move |path| match files.get(path) {
        Some(bytes) => Reply::Ok(bytes.clone()),
        None => Reply::Status(404),
    })
}

fn entry(base: &str, p: &Pkg) -> Value {
    let mut entry = json!({
        "version": "1.0.0",
        "resolved": format!("{}{}", base.trim_end_matches('/'), url_path(p.name)),
        "integrity": sri(&p.bytes),
    });
    if !p.deps.is_empty() {
        entry["dependencies"] = deps_object(&p.deps);
    }
    if !p.optional_deps.is_empty() {
        entry["optionalDependencies"] = deps_object(&p.optional_deps);
    }
    if p.optional {
        entry["optional"] = json!(true);
    }
    if !p.os.is_empty() {
        entry["os"] = json!(p.os);
    }
    if !p.cpu.is_empty() {
        entry["cpu"] = json!(p.cpu);
    }
    entry
}

fn package_json(root: &[(&str, &str)]) -> Value {
    json!({ "name": "x", "version": "1.0.0", "private": true, "dependencies": deps_object(root) })
}

fn lock_json(base: &str, pkgs: &[Pkg], root: &[(&str, &str)]) -> Value {
    let mut packages = Map::new();
    packages.insert(
        String::new(),
        json!({ "name": "x", "version": "1.0.0", "dependencies": deps_object(root) }),
    );
    for p in pkgs {
        packages.insert(format!("node_modules/{}", p.name), entry(base, p));
    }
    json!({ "name": "x", "version": "1.0.0", "lockfileVersion": 3, "requires": true, "packages": packages })
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(&exe))
        .find(|p| p.is_file())
}

/// The Node.js on PATH (or `ENGRAM_TEST_NODE`) and the npm CLI script beside it.
fn node_tool() -> NpmTool {
    let node = std::env::var_os("ENGRAM_TEST_NODE")
        .map(PathBuf::from)
        .or_else(|| find_on_path("node"))
        .expect("Node.js on PATH (or ENGRAM_TEST_NODE)");
    let node = dunce::canonicalize(node).expect("node path");
    let dir = node.parent().expect("node folder");
    let npm_cli = if cfg!(windows) {
        dir.join("node_modules/npm/bin/npm-cli.js")
    } else {
        dir.join("../lib/node_modules/npm/bin/npm-cli.js")
    };
    assert!(npm_cli.is_file(), "npm CLI at {}", npm_cli.display());
    NpmTool {
        node,
        npm_cli,
        node_version: "test-node".into(),
        npm_version: "test-npm".into(),
    }
}

fn fetcher() -> HttpFetcher {
    HttpFetcher::for_tests(
        &ProxySettings::default(),
        FetchLimits {
            resolve: Duration::from_secs(5),
            connect: Duration::from_secs(5),
            per_read: Duration::from_secs(5),
            total: Duration::from_secs(60),
            retries: 0,
            ..FetchLimits::default()
        },
        None,
    )
    .expect("fetcher")
}

fn host() -> NpmHost {
    NpmHost::for_platform_key(
        engram_dashboard_platform::os::runtime_platform_key().expect("a pinned platform"),
    )
    .expect("npm host")
}

/// A plugin folder with one adapter `a` at `runtime/a`, a store, a log path and the local registry.
struct Fixture {
    scratch: Scratch,
    server: FileServer,
    lock: PluginLock,
    key: RuntimeKey,
    tool: NpmTool,
    env: Vec<(OsString, OsString)>,
    /// The bytes written as the adapter's `package-lock.json`.
    lock_bytes: Vec<u8>,
    /// The hash the install is told the plugin host read — the written lock's unless a test says otherwise.
    expected_lock: LockHash,
}

impl Fixture {
    /// The standard packages, installed as the lock says.
    fn standard(tag: &str) -> Fixture {
        let pkgs = standard();
        let server = serve(&pkgs);
        let lock = lock_json(&server.base(), &pkgs, &[("adapter", "^1.0.0")]);
        Fixture::new(
            tag,
            server,
            package_json(&[("adapter", "^1.0.0")]),
            lock,
            BIN,
            true,
        )
    }

    fn new(
        tag: &str,
        server: FileServer,
        package_json: Value,
        lock: Value,
        bin: &str,
        omit_optional: bool,
    ) -> Fixture {
        let scratch = Scratch::new(tag);
        let source = scratch.0.join("plugin").join("runtime").join("a");
        std::fs::create_dir_all(&source).expect("adapter folder");
        let lock_bytes = serde_json::to_vec_pretty(&lock).expect("lock json");
        std::fs::write(
            source.join("package.json"),
            serde_json::to_vec_pretty(&package_json).expect("package json"),
        )
        .expect("package.json");
        std::fs::write(source.join("package-lock.json"), &lock_bytes).expect("lock");
        let lock = PluginLock::parse(&format!(
            "registry = \"{}\"\n[adapters.a]\ndir = \"runtime/a\"\nbin = \"{bin}\"\nomit_optional = {omit_optional}\n",
            server.base()
        ))
        .expect("plugin lock");
        Fixture {
            scratch,
            server,
            lock,
            key: RuntimeKey::new("p", "a").expect("key"),
            tool: node_tool(),
            env: std::env::vars_os().collect(),
            expected_lock: LockHash::of(&lock_bytes),
            lock_bytes,
        }
    }

    fn source(&self) -> PathBuf {
        self.scratch.0.join("plugin").join("runtime").join("a")
    }

    fn store(&self) -> StoreLayout {
        StoreLayout::new(self.scratch.0.join("store"))
    }

    fn log_path(&self) -> PathBuf {
        self.scratch.0.join("logs").join("runtime-p-a.log")
    }

    fn final_dir(&self) -> PathBuf {
        self.store()
            .adapter_dir(&self.key, &LockHash::of(&self.lock_bytes))
    }

    /// The names left under the store's `.tmp/` — every install removes its staging folder.
    fn staging_left(&self) -> Vec<String> {
        match std::fs::read_dir(self.store().tmp_dir()) {
            Ok(entries) => entries
                .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        }
    }

    /// A fake npm CLI: this JavaScript, run by the real Node.
    fn fake_npm(&mut self, script: &str) {
        let path = self.scratch.0.join("fake-npm.js");
        std::fs::write(&path, script).expect("fake npm");
        self.tool.npm_cli = path;
    }

    fn install(&self) -> Result<PathBuf, NpmError> {
        self.install_with(&NpmSeams::default(), &Cancel::new(), &SystemClock)
    }

    fn install_with(
        &self,
        seams: &NpmSeams,
        cancel: &Cancel,
        clock: &dyn Clock,
    ) -> Result<PathBuf, NpmError> {
        let plugin_dir = self.scratch.0.join("plugin");
        let layout = self.store();
        let log_path = self.log_path();
        let host = host();
        let job = NpmJob {
            key: &self.key,
            plugin_dir: &plugin_dir,
            registry: &self.lock.registry,
            adapter: &self.lock.adapters["a"],
            host: &host,
            tool: &self.tool,
            layout: &layout,
            expected_lock: &self.expected_lock,
            log_path: &log_path,
            parent_env: &self.env,
            clock,
        };
        npm_install_with(&job, &fetcher(), cancel, &mut |_| {}, seams)
    }
}

fn spawned(seams: &NpmSeams) -> Vec<Vec<String>> {
    seams
        .spawns
        .lock()
        .unwrap()
        .iter()
        .map(|s| {
            s.args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        })
        .collect()
}

fn pids(seams: &NpmSeams) -> Vec<u32> {
    seams.spawns.lock().unwrap().iter().map(|s| s.pid).collect()
}

/// The `--registry=` port every npm phase was given.
fn registry_ports(spawns: &[Vec<String>]) -> Vec<u16> {
    spawns
        .iter()
        .map(|args| {
            let value = args
                .iter()
                .find_map(|a| a.strip_prefix("--registry=http://127.0.0.1:"))
                .expect("a loopback --registry");
            value.trim_end_matches('/').parse().expect("port")
        })
        .collect()
}

#[test]
fn an_install_lands_with_its_bin_and_marker_and_leaves_no_staging() {
    let fixture = Fixture::standard("ok");
    // Beside the pair, files npm would read if they were staged: they must not be.
    std::fs::write(
        fixture.source().join(".npmrc"),
        "allow-file=none\nregistry=http://127.0.0.1:1/\n",
    )
    .unwrap();
    std::fs::write(fixture.source().join("npm-shrinkwrap.json"), "not json").unwrap();
    let dir = fixture.install().expect("install");
    assert_eq!(dir, fixture.final_dir());
    assert!(dir.join(BIN).is_file());
    assert!(dir.join("node_modules/helper/index.js").is_file());
    assert!(!dir.join(".npmrc").exists());
    assert!(!dir.join("npm-shrinkwrap.json").exists());
    assert_eq!(
        std::fs::read(dir.join("package-lock.json")).unwrap(),
        fixture.lock_bytes
    );
    let marker: ReadyMarker =
        serde_json::from_slice(&std::fs::read(StoreLayout::ready_marker(&dir)).unwrap()).unwrap();
    match marker {
        ReadyMarker::Adapter {
            node_version,
            npm_version,
            lock_hash,
            omit_optional,
            ..
        } => {
            assert_eq!(
                (node_version.as_str(), npm_version.as_str()),
                ("test-node", "test-npm")
            );
            assert_eq!(lock_hash, LockHash::of(&fixture.lock_bytes).hex());
            assert!(omit_optional);
        }
        other => panic!("{other:?}"),
    }
    assert!(
        fixture.staging_left().is_empty(),
        "{:?}",
        fixture.staging_left()
    );
    let log = std::fs::read_to_string(fixture.log_path()).expect("log");
    assert!(log.contains("## npm cache add 1/1: exit 0"), "{log}");
    assert!(log.contains("## npm ci: exit 0"), "{log}");
}

/// The decisive test of ADR-0469's offline boundary: the tarballs come from the local server, which is not
/// registry.npmjs.org, and npm is given a tripwire registry on another port. npm installs from the seeded cache only
/// because `--replace-registry-host=always` makes every lock URL registry-mediated; a tripwire connection would fail
/// the install, so a success means none.
#[test]
fn a_lock_on_a_non_npmjs_registry_installs_from_the_seeded_cache_with_no_tripwire_connection() {
    let fixture = Fixture::standard("other-registry");
    let seams = NpmSeams::default();
    fixture
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect("install");
    let spawns = spawned(&seams);
    assert_eq!(spawns.len(), 2, "{spawns:?}");
    assert_eq!(spawns[0][..2], ["cache", "add"]);
    assert_eq!(spawns[1][0], "ci");
    for args in &spawns {
        assert!(
            args.iter().any(|a| a == "--replace-registry-host=always"),
            "{args:?}"
        );
        assert!(args.iter().any(|a| a == "--offline"), "{args:?}");
    }
    for port in registry_ports(&spawns) {
        assert_ne!(
            port,
            fixture.server.port(),
            "the tripwire is not the download origin"
        );
    }
    // Two tarballs, each fetched once by the store; npm asked the server for nothing.
    assert_eq!(fixture.server.connections(), 2);
}

/// ADR-0469: GC keeps the folder of the lock the plugin host hashed; a lockfile changed since then would install into a
/// folder GC was not told to keep.
#[test]
fn a_lockfile_changed_since_the_plugin_host_read_it_is_refused_before_any_download() {
    let mut fixture = Fixture::standard("lock-changed");
    fixture.expected_lock = LockHash::of(b"the lock the plugin host read");
    let seams = NpmSeams::default();
    let e = fixture
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect_err("changed lock");
    assert!(matches!(e, NpmError::LockChanged), "{e:?}");
    assert_eq!(fixture.server.connections(), 0, "nothing fetched");
    assert!(spawned(&seams).is_empty());
    assert!(!fixture.final_dir().exists());
    assert!(fixture.staging_left().is_empty());
}

#[test]
fn a_tampered_tarball_fails_in_our_fetcher_and_npm_never_starts() {
    let mut pkgs = standard();
    let good = pkgs[1].clone();
    pkgs[1].bytes = tgz("helper", &[], &[], &[("evil.js", "1")]);
    let server = serve(&pkgs);
    let lock = lock_json(
        &server.base(),
        &[pkgs[0].clone(), good],
        &[("adapter", "^1.0.0")],
    );
    let fixture = Fixture::new(
        "tampered",
        server,
        package_json(&[("adapter", "^1.0.0")]),
        lock,
        BIN,
        true,
    );
    let seams = NpmSeams::default();
    let e = fixture
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect_err("tampered");
    match &e {
        NpmError::Fetch(fetch) => {
            assert_eq!(fetch.failure(), &FetchFailure::HashMismatch);
            assert_eq!(fetch.label(), Some("node_modules/helper@1.0.0"));
        }
        other => panic!("{other:?}"),
    }
    assert!(spawned(&seams).is_empty());
    assert!(!fixture.final_dir().exists());
    assert!(fixture.staging_left().is_empty());
}

/// Builds an adapter's `package.json` and lock for a registry base URL.
type PairFor = Box<dyn Fn(&str) -> (Value, Value)>;

#[test]
fn a_git_or_url_spec_is_refused_before_npm_runs() {
    let pkgs = standard();
    let with_helper = |resolved: &'static str| {
        move |base: &str| {
            let mut lock = lock_json(base, &standard(), &[("adapter", "^1.0.0")]);
            lock["packages"]["node_modules/helper"]["resolved"] = json!(resolved);
            (package_json(&[("adapter", "^1.0.0")]), lock)
        }
    };
    let hosted = |base: &str| {
        (
            package_json(&[("adapter", "github:o/r")]),
            lock_json(base, &standard(), &[("adapter", "github:o/r")]),
        )
    };
    let cases: [(&str, PairFor); 3] = [
        (
            "git",
            Box::new(with_helper("git+https://github.com/o/r.git#abc")),
        ),
        (
            "foreign",
            Box::new(with_helper("https://example.com/helper/-/helper-1.0.0.tgz")),
        ),
        ("hosted", Box::new(hosted)),
    ];
    for (what, make) in cases {
        let server = serve(&pkgs);
        let (manifest, lock) = make(&server.base());
        let fixture = Fixture::new("refused", server, manifest, lock, BIN, true);
        let seams = NpmSeams::default();
        let e = fixture
            .install_with(&seams, &Cancel::new(), &SystemClock)
            .expect_err(what);
        let refused = match &e {
            NpmError::Refused(refusal) => refusal.clone(),
            other => panic!("{what}: {other:?}"),
        };
        match what {
            "git" => assert!(matches!(refused, NpmRefusal::Git { .. }), "{refused:?}"),
            "foreign" => assert!(
                matches!(refused, NpmRefusal::ForeignOrigin { .. }),
                "{refused:?}"
            ),
            _ => assert!(
                matches!(refused, NpmRefusal::DependencySpec { .. }),
                "{refused:?}"
            ),
        }
        assert!(spawned(&seams).is_empty(), "{what}");
        assert_eq!(fixture.server.connections(), 0, "{what}: nothing fetched");
    }
}

/// Builds a git stand-in that records each call to `record` — npm runs `--git` directly, so it must be an executable.
fn recording_git(dir: &Path, record: &Path) -> PathBuf {
    let source = dir.join("fake_git.rs");
    std::fs::write(
        &source,
        format!(
            "fn main() {{ let _ = std::fs::write({:?}, format!(\"{{:?}}\", std::env::args().collect::<Vec<_>>())); std::process::exit(1) }}\n",
            record.to_str().expect("utf-8 path")
        ),
    )
    .expect("fake git source");
    let exe = dir.join(format!("fake-git{}", std::env::consts::EXE_SUFFIX));
    let rustc =
        Path::new(env!("CARGO")).with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
    let rustc = if rustc.is_file() {
        rustc
    } else {
        PathBuf::from("rustc")
    };
    let status = Command::new(rustc)
        .arg(&source)
        .arg("-o")
        .arg(&exe)
        .status()
        .expect("rustc");
    assert!(status.success(), "fake git built");
    exe
}

/// The pair as bytes npm can be handed in place of the validated one.
fn pair_bytes(manifest: &Value, lock: &Value) -> (Vec<u8>, Vec<u8>) {
    (
        serde_json::to_vec_pretty(manifest).expect("package json"),
        serde_json::to_vec_pretty(lock).expect("lock json"),
    )
}

#[test]
fn a_git_or_url_spec_past_validation_fails_in_npm_without_network_or_git() {
    const GIT: &str = "git+ssh://git@github.com/o/r.git#0123456789abcdef0123456789abcdef01234567";
    let cases: [(&str, &str, &str, &str); 3] = [
        ("git entry", "node_modules/helper", GIT, "^1.0.0"),
        // A tarball the store never fetched: its integrity is not the seeded one.
        (
            "url entry",
            "node_modules/helper",
            "https://example.com/helper/-/helper-1.0.0.tgz",
            "^1.0.0",
        ),
        (
            "hosted shorthand",
            "node_modules/adapter",
            GIT,
            "github:o/r",
        ),
    ];
    for (what, path, resolved, root) in cases {
        let mut fixture = Fixture::standard("past-validation");
        let base = fixture.server.base();
        let mut lock = lock_json(&base, &standard(), &[("adapter", root)]);
        lock["packages"][path]["resolved"] = json!(resolved);
        if what == "url entry" {
            lock["packages"][path]["integrity"] = json!(sri(b"never fetched"));
        }
        let record = fixture.scratch.0.join("git-calls.txt");
        let seams = NpmSeams {
            git: Some(recording_git(&fixture.scratch.0, &record)),
            npm_reads: Some(pair_bytes(&package_json(&[("adapter", root)]), &lock)),
            ..NpmSeams::default()
        };
        fixture.tool = node_tool();
        let e = fixture
            .install_with(&seams, &Cancel::new(), &SystemClock)
            .expect_err(what);
        // npm's own failure — a tripwire connection would be `Network`.
        assert!(
            matches!(e, NpmError::Exit { phase: "ci", .. }),
            "{what}: {e}"
        );
        assert!(!record.exists(), "{what}: git was called");
        // Only the store's own downloads of the validated pair's two tarballs.
        assert_eq!(fixture.server.connections(), 2, "{what}");
        assert!(!fixture.final_dir().exists(), "{what}");
    }
}

#[test]
fn a_tripwire_connection_fails_the_install_and_ends_npm() {
    let mut fixture = Fixture::standard("tripwire");
    fixture.fake_npm(
        "const registry = process.argv.find(a => a.startsWith('--registry=')).slice('--registry='.length);\n\
         require('http').get(registry + 'helper', () => {}).on('error', () => {});\n\
         setInterval(() => {}, 1000);\n",
    );
    let seams = NpmSeams::default();
    let e = fixture
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect_err("tripwire");
    assert!(matches!(e, NpmError::Network), "{e}");
    assert_eq!(e.to_string(), "npm tried the network");
    for pid in pids(&seams) {
        assert!(
            wait_until(HANG_GUARD, || !pid_alive(pid)),
            "npm {pid} ended"
        );
    }
    assert!(fixture.staging_left().is_empty());
}

#[test]
fn a_tarball_left_out_of_the_cache_fails_npm_closed() {
    let fixture = Fixture::standard("unseeded");
    let seams = NpmSeams {
        unseeded: Some(0),
        ..NpmSeams::default()
    };
    let e = fixture
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect_err("unseeded");
    match &e {
        NpmError::Exit {
            phase,
            codes,
            entries,
            ..
        } => {
            assert_eq!(*phase, "ci");
            assert_eq!(codes, &["ENOTCACHED"]);
            // The lock entry npm named, by the store's own label; npm's URL is not shown.
            assert_eq!(entries, &["node_modules/adapter@1.0.0"]);
            assert!(!e.to_string().contains("/adapter/-/"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    assert!(!fixture.final_dir().exists());
}

#[test]
fn a_lock_that_declares_a_bundled_child_is_refused_before_npm_runs() {
    let pkgs = standard();
    let server = serve(&pkgs);
    let mut lock = lock_json(&server.base(), &pkgs, &[("adapter", "^1.0.0")]);
    lock["packages"]["node_modules/adapter/node_modules/bundled"] =
        json!({ "version": "1.0.0", "inBundle": true });
    let fixture = Fixture::new(
        "bundled",
        server,
        package_json(&[("adapter", "^1.0.0")]),
        lock,
        BIN,
        true,
    );
    let seams = NpmSeams::default();
    let e = fixture
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect_err("bundled");
    assert!(
        matches!(&e, NpmError::Refused(NpmRefusal::EntryKey { key, .. }) if key == "inBundle"),
        "{e:?}"
    );
    assert!(spawned(&seams).is_empty());
}

#[test]
fn an_extra_package_json_dependency_is_refused_and_fails_closed_offline_past_validation() {
    let pkgs = standard();
    let manifest_extra = || package_json(&[("adapter", "^1.0.0"), ("left-pad", "^1.0.0")]);
    let server = serve(&pkgs);
    let lock = lock_json(&server.base(), &pkgs, &[("adapter", "^1.0.0")]);
    let fixture = Fixture::new("extra-dep", server, manifest_extra(), lock, BIN, true);
    let e = fixture.install().expect_err("extra dependency");
    assert!(
        matches!(e, NpmError::Refused(NpmRefusal::DependencyMismatch)),
        "{e:?}"
    );

    let extra = Fixture::standard("extra-dep-past");
    let seams = NpmSeams {
        npm_reads: Some(pair_bytes(
            &manifest_extra(),
            &lock_json(&extra.server.base(), &pkgs, &[("adapter", "^1.0.0")]),
        )),
        ..NpmSeams::default()
    };
    let e = extra
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect_err("extra dependency past validation");
    assert!(matches!(e, NpmError::Exit { phase: "ci", .. }), "{e}");
    assert!(!extra.final_dir().exists());
}

#[test]
fn a_missing_bin_fails_and_leaves_no_install() {
    let pkgs = standard();
    let server = serve(&pkgs);
    let lock = lock_json(&server.base(), &pkgs, &[("adapter", "^1.0.0")]);
    let fixture = Fixture::new(
        "no-bin",
        server,
        package_json(&[("adapter", "^1.0.0")]),
        lock,
        "node_modules/adapter/dist/missing.js",
        true,
    );
    let e = fixture.install().expect_err("missing bin");
    assert_eq!(
        e.to_string(),
        "the install has no node_modules/adapter/dist/missing.js"
    );
    assert!(!fixture.final_dir().exists());
    assert!(fixture.staging_left().is_empty());
}

/// A fake npm that starts a grandchild, records both pids (written whole, then renamed) and never exits.
fn hanging_npm(fixture: &mut Fixture) -> PathBuf {
    let pids = fixture.scratch.0.join("pids.txt");
    fixture.fake_npm(&format!(
        "const fs = require('fs');\n\
         const grandchild = require('child_process').spawn(process.execPath, ['-e', 'setInterval(() => {{}}, 1000)'], {{ stdio: 'ignore' }});\n\
         fs.writeFileSync({tmp:?}, process.pid + ' ' + grandchild.pid);\n\
         fs.renameSync({tmp:?}, {done:?});\n\
         setInterval(() => {{}}, 1000);\n",
        tmp = pids.with_extension("tmp").to_str().unwrap(),
        done = pids.to_str().unwrap(),
    ));
    pids
}

fn read_pids(path: &Path) -> Option<Vec<u32>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.split_whitespace()
            .map(|p| p.parse().expect("pid"))
            .collect(),
    )
}

#[test]
fn a_timeout_kills_and_reaps_the_whole_tree() {
    let mut fixture = Fixture::standard("timeout");
    let pids_file = hanging_npm(&mut fixture);
    let clock = ManualClock::new();
    let cancel = Cancel::new();
    let outcome = std::thread::scope(|s| {
        let install = s.spawn(|| fixture.install_with(&NpmSeams::default(), &cancel, &clock));
        let started = wait_until(HANG_GUARD, || pids_file.exists());
        // The deadline was taken before npm started, so this passes it. On a guard expiry the cancel ends the install
        //   too, so the join below cannot hang.
        clock.advance(NPM_TIMEOUT);
        if !started {
            cancel.cancel();
        }
        (started, install.join().expect("install thread"))
    });
    let (started, outcome) = outcome;
    assert!(started, "npm and its child started");
    assert!(matches!(outcome, Err(NpmError::Timeout)), "{outcome:?}");
    let pids = read_pids(&pids_file).expect("pids");
    assert_eq!(pids.len(), 2);
    for pid in pids {
        assert!(wait_until(HANG_GUARD, || !pid_alive(pid)), "{pid} ended");
    }
    assert!(fixture.staging_left().is_empty());
}

#[test]
fn a_cancel_kills_and_reaps_the_whole_tree() {
    let mut fixture = Fixture::standard("cancel");
    let pids_file = hanging_npm(&mut fixture);
    let cancel = Cancel::new();
    let outcome = std::thread::scope(|s| {
        let install = s.spawn(|| fixture.install_with(&NpmSeams::default(), &cancel, &SystemClock));
        // Cancelled whether or not the guard expired, so the join below cannot hang.
        let started = wait_until(HANG_GUARD, || pids_file.exists());
        cancel.cancel();
        (started, install.join().expect("install thread"))
    });
    let (started, outcome) = outcome;
    assert!(started, "npm and its child started");
    assert!(matches!(outcome, Err(NpmError::Cancelled)), "{outcome:?}");
    for pid in read_pids(&pids_file).expect("pids") {
        assert!(wait_until(HANG_GUARD, || !pid_alive(pid)), "{pid} ended");
    }
    // A cancel stops the staging removal too: what is left is that one staging folder, for the store's start sweep.
    let left = fixture.staging_left();
    assert!(
        left.len() <= 1 && left.iter().all(|n| n.starts_with("npm-")),
        "{left:?}"
    );
}

/// Reads the start time once (the deadline), then a time past the deadline on every later read.
struct PastDeadlineAfterFirstRead {
    start: std::time::Instant,
    reads: AtomicUsize,
}

impl Clock for PastDeadlineAfterFirstRead {
    fn now(&self) -> std::time::Instant {
        match self.reads.fetch_add(1, Ordering::SeqCst) {
            0 => self.start,
            _ => self.start + NPM_TIMEOUT,
        }
    }
}

#[test]
fn a_phase_that_would_start_after_the_deadline_fails_with_the_timeout_and_never_starts() {
    let fixture = Fixture::standard("late-phase");
    let clock = PastDeadlineAfterFirstRead {
        start: std::time::Instant::now(),
        reads: AtomicUsize::new(0),
    };
    let seams = NpmSeams::default();
    let e = fixture
        .install_with(&seams, &Cancel::new(), &clock)
        .expect_err("late");
    assert!(matches!(e, NpmError::Timeout), "{e}");
    assert!(spawned(&seams).is_empty(), "npm started");
}

/// Every file under the one staging folder a kept install left; panics when there is none.
fn kept_staging_files(fixture: &Fixture) -> Vec<PathBuf> {
    let left = fixture.staging_left();
    assert_eq!(left.len(), 1, "the kept staging folder: {left:?}");
    let mut pending = vec![fixture.store().tmp_dir().join(&left[0])];
    let mut files = Vec::new();
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(std::fs::read_dir(&path).unwrap().map(|e| e.unwrap().path()));
        } else {
            files.push(path);
        }
    }
    assert!(!files.is_empty(), "the staging folder was kept");
    files
}

#[test]
fn npm_output_is_deleted_before_the_staging_folder_is_removed() {
    let mut fixture = Fixture::standard("raw-output");
    fixture.fake_npm(
        "console.error('npm error https://registry.example/RAWSECRET/pkg.tgz');\nprocess.exit(1);\n",
    );
    let keep = NpmSeams {
        keep_staging: true,
        ..NpmSeams::default()
    };
    fixture
        .install_with(&keep, &Cancel::new(), &SystemClock)
        .expect_err("the fake npm exits 1");
    for path in kept_staging_files(&fixture) {
        assert_ne!(
            path.file_name().unwrap(),
            "npm-output.txt",
            "{}",
            path.display()
        );
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        assert!(
            !text.contains("RAWSECRET"),
            "{} holds npm's raw output",
            path.display()
        );
    }

    // The real npm, failing on a URL: neither its output nor a debug log of its own is left behind.
    let fixture = Fixture::standard("raw-output-npm");
    let keep = NpmSeams {
        keep_staging: true,
        unseeded: Some(0),
        ..NpmSeams::default()
    };
    fixture
        .install_with(&keep, &Cancel::new(), &SystemClock)
        .expect_err("unseeded");
    for path in kept_staging_files(&fixture) {
        let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        assert!(
            !text.contains("only-if-cached"),
            "{} holds npm's output",
            path.display()
        );
    }
}

/// A tarball whose own `package.json` names a dependency its lock entry does not: npm installs from the lock and never
/// asks anyone for the stray name.
#[test]
fn a_dependency_only_a_tarballs_own_manifest_names_reaches_no_network() {
    let mut pkgs = standard();
    pkgs[1].bytes = tgz("helper", &[("left-pad", "^1.0.0")], &[], &[]);
    let server = serve(&pkgs);
    let lock = lock_json(&server.base(), &pkgs, &[("adapter", "^1.0.0")]);
    let fixture = Fixture::new(
        "nested-manifest",
        server,
        package_json(&[("adapter", "^1.0.0")]),
        lock,
        BIN,
        true,
    );
    // Measured: npm ci builds the tree from the lock alone, so the install succeeds without the stray name; a tripwire
    //   connection would have failed it, and the server served only the lock's two tarballs.
    let dir = fixture.install().expect("install");
    assert!(!dir.join("node_modules/left-pad").exists());
    assert_eq!(fixture.server.connections(), 2);
}

#[test]
fn a_tree_attach_or_start_failure_leaves_no_process() {
    for fault in [TreeFault::Attach, TreeFault::Start] {
        let mut fixture = Fixture::standard("tree-fault");
        let ran = fixture.scratch.0.join("ran.txt");
        fixture.fake_npm(&format!(
            "require('fs').writeFileSync({:?}, 'ran');\nsetInterval(() => {{}}, 1000);\n",
            ran.to_str().unwrap()
        ));
        let seams = NpmSeams {
            tree_fault: Some(fault),
            ..NpmSeams::default()
        };
        let e = fixture
            .install_with(&seams, &Cancel::new(), &SystemClock)
            .expect_err("fault");
        assert!(matches!(e, NpmError::Start(_)), "{fault:?}: {e}");
        let pids = pids(&seams);
        assert_eq!(pids.len(), 1, "{fault:?}");
        // Reaped before the error returned: nothing left to wait for.
        assert!(!pid_alive(pids[0]), "{fault:?}: npm {} left", pids[0]);
        // Launched suspended on Windows, so it never ran; elsewhere the launch is not suspended.
        if cfg!(windows) {
            assert!(!ran.exists(), "{fault:?}: npm ran");
        }
    }
}

#[test]
fn omit_optional_false_fetches_the_host_matching_optional_entries_and_installs_them() {
    let host = host();
    let mut here = pkg("opt-here", &[], &[]);
    here.optional = true;
    here.os = vec![host.os.clone()];
    here.cpu = vec![host.cpu.clone()];
    let mut elsewhere = pkg("opt-elsewhere", &[], &[]);
    elsewhere.optional = true;
    elsewhere.os = vec!["aix".into()];
    let optional_deps = [("opt-here", "^1.0.0"), ("opt-elsewhere", "^1.0.0")];
    let mut adapter = pkg("adapter", &[], &[("dist/index.js", "1")]);
    adapter.optional_deps = optional_deps.to_vec();
    adapter.bytes = tgz("adapter", &[], &optional_deps, &[("dist/index.js", "1")]);
    let pkgs = vec![adapter, here, elsewhere];

    for omit in [false, true] {
        let server = serve(&pkgs);
        let lock = lock_json(&server.base(), &pkgs, &[("adapter", "^1.0.0")]);
        let fixture = Fixture::new(
            "optional",
            server,
            package_json(&[("adapter", "^1.0.0")]),
            lock,
            BIN,
            omit,
        );
        let seams = NpmSeams::default();
        let dir = fixture
            .install_with(&seams, &Cancel::new(), &SystemClock)
            .expect("install");
        let paths = fixture.server.paths();
        assert!(paths.contains(&url_path("adapter")), "{paths:?}");
        assert_eq!(
            paths.contains(&url_path("opt-here")),
            !omit,
            "omit {omit}: {paths:?}"
        );
        assert!(!paths.contains(&url_path("opt-elsewhere")), "{paths:?}");
        let ci = spawned(&seams).pop().expect("ci");
        assert_eq!(ci.iter().any(|a| a == "--omit=optional"), omit, "{ci:?}");
        assert_eq!(
            dir.join("node_modules/opt-here/index.js").is_file(),
            !omit,
            "omit {omit}"
        );
        assert!(!dir.join("node_modules/opt-elsewhere").exists());
    }
}

#[test]
fn the_child_env_holds_only_the_allow_list() {
    let mut fixture = Fixture::standard("env");
    let dump = fixture.scratch.0.join("env.json");
    let preload_ran = fixture.scratch.0.join("preload-ran.txt");
    let preload = fixture.scratch.0.join("preload.js");
    std::fs::write(
        &preload,
        format!(
            "require('fs').writeFileSync({:?}, 'ran');\n",
            preload_ran.to_str().unwrap()
        ),
    )
    .unwrap();
    fixture.fake_npm(&format!(
        "require('fs').writeFileSync({:?}, JSON.stringify(process.env));\nprocess.exit(1);\n",
        dump.to_str().unwrap()
    ));
    let mut require = OsString::from("--require ");
    require.push(&preload);
    for (name, value) in [
        ("ENGRAM_TOKEN", OsString::from("engram-secret")),
        ("NODE_OPTIONS", require),
        ("npm_config_registry", "http://127.0.0.1:1/".into()),
        ("HTTPS_PROXY", "http://127.0.0.1:1".into()),
        ("http_proxy", "http://127.0.0.1:1".into()),
        ("npm_config_https_proxy", "http://127.0.0.1:1".into()),
        ("NODE_EXTRA_CA_CERTS", "ca.pem".into()),
        ("GIT_SSH_COMMAND", "ssh".into()),
    ] {
        fixture.env.push((name.into(), value));
    }
    let e = fixture.install().expect_err("the fake npm exits 1");
    assert!(
        matches!(
            e,
            NpmError::Exit {
                phase: "cache add",
                ..
            }
        ),
        "{e}"
    );
    let env: Map<String, Value> =
        serde_json::from_slice(&std::fs::read(&dump).expect("env dump")).unwrap();
    let names: Vec<String> = env.keys().map(|k| k.to_ascii_lowercase()).collect();
    for absent in [
        "engram_token",
        "node_options",
        "npm_config_registry",
        "https_proxy",
        "node_extra_ca_certs",
        "git_ssh_command",
    ] {
        assert!(
            !names.contains(&absent.to_owned()),
            "{absent} reached npm: {names:?}"
        );
    }
    assert!(names.contains(&"path".to_owned()), "{names:?}");
    // Every name npm saw is on the allow list — this test process's own variables (CARGO_*, RUST_*, …) included.
    let allowed: Vec<String> = CHILD_ENV.iter().map(|n| n.to_ascii_lowercase()).collect();
    for name in &names {
        assert!(allowed.contains(name), "{name} reached npm");
    }
    assert!(!preload_ran.exists(), "NODE_OPTIONS preloaded a script");
}

#[test]
fn a_user_npmrc_with_allow_file_none_and_a_bogus_registry_breaks_neither_phase() {
    let mut fixture = Fixture::standard("user-npmrc");
    let home = fixture.scratch.0.join("home");
    std::fs::create_dir_all(&home).unwrap();
    // `dry-run` is no flag of ours: were this file read, the install would come out empty.
    std::fs::write(
        home.join(".npmrc"),
        "allow-file=none\nregistry=http://127.0.0.1:1/\ndry-run=true\n",
    )
    .unwrap();
    fixture.env.retain(|(name, _)| {
        !["HOME", "USERPROFILE"]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
    });
    fixture.env.push(("HOME".into(), home.clone().into()));
    fixture.env.push(("USERPROFILE".into(), home.into()));
    let dir = fixture.install().expect("install");
    assert!(dir.join(BIN).is_file());
}

#[test]
fn npm_output_never_reaches_the_reason_or_the_log_but_its_error_code_does() {
    let mut fixture = Fixture::standard("npm-text");
    fixture.fake_npm(
        "console.error('npm error 401 https://user:s3cret@registry.example/TOKENPATH/pkg/-/pkg-1.0.0.tgz');\n\
         console.error('npm error //registry.example/:_authToken=npm_SECRETTOKEN \"_auth\": \"QUJD REVG\"');\n\
         console.log('npm error code ENOTCACHED');\n\
         process.exit(1);\n",
    );
    let e = fixture.install().expect_err("the fake npm exits 1");
    let reason = e.to_string();
    let log = std::fs::read_to_string(fixture.log_path()).expect("log");
    for text in [reason.as_str(), log.as_str()] {
        for secret in [
            "s3cret",
            "TOKENPATH",
            "registry.example",
            "npm_SECRETTOKEN",
            "QUJD",
            "REVG",
            "401",
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        assert!(text.contains("ENOTCACHED"), "{text}");
    }
    assert_eq!(reason, "npm cache add failed (exit 1); codes: ENOTCACHED");
}

/// Ends, when dropped, every process the pid file listed that still runs — whatever the test's outcome. ★The start times are read by a
///   thread as the pids appear, not at the drop★: by then the install may have ended a listed process and the OS given its pid to
///   another one. Each one alone, not its descendants: the listed grandchildren start none, and a tree walked by parent pids also
///   reaches unrelated processes.
struct EndListed {
    stop: Arc<AtomicBool>,
    watcher: Option<std::thread::JoinHandle<Vec<(u32, u64)>>>,
}

impl EndListed {
    /// Watches `pid_file`, which need not exist yet. A pid whose process is gone when it is read has nothing to end.
    fn watch(pid_file: PathBuf) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let watcher = std::thread::spawn(move || {
            let mut read = 0;
            let mut listed = Vec::new();
            loop {
                let last = stopping.load(Ordering::Acquire);
                let pids = read_pids(&pid_file).unwrap_or_default();
                for &pid in pids.iter().skip(read) {
                    listed.extend(process_creation_time(pid).map(|start| (pid, start)));
                }
                read = read.max(pids.len());
                if last {
                    return listed;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        Self {
            stop,
            watcher: Some(watcher),
        }
    }
}

impl Drop for EndListed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let Some(Ok(listed)) = self.watcher.take().map(|watcher| watcher.join()) else {
            return;
        };
        for (pid, start) in listed {
            let _ = terminate_if_same(pid, start);
        }
    }
}

/// A fake npm that starts a grandchild, appends its pid to a file both phases share and exits 0 at once. Detached, as
/// Node otherwise puts a child in a job of its own that ends it when Node exits (libuv on Windows) — that would end the
/// grandchild whatever the install does.
#[test]
fn a_descendant_left_after_a_normal_exit_is_ended_before_the_phase_returns() {
    let mut fixture = Fixture::standard("left-descendant");
    let pid_file = fixture.scratch.0.join("grandchildren.txt");
    let _end = EndListed::watch(pid_file.clone());
    fixture.fake_npm(&format!(
        "const fs = require('fs');\n\
         const grandchild = require('child_process').spawn(process.execPath, ['-e', 'setInterval(() => {{}}, 1000)'], {{ stdio: 'ignore', detached: true }});\n\
         grandchild.unref();\n\
         fs.appendFileSync({file:?}, grandchild.pid + ' ');\n\
         process.exit(0);\n",
        file = pid_file.to_str().unwrap(),
    ));
    // Both phases run the fake; the install then misses its bin.
    let e = fixture.install().expect_err("no bin");
    assert!(matches!(e, NpmError::MissingBin(_)), "{e}");
    let grandchildren = read_pids(&pid_file).expect("grandchild pids");
    assert_eq!(grandchildren.len(), 2, "one per phase");
    // Windows ends the rest of the tree after the root's exit; on POSIX a reaped root's group is not signalled
    //   (TreeRoot::end_after_exit), so there the grandchildren are ended only by `EndListed`.
    if cfg!(windows) {
        for pid in grandchildren {
            assert!(!pid_alive(pid), "the grandchild {pid} outlived its phase");
        }
    }
}

#[test]
fn a_malformed_integrity_is_refused() {
    let pkgs = standard();
    let server = serve(&pkgs);
    let mut lock = lock_json(&server.base(), &pkgs, &[("adapter", "^1.0.0")]);
    lock["packages"]["node_modules/helper"]["integrity"] = json!("sha512-AAAA");
    let fixture = Fixture::new(
        "integrity",
        server,
        package_json(&[("adapter", "^1.0.0")]),
        lock,
        BIN,
        true,
    );
    let seams = NpmSeams::default();
    let e = fixture
        .install_with(&seams, &Cancel::new(), &SystemClock)
        .expect_err("malformed");
    assert!(
        matches!(e, NpmError::Refused(NpmRefusal::MalformedSha512 { .. })),
        "{e:?}"
    );
    assert!(spawned(&seams).is_empty());
}

#[test]
fn an_adapter_folder_linked_outside_the_plugin_is_refused() {
    let fixture = Fixture::standard("linked");
    let outside = fixture.scratch.0.join("outside");
    std::fs::rename(fixture.source(), &outside).unwrap();
    engram_dashboard_platform::fs::link_dir(&outside, &fixture.source()).expect("link");
    let e = fixture.install().expect_err("linked");
    match &e {
        NpmError::Source { why, .. } => assert_eq!(why, "resolves outside the plugin folder"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fixture.server.connections(), 0);
    let _ = engram_dashboard_platform::fs::unlink_dir(&fixture.source());
}

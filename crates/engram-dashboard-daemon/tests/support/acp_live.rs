//! The parts the live daemon lanes that run built-in chat over ACP share (`acp_chat_live`, `control_send`'s live cases,
//! `launch_kits_live`): the daemon's harness registry over the repo's `plugins\` (the built-in plugin, built by
//! `node scripts/build-plugins.mjs`) and the runtime store over the shared live data folder
//! (`engram-dashboard-agent/tests/support/live_data.rs`), filled by the first lane that needs it and reused — no download
//! per run — and the adapter's process tree as `Win32_Process` lists it (Windows only), found among this test process's own
//! descendants, its command lines printed masked.
// ADR-0475
// ADR-0488

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;

use engram_dashboard_agent::runtime::port::AdapterRuntime;
use engram_dashboard_agent::runtime::store::AdapterLaunch;
use engram_dashboard_base::logging::mask_secrets;
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_daemon::conn_port::FrameFanout;
use engram_dashboard_daemon::control::registry::ControlRegistry;
use engram_dashboard_daemon::harnesses::{DaemonBearers, RESERVED_IDS};
use engram_dashboard_daemon::runtime_wiring::{
    start_runtime, DaemonRuntime, RuntimeBoot, RuntimeHandle, RuntimeNeeds, RuntimePaths,
};
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, PluginFolders, PluginState, Trust,
};

#[path = "../../../engram-dashboard-agent/tests/support/live_data.rs"]
mod live_data;

/// How long the store may take to make the adapters usable (a download on the first run): a hang guard.
const INSTALL_GUARD: Duration = Duration::from_secs(15 * 60);

pub fn repo_root() -> PathBuf {
    dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .expect("the repository root")
}

/// The daemon's harness registry over the repo's `plugins\` as production builds it — only the built-in plugin trusted,
///   `control`'s live tokens as the secret check's source — its modules loaded. The wasm cache lives under the temp folder
///   across runs: a module compiles cold once (slow in a debug build), then loads from the cache. `root` holds the data side.
pub fn builtin_registry(root: &Path, control: &Arc<ControlRegistry>) -> Arc<HarnessRegistry> {
    // The guest's file imports (the shim follower's) are off unless the data root resolves.
    std::fs::create_dir_all(root).expect("the data root");
    let registry = Arc::new(HarnessRegistry::scan_reserving(
        &PluginFolders {
            install: Some(repo_root().join("plugins")),
            data: root.join("plugins"),
            data_root: root.to_path_buf(),
        },
        &RESERVED_IDS,
        Trust::BuiltinOnly,
    ));
    registry.set_live_bearers(Arc::new(DaemonBearers::new(control.clone(), String::new())));
    let cache = std::env::temp_dir().join("engram-acp-live-wasm-cache");
    registry.load_modules(&HostEngine::new(Some(&cache)).expect("the wasm engine"));
    for id in ["claude", "codex"] {
        assert_eq!(
            registry.get(id).map(|h| h.state()),
            Some(PluginState::Ready),
            "the built-in {id} harness — run: node scripts/build-plugins.mjs"
        );
    }
    registry
}

struct NoFanout;

impl FrameFanout for NoFanout {
    fn broadcast_text(&self, _text: String) {}
}

/// The store over the shared live data folder as the daemon wires it, with every adapter the registry demands usable.
pub fn shared_runtime(registry: &HarnessRegistry) -> (Arc<DaemonRuntime>, RuntimeHandle) {
    let data = live_data::shared_data_dir();
    let port = DaemonRuntime::new();
    let handle = start_runtime(
        RuntimePaths {
            root: data.join("runtime"),
            logs: data.join("logs"),
        },
        RuntimeBoot {
            host_lock: Some(repo_root().join("runtime.lock.toml")),
            prefetch: true,
            ..RuntimeBoot::off()
        },
        &port,
        Arc::new(NoFanout),
    );
    let needs = RuntimeNeeds::of(registry);
    let keys: Vec<_> = needs.demands.iter().map(|d| d.key.clone()).collect();
    handle.prefetch(needs);
    assert!(
        wait_until(INSTALL_GUARD, || keys
            .iter()
            .all(|k| port.launch(k).is_ok())),
        "the shared runtime's adapters are not usable: {:?}",
        keys.iter()
            .map(|k| port.launch(k).err())
            .collect::<Vec<_>>()
    );
    (port, handle)
}

/// The launch of `adapter` the store hands out.
pub fn adapter_launch(
    port: &DaemonRuntime,
    registry: &HarnessRegistry,
    adapter: &str,
) -> AdapterLaunch {
    let key = RuntimeNeeds::of(registry)
        .demands
        .into_iter()
        .map(|d| d.key)
        .find(|k| k.adapter() == adapter)
        .unwrap_or_else(|| panic!("no demand for {adapter}"));
    port.launch(&key).expect("a usable adapter")
}

// ── processes ────────────────────────────────────────────────────────────────────────────

/// One process as `Win32_Process` lists it. Its `Debug` prints the command line [`masked`].
#[derive(Clone)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub cmdline: String,
    pub created: u64,
}

impl std::fmt::Debug for Proc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proc")
            .field("pid", &self.pid)
            .field("ppid", &self.ppid)
            .field("name", &self.name)
            .field("cmdline", &masked(&self.cmdline))
            .finish()
    }
}

/// The FILETIME of the Unix epoch: 100 ns ticks from 1601-01-01 to 1970-01-01.
pub const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;

/// Now as a Windows FILETIME (100 ns ticks since 1601-01-01, UTC) — the unit of [`Proc::created`] and [`Snapshot`].
pub fn filetime_now() -> u64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the clock is after 1970");
    FILETIME_UNIX_EPOCH + (since.as_nanos() / 100) as u64
}

/// One `Win32_Process` listing and when it was taken: `from` is stamped right before the enumeration, `to` right after it
///   (FILETIME, by PowerShell's clock — the system clock [`filetime_now`] reads). Starting PowerShell, before `from`, is most
///   of a listing's time.
pub struct Snapshot {
    pub procs: Vec<Proc>,
    pub from: u64,
    pub to: u64,
}

/// How long one PowerShell process query may run before it is killed: a hang guard — a listing takes about 2 s, so a
///   query past it stalled (CIM can), and would hold the scene and the live run's lock with it.
const QUERY_GUARD: Duration = Duration::from_secs(120);

/// Runs `cmd` with its output piped and read on threads, killed when it has not exited within [`QUERY_GUARD`]: its output,
///   or what went wrong.
fn bounded_output(cmd: &mut Command) -> Result<Output, String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("did not start: {e}"))?;
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            bytes
        })
    };
    let stdout = read(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = read(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let mut status = Ok(None);
    let exited = wait_until(QUERY_GUARD, || {
        status = child.try_wait();
        !matches!(status, Ok(None))
    });
    if !exited {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("still running after {QUERY_GUARD:?}; killed"));
    }
    let status = status.map_err(|e| format!("could not be waited for: {e}"))?;
    Ok(Output {
        status: status.expect("exited"),
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

pub fn snapshot() -> Snapshot {
    // The first CIM query loads the module and connects; it runs before `from`, so the stamps bracket the enumeration only.
    let script = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $null = Get-CimInstance Win32_OperatingSystem; $from = [DateTime]::UtcNow.ToFileTimeUtc(); $all = Get-CimInstance Win32_Process | Select-Object ProcessId,ParentProcessId,Name,CommandLine,@{n='Created';e={$_.CreationDate.ToFileTimeUtc()}}; $to = [DateTime]::UtcNow.ToFileTimeUtc(); $from; $to; $all | ConvertTo-Json -Compress";
    let out = bounded_output(Command::new("powershell.exe").args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ]))
    .unwrap_or_else(|e| panic!("the process list query {e}"));
    let stdout = String::from_utf8_lossy(&out.stdout);
    let mut lines = stdout.lines();
    let mut stamp = |what: &str| {
        lines
            .next()
            .and_then(|l| l.trim().parse::<u64>().ok())
            .unwrap_or_else(|| {
                panic!(
                    "the process list has no {what} stamp: {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            })
    };
    let (from, to) = (stamp("start"), stamp("end"));
    let all: Value =
        serde_json::from_str(&lines.collect::<Vec<_>>().join("\n")).unwrap_or_else(|e| {
            panic!(
                "the process list is not JSON ({e}): {}",
                String::from_utf8_lossy(&out.stderr)
            )
        });
    let procs = all
        .as_array()
        .expect("an array")
        .iter()
        .map(|p| Proc {
            pid: p["ProcessId"].as_u64().unwrap_or(0) as u32,
            ppid: p["ParentProcessId"].as_u64().unwrap_or(0) as u32,
            name: p["Name"].as_str().unwrap_or_default().to_owned(),
            cmdline: p["CommandLine"].as_str().unwrap_or_default().to_owned(),
            created: p["Created"].as_u64().unwrap_or(0),
        })
        .collect();
    Snapshot { procs, from, to }
}

pub fn processes() -> Vec<Proc> {
    snapshot().procs
}

/// This test process and every process descended from it, parents first.
pub fn own_tree(all: &[Proc]) -> Vec<Proc> {
    let me = std::process::id();
    let own = all
        .iter()
        .find(|p| p.pid == me)
        .unwrap_or_else(|| panic!("this test process ({me}) is not in the process list"));
    tree(all, own)
}

/// The `node.exe` processes running the adapter's script among this test process's descendants ([`own_tree`]), oldest first —
///   a live run in another process runs the same script from the shared data folder and is never one of them.
pub fn adapter_roots(all: &[Proc], launch: &AdapterLaunch) -> Vec<Proc> {
    let script = launch.script.to_string_lossy().to_ascii_lowercase();
    let mut roots: Vec<Proc> = own_tree(all)
        .into_iter()
        .filter(|p| {
            p.name.eq_ignore_ascii_case("node.exe")
                && p.cmdline.to_ascii_lowercase().contains(&script)
        })
        .collect();
    roots.sort_by_key(|p| p.created);
    roots
}

/// The newest of [`adapter_roots`] — the launch's root.
pub fn adapter_root(all: &[Proc], launch: &AdapterLaunch) -> Option<Proc> {
    adapter_roots(all, launch).pop()
}

/// `p`'s ancestors as far as `all` holds them, its parent first; a listed parent created after its child is a reused pid and
///   ends the chain.
pub fn ancestors(all: &[Proc], p: &Proc) -> Vec<Proc> {
    let mut chain: Vec<Proc> = Vec::new();
    let mut at = p.clone();
    while let Some(parent) = all
        .iter()
        .find(|a| a.pid == at.ppid && a.created <= at.created && a.pid != at.pid)
    {
        if chain.iter().any(|c| c.pid == parent.pid) {
            break;
        }
        chain.push(parent.clone());
        at = parent.clone();
    }
    chain
}

/// Whether each of `pids` is in a job object — any job: `IsProcessInJob` without a job handle — or `None` when it cannot be
///   opened or asked. One PowerShell run that compiles a P/Invoke: for failure output, not for sampling.
pub fn in_job(pids: &[u32]) -> Vec<(u32, Option<bool>)> {
    let list = pids
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        r#"$k = Add-Type -PassThru -Name Probe -Namespace EngramLive -MemberDefinition '[DllImport("kernel32.dll")] public static extern IntPtr OpenProcess(uint access, bool inherit, uint pid); [DllImport("kernel32.dll")] public static extern bool IsProcessInJob(IntPtr process, IntPtr job, out bool result); [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr handle);'
foreach ($id in @({list})) {{ $h = $k::OpenProcess(0x1000, $false, $id); if ($h -eq [IntPtr]::Zero) {{ "$id ?" }} else {{ $r = $false; $ok = $k::IsProcessInJob($h, [IntPtr]::Zero, [ref]$r); [void]$k::CloseHandle($h); if ($ok) {{ "$id $r" }} else {{ "$id ?" }} }} }}"#
    );
    let encoded: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let answer = match bounded_output(Command::new("powershell.exe").args([
        "-NoProfile",
        "-NonInteractive",
        "-EncodedCommand",
        &base64::Engine::encode(&base64::engine::general_purpose::STANDARD, encoded),
    ])) {
        Ok(out) => {
            if !out.status.success() {
                eprintln!(
                    "the job probe failed ({}): {}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
        Err(e) => {
            eprintln!("the job probe {e}");
            String::new()
        }
    };
    pids.iter()
        .map(|pid| {
            let verdict = answer
                .lines()
                .filter_map(|line| line.trim().split_once(' '))
                .find(|(id, _)| *id == pid.to_string())
                .and_then(|(_, value)| match value {
                    "True" => Some(true),
                    "False" => Some(false),
                    _ => None,
                });
            (*pid, verdict)
        })
        .collect()
}

/// `root` and every descendant, parents first.
pub fn tree(all: &[Proc], root: &Proc) -> Vec<Proc> {
    let mut out = vec![root.clone()];
    let mut at = 0;
    while at < out.len() {
        let parent = out[at].clone();
        for p in all {
            if p.ppid == parent.pid
                && p.created >= parent.created
                && !out.iter().any(|o| o.pid == p.pid)
            {
                out.push(p.clone());
            }
        }
        at += 1;
    }
    out
}

/// The runs of at least 64 hex digits — the shape of an issued bearer — as byte ranges; with `digests` false, not one
///   right after `sha256:` (a codex hook trust entry).
pub fn hex_runs(text: &str, digests: bool) -> Vec<std::ops::Range<usize>> {
    let bytes = text.as_bytes();
    let mut runs = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_hexdigit() {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
            end += 1;
        }
        if end - start >= 64 && (digests || !text[..start].ends_with("sha256:")) {
            runs.push(start..end);
        }
        start = end;
    }
    runs
}

/// A command line as the test may print it: every 64-hex run masked — a `sha256:` digest too — and every `Bearer` value
///   (`mask_secrets`), cut to 240 characters — a regression that puts a bearer on a line must not print it.
pub fn masked(cmdline: &str) -> String {
    let mut out = String::with_capacity(cmdline.len());
    let mut copied = 0;
    for run in hex_runs(cmdline, true) {
        out.push_str(&cmdline[copied..run.start]);
        out.push_str("[64-hex]");
        copied = run.end;
    }
    out.push_str(&cmdline[copied..]);
    mask_secrets(&out).chars().take(240).collect()
}

/// The adapter's tree now (empty without an adapter root).
pub fn tree_of(launch: &AdapterLaunch) -> Vec<Proc> {
    let all = processes();
    adapter_root(&all, launch)
        .map(|root| tree(&all, &root))
        .unwrap_or_default()
}

pub fn named<'a>(members: &'a [Proc], name: &str) -> Vec<&'a Proc> {
    members
        .iter()
        .filter(|p| p.name.eq_ignore_ascii_case(name))
        .collect()
}

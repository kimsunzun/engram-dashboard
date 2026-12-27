//! Isolation harness — the stop path against a real daemon process, end to end. Subject: does one stop flight (`pc::daemon::shutdown::stop_flight` on production's ports — `daemon.json`, the ws dialer, the OS) make a live daemon exit gracefully: the stop handshake with the daemon's own version → `StopDaemon{force}` → the daemon's `shutdown_all` → self-exit. The single flight and the link around it are unit-tested in memory (`pc::daemon::shutdown` tests); this measures the wire and the process.
//! Also the app's quit right after it launched a daemon: the daemon half of `quit_app` leaves no process of a daemon that has not published (ADR-0445).
//! ENGRAM_DATA_DIR isolation (unlike the WMI path): this test spawns directly with `std::process::Command`, so the env is inherited and it is fully isolated to a temp folder — it does not touch the production `.engram-dev` (a direct spawn suffices for the stop round trip; WMI's detached nature is unrelated).
//! Run: `cargo build -p engram-dashboard-daemon --features runtime-fixtures`, then `cargo test -p engram-dashboard --test stop_smoke -- --ignored --test-threads=1` (skipped by `#[ignore]` in the default `cargo test` — needs the daemon exe + a real process; kept as a verification asset).
//! The daemon it runs must be a `runtime-fixtures` build (ADR-0469): only that build reads `ENGRAM_RUNTIME_PREFETCH=off`, which keeps
//! its runtime store from downloading anything. The exe is checked for the feature's marker before it is run — a plain or stale
//! build is refused unrun, so it never initialises a data folder or starts a download.

use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};

use engram_dashboard_daemon::runtime_wiring::{FIXTURE_MARKER, PREFETCH_ENV};
use engram_dashboard_lib::pc::app_exit::stop_before_exit;
use engram_dashboard_lib::pc::daemon::control::DaemonControl;
use engram_dashboard_lib::pc::daemon::link_stop::DaemonFileReader;
use engram_dashboard_lib::pc::daemon::shutdown::{
    stop_flight, OsProcess, StopOrigin, StopOutcome, StopPlan, StopPorts, TargetProcess,
};
use engram_dashboard_lib::pc::daemon::start::LaunchAdmission;
use engram_dashboard_lib::pc::discovery::{daemon_status, LaunchGate};
use engram_dashboard_platform::process::{process_creation_time, Presence, ProcessIdentity};
use engram_dashboard_transport::{Clock, SystemClock};

/// The daemon exe of the build this test belongs to = the one in the test exe's cargo profile folder (`<target root>/<profile>/`)
/// and nowhere else — a daemon copy beside the test exe, at the target root or above is never launched. pc::discovery::locate_daemon_exe's
///   candidates (next to current_exe · based on cwd) do not fit tests, so tests use this (production keeps locate_daemon_exe). The
///   test exe's depth under the profile folder is not assumed — cargo moved it from `deps/` to `build/<pkg>/<hash>/out/` in 1.100.
///   The path is returned whether or not the file exists, so the caller's `is_file` check reports a missing daemon; with no
///   target root found it names a folder that does not exist. Same rule as `test_daemon_exe` in `src/pc/discovery/tests.rs` — change
///   both together.
fn daemon_exe_path() -> PathBuf {
    let name = format!("engram-dashboard-daemon{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::current_exe().expect("current_exe");
    match cargo_profile_dir(&exe) {
        Some(profile) => profile.join(&name),
        None => exe
            .with_file_name("no-cargo-target-root-above-this-test")
            .join(&name),
    }
}

/// The cargo profile folder the test exe was built into: the target root is the nearest ancestor holding cargo's
/// `CACHEDIR.TAG` (whatever `--target-dir` named it), and the profile folder is that root's child on the exe's path.
/// `None` = no such ancestor.
fn cargo_profile_dir(exe: &Path) -> Option<&Path> {
    let root = exe
        .ancestors()
        .skip(1)
        .find(|dir| dir.join("CACHEDIR.TAG").is_file())?;
    exe.ancestors()
        .skip(1)
        .find(|dir| dir.parent() == Some(root))
}

/// How to build the daemon this test runs — a `runtime-fixtures` build ([`fixture_daemon`]).
const BUILD_LINE: &str = "cargo build -p engram-dashboard-daemon --features runtime-fixtures";

/// `exe` when it is a `runtime-fixtures` daemon build — the file holds the daemon's `FIXTURE_MARKER` bytes; otherwise why
/// not, with [`BUILD_LINE`]. The file is only read, never run: a plain or stale build would initialise a data folder and, not
/// reading `ENGRAM_RUNTIME_PREFETCH`, start downloading the runtime.
// ADR-0469
fn fixture_daemon(exe: &Path) -> Result<&Path, String> {
    let bytes = std::fs::read(exe).map_err(|e| {
        format!(
            "daemon exe not read ({}: {e}) — first run `{BUILD_LINE}`",
            exe.display()
        )
    })?;
    let marker = FIXTURE_MARKER.as_bytes();
    if bytes.windows(marker.len()).any(|window| window == marker) {
        Ok(exe)
    } else {
        Err(format!(
            "{} is not a runtime-fixtures build (a plain or stale daemon) — not run; first run `{BUILD_LINE}`",
            exe.display()
        ))
    }
}

/// The fixture daemon of this build, or a panic naming [`BUILD_LINE`] — before anything runs it.
fn checked_daemon_exe() -> PathBuf {
    let exe = daemon_exe_path();
    if let Err(why) = fixture_daemon(&exe) {
        panic!("{why}");
    }
    exe
}

/// Asks the daemon on `data_dir` for `runtime.status` on the command bus and returns its answer.
// ADR-0469
fn runtime_status(data_dir: &Path) -> serde_json::Value {
    use std::net::TcpStream;
    use tokio_tungstenite::tungstenite::{self, Message};

    let layout = engram_dashboard_lib::data_layout::DataLayout::new(data_dir);
    let info = engram_dashboard_protocol::DaemonInfo::parse(
        &std::fs::read(layout.daemon_file()).expect("daemon.json"),
    )
    .expect("a daemon record");
    // ADR-0395: the token is in this account's owner-only file, read after the record.
    let account = engram_dashboard_platform::account::current_account_id().expect("the account id");
    let token = std::fs::read_to_string(layout.token_file(&account)).expect("the token file");
    let stream = TcpStream::connect((info.host.as_str(), info.port)).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .expect("a read timeout");
    let (mut ws, _) =
        tungstenite::client(format!("ws://{}:{}", info.host, info.port), stream).expect("ws");
    let auth = serde_json::to_string(&engram_dashboard_protocol::handshake::AuthFrame::Auth {
        token: engram_dashboard_protocol::Secret::new(token),
        protocol_version: engram_dashboard_protocol::PROTOCOL_VERSION,
    })
    .unwrap();
    let request_id = serde_json::to_value(engram_dashboard_protocol::RequestId::new()).unwrap();
    let command = serde_json::json!({ "Command": { "envelope": {
        "name": "runtime.status", "request_id": request_id, "owner": "daemon", "proto_ver": 1, "args": {}
    } } });
    ws.send(Message::Text(auth.into())).unwrap();
    ws.send(Message::Text(command.to_string().into())).unwrap();
    loop {
        let Message::Text(text) = ws.read().expect("a frame") else {
            continue;
        };
        let event: serde_json::Value = serde_json::from_str(&text).expect("an event");
        if let Some(reply) = event.get("CommandReply") {
            assert_eq!(reply["reply"]["request_id"], request_id);
            let _ = ws.close(None);
            return reply["reply"]["outcome"]["Ok"].clone();
        }
    }
}

/// Waits until `daemon.json` names a pid that is in the OS — whatever its protocol version (`daemon_status` reports an incompatible record's pid too, only `alive` is false). The data folder is a fresh temp folder, so the record can only be the daemon this test started.
fn wait_published(data_dir: &Path, timeout: Duration) -> Option<u32> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Some(pid) = daemon_status(data_dir).pid.filter(|&pid| pid_running(pid)) {
            return Some(pid);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    None
}

/// Why tasklist instead of daemon_status (load-bearing): this test spawns the daemon directly with std::process, so the parent holds the Child's process HANDLE; as long as it is open, even after the daemon exits (code 0) OpenProcess+GetProcessTimes keeps returning a creation_time for the dead PID (Windows keeps the process object alive). tasklist shows only active processes, so it sees whether it actually exited regardless of the handle — an independent witness next to the stop path's own exit-code check.
#[cfg(windows)]
fn pid_running(pid: u32) -> bool {
    let out = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("run tasklist");
    let s = String::from_utf8_lossy(&out.stdout);
    s.contains(&format!("\"{pid}\""))
}

fn wait_pid_gone(pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !pid_running(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// Elsewhere the daemon this test spawned stays an unreaped child after it exits; platform liveness counts that zombie as gone.
#[cfg(not(windows))]
fn pid_running(pid: u32) -> bool {
    engram_dashboard_platform::process::pid_alive(pid)
}

/// Windows: `taskkill /T` also takes the daemon's tree; the held `Child` handle keeps its pid from being reused.
#[cfg(windows)]
fn kill_tree(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F", "/T"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

/// Elsewhere nothing beyond the `Child` handle's kill: a pid number is not signalled (once reaped it can be recycled), and this test
///   starts no agents under the daemon.
#[cfg(not(windows))]
fn kill_tree(_pid: u32) {}

/// RAII cleanup from spawn onward — even on an assertion failure/panic, reclaim the daemon this test spawned: the `Child` handle's
///   kill (it never signals a child already reaped), [`kill_tree`], then a wait so it does not stay a zombie until the test binary exits.
/// ★Only the spawned child★ — the pid a `daemon.json` names is never signalled on its own: a wrong record could name another live
///   process. The stop tests assert the published pid is the spawned one.
struct Guard {
    child: Child,
}

impl Drop for Guard {
    fn drop(&mut self) {
        let _ = self.child.kill();
        kill_tree(self.child.id());
        let _ = self.child.wait();
    }
}

/// What one stop against a real daemon showed.
struct Stopped {
    outcome: StopOutcome,
    published: u32,
    spawned: u32,
    gone: bool,
    exit: Option<std::process::ExitStatus>,
}

/// Where the daemon under test writes its endpoint record.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RecordAt {
    /// This app's layout (`DataLayout::daemon_file`).
    Current,
    /// The data folder root — daemons before the per-component layout (ADR-0264, which moves no old data), `v0.3.2` among them. This app never reads there, so the test copies the record to where it does.
    Root,
}

/// Copies a root-level record (a pre-ADR-0264 daemon's) to this app's location once it names a live pid.
fn adopt_root_record(data_dir: &Path, timeout: Duration) {
    let root = data_dir.join("daemon.json");
    let target = engram_dashboard_lib::data_layout::DataLayout::new(data_dir).daemon_file();
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let live = std::fs::read(&root).ok().filter(|bytes| {
            engram_dashboard_protocol::DaemonInfo::parse(bytes)
                .is_ok_and(|info| pid_running(info.pid))
        });
        if let Some(bytes) = live {
            std::fs::create_dir_all(target.parent().expect("a parent")).expect("the run folder");
            std::fs::write(&target, bytes).expect("the copied record");
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("no live record at {} within {timeout:?}", root.display());
}

/// Spawns `exe` on a temp data folder and runs one `User` stop flight against it.
fn stop_a_real_daemon(exe: &Path, record_at: RecordAt) -> Stopped {
    assert!(exe.is_file(), "daemon exe not found ({})", exe.display());
    let tmp = tempfile::tempdir().expect("create tempdir");
    let data_dir = tmp.path().to_path_buf();

    // The debug-build daemon is a console app — it inherits stdout/stderr so with RUST_LOG=debug an Auth rejection/parse failure is visible on the console.
    // ADR-0469: prefetch off — this build's runtime store installs nothing (an older daemon has no store and ignores it).
    let child = Command::new(exe)
        .env("ENGRAM_DATA_DIR", &data_dir)
        .env(PREFETCH_ENV, "off")
        .spawn()
        .expect("spawn the daemon");
    let spawned = child.id();
    let mut guard = Guard { child };

    if record_at == RecordAt::Root {
        adopt_root_record(&data_dir, Duration::from_secs(15));
    }
    let published = wait_published(&data_dir, Duration::from_secs(15)).unwrap_or_else(|| {
        panic!(
            "daemon did not publish daemon.json within 15s — check build/port/mutex (last status: {:?})",
            daemon_status(&data_dir)
        )
    });
    // ADR-0469: this app's daemon installs nothing under the test's environment.
    if record_at == RecordAt::Current {
        let status = runtime_status(&data_dir);
        assert_eq!(status["node"]["state"], "Unavailable", "{status}");
        assert_eq!(status["node"]["reason"], "prefetch off", "{status}");
    }

    let rt = tokio::runtime::Runtime::new().expect("a runtime for the stop flight");
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let outcome = rt.block_on(async {
        stop_flight(
            &StopPorts::local(&data_dir),
            &clock,
            StopPlan::User,
            clock.now(),
            &std::sync::OnceLock::new(),
        )
        .await
        .outcome
    });
    let gone = wait_pid_gone(published, Duration::from_secs(10));
    let exit = guard.child.try_wait().ok().flatten();
    eprintln!(
        "[stop_smoke] {} → outcome={outcome:?} published={published} spawned={spawned} gone={gone} exit={exit:?}",
        exe.display()
    );
    // The guard cleans up the child before tmp is deleted.
    drop(guard);
    Stopped {
        outcome,
        published,
        spawned,
        gone,
        exit,
    }
}

#[test]
#[ignore = "real-process stop path round trip — needs the daemon exe (manual integration)"]
fn stop_flight_makes_a_real_daemon_exit_gracefully() {
    let exe = checked_daemon_exe();
    let stopped = stop_a_real_daemon(&exe, RecordAt::Current);
    let exit = stopped.exit;
    assert_eq!(
        stopped.published, stopped.spawned,
        "the record names the daemon this test spawned"
    );
    assert_eq!(
        stopped.outcome,
        StopOutcome::Closed,
        "the daemon must stop gracefully — `Killed` means StopDaemon did not land, `Timeout` that it never exited \
         (RUST_LOG=debug on the daemon console). exit={exit:?}"
    );
    assert!(
        stopped.gone,
        "the daemon process must leave the OS. exit={exit:?}"
    );
    assert!(
        exit.is_some_and(|status| status.success()),
        "a graceful self-exit exits with 0: {exit:?}"
    );
}

/// TRD S21 trd-3-2-u5 §5 QA: the cross-version case — a shipped daemon of an older protocol (tag `v0.3.2`, protocol 6) accepts the stop handshake in its own version and exits. Measures the wire, not discovery: `v0.3.2` writes its record at the data folder root where this app does not look (ADR-0264 moved the record and moves no old data), so the test copies it over ([`RecordAt::Root`]).
/// The old daemon is not built here — building a tag needs its own checkout and build; point `ENGRAM_OLD_DAEMON_EXE` at an `engram-dashboard-daemon.exe` built from `v0.3.2`. Without it the test prints `SKIPPED` with that instruction and returns, having measured nothing (user decision 2026-11-09: the build is run only for changes to the stop handshake; the qa binding says when).
#[test]
#[ignore = "real-process cross-version stop — needs ENGRAM_OLD_DAEMON_EXE (v0.3.2 daemon exe)"]
fn stop_flight_makes_an_older_daemon_exit() {
    let Some(exe) = std::env::var_os("ENGRAM_OLD_DAEMON_EXE").map(PathBuf::from) else {
        eprintln!(
            "SKIPPED stop_flight_makes_an_older_daemon_exit: set ENGRAM_OLD_DAEMON_EXE to an engram-dashboard-daemon.exe built from tag v0.3.2 (protocol 6)"
        );
        return;
    };
    let stopped = stop_a_real_daemon(&exe, RecordAt::Root);
    // An older daemon awaits `shutdown_all` inside its handler before it closes — still well inside the 10 s window.
    assert_eq!(
        stopped.outcome,
        StopOutcome::Closed,
        "exit={:?}",
        stopped.exit
    );
    assert!(
        stopped.gone,
        "the older daemon must leave the OS. exit={:?}",
        stopped.exit
    );
}

/// The OS process table, counting the processes it ended.
#[derive(Default)]
struct CountedKills(AtomicUsize);

impl TargetProcess for CountedKills {
    fn presence(&self, pid: u32, start_time: u64) -> Presence {
        OsProcess.presence(pid, start_time)
    }

    fn terminate_if_same(&self, pid: u32, start_time: u64) -> std::io::Result<bool> {
        let ended = OsProcess.terminate_if_same(pid, start_time);
        if matches!(ended, Ok(true)) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        ended
    }
}

/// The daemon client's side of a quit on one data folder: the two calls [`stop_before_exit`] makes, on the parts `LocalDaemon`
///   gives them — the launch admission with the folder's record and the OS, and the stop flight. `LocalDaemon` itself needs an app
///   handle, so two things of it are not in this run: its single flight around the stop, and its own `end_unpublished` with the ports it
///   holds for it (this one calls the admission directly, on ports made here).
struct QuitSide {
    rt: tokio::runtime::Runtime,
    clock: Arc<dyn Clock>,
    admission: LaunchAdmission,
    record: DaemonFileReader,
    process: CountedKills,
    stop: StopPorts,
}

impl QuitSide {
    fn on(data_dir: &Path) -> Self {
        let rt = tokio::runtime::Runtime::new().expect("a runtime for the quit");
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        Self {
            admission: LaunchAdmission::new(rt.handle().clone(), clock.clone()),
            rt,
            clock,
            record: DaemonFileReader::new(data_dir),
            process: CountedKills::default(),
            stop: StopPorts::local(data_dir),
        }
    }
}

impl DaemonControl for QuitSide {
    fn stop(&self, plan: StopPlan, _origin: StopOrigin) -> StopOutcome {
        self.rt
            .block_on(stop_flight(
                &self.stop,
                &self.clock,
                plan,
                self.clock.now(),
                &std::sync::OnceLock::new(),
            ))
            .outcome
    }

    fn attach_in_background(&self) {
        unreachable!("a quit attaches to no daemon");
    }

    fn end_unpublished(&self) {
        self.admission.end_unpublished(&self.record, &self.process);
    }
}

/// What one quit right after a launch showed.
#[derive(Debug)]
struct QuitAfterLaunch {
    outcome: Option<StopOutcome>,
    /// The record names a daemon after the quit (the empty file a starting daemon claims first names none).
    published: bool,
    /// Processes `end_unpublished` ended. A kill by the stop flight is not counted — it goes through that flight's own ports.
    kills: usize,
    gone: bool,
}

/// Launches a real daemon through the launch admission and quits as soon as its process exists.
fn quit_right_after_a_launch(exe: &Path) -> QuitAfterLaunch {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let data_dir = tmp.path();
    let quit = QuitSide::on(data_dir);
    let (spawned_tx, spawned) = mpsc::channel();
    let admission = &quit.admission;
    let (guard, outcome) = std::thread::scope(|scope| {
        let launching = scope.spawn(move || {
            admission.launch(&mut || {
                // ADR-0469: prefetch off — this build's runtime store installs nothing.
                let child = Command::new(exe)
                    .env("ENGRAM_DATA_DIR", data_dir)
                    .env(PREFETCH_ENV, "off")
                    .spawn()
                    .expect("spawn the daemon");
                let pid = child.id();
                // Handed over before anything can fail, so the daemon is reclaimed on every path.
                spawned_tx.send(Guard { child }).expect("the quit side");
                let start_time = process_creation_time(pid).expect("the daemon's start time");
                Ok(Some(ProcessIdentity { pid, start_time }))
            })
        });
        let guard = spawned.recv().expect("a spawned daemon");
        let outcome = stop_before_exit(Some(&quit));
        launching
            .join()
            .expect("the launch thread")
            .expect("the launch was admitted before the quit");
        (guard, outcome)
    });
    let gone = wait_pid_gone(guard.child.id(), Duration::from_secs(10));
    let shown = QuitAfterLaunch {
        outcome,
        published: daemon_status(data_dir).pid.is_some(),
        kills: quit.process.0.load(Ordering::SeqCst),
        gone,
    };
    eprintln!("[stop_smoke] quit right after a launch → {shown:?}");
    // The guard cleans up the child before tmp is deleted.
    drop(guard);
    shown
}

/// ADR-0445 decision 4: a quit while the daemon it just launched has not published leaves no daemon process. A quit that came after
/// the daemon published shows nothing about this, so it does not count and the scene is run again.
#[test]
#[ignore = "real-process quit before publication — needs the daemon exe (manual integration)"]
fn a_quit_before_the_launched_daemon_published_leaves_no_daemon_process() {
    const TRIES: usize = 10;
    let exe = checked_daemon_exe();
    for _ in 0..TRIES {
        let quit = quit_right_after_a_launch(&exe);
        assert!(quit.gone, "the daemon outlived the quit: {quit:?}");
        // No record after the quit and none for its stop: at every moment of the quit the daemon had not published (one stopped
        //   gracefully may take its record along).
        if !quit.published && quit.outcome == Some(StopOutcome::NoTarget) {
            assert_eq!(
                quit.kills, 1,
                "the quit ended the daemon — it did not exit on its own: {quit:?}"
            );
            return;
        }
    }
    panic!("in {TRIES} tries no quit came before the daemon published — nothing was shown");
}

/// Diagnosis: tells apart whether the close timing right after `StopDaemon` leaves it unprocessed (pinned the QA root cause of the old sync client — kept as the evidence behind `pc::daemon::link_stop`'s "no close right behind StopDaemon"). Takes a scenario and changes only the close behavior after sending Auth → StopDaemon: "noclose" = no close after flush (connection kept) — diag baseline; "delayclose" = close 250 ms after flush — gives the daemon time to read StopDaemon. If in both the daemon vanishes from the OS (graceful self-exit), the problem is an immediate close.
fn diag_send_with_close_mode(mode: &str) -> bool {
    use std::net::TcpStream;
    use tokio_tungstenite::tungstenite::{self, Message};

    let exe = checked_daemon_exe();
    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().to_path_buf();
    let child = Command::new(&exe)
        .env("ENGRAM_DATA_DIR", &data_dir)
        .env(PREFETCH_ENV, "off")
        .spawn()
        .unwrap();
    // Under the guard from spawn on — every panic below (publication timeout, a failed handshake) still reclaims the daemon.
    let mut guard = Guard { child };

    let daemon_pid = wait_published(&data_dir, Duration::from_secs(15)).expect("published");
    let layout = engram_dashboard_lib::data_layout::DataLayout::new(&data_dir);
    let info =
        engram_dashboard_protocol::DaemonInfo::parse(&std::fs::read(layout.daemon_file()).unwrap())
            .unwrap();
    // ADR-0395: the token is in this account's owner-only file, read after the record.
    let account = engram_dashboard_platform::account::current_account_id().unwrap();
    let token = std::fs::read_to_string(layout.token_file(&account)).unwrap();

    let url = format!("ws://{}:{}", info.host, info.port);
    let stream = TcpStream::connect(format!("{}:{}", info.host, info.port)).unwrap();
    let (mut ws, _r) = tungstenite::client(&url, stream).unwrap();
    let auth = serde_json::to_string(&engram_dashboard_protocol::handshake::AuthFrame::Auth {
        token: engram_dashboard_protocol::Secret::new(token),
        protocol_version: engram_dashboard_protocol::PROTOCOL_VERSION,
    })
    .unwrap();
    let stop = serde_json::to_string(&engram_dashboard_protocol::AgentCommand::StopDaemon {
        force: true,
        kill_agents: true,
        request_id: engram_dashboard_protocol::RequestId::new(),
    })
    .unwrap();
    ws.send(Message::Text(auth.into())).unwrap();
    ws.send(Message::Text(stop.into())).unwrap();
    ws.flush().unwrap();
    eprintln!("[diag:{mode}] sent Auth+StopDaemon, flushed (pid={daemon_pid})");
    if mode == "delayclose" {
        std::thread::sleep(Duration::from_millis(250));
        let _ = ws.close(None);
        eprintln!("[diag:{mode}] closed after 250ms");
    }
    let gone = wait_pid_gone(daemon_pid, Duration::from_secs(10));
    eprintln!(
        "[diag:{mode}] gone={gone} exit={:?}",
        guard.child.try_wait().ok().flatten()
    );
    drop(guard);
    gone
}

#[test]
#[ignore = "diagnostic — checking the close-race hypothesis right after StopDaemon (no close)"]
fn diag_noclose_lets_daemon_exit() {
    assert!(
        diag_send_with_close_mode("noclose"),
        "does the daemon self-exit without close"
    );
}

#[test]
#[ignore = "diagnostic — checking the close-race hypothesis right after StopDaemon (close after 250ms)"]
fn diag_delayclose_lets_daemon_exit() {
    assert!(
        diag_send_with_close_mode("delayclose"),
        "does the daemon self-exit if given time to read before close"
    );
}

/// ADR-0469: a file without the marker — a plain build, a stale one, anything else — is refused with the build line, and
/// the check only reads it.
#[test]
fn the_marker_scan_refuses_a_file_without_the_marker_unrun() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let exe = tmp.path().join(format!(
        "not-a-fixture-daemon{}",
        std::env::consts::EXE_SUFFIX
    ));
    // Everything but the marker's last byte: a near miss is still a miss.
    let marker = FIXTURE_MARKER.as_bytes();
    let mut bytes = b"MZ plain daemon ".to_vec();
    bytes.extend_from_slice(&marker[..marker.len() - 1]);
    std::fs::write(&exe, &bytes).unwrap();
    let why = fixture_daemon(&exe).expect_err("no marker");
    assert!(why.contains(BUILD_LINE), "{why}");
    assert_eq!(std::fs::read(&exe).unwrap(), bytes, "read, not changed");
    let missing = fixture_daemon(&tmp.path().join("absent.exe")).expect_err("no file");
    assert!(missing.contains(BUILD_LINE), "{missing}");
}

/// ADR-0469: the daemon this test file runs is the fixture build the build line makes.
#[test]
#[ignore = "needs the daemon exe built with `cargo build -p engram-dashboard-daemon --features runtime-fixtures`"]
fn the_marker_scan_finds_the_marker_in_the_fixture_build() {
    let exe = daemon_exe_path();
    assert_eq!(fixture_daemon(&exe), Ok(exe.as_path()));
}

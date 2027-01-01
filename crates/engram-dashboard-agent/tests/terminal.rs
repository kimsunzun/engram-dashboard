//! Plain terminals with the real shells: what ends with one and what lives on (ADR-0604), exit codes, whether something runs.
//!
//! Commands are typed as a person types them; no window is shown: programs run on the terminal's own pseudo console, the window program is
//!   `src/bin/window_probe.rs`, and a program with a console of its own gets one without a window. On a system without the shells every test
//!   that needs one returns at once.
// ADR-0603
// ADR-0604

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_agent::output_pause::BacklogReporter;
use engram_dashboard_agent::session::Session;
use engram_dashboard_agent::terminal::{
    Asker, Closed, FileTerminalStore, ShellKind, TerminalId, TerminalList, TerminalManager,
    TerminalSink, TerminalState,
};
use engram_dashboard_agent::types::{OutputFrame, OutputSink, SinkError, SinkId};
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_platform::process::{
    child_pids, process_creation_time, subtree, terminate_if_same, ProcessIdentity,
};
use engram_dashboard_platform::program_file::{subsystem, Subsystem};
use engram_dashboard_platform::shell::{interactive_shell, InteractiveShell};
use engram_dashboard_platform::spawn::hide_console_window;
use engram_dashboard_platform::testing::{HeldProcess, Pin};
use uuid::Uuid;

/// Hang guard, never a pass criterion.
const GUARD: Duration = Duration::from_secs(60);
const PROBE: &str = env!("CARGO_BIN_EXE_engram-window-probe");
const ROLE: &str = "ENGRAM_TERMINAL_TEST_ROLE";
const FOLDER: &str = "ENGRAM_TERMINAL_TEST_FOLDER";
/// Lines without end, by the shell itself and by a program it runs beside.
const ENDLESS: &str = "for /l %i in (0,0,1) do @echo endless-line";
const ENDLESS_BESIDE: &str = r#"start /b cmd /d /c "for /l %i in (0,0,1) do @echo endless-beside""#;

fn has_shells() -> bool {
    interactive_shell(InteractiveShell::CommandPrompt).is_some()
        && interactive_shell(InteractiveShell::PowerShell).is_some()
}

struct Nobody;

impl TerminalSink for Nobody {
    fn list_changed(&self, _list: &TerminalList) {}
}

/// The folder of one test. Dropping it also tells the programs that were spared to end (`src/bin/window_probe.rs`).
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("engram-terminal-{}", Uuid::new_v4()));
        std::fs::create_dir(&folder).expect("the test's folder");
        Self(folder)
    }
}

impl std::ops::Deref for Folder {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // A program whose working folder it is leaves it a moment later.
        wait_until(Duration::from_secs(5), || {
            std::fs::remove_dir_all(&self.0).is_ok()
        });
    }
}

/// A manager that is told to stop before it goes.
struct Manager(TerminalManager);

impl std::ops::Deref for Manager {
    type Target = TerminalManager;
    fn deref(&self) -> &TerminalManager {
        &self.0
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        self.0.shutdown_all();
    }
}

/// One manager over a folder of its own, in which every terminal opens.
struct Desk {
    manager: Manager,
    folder: Folder,
}

struct Opened {
    id: TerminalId,
    session: Arc<Session>,
}

impl Opened {
    fn types(&self, line: &str) {
        let line = format!("{line}\r");
        self.session.write_raw(line.as_bytes()).expect("typed");
    }

    fn shows(&self, text: &str) {
        let shown = wait_until(GUARD, || {
            String::from_utf8_lossy(&self.session.terminal_tail(64 * 1024)).contains(text)
        });
        assert!(shown, "{text:?} never came: {}", self.screen());
    }

    fn screen(&self) -> String {
        String::from_utf8_lossy(&self.session.terminal_tail(2048)).into_owned()
    }
}

impl Desk {
    fn new() -> Self {
        Self::over(Folder::new())
    }

    fn over(folder: Folder) -> Self {
        let store = Arc::new(FileTerminalStore::new(folder.join("state")));
        Self {
            manager: Manager(TerminalManager::new(store, Arc::new(Nobody))),
            folder,
        }
    }

    fn open(&self, shell: ShellKind) -> Opened {
        let id = TerminalId(Uuid::new_v4());
        let folder = self.folder.to_str().expect("a Unicode path");
        let place = self.manager.place(id);
        let answer = place.open(shell, Some(folder)).expect("opened");
        assert!(
            matches!(answer.row.state, TerminalState::Running { .. }),
            "{:?}",
            answer.row.state
        );
        let session = self.manager.get(id).expect("its session");
        Opened { id, session }
    }

    fn close(&self, terminal: &Opened) -> Duration {
        let started = Instant::now();
        let closed = self.manager.place(terminal.id).close(Asker::App, || false);
        assert_eq!(closed, Ok(Closed::Ended));
        started.elapsed()
    }

    fn state(&self, terminal: &Opened) -> Option<TerminalState> {
        let rows = self.manager.list().terminals;
        let row = rows.into_iter().find(|row| row.id == terminal.id);
        row.map(|row| row.state)
    }

    /// The state once it does not run any more; `None` = it is gone.
    fn after_its_end(&self, terminal: &Opened) -> Option<TerminalState> {
        let ended = wait_until(GUARD, || {
            !matches!(self.state(terminal), Some(TerminalState::Running { .. }))
        });
        assert!(ended, "still runs: {}", terminal.screen());
        self.state(terminal)
    }

    /// The numbers a role leaves in `<name>.pid`.
    fn numbers(&self, name: &str) -> Vec<u32> {
        numbers(&self.folder, name)
    }

    /// Runs the probe in `role`: the shell it was typed into, and itself.
    fn probe(&self, terminal: &Opened, role: &str) -> (HeldProcess, HeldProcess) {
        terminal.types(&format!("{PROBE} {role} {}", self.folder.display()));
        let ids = self.numbers(role);
        (hold(ids[1]), hold(ids[0]))
    }

    /// The shell of `terminal`.
    fn shell_of(&self, terminal: &Opened) -> ProcessIdentity {
        terminal.types(&format!("{PROBE} pid {}", self.folder.display()));
        let shell = hold(self.numbers("pid")[1]).identity();
        std::fs::remove_file(self.folder.join("pid.pid")).expect("used up");
        shell
    }
}

fn numbers(folder: &Path, name: &str) -> Vec<u32> {
    let file = folder.join(format!("{name}.pid"));
    let mut found = Vec::new();
    let there = wait_until(GUARD, || {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        found = text
            .split_whitespace()
            .map(|number| number.parse().expect("a number"))
            .collect();
        !found.is_empty()
    });
    assert!(there, "no {}", file.display());
    found
}

fn hold(pid: u32) -> HeldProcess {
    let start_time = process_creation_time(pid).expect("it runs");
    held(ProcessIdentity { pid, start_time }).expect("it runs")
}

fn held(id: ProcessIdentity) -> Option<HeldProcess> {
    match HeldProcess::pin(id) {
        Pin::Held(process) => Some(process),
        Pin::Gone => None,
        Pin::Failed(why) => panic!("{why}"),
    }
}

/// The shell and all it runs, held so that each can be asked for its end later.
fn everybody_below(shell: ProcessIdentity) -> Vec<HeldProcess> {
    let below = subtree(shell.pid, shell.start_time);
    below.into_iter().filter_map(held).collect()
}

fn end(process: &HeldProcess) {
    let ProcessIdentity { pid, start_time } = process.identity();
    let _ = terminate_if_same(pid, start_time);
}

#[test]
fn an_exit_with_0_takes_the_terminal_away_and_another_code_stays() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    let zero = desk.open(ShellKind::Cmd);
    zero.types("exit 0");
    assert_eq!(desk.after_its_end(&zero), None);

    let one = desk.open(ShellKind::Cmd);
    one.types("echo last-%OS%-words& exit 1");
    assert!(matches!(
        desk.after_its_end(&one),
        Some(TerminalState::Ended { code: Some(1), .. })
    ));
    let screen = desk.manager.get(one.id).expect("its screen");
    let tail = screen.terminal_tail(64 * 1024);
    let tail = String::from_utf8_lossy(&tail);
    assert!(tail.contains("last-Windows_NT-words"), "{tail}");
}

/// PowerShell keeps typed lines in the history file of the person, but none that holds this word (PSReadLine's rule for secrets).
const NOT_INTO_THE_HISTORY: &str = "# token";

#[test]
fn powershell_starts_is_busy_only_with_a_program_and_ends_with_its_code() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    let terminal = desk.open(ShellKind::PowerShell);
    let busy = || {
        let ids = [terminal.id];
        desk.manager.busy(&ids, Asker::App, |_| false) == ids
    };
    terminal.shows("PS ");
    assert!(wait_until(GUARD, || !busy()), "an idle shell");
    terminal.types(&format!("ping -n 4 127.0.0.1 {NOT_INTO_THE_HISTORY}"));
    assert!(wait_until(GUARD, busy), "ping runs in it");
    assert!(wait_until(GUARD, || !busy()), "ping is over");
    terminal.types(&format!("exit 3 {NOT_INTO_THE_HISTORY}"));
    assert!(matches!(
        desk.after_its_end(&terminal),
        Some(TerminalState::Ended { code: Some(3), .. })
    ));
}

#[test]
fn a_command_prompt_is_busy_only_with_a_program() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    let terminal = desk.open(ShellKind::Cmd);
    let busy = || {
        !desk
            .manager
            .busy(&[terminal.id], Asker::App, |_| false)
            .is_empty()
    };
    terminal.shows(">");
    assert!(!busy(), "an idle shell");
    terminal.types("ping -n 90 127.0.0.1");
    assert!(wait_until(GUARD, busy), "ping runs in it");
}

#[test]
fn a_folder_that_is_gone_is_told_and_starts_once_it_is_back() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    let folder = desk.folder.join("gone");
    let id = TerminalId(Uuid::new_v4());
    let place = desk.manager.place(id);
    let answer = place
        .open(ShellKind::Cmd, folder.to_str())
        .expect("an entry");
    let TerminalState::Failed { reason } = answer.row.state else {
        panic!("{:?}", answer.row.state);
    };
    assert!(reason.contains("gone"), "{reason}");
    std::fs::create_dir(&folder).unwrap();
    let answer = desk.manager.place(id).start(None).expect("answered");
    assert!(matches!(answer.row.state, TerminalState::Running { .. }));
    let _ = desk.manager.place(id).end_for_all();
}

/// Everybody is gone when the close returns, the console did not wait for a writer, and it goes on so when it is repeated.
#[test]
fn a_close_with_an_endless_writer_inside_ends_everybody_each_time() {
    if !has_shells() {
        return;
    }
    const REPEATS: usize = 20;
    let desk = Desk::new();
    let mut took = Vec::new();
    for _ in 0..REPEATS {
        let terminal = desk.open(ShellKind::Cmd);
        let shell = desk.shell_of(&terminal);
        terminal.types(ENDLESS_BESIDE);
        terminal.shows("endless-beside\r\n");
        terminal.types(ENDLESS);
        let everybody = everybody_below(shell);
        assert!(everybody.len() >= 2, "the shell and its writer");
        took.push(desk.close(&terminal));
        for process in &everybody {
            assert!(process.exited(), "{} is left", process.pid());
        }
    }
    took.sort();
    println!("a close with an endless writer took {took:?}");
}

#[test]
fn an_exit_with_an_endless_writer_beside_ends_the_terminal_and_the_writer() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    let terminal = desk.open(ShellKind::Cmd);
    let shell = desk.shell_of(&terminal);
    terminal.types(ENDLESS_BESIDE);
    terminal.shows("endless-beside\r\n");
    let everybody = everybody_below(shell);
    assert!(everybody.len() >= 2, "the shell and its writer");
    terminal.types("exit 5");
    assert!(matches!(
        desk.after_its_end(&terminal),
        Some(TerminalState::Ended { code: Some(5), .. })
    ));
    assert!(everybody.iter().all(HeldProcess::exited));
}

/// Behind from the first bytes on and never free again.
struct Slow {
    id: SinkId,
    reporter: Mutex<Option<BacklogReporter>>,
}

impl OutputSink for Slow {
    fn send(&self, _frame: OutputFrame<'_>) -> Result<(), SinkError> {
        if let Some(reporter) = &*self.reporter.lock().unwrap() {
            reporter.report(1, true);
        }
        Ok(())
    }
    fn sink_id(&self) -> SinkId {
        self.id
    }
    fn attach_backlog(&self, reporter: BacklogReporter) {
        *self.reporter.lock().unwrap() = Some(reporter);
    }
}

/// The viewer holds the terminal, so its programs stand still in the middle of a write when the end comes. The shell's own end is a kill
///   from outside: one that wants to leave by itself waits for its console first.
#[test]
fn a_paused_viewer_holds_up_neither_a_close_nor_the_end_of_the_shell() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    for by_close in [true, false] {
        let terminal = desk.open(ShellKind::Cmd);
        let shell = desk.shell_of(&terminal);
        terminal.types(ENDLESS_BESIDE);
        terminal.shows("endless-beside\r\n");
        let everybody = everybody_below(shell);
        assert!(everybody.len() >= 2, "the shell and its writer");
        let viewer = Arc::new(Slow {
            id: SinkId::new_v4(),
            reporter: Mutex::new(None),
        });
        terminal.session.subscribe(viewer);
        let (mut before, mut same) = (Vec::new(), 0);
        let held = wait_until(GUARD, || {
            let tail = terminal.session.terminal_tail(4096);
            same = if tail == before { same + 1 } else { 0 };
            before = tail;
            same >= 25
        });
        assert!(held, "the terminal was not held");
        if by_close {
            desk.close(&terminal);
            assert_eq!(desk.state(&terminal), None);
        } else {
            end(&everybody[0]);
            assert!(matches!(
                desk.after_its_end(&terminal),
                Some(TerminalState::Ended { code: Some(1), .. })
            ));
        }
        assert!(everybody.iter().all(HeldProcess::exited));
    }
}

/// What a window program started lives on with it, also when that is a console program.
#[test]
fn a_window_program_and_what_it_started_live_on_after_every_regular_end() {
    if !has_shells() {
        return;
    }
    for end_by in ["close", "exit", "the daemon stops"] {
        let desk = Desk::new();
        let terminal = desk.open(ShellKind::Cmd);
        terminal.types("start /b ping -n 90 127.0.0.1");
        let (shell, window) = desk.probe(&terminal, "parent");
        let started = hold(desk.numbers("started")[0]);
        let spared = [window.pid(), started.pid()];
        let everybody = everybody_below(shell.identity());
        assert!(
            everybody.len() >= 4,
            "{end_by}: the shell, ping and the two"
        );
        match end_by {
            "close" => {
                desk.close(&terminal);
            }
            "exit" => {
                terminal.types("exit 0");
                assert_eq!(desk.after_its_end(&terminal), None);
            }
            _ => desk.manager.shutdown_all(),
        }
        drop(terminal);
        for process in &everybody {
            // The console host of the spared console program stays with it.
            let host_of_spared = child_pids(started.pid()).contains(&process.pid());
            let lives_on = spared.contains(&process.pid()) || host_of_spared;
            assert_eq!(!process.exited(), lives_on, "{end_by}: {}", process.pid());
        }
        // The manager, and with it the last hold on the group, goes; only then are they told to end.
        let Desk { manager, folder } = desk;
        drop(manager);
        assert!(!window.exited() && !started.exited(), "{end_by}");
        drop(folder);
        assert!(
            wait_until(GUARD, || window.exited() && started.exited()),
            "{end_by}: they end when they are told"
        );
    }
}

/// A window program ran a console launcher, which started a server and was over at once; the window program runs still, or is over too. The
///   same launcher typed into the shell leaves an orphan, which ends.
#[test]
fn what_a_window_program_had_started_lives_on_when_those_between_are_over() {
    if !has_shells() {
        return;
    }
    let this = std::env::current_exe().expect("this test binary");
    let launcher = format!("\"{}\" {}", this.display(), role_args().join(" "));
    for role in ["launches", "leaves"] {
        for by_close in [true, false] {
            let desk = Desk::new();
            let terminal = desk.open(ShellKind::Cmd);
            terminal.types(&format!("set {FOLDER}={}", desk.folder.display()));
            terminal.types(&format!("set {ROLE}=launcher"));
            terminal.types(&format!(
                "{PROBE} {role} {} {launcher}",
                desk.folder.display()
            ));
            let shell = hold(desk.numbers(role)[1]);
            let server = hold(desk.numbers("server")[0]);
            assert!(wait_until(GUARD, || desk.folder.join("launched").exists()));
            std::fs::remove_file(desk.folder.join("server.pid")).expect("used up");
            terminal.types(&launcher);
            let orphan = hold(desk.numbers("server")[0]);
            // The shell waits for its launcher, so the prompt that answers this says that it is over.
            terminal.types("echo over-%OS%");
            terminal.shows("over-Windows_NT");
            if by_close {
                desk.close(&terminal);
            } else {
                terminal.types("exit 0");
                assert_eq!(desk.after_its_end(&terminal), None);
            }
            let (spared, ended) = (!server.exited(), orphan.exited());
            end(&server);
            end(&orphan);
            assert!(shell.exited());
            assert!(spared, "{role}, by_close {by_close}: the server ended");
            assert!(ended, "{role}, by_close {by_close}: the orphan lives on");
        }
    }
}

/// It is attached to the terminal's console and writes to it without end, so nobody may wait for the console to close.
#[test]
fn a_window_program_that_writes_to_the_console_holds_nobody_up() {
    if !has_shells() {
        return;
    }
    for by_close in [true, false] {
        let desk = Desk::new();
        let terminal = desk.open(ShellKind::Cmd);
        let (shell, window) = desk.probe(&terminal, "attached");
        assert!(wait_until(GUARD, || desk.folder.join("writes").exists()));
        terminal.shows("from the window program");
        let started = Instant::now();
        if by_close {
            desk.close(&terminal);
        } else {
            terminal.types("exit 0");
            assert_eq!(desk.after_its_end(&terminal), None);
        }
        println!(
            "with a window program on the console: close {by_close}, {:?}, it lives on: {}",
            started.elapsed(),
            !window.exited()
        );
        assert!(shell.exited());
    }
}

/// The hidden server: a console program on a console of its own.
#[test]
fn a_program_with_a_console_of_its_own_ends_with_the_terminal() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    let terminal = desk.open(ShellKind::Cmd);
    terminal.types(&format!("set {ROLE}=server"));
    terminal.types(&format!("set {FOLDER}={}", desk.folder.display()));
    let this = std::env::current_exe().expect("this test binary");
    terminal.types(&format!("\"{}\" {}", this.display(), role_args().join(" ")));
    let server = hold(desk.numbers("server")[0]);
    desk.close(&terminal);
    assert!(server.exited());
}

/// A build that runs its program again and again: the terminal still holds the ones that are over, and their file can be written anew.
#[test]
fn the_file_of_a_program_that_is_over_can_be_replaced_while_the_terminal_lives() {
    if !has_shells() {
        return;
    }
    let desk = Desk::new();
    let terminal = desk.open(ShellKind::Cmd);
    let tool = desk.folder.join("tool.exe");
    let system = PathBuf::from(std::env::var_os("SystemRoot").expect("SystemRoot"));
    let ping = system.join("System32").join("ping.exe");
    for build in 0..3 {
        // The system lets go of the file a moment after the end.
        let written = wait_until(GUARD, || std::fs::copy(&ping, &tool).is_ok());
        assert!(written, "build {build} is kept from writing its file");
        terminal.types(&format!(
            "\"{}\" -n 2 127.0.0.1 > nul & echo built-{build}-%OS%",
            tool.display()
        ));
        terminal.shows(&format!("built-{build}-Windows_NT"));
    }
    assert!(wait_until(GUARD, || std::fs::remove_file(&tool).is_ok()));
}

/// As with an agent: a daemon that dies takes everything along, window programs too.
#[test]
fn a_killed_daemon_takes_everything_in_its_terminals_along() {
    if !has_shells() {
        return;
    }
    let folder = Folder::new();
    let mut daemon = Command::new(std::env::current_exe().expect("this test binary"));
    daemon
        .args(role_args())
        .env(ROLE, "daemon")
        .env(FOLDER, &*folder);
    hide_console_window(&mut daemon);
    let mut daemon = daemon.spawn().expect("start the daemon role");
    let probe = numbers(&folder, "parent");
    let started = numbers(&folder, "started");
    let all = [hold(probe[0]), hold(probe[1]), hold(started[0])];
    daemon.kill().expect("kill the daemon");
    let _ = daemon.wait();
    let gone = wait_until(GUARD, || all.iter().all(HeldProcess::exited));
    all.iter().for_each(end);
    assert!(gone, "somebody outlived the daemon");
}

fn role_args() -> [&'static str; 5] {
    [
        "--ignored",
        "--exact",
        "process_role",
        "--test-threads=1",
        "--nocapture",
    ]
}

/// A no-op unless [`ROLE`] is set.
#[test]
#[ignore = "test child process role - launched by the tests of this file"]
#[allow(clippy::zombie_processes)] // The launcher role leaves its server behind on purpose.
fn process_role() {
    let (Ok(role), Some(folder)) = (std::env::var(ROLE), std::env::var_os(FOLDER)) else {
        return;
    };
    let folder = PathBuf::from(folder);
    match role.as_str() {
        "server" | "launcher" => {
            let mut server = Command::new("ping");
            server.args(["-n", "90", "127.0.0.1"]);
            hide_console_window(&mut server);
            let mut server = server.spawn().expect("start ping");
            let staged = folder.join("server.tmp");
            std::fs::write(&staged, server.id().to_string()).expect("write");
            std::fs::rename(&staged, folder.join("server.pid")).expect("publish");
            if role == "server" {
                let _ = server.wait();
            }
        }
        "daemon" => {
            let desk = Desk::over(Folder(folder));
            let terminal = desk.open(ShellKind::Cmd);
            desk.probe(&terminal, "parent");
            // It is killed long before.
            std::thread::sleep(GUARD);
        }
        other => panic!("no such role: {other}"),
    }
}

/// The file of the packaged Notepad can be looked at, so it is spared by what it is and not by its window. Starts nothing but the question
///   where it is installed.
#[test]
fn the_packaged_notepad_is_known_as_a_window_program_by_its_file() {
    let Some(powershell) = interactive_shell(InteractiveShell::PowerShell) else {
        return;
    };
    let mut ask = Command::new(powershell);
    ask.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        "(Get-AppxPackage Microsoft.WindowsNotepad).InstallLocation",
    ]);
    hide_console_window(&mut ask);
    let answer = ask.output().expect("ask for the package");
    let folder = String::from_utf8_lossy(&answer.stdout).trim().to_owned();
    if folder.is_empty() {
        eprintln!("no packaged Notepad on this system");
        return;
    }
    let file = Path::new(&folder).join("Notepad").join("Notepad.exe");
    assert_eq!(subsystem(&file).expect("read"), Subsystem::Windowed);
}

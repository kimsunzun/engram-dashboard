//! The entries without a real program: a launcher that hands out transports a test ends itself. The real shells = `tests/terminal.rs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use engram_dashboard_base::testing::wait_until;
use uuid::Uuid;

use super::*;
use crate::output_core::OutputCore;
use crate::profile::{StoreError, StoreStatus};
use crate::transport::AgentTransport;
use crate::types::{
    ControlCaps, InputCaps, InputEvent, OutputCaps, OutputEvent, PtyError, TerminalReason,
    TransportCaps,
};

const GUARD: Duration = Duration::from_secs(20);

type Hook = Box<dyn Fn() + Send + Sync>;

/// One started program: the test prints and ends for it.
#[derive(Default)]
struct Program {
    core: OnceLock<Arc<OutputCore>>,
    /// How often its transport was shut down.
    shutdowns: AtomicUsize,
    /// Runs in the shutdown, before anything of it.
    at_shutdown: OnceLock<Hook>,
    /// The sizes its console was told, and what runs while it is.
    sizes: Mutex<Vec<(u16, u16)>>,
    at_resize: OnceLock<Hook>,
}

impl Program {
    fn core(&self) -> &Arc<OutputCore> {
        self.core.get().expect("its pump was not started")
    }

    fn exits(&self, code: i32) {
        self.core()
            .finish(TerminalReason::Exited { code: Some(code) });
    }

    fn was_shut_down(&self) -> bool {
        self.shutdowns.load(Ordering::SeqCst) > 0
    }

    fn sizes(&self) -> Vec<(u16, u16)> {
        self.sizes.lock().unwrap().clone()
    }

    fn was_killed(&self) -> bool {
        matches!(self.core().status(), crate::types::AgentStatus::Killed)
    }
}

struct FakeTransport(Arc<Program>);

impl AgentTransport for FakeTransport {
    fn start(&self, core: Arc<OutputCore>) {
        assert!(self.0.core.set(core).is_ok(), "started twice");
    }
    fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
        Ok(())
    }
    fn resize(&self, cols: u16, rows: u16) -> Result<(), PtyError> {
        if let Some(hook) = self.0.at_resize.get() {
            hook();
        }
        self.0.sizes.lock().unwrap().push((cols, rows));
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {
        if let Some(hook) = self.0.at_shutdown.get() {
            hook();
        }
        self.0.shutdowns.fetch_add(1, Ordering::SeqCst);
        if let Some(core) = self.0.core.get() {
            core.finish(TerminalReason::Killed);
        }
    }
    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: true,
                structured: false,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: true,
                interrupt: false,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Launch {
    shell: ShellKind,
    cwd: PathBuf,
    size: (u16, u16),
}

#[derive(Clone, Copy, Default)]
enum Answers {
    #[default]
    Starts,
    Fails,
    HasNoShell,
}

/// A launch that waits: it says that it was entered, and goes on when it is let.
type Gate = (Sender<()>, Receiver<()>);

#[derive(Default)]
struct FakeShells {
    launches: Mutex<Vec<Launch>>,
    programs: Mutex<Vec<Arc<Program>>>,
    answers: Mutex<Answers>,
    gate: Mutex<Option<Gate>>,
    busy: Mutex<bool>,
}

impl FakeShells {
    fn launches(&self) -> Vec<Launch> {
        self.launches.lock().unwrap().clone()
    }

    fn program(&self, n: usize) -> Arc<Program> {
        self.programs.lock().unwrap()[n].clone()
    }

    fn answer(&self, answers: Answers) {
        *self.answers.lock().unwrap() = answers;
    }

    /// The next launch waits. The returned ends: it was entered, let it go on.
    fn hold_the_next(&self) -> (Receiver<()>, Sender<()>) {
        let (enter, entered) = channel();
        let (let_on, held) = channel();
        *self.gate.lock().unwrap() = Some((enter, held));
        (entered, let_on)
    }
}

struct Launcher(Arc<FakeShells>);

impl TerminalLauncher for Launcher {
    fn has(&self, _shell: ShellKind) -> bool {
        !matches!(*self.0.answers.lock().unwrap(), Answers::HasNoShell)
    }

    fn launch(
        &self,
        shell: ShellKind,
        cwd: &Path,
        cols: u16,
        rows: u16,
    ) -> Result<Launched, LaunchRefused> {
        let shells = self.0.clone();
        shells.launches.lock().unwrap().push(Launch {
            shell,
            cwd: cwd.to_owned(),
            size: (cols, rows),
        });
        let gate = shells.gate.lock().unwrap().take();
        if let Some((enter, held)) = gate {
            enter.send(()).unwrap();
            held.recv_timeout(GUARD).expect("never let on");
        }
        match *shells.answers.lock().unwrap() {
            Answers::Starts => {}
            Answers::Fails => return Err(LaunchRefused::Failed("no such folder".into())),
            Answers::HasNoShell => return Err(LaunchRefused::NotAvailable),
        }
        let program = Arc::new(Program::default());
        shells.programs.lock().unwrap().push(program.clone());
        Ok(Launched {
            transport: Box::new(FakeTransport(program)),
            busy: Box::new({
                let shells = shells.clone();
                move || *shells.busy.lock().unwrap()
            }),
        })
    }
}

/// What was written and told, in the order it happened.
#[derive(Clone, Debug, PartialEq)]
enum Step {
    Written(Vec<StoredTerminal>),
    Told(TerminalList),
}

#[derive(Default)]
struct Journal {
    steps: Mutex<Vec<Step>>,
    kept: Mutex<Vec<StoredTerminal>>,
    /// Nothing can be written.
    broken: AtomicBool,
}

impl Journal {
    fn told(&self) -> Vec<TerminalList> {
        let steps = self.steps.lock().unwrap();
        let told = steps.iter().filter_map(|step| match step {
            Step::Told(list) => Some(list.clone()),
            Step::Written(_) => None,
        });
        told.collect()
    }

    fn take(&self) -> Vec<Step> {
        std::mem::take(&mut self.steps.lock().unwrap())
    }

    fn kept(&self) -> Vec<StoredTerminal> {
        self.kept.lock().unwrap().clone()
    }
}

struct Keeps(Arc<Journal>);

impl TerminalStore for Keeps {
    fn save(&self, terminals: &[StoredTerminal]) -> Result<(), StoreError> {
        if self.0.broken.load(Ordering::SeqCst) {
            return Err(StoreError::Io(std::io::Error::other("no space")));
        }
        *self.0.kept.lock().unwrap() = terminals.to_vec();
        let step = Step::Written(terminals.to_vec());
        self.0.steps.lock().unwrap().push(step);
        Ok(())
    }
    fn load(&self) -> Vec<StoredTerminal> {
        self.0.kept()
    }
    fn status(&self) -> StoreStatus {
        StoreStatus::Writable
    }
}

struct Tells(Arc<Journal>);

impl TerminalSink for Tells {
    fn list_changed(&self, list: &TerminalList) {
        self.0.steps.lock().unwrap().push(Step::Told(list.clone()));
    }
}

struct Rig {
    manager: TerminalManager,
    shells: Arc<FakeShells>,
    journal: Arc<Journal>,
}

fn rig() -> Rig {
    rig_over(Arc::default())
}

/// A daemon that starts over what `journal` keeps.
fn rig_over(journal: Arc<Journal>) -> Rig {
    let shells = Arc::new(FakeShells::default());
    let manager = TerminalManager::with_launcher(
        Arc::new(Keeps(journal.clone())),
        Arc::new(Tells(journal.clone())),
        Arc::new(Launcher(shells.clone())),
    );
    Rig {
        manager,
        shells,
        journal,
    }
}

fn new_id() -> TerminalId {
    TerminalId(Uuid::new_v4())
}

fn kept(id: TerminalId, app_shows: bool) -> StoredTerminal {
    StoredTerminal {
        id,
        shell: ShellKind::Cmd,
        cwd: "C:/work".into(),
        app_shows,
    }
}

impl Rig {
    fn open(&self, id: TerminalId) -> Answer {
        let place = self.manager.place(id);
        place.open(ShellKind::Cmd, Some("C:/work")).expect("opened")
    }

    fn opened(&self) -> TerminalId {
        let id = new_id();
        self.open(id);
        id
    }

    fn start(&self, id: TerminalId, after: Option<u32>) -> TerminalState {
        let answer = self.manager.place(id).start(after).expect("answered");
        answer.row.state
    }

    fn state(&self, id: TerminalId) -> Option<TerminalState> {
        let list = self.manager.list();
        let row = list.terminals.into_iter().find(|row| row.id == id);
        row.map(|row| row.state)
    }

    /// Waits for the reaper: the entry left `Running`.
    fn ended(&self, id: TerminalId) -> Option<TerminalState> {
        assert!(
            wait_until(GUARD, || !matches!(
                self.state(id),
                Some(TerminalState::Running { .. })
            )),
            "its end never reached the entries"
        );
        self.state(id)
    }

    fn close(&self, id: TerminalId, asker: Asker, others_show_it: bool) -> Closed {
        let place = self.manager.place(id);
        place.close(asker, || others_show_it).expect("answered")
    }

    fn running(&self, id: TerminalId) -> u32 {
        match self.state(id) {
            Some(TerminalState::Running { epoch }) => epoch,
            other => panic!("not running: {other:?}"),
        }
    }
}

#[test]
fn an_open_starts_the_shell_in_its_folder_and_a_second_one_answers_its_row() {
    let rig = rig();
    let id = new_id();
    let first = rig.manager.place(id);
    let first = first
        .open(ShellKind::PowerShell, Some(r#""C:\work\a b""#))
        .expect("opened");
    let row = &first.row;
    assert_eq!((row.id, row.shell), (id, ShellKind::PowerShell));
    assert_eq!(
        (row.cwd.as_str(), row.cols, row.rows),
        ("C:/work/a b", 80, 24)
    );
    assert!(matches!(row.state, TerminalState::Running { .. }));
    assert_eq!(rig.manager.list().terminals, std::slice::from_ref(row));

    assert_eq!(
        rig.open(id),
        first,
        "as it is, whatever the second one says"
    );
    assert_eq!(
        rig.shells.launches(),
        [Launch {
            shell: ShellKind::PowerShell,
            cwd: "C:/work/a b".into(),
            size: (80, 24),
        }]
    );
    let session = rig.manager.get(id).expect("the stream calls find it");
    assert_eq!((session.id(), session.epoch()), (id.0, rig.running(id)));
}

/// Opened for a slot that has yet to say its size: it is there and in the file, and its shell gets the size that was sent before the start, no other.
// ADR-0603
#[test]
fn an_open_without_a_start_waits_for_its_size_and_starts_at_it() {
    let rig = rig();
    let id = new_id();
    let open = || {
        let place = rig.manager.place(id);
        place.open_unstarted(ShellKind::Cmd, Some("C:/work"))
    };
    let answer = open().expect("opened");
    assert_eq!(answer.row.state, TerminalState::Stored);
    assert_eq!(
        rig.journal.take(),
        [
            Step::Written(vec![kept(id, true)]),
            Step::Told(rig.manager.list())
        ]
    );
    assert_eq!(open().expect("there already"), answer);
    assert_eq!(rig.shells.launches(), []);

    assert!(rig.manager.resize(id, 40, 25).expect("kept"));
    rig.start(id, None);
    rig.running(id);

    let launched = Launch {
        shell: ShellKind::Cmd,
        cwd: "C:/work".into(),
        size: (40, 25),
    };
    assert_eq!(rig.shells.launches(), [launched]);
    assert_eq!(rig.shells.program(0).sizes(), [], "told no other size");
}

/// A folder that is gone is no reason to refuse the open: the start says it, where the slot shows it.
#[test]
fn what_keeps_an_unstarted_terminal_from_starting_shows_at_its_start() {
    let rig = rig();
    rig.shells.answer(Answers::Fails);
    let id = new_id();
    let place = rig.manager.place(id);
    let answer = place.open_unstarted(ShellKind::Cmd, Some("C:/gone"));
    assert_eq!(answer.expect("opened").row.state, TerminalState::Stored);
    let reason = "no such folder".to_owned();
    assert_eq!(rig.start(id, None), TerminalState::Failed { reason });
}

#[test]
fn without_a_folder_a_terminal_opens_in_the_home_of_the_user() {
    let rig = rig();
    let place = rig.manager.place(new_id());
    let row = place.open(ShellKind::Cmd, None).expect("opened").row;
    let home = engram_dashboard_platform::env::home_dir().expect("a home folder");
    assert_eq!(Path::new(&row.cwd), home);
}

#[test]
fn the_file_is_written_before_the_list_goes_out_and_only_when_it_would_change() {
    let rig = rig();
    let id = rig.opened();
    let list = rig.manager.list();
    assert_eq!(
        rig.journal.take(),
        [Step::Written(vec![kept(id, true)]), Step::Told(list)]
    );

    rig.shells.program(0).exits(1);
    rig.ended(id);
    let steps = rig.journal.take();
    assert!(matches!(steps.as_slice(), [Step::Told(_)]), "{steps:?}");

    assert_eq!(rig.close(id, Asker::App, true), Closed::RunsOn);
    assert_eq!(rig.journal.take(), [Step::Written(vec![kept(id, false)])]);
}

/// Several terminals change at once: what went out is in the order of the revisions, each one once, and the last is the list as it stands.
#[test]
fn lists_go_out_in_the_order_of_their_revisions() {
    let rig = rig();
    let from = rig.manager.list().rev;
    std::thread::scope(|threads| {
        for _ in 0..8 {
            threads.spawn(|| {
                let id = rig.opened();
                rig.close(id, Asker::App, false);
                rig.opened();
            });
        }
    });
    let told = rig.journal.told();
    let revs: Vec<u64> = told.iter().map(|list| list.rev).collect();
    let expected: Vec<u64> = (from + 1..=from + 24).collect();
    assert_eq!(revs, expected);
    assert_eq!(told.last(), Some(&rig.manager.list()));
    assert_eq!(rig.manager.list().terminals.len(), 8);
}

#[test]
fn an_end_with_0_takes_the_entry_out_and_any_other_leaves_its_screen() {
    let rig = rig();
    let (zero, one, none) = (rig.opened(), rig.opened(), rig.opened());
    let epoch = rig.running(one);
    let printed = OutputEvent::TerminalBytes(b"last words".to_vec());
    rig.shells.program(1).core().emit(printed);
    rig.shells.program(0).exits(0);
    rig.shells.program(1).exits(1);
    rig.shells
        .program(2)
        .core()
        .finish(TerminalReason::StreamClosed);

    assert_eq!(rig.ended(zero), None);
    let code = Some(1);
    assert_eq!(rig.ended(one), Some(TerminalState::Ended { epoch, code }));
    assert!(matches!(
        rig.ended(none),
        Some(TerminalState::Ended { code: None, .. })
    ));
    assert!(rig.manager.get(zero).is_none());
    let screen = rig.manager.get(one).expect("its screen").terminal_tail(64);
    assert_eq!(screen, b"last words");
    let ids: Vec<TerminalId> = rig.journal.kept().iter().map(|kept| kept.id).collect();
    assert_eq!(ids, [one, none]);
}

#[test]
fn an_ended_shell_starts_again_once_for_the_end_that_was_seen() {
    let rig = rig();
    let id = rig.opened();
    let first = rig.running(id);
    assert!(rig.manager.resize(id, 120, 40).expect("resized"));
    rig.shells.program(0).exits(1);
    rig.ended(id);

    for stale in [None, Some(first.wrapping_add(1))] {
        assert!(matches!(rig.start(id, stale), TerminalState::Ended { .. }));
    }
    // Enter on two devices: both saw the same end.
    let (one, two) = (rig.manager.place(id), rig.manager.place(id));
    let answers = std::thread::scope(|threads| {
        let two = threads.spawn(|| two.start(Some(first)).expect("answered"));
        let one = one.start(Some(first)).expect("answered");
        [one, two.join().unwrap()]
    });
    assert_eq!(answers[0], answers[1]);
    assert_ne!(rig.running(id), first, "a new run has a new marker");
    let sizes: Vec<_> = rig.shells.launches().iter().map(|l| l.size).collect();
    assert_eq!(sizes, [(80, 24), (120, 40)], "the last size, once");
}

/// The end of the first run arrives when the second already runs.
#[test]
fn a_late_end_of_an_earlier_run_does_not_touch_the_next() {
    let rig = rig();
    let id = rig.opened();
    let first = rig.running(id);
    rig.shells.program(0).exits(1);
    rig.ended(id);
    rig.start(id, Some(first));
    let second = rig.running(id);

    let late = crate::types::ReapMsg {
        id: id.0,
        epoch: first,
        reason: TerminalReason::Exited { code: Some(0) },
        intent_at_finish: crate::types::TerminationIntent::None,
        shutting_down_at_finish: false,
    };
    rig.manager.take_end_for_tests(late);
    assert_eq!(rig.running(id), second);
}

#[test]
fn a_new_size_gives_the_list_a_new_revision_and_tells_nobody() {
    let rig = rig();
    let id = rig.opened();
    let before = rig.manager.list();
    rig.journal.take();
    assert!(!rig.manager.resize(id, 80, 24).expect("the size it has"));
    assert_eq!(rig.manager.list(), before);
    assert!(rig.manager.resize(id, 100, 30).expect("resized"));
    let after = rig.manager.list();
    assert!(after.rev > before.rev);
    assert_eq!(
        (after.terminals[0].cols, after.terminals[0].rows),
        (100, 30)
    );
    assert_eq!(rig.journal.take(), []);
    assert!(rig.manager.resize(new_id(), 100, 30).is_err());
}

/// The list and the session are read apart: only what the manager took with a revision is in the list.
#[test]
fn a_size_and_its_revision_change_together() {
    let rig = rig();
    let id = rig.opened();
    let before = rig.manager.list();
    let session = rig.manager.get(id).expect("it runs");
    assert!(session.resize(100, 30).expect("resized"));
    assert_eq!(rig.manager.list(), before, "a size without a revision");
    assert_eq!(rig.open(id).row, before.terminals[0]);

    // The present size of the console is taken over by the next one who says it.
    assert!(rig.manager.resize(id, 100, 30).expect("resized"));
    let after = rig.manager.list();
    assert_eq!(after.rev, before.rev + 1);
    assert_eq!(
        (after.terminals[0].cols, after.terminals[0].rows),
        (100, 30)
    );

    std::thread::scope(|threads| {
        for from in [1, 1_000] {
            let rig = &rig;
            threads.spawn(move || {
                for n in from..from + 500 {
                    rig.manager.resize(id, n, n + 1).expect("resized");
                }
            });
        }
        let mut last = rig.manager.list();
        for _ in 0..2_000 {
            let list = rig.manager.list();
            let (cols, rows) = (list.terminals[0].cols, list.terminals[0].rows);
            assert!(
                rows == cols + 1 || (cols, rows) == (100, 30),
                "{cols} {rows}"
            );
            assert!(list.rev >= last.rev);
            assert_eq!(list.rev == last.rev, list == last, "{list:?} {last:?}");
            last = list;
        }
    });
    let row = rig.manager.list().terminals.remove(0);
    let console = rig.shells.program(0).sizes().pop();
    assert_eq!(console, Some((row.cols, row.rows)), "the last one stands");
}

#[test]
fn a_size_sent_while_nothing_runs_is_kept_for_the_next_start() {
    let journal = Arc::new(Journal::default());
    let waiting = new_id();
    *journal.kept.lock().unwrap() = vec![kept(waiting, true)];
    let rig = rig_over(journal);
    let ended = rig.opened();
    let epoch = rig.running(ended);
    rig.shells.program(0).exits(3);
    rig.ended(ended);
    rig.shells.answer(Answers::Fails);
    let failed = rig.opened();
    rig.shells.answer(Answers::Starts);
    rig.journal.take();

    for id in [waiting, ended, failed] {
        let before = rig.manager.list().rev;
        assert!(rig.manager.resize(id, 111, 22).expect("kept"));
        assert!(!rig.manager.resize(id, 111, 22).expect("the same"));
        assert_eq!(rig.manager.list().rev, before + 1);
        rig.start(id, Some(epoch));
        rig.running(id);
    }
    assert_eq!(rig.shells.program(0).sizes(), [], "a dead console");
    let launched: Vec<_> = rig.shells.launches().iter().map(|l| l.size).collect();
    assert_eq!(launched[2..], [(111, 22); 3]);
    let list = rig.manager.list().terminals;
    assert!(list.iter().all(|row| (row.cols, row.rows) == (111, 22)));
}

/// The slot is measured while its shell still starts, for the first time or again.
#[test]
fn a_size_sent_while_the_shell_starts_is_given_to_it_before_it_is_listed() {
    let rig = rig();
    let id = new_id();
    let place = |after: Option<u32>| {
        let place = rig.manager.place(id);
        move || match after {
            None => place.open(ShellKind::Cmd, None),
            after => place.start(after),
        }
    };
    let mut after = None;
    for (n, size) in [(0, (90, 20)), (1, (70, 10))] {
        let (entered, let_on) = rig.shells.hold_the_next();
        let answer = std::thread::scope(|threads| {
            let starting = threads.spawn(place(after));
            entered.recv_timeout(GUARD).expect("it starts");
            for (cols, rows) in [(200, 50), size] {
                rig.manager.resize(id, cols, rows).expect("kept");
            }
            let_on.send(()).unwrap();
            starting.join().unwrap().expect("started")
        });
        assert_eq!((answer.row.cols, answer.row.rows), size);
        assert_eq!(rig.shells.program(n).sizes(), [size]);
        let told = rig.journal.told().pop().expect("told");
        assert_eq!((told.terminals[0].cols, told.terminals[0].rows), size);
        after = Some(rig.running(id));
        rig.shells.program(n).exits(1);
        rig.ended(id);
    }
}

/// The console of the first run holds the call while the terminal ends and starts again.
#[test]
fn a_size_meant_for_a_run_that_was_replaced_changes_nothing() {
    let rig = rig();
    let id = rig.opened();
    let first = rig.running(id);
    let (enter, entered) = channel();
    let (let_on, held) = channel::<()>();
    let (enter, held) = (Mutex::new(enter), Mutex::new(held));
    let hook: Hook = Box::new(move || {
        enter.lock().unwrap().send(()).unwrap();
        let _ = held.lock().unwrap().recv_timeout(GUARD);
    });
    assert!(rig.shells.program(0).at_resize.set(hook).is_ok());
    std::thread::scope(|threads| {
        let resizing = threads.spawn(|| rig.manager.resize(id, 10, 5));
        entered.recv_timeout(GUARD).expect("the console is told");
        rig.shells.program(0).exits(1);
        rig.ended(id);
        rig.start(id, Some(first));
        let list = rig.manager.list();
        let_on.send(()).unwrap();
        assert!(!resizing.join().unwrap().expect("answered"));
        assert_eq!(rig.manager.list(), list);
    });
    assert_eq!(rig.shells.program(1).sizes(), []);
}

/// What a daemon that dies in the middle of the end finds: nothing to open again.
#[test]
fn a_close_stands_in_the_file_before_the_program_is_ended() {
    for for_all in [false, true] {
        let rig = rig();
        let id = rig.opened();
        let at_the_end: Arc<Mutex<Vec<StoredTerminal>>> = Arc::default();
        let hook: Hook = Box::new({
            let (journal, seen) = (rig.journal.clone(), at_the_end.clone());
            move || *seen.lock().unwrap() = journal.kept()
        });
        assert!(rig.shells.program(0).at_shutdown.set(hook).is_ok());
        if for_all {
            let closed = rig.manager.place(id).end_for_all();
            assert_eq!(closed, Ok(Closed::Ended));
        } else {
            rig.close(id, Asker::App, false);
        }
        assert_eq!(*at_the_end.lock().unwrap(), [kept(id, false)]);
    }
}

/// The pump broke, or the console ended by itself: nobody knows of the program, which would run on unseen.
#[test]
fn a_program_whose_output_is_over_without_a_code_is_ended() {
    for reason in [
        TerminalReason::Error("the pump broke".into()),
        TerminalReason::Exited { code: None },
        TerminalReason::StreamClosed,
    ] {
        let rig = rig();
        let id = rig.opened();
        rig.shells.program(0).core().finish(reason.clone());
        assert!(matches!(
            rig.ended(id),
            Some(TerminalState::Ended { code: None, .. })
        ));
        assert!(rig.shells.program(0).was_shut_down(), "{reason:?}");
    }
}

/// It is listed as ended; whether its program is over too only its transport knows.
#[test]
fn a_close_and_the_daemons_stop_reach_an_ended_run_too() {
    for by_close in [false, true] {
        let rig = rig();
        let id = rig.opened();
        rig.shells.program(0).exits(1);
        rig.ended(id);
        assert!(!rig.shells.program(0).was_shut_down());
        if by_close {
            rig.close(id, Asker::App, false);
        } else {
            rig.manager.shutdown_all();
        }
        assert!(rig.shells.program(0).was_shut_down());
    }
}

#[test]
fn a_write_that_fails_leaves_the_change_and_the_next_one_writes_it_all() {
    let rig = rig();
    let first = rig.opened();
    rig.journal.broken.store(true, Ordering::SeqCst);
    let second = rig.opened();
    rig.close(first, Asker::App, false);
    let listed: Vec<TerminalId> = rig.manager.list().terminals.iter().map(|r| r.id).collect();
    assert_eq!(listed, [second]);
    assert_eq!(rig.journal.told().last(), Some(&rig.manager.list()));
    assert_eq!(rig.journal.kept(), [kept(first, true)], "the old file");

    rig.journal.broken.store(false, Ordering::SeqCst);
    let third = rig.opened();
    assert_eq!(rig.journal.kept(), [kept(second, true), kept(third, true)]);
}

/// A close that began before the daemon stops was asked for: its entry goes. One that comes later is refused.
#[test]
fn a_close_under_way_when_the_daemon_stops_still_takes_its_entry_out() {
    let rig = rig();
    let id = rig.opened();
    let (enter, entered) = channel();
    let (let_on, held) = channel::<()>();
    let (enter, held) = (Mutex::new(enter), Mutex::new(held));
    let hook: Hook = Box::new(move || {
        let _ = enter.lock().unwrap().send(());
        let _ = held.lock().unwrap().recv_timeout(GUARD);
    });
    assert!(rig.shells.program(0).at_shutdown.set(hook).is_ok());
    std::thread::scope(|threads| {
        let closing = threads.spawn(|| rig.close(id, Asker::App, false));
        entered.recv_timeout(GUARD).expect("the end began");
        let stopping = threads.spawn(|| rig.manager.shutdown_all());
        entered
            .recv_timeout(GUARD)
            .expect("the stop reaches it too");
        drop(let_on);
        stopping.join().unwrap();
        assert_eq!(closing.join().unwrap(), Closed::Ended);
    });
    assert_eq!(rig.manager.list().terminals, []);
    assert_eq!(rig.journal.kept(), []);
}

#[test]
fn the_apps_word_ends_a_terminal_unless_a_connected_phone_shows_it() {
    let rig = rig();
    let (alone, shared) = (rig.opened(), rig.opened());
    assert_eq!(rig.close(alone, Asker::App, false), Closed::Ended);
    assert_eq!(rig.state(alone), None);
    assert!(rig.shells.program(0).was_killed());

    assert_eq!(rig.close(shared, Asker::App, true), Closed::RunsOn);
    rig.running(shared);
    // The phone goes away without a word: nothing ends. Then it closes.
    rig.running(shared);
    assert_eq!(rig.close(shared, Asker::Other, false), Closed::Ended);
    assert!(rig.shells.program(1).was_killed());
    assert_eq!(rig.manager.list().terminals, []);
    assert_eq!(rig.journal.kept(), []);
}

#[test]
fn a_phones_word_ends_nothing_while_the_app_shows_the_terminal() {
    let rig = rig();
    let id = rig.opened();
    assert_eq!(rig.close(id, Asker::Other, false), Closed::RunsOn);
    rig.running(id);
    // Picked again after the app had closed it: the app shows it once more.
    assert_eq!(rig.close(id, Asker::App, true), Closed::RunsOn);
    rig.open(id);
    assert_eq!(rig.close(id, Asker::Other, false), Closed::RunsOn);
    assert_eq!(rig.journal.kept(), [kept(id, true)]);
    assert_eq!(rig.shells.launches().len(), 1);
}

/// Picked while it ends: the pick finds nothing afterwards, and nothing is started for it.
#[test]
fn a_terminal_that_is_picked_while_it_ends_is_not_opened_anew() {
    let rig = rig();
    let id = rig.opened();
    let (close, pick) = (rig.manager.place(id), rig.manager.place(id));
    std::thread::scope(|threads| {
        let pick = threads.spawn(|| pick.show());
        assert!(wait_until(GUARD, || rig.manager.somebody_waits(id)));
        assert_eq!(close.close(Asker::App, || false), Ok(Closed::Ended));
        assert_eq!(pick.join().unwrap(), Err(TerminalRefused::NotFound(id)));
    });
    assert_eq!(rig.shells.launches().len(), 1);
    assert_eq!(rig.manager.list().terminals, []);
}

/// In every state, and it starts none; the file then says that the app shows it.
#[test]
fn a_terminal_the_app_shows_again_is_its_own_again_as_it_stands() {
    let journal = Arc::new(Journal::default());
    let stored = new_id();
    journal.kept.lock().unwrap().push(kept(stored, true));
    let rig = rig_over(journal);
    let (runs, ended) = (rig.opened(), rig.opened());
    rig.shells.program(1).exits(1);
    rig.ended(ended);
    for id in [stored, runs, ended] {
        let row = || {
            rig.manager
                .list()
                .terminals
                .into_iter()
                .find(|row| row.id == id)
        };
        let before = row().unwrap();
        // A phone keeps it.
        assert_eq!(rig.close(id, Asker::App, true), Closed::RunsOn);
        assert!(rig.journal.kept().contains(&kept(id, false)) || id == stored);

        let shown = rig.manager.place(id).show().expect("it is there");
        assert_eq!((&shown.row, row().as_ref()), (&before, Some(&before)));
        let in_the_file = rig.journal.kept().into_iter().find(|kept| kept.id == id);
        assert!(in_the_file.unwrap().app_shows);
        assert_eq!(rig.close(id, Asker::Other, false), Closed::RunsOn, "{id}");
    }
    assert_eq!(rig.shells.launches().len(), 2);

    rig.manager.begin_stop();
    let refused = rig.manager.place(runs).show();
    assert_eq!(refused, Err(TerminalRefused::Stopping));
}

#[test]
fn an_end_for_everybody_asks_nobody_and_an_unknown_id_is_as_good_as_closed() {
    let rig = rig();
    let id = rig.opened();
    let end = |id| rig.manager.place(id).end_for_all().expect("answered");
    assert_eq!(end(id), Closed::Ended);
    assert!(rig.shells.program(0).was_killed());
    assert_eq!(rig.state(id), None);
    assert_eq!(end(id), Closed::Unknown);
    assert_eq!(rig.close(id, Asker::App, false), Closed::Unknown);
    let refused = rig.manager.place(id).start(None);
    assert_eq!(refused, Err(TerminalRefused::NotFound(id)));
}

/// An end that nobody gave, a start that failed and an entry nobody started are closed like a running one.
#[test]
fn an_entry_without_a_program_is_closed_too() {
    let journal = Arc::new(Journal::default());
    let waiting = new_id();
    *journal.kept.lock().unwrap() = vec![kept(waiting, true)];
    let rig = rig_over(journal);
    let ended = rig.opened();
    rig.shells.program(0).exits(3);
    rig.ended(ended);
    rig.shells.answer(Answers::Fails);
    let failed = rig.opened();
    for id in [waiting, ended, failed] {
        assert_eq!(rig.close(id, Asker::App, false), Closed::Ended);
    }
    assert_eq!(rig.manager.list().terminals, []);
}

#[test]
fn a_shell_that_does_not_start_says_why_and_can_be_started_again() {
    let rig = rig();
    rig.shells.answer(Answers::Fails);
    let id = new_id();
    let reason = "no such folder".to_owned();
    let failed = TerminalState::Failed { reason };
    assert_eq!(rig.open(id).row.state, failed);
    assert_eq!(rig.start(id, None), failed);
    assert!(rig.manager.get(id).is_none());
    assert_eq!(rig.journal.kept(), [kept(id, true)]);

    rig.shells.answer(Answers::HasNoShell);
    let reason = "Command Prompt is not available on this system".to_owned();
    assert_eq!(rig.start(id, None), TerminalState::Failed { reason });
    rig.shells.answer(Answers::Starts);
    assert!(matches!(rig.start(id, None), TerminalState::Running { .. }));
}

#[test]
fn a_system_without_the_shell_refuses_the_open_and_keeps_nothing() {
    let rig = rig();
    rig.shells.answer(Answers::HasNoShell);
    let place = || rig.manager.place(new_id());
    for refused in [
        place().open(ShellKind::PowerShell, None),
        place().open_unstarted(ShellKind::PowerShell, None),
    ] {
        let shell = ShellKind::PowerShell;
        assert_eq!(refused, Err(TerminalRefused::NotAvailable(shell)));
    }
    assert_eq!(rig.manager.list().terminals, []);
    assert_eq!(rig.journal.take(), []);
}

#[test]
fn over_the_limit_an_open_is_refused_also_while_the_last_one_still_starts() {
    let rig = rig();
    for _ in 1..MAX_TERMINALS {
        rig.opened();
    }
    let refused = Err(TerminalRefused::Full {
        limit: MAX_TERMINALS,
    });
    let try_open = |id| rig.manager.place(id).open(ShellKind::Cmd, None);
    let (entered, let_on) = rig.shells.hold_the_next();
    let last = new_id();
    std::thread::scope(|threads| {
        let opening = threads.spawn(|| rig.open(last));
        entered.recv_timeout(GUARD).expect("the last one starts");
        assert_eq!(try_open(new_id()), refused);
        let_on.send(()).unwrap();
        opening.join().unwrap();
    });
    assert_eq!(try_open(new_id()), refused);
    let unstarted = rig.manager.place(new_id());
    assert_eq!(unstarted.open_unstarted(ShellKind::Cmd, None), refused);
    assert!(try_open(last).is_ok(), "one that is there");
    rig.close(last, Asker::App, false);
    assert!(try_open(new_id()).is_ok());
}

/// A close and an open that arrive while the terminal still starts run after it, in the order they arrived; another terminal does not wait.
#[test]
fn the_calls_for_one_terminal_run_in_the_order_they_arrived() {
    let rig = rig();
    let id = new_id();
    let (entered, let_on) = rig.shells.hold_the_next();
    let (open, close, again) = (
        rig.manager.place(id),
        rig.manager.place(id),
        rig.manager.place(id),
    );
    std::thread::scope(|threads| {
        // The last one waits first.
        let again = threads.spawn(|| again.open(ShellKind::PowerShell, None));
        let close = threads.spawn(|| close.close(Asker::App, || false));
        let open = threads.spawn(|| open.open(ShellKind::Cmd, Some("C:/work")));
        entered.recv_timeout(GUARD).expect("the first one starts");
        rig.opened();
        let_on.send(()).unwrap();
        assert!(open.join().unwrap().is_ok());
        assert_eq!(close.join().unwrap(), Ok(Closed::Ended));
        assert!(again.join().unwrap().is_ok());
    });
    let shells: Vec<ShellKind> = rig.shells.launches().iter().map(|l| l.shell).collect();
    assert_eq!(
        shells,
        [ShellKind::Cmd, ShellKind::Cmd, ShellKind::PowerShell]
    );
    assert!(rig.shells.program(1).was_killed() ^ rig.shells.program(0).was_killed());
    rig.running(id);
}

#[test]
fn a_stopping_daemon_ends_every_program_and_keeps_every_entry() {
    let rig = rig();
    let (one, two) = (rig.opened(), rig.opened());
    let (list, kept) = (rig.manager.list(), rig.journal.kept());
    rig.journal.take();
    rig.manager.shutdown_all();
    assert!(rig.shells.program(0).was_killed() && rig.shells.program(1).was_killed());

    let place = |id| rig.manager.place(id);
    let stopping = TerminalRefused::Stopping;
    let open = place(new_id()).open(ShellKind::Cmd, None);
    assert_eq!(open, Err(stopping.clone()));
    assert_eq!(place(one).start(None), Err(stopping.clone()));
    let close = place(two).close(Asker::App, || false);
    assert_eq!(close, Err(stopping.clone()));
    assert_eq!(place(two).end_for_all(), Err(stopping));
    let journal = rig.journal.clone();
    // Its drop waits for the reaper, which has then seen every end.
    let after = rig.manager.list();
    drop(rig);
    assert_eq!(after, list);
    assert_eq!(journal.take(), []);
    assert_eq!(journal.kept(), kept);
}

/// The stop is said before the programs are ended: a shell that is left in between is there for the next daemon.
#[test]
fn an_end_after_the_stop_was_said_keeps_the_entry() {
    let rig = rig();
    let id = rig.opened();
    let (list, kept) = (rig.manager.list(), rig.journal.kept());
    rig.journal.take();
    rig.manager.begin_stop();
    assert!(!rig.shells.program(0).was_shut_down(), "it ends nothing");
    rig.shells.program(0).exits(0);
    let unstarted = rig.manager.place(new_id());
    let unstarted = unstarted.open_unstarted(ShellKind::Cmd, None);
    assert_eq!(unstarted, Err(TerminalRefused::Stopping));
    let open = rig.manager.place(new_id()).open(ShellKind::Cmd, None);
    assert_eq!(open, Err(TerminalRefused::Stopping));
    let journal = rig.journal.clone();
    // Its drop waits for the reaper, which has then seen the end.
    let manager = rig.manager;
    assert_eq!(manager.list(), list);
    drop(manager);
    assert_eq!(journal.take(), []);
    assert_eq!(journal.kept(), kept);
    assert_eq!(kept[0].id, id);
}

#[test]
fn a_program_that_was_starting_when_the_daemon_stops_is_ended_and_not_listed() {
    let rig = rig();
    let (entered, let_on) = rig.shells.hold_the_next();
    std::thread::scope(|threads| {
        let opening = threads.spawn(|| rig.manager.place(new_id()).open(ShellKind::Cmd, None));
        entered.recv_timeout(GUARD).expect("it starts");
        rig.manager.shutdown_all();
        let_on.send(()).unwrap();
        assert_eq!(opening.join().unwrap(), Err(TerminalRefused::Stopping));
    });
    let program = rig.shells.program(0);
    assert!(program.was_shut_down(), "it runs on, and nobody knows it");
    assert!(program.core.get().is_none(), "its pump started");
    assert_eq!(rig.manager.list().terminals, []);
    assert_eq!(rig.journal.kept(), []);
}

/// Three slots ask at once after a restart of the daemon; the one the app did not show is gone.
#[test]
fn stored_terminals_wait_and_start_each_in_its_own_folder() {
    let journal = Arc::new(Journal::default());
    let ids = [new_id(), new_id(), new_id()];
    let mut file: Vec<StoredTerminal> = ids.iter().map(|id| kept(*id, true)).collect();
    for (n, entry) in file.iter_mut().enumerate() {
        entry.cwd = format!("C:/work/{n}");
    }
    file.push(kept(new_id(), false));
    file.push(kept(ids[0], true));
    *journal.kept.lock().unwrap() = file;
    let rig = rig_over(journal);

    let listed = rig.manager.list().terminals;
    let listed_ids: Vec<TerminalId> = listed.iter().map(|row| row.id).collect();
    assert_eq!(listed_ids, ids);
    assert!(listed.iter().all(|row| row.state == TerminalState::Stored));
    assert_eq!(
        rig.shells.launches(),
        [],
        "a daemon that starts starts none"
    );

    std::thread::scope(|threads| {
        for id in ids {
            // The slot in the app and the phone ask for the same one.
            for _ in 0..2 {
                let place = rig.manager.place(id);
                threads.spawn(move || place.start(None).expect("answered"));
            }
        }
    });
    let mut folders: Vec<PathBuf> = rig.shells.launches().into_iter().map(|l| l.cwd).collect();
    folders.sort();
    let expected: Vec<PathBuf> = (0..3).map(|n| format!("C:/work/{n}").into()).collect();
    assert_eq!(folders, expected, "each once");
    for id in ids {
        rig.running(id);
    }
}

#[test]
fn only_a_terminal_that_would_end_now_and_runs_something_is_busy() {
    let rig = rig();
    let (one, two) = (rig.opened(), rig.opened());
    rig.close(two, Asker::App, true);
    let ids = [one, two, new_id()];
    let busy =
        |asker, shown: Option<TerminalId>| rig.manager.busy(&ids, asker, |id| Some(id) == shown);
    assert_eq!(busy(Asker::App, None), []);
    *rig.shells.busy.lock().unwrap() = true;
    assert_eq!(busy(Asker::App, None), [one, two]);
    assert_eq!(busy(Asker::App, Some(two)), [one]);
    assert_eq!(busy(Asker::Other, None), [two], "the app shows the first");
    rig.shells.program(1).exits(1);
    rig.ended(two);
    assert_eq!(busy(Asker::App, None), [one]);
}

// ── the real file ──

fn state_folder() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("engram-terminals-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_file_gives_back_what_was_written() {
    let dir = state_folder();
    let terminals = [kept(new_id(), true), kept(new_id(), false)];
    let store = FileTerminalStore::new(dir.clone());
    assert_eq!(store.load(), []);
    store.save(&terminals).expect("saved");
    let again = FileTerminalStore::new(dir.clone());
    assert_eq!(again.load(), terminals);
    assert_eq!(again.status(), StoreStatus::Writable);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_that_cannot_be_read_gives_no_entries_and_is_kept_aside_before_the_next_write() {
    let dir = state_folder();
    let file = dir.join(TERMINALS_FILE);
    let broken = r#"{"schema_version":1,"terminals":[{"id":"not one"}]}"#;
    std::fs::write(&file, broken).unwrap();
    let journal = Arc::new(Journal::default());
    let manager = TerminalManager::with_launcher(
        Arc::new(FileTerminalStore::new(dir.clone())),
        Arc::new(Tells(journal)),
        Arc::new(Launcher(Arc::default())),
    );
    assert_eq!(manager.list().terminals, []);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), broken);

    let id = new_id();
    let place = manager.place(id);
    place.open(ShellKind::Cmd, Some("C:/work")).expect("opened");
    let aside = dir.join(format!("{TERMINALS_FILE}.corrupt"));
    assert_eq!(std::fs::read_to_string(aside).unwrap(), broken);
    let store = FileTerminalStore::new(dir.clone());
    assert_eq!(store.load(), [kept(id, true)]);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A newer daemon's file is neither read nor written over, and the manager says so.
#[test]
fn a_newer_file_is_left_alone_and_told() {
    let dir = state_folder();
    let file = dir.join(TERMINALS_FILE);
    let newer = r#"{"schema_version":2,"terminals":[]}"#;
    std::fs::write(&file, newer).unwrap();
    let manager = TerminalManager::with_launcher(
        Arc::new(FileTerminalStore::new(dir.clone())),
        Arc::new(Tells(Arc::default())),
        Arc::new(Launcher(Arc::default())),
    );
    let place = manager.place(new_id());
    place.open(ShellKind::Cmd, Some("C:/work")).expect("opened");
    assert!(matches!(manager.store_status(), StoreStatus::ReadOnly(_)));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_repo_gitignore_covers_the_file_and_its_side_copies() {
    const GITIGNORE: &str = include_str!("../../../../.gitignore");
    let rule = format!("**/data/daemon/state/{TERMINALS_FILE}*");
    assert!(
        GITIGNORE.lines().any(|line| line.trim() == rule),
        "`.gitignore` has no `{rule}` line"
    );
}

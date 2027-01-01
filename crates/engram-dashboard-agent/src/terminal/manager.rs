//! The entries of the plain terminals: opened, started, closed, ended, listed.
//!
//! - **Order**: the calls that open, start or end one terminal run in the order they arrived ([`TerminalManager::place`]); those for different
//!   terminals run side by side.
//! - **Locks**: `writer` → `state`. `writer` is held over one whole change — the file is written under it, before the list goes out; `state` only
//!   for a look or the last step of a change. ★Neither is held while a program starts or ends★. The list goes out under `state`
//!   ([`TerminalSink::list_changed`], the one exception to ADR-0006 here).
//! - **An end**: a close ends the program and takes the entry out itself. A program that ended by itself is taken by this manager's own reaper
//!   thread, which compares the epoch, so a late end never touches the next run. Once the daemon stops, no close begins and the ends the
//!   reaper hears change nothing; a close that is under way then still takes its entry out - it was asked for before.
//! - **The size** of a terminal is its entry's, never read from the session: it changes together with the revision, under `writer` and `state`
//!   ([`TerminalManager::resize`]), and the next start uses it.
// ADR-0603
// ADR-0006

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use engram_dashboard_base::path::normalize_spelling;
use engram_dashboard_base::sync;
use engram_dashboard_base::time::now_epoch_ms;
use engram_dashboard_platform::env::home_dir;

use super::order::{InLine, Order};
use super::program::{LaunchRefused, Launched, ShellPrograms, TerminalLauncher};
use super::store::{StoredTerminal, TerminalStore};
use super::{
    ShellKind, TerminalId, TerminalList, TerminalRefused, TerminalRow, TerminalSink, TerminalState,
};
use crate::manager::{DEFAULT_COLS, DEFAULT_ROWS};
use crate::output_core::{OutputCore, TurnWiring};
use crate::profile::{next_incarnation_tag, StoreStatus};
use crate::reaper::{spawn_reaper_loop, ReaperCmd};
use crate::session::Session;
use crate::types::{
    AgentId, AgentInfo, AgentStatus, PtyError, ReapMsg, StatusSink, TerminalReason,
    TerminationIntent,
};

/// Entries of any state. Unverified; no person comes near it, and an agent that opens terminals in a loop is stopped here.
pub const MAX_TERMINALS: usize = 64;

/// How long the end of a program may wait for its last output — as an agent's (`AgentManager` `kill_session`).
// ADR-0001
const END_WAIT: Duration = Duration::from_secs(5);

/// The answer to an open or a start: the terminal's row, and the revision it was read at. ★No list need ever come with that number★: a size
///   raises it and is told to nobody ([`TerminalManager::resize`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub rev: u64,
    pub row: TerminalRow,
}

/// Who says that it does not show a terminal any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asker {
    /// The app of this PC: its slots count whether it is connected or not, until it says otherwise.
    App,
    /// Another device. Its word ends nothing while the app shows the terminal.
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// The program is over and the entry is gone.
    Ended,
    /// Somebody else shows it.
    RunsOn,
    /// There was no such terminal — for who closes it, that is as good as closed.
    Unknown,
}

pub struct TerminalManager {
    inner: Arc<Inner>,
    reaper: Option<JoinHandle<()>>,
}

struct Inner {
    order: Arc<Order>,
    /// Held over one whole change ([`Self::change`]).
    writer: Mutex<()>,
    state: Mutex<State>,
    /// Set for good by `begin_stop` under `writer`, so a change that saw it unset is over before the programs to end are counted.
    stopping: Arc<AtomicBool>,
    store: Arc<dyn TerminalStore>,
    sink: Arc<dyn TerminalSink>,
    launcher: Arc<dyn TerminalLauncher>,
    reaper_tx: Sender<ReaperCmd>,
}

struct State {
    rev: u64,
    /// In the order they were opened.
    entries: Vec<Entry>,
    /// Ids whose open is under way, which a start of the program makes long — not listed yet, but counted against [`MAX_TERMINALS`] — and the
    ///   size that was sent for them meanwhile.
    opening: HashMap<TerminalId, Option<Size>>,
}

/// Columns and rows.
type Size = (u16, u16);

#[derive(Clone)]
struct Entry {
    id: TerminalId,
    shell: ShellKind,
    cwd: String,
    opened_at: i64,
    /// True from the open on, false after the app's own close, and true again once it shows it again ([`Place::show`]).
    app_shows: bool,
    /// What the present run has and the next one gets.
    size: Size,
    /// The marker of the last run; 0 before the first.
    last_epoch: u32,
    phase: Phase,
}

#[derive(Clone)]
enum Phase {
    Running(Arc<Run>),
    /// The run is kept for its screen: a slot that moves or a phone subscribes to it anew.
    Ended {
        run: Arc<Run>,
        code: Option<i32>,
    },
    Failed(String),
    Stored,
}

struct Run {
    session: Arc<Session>,
    busy: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Takes what a run says of itself and tells nobody: whether a terminal runs is judged by the list alone.
struct Untold;

impl StatusSink for Untold {
    fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
    fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
}

impl Entry {
    fn run(&self) -> Option<&Arc<Run>> {
        match &self.phase {
            Phase::Running(run) | Phase::Ended { run, .. } => Some(run),
            Phase::Failed(_) | Phase::Stored => None,
        }
    }

    fn turn_to(&mut self, phase: Phase) {
        if let Phase::Running(run) = &phase {
            self.last_epoch = run.session.epoch();
        }
        self.phase = phase;
    }

    fn row(&self) -> TerminalRow {
        let (cols, rows) = self.size;
        TerminalRow {
            id: self.id,
            shell: self.shell,
            cwd: self.cwd.clone(),
            cols,
            rows,
            opened_at: self.opened_at,
            state: match &self.phase {
                Phase::Running(run) => TerminalState::Running {
                    epoch: run.session.epoch(),
                },
                Phase::Ended { run, code } => TerminalState::Ended {
                    epoch: run.session.epoch(),
                    code: *code,
                },
                Phase::Failed(reason) => TerminalState::Failed {
                    reason: reason.clone(),
                },
                Phase::Stored => TerminalState::Stored,
            },
        }
    }
}

fn rows(entries: &[Entry]) -> Vec<TerminalRow> {
    entries.iter().map(Entry::row).collect()
}

fn stored(entries: &[Entry]) -> Vec<StoredTerminal> {
    entries
        .iter()
        .map(|entry| StoredTerminal {
            id: entry.id,
            shell: entry.shell,
            cwd: entry.cwd.clone(),
            app_shows: entry.app_shows,
        })
        .collect()
}

fn find(entries: &mut [Entry], id: TerminalId) -> Option<&mut Entry> {
    entries.iter_mut().find(|entry| entry.id == id)
}

/// Whether the terminal stays because somebody but the asker shows it.
fn stays_open(entry: &Entry, asker: Asker, others_show_it: impl FnOnce() -> bool) -> bool {
    (asker == Asker::Other && entry.app_shows) || others_show_it()
}

impl TerminalManager {
    /// Takes up the terminals of the file, each waiting to be started; the ones the app did not show any more are dropped. Starts nothing.
    pub fn new(store: Arc<dyn TerminalStore>, sink: Arc<dyn TerminalSink>) -> Self {
        Self::with_launcher(store, sink, Arc::new(ShellPrograms))
    }

    /// [`Self::new`] with another way to start a program — for tests that start none.
    pub fn with_launcher(
        store: Arc<dyn TerminalStore>,
        sink: Arc<dyn TerminalSink>,
        launcher: Arc<dyn TerminalLauncher>,
    ) -> Self {
        let now = now_epoch_ms();
        let mut entries: Vec<Entry> = Vec::new();
        for kept in store.load() {
            if kept.app_shows && !entries.iter().any(|entry| entry.id == kept.id) {
                entries.push(Entry {
                    id: kept.id,
                    shell: kept.shell,
                    cwd: kept.cwd,
                    opened_at: now,
                    app_shows: true,
                    size: (DEFAULT_COLS, DEFAULT_ROWS),
                    last_epoch: 0,
                    phase: Phase::Stored,
                });
            }
        }
        // The reaper gets the entries through a weak handle: a strong one would keep them, and with them the programs, past this manager.
        let mut reaper = None;
        let inner = Arc::new_cyclic(|weak: &std::sync::Weak<Inner>| {
            let ends = weak.clone();
            let (reaper_tx, thread) = spawn_reaper_loop("engram-terminal-reaper", move |msg| {
                if let Some(inner) = ends.upgrade() {
                    inner.take_end(msg);
                }
            });
            reaper = Some(thread);
            Inner {
                order: Arc::default(),
                writer: Mutex::new(()),
                state: Mutex::new(State {
                    rev: 1,
                    entries,
                    opening: HashMap::new(),
                }),
                stopping: Arc::default(),
                store,
                sink,
                launcher,
                reaper_tx,
            }
        });
        Self { inner, reaper }
    }

    /// Takes the next place in the line of the calls for `id`. ★Take it where the calls arrive in order (the daemon's inbound lane) and move
    ///   it to a thread that may block★ — this never waits, its calls do.
    pub fn place(&self, id: TerminalId) -> Place {
        Place {
            line: self.inner.order.stand(id),
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn list(&self) -> TerminalList {
        list_of(&sync::lock(&self.inner.state))
    }

    /// Whether `id` is a terminal of this manager — in any state, and also while its program starts for the first time and it is not listed yet:
    ///   a size sent then is its ([`Self::resize`]). For who has to tell a terminal's id from an agent's. ★Not while its open still waits for
    ///   its turn★: until then nobody knows whether there will be one.
    pub fn holds(&self, id: TerminalId) -> bool {
        let state = sync::lock(&self.inner.state);
        state.opening.contains_key(&id) || state.entries.iter().any(|entry| entry.id == id)
    }

    /// What the stream calls go to (subscribe, unsubscribe, snapshot, input) — also after its end, for its last screen; the size goes through
    ///   [`Self::resize`]. `None` = no such terminal, or one without a run. ★Do not end it here★: the entry would not know.
    pub fn get(&self, id: TerminalId) -> Option<Arc<Session>> {
        let state = sync::lock(&self.inner.state);
        let entry = state.entries.iter().find(|entry| entry.id == id)?;
        entry.run().map(|run| Arc::clone(&run.session))
    }

    /// `true` = the size is another one now; the list then has a new revision and is told to nobody — who draws by it is the caller's to know
    ///   (ADR-0555). One that does not run keeps the size for its next start, one that is just starting gets it before it is listed. A size
    ///   meant for a run that another one has replaced meanwhile changes nothing. Can block ([`Session::resize`]).
    pub fn resize(&self, id: TerminalId, cols: u16, rows: u16) -> Result<bool, PtyError> {
        self.inner.resize(id, (cols, rows))
    }

    /// Which of `ids` would end now if `asker` closed them, and have something running in them. `others_show_it` as in [`Place::close`].
    pub fn busy(
        &self,
        ids: &[TerminalId],
        asker: Asker,
        others_show_it: impl Fn(TerminalId) -> bool,
    ) -> Vec<TerminalId> {
        let asked: Vec<Entry> = {
            let state = sync::lock(&self.inner.state);
            let asked = state.entries.iter().filter(|entry| ids.contains(&entry.id));
            asked.cloned().collect()
        };
        asked
            .into_iter()
            .filter(|entry| match &entry.phase {
                Phase::Running(run) => {
                    !stays_open(entry, asker, || others_show_it(entry.id)) && (run.busy)()
                }
                _ => false,
            })
            .map(|entry| entry.id)
            .collect()
    }

    /// Whether the file can be written ([`StoreStatus`]), as `AgentManager::agents_store_status` answers for the roster.
    pub fn store_status(&self) -> StoreStatus {
        self.inner.store.status()
    }

    /// Whether a call for `id` is blocked behind another one.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn somebody_waits(&self, id: TerminalId) -> bool {
        self.inner.order.somebody_waits(id)
    }

    #[cfg(test)]
    pub(super) fn take_end_for_tests(&self, msg: ReapMsg) {
        self.inner.take_end(msg);
    }

    /// The daemon stops: every open, start and close from now on is refused, and no end changes the file or the list any more, so the next
    ///   daemon opens the same terminals again. ★Say it at the moment the stop is decided★, before anything else is waited for: a shell that is
    ///   left meanwhile would be gone for the next daemon. Ends nothing - [`Self::shutdown_all`] does - and waits for one change at most.
    pub fn begin_stop(&self) {
        let _writer = sync::lock(&self.inner.writer);
        self.inner.stopping.store(true, Ordering::SeqCst);
    }

    /// Ends every program, with [`Self::begin_stop`] before it.
    pub fn shutdown_all(&self) {
        self.begin_stop();
        let running: Vec<Arc<Run>> = {
            let state = sync::lock(&self.inner.state);
            // One that ended too: its program can outlive its output ([`Inner::take_end`]).
            let runs = state.entries.iter().filter_map(Entry::run);
            runs.cloned().collect()
        };
        std::thread::scope(|threads| {
            for run in &running {
                threads.spawn(|| run.end());
            }
        });
    }
}

impl Drop for TerminalManager {
    /// The sessions' finish hooks hold senders of the reaper's channel, so it is told to stop (as `AgentManager`'s).
    fn drop(&mut self) {
        let _ = self.inner.reaper_tx.send(ReaperCmd::Stop);
        if let Some(thread) = self.reaper.take() {
            let _ = thread.join();
        }
    }
}

/// A place in the line of the calls for one terminal ([`TerminalManager::place`]); each call waits for its turn and uses the place up. One
///   that is dropped lets the next go on.
#[must_use = "a place that is dropped has done nothing"]
pub struct Place {
    // Before `inner`: the line moves on first.
    line: InLine,
    inner: Arc<Inner>,
}

impl Place {
    /// Blocks until the calls before this one are through — for a check of the caller's that belongs right before the call.
    pub fn wait(&self) {
        self.line.wait();
    }

    /// A slot of the app shows the terminal again, whatever its state; from now on it counts as shown until the app closes it. ★Starts nothing★:
    ///   one that ended for good meanwhile is `NotFound`, where [`Self::open`] would make a new one of it.
    pub fn show(self) -> Result<Answer, TerminalRefused> {
        self.wait();
        let id = self.line.id();
        let known = self.inner.shown_by_the_app(id)?;
        known.ok_or(TerminalRefused::NotFound(id))
    }

    /// Opens a new terminal and starts its shell. The same open sent twice opens one: an id that is there is answered with its row. Either way
    ///   the app shows it from now on. For a terminal the caller did not make itself: [`Self::show`].
    /// A program that does not start is no refusal: the entry says so ([`TerminalState::Failed`]). `cwd` = `None`: the user's home.
    pub fn open(self, shell: ShellKind, cwd: Option<&str>) -> Result<Answer, TerminalRefused> {
        self.open_in(shell, cwd, |inner, entry| match inner.launch(entry) {
            Ok(run) => Ok(Phase::Running(run)),
            Err(LaunchRefused::NotAvailable) => Err(TerminalRefused::NotAvailable(shell)),
            Err(LaunchRefused::Failed(reason)) => Ok(Phase::Failed(reason)),
        })
    }

    /// [`Self::open`] without the start: the terminal is [`TerminalState::Stored`] until [`Self::start`]. For a slot that first has to say its
    ///   size ([`TerminalManager::resize`]): a console that is told another size while its shell starts can lose the prompt. Only a shell this
    ///   system does not have is refused now, whatever else is wrong shows at the start.
    // ADR-0603
    pub fn open_unstarted(
        self,
        shell: ShellKind,
        cwd: Option<&str>,
    ) -> Result<Answer, TerminalRefused> {
        self.open_in(shell, cwd, |inner, _| match inner.launcher.has(shell) {
            true => Ok(Phase::Stored),
            false => Err(TerminalRefused::NotAvailable(shell)),
        })
    }

    fn open_in(
        self,
        shell: ShellKind,
        cwd: Option<&str>,
        first: impl FnOnce(&Inner, &Entry) -> Result<Phase, TerminalRefused>,
    ) -> Result<Answer, TerminalRefused> {
        self.wait();
        let (id, inner) = (self.line.id(), &self.inner);
        if let Some(known) = inner.shown_by_the_app(id)? {
            return Ok(known);
        }
        let _reserved = inner.reserve(id)?;
        let cwd = match cwd {
            Some(cwd) => normalize_spelling(cwd),
            None => {
                let home = home_dir().ok_or(TerminalRefused::NoHome)?;
                normalize_spelling(&home.to_string_lossy())
            }
        };
        let entry = Entry {
            id,
            shell,
            cwd,
            opened_at: now_epoch_ms(),
            app_shows: true,
            size: (DEFAULT_COLS, DEFAULT_ROWS),
            last_epoch: 0,
            phase: Phase::Stored,
        };
        let phase = first(inner, &entry)?;
        inner.publish(id, phase, |entries, phase, size| {
            let mut entry = entry;
            entry.size = size.unwrap_or(entry.size);
            entry.turn_to(phase);
            let row = entry.row();
            entries.push(entry);
            row
        })
    }

    /// Starts the shell of a terminal that does not run: one that is `Stored` or failed, and one that ended only if `after_epoch` names
    ///   that end, so that Enter on two devices starts it once. Answers the row of any other as it is.
    pub fn start(self, after_epoch: Option<u32>) -> Result<Answer, TerminalRefused> {
        self.wait();
        let (id, inner) = (self.line.id(), &self.inner);
        if inner.stopping.load(Ordering::SeqCst) {
            return Err(TerminalRefused::Stopping);
        }
        let entry = inner.entry(id).ok_or(TerminalRefused::NotFound(id))?;
        let starts = match &entry.phase {
            Phase::Stored | Phase::Failed(_) => true,
            Phase::Ended { run, .. } => after_epoch == Some(run.session.epoch()),
            Phase::Running(_) => false,
        };
        if !starts {
            return inner.answer(id);
        }
        let phase = match inner.launch(&entry) {
            Ok(run) => Phase::Running(run),
            Err(LaunchRefused::NotAvailable) => {
                Phase::Failed(TerminalRefused::NotAvailable(entry.shell).to_string())
            }
            Err(LaunchRefused::Failed(reason)) => Phase::Failed(reason),
        };
        inner.publish(id, phase, |entries, phase, size| {
            let mut entry = entry;
            // It is still there: only a call in this line takes out an entry that does not run.
            let kept = find(entries, id).unwrap_or(&mut entry);
            kept.size = size.unwrap_or(kept.size);
            kept.turn_to(phase);
            kept.row()
        })
    }

    /// `asker` does not show the terminal any more: it ends unless somebody else does. `others_show_it` = whether another connected device
    ///   shows it, asked when this call's turn has come. Returns after the end; an unknown id is `Ok`.
    pub fn close(
        self,
        asker: Asker,
        others_show_it: impl FnOnce() -> bool,
    ) -> Result<Closed, TerminalRefused> {
        self.wait();
        let (id, inner) = (self.line.id(), &self.inner);
        let Some(entry) = inner.note_closed(id, asker == Asker::App)? else {
            return Ok(Closed::Unknown);
        };
        if stays_open(&entry, asker, others_show_it) {
            return Ok(Closed::RunsOn);
        }
        inner.end(&entry);
        Ok(Closed::Ended)
    }

    /// Ends the terminal for everybody, whoever shows it. Returns after the end.
    pub fn end_for_all(self) -> Result<Closed, TerminalRefused> {
        self.wait();
        let (id, inner) = (self.line.id(), &self.inner);
        let Some(entry) = inner.note_closed(id, true)? else {
            return Ok(Closed::Unknown);
        };
        inner.end(&entry);
        Ok(Closed::Ended)
    }
}

impl Run {
    /// Ends the program in the kill order of an agent.
    // ADR-0001
    fn end(&self) {
        self.session.set_intent(TerminationIntent::UserKill);
        self.session.enter_exiting();
        self.session.kill(END_WAIT);
    }
}

impl Inner {
    fn entry(&self, id: TerminalId) -> Option<Entry> {
        let state = sync::lock(&self.state);
        state.entries.iter().find(|entry| entry.id == id).cloned()
    }

    /// `None` = no such terminal.
    fn shown_by_the_app(&self, id: TerminalId) -> Result<Option<Answer>, TerminalRefused> {
        let (row, rev) = self.change_unless_stopping(|entries| {
            find(entries, id).map(|entry| {
                entry.app_shows = true;
                entry.row()
            })
        })?;
        Ok(row.map(|row| Answer { rev, row }))
    }

    fn answer(&self, id: TerminalId) -> Result<Answer, TerminalRefused> {
        let state = sync::lock(&self.state);
        let entry = state.entries.iter().find(|entry| entry.id == id);
        entry
            .map(|entry| Answer {
                rev: state.rev,
                row: entry.row(),
            })
            .ok_or(TerminalRefused::NotFound(id))
    }

    /// The first step of every close: `for_the_app` = the app does not show the terminal any more, which stands in the file ★before the program
    ///   is ended★, so a daemon that dies meanwhile does not open it again. Answers the entry.
    fn note_closed(
        &self,
        id: TerminalId,
        for_the_app: bool,
    ) -> Result<Option<Entry>, TerminalRefused> {
        let (entry, _) = self.change_unless_stopping(|entries| {
            find(entries, id).map(|entry| {
                entry.app_shows &= !for_the_app;
                entry.clone()
            })
        })?;
        Ok(entry)
    }

    /// The console is told first and without a lock, because that can block; then the entry takes what the console has, together with a new
    ///   revision. Of two sizes that overlap, the later commit finds the session's last one, whoever sent it.
    fn resize(&self, id: TerminalId, size: Size) -> Result<bool, PtyError> {
        loop {
            let run = match self.entry(id).map(|entry| entry.phase) {
                Some(Phase::Running(run)) => {
                    run.session.resize(size.0, size.1)?;
                    Some(run)
                }
                _ => None,
            };
            let _writer = sync::lock(&self.writer);
            let mut state = sync::lock(&self.state);
            let state = &mut *state;
            let Some(entry) = find(&mut state.entries, id) else {
                if run.is_some() {
                    return Ok(false);
                }
                // Listed at the end of its open, with this size ([`Self::publish`]).
                let opening = state.opening.get_mut(&id).ok_or(PtyError::NotFound(id.0))?;
                *opening = Some(size);
                return Ok(false);
            };
            let now = match (&run, entry.run()) {
                (Some(run), Some(present)) if Arc::ptr_eq(run, present) => run.session.size(),
                (Some(_), _) => return Ok(false),
                // It was started since the look above: this size is for the run it has now.
                (None, _) if matches!(entry.phase, Phase::Running(_)) => continue,
                (None, _) => size,
            };
            if entry.size == now {
                return Ok(false);
            }
            entry.size = now;
            state.rev += 1;
            return Ok(true);
        }
    }

    /// The size that is wanted of the next run of `id`: the entry's, or what was sent while it opens.
    fn wanted_size(&self, id: TerminalId) -> Option<Size> {
        let state = sync::lock(&self.state);
        let entry = state.entries.iter().find(|entry| entry.id == id);
        entry
            .map(|entry| entry.size)
            .or_else(|| state.opening.get(&id).copied().flatten())
    }

    fn reserve(&self, id: TerminalId) -> Result<Reserved<'_>, TerminalRefused> {
        let mut state = sync::lock(&self.state);
        let listed = |id| state.entries.iter().any(|entry| entry.id == id);
        // An id that has just been listed can still be reserved for a moment: it counts once.
        let taken = state.entries.len() + state.opening.keys().filter(|id| !listed(**id)).count();
        if taken >= MAX_TERMINALS {
            return Err(TerminalRefused::Full {
                limit: MAX_TERMINALS,
            });
        }
        state.opening.insert(id, None);
        Ok(Reserved { inner: self, id })
    }

    /// Starts the program of `entry` for a new run. The pump does not run yet ([`Self::publish`]).
    fn launch(&self, entry: &Entry) -> Result<Arc<Run>, LaunchRefused> {
        let (cols, rows) = entry.size;
        let Launched { transport, busy } =
            self.launcher
                .launch(entry.shell, Path::new(&entry.cwd), cols, rows)?;
        let (id, epoch) = (entry.id.0, next_incarnation_tag(entry.last_epoch));
        let core = Arc::new(OutputCore::new(
            id,
            epoch,
            Arc::new(Untold),
            TurnWiring::detached(),
        ));
        let intent = Arc::new(AtomicU8::new(TerminationIntent::None as u8));
        core.set_on_terminal(Box::new({
            let (intent, stopping) = (intent.clone(), self.stopping.clone());
            let ends = self.reaper_tx.clone();
            move |reason: TerminalReason| {
                let _ = ends.send(ReaperCmd::Reap(ReapMsg {
                    id,
                    epoch,
                    reason,
                    intent_at_finish: TerminationIntent::from_u8(intent.load(Ordering::SeqCst)),
                    shutting_down_at_finish: stopping.load(Ordering::SeqCst),
                }));
            }
        }));
        let session = Session::new(
            Path::new(&entry.cwd).to_owned(),
            cols,
            rows,
            intent,
            core,
            transport,
        );
        tracing::info!(terminal = %entry.id, epoch, shell = %entry.shell, "terminal started");
        Ok(Arc::new(Run {
            session: Arc::new(session),
            busy,
        }))
    }

    /// Puts a started run (or a failed start, or an open without one) into the entries and only then starts its pump, so that its end always finds
    ///   the entry. A size that was sent while the program started is given to it first; `put` gets the one it then has. Once the daemon stops
    ///   nothing is put in and the program is ended.
    // ADR-0019
    fn publish(
        &self,
        id: TerminalId,
        phase: Phase,
        put: impl FnOnce(&mut Vec<Entry>, Phase, Option<Size>) -> TerminalRow,
    ) -> Result<Answer, TerminalRefused> {
        let started = match &phase {
            Phase::Running(run) => Some(Arc::clone(run)),
            _ => None,
        };
        let mut given = None;
        let published = loop {
            let writer = sync::lock(&self.writer);
            if self.stopping.load(Ordering::SeqCst) {
                break Err(TerminalRefused::Stopping);
            }
            // No size changes while `writer` is held. The console is told without it, and then somebody may have sent another.
            let wanted = self.wanted_size(id);
            let has = started.as_ref().map(|run| run.session.size());
            if let (Some(run), Some(size)) = (&started, wanted) {
                if has != wanted && given != wanted {
                    drop(writer);
                    given = wanted;
                    if let Err(e) = run.session.resize(size.0, size.1) {
                        tracing::warn!(terminal = %id, "terminal keeps its first size: {e}");
                    }
                    continue;
                }
            }
            break Ok(self.change(&writer, |entries| put(entries, phase, has.or(wanted))));
        };
        if let Some(run) = started {
            match &published {
                Ok(_) => run.session.start_pump(),
                Err(_) => run.end(),
            }
        }
        published.map(|(row, rev)| Answer { rev, row })
    }

    /// Ends the last run of `entry`, also one that is over by its output only, and takes the entry out. The caller holds its place in the
    ///   line, so nobody starts it meanwhile.
    fn end(&self, entry: &Entry) {
        if let Some(run) = entry.run() {
            run.end();
        }
        let writer = sync::lock(&self.writer);
        self.change(&writer, |entries| {
            entries.retain(|other| other.id != entry.id);
        });
        drop(writer);
        tracing::info!(terminal = %entry.id, "terminal closed");
    }

    /// The end of a program that nobody closed, on the reaper thread. After 0 the terminal goes, after anything else its screen stays.
    fn take_end(&self, msg: ReapMsg) {
        let closed = msg.intent_at_finish == TerminationIntent::UserKill;
        if closed || msg.shutting_down_at_finish {
            return;
        }
        let code = match &msg.reason {
            TerminalReason::Exited { code } => *code,
            _ => None,
        };
        let id = TerminalId(msg.id);
        if code.is_none() {
            // Its output is over - the pump broke, or the console did - and nobody knows of the program itself: it could run on unseen.
            if let Some(run) = self.entry(id).as_ref().and_then(Entry::run) {
                if run.session.epoch() == msg.epoch {
                    run.session.kill(END_WAIT);
                }
            }
        }
        let taken = self.change_unless_stopping(|entries| {
            let ended = entries.iter().position(|entry| {
                entry.id == id
                    && matches!(&entry.phase, Phase::Running(run) if run.session.epoch() == msg.epoch)
            });
            let Some(at) = ended else {
                return false;
            };
            if code == Some(0) {
                entries.remove(at);
            } else if let Phase::Running(run) = entries[at].phase.clone() {
                entries[at].turn_to(Phase::Ended { run, code });
            }
            true
        });
        if matches!(taken, Ok((true, _))) {
            tracing::info!(terminal = %id, epoch = msg.epoch, ?code, "terminal ended");
        }
    }

    fn change_unless_stopping<R>(
        &self,
        edit: impl FnOnce(&mut Vec<Entry>) -> R,
    ) -> Result<(R, u64), TerminalRefused> {
        let writer = sync::lock(&self.writer);
        if self.stopping.load(Ordering::SeqCst) {
            return Err(TerminalRefused::Stopping);
        }
        Ok(self.change(&writer, edit))
    }

    /// ★The only way the entries change★, but for a size (`resize`, which no file and no list to all waits for): the file first, when it would say something else, then the entries, their revision and the list that
    ///   goes out, in one look at `state`. Answers `edit`'s value and the revision after it.
    /// A failed write is logged by the store and the change stands: a terminal that ended comes back as a new shell after a restart of the
    ///   daemon, or one just opened is not there then.
    fn change<R>(
        &self,
        _writer: &MutexGuard<'_, ()>,
        edit: impl FnOnce(&mut Vec<Entry>) -> R,
    ) -> (R, u64) {
        let before = sync::lock(&self.state).entries.clone();
        let mut after = before.clone();
        let answer = edit(&mut after);
        if stored(&after) != stored(&before) {
            let _ = self.store.save(&stored(&after));
        }
        let mut state = sync::lock(&self.state);
        let told = rows(&after) != rows(&before);
        state.entries = after;
        if told {
            state.rev += 1;
            self.sink.list_changed(&list_of(&state));
        }
        (answer, state.rev)
    }
}

/// An id that counts as open while its first program starts.
struct Reserved<'a> {
    inner: &'a Inner,
    id: TerminalId,
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        sync::lock(&self.inner.state).opening.remove(&self.id);
    }
}

fn list_of(state: &State) -> TerminalList {
    TerminalList {
        rev: state.rev,
        terminals: rows(&state.entries),
    }
}

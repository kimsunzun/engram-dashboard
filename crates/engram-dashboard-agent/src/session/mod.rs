//! A running program, and what an agent adds to it.
//!
//! - [`Session`] (this file) — one running program = [`OutputCore`] (output side) + `Box<dyn AgentTransport>` (channel/resource side),
//!   exposing a surface independent of the transport kind.
//! - [`AgentSession`] (`agent.rs`) — owns one `Session` and adds what only an agent has.
//!
//! Ownership split: the child, its terminal or pipes, its process group and the shutdown → transport (a chat link also its turn state
//!   and input queue — `acp/link.rs` `State`); subscribers/replay/seq/status/finalized and the waiting-input registry with its seal, id and
//!   epoch → core (OutputCore — the session only reads that registry, ADR-0231); cwd/cols/rows and the exit intent → `Session`; the
//!   first-submission latch and the mid-turn policy → `AgentSession`.
//! Every method touches only its own fields (the size's atomic) or delegates to core/transport. Zero tauri imports.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_platform::pty::IS_CONPTY;

use crate::output_core::OutputCore;
use crate::transport::AgentTransport;
use crate::types::{
    AgentId, AgentStatus, Incarnation, InputEvent, OutputChunk, OutputSink, PtyError, PtyFacts,
    SinkId, SubscribeReply, TerminationIntent,
};

mod agent;
#[cfg(test)]
mod testing;

pub use agent::AgentSession;

/// One running program. ★Nothing that only an agent has goes in here★ (backend, turns, mail, session id) — a plain terminal is no agent.
// ADR-0603
///
/// Its id and epoch are the core's, so a subscribe reply never names another incarnation than the frames that follow it.
// ADR-0226
pub struct Session {
    cwd: PathBuf,
    /// Columns and rows in one word, so nobody reads half a new size ([`Self::size`]).
    size: AtomicU32,
    /// Held over one whole [`Self::resize`] — readers of the size do not take it. Order: this one, then the replay lock for a moment
    ///   (`OutputCore::record_pty_size`), never the other way round.
    // ADR-0006
    resizing: Mutex<()>,
    /// User exit intent. Why `Arc`: the finalize hook closure captures the same value shared.
    intent: Arc<AtomicU8>,
    core: Arc<OutputCore>,
    transport: Box<dyn AgentTransport>,
}

fn size_word(cols: u16, rows: u16) -> u32 {
    u32::from(cols) << 16 | u32::from(rows)
}

/// Whether the program's output is terminal bytes, written for the size of a terminal.
// ADR-0564 · ADR-0567
fn draws_terminal(transport: &dyn AgentTransport) -> bool {
    transport.capabilities().output.terminal_bytes
}

impl Session {
    /// Composite session creation. **The pump is not started here** — the owner starts it once the session stands (`start_pump`), and never before: the terminal's first size, recorded below, must stand in front of its first byte.
    // ADR-0567
    pub fn new(
        cwd: PathBuf,
        cols: u16,
        rows: u16,
        intent: Arc<AtomicU8>,
        core: Arc<OutputCore>,
        transport: Box<dyn AgentTransport>,
    ) -> Self {
        // ADR-0567: the size the terminal was created with is the first of its list.
        if draws_terminal(&*transport) {
            core.record_pty_size(cols, rows);
        }
        Self {
            cwd,
            size: AtomicU32::new(size_word(cols, rows)),
            resizing: Mutex::new(()),
            intent,
            core,
            transport,
        }
    }

    pub fn id(&self) -> AgentId {
        self.core.id()
    }

    /// The marker of this run — fixed from its creation on.
    pub fn epoch(&self) -> u32 {
        self.core.epoch()
    }

    pub fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// User exit intent tagging (ADR-0019) — a kill calls it **before** transport.shutdown, because the finish hook snapshots the
    ///   value at finish: set after, the pump would finish without observing UserKill (the order prevents the race).
    pub fn set_intent(&self, intent: TerminationIntent) {
        self.intent.store(intent as u8, Ordering::SeqCst);
    }

    /// The exit intent observed so far. ★Read with `Ordering::SeqCst`★ (pairs with `set_intent`). ★A new `Arc<AtomicU8>` per
    ///   incarnation★ (`AgentManager` `spawn_session`) — the previous incarnation's kill intent is not visible.
    // ADR-0019
    pub fn termination_intent(&self) -> TerminationIntent {
        TerminationIntent::from_u8(self.intent.load(Ordering::SeqCst))
    }

    /// Delegates the pump startup (transport.start). ★ADR-0019 reaper order★: the owner starts a session **after inserting** it into
    ///   its map, so a pump that immediately sends EOF→finish→ReapMsg finds it there (start before insert → the hook send points at an id
    ///   not in the map → zombie). attach_pump completes synchronously inside start, so it is independent of insert order (no effect on
    ///   join_pump).
    pub fn start_pump(&self) {
        self.transport.start(self.core.clone());
    }

    /// Hands the bytes to the program as they are, in one write. `Ok` = accepted, not arrived ([`crate::transport::input_queue`]).
    ///
    /// ★An agent's input reaches this only through [`AgentSession`]★, which first counts the turn and refuses during a user kill
    ///   (`count_turn_submission`).
    // ADR-0226
    pub fn write_raw(&self, bytes: &[u8]) -> Result<(), PtyError> {
        self.transport.send_input(InputEvent::Raw(bytes.to_vec()))
    }

    /// `true` = the size is another one now. ★One resize at a time★, the terminal's own included: of two that overlap, the size kept here would
    ///   otherwise not have to be the terminal's, and neither might see a change. ★The only way to a new size★ — one that goes past it leaves the
    ///   replay's list of sizes wrong (`OutputCore::record_pty_size`).
    // ADR-0555
    // ADR-0567
    pub fn resize(&self, cols: u16, rows: u16) -> Result<bool, PtyError> {
        let _one_at_a_time = self.resizing.lock().expect("resizing poisoned");
        let before = self.size();
        // ADR-0567: noted before the terminal is told, or its redraw could stand in front of the note. ★No replay lock over the call★ — a
        //   resize can block while the terminal is paused, and the pump needs that lock to read on (ADR-0562).
        let draws_terminal = draws_terminal(&*self.transport);
        if draws_terminal {
            self.core.record_pty_size(cols, rows);
        }
        if let Err(refused) = self.transport.resize(cols, rows) {
            if draws_terminal {
                self.core.record_pty_size(before.0, before.1);
            }
            return Err(refused);
        }
        self.size.store(size_word(cols, rows), Ordering::Relaxed);
        Ok(before != (cols, rows))
    }

    /// Forced resource teardown, then waiting for the pump. **The order shutdown THEN join_pump is the core of the kill causality**:
    ///   shutdown destroys the transport's resources so the
    /// pump's read wakes and ends (→ `core.finish(Killed)`), and join_pump waits for that end; reversed, it hangs on a live pump.
    ///
    /// Only the join is bounded (`timeout`); `shutdown` has no bound of its own. For a PTY transport on Windows it returns because a
    ///   running pump keeps draining after shutdown until the master is closed — one paused by a slow viewer is released by the shutdown
    ///   first (ADR-0562) — or, when the pump never started, the shutdown drains it itself (`transport::pty::drain_unread`). Otherwise
    ///   `ClosePseudoConsole` can block (rule = `transport::pty::run_pump`; after a contained pump panic the close can still block —
    ///   S34 TRD §3B residual).
    // ADR-0001
    pub fn kill(&self, timeout: Duration) {
        self.transport.shutdown();
        self.core.join_pump(timeout);
    }

    /// Transitional Exiting transition — the manager calls it first right before kill (stage 6). enter_exiting and kill are
    /// separate verbs. false if terminal (already exited).
    pub fn enter_exiting(&self) -> bool {
        self.core.enter_exiting()
    }

    pub fn subscribe(&self, sink: Arc<dyn OutputSink>) -> SinkId {
        self.core.subscribe(sink)
    }

    /// `on_ready`: called once right before the replay is sent (under the subscribers lock) — delegated to core (invariant 2/TOCTOU).
    ///
    /// Compares `requested_epoch` with **this session's** marker to decide whether to continue by seq. The response passed to `on_ready`
    ///   and the one returned are the same value — marker, resume marker and replay all come from this one incarnation.
    ///
    /// `continues_conversation` = the owner's answer for [`Incarnation::continues_conversation`], `false` for a program without one. It comes
    ///   in as an argument because `on_ready` must already see it.
    // ADR-0226
    pub fn subscribe_from(
        &self,
        sink: Arc<dyn OutputSink>,
        after_seq: Option<u64>,
        requested_epoch: Option<u32>,
        continues_conversation: bool,
        on_ready: impl FnOnce(&SubscribeReply),
    ) -> SubscribeReply {
        let incarnation = Incarnation {
            epoch: self.epoch(),
            continues_conversation,
        };
        let epoch_matches = requested_epoch == Some(self.epoch());
        let draws_terminal = draws_terminal(&*self.transport);
        let mut pty = None;
        let outcome = self
            .core
            .subscribe_from(sink, after_seq, epoch_matches, |outcome| {
                // ADR-0564: without the `resizing` lock — a resize can hold it while a paused console blocks, and this runs under the
                //   subscribers lock. So the size can be ahead of a paused console's (accepted).
                let (cols, rows) = self.size();
                pty = draws_terminal.then_some(PtyFacts {
                    cols,
                    rows,
                    conpty: IS_CONPTY,
                });
                on_ready(&SubscribeReply {
                    outcome: outcome.clone(),
                    incarnation,
                    pty,
                })
            });
        SubscribeReply {
            outcome,
            incarnation,
            pty,
        }
    }

    pub fn unsubscribe(&self, sink_id: SinkId) {
        self.core.unsubscribe(sink_id);
    }

    pub fn snapshot(&self) -> Vec<OutputChunk> {
        self.core.snapshot()
    }

    /// The last console bytes, at most `max_bytes` (contract and cost in `OutputCore::terminal_tail`).
    // ADR-0172
    pub fn terminal_tail(&self, max_bytes: usize) -> Vec<u8> {
        self.core.terminal_tail(max_bytes)
    }

    /// The tail of the **diagnostic (stderr) text** this incarnation emitted (contract and cap in `OutputCore::diagnostic_tail`).
    ///
    /// ★The pair of `terminal_tail`, not a substitute★: the two streams fill exclusively by transport — a pipe (structured) session fills
    ///   this and leaves the ring empty; a PTY session is the
    ///   opposite. So the classification caller passes them **merged**.
    // ADR-0172
    pub fn diagnostic_tail(&self) -> String {
        self.core.diagnostic_tail()
    }

    pub fn status(&self) -> AgentStatus {
        self.core.status()
    }

    /// Columns and rows of one and the same resize.
    pub fn size(&self) -> (u16, u16) {
        let word = self.size.load(Ordering::Relaxed);
        ((word >> 16) as u16, word as u16)
    }

    /// For one of the two alone; both together = [`Self::size`].
    pub fn cols(&self) -> u16 {
        self.size().0
    }

    pub fn rows(&self) -> u16 {
        self.size().1
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{harness_caps, CapturingTransport, EmitCapturingSink, NoopStatusSink};
    use super::*;
    use crate::types::{OutputEvent, ReplayKind, StatusSink, TerminalReason, TransportCaps};
    use engram_dashboard_base::testing::wait_until;

    const EPOCH: u32 = 7;
    const GUARD: Duration = Duration::from_secs(60);

    fn session_over(transport: Box<dyn AgentTransport>) -> Session {
        session_telling(Arc::new(NoopStatusSink), transport)
    }

    fn session_telling(
        status_sink: Arc<dyn StatusSink>,
        transport: Box<dyn AgentTransport>,
    ) -> Session {
        Session::new(
            PathBuf::from("."),
            80,
            24,
            Arc::new(AtomicU8::new(0)),
            Arc::new(OutputCore::new(
                uuid::Uuid::new_v4(),
                EPOCH,
                status_sink,
                crate::output_core::TurnWiring::detached(),
            )),
            transport,
        )
    }

    /// Notes at each resize whether the session holds its resize lock.
    struct LockWatchingTransport {
        session: Arc<std::sync::OnceLock<std::sync::Weak<Session>>>,
        held: Arc<Mutex<Vec<bool>>>,
    }
    impl AgentTransport for LockWatchingTransport {
        fn start(&self, _core: Arc<OutputCore>) {}
        fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
            Ok(())
        }
        fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
            let session = self.session.get().and_then(std::sync::Weak::upgrade);
            let held = session.is_some_and(|session| session.resizing.try_lock().is_err());
            self.held.lock().unwrap().push(held);
            Ok(())
        }
        fn interrupt(&self) -> Result<(), PtyError> {
            Ok(())
        }
        fn shutdown(&self) {}
        fn capabilities(&self) -> TransportCaps {
            harness_caps()
        }
    }

    /// What the terminal does with a new size: the output it goes into, columns, rows.
    type OnResize = dyn Fn(&OutputCore, u16, u16) -> Result<(), PtyError> + Send + Sync;

    /// Runs `on_resize` where a real one tells the console the new size.
    struct ResizingTransport {
        /// Its output is terminal bytes.
        terminal: bool,
        core: std::sync::OnceLock<Arc<OutputCore>>,
        on_resize: Box<OnResize>,
    }
    impl AgentTransport for ResizingTransport {
        fn start(&self, core: Arc<OutputCore>) {
            let _ = self.core.set(core);
        }
        fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
            Ok(())
        }
        fn resize(&self, cols: u16, rows: u16) -> Result<(), PtyError> {
            (self.on_resize)(self.core.get().expect("started"), cols, rows)
        }
        fn interrupt(&self) -> Result<(), PtyError> {
            Ok(())
        }
        fn shutdown(&self) {}
        fn capabilities(&self) -> TransportCaps {
            let mut caps = harness_caps();
            caps.output.terminal_bytes = self.terminal;
            caps
        }
    }

    fn session_resizing(
        terminal: bool,
        on_resize: impl Fn(&OutputCore, u16, u16) -> Result<(), PtyError> + Send + Sync + 'static,
    ) -> Session {
        let session = session_over(Box::new(ResizingTransport {
            terminal,
            core: std::sync::OnceLock::new(),
            on_resize: Box::new(on_resize),
        }));
        session.start_pump();
        session
    }

    fn print(core: &OutputCore, text: &str) {
        core.emit(OutputEvent::TerminalBytes(text.as_bytes().to_vec()));
    }

    /// The answer the daemon's size notice hangs on, decided under the lock the terminal's own resize runs under.
    // ADR-0555
    #[test]
    fn a_resize_says_whether_the_size_changed_and_runs_one_at_a_time() {
        let cell = Arc::new(std::sync::OnceLock::new());
        let held = Arc::new(Mutex::new(Vec::new()));
        let session = Arc::new(session_over(Box::new(LockWatchingTransport {
            session: cell.clone(),
            held: held.clone(),
        })));
        let _ = cell.set(Arc::downgrade(&session));

        assert!(!session.resize(80, 24).unwrap(), "the size it has");
        assert!(session.resize(100, 24).unwrap());
        assert!(session.resize(100, 30).unwrap());
        assert!(!session.resize(100, 30).unwrap());
        assert_eq!((session.cols(), session.rows()), (100, 30));
        assert_eq!(*held.lock().unwrap(), [true; 4]);
    }

    /// Two sizes come by turns; whoever looks sees one of them, never the columns of one with the rows of the other.
    #[test]
    fn nobody_reads_half_a_new_size() {
        let session = session_over(Box::new(CapturingTransport {
            captured: Arc::default(),
            fail_from: None,
        }));
        let sizes = [(80, 24), (200, 60)];
        let over = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                for n in 0..20_000 {
                    let (cols, rows) = sizes[n % 2];
                    session.resize(cols, rows).unwrap();
                }
                over.store(true, Ordering::SeqCst);
            });
            while !over.load(Ordering::SeqCst) {
                assert!(sizes.contains(&session.size()));
            }
        });
    }

    // ── ADR-0567: the sizes a replay carries ──

    /// The sizes a full replay carries now, as (from_seq, cols, rows).
    fn replay_sizes(core: &OutputCore) -> Vec<(u64, u16, u16)> {
        let sink = Arc::new(EmitCapturingSink {
            id: uuid::Uuid::new_v4(),
            seen: Arc::new(Mutex::new(Vec::new())),
        });
        let sizes = core.subscribe_from(sink, None, true, |_| {}).pty_sizes;
        sizes.iter().map(|s| (s.from_seq, s.cols, s.rows)).collect()
    }

    /// Both while the console still holds the call: the size stands already, and output goes on — a paused console waits for the pump, which
    ///   needs the replay lock (ADR-0562).
    #[test]
    fn a_size_stands_before_the_console_is_told_and_a_console_that_blocks_stops_no_output() {
        const GUARD: Duration = Duration::from_secs(60);
        let (entered_tx, entered) = std::sync::mpsc::channel();
        let (let_on, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let session = Arc::new(session_resizing(true, move |_core, _cols, _rows| {
            let _ = entered_tx.send(());
            let _ = held.lock().unwrap().recv_timeout(3 * GUARD);
            Ok(())
        }));
        print(&session.core, "before");
        let resizing = std::thread::spawn({
            let session = session.clone();
            move || session.resize(100, 30)
        });
        entered
            .recv_timeout(GUARD)
            .expect("the console was never told");

        let (seen_tx, seen) = std::sync::mpsc::channel();
        let printing = std::thread::spawn({
            let core = session.core.clone();
            move || {
                print(&core, "meanwhile");
                let _ = seen_tx.send(replay_sizes(&core));
            }
        });
        let sizes = seen.recv_timeout(GUARD);
        let _ = let_on.send(());
        assert!(resizing.join().unwrap().unwrap());
        printing.join().unwrap();
        assert_eq!(
            sizes.expect("the resize holds the replay lock over the call"),
            [(0, 80, 24), (1, 100, 30)]
        );
    }

    /// The console's redraw is addressed for the new size, so that size has to stand in front of it, whatever the program prints meanwhile.
    #[test]
    fn a_redraw_never_stands_in_front_of_its_size_while_a_program_prints() {
        const PRINTED: usize = 2_000;
        let session = session_resizing(true, |core, cols, rows| {
            print(core, &format!("redraw {cols} {rows}"));
            Ok(())
        });
        let start = Arc::new(std::sync::Barrier::new(2));
        let program = std::thread::spawn({
            let (core, start) = (session.core.clone(), start.clone());
            move || {
                start.wait();
                for _ in 0..PRINTED {
                    print(&core, "line");
                }
            }
        });
        start.wait();
        for rows in 30..80 {
            session.resize(100, rows).unwrap();
        }
        program.join().unwrap();

        let sizes = replay_sizes(&session.core);
        let mut redraws = 0;
        for chunk in session.snapshot() {
            let text = String::from_utf8(chunk.data).unwrap();
            let Some(size) = text.strip_prefix("redraw ") else {
                continue;
            };
            let in_force = sizes.iter().rfind(|(from, ..)| *from <= chunk.seq);
            let (_, cols, rows) = in_force.expect("a size from the start");
            assert_eq!(size, format!("{cols} {rows}"), "frame {}", chunk.seq);
            redraws += 1;
        }
        assert_eq!(redraws, 50);
    }

    #[test]
    fn a_refused_resize_puts_the_old_size_back() {
        let prints = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let session = session_resizing(true, {
            let prints = prints.clone();
            move |core, _cols, _rows| {
                if prints.load(Ordering::SeqCst) {
                    print(core, "meanwhile");
                }
                Err(PtyError::SpawnFailed("resize: refused".into()))
            }
        });
        print(&session.core, "before");
        assert!(session.resize(100, 30).is_err());
        assert_eq!(replay_sizes(&session.core), [(0, 80, 24)]);

        prints.store(true, Ordering::SeqCst);
        assert!(session.resize(100, 30).is_err());
        assert_eq!(
            replay_sizes(&session.core),
            [(0, 80, 24), (1, 100, 30), (2, 80, 24)]
        );
        assert_eq!((session.cols(), session.rows()), (80, 24));
    }

    #[test]
    fn an_agent_without_a_terminal_has_no_sizes() {
        let session = session_resizing(false, |_core, _cols, _rows| Ok(()));
        session.resize(100, 30).unwrap();
        assert_eq!(replay_sizes(&session.core), []);
    }

    // ── ADR-0603: a program without an agent ──

    /// What a viewer gets, in order: `on_ready` and every frame.
    #[derive(Debug, PartialEq)]
    enum Got {
        Ready,
        Bytes(u64, Vec<u8>),
    }

    struct ViewerSink {
        id: SinkId,
        got: Arc<Mutex<Vec<Got>>>,
    }
    impl OutputSink for ViewerSink {
        fn send(
            &self,
            frame: crate::types::OutputFrame<'_>,
        ) -> Result<(), crate::types::SinkError> {
            let crate::types::OutputPayload::Bytes(bytes) = frame.payload else {
                panic!("a terminal put out something else than bytes: {frame:?}");
            };
            self.got
                .lock()
                .unwrap()
                .push(Got::Bytes(frame.seq, bytes.to_vec()));
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
    }

    fn viewer() -> (Arc<ViewerSink>, Arc<Mutex<Vec<Got>>>) {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::new(ViewerSink {
            id: uuid::Uuid::new_v4(),
            got: got.clone(),
        });
        (sink, got)
    }

    fn capturing() -> (Session, Arc<Mutex<Vec<Vec<u8>>>>) {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let session = session_over(Box::new(CapturingTransport {
            captured: captured.clone(),
            fail_from: None,
        }));
        (session, captured)
    }

    #[test]
    fn a_plain_session_replays_what_was_printed_and_then_goes_on_live() {
        let (session, _captured) = capturing();
        print(&session.core, "one");
        print(&session.core, "two");

        let (sink, got) = viewer();
        let mut at_ready = None;
        let reply = session.subscribe_from(sink, None, None, false, |reply| {
            at_ready = Some((reply.incarnation, reply.pty));
            got.lock().unwrap().push(Got::Ready);
        });
        print(&session.core, "three");

        assert_eq!(
            *got.lock().unwrap(),
            [
                Got::Ready,
                Got::Bytes(0, b"one".to_vec()),
                Got::Bytes(1, b"two".to_vec()),
                Got::Bytes(2, b"three".to_vec()),
            ]
        );
        let incarnation = Incarnation {
            epoch: EPOCH,
            continues_conversation: false,
        };
        let pty = Some(PtyFacts {
            cols: 80,
            rows: 24,
            conpty: IS_CONPTY,
        });
        assert_eq!((reply.incarnation, reply.pty), (incarnation, pty));
        assert_eq!(at_ready, Some((incarnation, pty)));

        let (sink, got) = viewer();
        let reply = session.subscribe_from(sink, Some(1), Some(EPOCH), false, |_| {});
        assert_eq!(reply.outcome.kind, ReplayKind::Resumed);
        assert_eq!(*got.lock().unwrap(), [Got::Bytes(2, b"three".to_vec())]);
    }

    #[test]
    fn a_plain_session_writes_every_input_as_it_is_and_nothing_else() {
        let (session, captured) = capturing();
        let inputs: [&[u8]; 5] = [b"dir", b"\r", b"\x1b[A", b"\x03", b"\xff\x00\r\n"];
        for input in inputs {
            session.write_raw(input).unwrap();
        }
        assert_eq!(*captured.lock().unwrap(), inputs);
    }

    /// Notes every call by name; a plain terminal gives its owner nothing but its status.
    struct RecordingStatusSink(Arc<Mutex<Vec<String>>>);
    impl RecordingStatusSink {
        fn note(&self, call: impl Into<String>) {
            self.0.lock().unwrap().push(call.into());
        }
    }
    impl StatusSink for RecordingStatusSink {
        fn status_changed(&self, _id: AgentId, status: AgentStatus, epoch: u32) {
            self.note(format!("{status:?} of {epoch}"));
        }
        fn agent_list_updated(&self, _agents: Vec<crate::types::AgentInfo>) {
            self.note("agent_list_updated");
        }
        fn usage_observed(&self, _obs: crate::usage::UsageObservation) {
            self.note("usage_observed");
        }
        fn turn_ended(&self, _id: AgentId, _epoch: u32) {
            self.note("turn_ended");
        }
        fn inputs_drained(&self, _id: AgentId, _epoch: u32) {
            self.note("inputs_drained");
        }
        fn input_ready(&self, _id: AgentId, _epoch: u32) {
            self.note("input_ready");
        }
    }

    /// A program whose pump prints once and then waits for its end: the one `end` gives, or the shutdown. It says that it is through only
    ///   once somebody waits for that — until then the end it announced can be seen and the pump still runs.
    struct EndingTransport {
        end: std::sync::mpsc::Sender<TerminalReason>,
        ends: Mutex<Option<std::sync::mpsc::Receiver<TerminalReason>>>,
        order: Arc<Mutex<Vec<&'static str>>>,
    }
    impl AgentTransport for EndingTransport {
        fn start(&self, core: Arc<OutputCore>) {
            let ends = self.ends.lock().unwrap().take().expect("started once");
            let (done, done_rx) = std::sync::mpsc::channel();
            let pump = std::thread::spawn({
                let (core, order) = (core.clone(), self.order.clone());
                move || {
                    print(&core, "prompt");
                    if let Ok(reason) = ends.recv_timeout(3 * GUARD) {
                        core.finish(reason);
                    }
                    let nobody_waited = || !order.lock().unwrap().is_empty();
                    wait_until(GUARD, || core.join_begun() || nobody_waited());
                    order.lock().unwrap().push("pump through");
                    let _ = done.send(());
                }
            });
            core.attach_pump(pump, done_rx);
        }
        fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
            Ok(())
        }
        fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
            Ok(())
        }
        fn interrupt(&self) -> Result<(), PtyError> {
            Ok(())
        }
        fn shutdown(&self) {
            let _ = self.end.send(TerminalReason::Killed);
        }
        fn capabilities(&self) -> TransportCaps {
            harness_caps()
        }
    }

    struct Ending {
        session: Session,
        end: std::sync::mpsc::Sender<TerminalReason>,
        told: Arc<Mutex<Vec<String>>>,
        order: Arc<Mutex<Vec<&'static str>>>,
    }

    fn ending() -> Ending {
        let (end, ends) = std::sync::mpsc::channel();
        let told = Arc::new(Mutex::new(Vec::new()));
        let order = Arc::new(Mutex::new(Vec::new()));
        let session = session_telling(
            Arc::new(RecordingStatusSink(told.clone())),
            Box::new(EndingTransport {
                end: end.clone(),
                ends: Mutex::new(Some(ends)),
                order: order.clone(),
            }),
        );
        Ending {
            session,
            end,
            told,
            order,
        }
    }

    #[test]
    fn a_plain_session_is_over_when_its_kill_returns() {
        let Ending {
            session,
            end: _end,
            told,
            order,
        } = ending();
        session.start_pump();
        session.set_intent(TerminationIntent::UserKill);
        assert!(session.enter_exiting());
        session.kill(GUARD);
        order.lock().unwrap().push("kill returned");

        assert_eq!(*order.lock().unwrap(), ["pump through", "kill returned"]);
        assert!(matches!(session.status(), AgentStatus::Killed));
        assert_eq!(session.termination_intent(), TerminationIntent::UserKill);
        assert_eq!(*told.lock().unwrap(), ["Exiting of 7", "Killed of 7"]);
        assert_eq!(session.terminal_tail(64), b"prompt");
        assert!(!session.enter_exiting(), "an end is not taken back");
    }

    #[test]
    fn a_plain_session_that_exits_by_itself_keeps_its_code_and_its_screen() {
        let Ending {
            session, end, told, ..
        } = ending();
        session.start_pump();
        end.send(TerminalReason::Exited { code: Some(3) }).unwrap();
        session.core.join_pump(GUARD);

        assert!(matches!(
            session.status(),
            AgentStatus::Exited { code: Some(3) }
        ));
        assert_eq!(session.termination_intent(), TerminationIntent::None);
        assert_eq!(*told.lock().unwrap(), ["Exited { code: Some(3) } of 7"]);
        let (sink, got) = viewer();
        session.subscribe(sink);
        assert_eq!(*got.lock().unwrap(), [Got::Bytes(0, b"prompt".to_vec())]);
    }
}

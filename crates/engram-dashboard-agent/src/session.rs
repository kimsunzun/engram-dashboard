//! AgentSession — one agent = OutputCore (output side) + `Box<dyn AgentTransport>` (channel/resource side), exposing a surface independent
//!   of the transport kind.
//!
//! Ownership split: the child, its terminal or pipes, its process group and the shutdown → transport (a chat link also its turn state
//!   and input queue — `acp/link.rs` `State`); subscribers/replay/seq/status/finalized and the waiting-input registry with its seal → core
//!   (OutputCore — the session only reads that registry, ADR-0231); id/cwd/epoch/cols/rows, the first-submission latch and the mid-turn
//!   policy → here.
//! Every method touches only its own fields (cols/rows atomics) or delegates to core/transport. Zero tauri imports.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::sync;
use engram_dashboard_platform::pty::IS_CONPTY;

use crate::backend::InputEncoder;
use crate::launch::LaunchLease;
use crate::output_core::OutputCore;
use crate::queued_input::{overlay_unconfirmed, ListedRow, QueuedInputs, RowPhase};
use crate::session_id_latch::SessionIdLatch;
use crate::transport::AgentTransport;
use crate::types::{
    AgentId, AgentStatus, BackendCaps, CancelError, CancelOutcome, Capabilities, Incarnation,
    InputEvent, InputOrigin, MidTurnPolicy, OutputChunk, OutputSink, PtyError, PtyFacts, SinkId,
    SubscribeReply, TerminationIntent, TurnInput, Withdraw, WriteOutcome,
};

pub struct AgentSession {
    pub id: AgentId,
    pub cwd: PathBuf,
    pub epoch: u32,
    pub cols: AtomicU16,
    pub rows: AtomicU16,
    /// Held over one whole [`Self::resize`] — readers of the size do not take it. Order: this one, then the replay lock for a moment
    ///   (`OutputCore::record_pty_size`), never the other way round.
    // ADR-0006
    resizing: Mutex<()>,
    /// User exit intent. Why `Arc`: the finalize hook closure captures the same value shared.
    intent: Arc<AtomicU8>,
    /// The caps (session/model) the backend (program) decided. manager.spawn computes them from profile.command and
    /// injects them — the transport does not know this value.
    backend_caps: BackendCaps,
    /// The input encoding applied **right before** write_input is passed to the transport (ADR-0044/0004).
    /// manager.spawn computes and injects it.
    encoder: InputEncoder,
    /// Whether this session is **a reader of mail** (eligibility for the mail recipient list) — the value the backend computed at spawn.
    ///
    /// ★Why the **session** holds it, not the profile (load-bearing)★: `DeleteProfile` does not kill a live session; deciding by the
    ///   profile would make a live shell whose
    ///   profile was deleted "unknown", put it back on the list, and execute envelopes as commands. The session knows what it was spawned as.
    reads_messages: bool,
    /// The wait between the body write and the submit write — grounds and value in `backend::SUBMIT_PACING`.
    ///
    /// ★The default is set by `new`, not a constructor argument★: a caller-chosen value would silently reintroduce the defect when an
    ///   assembly path passes 0. The only way to
    ///   lower it is one test-only seam.
    submit_pacing: Duration,
    /// The function that actually sleeps the wait above. In production it is a blocking sleep, and tests plug in one that **does not sleep
    ///   but only records the call**
    /// to assert "the wait was issued" without time measurement (= non-flaky).
    sleeper: fn(Duration),
    /// This incarnation launched to resume a stored conversation — invariant per incarnation. The subscription response carries it with `epoch`.
    /// ★The incarnation marker is not this field but `epoch` alone★ — putting a marker here too would make two markers.
    continues_conversation: bool,
    /// This incarnation's session id first-submission latch. `None` = the submission counting of the two input verbs is a no-op.
    session_id_latch: Option<Arc<SessionIdLatch>>,
    /// This incarnation's launch-material reclaim lease — the session only holds it; the reaper takes it out. `None` = nothing to
    /// reclaim (harness session) · already taken. A leaf lock (never call out while holding it).
    // TRD S25 §5-2 4 (c2) ②
    launch_lease: Mutex<Option<LaunchLease>>,
    /// Mid-turn input policy — the backend's reported value. Default (`with_mid_turn` not called) = `None` (today's path).
    // ADR-0231
    mid_turn: MidTurnPolicy,
    core: Arc<OutputCore>,
    transport: Box<dyn AgentTransport>,
}

/// Time limit for confirming a delivery write **actually went out** ([`AgentTransport::flush_input`]).
///
/// ★Balance★: too short → a briefly busy receiver (a TUI rendering a turn) is reported as a delivery failure and **the redelivery
///   duplicates**; too long → one stuck agent holds the delivery loop. ★The duplicate is worse★ (a failure is
///   retried; a duplicate makes the receiver read the same mail twice), so it leans generous.
/// ★Source★: the kill causality's `join_pump` cap, 5 s (ADR-0001) — the repo's number for 「it should have finished by now」.
/// ★Only mail delivery takes this wait★ — it already holds the caller 0.5 s for [`crate::backend::SUBMIT_PACING`], so **no new kind of
///   blocking**; the keystroke path (`write_input`) does not.
const INPUT_FLUSH_BUDGET: Duration = Duration::from_secs(5);

/// Production sleeper — this layer is a synchronous path, so it just sleeps blocking (the delivery loop being held that long is an
///   accepted property:
/// terminal reception is for demos, and async separation is a structural change and a separate decision).
fn blocking_sleep(d: Duration) {
    std::thread::sleep(d);
}

/// Whether the agent's output is terminal bytes, written for the size of a terminal.
// ADR-0564 · ADR-0567
fn draws_terminal(transport: &dyn AgentTransport) -> bool {
    transport.capabilities().output.terminal_bytes
}

impl AgentSession {
    /// Composite session creation. **The pump is not started here** — the manager starts it once the session stands (`start_pump`), and never before: the terminal's first size, recorded below, must stand in front of its first byte.
    // ADR-0567
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: AgentId,
        cwd: PathBuf,
        epoch: u32,
        cols: u16,
        rows: u16,
        intent: Arc<AtomicU8>,
        backend_caps: BackendCaps,
        encoder: InputEncoder,
        reads_messages: bool,
        core: Arc<OutputCore>,
        transport: Box<dyn AgentTransport>,
    ) -> Self {
        // ADR-0567: the size the terminal was created with is the first of its list.
        if draws_terminal(&*transport) {
            core.record_pty_size(cols, rows);
        }
        Self {
            id,
            cwd,
            epoch,
            cols: AtomicU16::new(cols),
            rows: AtomicU16::new(rows),
            resizing: Mutex::new(()),
            intent,
            backend_caps,
            encoder,
            reads_messages,
            submit_pacing: crate::backend::SUBMIT_PACING,
            sleeper: blocking_sleep,
            continues_conversation: false,
            session_id_latch: None,
            launch_lease: Mutex::new(None),
            mid_turn: MidTurnPolicy::None,
            core,
            transport,
        }
    }

    /// Carries incarnation facts — default (not called) = not a resume.
    // ADR-0226
    pub(crate) fn with_incarnation(mut self, continues_conversation: bool) -> Self {
        self.continues_conversation = continues_conversation;
        self
    }

    /// Carries the session id first-submission latch — default (not called) = no latch.
    ///
    /// ★If omitted at the production assembly point, every resume silently disappears★ — no submission is counted, no incarnation persists
    ///   its id, and each activation becomes a
    ///   new conversation with no error.
    /// ★A `TransportOwned` session does not count this latch's submissions★ — plug the latch's first-turn port into the link
    ///   ([`SessionIdLatch::first_turn_sink`] · assembly = `open_spawn`).
    // ADR-0226
    pub(crate) fn with_session_id_latch(mut self, latch: Arc<SessionIdLatch>) -> Self {
        self.session_id_latch = Some(latch);
        self
    }

    /// Loads the launch-material reclaim lease — default (not called) = no lease.
    ///
    /// ★Missing it at the production assembly point silently leaves the launched incarnation's volatile folder★ (until the boot sweep — no error).
    // TRD S25 §5-2 4 (c2) ②
    pub(crate) fn with_launch_lease(mut self, lease: LaunchLease) -> Self {
        self.launch_lease = Mutex::new(Some(lease));
        self
    }

    /// Takes this incarnation's launch-material reclaim lease — `None` from the second call. The only caller is the reaper that removed this session from the roster.
    // TRD S25 §5-2 4 (c2) ②
    pub(crate) fn take_launch_lease(&self) -> Option<LaunchLease> {
        sync::lock(&self.launch_lease).take()
    }

    /// Carries the mid-turn input policy — default (not called) = `None`.
    ///
    /// ★If omitted at the production assembly point, the list silently disappears★ (all input takes today's path, no error).
    // ADR-0231
    pub(crate) fn with_mid_turn(mut self, mid_turn: MidTurnPolicy) -> Self {
        self.mid_turn = mid_turn;
        self
    }

    /// ★Test-only seam★ — lowers the submit wait or observes its issuance. The production default stays `backend::SUBMIT_PACING`; a test
    ///   lowers it only for its own instance.
    #[cfg(test)]
    pub(crate) fn with_submit_pacing(mut self, pacing: Duration, sleeper: fn(Duration)) -> Self {
        self.submit_pacing = pacing;
        self.sleeper = sleeper;
        self
    }

    pub fn reads_messages(&self) -> bool {
        self.reads_messages
    }

    /// This incarnation's queued input registry — **the very** Arc the core feeds in emit.
    /// ★Taken from the core, not held separately★: two separate plug-ins could split the registry the session reads from the one the core
    ///   feeds, showing only as an empty list
    ///   with no compile or runtime error.
    /// ★Do not emit while holding the guard★ — lock order replay → registry (`OutputCore::queued_inputs`).
    // ADR-0231
    pub fn queued_inputs(&self) -> &Arc<QueuedInputs> {
        self.core.queued_inputs()
    }

    /// User exit intent tagging (ADR-0019) — kill_agent calls it **before** transport.shutdown, because the finish hook snapshots the
    ///   value at finish: set after, the
    /// pump would finish without observing UserKill (the order prevents the race).
    pub fn set_intent(&self, intent: TerminationIntent) {
        self.intent.store(intent as u8, Ordering::SeqCst);
    }

    /// The exit intent observed so far — ★meant to be read as a monotonic latch★.
    ///
    /// ★Why a reading verb exists★: the activation decision must see **the user's cancellation before the terminal state**. `kill_agent`
    ///   sets this even before `enter_exiting` ([`AgentManager::kill_agent`]) and only then brings the link
    ///   down, so it is **always seen first** before any kill-caused observation; the terminal `Killed` does not stand until the pump
    ///   wakes, and a decision looking only at it misreads the interval as 「connection failure」.
    /// ★Read with `Ordering::SeqCst`★ (pairs with `set_intent`). ★A new `Arc<AtomicU8>` per incarnation★ (`spawn_session`) — the previous
    ///   incarnation's kill intent is not visible.
    // ADR-0019
    pub fn termination_intent(&self) -> TerminationIntent {
        TerminationIntent::from_u8(self.intent.load(Ordering::SeqCst))
    }

    /// Delegates the pump startup (transport.start). ★ADR-0019 reaper order★: the manager starts this session **after inserting** it into
    ///   the sessions map, so a pump that
    /// immediately sends EOF→finish→ReapMsg finds it there (start before insert → the hook send points at an id not in the map → zombie).
    ///   attach_pump completes synchronously inside
    /// start, so it is independent of insert order (no effect on join_pump).
    pub fn start_pump(&self) {
        self.transport.start(self.core.clone());
    }

    /// Passes input bytes to the transport as given.
    ///
    /// ★Call contract (FIX 6a) — under a link that frames turns (`TransportFramed`) `1 write_input call == 1 complete user turn`★:
    ///   chat callers (RichSlot · M2) send **the whole completed message at once** (accumulating partial input is the frontend input
    ///   box's job); the terminal path is Raw, so streaming byte calls stay normal.
    /// Origin = `Mail` (as [`AgentSession::write_input_observed`]); human input carries its origin through [`AgentSession::write_input_from`].
    pub fn write_input(&self, bytes: &[u8]) -> Result<(), PtyError> {
        self.write_input_observed(bytes).map(|_| ())
    }

    /// A write carrying its origin — behavior, return and byte contract as [`AgentSession::write_input_observed`]; the only difference is
    ///   that `origin` reaches the policy branch.
    ///
    /// ★With policy `None`, `origin` changes nothing★ — today's path (byte-identical · no list events). `TransportOwned` hands body and
    ///   origin to the link turn verb (the link classifies).
    // ADR-0231
    pub fn write_input_from(
        &self,
        bytes: &[u8],
        origin: InputOrigin,
    ) -> Result<WriteOutcome, PtyError> {
        match self.mid_turn {
            MidTurnPolicy::None => self.write_now(bytes, None),
            MidTurnPolicy::TransportOwned => self.write_now(bytes, Some(origin)),
        }
    }

    /// The delivery-boundary instrumented `write_input` (ADR-0088 Stage 0) — on success returns `WriteOutcome` (logical message bytes +
    ///   this turn's `msg_uuid`). Behavior and bytes are **exactly** `write_input`'s; it only
    ///   **returns the observation instead of swallowing it**, which the control channel relay (ingress::handle_send) turns into the
    ///   delivery observation record ("send failure" vs "ignored by the model" — ADR-0088).
    ///
    /// ★Completeness = Ok-vs-Err★: `Ok(())` from `send_input` means the bytes were **fully accepted**; partial acceptance comes back as
    ///   `Err`. The byte fields of `WriteOutcome` are not the completeness lever.
    ///
    /// ★★「Acceptance」 = the whole input accepted with its order settled — not 「it went to the child」★★: every link (PTY · the ACP link)
    ///   puts input into **a bounded input queue** popped by a dedicated writer thread.
    ///   ★A write that fails after acceptance does not come back here★ — it surfaces as **the next call's `Err`**, in the log, and usually
    ///   the terminal transition. So the range 「send failure」 catches shrank to 「not even
    ///   accepted」 (link closed or cap exceeded). Canonical contract: the module header of [`crate::transport::input_queue`].
    /// Origin = `Mail` (mail delivery · non-human callers) — it does not go onto the waiting list even mid-turn.
    // ADR-0088
    // ADR-0231
    pub fn write_input_observed(&self, bytes: &[u8]) -> Result<WriteOutcome, PtyError> {
        self.write_input_from(bytes, InputOrigin::Mail)
    }

    /// The write that sends now — today's path. `turn_origin` `Some` → hands body and origin to the link turn verb (`TransportOwned`);
    ///   `None` → `send_input(Raw)`. Same bytes either way. The link classifies and emits the `Some` branch's bubbles and list events.
    fn write_now(
        &self,
        bytes: &[u8],
        turn_origin: Option<InputOrigin>,
    ) -> Result<WriteOutcome, PtyError> {
        // ADR-0226: a write that opens a turn is counted **before** sending — the session id is persisted before the first turn reaches
        //   the other side.
        //   The `Some` branch (`TransportOwned`) takes only the user-exit refusal and does not count (that function's doc).
        self.count_turn_submission(bytes)?;
        // The message uuid of this user turn — the receipt id, and the id the link uses for its list events.
        let msg_uuid = uuid::Uuid::new_v4();
        match turn_origin {
            None => self.transport.send_input(InputEvent::Raw(bytes.to_vec()))?,
            // ADR-0231: the id the link uses for list events = this write's `msg_uuid` — the receipt and the list point at the same value.
            Some(origin) => self.transport.send_turn(TurnInput {
                id: msg_uuid.to_string(),
                body: bytes.to_vec(),
                origin,
            })?,
        }
        let n = bytes.len();
        Ok(WriteOutcome {
            bytes_requested: n,
            bytes_written: n,
            msg_uuid,
            epoch: self.epoch,
        })
    }

    /// `write_input_observed` + **submit**: after the body, if the encoder requires submit bytes, emits them **as a separate write**.
    ///   Return value and byte accounting are `write_input_observed`'s
    /// (submit bytes are not a logical message, so not counted in `WriteOutcome`).
    ///
    /// ★Why two writes · why the encoder cannot merge them★ = the `InputEncoder::submit_sequence` comment (measured).
    /// ★Sleeps `backend::SUBMIT_PACING` between the two writes★ (without a gap the PTY bundles them into one chunk — that constant's doc).
    ///   **This verb holds the calling thread that long.**
    /// ★★The gap is measured from **when the body actually went out**, not from queueing★★: `send_input` queues, so measuring from
    ///   queueing shrinks the gap to `wait - body go-out time` and **0** when that exceeds the wait
    ///   (one chunk, submit fails; a 4–64 KiB body takes several write cycles even against a healthy reader — **normal delivery**). So the
    ///   body first confirms its OS landing with `confirm_written`, then sleeps.
    /// ★Why this layer★: the lowest layer owning the transport that can issue `send_input` twice (the encoder returns one byte sequence).
    ///   ★Why split from `write_input`★: a person types Enter directly for terminal
    ///   keystrokes; this verb is only for callers that "put one completed message in as a turn" (mail delivery).
    /// ★Error contract★: body went but submit failed → `Err` — a delivery whose turn did not start is not a delivery; the upper layer
    ///   (parking · retry) must treat it as a failure.
    pub fn submit_input_observed(&self, bytes: &[u8]) -> Result<WriteOutcome, PtyError> {
        let outcome = self.write_input_observed(bytes)?;
        if let Some(submit) = self.encoder.submit_sequence() {
            // ★The wait is measured from **when the body actually went out**★: `send_input` queues and returns at once, so measuring from
            //   queueing shrinks the actual gap to
            //   `wait - body go-out time` (0 if longer); then the two writes bundle into one chunk and **the turn is not submitted** (the
            //   `backend::SUBMIT_PACING` defect). What must widen is
            //   **the receiver's read boundary**, so the reference point is the time it went out to the OS.
            self.confirm_written().map_err(|e| {
                tracing::warn!(
                    agent = %self.id,
                    epoch = self.epoch,
                    bytes = bytes.len(),
                    "body write confirmation failed — not attempting the submit: {e}"
                );
                e
            })?;
            // ★This wait is part of the submit (without it the submit fails — measured)★: the grounds, value source and why the old observation
            //   "it works with 0ms" was wrong are in the `backend::SUBMIT_PACING` doc.
            (self.sleeper)(self.submit_pacing);
            // ADR-0226: ★counted right before the submit CR — do not move it to the very front★. This CR opens the turn and goes out
            //   without passing through `write_input_observed`;
            //   counting at the front would put the body write, landing confirmation and wait between persistence and the turn, and a kill
            //   or failure there would leave **persistence without a turn**.
            self.count_turn_submission(submit)?;
            //
            // ★The two failures are told apart in the log (body did not go vs body went and only submit failed)★: the latter leaves an
            //   unsubmitted envelope in the receiver's input box, and
            //   the upper layer's lossless reparking overwrites the same envelope on top at the next flush (two copies in one turn).
            //   Clearing the input box is outside this layer's contract;
            //   leaving the leftover recognizable to a person is all that can be done here.
            if let Err(e) = self.transport.send_input(InputEvent::Raw(submit.to_vec())) {
                tracing::warn!(
                    agent = %self.id,
                    epoch = self.epoch,
                    bytes = bytes.len(),
                    "the body was written but the submit write failed — an unsubmitted envelope remains in the receiver's input box and a retry will overwrite it: {e}"
                );
                return Err(e);
            }
        }
        // ★Turns the receipt's meaning from 「accepted」 back to 「went out」★ — without this confirmation a merely queued body would be
        //   recorded as **delivery success**, inverting the two cases
        //   ADR-0088 tells apart ("send failure" vs "ignored by the model"). With or without a submit path (terminal / json), the end
        //   gathers here.
        // ★The confirmation includes the submit bytes★: a delivery whose submit did not go out did not start its turn — the `★Error
        //   contract★` above sets `Err`.
        self.confirm_written().map_err(|e| {
            tracing::warn!(
                agent = %self.id,
                epoch = self.epoch,
                bytes = bytes.len(),
                "delivery write confirmation failed — not issuing a receipt: {e}"
            );
            e
        })?;
        Ok(outcome)
    }

    /// If this write opens a turn ([`InputEncoder::submits_turn`]), counts the submission in the session id latch — called **before
    ///   sending** that write; do not send on `Err`. A no-op without a latch.
    ///
    /// ★`TransportOwned` is not counted — it takes only the user-exit refusal below★: that mode's first input can be withdrawn with ✕, so
    ///   counting at send time would persist an id without a conversation; the link counts it
    ///   on its first-turn evidence through the latch's first-turn port ([`SessionIdLatch::first_turn_sink`]).
    ///
    /// ★While the user is exiting, it neither counts nor sends (`Err`)★: counting and sending would persist an id without a conversation;
    ///   sending without counting could hand a turn accepted before the queue closed to a dying
    ///   child — **a conversation of an unpersisted id**. Same `WriteFailed` as a `send_input` after the queue closed, moved forward to
    ///   when the exit intent stood.
    /// ★One atomic read, no lock★; it applies even after the latch finished persisting.
    // ADR-0226
    // ADR-0233
    fn count_turn_submission(&self, bytes: &[u8]) -> Result<(), PtyError> {
        let Some(latch) = &self.session_id_latch else {
            return Ok(());
        };
        if !self.encoder.submits_turn(bytes) {
            return Ok(());
        }
        if self.termination_intent() == TerminationIntent::UserKill {
            tracing::info!(
                agent = %self.id,
                epoch = self.epoch,
                bytes = bytes.len(),
                "a turn submission that came while the user is exiting, so it is not sent — the session id is not persisted either"
            );
            return Err(PtyError::WriteFailed(
                "the user is terminating this agent, so the turn was not sent".into(),
            ));
        }
        // ADR-0226 · ADR-0231: user decision — the id of this mode is counted by the link when it becomes real (its first-turn evidence).
        if matches!(self.mid_turn, MidTurnPolicy::TransportOwned) {
            return Ok(());
        }
        latch.note_submission();
        Ok(())
    }

    /// Confirms with the link whether accepted input actually went out. ★A link that **says it has no means** of confirming is passed
    ///   through as is★ (a link that never knew more; turning that into
    /// `Err` would newly fail unrelated deliveries).
    ///
    /// ★Two things are **different**★: 「checked and it did not go out」 (`WriteFailed`) is a failure; 「no means to check」 (`Unsupported`)
    ///   is not — folding it into failure would kill a healthy delivery.
    /// ★Known residual — exceeding the time limit is not 「did not go out」★: even on `Err` past [`INPUT_FLUSH_BUDGET`] the queued bytes
    ///   **are not cancelled** and may go out late, and the upper layer's reparking then delivers
    ///   the same envelope again (two copies in one turn). Removing it needs a cancel verb taking the chunk out of the queue on timeout.
    fn confirm_written(&self) -> Result<(), PtyError> {
        match self.transport.flush_input(INPUT_FLUSH_BUDGET) {
            Err(PtyError::Unsupported(_)) => Ok(()),
            other => other,
        }
    }

    /// Cancels one queued input of the list (the session side of the command `agent.cancelQueuedInput`).
    ///
    /// ★The registry check comes first★: an id not on the list (unknown · already has an outcome) = `NotFound`; already pending cancel =
    ///   no event, `Requested` (idempotent). A session not using the list (`None`) is always
    /// `NotFound` — it does not reach the link.
    /// `TransportOwned` — check → `withdraw`: `Withdrawn` = `Cancelled` · `TooLate` = `Requested` · `NotHeld` = `NotFound` (an outcome
    ///   happened in between). The link emits list events.
    /// ★Do not emit while holding the registry guard★ — lock order replay → registry.
    // ADR-0231
    pub fn cancel_queued_input(&self, id: &str) -> Result<CancelOutcome, CancelError> {
        match self.mid_turn {
            MidTurnPolicy::None => Err(CancelError::NotFound),
            MidTurnPolicy::TransportOwned => {
                if let Some(answer) = self.answer_from_the_registry(id) {
                    return answer;
                }
                match self.transport.withdraw(id) {
                    Withdraw::Withdrawn => Ok(CancelOutcome::Cancelled),
                    Withdraw::TooLate => Ok(CancelOutcome::Requested),
                    Withdraw::NotHeld => Err(CancelError::NotFound),
                }
            }
        }
    }

    /// A cancellation answered by the registry alone — `None` = it stands on the list as `Queued` (goes to the policy branch).
    fn answer_from_the_registry(&self, id: &str) -> Option<Result<CancelOutcome, CancelError>> {
        let phase = self
            .core
            .queued_inputs()
            .lock()
            .rows()
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.phase);
        match phase {
            None => Some(Err(CancelError::NotFound)),
            Some(RowPhase::Cancelling { .. }) => Some(Ok(CancelOutcome::Requested)),
            Some(RowPhase::Queued) => None,
        }
    }

    /// The session side of the list query — reads registry rows and `as_of_seq` under one lock and, **after** releasing it, asks the link
    ///   about acceptance-unknown and adds it to `Queued`
    /// rows. The marker is the link state at query time, not atomic with the row snapshot (the next query fixes it). ★No link fills that
    ///   marker today★ (every link takes the default implementation, an empty list;
    /// `AgentTransport::unconfirmed_inputs`). It does not take the input lock — it is a read.
    // ADR-0006
    // ADR-0231
    pub fn list_queued_inputs(&self) -> (Vec<ListedRow>, Option<u64>) {
        let (rows, as_of_seq) = self.core.queued_inputs().snapshot();
        let unconfirmed = self.transport.unconfirmed_inputs();
        (overlay_unconfirmed(rows, &unconfirmed), as_of_seq)
    }

    /// This incarnation's program takes input ([`OutputCore::input_ready`]).
    // ADR-0590
    pub(crate) fn input_ready(&self) {
        self.core.input_ready();
    }

    /// Whether the link is in a handshake now ([`AgentTransport::in_handshake`]).
    // ADR-0576
    pub(crate) fn in_handshake(&self) -> bool {
        self.transport.in_handshake()
    }

    /// Whether the link knows of work a stop would lose ([`AgentTransport::holds_work`]).
    // ADR-0576
    pub(crate) fn holds_work(&self) -> bool {
        self.transport.holds_work()
    }

    /// `true` = the size is another one now. ★One resize at a time★, the terminal's own included: of two that overlap, the size kept here would
    ///   otherwise not have to be the terminal's, and neither might see a change. ★The only way to a new size★ — one that goes past it leaves the
    ///   replay's list of sizes wrong (`OutputCore::record_pty_size`).
    // ADR-0555
    // ADR-0567
    pub fn resize(&self, cols: u16, rows: u16) -> Result<bool, PtyError> {
        let _one_at_a_time = self.resizing.lock().expect("resizing poisoned");
        let before = (self.cols(), self.rows());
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
        self.cols.store(cols, Ordering::Relaxed);
        self.rows.store(rows, Ordering::Relaxed);
        Ok(before != (cols, rows))
    }

    /// Interrupts only the work in progress (≠ kill — the process stays alive). The link decides how to interrupt — PTY is `Unsupported`
    /// (in terminal mode the terminal takes keys directly · ADR-0245).
    pub fn interrupt(&self) -> Result<(), PtyError> {
        self.transport.interrupt()
    }

    /// Notifies the link of the retreat ([`AgentTransport::begin_retire`]) — does not collect resources (that is [`Self::kill`]'s job).
    pub(crate) fn begin_retire(&self) {
        self.transport.begin_retire();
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

    /// Final capabilities — transport (physical: input/output/control) composed with backend (program: session/model). Sources are
    ///   separated by type, so the transport filling resume or the
    /// backend filling resize is structurally impossible.
    pub fn capabilities(&self) -> Capabilities {
        Capabilities::compose(self.transport.capabilities(), self.backend_caps.clone())
    }

    pub fn subscribe(&self, sink: Arc<dyn OutputSink>) -> SinkId {
        self.core.subscribe(sink)
    }

    /// `on_ready`: called once right before the replay is sent (under the subscribers lock) — delegated to core (invariant 2/TOCTOU).
    ///
    /// Compares `requested_epoch` with **this session's** marker to decide whether to continue by seq. The response passed to `on_ready`
    ///   and the one returned are the same value — marker,
    /// resume marker and replay all come from this one incarnation.
    // ADR-0226
    pub fn subscribe_from(
        &self,
        sink: Arc<dyn OutputSink>,
        after_seq: Option<u64>,
        requested_epoch: Option<u32>,
        on_ready: impl FnOnce(&SubscribeReply),
    ) -> SubscribeReply {
        let incarnation = Incarnation {
            epoch: self.epoch,
            continues_conversation: self.continues_conversation,
        };
        let epoch_matches = requested_epoch == Some(self.epoch);
        let draws_terminal = draws_terminal(&*self.transport);
        let mut pty = None;
        let outcome = self
            .core
            .subscribe_from(sink, after_seq, epoch_matches, |outcome| {
                // ADR-0564: without the `resizing` lock — a resize can hold it while a paused console blocks, and this runs under the
                //   subscribers lock. So the size can be ahead of a paused console's (accepted).
                pty = draws_terminal.then(|| PtyFacts {
                    cols: self.cols(),
                    rows: self.rows(),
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

    pub fn cols(&self) -> u16 {
        self.cols.load(Ordering::Relaxed)
    }

    pub fn rows(&self) -> u16 {
        self.rows.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{AgentHarness, ShellBackend};
    use crate::queued_input::{CancelAnswer, ListedState};
    use crate::types::{
        ControlCaps, InputCaps, OutputCaps, OutputEvent, QueuedInputEvent, TransportCaps,
    };
    use std::sync::Mutex;

    /// An isolation harness for asserting the encoding wiring without a real process (ADR-0012). `fail_from`: writes fail from this
    ///   ordinal (0-based) on — for the branch where the body
    ///   succeeds and only the submit fails (`None` = all succeed).
    struct CapturingTransport {
        captured: Arc<Mutex<Vec<Vec<u8>>>>,
        fail_from: Option<usize>,
    }
    impl AgentTransport for CapturingTransport {
        fn start(&self, _core: Arc<OutputCore>) {}
        fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
            let InputEvent::Raw(bytes) = input;
            let mut captured = self.captured.lock().unwrap();
            if self.fail_from.is_some_and(|n| captured.len() >= n) {
                return Err(PtyError::WriteFailed("harness: write refused".into()));
            }
            captured.push(bytes);
            Ok(())
        }
        fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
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

    fn harness_caps() -> TransportCaps {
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
                resize: false,
                interrupt: false,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }

    /// Notes at each resize whether the session holds its resize lock.
    struct LockWatchingTransport {
        session: Arc<std::sync::OnceLock<std::sync::Weak<AgentSession>>>,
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
    ) -> AgentSession {
        let session = session_over(
            InputEncoder::Raw,
            Box::new(ResizingTransport {
                terminal,
                core: std::sync::OnceLock::new(),
                on_resize: Box::new(on_resize),
            }),
        );
        session.start_pump();
        session
    }

    fn print(core: &OutputCore, text: &str) {
        core.emit(OutputEvent::TerminalBytes(text.as_bytes().to_vec()));
    }

    struct NoopStatusSink;
    impl crate::types::StatusSink for NoopStatusSink {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<crate::types::AgentInfo>) {}
    }

    /// A harness for asserting the input-time user echo emit (ADR-0044/0045) without a real process.
    /// Collected tags: `Structured` as `"structured:<kind>"`, others as the variant name.
    struct EmitCapturingSink {
        id: SinkId,
        seen: Arc<Mutex<Vec<String>>>,
    }
    impl OutputSink for EmitCapturingSink {
        fn send(
            &self,
            frame: crate::types::OutputFrame<'_>,
        ) -> Result<(), crate::types::SinkError> {
            use crate::types::{OutputEvent, OutputPayload};
            if let OutputPayload::Event(e) = frame.payload {
                let tag = match e {
                    OutputEvent::Structured { kind, .. } => format!("structured:{kind}"),
                    other => format!("{other:?}"),
                };
                self.seen.lock().unwrap().push(tag);
            }
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
    }

    fn session_with(encoder: InputEncoder) -> (AgentSession, Arc<Mutex<Vec<Vec<u8>>>>) {
        session_harness(encoder, None)
    }

    fn session_failing_after(
        encoder: InputEncoder,
        ok_writes: usize,
    ) -> (AgentSession, Arc<Mutex<Vec<Vec<u8>>>>) {
        session_harness(encoder, Some(ok_writes))
    }

    fn session_harness(
        encoder: InputEncoder,
        fail_from: Option<usize>,
    ) -> (AgentSession, Arc<Mutex<Vec<Vec<u8>>>>) {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let transport = Box::new(CapturingTransport {
            captured: captured.clone(),
            fail_from,
        });
        (session_over(encoder, transport), captured)
    }

    fn session_over(encoder: InputEncoder, transport: Box<dyn AgentTransport>) -> AgentSession {
        let id = uuid::Uuid::new_v4();
        let core = Arc::new(OutputCore::new(
            id,
            0,
            Arc::new(NoopStatusSink),
            crate::output_core::TurnWiring::detached(),
        ));
        let shell_cmd = crate::profile::AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        };
        AgentSession::new(
            id,
            PathBuf::from("."),
            0,
            80,
            24,
            Arc::new(AtomicU8::new(0)),
            ShellBackend.capabilities(&shell_cmd),
            encoder,
            true,
            core,
            transport,
        )
        // The harness does not sleep — **whether the wait was issued** is asserted through sleeper calls by the dedicated test below
        //   (without time
        //   measurement). Actually sleeping here would hold the unit tests 0.5 seconds per call.
        .with_submit_pacing(Duration::ZERO, |_| {})
    }

    /// The answer the daemon's size notice hangs on, decided under the lock the terminal's own resize runs under.
    // ADR-0555
    #[test]
    fn a_resize_says_whether_the_size_changed_and_runs_one_at_a_time() {
        let cell = Arc::new(std::sync::OnceLock::new());
        let held = Arc::new(Mutex::new(Vec::new()));
        let session = Arc::new(session_over(
            InputEncoder::Raw,
            Box::new(LockWatchingTransport {
                session: cell.clone(),
                held: held.clone(),
            }),
        ));
        let _ = cell.set(Arc::downgrade(&session));

        assert!(!session.resize(80, 24).unwrap(), "the size it has");
        assert!(session.resize(100, 24).unwrap());
        assert!(session.resize(100, 30).unwrap());
        assert!(!session.resize(100, 30).unwrap());
        assert_eq!((session.cols(), session.rows()), (100, 30));
        assert_eq!(*held.lock().unwrap(), [true; 4]);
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

    // ── Raw encoder (terminal path regression invariant) ──
    #[test]
    fn write_input_raw_is_byte_identical() {
        let (session, captured) = session_with(InputEncoder::Raw);
        let input = b"echo hi\r\n\x1b[A\x03";
        session.write_input(input).unwrap();
        let got = captured.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0], input.to_vec(), "Raw must be byte-identical");
    }

    // ── ADR-0088: delivery-boundary measurement ──
    #[test]
    fn write_input_observed_surfaces_bytes_and_msg_uuid() {
        let (session, captured) = session_with(InputEncoder::Raw);
        let input = b"hello-observed"; // 14 bytes ASCII.
        let outcome = session
            .write_input_observed(input)
            .expect("write_input_observed ok");
        // ★FIX-5★: exact count assertions that filter off-by-one and layer regressions.
        assert_eq!(
            outcome.bytes_requested, 14,
            "requested bytes = the exact byte count of the passed input"
        );
        assert_eq!(
            outcome.bytes_requested,
            input.len(),
            "requested = input len"
        );
        assert_eq!(
            outcome.bytes_written, outcome.bytes_requested,
            "by-construction identity (bytes_written = copy of bytes_requested) — not short-write detection"
        );
        assert!(
            !outcome.msg_uuid.is_nil(),
            "must expose this user turn's msg_uuid (correlation key)"
        );
        assert_eq!(
            outcome.epoch, 0,
            "WriteOutcome.epoch = the epoch of the session that performed the write (by-construction)"
        );
        assert_eq!(captured.lock().unwrap()[0], input.to_vec());
    }

    // ── ADR-0088 (FIX-5): multibyte (UTF-8) body ──
    #[test]
    fn write_input_observed_counts_bytes_not_chars_multibyte() {
        // "안녕" = 2 Hangul characters, 3 bytes each in UTF-8 = 6 bytes. Counting chars (2) breaks here. // hangul-ok
        let (session, _captured) = session_with(InputEncoder::Raw);
        let input = "안녕".as_bytes(); // hangul-ok
        assert_eq!(input.len(), 6, "must be 6 bytes in UTF-8 (test premise)");
        let outcome = session
            .write_input_observed(input)
            .expect("write_input_observed ok");
        assert_eq!(
            outcome.bytes_requested, 6,
            "a multibyte request must be the byte count (6), not the char count (2)"
        );
        assert_eq!(
            outcome.bytes_written, 6,
            "the by-construction copy is also the byte count (6)"
        );
    }

    // ── Submit split (submit_input_observed) ──
    //
    // ★The regression axis is **the write boundary**, not bytes★: the envelope bytes reached the PTY before too but the turn did not start
    //   — `body+CR` in one write makes the claude TUI not
    //   submit, two writes submit (measured 2026-08-17). So the assertions look at the **number and boundaries** of writes.

    #[test]
    fn submit_input_terminal_writes_the_body_then_the_submit_byte_separately() {
        let (session, captured) = session_with(InputEncoder::Raw);
        let body = b"<message from=\"bob\">hi</message>";

        let outcome = session
            .submit_input_observed(body)
            .expect("submit_input_observed ok");

        let got = captured.lock().unwrap();
        assert_eq!(
            got.len(),
            2,
            "the body and the submit must be separate writes (combined into one write the TUI does not submit): {got:?}"
        );
        assert_eq!(
            got[0],
            body.to_vec(),
            "the body write is the envelope bytes as is — no submit bytes mixed in"
        );
        assert_eq!(
            got[1],
            b"\r".to_vec(),
            "second write = the submit (CR) alone"
        );
        assert_eq!(
            outcome.bytes_requested,
            body.len(),
            "accounting counts only logical message bytes — submit bytes are not counted"
        );
        assert_eq!(outcome.bytes_written, body.len());
    }

    #[test]
    fn submit_input_through_a_framing_link_writes_exactly_the_body_and_nothing_else() {
        let (session, captured) = session_with(InputEncoder::TransportFramed);
        let body = b"hello";

        let _ = session
            .submit_input_observed(body)
            .expect("submit_input_observed ok");

        // ★Exact comparison★: checks **an exact byte match**, catching any added submit write or appended character (unlike weak
        //   assertions such as "no CR").
        let expected = body.to_vec();
        let got = captured.lock().unwrap();
        assert_eq!(
            got.len(),
            1,
            "a framing link takes one write — adding a submit write creates one more empty turn holding only a CR: {got:?}"
        );
        assert_eq!(
            got[0],
            expected,
            "must match the body byte for byte: {}",
            String::from_utf8_lossy(&got[0])
        );
    }

    /// ★Pins both that the wait **is actually issued** and the production default★.
    ///
    /// The defect was the receiver's read boundary, not the write count — split writes without a gap bundle into one chunk
    ///   (`backend::SUBMIT_PACING` doc). It records sleeper calls instead of measuring time (not flaky, no 0.5 s sleep).
    ///
    /// ★What it **cannot catch**★: the oracle is only 「was the wait called」, so **a wait measured from the wrong point passes** (from
    ///   queueing it eats the gap, making it 0). No test measures the physical read boundary.
    #[test]
    fn submit_input_waits_between_the_body_and_the_submit_write() {
        use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
        static SLEPT_MICROS: AtomicU64 = AtomicU64::new(0);
        static CALLS: AtomicU64 = AtomicU64::new(0);
        fn recording_sleep(d: Duration) {
            SLEPT_MICROS.store(d.as_micros() as u64, AtomicOrdering::SeqCst);
            CALLS.fetch_add(1, AtomicOrdering::SeqCst);
        }

        let (session, captured) = session_harness(InputEncoder::Raw, None);
        // ★Keep the production default as is and change only the sleeping function★: if the test also decided the value, it could not see
        //   a default regression.
        let session = session.with_submit_pacing(crate::backend::SUBMIT_PACING, recording_sleep);

        session
            .submit_input_observed(b"envelope")
            .expect("submit ok");

        assert_eq!(
            CALLS.load(AtomicOrdering::SeqCst),
            1,
            "a wait must be issued exactly once between the body and the submit (without it, the two writes are bundled into one read)"
        );
        assert_eq!(
            SLEPT_MICROS.load(AtomicOrdering::SeqCst),
            crate::backend::SUBMIT_PACING.as_micros() as u64,
            "wait value = the production default (shrinking it brings this defect back — read the grounds in the constant's doc first)"
        );
        assert!(
            crate::backend::SUBMIT_PACING > Duration::ZERO,
            "★a shape where the production default becomes 0 is forbidden★ — at 0 the point of splitting the writes is lost"
        );
        assert_eq!(
            captured.lock().unwrap().len(),
            2,
            "even with the wait, the writes are still two: body + submit"
        );
    }

    #[test]
    fn submit_input_reports_a_failure_that_only_hit_the_submit_write() {
        // The branch where the body has already gone into the receiver's input box and only the submit fails — for the upper layer to
        //   handle it by reparking,
        // it must not be swallowed as success (the meaning of that leftover is in the submit_input_observed doc).
        let (session, captured) = session_failing_after(InputEncoder::Raw, 1);

        let err = session.submit_input_observed(b"envelope");

        assert!(
            matches!(err, Err(PtyError::WriteFailed(_))),
            "a submit write failure must surface as Err: {err:?}"
        );
        assert_eq!(
            captured.lock().unwrap().as_slice(),
            &[b"envelope".to_vec()],
            "the body has already gone out — so a leftover remains that a retry will overwrite with the same envelope"
        );
    }

    #[test]
    fn write_input_does_not_submit() {
        let (session, captured) = session_with(InputEncoder::Raw);
        session.write_input(b"partial").unwrap();
        let got = captured.lock().unwrap();
        assert_eq!(got.len(), 1, "write_input stays one write: {got:?}");
        assert_eq!(got[0], b"partial".to_vec());
    }

    // ── ADR-0088: surfacing failures ──
    #[test]
    fn write_input_observed_surfaces_transport_error() {
        struct FailingTransport;
        impl AgentTransport for FailingTransport {
            fn start(&self, _core: Arc<OutputCore>) {}
            fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
                Err(PtyError::WriteFailed("stdin closed".into()))
            }
            fn resize(&self, _c: u16, _r: u16) -> Result<(), PtyError> {
                Ok(())
            }
            fn interrupt(&self) -> Result<(), PtyError> {
                Ok(())
            }
            fn shutdown(&self) {}
            fn capabilities(&self) -> crate::types::TransportCaps {
                use crate::types::{ControlCaps, InputCaps, OutputCaps, TransportCaps};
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
                        resize: false,
                        interrupt: false,
                        cancel: false,
                        graceful_shutdown: false,
                    },
                }
            }
        }
        let id = uuid::Uuid::new_v4();
        let core = Arc::new(OutputCore::new(
            id,
            0,
            Arc::new(NoopStatusSink),
            crate::output_core::TurnWiring::detached(),
        ));
        let shell_cmd = crate::profile::AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        };
        let session = AgentSession::new(
            id,
            PathBuf::from("."),
            0,
            80,
            24,
            Arc::new(AtomicU8::new(0)),
            ShellBackend.capabilities(&shell_cmd),
            InputEncoder::Raw,
            true,
            core,
            Box::new(FailingTransport),
        );
        let err = session.write_input_observed(b"x");
        assert!(
            matches!(err, Err(PtyError::WriteFailed(_))),
            "a send_input failure must surface as Err (not swallowed as success): {err:?}"
        );
    }

    #[test]
    fn write_input_on_the_raw_path_emits_nothing() {
        // Raw (terminal · shell): the PTY's local echo is the only echo — the session emits nothing on a write.
        let (session, _captured) = session_with(InputEncoder::Raw);
        let seen = Arc::new(Mutex::new(Vec::new()));
        session.subscribe(Arc::new(EmitCapturingSink {
            id: uuid::Uuid::new_v4(),
            seen: seen.clone(),
        }));

        session.write_input(b"echo hi\r\n").unwrap();

        assert!(
            seen.lock().unwrap().is_empty(),
            "a raw write emitted an event — the PTY's local echo would be duplicated"
        );
    }

    // ── Session id first-submission latch — where the two input verbs count (ADR-0226) ──
    //
    // ★Measures order★: link writes and latch commit port calls go into **one event record**, so 「commit before the write opening the
    //   turn」 is seen by event order, not bytes.

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum Ev {
        Commit(String),
        Send(Vec<u8>),
    }

    /// `fail_from`: refuses writes from this ordinal (0-based) on. `flush_fails`: the landing confirmation fails.
    struct EventTransport {
        events: Arc<Mutex<Vec<Ev>>>,
        fail_from: Option<usize>,
        flush_fails: bool,
    }
    impl AgentTransport for EventTransport {
        fn start(&self, _core: Arc<OutputCore>) {}
        fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
            let InputEvent::Raw(bytes) = input;
            let mut events = self.events.lock().unwrap();
            let sent = events.iter().filter(|e| matches!(e, Ev::Send(_))).count();
            if self.fail_from.is_some_and(|n| sent >= n) {
                return Err(PtyError::WriteFailed("harness: write refused".into()));
            }
            events.push(Ev::Send(bytes));
            Ok(())
        }
        fn flush_input(&self, _timeout: Duration) -> Result<(), PtyError> {
            if self.flush_fails {
                Err(PtyError::WriteFailed("harness: never landed".into()))
            } else {
                Ok(())
            }
        }
        fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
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

    fn recording_port(events: &Arc<Mutex<Vec<Ev>>>) -> crate::backend::SessionIdSink {
        let events = events.clone();
        Arc::new(move |raw: &str| events.lock().unwrap().push(Ev::Commit(raw.to_owned())))
    }

    /// A session carrying a latch. The latch **already** holds the id (offered where the latch is made, like claude) —
    /// so the first submission commits on the spot, and the order of submission and commit is visible in the event record.
    fn latched_session_with(
        encoder: InputEncoder,
        fail_from: Option<usize>,
        flush_fails: bool,
        events: &Arc<Mutex<Vec<Ev>>>,
        port: crate::backend::SessionIdSink,
    ) -> AgentSession {
        let id = uuid::Uuid::new_v4();
        let core = Arc::new(OutputCore::new(
            id,
            0,
            Arc::new(NoopStatusSink),
            crate::output_core::TurnWiring::detached(),
        ));
        let shell_cmd = crate::profile::AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        };
        let latch = SessionIdLatch::new(id, 0, port);
        latch.offer("sid-1");
        AgentSession::new(
            id,
            PathBuf::from("."),
            0,
            80,
            24,
            Arc::new(AtomicU8::new(0)),
            ShellBackend.capabilities(&shell_cmd),
            encoder,
            true,
            core,
            Box::new(EventTransport {
                events: events.clone(),
                fail_from,
                flush_fails,
            }),
        )
        .with_submit_pacing(Duration::ZERO, |_| {})
        .with_session_id_latch(latch)
    }

    fn latched(encoder: InputEncoder) -> (AgentSession, Arc<Mutex<Vec<Ev>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let session = latched_session_with(encoder, None, false, &events, recording_port(&events));
        (session, events)
    }

    fn commits(events: &Arc<Mutex<Vec<Ev>>>) -> usize {
        events
            .lock()
            .unwrap()
            .iter()
            .filter(|e| matches!(e, Ev::Commit(_)))
            .count()
    }

    #[test]
    fn a_key_fragment_without_cr_is_not_counted() {
        let (session, events) = latched(InputEncoder::Raw);
        session.write_input(b"hel").expect("write");
        assert_eq!(*events.lock().unwrap(), vec![Ev::Send(b"hel".to_vec())]);
    }

    #[test]
    fn a_key_fragment_with_cr_is_counted_before_it_is_sent() {
        let (session, events) = latched(InputEncoder::Raw);
        session.write_input(b"hi\r").expect("write");
        assert_eq!(
            *events.lock().unwrap(),
            vec![Ev::Commit("sid-1".into()), Ev::Send(b"hi\r".to_vec())],
            "persistence must come before the turn"
        );

        session.write_input(b"again\r").expect("write");
        assert_eq!(
            commits(&events),
            1,
            "the second submission does not commit again"
        );
    }

    #[test]
    fn a_json_turn_is_counted_before_it_is_sent() {
        let (session, events) = latched(InputEncoder::TransportFramed);
        session.write_input(b"hello").expect("write");
        let got = events.lock().unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(
            got[0],
            Ev::Commit("sid-1".into()),
            "persistence before the turn: {got:?}"
        );
        assert!(matches!(got[1], Ev::Send(_)), "{got:?}");
    }

    /// ★`Raw` mail counts after the body, after the wait, right before the submit CR★ — counting at the very front would put the body
    ///   write, the landing confirmation and the wait
    ///   between persistence and the turn, and a failure or kill in that window would leave persistence without a turn.
    #[test]
    fn raw_mail_is_counted_after_the_body_and_the_pacing_right_before_the_submit_cr() {
        use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
        static SLEPT: AtomicBool = AtomicBool::new(false);
        fn mark_slept(_d: Duration) {
            SLEPT.store(true, AtomicOrdering::SeqCst);
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let port_events = events.clone();
        let port: crate::backend::SessionIdSink = Arc::new(move |raw: &str| {
            let slept = SLEPT.load(AtomicOrdering::SeqCst);
            port_events
                .lock()
                .unwrap()
                .push(Ev::Commit(format!("{raw} slept={slept}")));
        });
        let session = latched_session_with(InputEncoder::Raw, None, false, &events, port)
            .with_submit_pacing(Duration::ZERO, mark_slept);

        session.submit_input_observed(b"envelope").expect("submit");

        assert_eq!(
            *events.lock().unwrap(),
            vec![
                Ev::Send(b"envelope".to_vec()),
                Ev::Commit("sid-1 slept=true".into()),
                Ev::Send(b"\r".to_vec()),
            ]
        );
    }

    /// The JSON encoder has no submit CR — the body is itself the turn, so it counts **before** the body.
    #[test]
    fn json_mail_is_counted_before_the_body() {
        let (session, events) = latched(InputEncoder::TransportFramed);
        session.submit_input_observed(b"hello").expect("submit");
        let got = events.lock().unwrap();
        assert_eq!(got.len(), 2, "{got:?}");
        assert_eq!(got[0], Ev::Commit("sid-1".into()), "{got:?}");
        assert!(matches!(got[1], Ev::Send(_)), "{got:?}");
    }

    #[test]
    fn raw_mail_whose_body_write_fails_is_not_counted() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let session = latched_session_with(
            InputEncoder::Raw,
            Some(0),
            false,
            &events,
            recording_port(&events),
        );
        assert!(session.submit_input_observed(b"envelope").is_err());
        assert_eq!(
            commits(&events),
            0,
            "a delivery where even the body did not go left a persistence"
        );
    }

    #[test]
    fn raw_mail_whose_body_never_lands_is_not_counted() {
        let events = Arc::new(Mutex::new(Vec::new()));
        let session = latched_session_with(
            InputEncoder::Raw,
            None,
            true,
            &events,
            recording_port(&events),
        );
        assert!(session.submit_input_observed(b"envelope").is_err());
        assert_eq!(
            *events.lock().unwrap(),
            vec![Ev::Send(b"envelope".to_vec())],
            "if the landing confirmation fails, there is neither a submit CR nor persistence"
        );
    }

    /// The default session without a latch is a no-op for both counting and the user-exit check — behavior unchanged until production
    ///   carries a latch.
    #[test]
    fn a_session_without_a_latch_is_untouched_even_during_a_user_kill() {
        let (session, captured) = session_with(InputEncoder::Raw);
        session.set_intent(TerminationIntent::UserKill);

        session
            .write_input(b"hi\r")
            .expect("without a latch it sends as today");
        session
            .submit_input_observed(b"envelope")
            .expect("without a latch it delivers as today");

        assert_eq!(
            *captured.lock().unwrap(),
            vec![b"hi\r".to_vec(), b"envelope".to_vec(), b"\r".to_vec()]
        );
    }

    fn assert_user_kill_refusal(result: Result<WriteOutcome, PtyError>) {
        match result {
            Err(PtyError::WriteFailed(msg)) => assert!(
                msg.contains("terminating") && !msg.contains("overwrite"),
                "must be its own text stating the user exit (no reuse of the submit write failure text): {msg}"
            ),
            other => panic!("a turn submission during user exit must be WriteFailed: {other:?}"),
        }
    }

    /// ★While the user is exiting, it neither counts nor sends★ — counting and sending would persist an id without a conversation, and
    ///   sending without
    ///   counting could create a conversation of an unpersisted id.
    #[test]
    fn a_user_kill_refuses_turn_submissions_without_counting_them() {
        // Terminal keystrokes: a fragment containing CR does not go out at all, and a fragment without CR goes out as is.
        let (session, events) = latched(InputEncoder::Raw);
        session.set_intent(TerminationIntent::UserKill);
        assert_user_kill_refusal(session.write_input_observed(b"hi\r"));
        session
            .write_input(b"typing")
            .expect("a keystroke that does not open a turn is not a place to count");
        assert_eq!(*events.lock().unwrap(), vec![Ev::Send(b"typing".to_vec())]);

        // JSON turn: does not go out, body and all.
        let (session, events) = latched(InputEncoder::TransportFramed);
        session.set_intent(TerminationIntent::UserKill);
        assert_user_kill_refusal(session.write_input_observed(b"hello"));
        assert_user_kill_refusal(session.submit_input_observed(b"hello"));
        assert!(
            events.lock().unwrap().is_empty(),
            "{:?}",
            events.lock().unwrap()
        );

        // `Raw` mail: the body may have gone out, but the CR opening the turn does not.
        let (session, events) = latched(InputEncoder::Raw);
        session.set_intent(TerminationIntent::UserKill);
        assert_user_kill_refusal(session.submit_input_observed(b"envelope"));
        assert_eq!(
            *events.lock().unwrap(),
            vec![Ev::Send(b"envelope".to_vec())]
        );
    }

    /// It checks even after persistence finished (the fast path) — the second turn also does not go out while the user is exiting.
    #[test]
    fn a_user_kill_is_checked_even_after_the_latch_settled() {
        let (session, events) = latched(InputEncoder::Raw);
        session.write_input(b"a\r").expect("first turn");
        session.set_intent(TerminationIntent::UserKill);
        assert_user_kill_refusal(session.write_input_observed(b"b\r"));
        assert_eq!(
            *events.lock().unwrap(),
            vec![Ev::Commit("sid-1".into()), Ev::Send(b"a\r".to_vec())]
        );
    }

    // ── Submissions in the mode where the link owns the turn (ADR-0226 amendment) ──
    //
    // ★The session of that mode does not count submissions — it takes only the user-exit refusal★. The turn is the other side's first
    //   first-turn evidence, which the link counts through the latch's first-turn port (the `acp/` tests).

    /// A `TransportOwned` session carrying a latch — the latch is empty (in production the link's handshake offers).
    fn transport_owned_latched() -> (
        AgentSession,
        Arc<Probe>,
        Arc<SessionIdLatch>,
        Arc<Mutex<Vec<Ev>>>,
    ) {
        let (session, probe) = probed(InputEncoder::TransportFramed, MidTurnPolicy::TransportOwned);
        let events = Arc::new(Mutex::new(Vec::new()));
        let latch = SessionIdLatch::new(session.id, 0, recording_port(&events));
        (
            session.with_session_id_latch(latch.clone()),
            probe,
            latch,
            events,
        )
    }

    /// (b) — sending is not counted (neither human input nor mail). The commit happens at the first-turn port (the first echo the link sees).
    #[test]
    fn a_transport_owned_write_leaves_the_commit_to_the_first_echo() {
        let (session, probe, latch, events) = transport_owned_latched();
        latch.offer("sid-1");

        session
            .write_input_from(b"hi", InputOrigin::User)
            .expect("hands over");
        session.write_input_observed(b"letter").expect("hands over");
        assert_eq!(probe.turns.lock().unwrap().len(), 2);
        assert_eq!(
            commits(&events),
            0,
            "persisted at the moment of sending — even a first input withdrawn with ✕ leaves a 0-turn id"
        );

        (latch.first_turn_sink())(true);
        assert_eq!(*events.lock().unwrap(), vec![Ev::Commit("sid-1".into())]);
    }

    /// (c) — withdrawing with ✕ the first input typed before the handshake persists nothing. Counting at send time would commit the thread
    ///   id that came after on the spot, leaving a 0-turn id — do not bring it back.
    #[test]
    fn a_first_input_withdrawn_before_any_echo_persists_nothing() {
        let (session, probe, latch, events) = transport_owned_latched();
        let typed = session
            .write_input_from(b"hi", InputOrigin::User)
            .expect("hands over");
        latch.offer("sid-1");
        let id = typed.msg_uuid.to_string();
        session.core.emit(queued(&id));
        *probe.withdraw_answer.lock().unwrap() = Some(Withdraw::Withdrawn);

        assert_eq!(
            session.cancel_queued_input(&id).unwrap(),
            CancelOutcome::Cancelled
        );
        assert_eq!(commits(&events), 0);
    }

    /// (g) — while the user is exiting, that mode does not hand over either — not counting does not remove the refusal too.
    #[test]
    fn a_user_kill_refuses_a_transport_owned_turn_and_persists_nothing() {
        let (session, probe, latch, events) = transport_owned_latched();
        latch.offer("sid-1");
        session.set_intent(TerminationIntent::UserKill);

        assert_user_kill_refusal(session.write_input_from(b"hi", InputOrigin::User));
        assert_user_kill_refusal(session.write_input_observed(b"letter"));

        assert!(
            probe.turns.lock().unwrap().is_empty(),
            "a turn was handed over during user exit"
        );
        assert_eq!(commits(&events), 0);
    }

    // ── Incarnation facts of the subscription response (ADR-0226) ──

    #[test]
    fn subscribe_from_matches_the_requested_epoch_against_its_own_incarnation() {
        let (session, _captured) = session_with(InputEncoder::Raw);
        let sink = || -> Arc<dyn OutputSink> {
            Arc::new(EmitCapturingSink {
                id: uuid::Uuid::new_v4(),
                seen: Arc::new(Mutex::new(Vec::new())),
            })
        };
        use crate::types::ReplayKind;

        let same = session.subscribe_from(sink(), Some(0), Some(0), |_| {});
        assert_eq!(same.outcome.kind, ReplayKind::Resumed);
        let other = session.subscribe_from(sink(), Some(0), Some(1), |_| {});
        assert_eq!(other.outcome.kind, ReplayKind::FromOldest);
        let unknown = session.subscribe_from(sink(), Some(0), None, |_| {});
        assert_eq!(unknown.outcome.kind, ReplayKind::FromOldest);
    }

    #[test]
    fn subscribe_from_hands_the_same_incarnation_to_on_ready_and_the_caller() {
        let sink = || -> Arc<dyn OutputSink> {
            Arc::new(EmitCapturingSink {
                id: uuid::Uuid::new_v4(),
                seen: Arc::new(Mutex::new(Vec::new())),
            })
        };
        for continues in [false, true] {
            let (session, _captured) = session_with(InputEncoder::Raw);
            let session = session.with_incarnation(continues);
            let mut at_ready = None;
            let reply =
                session.subscribe_from(sink(), None, None, |r| at_ready = Some(r.incarnation));
            let expected = Incarnation {
                epoch: session.epoch,
                continues_conversation: continues,
            };
            assert_eq!(reply.incarnation, expected);
            assert_eq!(at_ready, Some(expected));
        }
    }

    /// The daemon's `subscribe_ack_carries_the_terminal_facts` covers the agent without a terminal.
    // ADR-0564
    #[test]
    fn subscribe_from_hands_out_the_terminals_size() {
        let sink = Arc::new(EmitCapturingSink {
            id: uuid::Uuid::new_v4(),
            seen: Arc::new(Mutex::new(Vec::new())),
        });
        let (session, _captured) = session_with(InputEncoder::Raw);
        session.resize(101, 37).unwrap();
        let mut at_ready = None;
        let reply = session.subscribe_from(sink, None, None, |r| at_ready = Some(r.pty));
        let expected = Some(PtyFacts {
            cols: 101,
            rows: 37,
            conpty: IS_CONPTY,
        });
        assert_eq!(reply.pty, expected);
        assert_eq!(at_ready, Some(expected));
    }

    /// A resize can hold its lock while a paused console blocks; a viewer still attaches meanwhile.
    // ADR-0564
    #[test]
    fn subscribe_from_does_not_wait_for_a_resize() {
        let (session, _captured) = session_with(InputEncoder::Raw);
        let sink: Arc<dyn OutputSink> = Arc::new(EmitCapturingSink {
            id: uuid::Uuid::new_v4(),
            seen: Arc::new(Mutex::new(Vec::new())),
        });
        let session = Arc::new(session);
        let (attached, done) = std::sync::mpsc::channel();
        let resizing = session.resizing.lock().unwrap();
        let attaching = std::thread::spawn({
            let session = session.clone();
            move || {
                let _ = attached.send(session.subscribe_from(sink, None, None, |_| {}).pty);
            }
        });
        let pty = done.recv_timeout(Duration::from_secs(60));
        drop(resizing);
        attaching.join().unwrap();
        assert!(matches!(pty, Ok(Some(_))), "it waited for the resize lock");
    }

    // ── ADR-0231: input path skeleton — origin · policy · cancel ──

    /// A sink collecting whole events — it looks even at the shape of list events.
    struct EventSink {
        id: SinkId,
        seen: Arc<Mutex<Vec<OutputEvent>>>,
    }
    impl OutputSink for EventSink {
        fn send(
            &self,
            frame: crate::types::OutputFrame<'_>,
        ) -> Result<(), crate::types::SinkError> {
            if let crate::types::OutputPayload::Event(e) = frame.payload {
                self.seen.lock().unwrap().push(e.clone());
            }
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
    }

    /// Collects only events **after** subscribing — the ring the subscription rewound synchronously is discarded.
    fn watch(session: &AgentSession) -> Arc<Mutex<Vec<OutputEvent>>> {
        let seen = Arc::new(Mutex::new(Vec::new()));
        session.subscribe(Arc::new(EventSink {
            id: uuid::Uuid::new_v4(),
            seen: seen.clone(),
        }));
        seen.lock().unwrap().clear();
        seen
    }

    fn list_events(seen: &Arc<Mutex<Vec<OutputEvent>>>) -> Vec<QueuedInputEvent> {
        seen.lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e {
                OutputEvent::QueuedInput(op) => Some(op.clone()),
                _ => None,
            })
            .collect()
    }

    /// A policy-`None` session standing with the same wiring as the manager (shared turn observation table + waiting-list table) —
    ///   returned in a state where
    /// **the core answers that it is in a turn**.
    fn in_turn_policy_none_session(
        encoder: InputEncoder,
    ) -> (
        AgentSession,
        Arc<Mutex<Vec<Vec<u8>>>>,
        Arc<crate::turn::TurnObservations>,
        Arc<crate::inputs_pending::InputsPendingTable>,
    ) {
        let id = uuid::Uuid::new_v4();
        let turns = Arc::new(crate::turn::TurnObservations::new());
        let pending = Arc::new(crate::inputs_pending::InputsPendingTable::new());
        turns.register(id, 0);
        pending.register(id, 0);
        turns.observe(id, 0, 1, crate::turn::TurnSignal::Progress);
        assert!(
            turns.is_in_turn(id, 0),
            "premise: the core answers that it is in a turn"
        );
        let core = Arc::new(
            OutputCore::new(
                id,
                0,
                Arc::new(NoopStatusSink),
                crate::output_core::TurnWiring::new(turns.clone(), crate::backend::no_turn_signals),
            )
            .with_queued(crate::output_core::QueuedWiring {
                registry: Arc::new(QueuedInputs::new()),
                pending: pending.clone(),
            }),
        );
        let captured = Arc::new(Mutex::new(Vec::new()));
        let shell_cmd = crate::profile::AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        };
        let session = AgentSession::new(
            id,
            PathBuf::from("."),
            0,
            80,
            24,
            Arc::new(AtomicU8::new(0)),
            ShellBackend.capabilities(&shell_cmd),
            encoder,
            true,
            core,
            Box::new(CapturingTransport {
                captured: captured.clone(),
                fail_from: None,
            }),
        )
        .with_submit_pacing(Duration::ZERO, |_| {});
        (session, captured, turns, pending)
    }

    // TRD §7-1 new regression.
    #[test]
    fn a_policy_none_session_never_emits_queued_input_even_while_the_core_says_in_turn() {
        for encoder in [InputEncoder::Raw, InputEncoder::TransportFramed] {
            let (session, captured, _turns, _pending) = in_turn_policy_none_session(encoder);
            let seen = watch(&session);
            let mut expected = Vec::new();
            for origin in [InputOrigin::User, InputOrigin::Mail] {
                let body = b"echo hi\r\n";
                let _ = session.write_input_from(body, origin).unwrap();
                expected.push((body).to_vec());
            }
            let mail = b"<message from=\"bob\">hi</message>";
            let _ = session.submit_input_observed(mail).unwrap();
            expected.push((mail).to_vec());
            if let Some(submit) = encoder.submit_sequence() {
                expected.push(submit.to_vec());
            }

            assert_eq!(
                *captured.lock().unwrap(),
                expected,
                "{encoder:?}: policy None gives today's bytes as is for both origins"
            );
            assert!(
                list_events(&seen).is_empty(),
                "{encoder:?}: even in a turn, a policy-None session emits not a single list event"
            );
            assert!(session.queued_inputs().lock().is_empty());
        }
    }

    // TRD §7-1 new regression.
    #[test]
    fn a_policy_none_agent_never_reports_inputs_pending() {
        let (session, _captured, turns, pending) = in_turn_policy_none_session(InputEncoder::Raw);
        let id = session.id;
        for origin in [InputOrigin::User, InputOrigin::Mail] {
            session.write_input_from(b"typed\r", origin).unwrap();
        }
        session.submit_input_observed(b"mail").unwrap();
        assert!(matches!(
            session.cancel_queued_input("anything"),
            Err(CancelError::NotFound)
        ));

        assert_eq!(
            pending.get(id, 0),
            Some(false),
            "the waiting-list fact of a terminal incarnation is always empty — busy stands on turn observation alone"
        );
        assert!(
            turns.is_in_turn(id, 0),
            "the input path does not touch turn observation"
        );
    }

    #[test]
    fn cancel_under_policy_none_is_not_found_and_touches_nothing() {
        let (session, captured) = session_with(InputEncoder::Raw);
        // Defense: there is no way for a list row to stand under policy None, but even if one stood, it does not reach the link.
        session.core.emit(queued("q1"));
        let seen = watch(&session);
        assert!(matches!(
            session.cancel_queued_input("q1"),
            Err(CancelError::NotFound)
        ));
        assert!(captured.lock().unwrap().is_empty());
        assert!(list_events(&seen).is_empty());
    }

    fn queued(id: &str) -> OutputEvent {
        OutputEvent::QueuedInput(QueuedInputEvent::Queued {
            id: id.into(),
            text: format!("text of {id}"),
        })
    }

    /// A link observing the policy branches — records raw write · turn hand-over · withdraw calls, and gives withdraw answers per the script.
    #[derive(Default)]
    struct Probe {
        raw: Mutex<Vec<Vec<u8>>>,
        turns: Mutex<Vec<TurnInput>>,
        withdraws: Mutex<Vec<String>>,
        withdraw_answer: Mutex<Option<Withdraw>>,
        unconfirmed: Mutex<Vec<String>>,
    }
    struct ProbeTransport(Arc<Probe>);
    impl AgentTransport for ProbeTransport {
        fn start(&self, _core: Arc<OutputCore>) {}
        fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
            let InputEvent::Raw(bytes) = input;
            self.0.raw.lock().unwrap().push(bytes);
            Ok(())
        }
        fn send_turn(&self, turn: TurnInput) -> Result<(), PtyError> {
            self.0.turns.lock().unwrap().push(turn);
            Ok(())
        }
        fn withdraw(&self, id: &str) -> Withdraw {
            self.0.withdraws.lock().unwrap().push(id.to_owned());
            self.0
                .withdraw_answer
                .lock()
                .unwrap()
                .unwrap_or(Withdraw::NotHeld)
        }
        fn unconfirmed_inputs(&self) -> Vec<String> {
            self.0.unconfirmed.lock().unwrap().clone()
        }
        fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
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

    fn probed(encoder: InputEncoder, mid_turn: MidTurnPolicy) -> (AgentSession, Arc<Probe>) {
        let id = uuid::Uuid::new_v4();
        let core = Arc::new(OutputCore::new(
            id,
            0,
            Arc::new(NoopStatusSink),
            crate::output_core::TurnWiring::detached(),
        ));
        let probe = Arc::new(Probe::default());
        let shell_cmd = crate::profile::AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        };
        let session = AgentSession::new(
            id,
            PathBuf::from("."),
            0,
            80,
            24,
            Arc::new(AtomicU8::new(0)),
            ShellBackend.capabilities(&shell_cmd),
            encoder,
            true,
            core,
            Box::new(ProbeTransport(probe.clone())),
        )
        .with_submit_pacing(Duration::ZERO, |_| {})
        .with_mid_turn(mid_turn);
        (session, probe)
    }

    #[test]
    fn a_second_cancel_of_a_cancelling_item_is_requested_without_events_or_vendor_calls() {
        let (session, probe) = probed(InputEncoder::TransportFramed, MidTurnPolicy::TransportOwned);
        session.core.emit(queued("q1"));
        session.core.emit(OutputEvent::QueuedInput(
            QueuedInputEvent::CancelRequested { id: "q1".into() },
        ));
        let seen = watch(&session);

        assert_eq!(
            session.cancel_queued_input("q1").unwrap(),
            CancelOutcome::Requested,
            "idempotent if already pending cancel"
        );
        assert!(list_events(&seen).is_empty());
        assert!(probe.raw.lock().unwrap().is_empty());
        assert!(probe.withdraws.lock().unwrap().is_empty());
    }

    #[test]
    fn cancel_of_an_unknown_or_settled_id_is_not_found_under_the_listing_policy() {
        let (session, probe) = probed(InputEncoder::TransportFramed, MidTurnPolicy::TransportOwned);
        session.core.emit(queued("done"));
        session
            .core
            .emit(OutputEvent::QueuedInput(QueuedInputEvent::Delivered {
                id: "done".into(),
            }));
        let seen = watch(&session);

        for id in ["never-listed", "done"] {
            assert!(
                matches!(session.cancel_queued_input(id), Err(CancelError::NotFound)),
                "{id}"
            );
        }
        assert!(list_events(&seen).is_empty());
        assert!(probe.raw.lock().unwrap().is_empty());
        assert!(probe.withdraws.lock().unwrap().is_empty());
    }

    #[test]
    fn a_transport_owned_cancel_maps_the_three_withdraw_answers() {
        for (answer, expected) in [
            (Withdraw::Withdrawn, Ok(CancelOutcome::Cancelled)),
            (Withdraw::TooLate, Ok(CancelOutcome::Requested)),
            (Withdraw::NotHeld, Err(())),
        ] {
            let (session, probe) =
                probed(InputEncoder::TransportFramed, MidTurnPolicy::TransportOwned);
            session.core.emit(queued("q1"));
            *probe.withdraw_answer.lock().unwrap() = Some(answer);
            let seen = watch(&session);

            let got = session.cancel_queued_input("q1");
            match expected {
                Ok(outcome) => assert_eq!(got.unwrap(), outcome, "{answer:?}"),
                Err(()) => assert!(matches!(got, Err(CancelError::NotFound)), "{answer:?}"),
            }
            assert_eq!(*probe.withdraws.lock().unwrap(), vec!["q1".to_string()]);
            assert!(
                list_events(&seen).is_empty(),
                "{answer:?}: list events are emitted by the link — the session does not emit them"
            );
            assert!(probe.raw.lock().unwrap().is_empty(), "{answer:?}");
        }
    }

    #[test]
    fn the_listing_marks_what_the_transport_holds_unconfirmed_on_queued_rows_only() {
        let (session, probe) = probed(InputEncoder::TransportFramed, MidTurnPolicy::TransportOwned);
        for id in ["q1", "q2", "q3"] {
            session.core.emit(queued(id));
        }
        session.core.emit(OutputEvent::QueuedInput(
            QueuedInputEvent::CancelRequested { id: "q3".into() },
        ));
        *probe.unconfirmed.lock().unwrap() = vec!["q2".into(), "q3".into(), "gone".into()];

        let (rows, as_of_seq) = session.list_queued_inputs();
        let states: Vec<(&str, ListedState)> =
            rows.iter().map(|r| (r.id.as_str(), r.state)).collect();
        assert_eq!(
            states,
            vec![
                ("q1", ListedState::Queued),
                ("q2", ListedState::Unconfirmed),
                (
                    "q3",
                    ListedState::Cancelling {
                        answer: CancelAnswer::Unanswered,
                        vendor_closed: false
                    }
                ),
            ],
            "pending cancel beats the marker, and an id not in the registry does not become a row"
        );
        assert_eq!(rows[0].text, "text of q1");
        assert!(as_of_seq.is_some());
        assert_eq!(
            as_of_seq,
            session.queued_inputs().snapshot().1,
            "as_of_seq is that of the registry snapshot as is"
        );
    }

    #[test]
    fn a_transport_that_holds_nothing_unconfirmed_lists_every_row_as_registered() {
        let (session, _captured) = session_with(InputEncoder::Raw);
        assert_eq!(
            session.list_queued_inputs(),
            (vec![], None),
            "an incarnation without list events — empty list · no as_of_seq"
        );
        session.core.emit(queued("q1"));
        let (rows, as_of_seq) = session.list_queued_inputs();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, ListedState::Queued);
        assert!(as_of_seq.is_some());
    }

    #[test]
    fn a_transport_owned_write_hands_the_turn_over_with_its_origin_and_receipt_id() {
        let (session, probe) = probed(InputEncoder::TransportFramed, MidTurnPolicy::TransportOwned);
        let seen = watch(&session);

        let typed = session.write_input_from(b"hi", InputOrigin::User).unwrap();
        let mail = session.write_input_observed(b"letter").unwrap();

        let turns = probe.turns.lock().unwrap();
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].id, typed.msg_uuid.to_string());
        assert_eq!(turns[0].body, b"hi".to_vec());
        assert_eq!(turns[0].origin, InputOrigin::User);
        assert_eq!(turns[1].id, mail.msg_uuid.to_string());
        assert_eq!(turns[1].body, b"letter".to_vec());
        assert_eq!(
            turns[1].origin,
            InputOrigin::Mail,
            "`*_observed` verbs are mail"
        );
        assert!(
            probe.raw.lock().unwrap().is_empty(),
            "turns go only through the link turn verb"
        );
        assert!(list_events(&seen).is_empty(), "the link classifies");
    }
}

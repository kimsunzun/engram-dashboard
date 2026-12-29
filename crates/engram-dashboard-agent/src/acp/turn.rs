//! The turn state of an ACP link: the queue of inputs, the halt after an error, the prompt in flight and its hand-over, the
//!   cancel hold, the first-turn evidence, and the hold thread's timeline and turn-signal door calls.
//!
//! The link holds every input and writes the next `session/prompt` only after the previous prompt's response and, after a
//!   cancel, after the hold closed (ADR-0475 decision 12). The prompt in flight moves `Reserved` → `Writing` → `Written` |
//!   `Failed` ([`WritePhase`], under the state lock). The hand-over — the live bubble, then `HandedOver { sent: true }` +
//!   `Delivered` for a list item — goes out exactly once, under the lane: by the writer when the write returned, or by the pump
//!   at the prompt's response if that came first (a response proves the write). The session's updates that arrive while the
//!   line is being written are held: drawn after the hand-over when the write succeeds, without turn observation when it fails.
//!   So the hand-over always stands in the ring before the turn's own events, `in_turn` is true before the waiting list
//!   empties, and a line that came before the write was known to have happened is never taken for the prompt's. A prompt whose
//!   write fails is never handed over: the core's end synthesis drops the input when the link ends.
//! This module is the link's only turn-signal door caller, on the hold thread: `Ended(Clean)` at ready and `Ended(Other)` when
//!   a cancel hold closes — by the prompt response or by a link restart — each under the lane and the state lock, so no
//!   observed emit runs while the door is used and a stop (`retiring`, set under the state lock) checked in the same section
//!   wins. The synthetic end is emitted under both locks for the same reason.
//! The hold's timeline drives the leftover sweep (`sweep.rs`, ADR-0475 decision 15) with no link lock held: the kill point, the
//!   escalation from 5 s, the 7 s check, the passes until the cleanup deadline and its decision, and the barrier at the hold's
//!   close. Passes are
//!   bounded to cancel + 7 s while the response comes before then, so a window not proven clean is replaced through the link
//!   restart with time left to confirm the old group gone by cancel + 10 s (an absolute deadline); the replacement closes the
//!   hold. A window unproven at cancel + 10 s ends the link.
// ADR-0231
// ADR-0475

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_base::panic::uncontained;
use engram_dashboard_base::sync;
use serde_json::Value;

use super::link::{
    terminal_teardown, Inner, Lane, Phase, Route, State, Waiting, RESTART_CONFIRM_WAIT,
};
use super::map::{bounded_id, Mapper, UsageCost, MAX_PROMPT_CALLS};
use super::rpc::{self, Id, RpcError};
use super::schema::{
    method, CancelNotification, PromptRequest, PromptResponse, ReportedUsage, SessionUpdate,
    StopReason, ToolCallStatus,
};
use super::sweep::{self, Bounds, Proof};
use super::{permission, session, worker};
use crate::output_core::DoorSignal;
use crate::turn::TurnEndKind;
use crate::types::{
    DropCause, InputOrigin, OutputEvent, PtyError, QueuedInputEvent, TurnInput, Withdraw,
};

/// The real-time bound of every wait of the hold thread and the writer — a clock deadline is re-read at least this often,
///   so a hand-driven test clock is seen within it.
pub(super) const HOLD_POLL: Duration = Duration::from_millis(100);

/// The most inputs the link holds; one more is refused.
const INPUT_QUEUE_LIMIT: usize = 32;

/// The most tool-call ids the refused set keeps; the oldest goes first.
// ADR-0241
const REFUSED_SLOTS: usize = 16;

/// The most distinct dropped update kinds logged by name; later kinds are logged once together.
const MAX_DROPPED_KINDS: usize = 64;

/// The most session updates held while a prompt line is being written; past it (or past [`MAX_WRITING_BYTES`]) the held ones
///   and the rest of that write go out without turn observation.
const MAX_WRITING_UPDATES: usize = 64;

/// The most bytes of raw update lines held while a prompt line is being written — one line can be most of a 4 MiB frame.
const MAX_WRITING_BYTES: usize = 1024 * 1024;

/// After a cancel, how long the hold waits for the prompt response before it ends the turn for the UI.
// ADR-0475 decision 14
const SYNTHETIC_END_AFTER: Duration = Duration::from_secs(5);

/// After a cancel, how long the hold waits for the prompt response before it restarts the link.
// ADR-0475 decision 14
pub(super) const RESTART_AFTER: Duration = Duration::from_secs(35);

/// After a cancel without the response yet, when the turn-born processes still alive are killed and later ones are killed on
///   arrival (F3).
// ADR-0475 decision 14
pub(super) const KILL_POINT_AFTER: Duration = Duration::from_secs(3);

/// After a cancel, when the escalation passes start, whatever the response.
// ADR-0475 decision 14
pub(super) const ESCALATE_AFTER: Duration = Duration::from_secs(5);

/// After a cancel, when a window still unproven, or a turn-born member still alive, replaces the tree — early enough for the old
///   group to be confirmed empty by [`CLEANUP_DEADLINE`].
// ADR-0475 decision 14
pub(super) const REPLACE_AFTER: Duration = Duration::from_secs(7);

/// After a cancel, the cleanup deadline: the window proven clean, or the old group confirmed empty by a replacement.
// ADR-0475 decision 14
pub(super) const CLEANUP_DEADLINE: Duration = Duration::from_secs(10);

/// How long the passes of a barrier after a response that arrived past the cleanup deadline (a late response) may run, from that
///   arrival; a replacement it needs then gets its own [`RESTART_CONFIRM_WAIT`].
// ADR-0475 decision 15
pub(super) const LATE_BARRIER: Duration = Duration::from_secs(5);

/// What commits a conversation's first turn — the harness declares it (manifest `chat.first_turn_evidence`).
// ADR-0475 decision 13
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirstTurnEvidence {
    /// A non-error prompt response whose `usage` shows input or output tokens > 0, whatever its stop reason.
    Usage,
    /// The first turn-bound update after the hand-over of a prompt that does not start with `/`.
    Update,
}

/// One held input. No `Debug`: `text` is user text.
struct Item {
    id: String,
    text: String,
    origin: InputOrigin,
    /// A user input on the waiting list (mail never is — ADR-0231).
    listed: bool,
    /// Its `Queued` is in the ring. An input taken before `start` waits for the core to announce it.
    announced: bool,
}

/// Where the line of the prompt in flight stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WritePhase {
    /// The writer took it and has not started writing — a withdraw still takes it back.
    Reserved,
    /// The line is going to the pipe; the session's updates are held until the write returns.
    Writing,
    /// The write returned and the hand-over went out; the session's turn-bound updates belong to this prompt.
    Written,
    /// The write failed; nothing the agent sends belongs to this prompt.
    Failed,
}

/// The prompt in flight. No `Debug`: the item and the held updates carry user and agent text.
struct InFlight {
    request: i64,
    item: Item,
    /// The births record started for this prompt (`sweep.rs`), dropped at its end.
    record: Option<u64>,
    /// The prompt text starts with `/` — a local command; its updates are not `"update"` evidence.
    slash: bool,
    write: WritePhase,
    /// The session's updates that arrived while `Writing`, in order (bounded by [`MAX_WRITING_UPDATES`] and
    ///   [`MAX_WRITING_BYTES`]).
    writing_updates: Vec<SessionUpdate>,
    /// The raw line bytes of `writing_updates`.
    writing_bytes: usize,
    /// The bound was passed: the held updates went out without turn observation, and so does the rest of this write.
    writing_spilled: bool,
}

/// The cancel hold: open from the cancel until the barrier after the prompt response passed.
struct Hold {
    cancelled_at: Instant,
    /// The UI-only `TurnEnd Interrupted` went out; a late response maps to usage only.
    synthetic_end: bool,
    /// When the prompt response arrived, on the link's clock — the hold closes at the next barrier, bounded by this instant.
    answered: Option<Instant>,
    /// The kill point passed (3 s or the response).
    kill_point: bool,
    escalation: Escalation,
    /// The 7 s check found no turn-born member alive.
    checked: bool,
    /// When the last pass between the clean 7 s check and the cleanup deadline started, on the link's clock.
    patrolled_at: Option<Instant>,
    /// The decision at the cleanup deadline confirmed the window clean.
    confirmed: bool,
}

/// The escalation passes' result (from 5 s).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Escalation {
    NotYet,
    Proven,
    Unproven,
}

/// The first-turn latch input of this incarnation.
#[derive(Default)]
pub(super) struct FirstTurn {
    /// The session id went to the latch — only then is a first turn reported.
    pub(super) offered: bool,
    pub(super) instructions_reached: bool,
    reported: bool,
}

#[derive(Default)]
pub(super) struct TurnState {
    queue: VecDeque<Item>,
    halted: bool,
    in_flight: Option<InFlight>,
    hold: Option<Hold>,
    pub(super) first_turn: FirstTurn,
    /// Bounded tool-call ids of the permission requests the link itself rejected.
    refused: VecDeque<String>,
}

impl TurnState {
    fn first_turn_due(&mut self) -> Option<After> {
        let first = &mut self.first_turn;
        if !first.offered || first.reported {
            return None;
        }
        first.reported = true;
        Some(After::FirstTurn(first.instructions_reached))
    }

    fn is_refused(&self, id: &str) -> bool {
        self.refused.iter().any(|r| r == id)
    }

    /// A rejection the link itself sent: the tool's failed end shows `Refused` (ADR-0241 decision 7).
    pub(super) fn remember_refused(&mut self, tool_call_id: &str) {
        let id = bounded_id(tool_call_id).into_owned();
        if self.is_refused(&id) {
            return;
        }
        self.refused.push_back(id);
        if self.refused.len() > REFUSED_SLOTS {
            self.refused.pop_front();
        }
    }

    /// A new link generation starts with an empty refused set.
    pub(super) fn forget_refused(&mut self) {
        self.refused.clear();
    }

    /// A cancel hold is open — a permission request that arrives now is settled `cancelled`.
    pub(super) fn holding_cancel(&self) -> bool {
        self.hold.is_some()
    }

    /// The link's own half of [`crate::transport::AgentTransport::holds_work`]: an input waits and nothing halts the queue, or a prompt is in
    ///   flight. The prompt counts from the writer's reservation to its response, not only until the hand-over: that is emitted after this state
    ///   changed, so for a moment the turn table does not say it. `handshake` = the prompt in flight is the cancelled one a restart drops.
    // ADR-0576
    pub(super) fn holds_work(&self, handshake: bool) -> bool {
        let waits = !self.queue.is_empty() && !self.halted;
        let sent = self
            .in_flight
            .as_ref()
            .is_some_and(|f| f.write != WritePhase::Failed);
        waits || (sent && !handshake)
    }

    /// A tool's end update (failed or completed) takes its id out of the refused set.
    fn note_tool_end(&mut self, update: &SessionUpdate) {
        let (id, status) = match update {
            SessionUpdate::ToolCall(call) => (&call.tool_call_id, call.status),
            SessionUpdate::ToolCallUpdate(change) => (&change.tool_call_id, change.status),
            _ => return,
        };
        if matches!(
            status,
            Some(ToolCallStatus::Failed | ToolCallStatus::Completed)
        ) {
            let id = bounded_id(id);
            self.refused.retain(|r| *r != *id);
        }
    }
}

#[cfg(test)]
impl TurnState {
    pub(super) fn queued(&self) -> usize {
        self.queue.len()
    }

    pub(super) fn is_halted(&self) -> bool {
        self.halted
    }

    pub(super) fn prompt_in_flight(&self) -> bool {
        self.in_flight.is_some()
    }

    pub(super) fn prompt_writing(&self) -> bool {
        self.in_flight
            .as_ref()
            .is_some_and(|f| f.write == WritePhase::Writing)
    }

    /// The updates held while the prompt line is being written.
    pub(super) fn writing_updates(&self) -> usize {
        self.in_flight
            .as_ref()
            .map_or(0, |f| f.writing_updates.len())
    }

    pub(super) fn holding(&self) -> bool {
        self.hold.is_some()
    }

    /// The open hold's kill point passed.
    pub(super) fn kill_point_passed(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.kill_point)
    }

    /// The open hold's prompt response arrived.
    pub(super) fn hold_answered(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.answered.is_some())
    }

    /// The open hold's decision at the cleanup deadline confirmed the window clean.
    pub(super) fn hold_confirmed(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.confirmed)
    }

    /// The open hold's 7 s check found the window clean.
    pub(super) fn hold_checked(&self) -> bool {
        self.hold.as_ref().is_some_and(|h| h.checked)
    }

    /// The open hold's escalation passes found the window clean.
    pub(super) fn hold_escalated(&self) -> bool {
        self.hold
            .as_ref()
            .is_some_and(|h| h.escalation == Escalation::Proven)
    }

    /// When the open hold's last pass before the cleanup deadline started, on the link's clock.
    pub(super) fn hold_patrolled_at(&self) -> Option<Instant> {
        self.hold.as_ref().and_then(|h| h.patrolled_at)
    }
}

/// Work done after every lock is released: sink calls, the teardown and the log lines.
pub(super) enum After {
    FirstTurn(bool),
    /// A turn that was not cancelled ended: its births record is dropped.
    RecordDone(u64),
    Teardown(String),
    Halted,
    HaltLifted,
    DroppedKind(String),
    DroppedKindsUntracked,
    WritingUpdatesSpilled,
    /// A `usage_update`'s `_meta` for the guest's usage lane.
    UsageMeta(Value),
    OversizedIds(usize),
    /// A prompt announced more calls than the mapper tracks; the rest stream no output.
    StreamedCallsUntracked,
    UsageMissing,
}

/// What a locked step hands back: the hand-over (always observed) and the step's events, both emitted under the lane, and
///   the work for after the locks.
pub(super) struct Step {
    pub(super) handover: Vec<OutputEvent>,
    pub(super) events: Vec<OutputEvent>,
    pub(super) route: Route,
    pub(super) afters: Vec<After>,
}

impl Step {
    pub(super) fn emit(self, inner: &Inner) -> Vec<After> {
        inner.emit(self.handover, Route::Observed);
        inner.emit(self.events, self.route);
        self.afters
    }
}

pub(super) fn run_afters(inner: &Arc<Inner>, afters: Vec<After>) {
    let agent = inner.core().id();
    for after in afters {
        match after {
            After::FirstTurn(reached) => {
                tracing::debug!(%agent, reached, "acp: first turn reported");
                if let Some(sink) = &inner.first_turn_sink {
                    uncontained(|| sink(reached));
                }
            }
            After::RecordDone(rec) => sweep::end_record(inner, Some(rec)),
            After::Teardown(reason) => terminal_teardown(inner, reason),
            After::Halted => tracing::info!(%agent, "acp: inputs halted after a failed turn"),
            After::HaltLifted => tracing::info!(%agent, "acp: halt lifted by a user input"),
            After::DroppedKind(kind) => {
                tracing::debug!(%agent, kind = %inner.masked(&kind), "acp: session/update kind dropped")
            }
            After::DroppedKindsUntracked => tracing::debug!(
                %agent,
                limit = MAX_DROPPED_KINDS,
                "acp: further dropped session/update kinds not tracked"
            ),
            After::WritingUpdatesSpilled => tracing::debug!(
                %agent,
                limit = MAX_WRITING_UPDATES,
                "acp: updates during a prompt write passed the bound; emitted unobserved"
            ),
            After::UsageMeta(meta) => worker::offer_usage(inner, meta),
            After::OversizedIds(count) => {
                tracing::debug!(%agent, count, "acp: peer ids carried as surrogates")
            }
            After::StreamedCallsUntracked => tracing::warn!(
                %agent,
                limit = MAX_PROMPT_CALLS,
                "acp: tool calls past the per-prompt bound; their streamed output dropped"
            ),
            After::UsageMissing => {
                tracing::info!(%agent, "acp: prompt response without usage; first turn not committed")
            }
        }
    }
}

// ── Inputs ──────────────────────────────────────────────────────────────────────────

/// Takes one input into the queue. A user input goes on the waiting list (`Queued`) and lifts the halt; mail does neither and
///   waits behind every user input (ADR-0231). An input taken before `start` (the publication gap) is announced by
///   [`announce_early_inputs`]. A closed link or a stop refuses it.
pub(super) fn accept(inner: &Arc<Inner>, input: TurnInput) -> Result<(), PtyError> {
    let text = String::from_utf8_lossy(&input.body).into_owned();
    let listed = input.origin == InputOrigin::User;
    let (lifted, started) = {
        let lane = sync::lock(&inner.lane);
        let started = lane.started;
        let lifted = {
            let mut st = sync::lock(&inner.state);
            if st.closed {
                return Err(PtyError::WriteFailed("acp: the link closed".into()));
            }
            if inner.retiring.load(Ordering::Acquire) {
                return Err(PtyError::WriteFailed("acp: the agent is stopping".into()));
            }
            if st.turn.queue.len() >= INPUT_QUEUE_LIMIT {
                return Err(PtyError::WriteFailed(format!(
                    "acp: pending input reached the cap ({INPUT_QUEUE_LIMIT})"
                )));
            }
            let lifted = listed && std::mem::take(&mut st.turn.halted);
            st.turn.queue.push_back(Item {
                id: input.id.clone(),
                text: text.clone(),
                origin: input.origin,
                listed,
                announced: !listed || started,
            });
            lifted
        };
        if listed && started {
            inner.emit(
                vec![OutputEvent::QueuedInput(QueuedInputEvent::Queued {
                    id: input.id,
                    text,
                })],
                Route::Observed,
            );
        }
        (lifted, started)
    };
    inner.wake.notify_all();
    if lifted && started {
        run_afters(inner, vec![After::HaltLifted]);
    }
    Ok(())
}

/// At `start`: the `Queued` of the list items taken before, in arrival order, and the mark that later inputs announce
///   themselves. No prompt goes before ready, which comes after this.
pub(super) fn announce_early_inputs(inner: &Inner) {
    let mut lane = sync::lock(&inner.lane);
    lane.started = true;
    let events: Vec<OutputEvent> = {
        let mut st = sync::lock(&inner.state);
        st.turn
            .queue
            .iter_mut()
            .filter(|i| !i.announced)
            .map(|i| {
                i.announced = true;
                OutputEvent::QueuedInput(QueuedInputEvent::Queued {
                    id: i.id.clone(),
                    text: i.text.clone(),
                })
            })
            .collect()
    };
    inner.emit(events, Route::Observed);
}

/// ✕ on a held list item withdraws it — a queued one, or the prompt the writer reserved but has not started writing (the
///   writer then skips it); from the write's start on it is too late.
pub(super) fn withdraw(inner: &Arc<Inner>, id: &str) -> Withdraw {
    let _lane = sync::lock(&inner.lane);
    let (answer, announced) = {
        let mut st = sync::lock(&inner.state);
        let flight = st
            .turn
            .in_flight
            .as_ref()
            .filter(|f| f.item.listed && f.item.id == id)
            .map(|f| (f.request, f.write));
        match flight {
            Some((request, WritePhase::Reserved)) => {
                st.waiting.remove(&request);
                let announced = st.turn.in_flight.take().is_some_and(|f| f.item.announced);
                // A cancel of a prompt that never went out has no response to wait for.
                st.turn.hold = None;
                inner.wake.notify_all();
                (Withdraw::Withdrawn, announced)
            }
            Some(_) => (Withdraw::TooLate, false),
            None => match st.turn.queue.iter().position(|i| i.listed && i.id == id) {
                Some(pos) => {
                    let item = st.turn.queue.remove(pos);
                    (Withdraw::Withdrawn, item.is_some_and(|i| i.announced))
                }
                None => (Withdraw::NotHeld, false),
            },
        }
    };
    if announced {
        inner.emit(
            vec![OutputEvent::QueuedInput(QueuedInputEvent::Dropped {
                id: id.to_owned(),
                cause: DropCause::Withdrawn,
            })],
            Route::Observed,
        );
    }
    answer
}

/// Whether the writer may write the next prompt now. A stop (`retiring`) sends nothing more.
pub(super) fn prompt_ready(inner: &Inner, st: &State) -> bool {
    !st.closed
        && !inner.retiring.load(Ordering::Acquire)
        && st.phase == Phase::Ready
        && st.session.is_some()
        && st.turn.in_flight.is_none()
        && st.turn.hold.is_none()
        && !st.turn.halted
        && !st.turn.queue.is_empty()
}

/// Reserves the next input (user inputs first, then mail) and registers its prompt request; returns the generation, the request
///   id and the line. Nothing is emitted yet — the hand-over waits for the write (or the agent's answer to it).
pub(super) fn take_prompt(inner: &Inner) -> Option<(u64, i64, Vec<u8>)> {
    let mut st = sync::lock(&inner.state);
    if !prompt_ready(inner, &st) {
        return None;
    }
    let pos = st
        .turn
        .queue
        .iter()
        .position(|i| i.origin == InputOrigin::User)
        .unwrap_or(0);
    let item = st.turn.queue.remove(pos)?;
    let session = st.session.clone()?;
    let request = st.next_id;
    st.next_id += 1;
    let params = PromptRequest::text(session.as_str(), item.text.clone());
    let line = match rpc::request_line(&Id::Number(request), method::SESSION_PROMPT, &params) {
        Ok(line) => line,
        Err(e) => {
            // A string-only request cannot fail to serialize; if it ever did, the input stays undelivered and its list row stays open
            //   until the session ends — nothing tears the link down here.
            drop(st);
            tracing::warn!(agent = %inner.core().id(), "acp: prompt serialization failed: {e}");
            return None;
        }
    };
    st.waiting.insert(request, Waiting::Prompt);
    st.turn.in_flight = Some(InFlight {
        request,
        slash: item.text.starts_with('/'),
        item,
        record: None,
        write: WritePhase::Reserved,
        writing_updates: Vec::new(),
        writing_bytes: 0,
        writing_spilled: false,
    });
    Some((st.gen, request, line))
}

/// The writer is about to write the line of `request`, whose births record is `record`: `Reserved` → `Writing`. `false` = do not
///   write it — the input was withdrawn, or a stop or the link's close came after the reservation; then the input goes back to the
///   head of the queue and ends with the link like the others.
pub(super) fn begin_write(inner: &Inner, request: i64, record: Option<u64>) -> bool {
    let mut st = sync::lock(&inner.state);
    let st = &mut *st;
    if !st
        .turn
        .in_flight
        .as_ref()
        .is_some_and(|f| f.request == request)
    {
        return false;
    }
    if stopped(inner, st) {
        if let Some(flight) = st.turn.in_flight.take() {
            st.waiting.remove(&request);
            st.turn.queue.push_front(flight.item);
        }
        return false;
    }
    if let Some(flight) = st.turn.in_flight.as_mut() {
        flight.write = WritePhase::Writing;
        flight.record = record;
    }
    true
}

/// The write of `request` returned. Written: the hand-over, then the updates held during the write as this prompt's (without
///   turn observation during a cancel hold). Failed: the held updates without turn observation — they were not about it. Once
///   the response came first it was mapped with both, and nothing is left here.
pub(super) fn finish_write(inner: &Arc<Inner>, request: i64, written: bool) {
    let afters = {
        let mut lane = sync::lock(&inner.lane);
        let step = {
            let mut st = sync::lock(&inner.state);
            let st = &mut *st;
            let (handover, held) = match st.turn.in_flight.as_mut() {
                Some(flight) if flight.request == request => {
                    let handover = if written {
                        flight.write = WritePhase::Written;
                        hand_over(&mut lane.mapper, &flight.item)
                    } else {
                        flight.write = WritePhase::Failed;
                        Vec::new()
                    };
                    (handover, std::mem::take(&mut flight.writing_updates))
                }
                _ => (Vec::new(), Vec::new()),
            };
            let route = if written && st.turn.hold.is_none() {
                Route::Observed
            } else {
                Route::Unobserved
            };
            let mut afters = Vec::new();
            let events = map_updates(&mut st.turn, &mut lane, held, &mut afters);
            Step {
                handover,
                events,
                route,
                afters,
            }
        };
        step.emit(inner)
    };
    run_afters(inner, afters);
}

/// The hand-over events of `item`.
fn hand_over(mapper: &mut Mapper, item: &Item) -> Vec<OutputEvent> {
    let mut events = mapper.live_user_bubble(&item.text, &item.id);
    if item.listed {
        events.push(OutputEvent::QueuedInput(QueuedInputEvent::HandedOver {
            id: item.id.clone(),
            sent: true,
        }));
        events.push(OutputEvent::QueuedInput(QueuedInputEvent::Delivered {
            id: item.id.clone(),
        }));
    }
    events
}

/// Whether a response to `request` can be the prompt's: only once its line is being written or was written. A response to a
///   reserved or failed prompt answers a line the agent never received.
pub(super) fn prompt_answerable(turn: &TurnState, request: i64) -> bool {
    turn.in_flight.as_ref().is_some_and(|f| {
        f.request == request && matches!(f.write, WritePhase::Writing | WritePhase::Written)
    })
}

/// Maps the response of the prompt in flight (one [`prompt_answerable`] passed) — while `Writing`, after its hand-over and the
///   updates held during the write, which the writer has not emitted yet (a response proves the write). Outside a hold: observed, an error or a refusal / max-tokens /
///   max-turn-requests end halts the queue, an error drops the list item `Rejected`. During a hold: unobserved, no halt, and
///   after the synthetic end usage only (ADR-0475 decision 14).
pub(super) fn prompt_response(
    inner: &Inner,
    st: &mut State,
    lane: &mut Lane,
    outcome: Result<Value, RpcError>,
) -> Step {
    let mut flight = st.turn.in_flight.take();
    let (handover, held) = match flight.as_mut() {
        Some(f) if f.write == WritePhase::Writing => (
            hand_over(&mut lane.mapper, &f.item),
            std::mem::take(&mut f.writing_updates),
        ),
        _ => (Vec::new(), Vec::new()),
    };
    let mut afters = Vec::new();
    let mut events = map_updates(&mut st.turn, lane, held, &mut afters);
    let parsed: Result<PromptResponse, RpcError> = match outcome {
        Ok(value) => serde_json::from_value(value).map_err(|_| RpcError {
            code: rpc::INVALID_REQUEST,
            message: "unreadable prompt response".to_owned(),
            data: None,
        }),
        Err(error) => Err(error),
    };
    let tokens = inner.input_tokens;
    let route = if let Some(hold) = st.turn.hold.as_mut() {
        hold.answered = Some(inner.clock.now());
        // The cancelled turn's window ends here, for the kill on arrival as for the barrier.
        sweep::close_window(inner, flight.as_ref().and_then(|f| f.record));
        events.extend(if hold.synthetic_end {
            lane.mapper.late_prompt_response(parsed.as_ref(), tokens)
        } else {
            lane.mapper.prompt_response(parsed.as_ref(), tokens)
        });
        Route::Unobserved
    } else {
        events.extend(lane.mapper.prompt_response(parsed.as_ref(), tokens));
        let failed = match &parsed {
            Err(_) => true,
            Ok(response) => matches!(
                response.stop_reason,
                StopReason::Refusal | StopReason::MaxTokens | StopReason::MaxTurnRequests
            ),
        };
        if failed && !st.turn.halted {
            st.turn.halted = true;
            afters.push(After::Halted);
        }
        if let (Err(_), Some(flight)) = (&parsed, &flight) {
            if flight.item.listed {
                events.push(OutputEvent::QueuedInput(QueuedInputEvent::Dropped {
                    id: flight.item.id.clone(),
                    cause: DropCause::Rejected,
                }));
            }
        }
        if let Some(rec) = flight.as_ref().and_then(|f| f.record) {
            afters.push(After::RecordDone(rec));
        }
        Route::Observed
    };
    if inner.evidence == FirstTurnEvidence::Usage && flight.is_some() {
        if let Ok(response) = &parsed {
            match &response.usage {
                Some(ReportedUsage::Tokens(usage))
                    if usage.input_tokens > 0 || usage.output_tokens > 0 =>
                {
                    afters.extend(st.turn.first_turn_due());
                }
                Some(ReportedUsage::Tokens(_)) => {}
                None | Some(ReportedUsage::Unreadable(_)) => {
                    if !lane.usage_missing_logged {
                        lane.usage_missing_logged = true;
                        afters.push(After::UsageMissing);
                    }
                }
            }
        }
    }
    Step {
        handover,
        events,
        route,
        afters,
    }
}

/// Maps one `session/update` of this session. While the prompt line is being written the update is held (see
///   [`finish_write`]). After the write returned, the update belongs to that prompt — observed, and a turn-bound one may be
///   `"update"` evidence; every other update — during the handshake, a cancel hold, before the write or after a failed one,
///   or with no prompt to belong to — is emitted without turn observation, so a line no turn owns never leaves the agent busy
///   for mail. With no prompt in flight and no cancel hold, a cost that ends work ([`UsageCost::EndsWork`]) ends what the agent did on its
///   own for the UI, without turn observation as well: it is no turn.
// ADR-0565
pub(super) fn on_update(
    inner: &Inner,
    st: &mut State,
    lane: &mut Lane,
    update: SessionUpdate,
    bytes: usize,
) -> Step {
    let mut afters = Vec::new();
    if let Some(text) = session::attach_report(inner, &mut st.attach, &update) {
        // From ready on, every report ends the link; before it, the start fails on the recorded report.
        if st.phase == Phase::Ready {
            afters.push(After::Teardown(format!(
                "the mail channel did not attach: {text}"
            )));
        }
        st.attach.failed.get_or_insert(text);
    }
    if st.drop_replay.is_some() {
        // ADR-0475 decision 8: a restart's `session/load` replays history the slot already shows.
        return Step {
            handover: Vec::new(),
            events: Vec::new(),
            route: Route::Unobserved,
            afters,
        };
    }
    let ready = st.phase == Phase::Ready;
    let write = st
        .turn
        .in_flight
        .as_ref()
        .filter(|_| ready)
        .map(|f| f.write);
    if write == Some(WritePhase::Writing) {
        let mut spill = Vec::new();
        if let Some(flight) = st.turn.in_flight.as_mut() {
            let fits = flight.writing_updates.len() < MAX_WRITING_UPDATES
                && flight.writing_bytes + bytes <= MAX_WRITING_BYTES;
            if !flight.writing_spilled && fits {
                flight.writing_updates.push(update);
                flight.writing_bytes += bytes;
            } else {
                if !flight.writing_spilled {
                    flight.writing_spilled = true;
                    spill = std::mem::take(&mut flight.writing_updates);
                    afters.push(After::WritingUpdatesSpilled);
                }
                spill.push(update);
            }
        }
        let events = map_updates(&mut st.turn, lane, spill, &mut afters);
        return Step {
            handover: Vec::new(),
            events,
            route: Route::Unobserved,
            afters,
        };
    }
    let owned = write == Some(WritePhase::Written);
    let turn_bound = matches!(
        update,
        SessionUpdate::AgentMessageChunk(_)
            | SessionUpdate::AgentThoughtChunk(_)
            | SessionUpdate::ToolCall(_)
            | SessionUpdate::ToolCallUpdate(_)
            | SessionUpdate::Plan(_)
    );
    let slash = st.turn.in_flight.as_ref().is_some_and(|f| f.slash);
    if owned && turn_bound && inner.evidence == FirstTurnEvidence::Update && !slash {
        afters.extend(st.turn.first_turn_due());
    }
    let route = if owned && st.turn.hold.is_none() {
        Route::Observed
    } else {
        Route::Unobserved
    };
    // ADR-0575
    let ends_own_work = inner.usage_cost == UsageCost::EndsWork
        && matches!(&update, SessionUpdate::UsageUpdate(usage) if usage.cost.is_some())
        && st.turn.in_flight.is_none()
        && st.turn.hold.is_none();
    let mut events = map_updates(&mut st.turn, lane, vec![update], &mut afters);
    if ends_own_work {
        events.extend(lane.mapper.own_work_end());
    }
    Step {
        handover: Vec::new(),
        events,
        route,
        afters,
    }
}

/// Maps `updates` in order, with the refused set and the dropped-kind bookkeeping.
fn map_updates(
    turn: &mut TurnState,
    lane: &mut Lane,
    updates: Vec<SessionUpdate>,
    afters: &mut Vec<After>,
) -> Vec<OutputEvent> {
    let mut events = Vec::new();
    for update in updates {
        let mapped = {
            let turn = &*turn;
            lane.mapper.update(&update, |id| turn.is_refused(id))
        };
        turn.note_tool_end(&update);
        if let Some(kind) = mapped.dropped {
            if lane.dropped_kinds.len() < MAX_DROPPED_KINDS {
                if lane.dropped_kinds.insert(kind.clone()) {
                    afters.push(After::DroppedKind(kind));
                }
            } else if !lane.dropped_kinds.contains(&kind) && !lane.dropped_kinds_untracked {
                lane.dropped_kinds_untracked = true;
                afters.push(After::DroppedKindsUntracked);
            }
        }
        if let Some(meta) = mapped.usage_meta {
            afters.push(After::UsageMeta(meta));
        }
        if mapped.oversized_ids > 0 {
            afters.push(After::OversizedIds(mapped.oversized_ids));
        }
        if mapped.calls_untracked {
            afters.push(After::StreamedCallsUntracked);
        }
        events.extend(mapped.events);
        // ADR-0476 decision 5: the whole current text, which the frontend shows in place of the previous one.
        if let Some(text) = mapped.tool_text {
            events.push(OutputEvent::ToolOutput {
                id: text.id,
                text: text.text,
            });
        }
    }
    events
}

// ── Ready, cancel and the hold ──────────────────────────────────────────────────────

/// Why the passed handshake still does not make the link ready.
pub(super) enum NotReady {
    /// A startup failure report came during the handshake (its masked text).
    Attach(String),
    /// The budget ended before the ready fold.
    OverBudget,
}

/// The handshake passed: under the lane and the state lock, a startup failure report that came during it or the budget's end
///   fails the start; otherwise the end fold of the publication `Progress` (the doorbell flushes parked mail) and
///   `ReadyPending` — the writer stays idle until [`finish_ready`]. The deadline is read under the locks, so a wait for them
///   cannot make the start succeed late.
pub(super) fn release_handshake_hold(inner: &Inner, deadline: Instant) -> Result<(), NotReady> {
    let _lane = sync::lock(&inner.lane);
    let mut st = sync::lock(&inner.state);
    if let Some(text) = &st.attach.failed {
        return Err(NotReady::Attach(text.clone()));
    }
    if inner.clock.now() >= deadline {
        return Err(NotReady::OverBudget);
    }
    uncontained(|| {
        inner
            .core()
            .observe_turn_signal(DoorSignal::Ended(TurnEndKind::Clean))
    });
    st.phase = Phase::ReadyPending;
    Ok(())
}

/// `LinkResolution::Ready` was delivered: the switch to `Ready` (prompts may be written from now on, and a startup failure
///   report tears the link down), or — when a report came while the outcome was delivered — the terminal teardown. `false` =
///   torn down.
pub(super) fn finish_ready(inner: &Arc<Inner>) -> bool {
    let failed = {
        let _lane = sync::lock(&inner.lane);
        let mut st = sync::lock(&inner.state);
        let failed = st.attach.failed.clone();
        if failed.is_none() {
            st.phase = Phase::Ready;
            inner.wake.notify_all();
        }
        failed
    };
    match failed {
        Some(text) => {
            terminal_teardown(inner, format!("the mail channel did not attach: {text}"));
            false
        }
        None => true,
    }
}

/// Cancels the prompt in flight: opens the hold, settles every open permission request `cancelled` and queues `session/cancel`.
///   A second cancel during the hold, or a cancel with no prompt in flight (the response already processed), does nothing
///   (ADR-0475 decision 14).
pub(super) fn cancel(inner: &Arc<Inner>) -> Result<(), PtyError> {
    {
        let mut st = sync::lock(&inner.state);
        if st.closed {
            return Err(PtyError::WriteFailed("acp: the link closed".into()));
        }
        if st.turn.in_flight.is_none() || st.turn.hold.is_some() {
            return Ok(());
        }
        let Some(session) = st.session.clone() else {
            return Ok(());
        };
        let line = rpc::notification_line(
            method::SESSION_CANCEL,
            &CancelNotification {
                session_id: session.as_str().to_owned(),
            },
        )
        .map_err(|e| {
            PtyError::WriteFailed(format!("acp: session/cancel serialization failed: {e}"))
        })?;
        st.turn.hold = Some(Hold {
            cancelled_at: inner.clock.now(),
            synthetic_end: false,
            answered: None,
            kill_point: false,
            escalation: Escalation::NotYet,
            checked: false,
            patrolled_at: None,
            confirmed: false,
        });
        // ADR-0475 decision 14: every open permission request is answered before `session/cancel` goes on the wire.
        permission::cancel_all(inner, &mut st);
        st.queue_line(line);
        inner.wake.notify_all();
    }
    tracing::info!(agent = %inner.core().id(), "acp: cancel requested");
    Ok(())
}

enum HoldStep {
    KillPoint(Instant),
    SyntheticEnd,
    Escalate(Instant),
    Check(Instant),
    Patrol(Instant),
    Decide(Instant),
    Replace(Instant),
    Close,
    Restart,
}

/// The hold thread's work at each of its waits: the adapter's exit watch and the permission expiry (a blocked guest call never
///   holds a request past its deadline).
pub(super) fn tick(inner: &Inner, st: &mut State) {
    worker::watch_adapter_exit(inner, st);
    permission::expire(inner, st);
}

/// Whether the hold thread stops: the link closed or the agent is retiring (a stop wins over every hold step).
pub(super) fn stopped(inner: &Inner, st: &State) -> bool {
    st.closed || st.ending || inner.retiring.load(Ordering::Acquire)
}

/// The step due for `hold` now — a window found unproven first (it is replaced at once), then the response, then the timeline in
///   order; the sweep's steps only where it runs.
fn due(inner: &Inner, hold: &Hold, now: Instant) -> Option<HoldStep> {
    let at = hold.cancelled_at;
    let since = now.saturating_duration_since(at);
    if inner.sweep_on && hold.escalation == Escalation::Unproven {
        return Some(HoldStep::Replace(at));
    }
    if hold.answered.is_some() {
        return Some(HoldStep::Close);
    }
    if inner.sweep_on && !hold.kill_point && since >= KILL_POINT_AFTER {
        return Some(HoldStep::KillPoint(at));
    }
    if !hold.synthetic_end && since >= SYNTHETIC_END_AFTER {
        return Some(HoldStep::SyntheticEnd);
    }
    if inner.sweep_on {
        match hold.escalation {
            Escalation::NotYet if since >= ESCALATE_AFTER => return Some(HoldStep::Escalate(at)),
            Escalation::Proven if !hold.checked && since >= REPLACE_AFTER => {
                return Some(HoldStep::Check(at))
            }
            Escalation::Proven if hold.checked && !hold.confirmed && since >= CLEANUP_DEADLINE => {
                return Some(HoldStep::Decide(at))
            }
            // One pass per [`HOLD_POLL`] of the link's clock until the cleanup deadline.
            Escalation::Proven
                if hold.checked
                    && since < CLEANUP_DEADLINE
                    && hold.patrolled_at.is_none_or(|last| now >= last + HOLD_POLL) =>
            {
                return Some(HoldStep::Patrol(at))
            }
            _ => {}
        }
    }
    (since >= RESTART_AFTER).then_some(HoldStep::Restart)
}

/// The hold thread after ready: the cancel timeline (ADR-0475 decision 14) — the kill point, the synthetic end, the escalation from
///   5 s, the 7 s check and the tree replacement of a window not proven clean, the passes until the cleanup deadline and its decision, the hold's
///   close through the barrier, the restart at [`RESTART_AFTER`] — until the link closes or the agent retires.
pub(super) fn hold_loop(inner: &Arc<Inner>) {
    loop {
        let step = {
            let mut st = sync::lock(&inner.state);
            loop {
                if stopped(inner, &st) {
                    return;
                }
                if let Some(step) = st
                    .turn
                    .hold
                    .as_ref()
                    .and_then(|hold| due(inner, hold, inner.clock.now()))
                {
                    break step;
                }
                tick(inner, &mut st);
                #[cfg(test)]
                if let Some(seam) = sync::lock(&inner.seams.hold_tick_locked).as_ref() {
                    seam();
                }
                st = sync::wait_timeout(&inner.wake, st, HOLD_POLL).0;
            }
        };
        match step {
            HoldStep::KillPoint(at) => {
                sweep::kill_point(inner);
                update_hold(inner, at, |hold| hold.kill_point = true);
            }
            HoldStep::SyntheticEnd => synthetic_end(inner),
            HoldStep::Escalate(at) => {
                // ADR-0475 decision 15: passes over the window so far; a member not gone by 7 s is a gap.
                let by = at + REPLACE_AFTER;
                let proof = sweep::run(
                    inner,
                    Bounds {
                        kill_by: by,
                        deadline: by,
                        late_passes: 0,
                        kill: true,
                    },
                );
                note_escalation(inner, at, proof);
            }
            HoldStep::Check(at) => {
                // No kill, and at most one fresh pass past 7 s: a turn-born member alive, or any gap, replaces the tree.
                let by = at + REPLACE_AFTER;
                let proof = sweep::run(
                    inner,
                    Bounds {
                        kill_by: by,
                        deadline: by,
                        late_passes: 1,
                        kill: false,
                    },
                );
                match proof {
                    Proof::Proven => update_hold(inner, at, |hold| hold.checked = true),
                    Proof::Unproven(_) => {
                        update_hold(inner, at, |hold| hold.escalation = Escalation::Unproven)
                    }
                    Proof::Stopped => {}
                }
            }
            HoldStep::Patrol(at) => patrol(inner, at),
            HoldStep::Decide(at) => decide(inner, at),
            HoldStep::Replace(at) => replace_tree(inner, at + CLEANUP_DEADLINE),
            HoldStep::Close => close_hold(inner),
            HoldStep::Restart => session::restart(inner, inner.clock.now() + RESTART_CONFIRM_WAIT),
        }
    }
}

/// Changes the hold of the cancel at `at`, if it is still the open one.
fn update_hold(inner: &Inner, at: Instant, change: impl FnOnce(&mut Hold)) {
    let mut st = sync::lock(&inner.state);
    if let Some(hold) = st.turn.hold.as_mut().filter(|h| h.cancelled_at == at) {
        change(hold);
    }
}

fn note_escalation(inner: &Inner, at: Instant, proof: Proof) {
    let escalation = match proof {
        Proof::Proven => Escalation::Proven,
        Proof::Unproven(_) => Escalation::Unproven,
        Proof::Stopped => return,
    };
    update_hold(inner, at, |hold| hold.escalation = escalation);
}

/// Between a clean 7 s check and the cleanup deadline, with the hold open: a pass that kills and waits like the barrier's, bounded
///   at cancel + 10 s — it covers births the record missed (a full record, a lost join; TRD §7.3: the reconcile kills what it sees).
///   Its outcome decides nothing: the decision is taken at the deadline ([`decide`]).
fn patrol(inner: &Arc<Inner>, at: Instant) {
    let now = inner.clock.now();
    update_hold(inner, at, |hold| hold.patrolled_at = Some(now));
    let by = at + CLEANUP_DEADLINE;
    let proof = sweep::run(
        inner,
        Bounds {
            kill_by: by,
            deadline: by,
            late_passes: 0,
            kill: true,
        },
    );
    if let Proof::Unproven(gap) = proof {
        tracing::debug!(agent = %inner.core().id(), gap = gap.label(), "acp: a pass before the cleanup deadline was unproven");
    }
}

/// The cleanup deadline with the hold open after a clean 7 s check (TRD §7.2, 10 s): one pass that kills nothing decides — no
///   turn-born member of the window alive and no gap confirms the cleanup (the kill on arrival goes on covering later births until
///   the hold closes); anything else ends the link.
fn decide(inner: &Arc<Inner>, at: Instant) {
    let by = at + CLEANUP_DEADLINE;
    let proof = sweep::run(
        inner,
        Bounds {
            kill_by: by,
            deadline: by,
            late_passes: 0,
            kill: false,
        },
    );
    match proof {
        Proof::Proven => update_hold(inner, at, |hold| hold.confirmed = true),
        Proof::Unproven(gap) => terminal_teardown(
            inner,
            format!(
                "the cancelled turn's cleanup was not confirmed by its deadline: {}",
                gap.label()
            ),
        ),
        Proof::Stopped => {}
    }
}

/// A window not proven clean: the tree is replaced (ADR-0475 decision 15), its old group confirmed gone by `confirm_by` on the
///   link's clock; the replacement closes the hold.
fn replace_tree(inner: &Arc<Inner>, confirm_by: Instant) {
    tracing::warn!(
        agent = %inner.core().id(),
        confirm_ms = confirm_by.saturating_duration_since(inner.clock.now()).as_millis() as u64,
        "acp: cancelled turn not proven clean; replacing the adapter tree"
    );
    session::restart(inner, confirm_by);
}

/// A restart's last step, under the lane and the state lock. A stop, a close or the pump's end that came first abandons it
///   (`Ok(false)`); a startup failure report recorded after the attach wait, or the budget's end, fails it (`Err`, the reason).
///   Otherwise the replacement closes the hold — a written cancelled prompt's response and usage went with the old adapter
///   (logged; no `Usage`), and a prompt the old adapter never received ends its list item `Dropped { Interrupted }` so the
///   waiting list empties — the UI-only end goes out if it had not, the end fold the hold owed goes through the door, and
///   prompts may go again. The reopen of the id is first-turn evidence.
// ADR-0475 decision 13
// ADR-0475 decision 16
pub(super) fn finish_restart(inner: &Arc<Inner>, deadline: Instant) -> Result<bool, String> {
    let (afters, lost) = {
        let mut lane = sync::lock(&inner.lane);
        let mut st = sync::lock(&inner.state);
        if stopped(inner, &st) {
            return Ok(false);
        }
        if let Some(text) = &st.attach.failed {
            return Err(format!("the mail channel did not attach: {text}"));
        }
        if inner.clock.now() >= deadline {
            return Err(session::over_budget());
        }
        st.restarting = false;
        st.phase = Phase::Ready;
        let hold = st.turn.hold.take();
        let lost = st.turn.in_flight.take().map(|flight| {
            let delivered = flight.write == WritePhase::Written;
            if !delivered && flight.item.listed && flight.item.announced {
                inner.emit(
                    vec![OutputEvent::QueuedInput(QueuedInputEvent::Dropped {
                        id: flight.item.id.clone(),
                        cause: DropCause::Interrupted,
                    })],
                    Route::Observed,
                );
            }
            delivered
        });
        // A response that came first already ended the turn for the UI.
        if hold
            .as_ref()
            .is_some_and(|h| !h.synthetic_end && h.answered.is_none())
        {
            inner.emit(lane.mapper.synthetic_end(), Route::Unobserved);
        }
        // The lost prompt's final end: the old adapter's calls never end now.
        inner.emit(lane.mapper.close_outputs(), Route::Unobserved);
        uncontained(|| {
            inner
                .core()
                .observe_turn_signal(DoorSignal::Ended(TurnEndKind::Other))
        });
        let afters: Vec<After> = st.turn.first_turn_due().into_iter().collect();
        inner.wake.notify_all();
        (afters, lost)
    };
    match lost {
        Some(true) => {
            tracing::info!(agent = %inner.core().id(), "acp: the cancelled turn's response and usage were lost with the replaced adapter")
        }
        Some(false) => {
            tracing::info!(agent = %inner.core().id(), "acp: a cancelled prompt the replaced adapter never received was dropped")
        }
        None => {}
    }
    run_afters(inner, afters);
    Ok(true)
}

/// The barrier of the cancel at `at` whose response arrived at `answered` (the window's close, not when the barrier starts):
///   (its passes' bound, a replacement's confirmation deadline). A response before cancel + 7 s bounds the passes there, leaving
///   the replacement until cancel + 10 s; one before cancel + 10 s gets cancel + 10 s for both. A later one bounds its passes
///   [`LATE_BARRIER`] from its arrival, and a replacement it needs gets its own deadline (`None`): its start + [`RESTART_CONFIRM_WAIT`]
///   (TRD §7.4 step 2).
pub(super) fn barrier_bounds(at: Instant, answered: Instant) -> (Instant, Option<Instant>) {
    let cleanup = at + CLEANUP_DEADLINE;
    if answered < at + REPLACE_AFTER {
        (at + REPLACE_AFTER, Some(cleanup))
    } else if answered < cleanup {
        (cleanup, Some(cleanup))
    } else {
        (answered + LATE_BARRIER, None)
    }
}

/// 5 s without the response: the UI-only `TurnEnd Interrupted`, without turn observation; queued inputs and mail stay held.
///   Emitted holding the state lock as well, so a stop cannot land between the check and the emit.
fn synthetic_end(inner: &Arc<Inner>) {
    {
        let mut lane = sync::lock(&inner.lane);
        let mut st = sync::lock(&inner.state);
        if stopped(inner, &st) {
            return;
        }
        match st.turn.hold.as_mut() {
            Some(hold) if hold.answered.is_none() && !hold.synthetic_end => {
                hold.synthetic_end = true;
                inner.emit(lane.mapper.synthetic_end(), Route::Unobserved);
            }
            _ => return,
        }
    }
    tracing::info!(agent = %inner.core().id(), "acp: cancelled turn ended for the UI; hold kept");
}

/// The response arrived: the barrier (ADR-0475 decision 15) — the response is the kill point if 3 s had not passed, then passes
///   over the closed window, bounded by [`barrier_bounds`]; a window not proven clean replaces the tree, which closes the hold.
///   Then — unless the link closed or the agent retires — the record is dropped, the end fold goes through the door (it neither
///   sets nor clears the stall and rings the doorbell) and the queue continues.
fn close_hold(inner: &Arc<Inner>) {
    let Some((at, kill_point, answered)) = sync::lock(&inner.state)
        .turn
        .hold
        .as_ref()
        .map(|h| (h.cancelled_at, h.kill_point, h.answered))
    else {
        return;
    };
    if inner.sweep_on {
        if !kill_point {
            sweep::kill_point(inner);
        }
        let (bound, confirm_by) = barrier_bounds(at, answered.unwrap_or_else(|| inner.clock.now()));
        let proof = sweep::run(
            inner,
            Bounds {
                kill_by: bound,
                deadline: bound,
                late_passes: 0,
                kill: true,
            },
        );
        match proof {
            Proof::Proven => {}
            Proof::Unproven(_) => {
                let confirm_by =
                    confirm_by.unwrap_or_else(|| inner.clock.now() + RESTART_CONFIRM_WAIT);
                replace_tree(inner, confirm_by);
                return;
            }
            Proof::Stopped => return,
        }
        // Before the fold: no next prompt (and so no next record) can start while the hold stands.
        sweep::end_record(inner, None);
    }
    let cancelled_at = {
        let _lane = sync::lock(&inner.lane);
        let mut st = sync::lock(&inner.state);
        if stopped(inner, &st) {
            return;
        }
        uncontained(|| {
            inner
                .core()
                .observe_turn_signal(DoorSignal::Ended(TurnEndKind::Other))
        });
        st.turn.hold.take().map(|hold| hold.cancelled_at)
    };
    inner.wake.notify_all();
    let ms =
        cancelled_at.map(|at| inner.clock.now().saturating_duration_since(at).as_millis() as u64);
    tracing::info!(agent = %inner.core().id(), ms, "acp: cancel hold closed");
}

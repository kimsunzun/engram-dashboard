//! OutputCore — a shared struct separating an agent's output-side core state (seq/replay/subscribers/status) and the behavior on it
//!   (emit/finish/subscribe/...) out of transport · session.
//!
//! Output fanout · terminal transitions · subscription are identical for PTY and API regardless of transport kind: a transport only
//!   produces bytes/events and hands them to `emit`/`finish`; manager/`Session` query via subscribe/status/snapshot.
//!
//! tauri import 0. The S9 drain/session lock discipline and invariants are preserved literally.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use engram_dashboard_base::panic::uncontained;

use crate::backend::TurnClassifier;
use crate::bracketed_paste::BracketedPaste;
use crate::inputs_pending::InputsPendingTable;
use crate::output_pause::PauseGate;
use crate::queued_input::QueuedInputs;
use crate::turn::{TurnEndKind, TurnObservations, TurnSignal};
use crate::types::{
    AgentId, AgentStatus, DropCause, OutputChunk, OutputEvent, OutputFrame, OutputPayload,
    OutputSink, PtySizeFrom, QueuedInputEvent, ReplayKind, SinkId, StatusSink, SubscribeOutcome,
    TerminalReason, TurnOutcome,
};

type OnTerminalHook = Box<dyn Fn(TerminalReason) + Send + Sync>;

/// The cap of the diagnostic stream buffer — it holds only this much of this incarnation's stderr, counted **from the end**.
///
/// ★Not the output ring — do not merge them★: the ring is the screen's and replay's, so stderr mixed in would leak diagnostics onto the
///   screen.
/// ★Size★: the only reader is activation-failure classification (`AgentManager` early decision), looking for a harness's one-line
///   diagnostic text; a few KB keeps it from being pushed out by later output. ★Do not remove the cap★ — the buffer grows for the session's life and
///   an agent spewing progress logs would leak memory.
// ADR-0172
pub(crate) const DIAGNOSTIC_CAP_BYTES: usize = 8 * 1024;

/// An agent's output-side core state. An independent Mutex per field (same as the split motive in the session module's head comment):
/// while emit holds only the replay/subscribers lock briefly, it can run in parallel with other paths (status, etc.) without deadlock.
pub struct OutputCore {
    // ── Immutable (no change after creation) ──────────────────
    id: AgentId,
    epoch: u32,

    // ── Output sequence / status ──────────────────────────────
    seq: AtomicU64,
    status: Mutex<AgentStatus>,
    finalized: AtomicBool,

    // ── Output subscription ───────────────────────────────────
    /// ★Add and remove only through [`Self::add_subscriber`] · [`Self::remove_subscribers`]★ — each entry has its subscription in
    ///   `pause_gate`; one left there alone can hold the terminal for good.
    // ADR-0562
    subscribers: Mutex<Vec<Arc<dyn OutputSink>>>,
    /// Where a terminal's pump waits while a subscriber is behind. A leaf lock, taken under the subscribers lock here.
    // ADR-0562
    pause_gate: Arc<PauseGate>,

    // ── Replay buffer ─────────────────────────────────────────
    replay: Mutex<Ring>,

    // ── Diagnostic stream (ADR-0172 classification entrance) ──
    /// The tail (bounded) of this incarnation's **stderr text**, a buffer **split** from the output ring (reason and size:
    ///   `DIAGNOSTIC_CAP_BYTES`). In a PTY session stderr arrives merged into the console stream, so this is always empty there (normal —
    ///   that side's evidence is `terminal_tail`).
    diagnostics: Mutex<String>,

    // ── Status notification ───────────────────────────────────
    status_sink: Arc<dyn StatusSink>,

    // ── Pump thread control ───────────────────────────────────
    drain_handle: Mutex<Option<JoinHandle<()>>>,
    drain_done_rx: Mutex<Option<Receiver<()>>>,

    // ── Finalize once hook (ADR-0019 reaper) ──────────────────
    /// Unit tests use only OutputCore::new and do not inject the hook, so it is an Option (None = no-op).
    on_terminal: Mutex<Option<OnTerminalHook>>,

    // ── ADR-0113 turn observation ─────────────────────────────
    /// Immutable after creation, so there is neither an atomic load nor a lock on the hot path.
    turn: TurnWiring,

    // ── ADR-0231 pending-input registry ───────────────────────
    /// This incarnation's registry — the session reads through this Arc; the only way to change it is the reduction this core feeds inside
    ///   the replay lock (registry = the reduced value of the ring prefix).
    queued_inputs: Arc<QueuedInputs>,
    /// The pending-list table that mail busyness reads. `None` = an assembly where the registry is not visible to mail (harness) — no
    ///   table, no doorbell either.
    inputs_pending: Option<Arc<InputsPendingTable>>,
    /// 「sealed」 — set by the terminal synthesis of `finish`; a `Queued` after it stands in the ring as `Dropped{AgentEnded}`.
    /// ★Read and written only inside the replay lock★ — that lock carries the order (whether it is after the synthesis swept), the atomic
    ///   is only interior mutability (`Relaxed`); a read outside the lock would let a `Queued` slip out between synthesis and seal.
    sealed: AtomicBool,
}

/// Pending-input registry wiring (ADR-0231) — registry and pending-list table are always plugged in together; a registry without the table
///   makes mail read idle while the user list is full and reach stdin before the user's text.
///
/// ★`registry` is a new registry dedicated to that incarnation★ (tombstone and 「acceptance-impossible finding」 are incarnation facts).
///   ★`pending` must be the table on which that incarnation was `register`ed★ — the table drops writes without registration, so the list
///   never shows to mail (no error).
// ADR-0231
pub struct QueuedWiring {
    pub registry: Arc<QueuedInputs>,
    pub pending: Arc<InputsPendingTable>,
}

/// What one list event left inside the replay lock — used by the steps after the lock is released (turn observation · 「became empty」 · fanout).
struct ListStep {
    /// Lines that stood in the ring (in issue order) — through rewriting, one event can become two lines.
    numbered: Vec<(u64, Arc<OutputEvent>)>,
    /// The slot for the original event to hand to the classifier. `None` = the original event was rewritten as a seal.
    classify_at: Option<usize>,
    /// This event emptied the registry — with that seq write 「became empty」 and ring the doorbell (outside the lock, after turn observation).
    drained_at: Option<u64>,
}

/// One set of turn-observation wiring (ADR-0113) — the table (where to accumulate) and the classifier (what is a signal) are always
///   plugged in together, never a half state "table but no classifier".
///
/// ★A **required argument** of `OutputCore::new` (ADR-0002 §0 — lay down cheap long-lived boundaries early)★: a post-hoc setter would
///   compile even if a new spawn path missed it, and that agent would be **reported idle forever** with mail inserted mid-turn, no error
///   or log. An assembly needing no observation says so
///   explicitly with `detached()`.
pub struct TurnWiring {
    table: Arc<TurnObservations>,
    classify: TurnClassifier,
}

impl TurnWiring {
    /// Production wiring — the manager's shared table + that session backend's classifier (`backend::turn_classifier`).
    pub fn new(table: Arc<TurnObservations>, classify: TurnClassifier) -> Self {
        Self { table, classify }
    }

    /// ★Only for a session that has no turns★ — a plain terminal, the one production caller (`terminal::TerminalManager`), and tests: its
    ///   own table nobody reads + a silent classifier, so no consumer ever observes it.
    ///
    /// ★An agent's spawn path never uses it★: that agent's turn gate would be silently off (mid-turn injection); it must use
    ///   `new(manager table, backend classifier)` — hence the different names. ★No device enforces that★: no grep gate blocks this call
    ///   (unlike the `use tauri` or messaging isolation), so it is convention, checked in review.
    // ADR-0603
    ///
    /// ★Not locked behind the `test-harness` feature (recorded trade-off)★: core's own integration tests (`tests/*.rs`) would link the lib
    ///   **as an external crate** with that feature off, needing a self-dev-dependency (a pattern that exists in this workspace — the
    ///   ADR-0088 trick in daemon Cargo.toml). The weighing cost:
    /// cargo takes the **union** of one crate's features per invocation, so `--all-targets` unifies the feature into the shared lib build
    ///   and **embeds the harness surface in the shipped artifact**. Widening that risk to core outweighs what a differently-named
    ///   constructor already gives; if the decision flips, the release build
    /// rule (`--all-targets` forbidden) applies to core too.
    #[doc(hidden)]
    pub fn detached() -> Self {
        Self {
            table: Arc::new(TurnObservations::new()),
            classify: crate::backend::no_turn_signals,
        }
    }
}

/// What [`OutputCore::observe_turn_signal`] records: progress or an end. Not `TurnSignal::Failed` — an error end rides on an
///   observed event, and an end through the door at the same seq as an observed `Failed` would not fold it. The ACP hold keeps
///   that from happening: it emits the cancelled turn's `TurnEnd` unobserved before its end fold, so the door's seq is larger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DoorSignal {
    Progress,
    Ended(TurnEndKind),
}

impl From<DoorSignal> for TurnSignal {
    fn from(signal: DoorSignal) -> Self {
        match signal {
            DoorSignal::Progress => TurnSignal::Progress,
            DoorSignal::Ended(kind) => TurnSignal::Ended(kind),
        }
    }
}

impl OutputCore {
    pub fn new(
        id: AgentId,
        epoch: u32,
        status_sink: Arc<dyn StatusSink>,
        turn: TurnWiring,
    ) -> Self {
        Self {
            id,
            epoch,
            seq: AtomicU64::new(0),
            status: Mutex::new(AgentStatus::Running),
            finalized: AtomicBool::new(false),
            subscribers: Mutex::new(Vec::new()),
            pause_gate: Arc::new(PauseGate::default()),
            replay: Mutex::new(Ring::new()),
            diagnostics: Mutex::new(String::new()),
            status_sink,
            drain_handle: Mutex::new(None),
            drain_done_rx: Mutex::new(None),
            on_terminal: Mutex::new(None),
            turn,
            queued_inputs: Arc::new(QueuedInputs::new()),
            inputs_pending: None,
            sealed: AtomicBool::new(false),
        }
    }

    /// Plugs in the pending-input registry — if not called (default), a registry of its own nobody reads and no table; sealing · rewriting
    ///   · copy filling run the same either way (the ring's shape is independent of wiring).
    /// ★Call it right after creation, before the first event★ — swapped in later, the registry is no longer the reduced value of the ring
    ///   prefix. ★Production spawn must always call it★ — it compiles if missed and that incarnation's user list is invisible to mail.
    // ADR-0231
    pub fn with_queued(mut self, wiring: QueuedWiring) -> Self {
        self.queued_inputs = wiring.registry;
        self.inputs_pending = Some(wiring.pending);
        self
    }

    /// This incarnation's registry. ★Do not emit into this core while holding the guard★ — the lock order is replay → registry, so you
    ///   would take them backwards.
    // ADR-0231
    pub fn queued_inputs(&self) -> &Arc<QueuedInputs> {
        &self.queued_inputs
    }

    pub fn id(&self) -> AgentId {
        self.id
    }

    pub(crate) fn epoch(&self) -> u32 {
        self.epoch
    }

    /// This incarnation's gate, for the terminal whose pump waits at it (`transport/pty.rs`).
    // ADR-0562
    pub(crate) fn pause_gate(&self) -> &Arc<PauseGate> {
        &self.pause_gate
    }

    /// Inject the finalize-time hook — spawn_session calls it once before registering in the sessions map. The closure runs only on the
    ///   finalized.swap winner path (= exactly once). ★Race prevention★: inside it, intent · shutting_down must be snapshotted at that
    ///   moment to build and send the ReapMsg.
    pub fn set_on_terminal(&self, hook: OnTerminalHook) {
        *self.on_terminal.lock().expect("on_terminal poisoned") = Some(hook);
    }

    /// **payload-generic (S15 B4)** — takes every OutputEvent variant (console bytes + structured), stores it in the Ring and fans out
    ///   payload-generically (ADR-0002, no assumption on output kind).
    ///
    /// ★Core invariants (ADR-0006 §10 rule 3 — only the payload changes, the lock structure is unchanged)★
    /// - No lock is held when `sink.send()` is called: snapshot the subscribers by clone, release the lock at once, then loop over the copy.
    /// - The replay lock and subscribers lock are not held at the same time (each briefly); holding both is an exception for subscribe
    ///   alone and strictly forbidden in emit.
    ///
    /// ★Never waits for a slow viewer★ — a terminal is slowed down before its next read, at the pause gate (ADR-0562).
    pub fn emit(&self, event: OutputEvent) {
        self.emit_inner(event);
    }

    /// Emit **several items as one chunk**, the same as [`Self::emit`] would each, but ★do not count them as 「evidence that this
    ///   incarnation is in a turn」★ (nothing is written to ADR-0113's fact layer) — ★and no other emit can slip in between★.
    ///
    /// ★Why no observation★: 「must be visible on screen」 and 「this incarnation is in a turn」 are different facts — the ACP link's
    ///   handshake history, a cancel hold's events and its synthetic end go here (`Route::Unobserved` in `acp/`); recorded as progress,
    ///   mail stays blocked until the 30-minute fail-open valve. ★An end that must move the turn table does not go through this door★ — it
    ///   also skips the doorbell (`StatusSink::turn_ended`). **This door writes nothing to the turn table — neither progress nor end.**
    /// ★Do not add cleanup callers (ADR-0127)★ — it writes no observation, so there is nothing to erase; `finish` + the finalize recheck
    ///   in `apply_turn_signal` (behind `emit` and `observe_turn_signal`) stay as they are.
    /// ★「Cannot slip in」★: single calls take the replay lock separately, so at each gap the pump's live emit can take a seq and a new line
    ///   lands **in the middle** of the restored conversation. Consecutive seq within one lock span keeps the chunk contiguous in the ring.
    /// ★★「Cannot slip in」 holds **only inside the ring** — not delivery★★: fanout happens after the lock is released (discipline:
    ///   [`Self::emit`]), so **already attached** subscribers can receive [chunk seq N] → [live seq N+k] → [chunk seq N+1]. The outcome is
    ///   **reordering on the frontend**, not discarding — it passes only `last+1`
    ///   to the view, holds frames after a gap and passes them in seq order once filled (`src/api/protocolClient.ts`, ADR-0231; past the
    ///   hold cap it returns to the buffer phase and asks for a full replay), so the screen stands in ring order and only wire arrival
    ///   order scrambles. ★**Later-attached** subscribers are unaffected★ (replay from the ring).
    /// ★It cannot block a live line that arrived **before the chunk** either★ — delivery order and 「history at the very front」 need the live
    ///   emit held at the producer side up to the gate (a queue with cap and overflow handling — **closed as not to be built**: ADR-0205;
    ///   the limitation stays open).
    /// ★Lock discipline as [`Self::emit`] (ADR-0006)★ — issue · push inside the replay lock, fanout without the lock on the subscribers
    ///   snapshot, the two locks never together. Observation · status · finalize are not touched (ADR-0005/0113/0127).
    // ADR-0113
    // ADR-0127
    // ADR-0203
    // ADR-0205
    pub(crate) fn emit_batch_without_turn_observation(&self, events: Vec<OutputEvent>) {
        if events.is_empty() {
            return;
        }
        // 1. Issue + push within **one** replay lock — this span is the actual form of 「cannot slip in」.
        let numbered: Vec<(u64, Arc<OutputEvent>)> = {
            let mut replay = self.replay.lock().expect("replay poisoned");
            events
                .into_iter()
                .map(|event| {
                    debug_assert_not_list_event(&event);
                    let seq = self.seq.fetch_add(1, Ordering::Relaxed);
                    let cost_bytes = estimate_cost_bytes(&event);
                    let event = Arc::new(event);
                    replay.push(StoredOutput {
                        seq,
                        event: event.clone(),
                        cost_bytes,
                    });
                    (seq, event)
                })
                .collect()
        };

        // 2. Fanout after releasing the lock.
        self.fan_out(&numbered);
    }

    /// Send several lines through the subscribers snapshot without a lock — dead sinks are reaped in one go
    /// the same way as [`Self::emit`]. The caller calls it after releasing the replay lock (ADR-0006).
    fn fan_out(&self, numbered: &[(u64, Arc<OutputEvent>)]) {
        if numbered.is_empty() {
            return;
        }
        let sinks = self
            .subscribers
            .lock()
            .expect("subscribers poisoned")
            .clone();
        let mut dead = Vec::new();
        for sink in sinks {
            for (seq, event) in numbered {
                let payload = match &**event {
                    OutputEvent::TerminalBytes(v) => OutputPayload::Bytes(v),
                    other => OutputPayload::Event(other),
                };
                if sink
                    .send(OutputFrame {
                        agent_id: self.id,
                        epoch: self.epoch,
                        seq: *seq,
                        payload,
                    })
                    .is_err()
                {
                    dead.push(sink.sink_id());
                    break;
                }
            }
        }
        if !dead.is_empty() {
            self.remove_subscribers(&dead);
        }
    }

    /// Pass usage observations to the status sink as is — the ACP link's worker hands over what the harness guest read from the
    ///   adapter's usage metadata (`acp/worker.rs`).
    /// ★Touches no ring · seq · subscribers · turn observation★ — usage is account-level state, not this incarnation's output. ★Called
    ///   holding no lock at all★ — where the sink contract (non-blocking, non-reentrant) is trusted.
    pub(crate) fn report_usage(&self, observations: Vec<crate::usage::UsageObservation>) {
        // ADR-0292 decision 3: the observation fixes the account-level shared ledger — it turns off the indicator even when called inside
        //   the pump's containment.
        uncontained(|| {
            for obs in observations {
                self.status_sink.usage_observed(obs);
            }
        });
    }

    fn emit_inner(&self, event: OutputEvent) {
        let event = match event {
            OutputEvent::QueuedInput(op) => return self.emit_list_event(op),
            other => other,
        };
        let cost_bytes = estimate_cost_bytes(&event);
        let event = Arc::new(event);

        // 3~4. ★Issue seq + push to replay atomically inside the replay lock★ — a brief lock (lock order stage 1, ADR-0006). **Order
        //   matters (gap prevention)**: replay.push before fanout, so a subscribe slipping in between still receives this seq from replay
        //   (worst case dup, absorbed by the frontend's seq dedup); reversed, a gap occurs.
        //
        // ★ADR-0079: issue seq inside the replay lock right before the push★ — the pump thread and the other emitters (the ACP link's
        //   threads, the session's list events) call emit concurrently; a `fetch_add` outside the lock gives N/N+1 yet lock-entry order can
        //   flip, pushing N+1 before N and breaking the ring's seq ordering, and
        //    subscribe_from cuts the replay slice with `partition_point(|c| c.seq <= s)` (assuming ascending), so a non-monotonic ring
        //   collapses replay slicing. Issue+push in one lock span makes lock acquisition order the seq order = the ring always monotonic.
        //    Ordering::Relaxed kept: the lock provides happens-before, the atomic is responsible only for uniqueness.
        let seq;
        {
            let mut replay = self.replay.lock().expect("replay poisoned");
            seq = self.seq.fetch_add(1, Ordering::Relaxed);
            replay.push(StoredOutput {
                seq,
                event: event.clone(),
                cost_bytes,
            });
        }

        self.record_turn_signal(seq, &event);

        let payload = match &*event {
            OutputEvent::TerminalBytes(v) => OutputPayload::Bytes(v),
            other => OutputPayload::Event(other),
        };

        // 5. ★Invariant 1 (ADR-0006 §10 rule 3)★ send may be blocking/try_send, so sending while holding a lock
        //    deadlocks or stalls with subscribe/other sends.
        let frame = OutputFrame {
            agent_id: self.id,
            epoch: self.epoch,
            seq,
            payload,
        };
        let sinks = self
            .subscribers
            .lock()
            .expect("subscribers poisoned")
            .clone();

        let mut dead = Vec::new();
        for sink in sinks {
            if sink.send(frame).is_err() {
                dead.push(sink.sink_id());
            }
        }

        if !dead.is_empty() {
            self.remove_subscribers(&dead);
        }
    }

    /// The door for a list event (`QueuedInput`) — [`Self::emit`]'s stages with registry reduction and the pending-list table write
    ///   inserted.
    ///
    /// ★Inside the replay lock (one span)★: seal → issue · push · reduce → 「became full」. The registry is fed in this span so registry =
    ///   the reduced value of the ring prefix, and the seal decision follows ring order.
    /// ★Outside the lock★: turn observation (only the original event, not the rewritten) → 「became empty」 + doorbell → fanout. 「Empty」 is
    ///   written **after** turn observation: a `Delivered` emptying the list is that turn's progress (to a classifier that counts it), so written inside the lock
    ///   there is a moment before the progress reaches the table when both facts say
    ///   「idle」 and mail asking about busyness gets folded into the user's turn. 「Filled」 is the opposite, inside the lock — delayed, mail
    ///   would read idle even after `Queued` stands in the ring and reach stdin before the user's text. A deferred 「empty」 does not
    ///   overwrite another thread's later 「filled」 (the table's seq rule).
    // ADR-0231
    fn emit_list_event(&self, op: QueuedInputEvent) {
        let step = {
            let mut replay = self.replay.lock().expect("replay poisoned");
            self.record_list_event(&mut replay, op)
        };
        self.finish_list_step(step);
    }

    /// Finish one span of a list event outside the lock — turn observation → 「became empty」 + doorbell → fanout.
    fn finish_list_step(&self, step: ListStep) {
        if let Some(at) = step.classify_at {
            let (seq, event) = &step.numbered[at];
            self.record_turn_signal(*seq, event);
        }
        if let Some(seq) = step.drained_at {
            self.write_drained(seq);
        }
        self.fan_out(&step.numbered);
    }

    /// The list stage inside the replay lock span. The caller holds the replay lock.
    // ADR-0231: lock order = replay → registry → pending-list table. The registry guard is taken only inside this replay span, the table
    //   is a leaf, and `StatusSink` is called holding no lock (`write_drained`). A place taking the registry first and waiting for replay
    //   would deadlock — registry-only readers (list query · cancel validation) take only the registry lock and do not emit.
    fn record_list_event(&self, replay: &mut Ring, op: QueuedInputEvent) -> ListStep {
        let mut registry = self.queued_inputs.lock();
        let was_empty = registry.is_empty();
        // A `Queued` after termination is not a receipt but a drop.
        let (events, classify_at) = match op {
            QueuedInputEvent::Queued { id, .. } if self.sealed.load(Ordering::Relaxed) => {
                // This is a place where the user's text is dropped without delivery, so we leave a trace — the body is not put in (id only).
                tracing::debug!(
                    agent = %self.id,
                    epoch = self.epoch,
                    id = %id,
                    "rewrote a Queued after the seal as Dropped(AgentEnded)"
                );
                (
                    vec![QueuedInputEvent::Dropped {
                        id,
                        cause: DropCause::AgentEnded,
                    }],
                    None,
                )
            }
            other => (vec![other], Some(0)),
        };
        let mut numbered = Vec::with_capacity(events.len());
        for op in events {
            let seq = self.seq.fetch_add(1, Ordering::Relaxed);
            registry.reduce(seq, &op);
            let event = Arc::new(OutputEvent::QueuedInput(op));
            let cost_bytes = estimate_cost_bytes(&event);
            replay.push(StoredOutput {
                seq,
                event: event.clone(),
                cost_bytes,
            });
            numbered.push((seq, event));
        }
        let now_empty = registry.is_empty();
        drop(registry);

        let last_seq = numbered
            .last()
            .map(|(seq, _)| *seq)
            .expect("at least one line");
        let mut drained_at = None;
        match (was_empty, now_empty) {
            (true, false) => {
                if let Some(pending) = &self.inputs_pending {
                    pending.set(self.id, self.epoch, last_seq, true);
                }
            }
            (false, true) => drained_at = Some(last_seq),
            _ => {}
        }
        ListStep {
            numbered,
            classify_at,
            drained_at,
        }
    }

    /// Write 「became empty」 and ring the doorbell — holding no lock. An assembly without the table does neither. The table comes first:
    ///   the side getting the doorbell asks for busyness again at once.
    // ADR-0231
    fn write_drained(&self, seq: u64) {
        if let Some(pending) = &self.inputs_pending {
            pending.set(self.id, self.epoch, seq, false);
            self.status_sink.inputs_drained(self.id, self.epoch);
        }
    }

    /// This incarnation's program takes input — ends `starting` in the turn table and rings `StatusSink::input_ready`, both only for the
    ///   first call. ★The table comes first★: the side getting the doorbell asks for busyness again at once.
    /// Both evidences end here: the first sign in the output (the pump) and the agent's own tool call (`AgentManager::input_ready`). It holds
    ///   the table's leaf lock for one map operation, so the pump may call it. After `finish` there is no entry, so it does nothing.
    // ADR-0216
    // ADR-0590
    pub(crate) fn input_ready(&self) {
        if self.turn.table.end_starting(self.id, self.epoch) {
            tracing::info!(agent = %self.id, epoch = self.epoch, "terminal takes input");
            self.status_sink.input_ready(self.id, self.epoch);
        }
    }

    /// Records a turn signal for this incarnation where no output event carries one — nothing goes in the ring and no seq is issued.
    ///
    /// The signal takes the last issued seq, read under the replay lock (0 before the first emit): a new seq without a ring slot would
    ///   leave a gap the frontend waits on, and the table takes an equal seq as newest. The caller guarantees that no observed emit runs
    ///   while it uses this door and that every observed emit before it has applied; an observed event after it takes the same or a
    ///   larger seq and, applied later, wins (before the first emit both are 0).
    /// An `Ended` rings `StatusSink::turn_ended` as one through `emit` does, from the caller's thread — not the pump — which the
    ///   doorbell's non-blocking, non-reentrant contract allows. A call after `finish` writes and rings nothing; one racing `finish` may
    ///   write, have the finalize recheck take the write back, and ring once — a spurious wake-up the receiver re-checks.
    /// Callers: the manager once at publication (the handshake hold) and the ACP link's hold thread
    ///   (`acp/turn.rs`: the ready release, the end fold after a cancel hold).
    // ADR-0475: the handshake hold and the end fold after a cancel barrier have no output event to carry them.
    // ADR-0113
    pub(crate) fn observe_turn_signal(&self, signal: DoorSignal) {
        if self.finalized.load(Ordering::Acquire) {
            return;
        }
        let seq = {
            let _replay = self.replay.lock().expect("replay poisoned");
            self.seq.load(Ordering::Relaxed).saturating_sub(1)
        };
        self.apply_turn_signal(seq, signal.into());
    }

    /// Write the turn signal the classifier produced into the table, and ring the doorbell if it is an end. The caller calls it after
    ///   releasing the replay lock.
    fn record_turn_signal(&self, seq: u64, event: &OutputEvent) {
        if let Some(signal) = (self.turn.classify)(event) {
            self.apply_turn_signal(seq, signal);
        }
    }

    /// The table write and the doorbell of one turn signal — shared by [`Self::record_turn_signal`] and [`Self::observe_turn_signal`].
    fn apply_turn_signal(&self, seq: u64, signal: TurnSignal) {
        // ★ADR-0113 turn observation★: update the table **before fanout · notification** — the consumer notified queries the table at once
        //   (doorbell→flush), so reversed it would see the pre-update value. The table update takes only its own lock briefly (not the
        //   core lock); the notification follows after releasing it.
        // ★Carry the **output order (seq)** on the signal★: two emit callers (the pump · another emitting thread, such as the ACP
        //   link's) running in parallel can flip the table's apply order against emission order; seq is issued inside the replay lock
        //   and is the **canonical output order**, so the table filters late signals with it (turn.rs).
        self.turn.table.observe(self.id, self.epoch, seq, signal);
        // ★A late emit after termination must not revive a ghost entry (load-bearing)★: while another emitter is blocked (on a
        //   transport write, say), the pump can pass EOF→`finish` and empty the table, and that emitter's late emit recreates the entry
        //   with the **same epoch** (the table's drop-smaller-epochs rule cannot stop it) — it never gets an end signal.
        //   ★What creates the order = **the table's mutex** (do not delete this argument)★: it puts our insert and `finish`'s forget
        //   in a **total order**. Forget first: forget's unlock (release) synchronizes-with our lock (acquire), so the `finalized`
        //   swap before forget happens-before our load → the load cannot read false. Insert first: the following forget erases it.
        //   Either way no ghost remains. ★The `Acquire` of this load is not the grounds★ — `Relaxed` concludes the same; the mutex
        //   carries the order, and "optimizing" the table update outside the lock (lock-free) would silently collapse this proof.
        if self.finalized.load(Ordering::Acquire) {
            self.turn.table.forget(self.id, self.epoch);
        }
        // ★The notification applies no epoch · finalize · seq gates (intentionally asymmetric with the table update above)★: the table
        //   is **state** — a dead/old incarnation writing it pollutes the live one's facts — but the doorbell is a **one-shot
        //   stimulus**: a surplus is absorbed as an empty-queue no-op (the consumer
        //   re-verifies at run time) and an omission creates a wait ("omission < surplus" — the StatusSink::turn_ended contract).
        if matches!(signal, TurnSignal::Ended(_)) {
            self.status_sink.turn_ended(self.id, self.epoch);
        }
    }

    /// Terminal transition — called once by the pump after it leaves the loop; the finalize exactly-once gate absorbs duplicate calls.
    ///
    /// The terminal notification emitter is the pump (= here) alone — except a link whose pump thread could not start, which calls this
    ///   itself (`acp/link.rs` `start`), and a plain terminal whose console stays open (`transport/pty.rs` `UnreadEnd`, ADR-0604); the reason→AgentStatus mapping is the impl-spec table. ★The remaining
    ///   list items' `Dropped{AgentEnded}` go out before the terminal transition (ADR-0231)★ — subscribers see the terminal after the list
    ///   is closed.
    pub fn finish(&self, reason: TerminalReason) {
        if self.finalized.swap(true, Ordering::AcqRel) {
            return;
        }

        // ★ADR-0231 terminal synthesis + seal = one replay lock span★: single emits take the lock per call, so a `Queued` standing between
        //   sweep and seal slips past both and becomes a permanent item (= mail blocked with no cap). This chunk skips turn observation
        //   (no observation cleanup points — ADR-0127).
        let synthesized = {
            let mut replay = self.replay.lock().expect("replay poisoned");
            self.synthesize_ended_and_seal(&mut replay)
        };
        if !synthesized.is_empty() {
            tracing::info!(
                agent = %self.id,
                epoch = self.epoch,
                count = synthesized.len(),
                "exit synthesis: closing the remaining queued inputs as Dropped(AgentEnded)"
            );
        }
        // ★Even when terminal synthesis empties the list, neither 「became empty」 is written nor the doorbell rung★: this incarnation's
        //   pending-list table entry is reaped below with the turn entry, so a write would be erased at once and the doorbell would
        //   stimulate mail into an incarnation about to go terminal; parked mail is carried by the
        //   next incarnation's appearance flush.
        // ADR-0231
        self.fan_out(&synthesized);

        // Adding AgentStatus variants is forbidden (impl-spec table).
        // ★reason must also be passed to the reaper hook, so clone it before mapping (preserve before consuming).
        let new_status = match reason.clone() {
            TerminalReason::Exited { code } => AgentStatus::Exited { code },
            TerminalReason::Killed => AgentStatus::Killed,
            TerminalReason::Interrupted => AgentStatus::Killed,
            TerminalReason::StreamClosed => AgentStatus::Exited { code: None },
            TerminalReason::Cancelled => AgentStatus::Killed,
            TerminalReason::Error(s) => AgentStatus::Failed { message: s },
        };

        {
            let mut status = self.status.lock().expect("status poisoned");
            *status = new_status.clone();
        }

        // ★ADR-0113: reap this incarnation's turn observation here★ — the finalize winner path, **exactly once** (ADR-0005); a terminal
        //   incarnation produces no more facts. Unerased, an agent that died mid-turn stays "in turn" and consumers waiting on it (mail
        //   parking, etc.) are never released.
        //   ★Not in the reaper★: it wakes only from the ReapMsg this finish sends, so it is **always later**, and above all it must sit at
        //   the same point as the `finalized` flag so the race with the emit-side late insert is closed by order (the finalize recheck
        //   in `apply_turn_signal` is the other half). The epoch-match check is forget's.
        // ADR-0113
        self.turn.table.forget(self.id, self.epoch);
        // The pending-list table is reaped at the same place. ★The emit-side finalize recheck is not needed for this table★ — its `set`
        //   does not create entries (only `register` does), so a late write cannot revive a reaped entry.
        // ADR-0231
        if let Some(pending) = &self.inputs_pending {
            pending.forget(self.id, self.epoch);
        }

        // External calls after releasing the status lock (§10: no external calls while holding the status lock).
        self.status_sink
            .status_changed(self.id, new_status, self.epoch);

        // ★ADR-0019 reaper hook★: take the on_terminal lock briefly and call it immediately without clone — safe because it is a span
        //   where no other core
        //   lock is held.
        if let Some(hook) = self
            .on_terminal
            .lock()
            .expect("on_terminal poisoned")
            .as_ref()
        {
            hook(reason);
        }
    }

    /// For each open item issue · push · reduce `Dropped{AgentEnded}` and set the seal. The caller holds the replay lock (`finish` only).
    ///   Returns the lines that stood in the ring.
    // ADR-0231
    fn synthesize_ended_and_seal(&self, replay: &mut Ring) -> Vec<(u64, Arc<OutputEvent>)> {
        let mut registry = self.queued_inputs.lock();
        let open: Vec<String> = registry.rows().iter().map(|row| row.id.clone()).collect();
        let mut numbered = Vec::with_capacity(open.len());
        for id in open {
            let op = QueuedInputEvent::Dropped {
                id,
                cause: DropCause::AgentEnded,
            };
            let seq = self.seq.fetch_add(1, Ordering::Relaxed);
            registry.reduce(seq, &op);
            let event = Arc::new(OutputEvent::QueuedInput(op));
            let cost_bytes = estimate_cost_bytes(&event);
            replay.push(StoredOutput {
                seq,
                event: event.clone(),
                cost_bytes,
            });
            numbered.push((seq, event));
        }
        debug_assert!(
            registry.is_empty(),
            "an open entry remained after the exit synthesis"
        );
        self.sealed.store(true, Ordering::Relaxed);
        numbered
    }

    /// Transitional Exiting transition — for manager kill stage 0.5; the Exiting notification emitter. Returns false if already finalized
    ///   or terminal (no overwrite). Only when non-terminal such as Running, records Exiting + emits status_changed(Exiting), then true.
    ///
    /// **Protection scope (precisely):** the finalized/terminal check protects the **status field value** (terminal cannot be overwritten
    ///   by Exiting), not the **notification order** to status_sink — it can race with finish's status_changed outside the lock. The
    ///   normal kill path calls transport.shutdown() only after the manager completes
    /// enter_exiting() (only then does the pump wake and finish), so Exiting completes before terminal. The inversion window is only a
    ///   natural process exit overlapping kill — existing S9 behavior (manager.kill_agent's Exiting vs drain.transition's terminal). The
    ///   frontend decides terminal by agent-list-updated (the list), not status_changed, so a late Exiting does not stick.
    pub fn enter_exiting(&self) -> bool {
        // If termination has already been handled, do not write Exiting (fast path — the real status field protection is the lock span below).
        if self.finalized.load(Ordering::Acquire) {
            return false;
        }

        {
            let mut status = self.status.lock().expect("status poisoned");
            if matches!(
                *status,
                AgentStatus::Exited { .. } | AgentStatus::Killed | AgentStatus::Failed { .. }
            ) {
                return false;
            }
            *status = AgentStatus::Exiting;
        }

        // External calls after releasing the status lock.
        self.status_sink
            .status_changed(self.id, AgentStatus::Exiting, self.epoch);
        true
    }

    /// Wait for pump termination — kill stage 6. Discard the result so it can be ignored even if the receiver
    /// is already gone (detach after timeout).
    pub fn join_pump(&self, timeout: Duration) {
        let rx = self
            .drain_done_rx
            .lock()
            .expect("drain_done_rx poisoned")
            .take();
        if let Some(rx) = rx {
            let _ = rx.recv_timeout(timeout);
        }
    }

    /// Whether somebody waits, or has waited, for the pump ([`Self::join_pump`]).
    #[cfg(test)]
    pub(crate) fn join_begun(&self) -> bool {
        let done = self.drain_done_rx.lock().expect("drain_done_rx poisoned");
        done.is_none()
    }

    /// Load the pump handle/done_rx — called after transport.start (stage 3) has launched the pump thread.
    pub fn attach_pump(&self, handle: JoinHandle<()>, done_rx: Receiver<()>) {
        *self.drain_handle.lock().expect("drain_handle poisoned") = Some(handle);
        *self.drain_done_rx.lock().expect("drain_done_rx poisoned") = Some(done_rx);
    }

    /// Subscriber registration + replay send. Returns a SinkId (for unsubscribe).
    ///
    /// **C4 (LLD §7, strictly observed):** the replay is sent while holding the subscribers lock, so emit's live send and this replay send
    ///   are serialized by it and a replay→live inversion is blocked at the source; emit briefly waits for the subscribers lock at step 5,
    ///   but the replay send is one-shot, so it is allowed.
    ///
    /// **Lock order rule 3 exception (LLD §10):** only the subscribe function takes both the subscribers→replay locks at once (always in
    ///   this order); emit must never hold both. The pause gate is a leaf taken under the subscribers lock (ADR-0562): registering
    ///   the sink here, and its reports while the replay is sent.
    ///
    /// ★The replay ends at the first refused frame★: a refusal means the sink is dead, so encoding the rest is wasted. The sink stays
    ///   registered — the next emit reaps it, as it does a sink that dies live.
    pub fn subscribe(&self, sink: Arc<dyn OutputSink>) -> SinkId {
        let sink_id = sink.sink_id();

        let mut subscribers_guard = self.subscribers.lock().expect("subscribers poisoned");
        self.add_subscriber(&mut subscribers_guard, &sink);

        let snapshot = {
            let replay_guard = self.replay.lock().expect("replay poisoned");
            replay_guard.snapshot()
        };

        // The snapshot's seq and the following live chunk's seq are not broken, so the frontend can dedup/sort by seq.
        self.send_replay(&*sink, &snapshot);

        drop(subscribers_guard);

        sink_id
    }

    /// Selective replay subscription based on after_seq/epoch. It follows `subscribe`'s C4 pattern (replay sent while holding the
    ///   subscribers lock) but branches the range to send.
    ///
    /// Branches:
    /// - epoch mismatch (epoch_matches=false) or after_seq=None → FromOldest (everything).
    /// - epoch match & after_seq=Some(s):
    ///     - buffer empty → Resumed (send 0).
    ///     - s < oldest → Truncated (everything from oldest).
    ///     - s >= oldest → Resumed (only the tail with seq>s).
    ///
    /// `on_ready`: called once after the branch · meta (oldest/latest/kind/replay_from) are fixed, **right before the replay is sent to
    ///   the sink**. The daemon queues the SubscribeAck first inside it, guaranteeing the "Ack→replay binary" FIFO order (invariant 2)
    ///   while filling the Ack from this single snapshot (no TOCTOU).
    ///   **No blocking inside on_ready** (called holding the subscribers lock — only non-blocking try_send).
    ///
    /// `SubscribeOutcome::replayed` is the count selected for the replay, fixed before `on_ready` — a sink that refuses a frame ends the
    ///   replay there ([`Self::subscribe`]) and received fewer.
    pub fn subscribe_from(
        &self,
        sink: Arc<dyn OutputSink>,
        after_seq: Option<u64>,
        epoch_matches: bool,
        on_ready: impl FnOnce(&SubscribeOutcome),
    ) -> SubscribeOutcome {
        let sink_id = sink.sink_id();
        let mut subscribers_guard = self.subscribers.lock().expect("subscribers poisoned");
        self.add_subscriber(&mut subscribers_guard, &sink);
        // ★Read the next issue seq and the sizes under the same replay lock as the snapshot★ — all issuing is inside that lock (emit ·
        //   seed · batch · list event · terminal synthesis), so this value is the first seq that will come right after the snapshot, and
        //   no size stands at a later one (ADR-0567).
        let (snapshot, next_seq, mut pty_sizes) = {
            let replay_guard = self.replay.lock().expect("replay poisoned");
            (
                replay_guard.snapshot(),
                self.seq.load(Ordering::Relaxed),
                replay_guard.sizes(),
            )
        };

        let oldest = snapshot.first().map(|c| c.seq).unwrap_or(0);
        let latest = snapshot.last().map(|c| c.seq).unwrap_or(0);

        let (kind, start_idx) = match after_seq {
            _ if !epoch_matches => (ReplayKind::FromOldest, 0usize),
            None => (ReplayKind::FromOldest, 0usize),
            Some(s) => {
                if snapshot.is_empty() {
                    (ReplayKind::Resumed, 0usize)
                } else if s < oldest {
                    (ReplayKind::Truncated, 0usize)
                } else {
                    // Skip the prefix with seq<=s (seq continuity guaranteed → partition_point is safe).
                    let idx = snapshot.partition_point(|c| c.seq <= s);
                    (ReplayKind::Resumed, idx)
                }
            }
        };

        let to_send = &snapshot[start_idx..];

        // ★An empty ring is the next issue seq (ADR-0231)★: the old `latest+1` read an empty ring's `latest` as 0, so a new incarnation
        //   got 1 (the first issue is 0); the view uses this as the flush start of an empty replay, so one larger skips a seq 0 arriving
        //   late behind the marker. A non-empty ring keeps the old value.
        let replay_from = to_send.first().map(|c| c.seq).unwrap_or_else(|| {
            if snapshot.is_empty() {
                next_seq
            } else {
                match after_seq {
                    Some(s) => s.saturating_add(1),
                    None => latest.saturating_add(1),
                }
            }
        });

        // ADR-0567: the sizes of before the replay's head stay out, except the one in force there.
        let in_force = pty_sizes
            .partition_point(|size| size.from_seq <= replay_from)
            .saturating_sub(1);
        pty_sizes.drain(..in_force);

        let outcome = SubscribeOutcome {
            kind,
            sink_id,
            oldest_seq: oldest,
            latest_seq: latest,
            replay_from,
            replayed: to_send.len(),
            pty_sizes,
        };

        on_ready(&outcome);

        self.send_replay(&*sink, to_send);
        drop(subscribers_guard);

        outcome
    }

    /// The replay loop of [`Self::subscribe`] and [`Self::subscribe_from`] — the caller holds the subscribers lock (C4).
    fn send_replay(&self, sink: &dyn OutputSink, replay: &[StoredOutput]) {
        for stored in replay {
            let payload = match &*stored.event {
                OutputEvent::TerminalBytes(v) => OutputPayload::Bytes(v),
                other => OutputPayload::Event(other),
            };
            let frame = OutputFrame {
                agent_id: self.id,
                epoch: self.epoch,
                seq: stored.seq,
                payload,
            };
            if sink.send(frame).is_err() {
                break;
            }
        }
    }

    pub fn unsubscribe(&self, sink_id: SinkId) {
        self.remove_subscribers(&[sink_id]);
    }

    /// Notes that everything put out from now on is written at this size. The one caller is the session (`Session::new` · `resize`); it
    ///   decides which agents have a size.
    // ADR-0567
    pub(crate) fn record_pty_size(&self, cols: u16, rows: u16) {
        let mut replay = self.replay.lock().expect("replay poisoned");
        let from_seq = self.seq.load(Ordering::Relaxed);
        replay.record_size(PtySizeFrom {
            from_seq,
            cols,
            rows,
        });
    }

    /// Registers `sink` at the pause gate and hands it its reporter ★before the caller sends it anything★ — a sink that counts what
    ///   it is given must be able to say so from the first replay frame.
    // ADR-0562
    fn add_subscriber(
        &self,
        subscribers: &mut Vec<Arc<dyn OutputSink>>,
        sink: &Arc<dyn OutputSink>,
    ) {
        sink.attach_backlog(self.pause_gate.register(sink.sink_id(), sink.gives_way()));
        subscribers.push(sink.clone());
    }

    /// Takes the sinks off the list and out of the pause gate — a removed one that was behind lets the terminal's pump go on.
    // ADR-0562
    fn remove_subscribers(&self, sinks: &[SinkId]) {
        let mut subscribers = self.subscribers.lock().expect("subscribers poisoned");
        subscribers.retain(|s| !sinks.contains(&s.sink_id()));
        self.pause_gate.remove(sinks);
    }

    /// Replay snapshot — for the initial restore of a late-attaching window (get_snapshot → wire SnapshotChunk path).
    ///
    /// ★Contract kept (B5)★: still returns `Vec<OutputChunk>` (byte-only wire mirror) — callers (manager.get_snapshot → daemon
    ///   snapshot_chunk_to_wire) depend on it. The Ring is payload-generic (StoredOutput) but this path's wire type
    ///   (OutputChunk{seq,data}) is byte-only, so it converts **only TerminalBytes**; structured snapshot wire mapping belongs to B7
    /// (daemon adapter), skipped here (no structured event producer yet — B3 unwired, no runtime loss).
    pub fn snapshot(&self) -> Vec<OutputChunk> {
        self.replay
            .lock()
            .expect("replay poisoned")
            .snapshot()
            .into_iter()
            .filter_map(|s| match &*s.event {
                OutputEvent::TerminalBytes(data) => Some(OutputChunk {
                    seq: s.seq,
                    data: data.clone(),
                }),
                // ★Silent-loss observation hook★: the subscribe_from replay path is payload-generic and delivers normally, so the two
                //   restore paths are asymmetric and wiring B3 would make a silent loss; the drop is left observable as a warn.
                other => {
                    // Log only the variant tag (payload content is not put in the log — avoids sensitive/large data).
                    let kind = match other {
                        OutputEvent::TerminalBytes(_) => "TerminalBytes", // Handled by the arm above — never reached
                        OutputEvent::TextDelta { .. } => "TextDelta",
                        OutputEvent::ToolCall { .. } => "ToolCall",
                        OutputEvent::ToolResult { .. } => "ToolResult",
                        OutputEvent::ToolOutput { .. } => "ToolOutput",
                        OutputEvent::Usage { .. } => "Usage",
                        OutputEvent::MessageDone { .. } => "MessageDone",
                        OutputEvent::TurnEnd { .. } => "TurnEnd",
                        OutputEvent::Error(_) => "Error",
                        OutputEvent::Structured { .. } => "Structured",
                        OutputEvent::QueuedInput(_) => "QueuedInput",
                    };
                    tracing::warn!(
                        seq = s.seq,
                        kind,
                        "structured event dropped from wire snapshot (B7 not wired — silent loss on the get_snapshot path)"
                    );
                    None
                }
            })
            .collect()
    }

    /// Return the **console bytes** this incarnation last emitted, up to `max_bytes` (counted from the end).
    ///
    /// ★Not a sibling of `snapshot()` — do not use it instead★: `snapshot()` copies every console chunk of the ring (documented max 2MB) and warns for
    ///   every non-console item; this getter's caller looks at a few lines of a dead session's exit text and should not pay that cost and
    ///   log flood.
    /// ★The cap is exact★: if the last chunk exceeds it, only the **end part** of that chunk is cut and kept. ★An empty result is normal★:
    ///   the ring of a structured (NDJSON) session has no console bytes.
    // ADR-0172
    pub fn terminal_tail(&self, max_bytes: usize) -> Vec<u8> {
        self.replay
            .lock()
            .expect("replay poisoned")
            .terminal_tail(max_bytes)
    }

    /// Hold one line of this incarnation's diagnostic (stderr) — called by the transport's stderr drain thread.
    ///
    /// ★Must be **independent** of the log (load-bearing)★: the line also goes to `tracing::debug!(target: "agent_stderr")` but the
    ///   default log filter is `warn`, so it is normally **discarded**; hanging classification on the log would make the log level switch
    ///   a feature (one working only on the developer's machine). So this accumulates regardless of
    ///   level and the caller calls it **before** the log macro.
    /// ★Takes masked text (caller's duty)★: external process output may carry credentials, and this buffer may be carried into logs and
    ///   reports as the failure reason.
    /// ★The cap is kept by discarding from the front★ — the latest lines are the evidence.
    // ADR-0172
    pub fn push_diagnostic(&self, line: &str) {
        let mut buf = self.diagnostics.lock().expect("diagnostics poisoned");
        buf.push_str(line);
        buf.push('\n');
        if buf.len() > DIAGNOSTIC_CAP_BYTES {
            // ★Push the cut position up to a **char boundary**★: byte-only cutting splits a multibyte character, breaks the `String`
            //   invariant and `drain` panics — it hits when Korean · emoji are mixed into a harness's diagnostics.
            let cut = buf.ceil_char_boundary(buf.len() - DIAGNOSTIC_CAP_BYTES);
            buf.drain(..cut);
        }
    }

    /// All the diagnostic text held so far (at most `DIAGNOSTIC_CAP_BYTES`).
    ///
    /// ★An empty result is normal★: a PTY session emits stderr merged into the console stream (that side's evidence: `terminal_tail`); the
    ///   caller passes the two **combined** to classification.
    // ADR-0172
    pub fn diagnostic_tail(&self) -> String {
        self.diagnostics
            .lock()
            .expect("diagnostics poisoned")
            .clone()
    }

    pub fn status(&self) -> AgentStatus {
        self.status.lock().expect("status poisoned").clone()
    }
}

#[cfg(test)]
mod diagnostic_tests {
    use super::*;
    use crate::types::AgentId;

    struct NoopStatus;
    impl StatusSink for NoopStatus {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<crate::types::AgentInfo>) {}
    }

    fn core() -> OutputCore {
        OutputCore::new(
            AgentId::new_v4(),
            1,
            Arc::new(NoopStatus),
            TurnWiring::detached(),
        )
    }

    /// The diagnostic buffer is **separate and empty by default** — nothing leaks into the ring.
    ///
    /// ★Guards★: a change merging this buffer into the output ring turns it red — merging would wedge a non-JSON line into the NDJSON
    ///   parser, breaking the structured session, and leak diagnostics onto the terminal screen.
    #[test]
    fn diagnostics_never_leak_into_the_output_ring() {
        let core = core();
        core.push_diagnostic("No conversation found with session ID: 8b1c");

        assert!(
            core.diagnostic_tail().contains("No conversation found"),
            "diagnostics stay in the diagnostic buffer"
        );
        assert!(
            core.terminal_tail(4096).is_empty(),
            "diagnostics must not enter the output ring — the ring is consumed by both the screen and the stream-json parser"
        );
        assert!(
            core.snapshot().is_empty(),
            "no event must appear in the ring either"
        );
    }

    /// Even past the cap the **latest line stays**, and no multibyte character is split.
    ///
    /// ★The latter is the panic regression★: byte-position cutting breaks the `String` invariant and `drain` panics (Korean · emoji in
    ///   a harness's diagnostics). That panic happens on the stderr drain thread (outside the containment marker), so in the production
    ///   process a hook ends the daemon (ADR-0292) — in a test build without the hook
    /// only diagnostic capture silently dies.
    #[test]
    fn the_diagnostic_buffer_is_bounded_and_utf8_safe() {
        let core = core();
        // A line is purely multibyte, so wherever it is cut it lands on a boundary.
        let noisy = "가".repeat(512); // 3 bytes each = 1536B/line // hangul-ok
        for _ in 0..32 {
            core.push_diagnostic(&noisy);
        }
        core.push_diagnostic("No conversation found with session ID: 8b1c");

        let tail = core.diagnostic_tail();
        assert!(
            tail.len() <= DIAGNOSTIC_CAP_BYTES,
            "if the cap is not kept, it becomes a leak that grows for the whole life of the session — got {}B",
            tail.len()
        );
        assert!(
            tail.contains("No conversation found"),
            "it discards from the front, so the **latest** line must remain as evidence"
        );
    }

    /// A cut position in the middle of a character moves up to the **next** boundary — discarding the least without exceeding the cap.
    ///
    /// The test above does not decide where the cut lands; here the cut is pinned at 2 and dropped in the middle of `'가'`(0..3): going down (0) exceeds the cap, and cutting at 2 as is makes `drain` panic. // hangul-ok
    #[test]
    fn a_cut_inside_a_character_moves_up_to_the_next_boundary() {
        let core = core();
        core.push_diagnostic("가"); // hangul-ok
        let filler = "a".repeat(DIAGNOSTIC_CAP_BYTES - 3);
        core.push_diagnostic(&filler);
        // "가\n" 4 + filler + "\n" = cap + 2 → cut position 2. // hangul-ok
        assert_eq!(core.diagnostic_tail(), format!("\n{filler}\n"));
    }
}

// ── S15 B4: payload-generic replay buffer ─────────────────────────────────────────
//
// ADR-0002: no assumption on output kind — the buffer does not discriminate bytes/events.

#[derive(Debug, Clone)]
pub struct StoredOutput {
    pub seq: u64,
    /// Shared with the fanout and every ring snapshot, so none of them copies the payload.
    pub event: Arc<OutputEvent>,
    /// Approximate size for the eviction byte budget (not the exact wire size — see estimate_cost_bytes below).
    pub cost_bytes: usize,
}

/// A list event enters the ring only through the single-item door that feeds the registry (the `emit` family) — via the chunk
///   door the registry would no longer be the ring prefix's reduced value (that line would stand only in the ring, unknown to the registry).
// ADR-0231
fn debug_assert_not_list_event(event: &OutputEvent) {
    debug_assert!(
        !matches!(event, OutputEvent::QueuedInput(_)),
        "a list event came in through a door that bypasses the registry: {event:?}"
    );
}

/// An **eviction-budget** size approximation of an OutputEvent.
///
/// ★Why an approximation (TRD core)★: the core cannot serialize (ADR-0003 — wire conversion is the daemon adapter's), so no exact wire
///   byte count; but counting large `args_json` · `json` (Structured) events as "count 1" would bypass the max_bytes (2MB) cap and let the
///   buffer grow without bound. So we approximate the **sum of byte lengths of the payload
/// string fields** for the budget — for eviction decisions only, not the exact serialized size (tag · delimiter · escape overhead ignored).
pub(crate) fn estimate_cost_bytes(event: &OutputEvent) -> usize {
    match event {
        OutputEvent::TerminalBytes(v) => v.len(),
        OutputEvent::TextDelta {
            text,
            turn_id,
            message_id,
        } => text.len() + opt_len(turn_id) + opt_len(message_id),
        // The kind is a fixed-size enum so it has no weight.
        OutputEvent::ToolCall {
            name,
            args_json,
            id,
            turn_id,
            message_id,
            category: _,
        } => name.len() + args_json.len() + opt_len(id) + opt_len(turn_id) + opt_len(message_id),
        // The outcome is a fixed-size enum so it has no weight.
        OutputEvent::ToolResult { id, outcome: _ } => id.len(),
        OutputEvent::ToolOutput { id, text } => id.len() + text.len(),
        // Usage is fixed-size numeric fields — only the turn_id string is counted (the two u64s are ignored).
        OutputEvent::Usage { turn_id, .. } => opt_len(turn_id),
        OutputEvent::MessageDone {
            turn_id,
            message_id,
        } => opt_len(turn_id) + opt_len(message_id),
        // Only the failure reason of the outcome has a length decided by the peer — the other three branches have no weight.
        OutputEvent::TurnEnd { turn_id, outcome } => {
            opt_len(turn_id)
                + match outcome {
                    TurnOutcome::Failed { detail } => opt_len(detail),
                    TurnOutcome::Completed | TurnOutcome::Interrupted | TurnOutcome::Unknown => 0,
                }
        }
        OutputEvent::Error(s) => s.len(),
        OutputEvent::Structured { kind, json } => kind.len() + json.len(),
        // The two that carry body text — `Queued`'s text and the bubble copy of the acceptance-impossible finding.
        // ADR-0231
        OutputEvent::QueuedInput(ev) => match ev {
            QueuedInputEvent::Queued { id, text } => id.len() + text.len(),
            QueuedInputEvent::AckUnavailable { delivered } => delivered
                .iter()
                .map(|copy| copy.id.len() + copy.text.len())
                .sum(),
            QueuedInputEvent::CancelRequested { id }
            | QueuedInputEvent::CancelAnswered { id, .. }
            | QueuedInputEvent::CancelFailed { id }
            | QueuedInputEvent::HandedOver { id, .. }
            | QueuedInputEvent::Delivered { id }
            | QueuedInputEvent::Dropped { id, .. } => id.len(),
        },
    }
}

fn opt_len(s: &Option<String>) -> usize {
    s.as_deref().map(str::len).unwrap_or(0)
}

/// Output replay ring buffer for late-attaching windows — a 2MB cap **and** an event-count cap. A concrete type dedicated to StoredOutput
///   (a generic `Ring<T>` is excessive — no other storage target).
///
/// ★Why the event-count cap (S12 consult)★: with only a byte cap, runaway 1-byte chunks balloon the event count into the millions and a
///   new subscriber's replay instantly fills the link's bounded outgoing queue, creating a permanent loop where every reconnect is closed again.
///   If either is exceeded, evict from the front.
pub struct Ring {
    items: VecDeque<StoredOutput>,
    /// The terminal's sizes, `from_seq` ascending: the one in force at the oldest item, then every later one — so never more entries than
    ///   items, plus one. Empty for an agent without a terminal.
    // ADR-0567
    sizes: VecDeque<PtySizeFrom>,
    /// What the dropped console bytes left behind of bracketed paste. Untouched for an agent without a terminal: only console bytes are read.
    // ADR-0584
    dropped_paste: BracketedPaste,
    total_bytes: usize,
    max_bytes: usize,
    max_events: usize,
}

/// The byte ceiling of the ring — the ring uses it in [`Ring::new`] below.
/// ★Change with the web★: `src/api/protocolClient.ts` `VIEW_BUFFER_MAX_*` are 2× the two ring ceilings and `HELD_MAX_*` stay below them.
pub(crate) const REPLAY_MAX_BYTES: usize = 2 * 1024 * 1024;

/// The count ceiling of the ring — the reason is the same as [`REPLAY_MAX_BYTES`].
///   Same web coupling as [`REPLAY_MAX_BYTES`] (`protocolClient.ts` `VIEW_BUFFER_MAX_FRAMES` · `HELD_MAX_FRAMES`).
pub(crate) const REPLAY_MAX_EVENTS: usize = 4096;

impl Ring {
    pub fn new() -> Self {
        Self {
            items: VecDeque::new(),
            sizes: VecDeque::new(),
            dropped_paste: BracketedPaste::default(),
            total_bytes: 0,
            max_bytes: REPLAY_MAX_BYTES,
            // One replay must fit the daemon's outgoing queue of a link (`CONN_TX_CAP`) with room for control frames — a replay is
            //   queued at once and never waits.
            max_events: REPLAY_MAX_EVENTS,
        }
    }

    /// Append a StoredOutput at the back, and evict from the front when the dual cap (sum of cost_bytes OR count) is exceeded.
    /// total_bytes accumulates cost_bytes on each push and is subtracted on each evict, so it always matches the sum of items.
    pub fn push(&mut self, item: StoredOutput) {
        self.total_bytes += item.cost_bytes;
        self.items.push_back(item);
        // ★Keep-the-latest-one invariant (len() > 1 guard)★: if the just-pushed single event's cost_bytes alone exceeds max_bytes (2MB)
        //   (e.g. a large args_json/Structured.json), without the guard the eviction loop would pop even that latest event and a
        //   late-attaching subscriber **misses the latest seq entirely**. So only
        // older ones are evicted and the last is always kept. Trade-off: a single event over the budget lets memory exceed it by "the
        //   largest single event" (a temporary byte-cap violation); replay consistency (a late subscriber always sees the latest) > the
        //   strict byte cap.
        while self.items.len() > 1
            && (self.total_bytes > self.max_bytes || self.items.len() > self.max_events)
        {
            if let Some(oldest) = self.items.pop_front() {
                self.total_bytes -= oldest.cost_bytes;
                if let OutputEvent::TerminalBytes(data) = &*oldest.event {
                    self.dropped_paste.feed(data);
                }
            } else {
                break;
            }
        }
        if let Some(oldest) = self.items.front() {
            while self
                .sizes
                .get(1)
                .is_some_and(|next| next.from_seq <= oldest.seq)
            {
                self.sizes.pop_front();
            }
        }
    }

    /// `size.from_seq` = the next seq to issue. A size nothing was written at gives way, and one that changes nothing is not added.
    // ADR-0567
    fn record_size(&mut self, size: PtySizeFrom) {
        if self
            .sizes
            .back()
            .is_some_and(|last| last.from_seq == size.from_seq)
        {
            self.sizes.pop_back();
        }
        let unchanged = self
            .sizes
            .back()
            .is_some_and(|last| (last.cols, last.rows) == (size.cols, size.rows));
        if !unchanged {
            self.sizes.push_back(size);
        }
    }

    // ADR-0567
    fn sizes(&self) -> Vec<PtySizeFrom> {
        self.sizes.iter().copied().collect()
    }

    /// From the back, collect only `TerminalBytes` up to `max_bytes` and return them in **chronological** order.
    ///
    /// ★The cap is hard★: a chunk straddling the boundary is cut and only its **end part** kept (a whole chunk would stop the cap being a
    ///   cap). ★No clone★: only slices are collected and joined once at the end — the difference from [`OutputCore::snapshot`], which copies
    ///   every console chunk, is why this exists.
    // ADR-0172
    pub fn terminal_tail(&self, max_bytes: usize) -> Vec<u8> {
        let mut parts: Vec<&[u8]> = Vec::new();
        let mut total = 0usize;
        for item in self.items.iter().rev() {
            if total >= max_bytes {
                break;
            }
            if let OutputEvent::TerminalBytes(data) = &*item.event {
                let take = data.len().min(max_bytes - total);
                parts.push(&data[data.len() - take..]);
                total += take;
            }
        }
        parts.reverse();
        parts.concat()
    }

    /// The whole current buffer (seq ascending), sharing its events. The caller filters after_seq with partition_point.
    /// An owned list is needed so the caller (subscribe) can read it outside the lock (minimizing lock hold time).
    ///
    /// The oldest console bytes are a copy with the lead-in of `dropped_paste` in front, when there is one: same seq, no item more, and no
    ///   size changes with it (it prints nothing). `cost_bytes` stays that of the kept item.
    // ADR-0584
    pub fn snapshot(&self) -> Vec<StoredOutput> {
        let mut items: Vec<StoredOutput> = self.items.iter().cloned().collect();
        let mut lead_in = self.dropped_paste.lead_in();
        if !lead_in.is_empty() {
            let first = items.iter_mut().find_map(|item| match &*item.event {
                OutputEvent::TerminalBytes(data) => {
                    lead_in.extend_from_slice(data);
                    Some(item)
                }
                _ => None,
            });
            if let Some(item) = first {
                item.event = Arc::new(OutputEvent::TerminalBytes(lead_in));
            }
        }
        items
    }
}

impl Default for Ring {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ToolCategory;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Mutex;

    /// A mock OutputSink that collects received output in order as (seq, bytes, is_event).
    struct MockSink {
        id: SinkId,
        events: Mutex<Vec<(u64, Vec<u8>, bool)>>,
    }

    impl MockSink {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                id: uuid::Uuid::new_v4(),
                events: Mutex::new(Vec::new()),
            })
        }

        fn seqs(&self) -> Vec<u64> {
            self.events.lock().unwrap().iter().map(|e| e.0).collect()
        }

        fn len(&self) -> usize {
            self.events.lock().unwrap().len()
        }
    }

    impl OutputSink for MockSink {
        fn send(&self, frame: OutputFrame<'_>) -> Result<(), crate::types::SinkError> {
            let (bytes, is_event) = match frame.payload {
                OutputPayload::Bytes(b) => (b.to_vec(), false),
                OutputPayload::Event(e) => (format!("{e:?}").into_bytes(), true),
            };
            self.events
                .lock()
                .unwrap()
                .push((frame.seq, bytes, is_event));
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
    }

    struct MockStatusSink {
        statuses: Mutex<Vec<AgentStatus>>,
        turn_ends: Mutex<Vec<(AgentId, u32)>>,
    }

    impl MockStatusSink {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                statuses: Mutex::new(Vec::new()),
                turn_ends: Mutex::new(Vec::new()),
            })
        }

        fn statuses(&self) -> Vec<AgentStatus> {
            self.statuses.lock().unwrap().clone()
        }

        fn turn_ends(&self) -> Vec<(AgentId, u32)> {
            self.turn_ends.lock().unwrap().clone()
        }
    }

    impl StatusSink for MockStatusSink {
        fn status_changed(&self, _id: AgentId, status: AgentStatus, _epoch: u32) {
            self.statuses.lock().unwrap().push(status);
        }
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
        fn turn_ended(&self, id: AgentId, epoch: u32) {
            self.turn_ends.lock().unwrap().push((id, epoch));
        }
    }

    use crate::types::AgentInfo;

    fn new_core(status_sink: Arc<dyn StatusSink>) -> OutputCore {
        OutputCore::new(uuid::Uuid::new_v4(), 0, status_sink, TurnWiring::detached())
    }

    // ── ADR-0292: usage observation reaches the sink outside the containment marker ─────────────────────────

    #[test]
    fn report_usage_reaches_the_sink_outside_the_contain_mark() {
        use crate::usage::{UsageObservation, UsageSource, UsageVendorKey};
        use engram_dashboard_base::panic::{contain, is_contained};

        struct MarkAtUsage(Mutex<Vec<bool>>);
        impl StatusSink for MarkAtUsage {
            fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
            fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
            fn usage_observed(&self, _obs: UsageObservation) {
                self.0.lock().unwrap().push(is_contained());
            }
        }

        let sink = Arc::new(MarkAtUsage(Mutex::new(Vec::new())));
        let core = new_core(sink.clone());
        let observation = || UsageObservation {
            vendor: UsageVendorKey::new("test-vendor"),
            five_hour: None,
            weekly: None,
            model_scoped: None,
            plan: None,
            source: UsageSource::Passive,
            limits_unavailable: None,
        };

        let after = contain(std::panic::AssertUnwindSafe(|| {
            core.report_usage(vec![observation(), observation()]);
            is_contained()
        }))
        .expect("no panic");

        assert_eq!(*sink.0.lock().unwrap(), vec![false, false]);
        assert!(
            after,
            "after handing over the observation, the pump's marker did not come back"
        );
    }

    // ── ADR-0113: emit → turn observation table + turn end push ───────────────────────────────────

    /// A core with the table + the stand-in harness's classifier plugged in (same shape as the production spawn_session
    ///   wiring — taken through the same dispatch).
    fn core_with_turns(
        status_sink: Arc<dyn StatusSink>,
        epoch: u32,
    ) -> (OutputCore, Arc<TurnObservations>, AgentId) {
        use crate::profile::{AgentLaunch, AgentOutputFormat};
        let id = uuid::Uuid::new_v4();
        let turns = Arc::new(TurnObservations::new());
        let core = OutputCore::new(
            id,
            epoch,
            status_sink,
            TurnWiring::new(
                turns.clone(),
                crate::backend::turn_classifier(
                    crate::backend::stand_in::harness_for(&AgentLaunch::harness(
                        "claude",
                        AgentOutputFormat::StreamJson,
                        vec![],
                    ))
                    .expect("a stand-in launch"),
                ),
            ),
        );
        (core, turns, id)
    }

    fn delta() -> OutputEvent {
        OutputEvent::TextDelta {
            text: "x".into(),
            turn_id: None,
            message_id: None,
        }
    }

    fn message_done() -> OutputEvent {
        OutputEvent::MessageDone {
            turn_id: None,
            message_id: None,
        }
    }

    #[test]
    fn emit_records_turn_signals_into_the_shared_table() {
        let (core, turns, id) = core_with_turns(MockStatusSink::new(), 7);
        core.emit(delta());
        assert!(turns.is_in_turn(id, 7), "progress signal → in a turn");
        core.emit(message_done());
        assert!(!turns.is_in_turn(id, 7), "end signal → not in a turn");
    }

    #[test]
    fn observe_turn_signal_before_any_emit_takes_seq_zero() {
        let (core, turns, id) = core_with_turns(MockStatusSink::new(), 7);
        turns.register(id, 7);
        core.observe_turn_signal(DoorSignal::Progress);
        assert!(turns.is_in_turn(id, 7), "a fresh entry accepts seq 0");
        core.observe_turn_signal(DoorSignal::Ended(TurnEndKind::Clean));
        assert!(!turns.is_in_turn(id, 7));
        // The first emit is issued seq 0: had the door taken a larger seq, this progress would be dropped as older.
        core.emit(delta());
        assert!(turns.is_in_turn(id, 7), "the first emit's seq 0 is newest");
    }

    #[test]
    fn observe_turn_signal_takes_the_last_issued_seq_without_issuing_one() {
        let (core, turns, id) = core_with_turns(MockStatusSink::new(), 7);
        let sink = MockSink::new();
        core.subscribe(sink.clone());
        core.emit(delta());
        core.emit(delta());
        core.observe_turn_signal(DoorSignal::Ended(TurnEndKind::Clean));
        assert!(
            !turns.is_in_turn(id, 7),
            "an end at the last issued seq (1) folds the progress at seq 1"
        );
        // Taken at seq 1, the door's end lets another signal at seq 1 through; at the next seq (2) it would drop it as older.
        turns.observe(id, 7, 1, TurnSignal::Progress);
        assert!(turns.is_in_turn(id, 7), "the door took seq 1, not 2");
        turns.observe(id, 7, 1, TurnSignal::Ended(TurnEndKind::Clean));
        core.emit(delta());
        assert_eq!(sink.seqs(), vec![0, 1, 2], "the door issued no seq");
        assert!(turns.is_in_turn(id, 7), "a later observed event wins");
    }

    #[test]
    fn observe_turn_signal_rings_the_doorbell_on_an_end_only() {
        let status = MockStatusSink::new();
        let (core, _turns, id) = core_with_turns(status.clone(), 7);
        core.observe_turn_signal(DoorSignal::Progress);
        assert!(status.turn_ends().is_empty());
        core.observe_turn_signal(DoorSignal::Ended(TurnEndKind::Other));
        assert_eq!(status.turn_ends(), vec![(id, 7)]);
    }

    #[test]
    fn observe_turn_signal_puts_nothing_in_the_ring() {
        let (core, _turns, _id) = core_with_turns(MockStatusSink::new(), 7);
        let sink = MockSink::new();
        core.subscribe(sink.clone());
        core.observe_turn_signal(DoorSignal::Progress);
        core.observe_turn_signal(DoorSignal::Ended(TurnEndKind::Clean));
        assert_eq!(sink.len(), 0);
        assert!(core.snapshot().is_empty());
    }

    #[test]
    fn observe_turn_signal_writes_and_rings_nothing_after_finish() {
        let status = MockStatusSink::new();
        let (core, turns, id) = core_with_turns(status.clone(), 7);
        turns.register(id, 7);
        core.finish(TerminalReason::Exited { code: Some(0) });
        core.observe_turn_signal(DoorSignal::Progress);
        core.observe_turn_signal(DoorSignal::Ended(TurnEndKind::Clean));
        assert_eq!(turns.get(id, 7), None, "no entry comes back after finish");
        assert!(status.turn_ends().is_empty());
    }

    /// A sink that reads the table at the doorbell moment — an observation window on the order 「table update → notification」.
    struct HaltAtDoorbell {
        turns: Arc<TurnObservations>,
        seen: Mutex<Vec<bool>>,
    }
    impl StatusSink for HaltAtDoorbell {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
        fn turn_ended(&self, id: AgentId, epoch: u32) {
            let halted = self.turns.get(id, epoch).expect("observed").last_end_failed;
            self.seen.lock().unwrap().push(halted);
        }
    }

    /// A sink that notes what the table says of the start at each ring.
    struct StartAtDoorbell {
        turns: Arc<TurnObservations>,
        rings: Mutex<Vec<(AgentId, u32, bool)>>,
    }
    impl StatusSink for StartAtDoorbell {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
        fn input_ready(&self, id: AgentId, epoch: u32) {
            let starting = self.turns.get(id, epoch).expect("an entry").starting;
            self.rings.lock().unwrap().push((id, epoch, starting));
        }
    }

    /// The cores of `epochs`, all of one agent, over one table and one sink; nothing is registered.
    fn starting_cores<const N: usize>(
        epochs: [u32; N],
    ) -> (
        AgentId,
        Arc<TurnObservations>,
        Arc<StartAtDoorbell>,
        [OutputCore; N],
    ) {
        let id = uuid::Uuid::new_v4();
        let turns = Arc::new(TurnObservations::new());
        let sink = Arc::new(StartAtDoorbell {
            turns: turns.clone(),
            rings: Mutex::default(),
        });
        let cores = epochs.map(|epoch| {
            OutputCore::new(
                id,
                epoch,
                sink.clone(),
                TurnWiring::new(turns.clone(), crate::backend::no_turn_signals),
            )
        });
        (id, turns, sink, cores)
    }

    // ADR-0590
    #[test]
    fn the_input_ready_doorbell_rings_once_and_after_the_table_says_so() {
        let (id, turns, sink, [core]) = starting_cores([2]);
        turns.register(id, 2);
        core.input_ready();
        assert!(sink.rings.lock().unwrap().is_empty(), "it did not start");
        turns.begin_starting(id, 2);
        core.input_ready();
        core.input_ready();
        assert_eq!(*sink.rings.lock().unwrap(), [(id, 2, false)]);
    }

    // ADR-0590
    #[test]
    fn a_ready_sign_after_the_end_or_of_an_old_incarnation_does_nothing() {
        let (id, turns, sink, [old, new]) = starting_cores([5, 3]);
        turns.register(id, 5);
        turns.begin_starting(id, 5);
        old.finish(TerminalReason::Exited { code: Some(0) });
        old.input_ready();
        assert_eq!(turns.get(id, 5), None, "no entry comes back after finish");

        turns.register(id, 3);
        turns.begin_starting(id, 3);
        old.input_ready();
        assert!(turns.get(id, 3).expect("the new entry").starting);
        assert!(sink.rings.lock().unwrap().is_empty());
        new.input_ready();
        assert_eq!(*sink.rings.lock().unwrap(), [(id, 3, false)]);
    }

    /// A classifier that carries an error end — the production classifier does not yet emit an error end, so the test builds it directly.
    fn classify_outcome(event: &OutputEvent) -> Option<TurnSignal> {
        use crate::turn::TurnEndKind;
        use crate::types::TurnOutcome;
        match event {
            OutputEvent::TurnEnd { outcome, .. } => Some(TurnSignal::Ended(match outcome {
                TurnOutcome::Completed => TurnEndKind::Clean,
                TurnOutcome::Failed { .. } => TurnEndKind::Failed,
                _ => TurnEndKind::Other,
            })),
            _ => None,
        }
    }

    // ADR-0231
    #[test]
    fn the_turn_end_doorbell_rings_after_the_halt_is_written() {
        use crate::types::TurnOutcome;
        let id = uuid::Uuid::new_v4();
        let turns = Arc::new(TurnObservations::new());
        turns.register(id, 2);
        let sink = Arc::new(HaltAtDoorbell {
            turns: turns.clone(),
            seen: Mutex::new(Vec::new()),
        });
        let core = OutputCore::new(
            id,
            2,
            sink.clone(),
            TurnWiring::new(turns.clone(), classify_outcome),
        );
        core.emit(OutputEvent::TurnEnd {
            turn_id: None,
            outcome: TurnOutcome::Failed { detail: None },
        });
        core.emit(OutputEvent::TurnEnd {
            turn_id: None,
            outcome: TurnOutcome::Completed,
        });
        assert_eq!(
            *sink.seen.lock().unwrap(),
            vec![true, false],
            "the side that got the doorbell asks about busy right away — by then the table must already show the stop or its release"
        );
    }

    type Park = (std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
    /// A spot that holds that thread at the moment it classifies an error line — a gap where seq is issued and the table is not yet
    ///   written (test only).
    static PARK_ERROR: Mutex<Option<Park>> = Mutex::new(None);

    /// Error line = `Failed` (caught) · a structured line = progress · turn end = clean end.
    fn classify_parking_error(event: &OutputEvent) -> Option<TurnSignal> {
        use crate::turn::TurnEndKind;
        match event {
            OutputEvent::Error(_) => {
                let parked = PARK_ERROR.lock().unwrap().take();
                if let Some((entered, release)) = parked {
                    entered.send(()).expect("entered");
                    release
                        .recv_timeout(Duration::from_secs(5))
                        .expect("release");
                }
                Some(TurnSignal::Failed)
            }
            OutputEvent::Structured { .. } => Some(TurnSignal::Progress),
            OutputEvent::MessageDone { .. } => Some(TurnSignal::Ended(TurnEndKind::Clean)),
            _ => None,
        }
    }

    /// ★Cursor regression of the stuck field (real emit path)★: the injection thread's progress (N+1) is written first, before the pump's
    ///   error line (seq N) reaches the table — filtering by the progress cursor drops that error and the turn end (N+2) folds cleanly.
    // ADR-0231
    #[test]
    fn an_error_written_behind_a_newer_progress_still_halts_at_the_turn_end() {
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        *PARK_ERROR.lock().unwrap() = Some((entered_tx, release_rx));
        let id = uuid::Uuid::new_v4();
        let turns = Arc::new(TurnObservations::new());
        turns.register(id, 4);
        let core = Arc::new(OutputCore::new(
            id,
            4,
            MockStatusSink::new(),
            TurnWiring::new(turns.clone(), classify_parking_error),
        ));

        // The output pump — a turn end line after the error line (caught in classification).
        let pump = {
            let core = core.clone();
            std::thread::spawn(move || {
                core.emit(OutputEvent::Error("boom".into()));
                core.emit(message_done());
            })
        };
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("the seq of the error line was held after being issued");
        // A second emitting thread's progress line.
        core.emit(OutputEvent::Structured {
            kind: "user".into(),
            json: "{}".into(),
        });
        release_tx.send(()).expect("release");
        pump.join().expect("pump");

        let order: Vec<&str> = core
            .replay
            .lock()
            .unwrap()
            .snapshot()
            .iter()
            .map(|s| match &*s.event {
                OutputEvent::Error(_) => "Error",
                OutputEvent::Structured { .. } => "Structured",
                OutputEvent::MessageDone { .. } => "MessageDone",
                _ => "other",
            })
            .collect();
        assert_eq!(
            order,
            ["Error", "Structured", "MessageDone"],
            "ring order premise"
        );
        let o = turns.get(id, 4).expect("observed");
        assert!(
            o.last_end_failed,
            "a turn that ended with an error in ring order folded cleanly — the error was discarded, pushed back by progress at a later seq"
        );
        assert!(!o.in_turn, "the turn end is the newest signal");
    }

    /// ★A door that writes no progress signal★ — the same event goes to screen (fanout) · replay as is but nothing is left in the fact
    ///   layer; if this breaks an unattributed line turns on the in-turn indicator and its end is blocked by the attribution gate,
    ///   blocking mail until the 30-minute fail-open valve (the mechanism ADR-0127 closed).
    #[test]
    fn the_unobserved_door_fans_out_and_replays_but_writes_no_turn_fact() {
        let (core, turns, id) = core_with_turns(MockStatusSink::new(), 3);
        let sink = MockSink::new();
        core.subscribe(sink.clone());

        core.emit_batch_without_turn_observation(vec![delta()]);
        assert_eq!(
            turns.get(id, 3),
            None,
            "an unattributed line turned on the fact layer"
        );
        assert_eq!(sink.len(), 1, "it must still go out to the screen");
        assert_eq!(
            core.replay
                .lock()
                .expect("replay poisoned")
                .snapshot()
                .len(),
            1,
            "it must remain in replay too"
        );

        // The same core's normal door still writes — the doors were split, the table was not turned off.
        core.emit(delta());
        assert!(turns.is_in_turn(id, 3));
    }

    #[test]
    fn emit_of_non_turn_events_leaves_the_table_untouched() {
        let (core, turns, id) = core_with_turns(MockStatusSink::new(), 0);
        core.emit(OutputEvent::TerminalBytes(b"raw".to_vec()));
        core.emit(OutputEvent::Usage {
            input_tokens: 1,
            output_tokens: 2,
            turn_id: None,
        });
        core.emit(OutputEvent::Error("stream hiccup".into()));
        assert_eq!(
            turns.get(id, 0),
            None,
            "no entry is created unless it is a turn signal"
        );
    }

    #[test]
    fn every_message_done_pushes_a_turn_end_notification() {
        let sink = MockStatusSink::new();
        let (core, _turns, id) = core_with_turns(sink.clone(), 2);
        core.emit(delta());
        core.emit(message_done());
        core.emit(message_done());
        assert_eq!(sink.turn_ends(), vec![(id, 2), (id, 2)]);
    }

    #[test]
    fn progress_events_do_not_push_turn_end() {
        let sink = MockStatusSink::new();
        let (core, _turns, _id) = core_with_turns(sink.clone(), 0);
        core.emit(delta());
        core.emit(OutputEvent::Structured {
            kind: "user".into(),
            json: "{}".into(),
        });
        assert!(sink.turn_ends().is_empty());
    }

    #[test]
    fn a_late_echo_after_finish_cannot_resurrect_the_entry() {
        let (core, turns, id) = core_with_turns(MockStatusSink::new(), 0);
        core.emit(delta());
        assert!(turns.is_in_turn(id, 0), "premise: observed as in a turn");

        core.finish(TerminalReason::Exited { code: Some(0) });
        assert_eq!(turns.get(id, 0), None, "finish collects its own entry");

        // The injection thread that was blocked now emits the echo (same epoch).
        core.emit(OutputEvent::Structured {
            kind: "user".into(),
            json: "{}".into(),
        });
        assert_eq!(
            turns.get(id, 0),
            None,
            "an exited incarnation cannot revive its entry"
        );
        assert!(turns.in_turn_snapshot().is_empty());
    }

    #[test]
    fn a_dead_incarnations_late_echo_cannot_delete_the_live_ones_observation() {
        use crate::profile::{AgentLaunch, AgentOutputFormat};
        let id = uuid::Uuid::new_v4();
        let turns = Arc::new(TurnObservations::new());
        let classify = crate::backend::turn_classifier(
            crate::backend::stand_in::harness_for(&AgentLaunch::harness(
                "claude",
                AgentOutputFormat::StreamJson,
                vec![],
            ))
            .expect("a stand-in launch"),
        );
        let wiring = |t: &Arc<TurnObservations>| TurnWiring::new(t.clone(), classify);

        // The earlier incarnation (epoch 0) — runs for a while and then terminates.
        let dead = OutputCore::new(id, 0, MockStatusSink::new(), wiring(&turns));
        for _ in 0..5 {
            dead.emit(delta());
        }
        dead.finish(TerminalReason::Killed);
        assert_eq!(
            turns.get(id, 0),
            None,
            "the exit collects its own entry (premise)"
        );

        // The new incarnation (epoch 1) — same AgentId, a new core, so seq counts from 0 again.
        let live = OutputCore::new(id, 1, MockStatusSink::new(), wiring(&turns));
        live.emit(delta());
        assert!(
            turns.is_in_turn(id, 1),
            "the live incarnation is observed as in a turn (premise)"
        );

        // The dead incarnation's injection thread wakes up only now and emits an echo — its seq is **larger** than the live incarnation's.
        dead.emit(OutputEvent::Structured {
            kind: "user".into(),
            json: "{}".into(),
        });
        assert!(
            turns.is_in_turn(id, 1),
            "a dead incarnation's late emit must not overwrite or erase the live incarnation's observation"
        );
        assert_eq!(
            turns.get(id, 0),
            None,
            "the dead incarnation's entry is not revived either"
        );
    }

    #[test]
    fn a_backend_without_a_turn_mapping_never_records_a_signal() {
        use crate::profile::AgentLaunch;
        let id = uuid::Uuid::new_v4();
        let turns = Arc::new(TurnObservations::new());
        let core = OutputCore::new(
            id,
            0,
            MockStatusSink::new(),
            TurnWiring::new(
                turns.clone(),
                crate::backend::turn_classifier(
                    crate::backend::native::native_harness(&AgentLaunch::Program {
                        program: "cmd.exe".into(),
                        args: vec![],
                    })
                    .expect("a native launch"),
                ),
            ),
        );
        core.emit(delta());
        core.emit(OutputEvent::Structured {
            kind: "session_meta".into(),
            json: "{}".into(),
        });
        core.emit(message_done());
        assert_eq!(
            turns.get(id, 0),
            None,
            "if the classifier is silent there is no observation either"
        );
    }

    #[test]
    fn an_unwired_core_records_nothing_at_all() {
        let sink = MockStatusSink::new();
        let core = new_core(sink.clone());
        core.emit(delta());
        core.emit(message_done());
        assert!(
            sink.turn_ends().is_empty(),
            "without wiring there is no notification either"
        );
    }

    /// The chunk door's basic contract — it enters the ring, goes out **in order** to attached subscribers, and seq continues.
    #[test]
    fn a_batch_lands_in_the_ring_and_fans_out_in_order() {
        let core = new_core(MockStatusSink::new());
        let sink = MockSink::new();
        core.subscribe(sink.clone());

        core.emit_batch_without_turn_observation(vec![
            OutputEvent::TerminalBytes(b"one".to_vec()),
            OutputEvent::TerminalBytes(b"two".to_vec()),
            OutputEvent::TerminalBytes(b"three".to_vec()),
        ]);

        assert_eq!(sink.seqs(), vec![0, 1, 2]);
        // A late-attaching subscriber also receives the same set from the ring.
        let late = MockSink::new();
        core.subscribe(late.clone());
        assert_eq!(late.seqs(), vec![0, 1, 2]);
    }

    /// An empty chunk uses no seq — otherwise every session with nothing to restore would shift the numbering by one.
    #[test]
    fn an_empty_batch_consumes_no_seq() {
        let core = new_core(MockStatusSink::new());
        core.emit_batch_without_turn_observation(Vec::new());
        let sink = MockSink::new();
        core.subscribe(sink.clone());
        core.emit(OutputEvent::TerminalBytes(b"first".to_vec()));
        assert_eq!(sink.seqs(), vec![0]);
    }

    /// The chunk door **writes no observation** — if a past record made the new incarnation 「in a turn」, the end of that turn would
    /// never come (ADR-0113/0127).
    #[test]
    fn a_batch_never_bootstraps_turn_observation() {
        let sink = MockStatusSink::new();
        let (core, turns, id) = core_with_turns(sink.clone(), 0);
        core.emit_batch_without_turn_observation(vec![delta(), message_done(), delta()]);
        assert_eq!(
            turns.get(id, 0),
            None,
            "the chunk door recorded an observation"
        );
        assert!(
            sink.turn_ends().is_empty(),
            "the chunk door emitted a notification"
        );
    }

    /// ★★No other emit can slip **into** the chunk★★ — this is the reason this door exists (ADR-0203).
    /// An implementation called singly would let a competing thread take a middle seq and split the restored conversation.
    #[test]
    fn nothing_can_interleave_inside_a_batch() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let core = Arc::new(new_core(MockStatusSink::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let racer = {
            let core = core.clone();
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    core.emit(OutputEvent::TerminalBytes(b"live".to_vec()));
                }
            })
        };

        let batch: Vec<OutputEvent> = (0..200)
            .map(|i| OutputEvent::Structured {
                kind: "history".to_string(),
                json: format!("{i}"),
            })
            .collect();
        core.emit_batch_without_turn_observation(batch);
        stop.store(true, Ordering::Relaxed);
        racer.join().unwrap();

        // Pull the seqs of the chunk items from the ring and check they are **contiguous**.
        let stored = core.replay.lock().unwrap().snapshot();
        let seqs: Vec<u64> = stored
            .iter()
            .filter(
                |c| matches!(&*c.event, OutputEvent::Structured { kind, .. } if kind == "history"),
            )
            .map(|c| c.seq)
            .collect();
        assert_eq!(seqs.len(), 200, "the chunk was cut in the ring");
        for pair in seqs.windows(2) {
            assert_eq!(
                pair[1],
                pair[0] + 1,
                "another line cut into the middle of the chunk: {seqs:?}"
            );
        }
    }

    #[test]
    fn emit_increments_seq_and_fans_out() {
        let core = new_core(MockStatusSink::new());
        let sink = MockSink::new();
        core.subscribe(sink.clone());

        core.emit(OutputEvent::TerminalBytes(b"hello".to_vec()));
        core.emit(OutputEvent::TerminalBytes(b"world".to_vec()));

        assert_eq!(sink.seqs(), vec![0, 1]);
        assert_eq!(sink.len(), 2);
        {
            let ev = sink.events.lock().unwrap();
            assert_eq!(ev[0].1, b"hello");
            assert_eq!(ev[1].1, b"world");
            assert!(!ev[0].2, "TerminalBytes must come as OutputPayload::Bytes");
            assert!(!ev[1].2);
        }
        let snap = core.snapshot();
        assert_eq!(snap.len(), 2);
        assert_eq!(snap[0].seq, 0);
        assert_eq!(snap[1].seq, 1);
        assert_eq!(snap[0].data, b"hello");
        assert_eq!(snap[1].data, b"world");
    }

    #[test]
    fn emit_structured_event_fans_out_as_event_and_replays() {
        let core = new_core(MockStatusSink::new());

        let live = MockSink::new();
        core.subscribe(live.clone());
        core.emit(OutputEvent::TextDelta {
            text: "hi".into(),
            turn_id: None,
            message_id: None,
        });
        core.emit(OutputEvent::TerminalBytes(b"raw".to_vec()));

        {
            let ev = live.events.lock().unwrap();
            assert_eq!(ev.len(), 2);
            assert!(
                ev[0].2,
                "a structured event must fan out as OutputPayload::Event"
            );
            assert!(
                String::from_utf8_lossy(&ev[0].1).contains("TextDelta"),
                "the Event payload must carry that event"
            );
            assert!(!ev[1].2, "TerminalBytes fans out as Bytes");
            assert_eq!(ev[1].1, b"raw");
        }

        let late = MockSink::new();
        core.subscribe(late.clone());
        {
            let ev = late.events.lock().unwrap();
            assert_eq!(ev.len(), 2);
            assert_eq!(ev[0].0, 0);
            assert!(
                ev[0].2,
                "a replayed structured event is also an Event payload"
            );
            assert_eq!(ev[1].0, 1);
            assert!(!ev[1].2);
            assert_eq!(ev[1].1, b"raw");
        }
    }

    #[test]
    fn subscribe_replays_then_lives_without_seq_gap() {
        let core = new_core(MockStatusSink::new());

        // Emit 2 events before subscribing → they accumulate only in replay.
        core.emit(OutputEvent::TerminalBytes(b"a".to_vec()));
        core.emit(OutputEvent::TerminalBytes(b"b".to_vec()));

        let sink = MockSink::new();
        core.subscribe(sink.clone());
        assert_eq!(sink.seqs(), vec![0, 1]);

        core.emit(OutputEvent::TerminalBytes(b"c".to_vec()));
        assert_eq!(sink.seqs(), vec![0, 1, 2]);
    }

    // ── S15 B4 Ring unit tests (isolation) ──────────────────────────────────────────────

    fn stored(seq: u64, event: OutputEvent) -> StoredOutput {
        let cost_bytes = estimate_cost_bytes(&event);
        StoredOutput {
            seq,
            event: Arc::new(event),
            cost_bytes,
        }
    }

    // ── ADR-0567: the sizes beside the items ────────────────────────────────────────

    fn size(from_seq: u64, cols: u16, rows: u16) -> PtySizeFrom {
        PtySizeFrom {
            from_seq,
            cols,
            rows,
        }
    }

    #[test]
    fn a_size_stands_at_the_next_seq_and_one_that_changes_nothing_is_not_kept() {
        let core = new_core(MockStatusSink::new());
        let sizes = || core.replay.lock().unwrap().sizes();
        let print = || core.emit(OutputEvent::TerminalBytes(b"x".to_vec()));
        assert_eq!(sizes(), [], "an agent whose session notes no size");

        core.record_pty_size(80, 24);
        assert_eq!(sizes(), [size(0, 80, 24)]);
        core.record_pty_size(100, 30);
        assert_eq!(
            sizes(),
            [size(0, 100, 30)],
            "nothing was written at the first one"
        );
        print();
        print();
        core.record_pty_size(100, 30);
        assert_eq!(sizes(), [size(0, 100, 30)], "the size it has");
        core.record_pty_size(100, 40);
        core.record_pty_size(100, 50);
        assert_eq!(sizes(), [size(0, 100, 30), size(2, 100, 50)]);
        core.record_pty_size(100, 30);
        assert_eq!(
            sizes(),
            [size(0, 100, 30)],
            "back to the one before with nothing in between"
        );
    }

    #[test]
    fn eviction_keeps_the_size_in_force_at_the_oldest_item() {
        let mut ring = Ring::new();
        ring.max_events = 3;
        let mut print = {
            let mut seq = 0;
            move |ring: &mut Ring| {
                ring.push(stored(seq, OutputEvent::TerminalBytes(b"x".to_vec())));
                seq += 1;
            }
        };
        ring.record_size(size(0, 80, 24));
        for _ in 0..4 {
            print(&mut ring);
        }
        assert_eq!(ring.sizes(), [size(0, 80, 24)], "the only one stays");
        ring.record_size(size(4, 100, 30));
        ring.record_size(size(4, 100, 31));
        print(&mut ring);
        print(&mut ring);
        // The items are 3, 4 and 5: number 3 was written at the first size.
        assert_eq!(ring.sizes(), [size(0, 80, 24), size(4, 100, 31)]);
        print(&mut ring);
        assert_eq!(ring.sizes(), [size(4, 100, 31)]);
        print(&mut ring);
        assert_eq!(ring.sizes(), [size(4, 100, 31)]);

        for rows in 0..50 {
            ring.record_size(size(8 + u64::from(rows), 100, 40 + rows));
            print(&mut ring);
            assert!(ring.sizes().len() <= ring.items.len() + 1);
        }
    }

    #[test]
    fn a_subscriber_gets_the_size_in_force_at_its_replay_and_every_later_one() {
        let core = new_core(MockStatusSink::new());
        let print = || core.emit(OutputEvent::TerminalBytes(b"x".to_vec()));
        core.record_pty_size(80, 24);
        print();
        print();
        core.record_pty_size(100, 30);
        print();
        print();
        core.record_pty_size(100, 40);
        let sizes = |after_seq| {
            let mut at_ready = Vec::new();
            let outcome = core.subscribe_from(MockSink::new(), after_seq, true, |ready| {
                at_ready = ready.pty_sizes.clone()
            });
            assert_eq!(at_ready, outcome.pty_sizes);
            outcome.pty_sizes
        };
        let (first, second, last) = (size(0, 80, 24), size(2, 100, 30), size(4, 100, 40));
        assert_eq!(sizes(None), [first, second, last]);
        assert_eq!(sizes(Some(0)), [first, second, last], "from 1 on");
        assert_eq!(sizes(Some(1)), [second, last], "from 2 on");
        assert_eq!(sizes(Some(2)), [second, last], "from 3 on");
        assert_eq!(sizes(Some(3)), [last], "nothing to replay");
    }

    // ── ADR-0584: bracketed paste past what the ring drops ──────────────────────────

    const PASTE_ON: &[u8] = b"\x1b[?2004h";
    const PASTE_OFF: &[u8] = b"\x1b[?2004l";

    /// The replay of a viewer that attaches now: seq and bytes.
    fn replayed(core: &OutputCore, after_seq: Option<u64>) -> Vec<(u64, Vec<u8>)> {
        let sink = MockSink::new();
        core.subscribe_from(sink.clone(), after_seq, true, |_| {});
        let frames = sink.events.lock().unwrap();
        frames.iter().map(|e| (e.0, e.1.clone())).collect()
    }

    fn print_until_dropped(core: &OutputCore) {
        for _ in 0..REPLAY_MAX_EVENTS {
            core.emit(OutputEvent::TerminalBytes(b"x".to_vec()));
        }
    }

    #[test]
    fn a_viewer_attached_after_the_switch_was_dropped_still_learns_the_mode() {
        let switched_twice: Vec<&[u8]> = vec![PASTE_ON, PASTE_OFF, PASTE_ON];
        let cut: Vec<&[u8]> = vec![b"$ \x1b[?20", b"04h"];
        for (written, lead_in) in [
            (vec![PASTE_ON], PASTE_ON),
            (vec![PASTE_ON, PASTE_OFF], PASTE_OFF),
            (switched_twice, PASTE_ON),
            (cut, PASTE_ON),
            (vec![b"\x1b[?1049;2004h"], PASTE_ON),
            (vec![PASTE_ON, b"\x1bc"], PASTE_OFF),
            (vec![PASTE_ON, b"\x1b[!p"], PASTE_OFF),
            (vec![b"no switch"], b""),
        ] {
            let core = new_core(MockStatusSink::new());
            core.record_pty_size(80, 24);
            for bytes in &written {
                core.emit(OutputEvent::TerminalBytes(bytes.to_vec()));
            }
            print_until_dropped(&core);
            let frames = replayed(&core, None);
            assert_eq!(frames.len(), REPLAY_MAX_EVENTS, "no frame more");
            assert_eq!(
                frames[0],
                (written.len() as u64, [lead_in, b"x"].concat()),
                "in front of the oldest frame, under its own seq"
            );
            assert!(frames[1..].iter().all(|(_, bytes)| bytes == b"x"));
        }
    }

    #[test]
    fn a_switch_the_cut_went_through_is_whole_for_a_new_viewer() {
        let mut ring = Ring::new();
        ring.max_events = 1;
        ring.push(stored(
            0,
            OutputEvent::TerminalBytes(b"$ \x1b[?20".to_vec()),
        ));
        ring.push(stored(1, OutputEvent::TerminalBytes(b"04h".to_vec())));
        assert!(
            matches!(&*ring.snapshot()[0].event, OutputEvent::TerminalBytes(v) if v == PASTE_ON)
        );
        assert_eq!(ring.total_bytes, 3, "the budget counts what is kept");
    }

    #[test]
    fn a_viewer_that_goes_on_gets_no_lead_in_and_one_with_nothing_dropped_gets_the_bytes_as_they_are(
    ) {
        let core = new_core(MockStatusSink::new());
        core.emit(OutputEvent::TerminalBytes(PASTE_ON.to_vec()));
        assert_eq!(replayed(&core, None), [(0, PASTE_ON.to_vec())]);
        print_until_dropped(&core);
        assert_eq!(replayed(&core, Some(1))[0], (2, b"x".to_vec()));
    }

    #[test]
    fn the_lead_in_stands_before_console_bytes_and_never_changes_another_event() {
        let mut ring = Ring::new();
        ring.max_events = 2;
        ring.push(stored(0, OutputEvent::TerminalBytes(PASTE_ON.to_vec())));
        ring.push(stored(1, OutputEvent::Error("boom".into())));
        ring.push(stored(2, OutputEvent::TerminalBytes(b"x".to_vec())));
        let kept = ring.snapshot();
        assert!(matches!(&*kept[0].event, OutputEvent::Error(e) if e == "boom"));
        assert!(
            matches!(&*kept[1].event, OutputEvent::TerminalBytes(v) if *v == [PASTE_ON, b"x"].concat())
        );
        ring.push(stored(3, OutputEvent::Error("boom".into())));
        ring.push(stored(4, OutputEvent::Error("boom".into())));
        assert_eq!(
            ring.snapshot().len(),
            2,
            "no console bytes left to stand before"
        );
    }

    // ── ADR-0172: the tail that failure classification reads (is the cap hard · is it console bytes only) ────────────────

    #[test]
    fn terminal_tail_returns_the_last_console_bytes_in_order() {
        let mut ring = Ring::new();
        ring.push(stored(0, OutputEvent::TerminalBytes(b"first ".to_vec())));
        ring.push(stored(1, OutputEvent::TerminalBytes(b"second".to_vec())));
        assert_eq!(ring.terminal_tail(64), b"first second".to_vec());
    }

    #[test]
    fn terminal_tail_is_a_hard_bound_even_when_one_chunk_exceeds_it() {
        // ★If a chunk is kept whole, the cap is not a cap★ — a chunk straddling the boundary must be cut at its end part only.
        let mut ring = Ring::new();
        ring.push(stored(
            0,
            OutputEvent::TerminalBytes(b"xxxxxxxxxx".to_vec()),
        ));
        let tail = ring.terminal_tail(4);
        assert_eq!(tail.len(), 4);
        assert_eq!(tail, b"xxxx".to_vec());

        let mut ring = Ring::new();
        ring.push(stored(0, OutputEvent::TerminalBytes(b"OLD".to_vec())));
        ring.push(stored(
            1,
            OutputEvent::TerminalBytes(b"0123456789".to_vec()),
        ));
        assert_eq!(
            ring.terminal_tail(4),
            b"6789".to_vec(),
            "it fills from the back, so what remains is the most recent bytes"
        );
    }

    #[test]
    fn terminal_tail_skips_structured_events_and_can_be_empty() {
        // The ring of a structured (NDJSON) session has no console bytes at all — an empty value is the normal result.
        let mut ring = Ring::new();
        ring.push(stored(0, OutputEvent::Error("boom".into())));
        ring.push(stored(
            1,
            OutputEvent::TextDelta {
                text: "hi".into(),
                turn_id: None,
                message_id: None,
            },
        ));
        assert!(ring.terminal_tail(64).is_empty());

        ring.push(stored(2, OutputEvent::TerminalBytes(b"raw".to_vec())));
        assert_eq!(
            ring.terminal_tail(64),
            b"raw".to_vec(),
            "structured events in between are skipped and only console bytes are joined"
        );
    }

    #[test]
    fn ring_push_snapshot_preserves_order_and_seq() {
        let mut ring = Ring::new();
        ring.push(stored(0, OutputEvent::TerminalBytes(b"a".to_vec())));
        ring.push(stored(1, OutputEvent::TerminalBytes(b"bb".to_vec())));
        ring.push(stored(2, OutputEvent::Error("boom".into())));

        let snap = ring.snapshot();
        assert_eq!(
            snap.iter().map(|s| s.seq).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert!(matches!(&*snap[0].event, OutputEvent::TerminalBytes(v) if v == b"a"));
        assert!(matches!(&*snap[2].event, OutputEvent::Error(s) if s == "boom"));
    }

    #[test]
    fn ring_evicts_on_byte_budget_independent_of_count() {
        let mut ring = Ring::new();
        // 3 events of ~1MB args_json each → cost sum ~3MB > 2MB → the oldest is evicted.
        let big = "x".repeat(1024 * 1024);
        ring.push(stored(
            0,
            OutputEvent::ToolCall {
                name: "t".into(),
                args_json: big.clone(),
                id: None,
                turn_id: None,
                message_id: None,
                category: ToolCategory::Other,
            },
        ));
        ring.push(stored(
            1,
            OutputEvent::ToolCall {
                name: "t".into(),
                args_json: big.clone(),
                id: None,
                turn_id: None,
                message_id: None,
                category: ToolCategory::Other,
            },
        ));
        ring.push(stored(
            2,
            OutputEvent::ToolCall {
                name: "t".into(),
                args_json: big.clone(),
                id: None,
                turn_id: None,
                message_id: None,
                category: ToolCategory::Other,
            },
        ));
        let snap = ring.snapshot();
        assert!(
            snap.len() < 3,
            "when the sum of cost_bytes exceeds 2MB, it must be evicted regardless of the count cap (len={})",
            snap.len()
        );
        assert_eq!(snap.last().unwrap().seq, 2);
    }

    #[test]
    fn ring_evicts_on_event_count_cap() {
        // 5000 small events → far below the byte budget but capped by the count cap (4096).
        let mut ring = Ring::new();
        for seq in 0..5000u64 {
            ring.push(stored(seq, OutputEvent::TerminalBytes(vec![b'x'])));
        }
        let snap = ring.snapshot();
        assert_eq!(snap.len(), 4096);
        // Evict from the oldest → the first remaining seq = 5000-4096 = 904.
        assert_eq!(snap.first().unwrap().seq, 904);
        assert_eq!(snap.last().unwrap().seq, 4999);
    }

    #[test]
    fn ring_preserves_latest_when_single_event_exceeds_byte_budget() {
        // FIX-A: even if the cost_bytes of the single event just pushed exceeds max_bytes (2MB) alone,
        // by the keep-the-latest-one invariant (len() > 1 guard) that event must remain in the replay buffer.
        let mut ring = Ring::new();
        let huge = "y".repeat(3 * 1024 * 1024); // > 2MB (max_bytes)
        ring.push(stored(
            42,
            OutputEvent::Structured {
                kind: "big".into(),
                json: huge,
            },
        ));
        let snap = ring.snapshot();
        assert_eq!(
            snap.len(),
            1,
            "even a single oversized event must keep the latest 1"
        );
        assert_eq!(
            snap[0].seq, 42,
            "the kept event is the latest seq just pushed"
        );
    }

    #[test]
    fn ring_evicts_only_old_when_latest_exceeds_budget() {
        // FIX-A: old small events + a large latest event that alone exceeds the budget.
        let mut ring = Ring::new();
        ring.push(stored(0, OutputEvent::TerminalBytes(b"old0".to_vec())));
        ring.push(stored(1, OutputEvent::TerminalBytes(b"old1".to_vec())));
        let huge = "z".repeat(3 * 1024 * 1024); // > 2MB → this alone exceeds the budget
        ring.push(stored(
            2,
            OutputEvent::Structured {
                kind: "big".into(),
                json: huge,
            },
        ));
        let snap = ring.snapshot();
        assert_eq!(
            snap.len(),
            1,
            "only the old ones go and the latest 1 must remain"
        );
        assert_eq!(snap[0].seq, 2, "what remains is the latest event");
    }

    #[test]
    fn ring_cost_bytes_reflects_terminal_and_structured() {
        // TerminalBytes → v.len().
        assert_eq!(
            estimate_cost_bytes(&OutputEvent::TerminalBytes(vec![0u8; 100])),
            100
        );
        // Structured (ToolCall) → sum of name + args_json + optional strings.
        let cost = estimate_cost_bytes(&OutputEvent::ToolCall {
            name: "read".into(),           // 4
            args_json: "{\"p\":1}".into(), // 7
            id: Some("abc".into()),        // 3
            turn_id: None,
            message_id: None,
            category: ToolCategory::Read,
        });
        assert_eq!(cost, 4 + 7 + 3);
        // TextDelta → text + optional.
        let cost2 = estimate_cost_bytes(&OutputEvent::TextDelta {
            text: "hello".into(),       // 5
            turn_id: Some("t1".into()), // 2
            message_id: None,
        });
        assert_eq!(cost2, 5 + 2);
        // ToolResult → id only (the outcome is fixed-size).
        let cost3 = estimate_cost_bytes(&OutputEvent::ToolResult {
            id: "exec-1".into(), // 6
            outcome: crate::types::ToolOutcome::Failed,
        });
        assert_eq!(cost3, 6);
        // ToolOutput → id + text.
        let cost4 = estimate_cost_bytes(&OutputEvent::ToolOutput {
            id: "exec-1".into(), // 6
            text: "out".into(),  // 3
        });
        assert_eq!(cost4, 6 + 3);
    }

    /// Registry events count the body (text · bubble copy) as ring weight — so a long text does not bypass the ring cap as 「count 1」.
    #[test]
    fn ring_cost_bytes_counts_queued_text_and_ack_copies() {
        use crate::types::{DeliveredCopy, DropCause};
        let queued = |ev| estimate_cost_bytes(&OutputEvent::QueuedInput(ev));
        assert_eq!(
            queued(QueuedInputEvent::Queued {
                id: "u1".into(),      // 2
                text: "hello".into(), // 5
            }),
            2 + 5
        );
        assert_eq!(
            queued(QueuedInputEvent::AckUnavailable {
                delivered: vec![
                    DeliveredCopy {
                        id: "a".into(),     // 1
                        text: "xyz".into(), // 3
                    },
                    DeliveredCopy {
                        id: "bb".into(),     // 2
                        text: "wxyz".into(), // 4
                    },
                ],
            }),
            1 + 3 + 2 + 4
        );
        assert_eq!(
            queued(QueuedInputEvent::Dropped {
                id: "u12".into(),
                cause: DropCause::Rejected,
            }),
            3
        );
    }

    #[test]
    fn finish_finalizes_exactly_once() {
        let status_sink = MockStatusSink::new();
        let core = new_core(status_sink.clone());

        core.finish(TerminalReason::Killed);
        core.finish(TerminalReason::Killed);

        let statuses = status_sink.statuses();
        assert_eq!(statuses.len(), 1);
        assert!(matches!(statuses[0], AgentStatus::Killed));
        assert!(matches!(core.status(), AgentStatus::Killed));
    }

    /// ADR-0019 reaper hook (on_terminal) exactly-once guarantee: assert that on the finalize winner path (passing finalized.swap)
    /// the hook is called exactly once, and 0 times on a duplicate finish (swap loser).
    #[test]
    fn on_terminal_hook_fires_exactly_once() {
        let core = new_core(MockStatusSink::new());
        let calls = Arc::new(AtomicU64::new(0));

        let c = calls.clone();
        core.set_on_terminal(Box::new(move |_reason: TerminalReason| {
            c.fetch_add(1, Ordering::SeqCst);
        }));

        core.finish(TerminalReason::Exited { code: Some(0) });
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the on_terminal hook must be called exactly once on the finalize winner path"
        );

        core.finish(TerminalReason::Killed);
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "the on_terminal hook was called again on a duplicate finish (finalize loser) (violates once)"
        );
    }

    #[test]
    fn subscribe_from_resume_sends_only_tail() {
        let core = new_core(MockStatusSink::new());
        for i in 0..5u8 {
            core.emit(OutputEvent::TerminalBytes(vec![b'a' + i]));
        }
        let sink = MockSink::new();
        let out = core.subscribe_from(sink.clone(), Some(2), true, |_| {});

        assert_eq!(sink.seqs(), vec![3, 4]);
        assert_eq!(out.kind, ReplayKind::Resumed);
        assert_eq!(out.replayed, 2);
        assert_eq!(out.replay_from, 3);
    }

    #[test]
    fn subscribe_from_truncated_when_after_below_oldest() {
        let core = new_core(MockStatusSink::new());
        // Emit 5000 1-byte chunks → the event cap (4096) is exceeded so evict up to oldest=904.
        for _ in 0..5000u64 {
            core.emit(OutputEvent::TerminalBytes(vec![b'x']));
        }
        let sink = MockSink::new();
        let out = core.subscribe_from(sink.clone(), Some(10), true, |_| {});

        assert_eq!(out.kind, ReplayKind::Truncated);
        assert_eq!(out.oldest_seq, 904);
        assert_eq!(sink.seqs().first().copied(), Some(904));
        assert_eq!(out.replay_from, 904);
    }

    #[test]
    fn subscribe_from_epoch_mismatch_is_from_oldest() {
        let core = new_core(MockStatusSink::new());
        for i in 0..3u8 {
            core.emit(OutputEvent::TerminalBytes(vec![b'a' + i]));
        }
        let sink = MockSink::new();
        let out = core.subscribe_from(sink.clone(), Some(1), false, |_| {});

        assert_eq!(out.kind, ReplayKind::FromOldest);
        assert_eq!(sink.seqs(), vec![0, 1, 2]);
        assert_eq!(out.replay_from, 0);
    }

    #[test]
    fn subscribe_from_caught_up_sends_nothing() {
        let core = new_core(MockStatusSink::new());
        for i in 0..3u8 {
            core.emit(OutputEvent::TerminalBytes(vec![b'a' + i]));
        }
        let sink = MockSink::new();
        // after_seq=2 (=latest) → no tail to send.
        let out = core.subscribe_from(sink.clone(), Some(2), true, |_| {});
        assert_eq!(out.kind, ReplayKind::Resumed);
        assert_eq!(out.replayed, 0);
        assert_eq!(out.replay_from, 3);
        assert_eq!(sink.len(), 0);

        core.emit(OutputEvent::TerminalBytes(b"d".to_vec()));
        assert_eq!(sink.seqs(), vec![3]);
    }

    // ★The replay head of an empty ring = the next issue seq (ADR-0231)★ — 0 for a new incarnation; the old `latest+1` = 1 would start an
    //   empty replay's flush from 1 and skip a seq 0 arriving late behind the marker. All three branches (full · incarnation marker
    //   mismatch · resume of the same incarnation) carry the same value.
    #[test]
    fn subscribe_from_empty_ring_replay_from_is_the_next_seq() {
        for (after_seq, epoch_matches) in [(None, true), (Some(5), false), (Some(5), true)] {
            let core = new_core(MockStatusSink::new());
            let sink = MockSink::new();
            let out = core.subscribe_from(sink.clone(), after_seq, epoch_matches, |_| {});
            assert_eq!(out.replayed, 0);
            assert_eq!(
                out.replay_from, 0,
                "an empty ring gives the first issued seq ({after_seq:?}, {epoch_matches})"
            );

            core.emit(OutputEvent::TerminalBytes(b"a".to_vec()));
            assert_eq!(
                sink.seqs(),
                vec![out.replay_from],
                "head = the seq that actually comes first"
            );
        }
    }

    #[test]
    fn subscribe_from_none_after_seq_is_from_oldest() {
        let core = new_core(MockStatusSink::new());
        for i in 0..3u8 {
            core.emit(OutputEvent::TerminalBytes(vec![b'a' + i]));
        }
        let sink = MockSink::new();
        let out = core.subscribe_from(sink.clone(), None, true, |_| {});

        assert_eq!(out.kind, ReplayKind::FromOldest);
        assert_eq!(sink.seqs(), vec![0, 1, 2]);
        assert_eq!(out.replay_from, 0);
    }

    /// Takes `accepts` frames, then refuses — `asked` counts every `send`.
    struct RefusesAfter {
        id: SinkId,
        accepts: usize,
        asked: AtomicUsize,
    }
    impl RefusesAfter {
        fn new(accepts: usize) -> Arc<Self> {
            Arc::new(Self {
                id: uuid::Uuid::new_v4(),
                accepts,
                asked: AtomicUsize::new(0),
            })
        }
        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }
    }
    impl OutputSink for RefusesAfter {
        fn send(&self, _frame: OutputFrame<'_>) -> Result<(), crate::types::SinkError> {
            if self.asked.fetch_add(1, Ordering::SeqCst) < self.accepts {
                Ok(())
            } else {
                Err(crate::types::SinkError)
            }
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
    }

    #[test]
    fn a_replay_stops_at_the_first_refused_frame_and_the_next_emit_reaps_the_sink() {
        let core = new_core(MockStatusSink::new());
        for i in 0..5u8 {
            core.emit(OutputEvent::TerminalBytes(vec![b'a' + i]));
        }

        let whole = RefusesAfter::new(2);
        core.subscribe(whole.clone());
        assert_eq!(whole.asked(), 3, "subscribe: two taken, one refused");

        let ranged = RefusesAfter::new(2);
        let out = core.subscribe_from(ranged.clone(), Some(0), true, |_| {});
        assert_eq!(ranged.asked(), 3, "subscribe_from: two taken, one refused");
        assert_eq!(out.replayed, 4, "the count selected, not the count taken");
        assert_eq!(
            core.subscribers.lock().unwrap().len(),
            2,
            "both still stand"
        );

        core.emit(OutputEvent::TerminalBytes(b"f".to_vec()));
        assert_eq!((whole.asked(), ranged.asked()), (4, 4));
        assert!(
            core.subscribers.lock().unwrap().is_empty(),
            "the next emit reaps them"
        );
    }

    #[test]
    fn ring_snapshots_share_the_events() {
        let core = new_core(MockStatusSink::new());
        core.emit(OutputEvent::TerminalBytes(b"raw".to_vec()));
        core.emit_batch_without_turn_observation(vec![OutputEvent::Error("boom".into())]);

        let (one, two) = {
            let ring = core.replay.lock().unwrap();
            (ring.snapshot(), ring.snapshot())
        };
        assert_eq!(one.len(), 2);
        assert!(one
            .iter()
            .zip(&two)
            .all(|(a, b)| Arc::ptr_eq(&a.event, &b.event)));
    }

    /// Holds its first frame until released — the replay is then standing in the middle.
    struct HoldsFirst {
        id: SinkId,
        entered: Mutex<Option<std::sync::mpsc::Sender<()>>>,
        release: Mutex<std::sync::mpsc::Receiver<()>>,
        seqs: Mutex<Vec<u64>>,
    }
    impl OutputSink for HoldsFirst {
        fn send(&self, frame: OutputFrame<'_>) -> Result<(), crate::types::SinkError> {
            let entered = self.entered.lock().unwrap().take();
            if let Some(entered) = entered {
                entered.send(()).expect("the test waits");
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(30))
                    .expect("released");
            }
            self.seqs.lock().unwrap().push(frame.seq);
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
    }

    // ── The pause gate (ADR-0562) ──

    type OnSend = Box<
        dyn Fn(&crate::output_pause::BacklogReporter) -> Result<(), crate::types::SinkError>
            + Send
            + Sync,
    >;

    /// Reports "behind" as step 1 the moment it is attached, answers each frame with `on_send`, and notes the order of the two.
    struct BehindSink {
        id: SinkId,
        on_send: OnSend,
        reporter: Mutex<Option<crate::output_pause::BacklogReporter>>,
        log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl BehindSink {
        fn new(on_send: OnSend) -> Arc<Self> {
            Arc::new(Self {
                id: SinkId::new_v4(),
                on_send,
                reporter: Mutex::new(None),
                log: Arc::default(),
            })
        }
    }

    impl OutputSink for BehindSink {
        fn send(&self, _frame: OutputFrame<'_>) -> Result<(), crate::types::SinkError> {
            self.log.lock().unwrap().push("frame");
            let reporter = self.reporter.lock().unwrap().clone();
            (self.on_send)(&reporter.expect("attached before the first frame"))
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
        fn attach_backlog(&self, reporter: crate::output_pause::BacklogReporter) {
            self.log.lock().unwrap().push("attached");
            reporter.report(1, true);
            *self.reporter.lock().unwrap() = Some(reporter);
        }
    }

    #[test]
    fn a_sink_gets_its_reporter_before_anything_is_sent_for_it() {
        let core = new_core(MockStatusSink::new());
        core.emit(OutputEvent::TerminalBytes(b"a".to_vec()));

        let plain = BehindSink::new(Box::new(|_| Ok(())));
        core.subscribe(plain.clone());
        assert_eq!(*plain.log.lock().unwrap(), ["attached", "frame"]);

        let ranged = BehindSink::new(Box::new(|_| Ok(())));
        let log = ranged.log.clone();
        core.subscribe_from(ranged.clone(), None, true, |_| {
            log.lock().unwrap().push("ready")
        });
        assert_eq!(*ranged.log.lock().unwrap(), ["attached", "ready", "frame"]);
    }

    /// However a subscription ends — unsubscribed, or reaped by either fanout — what it reported stops holding the pump.
    #[test]
    fn a_subscription_that_ends_while_behind_frees_the_gate() {
        let core = new_core(MockStatusSink::new());
        let subscribe_behind = || {
            let id = core.subscribe(BehindSink::new(Box::new(|_| Err(crate::types::SinkError))));
            assert!(core.pause_gate().holds(), "premise");
            id
        };
        core.unsubscribe(subscribe_behind());
        assert!(!core.pause_gate().holds(), "unsubscribed");
        subscribe_behind();
        core.emit(OutputEvent::TerminalBytes(b"a".to_vec()));
        assert!(!core.pause_gate().holds(), "reaped by emit");
        subscribe_behind();
        core.emit_batch_without_turn_observation(vec![OutputEvent::TerminalBytes(b"b".to_vec())]);
        assert!(!core.pause_gate().holds(), "reaped by the batch fanout");
    }

    /// The pump itself calls `finish`, so there is nobody to let through; the end is announced though a viewer is still behind.
    #[test]
    fn finish_does_not_open_the_gate() {
        let core = new_core(MockStatusSink::new());
        core.subscribe(BehindSink::new(Box::new(|_| Ok(()))));
        core.finish(TerminalReason::Exited { code: Some(0) });
        assert!(core.pause_gate().holds());
        assert!(!core.status().is_live());
    }

    /// The replay is sent under the subscribers lock and a refused frame reports from there. The pump is held between its check and
    ///   its sleep at that moment, so a gate that looked at the subscribers would leave the two waiting for each other.
    #[test]
    fn a_replay_frame_refused_while_the_pump_is_about_to_wait_lets_it_go_on() {
        use std::sync::mpsc::channel;
        let guard = Duration::from_secs(10);
        let core = Arc::new(new_core(MockStatusSink::new()));
        core.emit(OutputEvent::TerminalBytes(b"a".to_vec()));

        let (about_tx, about_to_wait) = channel();
        core.pause_gate().on_sleep(Box::new(move || {
            let _ = about_tx.send(());
        }));
        let (sending_tx, sending) = channel();
        let about_to_wait = Mutex::new(about_to_wait);
        let sink = BehindSink::new(Box::new(move |reporter| {
            let _ = sending_tx.send(());
            about_to_wait
                .lock()
                .unwrap()
                .recv_timeout(guard)
                .expect("the pump did not wait");
            reporter.report(2, false);
            Err(crate::types::SinkError)
        }));
        let (subscribed_tx, subscribed) = channel();
        let (passed_tx, passed) = channel();
        let subscriber = core.clone();
        std::thread::spawn(move || {
            subscriber.subscribe(sink);
            let _ = subscribed_tx.send(());
        });
        sending.recv_timeout(guard).expect("the replay started");
        std::thread::spawn(move || {
            core.pause_gate().wait_until_free();
            let _ = passed_tx.send(());
        });
        subscribed
            .recv_timeout(guard)
            .expect("the subscription hangs");
        passed.recv_timeout(guard).expect("the pump is still held");
    }

    /// C4: the subscribers lock is held for the whole replay, so an emit that starts in the middle of it arrives behind it.
    #[test]
    fn a_live_emit_during_a_replay_arrives_after_it() {
        for ranged in [false, true] {
            let core = Arc::new(new_core(MockStatusSink::new()));
            for i in 0..3u8 {
                core.emit(OutputEvent::TerminalBytes(vec![b'a' + i]));
            }
            let (entered_tx, entered_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let sink = Arc::new(HoldsFirst {
                id: uuid::Uuid::new_v4(),
                entered: Mutex::new(Some(entered_tx)),
                release: Mutex::new(release_rx),
                seqs: Mutex::new(Vec::new()),
            });
            let subscriber = {
                let (core, sink) = (core.clone(), sink.clone());
                std::thread::spawn(move || {
                    if ranged {
                        core.subscribe_from(sink, None, true, |_| {});
                    } else {
                        core.subscribe(sink);
                    }
                })
            };
            entered_rx
                .recv_timeout(Duration::from_secs(30))
                .expect("the replay started");
            let held = core.subscribers.try_lock().is_err();
            let emitter = {
                let core = core.clone();
                std::thread::spawn(move || core.emit(OutputEvent::TerminalBytes(b"d".to_vec())))
            };
            release_tx.send(()).expect("the sink waits");
            subscriber.join().expect("subscriber");
            emitter.join().expect("emitter");

            assert!(
                held,
                "ranged {ranged}: the replay holds the subscribers lock"
            );
            assert_eq!(*sink.seqs.lock().unwrap(), [0, 1, 2, 3], "ranged {ranged}");
        }
    }

    /// M-A fix verification: confirm the on_ready callback is (1) called **before** the replay send, (2) called exactly once,
    /// and (3) the outcome the callback receives is the same as the returned outcome (single-snapshot basis).
    #[test]
    fn subscribe_from_calls_on_ready_before_replay() {
        struct OrderSink {
            id: SinkId,
            replay_started: Arc<AtomicBool>,
        }
        impl OutputSink for OrderSink {
            fn send(&self, _frame: OutputFrame<'_>) -> Result<(), crate::types::SinkError> {
                self.replay_started.store(true, Ordering::SeqCst);
                Ok(())
            }
            fn sink_id(&self) -> SinkId {
                self.id
            }
        }

        let core = new_core(MockStatusSink::new());
        for i in 0..3u8 {
            core.emit(OutputEvent::TerminalBytes(vec![b'a' + i]));
        }

        let replay_started = Arc::new(AtomicBool::new(false));
        let sink = Arc::new(OrderSink {
            id: uuid::Uuid::new_v4(),
            replay_started: replay_started.clone(),
        });

        let call_count = Arc::new(AtomicU64::new(0));
        // Capture the outcome the callback saw and compare it with the returned outcome.
        let seen: Arc<Mutex<Option<SubscribeOutcome>>> = Arc::new(Mutex::new(None));

        let cc = call_count.clone();
        let started = replay_started.clone();
        let seen_cb = seen.clone();
        let out = core.subscribe_from(sink, Some(1), true, move |outcome| {
            assert!(
                !started.load(Ordering::SeqCst),
                "on_ready must be called before the replay is sent"
            );
            cc.fetch_add(1, Ordering::SeqCst);
            *seen_cb.lock().unwrap() = Some(outcome.clone());
        });

        assert_eq!(call_count.load(Ordering::SeqCst), 1);
        // Whether the replay was really sent (after_seq=1 → seq 2 sent) → started true.
        assert!(replay_started.load(Ordering::SeqCst));
        let seen = seen
            .lock()
            .unwrap()
            .take()
            .expect("the callback was called");
        assert_eq!(seen.kind, out.kind);
        assert_eq!(seen.oldest_seq, out.oldest_seq);
        assert_eq!(seen.latest_seq, out.latest_seq);
        assert_eq!(seen.replay_from, out.replay_from);
        assert_eq!(out.kind, ReplayKind::Resumed);
    }

    #[test]
    fn enter_exiting_true_when_running_false_after_terminal() {
        let status_sink = MockStatusSink::new();
        let core = new_core(status_sink.clone());

        assert!(core.enter_exiting());
        assert!(matches!(core.status(), AgentStatus::Exiting));
        assert!(matches!(
            status_sink.statuses().last().unwrap(),
            AgentStatus::Exiting
        ));

        core.finish(TerminalReason::Exited { code: Some(0) });
        assert!(!core.enter_exiting());
    }

    /// ADR-0079 regression guard: the replay ring keeps seq ascending (monotonic) even under concurrent emit.
    ///
    /// ★Why it holds (hermetic)★: the pump thread and the write_input synthetic echo calling emit concurrently are reproduced with emit
    ///   loops on several threads — probabilistic, but with large threads×iterations it almost surely steps into the issue/push inversion
    ///   window (iterations generous so it is not flaky).
    #[test]
    fn concurrent_emit_keeps_replay_ring_monotonic() {
        let core = Arc::new(new_core(MockStatusSink::new()));
        const THREADS: u64 = 4;
        const PER_THREAD: u64 = 500; // 4*500 = 2000 < max_events(4096) → no eviction.

        let handles: Vec<_> = (0..THREADS)
            .map(|_| {
                let core = core.clone();
                std::thread::spawn(move || {
                    for _ in 0..PER_THREAD {
                        // Small payload — does not touch even the 2MB max_bytes. emit is the only seq consumer.
                        core.emit(OutputEvent::TerminalBytes(vec![b'x']));
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("emit thread panicked");
        }

        let stored = core.replay.lock().expect("replay poisoned").snapshot();
        let seqs: Vec<u64> = stored.iter().map(|s| s.seq).collect();
        assert_eq!(
            seqs.len() as u64,
            THREADS * PER_THREAD,
            "everything must be stored without eviction (completeness of the check)"
        );
        assert!(
            seqs.windows(2).all(|w| w[0] < w[1]),
            "the replay ring must be strictly ascending by seq (atomicity of concurrent emits): {seqs:?}"
        );
    }
}

// ── ADR-0231 pending-input registry — core observation (registry reduction · terminal synthesis · seal · rewriting · pending-list table
//   order) ──────────
#[cfg(test)]
mod queued_tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::mpsc;

    use crate::queued_input::{QueuedRow, Registry};
    use crate::turn::TurnEndKind;
    use crate::types::{AgentInfo, SinkError};

    const EPOCH: u32 = 5;
    /// The cap for test threads waiting on each other — past it, the test fails instead of hanging.
    const WAIT: Duration = Duration::from_secs(5);

    fn queued(id: &str, text: &str) -> OutputEvent {
        OutputEvent::QueuedInput(QueuedInputEvent::Queued {
            id: id.into(),
            text: text.into(),
        })
    }
    fn delivered(id: &str) -> OutputEvent {
        OutputEvent::QueuedInput(QueuedInputEvent::Delivered { id: id.into() })
    }
    fn dropped(id: &str, cause: DropCause) -> OutputEvent {
        OutputEvent::QueuedInput(QueuedInputEvent::Dropped {
            id: id.into(),
            cause,
        })
    }
    fn cancel_requested(id: &str) -> OutputEvent {
        OutputEvent::QueuedInput(QueuedInputEvent::CancelRequested { id: id.into() })
    }
    fn cancel_answered(id: &str, removed: bool) -> OutputEvent {
        OutputEvent::QueuedInput(QueuedInputEvent::CancelAnswered {
            id: id.into(),
            removed,
        })
    }
    fn ack_unavailable() -> OutputEvent {
        OutputEvent::QueuedInput(QueuedInputEvent::AckUnavailable {
            delivered: Vec::new(),
        })
    }
    fn ended(id: &str) -> QueuedInputEvent {
        QueuedInputEvent::Dropped {
            id: id.into(),
            cause: DropCause::AgentEnded,
        }
    }
    fn delta() -> OutputEvent {
        OutputEvent::TextDelta {
            text: "x".into(),
            turn_id: None,
            message_id: None,
        }
    }

    struct Quiet;
    impl StatusSink for Quiet {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    /// Write the two tables at the moment two doorbells ring — an observation window on the orders 「table update → notification」 · 「turn
    ///   observation → became empty」.
    struct DoorbellProbe {
        id: AgentId,
        pending: Arc<InputsPendingTable>,
        turns: Arc<TurnObservations>,
        /// The pending-list table at the turn-end doorbell moment.
        at_turn_end: Mutex<Vec<Option<bool>>>,
        /// (pending-list table, in turn) at the became-empty doorbell moment.
        at_drain: Mutex<Vec<(Option<bool>, bool)>>,
    }
    impl DoorbellProbe {
        fn drains(&self) -> Vec<(Option<bool>, bool)> {
            self.at_drain.lock().unwrap().clone()
        }
    }
    impl StatusSink for DoorbellProbe {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
        fn turn_ended(&self, id: AgentId, epoch: u32) {
            assert_eq!((id, epoch), (self.id, EPOCH));
            let pending = self.pending.get(id, epoch);
            self.at_turn_end.lock().unwrap().push(pending);
        }
        fn inputs_drained(&self, id: AgentId, epoch: u32) {
            assert_eq!((id, epoch), (self.id, EPOCH));
            let pending = self.pending.get(id, epoch);
            let in_turn = self.turns.is_in_turn(id, epoch);
            self.at_drain.lock().unwrap().push((pending, in_turn));
        }
    }

    /// A sink that records the received frames' seq and list events.
    struct Recorder {
        id: SinkId,
        got: Mutex<Vec<(u64, Option<QueuedInputEvent>)>>,
    }
    impl Recorder {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                id: uuid::Uuid::new_v4(),
                got: Mutex::new(Vec::new()),
            })
        }
        fn seqs(&self) -> Vec<u64> {
            self.got.lock().unwrap().iter().map(|(s, _)| *s).collect()
        }
    }
    impl OutputSink for Recorder {
        fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
            let op = match frame.payload {
                OutputPayload::Event(OutputEvent::QueuedInput(op)) => Some(op.clone()),
                _ => None,
            };
            self.got.lock().unwrap().push((frame.seq, op));
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
    }

    fn stand_in_classifier() -> TurnClassifier {
        use crate::profile::{AgentLaunch, AgentOutputFormat};
        crate::backend::turn_classifier(
            crate::backend::stand_in::harness_for(&AgentLaunch::harness(
                "claude",
                AgentOutputFormat::StreamJson,
                vec![],
            ))
            .expect("a stand-in launch"),
        )
    }

    /// A classifier where the receipt that empties the list is also a turn end — built to tell whether the turn-end doorbell comes before
    ///   「became empty」.
    fn delivered_ends_the_turn(event: &OutputEvent) -> Option<TurnSignal> {
        matches!(
            event,
            OutputEvent::QueuedInput(QueuedInputEvent::Delivered { .. })
        )
        .then_some(TurnSignal::Ended(TurnEndKind::Clean))
    }

    /// The two tables of one incarnation — the core is built in the same shape as the production spawn (two table registrations + a new
    ///   registry).
    struct Fixture {
        id: AgentId,
        turns: Arc<TurnObservations>,
        pending: Arc<InputsPendingTable>,
    }
    impl Fixture {
        fn new() -> Self {
            Self {
                id: uuid::Uuid::new_v4(),
                turns: Arc::new(TurnObservations::new()),
                pending: Arc::new(InputsPendingTable::new()),
            }
        }
        fn core(
            &self,
            status_sink: Arc<dyn StatusSink>,
            classify: TurnClassifier,
        ) -> Arc<OutputCore> {
            self.turns.register(self.id, EPOCH);
            self.pending.register(self.id, EPOCH);
            Arc::new(
                OutputCore::new(
                    self.id,
                    EPOCH,
                    status_sink,
                    TurnWiring::new(self.turns.clone(), classify),
                )
                .with_queued(QueuedWiring {
                    registry: Arc::new(QueuedInputs::new()),
                    pending: self.pending.clone(),
                }),
            )
        }
        fn probe(&self) -> Arc<DoorbellProbe> {
            Arc::new(DoorbellProbe {
                id: self.id,
                pending: self.pending.clone(),
                turns: self.turns.clone(),
                at_turn_end: Mutex::new(Vec::new()),
                at_drain: Mutex::new(Vec::new()),
            })
        }
        fn pending(&self) -> Option<bool> {
            self.pending.get(self.id, EPOCH)
        }
    }

    fn ring(core: &OutputCore) -> Vec<StoredOutput> {
        core.replay.lock().unwrap().snapshot()
    }

    /// Only the ring's list events (in seq order).
    fn ring_ops(core: &OutputCore) -> Vec<(u64, QueuedInputEvent)> {
        ring(core)
            .into_iter()
            .filter_map(|s| match &*s.event {
                OutputEvent::QueuedInput(op) => Some((s.seq, op.clone())),
                _ => None,
            })
            .collect()
    }

    fn rows(core: &OutputCore) -> Vec<QueuedRow> {
        core.queued_inputs().snapshot().0
    }

    // ── Registry = the reduced value of the ring prefix ────────────────────────────────────────────────────────────────

    /// While two threads emit list events interleaved, a third takes a registry snapshot — the taken (row, S) must equal the result of
    ///   feeding the ring prefix `seq <= S` into a fresh reducer; fed outside the replay lock, the two threads' reduction order diverges
    ///   from ring order and this breaks.
    #[test]
    fn the_registry_snapshot_is_the_reduction_of_the_ring_prefix_it_names() {
        let fx = Fixture::new();
        let core = fx.core(Arc::new(Quiet), stand_in_classifier());
        let stop = Arc::new(AtomicBool::new(false));

        let reader = {
            let (core, stop) = (core.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut samples = Vec::new();
                while !stop.load(Ordering::Acquire) {
                    samples.push(core.queued_inputs().snapshot());
                    std::thread::yield_now();
                }
                samples
            })
        };
        let emitters: Vec<_> = ["a", "b"]
            .into_iter()
            .map(|tag| {
                let core = core.clone();
                std::thread::spawn(move || {
                    for i in 0..150 {
                        let id = format!("{tag}{i}");
                        core.emit(queued(&id, "t"));
                        core.emit(delta());
                        match i % 4 {
                            0 => core.emit(delivered(&id)),
                            1 => core.emit(cancel_requested(&id)),
                            2 => core.emit(dropped(&format!("{tag}{}", i - 1), DropCause::Unknown)),
                            _ => {}
                        }
                    }
                })
            })
            .collect();
        for e in emitters {
            e.join().expect("emitter");
        }
        stop.store(true, Ordering::Release);
        let mut samples = reader.join().expect("reader");
        samples.push(core.queued_inputs().snapshot());

        let ops = ring_ops(&core);
        assert!(
            ring(&core).len() < REPLAY_MAX_EVENTS,
            "everything must remain without eviction for the comparison to be complete"
        );
        samples.sort_by_key(|(_, s)| *s);
        let mut fresh = Registry::new();
        let mut next = ops.iter().peekable();
        for (rows, s) in samples {
            let Some(s) = s else {
                assert!(rows.is_empty(), "there are rows without list events");
                continue;
            };
            while let Some((seq, op)) = next.next_if(|(seq, _)| *seq <= s) {
                fresh.reduce(*seq, op);
            }
            assert_eq!(
                fresh.as_of_seq(),
                Some(s),
                "S is not the seq of a list event"
            );
            assert_eq!(
                fresh.rows(),
                &rows[..],
                "the rows at S={s} differ from the reduced value of the ring prefix"
            );
        }
        assert!(
            next.next().is_none(),
            "the last snapshot did not reduce to the end of the ring"
        );
    }

    #[test]
    fn without_list_events_the_snapshot_has_no_seq() {
        let fx = Fixture::new();
        let core = fx.core(Arc::new(Quiet), stand_in_classifier());
        assert_eq!(core.queued_inputs().snapshot(), (vec![], None));
        core.emit(delta());
        assert_eq!(core.queued_inputs().snapshot(), (vec![], None));
        core.emit(queued("a", "A"));
        assert_eq!(core.queued_inputs().snapshot().1, Some(1));
    }

    // ── Terminal synthesis + seal ─────────────────────────────────────────────────────────────────────

    /// The synthesized `Dropped{AgentEnded}` comes before the terminal transition in both the ring and the subscribers · the pending-list
    ///   table is also reaped.
    #[test]
    fn finish_drops_every_open_row_before_the_terminal_transition() {
        struct Log {
            id: SinkId,
            lines: Mutex<Vec<String>>,
        }
        impl OutputSink for Log {
            fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
                if let OutputPayload::Event(OutputEvent::QueuedInput(op)) = frame.payload {
                    self.lines.lock().unwrap().push(format!("{op:?}"));
                }
                Ok(())
            }
            fn sink_id(&self) -> SinkId {
                self.id
            }
        }
        impl StatusSink for Log {
            fn status_changed(&self, _id: AgentId, status: AgentStatus, _epoch: u32) {
                self.lines
                    .lock()
                    .unwrap()
                    .push(format!("status {status:?}"));
            }
            fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
        }
        let log = Arc::new(Log {
            id: uuid::Uuid::new_v4(),
            lines: Mutex::new(Vec::new()),
        });
        let fx = Fixture::new();
        let core = fx.core(log.clone(), stand_in_classifier());
        core.emit(queued("a", "A"));
        core.emit(queued("b", "B"));
        core.emit(cancel_requested("b"));
        core.subscribe(log.clone());
        log.lines.lock().unwrap().clear();
        assert_eq!(fx.pending(), Some(true));

        core.finish(TerminalReason::Exited { code: Some(0) });

        assert_eq!(
            *log.lines.lock().unwrap(),
            vec![
                format!("{:?}", ended("a")),
                format!("{:?}", ended("b")),
                format!("status {:?}", AgentStatus::Exited { code: Some(0) }),
            ],
            "the remaining entries must be closed before the terminal transition (in list order)"
        );
        let tail: Vec<_> = ring_ops(&core)
            .into_iter()
            .skip(3)
            .map(|(_, op)| op)
            .collect();
        assert_eq!(tail, vec![ended("a"), ended("b")]);
        let registry = core.queued_inputs().lock();
        assert!(registry.is_empty());
        assert_eq!(
            registry.tombstone("a"),
            Some(false),
            "agent exit is not revivable"
        );
        drop(registry);
        assert_eq!(
            fx.pending(),
            None,
            "the waiting-list table did not collect this incarnation's entries"
        );
    }

    /// Seal: a `Queued` after terminal synthesis stands in the ring as `Dropped{AgentEnded}` (→ tombstone) — it cannot make a permanent item.
    #[test]
    fn a_queued_after_finish_lands_in_the_ring_as_agent_ended() {
        let fx = Fixture::new();
        let core = fx.core(Arc::new(Quiet), stand_in_classifier());
        core.finish(TerminalReason::Killed);
        let sink = Recorder::new();
        core.subscribe(sink.clone());

        core.emit(queued("late", "L"));

        assert_eq!(ring_ops(&core), vec![(0, ended("late"))]);
        assert_eq!(*sink.got.lock().unwrap(), vec![(0, Some(ended("late")))]);
        assert!(rows(&core).is_empty());
        assert_eq!(core.queued_inputs().lock().tombstone("late"), Some(false));
    }

    /// `finish` while another thread emits `Queued` nonstop — there is no `Queued` between the synthesis chunk and the seal, the synthesis
    /// closes every item open at that moment in one chunk, and no non-terminal item remains in the registry.
    #[test]
    fn finish_synthesis_and_seal_are_one_lock_section() {
        let fx = Fixture::new();
        let core = fx.core(Arc::new(Quiet), stand_in_classifier());
        let (ready_tx, ready_rx) = mpsc::channel();
        let emitter = {
            let core = core.clone();
            std::thread::spawn(move || {
                // Cap = a size that stays whole without ring eviction (`Queued` + synthesized `Dropped` < `REPLAY_MAX_EVENTS`). If scheduling
                //   keeps it from seeing termination up to the cap, this run cannot measure the overlap — the seal alone is measured by
                //   the test above.
                let mut after_final = 0;
                for i in 0..1800 {
                    core.emit(queued(&format!("q{i}"), "t"));
                    if i == 100 {
                        ready_tx.send(()).expect("ready");
                    }
                    if core.finalized.load(Ordering::Acquire) {
                        after_final += 1;
                        if after_final == 100 {
                            break;
                        }
                    }
                }
            })
        };
        ready_rx.recv_timeout(WAIT).expect("emitter ready");
        core.finish(TerminalReason::Exited { code: Some(0) });
        emitter.join().expect("emitter");

        let ops: Vec<QueuedInputEvent> = ring_ops(&core).into_iter().map(|(_, op)| op).collect();
        let first_drop = ops
            .iter()
            .position(|op| matches!(op, QueuedInputEvent::Dropped { .. }))
            .expect("there is no synthesized Dropped");
        let listed: Vec<&String> = ops[..first_drop]
            .iter()
            .map(|op| match op {
                QueuedInputEvent::Queued { id, .. } => id,
                other => panic!("an event before the synthesis that is not Queued: {other:?}"),
            })
            .collect();
        let dropped_after: Vec<&String> = ops[first_drop..]
            .iter()
            .map(|op| match op {
                QueuedInputEvent::Dropped {
                    id,
                    cause: DropCause::AgentEnded,
                } => id,
                other => panic!("an event after the synthesis that is not AgentEnded — it slipped past the seal: {other:?}"),
            })
            .collect();
        assert_eq!(
            &dropped_after[..listed.len()],
            &listed[..],
            "the synthesis chunk did not close every entry open at that time in list order one after another"
        );
        assert!(
            rows(&core).is_empty(),
            "a non-terminal entry remained in the registry"
        );
    }

    // ── Turn observation guard ─────────────────────────────────────────────────────────────────────────

    thread_local! {
        static CLASSIFIED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn record_classified(event: &OutputEvent) -> Option<TurnSignal> {
        let label = match event {
            OutputEvent::QueuedInput(QueuedInputEvent::Queued { id, .. }) => format!("Queued {id}"),
            other => format!("{other:?}"),
        };
        CLASSIFIED.with(|c| c.borrow_mut().push(label));
        None
    }

    /// Events the core rewrote or built (the seal's `Dropped` · terminal synthesis) do not pass through the classifier — they are not facts
    ///   of vendor output.
    #[test]
    fn events_the_core_writes_itself_never_reach_the_turn_classifier() {
        let classified = || CLASSIFIED.with(|c| std::mem::take(&mut *c.borrow_mut()));
        classified();

        // Terminal synthesis (open items x) · seal (y).
        let fx = Fixture::new();
        let core = fx.core(Arc::new(Quiet), record_classified);
        core.emit(queued("x", "X"));
        core.finish(TerminalReason::Killed);
        core.emit(queued("y", "Y"));
        assert_eq!(
            ring_ops(&core).len(),
            3,
            "synthesized Dropped x · sealed Dropped y stood in the ring"
        );
        assert_eq!(
            classified(),
            vec!["Queued x"],
            "the exit synthesis and seal went through the classifier"
        );
    }

    /// With a classifier that counts the receipt (`Delivered`) as progress — the other list events do not turn on turn observation.
    #[test]
    fn list_events_other_than_delivered_never_turn_on_the_turn_observation() {
        let fx = Fixture::new();
        let probe = fx.probe();
        let core = fx.core(probe.clone(), stand_in_classifier());
        core.emit(queued("a", "A"));
        core.emit(cancel_requested("a"));
        core.emit(cancel_answered("a", false));
        core.emit(queued("b", "B"));
        core.emit(dropped("b", DropCause::Rejected));
        core.emit(ack_unavailable());
        core.emit(queued("c", "C"));
        assert!(
            !fx.turns.is_in_turn(fx.id, EPOCH),
            "a list event turned a turn on"
        );
        assert!(
            probe.at_turn_end.lock().unwrap().is_empty(),
            "a list event ended a turn"
        );
    }

    // ── Write order of the pending-list table ─────────────────────────────────────────────────────────────

    /// 「became full」 is inside the replay lock that reduced it — the side that received that emit's fanout already reads true.
    #[test]
    fn filled_is_written_inside_the_lock_that_reduced_it() {
        struct ReadsPendingOnQueued {
            id: SinkId,
            agent: AgentId,
            pending: Arc<InputsPendingTable>,
            seen: Mutex<Vec<Option<bool>>>,
        }
        impl OutputSink for ReadsPendingOnQueued {
            fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
                if let OutputPayload::Event(OutputEvent::QueuedInput(QueuedInputEvent::Queued {
                    ..
                })) = frame.payload
                {
                    let v = self.pending.get(self.agent, EPOCH);
                    self.seen.lock().unwrap().push(v);
                }
                Ok(())
            }
            fn sink_id(&self) -> SinkId {
                self.id
            }
        }
        let fx = Fixture::new();
        let core = fx.core(Arc::new(Quiet), stand_in_classifier());
        let sink = Arc::new(ReadsPendingOnQueued {
            id: uuid::Uuid::new_v4(),
            agent: fx.id,
            pending: fx.pending.clone(),
            seen: Mutex::new(Vec::new()),
        });
        core.subscribe(sink.clone());
        assert_eq!(fx.pending(), Some(false));
        core.emit(queued("a", "A"));
        assert_eq!(*sink.seen.lock().unwrap(), vec![Some(true)]);
    }

    /// 「became empty」 is **after** that emit's turn observation — if the receipt that empties the list is also a turn end, the table is
    /// still true at the turn-end doorbell moment and false at the became-empty doorbell moment.
    #[test]
    fn drained_is_written_after_the_turn_observation_of_the_same_emit() {
        let fx = Fixture::new();
        let probe = fx.probe();
        let core = fx.core(probe.clone(), delivered_ends_the_turn);
        core.emit(queued("a", "A"));
        core.emit(delivered("a"));
        assert_eq!(*probe.at_turn_end.lock().unwrap(), vec![Some(true)]);
        assert_eq!(probe.drains(), vec![(Some(false), false)]);
    }

    /// A `Delivered` that empties the list (progress of the drain turn, as the stand-in classifier counts it) — at the moment the table turns false, turn observation
    ///   is already progress.
    /// An observer reading nonstop in the same order as the adapter (table first, turn observation later) never sees 「both idle」 even once.
    #[test]
    fn a_draining_delivery_is_never_observed_idle_on_both_facts() {
        let fx = Fixture::new();
        let probe = fx.probe();
        let core = fx.core(probe.clone(), stand_in_classifier());
        let stop = Arc::new(AtomicBool::new(false));
        let (filled_tx, filled_rx) = mpsc::channel();
        let observer = {
            let (pending, turns, id, stop) =
                (fx.pending.clone(), fx.turns.clone(), fx.id, stop.clone());
            std::thread::spawn(move || {
                let mut filled_seen = false;
                let mut idle_after_filled = 0usize;
                while !stop.load(Ordering::Acquire) {
                    let p = pending.get(id, EPOCH);
                    let in_turn = turns.is_in_turn(id, EPOCH);
                    if p == Some(true) && !filled_seen {
                        filled_seen = true;
                        filled_tx.send(()).expect("filled");
                    }
                    if filled_seen && p == Some(false) && !in_turn {
                        idle_after_filled += 1;
                    }
                }
                idle_after_filled
            })
        };
        core.emit(queued("a", "A"));
        filled_rx
            .recv_timeout(WAIT)
            .expect("the observer saw filled");
        core.emit(delivered("a"));
        stop.store(true, Ordering::Release);
        assert_eq!(observer.join().expect("observer"), 0);
        assert_eq!(probe.drains(), vec![(Some(false), true)]);
    }

    /// A terminal synthesis chunk that empties the list does not ring the drain doorbell — it only reaps the pending-list table entry.
    #[test]
    fn the_finish_batch_empties_the_list_without_ringing_and_forgets_the_table_entry() {
        let fx = Fixture::new();
        let probe = fx.probe();
        let core = fx.core(probe.clone(), stand_in_classifier());
        core.emit(queued("b", "B"));
        assert_eq!(fx.pending(), Some(true));
        core.finish(TerminalReason::Killed);
        assert!(
            rows(&core).is_empty(),
            "the exit synthesis emptied the list (premise)"
        );
        // ADR-0231: terminal synthesis does not ring the doorbell — the pending-list table entry is reaped right away, and the doorbell
        //   would be a stimulus to flow mail into an incarnation about to make its terminal transition (parked mail is carried by the
        //   next incarnation's appearance flush).
        assert!(
            probe.drains().is_empty(),
            "the exit synthesis rang the doorbell for the dying incarnation"
        );
        assert_eq!(fx.pending(), None, "collected from the table");
    }

    /// The table drops writes with a smaller seq — a 「became empty」 (seq N) deferred outside the lock does not overwrite a 「became full」
    ///   (seq N+1) that another thread
    /// wrote inside the lock in between.
    #[test]
    fn a_deferred_drain_never_overwrites_a_later_fill() {
        /// Catch at the first turn-end doorbell — a spot that holds the thread right before it writes 「became empty」 (test only).
        struct HoldFirstTurnEnd {
            hold: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
        }
        impl StatusSink for HoldFirstTurnEnd {
            fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
            fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
            fn turn_ended(&self, _id: AgentId, _epoch: u32) {
                let taken = self.hold.lock().unwrap().take();
                if let Some((entered, release)) = taken {
                    entered.send(()).expect("entered");
                    release.recv_timeout(WAIT).expect("release");
                }
            }
        }
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let fx = Fixture::new();
        let core = fx.core(
            Arc::new(HoldFirstTurnEnd {
                hold: Mutex::new(Some((entered_tx, release_rx))),
            }),
            delivered_ends_the_turn,
        );
        core.emit(queued("a", "A"));
        let drainer = {
            let core = core.clone();
            std::thread::spawn(move || core.emit(delivered("a")))
        };
        entered_rx
            .recv_timeout(WAIT)
            .expect("the emptying thread stood up");
        assert!(
            rows(&core).is_empty(),
            "the registry is already empty (inside the lock)"
        );
        core.emit(queued("b", "B"));
        release_tx.send(()).expect("release");
        drainer.join().expect("drainer");

        assert_eq!(
            fx.pending(),
            Some(true),
            "the empty written late with a smaller seq overwrote the filled"
        );
        assert_eq!(rows(&core).len(), 1);
    }

    /// The doorbell rings once at the moment of emptying — including when only the list empties without a turn end, and it does not ring
    ///   while it stays full.
    #[test]
    fn the_drain_doorbell_rings_once_per_drain() {
        let fx = Fixture::new();
        let probe = fx.probe();
        let core = fx.core(probe.clone(), stand_in_classifier());
        core.emit(queued("a", "A"));
        core.emit(queued("b", "B"));
        core.emit(delivered("a"));
        assert!(probe.drains().is_empty());
        core.emit(delivered("b"));
        assert_eq!(probe.drains().len(), 1);
        core.emit(queued("c", "C"));
        core.emit(dropped("c", DropCause::Withdrawn));
        assert_eq!(probe.drains().len(), 2);
        core.emit(delivered("c"));
        assert_eq!(
            probe.drains().len(),
            2,
            "a tombstone event of an empty list does not ring"
        );
        assert!(
            probe.at_turn_end.lock().unwrap().is_empty(),
            "there was no turn end"
        );
    }

    /// A core without the registry plugged in has the same ring shape (drain · terminal synthesis · seal) — only table writes and the
    ///   doorbell are missing.
    #[test]
    fn a_core_without_queued_wiring_shapes_the_ring_the_same_but_rings_nothing() {
        struct CountsDrains(AtomicU64);
        impl StatusSink for CountsDrains {
            fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
            fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
            fn inputs_drained(&self, _id: AgentId, _epoch: u32) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let drains = Arc::new(CountsDrains(AtomicU64::new(0)));
        let core = OutputCore::new(
            uuid::Uuid::new_v4(),
            EPOCH,
            drains.clone(),
            TurnWiring::detached(),
        );
        core.emit(queued("a", "A"));
        core.emit(delivered("a"));
        core.emit(queued("open", "O"));
        core.finish(TerminalReason::Killed);
        core.emit(queued("c", "C"));
        let kinds: Vec<String> = ring_ops(&core)
            .into_iter()
            .map(|(_, op)| match op {
                QueuedInputEvent::Queued { id, .. } => format!("Queued {id}"),
                QueuedInputEvent::Delivered { id } => format!("Delivered {id}"),
                QueuedInputEvent::Dropped { id, cause } => format!("Dropped {id} {cause:?}"),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(
            kinds,
            vec![
                "Queued a",
                "Delivered a",
                "Queued open",
                "Dropped open AgentEnded",
                "Dropped c AgentEnded",
            ]
        );
        assert_eq!(drains.0.load(Ordering::SeqCst), 0);
    }

    // ── Live delivery (§5-7 premise) ───────────────────────────────────────────────────────────────

    /// Two threads emit and the test sink holds one side's send to create an inversion (test only) → that sink receives N+1 before N but
    ///   receives **both**, and a new sink attached in between also receives every issued seq without a miss (replay or live). Grounds:
    ///   the ring push precedes fanout and subscribe takes the replay holding the
    /// subscribers lock — if either flips, the new sink loses N.
    #[test]
    fn a_held_send_reorders_delivery_but_every_sink_gets_every_seq() {
        struct HoldsSeq {
            id: SinkId,
            hold_seq: u64,
            entered: Mutex<Option<mpsc::Sender<()>>>,
            release: Mutex<Option<mpsc::Receiver<()>>>,
            got: Mutex<Vec<u64>>,
        }
        impl OutputSink for HoldsSeq {
            fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
                if frame.seq == self.hold_seq {
                    if let Some(tx) = self.entered.lock().unwrap().take() {
                        tx.send(()).expect("entered");
                    }
                    let rx = self.release.lock().unwrap().take();
                    if let Some(rx) = rx {
                        rx.recv_timeout(WAIT).expect("release");
                    }
                }
                self.got.lock().unwrap().push(frame.seq);
                Ok(())
            }
            fn sink_id(&self) -> SinkId {
                self.id
            }
        }
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let held = Arc::new(HoldsSeq {
            id: uuid::Uuid::new_v4(),
            hold_seq: 0,
            entered: Mutex::new(Some(entered_tx)),
            release: Mutex::new(Some(release_rx)),
            got: Mutex::new(Vec::new()),
        });
        let fx = Fixture::new();
        let core = fx.core(Arc::new(Quiet), stand_in_classifier());
        core.subscribe(held.clone());

        let first = {
            let core = core.clone();
            std::thread::spawn(move || core.emit(queued("n", "N")))
        };
        entered_rx
            .recv_timeout(WAIT)
            .expect("the send of seq 0 was held");
        core.emit(queued("n1", "N+1"));
        let late = Recorder::new();
        core.subscribe(late.clone());
        core.emit(delivered("n"));
        release_tx.send(()).expect("release");
        first.join().expect("first emitter");

        assert_eq!(
            held.got.lock().unwrap().clone(),
            vec![1, 2, 0],
            "the held N arrives after N+1 — there is reordering"
        );
        assert_eq!(
            late.seqs(),
            vec![0, 1, 2],
            "a new sink receives everything through replay + live"
        );
    }
}

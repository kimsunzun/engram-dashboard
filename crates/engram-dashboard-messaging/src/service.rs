//! service — MessagingService: wires the pure structures (mailbox, ledger) into the send pipeline on tokio
//! (ADR-0103/0104, ADR-0111/0112/0114 send overhaul, ADR-0125 enqueue-then-drain).
//!
//! ★Role★: multi-recipient sending (spec §5), appearance/idle flush (ADR-0104), TTL sweep, the idle gate, and the reply contract (open the
//! ledger entry, close on reply, overdue notice). `handle_send` is the **one** send entry point — individual, multi-recipient and `@all` share it.
//!
//! ★Enqueue → drain (ADR-0125, spec §5)★: a send is enqueued at the queue tail without exception; within the same call that recipient's queue is
//! drained from the front (enqueue inside the lock, drain outside it).
//!
//! ★Ordering guarantee (ADR-0125, load-bearing)★: a recipient sees **enqueue order** — no seat reservation, no "is anything ahead of me" joining
//! decision (needing one again means the send path split in two). Accepted residue: the global order *between* recipients; closing it needs inject inside the lock.
//!
//! ★Single lock (ADR-0006 spirit)★: Mailbox+Ledger sit behind one `Mutex<MessagingState>`. ★Never call `DeliveryPort` (inject/roster) while holding it★ —
//! collect parking/inject targets under the lock, release, then call out; inject may take other locks (sessions RwLock), so otherwise lock-order inversion.
//!
//! The rules of one step stand at the head of the file whose code they govern, or on the item itself, all in `service/`: `send.rs` (the decision per
//! recipient, the one snapshot per send, the close of an answered contract), `addressing.rs` (who a token names), `parking.rs` (an item onto the queue),
//! `drain.rs` (the one injection code, the envelope assembled at injection), `contracts.rs` (the reservation of a reply contract), `notices.rs` (the
//! sweep, the daemon's own notices, the cleanup of a deleted profile), `remote.rs` (mail to and from other PCs), `queries.rs` (the lookups), `hints.rs`
//! (the texts for the sending agent), `types.rs` and `remote_types.rs` (what a send takes and answers, and the ports the host plugs in).
//! The guards that release what `MessagingState` holds = `drain.rs` `FlightSettle`, `contracts.rs` `Reservation`; why what happened under the lock is
//! logged after release = `drain.rs` `drain_queue`.
//!
//! Workspace crate imports: 0 (ADR-0110 — enforced by the compiler).
// ADR-0103, ADR-0104, ADR-0111, ADR-0112, ADR-0114, ADR-0116, ADR-0121, ADR-0125, ADR-0309
// ADR-0390, ADR-0393

mod addressing;
mod contracts;
mod drain;
mod hints;
mod notices;
mod parking;
mod queries;
mod remote;
mod remote_types;
mod send;
mod types;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

pub use self::addressing::ResolveScope;
pub use self::notices::ProfileDeletedOutcome;
pub use self::queries::{DeliveryRowView, Direction, MessageStateView, OpenItemView};
pub use self::remote_types::{
    remote_msg_id_ok, remote_name_ok, DirectoryEntry, InboundMail, InboundOutcome, InboundRow,
    OutboundMail, OutboundRow, PcLink, RemoteDeliveryPort, RemoteLimits, RemoteOutcome, RemotePc,
    RemoteRefusal, RemoteRowResult, RemoteRowVerdict, MAX_REMOTE_MSG_ID_BYTES, MAX_REMOTE_REPLY_BY,
    MAX_REMOTE_ROWS, REMOTE_NAME_MAX_BYTES, REMOTE_REASON_MAX_BYTES,
};
pub use self::types::{
    AddressingSources, ControlPlanePort, DeliveryPort, DormantAgent, FailCode, FlushTrigger,
    InjectError, InjectReceipt, LiveAgent, RecipientResult, SendMeta, SendReject, SendStatus,
};
use super::busy::{AlwaysIdleGate, BusyGate, BusyReason};
use super::groups::BuiltinGroups;
use super::ledger::{DeliveryStatus, Ledger, TransitionError};
use super::mailbox::Mailbox;
use crate::{NodeRef, PeerId};

struct RemoteWiring {
    port: Arc<dyn RemoteDeliveryPort>,
    limits: RemoteLimits,
}

struct MessagingState {
    mailbox: Mailbox,
    ledger: Ledger,
    /// ★Deferred-flush re-doorbell ledger (load-bearing)★ — key = park queue (recipient id), value = every doorbell id that backed off (de-duplicated set).
    /// `drain_queue` does not overlap for one recipient (a later batch would overtake the earlier one's remainder); a later drain backs off without touching the queue,
    /// and backing off alone loses the wakeup (as C1 finding 3). So the drain in progress takes the set at settle and presses the doorbell again on the way out. It also
    /// opens a concurrent send's letter — the backed-off sender answered `pending`, and the winning batch or this echo opens it (ADR-0125).
    /// The id held is always that queue's id (`drain_queue` step 0, ADR-0309); shape cleanup goes with the ADR-0142 target axis (TRD S29 §3). ★Bounded★: no duplicates.
    /// ★Not "re-doorbell whenever non-empty"★: that would restart flush endlessly while parking persists because delivery is impossible (busy, no target); it echoes
    /// once per id that deferred.
    // ADR-0107
    deferred_flush: HashMap<PeerId, Vec<PeerId>>,
    /// ★Target-axis in-flight★ — the resolved target PeerIds being injected into outside the lock. Origin (ADR-0142): a per-item target could make two queues of
    /// different names converge on one session, and overlap merged two envelopes into one turn (body write → wait submit → CR). Since the queue key became the id
    /// (ADR-0309) that convergence is gone; kept as harmless (TRD S29 §3 · §7 Q2 — amend ADR-0142 before removing). The invariant must hold while it remains.
    /// A set suffices: one drain registers once per target, and two drains on one target is what this guard prevents.
    /// ★`FlightSettle` alone releases★ — a leak means that session never receives mail again. ★No fail-open, no sweep (intended)★: getting trapped here is silently
    /// permanent. ★Invariant★: on a path where `insert` ran, until the owning `FlightSettle` is constructed nothing may fail (early return, `?`, panic);
    /// after construction Drop repays on any exit. Only failures that unwind count (abort leaves no process).
    // ADR-0142
    in_flight_targets: std::collections::HashSet<PeerId>,
    /// ★Target-axis deferral waiters★ — key = the target id being injected, value = doorbell ids that backed off because of it. ★Not writable into `deferred_flush`★
    /// (ADR-0142): that key is the park queue, but a target overlap happens between different queues, so the winner would not see the loser's marker (lost wakeup).
    /// Same wake path: merged with the `deferred_flush` share after settle (`drain_queue` step 6 tail). ★Residue★: if the winner unwinds mid-injection the echo (on the stack above
    /// `FlightSettle`) is not pressed; the backed-off letter stays queued until the next appearance, turn-end or TTL (not lost). Production's hook ends an uncontained
    /// panic before unwind, so this is reachable only in test builds without it (ADR-0292).
    // ADR-0142
    deferred_by_target: HashMap<PeerId, Vec<PeerId>>,
    /// ★Per-PC backstop window★ — arrival instants of the inbound mails accepted in the last minute, per node (at most the limit each).
    // ADR-0390
    backstop: HashMap<NodeRef, VecDeque<Instant>>,
}

/// ★Shared★: built as an `Arc<MessagingService>` at daemon boot; ingress (handle_send), the flush observer and the sweep task share one instance (lib.rs run()).
pub struct MessagingService {
    state: Mutex<MessagingState>,
    /// `@`address resolution source (ADR-0104 decision 1, ADR-0112 decision 1). It has only the stateless built-ins `@all` / `@here`, so it is an out-of-lock field (groups.rs header).
    groups: BuiltinGroups,
    port: Arc<dyn DeliveryPort>,
    registry: Arc<dyn ControlPlanePort>,
    /// Production = `BusyPolicy`; unwired/unobservable = `AlwaysIdleGate` (immediate-injection fallback — busy.rs header).
    busy: Arc<dyn BusyGate>,
    /// `None` = unwired → inline drain fallback (FlushTrigger comment).
    trigger: Option<Arc<dyn FlushTrigger>>,
    /// `None` = no remote mail: remote rows fail `PEER_OFFLINE`, inbound mail is refused.
    // ADR-0390
    remote: Option<RemoteWiring>,
    /// ★Woken on every verdict★ — `await_remote_answer` waits on it (with the messaging lock) until its rows are settled or its deadline.
    // ADR-0393
    remote_settled: Condvar,
    /// ★Test-only acceptance critical-section hook (review fix D2)★: shows the ledger **while still holding the lock that recorded the acceptance**, fired once just
    /// before leaving the `handle_send` main critical section. Needed because "acceptance and contract closing in one critical section" cannot be asserted from final
    /// state (two locks give the same result without a race); if closing slips to another lock the observation reads `awaiting_reply` and goes red (no sleep, no thread).
    /// ★Contract★: reads only the ledger handed to it — does not re-take the service lock (non-reentrant std Mutex). ★`OnceLock`★: reads need no lock.
    #[cfg(any(test, feature = "test-harness"))]
    accept_hook: std::sync::OnceLock<Arc<dyn Fn(&Ledger) + Send + Sync>>,
    /// ★Test-only seam: fired inside `await_remote_answer` right before each wait★ — while the messaging lock is held, so it must not take it;
    ///   a test uses it to send a verdict only after the wait has started.
    #[cfg(test)]
    wait_hook: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// Calls of `flush_for` that have **returned**, per recipient id (test only) — including those reached through
    ///   `flush_for_agent`; a send's own `drain_queue` is not counted.
    /// A leaf lock, taken only after `drain_queue` has returned — never held with `state`.
    #[cfg(any(test, feature = "test-harness"))]
    async_drains_done: Mutex<HashMap<PeerId, usize>>,
}

impl MessagingService {
    /// An assembly that verifies the gate uses `new_gated`.
    pub fn new(port: Arc<dyn DeliveryPort>, registry: Arc<dyn ControlPlanePort>) -> Self {
        Self::new_gated(port, registry, Arc::new(AlwaysIdleGate))
    }

    pub fn new_gated(
        port: Arc<dyn DeliveryPort>,
        registry: Arc<dyn ControlPlanePort>,
        busy: Arc<dyn BusyGate>,
    ) -> Self {
        Self {
            state: Mutex::new(MessagingState {
                mailbox: Mailbox::new(),
                ledger: Ledger::new(),
                deferred_flush: HashMap::new(),
                in_flight_targets: std::collections::HashSet::new(),
                deferred_by_target: HashMap::new(),
                backstop: HashMap::new(),
            }),
            groups: BuiltinGroups,
            port,
            registry,
            busy,
            trigger: None,
            remote: None,
            remote_settled: Condvar::new(),
            #[cfg(any(test, feature = "test-harness"))]
            accept_hook: std::sync::OnceLock::new(),
            #[cfg(test)]
            wait_hook: std::sync::OnceLock::new(),
            #[cfg(any(test, feature = "test-harness"))]
            async_drains_done: Mutex::new(HashMap::new()),
        }
    }

    /// Installed once (idempotent; later calls ignored).
    #[cfg(any(test, feature = "test-harness"))]
    pub fn set_accept_hook_for_test(&self, hook: Arc<dyn Fn(&Ledger) + Send + Sync>) {
        let _ = self.accept_hook.set(hook);
    }

    #[cfg(any(test, feature = "test-harness"))]
    fn fire_accept_hook(&self, ledger: &Ledger) {
        if let Some(h) = self.accept_hook.get() {
            h(ledger);
        }
    }

    /// Not a constructor argument: the doorbell is the flush channel, wired after the service, and assemblies without a gate (experiment bin, unit tests) must work without it
    /// (fallback = inline flush).
    pub fn with_flush_trigger(mut self, trigger: Arc<dyn FlushTrigger>) -> Self {
        self.trigger = Some(trigger);
        self
    }

    /// Wires mail to and from other PCs. Not a constructor argument for the same reason as the doorbell: assemblies without peers work as before.
    // ADR-0390
    pub fn with_remote(mut self, port: Arc<dyn RemoteDeliveryPort>, limits: RemoteLimits) -> Self {
        self.remote = Some(RemoteWiring { port, limits });
        self
    }

    /// ★The single query point of "can this recipient take mail right now" (ADR-0121 §Impact, load-bearing)★. Turn, waiting list and halt apply only to backends whose turn
    /// boundary is observable (ADR-0116 decision 7); for the others the gate is asked only whether the program still starts (ADR-0590). The class decision (`turn_signal`) and
    /// the lookup live in one function so decision points cannot use different predicates (the 2026-07-30 review defect class). ★It does not cover order★ — order is the
    /// enqueue order (ADR-0125), so this function does not look at the queue.
    // ADR-0121, ADR-0116, ADR-0590
    fn gate_busy_reason(&self, target: &LiveAgent) -> Option<BusyReason> {
        if !target.turn_signal {
            return self
                .busy
                .starting(target.id, target.epoch)
                .then_some(BusyReason::Starting);
        }
        self.busy.busy_reason(target.id, target.epoch)
    }

    /// ★Doorbell division of labor★ — wired: enqueue immediately (non-blocking); unwired: put it in `deferred` and the caller runs it inline after the response is finalized.
    /// ★Why split★: the wired branch is a channel send (deferring pushes the wake behind the remaining blocking writes; a panic loses it), while the unwired branch runs the
    /// batch write on this thread — calling it mid-injection-loop would cause flush re-entry and accounting skew (response `pending` vs ledger `delivered`).
    fn ring_or_defer(&self, id: PeerId, deferred: &mut Vec<PeerId>) {
        match &self.trigger {
            Some(t) => t.request_flush(id),
            None => deferred.push(id),
        }
    }

    /// ★The inline fallback must also be called outside the messaging lock★ — every call site is after park returns.
    fn request_flush(&self, id: PeerId) {
        match &self.trigger {
            Some(t) => t.request_flush(id),
            None => self.flush_for_agent(id),
        }
    }
}

/// ★One terminal transition that **could not be left in the ledger** (C4 review fix J, round-5 finding 2)★ — the record was already pushed out of the history ring (`TransitionError::NotFound`).
/// ★Carries `intended` (load-bearing)★: the collector began expiry-only, but `skipped` (notice lane retirement) joined the same bin; without the state the log flattens to "expired" and the only audit
/// evidence left would state a false cause. The transition and the log use one value.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EvictedTransition {
    msg_id: String,
    recipient: PeerId,
    intended: DeliveryStatus,
}

/// One terminal transition + collecting the evict fact (**single point** — the intended state cannot diverge between transition and log). `Illegal` is ignored as best-effort (an upper-layer bug, no reason to
/// block delivery); only `NotFound` is collected and logged **outside the lock**.
fn transition_or_collect_evicted(
    ledger: &mut Ledger,
    msg_id: &str,
    recipient: PeerId,
    intended: DeliveryStatus,
    now: Instant,
    evicted: &mut Vec<EvictedTransition>,
) {
    if let Err(TransitionError::NotFound) = ledger.transition(msg_id, recipient, intended, now) {
        evicted.push(EvictedTransition {
            msg_id: msg_id.to_string(),
            recipient,
            intended,
        });
    }
}

/// Logs the collected evict facts — **outside the lock only**.
fn log_evicted_transitions(evicted: &[EvictedTransition]) {
    for e in evicted {
        tracing::debug!(
            msg_id = %e.msg_id,
            recipient = %e.recipient,
            intended_status = ?e.intended,
            "record evicted before terminal transition — the terminal (expiry/reclaim) really happened but the record was already pushed out of the history ring buffer, so there is nothing to leave in the ledger (ledger HISTORY_CAPACITY)"
        );
    }
}

#[cfg(test)]
mod tests;

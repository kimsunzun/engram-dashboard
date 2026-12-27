//! The reply contract a request opens: its reservation from the opening to the recipient's outcome, and the log of the contracts retired for it.
//! The passes A and B and the outcome loop named here = `send.rs` `send_pipeline`. A contract's close: by a reply = `send.rs` `ReplyClosing`, by another PC's verdict =
//! `remote.rs` `settle_one`, by a profile's deletion = `notices.rs` `handle_profile_deleted`; the periodic reclaim of an abandoned reservation = `sweep` there.
//! A reservation is opened and settled in a lock span the caller holds, so its Drop only tries the lock; retirements are logged after that span (the single
//! lock = `service.rs` header).
// ADR-0108, ADR-0125, ADR-0292, ADR-0309

use super::{MessagingService, MessagingState};
use crate::ledger::{ReservationLiveness, RetiredContract};
use crate::PeerId;

// ★Do not revive `STALE_RESERVATION_AFTER` (age-based reservation reclaim)★: no age threshold is safe — the owner's out-of-lock inject is a child stdin write
// that can block without bound, so "older than N s" misjudges a live owner and delivers a request without a contract (`ledger::ReservationLiveness`).
// Reclaim is by owner-guard liveness (`ledger::reclaim_abandoned_reservations`). ADR-0125 moved the reservation window inside the enqueue lock, but the
// reason stands: no threshold can stand in for owner liveness.
// ADR-0108, ADR-0125

/// ★The contract reservation's **single-exit RAII guard** (H1; guarantee owner of ADR-0108 decision 3)★ — while alive the contract is **provisional** and must pass through `commit` or
/// `rollback` to disappear.
///
/// ★Commit is deferred until after the outcome (A2/A3)★:
///   - **A2 (early loss of the victim)**: commit physically removes the marked victim. Committing at contract open (pass A) and then having the same pass's cap gate drop this recipient
///     to a failure row would erase someone else's unanswered contract for nobody's seat (ADR-0108 round-3 failure). ADR-0125 narrowed the window (outcome fixed inside the enqueue
///     lock) but the pass-A failure branch remains; moving commit back regresses it.
///   - **A3 (self-erosion in one send)**: a provisional contract is excluded from victim candidates (`!r.provisional` in `ledger::open_request`), so deferring commit makes it impossible for
///     recipient 1's contract to be eaten by recipient 2 of the same send.
///
/// ★Why a **type** (RAII) (H1)★: an ordinary `Option<Option<_>>` let a forgotten branch pass neither compiler nor tests (a prober changed the re-park branch to `let _ = contract.take();`
/// and the suite stayed green), yet forgetting is permanent: ① the contract stays `provisional` and `due_timeouts` skips it forever (silently half-done) ② the marked victim stays
/// `pending_retirement`, drops out of `occupies_slot()`, the cap denominator shrinks permanently and `requests` grows without bound. So dropping unsettled `debug_assert`s (red in tests/debug)
/// and in release attempts a rollback with an error log. ★In production a panic on this path is uncontained and the hook ends it (ADR-0292)★, so the motive is not panic recovery but ① the
/// forgotten-branch class ② unwinding in hookless test builds.
/// ★Drop is the fast path, not the guarantee (F1, load-bearing)★: settlement happens **holding the lock** (`commit`/`rollback` take `&mut MessagingState`), so `lock()` in Drop would
/// self-deadlock; it uses `try_lock` and skips the rollback on failure (contention, same thread holding, poison).
/// ★Guarantee = the periodic sweep reclaiming **abandoned** reservations (`ledger::reclaim_abandoned_reservations`)★ — a lock-owning maintenance point rolls back reservations whose owner is gone,
/// so the guarantee does not depend on Drop timing.
/// ★Since ADR-0125 the window sits inside one enqueue-lock span★, so `try_lock` failure narrowed to unwinding-while-the-same-thread-holds-the-lock (where the sweep's poison `expect` cannot
/// pass either, so the sweep fallback does not help). ★Do not read it as "no out-of-lock injection, machinery obsolete"★ — the guard blocks an uncaught settlement omission (forgotten branch),
/// independent of window length. Removal reopens ADR-0108 and brings back the `STALE_RESERVATION_AFTER` class.
/// ★The reclaim looks at this guard's liveness (R1)★: rationale = `ledger::ReservationLiveness` header; deleting the field or bypassing with `mem::forget` breaks it.
/// ★During unwinding `debug_assert` is skipped★: Drop also runs while panicking, and a second panic aborts (test process dies, cause unseen); if `thread::panicking()` it only records and leaves reclaim to the sweep.
// ADR-0108
pub(super) struct Reservation<'a> {
    svc: &'a MessagingService,
    msg_id: String,
    // ADR-0309
    recipient_id: PeerId,
    /// The victim **marked pending retirement** by limit pressure (if any). Commit = physical removal + metering, rollback = unmark.
    pub(super) retired: Option<RetiredContract>,
    /// Settlement-complete marker — set by `commit`/`rollback`; Drop intervenes only when false.
    settled: bool,
    /// ★Owner liveness token (R1)★ — while alive the sweep does not reclaim this reservation. Only **held**, never read (the ledger observes it from the weak side).
    _liveness: ReservationLiveness,
}

/// ★Bundles guard creation + liveness-token attachment into one verb (R1, load-bearing)★: done separately, a "made the guard, forgot to attach" branch makes the reservation look abandoned to
/// the sweep while the owner works (the round-4 failure chain). Do not add a path calling `Reservation::new` directly. ★Call site = the same lock span as `open_request`★ (takes `st`).
pub(super) fn open_reservation<'a>(
    st: &mut MessagingState,
    svc: &'a MessagingService,
    msg_id: &str,
    recipient_id: PeerId,
    retired: Option<RetiredContract>,
) -> Reservation<'a> {
    let liveness = ReservationLiveness::new();
    st.ledger
        .attach_reservation_liveness(msg_id, recipient_id, liveness.watch());
    Reservation::new(svc, msg_id, recipient_id, retired, liveness)
}

impl<'a> Reservation<'a> {
    /// ★Caller duty (R1)★: attach `liveness.watch()` to the ledger entry in the same lock span (`Ledger::attach_reservation_liveness`).
    fn new(
        svc: &'a MessagingService,
        msg_id: &str,
        recipient_id: PeerId,
        retired: Option<RetiredContract>,
        liveness: ReservationLiveness,
    ) -> Self {
        Self {
            svc,
            msg_id: msg_id.to_string(),
            recipient_id,
            retired,
            settled: false,
            _liveness: liveness,
        }
    }

    pub(super) fn commit(mut self, st: &mut MessagingState, log: &mut RetirementLog) {
        self.settled = true;
        let retired = self.retired.take();
        let outcome = st.ledger.commit_open(
            Some((self.msg_id.as_str(), self.recipient_id)),
            retired
                .as_ref()
                .map(|r| (r.request_id.as_str(), r.recipient_id)),
        );
        // ★Metering reports only what happened (R2)★: the planned victim may have vanished (closed by a reply with its history row pushed out — `purge_finished_without_history`; known residual of
        //   `ledger::rollback_open`). Reporting the plan as fact pollutes the only evidence of retirement (ADR-0108 decision 2), so count it only when the ledger confirms removal; a mismatch goes to an anomaly record.
        if let Some(r) = retired {
            match outcome.retired {
                true => log.real.push(r),
                false => log.phantom.push(r),
            }
        }
    }

    pub(super) fn rollback(mut self, st: &mut MessagingState) {
        self.settled = true;
        let retired = self.retired.take();
        rollback_reservation(
            st,
            self.msg_id.as_str(),
            self.recipient_id,
            retired.as_ref(),
        );
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        let retired = self.retired.take();
        match self.svc.state.try_lock() {
            Ok(mut st) => {
                rollback_reservation(
                    &mut st,
                    self.msg_id.as_str(),
                    self.recipient_id,
                    retired.as_ref(),
                );
                tracing::error!(
                    msg_id = %self.msg_id,
                    recipient_id = %self.recipient_id,
                    "rolled back an unsettled contract reservation in Drop — the call path is missing a commit/rollback (H1)"
                );
            }
            Err(_) => tracing::error!(
                msg_id = %self.msg_id,
                recipient_id = %self.recipient_id,
                "could not roll back an unsettled contract reservation (lock held or poison) — the provisional contract and the retirement mark remain (H1)"
            ),
        }
        // ★Blow up **after** the rollback★: the other order lets the panic block recovery, so a test could not observe "state intact when settlement is forgotten" (release has no debug_assert, only recovery).
        debug_assert!(
            std::thread::panicking(),
            "a reply contract reservation vanished without settlement — it must go through either commit or rollback (H1)"
        );
    }
}

/// The core of reservation cancellation (shared by the guard's `rollback` and Drop so the rule does not diverge).
fn rollback_reservation(
    st: &mut MessagingState,
    msg_id: &str,
    recipient_id: PeerId,
    retired: Option<&RetiredContract>,
) {
    st.ledger.rollback_open(
        Some((msg_id, recipient_id)),
        retired.map(|r| (r.request_id.as_str(), r.recipient_id)),
    );
}

/// A reservation not yet settled (`None` for a notification/reply, which has no contract).
pub(super) type PendingContract<'a> = Option<Reservation<'a>>;

/// ★The retirement facts one send gathered (R2)★ — what happened and what was planned but did not happen, separately (one bin pollutes metering — `Reservation::commit`); logged at different levels outside the lock.
#[derive(Default)]
pub(super) struct RetirementLog {
    pub(super) real: Vec<RetiredContract>,
    pub(super) phantom: Vec<RetiredContract>,
}

/// ★Test observation surface for retirement metering (F5)★ — the `(contract msg_id, recipient id)` that `log_contract_retirements` actually reported. Without a log-capture harness it observes
/// only **whether the call happened** — whether it remains after the outcome loop (the M1 regression axis), not the wording.
#[cfg(any(test, feature = "test-harness"))]
pub(crate) mod retirement_reports {
    use std::cell::RefCell;

    thread_local! {
        static REPORTS: RefCell<Vec<(String, crate::PeerId)>> = const { RefCell::new(Vec::new()) };
    }

    pub(crate) fn push(request_id: &str, recipient_id: crate::PeerId) {
        REPORTS.with(|r| r.borrow_mut().push((request_id.to_string(), recipient_id)));
    }

    /// **Takes out and empties** the reports so far (per-section assertions). A lib build with only `test-harness` has no caller and a dead_code warning — normal (test-only surface).
    #[allow(dead_code)]
    pub(crate) fn drain() -> Vec<(String, crate::PeerId)> {
        REPORTS.with(|r| std::mem::take(&mut *r.borrow_mut()))
    }
}

/// Meters contracts actually retired by limit pressure **outside the lock** (logging before commit reports something that did not happen). ★Call site = after the outcome loop (M1)★: commit moved into
/// pass B (A2), so logging before the loop leaves the main-path retirement unlogged — the only evidence of retirement (ADR-0108 decision 2). ★M2 — do not revert to "commit where the contract is opened"★:
/// pass A's cap gate can still drop the recipient to a failure row and needs the rollback (`Reservation` header) — an A2/A3 regression.
pub(super) fn log_contract_retirements(new_msg_id: &str, retired: &[RetiredContract]) {
    for r in retired {
        // ★Thread-local (F5)★: a free function with no service handle (signature kept for observation), and the send path runs to the end on the calling thread.
        #[cfg(any(test, feature = "test-harness"))]
        retirement_reports::push(&r.request_id, r.recipient_id);
        // Field-only metering — no body or token. A retirement-eligible contract owes no notice to the sender (only notified items or contracts with no deadline — ledger `open_request`).
        tracing::info!(
            retired_msg_id = %r.request_id,
            from = %r.sender,
            to = %r.recipient,
            to_id = %r.recipient_id,
            age_secs = r.age.as_secs(),
            new_msg_id = %new_msg_id,
            "unreplied contract cap pressure — evicting the oldest retirable contract and accepting the new request (ADR-0108)"
        );
    }
}

//! The drain: the one code that injects parked items into a recipient, for a send's own letter (`send.rs`) and for the async occasions, with the
//! observation record of each injection and the settlement of the receipt (`FlightSettle`).
//! The single lock (inject and roster only outside it) and the ordering guarantee = `service.rs` header; the two in-flight axes and their waiters = the
//! `MessagingState` fields there; the doorbell pressed for a deferred drain = `request_flush` there. The item's payload = `parking.rs`,
//! the hint a sender gets from a `DrainReport` = `hints.rs` `pending_hint`.
//!
//! ★Envelope = assembled at injection time (single wrap point, ADR-0096)★: parking stores the unwrapped body + sender name + `SendMeta` (`ParkPayload`);
//! `wrap_message`/`wrap_notice` (`envelope.rs`) build it at injection so a flush uses the *current* format (colon/xml switch); immediate and late delivery must match.
// ADR-0088, ADR-0096, ADR-0103, ADR-0104, ADR-0125, ADR-0142, ADR-0292, ADR-0309, ADR-0590

use std::time::Instant;

use super::parking::ParkPayload;
use super::{
    log_evicted_transitions, transition_or_collect_evicted, EvictedTransition, InjectError,
    InjectReceipt, LiveAgent, MessagingService,
};
use crate::busy::BusyReason;
use crate::envelope::{
    wrap_message, wrap_notice, DeliveryObservation, Entrance, EnvelopeFields, EnvelopeFormat,
};
use crate::ledger::DeliveryStatus;
use crate::mailbox::{FlightTicket, ParkKind, ParkedMessage};
use crate::{PeerId, SenderIdentity};

impl MessagingService {
    /// ★Thin entrance for async occasions (appearance/epoch/idle/doorbell — ADR-0104)★: calls the shared drain routine and discards only the report (no sender to answer).
    /// `recipient` = agent id = the queue key (ADR-0309).
    pub fn flush_for(&self, recipient: PeerId) {
        let _ = self.drain_queue(recipient, None);
        #[cfg(any(test, feature = "test-harness"))]
        {
            *self
                .async_drains_done
                .lock()
                .expect("async drain counter poisoned")
                .entry(recipient)
                .or_default() += 1;
        }
    }

    /// ★The one injection code (ADR-0125 §Impact, load-bearing)★: injects the parked items addressed to a recipient id in bulk, oldest first. A send-only injection code
    /// would be the "two paths" defect 0124/0125 removed, and seat reservation and the joining decision would become necessary again.
    /// `snapshot`: `Some` = the caller reuses the roster it just took (synchronous drain — one snapshot per send, ADR-0111 decision 2); `None` = take it here (async occasion —
    /// the recipient may have died or reappeared). "Oldest first" holds inside the batch; re-parking is a sequence-number merge, so carried-over older items keep priority.
    ///
    /// ★In-flight accounting (F1, load-bearing)★: at the `take_in_flight` registration point (just before releasing the lock) the outgoing batch is not in the queue but is still
    /// outstanding mail to that recipient. Leaving it out of the cap denominator lets the queue grow without bound (drain empties it → during the out-of-lock inject k concurrent
    /// sends see an empty queue and pass → inject fails and N items are restored → N + k, next batch also N + k, +k every cycle). So the batch stays in the denominator via
    /// `take_in_flight` and is settled per terminal; a missed settlement is covered by `FlightSettle` (Drop). Cost: while flush runs, a new send to that recipient can
    /// bounce as `MAILBOX_FULL` (spec §5 chose a visible bounce over silent growth).
    ///
    /// ★★Drains for one recipient must not overlap — do not remove (the premise of ADR-0125)★★: while batch A injects outside the lock, a batch B draining the queue would reach
    /// the recipient before A's remainder (order inversion), so step 0 checks in-flight and backs off. Since the drain runs inside the send call, two sending threads draining
    /// one recipient is routine; ripping the guard out as "surplus" breaks "delivery order = enqueue order". Two drains exist at once in production too (sync drain on the send
    /// path, the unwired inline fallback, the host delivery lane running recipients in parallel) — not a never-reached line of defense.
    /// ★Exclusion has two axes (do not remove)★: **Queue axis** (step 0 · `mailbox` in-flight, key = park queue/recipient id) blocks the order inversion and carries the cap
    /// denominator accounting. **Target axis** (`in_flight_targets`, ADR-0142; key = session id) sees the same thing today and only catches the gap from the batch's last
    /// settlement to the target release (why kept: `in_flight_targets` comment).
    /// ★The backed-off letter is not lost (both axes)★: it rides the winner's batch, and if it could not go out the receipt holder presses the doorbell again while settling
    /// (backing off alone is a lost wakeup, stuck until the next idle/appearance). Markers: `deferred_flush` (queue axis), `deferred_by_target` (target axis); one pressing verb.
    /// Remove the guard and batches tangle; remove the echo and the backed-off letter sticks.
    ///
    /// ★Recipient = that one id in the current roster (ADR-0309 decisions 1·5, load-bearing)★: the queue key is the receiving agent; an async snapshot may be stale, so look the id
    /// up again in the current roster just before drain. Absent (death, asleep) → skip; parking stays until the same id returns (new incarnation) or TTL. ★Do not look it up by
    /// name★ — a different agent that took the name after a rename/deletion would receive someone else's mail.
    ///
    /// ★The gate is looked at exactly once per drain (C2 review fix 4, load-bearing)★: one check before the first injection — in a turn or still starting → return the batch in
    /// original order (the turn's end, or the end of the start, fires the trigger again); this blocks injection mid-turn (e.g. an appearance flush inside a priming turn).
    /// ★The answer holds for the incarnation asked about only★ (ADR-0590): `inject` names its epoch, so a restart after the check, also between two items, refuses the write
    /// instead of reaching a program that is starting; the rest goes back in order and step 6 rings. ★No mid-batch recheck★ (invariant):
    /// the first injection immediately triggers the recipient's input-time user echo (`Structured` = observed as turn progress), so a per-item look would stop the batch after 1 item
    /// (dribble injection, the rejected ADR-0104 alternative). The gate is safe because observation starts only from live output (restored history is not observed — agent
    /// `OutputCore::emit_batch_without_turn_observation`), so busy = a turn in progress whose end notice must come; a lost notice is woken fail-open by the `BUSY_MAX_TURN` cap sweep (busy.rs).
    /// ★Undelivered items never leave the queue (lock atomicity, load-bearing)★: drain, gate and restoring the skipped items finish in one lock span and only the items to deliver
    /// leave it; releasing between drain and restore made a window where the queue looked empty and concurrent sends wobbled.
    /// ★Restore order★: new items may enter while returning, so they return via `restore_ordered` (admission-sequence merge) — the queue keeps global oldest-first.
    /// ★Accepted residual★: if the recipient starts a new turn on its own mid-batch, the remaining injections go into the CLI's stdin queue (nothing lost, only read time blurs — spec §7 unverified).
    // ADR-0125, ADR-0142, ADR-0309
    pub(super) fn drain_queue(
        &self,
        recipient: PeerId,
        snapshot: Option<&[LiveAgent]>,
    ) -> DrainReport {
        let owned;
        let roster: &[LiveAgent] = match snapshot {
            Some(r) => r,
            None => {
                owned = self.port.live_agents();
                &owned
            }
        };
        let target = roster.iter().find(|a| a.id == recipient).cloned();
        let mut report = DrainReport::default();

        let now = Instant::now();
        let mut no_target_kept = 0usize;
        let mut busy_skipped: Option<(BusyReason, u32, usize)> = None;
        // Count backed off on the target axis — logged outside the lock.
        let mut target_deferred = 0usize;
        let mut evicted_transitions: Vec<EvictedTransition> = Vec::new();
        // 1~4) Drain + record expiry in the ledger + gate + immediate restore of undelivered items.
        // ★No tracing while holding the lock — collect, then log outside it (finding 3)★: a synchronously-formatting subscriber can block on the stdout lock and spread that into
        //   messaging lock waits.
        // ★Calling the gate under the lock is not a violation★: `BusyGate` is a pure lookup + short lock whose "safe under the messaging lock" is a contract (busy.rs `BusyGate`);
        //   the reverse (busy lock → messaging lock) does not exist (notice is a non-blocking channel send). Forbidden is **DeliveryPort (inject/roster)** — outside the lock (step 5).
        // ★Labeled block `'drained`★: the expiry evict log must be outside the lock; an early `return` on "nothing to deliver" would drop it, so the block exits by value (empty
        //   batch) and logging is on the common path after release.
        /// The receipt + the batch to deliver (recipient, items). `None` = **deferral** (backed off at step 0; touched neither queue nor receipt) — distinct from an empty batch `Some`
        ///   ("nothing to look at" vs "not its turn to look").
        type Drained = Option<(FlightTicket, Option<(LiveAgent, Vec<ParkedMessage>)>)>;
        let drained_or_deferred: Drained = 'drained: {
            let mut st = self.state.lock().expect("messaging state poisoned");
            // 0) Block duplicate entry into flush for the same recipient (why: doc above). Decision and record are in the same lock span, so no race with the receipt holder's
            //    settlement: if the holder is first, in-flight is 0 here; if here is first, the holder sees this marker.
            if st.mailbox.in_flight_len(recipient) > 0 {
                let waiters = st.deferred_flush.entry(recipient).or_default();
                if !waiters.contains(&recipient) {
                    waiters.push(recipient);
                }
                report.retreated = true;
                break 'drained None;
            }
            let drained = st.mailbox.drain(recipient, now);
            for ex in &drained.expired {
                transition_or_collect_evicted(
                    &mut st.ledger,
                    &ex.msg_id,
                    recipient,
                    DeliveryStatus::Expired,
                    now,
                    &mut evicted_transitions,
                );
            }
            // `drain` yields ascending admission sequence, so the wholesale restore below meets `restore_ordered`'s caller contract.
            let deliverable = drained.deliverable;
            if deliverable.is_empty() {
                break 'drained Some((FlightTicket::default(), None));
            }
            let Some(target) = target else {
                no_target_kept = deliverable.len();
                st.mailbox.restore_ordered(recipient, deliverable);
                break 'drained Some((FlightTicket::default(), None));
            };

            // ★Target-axis deferral (ADR-0142) — back off if a target is still held on this session★. Looked at before the gate because the busy branch's wake hangs on the other
            //   side's turn-end notice (+ cap sweep), while a share backed off here is always echoed by the receipt holder (`deferred_by_target`) — spend the surer axis first.
            // ★Neither drop nor forget★: return the batch in original order and register a waiter — missing either strands the letter until TTL.
            if st.in_flight_targets.contains(&target.id) {
                target_deferred = deliverable.len();
                st.mailbox.restore_ordered(recipient, deliverable);
                report.retreated = true;
                let waiters = st.deferred_by_target.entry(target.id).or_default();
                if !waiters.contains(&recipient) {
                    waiters.push(recipient);
                }
                break 'drained Some((FlightTicket::default(), None));
            }
            if let Some(reason) = self.gate_busy_reason(&target) {
                // ★The fact is read here, in the lock span that puts the letters back, never from the roster snapshot (load-bearing)★: the host changes it before it
                //   rings, so either this read sees "ready" or the letters are in the queue before the bell's drain looks.
                // ADR-0590
                busy_skipped = Some((reason, target.epoch, deliverable.len()));
                st.mailbox.restore_ordered(recipient, deliverable);
                report.gated = Some(reason);
                break 'drained Some((FlightTicket::default(), None));
            }
            // ★Known residual (not fixed)★: if the batch that left here panics in the out-of-lock inject, `FlightSettle` (Drop) repays the in-flight accounting but the items do not
            //   return to the queue (ownership was on the stack). Pre-v1 condition, not a guarded path; production ends that panic via the hook, so only the hookless test assembly is
            //   exposed (ADR-0292).
            // ★In-flight registration — only the share leaving the lock (F1, load-bearing)★: the cap-denominator hole exists only while the lock is released. Shares returned above (busy,
            //   no target, target-axis deferral) or terminal (expiry) are outside it; counting them inflates the denominator and bounces normal inflow as `MailboxFull`. The receipt is
            //   always returned by `FlightSettle` below (a miss blocks that recipient's lane permanently).
            let flight = st.mailbox.take_in_flight(recipient, deliverable.iter());
            // Target-axis registration is in the same lock span (split from the decision above, two batches could enter one session). Release by `FlightSettle` alone (a leak blocks it permanently).
            st.in_flight_targets.insert(target.id);
            Some((flight, Some((target, deliverable))))
        };
        // Deferral (step 0) touched neither queue nor receipt: nothing to log, settle or echo (echo is the receipt holder's job — tail below); one debug line.
        let Some((flight, batch)) = drained_or_deferred else {
            tracing::debug!(
                recipient = %recipient,
                "drain deferred: a previous batch to the same recipient is still being injected (in-flight) — backing off without draining, doorbell again at settlement (round-7 · ADR-0125)"
            );
            return report;
        };
        // ★Single-exit settlement guard (F1)★ — the delivery loop has an early break and out-of-lock calls (inject); scattered settlement missing one place permanently inflates that
        //   recipient's denominator, so the remaining receipt is returned by Drop (normal exit and unwinding).
        let mut flight = FlightSettle {
            svc: self,
            recipient,
            owed: flight,
            targets: batch.iter().map(|(t, _)| t.id).collect(),
        };

        log_evicted_transitions(&evicted_transitions);
        if target_deferred > 0 {
            tracing::debug!(
                recipient = %recipient,
                parked = target_deferred,
                "drain deferred (target axis): a previous batch of this session still holds the target — batch put back, doorbell again at settlement"
            );
        }
        if no_target_kept > 0 {
            tracing::debug!(
                recipient = %recipient,
                keeping = no_target_kept,
                "flush skip: no agent with that id is in the roster now (asleep·dead) — kept parked, the appearance flush opens it when the same id comes up again (ADR-0309)"
            );
        }
        if let Some((reason, epoch, parked)) = busy_skipped {
            tracing::debug!(
                recipient = %recipient,
                epoch,
                parked,
                ?reason,
                "flush skip: recipient takes no mail now — batch kept parked"
            );
        }

        // 5) Delivery (★outside the lock★ — inject is a child stdin blocking write).
        if let Some((target, items)) = &batch {
            for (n, parked) in items.iter().enumerate() {
                let to_id = target.id;
                let payload = ParkPayload::decode(&parked.envelope);
                let wrapped = match parked.kind {
                    ParkKind::Notice => wrap_notice(&payload.body),
                    ParkKind::Message => self.wrap_now(
                        &payload.sender_name,
                        &parked.msg_id,
                        &payload.body,
                        &payload.meta.envelope_fields(&parked.msg_id),
                    ),
                };
                match self.port.inject(to_id, target.epoch, wrapped.as_bytes()) {
                    Ok(outcome) => {
                        // This item hit its terminal — detach it from the in-flight receipt now (F1); holding it would bounce normal inflow while a long batch runs.
                        let settled = flight.owed.split([parked.kind]);
                        {
                            let mut st = self.state.lock().expect("messaging state poisoned");
                            let _ = st.ledger.transition(
                                &parked.msg_id,
                                recipient,
                                DeliveryStatus::Delivered,
                                Instant::now(),
                            );
                            st.mailbox.settle_in_flight(recipient, settled);
                        }
                        // Observation `to_name` = the roster name at injection (the queue key is an id).
                        self.observe_success(
                            &parked.msg_id,
                            target,
                            payload.from,
                            payload.entrance,
                            &wrapped,
                            &outcome,
                            payload.meta.reply_to.clone(),
                        );
                        report.injected.push(parked.msg_id.clone());
                    }
                    Err(e) => {
                        // ★Lossless on partial failure (load-bearing — ADR-0103/0104)★: the recipient died or restarted between drain and inject — return the remaining share including the failed part.
                        //   `restore_ordered`, not `park`: ① cap bypass — a concurrent park may have refilled the queue to the cap, park would bounce `MailboxFull` and silently lose an
                        //   admitted message (ledger `pending`, not in the queue: ghost pending); restore_ordered does not count the cap (cap = inflow control, not retention).
                        //   ② admission-sequence merge — the older re-parked part must go ahead of concurrently parked newer items. `parked_at` keeps its value via clone (no TTL extension).
                        //   Ledger is already pending, so no transition. Retry at the next appearance;
                        //   after a restart step 6 rings, because the new incarnation's own bells can be over.
                        // ★Cutting the batch here is correct★: the recipient restarted or became unreachable, so the failed part and the remainder must be returned to pass the gate again
                        //   on the new incarnation (pushing on could inject mid-turn).
                        let remaining: Vec<ParkedMessage> = items[n..].to_vec();
                        let remaining_count = remaining.len();
                        // ★Restore and settlement are paired in one lock span (F1 invariant)★: restore moves items from in-flight to the queue; releasing between the two double-counts
                        //   them (denominator inflates), settling first reopens the window. `queue + in_flight` is invariant thanks to the pairing.
                        let settled = flight.owed.split(remaining.iter().map(|m| m.kind));
                        {
                            let mut st = self.state.lock().expect("messaging state poisoned");
                            st.mailbox.restore_ordered(recipient, remaining);
                            st.mailbox.settle_in_flight(recipient, settled);
                        }
                        match e {
                            // Nothing was written, so it is no delivery attempt: no observation record and no failure for the sender.
                            // ADR-0590
                            InjectError::Replaced => {
                                tracing::info!(
                                    recipient = %recipient,
                                    epoch = target.epoch,
                                    remaining = remaining_count,
                                    "recipient restarted during the drain; rest of the batch re-parked"
                                );
                                report.replaced = true;
                            }
                            // ★This spot is the only place that leaves a send's failure as an observation record (ADR-0088)★.
                            InjectError::Failed(why) => {
                                self.observe_failure(
                                    &parked.msg_id,
                                    target,
                                    payload.from,
                                    payload.entrance,
                                    &wrapped,
                                    &why,
                                    payload.meta.reply_to.clone(),
                                );
                                tracing::warn!(
                                    recipient = %recipient,
                                    remaining = remaining_count,
                                    "inject failed during message drain — re-parking the rest of the batch (lossless restore_ordered, ADR-0103/0104): {why}"
                                );
                                report.caller_inject_error = Some(why);
                            }
                        }
                        break;
                    }
                }
            }
        }

        // 6) Echo the deferred drain — wakes the caller that backed off at step 0 (`deferred_flush` comment) — and this recipient itself if it restarted under the batch.
        // ★Empty the receipt first★: the echoed flush hits step 0 again (on this thread in the inline fallback); our remaining receipt would defer it on the spot and the wake only
        //   shuttles as a marker — hence dropped explicitly rather than left to Drop. ★Release the target axis before echoing too★ (same reason); the ids it returns key the waiter lookup below.
        let released_targets = flight.release_targets();
        drop(flight);
        // ★Take the set out whole inside the lock (load-bearing)★: in the inline fallback the echo re-enters this thread's flush, which may newly insert an id under the same key;
        //   iterating the held map would mix that in and risk a re-borrow. Owning the snapshot makes us responsible for it only; deferrals accumulated meanwhile belong to the then
        //   receipt holder's step 6.
        // ★Merge the waiters of both axes into one list, pressed by one loop★: two wake paths make the outcome depend on which pressed and let a one-sided regression hide.
        //   Two axes only means two marker keys; the waking verb is `request_flush`.
        let deferred = {
            let mut st = self.state.lock().expect("messaging state poisoned");
            let mut waiters = st.deferred_flush.remove(&recipient).unwrap_or_default();
            for t in &released_targets {
                for id in st.deferred_by_target.remove(t).unwrap_or_default() {
                    if !waiters.contains(&id) {
                        waiters.push(id);
                    }
                }
            }
            // ADR-0590: the retry takes a new roster and asks the gate about the incarnation it finds, so each ring here stands for one real restart and they end with it.
            if report.replaced && !waiters.contains(&recipient) {
                waiters.push(recipient);
            }
            waiters
        };
        // ★Press them all — do not pick★: a surplus doorbell costs ~nothing (early return on an empty queue in `flush_for_agent`); missing one binds live mail until TTL.
        for id in deferred {
            self.request_flush(id);
        }
        report
    }

    /// ★Turn end (idle transition) · doorbell flush (ADR-0104 decision 3)★: a flush targeted **by id** (queue key = agent id, ADR-0309 — no name resolution, so a rename mid-turn
    /// does not matter). ★Early return on an empty queue★: the idle notice comes every turn (busy.rs `IdleNotifier` — surplus over omission) and most find nothing parked, so check the
    /// queue under a short lock **before** the roster snapshot (list_agents walks all sessions).
    // ADR-0309
    pub fn flush_for_agent(&self, to_id: PeerId) {
        let has_parked = {
            let st = self.state.lock().expect("messaging state poisoned");
            st.mailbox.len(to_id) > 0
        };
        if has_parked {
            self.flush_for(to_id);
        }
    }

    /// Wraps the envelope in the **current** global format (the single wrap point — ADR-0096).
    fn wrap_now(&self, sender: &str, msg_id: &str, body: &str, fields: &EnvelopeFields) -> String {
        let format: EnvelopeFormat = self.registry.envelope_format();
        wrap_message(sender, msg_id, body, format, fields)
    }

    /// ★`in_reply_to` = the structured value the caller passed (F1 review fix, load-bearing — security)★: deriving it by searching the rendered envelope for `in-reply-to="…"` let a sender
    /// forge the observation by mimicking that string in the body (`escape_xml_text` does not escape quotes — `DeliveryObservation.in_reply_to` in envelope.rs). `wrapped` is not parsed;
    /// the call site passes the `SendMeta.reply_to` it used to assemble the envelope (validated by ingress `validate_contract`).
    fn observe_success(
        &self,
        msg_id: &str,
        target: &LiveAgent,
        from: SenderIdentity,
        entrance: Entrance,
        wrapped: &str,
        outcome: &InjectReceipt,
        in_reply_to: Option<String>,
    ) {
        self.registry.record_delivery(DeliveryObservation {
            msg_id: msg_id.to_string(),
            to_id: target.id,
            to_name: target.name.clone(),
            from,
            entrance,
            bytes_requested: outcome.bytes_requested,
            bytes_written: Some(outcome.bytes_written),
            msg_uuid: Some(outcome.msg_uuid),
            to_epoch: Some(outcome.epoch),
            in_reply_to,
            error: None,
        });
        // Security: body/token not logged — byte counts and ids only.
        tracing::info!(
            from = %from.peer_id,
            to = %target.id,
            to_name = %target.name,
            msg_id = %msg_id,
            entrance = ?entrance,
            bytes = wrapped.len(),
            "messaging delivered (delivered, ADR-0103/0104)"
        );
    }

    /// Evidence that a failure is not swallowed as a success (ADR-0088).
    ///
    /// ★`in_reply_to` = a structured value (F1 — see `observe_success`)★ carried as is. A failed write still records what it replied to (a fact fixed in the send arguments), but
    /// `is_delivered()==false`, so a completeness-deciding consumer must not take it as evidence the reply went out.
    fn observe_failure(
        &self,
        msg_id: &str,
        target: &LiveAgent,
        from: SenderIdentity,
        entrance: Entrance,
        wrapped: &str,
        err: &str,
        in_reply_to: Option<String>,
    ) {
        self.registry.record_delivery(DeliveryObservation {
            msg_id: msg_id.to_string(),
            to_id: target.id,
            to_name: target.name.clone(),
            from,
            entrance,
            bytes_requested: wrapped.len(),
            bytes_written: None,
            msg_uuid: None,
            to_epoch: None,
            in_reply_to,
            error: Some(err.to_string()),
        });
        tracing::warn!(
            to = %target.id,
            to_name = %target.name,
            msg_id = %msg_id,
            "messaging inject failed — switching to parking (lossless): {err}"
        );
    }
}

/// ★What one drain did (ADR-0125)★ — how a synchronous drain's caller (`handle_send`) reads **the outcome of its own letter**; an async occasion (`flush_for`) discards it.
/// ★Why "what was injected"★: response `delivered` means "this call's drain actually injected it" (spec §6); inferring from queue/ledger later would credit another drain's injection
/// (false `delivered`). ★`retreated` is a separate axis★: "cannot know" (spec §6 ㉯) — the winner's batch may have sent it — not one of the three reasons (㉮).
/// ★The reason fields are the caller's share (ADR-0309)★: a drain's recipient is one queue id, so the drain's outcome is that recipient's.
// ADR-0142
#[derive(Debug, Default)]
pub(super) struct DrainReport {
    pub(super) injected: Vec<String>,
    /// **This drain backed off** — both axes (step 0 queue axis, target axis). ★The caller need not press its own doorbell★: on backing off both axes register the queue id as waiter, which is
    /// exactly what `ring_or_defer` would press (`handle_send` drains `drain_queue(recipient_id, _)`), so the winner's settlement reissues the identical press. ★Exception★: if the winner unwinds
    /// mid-injection the reissue does not happen — the backed-off side waits for the next doorbell or TTL (see `deferred_by_target` residue; production's hook ends it — ADR-0292).
    pub(super) retreated: bool,
    /// If deferred by the gate, `Some(busy reason)` (still starting; for a turn-signal backend also in a turn, awaiting user input, stopped after an error), else `None`; `pending_hint` picks wording from it (ADR-0231).
    pub(super) gated: Option<BusyReason>,
    /// ★Injection failure reason★ — basis for the no-own-doorbell decision and the response reason wording.
    pub(super) caller_inject_error: Option<String>,
    /// The recipient ran as another incarnation at the write; the letters are back in the queue. ★The caller need not press its own doorbell★: the drain has rung.
    // ADR-0590
    pub(super) replaced: bool,
}

/// ★The single-exit settlement guard of the in-flight receipt (F1, load-bearing)★ — lowers the cap denominator raised by `Mailbox::take_in_flight` **whichever path flush exits by**.
/// ★Why a stack guard★: the delivery loop has per-target early breaks and external calls (inject); scattered settlement missing one place inflates that lane's denominator **permanently** (mail to that id never
/// gets in again — harder to fix than silent loss). So Drop repays the remainder and per-branch settlement is only an optimization (fitting the denominator to the real count), not a correctness condition.
/// ★A lock failure is swallowed in Drop★: it may be unwinding with the messaging lock poisoned; panicking again is a double-panic abort, and a poisoned lock means the service is already dead (every path
/// `expect`s), so restoring the denominator has no benefit. ★Temporary over-counting is explicit contract★: between detach points the denominator is higher by the number of items out — the window F1 aims to block.
struct FlightSettle<'a> {
    svc: &'a MessagingService,
    recipient: PeerId,
    owed: FlightTicket,
    /// The **resolved target** id this batch holds — released by the same guard as the recipient-id receipt. ★Leaked = that session never receives mail again★ (every later drain backs off on the target axis).
    // ADR-0142
    targets: Vec<PeerId>,
}

impl FlightSettle<'_> {
    /// Releases the held targets and returns those ids — **idempotent** (a second call returns an empty Vec so Drop does not release twice). Why it is called before echoing: `drain_queue` step 6.
    fn release_targets(&mut self) -> Vec<PeerId> {
        if self.targets.is_empty() {
            return Vec::new();
        }
        // ★Take the list out **after** taking the lock (load-bearing order)★: taking it first, a failed lock acquisition leaves the id gone from `self` and Drop's belt cannot see what to recover — that
        //   session would never receive mail again. Poison is not swallowed here (normal path = `expect`); the swallowing idiom belongs to `Drop`, which may be unwinding.
        let mut st = self.svc.state.lock().expect("messaging state poisoned");
        let targets = std::mem::take(&mut self.targets);
        for t in &targets {
            st.in_flight_targets.remove(t);
        }
        targets
    }
}

impl Drop for FlightSettle<'_> {
    fn drop(&mut self) {
        // ★Target release comes before receipt settlement★: when unwinding this is the only release point, and both finish with one lock acquisition.
        let targets = std::mem::take(&mut self.targets);
        if targets.is_empty() && self.owed.is_zero() {
            return;
        }
        if let Ok(mut st) = self.svc.state.lock() {
            for t in &targets {
                st.in_flight_targets.remove(t);
            }
            if !self.owed.is_zero() {
                st.mailbox.settle_in_flight(self.recipient, self.owed);
            }
        }
    }
}

//! What the daemon does on its own occasion: the periodic sweep (expired items, abandoned reservations, overdue requests), the `<notice>` it sends, and the
//! cleanup when a profile is deleted. The item a notice parks = `parking.rs`, its injection = `drain.rs`, the reservations the sweep reclaims =
//! `contracts.rs` `Reservation`, the id check of an agent's send = `send.rs` `send_pipeline`, the notice of a late verdict or an overdue report from another
//! PC = `remote.rs` (sent through `send_daemon_notice` here), a deletion that races a reply's acceptance = `send.rs` `ReplyClosing`.
//! The single lock = `service.rs` header; nothing here injects while a flush trigger is wired (`deliver_notice`, `request_flush` in `service.rs`).
// ADR-0103, ADR-0104, ADR-0116, ADR-0118, ADR-0309, ADR-0393

use std::time::Instant;

use super::parking::{park_into, ParkRequest, ParkSideEffects};
use super::remote::log_remote_capped;
use super::{
    log_evicted_transitions, transition_or_collect_evicted, EvictedTransition, FailCode,
    MessagingService, SendMeta,
};
use crate::envelope::{new_msg_id, Entrance};
use crate::ledger::{DeliveryStatus, DueTimeout, TransitionError};
use crate::mailbox::ParkKind;
use crate::{NodeRef, PeerId, SenderIdentity};

/// Ledger sender label for a notice — a notice has no real sender but the ledger record requires `from`. ★Not an address★: nothing can be sent to it
/// and it is never rendered in an envelope (a notice envelope has no from attribute — ADR-0103).
pub(super) const NOTICE_SENDER_LABEL: &str = "engram";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ProfileDeletedOutcome {
    /// ★Condition not met★ — that profile id's session is still alive, so nothing was done; every other field is 0.
    pub skipped_live: bool,
    /// Parked items closed as `failed` + `RECIPIENT_DELETED` (any lane, including notice).
    pub failed_parked: usize,
    /// Open contracts closed as `reply_failed` (only those where that profile id is the requester).
    pub failed_contracts: usize,
    /// Contracts skipped because of the guard (provisional, slated for retirement).
    pub guard_held_contracts: usize,
}

impl MessagingService {
    /// ★Bulk cleanup on profile deletion (spec §5, ADR-0116 decision 3, ADR-0309 decision 6)★ — called by the host right after it deletes a profile.
    /// ★Trigger = deleted ∧ no live session for that profile id (review fix D1, load-bearing)★: the profile-delete command does not kill a running session, so "tree entry
    /// deleted, process alive" exists; that peer can receive once idle, so cleaning up would kill deliverable mail and mark a held contract failed. When the session
    /// disappears it converges to the absent class.
    /// ★The gate is on the id axis (`is_agent_live(profile_id)`) — rename immunity★: after deletion the live session's canonical name changes from `display_name` to
    /// `basename(session.cwd)`, so a pre-deletion name never matches and cleanup would fire on a single `RenameProfile`. The predicate is liveness (`Running|Exiting`),
    /// not the recipient list (`is_agent_live` doc).
    /// ★Sweeps by id, so there is no name-axis gate (ADR-0309 decision 6)★: parked items to that id and open contracts requested by that id are found by id; a different agent
    /// with the same name has a different key and is untouched. ★Do not revive the second "live session holding the name" gate (N1)★ — a live duplicate would skip the whole share.
    /// ★Two things★: ① close all parked items to that profile id as `failed` + `RECIPIENT_DELETED` (ledger terminal + lookup hint; history stays, so the sender sees the
    /// reason via `eg_messages{id}` — "never silently discard live mail") ② close open contracts where that id is the requester as `reply_failed`. A `replied` contract
    /// is not reverted; a contract whose replier side was deleted is kept (the sender learns via the deadline notice).
    /// ★Deletion time is one-shot (spec §5)★: the trigger is evaluated only then, so ⓐ an item parked after the decision misses this scan and ⓑ a live session whose profile alone
    /// was deleted and dies later has no event to collect it — that residue ends as TTL 24h `expired`, not `RECIPIENT_DELETED` (accepted). A symmetric trigger and an
    /// insert-time tombstone are not adopted (rejected in ADR-0116); reviving them needs a new decision.
    /// ★Caller duty (ADR-0006)★: call after releasing the profile registry lock (else lock-order inversion — spec §5). `name` is logging only.
    // ADR-0116, ADR-0118, ADR-0309
    pub fn handle_profile_deleted(&self, profile_id: PeerId, name: &str) -> ProfileDeletedOutcome {
        // The gate = the id axis alone (doc above).
        if self.port.is_agent_live(profile_id) {
            tracing::debug!(
                deleted = %name,
                profile = %profile_id,
                "profile deletion cleanup skipped — that profile's session is still alive (only the tree item was removed). Parked items·contracts are left as is and delivered normally on the idle transition (spec §5)"
            );
            return ProfileDeletedOutcome {
                skipped_live: true,
                ..Default::default()
            };
        }

        let now = Instant::now();
        let mut evicted: Vec<EvictedTransition> = Vec::new();
        let mut illegal = 0usize;
        let (purged, contracts) = {
            let mut st = self.state.lock().expect("messaging state poisoned");
            // ADR-0309 (decision 6 — queue · delivery records · contracts are all swept by profile id)
            let purged = st.mailbox.purge_recipient(profile_id);
            for m in &purged {
                // ★`pending → failed` (an edge limited to delete cleanup — spec §6)★: a dedicated verb, so a generic transition cannot make it.
                match st.ledger.fail_pending(
                    &m.msg_id,
                    profile_id,
                    FailCode::RecipientDeleted.as_str(),
                    now,
                ) {
                    Ok(()) => {}
                    Err(TransitionError::NotFound) => evicted.push(EvictedTransition {
                        msg_id: m.msg_id.clone(),
                        recipient: profile_id,
                        intended: DeliveryStatus::Failed,
                    }),
                    Err(TransitionError::Illegal { .. }) => illegal += 1,
                }
            }
            let contracts = st.ledger.fail_open_requests_from(profile_id);
            (purged, contracts)
        };

        log_evicted_transitions(&evicted);
        if illegal > 0 {
            tracing::error!(
                deleted = %name,
                count = illegal,
                "deletion cleanup: the ledger state of a queued item was not pending — queue↔ledger accounting mismatch (wiring defect signal)"
            );
        }
        if !purged.is_empty() || !contracts.failed.is_empty() {
            tracing::info!(
                deleted = %name,
                parked_failed = purged.len(),
                contracts_failed = contracts.failed.len(),
                guard_held = contracts.guard_held,
                "profile deletion cleanup — terminated parked items with RECIPIENT_DELETED and terminated open contracts whose requester is that profile with reply_failed (ADR-0116 decision 3 · ADR-0309 decision 6)"
            );
        }
        if contracts.guard_held > 0 {
            tracing::debug!(
                deleted = %name,
                held = contracts.guard_held,
                "deletion cleanup: contracts marked provisional·retiring were not touched (lifetime = owned by the guard, ADR-0118 decision 3). No re-firing — the remainder is TTL's job (spec §5)"
            );
        }
        ProfileDeletedOutcome {
            skipped_live: false,
            failed_parked: purged.len(),
            failed_contracts: contracts.failed.len(),
            guard_held_contracts: contracts.guard_held,
        }
    }

    /// ★`<notice>` parking + recording ledger `pending`★ — wrapper for daemon notices only (the send path uses `park_into` directly). ★Never bounced★: `ParkKind::Notice` has
    /// its own lane (`mailbox::NOTICE_CAP` = 64) and on overflow only reclaims the oldest notice, so no return value (a bounce would be silent loss).
    /// `recipient_name` is the send-time name snapshot of the ledger row (the queue key is `recipient`).
    fn park_notice(&self, msg_id: &str, recipient: PeerId, recipient_name: &str, body: &str) {
        let now = Instant::now();
        let mut effects = ParkSideEffects::default();
        {
            let mut st = self.state.lock().expect("messaging state poisoned");
            let _ = park_into(
                &mut st,
                ParkRequest {
                    msg_id,
                    sender_name: NOTICE_SENDER_LABEL,
                    from: daemon_identity(),
                    entrance: Entrance::Daemon,
                    recipient,
                    recipient_name,
                    body,
                    kind: ParkKind::Notice,
                    meta: &SendMeta::default(),
                    // A notice has exactly 1 delivery record row.
                    expected_rows: 1,
                },
                now,
                &mut effects,
            );
        }
        effects.log(recipient_name);
    }

    /// ★TTL sweep + overdue-reply notice (spec §5·§3)★: the single maintenance entry called by the periodic task (lib.rs). ① expired parked items become `pending→expired` in the ledger
    /// ② overdue unanswered requests get a `<notice>` delivered **to the sender** (spec §3 step 4) — nudge or give up is the sending LLM's call (ADR-0103 decision 3), the daemon only
    /// reports. ★Exactly once (spec §7)★: `due_timeouts` sets `notified` as it returns; the ledger prevents double notice. ★Non-blocking (protects the sweep task)★: it does not
    /// inject — a notice goes only to parking + doorbell, the flush lane writes (rationale: `deliver_notice`).
    /// ★A `NotFound` on the expiry transition is not swallowed (C4 review fix J)★: a broadcast writes N records per send, so the history ring (`ledger::HISTORY_CAPACITY`) rotates fast and the
    /// record may already be pushed out, leaving "it expired" nowhere. Still best-effort (no resurrection), but logged at debug (outside the lock).
    pub fn sweep(&self, now: Instant) {
        // ★F1 guarantee layer — reclaim **abandoned** contract reservations★: RAII Drop does nothing when `try_lock` fails (`Reservation` header), so this point redoes the job.
        // ★Not reached on the normal path since ADR-0125★ (the reservation window sits inside the enqueue lock); it catches forgotten-branch / unwinding debris. Do not delete
        //   as "finds nothing" — removing it reopens ADR-0108 and drops the guarantee on `Reservation`'s Drop-failure branch.
        let reclaimed = {
            let mut st = self.state.lock().expect("messaging state poisoned");
            st.ledger.reclaim_abandoned_reservations()
        };
        for (msg_id, recipient_id) in &reclaimed {
            tracing::error!(
                msg_id = %msg_id,
                recipient_id = %recipient_id,
                "sweep reclaimed an unsettled contract reservation — the send path is missing a commit/rollback (in a test build without the hook it may be that thread's panic — F1 guarantee layer)"
            );
        }

        let mut evicted_transitions: Vec<EvictedTransition> = Vec::new();
        let remote_capped: usize;
        let due: Vec<DueTimeout> = {
            let mut st = self.state.lock().expect("messaging state poisoned");
            let expired = st.mailbox.sweep_expired(now);
            for ex in expired {
                // ★Target exactly by (msg_id, recipient) (C4, ADR-0104)★: the ledger holds 1 msg_id : N delivery records, so msg_id alone cannot name the member. The mailbox returns its own
                //   queue key per expired item (`ExpiredParked`); the old "first pending record" reverse lookup could expire the wrong member.
                transition_or_collect_evicted(
                    &mut st.ledger,
                    &ex.msg.msg_id,
                    ex.recipient,
                    DeliveryStatus::Expired,
                    now,
                    &mut evicted_transitions,
                );
            }
            remote_capped = st.ledger.prune_remote(now);
            st.ledger.due_timeouts(now)
        };
        log_remote_capped(remote_capped);
        // Logged first, regardless of whether anything is due.
        log_evicted_transitions(&evicted_transitions);
        if due.is_empty() {
            return;
        }
        for d in due {
            if let Some(node) = d.sender_node {
                self.report_remote_overdue(&d, node);
                continue;
            }
            // The spec §1 notice template (English since ADR-0383; the S18 spec example keeps the old wording). The deadline notation is the sender's original (fix 6 — matches envelope `reply-by`).
            // ★The `[engram]` prefix marks the sender origin★: `<notice>` has no `from`, which alone can leave the receiving LLM unsure who sent it (priming unread or envelope summarized), so the
            //   first token states system origin. ★Not a parsing contract★: a readability label; machine decisions use the tag shape (`<notice>`, no `from`) and never read it back.
            let body = format!(
                "[engram] request {} deadline ({}) exceeded — no reply from {}",
                d.request_id, d.reply_by_raw, d.recipient
            );
            self.deliver_notice(&d, &body);
        }
    }

    /// ★`<notice>` delivery (C3)★ — sends a daemon notice to one recipient; **always parking + doorbell**. ★Never injects here (load-bearing — protects the sweep task)★: the only caller is
    /// `sweep`, a 60 s tokio task that lives as long as the daemon (lib.rs); `inject` is a blocking child-stdin write, so one blocked pipe would stall TTL expiry and the `BUSY_MAX_TURN`
    /// cap sweep (fail-open wake of a stalled turn). Same discipline as `FlushTrigger` (fix 11). ★FIFO★: earlier parked items go first; a notice never overtakes mail.
    /// ★Queue key = the request sender's id (review fix 2, ADR-0309)★: a notice is `notified` and never fires again, so missing it strands it forever; an id key reaches the sender even
    /// after a rename. The ledger row's recipient name is the send-time name (`due.sender`). ★Doorbell always pressed after parking★: else a lost wakeup (an asleep sender's doorbell is
    /// empty-handed; the appearance flush opens it).
    // ADR-0103, ADR-0309
    fn deliver_notice(&self, due: &DueTimeout, body: &str) {
        // ★Narrowing the timeout↔reply race (review fix 5)★: a reply may have closed the contract between the due computation (lock released) and here — the sender would get the reply and
        //   a "no reply" notice. Re-check the ledger just before parking and drop the notice if closed. Residue: check and park are separate lock spans (microsecond window); tying them
        //   needs park inside the ledger (mixed concerns), so only narrowed.
        let closed_since_collection = {
            let st = self.state.lock().expect("messaging state poisoned");
            st.ledger
                .is_request_closed(&due.request_id, due.recipient_id)
        };
        if closed_since_collection {
            tracing::debug!(
                request_id = %due.request_id,
                "deadline notice cancelled — a reply arrived after computation and before parking, closing the contract (spec §3)"
            );
            return;
        }
        self.send_daemon_notice(due.sender_id, &due.sender, body);
    }

    /// Draws a notice id, parks the `<notice>` for `recipient` and rings its doorbell — shared by the overdue, late-verdict and remote-overdue notices.
    pub(super) fn send_daemon_notice(&self, recipient: PeerId, recipient_name: &str, body: &str) {
        let drawn = self.draw_daemon_msg_id();
        if let Some(collided) = &drawn.collided {
            tracing::error!(
                collided = %collided,
                replacement = %drawn.id,
                still_colliding = drawn.still_colliding,
                "notice id collision — retrying once with a new id (ADR-0103 · a practically impossible path, so suspect the random/ledger wiring)"
            );
        }
        let notice_id = drawn.id;
        self.park_notice(&notice_id, recipient, recipient_name, body);
        self.request_flush(recipient);
    }

    /// ★Overdue report to a requester on another PC (ADR-0393 decision 6)★ — sent to the node recorded at request time, best-effort; never a local
    ///   notice (the requester is not here). Same "closed meanwhile" re-check as `deliver_notice`.
    // ADR-0393
    fn report_remote_overdue(&self, due: &DueTimeout, node: NodeRef) {
        let closed_since_collection = {
            let st = self.state.lock().expect("messaging state poisoned");
            st.ledger
                .is_request_closed(&due.request_id, due.recipient_id)
        };
        if closed_since_collection {
            return;
        }
        match &self.remote {
            Some(wiring) => wiring.port.send_reply_overdue(node, &due.request_id),
            None => tracing::warn!(
                request_id = %due.request_id,
                "a request from another PC is overdue but remote mail is not wired — the requester is not told (ADR-0393)"
            ),
        }
    }

    /// ★Draws the msg_id of a daemon-sent (`<notice>`) message with the same collision check as a send (round-final fix 2)★. A notice is checked too (load-bearing): msg_id is the history key
    /// `(msg_id, to)` and the observation correlation key, so an overlapping notice id makes `transition` pick up someone else's record. One lock-span check + **one** re-draw.
    /// ★If the second collides too, use it as is (notice-only rule)★: an agent send can bounce `IdCollision` and retry, but a notice cannot be discarded (a lost reply-contract notice leaves the
    /// contract half-done; same reason as the mailbox cap exception); history aliasing beats losing it. Exposed as `still_colliding` so the caller logs an error outside the lock.
    /// ★Known residual (not fixed)★: no reservation window between check and record — two sends drawing one fresh id can both pass (pre-v1; judgment: `handle_send` reservation comment).
    fn draw_daemon_msg_id(&self) -> DrawnMsgId {
        self.draw_daemon_msg_id_with(new_msg_id)
    }

    /// **Test seam** of the above — injects the id generator so the collision branch is asserted deterministically (1-in-36^8 otherwise). The closure runs under the lock, so it must be pure.
    pub(super) fn draw_daemon_msg_id_with(&self, mut draw: impl FnMut() -> String) -> DrawnMsgId {
        let st = self.state.lock().expect("messaging state poisoned");
        let first = draw();
        if !st.ledger.msg_id_in_use(&first) {
            return DrawnMsgId {
                id: first,
                collided: None,
                still_colliding: false,
            };
        }
        let second = draw();
        let still_colliding = st.ledger.msg_id_in_use(&second);
        DrawnMsgId {
            id: second,
            collided: Some(first),
            still_colliding,
        }
    }
}

/// ★The identity of a daemon self-send (C3)★ — a `<notice>` has no sending agent but the observation record (`DeliveryObservation.from`) requires an identity, so the **nil PeerId** marks daemon origin (no real
/// agent overlaps); with `Entrance::Daemon` it tells an infrastructure notice from the record alone.
fn daemon_identity() -> SenderIdentity {
    SenderIdentity {
        peer_id: PeerId::nil(),
        epoch: 0,
        node: None,
    }
}

/// The `draw_daemon_msg_id` result — the selected id + a collision trace (logged by the caller **outside the lock**).
pub(super) struct DrawnMsgId {
    /// The id actually to use (passed the check, or the last value even after the re-draw).
    pub(super) id: String,
    /// If the first draw collided and was discarded, that value — the investigation clue is the side that collided (as the ingress retry log; keeping only the replacement leaves nothing to trace).
    pub(super) collided: Option<String>,
    /// Did even the re-drawn id collide. true = suspect random-number/ledger wiring; the notice is sent anyway.
    pub(super) still_colliding: bool,
}

// ★Do not revive `duration_notation` (Duration → notation reverse map; C3 review fix 6)★: normalization announced `"60m"` as `"1h"` and diverged from the envelope `reply-by="60m"`. The ledger keeps the sender
//   notation as the original (`ledger.rs` `RequestEntry.reply_by`) and the notice uses it as is.

// ★Do not revive `transition_expired_by_msg_id` (C4, ADR-0104)★: looking up the "first pending record" by msg_id alone is right only for a single recipient; a group broadcast has N records per msg_id (wrong member)
//   and its correctness leaned on a coincidence between history insertion order and expiry order. The mailbox now returns the queue key per expired item (`ExpiredParked`) so `sweep` targets `(msg_id, recipient)`;
//   a msg_id-only reverse lookup is structurally incompatible with a 1:N ledger.
// ADR-0104

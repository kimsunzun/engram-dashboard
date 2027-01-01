//! The lookups an agent makes (`messages`: one message's rows, or the caller's outstanding items) and the reads the tests make of the state.
//! Each takes the single lock (`service.rs` header), except `async_drains_done_for_test` (a leaf lock of its own); two test hooks also change the state. The three-word status of a send's answer = `types.rs` `SendStatus`, the async
//! drains counted here = `drain.rs` `flush_for`.
// ADR-0309, ADR-0393

use std::time::Instant;

use super::hints::deleted_hint;
use super::{FailCode, MessagingService};
use crate::ledger::DeliveryStatus;
#[cfg(any(test, feature = "test-harness"))]
use crate::mailbox::ParkKind;
use crate::PeerId;

impl MessagingService {
    /// How many async drains (`flush_for`) for this recipient have returned — see the `async_drains_done` field.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn async_drains_done_for_test(&self, recipient: PeerId) -> usize {
        self.async_drains_done
            .lock()
            .expect("async drain counter poisoned")
            .get(&recipient)
            .copied()
            .unwrap_or(0)
    }

    #[cfg(any(test, feature = "test-harness"))]
    pub fn occupied_slots_for_test(&self) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger.occupied_slots()
    }

    #[cfg(any(test, feature = "test-harness"))]
    pub fn close_contract_for_test(&self, msg_id: &str, recipient_id: PeerId) {
        let mut st = self.state.lock().expect("messaging state poisoned");
        st.ledger
            .close_for_test(msg_id, recipient_id, Instant::now());
    }

    #[cfg(any(test, feature = "test-harness"))]
    pub fn marked_retirements_for_test(&self) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger.marked_retirement_count_for_test()
    }

    /// Total tracked items — **including closed ones** (a different axis from `open_request_count`).
    #[cfg(any(test, feature = "test-harness"))]
    pub fn tracking_len_for_test(&self) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger.tracking_len()
    }

    /// ★Contract-axis terminal vocabulary★: `awaiting_reply` | `replied` | `reply_failed` (`None` if not tracked). `replied` and `reply_failed` leave the open list, deadline sweep and limit
    /// count identically, so asserting "acceptance counts as completion, only confirmed unreachability is failure" (spec §3 item 7-④) or "delete cleanup does not revert `replied`" needs this reason.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn contract_outcome_for_test(
        &self,
        msg_id: &str,
        recipient_id: PeerId,
    ) -> Option<&'static str> {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger.contract_outcome_for_test(msg_id, recipient_id)
    }

    /// Is that contract key still in the tracking list (regardless of closed / retirement mark). Retirement is only a mark and removal happens at commit, so this observes the provisional
    /// window directly (`msg_id_in_use` stays true after it because of the 4096 history ring).
    #[cfg(any(test, feature = "test-harness"))]
    pub fn contract_tracked_for_test(&self, msg_id: &str, recipient_id: PeerId) -> bool {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger.is_tracked_for_test(msg_id, recipient_id)
    }

    /// Does the issuing-side collision check see this id as "in use" — tracking · history · provisional reservation **summed**.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn msg_id_in_use_for_test(&self, msg_id: &str) -> bool {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger.msg_id_in_use(msg_id)
    }

    /// The list of ledger statuses for a given msg_id — **oldest first**.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn ledger_statuses(&self, msg_id: &str) -> Vec<DeliveryStatus> {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger
            .records_for(msg_id)
            .iter()
            .map(|r| r.status)
            .collect()
    }

    /// The list of delivery-record recipient names (`to`) for a given msg_id, oldest first.
    /// The delivery-record recipient names (`to`) for a msg_id, oldest first. ★Not the terminal key★ (`(msg_id, to_id)`, ADR-0309): same-name twins share `to`, so duplicates here are not a
    /// key collision — check each row has exactly one terminal via `ledger_statuses`.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn ledger_endpoint_keys(&self, msg_id: &str) -> Vec<String> {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger
            .records_for(msg_id)
            .iter()
            .map(|r| r.to.clone())
            .collect()
    }

    #[cfg(any(test, feature = "test-harness"))]
    pub fn open_request_count(&self) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger.open_request_count()
    }

    /// Ledger history snapshot `(msg_id, from, to, status)` — oldest first.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn ledger_snapshot(&self) -> Vec<(String, String, String, DeliveryStatus)> {
        let st = self.state.lock().expect("messaging state poisoned");
        st.ledger
            .all_records()
            .iter()
            .map(|r| (r.msg_id.clone(), r.from.clone(), r.to.clone(), r.status))
            .collect()
    }

    /// The predicted value of `Mailbox::can_admit`. The envelope `to` freeze leans on it (cap result known before park), so the test pins that prediction and admission do not diverge.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn can_admit_for_test(&self, recipient: PeerId) -> bool {
        let st = self.state.lock().expect("messaging state poisoned");
        st.mailbox.can_admit(recipient, ParkKind::Message)
    }

    #[cfg(any(test, feature = "test-harness"))]
    pub fn parked_len(&self, recipient: PeerId) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.mailbox.len(recipient)
    }

    /// Sum of all recipient queue items — asserts a failure row created no ghost queue.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn parked_total_for_test(&self) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.mailbox.total_len()
    }

    /// The recipient queue's **current order** (msg_id, front→back).
    #[cfg(any(test, feature = "test-harness"))]
    pub fn parked_msg_ids(&self, recipient: PeerId) -> Vec<String> {
        let st = self.state.lock().expect("messaging state poisoned");
        st.mailbox.msg_ids(recipient)
    }

    /// The count of **in-flight items not yet settled** for that recipient — the same source as the value the flush deferral decision looks at.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn in_flight_len(&self, recipient: PeerId) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.mailbox.in_flight_len(recipient)
    }

    /// The number of sessions (targets) currently held as being injected — target-axis counterpart of the value above. ★Failing to return to 0 is this subsystem's worst failure mode★: that
    /// session backs off from every later drain and its mail is cut off silently (`in_flight_targets` — no fail-open), so tests assert the reclaim, not just delivery.
    #[cfg(any(test, feature = "test-harness"))]
    pub fn in_flight_target_count(&self) -> usize {
        let st = self.state.lock().expect("messaging state poisoned");
        st.in_flight_targets.len()
    }

    /// **Deliberately corrupts** one parked item's payload — asserts via the real path that a broken item does not abort the flush batch and only degrades to a fallback envelope (C3 review fix 4).
    #[cfg(any(test, feature = "test-harness"))]
    pub fn corrupt_parked_payload_for_test(&self, recipient: PeerId, idx: usize) {
        let mut st = self.state.lock().expect("messaging state poisoned");
        st.mailbox
            .corrupt_envelope_for_test(recipient, idx, "CORRUPT-PAYLOAD".to_string());
    }

    // ── Ledger lookup surface (D · spec §6 `messages { id? }`) ──────────────────────────────────────

    /// ★`messages { id }` — the delivery ledger of that message (spec §6)★. `None` if absent (the entrance translates it to a bounce).
    /// ★Time is exposed as elapsed seconds (`age_secs`)★: ledger time is a monotonic `Instant`, and absolute time would need a `SystemTime` axis outside v1's in-memory scope (spec §5);
    /// elapsed from `now` is also more useful to the receiving LLM. ★`now` is an argument★ (injected clock, ledger.rs header — deterministic tests).
    /// ★An open contract whose history was pushed out answers with the contract view★: after B3 an unanswered contract outlives the history, and `eg_messages{}` would list the id as outstanding
    /// while `eg_messages{id}` said `MESSAGE_NOT_FOUND` (readers take that as "the list is lying"). So with no rows but a live contract it answers **0 rows + `awaiting_reply=true` + a truncation marker**.
    pub fn message_state(&self, msg_id: &str, now: Instant) -> Option<MessageStateView> {
        let st = self.state.lock().expect("messaging state poisoned");
        let (records, may_be_truncated) = st.ledger.records_for_detailed(msg_id);
        let open = st
            .ledger
            .open_requests()
            .into_iter()
            .find(|r| r.request_id == msg_id);
        if records.is_empty() {
            let open = open?;
            return Some(MessageStateView {
                id: msg_id.to_string(),
                from: open.sender,
                awaiting_reply: true,
                // No row left = the history was pushed out entirely, so truncation is certain.
                may_be_truncated: true,
                rows: Vec::new(),
            });
        }
        // The sender is shared by every record (the same logical message) — take it from the first row and put it once at the top.
        let from = records[0].from.clone();
        let rows = records
            .iter()
            .map(|r| DeliveryRowView {
                to: r.to.clone(),
                status: status_label(r.status),
                age_secs: secs_since(r.created_at, now),
                updated_secs_ago: secs_since(r.transitioned_at, now),
                // The hint wording is the single point `row_hint` — the ledger keeps only the code.
                code: r.fail_code,
                hint: r.fail_code.and_then(row_hint),
            })
            .collect();
        Some(MessageStateView {
            id: msg_id.to_string(),
            from,
            awaiting_reply: open.is_some(),
            may_be_truncated,
            rows,
        })
    }

    /// ★`eg_messages` with no argument — the caller's "outstanding" (spec §6)★: one list, oldest first, merging ① what I sent that is not yet plugged in (`from=me` + `pending`)
    /// ② the reply wait of a request I made (`from=me` + awaiting_reply) ③ requests I received and have not answered (`to=me` + awaiting_reply).
    /// ★The caller is one PeerId — all three branches compare ids (ADR-0309 decisions 4·5)★: rows and contracts hold ids, so same-name twins do not mix and a rename keeps waiting items,
    /// contracts and the duty to answer in the agent's list. `from`·`to` shown are the send-time names (decision 4). Epoch is not looked at (a restart is the same party — ADR-0007).
    /// ★Oldest first★: what aged longest should be handled first (same direction as the mailbox flush rule).
    // Review B1, ADR-0309
    pub fn open_items_for(&self, me_id: PeerId, now: Instant) -> Vec<OpenItemView> {
        let st = self.state.lock().expect("messaging state poisoned");
        let mut items: Vec<OpenItemView> = Vec::new();
        // ① My undelivered items — by sender id (`from_id`); a daemon notice row has a nil `from_id`, so no agent catches it.
        //   Local `Pending` only: a remote row's outcome is reported once, in the answer or by a notice (`seal_remote_answer`), so it is not
        //   outstanding here; `message_state` still shows it (as `pending`).
        // ADR-0393
        for r in st.ledger.all_records() {
            if r.from_id == me_id && r.status == DeliveryStatus::Pending {
                items.push(OpenItemView {
                    direction: Direction::OutboundPending,
                    id: r.msg_id.clone(),
                    from: r.from.clone(),
                    to: r.to.clone(),
                    age_secs: secs_since(r.created_at, now),
                    reply_by: None,
                    timed_out: false,
                });
            }
        }
        // ②·③ Unanswered contracts. The same contract can also appear in ① (a parked request) — not a duplicate but a different fact ("not plugged in" vs "reply not come"; different prescriptions).
        for r in st.ledger.open_requests() {
            // ★Look at the receive duty (③) first★: for a self-send both branches are true, and the fact to report is "you must answer" (just waiting would never close it).
            let direction = if r.recipient_id == me_id {
                Direction::ReplyOwedByMe
            } else if r.sender_id == me_id {
                Direction::AwaitingTheirReply
            } else {
                continue;
            };
            items.push(OpenItemView {
                direction,
                id: r.request_id.clone(),
                from: r.sender.clone(),
                to: r.recipient.clone(),
                age_secs: secs_since(r.created_at, now),
                reply_by: r.reply_by_raw.clone(),
                timed_out: r.notified,
            });
        }
        drop(st);
        // For the same elapsed time, a stable sort by direction · id makes the response deterministic.
        items.sort_by(|a, b| {
            b.age_secs
                .cmp(&a.age_secs)
                .then_with(|| a.direction.as_str().cmp(b.direction.as_str()))
                .then_with(|| a.id.cmp(&b.id))
                .then_with(|| a.to.cmp(&b.to))
        });
        items
    }
}

/// The elapsed seconds between two `Instant`s (never negative; 0 if `now` is in the past — a test pushing `now` by hand would otherwise panic).
fn secs_since(then: Instant, now: Instant) -> u64 {
    now.saturating_duration_since(then).as_secs()
}

/// Ledger state → wire vocabulary (spec §5) — wider than the send response's `results[].status`; the spec §6 table maps the two.
/// The CLI refuses a word it does not know (exit 2): change `MESSAGE_ROW_STATUSES` in `engram.rs` together.
fn status_label(s: DeliveryStatus) -> &'static str {
    match s {
        DeliveryStatus::Pending => "pending",
        DeliveryStatus::Delivered => "delivered",
        DeliveryStatus::Replied => "replied",
        DeliveryStatus::Expired => "expired",
        DeliveryStatus::Skipped => "skipped",
        DeliveryStatus::Failed => "failed",
        // ADR-0393: held on the other PC and unconfirmed both read `pending` (the three-word vocabulary stays).
        DeliveryStatus::RemotePending | DeliveryStatus::RemoteHeld => "pending",
    }
}

/// The `messages { id }` lookup result (the entrance converts it to JSON — canonical shape: ingress `handle_messages` comment).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageStateView {
    pub id: String,
    pub from: String,
    pub awaiting_reply: bool,
    pub may_be_truncated: bool,
    pub rows: Vec<DeliveryRowView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryRowView {
    pub to: String,
    pub status: &'static str,
    pub age_secs: u64,
    pub updated_secs_ago: u64,
    pub code: Option<&'static str>,
    pub hint: Option<String>,
}

/// The lookup row's code → hint wording (**single point**). ★The wording is not stored★: a string per record grows the history ring (4096) without basis, and old stored wording would
/// coexist with fixed wording; the code is the stable contract, the wording is expression made at lookup time.
fn row_hint(code: &'static str) -> Option<String> {
    match code {
        c if c == FailCode::RecipientDeleted.as_str() => Some(deleted_hint()),
        // Other codes put no hint on the lookup axis (the send response already delivered it on the spot — spec §6).
        _ => None,
    }
}

/// The **direction** of an outstanding item (spec §6 no-argument lookup). The three branches have different prescriptions, so they must be exposed distinctly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// I sent it and it is not yet plugged into the recipient (parked, busy wait). To do: wait (or check the peer's state).
    OutboundPending,
    /// Waiting for the reply to a request I made. To do: wait.
    AwaitingTheirReply,
    /// I received a request and have not yet answered it. **To do: reply now.**
    ReplyOwedByMe,
}

impl Direction {
    /// The wire token (stable contract — the receiving LLM branches on it).
    /// The CLI refuses a word it does not know (exit 2): change `OPEN_ITEM_DIRECTIONS` in `engram.rs` together.
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::OutboundPending => "outbound_pending",
            Direction::AwaitingTheirReply => "awaiting_their_reply",
            Direction::ReplyOwedByMe => "reply_owed_by_me",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenItemView {
    pub direction: Direction,
    pub id: String,
    pub from: String,
    pub to: String,
    pub age_secs: u64,
    /// For a request, the deadline notation the sender wrote (`"10m"`). None for a notification or a request with no deadline.
    pub reply_by: Option<String>,
    /// Has the overdue notice already gone out (the contract is still open — ledger `OpenRequestView` comment).
    pub timed_out: bool,
}

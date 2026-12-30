//! Mail to and from other PCs: the verdict on a mail sent there, the answer the sending agent waits for, the entrance of a mail from there, and that PC's
//! overdue report. The port and what crosses it = `remote_types.rs`, how a remote row is recorded and handed over = `send.rs` `send_pipeline`, which PC a
//! token names = `addressing.rs`, the overdue report to another PC = `notices.rs` `report_remote_overdue`. The single lock = `service.rs` header.
//!
//! ★Remote rows (ADR-0391, ADR-0393)★: a token resolved to an agent on another PC is recorded `RemotePending` (no contract here) and handed to
//! `RemoteDeliveryPort::enqueue` after the lock is released, one mail per PC; its outcome arrives later through `handle_remote_verdict`, the
//! only path out of `RemotePending`. The control entrance answers the agent through `await_remote_answer`, which seals the answer under the
//! lock so each row is reported exactly once — in the answer, or by a later notice. Inbound mail enters through `handle_remote_mail` and is
//! resolved against local agents only (`ResolveScope::LocalOnly` — no forwarding to a third PC).
// ADR-0390, ADR-0391, ADR-0393

use std::time::{Duration, Instant};

use super::hints::{held_hint, remote_failure_hint, unconfirmed_hint};
use super::send::{log_reply_close, log_reply_fail, reply_disposition, ReplyDisposition};
use super::{
    remote_msg_id_ok, remote_name_ok, FailCode, InboundMail, InboundOutcome, MessagingService,
    RecipientResult, RemoteOutcome, RemoteRefusal, RemoteRowResult, RemoteRowVerdict, ResolveScope,
    SendMeta, SendReject, SendStatus, MAX_REMOTE_REPLY_BY, MAX_REMOTE_ROWS, REMOTE_NAME_MAX_BYTES,
    REMOTE_REASON_MAX_BYTES,
};
use crate::envelope::Entrance;
use crate::ledger::{
    DeliveryStatus, Ledger, RemoteRowView, RemoteSettleError, RemoteSettlement, ReplyFailOutcome,
    ReplyOutcome,
};
use crate::{NodeRef, PeerId, SenderIdentity};

impl MessagingService {
    // ── Remote mail (ADR-0390 · ADR-0391 · ADR-0393) ──────────────────────────────────────

    /// ★The agent's answer for the remote rows of a send (ADR-0393 decision 3)★ — waits (blocking, on the messaging lock's condition variable) until
    ///   every remote row of `msg_id` has a verdict or `deadline` passes, then **seals** the answer under the lock and writes each remote row into
    /// `results` at its tag (the row index `handle_send` returned it at). A row still without a verdict is reported `pending` + unconfirmed; a
    /// verdict after the seal goes to the sender as one notice instead. A send with no remote row returns at once.
    /// ★Caller duty★: call once per send that `handle_send` answered, with the deadline counted from the control request's arrival (the host's
    ///   agent-facing wait); not under the messaging lock. Local rows are not touched.
    // ADR-0393
    pub fn await_remote_answer(
        &self,
        msg_id: &str,
        results: &mut [RecipientResult],
        deadline: Instant,
    ) {
        let mut st = self.state.lock().expect("messaging state poisoned");
        loop {
            match st.ledger.remote_rows_settled(msg_id) {
                None => return,
                Some(true) => break,
                Some(false) => {}
            }
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            #[cfg(test)]
            if let Some(hook) = self.wait_hook.get() {
                hook();
            }
            st = self
                .remote_settled
                .wait_timeout(st, deadline - now)
                .expect("messaging state poisoned")
                .0;
        }
        let rows = st.ledger.seal_remote_answer(msg_id);
        drop(st);
        for row in rows {
            if let Some(slot) = results.get_mut(row.tag as usize) {
                *slot = remote_answer_row(&row);
            }
        }
    }

    /// ★The verdict entry — the only path out of `RemotePending` (ADR-0393 decisions 1 · 3 · 5)★. Applies each row's outcome by (mail id, tag) for a
    ///   mail sent to `node`; a reply to a remote requester closes its contract here by ADR-0116 decision 2's rule (delivered or held → replied,
    /// `RECIPIENT_NOT_FOUND` → reply_failed, anything else → stays open). Rows already in the agent's answer get one `<notice>` with the outcome and
    /// code only — a peer's reason never enters the daemon's notice voice. A second verdict for a row, an unknown tag or another node's row is
    /// ignored (logged).
    /// ★One final call per mail★ (`msg_id` to `node`): every tag of that mail still unsettled after `rows` is settled `Unconfirmed` here, so a
    ///   verdict that leaves a tag out cannot strand it.
    /// ★Never injects here while a flush trigger is wired★: the daemon calls this holding the peer link's verdict gate (daemon `link/peer/runtime.rs`
    ///   `Core::verdict_gate`, ADR-0390 decision 4), so an inline injection would hold `peer.remove` behind an agent's stdin.
    // ADR-0393
    pub fn handle_remote_verdict(&self, msg_id: &str, node: NodeRef, rows: &[RemoteRowVerdict]) {
        let now = Instant::now();
        let mut acc = VerdictEffects::default();
        {
            let mut st = self.state.lock().expect("messaging state poisoned");
            for v in rows {
                settle_one(
                    &mut st.ledger,
                    msg_id,
                    node,
                    v.tag,
                    &v.outcome,
                    now,
                    &mut acc,
                );
            }
            for tag in st.ledger.unsettled_remote_tags(msg_id, node) {
                settle_one(
                    &mut st.ledger,
                    msg_id,
                    node,
                    tag,
                    &RemoteOutcome::Unconfirmed,
                    now,
                    &mut acc,
                );
            }
        }
        self.remote_settled.notify_all();

        if !acc.second_call.is_empty() {
            tracing::warn!(
                msg_id,
                tags = ?acc.second_call,
                "a second verdict call for one mail — those tags were already settled and this outcome is dropped; the host must make one final call per mail (ADR-0393)"
            );
        }
        for (tag, e) in acc.ignored {
            tracing::debug!(msg_id, tag, error = ?e, "remote verdict row ignored — no such remote row of this PC's mail, or already settled (ADR-0393)");
        }
        for (in_reply_to, replier, close) in acc.closes {
            match close {
                ReplyClose::Replied(outcome) => log_reply_close(outcome, &in_reply_to, &replier),
                ReplyClose::Failed(outcome) => log_reply_fail(outcome, &in_reply_to, &replier),
            }
        }
        if let Some((sender_id, sender)) = acc.notice_to {
            // ★`[engram]` origin label, outcome + code only★ (same lane and shape as the overdue notice — ADR-0104).
            let body = format!("[engram] mail {msg_id}: {}", acc.late.join("; "));
            self.send_daemon_notice(sender_id, &sender, &body);
        }
    }

    /// ★The remote entrance (ADR-0390)★ — mail from an agent on PC `node` (this PC's name for it: `pc_name`), decoded by the host. Order: validation
    ///   (`REMOTE_REFUSED`, `validate_inbound`: the mail id, 1–`MAX_REMOTE_ROWS` rows with unique tags, no empty, oversized or `@` token, a reply names
    /// one row, the sender name within the remote name rule, no nil id, and the pure contract rules on `meta`) → a sender id that is also local is
    /// refused (copied data folder) → backstop (`REMOTE_LIMIT`: body over the cap, or over the per-PC mails per minute) → the send pipeline with
    /// `ResolveScope::LocalOnly`, `Entrance::Remote`, the sender shown as `"<name>@<pc_name>"` and its node from the link. Per-row results answer
    /// every tag. An accepted reply to one of this PC's requests (delivered, parked, or its requester gone — the rule the replier's PC closes its
    /// contract by) also marks that request's rows to `node` for the replier as answered (no overdue report names them); a refused one does not.
    /// ★Caller duty★: run this PC's own contract checks on `meta` too (reply_by notation, envelope support) — the kernel re-checks only the pure
    ///   rules, as defence in depth. Drop a mail whose transport deadline (`ledger::REMOTE_TRANSPORT_DEADLINE`) has passed instead of running it
    /// late — the overdue grace on the sending PC relies on it. `now` = the arrival instant (backstop clock).
    // ADR-0390, ADR-0393
    pub fn handle_remote_mail(
        &self,
        node: NodeRef,
        pc_name: &str,
        mail: &InboundMail,
        meta: &SendMeta,
        now: Instant,
    ) -> Result<Vec<RemoteRowResult>, RemoteRefusal> {
        let Some(wiring) = &self.remote else {
            return Err(remote_refused("remote mail is not enabled on this PC"));
        };
        validate_inbound(mail, meta)?;
        if wiring.port.is_local_agent_id(mail.from_agent_id) {
            return Err(remote_refused(
                "this agent id also exists on this PC — copied data folder?",
            ));
        }
        if mail.body.len() > wiring.limits.max_body_bytes {
            return Err(RemoteRefusal {
                code: FailCode::RemoteLimit,
                reason: format!("body over the {}-byte limit", wiring.limits.max_body_bytes),
            });
        }
        {
            let mut st = self.state.lock().expect("messaging state poisoned");
            let window = st.backstop.entry(node).or_default();
            while window
                .front()
                .is_some_and(|t| now.saturating_duration_since(*t) >= BACKSTOP_WINDOW)
            {
                window.pop_front();
            }
            if window.len() >= wiring.limits.mails_per_minute {
                return Err(RemoteRefusal {
                    code: FailCode::RemoteLimit,
                    reason: format!(
                        "over {} mails per minute from this PC",
                        wiring.limits.mails_per_minute
                    ),
                });
            }
            window.push_back(now);
        }

        let from = SenderIdentity {
            peer_id: mail.from_agent_id,
            epoch: 0,
            node: Some(node),
        };
        let sender_name = format!("{}@{pc_name}", mail.from_name);
        let tokens: Vec<String> = mail.rows.iter().map(|r| r.to.clone()).collect();
        let outcome = self
            .send_pipeline(
                &mail.id,
                from,
                &sender_name,
                &tokens,
                &mail.body,
                Entrance::Remote,
                meta,
                ResolveScope::LocalOnly,
            )
            .map_err(|e| match e {
                SendReject::IdCollision => {
                    remote_refused("this mail id is already used on this PC — send it again")
                }
                // Unreachable after validation (no `@` token) — still a refusal, never a panic.
                SendReject::GroupNotFound { .. } | SendReject::GroupEmpty => {
                    remote_refused("group addresses are local only")
                }
            })?;
        // ADR-0393 decision 5: the replier's PC closes its contract by ADR-0116 decision 2's rule on this verdict — accepted → replied, requester
        //   gone → reply_failed, else open (it may still report overdue). Mark the rows by the same rule.
        if let (Some(request_id), false) = (
            &meta.reply_to,
            reply_disposition(&outcome.results) == ReplyDisposition::NoOp,
        ) {
            let mut st = self.state.lock().expect("messaging state poisoned");
            st.ledger
                .mark_remote_replied(request_id, node, mail.from_agent_id, &mail.from_name);
        }

        Ok(mail
            .rows
            .iter()
            .enumerate()
            .map(|(k, row)| {
                let at = outcome.token_rows.get(k).copied().flatten();
                let result = at.and_then(|i| outcome.results.get(i));
                let id = at.and_then(|i| outcome.row_ids.get(i).copied().flatten());
                let outcome = match (result, id) {
                    (Some(r), Some(recipient_id)) if r.status == SendStatus::Delivered => {
                        InboundOutcome::Delivered { recipient_id }
                    }
                    (Some(r), Some(recipient_id)) if r.status == SendStatus::Pending => {
                        InboundOutcome::Held { recipient_id }
                    }
                    (Some(r), _) if r.code == Some(FailCode::RecipientNotFound) => {
                        InboundOutcome::UnknownRecipient
                    }
                    (Some(r), _) => {
                        InboundOutcome::Refused(r.code.unwrap_or(FailCode::RemoteRefused))
                    }
                    (None, _) => InboundOutcome::Refused(FailCode::RemoteRefused),
                };
                RemoteRowResult {
                    tag: row.tag,
                    outcome,
                }
            })
            .collect())
    }

    /// ★`ReplyOverdue` from PC `node` for this PC's request `request_id` (ADR-0393 decision 6)★ — covers that request's deadline-bearing rows to `node`
    ///   that are not failed, not answered by a reply from their recipient, and not reported yet; refused before the deadline on this PC's clock
    /// (`now`). One notice per accepted report, from this daemon's own template: one such row → it names that agent; several → it names the PC and
    /// lists them (the report carries no recipient). `false` = not accepted. Never peer text.
    // ADR-0393
    pub fn handle_reply_overdue(&self, node: NodeRef, request_id: &str, now: Instant) -> bool {
        let report = {
            let mut st = self.state.lock().expect("messaging state poisoned");
            st.ledger.accept_reply_overdue(request_id, node, now)
        };
        let report = match report {
            Ok(r) => r,
            Err(why) => {
                tracing::debug!(
                    request_id,
                    refusal = ?why,
                    "ReplyOverdue not accepted — no unanswered, unreported request row of this PC to that node, or before its deadline (ADR-0393)"
                );
                return false;
            }
        };
        let who = match report.agents.as_slice() {
            [one] => format!("no reply from {one}"),
            many => format!(
                "an agent on {} has not replied — not answered yet: {}",
                report.pc_name,
                many.join(", ")
            ),
        };
        let body = format!(
            "[engram] request {request_id} deadline ({}) exceeded — {who}",
            report.reply_by_raw
        );
        self.send_daemon_notice(report.from_id, &report.from, &body);
        true
    }
}

/// The per-PC backstop window (mails per minute).
// ADR-0390
const BACKSTOP_WINDOW: Duration = Duration::from_secs(60);

enum ReplyClose {
    Replied(ReplyOutcome),
    Failed(ReplyFailOutcome),
}

/// What one verdict call collected under the lock, for logging and the late notice outside it.
#[derive(Default)]
struct VerdictEffects {
    late: Vec<String>,
    notice_to: Option<(PeerId, String)>,
    closes: Vec<(String, String, ReplyClose)>,
    ignored: Vec<(u32, RemoteSettleError)>,
    /// Tags settled by this call — an `AlreadySettled` tag outside it was settled by an earlier call for the same mail.
    settled_here: Vec<u32>,
    /// Tags an earlier call had already settled (one final call per mail is the contract).
    second_call: Vec<u32>,
}

/// Settles one remote row and applies the reply close of a reply row (ADR-0116 decision 2's rule at verdict time) — under the messaging lock.
// ADR-0393
fn settle_one(
    ledger: &mut Ledger,
    msg_id: &str,
    node: NodeRef,
    tag: u32,
    outcome: &RemoteOutcome,
    now: Instant,
    acc: &mut VerdictEffects,
) {
    let settlement = settlement_of(outcome);
    let row = match ledger.settle_remote(msg_id, node, tag, settlement.clone(), now) {
        Ok(row) => row,
        Err(RemoteSettleError::AlreadySettled) if !acc.settled_here.contains(&tag) => {
            acc.second_call.push(tag);
            return;
        }
        Err(e) => {
            acc.ignored.push((tag, e));
            return;
        }
    };
    acc.settled_here.push(tag);
    if let Some(in_reply_to) = &row.closes {
        let close = match outcome {
            RemoteOutcome::Delivered { .. } | RemoteOutcome::Held { .. } => Some(
                ReplyClose::Replied(ledger.close_on_reply(in_reply_to, row.from_id, now)),
            ),
            RemoteOutcome::UnknownRecipient => Some(ReplyClose::Failed(
                ledger.fail_on_undeliverable_reply(in_reply_to, row.from_id),
            )),
            _ => None,
        };
        if let Some(close) = close {
            acc.closes
                .push((in_reply_to.clone(), row.from.clone(), close));
        }
    }
    if row.answered {
        acc.late.push(format!(
            "{} — {}",
            row.to,
            notice_phrase(&settlement, &row.pc_name)
        ));
        acc.notice_to = Some((row.from_id, row.from.clone()));
    }
}

pub(super) fn log_remote_capped(count: usize) {
    if count > 0 {
        tracing::warn!(
            count,
            "remote store over its cap (MAX_REMOTE_ENTRIES) — dropped the oldest entries; their late verdicts or overdue reports will be ignored (ADR-0393)"
        );
    }
}

fn remote_refused(reason: &str) -> RemoteRefusal {
    RemoteRefusal {
        code: FailCode::RemoteRefused,
        reason: reason.to_string(),
    }
}

/// Validation of an inbound mail before anything is recorded (`handle_remote_mail` doc lists the rules).
// ADR-0390
fn validate_inbound(mail: &InboundMail, meta: &SendMeta) -> Result<(), RemoteRefusal> {
    if !remote_msg_id_ok(&mail.id) {
        return Err(remote_refused(
            "mail id is empty, over 64 bytes, or not made of [A-Za-z0-9_-]",
        ));
    }
    if mail.rows.is_empty() {
        return Err(remote_refused("no recipients"));
    }
    if mail.rows.len() > MAX_REMOTE_ROWS {
        return Err(remote_refused("more than 64 recipients in one mail"));
    }
    let mut tags = std::collections::HashSet::new();
    for row in &mail.rows {
        if !tags.insert(row.tag) {
            return Err(remote_refused("duplicate row tag"));
        }
        let to = row.to.trim();
        if to.is_empty() {
            return Err(remote_refused("empty recipient"));
        }
        if row.to.len() > REMOTE_NAME_MAX_BYTES {
            return Err(remote_refused("recipient over 256 bytes"));
        }
        if to.starts_with('@') {
            return Err(remote_refused(
                "group addresses (@all, @here) reach only the sender's own PC",
            ));
        }
    }
    if meta.reply_to.is_some() && mail.rows.len() != 1 {
        return Err(remote_refused("a reply names exactly one recipient"));
    }
    if !remote_name_ok(&mail.from_name) {
        return Err(remote_refused(
            "sender name is empty, over 256 bytes, or has control characters",
        ));
    }
    if mail.from_agent_id.is_nil() {
        return Err(remote_refused("nil sender id"));
    }
    validate_inbound_contract(meta)
}

/// ★The pure contract rules, re-checked on mail from another PC (defence in depth)★ — the host runs its own entrance checks too, but no peer
///   value may reach the pipeline's debug asserts or an unbounded `created_at + reply_by`.
// ADR-0390
pub(super) fn validate_inbound_contract(meta: &SendMeta) -> Result<(), RemoteRefusal> {
    if meta.request && meta.reply_to.is_some() {
        return Err(remote_refused("request and reply_to together"));
    }
    if meta.reply_by.is_some() != meta.reply_by_raw.is_some() {
        return Err(remote_refused("reply_by without its notation"));
    }
    if meta.reply_by.is_some() && !meta.request {
        return Err(remote_refused("reply_by without request"));
    }
    if meta.reply_by.is_some_and(|d| d > MAX_REMOTE_REPLY_BY) {
        return Err(remote_refused("reply_by over 30 days"));
    }
    if meta.reply_by_raw.as_deref().is_some_and(|raw| {
        raw.is_empty() || raw.len() > 16 || !raw.bytes().all(|b| b.is_ascii_alphanumeric())
    }) {
        return Err(remote_refused("reply_by notation is not a short duration"));
    }
    if meta
        .reply_to
        .as_deref()
        .is_some_and(|r| !remote_msg_id_ok(r))
    {
        return Err(remote_refused("reply_to is not a mail id"));
    }
    if meta.to_attr.is_some() {
        return Err(remote_refused(
            "to_attr is set by the receiver, not the sender",
        ));
    }
    Ok(())
}

/// A verdict outcome → the ledger settlement (codes mapped onto the closed set, the peer's reason capped and escaped).
// ADR-0390, ADR-0393
fn settlement_of(outcome: &RemoteOutcome) -> RemoteSettlement {
    match outcome {
        RemoteOutcome::Delivered { recipient_id } => RemoteSettlement::Delivered {
            to_id: *recipient_id,
        },
        RemoteOutcome::Held { recipient_id } => RemoteSettlement::Held {
            to_id: *recipient_id,
        },
        RemoteOutcome::Refused { code, reason } => RemoteSettlement::Failed {
            code: FailCode::from_remote_code(code.as_deref()).as_str(),
            reason: reason.as_deref().map(clip_reason),
        },
        RemoteOutcome::UnknownRecipient => RemoteSettlement::Failed {
            code: FailCode::RecipientNotFound.as_str(),
            reason: None,
        },
        RemoteOutcome::NotSent(code) => RemoteSettlement::Failed {
            code: code.as_str(),
            reason: None,
        },
        RemoteOutcome::Unconfirmed => RemoteSettlement::Unconfirmed,
    }
}

/// ★Peer text shown to the sending agent★ — control characters escaped, then cut to `REMOTE_REASON_MAX_BYTES` on a character boundary.
// ADR-0390
pub(super) fn clip_reason(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars() {
        let piece: String = if c.is_control() {
            c.escape_default().collect()
        } else {
            c.to_string()
        };
        if out.len() + piece.len() > REMOTE_REASON_MAX_BYTES {
            break;
        }
        out.push_str(&piece);
    }
    out
}

/// A late verdict as one notice line — outcome and code only (ADR-0393 decision 3).
fn notice_phrase(settlement: &RemoteSettlement, pc: &str) -> String {
    match settlement {
        RemoteSettlement::Delivered { .. } => "delivered".to_string(),
        RemoteSettlement::Held { .. } => {
            format!("held on {pc} (recipient asleep, starting or busy)")
        }
        RemoteSettlement::Failed { code, .. } => format!("failed ({code})"),
        RemoteSettlement::Unconfirmed => {
            format!("outcome unknown — no answer from {pc}; it may or may not have arrived")
        }
    }
}

/// One sealed remote row → the agent's answer row: delivered → `delivered`, held → `pending`, refused / not found / not sent → `failed` + code,
///   unconfirmed → `pending`, never `failed` (ADR-0393 decision 2).
// ADR-0393
fn remote_answer_row(row: &RemoteRowView) -> RecipientResult {
    let pending = |hint: String| RecipientResult {
        to: row.to.clone(),
        status: SendStatus::Pending,
        code: None,
        hint: Some(hint),
    };
    match row.status {
        DeliveryStatus::Delivered => RecipientResult {
            to: row.to.clone(),
            status: SendStatus::Delivered,
            code: None,
            hint: None,
        },
        DeliveryStatus::RemoteHeld => pending(held_hint(&row.to, &row.pc_name)),
        DeliveryStatus::Failed => {
            let code = row
                .fail_code
                .and_then(FailCode::from_wire)
                .unwrap_or(FailCode::RemoteRefused);
            RecipientResult {
                to: row.to.clone(),
                status: SendStatus::Failed,
                code: Some(code),
                hint: Some(remote_failure_hint(
                    &row.to,
                    &row.pc_name,
                    code,
                    row.reason.as_deref(),
                )),
            }
        }
        _ => pending(unconfirmed_hint(&row.to, &row.pc_name)),
    }
}

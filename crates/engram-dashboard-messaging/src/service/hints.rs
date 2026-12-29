//! The texts a sending agent reads beside a row that is not `delivered`. Which one a row gets = `send.rs` (`send_pipeline`, `admission`), `remote.rs`
//! `remote_answer_row`, `queries.rs` `row_hint`; for a drain that did not send the letter = `pending_hint` here (from `drain.rs`
//! `DrainReport`).
// ADR-0114, ADR-0116, ADR-0231, ADR-0590
// ADR-0390, ADR-0391, ADR-0393

use super::drain::DrainReport;
use super::{FailCode, PcLink, MAX_REMOTE_ROWS, REMOTE_NAME_MAX_BYTES};
use crate::busy::BusyReason;

/// ★Common tail of same-name failure hints (ADR-0116 decision 5)★. ★No exact-id resend guidance★: same-name agents are unsupported (root removal = ADR-0115), so the id-rescue flow must not be taught
/// as policy; the sending LLM should tell the user — resending repeats the result and burns context.
const AMBIGUOUS_ESCALATION: &str = "Duplicate agent names are not supported: do NOT resend this message — tell the user, who can rename or retire one of them.";

/// The hint of a duplicate-names failure row (live and asleep layers share it; `layer` is the label a human reads). ★Count and label must point at the same layer (review fix D6-a)★: live = roster count +
/// `live` (the roster is every live session regardless of turn signal, so the label matches the facts); asleep = profile count + `saved`. One side only makes the sender read "it says two but I see one" (spec §5).
pub(super) fn ambiguous_hint(display: &str, count: usize, layer: &str) -> String {
    format!("'{display}' matches {count} {layer} agents, so the broker cannot tell which one you mean — nothing was queued. {AMBIGUOUS_ESCALATION}")
}

/// ★The lookup hint of a parked item closed by delete cleanup (spec §6 `RECIPIENT_DELETED`)★ — next action beside the code.
pub(super) fn deleted_hint() -> String {
    "The recipient was deleted while this message was still parked, so it was closed as undelivered. The name may now belong to a different agent — do not resend automatically; tell the user.".to_string()
}

/// Asleep-parking hint (spec §5 branch 3, ADR-0116 decision 1): why it is pending. ★Expiry is quiet (accepted)★: unrestored items become `expired` at the 24h TTL with **no active notice to the sender**
/// (only the response `pending` and a later `eg_messages` lookup), so the hint says so — the sending LLM must not read it as "will surely arrive".
pub(super) fn park_hint_dormant(display: &str) -> String {
    format!(
        "'{display}' is not running right now but it is a saved agent — parked; it will be delivered as one batch when that agent is restored. Nobody is notified if it expires first (24h TTL), so check with `eg_messages` if it matters."
    )
}

/// Busy hint (spec §6 ㉮①) — states the real busy reason; calling a recipient stopped after an error "in a turn" makes the sending LLM wait for a turn about to end.
// ADR-0231
pub(super) fn park_hint_busy(display: &str, reason: BusyReason) -> String {
    match reason {
        // No vendor name (ADR-0004); what can keep the sign away is said, because nothing else tells the sender.
        // ADR-0590
        BusyReason::Starting => format!(
            "'{display}' is still starting, or a question at its start waits for a person — queued; it will be delivered when it takes input. Nobody is notified if it expires first (24h TTL), so check with `eg_messages` if it matters. If this lasts although '{display}' works, its window title may be switched off."
        ),
        BusyReason::HaltedAfterError => format!(
            "'{display}' stopped after a failed turn — queued; it will be delivered after the user's next turn succeeds. Nobody is notified if it expires first (24h TTL), so check with `eg_messages` if it matters."
        ),
        BusyReason::InputsPending => format!(
            "'{display}' has user input waiting — queued; it will be delivered after the turn that handles that input ends."
        ),
        BusyReason::InTurn => format!(
            "'{display}' is mid-turn — queued; it will be delivered as one batch when that turn ends."
        ),
    }
}

/// Injection failure hint (spec §6 ㉮③).
fn park_hint_inject_failed(display: &str, err: &str) -> String {
    format!(
        "Delivery to '{display}' failed ({err}) — it stays queued and is retried on the next drain (expires after TTL)."
    )
}

/// ★Backed off from an overlapping drain — the "cannot confirm" hint (spec §6 ㉯, load-bearing)★. ★It must not read as "it did not go"★: the letter may already have been delivered in the winner's batch;
/// the sending LLM reporting "the peer did not receive it" is the misreading the spec §7 priming blocks — the real outcome is an `eg_messages{id}` lookup.
fn park_hint_overlapping(display: &str) -> String {
    format!(
        "Another send to '{display}' was draining that mailbox at the same time, so this call could not confirm delivery — it was NOT lost: it either went out with that batch or is still queued. Check `eg_messages` if you need to know which."
    )
}

/// At drain time the agent of that id was not in the roster (ADR-0309), or it restarted under the drain (ADR-0590), so it stayed in the queue.
fn park_hint_queued(display: &str) -> String {
    format!(
        "'{display}' could not be reached by this drain — it stays queued and goes out on the next occasion (appearance / idle transition / a later send's drain)."
    )
}

/// ★Choosing the `pending` hint when the drain could not send this letter (spec §6)★ — backing off (㉯) has top priority (mixed with other reasons it misleads the sender; `park_hint_overlapping`).
/// The reason is that of **this letter** (a drain's recipient is one queue id — `DrainReport`).
pub(super) fn pending_hint(display: &str, report: &DrainReport) -> String {
    if report.retreated {
        return park_hint_overlapping(display);
    }
    if let Some(err) = &report.caller_inject_error {
        return park_hint_inject_failed(display, err);
    }
    if let Some(reason) = report.gated {
        return park_hint_busy(display, reason);
    }
    park_hint_queued(display)
}

/// Mailbox-full failure row hint (no reclaim attempt — ADR-0114 decision 1).
pub(super) fn mailbox_full_hint(display: &str) -> String {
    format!(
        "'{display}' mailbox is full (100 parked messages) — nothing was queued for it; its oldest messages expire by TTL, so retry later. Other recipients were unaffected."
    )
}

/// ★Cross-PC duplicate (ADR-0391 decision 1-4)★ — unlike the local duplicate hint, the sender can fix this in one resend, so it lists the candidates.
pub(super) fn cross_pc_ambiguous_hint(display: &str, candidates: &[String]) -> String {
    format!(
        "'{display}' matches agents on several PCs ({}) — nothing was sent. Resend to exactly one of these addresses.",
        candidates.join(", ")
    )
}

/// `PEER_OFFLINE` — names the PC and the cause; there is no outbox (ADR-0390), so nothing waits to be resent.
pub(super) fn peer_offline_hint(display: &str, pc: &str, link: PcLink) -> String {
    match link {
        PcLink::Refused => format!(
            "PC '{pc}' does not list this PC's ID, so it refuses the link — nothing was sent to '{display}'. Add this PC's ID on '{pc}' (peer.add there), then send again."
        ),
        PcLink::VersionMismatch => format!(
            "PC '{pc}' runs an incompatible Engram version, so there is no link — nothing was sent to '{display}'. Update Engram on one side, then send again."
        ),
        PcLink::Connected | PcLink::Offline => format!(
            "PC '{pc}' is offline (no live link) — nothing was sent to '{display}' and nothing is queued. Send again when it is back (check peer.list)."
        ),
    }
}

pub(super) fn name_too_long_hint(display: &str) -> String {
    format!(
        "Your agent name cannot be used for mail to another PC (empty, over {REMOTE_NAME_MAX_BYTES} bytes, or with control characters) — nothing was sent to '{display}'. Rename the agent, then send again."
    )
}

/// A remote token no agent can carry — the other PC publishes and accepts names of at most `REMOTE_NAME_MAX_BYTES`.
pub(super) fn remote_token_too_long_hint(display: &str, pc: &str) -> String {
    format!(
        "No agent on PC '{pc}' can be addressed as '{display}' (over {REMOTE_NAME_MAX_BYTES} bytes) — nothing was sent for it."
    )
}

/// A row past the first `MAX_REMOTE_ROWS` to one PC in one send — the others to that PC still go.
pub(super) fn remote_rows_hint(display: &str, pc: &str) -> String {
    format!(
        "At most {MAX_REMOTE_ROWS} agents of one PC per send — nothing was sent to '{display}' on PC '{pc}'. Send to it again in a separate send (split the list)."
    )
}

/// Contract fields the other PC would refuse — refused here, per row, so the other rows to that PC still go.
pub(super) fn remote_meta_hint(display: &str, pc: &str, why: &str) -> String {
    format!(
        "This mail cannot go to PC '{pc}' ({why}) — nothing was sent to '{display}'. Fix the request / reply fields and send again."
    )
}

/// The placeholder `handle_send` returns for a remote row before `await_remote_answer` seals the answer.
pub(super) fn awaiting_hint(display: &str, pc: &str) -> String {
    format!("'{display}' is on PC '{pc}' — waiting for that PC's answer.")
}

pub(super) fn held_hint(display: &str, pc: &str) -> String {
    format!(
        "Held on PC '{pc}': '{display}' is asleep, starting or busy there — parked on that PC, to be delivered when it can take it. Nobody is notified if it expires there first (24h TTL) and no receipt follows. Ask later if it matters; resend only once it could have expired (24h), or the agent gets it twice."
    )
}

/// ★Unconfirmed (ADR-0393 decision 2)★ — must not read as "failed": the mail may have arrived.
pub(super) fn unconfirmed_hint(display: &str, pc: &str) -> String {
    format!(
        "Unconfirmed: no answer from PC '{pc}' yet for '{display}' — it may or may not have arrived. Do not resend blindly; a later notice reports the outcome if one comes, or check `eg_messages`."
    )
}

/// A failed remote row — the code's own wording; a peer's reason is shown labelled with its PC (never in a notice).
// ADR-0390
pub(super) fn remote_failure_hint(
    display: &str,
    pc: &str,
    code: FailCode,
    reason: Option<&str>,
) -> String {
    let said = reason
        .map(|r| format!(" PC '{pc}' says: \"{r}\"."))
        .unwrap_or_default();
    match code {
        FailCode::RecipientNotFound => format!(
            "No agent named '{display}' on PC '{pc}' — nothing was delivered. Its agent list here may be stale; check peer.list."
        ),
        FailCode::PeerOffline => peer_offline_hint(display, pc, PcLink::Offline),
        FailCode::BodyTooLarge => format!(
            "The message is too large to send to PC '{pc}' — nothing was sent to '{display}'. Shorten it and send again."
        ),
        FailCode::RemoteLimit => format!(
            "A limit on the way to PC '{pc}' was reached — '{display}' was not delivered. Retry later.{said}"
        ),
        _ => format!(
            "PC '{pc}' refused the mail for '{display}' ({}).{said}",
            code.as_str()
        ),
    }
}

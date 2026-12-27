//! An item onto a recipient's queue: `park_into` parks it and records it in the ledger, and `ParkPayload` is what it carries until the drain assembles
//! its envelope (`drain.rs` header). Its callers = `send.rs` `send_pipeline`, `notices.rs` `park_notice`.
//! `park_into` runs under the messaging lock (the rule = `service.rs` header); what it would log goes into `ParkSideEffects` and is logged after release.
// ADR-0103, ADR-0107, ADR-0114, ADR-0309, ADR-0393

use std::time::Instant;

use super::{
    log_evicted_transitions, transition_or_collect_evicted, EvictedTransition, MessagingState,
    SendMeta,
};
use crate::envelope::Entrance;
use crate::ledger::DeliveryStatus;
use crate::mailbox::{ParkError, ParkKind, ParkedMessage};
use crate::{NodeRef, PeerId, SenderIdentity};

pub(super) struct ParkRequest<'a> {
    pub(super) msg_id: &'a str,
    pub(super) sender_name: &'a str,
    pub(super) from: SenderIdentity,
    pub(super) entrance: Entrance,
    /// Queue key = the receiving agent id (ADR-0309).
    pub(super) recipient: PeerId,
    /// The recipient name for the ledger row (send-time snapshot — ADR-0309 decision 4).
    pub(super) recipient_name: &'a str,
    pub(super) body: &'a str,
    pub(super) kind: ParkKind,
    pub(super) meta: &'a SendMeta,
    /// ★Total delivery records this logical message will leave (round-2 review F3)★ — notice = 1, send = recipient count **including failure rows**; parking also leaves a history row (`Pending`),
    /// so the same expected count is stamped there for the lookup's truncation decision.
    pub(super) expected_rows: u16,
}

/// ★The out-of-lock facts one park left (round-6)★ — pressure reclaim happens in the lock but logging must be outside (`service.rs` header), so the caller carries this accumulator and calls `log` after release.
/// ★Count the branches separately★: reclaim reasons differ (notice pushed out by a newer notice / TTL exceeded — the clock decided first); merged, the log blurs the reason, and the TTL branch even has a
/// different ledger vocabulary (`expired` — F3).
#[derive(Debug, Default)]
pub(super) struct ParkSideEffects {
    retired_notices: Vec<String>,
    retired_expired: Vec<String>,
    evicted: Vec<EvictedTransition>,
}

impl ParkSideEffects {
    pub(super) fn log(&self, recipient: &str) {
        if !self.retired_expired.is_empty() {
            tracing::debug!(
                recipient,
                retired = self.retired_expired.len(),
                msg_ids = ?self.retired_expired,
                "park retire: TTL (mailbox PARK_TTL) already exceeded at reclaim time — the sweep (60s period) just has not collected it yet, so the ledger word is expired, not skipped (spec §5 · F3)"
            );
        }
        if !self.retired_notices.is_empty() {
            tracing::debug!(
                recipient,
                retired = self.retired_notices.len(),
                msg_ids = ?self.retired_notices,
                "park retire: notice lane cap (mailbox NOTICE_CAP) exceeded — reclaiming the oldest notice and ledger skipped (new notices are always accepted — round-6)"
            );
        }
        log_evicted_transitions(&self.evicted);
    }
}

/// `ParkRequest` → one stored item. One place assembles it so the envelope payload and TTL reference time cannot diverge per insert path (caller is just `park_into` — ADR-0125).
fn build_parked(
    req: &ParkRequest<'_>,
    payload: ParkPayload,
    now: Instant,
    admission_seq: u64,
) -> ParkedMessage {
    ParkedMessage {
        msg_id: req.msg_id.to_string(),
        envelope: payload.encode(),
        kind: req.kind,
        parked_at: now,
        admission_seq,
    }
}

/// ★The in-lock core of parking + recording ledger `pending` (shared by single send and group fan-out)★. ★Extracted as a free function★: fan-out must finish N members' decision and parking in one lock
/// span, and the lock-taking wrapper (`park_notice`) per recipient would open a "queue looks empty" window; `park_notice` stays a thin wrapper so one set of parking rules (no silent loss, payload encoding,
/// ledger recording) serves both paths.
/// ★No silent loss (ADR-0103)★: a successful park always leaves `pending` in the ledger; a cap-exceeded bounce stores nothing and leaves nothing (the caller shows it as a bounce/skip).
/// ★Ledgering of pressure reclaim (round-6, F3)★: the item this park swept out (`ParkAdmitted.retired` — message-lane debris or an old notice) moves **here** to a ledger terminal — the store is pure and this boundary
/// is the only place that knows the fact; without it a ghost pending remains (not in the queue, lookup says "waiting"). Logging material per reason goes to `effects`, logged outside the lock.
/// ★Vocabulary differs per item — TTL beats `skipped` (F3)★: default `skipped`, but because the sweep period (60 s) is shorter than the TTL (24 h) only by a gap, an item past TTL but uncollected may be
/// reclaimed; per spec §5 that is `expired`. The decision reuses mailbox's `ParkedMessage::is_expired(now)` so the TTL constant and `>=` boundary live in one place.
// ADR-0107
pub(super) fn park_into(
    st: &mut MessagingState,
    req: ParkRequest<'_>,
    now: Instant,
    effects: &mut ParkSideEffects,
) -> Result<(), ParkError> {
    let payload = ParkPayload {
        sender_name: req.sender_name.to_string(),
        from: req.from,
        entrance: req.entrance,
        body: req.body.to_string(),
        meta: req.meta.clone(),
    };
    // The admission sequence number is assigned by `park` (the store is the only assigner — mailbox comment); the value here is an ignored placeholder.
    let parked = build_parked(&req, payload, now, 0);
    let admitted = st.mailbox.park(req.recipient, parked)?;
    for m in admitted.retired {
        let expired = m.is_expired(now);
        let intended = if expired {
            DeliveryStatus::Expired
        } else {
            DeliveryStatus::Skipped
        };
        transition_or_collect_evicted(
            &mut st.ledger,
            &m.msg_id,
            req.recipient,
            intended,
            now,
            &mut effects.evicted,
        );
        match (expired, m.kind) {
            (true, _) => effects.retired_expired.push(m.msg_id),
            // ADR-0114: message-lane pressure reclaim was abolished — only notice retirement comes here. The branch stays so a future reclaim reason is not silently flattened.
            (false, ParkKind::Message) => effects.retired_notices.push(m.msg_id),
            (false, ParkKind::Notice) => effects.retired_notices.push(m.msg_id),
        }
    }
    st.ledger.record_with_expected(
        req.msg_id,
        req.sender_name,
        req.from.peer_id,
        req.recipient_name,
        Some(req.recipient),
        req.body,
        DeliveryStatus::Pending,
        now,
        req.expected_rows,
    );
    Ok(())
}

/// ★Encoding (version header since C3 review fix 4)★:
///   `<ver>\n<sender_len>\n<reply_by_len>\n<reply_to_len>\n<group_len>\n<from_agent_id>\n<from_epoch>\n<from_node>\n`
///   `<entrance>\n<flags>\n<sender><reply_by><reply_to><group><body>`
///   `<from_node>` = 64 hex digits, or `-` for this PC (ADR-0393 — the observation keeps the sender's node across parking).
///   The first 10 lines are newline-free fields (numbers/uuid/hex/short literals); the first 4 variable strings are bounded by a **length prefix** (body = the remainder, safe with newlines in body or in `reply_to`,
///   which is agent input). Length 0 = `None` (`Some("")` is already bounced by entrance validation).
/// ★Why a version tag★: used only inside the process (parking is in-memory), but an old payload meeting a changed decode could be silently misread (length field shifted, body cut). With the 1-character tag an
/// unknown version = immediate fallback → a visible degradation ("attributes lost, body only"), not misinterpretation. If v2 persists parking to disk the tag is the migration branch point.
/// ★If you change the layout, bump this value★: same-layout-different-version collapses the tag's meaning (= the layout contract of this string).
pub(super) const PARK_PAYLOAD_VERSION: &str = "4";

/// Parking payload — the minimum meta at flush injection time to assemble the envelope and emit the observation record (sender name, sender identity, entrance, raw body): an internal encoding carrying raw
/// values around the `ParkedMessage.envelope` contract. At flush it decodes → `wrap_now` assembles in the **current** format (single wrap point) and emits the observation with the sender identity (ADR-0088).
/// ★Why from/entrance are carried★: parking→flush auto-delivery is observed too (the harness must recover "who was delivered to whom" on the flush path, spec §7), so the original `SenderIdentity` and entrance
/// survive until flush. ★Why meta (reply contract) is carried (C3, load-bearing)★: a late-delivered request/reply must carry the same envelope attributes (id/type/reply-by/in-reply-to) as immediate delivery;
/// otherwise a parked request arrives plain, the receiving LLM does not know the id to reply to and only the sender gets the overdue notice (contract silently broken).
pub(super) struct ParkPayload {
    pub(super) sender_name: String,
    pub(super) from: SenderIdentity,
    pub(super) entrance: Entrance,
    pub(super) body: String,
    /// C3 reply-contract meta + C4 group label. The parsed Duration is **not restored** (the contract was opened in the ledger at send time; flush needs only the envelope attributes), so only `reply_by`'s raw notation survives.
    pub(super) meta: SendMeta,
}

impl ParkPayload {
    pub(super) fn encode(&self) -> String {
        let ent = match self.entrance {
            Entrance::Mcp => "mcp",
            Entrance::Cli => "cli",
            Entrance::Daemon => "daemon",
            Entrance::Remote => "remote",
        };
        let reply_by = self.meta.reply_by_raw.as_deref().unwrap_or("");
        let reply_to = self.meta.reply_to.as_deref().unwrap_or("");
        // The envelope `to` (frozen value) — carried so a late-delivered parked item keeps the send-moment notation (spec §1).
        let group = self.meta.to_attr.as_deref().unwrap_or("");
        let flags = if self.meta.request { "r" } else { "-" };
        let node = self
            .from
            .node
            .map_or_else(|| "-".to_string(), NodeRef::to_hex);
        format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}{}{}{}{}",
            PARK_PAYLOAD_VERSION,
            self.sender_name.len(),
            reply_by.len(),
            reply_to.len(),
            group.len(),
            self.from.peer_id,
            self.from.epoch,
            node,
            ent,
            flags,
            self.sender_name,
            reply_by,
            reply_to,
            group,
            self.body
        )
    }

    /// The inverse of encode. A broken format (impossible — our own encoding) falls back to treating everything as body (better than silent loss).
    /// ★Never panics (fix 4, load-bearing)★: called per item inside the flush batch loop; a panic drops the rest of the batch (production ends the daemon via the hook — ADR-0292) and one broken item would drag down
    /// healthy messages. Every failure path ends in an **item-level fallback**: a false length field (sum exceeds the remainder), a cut **not on a char boundary** (where `split_at` panics), or an unknown version
    /// loses the envelope attributes but sends the original as body; the batch's other items deliver normally (test: one corrupt item does not abort the batch).
    pub(super) fn decode(s: &str) -> Self {
        // splitn(11) — the last piece is not cut, so newlines inside body are preserved.
        let mut it = s.splitn(11, '\n');
        let fallback = || Self {
            sender_name: String::new(),
            from: SenderIdentity {
                peer_id: PeerId::nil(),
                epoch: 0,
                node: None,
            },
            entrance: Entrance::Cli,
            body: s.to_string(),
            meta: SendMeta::default(),
        };
        let (
            Some(ver),
            Some(sender_len),
            Some(rb_len),
            Some(rt_len),
            Some(grp_len),
            Some(id_str),
            Some(ep_str),
            Some(node_str),
            Some(ent_str),
            Some(flags),
            Some(rest),
        ) = (
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
            it.next(),
        )
        else {
            return fallback();
        };
        if ver != PARK_PAYLOAD_VERSION {
            return fallback();
        }
        let node = match node_str {
            "-" => None,
            hex => match NodeRef::from_hex(hex) {
                Some(n) => Some(n),
                None => return fallback(),
            },
        };
        // ★Enums are parsed **strictly** (round-final fix 3, load-bearing)★: an unknown entrance string used to fall silently to `Cli` and an unknown flag to "not a request" — arbitrary reinterpretation (not a fallback):
        //   the observation records a different entrance, or a request arrives plain without id/reply-by (contract break). A value outside the vocabulary is evidence of damage → the same item-level fallback as length damage.
        let (Some(entrance), Some(request)) = (parse_entrance(ent_str), parse_request_flag(flags))
        else {
            return fallback();
        };
        let (Ok(sender_len), Ok(rb_len), Ok(rt_len), Ok(grp_len), Ok(agent_id), Ok(epoch)) = (
            sender_len.parse::<usize>(),
            rb_len.parse::<usize>(),
            rt_len.parse::<usize>(),
            grp_len.parse::<usize>(),
            id_str.parse::<PeerId>(),
            ep_str.parse::<u32>(),
        ) else {
            return fallback();
        };
        let Some(total) = sender_len
            .checked_add(rb_len)
            .and_then(|v| v.checked_add(rt_len))
            .and_then(|v| v.checked_add(grp_len))
        else {
            return fallback();
        };
        if rest.len() < total {
            return fallback();
        }
        let cut1 = sender_len;
        let cut2 = cut1 + rb_len;
        let cut3 = cut2 + rt_len;
        let cut4 = cut3 + grp_len;
        if !rest.is_char_boundary(cut1)
            || !rest.is_char_boundary(cut2)
            || !rest.is_char_boundary(cut3)
            || !rest.is_char_boundary(cut4)
        {
            return fallback();
        }
        let (sender, tail) = rest.split_at(cut1);
        let (reply_by, tail) = tail.split_at(rb_len);
        let (reply_to, tail) = tail.split_at(rt_len);
        let (group, body) = tail.split_at(grp_len);
        Self {
            sender_name: sender.to_string(),
            from: SenderIdentity {
                peer_id: agent_id,
                epoch,
                node,
            },
            entrance,
            body: body.to_string(),
            meta: SendMeta {
                request,
                reply_by_raw: (!reply_by.is_empty()).then(|| reply_by.to_string()),
                reply_by: None,
                reply_to: (!reply_to.is_empty()).then(|| reply_to.to_string()),
                to_attr: (!group.is_empty()).then(|| group.to_string()),
            },
        }
    }
}

/// Pairs with the literal in `encode`; when entrance kinds increase fix both (if they diverge a normal payload falls back — the round-trip test catches it).
fn parse_entrance(s: &str) -> Option<Entrance> {
    match s {
        "mcp" => Some(Entrance::Mcp),
        "cli" => Some(Entrance::Cli),
        "daemon" => Some(Entrance::Daemon),
        "remote" => Some(Entrance::Remote),
        _ => None,
    }
}

fn parse_request_flag(s: &str) -> Option<bool> {
    match s {
        "r" => Some(true),
        "-" => Some(false),
        _ => None,
    }
}

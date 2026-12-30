//! What the host's peer module and this crate hand each other for mail between PCs: the listed PCs, the port, the mails, their outcomes, and the limits on
//! names, ids, rows and deadlines. What is done with them = `remote.rs`, `send.rs`, `addressing.rs`.
//! The port's methods are called only with the messaging lock released (`service.rs` header).
// ADR-0390, ADR-0391, ADR-0393

use std::time::Duration;

use super::{FailCode, SendMeta};
use crate::{NodeRef, PeerId, SenderIdentity};

/// ★Remote name rule★ — an agent name that may travel to another PC: non-empty, at most `REMOTE_NAME_MAX_BYTES`, no control characters.
///   Agent names have no local cap, so the sender checks its own name (`NAME_TOO_LONG`), the receiver checks the frame's, and the host's
/// directory publisher omits names that break it.
// ADR-0390
pub fn remote_name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= REMOTE_NAME_MAX_BYTES && !name.chars().any(char::is_control)
}

pub const REMOTE_NAME_MAX_BYTES: usize = 256;

/// Rows per inbound mail (`InboundMail::rows`).
// ADR-0390
pub const MAX_REMOTE_ROWS: usize = 64;

/// Cap of a peer's refusal reason as this PC shows it.
// ADR-0390
pub const REMOTE_REASON_MAX_BYTES: usize = 512;

/// ★One PC this daemon lists (trusted)★, as the host's peer module sees it at snapshot time.
// ADR-0391
#[derive(Debug, Clone)]
pub struct RemotePc {
    pub node: NodeRef,
    /// This PC's name for it — unique ignoring case, no `@`; matched by `name@pc`.
    pub name: String,
    pub link: PcLink,
    /// ★The read-only copy of its agent directory★ — `None` = unknown this run (no copy since this daemon started): such a PC is not
    ///   counted for bare names (write `name@pc` to reach it). `Some` (possibly empty) = known, connected or not.
    pub directory: Option<Vec<DirectoryEntry>>,
}

/// One row of a directory copy (live or asleep — resolution treats them alike; the PC resolves its own layers).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryEntry {
    pub id: PeerId,
    pub name: String,
}

/// The link state of a listed PC — anything but `Connected` makes its rows `PEER_OFFLINE` at once, with a hint naming the cause.
// ADR-0390
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PcLink {
    Connected,
    Offline,
    /// That PC refuses this PC's link — it does not list this PC's ID.
    Refused,
    VersionMismatch,
}

/// ★Host port for mail to and from other PCs (the daemon's peer module)★. ★Out-of-lock call contract★ like `DeliveryPort`.
// ADR-0390, ADR-0393
pub trait RemoteDeliveryPort: Send + Sync {
    /// ★Non-blocking★: hands one mail to one PC (its rows only) and returns. ★Verdict contract★: exactly one final
    ///   `MessagingService::handle_remote_verdict` call per mail — including "not sent" (`RemoteOutcome::NotSent`) and "no answer"
    /// (`RemoteOutcome::Unconfirmed`); tags that call leaves out are settled `Unconfirmed` by the kernel, and a mail with no call at all stays
    /// unconfirmed until its remote entry ages out (`ledger::REMOTE_VERDICT_HORIZON`). The host's transport deadline is
    /// `ledger::REMOTE_TRANSPORT_DEADLINE`; on the receiving side it drops an inbound mail past that deadline instead of running it late,
    /// counted from the mail's arrival on the receiving PC (the PCs share no clock; transit sits inside the overdue grace margin).
    fn enqueue(&self, mail: OutboundMail);
    /// Best-effort and ★non-blocking★ (called from the sweep task; a blocking adapter stalls the TTL / BUSY sweep): tells `node` that its
    /// request `request_id` is overdue here (lost if the link is down).
    fn send_reply_overdue(&self, node: NodeRef, request_id: &str);
    /// ★Is this id an agent of this PC★ — every profile and live session, live shells included (not the mail-eligible set): an inbound
    ///   sender id that is also local is refused (a copied data folder).
    fn is_local_agent_id(&self, id: PeerId) -> bool;
}

/// One mail to one PC — what `RemoteDeliveryPort::enqueue` receives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundMail {
    pub id: String,
    pub node: NodeRef,
    pub from: SenderIdentity,
    pub sender_name: String,
    pub rows: Vec<OutboundRow>,
    pub body: String,
    /// `request` / `reply_by_raw` / `reply_to` as validated by the sender's entrance (`to_attr` is never set).
    pub meta: SendMeta,
}

/// ★`tag` = the row index of the send, frozen on the ledger row★ — the verdict is matched by it, never by the notation. `to` = the name or
///   id on that PC (`@pc` stripped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboundRow {
    pub tag: u32,
    pub to: String,
}

/// One row's outcome reported by the host for a mail it was handed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRowVerdict {
    pub tag: u32,
    pub outcome: RemoteOutcome,
}

// ADR-0393
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteOutcome {
    Delivered {
        recipient_id: PeerId,
    },
    /// Parked on that PC (recipient asleep, starting or busy).
    Held {
        recipient_id: PeerId,
    },
    /// Refused by that PC; `code` is mapped onto the closed set (`FailCode::from_remote_code`), `reason` is capped.
    Refused {
        code: Option<String>,
        reason: Option<String>,
    },
    UnknownRecipient,
    /// ★Not handed to that PC★ — `PEER_OFFLINE` (no live link, or dropped before sending), `REMOTE_LIMIT` (in-flight cap), `BODY_TOO_LARGE`.
    NotSent(FailCode),
    /// ★No outcome will come★ — the transport deadline passed, or the link dropped after the mail was handed over (it may have arrived).
    Unconfirmed,
}

/// One inbound mail, decoded by the host (the sender's node is the link's, not a frame field).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundMail {
    pub id: String,
    pub from_agent_id: PeerId,
    /// The sending daemon's claim — the link authenticates the PC, not the agent name.
    pub from_name: String,
    pub rows: Vec<InboundRow>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundRow {
    pub tag: u32,
    pub to: String,
}

/// ★Per-row result of the remote entrance★ — `tag` echoes the request row; two rows that resolve to one local agent (an id and a name)
///   share one delivery and the same outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRowResult {
    pub tag: u32,
    pub outcome: InboundOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboundOutcome {
    Delivered {
        recipient_id: PeerId,
    },
    Held {
        recipient_id: PeerId,
    },
    /// `RECIPIENT_AMBIGUOUS` · `MAILBOX_FULL` · `REQUEST_CAPACITY` (the receiver's own row codes).
    Refused(FailCode),
    UnknownRecipient,
}

/// ★Whole-frame refusal by the remote entrance★ — `code` is `REMOTE_REFUSED` (validation, a local sender id, id collision) or `REMOTE_LIMIT`
///   (backstop, body cap); `reason` is this daemon's text, at most `REMOTE_REASON_MAX_BYTES`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRefusal {
    pub code: FailCode,
    pub reason: String,
}

/// ★Inbound limits, one value injected by the host★ (ready for a later settings system): the per-PC backstop against a broken peer daemon
///   and the body re-check. No per-agent or per-pair limit.
// ADR-0390
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteLimits {
    pub mails_per_minute: usize,
    pub max_body_bytes: usize,
}

/// ★A mail id another PC may use★ — 1–`MAX_REMOTE_MSG_ID_BYTES` bytes of `[A-Za-z0-9_-]` (the `new_msg_id` family, `m-` + base36). It is logged and
///   stored per row, so its size and characters are bounded.
// ADR-0390
pub fn remote_msg_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_REMOTE_MSG_ID_BYTES
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub const MAX_REMOTE_MSG_ID_BYTES: usize = 64;

/// The longest reply deadline accepted from another PC — the same 30 days as this PC's own entrance (`created_at + reply_by` must not overflow).
// ADR-0390
pub const MAX_REMOTE_REPLY_BY: Duration = Duration::from_secs(30 * 24 * 60 * 60);

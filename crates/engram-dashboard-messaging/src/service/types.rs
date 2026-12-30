//! What a send takes and answers (the reply-contract fields, the rows, the failure codes, the bounces) and the ports the host plugs in, with the agents
//! they name. For mail between PCs = `remote_types.rs`, the lookups' views = `queries.rs`, which addresses a send may resolve to =
//! `addressing.rs` `ResolveScope`. The reply class every `FailCode` needs = `send.rs` `reply_disposition`; the gate `is_agent_live` serves = `notices.rs`
//! `handle_profile_deleted`; the presses of the doorbell = `service.rs` (`ring_or_defer`, `request_flush`).
// ADR-0101, ADR-0103, ADR-0110, ADR-0111, ADR-0114, ADR-0115, ADR-0116, ADR-0121, ADR-0309

use std::time::Duration;

use super::RemotePc;
use crate::envelope::{DeliveryObservation, EnvelopeFields, EnvelopeFormat};
use crate::PeerId;

/// ★Carries both the raw notation and the parsed value★: the envelope `reply-by` must show the sender's notation (`"10m"`, spec §1), while the ledger
/// needs a `Duration` for the absolute deadline (spec §3); carrying one forces re-rendering and the notation drifts (`60m` → `1h`).
/// ★`Default` = notification★: all fields inactive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SendMeta {
    pub request: bool,
    /// The deadline notation as the sender wrote it (`"10m"`); the envelope `reply-by` value. Only meaningful for `request`.
    pub reply_by_raw: Option<String>,
    /// The parsed deadline — absolute deadline = send time + this. If raw is Some, this must be Some.
    pub reply_by: Option<Duration>,
    pub reply_to: Option<String>,
    /// ★The envelope `to` attribute (spec §1, ADR-0111)★: if `Some`, used as is — the canonical names of accepted explicit targets + `@`address tokens
    /// (not expanded), joined in input order (`"@all,carol"`).
    /// ★Exposed only when 2 or more recipients were accepted★ (counted at acceptance, not by `delivered` — that is fixed later at injection).
    /// ★Rides on `SendMeta`★ because a parked item must carry the same envelope when delivered late (assembled at injection, same reason as
    /// request/reply_to); a separate axis would make two flush paths.
    /// ★The entrance does not fill it★: `handle_send` fixes it once after every acceptance decision (debug_assert) so all envelopes of a send carry the same `to`.
    // ADR-0111
    pub to_attr: Option<String>,
}

impl SendMeta {
    /// The attributes this send puts on the envelope (spec §1 — only fields that change behavior). Send argument `reply_to` appears as `in-reply-to`.
    /// ★`id` only on a request★: an id on a notification/reply makes the receiving LLM wonder whether to reply (spec §1, ADR-0103 decision 1).
    /// `pub` so host entrance tests assert "validated arguments → envelope" without re-implementing the assembly rules.
    pub fn envelope_fields(&self, msg_id: &str) -> EnvelopeFields {
        EnvelopeFields {
            id: self.request.then(|| msg_id.to_string()),
            msg_type: self.request.then(|| "request".to_string()),
            reply_by: if self.request {
                self.reply_by_raw.clone()
            } else {
                None
            },
            in_reply_to: self.reply_to.clone(),
            to: self.to_attr.clone(),
        }
    }
}

/// The send result for one recipient (an element of spec §6 `results[]`; the entrance converts it to wire JSON). One recipient = one row — duplicates
/// were folded at resolution (spec §5 ④).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipientResult {
    /// Recipient notation — the token the sender wrote (trimmed only, ADR-0101); an `@all` expansion yields the roster name.
    pub to: String,
    pub status: SendStatus,
    /// The failure code, required when `Failed` (spec §6). `None` otherwise.
    pub code: Option<FailCode>,
    /// Self-correction hint (parking reason · failure reason). `None` for `Delivered`.
    pub hint: Option<String>,
}

/// The outcome vocabulary for one recipient (spec §6 — `delivered|pending|failed`). `skipped` left this vocabulary (ADR-0111 decision 3); the ledger's
/// terminal `skipped` is a different axis and remains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendStatus {
    /// Actually injected — ledger `delivered` (ADR-0104 actual injection time).
    Delivered,
    /// Parked — ledger `pending`.
    Pending,
    /// ★Failure for that recipient only (ADR-0111 decision 3)★ — the others are still delivered (partial progress).
    Failed,
}

/// Per-recipient failure code (spec §6 row code — a **different axis** from the send-level bounce code).
/// ★A new code★: list it in `ALL` (else a stored one cannot be read back) and decide its reply class in `reply_disposition` — unlisted there, a
/// reply failing with it silently leaves the replier's contract open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailCode {
    /// ★A name in neither the roster nor the profiles★ (ADR-0116 decision 1). An asleep session is `pending`, not this; a live peer with no structured output
    /// is injected immediately once its program takes input (decision 7, ADR-0590). ★Do not revive `RecipientUnreachable`★ — no state for it to point at; needs a new decision first.
    // ADR-0116
    RecipientNotFound,
    /// Two or more agents share the name (ADR-0114 decision 4). ★Same code in any layer★: duplicate roster names and the asleep layer (two profiles
    /// deriving one name) alike (ADR-0116 decision 1). ADR-0115 (spawn name uniqueness) will make it a dead letter.
    RecipientAmbiguous,
    /// The recipient's message-lane mailbox (100 items) is full — immediately, no reclaim attempt (ADR-0114 decision 1).
    MailboxFull,
    /// The recipient's reply contract cannot be opened (open limit 512, ADR-0108). Nothing is delivered either — tracking replies is the point of a request (ADR-0114).
    RequestCapacity,
    /// ★The recipient profile was deleted while the item waited parked★ (ADR-0116 decision 3). ★Never appears in the send response★ (spec §6): at send time it was
    /// `pending`; delete cleanup stamps it afterward, so the sender first sees it in an `eg_messages{id}` lookup. Differs from `RecipientNotFound` in timing —
    /// the sender must tell "wrote the name wrong" from "waited and the peer was deleted" (different resend decision).
    // ADR-0116
    RecipientDeleted,
    /// ★The recipient's PC has no live link★ (also: the link dropped before the mail was handed to it) — nothing was sent; there is no outbox,
    ///   so the sender resends when the PC is back.
    // ADR-0390, ADR-0393
    PeerOffline,
    /// A limit on the way to another PC: the receiver's per-PC backstop or body re-check, or this PC's in-flight cap to that PC.
    // ADR-0390
    RemoteLimit,
    /// The other PC refused the mail (validation, permission, id collision) — also any verdict code outside the closed set.
    // ADR-0390
    RemoteRefused,
    /// ★The sending agent's own name breaks the remote name rule★ (`remote_name_ok`) — the receiver would refuse it, so nothing is sent.
    // ADR-0390
    NameTooLong,
    /// The encoded mail to that PC would exceed the link's frame cap — that PC's rows fail, the link stays up.
    // ADR-0390
    BodyTooLarge,
}

impl FailCode {
    pub(super) const ALL: [FailCode; 10] = [
        FailCode::RecipientNotFound,
        FailCode::RecipientAmbiguous,
        FailCode::MailboxFull,
        FailCode::RequestCapacity,
        FailCode::RecipientDeleted,
        FailCode::PeerOffline,
        FailCode::RemoteLimit,
        FailCode::RemoteRefused,
        FailCode::NameTooLong,
        FailCode::BodyTooLarge,
    ];

    /// The wire code string (stable contract — the sending LLM branches on it, spec §6).
    pub fn as_str(self) -> &'static str {
        match self {
            FailCode::RecipientNotFound => "RECIPIENT_NOT_FOUND",
            FailCode::RecipientAmbiguous => "RECIPIENT_AMBIGUOUS",
            FailCode::MailboxFull => "MAILBOX_FULL",
            FailCode::RequestCapacity => "REQUEST_CAPACITY",
            FailCode::RecipientDeleted => "RECIPIENT_DELETED",
            FailCode::PeerOffline => "PEER_OFFLINE",
            FailCode::RemoteLimit => "REMOTE_LIMIT",
            FailCode::RemoteRefused => "REMOTE_REFUSED",
            FailCode::NameTooLong => "NAME_TOO_LONG",
            FailCode::BodyTooLarge => "BODY_TOO_LARGE",
        }
    }

    pub(super) fn from_wire(code: &str) -> Option<FailCode> {
        Self::ALL.into_iter().find(|c| c.as_str() == code)
    }

    /// ★A refused row's code from another PC, mapped onto the closed set★ — anything else (or none) becomes `REMOTE_REFUSED`, so a peer
    ///   cannot make this daemon report a code it never defined for that case.
    // ADR-0390
    pub fn from_remote_code(code: Option<&str>) -> FailCode {
        match code.and_then(Self::from_wire) {
            Some(
                c @ (FailCode::RemoteLimit
                | FailCode::RecipientAmbiguous
                | FailCode::MailboxFull
                | FailCode::RequestCapacity
                | FailCode::RemoteRefused),
            ) => c,
            _ => FailCode::RemoteRefused,
        }
    }
}

/// ★Send-level bounce (spec §5·§6 `{status:"error", code, hint}`)★ — only problems that cannot be split per recipient. ★Layering (ADR-0114 decision 3)★:
/// absence of a name = runtime state → per-recipient failure row; an `@`address error (nonexistent syntax, mistyped group) = something the sender must
/// fix → whole bounce. `INVALID_SEND_ARGS` and `BODY_TOO_LARGE` are bounced by the entrance before reaching the service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendReject {
    /// An `@address` other than `@all` / `@here` (or an `@` rule violation) → `GROUP_NOT_FOUND`; a whole bounce even with a mixed `to` (no half-success).
    GroupNotFound { name: String },
    /// The final recipient set (expansion ∪ explicit) is empty → `GROUP_EMPTY` (ADR-0114 decision 3); e.g. `["@all"]` with the sender as sole survivor.
    GroupEmpty,
    /// ★The message id already exists in the ledger★ (history or request tracking; practically impossible, 36^8 space). ★No-side-effect guarantee★: the id check
    /// is the first side-effect point, so on this value nothing was delivered, parked or recorded — the caller can retry with a new id.
    IdCollision,
}

/// ★Injection receipt (ADR-0110 decision 2)★ — the 4-field value `DeliveryPort` returns to prove the envelope bytes were written; pure scalars so this
/// crate need not know the host type. `msg_uuid` = replay-dedup key the recipient session assigned to this user turn; `epoch` = the incarnation that
/// **executed** the write (the session's own, not a resolution-time snapshot). ★`bytes_written` is not a short-write
/// detector★: on success it equals `bytes_requested`; completeness is Ok/Err (`DeliveryObservation::is_delivered`). ADR-0088 correlation.
// ADR-0110
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InjectReceipt {
    /// Byte count of the logical message the injection requested (envelope string length).
    pub bytes_requested: usize,
    pub bytes_written: usize,
    pub msg_uuid: uuid::Uuid,
    pub epoch: u32,
}

/// Why `DeliveryPort::inject` did not deliver.
// ADR-0590
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectError {
    /// The agent runs as another incarnation than the one asked for; nothing was written. No delivery attempt: it leaves no observation record.
    Replaced,
    /// Unreachable (no session of that id) or the write failed.
    Failed(String),
}

/// ★Control-plane port (ADR-0110 decision 3; the port lives in the lib, the adapter in the host)★ — the two things the service asks the host control
/// plane: ① the envelope format to use now ② recording a delivery observation. ★Fail-open★: both are optional — the format has a default (Xml) and
/// observation is a no-op in the production daemon; delivery goes through even if the implementation does nothing. ★Out-of-lock call contract★: same as
/// `DeliveryPort` — called only with the messaging lock released.
// ADR-0110
pub trait ControlPlanePort: Send + Sync {
    /// The envelope format to assemble with now (host global state, switchable at runtime, ADR-0096).
    fn envelope_format(&self) -> EnvelopeFormat;
    /// Records one delivery-boundary observation to the host sink (ADR-0088).
    fn record_delivery(&self, obs: DeliveryObservation);
}

/// The delivery-boundary seam (ADR-0012) — the service crosses this instead of calling the host agent directly, so headless tests verify branches, flush and
/// sweep deterministically (FakeDeliveryPort); production = host-owned `messaging_host::ManagerDeliveryPort` (ADR-0110 decision 3).
/// ★Out-of-lock call contract★: methods are called only with the messaging lock **released** (`service.rs` header), so implementations may take other locks.
pub trait DeliveryPort: Send + Sync {
    /// Injects the finished envelope bytes into the recipient (a write to its stdin). `Err` = not delivered; the upper layer parks.
    /// ★Contract = the recipient receives this and starts processing it★: what submits it (some recipients buffer input and wait for a submit signal) is
    /// host-adapter knowledge — branching on recipient kind here would make the kernel know the host (ADR-0110). ★Do not append a submit character to the
    /// envelope★ (content vs channel act).
    /// ★Only into the incarnation `epoch`★ — the one the gate was asked about: another one can be starting, and a letter written then stands unsubmitted or answers
    /// a question. It refuses with `InjectError::Replaced`, nothing written; the comparison and the whole write (text, pause, submit) use the same session.
    /// ★This binds the single write, not the letter★: the address stays the agent (ADR-0111 decision 6, ADR-0101), so the drain queues the refused letter again and the next
    /// drain asks about the incarnation it finds then. Do not drop a letter because its incarnation is gone.
    /// ★Replaced means that a later `live_agents` shows another incarnation, or none★ — both must read the same sessions, or the drain rings for ever.
    // ADR-0111, ADR-0590
    fn inject(&self, to_id: PeerId, epoch: u32, bytes: &[u8])
        -> Result<InjectReceipt, InjectError>;

    /// ★Roster = every agent that currently has a process attached (`Running`|`Exiting`)★ — a snapshot of (name, id, epoch, turn_signal), shared by resolve,
    /// flush (appearance/epoch-change detection), `@`address expansion and the entrance decision.
    /// ★Turn observability is not an eligibility condition (ADR-0116 decisions 1·7)★: terminal/console-mode sessions stay in. ★One more axis — what the input is
    /// interpreted as★: the host removes the class that executes letters without reading them (shells). ★Do not merge the two and revert to "list = every live
    /// session"★ — a shell would execute the envelope as a command.
    /// ★Not "is in the session list"★: a session stays in the map until the reaper collects it, so existence alone misclassifies a just-exited agent as a
    /// delivery target instead of asleep; the real-adapter sealing test is canonical (mutation measurement found it undefended).
    // ADR-0116
    fn live_agents(&self) -> Vec<LiveAgent>;

    /// ★Entrance decision source: a one-shot snapshot★ (spec §5, ADR-0116): called exactly once per send. ★One verb, not two lookups★: splitting lets the list
    /// change between them and each recipient see a different world (ADR-0111 decision 2); one verb makes the adapter guarantee "1 session snapshot + 1 profile"
    /// structurally. ★Adapter contract (breaking it misclassifies silently)★:
    ///   - `roster` = the same predicate as `live_agents()` (`Running|Exiting` + readers of letters; no capability condition), from the same single
    ///     `list_agents()` snapshot — taking it twice revives TOCTOU and per-session locks.
    ///   - `dormant` = (id, canonical name) of profiles whose session is not alive; id = profile id (= session id when relaunched); name derived by the same rule
    ///     as a live session or a name-addressed recipient cannot be found. Duplicates are not folded (two of one name stay two).
    // ADR-0116, ADR-0309
    fn addressing_sources(&self) -> AddressingSources;

    /// ★Is this id's session alive right now★ (`Running`|`Exiting`, the roster's state predicate; mail eligibility not checked). Exists for the delete-cleanup
    /// gate (spec §5, ADR-0116 decision 3): id axis for rename immunity — rationale canonical in the `handle_profile_deleted` doc; profile id = session id.
    /// ★Not `addressing_sources().roster`★ (send-purpose snapshot that also drags in the profile list and name derivation). ★Not `live_agents()`★: that is the recipient
    /// list, missing alive sessions filtered out by mail eligibility (shells) — their pending contracts (a CLI request from a shell) would be closed as failures.
    // ADR-0116 (decision 3), review fix D1
    fn is_agent_live(&self, id: PeerId) -> bool;
}

/// ★The entrance decision source snapshot★ (spec §5, ADR-0116) — the output of `DeliveryPort::addressing_sources`. `roster` and `dormant` are facts at one moment and
/// must be consistent: `dormant` = profiles with no session in `roster` (empty intersection); the adapter guarantees it, the service assumes it.
#[derive(Debug, Default, Clone)]
pub struct AddressingSources {
    /// **The only source `@here` looks at** (spec §4); `@all` looks here plus `dormant` (ADR-0121 decision 1).
    pub roster: Vec<LiveAgent>,
    /// ★Duplicates are not folded★ — input of the duplicate-name decision (a shared name → `RECIPIENT_AMBIGUOUS`). `@all` expands by id, so each gets its own row
    /// (ADR-0309, TRD S29 §4 X1).
    pub dormant: Vec<DormantAgent>,
    /// ★The listed PCs and their directory copies, from the host's peer module in the same snapshot call★ — read only by `ResolveScope::All`.
    ///   Empty = no other PC (every resolution stays local). `@all` / `@here` never expand to these.
    // ADR-0391
    pub pcs: Vec<RemotePc>,
}

/// ★Flush doorbell seam (C2 review fix 11)★ — hands "flush this agent's parking queue now" to another thread. Production = a non-blocking enqueue onto the
/// flush channel (host `messaging_host.rs` `ChannelIdleNotifier`).
/// ★Why (ADR-0125)★: inject is a blocking child-stdin write; making the send path (a tokio worker handling an MCP/HTTP request) also push other people's queues
/// lets one blocked pipe eat request handling. The sender draining its own target's queue is the normal path (ADR-0125 decision 1), so the doorbell only carries
/// queues the send's own drain could not empty: a backed-off drain's deferral marker, idle transition, the end of a start, re-appearance, a recipient that restarted during
/// the drain or was asleep in the sender's snapshot. ★Contract★: `request_flush` is non-blocking.
/// ★Unwired fallback★: an assembly without the doorbell (experiment bin, unit tests) flushes **inline** (fail-open); production always plugs it in (lib.rs).
pub trait FlushTrigger: Send + Sync {
    /// Duplicate requests are folded by the consumer (coalescing).
    fn request_flush(&self, id: PeerId);
}

#[derive(Debug, Clone)]
pub struct LiveAgent {
    pub id: PeerId,
    pub name: String,
    pub epoch: u32,
    /// ★Can the turn boundary be observed — does the idle gate hold for this recipient (ADR-0116 decision 7, load-bearing)★.
    /// `true` (structured-output backend) → ask `BusyGate` before injecting and park if busy. `false` (terminal/console) → ask it only whether the program still starts
    /// (ADR-0590): once started, that CLI has its own input queue. So this value decides **only timing, not membership**. ★It does not decide order★ (ADR-0121 decision 2, ADR-0125): "ready to receive" is not "in what order".
    // ADR-0116, ADR-0121, ADR-0590
    pub turn_signal: bool,
}

/// One asleep agent — a profile with no live session (spec §5 branch 3). `id` = profile id = the session id when relaunched; a reply contract to an asleep
/// recipient carries it from the moment it is opened (ADR-0309 decision 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DormantAgent {
    pub id: PeerId,
    pub name: String,
}

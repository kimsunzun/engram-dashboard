//! Transport-neutral connection core (ConnectionCore) — ADR-0020 Stage 1.
//!
//! Input is `AgentCommand`; output leaves only as `Outbound` through an `OutboundSink`. The module knows nothing of
//! TcpStream/tungstenite/the frame codec; an adapter (`agent_conn::FrameOutboundSink`) implements the sink.
//!
//! ★Invariants R1~R7 (ADR-0020) must hold★: R1 Ack→replay→ReplayComplete FIFO (kept by `handle_subscribe`); R6 close on
//! saturation is carrier-specific, so the sink implementation interprets `SinkError`.
//!
//! The status fanout (lease/profile broadcast) goes through `crate::conn_port::FrameFanout`, not the per-conn reply (ADR-0129).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::commands::{
    blank_program_refusal, create_and_start, created_but_not_started, CreateRefused, Created,
    NewAgent, NewAgentAttach, NewLaunch, MISSING_HARNESS,
};
use engram_dashboard_agent::harness_lookup::{door_ids, unknown_id_text, HarnessLookup};
use engram_dashboard_agent::launch::{notice_row, Notice};
use engram_dashboard_agent::manager::RenameOutcome as CoreRenameOutcome;
use engram_dashboard_agent::manager::{launch_budget, AgentManager};
use engram_dashboard_agent::manager::{Activated, LaunchOrigin, NoticeDelivery};
use engram_dashboard_agent::profile::RestoreReport as CoreRestoreReport;
use engram_dashboard_agent::profile::SpawnMode;
use engram_dashboard_agent::profile::{Reparent, KEPT_CHILDREN_REFUSAL, KEPT_PARENT_REFUSAL};
use engram_dashboard_agent::queued_input::{ListedRow, ListedState, QueuedListing};
use engram_dashboard_agent::types::{
    AgentId, AgentInfo as CoreAgentInfo, AgentStatus as CoreStatus, CancelError, InputOrigin,
    OutputSink, PtyError, ReplayKind, SinkId, SubscribeReply,
};
// Production never picks the user's shell: `SpawnByCwd` runs the harness or program it is sent (none = `MISSING_HARNESS`); only test
//   fixtures spawn the default shell.
#[cfg(test)]
use engram_dashboard_platform::shell::default_shell;

use engram_dashboard_agent::backend::usage_vendor_key as vendor_key_of_word;
use engram_dashboard_agent::commands::{create_mode, store_command_error, store_error_reason};
use engram_dashboard_agent::failure::AgentFailureKind as CoreFailureKind;
use engram_dashboard_agent::persistence::PROFILES_FILE;
use engram_dashboard_agent::profile::StoreError;
use engram_dashboard_agent::profile::{
    fold_harness_id, AgentLaunch as CoreSpawnCommand, AgentOutputFormat as CoreAgentOutputFormat,
    AgentProfile as CoreProfile, RestartPolicy as CoreRestartPolicy,
    RestoreOutcome as CoreRestoreOutcome,
};
use engram_dashboard_agent::runtime::snapshot::{
    EntryState, RuntimeSnapshot as CoreRuntimeSnapshot,
};
use engram_dashboard_agent::types::{
    Capabilities as CoreCaps, DeliveredCopy as CoreDeliveredCopy, DropCause as CoreDropCause,
    OutputChunk as CoreOutputChunk, OutputEvent as CoreOutputEvent,
    QueuedInputEvent as CoreQueuedInputEvent, ToolCategory as CoreToolCategory,
    ToolOutcome as CoreToolOutcome, TurnOutcome as CoreTurnOutcome,
};
use engram_dashboard_agent::usage::UsageVendorKey;

use engram_dashboard_protocol::{
    AgentBackendKind as WireBackendKind, AgentCommand, AgentEvent,
    AgentFailureKind as WireFailureKind, AgentInfo as WireAgentInfo,
    AgentOutputFormat as WireAgentOutputFormat, AgentProfile as WireProfile,
    AgentSpawnCommand as WireSpawnCommand, Capabilities as WireCaps,
    ControlCaps as WireControlCaps, DeliveredCopy as WireDeliveredCopy, DropCause as WireDropCause,
    EnvelopeFormat as WireEnvelopeFormat, InputCaps as WireInputCaps, ModelCaps as WireModelCaps,
    OutputCaps as WireOutputCaps, OwnerToken as WireOwnerToken,
    QueuedInputCancel as WireQueuedInputCancel, QueuedInputEvent as WireQueuedInputEvent,
    QueuedInputRow as WireQueuedInputRow, RequestId, RequestIdAt,
    RestartPolicy as WireRestartPolicy, RestoreOutcome as WireRestoreOutcome, RestoreReport,
    RuntimeAdapterEntry, RuntimeEntry, RuntimeSnapshot as WireRuntimeSnapshot, RuntimeState,
    SessionCaps as WireSessionCaps, SnapshotChunk as WireSnapshotChunk, SpawnDelivery,
    StructuredEvent as WireStructuredEvent, SubscribeAction, ToolCategory as WireToolCategory,
    ToolOutcome as WireToolOutcome, TurnOutcome as WireTurnOutcome, PROTOCOL_VERSION,
};

use tokio::sync::watch;

use crate::command_delivery::{CommandDeliveries, LocalCommands, OutcomeLanding};
use crate::command_roster::CommandRoster;
use crate::conn_port::{ConnId, FrameFanout};
use crate::control::registry::ControlRegistry;
use crate::peer_state::PeerStateHub;
use crate::usage_service::book::RequestKind;
use crate::usage_service::UsageService;
use engram_dashboard_command::{
    CommandDecl, CommandEnvelope, CommandError, CommandReply, ErrorCode, OwnerToken,
};
use engram_dashboard_messaging::envelope::EnvelopeFormat as CoreEnvelopeFormat;
use serde_json::value::RawValue;

// ── OutboundSink seam (follows the grain of the ADR-0003 OutputSink) ──────────────────────────────

/// The carrier-neutral unit of sending (Text/Binary/Close); control is still an unencoded `AgentEvent` — the adapter encodes.
///
/// `Box<AgentEvent>` avoids clippy `large_enum_variant` (~272B vs 24B); the control path is not hot. Build via `Outbound::event()`.
#[derive(Debug)]
pub enum Outbound {
    Event(Box<AgentEvent>),
    Binary(Vec<u8>),
    Close(String),
}

impl Outbound {
    pub fn event(ev: AgentEvent) -> Self {
        Outbound::Event(Box::new(ev))
    }
}

/// Sink enqueue failure (queue full / closed). The adapter interprets it per carrier (WS = close the connection, R6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkError;

impl std::fmt::Display for SinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "outbound sink enqueue failed")
    }
}

impl std::error::Error for SinkError {}

pub trait OutboundSink: Send + Sync {
    fn enqueue(&self, out: Outbound) -> Result<(), SinkError>;

    /// Builds the output sink + replay drop flag to hand to the core `subscribe_from`.
    ///
    /// Encoding is the carrier's (WS = binary frame). The returned `AtomicBool` says whether a
    /// frame drop (try_send full) happened during the replay phase.
    fn make_output_sink(&self) -> (Arc<dyn OutputSink>, Arc<AtomicBool>);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchFlow {
    Continue,
    /// Close the connection — produced only by `StopDaemon`.
    Close,
}

// ── what stays in the arrival-order queue and what is detached (head-of-line blocking) ──────────────────────────

/// May one command be detached from the connection's arrival-order lane and run as a separate task?
///
/// The network layer lifts frames in arrival order, one consumer per connection (`conn_port::ConnectionHandler` contract), which
/// keeps the ordering invariants for free but lets a slow command delay the next. Only commands whose order has no meaning leave.
/// ★Default is [`DispatchOrder::InOrder`] — if in doubt, keep it in the lane★: wrongly detaching is a silent ordering defect, wrongly keeping is merely slow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DispatchOrder {
    InOrder,
    /// Detached and run as a separate task — a later command can finish first.
    Detached,
}

/// A second classification used only when the inbound lane is saturated — may that frame skip the lane?
///
/// ★Not the same axis as [`DispatchOrder`] — never merge them★ ("does it take long" vs "is it meant to unblock a blocked lane").
/// ★When not saturated it is never called★, so `Kill` never overtakes an earlier command in normal times.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InboundLane {
    /// Stands in the arrival-order lane; refused when the lane is full.
    Ordered,
    /// Skips the lane — runs before and overlapping with what is already queued.
    Bypass,
}

/// Wording of the inbound-lane saturation refusal — a spoken refusal, not a silent loss, so the receiver can retry or give up
/// (same disposition as the codex transport's `INPUT_QUEUE_LIMIT`/ADR-0190).
pub(crate) const SATURATED_REFUSAL: &str =
    "daemon inbound queue for this connection is saturated; this command was refused, not applied — \
     retry it, or send Kill if an agent is wedged";

/// The [`InboundLane`] decision. ★Only `Kill` skips — before growing the list, pass both checks below★:
/// 1. Is it in no ordering group? `Kill` is in none of the five; it may overtake an earlier `WriteStdin`(X), and the lost bytes are what killing means.
/// 2. Does it run on a different path from what blocks the lane? In-order lane blockers today: an earlier `Kill` awaiting
///    `AgentManager::kill_agent` on the blocking pool (shutdown + pump join, 5 s ceiling) and the synchronous file IO of profile CRUD.
///    A bypassing `Kill` goes down to `child.kill()` + the Job terminate (`PtyTransport::shutdown`). A second `Kill` of an agent whose
///    kill is still running waits on that transport's master lock, so it does not end the first kill.
///
/// ★`Interrupt` is deliberately not here★: it falls in ordering group ① (`WriteStdin`(X) ↔ `Interrupt`(X)), and `interrupt()` returns
/// immediately on every channel (PTY refuses with `Unsupported` — ADR-0245; claude JSON queues behind pending input — ADR-0238;
/// codex uses the control queue), so skipping gains nothing. It is refused on saturation with [`SATURATED_REFUSAL`]; the user's only
/// handle under pressure is `Kill`. `StopDaemon` is not here either (ordering group ⑤).
// ADR-0206
pub(crate) fn inbound_lane(cmd: &AgentCommand) -> InboundLane {
    match cmd {
        AgentCommand::Kill { .. } => InboundLane::Bypass,
        // ★`_ =>` is allowed only here★ (unlike [`dispatch_order`]): the omission leans to "stand in the lane" = order preserved = the safe
        // side, so a new variant silently taking this default is the desired behavior.
        _ => InboundLane::Ordered,
    }
}

/// The `request_id` to carry in the `Error` when refusing a received command without a reply (today: inbound lane saturation,
/// `on_inbound_saturated` in `agent_conn`).
///
/// The shell's pairing (`daemon_client::protocol_state::command_request_id`) reads the same list ([`AgentCommand::request_id_at`]).
/// `None` = the sender sets no wait slot (`Error{request_id: None}`); a broken envelope is also `None` (ADR-0272 decision 6).
// ADR-0272
pub(crate) fn command_request_id(
    cmd: &AgentCommand,
) -> Option<engram_dashboard_protocol::RequestId> {
    match cmd.request_id_at() {
        RequestIdAt::Own(request_id) => Some(request_id),
        RequestIdAt::InEnvelope(envelope) => envelope_from_wire(envelope)
            .ok()
            .map(|envelope| engram_dashboard_protocol::RequestId(envelope.request_id.0)),
        RequestIdAt::Absent => None,
    }
}

/// The [`DispatchOrder`] decision.
///
/// Only the activation three and ⟳ (`RefreshUsageLimits`) are detached: they wait inside dispatch for an outcome that may take
/// seconds (activation: typically 2 s, backstop 15 s, ~20 s with teardown on a failure verdict; ⟳: until the query ends, cap
/// `usage_service::REPLY_WAIT_MAX`). Detaching opens no new window — duplicate activation is blocked by the manager's reservation
/// (`SpawnReservation`) and `activation_in_flight`, which do not know the connection (residual window = ADR-0082).
/// ★Order among these and later commands is not guaranteed★ (`SpawnProfile(X)` then `WriteStdin(X)` writes to an agent not
/// yet up). The sender waits for `Spawned`/`Error` (both carry `request_id`); that contract lives in the activation-set doc of
/// `engram_dashboard_protocol::AgentCommand`, and our frontend already waits through the `request_id` table (`sendCommand` in
/// `src/api/protocolClient.ts`).
/// ★No `_ =>`★: a new variant must be a compile error asking "must this stay in the lane".
// ADR-0206
pub(crate) fn dispatch_order(cmd: &AgentCommand) -> DispatchOrder {
    match cmd {
        // ── outside the lane: the three where activation waits for the outcome ──────────────────────────────────
        AgentCommand::Spawn { .. }
        | AgentCommand::SpawnProfile { .. }
        // `SpawnByCwd` belongs here too: it waits until the real process creation (after `spawn_blocking`) ends. Order carries no meaning —
        //   it is an ad-hoc creation that makes a new uuid every time, so there is no pair to overlap with.
        | AgentCommand::SpawnByCwd { .. }
        // ⟳ is outside the lane too: a probe launch waits up to the cap (`usage_service::REPLY_WAIT_MAX`). Order has no meaning — two ⟳
        // of the same vendor are merged by the service into one probe, and a subscription replacement reaches by broadcast either way.
        | AgentCommand::RefreshUsageLimits { .. } => DispatchOrder::Detached,

        // ── inside the lane: the five groups below hang on arrival order ────────────────────────────
        // ① Inputs to the same agent (`WriteStdin`↔`WriteStdin`/`Interrupt`) — nothing below the channel queue re-establishes order.
        //    `Interrupt`: refused on a PTY (ADR-0245), same FIFO as input on claude JSON (ADR-0238), acceptance depends on turn state on codex.
        //    Either way `Interrupt` is also bound by ②, so it stays in the lane.
        // ② Input lease acquire/return and the input after it — both write the table `check_input` reads.
        // ③ `Subscribe`↔`Subscribe`/`Unsubscribe` of one connection — `ReplayComplete` is queued after the core lock is released, so overlap
        //    would mix Ack/replay/Complete (R1).
        // ④ `RegisterCommands`↔`UpdateCommands` — full replacement vs a diff against it.
        // ⑤ `StopDaemon` must be the connection's last command (the only arm returning `Close`); detached, its answer to end the
        //    connection would come after the next command had already passed.
        AgentCommand::Kill { .. }
        | AgentCommand::Interrupt { .. }
        | AgentCommand::WriteStdin { .. }
        | AgentCommand::Resize { .. }
        | AgentCommand::Subscribe { .. }
        | AgentCommand::Unsubscribe { .. }
        | AgentCommand::AcquireInput { .. }
        | AgentCommand::ReleaseInput { .. }
        | AgentCommand::ListAgents { .. }
        | AgentCommand::StopDaemon { .. }
        | AgentCommand::ListProfiles { .. }
        | AgentCommand::CreateProfile { .. }
        | AgentCommand::DeleteProfile { .. }
        | AgentCommand::SetProfileAutoRestore { .. }
        | AgentCommand::RenameProfile { .. }
        | AgentCommand::ReparentProfile { .. }
        | AgentCommand::GetSnapshot { .. }
        | AgentCommand::SetEnvelopeFormat { .. }
        | AgentCommand::RegisterCommands { .. }
        | AgentCommand::UpdateCommands { .. }
        | AgentCommand::ListCommands { .. }
        | AgentCommand::Command { .. }
        | AgentCommand::CommandOutcome { .. }
        | AgentCommand::ListQueuedInputs { .. }
        // ADR-0231: a cancel belongs to ① — overtaking an earlier `WriteStdin` of the same connection, the roster would not yet know that text.
        | AgentCommand::CancelQueuedInput { .. }
        // A usage subscription is a full replacement: of two in a row the last must win. No await, so it does not hold the lane.
        | AgentCommand::UsageSubscribe { .. }
        // The last language sent wins — in the lane so two in a row keep their order. No await.
        | AgentCommand::SetUiLanguage { .. }
        // A peer subscription is a full replacement too: the last must win. No await.
        | AgentCommand::PeerSubscribe { .. } => DispatchOrder::InOrder,
    }
}

// ── per-conn lifetime state (ConnectionSession) ─────────────────────────────────────────

/// The lifetime state of one connection, shared by dispatch (`on_text`) and cleanup (`on_disconnect`).
pub struct ConnectionSession {
    pub conn_id: ConnId,
    /// (agent_id → sink_id) registered by this connection — unsubscribed in cleanup.
    pub subs: Arc<Mutex<HashMap<AgentId, SinkId>>>,
    /// (agent_id, viewport_id) pairs registered by this connection — cleaned from the viewport negotiation map in cleanup.
    pub owned_viewports: Arc<Mutex<Vec<(AgentId, String)>>>,
    claimed_owner_warned: AtomicBool,
    /// Whether this connection already warned once about a command outcome with no round trip to attach to (the `CommandOutcome` arm).
    ///
    /// The client can send this frame any number of times and the release daemon's file sink is always on
    /// (`docs/conventions/logging-conventions.md`); a per-frame `warn!` would hand log size to the other side. Same as `claimed_owner_warned`.
    stray_outcome_warned: AtomicBool,
    /// Whether this connection already warned once about an inbound-lane saturation refusal (`AgentConnection::on_inbound_saturated`).
    ///
    /// Saturation is decided per frame, so without a latch it would flood the file log. A cancel-family command passed through is
    /// logged every time outside the latch: rare, and the only trace of what unblocked the lane.
    pub(crate) saturated_warned: AtomicBool,
}

impl ConnectionSession {
    pub fn new(conn_id: ConnId) -> Self {
        Self {
            conn_id,
            subs: Arc::new(Mutex::new(HashMap::new())),
            owned_viewports: Arc::new(Mutex::new(Vec::new())),
            claimed_owner_warned: AtomicBool::new(false),
            stray_outcome_warned: AtomicBool::new(false),
            saturated_warned: AtomicBool::new(false),
        }
    }

    /// This connection's owner token in the command roster.
    ///
    /// ★Derived from the connection id — the registration packet's `owner` field is not trusted★: it would let any connection take
    /// another's names (registration overwrites even a live owner's names — `Roster::register`). Identity is the connection the envelope
    /// came from (TRD §4-⑧ · `CommandEnvelope::owner`; TRD §3-7).
    /// Provisional: a reconnect gets a new `ConnId` and the old registration is erased on disconnect (ADR-0150 decision 3). Slice B
    /// replaces this with a client-made identifier sent in the first greeting, stable across reconnects (ADR-0150 decisions 1·2 · TRD §3-7
    /// clauses 1·5); this derivation then remains only as the fail-open branch for a connection that sends no identifier.
    /// The token is not on the wire, so a registration `owner` differing from this is normal, not a refusal (`note_claimed_owner`).
    /// That field stays ignored even after slice B — removing it is a contract change with nothing to gain (ADR-0150 Impact).
    ///
    /// ★Not the authority★: the roster uses the value `attach` stored ([`CommandRoster::attached_owner`], ADR-0154); they agree only
    /// because `attach` derives by the same rule ([`CommandRoster::owner_of`]). Only the tests that check what `attach` stores call it.
    // ADR-0150
    #[cfg(test)]
    pub(crate) fn owner_token(&self) -> OwnerToken {
        CommandRoster::owner_of(self.conn_id)
    }
}

// ── multi-viewer negotiation state (MultiViewState) ───────────────────────────────────────────────
//
// Several connections may attach to one agent at once. Two policies live on the daemon side (the core receives only the final size
// and whether to pass): resize negotiation (tmux smallest: the PTY fits the min cols/rows of all the agent's viewports) and the
// input lease (Zellij explicit lease: one connection holds one agent's input authority).
//
// Concurrency: Arc<Mutex>. ★No manager.resize/await call while holding the lock★ — compute, release, then call the manager (core §10 lock order).

#[derive(Clone, Default)]
pub struct MultiViewState {
    inner: Arc<Mutex<MultiViewInner>>,
}

#[derive(Default)]
struct MultiViewInner {
    viewports: HashMap<AgentId, HashMap<String, (u16, u16)>>,
    leases: HashMap<AgentId, ConnId>,
}

enum LeasePass {
    Allow,
    Denied,
}

/// Refusal wording of [`LeasePass::Denied`]; the WS commands that affect input (`Interrupt`·`WriteStdin`·`CancelQueuedInput`)
/// refuse with the same characters.
// ADR-0231
pub(crate) const INPUT_LOCKED_REFUSAL: &str = "input locked by another viewer; acquire first";

impl MultiViewState {
    pub fn new() -> Self {
        Self::default()
    }

    /// `None` = no registered viewport (theoretically always `Some`, one was just inserted).
    fn set_viewport(
        &self,
        agent_id: AgentId,
        viewport_id: String,
        cols: u16,
        rows: u16,
    ) -> Option<(u16, u16)> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        g.viewports
            .entry(agent_id)
            .or_default()
            .insert(viewport_id, (cols, rows));
        smallest(g.viewports.get(&agent_id))
    }

    /// Returns (agent_id, `Some(min)` = smallest of the remaining viewports / `None` = no viewport now).
    pub fn remove_conn_viewports(
        &self,
        owned: &[(AgentId, String)],
    ) -> Vec<(AgentId, Option<(u16, u16)>)> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        let mut affected: Vec<AgentId> = Vec::new();
        for (agent_id, viewport_id) in owned {
            if let Some(m) = g.viewports.get_mut(agent_id) {
                m.remove(viewport_id);
                if m.is_empty() {
                    g.viewports.remove(agent_id);
                }
                if !affected.contains(agent_id) {
                    affected.push(*agent_id);
                }
            }
        }
        affected
            .into_iter()
            .map(|a| (a, smallest(g.viewports.get(&a))))
            .collect()
    }

    /// Ok(true)=newly acquired (state change), Ok(false)=this conn already holds (idempotent), Err=another conn holds.
    fn acquire(&self, agent_id: AgentId, conn_id: ConnId) -> Result<bool, ()> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        match g.leases.get(&agent_id) {
            None => {
                g.leases.insert(agent_id, conn_id);
                Ok(true)
            }
            Some(&holder) if holder == conn_id => Ok(false),
            Some(_) => Err(()),
        }
    }

    /// Ok(true)=released (state change), Ok(false)=it was empty to begin with, Err=another conn holds
    /// (only the holder can release).
    fn release(&self, agent_id: AgentId, conn_id: ConnId) -> Result<bool, ()> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        match g.leases.get(&agent_id) {
            Some(&holder) if holder == conn_id => {
                g.leases.remove(&agent_id);
                Ok(true)
            }
            None => Ok(false),
            Some(_) => Err(()),
        }
    }

    fn check_input(&self, agent_id: AgentId, conn_id: ConnId) -> LeasePass {
        self.lease_pass(agent_id, Some(conn_id))
    }

    /// The only place of the input lease decision — WS (`check_input`) and the bus·CLI (`InputLease`) both come here.
    /// `caller == None` is a caller with no connection, so it cannot be the holder (refused if anyone holds it).
    // ADR-0231
    fn lease_pass(&self, agent_id: AgentId, caller: Option<ConnId>) -> LeasePass {
        let g = self.inner.lock().expect("multiview poisoned");
        match g.leases.get(&agent_id) {
            None => LeasePass::Allow,
            Some(&holder) if Some(holder) == caller => LeasePass::Allow,
            Some(_) => LeasePass::Denied,
        }
    }

    /// Prevents a zombie lock. The returned agents now have an empty lease and are the targets for broadcasting InputLeaseChanged{held:false}.
    pub fn release_all_for_conn(&self, conn_id: ConnId) -> Vec<AgentId> {
        let mut g = self.inner.lock().expect("multiview poisoned");
        let freed: Vec<AgentId> = g
            .leases
            .iter()
            .filter(|(_, &h)| h == conn_id)
            .map(|(a, _)| *a)
            .collect();
        for a in &freed {
            g.leases.remove(a);
        }
        freed
    }
}

// ADR-0231: the lease port of the command table's common entrance — decision is the same `lease_pass` as WS.
impl crate::control::commands::InputLease for MultiViewState {
    fn permits(&self, agent_id: AgentId, caller: Option<ConnId>) -> bool {
        matches!(self.lease_pass(agent_id, caller), LeasePass::Allow)
    }
}

fn smallest(views: Option<&HashMap<String, (u16, u16)>>) -> Option<(u16, u16)> {
    let m = views?;
    let mut it = m.values();
    let &(mut c, mut r) = it.next()?;
    for &(vc, vr) in it {
        c = c.min(vc);
        r = r.min(vr);
    }
    Some((c, r))
}

// ── type conversion (core → wire) ─────────────────────────────────────────────────────
//
// ★No reflection round trip (do not revive)★: core↔wire through serde_json::to_value→from_value compiles when a field/tag drifts and
// silently drops (None) at runtime. Fields are mapped explicitly so core changes give a compile error.
// The conversion lives in the daemon crate (the core stays protocol-free — a §1 invariant); the orphan rule forbids `impl From`
// between two external types.

fn caps_to_wire(c: &CoreCaps) -> WireCaps {
    WireCaps {
        input: WireInputCaps {
            raw: c.input.raw,
            message: c.input.message,
            attachment: c.input.attachment,
        },
        output: WireOutputCaps {
            terminal_bytes: c.output.terminal_bytes,
            structured: c.output.structured,
            markdown: c.output.markdown,
            tool_events: c.output.tool_events,
            usage: c.output.usage,
        },
        control: WireControlCaps {
            resize: c.control.resize,
            interrupt: c.control.interrupt,
            cancel: c.control.cancel,
            graceful_shutdown: c.control.graceful_shutdown,
        },
        session: WireSessionCaps {
            resume: c.session.resume,
            snapshot: c.session.snapshot,
            cwd_env: c.session.cwd_env,
        },
        model: WireModelCaps {
            select: c.model.select,
            temperature: c.model.temperature,
            max_tokens: c.model.max_tokens,
        },
    }
}

pub(crate) fn status_to_wire(status: &CoreStatus) -> engram_dashboard_protocol::AgentStatus {
    use engram_dashboard_protocol::AgentStatus as W;
    match status {
        CoreStatus::Preparing { runtime } => W::Preparing {
            runtime: engram_dashboard_protocol::RuntimeRef {
                plugin: runtime.plugin.clone(),
                adapter: runtime.adapter.clone(),
            },
        },
        CoreStatus::Running => W::Running,
        CoreStatus::Exiting => W::Exiting,
        CoreStatus::Exited { code } => W::Exited { code: *code },
        CoreStatus::Failed { message } => W::Failed {
            message: message.clone(),
        },
        CoreStatus::Killed => W::Killed,
    }
}

pub(crate) fn agent_info_to_wire(a: &CoreAgentInfo) -> WireAgentInfo {
    WireAgentInfo {
        id: a.id,
        name: a.name.clone(),
        cwd: a.cwd.clone(),
        status: status_to_wire(&a.status),
        cols: a.cols,
        rows: a.rows,
        epoch: a.epoch,
        capabilities: caps_to_wire(&a.capabilities),
    }
}

/// Launch notices → the `Spawned.notices` rows — `None` for none (the wire never carries an empty list).
// TRD S25 §5-2 16
fn notices_to_wire(notices: &[Notice]) -> Option<Vec<serde_json::Value>> {
    (!notices.is_empty()).then(|| notices.iter().map(notice_row).collect())
}

pub(crate) fn restore_outcome_to_wire(outcome: &CoreRestoreOutcome) -> WireRestoreOutcome {
    match outcome {
        CoreRestoreOutcome::Resumed => WireRestoreOutcome::Resumed,
        CoreRestoreOutcome::Started => WireRestoreOutcome::Started,
        CoreRestoreOutcome::FreshFallback {
            old_sid,
            new_sid,
            reason,
        } => WireRestoreOutcome::FreshFallback {
            old_sid: old_sid.as_ref().map(|id| id.as_str().to_owned()),
            new_sid: new_sid.as_str().to_owned(),
            reason: reason.clone(),
        },
        CoreRestoreOutcome::Blocked { reason } => WireRestoreOutcome::Blocked {
            reason: reason.clone(),
        },
        CoreRestoreOutcome::Failed { reason } => WireRestoreOutcome::Failed {
            reason: reason.clone(),
        },
        CoreRestoreOutcome::Preparing => WireRestoreOutcome::Preparing,
    }
}

pub(crate) fn core_agents_to_wire(agents: Vec<CoreAgentInfo>) -> Vec<WireAgentInfo> {
    agents.iter().map(agent_info_to_wire).collect()
}

/// The refusal of a spawn packet naming an id the registry does not accept now — the unknown-backend wording the shell's
/// `agent.spawnInto` used to give before forwarding (the daemon is the one authority now — ADR-0441), with "backend"
/// reworded to "harness" (ADR-0448). `tail` = what the door did not do (`Not spawned.` · `Not created.`).
// ADR-0441
// ADR-0448
fn unknown_harness_text(harnesses: &dyn HarnessLookup, word: &str, tail: &str) -> String {
    let word = word.trim();
    format!(
        "unknown harness '{word}' ({}). {tail}",
        unknown_id_text(word, &door_ids(harnesses))
    )
}

/// A harness launch's mode when the packet leaves it out: `CreateProfile`'s default since before harness ids (`Terminal`).
const CREATE_PROFILE_DEFAULT_MODE: CoreAgentOutputFormat = CoreAgentOutputFormat::Terminal;

/// The wire launch → the core launch a `CreateProfile` stores. `Err` = the refusal text: an id the registry does not accept
/// now (no wait), a mode it does not launch in ([`create_mode`]'s reason), or a blank program — nothing is stored either way.
/// ★Both arms carry what they were given★: a mode left out takes `CreateProfile`'s own default
/// ([`CREATE_PROFILE_DEFAULT_MODE`]); `SpawnByCwd` does not come here — the agent crate's creation body holds its default.
// ADR-0441
fn create_profile_launch(
    harnesses: &dyn HarnessLookup,
    launch: WireSpawnCommand,
) -> Result<CoreSpawnCommand, String> {
    match launch {
        // A blank program is refused like `agent.newProgram` refuses it — a profile that runs nothing never wakes.
        WireSpawnCommand::Program { program, args } => match blank_program_refusal(&program) {
            Some(text) => Err(format!("{text} Not created.")),
            None => Ok(CoreSpawnCommand::Program { program, args }),
        },
        WireSpawnCommand::Harness {
            harness,
            mode,
            extra_args,
        } => {
            let id = fold_harness_id(&harness);
            if harnesses.known(&id).is_err() {
                return Err(unknown_harness_text(harnesses, &harness, "Not created."));
            }
            let mode = mode.map_or(CREATE_PROFILE_DEFAULT_MODE, output_format_from_wire);
            let mode = create_mode(harnesses, &id, Some(mode))
                .map_err(|reason| format!("{reason}. Not created."))?;
            Ok(CoreSpawnCommand::harness(&id, mode, extra_args))
        }
    }
}

fn output_format_from_wire(f: WireAgentOutputFormat) -> CoreAgentOutputFormat {
    match f {
        WireAgentOutputFormat::Terminal => CoreAgentOutputFormat::Terminal,
        WireAgentOutputFormat::StreamJson => CoreAgentOutputFormat::StreamJson,
    }
}

fn output_format_to_wire(f: CoreAgentOutputFormat) -> WireAgentOutputFormat {
    match f {
        CoreAgentOutputFormat::Terminal => WireAgentOutputFormat::Terminal,
        CoreAgentOutputFormat::StreamJson => WireAgentOutputFormat::StreamJson,
    }
}

fn spawn_command_to_wire(cmd: &CoreSpawnCommand) -> WireSpawnCommand {
    match cmd {
        CoreSpawnCommand::Harness {
            harness,
            mode,
            extra_args,
        } => WireSpawnCommand::Harness {
            harness: harness.clone(),
            mode: Some(output_format_to_wire(*mode)),
            extra_args: extra_args.clone(),
        },
        CoreSpawnCommand::Program { program, args } => WireSpawnCommand::Program {
            program: program.clone(),
            args: args.clone(),
        },
    }
}

fn restart_policy_to_wire(p: CoreRestartPolicy) -> WireRestartPolicy {
    match p {
        CoreRestartPolicy::Never => WireRestartPolicy::Never,
        CoreRestartPolicy::OnCrash => WireRestartPolicy::OnCrash,
        CoreRestartPolicy::Always => WireRestartPolicy::Always,
    }
}

// ADR-0172
fn failure_kind_to_wire(k: CoreFailureKind) -> WireFailureKind {
    match k {
        CoreFailureKind::NoConversationToResume => WireFailureKind::NoConversationToResume,
        CoreFailureKind::SpawnFailed => WireFailureKind::SpawnFailed,
        CoreFailureKind::EarlyExitAfterResume => WireFailureKind::EarlyExitAfterResume,
        CoreFailureKind::Other => WireFailureKind::Other,
        CoreFailureKind::RuntimeFailed => WireFailureKind::RuntimeFailed,
    }
}

fn profile_to_wire(p: &CoreProfile) -> WireProfile {
    WireProfile {
        id: p.id,
        name: p.name.clone(),
        display_name: p.display_name.clone(),
        // The core AgentId and the wire ProfileId are the same Uuid alias, so they are copied without conversion.
        parent_id: p.parent_id,
        command: spawn_command_to_wire(&p.command),
        cwd: p.cwd.to_string_lossy().into_owned(),
        env: p.env.clone(),
        backend_session_id: p
            .backend_session_id
            .as_ref()
            .map(|id| id.as_str().to_owned()),
        old_session_ids: p
            .old_session_ids
            .iter()
            .map(|u| u.as_str().to_owned())
            .collect(),
        epoch: p.epoch,
        auto_restore: p.auto_restore,
        restart_policy: restart_policy_to_wire(p.restart_policy),
        restart_count: p.restart_count,
        failed_reason: p.failed_reason.clone(),
        last_failure: p.last_failure.map(failure_kind_to_wire),
        last_failure_reason: p.last_failure_reason.clone(),
        created_at: p.created_at,
        last_active: p.last_active,
        last_start_at: p.last_start_at,
    }
}

pub(crate) fn core_profiles_to_wire(profiles: Vec<CoreProfile>) -> Vec<WireProfile> {
    profiles.iter().map(profile_to_wire).collect()
}

fn snapshot_chunk_to_wire(c: &CoreOutputChunk) -> WireSnapshotChunk {
    WireSnapshotChunk {
        seq: c.seq,
        data: c.data.clone(),
    }
}

/// Returns `Option` as a TerminalBytes defense: `OutputEvent::TerminalBytes` should never reach this conversion (console raw bytes are
/// split at the sink into a tag0 frame; only the `OutputPayload::Event` arm calls this) and the wire `StructuredEvent` has no such
/// variant (ADR-0045). `None` instead of a panic: a tag0/tag1 misclassification is an upstream wiring bug, not worth killing the
/// connection (call site: `agent_conn::FrameOutputSink::send`).
pub(crate) fn output_event_to_wire(ev: &CoreOutputEvent) -> Option<WireStructuredEvent> {
    match ev {
        CoreOutputEvent::TerminalBytes(_) => None,
        CoreOutputEvent::TextDelta {
            text,
            turn_id,
            message_id,
        } => Some(WireStructuredEvent::TextDelta {
            text: text.clone(),
            turn_id: turn_id.clone(),
            message_id: message_id.clone(),
        }),
        CoreOutputEvent::ToolCall {
            name,
            args_json,
            id,
            turn_id,
            message_id,
            category,
        } => Some(WireStructuredEvent::ToolCall {
            name: name.clone(),
            args_json: args_json.clone(),
            id: id.clone(),
            turn_id: turn_id.clone(),
            message_id: message_id.clone(),
            category: Some(tool_category_to_wire(*category)),
        }),
        CoreOutputEvent::ToolResult { id, outcome } => Some(WireStructuredEvent::ToolResult {
            id: id.clone(),
            outcome: tool_outcome_to_wire(*outcome),
        }),
        CoreOutputEvent::ToolOutput { id, text } => Some(WireStructuredEvent::ToolOutput {
            id: id.clone(),
            text: text.clone(),
        }),
        CoreOutputEvent::Usage {
            input_tokens,
            output_tokens,
            turn_id,
        } => Some(WireStructuredEvent::Usage {
            input_tokens: *input_tokens,
            output_tokens: *output_tokens,
            turn_id: turn_id.clone(),
        }),
        CoreOutputEvent::MessageDone {
            turn_id,
            message_id,
        } => Some(WireStructuredEvent::MessageDone {
            turn_id: turn_id.clone(),
            message_id: message_id.clone(),
        }),
        CoreOutputEvent::TurnEnd { turn_id, outcome } => Some(WireStructuredEvent::TurnEnd {
            turn_id: turn_id.clone(),
            outcome: turn_outcome_to_wire(outcome),
        }),
        CoreOutputEvent::Error(message) => Some(WireStructuredEvent::Error {
            message: message.clone(),
        }),
        CoreOutputEvent::Structured { kind, json } => Some(WireStructuredEvent::Structured {
            kind: kind.clone(),
            json: json.clone(),
        }),
        CoreOutputEvent::QueuedInput(op) => Some(WireStructuredEvent::QueuedInput {
            op: queued_input_to_wire(op),
        }),
    }
}

/// A roster-event domain → wire. ★No `_` branch★: new events/causes must be a compile error so none silently folds into another
/// (the frontend accumulator reduces like the roster only if the event sequence crosses as is).
// ADR-0231
fn queued_input_to_wire(op: &CoreQueuedInputEvent) -> WireQueuedInputEvent {
    match op {
        CoreQueuedInputEvent::Queued { id, text } => WireQueuedInputEvent::Queued {
            id: id.clone(),
            text: text.clone(),
        },
        CoreQueuedInputEvent::CancelRequested { id } => {
            WireQueuedInputEvent::CancelRequested { id: id.clone() }
        }
        CoreQueuedInputEvent::CancelAnswered { id, removed } => {
            WireQueuedInputEvent::CancelAnswered {
                id: id.clone(),
                removed: *removed,
            }
        }
        CoreQueuedInputEvent::CancelFailed { id } => {
            WireQueuedInputEvent::CancelFailed { id: id.clone() }
        }
        CoreQueuedInputEvent::HandedOver { id, sent } => WireQueuedInputEvent::HandedOver {
            id: id.clone(),
            sent: *sent,
        },
        CoreQueuedInputEvent::Delivered { id } => {
            WireQueuedInputEvent::Delivered { id: id.clone() }
        }
        CoreQueuedInputEvent::Dropped { id, cause } => WireQueuedInputEvent::Dropped {
            id: id.clone(),
            cause: drop_cause_to_wire(*cause),
        },
        CoreQueuedInputEvent::AckUnavailable { delivered } => {
            WireQueuedInputEvent::AckUnavailable {
                delivered: delivered
                    .iter()
                    .map(|CoreDeliveredCopy { id, text }| WireDeliveredCopy {
                        id: id.clone(),
                        text: text.clone(),
                    })
                    .collect(),
            }
        }
    }
}

fn drop_cause_to_wire(cause: CoreDropCause) -> WireDropCause {
    match cause {
        CoreDropCause::Withdrawn => WireDropCause::Withdrawn,
        CoreDropCause::Interrupted => WireDropCause::Interrupted,
        CoreDropCause::AgentEnded => WireDropCause::AgentEnded,
        CoreDropCause::Rejected => WireDropCause::Rejected,
        CoreDropCause::Unknown => WireDropCause::Unknown,
    }
}

/// The answer of one list lookup → wire, using the `as_str` words of the bus `agent.listQueuedInputs`. Destructured so a new
/// manager field is a compile error.
// ADR-0231
fn queued_listing_to_wire(
    request_id: engram_dashboard_protocol::RequestId,
    agent_id: AgentId,
    listing: QueuedListing,
) -> AgentEvent {
    let QueuedListing {
        rows,
        as_of_seq,
        epoch,
        stopped_after_error,
    } = listing;
    let inputs = rows
        .into_iter()
        .map(|ListedRow { id, text, state }| WireQueuedInputRow {
            id,
            text,
            state: state.as_str().to_string(),
            cancel: match state {
                ListedState::Cancelling {
                    answer,
                    vendor_closed,
                } => Some(WireQueuedInputCancel {
                    answer: answer.as_str().to_string(),
                    vendor_closed,
                }),
                ListedState::Queued | ListedState::Sent | ListedState::Unconfirmed => None,
            },
        })
        .collect();
    AgentEvent::QueuedInputs {
        request_id,
        agent_id,
        inputs,
        as_of_seq,
        epoch,
        stopped_after_error,
    }
}

/// List lookup failure → `Error` wording (`CODE: wording`); the manager's failure is the single "no live session".
fn list_error_text(agent_id: AgentId, e: PtyError) -> String {
    match e {
        PtyError::NotFound(_) => CommandError::not_found(format!(
            "agent {agent_id} is not running, so it holds no queued inputs — an asleep agent has nothing waiting"
        )),
        other => CommandError::internal(format!(
            "listing the queued inputs of agent {agent_id} failed: {other}"
        )),
    }
    .to_string()
}

/// Cancel failure → `Error` wording (`CODE: wording`) — codes match the bus `agent.cancelQueuedInput`.
fn cancel_error_text(agent_id: AgentId, input_id: &str, e: CancelError) -> String {
    match e {
        // "Already settled" and "went dormant" are not told apart — the caller does the same thing (re-read the list).
        CancelError::NotFound => CommandError::not_found(format!(
            "agent {agent_id} has no waiting input '{input_id}' — it was already delivered, cancelled or dropped, or the agent is not running; list its queued inputs to see what is still waiting"
        )),
        // No resend instruction: the item is still waiting to be cancelled, so a re-request writes nothing and is `requested`.
        CancelError::Write(e) => CommandError::internal(format!(
            "the cancel request for '{input_id}' could not be written to agent {agent_id}: {e} — the item stays in the cancelling state and sending it again will not resend it; its fate now follows the agent's own lifecycle, so watch it in the queued-input list"
        )),
    }
    .to_string()
}

/// The store did not accept this request's change → `Error` wording (`CODE: wording`). The code split (refusal = `CONFLICT`, write
/// failure = `INTERNAL`) and reason wording match the command bus (agent `store_command_error` · `store_error_reason`); the WS wording
/// carries no retry instruction, so "try again shortly" comes from that reason. `what` = what failed · `file` = the file that did not accept.
/// This is the one line recording the refusal on the request side (the store's log records the file side). Caller-sent values
/// (name · path) are not carried.
// ADR-0291 R17
fn store_error_text(
    conn_id: ConnId,
    verb: &'static str,
    file: &'static str,
    what: &str,
    error: &StoreError,
) -> String {
    tracing::warn!(
        conn = conn_id,
        verb,
        file,
        %error,
        "the store did not accept it; returning this request as an error (WS)"
    );
    store_command_error(
        error,
        format!("{what}: {}", store_error_reason(file, error)),
    )
    .to_string()
}

/// Failure of a profile-side request (the manager's `try_` version · activation) → `Error` wording. Only the profile file's save `Err`
/// goes through [`store_error_text`]; the rest is the `PtyError` Display as is.
// ADR-0291 R17
fn profile_error_text(conn_id: ConnId, verb: &'static str, what: &str, e: PtyError) -> String {
    match e {
        PtyError::Store(error) => store_error_text(conn_id, verb, PROFILES_FILE, what, &error),
        other => other.to_string(),
    }
}

/// The failure reply of a wire activation (`Spawn` · `SpawnByCwd` · `SpawnProfile`) — [`profile_error_text`] as the
/// message, plus a launch block's reasons as `launch_blocked` (the `LaunchBlocked::to_args` object — what the bus
/// `agent.spawn` wake refusal carries as `args`; the bus after-create refusal adds `agent_id`).
// TRD S25 §1-8 · §5-2 16
fn activation_error(
    conn_id: ConnId,
    verb: &'static str,
    what: &str,
    request_id: engram_dashboard_protocol::RequestId,
    e: PtyError,
) -> AgentEvent {
    AgentEvent::Error {
        request_id: Some(request_id),
        launch_blocked: launch_blocked_args(&e),
        message: profile_error_text(conn_id, verb, what, e),
        // Only the `SpawnByCwd` created-asleep arm names an agent — every activation failure here created nothing.
        // ADR-0348
        created_agent_id: None,
    }
}

/// A launch block's reasons as the `Error.launch_blocked` object (`LaunchBlocked::to_args`); `None` for any other
/// failure.
fn launch_blocked_args(e: &PtyError) -> Option<serde_json::Map<String, serde_json::Value>> {
    match e {
        PtyError::LaunchBlocked(blocked) => Some(blocked.to_args()),
        _ => None,
    }
}

/// `SpawnByCwd.delivery` → the creation body's notice delivery. No wildcard: a new wire mode must stop the build here.
// ADR-0348
// ADR-0491
fn delivery_for(delivery: SpawnDelivery) -> NoticeDelivery {
    match delivery {
        SpawnDelivery::ReplyRecorded => NoticeDelivery::Delivered,
        SpawnDelivery::PopupAcknowledged => NoticeDelivery::OnAcknowledgement,
        SpawnDelivery::Withheld => NoticeDelivery::Withheld,
    }
}

/// An activation's success as its `Spawned` reply — the notices, and the acknowledgement token and changed flag.
// ADR-0491
fn spawned_event(
    request_id: engram_dashboard_protocol::RequestId,
    activated: &Activated,
) -> AgentEvent {
    AgentEvent::Spawned {
        request_id,
        agent: agent_info_to_wire(&activated.info),
        notices: notices_to_wire(&activated.notices),
        notice_token: activated.notice_token.clone(),
        notices_changed: activated.notices_changed,
    }
}

/// Tool kind domain → wire. ★No `_` branch★: a new kind must be a compile error so it never silently folds into another kind.
/// The daemon does not know vendor tool names — each backend translator already decided.
// ADR-0239
fn tool_category_to_wire(category: CoreToolCategory) -> WireToolCategory {
    match category {
        CoreToolCategory::Read => WireToolCategory::Read,
        CoreToolCategory::Search => WireToolCategory::Search,
        CoreToolCategory::List => WireToolCategory::List,
        CoreToolCategory::Edit => WireToolCategory::Edit,
        CoreToolCategory::Command => WireToolCategory::Command,
        CoreToolCategory::Web => WireToolCategory::Web,
        CoreToolCategory::Agent => WireToolCategory::Agent,
        CoreToolCategory::Mcp => WireToolCategory::Mcp,
        CoreToolCategory::Other => WireToolCategory::Other,
    }
}

/// Tool-end outcome domain → wire. ★No `_` branch★: a denial folded into a failure would make "N errors" false.
// ADR-0241
fn tool_outcome_to_wire(outcome: CoreToolOutcome) -> WireToolOutcome {
    match outcome {
        CoreToolOutcome::Completed => WireToolOutcome::Completed,
        CoreToolOutcome::Failed => WireToolOutcome::Failed,
        CoreToolOutcome::Declined => WireToolOutcome::Declined,
        CoreToolOutcome::Refused => WireToolOutcome::Refused,
    }
}

/// Turn outcome domain → wire. ★No `_` branch★: a new outcome must not silently fold into `Unknown`.
fn turn_outcome_to_wire(outcome: &CoreTurnOutcome) -> WireTurnOutcome {
    match outcome {
        CoreTurnOutcome::Completed => WireTurnOutcome::Completed,
        CoreTurnOutcome::Failed { detail } => WireTurnOutcome::Failed {
            detail: detail.clone(),
        },
        CoreTurnOutcome::Interrupted => WireTurnOutcome::Interrupted,
        CoreTurnOutcome::Unknown => WireTurnOutcome::Unknown,
    }
}

pub(crate) fn core_report_to_wire(report: CoreRestoreReport) -> RestoreReport {
    RestoreReport {
        agent_id: report.agent_id,
        epoch: report.epoch,
        outcome: restore_outcome_to_wire(&report.outcome),
    }
}

// ADR-0310: the owner mark of a registration packet is a protocol copy, moved here into the tool-crate type the roster uses.
fn owner_from_wire(owner: WireOwnerToken) -> OwnerToken {
    OwnerToken(owner.0)
}

/// Unpacks the envelope field (raw JSON) of a command packet into the tool-crate envelope (ADR-0272 decision 4).
///
/// `Err` = the envelope shape is wrong (ADR-0272 decision 6) — the receiver refuses with `Error{request_id: None}` (the number could not be read).
// ADR-0272
pub(crate) fn envelope_from_wire(raw: &RawValue) -> Result<CommandEnvelope, serde_json::Error> {
    serde_json::from_str(raw.get())
}

/// Re-wraps the envelope to deliver into the packet's raw field (ADR-0272 decision 6). The arguments the relay fixed (ADR-0308
/// `resolve_agent_args`) ride in these bytes — passing the received raw as is would lose that fix.
// ADR-0272
pub(crate) fn envelope_to_wire(
    envelope: &CommandEnvelope,
) -> Result<Box<RawValue>, serde_json::Error> {
    serde_json::value::to_raw_value(envelope)
}

/// Unpacks the reply field (raw JSON) of the `CommandOutcome` packet into the tool-crate reply (ADR-0272 decision 4).
///
/// `Err` = the reply shape is wrong (ADR-0272 decision 6) — the number cannot be read, so the receiver refuses with `Error{request_id: None}`.
// ADR-0272
pub(crate) fn reply_from_wire(raw: &RawValue) -> Result<CommandReply, serde_json::Error> {
    serde_json::from_str(raw.get())
}

/// Wraps the reply into the raw field of `AgentEvent::CommandReply`. The retry instruction the relay issued
/// (`command_delivery::send_reply`) rides in these bytes — passing the owner's raw as is would lose it.
// ADR-0272
pub(crate) fn reply_to_wire(reply: &CommandReply) -> Result<Box<RawValue>, serde_json::Error> {
    serde_json::value::to_raw_value(reply)
}

/// Unpacks the item-list field (raw JSON) of a registration packet (`RegisterCommands.decls` · `UpdateCommands.added`) into the
/// tool-crate registration items (ADR-0272 decision 3). `agent_args` is put on the roster here and read by the pre-relay rewrite
/// (`command_delivery::resolve_agent_args`); an old item with no such field is an empty list (ADR-0308).
///
/// `Err` = the list shape is wrong (ADR-0272 decision 6) — the receiver refuses the packet, roster untouched, with the out-of-field `request_id` (`INVALID_ARGUMENT`).
// ADR-0272
// ADR-0308
pub(crate) fn decls_from_wire(raw: &RawValue) -> Result<Vec<CommandDecl>, serde_json::Error> {
    serde_json::from_str(raw.get())
}

/// The refusal of a registration packet whose item-list field is broken (ADR-0272 decision 6). ★The number is outside the field, so
/// it answers with that packet's `request_id`★ and the sender's wait wakes at once (the shell's registration waits have no cap, so `None` would hang it until the connection drops).
/// Code is `INVALID_ARGUMENT`; the whole packet is rejected, so the roster stays as it was.
fn broken_decls_refusal(e: &serde_json::Error) -> CommandError {
    CommandError::invalid_argument(format!(
        "invalid command declarations: {e} — this packet was not applied"
    ))
}

/// wire vendor → the vendor key of the usage entry. `None` = that vendor has no usage key.
///
/// The key is the agent table's key, not the incoming word: the bus entrance (uppercase word) and this one must converge on the
/// same key, so it goes through the wire word rather than matching the vendor.
// ADR-0004
fn usage_vendor_key(vendor: WireBackendKind) -> Option<UsageVendorKey> {
    let word = serde_json::to_value(vendor).ok()?;
    vendor_key_of_word(word.as_str()?)
}

fn no_usage_text(vendor: WireBackendKind) -> String {
    let word = serde_json::to_value(vendor)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    CommandError::not_found(format!(
        "this daemon keeps no usage limits for backend '{word}'"
    ))
    .to_string()
}

/// `None` = serialization failed (already logged here).
pub(crate) fn event_json(ev: &AgentEvent) -> Option<String> {
    match serde_json::to_string(ev) {
        Ok(s) => Some(s),
        Err(e) => {
            tracing::error!("AgentEvent serialization failed: {e}");
            None
        }
    }
}

/// One event to every connection; one that cannot be serialized is logged by [`event_json`] and not sent.
pub(crate) fn broadcast_event(fanout: &dyn FrameFanout, ev: &AgentEvent) {
    if let Some(text) = event_json(ev) {
        fanout.broadcast_text(text);
    }
}

fn kind_to_action(kind: ReplayKind) -> SubscribeAction {
    match kind {
        ReplayKind::FromOldest => SubscribeAction::Reset,
        ReplayKind::Truncated => SubscribeAction::TruncatedReplay,
        ReplayKind::Resumed => SubscribeAction::Resume,
    }
}

// ── ConnectionCore ────────────────────────────────────────────────────────────────

/// The daemon's one `StopDaemon` latch: `AgentConnections` owns it and hands a clone to every core it builds. Set by the first
/// `StopDaemon` that passes the force policy; every `StopDaemon` after that, on any connection, only joins.
// ADR-0350 decision 4
#[derive(Default)]
pub struct StopLatch {
    stopping: AtomicBool,
    #[cfg(test)]
    pub(crate) shutdowns_spawned: std::sync::atomic::AtomicUsize,
}

/// Created anew per connection (`agent_conn::AgentConnections::handler_for`). What is one per server is that factory; every field
/// here is a clone of a handle shared by all connections.
/// ★A new field must be a shared handle★, or it quietly becomes per-connection state; connection-specific state belongs in `ConnectionSession`.
pub struct ConnectionCore {
    manager: Arc<AgentManager>,
    multiview: MultiViewState,
    // ADR-0129
    fanout: Arc<dyn FrameFanout>,
    // ADR-0096
    control_registry: Arc<ControlRegistry>,
    /// An empty slot = this assembly (experiment bin · some tests) has no messaging, so `DeleteProfile` has nothing to clean up.
    // ADR-0116
    messaging: Arc<crate::control::mcp_server::MessagingSlot>,
    // ADR-0155
    commands: CommandRoster,
    // ADR-0154
    deliveries: CommandDeliveries,
    /// The commands this daemon answers by itself — delivery stage 1 and one side of the discovery list (`command_delivery`).
    // ADR-0155
    locals: Arc<dyn LocalCommands>,
    usage: Arc<UsageService>,
    /// The peer-state subscriptions and the app route for questions (ADR-0394).
    peer_state: Arc<PeerStateHub>,
    shutdown_tx: watch::Sender<bool>,
    stop: Arc<StopLatch>,
    /// The harness registry the create arms check ids and read modes through — the manager's own port
    /// ([`AgentManager::harnesses`]), a shared handle; only tests swap in a fake (an untrusted third-party plugin harness
    /// does not come from the native registry · ADR-0012).
    // ADR-0441
    harnesses: Arc<dyn HarnessLookup>,
}

impl ConnectionCore {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        manager: Arc<AgentManager>,
        multiview: MultiViewState,
        fanout: Arc<dyn FrameFanout>,
        control_registry: Arc<ControlRegistry>,
        messaging: Arc<crate::control::mcp_server::MessagingSlot>,
        commands: CommandRoster,
        deliveries: CommandDeliveries,
        locals: Arc<dyn LocalCommands>,
        usage: Arc<UsageService>,
        peer_state: Arc<PeerStateHub>,
        shutdown_tx: watch::Sender<bool>,
        stop: Arc<StopLatch>,
    ) -> Self {
        let harnesses = manager.harnesses();
        Self {
            manager,
            multiview,
            fanout,
            control_registry,
            messaging,
            commands,
            deliveries,
            locals,
            usage,
            peer_state,
            shutdown_tx,
            stop,
            harnesses,
        }
    }

    #[cfg(test)]
    fn with_harnesses(mut self, harnesses: Arc<dyn HarnessLookup>) -> Self {
        self.harnesses = harnesses;
        self
    }

    pub fn usage(&self) -> &UsageService {
        &self.usage
    }

    pub fn peer_state(&self) -> &PeerStateHub {
        &self.peer_state
    }

    pub fn multiview(&self) -> &MultiViewState {
        &self.multiview
    }

    pub fn commands(&self) -> &CommandRoster {
        &self.commands
    }

    pub fn deliveries(&self) -> &CommandDeliveries {
        &self.deliveries
    }

    pub fn fanout(&self) -> &dyn FrameFanout {
        self.fanout.as_ref()
    }

    pub fn manager(&self) -> &Arc<AgentManager> {
        &self.manager
    }

    /// A name the daemon answers by itself cannot be registered by a client — a collision is rejected with `CONFLICT`.
    ///
    /// Accepting it would report success while giving no traffic: delivery is answered first by the daemon (stage 1,
    /// `command_delivery::deliver`), so no envelope reaches that owner. ★The whole packet is rejected, not just the colliding name★
    /// (all-or-nothing like the roster's own collisions — `Roster::update` doc), decided before touching the roster. `CONFLICT`, not
    /// `INVALID_ARGUMENT`: the packet is fine, the daemon's state already holds the name.
    // ADR-0155
    fn refuse_names_i_answer(&self, decls: &[CommandDecl]) -> Result<(), CommandError> {
        // Count every colliding name: registration is once at attach (TRD §3-7 clause 1), so naming only the first costs one reconnect per name.
        // The log sanitizer is used though the destination is a response wording (canonical split: `control::agent::preview` doc): the
        // receiver is a program that flows the value into its logs/UI, so raw control characters would plant a forged entry in its log; there
        // is no original-value comparison to preserve, and truncation is marked (`…`). The quoted-name shape matches the roster disconnect
        // log (`logged_names` of `command_roster`).
        let clashing: Vec<String> = decls
            .iter()
            .filter(|decl| self.locals.claim(&decl.name).is_some())
            .map(|decl| format!("'{}'", sanitize_for_log(&decl.name)))
            .collect();
        if clashing.is_empty() {
            return Ok(());
        }
        Err(CommandError::of(
            ErrorCode::Conflict,
            format!(
                "answered by this daemon itself, so they cannot be registered: {} — pick different names; this packet was not applied",
                clashing.join(", ")
            ),
        ))
    }

    /// sink.enqueue failure (SinkError) is ignored: the adapter's enqueue is non-blocking (try_send), so on a saturated queue it
    /// drops and signals close at once; the end point (connection close) is the same either way.
    pub async fn dispatch(
        &self,
        cmd: AgentCommand,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) -> DispatchFlow {
        // ★No `_ =>`★: this exhaustive match gives a compile error per new variant, the only point asking "was the wiring forgotten".
        match cmd {
            AgentCommand::Spawn {
                profile_id,
                request_id,
            } => {
                self.handle_spawn(profile_id, request_id, session, sink)
                    .await
            }
            AgentCommand::Kill {
                agent_id,
                request_id,
            } => self.handle_kill(agent_id, request_id, sink).await,
            AgentCommand::Interrupt {
                agent_id,
                request_id,
            } => self.handle_interrupt(agent_id, request_id, session, sink),
            AgentCommand::WriteStdin {
                agent_id,
                data,
                request_id,
            } => self.handle_write_stdin(agent_id, data, request_id, session, sink),
            AgentCommand::Resize {
                agent_id,
                cols,
                rows,
                viewport_id,
            } => self.handle_resize(agent_id, cols, rows, viewport_id, session, sink),
            AgentCommand::Subscribe {
                agent_id,
                epoch,
                after_seq,
            } => {
                if self.handle_subscribe(agent_id, epoch, after_seq, &session.subs, sink)
                    == DispatchFlow::Close
                {
                    return DispatchFlow::Close;
                }
            }
            AgentCommand::Unsubscribe { agent_id } => self.handle_unsubscribe(agent_id, session),
            AgentCommand::AcquireInput {
                agent_id,
                request_id,
            } => self.handle_acquire_input(agent_id, request_id, session, sink),
            AgentCommand::ReleaseInput {
                agent_id,
                request_id,
            } => self.handle_release_input(agent_id, request_id, session, sink),
            AgentCommand::ListAgents { request_id } => {
                let _ = sink.enqueue(Outbound::event(AgentEvent::AgentList {
                    request_id,
                    agents: core_agents_to_wire(self.manager.list_agents()),
                }));
            }
            AgentCommand::StopDaemon {
                force,
                kill_agents,
                request_id,
            } => return self.handle_stop_daemon(force, kill_agents, request_id, sink),
            AgentCommand::SpawnByCwd {
                cwd,
                launch,
                request_id,
                delivery,
            } => {
                self.handle_spawn_by_cwd(cwd, launch, request_id, delivery, session, sink)
                    .await
            }
            AgentCommand::ListProfiles { request_id } => {
                self.handle_list_profiles(request_id, sink)
            }
            AgentCommand::CreateProfile {
                name,
                cwd,
                env,
                auto_restore,
                launch,
                request_id,
            } => {
                self.handle_create_profile(
                    name,
                    cwd,
                    env,
                    auto_restore,
                    launch,
                    request_id,
                    session,
                    sink,
                )
                .await
            }
            AgentCommand::DeleteProfile {
                profile_id,
                request_id,
            } => self.handle_delete_profile(profile_id, request_id, session, sink),
            AgentCommand::SpawnProfile {
                profile_id,
                resume,
                request_id,
            } => {
                self.handle_spawn_profile(profile_id, resume, request_id, session, sink)
                    .await
            }
            AgentCommand::SetProfileAutoRestore {
                profile_id,
                auto_restore,
                request_id,
            } => self.handle_set_profile_auto_restore(
                profile_id,
                auto_restore,
                request_id,
                session,
                sink,
            ),
            AgentCommand::RenameProfile {
                profile_id,
                name,
                request_id,
            } => self.handle_rename_profile(profile_id, name, request_id, session, sink),
            AgentCommand::ReparentProfile {
                child_id,
                parent_id,
                request_id,
            } => self.handle_reparent_profile(child_id, parent_id, request_id, session, sink),
            AgentCommand::GetSnapshot {
                agent_id,
                request_id,
            } => self.handle_get_snapshot(agent_id, request_id, sink),
            AgentCommand::SetEnvelopeFormat { format, request_id } => {
                self.handle_set_envelope_format(format, request_id, sink)
            }
            AgentCommand::RegisterCommands {
                owner: claimed,
                decls,
                catalog_version,
                request_id,
            } => self.handle_register_commands(
                claimed,
                decls,
                catalog_version,
                request_id,
                session,
                sink,
            ),
            AgentCommand::UpdateCommands {
                owner: claimed,
                added,
                removed,
                request_id,
            } => self.handle_update_commands(claimed, added, removed, request_id, session, sink),
            AgentCommand::ListCommands { request_id } => {
                self.handle_list_commands(request_id, sink)
            }
            AgentCommand::Command { envelope } => self.handle_command(envelope, session, sink),
            AgentCommand::CommandOutcome { reply } => {
                self.handle_command_outcome(reply, session, sink)
            }
            AgentCommand::ListQueuedInputs {
                agent_id,
                request_id,
            } => self.handle_list_queued_inputs(agent_id, request_id, sink),
            AgentCommand::CancelQueuedInput {
                agent_id,
                input_id,
                request_id,
            } => self.handle_cancel_queued_input(agent_id, input_id, request_id, session, sink),
            AgentCommand::UsageSubscribe { vendors } => {
                self.handle_usage_subscribe(vendors, session)
            }
            // ADR-0372: the language of the daemon's own dialogs. No answer — the shell does not wait on it.
            AgentCommand::SetUiLanguage { language } => {
                self.control_registry.set_ui_language(&language);
                // The app's request cards carry the question in this language too (ADR-0394) — rebuild them now.
                self.peer_state.nudge();
            }
            // ADR-0394, ADR-0468: the shell's subscription (its UI is built), which also routes the questions to the app. No answer —
            //   the state goes out by broadcast.
            AgentCommand::PeerSubscribe { subscribed } => {
                self.peer_state.replace(session.conn_id, subscribed);
            }
            AgentCommand::RefreshUsageLimits { vendor, request_id } => {
                self.handle_refresh_usage_limits(vendor, request_id, sink)
                    .await
            }
        }
        DispatchFlow::Continue
    }

    async fn handle_spawn(
        &self,
        profile_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // ★Do not call `spawn_agent` directly — the activation entrance must be one★: it neither records nor clears the "last failure"
        // (ADR-0172) and has no reactivation guard. Only difference from `SpawnProfile`: no mode derivation (always Fresh).
        // ADR-0172
        // A person's launch from the screen: the success is `Spawned` with the notices and, for a changed set,
        //   the token the screen's popup acknowledges (`agent.noticesShown`) — only that records the set. A
        //   launch block still answers with its reasons, and a person's launch keeps them.
        // ADR-0491
        // TRD S25 §5-2 16
        match self.manager.agent_snapshot(profile_id) {
            Some(profile) => {
                // Hand this to the blocking pool, never call it here: `activate_profile` blocks until an outcome on a connection-declaring transport
                // (backstop 15 s) and, on a failure verdict, runs the teardown `session.kill` (pump join bounded by 5 s) — ~20 s with no yield point,
                // tying up an async worker (N stuck activations take N workers and stall other connections). `Kill` and `StopDaemon` do the same;
                // the bus sibling is covered by `blocking_handler` (`agent::commands::make_table`).
                let mgr = self.manager.clone();
                let started = tokio::task::spawn_blocking(move || {
                    mgr.activate_profile_reporting(
                        &profile,
                        SpawnMode::Fresh,
                        NoticeDelivery::OnAcknowledgement,
                        LaunchOrigin::Screen,
                    )
                })
                .await
                .unwrap_or_else(|e| {
                    Err(PtyError::SpawnFailed(format!(
                        "activation task failed: {e}"
                    )))
                });
                // ★Push regardless of the outcome, even a store refusal★: an activation failure records that entry's "last failure" (ADR-0172 · ADR-0291 E2).
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
                match started {
                    Ok(activated) => {
                        let _ =
                            sink.enqueue(Outbound::event(spawned_event(request_id, &activated)));
                    }
                    Err(e) => {
                        let _ = sink.enqueue(Outbound::event(activation_error(
                            session.conn_id,
                            "Spawn",
                            &format!("agent {profile_id} was not started"),
                            request_id,
                            e,
                        )));
                    }
                }
            }
            None => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
        }
    }

    async fn handle_kill(&self, agent_id: AgentId, request_id: RequestId, sink: &dyn OutboundSink) {
        // Off the async worker: `kill_agent` blocks until the transport shuts down, and a blocked worker starves tasks in its unstealable
        // LIFO slot, this connection's writer included (T-79). Awaited, so the reply still follows the kill.
        let mgr = self.manager.clone();
        let result = tokio::task::spawn_blocking(move || mgr.kill_agent(agent_id))
            .await
            .map_err(|e| format!("kill task failed: {e}"))
            .and_then(|killed| killed.map_err(|e| e.to_string()));
        reply(sink, request_id, result);
    }

    fn handle_interrupt(
        &self,
        agent_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let result = match self.multiview.check_input(agent_id, session.conn_id) {
            LeasePass::Allow => self.manager.interrupt(agent_id).map_err(|e| e.to_string()),
            LeasePass::Denied => Err(INPUT_LOCKED_REFUSAL.to_string()),
        };
        reply(sink, request_id, result);
    }

    fn handle_write_stdin(
        &self,
        agent_id: AgentId,
        data: Vec<u8>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // ADR-0231: input typed by a viewer = human input (`User`) — mid-turn the only entrance that can reach the pending list.
        let result = match self.multiview.check_input(agent_id, session.conn_id) {
            LeasePass::Allow => self
                .manager
                .write_stdin(agent_id, &data, InputOrigin::User)
                .map_err(|e| e.to_string()),
            LeasePass::Denied => Err(INPUT_LOCKED_REFUSAL.to_string()),
        };
        reply(sink, request_id, result);
    }

    fn handle_resize(
        &self,
        agent_id: AgentId,
        cols: u16,
        rows: u16,
        viewport_id: Option<String>,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let target = match viewport_id {
            Some(v) => {
                {
                    let mut owned = session
                        .owned_viewports
                        .lock()
                        .expect("owned_viewports poisoned");
                    if !owned.iter().any(|(a, vid)| *a == agent_id && vid == &v) {
                        owned.push((agent_id, v.clone()));
                    }
                }
                self.multiview
                    .set_viewport(agent_id, v, cols, rows)
                    .unwrap_or((cols, rows))
            }
            // No viewport_id (v1 frontend) = bypass negotiation, resize directly to that size.
            None => (cols, rows),
        };
        if let Err(e) = self.manager.resize(agent_id, target.0, target.1) {
            send_error(sink, None, format!("resize failed: {e}"));
        }
    }

    fn handle_unsubscribe(&self, agent_id: AgentId, session: &ConnectionSession) {
        let sink_id = session
            .subs
            .lock()
            .expect("subs poisoned")
            .remove(&agent_id);
        if let Some(sid) = sink_id {
            let _ = self.manager.unsubscribe(agent_id, sid);
        }
    }

    fn handle_acquire_input(
        &self,
        agent_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self.multiview.acquire(agent_id, session.conn_id) {
            Ok(true) => {
                broadcast_lease_changed(self.fanout.as_ref(), agent_id, true);
                reply(sink, request_id, Ok(()));
            }
            Ok(false) => reply(sink, request_id, Ok(())),
            Err(()) => reply(
                sink,
                request_id,
                Err("input held by another viewer".to_string()),
            ),
        }
    }

    fn handle_release_input(
        &self,
        agent_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self.multiview.release(agent_id, session.conn_id) {
            Ok(true) => {
                broadcast_lease_changed(self.fanout.as_ref(), agent_id, false);
                reply(sink, request_id, Ok(()));
            }
            Ok(false) => reply(sink, request_id, Ok(())),
            Err(()) => reply(
                sink,
                request_id,
                Err("input lease held by another viewer".to_string()),
            ),
        }
    }

    fn handle_stop_daemon(
        &self,
        force: bool,
        kill_agents: bool,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) -> DispatchFlow {
        // ADR-0350 decision 4: while a stop runs, any `StopDaemon` (any connection, any `force`) only joins — checked before the
        //   force policy, so a joiner is not refused for the agents the running stop is ending.
        if self.stop.stopping.load(Ordering::SeqCst) {
            reply(sink, request_id, Ok(()));
            return DispatchFlow::Close;
        }

        // ── M4: force policy ──────────────────────────────────────────────────
        // A refusal leaves the latch unset. A force=false refusal prevents accidentally killing every live PTY session. Only truly active sessions count (not Exited/Killed/Failed/Exiting).
        let active_count = self
            .manager
            .list_agents()
            .iter()
            .filter(|a| matches!(a.status, CoreStatus::Running))
            .count();
        if !force && active_count > 0 {
            send_error(
                sink,
                Some(request_id),
                format!(
                    "active agents present ({active_count}); use force=true to stop the daemon"
                ),
            );
            return DispatchFlow::Continue;
        }

        // `kill_agents` is ignored in v1 (always kill): children sit in the daemon's KILL_ON_JOB_CLOSE Job and die with it, so detach is
        // impossible in the current Job model. The flag stays in protocol for a future detach.
        let _ = kill_agents;
        // The shutdown runs in its own task: the network layer (`link::server`) aborts this connection's dispatch task when the client closes,
        // and an awaited `shutdown_all` would never reach `shutdown_tx` — the daemon survived with its agents killed (TRD S21 trd-3-2-u5 §3-4).
        // Two requests that both passed the force policy race here; the loser joins. `run()`'s `select!` watches `shutdown_tx`.
        if !self.stop.stopping.swap(true, Ordering::SeqCst) {
            #[cfg(test)]
            self.stop.shutdowns_spawned.fetch_add(1, Ordering::SeqCst);
            let mgr = self.manager.clone();
            let shutdown_tx = self.shutdown_tx.clone();
            tokio::spawn(async move {
                let _ = tokio::task::spawn_blocking(move || mgr.shutdown_all()).await;
                let _ = shutdown_tx.send(true);
            });
        }

        // `Close` flushes queued frames before closing (`link::server` → `close_after_flush`), so this Ack goes out first — still best
        // effort: bounded by the 2 s flush and refused if the outbound queue is full.
        reply(sink, request_id, Ok(()));
        DispatchFlow::Close
    }

    // ── profile CRUD + ad-hoc spawn (phase4 stage 1) ───────────────────────────────
    // An unchosen launch is refused, not defaulted: a quiet default would bring up an agent other than the one requested. The wording
    // names the field to fill.
    async fn handle_spawn_by_cwd(
        &self,
        cwd: String,
        launch: Option<WireSpawnCommand>,
        request_id: RequestId,
        delivery: SpawnDelivery,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ADR-0441: the launch shape is carried as sent — a harness with its mode and extra arguments, or a program
        //   (resolved by its kind, never through the registry).
        let launch = match launch {
            None => {
                reply(sink, request_id, Err(MISSING_HARNESS.to_string()));
                return;
            }
            Some(WireSpawnCommand::Program { program, args }) => {
                NewLaunch::Program { program, args }
            }
            Some(WireSpawnCommand::Harness {
                harness,
                mode,
                extra_args,
            }) => {
                // ADR-0441: the daemon is the one authority on ids — an id the registry does not accept now is
                //   refused here, without waiting, with the unknown-harness wording (the shell's old unknown-backend text, reworded — ADR-0448).
                if self.harnesses.known(&harness).is_err() {
                    reply(
                        sink,
                        request_id,
                        Err(unknown_harness_text(
                            self.harnesses.as_ref(),
                            &harness,
                            "Not spawned.",
                        )),
                    );
                    return;
                }
                NewLaunch::Harness {
                    harness,
                    mode: mode.map(output_format_from_wire),
                    extra_args,
                }
            }
        };
        // The body checks the launch (the id and the mode, or a blank program) before anything is registered, so
        //   a refusal leaves no profile and writes no last failure (ADR-0172).
        // ADR-0270
        let harnesses = self.harnesses.clone();
        let roster = RosterFanout::new(self.fanout.clone(), self.manager.clone());
        // ★Hand it to the blocking pool★ — this verb also runs the launch-material check (it can wait on the library lock) and the real
        //   process creation synchronously with no yield. The canonical reason is the same comment on the `Spawn` arm above.
        // TRD S25 §5-2 4
        let mgr = self.manager.clone();
        // ADR-0348
        let joined = tokio::task::spawn_blocking(move || {
            create_and_start(
                mgr.as_ref(),
                &roster,
                NewAgent {
                    cwd,
                    name: None,
                    launch,
                    harnesses: harnesses.as_ref(),
                    delivery: delivery_for(delivery),
                    origin: LaunchOrigin::Screen,
                    attach: NewAgentAttach::Setting,
                },
            )
        })
        .await;
        let event = match joined {
            Ok(Ok(Created { activated, .. })) => spawned_event(request_id, &activated),
            // The door check above already refused an id the registry does not accept; a change in between (a
            //   plugin switched off) is refused here with the same wording.
            Ok(Err(CreateRefused::UnknownHarness { word, .. })) => error_event(
                Some(request_id),
                unknown_harness_text(self.harnesses.as_ref(), &word, "Not spawned."),
            ),
            Ok(Err(CreateRefused::BlankProgram { text })) => {
                error_event(Some(request_id), format!("{text} Not spawned."))
            }
            Ok(Err(CreateRefused::Mode { reason })) => {
                error_event(Some(request_id), format!("{reason}. Not spawned."))
            }
            // Not reached: this door attaches the setting and judges no list.
            Ok(Err(CreateRefused::Presets(refusal))) => error_event(
                Some(request_id),
                format!("the presets were refused: {refusal:?}"),
            ),
            Ok(Err(CreateRefused::NotCreated(e))) => activation_error(
                conn_id,
                "SpawnByCwd",
                "the agent was not created or started",
                request_id,
                e,
            ),
            // The agent stays registered and asleep — `INTERNAL` (the bus `agent.spawn` code for the same
            //   end) and its id, so the caller wakes it instead of creating another.
            // ADR-0348 · TRD S25 step 20 (U3)
            Ok(Err(CreateRefused::CreatedAsleep { id, name, error })) => AgentEvent::Error {
                request_id: Some(request_id),
                launch_blocked: launch_blocked_args(&error),
                message: CommandError::internal(created_but_not_started(&name, id, &error))
                    .to_string(),
                created_agent_id: Some(id),
            },
            Err(e) => activation_error(
                conn_id,
                "SpawnByCwd",
                "the agent was not created or started",
                request_id,
                PtyError::SpawnFailed(format!("spawn task failed: {e}")),
            ),
        };
        let _ = sink.enqueue(Outbound::event(event));
    }

    fn handle_list_profiles(&self, request_id: RequestId, sink: &dyn OutboundSink) {
        let _ = sink.enqueue(Outbound::event(AgentEvent::ProfileList {
            request_id,
            profiles: core_profiles_to_wire(self.manager.agent_snapshots()),
        }));
    }

    #[allow(clippy::too_many_arguments)]
    async fn handle_create_profile(
        &self,
        name: String,
        cwd: String,
        env: Vec<(String, String)>,
        auto_restore: bool,
        launch: Option<WireSpawnCommand>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        let Some(launch) = launch else {
            reply(sink, request_id, Err(MISSING_HARNESS.to_string()));
            return;
        };
        // ADR-0441: an id the registry does not accept now is refused before anything is stored (no profile that
        //   could never wake); a program is stored by its kind.
        let command = match create_profile_launch(self.harnesses.as_ref(), launch) {
            Ok(command) => command,
            Err(refusal) => {
                reply(sink, request_id, Err(refusal));
                return;
            }
        };
        let profile = CoreProfile::new(
            name,
            command,
            std::path::PathBuf::from(cwd),
            env,
            auto_restore,
        );
        // ★A version with a caller — if the store does not accept it, do not register and answer an error (no broadcast)★.
        // ADR-0291 R17 (D3)
        // ADR-0490: the tree's create menu is a creation path too — the setting applied is inserted only while
        //   the registry still holds it (a rename or delete rewriting it rewrites the roster in the same lock), else
        //   applied again.
        // ADR-0520 decision 6: off the async worker — the default-preset check reads under the library lock, which a
        //   write may hold; awaited, so the reply still follows the create.
        let mgr = self.manager.clone();
        let created = tokio::task::spawn_blocking(move || loop {
            let setting = mgr.new_agent_preset();
            let mut attached = profile.clone();
            setting.apply_to(&mut attached, mgr.default_preset_present());
            match mgr.try_create_agent_if(attached, |now| *now == setting) {
                Ok(Some(stored)) => break Ok(stored),
                Ok(None) => tracing::debug!(
                    conn_id,
                    "CreateProfile: the preset attached to new agents changed before the insert; applying it again"
                ),
                Err(e) => break Err(e),
            }
        })
        .await;
        let created = match created {
            Ok(created) => created,
            Err(e) => {
                reply(sink, request_id, Err(format!("create task failed: {e}")));
                return;
            }
        };
        match created {
            Ok(stored) => {
                let wire = profile_to_wire(&stored);
                // Reply with one Created — no Ack (prevents a duplicate resolve).
                let _ = sink.enqueue(Outbound::event(AgentEvent::Created {
                    request_id,
                    profile: wire,
                }));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    conn_id,
                    "CreateProfile",
                    "the profile was not created",
                    e,
                )),
            ),
        }
    }

    fn handle_delete_profile(
        &self,
        profile_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // Delete cleanup hook (ADR-0116 decision 3): the only profile removal point. Lock-order obligation and gate axis are canonical in
        // `handle_profile_deleted`; decision and cleanup are by profile id, the pre-removal name is for logs only (ADR-0309 decision 6).
        // The trigger (roster absence) is the kernel's DeliveryPort decision; checking here would split it.
        let deleted_name = self
            .manager
            .agent_snapshot(profile_id)
            .map(|p| p.canonical_name_when_live());
        // ★If the store does not accept it nothing was deleted★: answer an error with no `Ack` · broadcast · cleanup hook, or a live profile's
        // parked mail · contracts would be cleaned.
        // ADR-0291 R17 (D3)
        if let Err(e) = self.manager.try_delete_agent(profile_id) {
            let message = profile_error_text(
                session.conn_id,
                "DeleteProfile",
                &format!("profile {profile_id} was not deleted"),
                e,
            );
            reply(sink, request_id, Err(message));
            return;
        }
        reply(sink, request_id, Ok(()));
        broadcast_profile_list(self.fanout.as_ref(), &self.manager);
        if let (Some(name), Some(messaging)) = (deleted_name, self.messaging.get()) {
            // No child stdin blocking write on this path (queue cleanup + ledger transition + a short roster snapshot), so it runs in this
            // async context without spawn_blocking.
            let out = messaging.handle_profile_deleted(profile_id, &name);
            tracing::debug!(
                profile = %profile_id,
                // The name is a client-chosen string checked only for non-empty (core `profile.rs`), so shape · length are bounded here
                // ([`sanitize_for_log`]). The hook above gets the original.
                name = %sanitize_for_log(&name),
                skipped_live = out.skipped_live,
                parked_failed = out.failed_parked,
                contracts_failed = out.failed_contracts,
                "profile deleted — running the messaging delete-cleanup hook (ADR-0116 decision 3)"
            );
        }
    }

    async fn handle_spawn_profile(
        &self,
        profile_id: AgentId,
        resume: bool,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // Mode derives from whether a session exists (ADR-0076): "agent activation = resume the existing session; for fresh, make a new
        // agent". A stored session means Resume regardless of the wire `resume` flag (the frontend sends false); resume=true is respected even
        // without a session.
        // Without a handle that request does not resume (ADR-0226): for backends resuming by stored handle (claude·codex)
        // `AgentManager::resume_no_fallback` hands it to the new-conversation path and reports `RestoreOutcome::Started` (canonical:
        // `opens_a_new_conversation`).
        match self.manager.agent_snapshot(profile_id) {
            Some(profile) => {
                // Blocking pool — reason as in the `Spawn` branch. Fresh falls here too: a connection-declaring path waits for the outcome regardless of mode (ADR-0201).
                // The screen shows the notices in its popup, and only its acknowledgement (`agent.noticesShown`)
                //   records the set — a reply lost with its window records nothing.
                // ADR-0341
                // ADR-0491
                // TRD S25 §5-2 16
                // The mode is decided inside the pool task, not on the async worker: asking the harness may wait
                //   for a loading one (ADR-0441). The sid branch asks the harness (ADR-0185) whether the stored sid is
                //   resumable by that launch; an explicit `resume` does not ride that predicate. An unavailable
                //   harness fails this wake with its reason (recorded — ADR-0082).
                let mgr = self.manager.clone();
                let profile_for_task = profile.clone();
                // ADR-0441: one launch budget for this wake — the mode decision and the activation answer within
                //   the same deadline.
                let started = tokio::task::spawn_blocking(move || {
                    let call = launch_budget();
                    let mode = mgr.activation_mode(&profile_for_task, resume, &call)?;
                    mgr.activate_profile_within(
                        &profile_for_task,
                        mode,
                        NoticeDelivery::OnAcknowledgement,
                        LaunchOrigin::Screen,
                        &call,
                    )
                })
                .await
                .unwrap_or_else(|e| {
                    Err(engram_dashboard_agent::types::PtyError::SpawnFailed(
                        format!("activation task failed: {e}"),
                    ))
                });
                // ★Push the profile list whichever way the outcome goes★ (ADR-0172/0162): activation clears the entry's "last failure" on success and
                //   records it on failure (a store refusal too — ADR-0291 E2), and that axis flows only through the profile list. The bus `agent.spawn`
                //   must do the same (CLAUDE.md 「LLM-우선 제어」). // hangul-ok
                //   Its pair is `core::agent::commands::{wake_existing, create_and_start}`.
                match started {
                    Ok(activated) => {
                        let _ =
                            sink.enqueue(Outbound::event(spawned_event(request_id, &activated)));
                    }
                    Err(e) => {
                        let _ = sink.enqueue(Outbound::event(activation_error(
                            session.conn_id,
                            "SpawnProfile",
                            &format!("agent {profile_id} was not started"),
                            request_id,
                            e,
                        )));
                    }
                }
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            None => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
        }
    }

    // The three below are versions with a caller — if the store does not accept it nothing changes and an
    //   error is answered with no broadcast.
    // ADR-0291 R17 (D3)
    fn handle_set_profile_auto_restore(
        &self,
        profile_id: AgentId,
        auto_restore: bool,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self
            .manager
            .try_set_agent_auto_restore(profile_id, auto_restore)
        {
            Ok(true) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(false) => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    session.conn_id,
                    "SetProfileAutoRestore",
                    &format!("the auto-restore flag of profile {profile_id} was not changed"),
                    e,
                )),
            ),
        }
    }

    fn handle_rename_profile(
        &self,
        profile_id: AgentId,
        name: Option<String>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self.manager.try_rename_agent(profile_id, name) {
            Ok(CoreRenameOutcome::Renamed(_)) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
                // For a live agent the list name (`AgentInfo.name`) also changes (a dormant profile's list stays as is) — the shell's tab auto
                //   name · window title read the name only from this list (TRD S26-window-chrome §4-3).
                broadcast_agent_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(CoreRenameOutcome::Unchanged(_)) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(CoreRenameOutcome::NotFound) => reply(
                sink,
                request_id,
                Err(format!("profile not found: {profile_id}")),
            ),
            Ok(CoreRenameOutcome::Exhausted) => reply(
                sink,
                request_id,
                Err(format!(
                    "name suffix space exhausted — cannot assign a unique name: {profile_id}"
                )),
            ),
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    session.conn_id,
                    "RenameProfile",
                    &format!("profile {profile_id} was not renamed"),
                    e,
                )),
            ),
        }
    }

    fn handle_reparent_profile(
        &self,
        child_id: AgentId,
        parent_id: Option<AgentId>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self.manager.try_reparent_agent(child_id, parent_id) {
            Ok(Reparent::Moved) => {
                reply(sink, request_id, Ok(()));
                broadcast_profile_list(self.fanout.as_ref(), &self.manager);
            }
            Ok(Reparent::Refused) => reply(
                sink,
                request_id,
                Err(format!(
                    "reparent rejected (missing/self-parent/cycle/2-level): child={child_id}"
                )),
            ),
            // ADR-0485: the refusals the tree cannot explain — they come from agents this build does not show.
            Ok(Reparent::RefusedForKeptChildren) => reply(
                sink,
                request_id,
                Err(format!("{KEPT_CHILDREN_REFUSAL} child={child_id}")),
            ),
            Ok(Reparent::RefusedForKeptParent) => reply(
                sink,
                request_id,
                Err(format!("{KEPT_PARENT_REFUSAL} child={child_id}")),
            ),
            Err(e) => reply(
                sink,
                request_id,
                Err(profile_error_text(
                    session.conn_id,
                    "ReparentProfile",
                    &format!("profile {child_id} was not moved"),
                    e,
                )),
            ),
        }
    }

    fn handle_get_snapshot(
        &self,
        agent_id: AgentId,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) {
        // Reply with one Snapshot — no separate Ack (prevents a duplicate resolve).
        match self.manager.get_snapshot(agent_id) {
            Ok(chunks) => {
                let _ = sink.enqueue(Outbound::event(AgentEvent::Snapshot {
                    request_id,
                    agent_id,
                    chunks: chunks.iter().map(snapshot_chunk_to_wire).collect(),
                }));
            }
            Err(e) => reply(sink, request_id, Err(e.to_string())),
        }
    }

    fn handle_set_envelope_format(
        &self,
        format: WireEnvelopeFormat,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) {
        // No broadcast — global state is observed on the next message, not a list push target.
        let core_format = match format {
            WireEnvelopeFormat::Colon => CoreEnvelopeFormat::Colon,
            WireEnvelopeFormat::Xml => CoreEnvelopeFormat::Xml,
        };
        self.control_registry.set_envelope_format(core_format);
        reply(sink, request_id, Ok(()));
    }

    // ── command bus registration wire (ADR-0155/0156, TRD §3-7) ──────────────────────────────
    fn handle_register_commands(
        &self,
        claimed: WireOwnerToken,
        decls: Box<RawValue>,
        catalog_version: u32,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ★Do not replace `attached_owner` with the derived `CommandRoster::owner_of` — no test catches it★: today both give the same log, and a diverging
        // state (stored ≠ derived) cannot be made at this layer (the roster table is private to `command_roster`). Replacing it would
        // quietly let impersonation through in slice B (cause = the `note_claimed_owner` comment; the three tests calling that function
        // directly bite the decision).
        // ADR-0154
        note_claimed_owner(
            session,
            &owner_from_wire(claimed),
            self.commands.attached_owner(conn_id).as_ref(),
        );
        let decls = match decls_from_wire(&decls) {
            Ok(decls) => decls,
            Err(e) => {
                reply_roster(
                    sink,
                    conn_id,
                    "register",
                    request_id,
                    Err(broken_decls_refusal(&e)),
                );
                return;
            }
        };
        // ★Do not refuse by `catalog_version`★: the generation number is per crate, so comparing it with the receiver's own is wrong —
        // it is for diagnostics (TRD §4-①).
        tracing::debug!(
            conn = conn_id,
            catalog_version,
            names = decls.len(),
            "command registration"
        );
        reply_roster(
            sink,
            conn_id,
            "register",
            request_id,
            self.refuse_names_i_answer(&decls)
                .and_then(|()| self.commands.register(conn_id, decls)),
        );
    }

    fn handle_update_commands(
        &self,
        claimed: WireOwnerToken,
        added: Box<RawValue>,
        removed: Vec<String>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // Do not replace `attached_owner` with the derived `CommandRoster::owner_of` (see the same note in the registration arm).
        // ADR-0154
        note_claimed_owner(
            session,
            &owner_from_wire(claimed),
            self.commands.attached_owner(conn_id).as_ref(),
        );
        let added = match decls_from_wire(&added) {
            Ok(added) => added,
            Err(e) => {
                reply_roster(
                    sink,
                    conn_id,
                    "update",
                    request_id,
                    Err(broken_decls_refusal(&e)),
                );
                return;
            }
        };
        tracing::debug!(
            conn = conn_id,
            added = added.len(),
            removed = removed.len(),
            "command diff"
        );
        reply_roster(
            sink,
            conn_id,
            "update",
            request_id,
            self.refuse_names_i_answer(&added)
                .and_then(|()| self.commands.update(conn_id, added, removed)),
        );
    }

    fn handle_list_commands(&self, request_id: RequestId, sink: &dyn OutboundSink) {
        // The owner token is not passed down — the declarer is the owner, so the grade field is gone (TRD §3-7 amendment ㉠).
        //
        // The rule for merging the two sources rides the same function as the HTTP discovery route (`/control/commands`); writing it
        // back here would split the two surfaces' lists (canonical: `control::catalog::merge`).
        let entries = crate::control::catalog::merge(self.locals.decls(), self.commands.entries());
        let _ = sink.enqueue(Outbound::event(AgentEvent::CommandList {
            request_id,
            entries,
        }));
    }

    // The reply is not given here: after the round trip the delivery task sends it to the original connection (`command_delivery::deliver`)
    // through the frame outlet the roster holds (same single-writer queue). `sink` is used only for the broken-envelope refusal below.
    // ★Waiting for the round trip here is forbidden★: a connection's frames are handled one at a time, so when the owner is this connection
    // itself the `CommandOutcome` would sit in the inbound queue behind this command and never be taken out (self-deadlock, ADR-0081
    // decision 3 amendment). Splitting socket reads from handling does not remove it (one handling lane — [`dispatch_order`]), and moving
    // this to [`DispatchOrder::Detached`] would make classification do delivery's job (TRD §3-6).
    // ADR-0154
    fn handle_command(
        &self,
        envelope: Box<RawValue>,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ADR-0272 decision 6: a broken envelope means the number cannot be read — answer like the parse-failure branch
        //   (`Error{request_id: None}`) and keep the connection alive.
        let envelope = match envelope_from_wire(&envelope) {
            Ok(envelope) => envelope,
            Err(e) => {
                tracing::warn!(conn = conn_id, "cannot unpack the command envelope: {e}");
                send_error(sink, None, format!("invalid command envelope: {e}"));
                return;
            }
        };
        tracing::debug!(
            conn = conn_id,
            request_id = %envelope.request_id,
            name = %sanitize_for_log(&envelope.name),
            "command request — looking up the owner in the roster and delivering"
        );
        tokio::spawn(crate::command_delivery::deliver(
            self.commands.clone(),
            self.deliveries.clone(),
            Arc::clone(&self.locals),
            conn_id,
            envelope,
            crate::command_delivery::ENTRANCE_SOCKET,
        ));
    }

    // Attaches the owner's outcome to its round trip; the delivery task then sends the reply to the asking connection (`command_delivery`).
    // ★With no place to attach it, still do not stay silent★, or the sender burns its whole deadline: answer `Error{request_id: None}` — this frame
    //   has no correlation key of a request I issued (`command_request_id` gives `None`), and `CommandReply` would send that key's reply twice (TRD §4-⑤).
    // The two causes (a late outcome whose seat was reaped, an outcome nobody asked for) are not told apart: the table keeps no trace of
    //   passed keys (a growing list — why ADR-0150 dropped roster traces).
    // ADR-0154
    fn handle_command_outcome(
        &self,
        reply: Box<RawValue>,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ADR-0272 decision 6: a broken reply cannot be attached to any round trip — same disposition as the broken-envelope branch
        //   (`Error{request_id: None}` · connection lives); that round trip answers the caller at its own deadline.
        let reply = match reply_from_wire(&reply) {
            Ok(reply) => reply,
            Err(e) => {
                tracing::warn!(
                    conn = conn_id,
                    "cannot unpack the reply of the command outcome: {e}"
                );
                send_error(sink, None, format!("invalid command reply: {e}"));
                return;
            }
        };
        let request_id = reply.request_id;
        // The two causes differ in weight: "no place to attach" is a normal race (deadline passed first); "never delegated" is an impossible
        //   frame that would drown in the former's noise.
        let refusal = match self.deliveries.complete(reply) {
            OutcomeLanding::Attached => {
                tracing::debug!(conn = conn_id, %request_id, "attached the command outcome to its round trip");
                return;
            }
            OutcomeLanding::NoSeat => "no round trip is waiting for this outcome — it may have passed its deadline, or nothing asked for it",
            OutcomeLanding::NotDelegated => "this daemon answers that command itself, so it never handed it to anyone and takes no outcome for it",
        };
        // Only the first is a warn, the rest debug (latch: `stray_outcome_warned` doc).
        if !session.stray_outcome_warned.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                conn = conn_id,
                %request_id,
                refusal,
                "command outcome refused (logged once per connection)"
            );
        } else {
            tracing::debug!(conn = conn_id, %request_id, refusal, "command outcome refused (repeat)");
        }
        send_error(sink, None, refusal.to_string());
    }

    // Both branches call the same manager verbs as the bus `agent.listQueuedInputs` · `agent.cancelQueuedInput`; a failure puts the
    //   error code at the head of the `Error` wording (`CODE: wording`). A list lookup is a read, so it skips the input lease.
    // ADR-0231
    fn handle_list_queued_inputs(
        &self,
        agent_id: AgentId,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) {
        match self.manager.list_queued_inputs(agent_id) {
            Ok(listing) => {
                let _ = sink.enqueue(Outbound::event(queued_listing_to_wire(
                    request_id, agent_id, listing,
                )));
            }
            Err(e) => send_error(sink, Some(request_id), list_error_text(agent_id, e)),
        }
    }

    // The lease check is the same as `WriteStdin`: a non-holder is refused with the same wording and never reaches the manager.
    // ADR-0231
    fn handle_cancel_queued_input(
        &self,
        agent_id: AgentId,
        input_id: String,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        match self.multiview.check_input(agent_id, session.conn_id) {
            LeasePass::Denied => {
                send_error(sink, Some(request_id), INPUT_LOCKED_REFUSAL.to_string())
            }
            LeasePass::Allow => match self.manager.cancel_queued_input(agent_id, &input_id) {
                Ok(outcome) => {
                    let _ = sink.enqueue(Outbound::event(AgentEvent::QueuedInputCancelReply {
                        request_id,
                        agent_id,
                        input_id,
                        outcome: outcome.as_str().to_string(),
                    }));
                }
                Err(e) => send_error(
                    sink,
                    Some(request_id),
                    cancel_error_text(agent_id, &input_id, e),
                ),
            },
        }
    }

    // ── usage limits (TRD S21 usage-limit-slot §1-6) ───────────────────────────────────
    // The first sheet is sent by the service straight out this connection's outlet — it is not this line's answer.
    fn handle_usage_subscribe(&self, vendors: Vec<WireBackendKind>, session: &ConnectionSession) {
        let vendors = vendors.into_iter().filter_map(usage_vendor_key).collect();
        self.usage.replace_subscription(session.conn_id, vendors);
    }

    // ★No entry is an `Error`, not an `Ack`★: a quiet `Ack` would be read by the shell as "looked up" and it would wait forever for a value.
    async fn handle_refresh_usage_limits(
        &self,
        vendor: WireBackendKind,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) {
        let answered = match usage_vendor_key(vendor) {
            Some(key) => self
                .usage
                .request(key, RequestKind::Refresh)
                .await
                .is_some(),
            None => false,
        };
        if answered {
            reply(sink, request_id, Ok(()));
        } else {
            send_error(sink, Some(request_id), no_usage_text(vendor));
        }
    }

    /// ★Do not predict SubscribeAck from get_snapshot★: an evict between the predicted snapshot and the one subscribe_from replays would
    /// make Ack.replay_from/latest diverge from the first sent seq without the client noticing the loss. Every Ack field comes from
    /// the single snapshot outcome of subscribe_from.
    ///
    /// Two planes: the sink handed to subscribe_from (`agent_conn::FrameOutputSink`) is the output frame plane; only control
    /// (Ack/ReplayComplete/Error) goes through dispatch's `OutboundSink`. Both join the same frame outlet (one single-writer queue per
    /// connection), so FIFO holds — R1 hangs on this.
    ///
    /// A returned `Close` = close this connection; it arises only when `ReplayComplete` could not be queued.
    fn handle_subscribe(
        &self,
        agent_id: AgentId,
        requested_epoch: Option<u32>,
        after_seq: Option<u64>,
        subs: &Arc<Mutex<HashMap<AgentId, SinkId>>>,
        sink: &dyn OutboundSink,
    ) -> DispatchFlow {
        let manager = &self.manager;

        let (out_sink, replay_dropped) = sink.make_output_sink();

        // The incarnation marker of the Ack and `ReplayComplete`, and the resume marker of the Ack, come only from the `subscribe_from`
        //   response: a separate lookup lets the incarnation change before the replay, so the marker would name a different incarnation.
        // An enqueue failure is swallowed: control is small, and if the queue is full the replay using it is blocked and caught as truncated.
        // ADR-0226
        let on_ready = |reply: &SubscribeReply| {
            let outcome = &reply.outcome;
            let _ = sink.enqueue(Outbound::event(AgentEvent::SubscribeAck {
                agent_id,
                action: kind_to_action(outcome.kind),
                current_epoch: reply.incarnation.epoch,
                oldest_seq: outcome.oldest_seq,
                latest_seq: outcome.latest_seq,
                replay_from: outcome.replay_from,
                truncated: outcome.kind == ReplayKind::Truncated,
                continues_conversation: reply.incarnation.continues_conversation,
            }));
        };

        let reply = match manager.subscribe_from(
            agent_id,
            out_sink,
            after_seq,
            requested_epoch,
            on_ready,
        ) {
            Ok(r) => r,
            Err(e) => {
                // A nonexistent agent comes here — `subscribe_from` does not call `on_ready` when the session lookup fails, so no Ack goes out
                //   (contract of `AgentManager::subscribe_from`, pinned by core test `subscribe_from_err_never_invokes_on_ready`).
                // ★The refusal goes out as `SubscribeFailed`, not `Error` (load-bearing)★: `Subscribe` has no request_id, so `Error{request_id: None}`
                //   cannot identify the owner and the client's single-flight slot stayed a zombie — that agent's Subscribe never went out again. This
                //   point returns before the Ack, so "no Ack/Complete follows a refusal" holds and the client relies on it (see the AgentEvent docs).
                refuse_subscribe(sink, agent_id, format!("subscribe failed: {e}"));
                return DispatchFlow::Continue;
            }
        };
        let outcome = reply.outcome;

        let old = subs
            .lock()
            .expect("subs poisoned")
            .insert(agent_id, outcome.sink_id);
        if let Some(old_sid) = old {
            if old_sid != outcome.sink_id {
                let _ = manager.unsubscribe(agent_id, old_sid);
            }
        }

        // The kind-based truncated already went out in the Ack; this notifies only kind != Truncated with an actual drop during the
        //   synchronous replay send.
        if outcome.kind != ReplayKind::Truncated && replay_dropped.load(Ordering::Acquire) {
            send_error(
                sink,
                None,
                format!("replay truncated for agent {agent_id}: output dropped during replay; please refresh"),
            );
        }

        // ★This one cannot slip — if it cannot be queued the connection closes (load-bearing)★: after the Ack the client's single-flight slot is
        //   `acked`, and only `ReplayComplete` or a disconnect releases it (decisions of the shell's `daemon_client::replay_flight`). Slipping
        //   would block that agent's replay until the connection drops. Closing forces the disconnect and the client re-requests everything.
        // The queue can fill because Ack → replay frames → this event share one single-writer queue. Cost: the connection's other agents'
        //   subscriptions drop together — accepted, since keeping it alive would be a silent permanent block with no signal.
        if sink
            .enqueue(Outbound::event(AgentEvent::ReplayComplete {
                agent_id,
                epoch: reply.incarnation.epoch,
            }))
            .is_err()
        {
            tracing::error!(
                %agent_id,
                "could not put ReplayComplete in the queue (saturated) — closing the connection (otherwise that agent's replay is permanently blocked)"
            );
            return DispatchFlow::Close;
        }
        DispatchFlow::Continue
    }
}

fn reply(sink: &dyn OutboundSink, request_id: RequestId, result: Result<(), String>) {
    let ev = match result {
        Ok(()) => AgentEvent::Ack { request_id },
        Err(message) => error_event(Some(request_id), message),
    };
    let _ = sink.enqueue(Outbound::event(ev));
}

/// Turns a roster-operation failure into a reply, carrying the code too.
///
/// `Error` has no typed field, so it goes out as the `CommandError` Display (`CODE: wording`); without the code the caller must
/// pattern-match wording (TRD §4-⑦). No reply at all would hang the sender's `request_id` wait.
/// A refusal is logged on the server too (the reply alone leaves the operator no trace); the normal path is quiet. The wording quotes a
/// client string, so it goes through `sanitize_for_log`.
fn reply_roster(
    sink: &dyn OutboundSink,
    conn_id: ConnId,
    verb: &'static str,
    request_id: RequestId,
    result: Result<(), CommandError>,
) {
    if let Err(e) = &result {
        tracing::warn!(
            conn = conn_id,
            verb,
            code = %e.code(),
            "command roster refusal: {}",
            sanitize_for_log(e.message())
        );
    }
    reply(sink, request_id, result.map_err(|e| e.to_string()));
}

/// The owner token a registration packet writes is only an advertisement, not authority — the roster's owner is the value stored when
/// that connection attached (`actual`), sourced only from [`CommandRoster::attached_owner`].
///
/// ★Do not derive `actual` here★: against a derived value, once the stored value leaves the derivation an honest client is caught while
/// impersonation passes (a connection writing the old derived form `conn-<id>` slips by the format branch; ADR-0154). `None` (not
/// attached) has nothing to compare and goes to the format branch.
/// It does not refuse: the client cannot know its token (not on the wire), so refusing on mismatch would block every normal
/// registration; the mismatch itself is not raised either. Only a client writing our token format (`conn-<id>`, which arises only
/// inside the daemon) is raised, one line per connection with its own latch (not shared with the debug branch, or one harmless packet
/// would lock out the later warning). A blank field is not a claim. The printed length is truncated (unverified client string, no frame size cap).
// ADR-0155
fn note_claimed_owner(
    session: &ConnectionSession,
    claimed: &OwnerToken,
    actual: Option<&OwnerToken>,
) {
    if claimed.as_str().is_empty() || Some(claimed) == actual {
        return;
    }
    let conn_id = session.conn_id;
    if claimed
        .as_str()
        .starts_with(CommandRoster::OWNER_TOKEN_PREFIX)
    {
        if !session.claimed_owner_warned.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                conn = conn_id,
                claimed = %sanitize_for_log(claimed.as_str()),
                "registration wrote another connection's owner token — ignoring it and putting it up with this connection's token (logged once per connection)"
            );
        }
    } else {
        tracing::debug!(
            conn = conn_id,
            claimed = %sanitize_for_log(claimed.as_str()),
            "the owner token of a registration packet is not used"
        );
    }
}

/// Trims a client-given string for a log — both length and shape.
///
/// Length: the wire has no frame size cap; cuts at a character boundary. Shape: escapes control characters — the log layer uses the
/// Display value as is, so a newline in a name would split a line and forge an entry. Range: `char::is_control` (C0/C1); U+2028 passes
/// and the fmt layer does not split on it.
/// The width fits one piece of a name; a place carrying more calls [`sanitize_within`] with its own width. ★Do not widen this one★.
///
/// Scope is this crate's log fields; do not widen this to "everything" (three earlier editions did and each had counterexamples):
/// - Guards: an unverified peer's string in a log field — the socket layer (this file), delivery (`command_delivery::deliver`), roster
///   disconnect (`logged_names` of `command_roster`), the control routes (`control::mcp_server` · `control::registry`), the messaging host.
/// - Exception 1, values the daemon made (like the `conn-<id>` owner token, `previous_owner` of `command_roster::CommandRoster::attach`):
///   that place carries a trigger — the commit changing the stored value must fix that line too.
/// - Exception 2, typed values (`Uuid` · `ErrorCode` · `http::Method` · `Path`): the type carries the shape.
/// - Exception 3, outside this crate: the `Origin` · `Host` of a refused WS upgrade are masked by the transport (`AcceptRefusal`, logged by `link::server`).
/// - Not covered: the `: {e}` interpolation at the end of a message string (the logging convention allows only that).
///
/// `control::agent::preview` is for response wording only and lets control characters through.
pub(crate) fn sanitize_for_log(text: &str) -> String {
    const MAX_CHARS: usize = 64;
    sanitize_within(text, MAX_CHARS)
}

/// The branch where the caller decides the width of [`sanitize_for_log`]; trimming rules are the same.
pub(crate) fn sanitize_within(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in text.chars().take(max_chars) {
        if ch.is_control() {
            out.extend(ch.escape_debug());
        } else {
            out.push(ch);
        }
    }
    if text.chars().nth(max_chars).is_some() {
        out.push('…');
    }
    out
}

/// The fanout port requires a non-blocking implementation, so it is safe to call from any context (pump/cleanup).
pub(crate) fn broadcast_lease_changed(fanout: &dyn FrameFanout, agent_id: AgentId, held: bool) {
    broadcast_event(fanout, &AgentEvent::InputLeaseChanged { agent_id, held });
}

/// The real adapter of the roster notification port the `control/agent` route calls (ADR-0132).
///
/// It lives here because which event goes in which wire shape is knowledge this module owns; `control/` knows only "the roster changed"
/// (ADR-0236 dropped the ADR-0130 leaf property).
/// ★No mismatched pair★: the constructor binds only a fanout and a manager **from one assembly** — the production
///   construction points are `DaemonWiring::roster_broadcast` (the rule in that struct's comment) and the WS
///   `SpawnByCwd` arm, which builds one from the core's own `fanout` + `manager` (the same assembly).
/// One notification = `ProfileListUpdated` then `AgentListUpdated`: the port does not know which verb called, and the agent list must
/// always go so a bus · CLI `agent.rename` of a live agent reaches the shell's tab auto name (TRD S26-window-chrome §4-3).
pub struct RosterFanout {
    fanout: Arc<dyn FrameFanout>,
    manager: Arc<AgentManager>,
}

impl RosterFanout {
    pub fn new(fanout: Arc<dyn FrameFanout>, manager: Arc<AgentManager>) -> Self {
        Self { fanout, manager }
    }
}

impl crate::control::agent::RosterBroadcast for RosterFanout {
    fn roster_changed(&self) {
        broadcast_profile_list(self.fanout.as_ref(), &self.manager);
        broadcast_agent_list(self.fanout.as_ref(), &self.manager);
    }
}

/// The agent crate's roster port — the same two frames as [`crate::control::agent::RosterBroadcast`].
// ADR-0348
// Named by path, not imported — two `roster_changed` methods in scope would make a plain `.roster_changed()` ambiguous.
impl engram_dashboard_agent::commands::RosterChanged for RosterFanout {
    fn roster_changed(&self) {
        crate::control::agent::RosterBroadcast::roster_changed(self);
    }
}

/// The library's changed port over the all-connection fanout (ADR-0426): each call sends one bare
/// [`AgentEvent::LibraryChanged`] to every connection, as [`RosterFanout`] sends the roster — not to subscribed connections
/// only, as the usage sheet goes. The fanout never blocks (`FrameFanout` duty 1), which the port's contract needs: it is
/// called on the library writer's thread.
pub fn library_changed_port(fanout: Arc<dyn FrameFanout>) -> Box<dyn Fn() + Send + Sync> {
    Box::new(move || broadcast_event(fanout.as_ref(), &AgentEvent::LibraryChanged {}))
}

/// The harness registry's change listener over the all-connection fanout (ADR-0441): each change sends one
/// [`AgentEvent::HarnessesChanged`] with the registry's revision to every connection. Called on the thread that changed the
/// state (the module loader, a plugin thread) — the fanout never blocks.
pub fn harnesses_changed_port(
    fanout: Arc<dyn FrameFanout>,
) -> impl Fn(u64) + Send + Sync + 'static {
    move |revision| broadcast_event(fanout.as_ref(), &AgentEvent::HarnessesChanged { revision })
}

/// The runtime store's listener over the all-connection fanout (ADR-0469): each push sends one
/// [`AgentEvent::RuntimeChanged`] with the snapshot to every connection. Called on the store's `runtime-notify` thread — the
/// fanout never blocks.
pub fn runtime_changed_port(
    fanout: Arc<dyn FrameFanout>,
) -> impl Fn(&CoreRuntimeSnapshot) + Send + Sync + 'static {
    move |snapshot| {
        broadcast_event(
            fanout.as_ref(),
            &AgentEvent::RuntimeChanged {
                snapshot: runtime_snapshot_to_wire(snapshot),
            },
        );
    }
}

/// The store's snapshot as the wire carries it — the same shape `runtime.status` answers (agent `commands::runtime_status_ok`).
// ADR-0469
pub fn runtime_snapshot_to_wire(snapshot: &CoreRuntimeSnapshot) -> WireRuntimeSnapshot {
    WireRuntimeSnapshot {
        revision: snapshot.revision,
        node: runtime_entry_to_wire(&snapshot.node),
        adapters: snapshot
            .adapters
            .iter()
            .map(|(key, state)| RuntimeAdapterEntry {
                plugin: key.plugin().to_owned(),
                adapter: key.adapter().to_owned(),
                entry: runtime_entry_to_wire(state),
            })
            .collect(),
    }
}

fn runtime_entry_to_wire(state: &EntryState) -> RuntimeEntry {
    let entry = |state| RuntimeEntry {
        state,
        reason: None,
        url: None,
        path: None,
        bytes: None,
        total: None,
    };
    match state {
        EntryState::Unavailable { reason } => RuntimeEntry {
            reason: Some(reason.clone()),
            ..entry(RuntimeState::Unavailable)
        },
        EntryState::Queued => entry(RuntimeState::Queued),
        EntryState::Downloading { bytes, total } => RuntimeEntry {
            bytes: Some(*bytes),
            total: *total,
            ..entry(RuntimeState::Downloading)
        },
        EntryState::Verifying => entry(RuntimeState::Verifying),
        EntryState::Unpacking => entry(RuntimeState::Unpacking),
        EntryState::Installing => entry(RuntimeState::Installing),
        EntryState::Ready { path } => RuntimeEntry {
            path: Some(path.to_string_lossy().into_owned()),
            ..entry(RuntimeState::Ready)
        },
        EntryState::Override { path } => RuntimeEntry {
            path: Some(path.to_string_lossy().into_owned()),
            ..entry(RuntimeState::Override)
        },
        EntryState::Failed { reason, url } => RuntimeEntry {
            reason: Some(reason.clone()),
            url: url.clone(),
            ..entry(RuntimeState::Failed)
        },
    }
}

fn broadcast_profile_list(fanout: &dyn FrameFanout, manager: &Arc<AgentManager>) {
    let ev = AgentEvent::ProfileListUpdated {
        profiles: core_profiles_to_wire(manager.agent_snapshots()),
    };
    broadcast_event(fanout, &ev);
}

fn broadcast_agent_list(fanout: &dyn FrameFanout, manager: &Arc<AgentManager>) {
    broadcast_event(fanout, &agent_list_event(manager));
}

/// Emits the `Subscribe` refusal notice ([`AgentEvent::SubscribeFailed`]) — only caller: the `Err` branch of `subscribe_from` in
/// [`ConnectionCore::handle_subscribe`].
/// ★Do not add a pre-lookup refusal asking separately whether the agent exists★: the incarnation marker would come from a different
/// lookup than the replay (ADR-0226). ★Do not swallow an enqueue failure★: this frame is the only signal releasing the client's
/// single-flight slot; if saturation blocks it, that agent's Subscribe never goes out again until the adapter cuts the connection (R6).
fn refuse_subscribe(sink: &dyn OutboundSink, agent_id: AgentId, reason: String) {
    tracing::debug!(agent = %agent_id, %reason, "Subscribe refused");
    if let Err(e) = sink.enqueue(Outbound::event(AgentEvent::SubscribeFailed {
        agent_id,
        reason,
    })) {
        tracing::warn!(
            agent = %agent_id,
            "could not enqueue the Subscribe refusal notice — the client cannot release its subscription slot: {e}"
        );
    }
}

/// The `Error` that carries wording only — no launch-block reasons, no created agent.
fn error_event(
    request_id: Option<engram_dashboard_protocol::RequestId>,
    message: String,
) -> AgentEvent {
    AgentEvent::Error {
        request_id,
        message,
        launch_blocked: None,
        created_agent_id: None,
    }
}

fn send_error(
    sink: &dyn OutboundSink,
    request_id: Option<engram_dashboard_protocol::RequestId>,
    message: String,
) {
    let _ = sink.enqueue(Outbound::event(error_event(request_id, message)));
}

pub fn hello_event(daemon_version: String) -> AgentEvent {
    AgentEvent::Hello {
        protocol_version: PROTOCOL_VERSION,
        daemon_version,
        capabilities: None,
    }
}

pub fn agent_list_event(manager: &Arc<AgentManager>) -> AgentEvent {
    AgentEvent::AgentListUpdated {
        agents: core_agents_to_wire(manager.list_agents()),
    }
}

#[cfg(test)]
mod tests;

use engram_dashboard_protocol::{AgentCommand, RequestIdAt};

use super::envelopes::envelope_from_wire;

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
/// (same disposition as the agent link's `INPUT_QUEUE_LIMIT`, `acp/turn.rs`, ADR-0190).
pub(crate) const SATURATED_REFUSAL: &str =
    "daemon inbound queue for this connection is saturated; this command was refused, not applied — \
     retry it, or send Kill if an agent is wedged";

/// The [`InboundLane`] decision. ★Only `Kill` skips — before growing the list, pass both checks below★:
/// 1. Is it in no ordering group? `Kill` is in none of the five; it may overtake an earlier `WriteStdin`(X), and the lost bytes are what killing means.
///    One with `unless_working` then finds that agent idle and stops it unasked — accepted (ADR-0576).
/// 2. Does it run on a different path from what blocks the lane? In-order lane blockers today: an earlier `Kill` awaiting
///    `AgentManager::stop_agent` on the blocking pool (shutdown + pump join, 5 s ceiling), a `Resize` of a paused terminal awaiting the
///    same way (Windows, ADR-0562 — a `Kill` of that agent ends its wait) and the synchronous file IO of profile CRUD.
///    A bypassing `Kill` goes down to `child.kill()` + the Job terminate (`PtyTransport::shutdown`). A second `Kill` of an agent whose
///    kill is still running waits on that transport's master lock, so it does not end the first kill.
///
/// ★`Interrupt` is deliberately not here★: it falls in ordering group ① (`WriteStdin`(X) ↔ `Interrupt`(X)), and `interrupt()` returns
/// immediately on every channel (PTY refuses with `Unsupported` — ADR-0245; claude JSON queues behind pending input — ADR-0238;
/// codex uses the control queue), so skipping gains nothing. It is refused on saturation with [`SATURATED_REFUSAL`]; the user's only
/// handle under pressure is `Kill`. `StopDaemon` is not here either (ordering group ⑤).
///
/// ★A plain terminal has no frame that passes★ (ADR-0603): `Kill` names an agent, and a `CloseTerminal` has its place among the calls for its
/// terminal. A connection whose lane stands still closes no terminal until the lane moves again; `terminal.close` from the command line
/// or another connection does.
// ADR-0206
// ADR-0603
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
/// seconds (activation: typically 2 s, at most agent `LINK_RESOLUTION_BACKSTOP`, plus a 5 s teardown on a failure verdict; ⟳: until the query ends, cap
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
        // ⑤ `StopDaemon` must be the connection's last command (an accepted one ends it); detached, its answer to end the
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
        | AgentCommand::PeerSubscribe { .. }
        // ADR-0603: a terminal's open, show, start and close take their place in its line here, in arrival order, and then run and answer off the
        //   lane by themselves (`ConnectionCore::in_its_turn`). `Detached` would take the place later, in any order.
        | AgentCommand::OpenTerminal { .. }
        | AgentCommand::ShowTerminal { .. }
        | AgentCommand::StartTerminal { .. }
        | AgentCommand::CloseTerminal { .. }
        // Runs off the lane the same way.
        | AgentCommand::TerminalsBusy { .. }
        | AgentCommand::ListTerminals { .. } => DispatchOrder::InOrder,
    }
}

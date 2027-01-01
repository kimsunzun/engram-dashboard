//! Transport-neutral connection core (ConnectionCore) — ADR-0020 Stage 1.
//!
//! Input is `AgentCommand`; output leaves only as `Outbound` through an `OutboundSink`. The module knows nothing of
//! TcpStream/tungstenite/the frame codec; an adapter (`agent_conn::FrameOutboundSink`) implements the sink.
//!
//! ★Invariants R1~R7 (ADR-0020) must hold★: R1 Ack→replay→ReplayComplete FIFO (kept by `handle_subscribe`); R6 close on
//! saturation is carrier-specific, so the sink implementation interprets `SinkError`.
//!
//! The status fanout (lease/profile broadcast) goes through `crate::conn_port::FrameFanout`, not the per-conn reply (ADR-0129).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::manager::{AgentManager, StopCondition, StopOutcome};
use engram_dashboard_agent::terminal::{TerminalId, TerminalManager};
use engram_dashboard_agent::types::{AgentId, OutputSink, SinkId};
use engram_dashboard_messaging::envelope::EnvelopeFormat as CoreEnvelopeFormat;
use engram_dashboard_protocol::{
    AgentCommand, AgentEvent, EnvelopeFormat as WireEnvelopeFormat, KillHeldReason, RequestId,
    PROTOCOL_VERSION,
};
use tokio::sync::watch;

use crate::command_delivery::{CommandDeliveries, LocalCommands};
use crate::command_roster::CommandRoster;
use crate::conn_port::{ConnOrigin, FrameFanout};
use crate::control::registry::ControlRegistry;
use crate::peer_state::PeerStateHub;
use crate::phone::rights::{self, FrameRight};
use crate::phone::size_notice::PhoneSizeNotice;
use crate::phone::views::PhoneViews;
use crate::usage_service::UsageService;

mod activation;
mod command_bus;
mod envelopes;
mod fanout;
mod input;
mod lanes;
mod log_text;
mod multiview;
mod profiles;
mod replies;
mod session;
mod stop;
mod stream_owner;
mod subscribe;
mod terminals;
mod usage;
mod wire;

#[cfg(test)]
pub(crate) use envelopes::envelope_from_wire;
pub(crate) use envelopes::{envelope_to_wire, reply_from_wire, reply_to_wire};
pub(crate) use fanout::{broadcast_event, broadcast_lease_changed, event_json};
pub use fanout::{
    harnesses_changed_port, library_changed_port, runtime_changed_port, RosterFanout,
    TerminalListFanout,
};
pub(crate) use lanes::{
    command_request_id, dispatch_order, inbound_lane, DispatchOrder, InboundLane, SATURATED_REFUSAL,
};
pub(crate) use log_text::sanitize_for_log;
pub use multiview::MultiViewState;
use replies::{reply, send_error};
use session::may_start;
pub use session::ConnectionSession;
pub(crate) use stop::end_all_programs;
pub use stop::StopLatch;
use stream_owner::StreamOwners;
pub use wire::runtime_snapshot_to_wire;
use wire::snapshot_chunk_to_wire;
pub(crate) use wire::{
    core_agents_to_wire, core_profiles_to_wire, core_report_to_wire, output_event_to_wire,
    status_to_wire, terminal_list_event,
};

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

    /// The same way out, for an answer that is sent after [`ConnectionCore::dispatch`] has returned. The connection can be gone by then.
    fn for_later(&self) -> Arc<dyn OutboundSink>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchFlow {
    Continue,
    /// Close the connection — from an accepted `StopDaemon`, and from a `Subscribe` whose `ReplayComplete` could not be queued.
    Close,
}

/// Refusal wording of `LeasePass::Denied`; the WS commands that affect input (`Interrupt`·`WriteStdin`·`CancelQueuedInput`)
/// refuse with the same characters.
// ADR-0231
pub(crate) const INPUT_LOCKED_REFUSAL: &str = "input locked by another viewer; acquire first";

// ── ConnectionCore ────────────────────────────────────────────────────────────────

/// Created anew per connection (`agent_conn::AgentConnections::handler_for`). What is one per server is that factory; every field
/// here is a clone of a handle shared by all connections.
/// ★A new field must be a shared handle★, or it quietly becomes per-connection state; connection-specific state belongs in `ConnectionSession`.
pub struct ConnectionCore {
    manager: Arc<AgentManager>,
    /// The same `manager`, and the plain terminals beside it.
    // ADR-0603
    owners: StreamOwners,
    phone_views: PhoneViews,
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
    // ADR-0555
    size_notice: Arc<PhoneSizeNotice>,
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
        terminals: Arc<TerminalManager>,
        multiview: MultiViewState,
        fanout: Arc<dyn FrameFanout>,
        control_registry: Arc<ControlRegistry>,
        messaging: Arc<crate::control::mcp_server::MessagingSlot>,
        commands: CommandRoster,
        deliveries: CommandDeliveries,
        locals: Arc<dyn LocalCommands>,
        usage: Arc<UsageService>,
        peer_state: Arc<PeerStateHub>,
        phone_views: PhoneViews,
        size_notice: Arc<PhoneSizeNotice>,
        shutdown_tx: watch::Sender<bool>,
        stop: Arc<StopLatch>,
    ) -> Self {
        let harnesses = manager.harnesses();
        Self {
            owners: StreamOwners {
                manager: manager.clone(),
                terminals,
            },
            phone_views,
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
            size_notice,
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

    pub(crate) fn size_notice(&self) -> &PhoneSizeNotice {
        &self.size_notice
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

    pub(crate) fn terminals(&self) -> &Arc<TerminalManager> {
        &self.owners.terminals
    }

    pub(crate) fn phone_views(&self) -> &PhoneViews {
        &self.phone_views
    }

    /// Ends one subscription of a connection, whoever put out what it was on. One that is gone already is none.
    pub(crate) fn unsubscribe(&self, id: AgentId, sink_id: SinkId) {
        let _ = self.owners.of(id).unsubscribe(sink_id);
    }

    /// ★Every frame of every lane enters here★ — in arrival order, past a saturated lane or detached — so this is where a phone's rights are read
    /// (`crate::phone`): a cut phone starts nothing, and the rights table decides before anything looks at the frame. A path that reaches the manager
    /// for a connection without passing here goes around both.
    ///
    /// sink.enqueue failure (SinkError) is ignored: the adapter's enqueue is non-blocking (try_send), so on a saturated queue it
    /// drops and signals close at once; the end point (connection close) is the same either way.
    // ADR-0552, ADR-0553
    pub async fn dispatch(
        &self,
        cmd: AgentCommand,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) -> DispatchFlow {
        if let ConnOrigin::Phone(admission) = &session.origin {
            if let Some(why) = admission.mark() {
                // No answer: the link is being closed on the same mark (`link::server`).
                tracing::debug!(
                    conn = session.conn_id,
                    ?why,
                    "a cut phone's frame was dropped"
                );
                return DispatchFlow::Continue;
            }
            match rights::frame(&cmd) {
                FrameRight::Allowed => {}
                FrameRight::NoEffect => {
                    if let Some(request_id) = command_request_id(&cmd) {
                        let _ = sink.enqueue(Outbound::event(AgentEvent::Ack { request_id }));
                    }
                    return DispatchFlow::Continue;
                }
                FrameRight::Refused => {
                    if !session.phone_refusal_warned.swap(true, Ordering::Relaxed) {
                        tracing::warn!(
                            conn = session.conn_id,
                            phone = %admission.phone(),
                            "a phone sent a frame that is for the PC only — refused (logged once per connection)"
                        );
                    }
                    send_error(sink, command_request_id(&cmd), rights::frame_refusal());
                    return DispatchFlow::Continue;
                }
            }
        }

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
                unless_working,
                epoch,
            } => {
                let condition = StopCondition {
                    unless_working,
                    epoch,
                };
                self.handle_kill(agent_id, condition, request_id, session, sink)
                    .await
            }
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
            } => {
                self.handle_resize(agent_id, cols, rows, viewport_id, session, sink)
                    .await
            }
            AgentCommand::Subscribe {
                agent_id,
                epoch,
                after_seq,
            } => {
                if self.handle_subscribe(agent_id, epoch, after_seq, session, sink)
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
                // The requests in the app's peer state carry the question in this language too (ADR-0394) — rebuild it now.
                self.peer_state.nudge();
            }
            // ADR-0394, ADR-0468: the shell's subscription (its UI is built), which also routes the questions to the app. No answer —
            //   the state goes out by broadcast.
            AgentCommand::PeerSubscribe { subscribed, agents } => {
                self.peer_state.replace(session.conn_id, subscribed, agents);
            }
            AgentCommand::RefreshUsageLimits { vendor, request_id } => {
                self.handle_refresh_usage_limits(vendor, request_id, sink)
                    .await
            }
            // ADR-0603: these take their place in the lane, before this call returns, and run off it.
            AgentCommand::OpenTerminal {
                id,
                shell,
                cwd,
                start,
                request_id,
            } => {
                let id = TerminalId(id);
                self.handle_open_terminal(id, shell, cwd, start, request_id, session, sink)
            }
            AgentCommand::ShowTerminal { id, request_id } => {
                self.handle_show_terminal(TerminalId(id), request_id, session, sink)
            }
            AgentCommand::StartTerminal {
                id,
                after_epoch,
                request_id,
            } => self.handle_start_terminal(TerminalId(id), after_epoch, request_id, session, sink),
            AgentCommand::CloseTerminal { id, request_id } => {
                self.handle_close_terminal(TerminalId(id), request_id, session, sink)
            }
            AgentCommand::TerminalsBusy { ids, request_id } => {
                let ids = ids.into_iter().map(TerminalId).collect();
                self.handle_terminals_busy(ids, request_id, session, sink)
            }
            AgentCommand::ListTerminals {} => self.handle_list_terminals(sink),
        }
        DispatchFlow::Continue
    }

    async fn handle_kill(
        &self,
        agent_id: AgentId,
        condition: StopCondition,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // Off the async worker: `stop_agent` blocks until the transport shuts down, and a blocked worker starves tasks in its unstealable
        // LIFO slot, this connection's writer included (T-79). Awaited, so the reply still follows the kill.
        let mgr = self.manager.clone();
        let origin = session.origin.clone();
        let result = tokio::task::spawn_blocking(move || {
            may_start(&origin)?;
            mgr.stop_agent(agent_id, condition)
        })
        .await
        .map_err(|e| format!("kill task failed: {e}"))
        .and_then(|stopped| stopped.map_err(|e| e.to_string()));
        // ADR-0576: `Ack` says "stopped" and nothing else.
        let (reason, epoch) = match result {
            Ok(StopOutcome::Working { epoch }) => (KillHeldReason::Working, epoch),
            Ok(StopOutcome::Replaced { epoch }) => (KillHeldReason::Replaced, epoch),
            Ok(StopOutcome::Stopped) => return reply(sink, request_id, Ok(())),
            Err(message) => return reply(sink, request_id, Err(message)),
        };
        let _ = sink.enqueue(Outbound::event(AgentEvent::KillHeld {
            request_id,
            agent_id,
            reason,
            epoch,
        }));
    }

    fn handle_get_snapshot(
        &self,
        agent_id: AgentId,
        request_id: RequestId,
        sink: &dyn OutboundSink,
    ) {
        // Reply with one Snapshot — no separate Ack (prevents a duplicate resolve).
        match self.owners.of(agent_id).snapshot() {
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
pub(crate) mod tests;

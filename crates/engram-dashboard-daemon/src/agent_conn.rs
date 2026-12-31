//! Adapter the agent system plugs into the network frame port (ADR-0129).
//!
//! Owns the connection lifetime hook (`AgentConnection` — Hello/list push · command dispatch · connection cleanup) and all wire
//! encoding (`AgentEvent`→JSON text, `OutputFrame`→codec binary); the network layer receives only the opaque frames produced here.
//!
//! Single-writer merge (FIFO): the control plane (`FrameOutboundSink`), output plane (`FrameOutputSink`) and usage plane
//! (`ConnUsageOutlet`) all go out through the same `FrameSink`, so a SubscribeAck enqueued before the replay binary stays before it.
//! No blocking: the three outlets can be called from pump/manager sync threads, so only the non-blocking `FrameSink::try_send` ·
//! `try_send_counted` are used; raising the close signal on a saturated queue is up to the `FrameSink` implementation (network layer).
//! A terminal agent that outruns the link is slowed down elsewhere: its frames are counted until they are written (`output_backlog`),
//! and the agent's own reader thread waits (ADR-0562).

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::manager::AgentManager;
use engram_dashboard_agent::output_pause::BacklogReporter;
use engram_dashboard_agent::terminal::TerminalManager;
use engram_dashboard_agent::types::{
    AgentId, OutputEvent, OutputFrame, OutputPayload, OutputSink, SinkError, SinkId,
};
use engram_dashboard_agent::usage::UsageVendorKey;
use engram_dashboard_base::sync;
use engram_dashboard_protocol::{
    encode_structured_frame, encode_terminal_frame, placeholder_error_frame, AgentCommand,
    AgentEvent, UsageLimitSnapshot,
};

use futures_util::future::BoxFuture;
use tokio::sync::watch;

use crate::command_delivery::{CommandDeliveries, LocalCommands};
use crate::command_roster::CommandRoster;
use crate::conn_port::{
    ConnFlow, ConnId, ConnOrigin, ConnectionHandler, ConnectionHandlerFactory, Frame, FrameError,
    FrameFanout, FrameSink, Saturated,
};
use crate::connection_core::{
    agent_list_event, broadcast_lease_changed, command_request_id, dispatch_order, event_json,
    hello_event, inbound_lane, output_event_to_wire, terminal_list_event, ConnectionCore,
    ConnectionSession, DispatchFlow, DispatchOrder, InboundLane, MultiViewState, Outbound,
    OutboundSink as CoreOutboundSink, SinkError as CoreSinkError, StopLatch, SATURATED_REFUSAL,
};
use crate::output_backlog::{Backlogged, Marks, OutputBacklog, MARKS, PHONE_ENDS_AT};
use crate::phone::admission::AdmissionBook;
use crate::phone::size_notice::PhoneSizeNotice;
use crate::phone::views::PhoneViews;
use crate::usage_service::book::wire_vendor;
use crate::usage_service::watch::{UsageEncoder, UsageFrame, UsageOutlet};
use crate::usage_service::UsageService;

// ── output plane sink ────────────────────────────────────────────────────────────

/// The `OutputSink` for one agent subscription of one connection; the pump thread calls `send`.
/// Returns `SinkError` when the queue is full/closed (the core removes it as a dead sink).
///
/// Terminal bytes, live and replayed, are counted until they are written; a subscription that is behind pauses its agent.
/// ★Structured events are not counted★ — nothing waits for a chat agent's viewer, so their count would hold nobody.
///
/// A phone's sink gives way: beside the PC's app it does not pause the agent. The frames it cannot keep up with are never skipped one by
/// one — past [`PHONE_ENDS_AT`] it says `OutputLost` behind what it has queued and ends, and the phone asks for the replay once it has read
/// that far.
// ADR-0562
// ADR-0563
pub struct FrameOutputSink {
    frames: Arc<dyn FrameSink>,
    /// Whether a try_send failure (frame drop) happened during the replay phase. handle_subscribe checks it just before ReplayComplete and
    /// corrects SubscribeAck.truncated after the fact; it matters only for replay-phase accuracy (live, the core removes a dead sink).
    replay_dropped: Arc<AtomicBool>,
    backlog: Arc<OutputBacklog>,
    /// Set = a phone's.
    ends_at: Option<Backlogged>,
    sink_id: SinkId,
}

impl FrameOutputSink {
    pub(crate) fn new(frames: Arc<dyn FrameSink>) -> Self {
        Self::with_marks(frames, MARKS)
    }

    pub(crate) fn with_marks(frames: Arc<dyn FrameSink>, marks: Marks) -> Self {
        Self {
            frames,
            replay_dropped: Arc::new(AtomicBool::new(false)),
            backlog: OutputBacklog::new(marks),
            ends_at: None,
            sink_id: uuid::Uuid::new_v4(),
        }
    }

    pub(crate) fn for_phone(frames: Arc<dyn FrameSink>) -> Self {
        Self {
            ends_at: Some(PHONE_ENDS_AT),
            ..Self::new(frames)
        }
    }

    /// True = this frame and all after it are lost to the viewer, which has been told.
    fn ends(&self, agent_id: AgentId) -> bool {
        if !self
            .ends_at
            .is_some_and(|limit| self.backlog.reaches(limit))
        {
            return false;
        }
        tracing::debug!(agent = %agent_id, "a phone fell behind the PC's app — its subscription ends (OutputLost)");
        if let Some(text) = event_json(&AgentEvent::OutputLost { agent_id }) {
            // Refused = the link is ending, and the phone asks again when it is back.
            let _ = self.frames.try_send(Frame::Text(text));
        }
        true
    }

    pub(crate) fn replay_dropped_flag(&self) -> Arc<AtomicBool> {
        self.replay_dropped.clone()
    }

    #[cfg(test)]
    pub(crate) fn backlog(&self) -> &Arc<OutputBacklog> {
        &self.backlog
    }

    /// Fills in for an event of this seq that could not be carried — a tag1 `Error` placeholder with the same agent, incarnation marker and seq
    /// (`engram_dashboard_protocol::placeholder_error_frame`).
    ///
    /// Not dropped (ADR-0231): a live view holds `seq > last+1` indefinitely, so a silently skipped seq piles later frames up to the hold cap
    /// and stalls the view. Every other loss is closed by closing the connection and a full replay, so an unfilled hole could only arise here.
    /// Must not return `SinkError` — the core would reap this sink as dead and that agent's output would stop silently while the connection
    /// lives. The return equals a normal send (`SinkError` only when the queue is full).
    // ADR-0231
    pub(crate) fn send_placeholder(
        &self,
        agent_id: AgentId,
        epoch: u32,
        seq: u64,
    ) -> Result<(), SinkError> {
        self.enqueue(placeholder_error_frame(agent_id, epoch, seq))
    }

    fn enqueue(&self, buf: Vec<u8>) -> Result<(), SinkError> {
        self.queued(self.frames.try_send(Frame::Binary(buf)))
    }

    fn queued(&self, sent: Result<(), FrameError>) -> Result<(), SinkError> {
        match sent {
            Ok(()) => Ok(()),
            Err(_) => {
                self.replay_dropped.store(true, Ordering::Release);
                Err(SinkError)
            }
        }
    }
}

/// agent event → tag1 payload (JSON of the wire `StructuredEvent`). `None` = cannot be carried — the caller sends a placeholder
/// ([`FrameOutputSink::send_placeholder`]), never drops.
fn structured_payload(ev: &OutputEvent, agent_id: AgentId) -> Option<Vec<u8>> {
    // (1) agent→wire conversion. TerminalBytes should never arrive here (the normal path routes it to tag0 — an upstream wiring bug): it cannot
    //     be mapped (None) → debug catches it early, release warns and sends a placeholder (connection kept).
    let Some(wire) = output_event_to_wire(ev) else {
        debug_assert!(
            false,
            "TerminalBytes (tag0 only) reached the Event (tag1) arm — upstream payload branch bug"
        );
        tracing::warn!(
            agent = %agent_id,
            "cannot encode as tag1 (TerminalBytes reached the Event arm) — sending a placeholder instead"
        );
        return None;
    };
    // (2) JSON serialization. Failure is nearly impossible (string/number fields only); then only this frame warns and a placeholder goes out
    //     — a serialization failure is a data problem, not a slow consumer, so no `SinkError` kills the connection.
    match serde_json::to_vec(&wire) {
        Ok(p) => Some(p),
        Err(e) => {
            tracing::warn!(
                agent = %agent_id,
                "StructuredEvent serialization failed — sending a placeholder instead: {e}"
            );
            None
        }
    }
}

impl OutputSink for FrameOutputSink {
    fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
        // Payload branch (ADR-0045): console bytes → a tag0 terminal frame, structured events → a tag1 structured frame. The sink owns the wire
        //   encoding (the core knows no wire, ADR-0003).
        let buf = match frame.payload {
            OutputPayload::Bytes(b) => {
                if self.ends(frame.agent_id) {
                    return Err(SinkError);
                }
                let buf = encode_terminal_frame(frame.agent_id, frame.epoch, frame.seq, b);
                let permit = self.backlog.count(b.len());
                return self.queued(self.frames.try_send_counted(buf, Box::new(permit)));
            }
            // tag1 encoding: the codec is opaque to the payload schema — the serialization format (JSON) and event types are the daemon's (ADR-0045
            //   self-describing). Header layout is the same as tag0, tag=1.
            OutputPayload::Event(ev) => match structured_payload(ev, frame.agent_id) {
                Some(payload) => {
                    encode_structured_frame(frame.agent_id, frame.epoch, frame.seq, &payload)
                }
                None => return self.send_placeholder(frame.agent_id, frame.epoch, frame.seq),
            },
        };
        self.enqueue(buf)
    }

    fn sink_id(&self) -> SinkId {
        self.sink_id
    }

    fn attach_backlog(&self, reporter: BacklogReporter) {
        self.backlog
            .report_to(move |step, behind| reporter.report(step, behind));
    }

    fn gives_way(&self) -> bool {
        self.ends_at.is_some()
    }
}

// ── control plane sink (response path of ConnectionCore.dispatch) ─────────────────

#[derive(Clone)]
pub struct FrameOutboundSink {
    frames: Arc<dyn FrameSink>,
    to_phone: bool,
}

impl FrameOutboundSink {
    pub(crate) fn new(frames: Arc<dyn FrameSink>, origin: &ConnOrigin) -> Self {
        Self {
            frames,
            to_phone: matches!(origin, ConnOrigin::Phone(_)),
        }
    }
}

impl CoreOutboundSink for FrameOutboundSink {
    fn enqueue(&self, out: Outbound) -> Result<(), CoreSinkError> {
        let frame = match out {
            // A serialization failure is a drop.
            Outbound::Event(ev) => match event_json(&ev) {
                Some(text) => Frame::Text(text),
                None => return Ok(()),
            },
            Outbound::Binary(b) => Frame::Binary(b),
            Outbound::Close(reason) => Frame::Close(reason),
        };
        self.frames.try_send(frame).map_err(|_| CoreSinkError)
    }

    fn make_output_sink(&self) -> (Arc<dyn OutputSink>, Arc<AtomicBool>) {
        let frames = self.frames.clone();
        let sink = Arc::new(if self.to_phone {
            FrameOutputSink::for_phone(frames)
        } else {
            FrameOutputSink::new(frames)
        });
        let flag = sink.replay_dropped_flag();
        (sink, flag)
    }

    /// A copy of the outlet that can outlive `on_disconnect`, as the one of a detached command ([`AgentConnection::on_text`]).
    fn for_later(&self) -> Arc<dyn CoreOutboundSink> {
        Arc::new(self.clone())
    }
}

// ── usage plane (TRD S21 usage-limit-slot §1-4) ────────────────────────────────────

/// One connection's usage outlet — `on_connect` creates a new one per connection and hands it to the usage roster.
///
/// No `Clone`: a copy sharing the lock would let one copy's `revoke` silence another entry's outlet (contract of `UsageWatch::attach`).
/// When saturated this connection ends: a `try_send` failure is a close signal for the frame outlet (network layer), as with the output plane sink.
pub(crate) struct ConnUsageOutlet {
    frames: Mutex<Option<Arc<dyn FrameSink>>>,
}

impl ConnUsageOutlet {
    pub(crate) fn new(frames: Arc<dyn FrameSink>) -> Self {
        Self {
            frames: Mutex::new(Some(frames)),
        }
    }

    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Arc<dyn FrameSink>>> {
        // Only copying and taking out happen inside, so the guard stays intact after a poison.
        sync::lock(&self.frames)
    }
}

impl UsageOutlet for ConnUsageOutlet {
    fn send(&self, frame: &UsageFrame) {
        let Some(frames) = self.slot().clone() else {
            return;
        };
        let _ = frames.try_send(Frame::Text(frame.json.to_string()));
    }

    fn revoke(&self) {
        let taken = self.slot().take();
        drop(taken);
    }
}

/// One usage sheet → one [`AgentEvent::UsageLimitsUpdated`] JSON line. `subscribed` becomes a wire vendor by the same conversion as the
/// snapshot's `vendor` (an unconvertible key is dropped).
pub(crate) struct UsageEventEncoder;

impl UsageEncoder for UsageEventEncoder {
    fn encode(
        &self,
        snapshot: &UsageLimitSnapshot,
        subscribed: &BTreeSet<UsageVendorKey>,
    ) -> Option<Arc<str>> {
        let ev = AgentEvent::UsageLimitsUpdated {
            snapshot: snapshot.clone(),
            subscribed: subscribed.iter().copied().filter_map(wire_vendor).collect(),
        };
        event_json(&ev).map(Arc::from)
    }
}

// ── connection lifetime hook ────────────────────────────────────────────────────

/// The agent-side handler for one connection: binds `ConnectionCore` (dispatch) and that connection's lifetime state.
pub struct AgentConnection {
    core: Arc<ConnectionCore>,
    session: Arc<ConnectionSession>,
}

/// Called only after `on_text` failed to decode a command (ADR-0129 0-4).
///
/// The network layer already authenticated on the first frame, so a later handshake is a protocol violation; that frame is not a command
/// variant (protocol `handshake::AuthFrame`), so it fails command decoding and is caught here.
/// Decided by the tag, not by being intact: an Auth frame with a missing field or mismatched body also counts. Otherwise an old client would get
/// ``unknown variant `Auth` ``, which misleads debugging since Auth is the only first frame this server accepts.
/// The upper layer's vocabulary does not grow: only one top-level key is looked at and the body is skipped with `IgnoredAny` (no value tree) —
/// a peer can reach this path on every frame, so no allocation is added.
fn is_handshake_frame(text: &str) -> bool {
    /// The canonical tag string is `engram_dashboard_protocol::handshake::AuthFrame`; `handshake_frame_is_recognized_after_auth` below runs this
    /// check on that type's serialized bytes, so it breaks if the two sides diverge.
    #[derive(serde::Deserialize)]
    enum HandshakeTag {
        Auth(serde::de::IgnoredAny),
    }
    serde_json::from_str::<HandshakeTag>(text).is_ok()
}

impl ConnectionHandler for AgentConnection {
    fn on_connect<'a>(
        &'a self,
        conn_id: ConnId,
        frames: &'a Arc<dyn FrameSink>,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            // Three frames, fixed: the queue room is shared with the status fanout, so no safe frame count can be named (port contract).
            if let Some(text) = event_json(&hello_event(env!("CARGO_PKG_VERSION").into())) {
                let _ = frames.send(Frame::Text(text)).await;
            }
            match &self.session.origin {
                ConnOrigin::App => {
                    for list in list_frames(self.core.manager(), self.core.terminals()) {
                        let _ = frames.send(Frame::Text(list)).await;
                    }
                }
                // ADR-0555: its lists take a turn with the size notices, and are not sent once the phone was cut.
                ConnOrigin::Phone(admission) => {
                    self.core
                        .phone_views()
                        .attach(conn_id, self.session.subs.clone(), admission);
                    self.core
                        .size_notice()
                        .greet(conn_id, frames.clone(), admission);
                }
            }
            // Registered after the greeting: the greeting is queued before the attach, and a failed greeting closes the connection and `on_disconnect`
            //   removes the entry. Still before any command — the network layer spawns the read task only after this call returns (`link/server.rs`),
            //   so a connection that did not get here cannot send a frame.
            // ADR-0154
            self.core.commands().attach(conn_id, frames);
            // The usage entry is created after the greeting too: once it exists the first sheet of a subscription replacement goes straight out this
            //   outlet and must not precede the greeting frames. The set is empty, so nothing goes out before subscribing.
            self.core
                .usage()
                .attach(conn_id, ConnUsageOutlet::new(frames.clone()));
            // The peer-state entry likewise: nothing goes out before the connection subscribes (ADR-0394).
            self.core
                .peer_state()
                .attach(conn_id, &self.session.origin, frames.clone());
        })
    }

    /// These calls arrive in arrival order, never overlapping (port contract) — that serialization embodies the ordering invariant, so holding one
    /// long delays the same connection's next command. Which commands detach from the lane, and why only those, is canonical in [`dispatch_order`].
    fn on_text<'a>(
        &'a self,
        conn_id: ConnId,
        text: &'a str,
        frames: &'a Arc<dyn FrameSink>,
    ) -> BoxFuture<'a, ConnFlow> {
        let sink = FrameOutboundSink::new(frames.clone(), &self.session.origin);
        Box::pin(async move {
            match serde_json::from_str::<AgentCommand>(text) {
                Ok(cmd) if dispatch_order(&cmd) == DispatchOrder::Detached => {
                    // Sent out of the lane so it does not block this connection's next command.
                    // The reply still goes out on this connection's own frame outlet: the sink holds a copy of the connection's single outbound queue, so a late
                    //   end of this task cannot leak the reply elsewhere. The copy may outlive `on_disconnect` (⟳ holds it up to `REPLY_WAIT_MAX`); it keeps only
                    //   the transport handle alive, not the link — the network layer closes the peer in every teardown branch (`link/server.rs`), so a late send just fails.
                    // This task keeps running after the connection is cleaned up (the network layer's abort does not reach it — port contract), but does not revive
                    //   connection state: a detached command touches only the global manager, the usage service and all-connection / subscriber broadcasts, never the
                    //   roster, subscriptions or leases (the roster side is blocked once more by `refuse_if_detached`).
                    let core = Arc::clone(&self.core);
                    let session = Arc::clone(&self.session);
                    tokio::spawn(async move {
                        // A detached command does not emit `Close` (it originates only from `StopDaemon` and replay-queue saturation, both in the lane). If a
                        //   misclassification sent one here it becomes an in-queue marker rather than a silently unclosed connection.
                        if core.dispatch(cmd, &session, &sink).await == DispatchFlow::Close {
                            let _ =
                                sink.enqueue(Outbound::Close("dispatch requested close".into()));
                        }
                    });
                    ConnFlow::Continue
                }
                Ok(cmd) => match self.core.dispatch(cmd, &self.session, &sink).await {
                    DispatchFlow::Close => ConnFlow::Close,
                    DispatchFlow::Continue => ConnFlow::Continue,
                },
                // Do not close the connection: emit one Error line and keep it alive (regression guard `tests/ws_e2e.rs` case21 also checks later commands are answered).
                // Command parsing comes first: the tags do not overlap, so the result is order-independent, but this adds no extra parsing per frame on the normal path.
                Err(_) if is_handshake_frame(text) => {
                    tracing::warn!(
                        conn = conn_id,
                        "second handshake on an authenticated connection — refused"
                    );
                    let _ = sink.enqueue(Outbound::event(AgentEvent::Error {
                        request_id: None,
                        message: "already authenticated".into(),
                        launch_blocked: None,
                        created_agent_id: None,
                    }));
                    ConnFlow::Continue
                }
                Err(e) => {
                    tracing::warn!(conn = conn_id, "command parse failed: {e}");
                    let _ = sink.enqueue(Outbound::event(AgentEvent::Error {
                        request_id: None,
                        message: format!("invalid command: {e}"),
                        launch_blocked: None,
                        created_agent_id: None,
                    }));
                    ConnFlow::Continue
                }
            }
        })
    }

    fn on_binary<'a>(
        &'a self,
        conn_id: ConnId,
        _payload: &'a [u8],
        frames: &'a Arc<dyn FrameSink>,
    ) -> BoxFuture<'a, ConnFlow> {
        let sink = FrameOutboundSink::new(frames.clone(), &self.session.origin);
        Box::pin(async move {
            // The protocol has no client→daemon binary.
            tracing::warn!(conn = conn_id, "unexpected binary frame — close");
            let _ = sink.enqueue(Outbound::event(AgentEvent::Error {
                request_id: None,
                message: "unexpected binary frame".into(),
                launch_blocked: None,
                created_agent_id: None,
            }));
            let _ = frames.send(Frame::Close("protocol error".into())).await;
            ConnFlow::Close
        })
    }

    /// Called only when saturated — it only classifies and does not process (a sync branch on top of the read loop).
    ///
    /// A refusal is also a reply: before choosing `Refused`, put in an `Error` carrying that command's `request_id`; otherwise the sender gets neither
    /// reply nor error until the deadline (obligation 2 of the port contract).
    /// That put-in can fail: returning `Refused` then would claim a reply was sent, the network layer drops the original command, and the sender gets
    /// neither. So the result splits into [`Saturated::Unanswered`] (meaning and disposition — close the connection — canonical in that variant);
    /// this occurs only when both queues are saturated at once (the lane was full, hence we got here, and the send queue too).
    /// A parse failure also comes here with no `request_id` to carry; it answers in the same shape as the `on_text` parse-failure branch (`Error{request_id: None}`).
    fn on_inbound_saturated(
        &self,
        conn_id: ConnId,
        text: &str,
        frames: &Arc<dyn FrameSink>,
    ) -> Saturated {
        let cmd = serde_json::from_str::<AgentCommand>(text).ok();
        if let Some(cmd) = &cmd {
            if inbound_lane(cmd) == InboundLane::Bypass {
                tracing::warn!(
                    conn = conn_id,
                    "inbound lane saturated — letting cancel-family commands through outside the lane"
                );
                return Saturated::Bypass;
            }
        }
        // Warn only the first time — saturation happens on every frame, so without a latch this one event would swamp the log (as `stray_outcome_warned`).
        if !self.session.saturated_warned.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                conn = conn_id,
                "inbound lane saturated — refusing this connection's command (logged once per connection)"
            );
        }
        let sink = FrameOutboundSink::new(frames.clone(), &self.session.origin);
        let refusal = sink.enqueue(Outbound::event(AgentEvent::Error {
            request_id: cmd.as_ref().and_then(command_request_id),
            message: SATURATED_REFUSAL.to_string(),
            launch_blocked: None,
            created_agent_id: None,
        }));
        match refusal {
            Ok(()) => Saturated::Refused,
            Err(_) => {
                // No latch: the sibling warning (`saturated_warned`) is a common per-frame event, but this one is followed by the connection ending — at most one line per connection.
                tracing::warn!(
                    conn = conn_id,
                    "could not enqueue the saturation refusal on the send queue either — this command vanishes without a reply"
                );
                Saturated::Unanswered
            }
        }
    }

    fn on_disconnect(&self, conn_id: ConnId) {
        // ── remove this connection's name from the command roster (ADR-0150) — must be the first line of this cleanup ────
        // If pushed back, this connection reads as attached while the earlier cleanup runs, and an overlapping registration passes (overlap basis: the
        //   `CommandRoster` header): a dead connection would take back the name a live one put up, then this line later erases it — a healthy
        //   connection's command silently disappears. At the very front the window does not exist (nor a panic-skippable stretch).
        // This line also releases the frame outlet copy the roster holds (put in by `on_connect`) — one of the copies the port contract requires released
        //   by return (`conn_port::ConnectionHandler::on_disconnect`). Put-in and take-out are one place each, inside the roster's one lock, so no race of missing it.
        // ADR-0154
        self.core.commands().detach(conn_id);
        // The usage roster cell goes at the same place: the frame outlet copy it holds is released inside this call (port duty above). A copy taken
        //   briefly while the outlet sends one frame may outlive this call — harmless (a single `try_send`). Nothing revives a cell, so a late
        //   subscription swap overlapping this cleanup is dropped (`UsageWatch::replace`).
        self.core.usage().detach(conn_id);
        // The peer-state entry with its frame outlet; questions this connection showed go to the dialog (ADR-0394).
        self.core.peer_state().detach(conn_id);
        self.core.size_notice().detach(conn_id);
        // ADR-0603: what it showed does not count from here on.
        self.core.phone_views().detach(conn_id);

        // ── reap the command round trips this connection issued (ADR-0154) ───────────────────────
        // After the roster cleanup: reversed, a released round trip replying while this connection is still in the roster writes a frame to a dead outlet (harmless, causality blurs).
        // The correlation table and the roster are different tables (different lifetime units: one round trip vs one connection — `command_delivery`
        //   header), so the cleanup is two lines. Without this line an entry with nowhere to take its reply sits until the deadline and its round-trip task does not end.
        let dropped = self.core.deliveries().drop_origin(conn_id);
        if dropped > 0 {
            tracing::debug!(
                conn = conn_id,
                dropped,
                "disconnected — reaped the command round trips this connection issued"
            );
        }

        // ── subscription leak prevention ──────────────────────────────────────────────────
        // Without it a zombie sink that try_sends to a dead queue stays in the core subscribers until the next emit removes it — so cut it explicitly.
        //
        // Known race — this snapshot can miss one subscription: `handle_subscribe` registers the sink with the core and then records it in `subs` with no
        //   `.await` between, so cancellation cannot intervene, but (1) a read_task on another worker still in that window while this cleanup snapshots
        //   (the abort-overlap race in the `ConnectionHandler::on_disconnect` doc), or (2) a panic in that window (a test build without the hook; in
        //   production the hook ends the daemon — ADR-0292) leaves it only in the core.
        // Two outcomes: (a) a zombie sink stays until the next emit (the core's dead-sink removal recovers it). That emit does come: a terminal
        //   agent this sink had paused is freed when the dead link's queue is thrown away, permits and all (ADR-0562); (b) it holds a copy of the connection's
        //   frame outlet — the transport handle outlives the connection, not the link: the network layer closes the peer and aborts the losing tasks
        //   (`link/server.rs`), which is why those aborts must not be removed.
        let leftovers: Vec<(AgentId, SinkId)> = {
            let guard = self.session.subs.lock().expect("subs poisoned");
            guard.iter().map(|(a, s)| (*a, *s)).collect()
        };
        for (agent_id, sink_id) in leftovers {
            self.core.unsubscribe(agent_id, sink_id);
        }

        // ── multi-viewer cleanup ──────────────────────────────────────────────────────
        // (a) viewport renegotiation. Off this worker, so the resizes can still be running when this returns (ADR-0562).
        let owned: Vec<(AgentId, String)> = {
            let g = self
                .session
                .owned_viewports
                .lock()
                .expect("owned_viewports poisoned");
            g.clone()
        };
        if !owned.is_empty() {
            self.core.drop_viewports(&owned);
        }
        // (b) automatic input lease release.
        for agent_id in self.core.multiview().release_all_for_conn(conn_id) {
            broadcast_lease_changed(self.core.fanout(), agent_id, false);
        }
    }
}

/// The two lists a connection starts from, as frames: the agents, then the plain terminals.
// ADR-0603
fn list_frames(manager: &Arc<AgentManager>, terminals: &TerminalManager) -> Vec<String> {
    let lists = [
        agent_list_event(manager),
        terminal_list_event(&terminals.list()),
    ];
    lists.iter().filter_map(event_json).collect()
}

// ADR-0555
fn size_notice(
    manager: &Arc<AgentManager>,
    terminals: &Arc<TerminalManager>,
    clock: Arc<dyn engram_dashboard_transport::Clock>,
) -> Arc<PhoneSizeNotice> {
    let (manager, terminals) = (manager.clone(), terminals.clone());
    PhoneSizeNotice::new(clock, Box::new(move || list_frames(&manager, &terminals)))
}

pub struct AgentConnections {
    manager: Arc<AgentManager>,
    // ADR-0603
    terminals: Arc<TerminalManager>,
    phone_views: PhoneViews,
    multiview: MultiViewState,
    // ADR-0129
    fanout: Arc<dyn FrameFanout>,
    // ADR-0096
    control_registry: Arc<crate::control::registry::ControlRegistry>,
    // ADR-0116
    messaging: Arc<crate::control::mcp_server::MessagingSlot>,
    // ADR-0155
    commands: CommandRoster,
    // ADR-0154
    deliveries: CommandDeliveries,
    // ADR-0155
    locals: Arc<dyn LocalCommands>,
    usage: Arc<UsageService>,
    peer_state: Arc<crate::peer_state::PeerStateHub>,
    size_notice: Arc<PhoneSizeNotice>,
    shutdown_tx: watch::Sender<bool>,
    stop: Arc<StopLatch>,
}

impl AgentConnections {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        manager: Arc<AgentManager>,
        terminals: Arc<TerminalManager>,
        multiview: MultiViewState,
        fanout: Arc<dyn FrameFanout>,
        control_registry: Arc<crate::control::registry::ControlRegistry>,
        messaging: Arc<crate::control::mcp_server::MessagingSlot>,
        commands: CommandRoster,
        deliveries: CommandDeliveries,
        locals: Arc<dyn LocalCommands>,
        usage: Arc<UsageService>,
        peer_state: Arc<crate::peer_state::PeerStateHub>,
        shutdown_tx: watch::Sender<bool>,
        phones: AdmissionBook,
    ) -> Self {
        let clock = Arc::new(engram_dashboard_transport::SystemClock);
        let size_notice = size_notice(&manager, &terminals, clock);
        Self {
            manager,
            terminals,
            phone_views: PhoneViews::default(),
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
            stop: Arc::new(StopLatch::new(phones)),
        }
    }
}

impl AgentConnections {
    /// Times the size notice by a clock the test moves.
    #[cfg(test)]
    pub(crate) fn with_size_clock(
        mut self,
        clock: Arc<dyn engram_dashboard_transport::Clock>,
    ) -> Self {
        self.size_notice = size_notice(&self.manager, &self.terminals, clock);
        self
    }

    /// The body of `handler_for`, yielding the concrete type: tests checking cleanup order must hold the connection's lifetime state (`session`),
    /// which a `dyn ConnectionHandler` hides. The production path is only `handler_for`, so assembly does not diverge.
    fn build(&self, conn_id: ConnId, origin: ConnOrigin) -> Arc<AgentConnection> {
        let core = Arc::new(ConnectionCore::new(
            self.manager.clone(),
            self.terminals.clone(),
            self.multiview.clone(),
            self.fanout.clone(),
            self.control_registry.clone(),
            self.messaging.clone(),
            self.commands.clone(),
            self.deliveries.clone(),
            Arc::clone(&self.locals),
            Arc::clone(&self.usage),
            Arc::clone(&self.peer_state),
            self.phone_views.clone(),
            Arc::clone(&self.size_notice),
            self.shutdown_tx.clone(),
            Arc::clone(&self.stop),
        ));
        Arc::new(AgentConnection {
            core,
            session: Arc::new(ConnectionSession::of(conn_id, origin)),
        })
    }
}

impl ConnectionHandlerFactory for AgentConnections {
    fn handler_for(&self, conn_id: ConnId, origin: ConnOrigin) -> Arc<dyn ConnectionHandler> {
        self.build(conn_id, origin)
    }

    fn handshake_error_frame(&self, message: &str) -> Option<String> {
        event_json(&AgentEvent::Error {
            request_id: None,
            message: message.to_string(),
            launch_blocked: None,
            created_agent_id: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_doubles::{frame_channel, FakeFrameSink, FrameRx, FrameTx};

    /// `Hello`, the agent list, the terminal list.
    const GREETING: usize = 3;

    /// The network layer's real outlet (`link::server::ConnFrameSink`) needs a live transport peer that only that module can build (ADR-0129), so
    /// these tests use a double depending only on the port contract (`conn_port`).
    fn frame_sink(tx: FrameTx) -> Arc<dyn FrameSink> {
        Arc::new(FakeFrameSink::new(tx))
    }

    // ── 1. does FrameOutputSink put a binary frame into conn_tx ─────────────────
    #[tokio::test]
    async fn frame_output_sink_encodes_and_sends_binary() {
        let (tx, mut rx) = frame_channel(8);
        let sink = FrameOutputSink::new(frame_sink(tx));
        let agent_id = uuid::Uuid::new_v4();
        let data = b"abc";
        let frame = OutputFrame {
            agent_id,
            epoch: 7,
            seq: 42,
            payload: OutputPayload::Bytes(data),
        };
        sink.send(frame).expect("send ok");

        match rx.recv().await.expect("one item") {
            Frame::Binary(buf) => {
                let decoded = engram_dashboard_protocol::decode_frame(&buf).expect("decode");
                assert_eq!(decoded.agent_id, agent_id);
                assert_eq!(decoded.epoch, 7);
                assert_eq!(decoded.seq, 42);
                assert_eq!(decoded.payload, b"abc");
            }
            _ => panic!("not Binary"),
        }
    }

    // ── 1b. (S15 B7) does it encode an Event (structured) payload as a tag1 frame ──────
    #[tokio::test]
    async fn frame_output_sink_encodes_event_as_tag1_structured_frame() {
        use engram_dashboard_agent::types::{
            OutputEvent as CoreOutputEvent, ToolCategory as CoreToolCategory,
        };
        use engram_dashboard_protocol::{
            decode_frame, StructuredEvent as WireStructuredEvent, ToolCategory as WireToolCategory,
            FRAME_TAG_STRUCTURED_EVENT,
        };

        let (tx, mut rx) = frame_channel(8);
        let sink = FrameOutputSink::new(frame_sink(tx));
        let agent_id = uuid::Uuid::new_v4();
        let ev = CoreOutputEvent::ToolCall {
            name: "read".into(),
            args_json: r#"{"path":"/x"}"#.into(),
            id: Some("call_1".into()),
            turn_id: Some("t9".into()),
            message_id: None,
            category: CoreToolCategory::Read,
        };
        let frame = OutputFrame {
            agent_id,
            epoch: 3,
            seq: 100,
            payload: OutputPayload::Event(&ev),
        };
        sink.send(frame).expect("Event send ok");

        match rx.recv().await.expect("one item") {
            Frame::Binary(buf) => {
                let decoded = decode_frame(&buf).expect("decode");
                assert_eq!(decoded.tag, FRAME_TAG_STRUCTURED_EVENT, "must be tag1");
                assert_eq!(decoded.agent_id, agent_id);
                assert_eq!(decoded.epoch, 3);
                assert_eq!(decoded.seq, 100);
                let parsed: WireStructuredEvent =
                    serde_json::from_slice(decoded.payload).expect("payload JSON parse");
                assert_eq!(
                    parsed,
                    WireStructuredEvent::ToolCall {
                        name: "read".into(),
                        args_json: r#"{"path":"/x"}"#.into(),
                        id: Some("call_1".into()),
                        turn_id: Some("t9".into()),
                        message_id: None,
                        category: Some(WireToolCategory::Read),
                    },
                    "tag1 payload restored losslessly as the wire StructuredEvent"
                );
            }
            other => panic!("expected Binary(tag1): {other:?}"),
        }
    }

    // ── 2. full → SinkError + replay_dropped ──────────────────────────────────
    #[tokio::test]
    async fn frame_output_sink_full_returns_error_and_marks_replay_dropped() {
        // The out-of-band close signal on queue saturation is not this test's concern: it is the contract of the frame outlet implementation, kept next
        //   to `impl FrameSink for ConnFrameSink` (the test double does not raise it).
        let (tx, mut rx) = frame_channel(1);
        let sink = FrameOutputSink::new(frame_sink(tx));
        let replay_dropped = sink.replay_dropped_flag();
        let agent_id = uuid::Uuid::new_v4();
        let frame = |seq: u64| OutputFrame {
            agent_id,
            epoch: 0,
            seq,
            payload: OutputPayload::Bytes(b"x"),
        };
        sink.send(frame(0)).expect("first ok");
        assert!(sink.send(frame(1)).is_err(), "SinkError when full");
        assert!(
            replay_dropped.load(Ordering::Acquire),
            "replay_dropped set on drop"
        );

        assert!(matches!(rx.recv().await.unwrap(), Frame::Binary(_)));
    }

    // ── 2a. placeholder for discard branches (ADR-0231) ─────────────────────────────
    // Measures the placeholder both branches call, not the branches: a serialization failure cannot be produced with current event shapes, and a
    //   stray `TerminalBytes` stops at `debug_assert` first in debug. Checked: a tag1 `Error` of the same seq replaces the discarded seq (no hole in
    //   the view's seq stream), the return is `Ok` so the sink lives and the next seq goes out, and the bytes equal the shell's placeholder.
    #[tokio::test]
    async fn a_dropped_event_goes_out_as_a_placeholder_at_the_same_seq() {
        use engram_dashboard_protocol::{
            decode_frame, placeholder_error_frame, StructuredEvent as WireStructuredEvent,
            FRAME_TAG_STRUCTURED_EVENT, FRAME_TAG_TERMINAL_BYTES, PLACEHOLDER_ERROR_MESSAGE,
        };

        let (tx, mut rx) = frame_channel(8);
        let sink = FrameOutputSink::new(frame_sink(tx));
        let agent_id = uuid::Uuid::new_v4();
        let bytes = |seq: u64| OutputFrame {
            agent_id,
            epoch: 4,
            seq,
            payload: OutputPayload::Bytes(b"x"),
        };
        sink.send(bytes(5)).expect("the preceding frame");
        sink.send_placeholder(agent_id, 4, 6)
            .expect("a placeholder is Ok — with SinkError the core would reap the sink");
        sink.send(bytes(7))
            .expect("the sink is alive and the next seq goes out too");

        let mut got = Vec::new();
        for _ in 0..3 {
            match rx.recv().await.expect("three frames") {
                Frame::Binary(buf) => got.push(buf),
                other => panic!("expected Binary: {other:?}"),
            }
        }
        let seqs: Vec<u64> = got
            .iter()
            .map(|b| decode_frame(b).expect("decode").seq)
            .collect();
        assert_eq!(seqs, vec![5, 6, 7], "seq stream without holes");

        let placeholder = decode_frame(&got[1]).expect("decode");
        assert_eq!(placeholder.tag, FRAME_TAG_STRUCTURED_EVENT, "tag1");
        assert_eq!(placeholder.agent_id, agent_id);
        assert_eq!(placeholder.epoch, 4);
        let parsed: WireStructuredEvent =
            serde_json::from_slice(placeholder.payload).expect("payload JSON");
        assert_eq!(
            parsed,
            WireStructuredEvent::Error {
                message: PLACEHOLDER_ERROR_MESSAGE.to_owned()
            }
        );
        assert_eq!(
            got[1],
            placeholder_error_frame(agent_id, 4, 6),
            "bytes equal the shell relay's placeholder (a single set)"
        );
        assert_eq!(
            decode_frame(&got[2]).expect("decode").tag,
            FRAME_TAG_TERMINAL_BYTES
        );
    }

    // ── 2a. what the output sink counts (ADR-0562) ────────────────────────────────────

    /// A link's queue that keeps each frame's permit, and what the sink's backlog showed while the frame was being offered.
    #[derive(Default)]
    struct HoldingSink {
        held: Mutex<Vec<Box<dyn Send>>>,
        at_offer: Mutex<Vec<(usize, usize)>>,
        backlog: Mutex<Option<Arc<OutputBacklog>>>,
        refuses: AtomicBool,
    }

    impl FrameSink for HoldingSink {
        fn try_send(&self, _frame: Frame) -> Result<(), FrameError> {
            Ok(())
        }

        fn try_send_counted(
            &self,
            _bytes: Vec<u8>,
            permit: Box<dyn Send>,
        ) -> Result<(), FrameError> {
            let counted = self.backlog.lock().unwrap().as_ref().unwrap().counted();
            self.at_offer.lock().unwrap().push(counted);
            if self.refuses.load(Ordering::Acquire) {
                return Err(FrameError);
            }
            self.held.lock().unwrap().push(permit);
            Ok(())
        }

        fn send(&self, _frame: Frame) -> BoxFuture<'_, Result<(), FrameError>> {
            Box::pin(async { Ok(()) })
        }
    }

    fn holding_sink() -> (Arc<HoldingSink>, FrameOutputSink) {
        let frames = Arc::new(HoldingSink::default());
        let sink = FrameOutputSink::new(frames.clone());
        *frames.backlog.lock().unwrap() = Some(sink.backlog.clone());
        (frames, sink)
    }

    fn terminal_frame(data: &[u8]) -> OutputFrame<'_> {
        OutputFrame {
            agent_id: uuid::Uuid::nil(),
            epoch: 1,
            seq: 0,
            payload: OutputPayload::Bytes(data),
        }
    }

    #[test]
    fn terminal_frames_are_counted_by_payload_before_the_offer_until_the_queue_lets_go() {
        let (frames, sink) = holding_sink();
        sink.send(terminal_frame(b"abc")).unwrap();
        sink.send(terminal_frame(b"de")).unwrap();
        assert_eq!(*frames.at_offer.lock().unwrap(), [(3, 1), (5, 2)]);
        assert_eq!(sink.backlog.counted(), (5, 2));
        frames.held.lock().unwrap().remove(0);
        assert_eq!(sink.backlog.counted(), (2, 1));

        frames.refuses.store(true, Ordering::Release);
        assert!(sink.send(terminal_frame(b"refused")).is_err());
        assert!(sink.replay_dropped_flag().load(Ordering::Acquire));
        assert_eq!(sink.backlog.counted(), (2, 1), "a refused frame is off");
    }

    /// The fake link keeps a permit as the real one does: a test that subscribes through it sees a viewer that is behind.
    #[test]
    fn the_fake_link_counts_a_frame_until_it_is_taken_out() {
        let (tx, mut rx) = frame_channel(1);
        let sink = FrameOutputSink::new(frame_sink(tx));
        sink.send(terminal_frame(b"abc")).unwrap();
        assert!(sink.send(terminal_frame(b"no room")).is_err());
        assert_eq!(sink.backlog.counted(), (3, 1));
        assert!(rx.try_recv().is_ok());
        assert_eq!(sink.backlog.counted(), (0, 0));
    }

    #[test]
    fn structured_events_and_placeholders_are_not_counted() {
        let (frames, sink) = holding_sink();
        let event = OutputEvent::Error("x".into());
        sink.send(OutputFrame {
            payload: OutputPayload::Event(&event),
            ..terminal_frame(b"")
        })
        .unwrap();
        sink.send_placeholder(uuid::Uuid::nil(), 1, 1).unwrap();
        assert!(frames.at_offer.lock().unwrap().is_empty());
        assert_eq!(sink.backlog.counted(), (0, 0));
    }

    /// The permits sit in the link's queue and the sink holds the link: a permit holding the sink would be a cycle.
    #[test]
    fn a_queued_permit_keeps_neither_the_sink_nor_the_link_alive() {
        let (frames, sink) = holding_sink();
        sink.send(terminal_frame(b"abc")).unwrap();
        let sink = Arc::new(sink);
        let (weak_sink, weak_frames) = (Arc::downgrade(&sink), Arc::downgrade(&frames));
        let permits = std::mem::take(&mut *frames.held.lock().unwrap());
        drop((sink, frames));
        assert!(weak_sink.upgrade().is_none());
        assert!(weak_frames.upgrade().is_none());
        drop(permits);
    }

    // ── 2b. second-handshake detection (ADR-0129 0-4) ────────────────────────────────
    #[test]
    fn handshake_frame_is_recognized_after_auth() {
        let frame = engram_dashboard_protocol::handshake::AuthFrame::Auth {
            token: engram_dashboard_protocol::Secret::new("deadbeef"),
            protocol_version: 3,
        };
        assert!(is_handshake_frame(&serde_json::to_string(&frame).unwrap()));
        // The same frame even if field order or whitespace differ (each sender has its own serializer, even a hand-assembled JS one).
        assert!(is_handshake_frame(
            r#"{ "Auth": { "protocol_version": 3, "token": "deadbeef" } }"#
        ));
    }

    #[test]
    fn malformed_handshake_frames_are_recognized_too() {
        for text in [
            r#"{"Auth":{"token":"deadbeef"}}"#, // protocol_version missing
            r#"{"Auth":123}"#,                  // body is not an object
            r#"{"Auth":null}"#,
        ] {
            assert!(
                is_handshake_frame(text),
                "an Auth-tagged mismatched frame is also a handshake: {text}"
            );
        }
    }

    #[test]
    fn non_handshake_text_is_not_recognized() {
        // Must not eat into the ordinary parse-error path: otherwise case23 (broken JSON → "invalid command") silently becomes "already authenticated".
        for text in [
            r#"{"NotACommand":true}"#,
            r#"{"ListAgents":{"request_id":"00000000-0000-0000-0000-000000000000"}}"#,
            r#""Auth""#,                 // only the tag, no body = not a frame
            r#"{"Auth":1,"Kill":2}"#,    // the top-level key is not a single one
            r#"{"auth":{"token":"x"}}"#, // the tag is a wire contract down to the case
            "not json at all",
            "",
        ] {
            assert!(
                !is_handshake_frame(text),
                "accepted as a handshake though it is not: {text}"
            );
        }
    }

    // ── 3. control plane: do the 3 Outbound kinds encode as 3 frame kinds ───────────────
    #[tokio::test]
    async fn frame_outbound_sink_maps_outbound_to_frames() {
        let (tx, mut rx) = frame_channel(8);
        let sink = FrameOutboundSink::new(frame_sink(tx), &ConnOrigin::App);
        sink.enqueue(Outbound::event(AgentEvent::Error {
            request_id: None,
            message: "boom".into(),
            launch_blocked: None,
            created_agent_id: None,
        }))
        .expect("event ok");
        sink.enqueue(Outbound::Binary(vec![1, 2, 3]))
            .expect("binary ok");
        sink.enqueue(Outbound::Close("bye".into()))
            .expect("close ok");

        match rx.recv().await.unwrap() {
            Frame::Text(s) => assert!(s.contains("boom"), "Error as JSON text"),
            other => panic!("expected Text: {other:?}"),
        }
        assert!(matches!(rx.recv().await.unwrap(), Frame::Binary(_)));
        match rx.recv().await.unwrap() {
            Frame::Close(r) => assert_eq!(r, "bye"),
            other => panic!("expected Close: {other:?}"),
        }
    }

    // ── 4. command roster: does connection cleanup erase its owner's name (ADR-0155/0150) ──

    /// Also checks that connections made by one factory see the same roster — a per-connection roster would give conn 2 an empty list.
    fn test_factory() -> AgentConnections {
        test_factory_with(
            Arc::new(crate::test_doubles::RecordingFanout::new()),
            CommandRoster::new(),
            CommandDeliveries::new(),
            crate::usage_service::fakes::idle_service(),
        )
    }

    fn test_factory_with(
        fanout: Arc<dyn FrameFanout>,
        commands: CommandRoster,
        deliveries: CommandDeliveries,
        usage: Arc<UsageService>,
    ) -> AgentConnections {
        test_factory_with_peers(
            fanout,
            commands,
            deliveries,
            usage,
            crate::peer_state::PeerStateHub::new(),
        )
    }

    fn test_factory_with_peers(
        fanout: Arc<dyn FrameFanout>,
        commands: CommandRoster,
        deliveries: CommandDeliveries,
        usage: Arc<UsageService>,
        peer_state: Arc<crate::peer_state::PeerStateHub>,
    ) -> AgentConnections {
        use engram_dashboard_agent::profile::{
            ProfileRegistry, ProfileStore, StoreError, StoredProfiles,
        };
        use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};

        struct NoStore;
        impl ProfileStore for NoStore {
            fn save(&self, _: &StoredProfiles) -> Result<(), StoreError> {
                Ok(())
            }
            fn load(&self) -> StoredProfiles {
                Vec::new().into()
            }
        }

        let manager = Arc::new(AgentManager::new(
            Arc::new(crate::status_fanout::DaemonStatusSink::new(fanout.clone())),
            Arc::new(ProfileRegistry::new(Arc::new(NoStore))),
            Arc::new(SessionTracker::new(
                TrackerConfig::default(),
                Arc::new(|_agent_id, _sid| {}),
            )),
        ));
        let (shutdown_tx, _shutdown_rx) = watch::channel(false);
        AgentConnections::new(
            manager,
            crate::test_doubles::fake_terminals(&Arc::default(), fanout.clone()),
            MultiViewState::new(),
            fanout,
            Arc::new(crate::control::registry::ControlRegistry::new()),
            Arc::new(crate::control::mcp_server::MessagingSlot::new()),
            commands,
            deliveries,
            // An assembly with no commands of its own — what this harness looks at is the roster and cleanup order.
            Arc::new(crate::command_delivery::NoLocalCommands),
            usage,
            peer_state,
            shutdown_tx,
            AdmissionBook::new(),
        )
    }

    // ── StopDaemon: one latch per daemon, over two connections of one factory (ADR-0350 decision 4) ──

    fn stop_daemon(force: bool) -> AgentCommand {
        AgentCommand::StopDaemon {
            force,
            kill_agents: true,
            request_id: engram_dashboard_protocol::RequestId(uuid::Uuid::new_v4()),
        }
    }

    /// One connection's command outlet — the production sink over a test frame queue.
    fn outlet() -> (FrameOutboundSink, FrameRx) {
        let (tx, rx) = frame_channel(16);
        (FrameOutboundSink::new(frame_sink(tx), &ConnOrigin::App), rx)
    }

    /// The events already queued on `rx`, without waiting.
    fn queued_events(rx: &mut FrameRx) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        while let Ok(frame) = rx.try_recv() {
            match frame {
                Frame::Text(text) => {
                    events.push(serde_json::from_str(&text).expect("event decode"))
                }
                other => panic!("expected Text: {other:?}"),
            }
        }
        events
    }

    /// TRD S21 trd-3-2-u5 §3-4: the second `StopDaemon`, on another connection, arrives before the first has signalled and starts
    /// no second shutdown. The current-thread runtime of `#[tokio::test]` does not poll the spawned shutdown until this test yields
    /// (the `StopDaemon` arm never returns Pending), so the two overlap.
    #[tokio::test]
    async fn a_stop_daemon_before_the_first_shutdown_signals_joins_it() {
        let factory = test_factory();
        let mut signal = factory.shutdown_tx.subscribe();
        let (one, two) = (
            factory.build(1, ConnOrigin::App),
            factory.build(2, ConnOrigin::App),
        );
        let ((sink_one, mut rx_one), (sink_two, mut rx_two)) = (outlet(), outlet());

        let first = one
            .core
            .dispatch(stop_daemon(true), &one.session, &sink_one)
            .await;
        let second = two
            .core
            .dispatch(stop_daemon(true), &two.session, &sink_two)
            .await;
        assert_eq!((first, second), (DispatchFlow::Close, DispatchFlow::Close));
        assert!(!*signal.borrow(), "the first shutdown had not signalled");
        assert_eq!(
            factory.stop.shutdowns_spawned.load(Ordering::SeqCst),
            1,
            "one shutdown_all"
        );
        for rx in [&mut rx_one, &mut rx_two] {
            assert!(
                matches!(queued_events(rx).as_slice(), [AgentEvent::Ack { .. }]),
                "each connection gets its Ack"
            );
        }
        tokio::time::timeout(std::time::Duration::from_secs(10), signal.changed())
            .await
            .expect("the shutdown signals")
            .expect("the sender is alive");
        assert!(*signal.borrow_and_update());
    }

    /// A `StopDaemon` on another connection after the first stop signalled only answers and closes — it spawns no second
    /// `shutdown_all`. It comes after the signal, so this checks the latch, not an overlap with a running `shutdown_all`.
    #[tokio::test]
    async fn a_stop_daemon_after_the_shutdown_signalled_only_answers_and_closes() {
        let factory = test_factory();
        let mut signal = factory.shutdown_tx.subscribe();
        let (one, two) = (
            factory.build(1, ConnOrigin::App),
            factory.build(2, ConnOrigin::App),
        );
        let ((sink_one, mut rx_one), (sink_two, mut rx_two)) = (outlet(), outlet());

        let first = one
            .core
            .dispatch(stop_daemon(true), &one.session, &sink_one)
            .await;
        assert_eq!(first, DispatchFlow::Close);
        tokio::time::timeout(std::time::Duration::from_secs(10), signal.changed())
            .await
            .expect("the first shutdown signals")
            .expect("the sender is alive");
        signal.borrow_and_update();

        let second = two
            .core
            .dispatch(stop_daemon(true), &two.session, &sink_two)
            .await;
        assert_eq!(
            second,
            DispatchFlow::Close,
            "the joiner's connection still ends"
        );
        assert_eq!(
            factory.stop.shutdowns_spawned.load(Ordering::SeqCst),
            1,
            "a joiner must not run the shutdown again"
        );
        for rx in [&mut rx_one, &mut rx_two] {
            assert!(
                matches!(queued_events(rx).as_slice(), [AgentEvent::Ack { .. }]),
                "both get their Ack"
            );
        }
    }

    /// While a stop is in progress, a `force=false` `StopDaemon` on another connection joins although an agent runs: the latch is
    /// read before the force policy. The first stop's shutdown is spawned but not yet polled (current-thread runtime), so the agent
    /// still runs when the second request arrives.
    #[tokio::test]
    async fn a_force_false_stop_daemon_during_a_stop_joins_although_an_agent_runs() {
        use engram_dashboard_agent::profile::{
            AgentLaunch as ProfileCommand, AgentProfile, SpawnMode,
        };
        use engram_dashboard_agent::types::AgentStatus;

        let factory = test_factory();
        let mut signal = factory.shutdown_tx.subscribe();
        let profile = AgentProfile::new(
            "running".into(),
            ProfileCommand::Program {
                program: engram_dashboard_platform::shell::default_shell().to_string(),
                args: vec![],
            },
            std::env::temp_dir(),
            vec![],
            false,
        );
        factory
            .manager
            .spawn_agent(&profile, SpawnMode::Fresh)
            .expect("spawn")
            .into_started()
            .expect("this call really launches (not a duplicate request)");
        let (one, two) = (
            factory.build(1, ConnOrigin::App),
            factory.build(2, ConnOrigin::App),
        );
        let ((sink_one, _rx_one), (sink_two, mut rx_two)) = (outlet(), outlet());

        let first = one
            .core
            .dispatch(stop_daemon(true), &one.session, &sink_one)
            .await;
        assert_eq!(first, DispatchFlow::Close);
        assert!(
            factory
                .manager
                .list_agents()
                .iter()
                .any(|a| matches!(a.status, AgentStatus::Running)),
            "the agent still runs when the second request arrives"
        );
        let second = two
            .core
            .dispatch(stop_daemon(false), &two.session, &sink_two)
            .await;
        assert_eq!(second, DispatchFlow::Close, "it joins instead of refusing");
        let events = queued_events(&mut rx_two);
        assert!(
            matches!(events.as_slice(), [AgentEvent::Ack { .. }]),
            "an Ack, not the active-agents refusal: {events:?}"
        );
        assert_eq!(
            factory.stop.shutdowns_spawned.load(Ordering::SeqCst),
            1,
            "one shutdown_all"
        );
        tokio::time::timeout(std::time::Duration::from_secs(10), signal.changed())
            .await
            .expect("the shutdown signals")
            .expect("the sender is alive");
    }

    // ── peer state (ADR-0394): the subscription arrives over the connection and the state comes back on it ──

    struct OneState;

    impl crate::peer_state::PeerStateSource for OneState {
        fn state(&self, _: crate::peer_state::Reader) -> engram_dashboard_protocol::PeerState {
            engram_dashboard_protocol::PeerState {
                state: "ready".into(),
                retrying: false,
                reason: None,
                id: Some("me".into()),
                addresses: vec![],
                network: None,
                name: None,
                endpoint: "off".into(),
                endpoint_error: None,
                endpoint_reason: None,
                pcs: vec![],
                knocks: vec![],
                phone_access: false,
                phones: vec![],
                nearby: vec![],
                requests: vec![],
                actions: vec![],
            }
        }
        fn agents(&self) -> Option<engram_dashboard_protocol::PeerAgents> {
            Some(engram_dashboard_protocol::PeerAgents { pcs: vec![] })
        }
        fn route_changed(&self) {}
    }

    /// The `PeerSubscribe` arm passes its flags, the connection is attached on connect and detached on disconnect, and
    ///   the state, then the agent rows it asked for (ADR-0550), come back on the same connection.
    #[tokio::test]
    async fn a_peer_subscription_over_the_connection_gets_the_state_and_routes_the_questions() {
        use crate::ask_user::AppRoute;

        let hub = crate::peer_state::PeerStateHub::new();
        hub.bind(Arc::new(OneState));
        let task = tokio::spawn(hub.clone().run());
        let factory = test_factory_with_peers(
            Arc::new(crate::test_doubles::RecordingFanout::new()),
            CommandRoster::new(),
            CommandDeliveries::new(),
            crate::usage_service::fakes::idle_service(),
            hub.clone(),
        );
        let conn = factory.handler_for(1, ConnOrigin::App);
        let (tx, mut rx) = frame_channel(8);
        let frames = frame_sink(tx);
        conn.on_connect(1, &frames).await;
        for _ in 0..GREETING {
            let _ = next_event(&mut rx).await;
        }

        // Subscribed: the state comes, and the questions go to the app (ADR-0410).
        assert!(!hub.takes_questions());
        let subscribe = command_json(&AgentCommand::PeerSubscribe {
            subscribed: true,
            agents: true,
        });
        conn.on_text(1, &subscribe, &frames).await;
        match next_event(&mut rx).await {
            AgentEvent::PeerStateUpdated { state } => assert_eq!(state.id.as_deref(), Some("me")),
            other => panic!("expected the peer state: {other:?}"),
        }
        assert!(
            matches!(
                next_event(&mut rx).await,
                AgentEvent::PeerAgentsUpdated { .. }
            ),
            "the rows it asked for"
        );
        assert!(
            hub.takes_questions(),
            "the app's UI is built — questions go to the app"
        );

        conn.on_disconnect(1);
        assert!(
            !hub.takes_questions(),
            "a dropped connection takes its subscription with it"
        );
        task.abort();
    }

    /// A language switch rebuilds the app's peer state — its requests carry the question in the UI language (ADR-0394, ADR-0406).
    #[tokio::test]
    async fn a_language_switch_re_sends_the_peer_state() {
        let hub = crate::peer_state::PeerStateHub::new();
        hub.bind(Arc::new(OneState));
        let task = tokio::spawn(hub.clone().run());
        let factory = test_factory_with_peers(
            Arc::new(crate::test_doubles::RecordingFanout::new()),
            CommandRoster::new(),
            CommandDeliveries::new(),
            crate::usage_service::fakes::idle_service(),
            hub.clone(),
        );
        let conn = factory.handler_for(1, ConnOrigin::App);
        let (tx, mut rx) = frame_channel(8);
        let frames = frame_sink(tx);
        conn.on_connect(1, &frames).await;
        for _ in 0..GREETING {
            let _ = next_event(&mut rx).await;
        }
        let subscribe = command_json(&AgentCommand::PeerSubscribe {
            subscribed: true,
            agents: false,
        });
        conn.on_text(1, &subscribe, &frames).await;
        assert!(matches!(
            next_event(&mut rx).await,
            AgentEvent::PeerStateUpdated { .. }
        ));

        let language = command_json(&AgentCommand::SetUiLanguage {
            language: "ko".to_string(),
        });
        conn.on_text(1, &language, &frames).await;
        assert!(
            matches!(
                next_event(&mut rx).await,
                AgentEvent::PeerStateUpdated { .. }
            ),
            "the switch re-sends the state"
        );
        task.abort();
    }

    fn command_json(cmd: &AgentCommand) -> String {
        serde_json::to_string(cmd).expect("command serialization")
    }

    /// Cap the wait so a frame that never reaches this connection is a failure, not a hang.
    async fn next_event(rx: &mut FrameRx) -> AgentEvent {
        let frame = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
            .await
            .expect("exceeded the cap waiting for a frame — it does not arrive on this connection")
            .expect("one frame");
        match frame {
            Frame::Text(text) => serde_json::from_str(&text).expect("event decode"),
            other => panic!("expected Text: {other:?}"),
        }
    }

    /// On disconnect that connection's name disappears from the roster — a trace would make the owner token fresh per connection, so entries pile up on
    /// every reconnect with no expiry or reclaim path until the cap (ADR-0150 decision 3). The looking-up side is another connection, which also shows
    /// that connections of one factory see the same roster.
    /// Daemon-side regression net: the activation command runs outside the arrival-order lane, so a later command does not wait for its outcome (once,
    /// one activation — typically 2 s, at most agent `LINK_RESOLUTION_BACKSTOP` — had to finish before the next command of the connection started).
    ///
    /// Measured with a nonexistent profile: it ends deterministically with no real process while the reply path is the same (classification ends before
    /// the `manager` lookup). The observation relies on the current-thread runtime of `#[tokio::test]`: a detached task is not polled until this test
    /// awaits again, so the inline `ListAgents` reply lands first; on a multithreaded runtime that order would be probability.
    #[tokio::test]
    async fn a_later_command_is_answered_before_an_earlier_activation() {
        use engram_dashboard_protocol::RequestId;

        let factory = test_factory();
        let conn = factory.handler_for(1, ConnOrigin::App);
        let (tx, mut rx) = frame_channel(8);
        let frames = frame_sink(tx);
        conn.on_connect(1, &frames).await;
        for _ in 0..GREETING {
            let _ = next_event(&mut rx).await;
        }

        let spawn = command_json(&AgentCommand::Spawn {
            profile_id: uuid::Uuid::new_v4(),
            request_id: RequestId(uuid::Uuid::new_v4()),
        });
        let list = command_json(&AgentCommand::ListAgents {
            request_id: RequestId(uuid::Uuid::new_v4()),
        });

        assert_eq!(
            conn.on_text(1, &spawn, &frames).await,
            ConnFlow::Continue,
            "activation does not close the connection"
        );
        conn.on_text(1, &list, &frames).await;

        match next_event(&mut rx).await {
            AgentEvent::AgentList { .. } => {}
            other => panic!(
                "the later ListAgents waited for the activation — head-of-line blocking regression: {other:?}"
            ),
        }
        // Even when detached, the reply comes through this connection's same outlet.
        match next_event(&mut rx).await {
            AgentEvent::Error { message, .. } => assert!(
                message.contains("profile not found"),
                "the detached branch's reply must come to this connection: {message}"
            ),
            other => panic!("expected Error: {other:?}"),
        }
    }

    /// A command staying in the lane puts its reply in the queue before `on_text` returns — the counterpart of the test above; only together do "all detached" and "none detached" each get caught.
    #[tokio::test]
    async fn an_in_order_command_is_answered_before_on_text_returns() {
        use engram_dashboard_protocol::RequestId;

        let factory = test_factory();
        let conn = factory.handler_for(1, ConnOrigin::App);
        let (tx, mut rx) = frame_channel(8);
        let frames = frame_sink(tx);
        conn.on_connect(1, &frames).await;
        for _ in 0..GREETING {
            let _ = next_event(&mut rx).await;
        }

        let kill = command_json(&AgentCommand::Kill {
            agent_id: uuid::Uuid::new_v4(),
            request_id: RequestId(uuid::Uuid::new_v4()),
            unless_working: false,
            epoch: None,
        });
        conn.on_text(1, &kill, &frames).await;
        assert!(
            rx.try_recv().is_ok(),
            "the reply of an in-lane command must already be in the queue by the time on_text returns"
        );
    }

    /// The daemon-side counterpart of the saturation branch: the network layer's net (`ws::tests::a_cancel_still_gets_through_a_saturated_inbound_queue`)
    /// measures the wiring; this measures what this handler lets through, what it refuses and how. A wordless refusal is indistinguishable from a
    /// silent loss, so the `request_id` is checked too.
    #[tokio::test]
    async fn a_saturated_queue_passes_kill_and_refuses_the_rest_out_loud() {
        use engram_dashboard_protocol::RequestId;

        let factory = test_factory();
        let conn = factory.handler_for(1, ConnOrigin::App);
        let (tx, mut rx) = frame_channel(8);
        let frames = frame_sink(tx);
        conn.on_connect(1, &frames).await;
        for _ in 0..GREETING {
            let _ = next_event(&mut rx).await;
        }

        let kill = command_json(&AgentCommand::Kill {
            agent_id: uuid::Uuid::new_v4(),
            request_id: RequestId::new(),
            unless_working: false,
            epoch: None,
        });
        assert_eq!(
            conn.on_inbound_saturated(1, &kill, &frames),
            Saturated::Bypass,
            "a cancel skips the blocked lane"
        );
        assert!(
            rx.try_recv().is_err(),
            "Bypass is only a classification — it must not be processed or replied to here"
        );

        let write_req = RequestId::new();
        let write = command_json(&AgentCommand::WriteStdin {
            agent_id: uuid::Uuid::new_v4(),
            data: "x".into(),
            request_id: write_req,
        });
        assert_eq!(
            conn.on_inbound_saturated(1, &write, &frames),
            Saturated::Refused,
            "a command whose order has meaning is not skipped"
        );
        match next_event(&mut rx).await {
            AgentEvent::Error {
                request_id,
                message,
                ..
            } => {
                assert_eq!(
                    request_id,
                    Some(write_req),
                    "the refusal must say whose request it is so the sender decides on a retry"
                );
                assert!(
                    message.contains("refused, not applied"),
                    "the fact that it was not applied must be in the wording: {message}"
                );
            }
            other => panic!("expected Error: {other:?}"),
        }

        // Even a frame that cannot be parsed does not stay silent (only the request_id to carry is missing).
        assert_eq!(
            conn.on_inbound_saturated(1, "{\"NotACommand\":1}", &frames),
            Saturated::Refused
        );
        match next_event(&mut rx).await {
            AgentEvent::Error { request_id, .. } => assert_eq!(request_id, None),
            other => panic!("expected Error: {other:?}"),
        }
    }

    /// If the refusal could not be put in, it reports so: folding it into `Refused` makes the network layer believe in a nonexistent reply, drop the
    /// original command, and leave the sender with neither (obligation 2 of the port contract).
    ///
    /// Both queues saturated at once: the full inbound lane is told by this branch being called, and the send queue is saturated by pre-filling a
    /// capacity-1 one — the only condition yielding this value. Deterministic: no deadline, no thread.
    #[tokio::test]
    async fn a_refusal_that_cannot_be_enqueued_is_reported_as_unanswered() {
        use engram_dashboard_protocol::RequestId;

        let factory = test_factory();
        let conn = factory.handler_for(1, ConnOrigin::App);
        // Capacity 1 — once one frame is put in beforehand, every later `try_send` fails.
        let (tx, _rx) = frame_channel(1);
        tx.try_send(Frame::Text("preempt".into()).into())
            .expect("fill one entry");
        let frames = frame_sink(tx);

        let write = command_json(&AgentCommand::WriteStdin {
            agent_id: uuid::Uuid::new_v4(),
            data: "x".into(),
            request_id: RequestId::new(),
        });
        assert_eq!(
            conn.on_inbound_saturated(1, &write, &frames),
            Saturated::Unanswered,
            "if Refused is returned though the refusal reply failed, the network layer believes a lie"
        );
    }

    #[tokio::test]
    async fn a_disconnect_removes_that_connections_commands_from_the_roster() {
        use engram_dashboard_command::CommandDecl;
        use engram_dashboard_protocol::{OwnerToken, RequestId};

        let factory = test_factory();
        let owner = factory.handler_for(1, ConnOrigin::App);
        let onlooker = factory.handler_for(2, ConnOrigin::App);
        let (owner_tx, mut owner_rx) = frame_channel(8);
        let (onlooker_tx, mut onlooker_rx) = frame_channel(8);
        let owner_frames = frame_sink(owner_tx);
        let onlooker_frames = frame_sink(onlooker_tx);
        // Exactly the production order — registration is accepted only after `on_connect` put the connection on the list.
        owner.on_connect(1, &owner_frames).await;
        onlooker.on_connect(2, &onlooker_frames).await;
        for _ in 0..GREETING {
            let _ = next_event(&mut owner_rx).await;
            let _ = next_event(&mut onlooker_rx).await;
        }

        let registration = command_json(&AgentCommand::RegisterCommands {
            owner: OwnerToken::new("shell"),
            decls: serde_json::value::to_raw_value(&[CommandDecl {
                name: "tab.create".to_string(),
                help: "{}".to_string(),
                agent_args: Vec::new(),
                deadline: engram_dashboard_command::DeadlineClass::Ordinary,
            }])
            .unwrap(),
            catalog_version: 1,
            request_id: RequestId(uuid::Uuid::new_v4()),
        });
        owner.on_text(1, &registration, &owner_frames).await;
        assert!(
            matches!(next_event(&mut owner_rx).await, AgentEvent::Ack { .. }),
            "registration is Ack"
        );

        let list = command_json(&AgentCommand::ListCommands {
            request_id: RequestId(uuid::Uuid::new_v4()),
        });
        onlooker.on_text(2, &list, &onlooker_frames).await;
        match next_event(&mut onlooker_rx).await {
            AgentEvent::CommandList { entries, .. } => {
                assert_eq!(
                    entries.len(),
                    1,
                    "another connection sees the same roster too"
                );
                assert_eq!(entries[0].name, "tab.create");
            }
            other => panic!("expected CommandList: {other:?}"),
        }

        owner.on_disconnect(1);

        onlooker.on_text(2, &list, &onlooker_frames).await;
        match next_event(&mut onlooker_rx).await {
            AgentEvent::CommandList { entries, .. } => {
                assert!(
                    entries.is_empty(),
                    "disappears without a trace: {entries:?}"
                )
            }
            other => panic!("expected CommandList: {other:?}"),
        }

        // A frame arriving after cleanup finished (the tail of the overlap) is the easy side; the overlap during cleanup is
        //   `..._detached_before_the_rest_of_the_cleanup` below.
        owner.on_text(1, &registration, &owner_frames).await;
        match next_event(&mut owner_rx).await {
            AgentEvent::Error { message, .. } => assert!(
                message.contains(crate::command_roster::DETACHED_REFUSAL),
                "it must be what the connection lifetime net caught: {message}"
            ),
            other => panic!("expected Error: {other:?}"),
        }
        onlooker.on_text(2, &list, &onlooker_frames).await;
        match next_event(&mut onlooker_rx).await {
            AgentEvent::CommandList { entries, .. } => assert!(
                entries.is_empty(),
                "a late registration must not revive the name: {entries:?}"
            ),
            other => panic!("expected CommandList: {other:?}"),
        }
    }

    /// Also reaps the command round trips issued by the disconnected connection.
    ///
    /// The roster and the correlation table are different tables (different lifetime units — `command_delivery` header), so cleanup is two lines. Without the
    /// correlation-table line an entry with nowhere to take its reply sits until the deadline with its round-trip task, and the runtime gives no signal — so
    /// this test is that line's only net (per-branch reaping assertions are in `command_delivery`).
    // ADR-0154
    #[tokio::test]
    async fn a_disconnect_also_reclaims_that_connections_command_round_trips() {
        use engram_dashboard_command::{CommandDecl, CommandEnvelope, OwnerToken, RequestId};
        use engram_dashboard_protocol::OwnerToken as WireOwnerToken;

        let commands = CommandRoster::new();
        let deliveries = CommandDeliveries::new();
        let factory = test_factory_with(
            Arc::new(crate::test_doubles::RecordingFanout::new()),
            commands,
            deliveries.clone(),
            crate::usage_service::fakes::idle_service(),
        );
        let owner = factory.handler_for(1, ConnOrigin::App);
        let caller = factory.handler_for(2, ConnOrigin::App);
        let (owner_tx, mut owner_rx) = frame_channel(8);
        let (caller_tx, mut caller_rx) = frame_channel(8);
        let owner_frames = frame_sink(owner_tx);
        let caller_frames = frame_sink(caller_tx);
        owner.on_connect(1, &owner_frames).await;
        caller.on_connect(2, &caller_frames).await;
        for _ in 0..GREETING {
            let _ = next_event(&mut owner_rx).await;
            let _ = next_event(&mut caller_rx).await;
        }
        let registration = command_json(&AgentCommand::RegisterCommands {
            owner: WireOwnerToken::new("shell"),
            decls: serde_json::value::to_raw_value(&[CommandDecl {
                name: "tab.create".to_string(),
                help: "{}".to_string(),
                agent_args: Vec::new(),
                deadline: engram_dashboard_command::DeadlineClass::Ordinary,
            }])
            .unwrap(),
            catalog_version: 1,
            request_id: engram_dashboard_protocol::RequestId(uuid::Uuid::new_v4()),
        });
        owner.on_text(1, &registration, &owner_frames).await;
        assert!(matches!(
            next_event(&mut owner_rx).await,
            AgentEvent::Ack { .. }
        ));

        let envelope = CommandEnvelope {
            name: "tab.create".to_string(),
            request_id: RequestId::new(),
            owner: OwnerToken::new("whatever-the-caller-thinks"),
            proto_ver: 1,
            args: serde_json::json!({}),
        };
        let request = command_json(&AgentCommand::Command {
            envelope: serde_json::value::to_raw_value(&envelope).expect("envelope serialization"),
        });
        caller.on_text(2, &request, &caller_frames).await;
        // From the moment the envelope is seen to go out to the owner, that round trip is waiting for a reply.
        assert!(matches!(
            next_event(&mut owner_rx).await,
            AgentEvent::CommandRequest { .. }
        ));
        assert_eq!(
            deliveries.in_flight(),
            1,
            "the round trip sits in the table"
        );

        caller.on_disconnect(2);

        assert_eq!(
            deliveries.in_flight(),
            0,
            "cleanup must reap this connection's round trips"
        );
    }

    /// Pins that the first line of cleanup is `detach`: if it slips back one position, this connection reads as attached while the preceding steps run, and an
    /// overlapping registration passes — a dead connection takes back a live one's name.
    ///
    /// Observation: the only double pluggable into cleanup is the lease-release notice, but that is the last step (looking there shows only "absent just
    /// before the end"; a middle placement passes). So the test first holds the lock the first step takes (`session.subs`) and runs cleanup on another
    /// thread — it stops at that lock, so if this connection is already off the list while stopped, `detach` is ahead of that lock.
    /// No deadlock: the cleanup thread's roster lock ends inside `detach`, and the test takes the roster briefly while holding its lock. The probe does
    /// not touch the roster (an empty diff passes through).
    #[test]
    fn the_command_roster_is_detached_before_the_first_cleanup_step() {
        use std::time::{Duration, Instant};

        let commands = CommandRoster::new();
        let factory = test_factory_with(
            Arc::new(crate::test_doubles::RecordingFanout::new()),
            commands.clone(),
            CommandDeliveries::new(),
            crate::usage_service::fakes::idle_service(),
        );
        let conn = factory.build(1, ConnOrigin::App);
        let session = conn.session.clone();
        let (tx, _rx) = frame_channel(1);
        commands.attach(1, &frame_sink(tx));

        let held = session.subs.lock().expect("subs poisoned");
        let cleanup = std::thread::spawn(move || conn.on_disconnect(1));

        // Observe while cleanup is stopped at the lock. The thread may not have started yet, so repeat briefly; if `detach` is behind the lock a refusal
        //   never appears in this window, so the deadline is the verdict.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut refused = None;
        while Instant::now() < deadline {
            if let Err(e) = commands.update(1, vec![], vec![]) {
                refused = Some(e);
                break;
            }
            std::thread::yield_now();
        }

        drop(held);
        cleanup.join().expect("cleanup thread");

        let refused = refused.expect("while cleanup is stopped at the first step this connection must already be off the list");
        assert_eq!(
            refused.message(),
            crate::command_roster::DETACHED_REFUSAL,
            "it must be what the connection lifetime net caught"
        );
    }

    // ── 5. usage plane (TRD S21 usage-limit-slot §4) ──

    mod usage {
        use super::*;
        use crate::usage_service::clock::ManualUsageClock;
        use crate::usage_service::fakes;
        use crate::usage_service::watch::{deliver, Target};
        use engram_dashboard_agent::backend::usage_vendor_key;
        use engram_dashboard_agent::usage::{UsageObservation, UsageSource, WindowObs};
        use engram_dashboard_protocol::{AgentBackendKind, RequestId, UsageVendorState};
        use std::time::Duration;

        use AgentBackendKind::{Claude, Codex};

        const T0: i64 = 1_900_000_000;
        const FAR_RESET: i64 = T0 + 5 * 3_600;
        /// 5-hour window utilization the fake probe returns.
        const PROBED_PCT: f64 = 37.5;

        fn key_of(kind: AgentBackendKind) -> UsageVendorKey {
            let word = serde_json::to_value(kind).expect("wire word");
            usage_vendor_key(word.as_str().expect("string")).expect("a usage key")
        }

        fn keys(kinds: &[AgentBackendKind]) -> BTreeSet<UsageVendorKey> {
            kinds.iter().map(|&k| key_of(k)).collect()
        }

        fn passive(pct: f64, resets_at: i64) -> UsageObservation {
            UsageObservation {
                vendor: key_of(Claude),
                five_hour: Some(WindowObs {
                    used_pct: Some(pct),
                    resets_at: Some(resets_at),
                }),
                weekly: None,
                model_scoped: None,
                plan: None,
                source: UsageSource::Passive,
                limits_unavailable: None,
            }
        }

        fn pct(sheet: &UsageLimitSnapshot) -> Option<f64> {
            sheet.five_hour.as_ref().and_then(|w| w.used_pct)
        }

        struct Rig {
            factory: AgentConnections,
            service: Arc<UsageService>,
            clock: Arc<ManualUsageClock>,
            gate: fakes::ProbeGate,
        }

        /// Entry = one claude (fake probe — blocks until the test releases it). codex has a probe so it joins the subscription set, but this service has no
        /// entry for it, so no sheet. No scheduler — the test drives the time.
        fn rig() -> Rig {
            rig_waiting(None)
        }

        /// `reply_wait` = ⟳ reply wait cap; `None` means the production cap.
        fn rig_waiting(reply_wait: Option<Duration>) -> Rig {
            let clock = Arc::new(ManualUsageClock::new(Duration::from_secs(100), T0));
            let (probe, gate) = fakes::gated_probe(key_of(Claude), PROBED_PCT, FAR_RESET);
            let service = match reply_wait {
                Some(wait) => fakes::service_with_wait(vec![probe], clock.clone(), wait),
                None => fakes::service(vec![probe], clock.clone()),
            };
            let factory = test_factory_with(
                Arc::new(crate::test_doubles::RecordingFanout::new()),
                CommandRoster::new(),
                CommandDeliveries::new(),
                service.clone(),
            );
            Rig {
                factory,
                service,
                clock,
                gate,
            }
        }

        struct Conn {
            id: ConnId,
            handler: Arc<dyn ConnectionHandler>,
            frames: Arc<dyn FrameSink>,
            rx: FrameRx,
        }

        impl Conn {
            async fn open(rig: &Rig, id: ConnId) -> Self {
                let handler = rig.factory.handler_for(id, ConnOrigin::App);
                let (tx, rx) = frame_channel(64);
                let frames = frame_sink(tx);
                handler.on_connect(id, &frames).await;
                Self {
                    id,
                    handler,
                    frames,
                    rx,
                }
            }

            /// Attaches and drains the greeting frames.
            async fn greeted(rig: &Rig, id: ConnId) -> Self {
                let mut conn = Self::open(rig, id).await;
                let events = conn.events();
                assert!(
                    matches!(
                        events.as_slice(),
                        [
                            AgentEvent::Hello { .. },
                            AgentEvent::AgentListUpdated { .. },
                            AgentEvent::TerminalListUpdated { .. }
                        ]
                    ),
                    "{events:?}"
                );
                conn
            }

            async fn send(&self, cmd: AgentCommand) {
                let flow = self
                    .handler
                    .on_text(self.id, &command_json(&cmd), &self.frames)
                    .await;
                assert_eq!(flow, ConnFlow::Continue);
            }

            async fn subscribe(&self, vendors: &[AgentBackendKind]) {
                self.send(AgentCommand::UsageSubscribe {
                    vendors: vendors.to_vec(),
                })
                .await;
            }

            /// Every event currently in the queue — does not wait.
            fn events(&mut self) -> Vec<AgentEvent> {
                let mut out = Vec::new();
                while let Ok(frame) = self.rx.try_recv() {
                    match frame {
                        Frame::Text(text) => {
                            out.push(serde_json::from_str(&text).expect("event decode"))
                        }
                        other => panic!("expected Text: {other:?}"),
                    }
                }
                out
            }

            /// The usage sheets currently in the queue — a failure if another event is mixed in.
            fn sheets(&mut self) -> Vec<(UsageLimitSnapshot, Vec<AgentBackendKind>)> {
                self.events()
                    .into_iter()
                    .map(|ev| match ev {
                        AgentEvent::UsageLimitsUpdated {
                            snapshot,
                            subscribed,
                        } => (snapshot, subscribed),
                        other => panic!("expected a usage sheet: {other:?}"),
                    })
                    .collect()
            }
        }

        /// A line built by the real encoder goes through the real outlet into that connection's frame outlet once. A reaped outlet is silent and has released its frame-outlet copy.
        #[tokio::test]
        async fn the_encoded_line_reaches_the_frame_sink_once_through_the_outlet() {
            let (tx, mut rx) = frame_channel(8);
            let frames = frame_sink(tx);
            let outlet: Arc<dyn UsageOutlet> = Arc::new(ConnUsageOutlet::new(frames.clone()));
            let snapshot = UsageLimitSnapshot {
                vendor: Claude,
                account_key: "default".into(),
                five_hour: None,
                weekly: None,
                model_scoped: vec![],
                plan: None,
                in_flight: false,
                state: UsageVendorState::Ready,
                revision: 4,
            };
            let subscribed = Arc::new(keys(&[Codex, Claude]));
            let target = || Target {
                outlet: outlet.clone(),
                subscribed: subscribed.clone(),
            };

            deliver(&snapshot, vec![target()], &UsageEventEncoder);
            let Ok(Frame::Text(text)) = rx.try_recv() else {
                panic!("expected one Text frame");
            };
            assert!(rx.try_recv().is_err(), "enters only once");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).unwrap(),
                serde_json::to_value(AgentEvent::UsageLimitsUpdated {
                    snapshot: snapshot.clone(),
                    subscribed: vec![Claude, Codex],
                })
                .unwrap()
            );

            outlet.revoke();
            assert_eq!(Arc::strong_count(&frames), 1, "reaping releases the copy");
            deliver(&snapshot, vec![target()], &UsageEventEncoder);
            assert!(rx.try_recv().is_err(), "a reaped outlet is silent");
        }

        /// The first sheet goes after the greeting frames, and only to subscribed connections.
        #[tokio::test]
        async fn a_first_sheet_follows_the_greeting_and_reaches_only_the_subscriber() {
            let rig = rig();
            let mut a = Conn::open(&rig, 1).await;
            let mut b = Conn::greeted(&rig, 2).await;

            a.subscribe(&[Claude]).await;

            let events = a.events();
            let [AgentEvent::Hello { .. }, AgentEvent::AgentListUpdated { .. }, AgentEvent::TerminalListUpdated { .. }, AgentEvent::UsageLimitsUpdated {
                snapshot,
                subscribed,
            }] = events.as_slice()
            else {
                panic!("expected the greeting → first sheet: {events:?}");
            };
            assert_eq!(snapshot.vendor, Claude);
            assert_eq!(subscribed, &[Claude]);
            assert!(b.events().is_empty());
            assert_eq!(fakes::union(&rig.service), keys(&[Claude]));
        }

        /// The reply to ⟳ is a valueless `Ack` sent after the probe ends, and the value goes by broadcast to subscribed connections — a sending connection that
        /// is not subscribed gets no sheet.
        #[tokio::test]
        async fn a_refresh_answers_a_bare_ack_and_the_value_goes_to_the_subscriber() {
            // Set the wait cap long: during the blocked probe "B has no reply yet" is asserted, and the production cap (5s) ending first on a slow runner would fail falsely.
            let mut rig = rig_waiting(Some(Duration::from_secs(60)));
            let mut a = Conn::greeted(&rig, 1).await;
            let mut b = Conn::greeted(&rig, 2).await;
            a.subscribe(&[Claude]).await;
            let first = a.sheets();
            assert_eq!(first.len(), 1);

            let r = RequestId::new();
            b.send(AgentCommand::RefreshUsageLimits {
                vendor: Claude,
                request_id: r,
            })
            .await;
            // While the probe is blocked: the "refreshing" sheet went out before the probe launched, the reply not yet.
            tokio::time::timeout(Duration::from_secs(10), rig.gate.entered.recv())
                .await
                .expect("the probe must start");
            let started = a.sheets();
            assert!(
                matches!(started.as_slice(), [(sheet, _)] if sheet.in_flight),
                "{started:?}"
            );
            assert!(
                b.events().is_empty(),
                "the reply waits for the probe to end"
            );

            rig.gate.release.send(()).expect("blocked probe");
            // Receiving B's reply is the synchronization — the end-of-probe sheet goes out before waking the waiting request.
            match next_event(&mut b.rx).await {
                AgentEvent::Ack { request_id } => assert_eq!(request_id, r),
                other => panic!("expected Ack: {other:?}"),
            }
            assert!(
                b.events().is_empty(),
                "no value for an unsubscribed connection"
            );

            let ended = a.sheets();
            let [(done, subscribed)] = ended.as_slice() else {
                panic!("expected the end-of-probe sheet: {ended:?}");
            };
            assert!(!done.in_flight);
            assert_eq!(pct(done), Some(PROBED_PCT));
            assert_eq!(subscribed, &[Claude]);
            assert!(first[0].0.revision < started[0].0.revision);
            assert!(started[0].0.revision < done.revision);
        }

        /// A ⟳ for a vendor with no entry is not a silent `Ack` but an `Error` of that number.
        #[tokio::test]
        async fn a_refresh_for_a_vendor_without_a_slot_is_an_error_with_its_request_id() {
            let rig = rig();
            let mut b = Conn::greeted(&rig, 2).await;

            let r = RequestId::new();
            b.send(AgentCommand::RefreshUsageLimits {
                vendor: Codex,
                request_id: r,
            })
            .await;
            match next_event(&mut b.rx).await {
                AgentEvent::Error {
                    request_id,
                    message,
                    ..
                } => {
                    assert_eq!(request_id, Some(r));
                    assert!(message.starts_with("NOT_FOUND: "), "{message}");
                }
                other => panic!("expected Error: {other:?}"),
            }
        }

        #[tokio::test]
        async fn a_passive_change_reaches_only_the_subscriber() {
            let rig = rig();
            let mut a = Conn::greeted(&rig, 1).await;
            let mut b = Conn::greeted(&rig, 2).await;
            a.subscribe(&[Claude]).await;
            a.events();

            rig.service.observe(&passive(40.0, FAR_RESET));

            let sheets = a.sheets();
            assert_eq!(sheets.len(), 1);
            assert_eq!(pct(&sheets[0].0), Some(40.0));
            assert!(b.events().is_empty());
        }

        /// On disconnect the entry is erased (dropped from the union) and the frame-outlet copy the outlet holds is released; a late replacement overlapping after disconnect does not revive it.
        #[tokio::test]
        async fn a_disconnect_removes_the_slot_and_a_late_subscription_does_not_revive_it() {
            let rig = rig();
            let mut a = Conn::greeted(&rig, 1).await;
            let b = Conn::greeted(&rig, 2).await;
            a.subscribe(&[Claude]).await;
            b.subscribe(&[Codex]).await;
            a.events();

            a.handler.on_disconnect(1);
            assert_eq!(fakes::union(&rig.service), keys(&[Codex]));
            assert_eq!(
                Arc::strong_count(&a.frames),
                1,
                "the frame-outlet copy held by the two rosters is released inside cleanup"
            );

            a.subscribe(&[Claude]).await;
            assert_eq!(fakes::union(&rig.service), keys(&[Codex]));
            rig.service.observe(&passive(40.0, FAR_RESET));
            assert!(a.events().is_empty());
        }

        /// One connection's replacement takes effect before `on_text` returns, so it is arrival-ordered — the last one wins.
        #[tokio::test]
        async fn replacements_on_one_connection_apply_in_arrival_order() {
            let rig = rig();
            let mut a = Conn::greeted(&rig, 1).await;

            a.subscribe(&[Claude, Codex]).await;
            assert_eq!(fakes::union(&rig.service), keys(&[Claude, Codex]));
            a.subscribe(&[]).await;
            assert!(fakes::union(&rig.service).is_empty());
            a.subscribe(&[Codex]).await;
            assert_eq!(fakes::union(&rig.service), keys(&[Codex]));

            let sheets = a.sheets();
            assert_eq!(
                sheets.len(),
                1,
                "only the first replacement carrying a vendor with an entry gives one sheet: {sheets:?}"
            );
            assert_eq!(sheets[0].1, [Claude, Codex]);
        }

        /// The shell resends the same set without suppression — that does not create a feedback loop.
        #[tokio::test]
        async fn a_same_set_replacement_sends_nothing() {
            let rig = rig();
            let mut a = Conn::greeted(&rig, 1).await;
            let mut b = Conn::greeted(&rig, 2).await;
            a.subscribe(&[Claude]).await;
            rig.service.observe(&passive(40.0, FAR_RESET));
            assert_eq!(a.sheets().len(), 2);

            a.subscribe(&[Claude]).await;
            a.subscribe(&[Claude]).await;
            assert!(a.events().is_empty());
            assert!(b.events().is_empty());
        }

        /// Latch exception — a window whose reset has passed at replacement time goes out as exactly one sheet carrying the pre-replacement set; repeating gives 0.
        #[tokio::test]
        async fn a_latch_due_at_replacement_goes_out_once_with_the_set_before_it() {
            let rig = rig();
            let mut a = Conn::greeted(&rig, 1).await;
            a.subscribe(&[Claude, Codex]).await;
            rig.service.observe(&passive(40.0, T0 + 60));
            assert_eq!(a.sheets().len(), 2);
            rig.clock.set_wall(T0 + 120);

            a.subscribe(&[Claude]).await;
            let sheets = a.sheets();
            let [(latched, subscribed)] = sheets.as_slice() else {
                panic!("expected one latch sheet: {sheets:?}");
            };
            assert!(latched.five_hour.as_ref().expect("window").expired);
            assert_eq!(subscribed, &[Claude, Codex], "pre-replacement set");

            a.subscribe(&[Claude]).await;
            a.subscribe(&[Claude]).await;
            assert!(a.events().is_empty());
        }
    }
}

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::types::{AgentId, ReplayKind, SinkId, SubscribeReply};
use engram_dashboard_protocol::AgentEvent;

use super::replies::send_error;
use super::session::ConnectionSession;
use super::wire::{kind_to_action, pty_facts_to_wire, pty_sizes_to_wire};
use super::{ConnectionCore, DispatchFlow, Outbound, OutboundSink};

impl ConnectionCore {
    pub(super) fn handle_unsubscribe(&self, agent_id: AgentId, session: &ConnectionSession) {
        let sink_id = session
            .subs
            .lock()
            .expect("subs poisoned")
            .remove(&agent_id);
        if let Some(sid) = sink_id {
            let _ = self.manager.unsubscribe(agent_id, sid);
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
    pub(super) fn handle_subscribe(
        &self,
        agent_id: AgentId,
        requested_epoch: Option<u32>,
        after_seq: Option<u64>,
        subs: &Arc<Mutex<HashMap<AgentId, SinkId>>>,
        sink: &dyn OutboundSink,
    ) -> DispatchFlow {
        let manager = &self.manager;

        let (out_sink, replay_dropped) = sink.make_output_sink();

        // The incarnation marker of the Ack and `ReplayComplete`, and the resume marker and terminal facts of the Ack, come only from the
        //   `subscribe_from` response: a separate lookup lets the incarnation change before the replay, so they would name a different one.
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
                pty: reply.pty.map(pty_facts_to_wire),
                pty_sizes: pty_sizes_to_wire(&outcome.pty_sizes),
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

/// Emits the `Subscribe` refusal notice ([`AgentEvent::SubscribeFailed`]) — only caller: the `Err` branch of `subscribe_from` in
/// [`ConnectionCore::handle_subscribe`].
/// ★Do not add a pre-lookup refusal asking separately whether the agent exists★: the incarnation marker would come from a different
/// lookup than the replay (ADR-0226). ★Do not swallow an enqueue failure★: this frame is the only signal releasing the client's
/// single-flight slot; if saturation blocks it, that agent's Subscribe never goes out again until the adapter cuts the connection (R6).
pub(super) fn refuse_subscribe(sink: &dyn OutboundSink, agent_id: AgentId, reason: String) {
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

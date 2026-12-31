use engram_dashboard_agent::types::{AgentId, CancelError, PtyError};
use engram_dashboard_command::CommandError;
use engram_dashboard_protocol::{AgentEvent, RequestId};
use tokio::task::JoinHandle;

use super::fanout::broadcast_lease_changed;
use super::multiview::LeasePass;
use super::replies::{reply, send_error};
use super::session::{may_start, ConnectionSession};
use super::stream_owner::StreamOwners;
use super::wire::queued_listing_to_wire;
use super::{ConnectionCore, Outbound, OutboundSink, INPUT_LOCKED_REFUSAL};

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

impl ConnectionCore {
    /// What stands before the manager for a frame that touches an agent's or a terminal's input. ★The lease first, the mark last★: the lease waits for a lock,
    /// and a phone can be cut meanwhile.
    // ADR-0552
    fn may_input(&self, agent_id: AgentId, session: &ConnectionSession) -> Result<(), String> {
        match self.multiview.check_input(agent_id, session.conn_id) {
            LeasePass::Allow => may_start(&session.origin).map_err(|e| e.to_string()),
            LeasePass::Denied => Err(INPUT_LOCKED_REFUSAL.to_string()),
        }
    }

    pub(super) fn handle_interrupt(
        &self,
        agent_id: AgentId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let result = self
            .may_input(agent_id, session)
            .and_then(|()| self.manager.interrupt(agent_id).map_err(|e| e.to_string()));
        reply(sink, request_id, result);
    }

    pub(super) fn handle_write_stdin(
        &self,
        agent_id: AgentId,
        data: Vec<u8>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        // ADR-0231: input typed by a viewer = human input — mid-turn the only entrance that can reach the pending list.
        let result = self.may_input(agent_id, session).and_then(|()| {
            let owner = self.owners.of(agent_id);
            owner.write_stdin(&data).map_err(|e| e.to_string())
        });
        reply(sink, request_id, result);
    }

    pub(super) async fn handle_resize(
        &self,
        agent_id: AgentId,
        cols: u16,
        rows: u16,
        viewport_id: Option<String>,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let resizing = match viewport_id {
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
                self.multiview.set_viewport(agent_id, v, cols, rows);
                self.resize_to_the_viewers(agent_id)
            }
            // No viewport_id (v1 frontend) = bypass negotiation, resize directly to that size.
            None => {
                self.resize_off_the_worker(move |owners| owners.of(agent_id).resize(cols, rows))
            }
        };
        let resized = resizing
            .await
            .map_err(|e| format!("resize task failed: {e}"))
            .and_then(|resized| resized.map_err(|e| format!("resize failed: {e}")));
        if let Err(message) = resized {
            send_error(sink, None, message);
        }
    }

    /// Takes a gone connection's viewports out and resizes each agent to the smallest of the viewers left (as tmux growing back after a
    ///   detach). Returns before the resizes have run — the disconnect cleanup is sync.
    // ADR-0562
    pub(crate) fn drop_viewports(&self, owned: &[(AgentId, String)]) {
        for agent_id in self.multiview.remove_conn_viewports(owned) {
            // Detached; the only failure is an agent that has ended meanwhile.
            drop(self.resize_to_the_viewers(agent_id));
        }
    }

    /// Resizes to the smallest of the viewers. An agent or a terminal with no viewer left keeps its last size.
    fn resize_to_the_viewers(&self, agent_id: AgentId) -> JoinHandle<Result<(), PtyError>> {
        let multiview = self.multiview.clone();
        self.resize_off_the_worker(move |owners| {
            multiview
                .apply_agreed_size(agent_id, |cols, rows| {
                    owners.of(agent_id).resize(cols, rows)
                })
                .unwrap_or(Ok(false))
        })
    }

    /// ★The daemon resizes an agent or a terminal only through here, never on an async worker★ — on Windows the resize of a paused terminal can wait
    ///   until the pause ends (`PtyTransport::resize`), and a blocked worker can starve the very writer whose progress ends it (the
    ///   LIFO slot, as in `handle_kill`). A stop ends the pause too, so the wait never outlasts the agent. A resize elsewhere would also
    ///   leave a phone drawing the old size. `resize` answers whether the size changed.
    // ADR-0562, ADR-0555
    fn resize_off_the_worker(
        &self,
        resize: impl FnOnce(&StreamOwners) -> Result<bool, PtyError> + Send + 'static,
    ) -> JoinHandle<Result<(), PtyError>> {
        let owners = self.owners.clone();
        let size_notice = self.size_notice.clone();
        tokio::task::spawn_blocking(move || {
            if resize(&owners)? {
                size_notice.size_changed();
            }
            Ok(())
        })
    }

    pub(super) fn handle_acquire_input(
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

    pub(super) fn handle_release_input(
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

    // Both branches call the same manager verbs as the bus `agent.listQueuedInputs` · `agent.cancelQueuedInput`; a failure puts the
    //   error code at the head of the `Error` wording (`CODE: wording`). A list lookup is a read, so it skips the input lease.
    // ADR-0231
    pub(super) fn handle_list_queued_inputs(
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
    pub(super) fn handle_cancel_queued_input(
        &self,
        agent_id: AgentId,
        input_id: String,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        if let Err(refusal) = self.may_input(agent_id, session) {
            send_error(sink, Some(request_id), refusal);
            return;
        }
        match self.manager.cancel_queued_input(agent_id, &input_id) {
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
        }
    }
}

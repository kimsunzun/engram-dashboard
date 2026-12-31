use engram_dashboard_agent::terminal::{Answer, Asker, Place, TerminalId, TerminalRefused};
use engram_dashboard_protocol::{AgentEvent, RequestId, ShellKind};

use super::replies::error_event;
use super::session::{may_start, ConnectionSession};
use super::wire::{shell_kind_from_wire, terminal_list_event, terminal_row_to_wire};
use super::{ConnectionCore, Outbound, OutboundSink};
use crate::conn_port::ConnOrigin;

/// The app of this PC counts as showing a terminal until it says otherwise, a phone only while it is connected.
fn asker(session: &ConnectionSession) -> Asker {
    match session.origin {
        ConnOrigin::App => Asker::App,
        ConnOrigin::Phone(_) => Asker::Other,
    }
}

fn opened(request_id: RequestId, answer: Answer) -> AgentEvent {
    AgentEvent::TerminalOpened {
        request_id,
        rev: answer.rev,
        terminal: terminal_row_to_wire(answer.row),
    }
}

impl ConnectionCore {
    pub(super) fn handle_open_terminal(
        &self,
        id: TerminalId,
        shell: ShellKind,
        cwd: Option<String>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        self.in_its_turn(id, request_id, session, sink, move |place| {
            let answer = place.open(shell_kind_from_wire(shell), cwd.as_deref())?;
            Ok(opened(request_id, answer))
        });
    }

    pub(super) fn handle_start_terminal(
        &self,
        id: TerminalId,
        after_epoch: Option<u32>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        self.in_its_turn(id, request_id, session, sink, move |place| {
            Ok(opened(request_id, place.start(after_epoch)?))
        });
    }

    pub(super) fn handle_close_terminal(
        &self,
        id: TerminalId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let (views, sender, asker) = (self.phone_views.clone(), session.conn_id, asker(session));
        self.in_its_turn(id, request_id, session, sink, move |place| {
            // Ended, runs on for somebody else, or was not there: the sender's word is taken either way.
            place.close(asker, || views.shown_beside(sender, id.0))?;
            Ok(AgentEvent::Ack { request_id })
        });
    }

    /// Runs `call` when the calls for this terminal that arrived before it are through, and answers then.
    ///
    /// ★The place is taken here, still in the connection's arrival-order lane, and the call runs off it★: a start or an end takes seconds, and
    ///   the lane must go on. The phone's mark is read when the turn has come, not before the wait.
    // ADR-0603
    // ADR-0552
    fn in_its_turn(
        &self,
        id: TerminalId,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
        call: impl FnOnce(Place) -> Result<AgentEvent, TerminalRefused> + Send + 'static,
    ) {
        let place = self.owners.terminals.place(id);
        let origin = session.origin.clone();
        let sink = sink.for_later();
        tokio::task::spawn_blocking(move || {
            place.wait();
            let answer = may_start(&origin)
                .map_err(|e| e.to_string())
                .and_then(|()| call(place).map_err(|e| e.to_string()));
            answer_with(sink.as_ref(), request_id, answer);
        });
    }

    /// Off the lane: it reads the processes of the PC. It takes no place in the line — it changes nothing, and what starts after the answer is
    ///   not in it anyway.
    pub(super) fn handle_terminals_busy(
        &self,
        ids: Vec<TerminalId>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let terminals = self.owners.terminals.clone();
        let (views, sender, asker) = (self.phone_views.clone(), session.conn_id, asker(session));
        let origin = session.origin.clone();
        let sink = sink.for_later();
        tokio::task::spawn_blocking(move || {
            let answer = may_start(&origin).map_err(|e| e.to_string()).map(|()| {
                let busy = terminals.busy(&ids, asker, |id| views.shown_beside(sender, id.0));
                AgentEvent::TerminalsBusy {
                    request_id,
                    ids: busy.into_iter().map(|id| id.0).collect(),
                }
            });
            answer_with(sink.as_ref(), request_id, answer);
        });
    }

    pub(super) fn handle_list_terminals(&self, sink: &dyn OutboundSink) {
        let list = self.owners.terminals.list();
        let _ = sink.enqueue(Outbound::event(terminal_list_event(&list)));
    }
}

/// The connection can be gone by now; the answer is then refused by its outlet.
fn answer_with(sink: &dyn OutboundSink, request_id: RequestId, answer: Result<AgentEvent, String>) {
    let event = answer.unwrap_or_else(|message| error_event(Some(request_id), message));
    let _ = sink.enqueue(Outbound::event(event));
}

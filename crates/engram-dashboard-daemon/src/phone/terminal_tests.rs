//! Plain terminals over the connections, the PC app's and a phone's, with programs the test plays itself: what a frame does, in which order,
//!   and who may. The entries' own rules are the agent crate's tests; a real shell runs in `tests/ws_e2e.rs`.
// ADR-0603

use std::sync::atomic::Ordering;
use std::sync::Arc;

use engram_dashboard_agent::profile::{AgentLaunch, AgentProfile};
use engram_dashboard_command::ErrorCode;
use engram_dashboard_protocol::{
    AgentCommand, AgentEvent, RequestId, ShellKind, TerminalId, TerminalInfo, TerminalState,
};
use engram_dashboard_transport::testing::settle;
use serde_json::json;

use super::admission::PhoneCut;
use super::size_notice::GATHER;
use super::tests::{
    command, output_and_events, phone_id, resize, rid, rig, rig_with, Conn, MemStore, Rig,
    HANG_GUARD, PC, PHONE,
};
use crate::conn_port::{ConnFlow, ConnOrigin, Saturated};
use crate::connection_core::tests::queued_seam;
use crate::link::peer::id::PeerId;

fn new_id() -> TerminalId {
    TerminalId::new_v4()
}

fn open(id: TerminalId, request_id: RequestId) -> AgentCommand {
    AgentCommand::OpenTerminal {
        id,
        shell: ShellKind::Cmd,
        cwd: Some("C:/work".into()),
        start: true,
        request_id,
    }
}

fn start(id: TerminalId, after_epoch: Option<u32>, request_id: RequestId) -> AgentCommand {
    AgentCommand::StartTerminal {
        id,
        after_epoch,
        request_id,
    }
}

fn close(id: TerminalId, request_id: RequestId) -> AgentCommand {
    AgentCommand::CloseTerminal { id, request_id }
}

fn subscribe(id: TerminalId) -> AgentCommand {
    AgentCommand::Subscribe {
        agent_id: id,
        epoch: None,
        after_seq: None,
    }
}

fn typed(id: TerminalId, text: &str, request_id: RequestId) -> AgentCommand {
    AgentCommand::WriteStdin {
        agent_id: id,
        data: text.into(),
        request_id,
    }
}

fn epoch_of(row: &TerminalInfo) -> u32 {
    match row.state {
        TerminalState::Running { epoch } | TerminalState::Ended { epoch, .. } => epoch,
        _ => panic!("no run: {row:?}"),
    }
}

impl Conn {
    /// Opens a terminal and waits for its row.
    async fn opens(&mut self, id: TerminalId) -> (u64, TerminalInfo) {
        let request_id = rid();
        self.send(&open(id, request_id)).await;
        self.next_opened(request_id).await
    }

    async fn next_opened(&mut self, asked: RequestId) -> (u64, TerminalInfo) {
        match self.next().await {
            AgentEvent::TerminalOpened {
                request_id,
                rev,
                terminal,
            } if request_id == asked => (rev, terminal),
            other => panic!("expected the terminal's row: {other:?}"),
        }
    }

    async fn next_ack(&mut self, asked: RequestId) {
        let answer = self.next().await;
        assert!(
            matches!(answer, AgentEvent::Ack { request_id } if request_id == asked),
            "{answer:?}"
        );
    }

    async fn next_error(&mut self, asked: RequestId) -> String {
        match self.next().await {
            AgentEvent::Error {
                request_id: Some(request_id),
                message,
                ..
            } if request_id == asked => message,
            other => panic!("expected an error: {other:?}"),
        }
    }

    async fn closes(&mut self, id: TerminalId) {
        let request_id = rid();
        self.send(&close(id, request_id)).await;
        self.next_ack(request_id).await;
    }

    async fn busy_of(&mut self, ids: &[TerminalId]) -> Vec<TerminalId> {
        let asked = rid();
        self.send(&AgentCommand::TerminalsBusy {
            ids: ids.to_vec(),
            request_id: asked,
        })
        .await;
        match self.next().await {
            AgentEvent::TerminalsBusy { request_id, ids } if request_id == asked => ids,
            other => panic!("expected the busy ones: {other:?}"),
        }
    }
}

impl Rig {
    fn is_listed(&self, id: TerminalId) -> bool {
        let list = self.terminals.list().terminals;
        list.iter().any(|row| row.id.0 == id)
    }

    /// The lists that went out to every connection.
    fn told(&self) -> Vec<(u64, Vec<TerminalInfo>)> {
        let texts = self.fanout.texts();
        let events = texts.iter().map(|text| serde_json::from_str(text).unwrap());
        events
            .filter_map(|event| match event {
                AgentEvent::TerminalListUpdated { rev, terminals } => Some((rev, terminals)),
                _ => None,
            })
            .collect()
    }
}

#[tokio::test]
async fn an_open_is_answered_with_the_row_and_the_revision_of_the_list_that_went_out() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let id = new_id();

    let (rev, row) = pc.opens(id).await;

    assert_eq!((row.id, row.shell), (id, ShellKind::Cmd));
    assert_eq!((row.cwd.as_str(), row.cols, row.rows), ("C:/work", 80, 24));
    assert!(matches!(row.state, TerminalState::Running { .. }));
    assert_eq!(rig.told(), [(rev, vec![row.clone()])]);

    assert_eq!(pc.opens(id).await, (rev, row.clone()), "a known id");
    assert_eq!(rig.shells.count(), 1, "nothing was opened a second time");

    // A connection that comes later starts from it, and `ListTerminals` answers the same to whoever asks.
    pc.send(&AgentCommand::ListTerminals {}).await;
    let mut later = rig.connect(3, ConnOrigin::App).await;
    later.send(&AgentCommand::ListTerminals {}).await;
    for conn in [&mut pc, &mut later] {
        match conn.queued().as_slice() {
            [AgentEvent::TerminalListUpdated {
                rev: now,
                terminals,
            }] => assert_eq!((*now, terminals.as_slice()), (rev, &[row.clone()][..])),
            other => panic!("one list: {other:?}"),
        }
    }
}

/// What a slot sends, back to back on one connection: an open without a start, its size, the start. The shell gets that size from the first moment.
#[tokio::test]
async fn a_terminal_opened_unstarted_starts_at_the_size_that_was_sent_before_the_start() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let (id, opening, starting) = (new_id(), rid(), rid());
    let mut unstarted = open(id, opening);
    if let AgentCommand::OpenTerminal { start, .. } = &mut unstarted {
        *start = false;
    }

    pc.send(&unstarted).await;
    let (_, row) = pc.next_opened(opening).await;
    assert_eq!(row.state, TerminalState::Stored);
    assert!(rig.is_listed(id));
    assert_eq!(rig.shells.count(), 0);

    pc.send(&resize(id, 40, 25, None)).await;
    pc.send(&start(id, None, starting)).await;
    let (_, row) = pc.next_opened(starting).await;
    assert!(matches!(row.state, TerminalState::Running { .. }));
    assert_eq!((row.cols, row.rows), (40, 25));
    assert_eq!(rig.shells.start_sizes(), [(40, 25)]);
}

#[tokio::test]
async fn output_input_and_snapshot_of_a_terminal_go_by_the_stream_messages() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let id = new_id();
    let (_, row) = pc.opens(id).await;
    rig.shells.shell(0).prints("C:\\>");

    pc.send(&subscribe(id)).await;
    let (replay, events) = output_and_events(&mut pc);
    assert_eq!(replay, 1);
    match events.as_slice() {
        [AgentEvent::SubscribeAck {
            agent_id,
            current_epoch,
            continues_conversation: false,
            pty: Some(pty),
            ..
        }, AgentEvent::ReplayComplete { .. }] => {
            assert_eq!((*agent_id, *current_epoch), (id, epoch_of(&row)));
            assert_eq!((pty.cols, pty.rows), (80, 24));
        }
        other => panic!("{other:?}"),
    }

    let request_id = rid();
    pc.send(&typed(id, "dir\r", request_id)).await;
    pc.next_ack(request_id).await;
    assert_eq!(rig.shells.shell(0).typed(), "dir\r");
    rig.shells.shell(0).prints("dir");
    assert_eq!(output_and_events(&mut pc).0, 1, "live");

    pc.send(&AgentCommand::GetSnapshot {
        agent_id: id,
        request_id,
    })
    .await;
    match pc.next().await {
        AgentEvent::Snapshot { chunks, .. } => assert_eq!(chunks.len(), 2),
        other => panic!("{other:?}"),
    }

    pc.send(&AgentCommand::Unsubscribe { agent_id: id }).await;
    rig.shells.shell(0).prints("more");
    assert_eq!(output_and_events(&mut pc).0, 0, "nobody watches");
    assert!(rig.manager.list_agents().is_empty(), "it is no agent");
}

/// The input lease stands before a terminal as before an agent.
#[tokio::test]
async fn a_lease_held_elsewhere_refuses_what_is_typed_into_a_terminal() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut other = rig.connect(3, ConnOrigin::App).await;
    let id = new_id();
    pc.opens(id).await;
    let request_id = rid();
    let acquire = AgentCommand::AcquireInput {
        agent_id: id,
        request_id,
    };
    other.send(&acquire).await;
    other.next_ack(request_id).await;

    pc.send(&typed(id, "x", request_id)).await;
    assert!(pc.next_error(request_id).await.contains("input locked"));
    assert_eq!(rig.shells.shell(0).typed(), "");
}

/// While a terminal's shell starts, the connection's other commands go on; what was sent for the same terminal after it, on whichever connection,
///   waits for its turn.
#[tokio::test]
async fn the_calls_for_one_terminal_run_in_the_order_they_arrived_and_hold_up_nothing_else() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut other = rig.connect(3, ConnOrigin::App).await;
    let (id, second) = (new_id(), new_id());
    let (began, let_on) = rig.shells.hold_the_next();
    let (opening, starting, closing) = (rid(), rid(), rid());

    pc.send(&open(id, opening)).await;
    pc.send(&start(id, None, starting)).await;
    began.recv_timeout(HANG_GUARD).expect("the start began");
    other.send(&close(id, closing)).await;
    let list = rid();
    pc.send(&AgentCommand::ListAgents { request_id: list })
        .await;
    assert!(matches!(
        pc.next().await,
        AgentEvent::AgentList { request_id, .. } if request_id == list
    ));
    // Another terminal does not wait for it either.
    let (_, row) = pc.opens(second).await;
    assert_eq!(row.id, second);
    assert!(other.queued().is_empty(), "the close waits for the open");

    let_on.send(()).unwrap();
    let (_, opened) = pc.next_opened(opening).await;
    let (_, started) = pc.next_opened(starting).await;
    assert_eq!(epoch_of(&opened), epoch_of(&started), "it runs already");
    other.next_ack(closing).await;
    assert!(!rig.is_listed(id) && rig.is_listed(second));
    assert_eq!(rig.shells.count(), 2);
}

#[tokio::test]
async fn the_app_alone_ends_a_terminal_and_an_id_that_is_gone_is_closed_already() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let id = new_id();
    let (opened, _) = pc.opens(id).await;

    pc.closes(id).await;

    assert!(!rig.is_listed(id));
    assert!(rig.shells.shell(0).is_over());
    let last = rig.told().pop().unwrap();
    assert!(last.0 > opened && last.1.is_empty(), "{last:?}");
    assert!(rig.shells.kept().is_empty());
    pc.closes(id).await;
    pc.closes(new_id()).await;
}

/// The PC closes its slot while a phone shows the terminal: it runs on, and ends with the phone's own close.
#[tokio::test]
async fn a_terminal_a_phone_shows_runs_on_until_the_phone_closes_it() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;
    let id = new_id();
    pc.opens(id).await;
    phone.send(&subscribe(id)).await;
    let (_, events) = output_and_events(&mut phone);
    assert_eq!(events.len(), 2, "{events:?}");

    pc.closes(id).await;
    assert!(rig.is_listed(id) && !rig.shells.shell(0).is_over());

    // Its own subscription does not hold it.
    phone.closes(id).await;
    assert!(!rig.is_listed(id) && rig.shells.shell(0).is_over());
}

/// The same phone on two connections: its old one is not cleaned up yet, and is no second viewer.
#[tokio::test]
async fn a_phone_that_dialled_anew_is_not_another_phone() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut old = rig.phone().await;
    let admission = rig.book.admit(phone_id());
    let mut new = rig.connect(4, ConnOrigin::Phone(admission)).await;
    let id = new_id();
    pc.opens(id).await;
    for conn in [&mut old, &mut new] {
        conn.send(&subscribe(id)).await;
        let _ = output_and_events(conn);
    }
    rig.shells.busy.store(true, Ordering::SeqCst);
    pc.closes(id).await;
    assert!(rig.is_listed(id), "the phone shows it");

    assert_eq!(new.busy_of(&[id]).await, [id]);
    new.closes(id).await;
    assert!(!rig.is_listed(id));
}

/// Both close, and the unsubscribe of neither is here yet: the second word ends it. One that shows it again counts again.
#[tokio::test]
async fn a_phone_that_closed_a_terminal_does_not_keep_it_for_the_next_one() {
    for shows_it_again in [false, true] {
        let rig = rig();
        let mut pc = rig.pc().await;
        let mut one = rig.phone().await;
        let admission = rig.book.admit(PeerId::from_bytes([8; 32]));
        let mut other = rig.connect(4, ConnOrigin::Phone(admission)).await;
        let id = new_id();
        pc.opens(id).await;
        for conn in [&mut one, &mut other] {
            conn.send(&subscribe(id)).await;
            let _ = output_and_events(conn);
        }
        rig.shells.busy.store(true, Ordering::SeqCst);
        pc.closes(id).await;
        one.closes(id).await;
        assert!(rig.is_listed(id), "the other one shows it");
        if shows_it_again {
            one.send(&subscribe(id)).await;
            let _ = output_and_events(&mut one);
        }

        let ends = other.busy_of(&[id]).await;
        other.closes(id).await;
        assert_eq!(ends.is_empty(), shows_it_again);
        assert_eq!(rig.is_listed(id), shows_it_again);
    }
}

/// An id is an agent's or a terminal's, and the agent keeps what it has.
#[tokio::test]
async fn an_open_under_the_id_of_an_agent_is_refused() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let asleep = AgentProfile::new(
        "asleep".into(),
        AgentLaunch::program("nothing-runs-this", Vec::new()),
        "C:/work".into(),
        Vec::new(),
        false,
    );
    let asleep = rig.manager.try_create_agent(asleep).expect("registered").id;
    let live = queued_seam::insert(&rig.manager, 1, Vec::new(), &[]);
    for id in [asleep, live] {
        let asked = rid();
        pc.send(&open(id, asked)).await;
        let refused = pc.next_error(asked).await;
        assert!(refused.contains("belongs to an agent"), "{refused}");
        assert!(!rig.is_listed(id));
    }
    assert_eq!(rig.shells.count(), 0);
}

/// The app counts until it says otherwise — a phone's close ends nothing, also when the app is not connected.
#[tokio::test]
async fn a_phones_close_ends_nothing_while_the_app_shows_the_terminal() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;
    let id = new_id();
    pc.opens(id).await;
    pc.handler.on_disconnect(PC);

    phone.closes(id).await;

    assert!(rig.is_listed(id) && !rig.shells.shell(0).is_over());
}

/// Only a connected phone counts: one that hung up, or whose rights were taken away, does not keep a terminal the PC closes.
#[tokio::test]
async fn a_phone_that_is_gone_or_cut_keeps_no_terminal() {
    for cut in [false, true] {
        let rig = rig();
        let mut pc = rig.pc().await;
        let phone = rig.phone().await;
        let id = new_id();
        pc.opens(id).await;
        phone.send(&subscribe(id)).await;
        if cut {
            rig.book.cut(&phone_id(), PhoneCut::NotAdded);
        } else {
            phone.handler.on_disconnect(PHONE);
        }

        pc.closes(id).await;

        assert!(!rig.is_listed(id), "cut: {cut}");
    }
}

/// The app closes its slot, a phone keeps the terminal, and a slot of the app shows it again: the phone's close does not end it now.
#[tokio::test]
async fn a_terminal_the_app_shows_again_is_not_ended_by_a_phone() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;
    let id = new_id();
    let (_, row) = pc.opens(id).await;
    phone.send(&subscribe(id)).await;
    let _ = output_and_events(&mut phone);
    pc.closes(id).await;

    let show = |id, request_id| AgentCommand::ShowTerminal { id, request_id };
    let asked = rid();
    phone.send(&show(id, asked)).await;
    let refused = phone.next_error(asked).await;
    assert!(refused.starts_with("UNSUPPORTED"), "{refused}");
    pc.send(&show(id, asked)).await;
    assert_eq!(pc.next_opened(asked).await.1, row);
    phone.closes(id).await;
    assert!(rig.is_listed(id));

    pc.closes(id).await;
    pc.send(&show(id, asked)).await;
    assert!(pc.next_error(asked).await.contains("not found"));
    assert!(!rig.is_listed(id) && rig.shells.count() == 1);
}

#[tokio::test]
async fn a_phone_may_start_close_and_list_but_not_open() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;
    let id = new_id();
    let asked = rid();
    phone.send(&open(id, asked)).await;
    let refused = phone.next_error(asked).await;
    assert!(refused.starts_with("UNSUPPORTED"), "{refused}");
    assert!(!rig.is_listed(id) && rig.shells.count() == 0);

    let (_, row) = pc.opens(id).await;
    rig.shells.shell(0).exits(3);
    wait_for_end(&rig, id).await;
    let asked = rid();
    phone.send(&start(id, Some(epoch_of(&row)), asked)).await;
    let (_, again) = phone.next_opened(asked).await;
    assert!(matches!(again.state, TerminalState::Running { epoch } if epoch != epoch_of(&row)));
    // Enter on the PC, for the same end: it runs already.
    let asked = rid();
    pc.send(&start(id, Some(epoch_of(&row)), asked)).await;
    assert_eq!(pc.next_opened(asked).await.1, again);
    assert_eq!(rig.shells.count(), 2);

    phone.send(&AgentCommand::ListTerminals {}).await;
    match phone.next().await {
        AgentEvent::TerminalListUpdated { terminals, .. } => assert_eq!(terminals, [again]),
        other => panic!("{other:?}"),
    }
}

/// Waits until the reaper has taken the end in.
async fn wait_for_end(rig: &Rig, id: TerminalId) {
    use engram_dashboard_agent::terminal::TerminalState as State;
    let runs = || {
        let list = rig.terminals.list().terminals;
        let row = list.into_iter().find(|row| row.id.0 == id);
        row.is_some_and(|row| matches!(row.state, State::Running { .. }))
    };
    tokio::time::timeout(HANG_GUARD, async {
        while runs() {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("its end never reached the list");
}

/// The phone is cut while its call is blocked behind another one: the call does nothing. The frame, and the command.
#[tokio::test]
async fn a_call_that_waits_for_its_turn_does_not_run_after_the_phone_was_cut() {
    for (cut, by_command) in [(false, false), (true, false), (false, true), (true, true)] {
        let rig = rig();
        let mut pc = rig.pc().await;
        let mut phone = rig.phone().await;
        let id = new_id();
        // The PC does not show it any more, so the phone's close would end it.
        pc.opens(id).await;
        phone.send(&subscribe(id)).await;
        pc.closes(id).await;
        let _ = output_and_events(&mut phone);
        let held = engram_dashboard_agent::terminal::TerminalId(id);
        let before = rig.terminals.place(held);
        let asked = rid();
        let call = if by_command {
            command("terminal.close", json!({ "terminal": id }))
        } else {
            close(id, asked)
        };
        phone.send(&call).await;
        tokio::time::timeout(HANG_GUARD, async {
            while !rig.terminals.somebody_waits(held) {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("it never came to its wait");
        if cut {
            rig.book.cut(&phone_id(), PhoneCut::NotAdded);
        }
        drop(before);
        if by_command {
            let outcome = phone.next_reply().await.outcome;
            let refused = outcome.err().map(|e| e.to_string());
            assert_eq!(refused.is_some_and(|e| e.contains("taken away")), cut);
        } else if cut {
            let answer = phone.next_error(asked).await;
            assert!(answer.contains("taken away"), "{answer}");
        } else {
            phone.next_ack(asked).await;
        }
        assert_eq!(rig.is_listed(id), cut);
    }
}

#[tokio::test]
async fn busy_names_what_the_sender_would_end_and_nothing_a_phone_still_shows() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;
    let (alone, shared) = (new_id(), new_id());
    pc.opens(alone).await;
    pc.opens(shared).await;
    phone.send(&subscribe(shared)).await;
    let _ = output_and_events(&mut phone);
    assert!(
        pc.busy_of(&[alone, shared]).await.is_empty(),
        "nothing runs"
    );

    rig.shells.busy.store(true, Ordering::SeqCst);
    assert_eq!(pc.busy_of(&[alone, shared, new_id()]).await, [alone]);
    let of_the_phone = phone.busy_of(&[alone, shared]).await;
    assert!(of_the_phone.is_empty(), "the app shows both");
}

/// The size is told to phones, with the agent list, and to nobody else.
#[tokio::test]
async fn a_size_change_of_a_terminal_reaches_the_phones_in_the_terminal_list() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;
    let id = new_id();
    let (rev, _) = pc.opens(id).await;
    let told = rig.told().len();

    pc.send(&resize(id, 80, 24, None)).await;
    assert_eq!(rig.clock.sleepers(), 0, "the size it already has");
    pc.send(&resize(id, 120, 40, Some("wide"))).await;
    phone.send(&resize(id, 10, 10, None)).await;
    assert!(rig.clock.sleeper_due_in(GATHER));
    rig.clock.advance(GATHER);

    let agents = phone.next().await;
    assert!(
        matches!(agents, AgentEvent::AgentListUpdated { .. }),
        "{agents:?}"
    );
    match phone.next().await {
        AgentEvent::TerminalListUpdated {
            rev: now,
            terminals,
        } => {
            assert!(now > rev, "a phone takes it for a newer one");
            assert_eq!((terminals[0].cols, terminals[0].rows), (120, 40));
        }
        other => panic!("{other:?}"),
    }
    settle().await;
    assert!(pc.queued().is_empty() && rig.told().len() == told);
}

/// A connection's lane is full: the close is refused with its number, the terminal runs on, and the same close passes later.
#[tokio::test]
async fn a_close_that_a_full_lane_refuses_is_not_lost() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let id = new_id();
    pc.opens(id).await;
    let asked = rid();
    let text = serde_json::to_string(&close(id, asked)).unwrap();

    let refused = pc.handler.on_inbound_saturated(PC, &text, &pc.frames);
    assert_eq!(refused, Saturated::Refused);
    assert!(pc.next_error(asked).await.contains("not applied"));
    assert!(rig.is_listed(id));

    pc.closes(id).await;
    assert!(!rig.is_listed(id));
}

// ── the daemon stops and starts ──

fn stop(force: bool, request_id: RequestId) -> AgentCommand {
    AgentCommand::StopDaemon {
        force,
        kill_agents: true,
        request_id,
    }
}

#[tokio::test]
async fn a_running_terminal_counts_against_a_stop_without_force() {
    let rig = rig();
    let mut pc = rig.pc().await;
    pc.opens(new_id()).await;
    let asked = rid();
    assert_eq!(pc.send(&stop(false, asked)).await, ConnFlow::Continue);
    let refused = pc.next_error(asked).await;
    assert!(refused.contains("present (1)"), "{refused}");
    assert!(!*rig.stopping.borrow());

    rig.shells.shell(0).exits(3);
    wait_for_end(&rig, rig.terminals.list().terminals[0].id.0).await;
    assert_eq!(pc.send(&stop(false, asked)).await, ConnFlow::Close);
}

/// The shell is left between the answer to the stop and the end of the programs: the next daemon has the terminal still. Nothing here lets the
///   runtime run in between, so the ends have not begun.
#[tokio::test]
async fn an_exit_between_the_answer_to_a_stop_and_the_ends_empties_no_slot() {
    use engram_dashboard_agent::terminal::{ShellKind as Shell, TerminalId as Id, TerminalRefused};

    let rig = rig();
    let mut pc = rig.pc().await;
    let id = new_id();
    pc.opens(id).await;
    let (told, kept) = (rig.told(), rig.shells.kept());

    pc.send(&stop(true, rid())).await;
    assert!(matches!(pc.queued().as_slice(), [AgentEvent::Ack { .. }]));
    assert!(!rig.shells.shell(0).is_over(), "the ends have not begun");
    let late = rig.terminals.place(Id(new_id())).open(Shell::Cmd, None);
    assert_eq!(late, Err(TerminalRefused::Stopping), "it knows already");
    rig.shells.shell(0).exits(0);

    let mut stopping = rig.stopping.clone();
    tokio::time::timeout(HANG_GUARD, stopping.wait_for(|stop| *stop))
        .await
        .expect("the stop goes on")
        .unwrap();
    assert!(rig.is_listed(id));
    assert_eq!((rig.told(), rig.shells.kept()), (told, kept));
}

/// Quit does not empty a slot: the programs end, and neither the list nor the file says so. The next daemon has the terminal, waiting to be
///   started, under the same id and with another run.
#[tokio::test]
async fn a_stop_ends_the_programs_and_the_next_daemon_has_the_terminals() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let id = new_id();
    let (_, first) = pc.opens(id).await;
    let (told, kept) = (rig.told(), rig.shells.kept());
    assert_eq!(kept.len(), 1);

    pc.send(&stop(true, rid())).await;
    let mut stopping = rig.stopping.clone();
    tokio::time::timeout(HANG_GUARD, stopping.wait_for(|stop| *stop))
        .await
        .expect("the stop goes on")
        .unwrap();
    assert!(rig.shells.shell(0).is_over());
    let mut late = rig.connect(3, ConnOrigin::App).await;
    for command in [
        open(new_id(), rid()),
        start(id, None, rid()),
        close(id, rid()),
    ] {
        late.send(&command).await;
        match late.next().await {
            AgentEvent::Error { message, .. } => assert!(message.contains("stopping"), "{message}"),
            other => panic!("{command:?}: {other:?}"),
        }
    }
    assert_eq!((rig.told(), rig.shells.kept()), (told, kept));
    assert_eq!(rig.shells.count(), 1);

    let next = rig_with(Arc::new(MemStore::default()), rig.shells.clone());
    let mut pc = next.pc().await;
    let mut phone = next.phone().await;
    phone.send(&subscribe(id)).await;
    match phone.next().await {
        AgentEvent::SubscribeFailed { agent_id, reason } => {
            assert_eq!(agent_id, id);
            assert!(reason.contains("not running"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    pc.send(&AgentCommand::ListTerminals {}).await;
    match pc.next().await {
        AgentEvent::TerminalListUpdated { terminals, .. } => {
            assert_eq!(terminals[0].id, id);
            assert_eq!(terminals[0].state, TerminalState::Stored);
        }
        other => panic!("{other:?}"),
    }
    let asked = rid();
    pc.send(&start(id, None, asked)).await;
    let (_, again) = pc.next_opened(asked).await;
    assert_ne!(epoch_of(&again), epoch_of(&first));
}

// ── the commands ──

#[tokio::test]
async fn the_commands_list_and_close_for_everybody_from_the_pc_and_from_a_phone() {
    let rig = rig();
    let mut pc = rig.pc().await;
    let mut phone = rig.phone().await;
    for from_the_phone in [false, true] {
        let id = new_id();
        pc.opens(id).await;
        phone.send(&subscribe(id)).await;
        let _ = output_and_events(&mut phone);
        let conn = if from_the_phone { &mut phone } else { &mut pc };

        conn.send(&command("terminal.list", json!({}))).await;
        let listed = conn.next_reply().await.outcome.unwrap();
        assert_eq!(listed["terminals"][0]["id"], id.to_string());
        assert_eq!(listed["terminals"][0]["state"], "Running");

        conn.send(&command("terminal.close", json!({ "terminal": id })))
            .await;
        let closed = conn.next_reply().await.outcome.unwrap();
        assert_eq!(closed, json!({ "terminal": id }));
        assert!(!rig.is_listed(id), "whoever shows it");

        conn.send(&command("terminal.close", json!({ "terminal": id })))
            .await;
        let gone = conn.next_reply().await.outcome.unwrap_err();
        assert_eq!(gone.code(), ErrorCode::NotFound, "{gone}");
    }
}

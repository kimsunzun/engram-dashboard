//! The stop with conditions over injected sessions: the turn table is fed as a link feeds it, the link is a double that says what the test wants.
//!   The states of a real link: `acp/tests.rs`; a pending launch and a real handshake: `manager/acp_launch/tests.rs`.
// ADR-0576

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::backend::InputEncoder;
use crate::manager::tests::{bare_manager, NoopStatus};
use crate::output_core::{OutputCore, TurnWiring};
use crate::transport::AgentTransport;
use crate::turn::{TurnEndKind, TurnSignal};
use crate::types::{
    AgentStatus, BackendCaps, InputEvent, ModelCaps, SessionCaps, TerminalReason,
    TerminationIntent, TransportCaps,
};

const EPOCH: u32 = 7;
const WHEN_WORKING_LEAVE: StopCondition = StopCondition {
    unless_working: true,
    epoch: None,
};

type Answer = Box<dyn Fn() -> bool + Send + Sync>;

/// A link whose answers are the test's and which counts its shutdowns.
struct Link {
    holds: Arc<AtomicBool>,
    handshake: Arc<Mutex<Answer>>,
    shutdowns: Arc<AtomicUsize>,
}

impl AgentTransport for Link {
    fn start(&self, _core: Arc<OutputCore>) {}
    fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
        Ok(())
    }
    fn in_handshake(&self) -> bool {
        self.handshake.lock().unwrap()()
    }
    fn holds_work(&self) -> bool {
        self.holds.load(Ordering::SeqCst)
    }
    fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {
        self.shutdowns.fetch_add(1, Ordering::SeqCst);
    }
    fn capabilities(&self) -> TransportCaps {
        crate::acp::link::transport_caps()
    }
}

/// One live agent of a manager.
struct Rig {
    manager: Arc<AgentManager>,
    id: AgentId,
    core: Arc<OutputCore>,
    session: Arc<AgentSession>,
    holds: Arc<AtomicBool>,
    handshake: Arc<Mutex<Answer>>,
    shutdowns: Arc<AtomicUsize>,
}

fn rig() -> Rig {
    let manager = Arc::new(bare_manager());
    let id = AgentId::new_v4();
    manager.turns.register(id, EPOCH);
    let core = Arc::new(OutputCore::new(
        id,
        EPOCH,
        Arc::new(NoopStatus),
        TurnWiring::new(manager.turns.clone(), |_| None),
    ));
    let holds = Arc::new(AtomicBool::new(false));
    let handshake: Arc<Mutex<Answer>> = Arc::new(Mutex::new(Box::new(|| false)));
    let shutdowns = Arc::new(AtomicUsize::new(0));
    let session = Arc::new(AgentSession::new(
        id,
        std::path::PathBuf::from("."),
        EPOCH,
        80,
        24,
        Arc::new(AtomicU8::new(0)),
        BackendCaps {
            session: SessionCaps {
                resume: true,
                snapshot: false,
                cwd_env: false,
            },
            model: ModelCaps {
                select: false,
                temperature: false,
                max_tokens: false,
            },
        },
        InputEncoder::Raw,
        true,
        core.clone(),
        Box::new(Link {
            holds: holds.clone(),
            handshake: handshake.clone(),
            shutdowns: shutdowns.clone(),
        }),
    ));
    manager
        .sessions
        .write()
        .unwrap()
        .insert(id, session.clone());
    Rig {
        manager,
        id,
        core,
        session,
        holds,
        handshake,
        shutdowns,
    }
}

impl Rig {
    /// The `seq`-th turn signal of the incarnation.
    fn turn(&self, seq: u64, signal: TurnSignal) {
        self.manager.turns.observe(self.id, EPOCH, seq, signal);
    }

    fn link_holds(&self, holds: bool) {
        self.holds.store(holds, Ordering::SeqCst);
    }

    fn link_says(&self, answer: impl Fn() -> bool + Send + Sync + 'static) {
        *self.handshake.lock().unwrap() = Box::new(answer);
    }

    fn stop(&self, condition: StopCondition) -> StopOutcome {
        self.manager
            .stop_agent(self.id, condition)
            .expect("the agent is live")
    }

    fn assert_untouched(&self) {
        assert_eq!(self.shutdowns.load(Ordering::SeqCst), 0, "shut down");
        assert!(matches!(self.session.status(), AgentStatus::Running));
        assert_eq!(self.session.termination_intent(), TerminationIntent::None);
    }

    fn assert_stopped(&self) {
        assert_eq!(self.shutdowns.load(Ordering::SeqCst), 1, "not shut down");
        assert_eq!(
            self.session.termination_intent(),
            TerminationIntent::UserKill
        );
    }
}

#[test]
fn an_agent_in_a_turn_is_left_untouched_and_stopped_by_its_epoch() {
    let rig = rig();
    rig.turn(1, TurnSignal::Progress);

    assert_eq!(
        rig.stop(WHEN_WORKING_LEAVE),
        StopOutcome::Working { epoch: EPOCH }
    );
    rig.assert_untouched();

    assert_eq!(
        rig.stop(StopCondition {
            unless_working: false,
            epoch: Some(EPOCH),
        }),
        StopOutcome::Stopped
    );
    rig.assert_stopped();
}

#[test]
fn a_stop_without_a_condition_ends_an_agent_that_works() {
    let rig = rig();
    rig.turn(1, TurnSignal::Progress);
    rig.manager.kill_agent(rig.id).unwrap();
    rig.assert_stopped();
}

/// Whatever the table says of the last end: only the link knows whether the error still stops what it holds.
#[test]
fn an_agent_whose_link_holds_an_input_works_between_two_turns() {
    let rig = rig();
    rig.turn(1, TurnSignal::Progress);
    rig.link_holds(true);
    rig.turn(2, TurnSignal::Ended(TurnEndKind::Failed));
    assert!(!rig.manager.turns.is_in_turn(rig.id, EPOCH), "premise");

    assert_eq!(
        rig.stop(WHEN_WORKING_LEAVE),
        StopOutcome::Working { epoch: EPOCH }
    );
    rig.assert_untouched();
}

#[test]
fn the_handshake_hold_is_no_work_until_the_link_holds_an_input() {
    let rig = rig();
    rig.turn(1, TurnSignal::Progress);
    rig.link_says(|| true);
    assert!(!rig.manager.is_working(&rig.session));

    rig.link_holds(true);
    assert_eq!(
        rig.stop(WHEN_WORKING_LEAVE),
        StopOutcome::Working { epoch: EPOCH }
    );
    rig.assert_untouched();
}

#[test]
fn an_idle_agent_and_one_that_gives_no_turn_signal_are_stopped() {
    for ended_turn in [true, false] {
        let rig = rig();
        if ended_turn {
            rig.turn(1, TurnSignal::Progress);
            rig.turn(2, TurnSignal::Ended(TurnEndKind::Clean));
        }
        assert_eq!(rig.stop(WHEN_WORKING_LEAVE), StopOutcome::Stopped);
        rig.assert_stopped();
    }
}

#[test]
fn an_agent_that_ended_in_a_turn_does_not_work() {
    let rig = rig();
    rig.turn(1, TurnSignal::Progress);
    rig.link_holds(true);
    rig.core.finish(TerminalReason::Exited { code: Some(1) });
    assert!(!rig.manager.is_working(&rig.session));
    assert_eq!(rig.stop(WHEN_WORKING_LEAVE), StopOutcome::Stopped);
}

/// The last held input is handed over, and its turn ends, between the reads.
#[test]
fn an_input_handed_over_during_the_check_is_seen() {
    let rig = rig();
    rig.link_holds(true);
    let (turns, holds, id) = (rig.manager.turns.clone(), rig.holds.clone(), rig.id);
    rig.link_says(move || {
        turns.observe(id, EPOCH, 1, TurnSignal::Progress);
        turns.observe(id, EPOCH, 2, TurnSignal::Ended(TurnEndKind::Clean));
        holds.store(false, Ordering::SeqCst);
        false
    });
    assert!(rig.manager.is_working(&rig.session));
    assert!(!rig.session.holds_work(), "premise");
}

/// The handshake ends between the reads: its hold is no turn.
#[test]
fn a_handshake_that_ends_during_the_check_is_no_work() {
    let rig = rig();
    rig.turn(1, TurnSignal::Progress);
    let (turns, id) = (rig.manager.turns.clone(), rig.id);
    rig.link_says(move || {
        turns.observe(id, EPOCH, 2, TurnSignal::Ended(TurnEndKind::Clean));
        false
    });
    assert!(!rig.manager.is_working(&rig.session));
}

#[test]
fn another_incarnation_is_not_stopped() {
    let rig = rig();
    for unless_working in [true, false] {
        assert_eq!(
            rig.stop(StopCondition {
                unless_working,
                epoch: Some(EPOCH + 1),
            }),
            StopOutcome::Replaced { epoch: EPOCH }
        );
    }
    rig.assert_untouched();
}

#[test]
fn an_incarnation_that_is_gone_counts_as_stopped_and_no_agent_is_refused_without_an_epoch() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    assert_eq!(
        manager
            .stop_agent(
                id,
                StopCondition {
                    unless_working: false,
                    epoch: Some(EPOCH),
                }
            )
            .unwrap(),
        StopOutcome::Stopped
    );
    assert!(matches!(
        manager.stop_agent(id, WHEN_WORKING_LEAVE),
        Err(PtyError::NotFound(_))
    ));
}

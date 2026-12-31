//! The stop with conditions over injected sessions: the turn table is fed as a link feeds it, the link is a double that says what the test
//!   wants, or a real terminal whose child prints what the test wants. The states of a real chat link: `acp/tests.rs`; a pending launch and
//!   a real handshake: `manager/acp_launch/tests.rs`.
// ADR-0576
// ADR-0579

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::testing::wait_until;

use super::*;
use crate::backend::InputEncoder;
use crate::manager::tests::{bare_manager, NoopStatus};
use crate::mechanisms::working_report::WorkingRule;
use crate::output_core::{OutputCore, TurnWiring};
use crate::transport::pty::PtyTransport;
use crate::transport::step_child::{StepChild, NEXT};
use crate::transport::AgentTransport;
use crate::turn::{TurnEndKind, TurnSignal};
use crate::types::{
    AgentStatus, BackendCaps, InputEvent, InputOrigin, ModelCaps, SessionCaps, TerminalReason,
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
    let link = Link {
        holds: holds.clone(),
        handshake: handshake.clone(),
        shutdowns: shutdowns.clone(),
    };
    let session = listed(&manager, id, &core, Box::new(link));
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

/// A session of `manager` over `transport`.
fn listed(
    manager: &AgentManager,
    id: AgentId,
    core: &Arc<OutputCore>,
    transport: Box<dyn AgentTransport>,
) -> Arc<AgentSession> {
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
        transport,
    ));
    manager
        .sessions
        .write()
        .unwrap()
        .insert(id, session.clone());
    session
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

// ── A real terminal (ADR-0579) ──────────────────────────────────

/// Hang guard, never a pass criterion.
const GUARD: Duration = Duration::from_secs(60);

/// An agent in a real terminal whose child prints `steps` one by one.
struct Terminal {
    manager: AgentManager,
    session: Arc<AgentSession>,
    core: Arc<OutputCore>,
    _child: StepChild,
}

impl Terminal {
    fn start(rule: WorkingRule, steps: &[&str]) -> Self {
        let steps: Vec<&[u8]> = steps.iter().map(|step| step.as_bytes()).collect();
        let child = StepChild::new(&steps);
        let (transport, _pid) = PtyTransport::open(&child.spec(), 80, 24).expect("open");
        let manager = bare_manager();
        let id = AgentId::new_v4();
        manager.turns.register(id, EPOCH);
        manager.inputs_pending.register(id, EPOCH);
        let core = Arc::new(OutputCore::new(
            id,
            EPOCH,
            Arc::new(NoopStatus),
            TurnWiring::new(manager.turns.clone(), |_| None),
        ));
        let transport = transport.with_working_rule(Some(rule));
        let session = listed(&manager, id, &core, Box::new(transport));
        session.start_pump();
        Self {
            manager,
            session,
            core,
            _child: child,
        }
    }

    fn next_step(&self) {
        self.session
            .write_input_from(NEXT, InputOrigin::User)
            .expect("the terminal takes input");
    }

    fn comes_to_work(&self, works: bool) {
        assert!(
            wait_until(GUARD, || self.manager.is_working(&self.session) == works),
            "working = {works}: {}",
            self.core.terminal_tail(4096).escape_ascii()
        );
    }

    fn stop(&self) -> StopOutcome {
        self.manager
            .stop_agent(self.session.id(), WHEN_WORKING_LEAVE)
            .expect("the agent is live")
    }
}

fn terminal_rules() -> [(WorkingRule, &'static str, &'static str); 2] {
    [
        (
            WorkingRule::osc7501(),
            "\x1b]7501;state=working:app=x\x1b\\",
            "\x1b]7501;state=idle:app=x\x1b\\",
        ),
        (
            WorkingRule::title_sign(vec![('\u{25D0}', '\u{25D3}')]).expect("an ordered range"),
            "\x1b]0;\u{25D0} Task\x07",
            "\x1b]0;Task\x07",
        ),
    ]
}

/// Mail reads the turn table and the waiting list: neither says anything while the terminal works.
#[test]
fn a_terminal_that_says_it_works_is_left_alone_until_it_says_it_does_not() {
    for (rule, working, idle) in terminal_rules() {
        let terminal = Terminal::start(rule, &[working, idle]);
        let id = terminal.session.id();
        terminal.comes_to_work(true);
        assert_eq!(terminal.stop(), StopOutcome::Working { epoch: EPOCH });
        assert!(matches!(terminal.session.status(), AgentStatus::Running));
        assert!(!terminal.manager.turns.is_in_turn(id, EPOCH));
        assert_eq!(
            terminal.manager.inputs_pending.get(id, EPOCH),
            Some(false),
            "a waiting input"
        );

        terminal.next_step();
        terminal.comes_to_work(false);
        assert_eq!(terminal.stop(), StopOutcome::Stopped);
        assert!(!terminal.session.status().is_live());
    }
}

#[test]
fn a_terminal_that_ended_while_it_said_it_works_does_not_work() {
    for (rule, working, _) in terminal_rules() {
        let terminal = Terminal::start(rule, &[working]);
        terminal.comes_to_work(true);
        terminal.next_step();
        assert!(
            wait_until(GUARD, || !terminal.session.status().is_live()),
            "the child did not end"
        );
        assert!(
            !terminal.session.holds_work(),
            "its last report outlived it"
        );
        assert!(!terminal.manager.is_working(&terminal.session));
        assert_eq!(terminal.stop(), StopOutcome::Stopped);
    }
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

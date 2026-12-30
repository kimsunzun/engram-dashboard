use std::sync::atomic::AtomicU8;

use uuid::Uuid;

use super::*;
use crate::backend::{CallCtx, InputEncoder};
use crate::harness_lookup::HarnessHandle;
use crate::launch::LaunchLease;
use crate::output_core::{OutputCore, TurnWiring};
use crate::persistence::FileProfileStore;
use crate::profile::scripted_store::{ScriptedStore, FAILURES};
use crate::profile::{AgentLaunch, SpawnMode};
use crate::transport::AgentTransport;
use crate::types::{
    AgentStatus, BackendCaps, ControlCaps, InputCaps, InputEvent, ModelCaps, OutputCaps,
    SessionCaps, TransportCaps,
};

// ── write_stdin_observed_if_epoch ──
//
// ★The session is plugged into the map directly, no real spawn★: only "compares the mapped session's epoch with the requested one and executes/refuses the write" is verified (ADR-0012);
//   in-crate, so the private `sessions` is reachable without `insert_test_session`.

struct RecordingTransport {
    written: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl AgentTransport for RecordingTransport {
    fn start(&self, _core: Arc<OutputCore>) {}
    fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
        let InputEvent::Raw(bytes) = input;
        self.written.lock().expect("written poisoned").push(bytes);
        Ok(())
    }
    fn resize(&self, _c: u16, _r: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {}
    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: false,
                structured: true,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: false,
                interrupt: false,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

/// A stand-in for a link that **must set up** a connection — `link_state` can be swapped from outside. Measured without a real codex (needs a binary + a refusing thread id; ADR-0012).
struct LinkedTransport {
    /// How many times `shutdown()` was called — measures whether the teardown of a failed activation actually reaches the link.
    shutdowns: Arc<Mutex<usize>>,
}

impl AgentTransport for LinkedTransport {
    fn start(&self, _core: Arc<OutputCore>) {}
    fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
        Ok(())
    }
    fn resize(&self, _c: u16, _r: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn shutdown(&self) {
        *self.shutdowns.lock().expect("shutdowns poisoned") += 1;
    }
    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: false,
                message: true,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: false,
                structured: true,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: false,
                interrupt: true,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

pub(super) struct NoopStatus;

impl StatusSink for NoopStatus {
    fn status_changed(&self, _id: AgentId, _s: AgentStatus, _e: u32) {}
    fn agent_list_updated(&self, _a: Vec<AgentInfo>) {}
}

pub(super) fn bare_manager() -> AgentManager {
    bare_manager_with_control(Arc::new(NoopControlChannel))
}

pub(super) fn bare_manager_with_control(control: Arc<dyn ControlChannel>) -> AgentManager {
    let tag = uuid::Uuid::new_v4();
    let profiles = Arc::new(crate::profile::ProfileRegistry::new(Arc::new(
        FileProfileStore::new(std::env::temp_dir().join(format!("engram-epoch-w-{tag}"))),
    )));
    let tracker = Arc::new(SessionTracker::new(
        crate::session_tracker::TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    AgentManager::new_with_control(Arc::new(NoopStatus), profiles, tracker, control)
        .with_harnesses(Arc::new(crate::backend::stand_in::StandInHarnesses))
}

/// Reinserting the same id = imitating a restart (incarnation replacement).
fn put_session(manager: &AgentManager, id: AgentId, epoch: u32) -> Arc<Mutex<Vec<Vec<u8>>>> {
    let written = Arc::new(Mutex::new(Vec::new()));
    // The manager's own table: an agent that no test registers there stays unobserved.
    let core = Arc::new(OutputCore::new(
        id,
        epoch,
        Arc::new(NoopStatus),
        TurnWiring::new(manager.turns(), |_| None),
    ));
    let session = AgentSession::new(
        id,
        std::path::PathBuf::from("."),
        epoch,
        80,
        24,
        Arc::new(AtomicU8::new(0)),
        BackendCaps {
            session: SessionCaps {
                resume: false,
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
        core,
        Box::new(RecordingTransport {
            written: written.clone(),
        }),
    )
    .with_submit_pacing(Duration::ZERO, |_| {});
    manager
        .sessions
        .write()
        .expect("sessions poisoned")
        .insert(id, Arc::new(session));
    written
}

/// Plugs one **live** (non-terminal) session into the roster and returns its `OutputCore`. `RecordingTransport` launches nothing, so it **never dies by itself** — needed to measure "it does not
/// wait for death" (a real claude cannot hold that state deterministically; ADR-0012).
// ADR-0172
pub(super) fn put_live_session(manager: &AgentManager, id: AgentId, epoch: u32) -> Arc<OutputCore> {
    put_live_session_leased(manager, id, epoch, None)
}

/// The form of [`put_live_session`] that can carry a launch-material reclaim lease.
pub(super) fn put_live_session_leased(
    manager: &AgentManager,
    id: AgentId,
    epoch: u32,
    lease: Option<LaunchLease>,
) -> Arc<OutputCore> {
    let core = Arc::new(OutputCore::new(
        id,
        epoch,
        Arc::new(NoopStatus),
        TurnWiring::detached(),
    ));
    let mut session = AgentSession::new(
        id,
        std::path::PathBuf::from("."),
        epoch,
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
        Box::new(RecordingTransport {
            written: Arc::new(Mutex::new(Vec::new())),
        }),
    );
    if let Some(lease) = lease {
        session = session.with_launch_lease(lease);
    }
    manager
        .sessions
        .write()
        .expect("sessions poisoned")
        .insert(id, Arc::new(session));
    core
}

/// Plugs a live session carrying a connection-axis link into the roster — returns the core and the kill counter. ★The connection state is not passed in★ — the outcome is **delivered** and the rig holds
/// the channel directly.
pub(super) fn put_session_with_link(
    manager: &AgentManager,
    id: AgentId,
    epoch: u32,
) -> (Arc<OutputCore>, Arc<Mutex<usize>>) {
    let core = Arc::new(OutputCore::new(
        id,
        epoch,
        Arc::new(NoopStatus),
        TurnWiring::detached(),
    ));
    let shutdowns = Arc::new(Mutex::new(0usize));
    let session = Arc::new(AgentSession::new(
        id,
        std::path::PathBuf::from("."),
        epoch,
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
        Box::new(LinkedTransport {
            shutdowns: shutdowns.clone(),
        }),
    ));
    manager
        .sessions
        .write()
        .expect("sessions poisoned")
        .insert(id, session);
    (core, shutdowns)
}

pub(super) fn link_epoch_fixture(
    manager: &AgentManager,
    epoch: u32,
) -> (AgentId, Arc<Mutex<usize>>) {
    let id = AgentId::new_v4();
    let (_core, kills) = put_session_with_link(manager, id, epoch);
    (id, kills)
}

// ── The place of the retreat notice: the first step once ending is decided ──
// One record in call order: control channel (permission revoke) · core status notification (`Exiting`) · link (notice · termination). The termination intent has no verb to write it, so the value at
//   the notice moment is stamped separately.

pub(super) type CallLog = Arc<Mutex<Vec<&'static str>>>;

pub(super) struct LoggingControl(pub(super) CallLog);

impl ControlChannel for LoggingControl {
    fn provision(
        &self,
        _id: AgentId,
        _epoch: u32,
        _needs: crate::types::ControlChannelNeeds,
    ) -> Result<Option<crate::types::ControlEndpoint>, crate::types::ProvisionError> {
        Ok(None)
    }
    fn revoke(&self, _id: AgentId, _epoch: u32) {
        self.0.lock().expect("log poisoned").push("revoke");
    }
}

struct LoggingStatus(CallLog);

impl StatusSink for LoggingStatus {
    fn status_changed(&self, _id: AgentId, s: AgentStatus, _e: u32) {
        if matches!(s, AgentStatus::Exiting) {
            self.0.lock().expect("log poisoned").push("exiting");
        }
    }
    fn agent_list_updated(&self, _a: Vec<AgentInfo>) {}
}

struct RetireProbe {
    log: CallLog,
    intent: Arc<AtomicU8>,
    intent_at_retire: Arc<Mutex<Option<u8>>>,
}

impl AgentTransport for RetireProbe {
    fn start(&self, _core: Arc<OutputCore>) {}
    fn send_input(&self, _input: InputEvent) -> Result<(), PtyError> {
        Ok(())
    }
    fn resize(&self, _c: u16, _r: u16) -> Result<(), PtyError> {
        Ok(())
    }
    fn interrupt(&self) -> Result<(), PtyError> {
        Ok(())
    }
    fn begin_retire(&self) {
        *self.intent_at_retire.lock().expect("intent poisoned") =
            Some(self.intent.load(Ordering::SeqCst));
        self.log.lock().expect("log poisoned").push("begin_retire");
    }
    fn shutdown(&self) {
        self.log.lock().expect("log poisoned").push("shutdown");
    }
    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: false,
                structured: true,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: false,
                interrupt: true,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

/// Plugs one `epoch` incarnation into the roster — the core's status notification and the link write to `log`. Returns = the termination intent at the moment of the notice.
pub(super) fn put_retire_probe(
    manager: &AgentManager,
    id: AgentId,
    epoch: u32,
    log: &CallLog,
) -> Arc<Mutex<Option<u8>>> {
    let intent = Arc::new(AtomicU8::new(TerminationIntent::None as u8));
    let intent_at_retire = Arc::new(Mutex::new(None));
    let core = Arc::new(OutputCore::new(
        id,
        epoch,
        Arc::new(LoggingStatus(log.clone())),
        TurnWiring::detached(),
    ));
    let session = Arc::new(AgentSession::new(
        id,
        std::path::PathBuf::from("."),
        epoch,
        80,
        24,
        intent.clone(),
        BackendCaps {
            session: SessionCaps {
                resume: false,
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
        core,
        Box::new(RetireProbe {
            log: log.clone(),
            intent,
            intent_at_retire: intent_at_retire.clone(),
        }),
    ));
    manager
        .sessions
        .write()
        .expect("sessions poisoned")
        .insert(id, session);
    intent_at_retire
}

#[test]
fn a_kill_announces_retirement_before_revocation_intent_exiting_and_shutdown() {
    let log: CallLog = Arc::new(Mutex::new(Vec::new()));
    let manager = bare_manager_with_control(Arc::new(LoggingControl(log.clone())));
    let id = AgentId::new_v4();
    let intent_at_retire = put_retire_probe(&manager, id, 7, &log);

    manager.kill_agent(id).expect("a session in the roster");

    assert_eq!(
        *log.lock().expect("log poisoned"),
        vec!["begin_retire", "revoke", "exiting", "shutdown"],
        "the retreat notice does not come before the permission revoke · `Exiting` · termination"
    );
    assert_eq!(
        *intent_at_retire.lock().expect("intent poisoned"),
        Some(TerminationIntent::None as u8),
        "at the notice the user termination intent already stands — the notice was pushed after the intent"
    );
}

/// A registry answering every id with one unavailability — what a plugin harness that failed, was switched off or is
/// still loading looks like to the manager.
pub(super) struct Unavailable(pub(super) crate::harness_lookup::HarnessUnavailable);

impl HarnessLookup for Unavailable {
    fn get(
        &self,
        _: &str,
        _: &CallCtx,
    ) -> Result<HarnessHandle, crate::harness_lookup::HarnessUnavailable> {
        Err(self.0.clone())
    }
    fn known(&self, _: &str) -> Result<(), crate::harness_lookup::HarnessUnavailable> {
        Err(self.0.clone())
    }
    fn list(&self) -> Vec<crate::harness_lookup::HarnessListing> {
        Vec::new()
    }
}

// ── subscribe_from: Err comes before on_ready (the premise of the daemon's refusal notice contract) ──────────────
//
// ★What it guards★: the contract on `subscribe_from`; a branch failing after `on_ready` would send refusal and Ack together and a late Ack/Complete would attach a success marker to a generation where the replay did
//   not run. Signal-less at runtime (output silently dies), so this assertion is the only detector.
#[test]
fn subscribe_from_err_never_invokes_on_ready() {
    struct NoopSink;
    impl OutputSink for NoopSink {
        fn send(
            &self,
            _frame: crate::types::OutputFrame<'_>,
        ) -> Result<(), crate::types::SinkError> {
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            SinkId::nil()
        }
    }

    let manager = bare_manager();
    let missing = AgentId::new_v4(); // an id not in the map — get_session fails.
    let mut ready_calls = 0usize;
    let res = manager.subscribe_from(missing, Arc::new(NoopSink), None, None, |_| {
        ready_calls += 1;
    });
    assert!(res.is_err(), "subscribing to a missing agent is Err");
    assert_eq!(
        ready_calls, 0,
        "0 on_ready (=SubscribeAck) emitted on the Err path"
    );
}

/// ★The incarnation facts of the subscription response come from the session that replayed★ — `on_ready` (the daemon's Ack) and the return (`ReplayComplete`) speak of the same incarnation, which also does the marker
///   comparison.
// ADR-0226
#[test]
fn subscribe_from_reports_the_incarnation_it_replayed_from() {
    struct NoopSink;
    impl OutputSink for NoopSink {
        fn send(
            &self,
            _frame: crate::types::OutputFrame<'_>,
        ) -> Result<(), crate::types::SinkError> {
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            SinkId::nil()
        }
    }

    let manager = bare_manager();
    let id = AgentId::new_v4();
    put_session(&manager, id, 3);

    let mut at_ready = None;
    let reply = manager
        .subscribe_from(id, Arc::new(NoopSink), Some(0), Some(3), |r| {
            at_ready = Some(r.incarnation)
        })
        .expect("in the roster");
    let expected = crate::types::Incarnation {
        epoch: 3,
        continues_conversation: false,
    };
    assert_eq!(
        reply.incarnation, expected,
        "default session = not a resume"
    );
    assert_eq!(
        at_ready,
        Some(expected),
        "on_ready and the return must speak of the same incarnation"
    );
    assert_eq!(
        reply.outcome.kind,
        crate::types::ReplayKind::Resumed,
        "if the requested marker equals the session marker, continue by seq"
    );

    let stale = manager
        .subscribe_from(id, Arc::new(NoopSink), Some(0), Some(4), |_| {})
        .expect("in the roster");
    assert_eq!(
        stale.outcome.kind,
        crate::types::ReplayKind::FromOldest,
        "if the markers differ, from the beginning"
    );
}

#[test]
fn write_stdin_observed_if_epoch_writes_when_the_incarnation_matches() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let written = put_session(&manager, id, 3);

    let out = manager
        .write_stdin_observed_if_epoch(id, 3, b"hello")
        .expect("on a match, a normal write");
    assert_eq!(out.bytes_requested, 5);
    assert_eq!(
        out.epoch, 3,
        "WriteOutcome.epoch = the epoch of the session that executed the write"
    );
    assert_eq!(
        written.lock().unwrap().as_slice(),
        &[b"hello".to_vec()],
        "if the requested epoch equals the current incarnation, it writes as is"
    );
}

#[test]
fn write_stdin_observed_if_epoch_refuses_a_replaced_incarnation_without_writing() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let old_written = put_session(&manager, id, 0);
    let new_written = put_session(&manager, id, 1);

    let err = manager
        .write_stdin_observed_if_epoch(id, 0, b"broadcast")
        .expect_err("does not write to a replaced incarnation");
    assert!(
        matches!(err, PtyError::Unsupported(ref m) if m.contains("epoch mismatch")),
        "a mismatch is the unsupported signal + a cause message: {err}"
    );
    assert!(
        new_written.lock().unwrap().is_empty(),
        "not a single byte must go to the new incarnation (zero side effects)"
    );
    assert!(
        old_written.lock().unwrap().is_empty(),
        "the old session was pushed out of the map, so it is not written to either"
    );
    manager
        .write_stdin_observed_if_epoch(id, 1, b"broadcast")
        .expect("pointing at the current incarnation passes");
    assert_eq!(new_written.lock().unwrap().len(), 1);
}

// ── The mail write and the start of a program (ADR-0590) ──

#[test]
fn a_letter_goes_with_its_submit_to_the_incarnation_it_names() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let written = put_session(&manager, id, 3);
    let outcome = manager
        .submit_stdin_observed_if_epoch(id, 3, b"letter")
        .expect("a normal write");
    assert!(
        matches!(outcome, SubmitOutcome::Submitted(o) if o.epoch == 3 && o.bytes_written == 6),
        "{outcome:?}"
    );
    assert_eq!(
        *written.lock().unwrap(),
        [b"letter".to_vec(), b"\r".to_vec()]
    );
}

#[test]
fn a_letter_for_a_replaced_incarnation_writes_nothing_to_the_new_one() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    put_session(&manager, id, 9);
    let new_written = put_session(&manager, id, 1);
    let outcome = manager
        .submit_stdin_observed_if_epoch(id, 9, b"letter")
        .expect("a refusal is no error");
    assert!(
        matches!(outcome, SubmitOutcome::Replaced { epoch: 1 }),
        "{outcome:?}"
    );
    assert!(new_written.lock().unwrap().is_empty());
}

#[test]
fn a_letter_without_a_session_is_not_found_and_not_replaced() {
    assert!(matches!(
        bare_manager().submit_stdin_observed_if_epoch(AgentId::new_v4(), 0, b"letter"),
        Err(PtyError::NotFound(_))
    ));
}

#[test]
fn a_tool_call_ends_the_start_of_its_own_incarnation_only() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    put_session(&manager, id, 2);
    let turns = manager.turns();
    turns.register(id, 2);
    turns.begin_starting(id, 2);
    let starting = || turns.get(id, 2).expect("registered").starting;
    manager.input_ready(id, 1);
    manager.input_ready(AgentId::new_v4(), 2);
    assert!(starting());
    manager.input_ready(id, 2);
    assert!(!starting());
}

// ── Waiting-list query and cancel (ADR-0231) ──

#[test]
fn the_queued_listing_carries_the_incarnation_and_the_halt_from_the_turn_table() {
    use crate::turn::{TurnEndKind, TurnSignal};
    let manager = bare_manager();
    let id = AgentId::new_v4();
    put_session(&manager, id, 3);
    let halted = |manager: &AgentManager| {
        manager
            .list_queued_inputs(id)
            .expect("live session")
            .stopped_after_error
    };

    assert_eq!(
        manager.list_queued_inputs(id).expect("live session"),
        QueuedListing {
            rows: vec![],
            as_of_seq: None,
            epoch: 3,
            stopped_after_error: false,
        },
        "without an entry in the turn observation table, the stop is false"
    );

    let turns = manager.turns();
    turns.register(id, 3);
    assert!(!halted(&manager), "right after registration = false");
    turns.observe(id, 3, 1, TurnSignal::Ended(TurnEndKind::Failed));
    assert!(
        halted(&manager),
        "after an error end = stop (the table's field as is)"
    );
    turns.observe(id, 3, 2, TurnSignal::Ended(TurnEndKind::Clean));
    assert!(!halted(&manager), "a clean end clears it");

    turns.register(id, 4);
    turns.observe(id, 4, 1, TurnSignal::Ended(TurnEndKind::Failed));
    assert!(
        !halted(&manager),
        "if the table's entry belongs to another incarnation, it is the same as no entry"
    );
}

#[test]
fn listing_or_cancelling_without_a_live_session_is_not_found() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    assert!(matches!(
        manager.list_queued_inputs(id),
        Err(PtyError::NotFound(missing)) if missing == id
    ));
    assert!(matches!(
        manager.cancel_queued_input(id, "q1"),
        Err(CancelError::NotFound)
    ));

    put_session(&manager, id, 0);
    assert!(
        matches!(
            manager.cancel_queued_input(id, "q1"),
            Err(CancelError::NotFound)
        ),
        "a session that does not use the list (policy None) is also NotFound — today's answer of every backend"
    );
}

#[test]
fn write_stdin_observed_if_epoch_reports_not_found_for_an_unknown_agent() {
    let manager = bare_manager();
    let err = manager
        .write_stdin_observed_if_epoch(AgentId::new_v4(), 0, b"x")
        .expect_err("a missing agent");
    assert!(
        matches!(err, PtyError::NotFound(_)),
        "absence is a different fact from an epoch mismatch: {err}"
    );
}

// ── Roster single entry (ADR-0119) · globally unique names (ADR-0120) ─────────────────────

/// No profile = an ad-hoc live agent. `put_session` fixes the cwd at `"."`, so name-axis assertions
/// cannot be made, hence a separate one.
pub(super) fn put_live_session_at(manager: &AgentManager, id: AgentId, cwd: &str) {
    let core = Arc::new(OutputCore::new(
        id,
        0,
        Arc::new(NoopStatus),
        TurnWiring::detached(),
    ));
    let session = Arc::new(AgentSession::new(
        id,
        std::path::PathBuf::from(cwd),
        0,
        80,
        24,
        Arc::new(AtomicU8::new(0)),
        BackendCaps {
            session: SessionCaps {
                resume: false,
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
        core,
        Box::new(RecordingTransport {
            written: Arc::new(Mutex::new(Vec::new())),
        }),
    ));
    manager
        .sessions
        .write()
        .expect("sessions poisoned")
        .insert(id, session);
}

pub(super) fn agent_profile(cwd: &str, display_name: Option<&str>) -> AgentProfile {
    let mut p = AgentProfile::new(
        "raw".into(),
        crate::profile::AgentLaunch::Program {
            program: engram_dashboard_platform::shell::default_shell().to_string(),
            args: vec![],
        },
        std::path::PathBuf::from(cwd),
        vec![],
        false,
    );
    p.display_name = display_name.map(|s| s.to_string());
    p
}

pub(super) fn create(
    manager: &AgentManager,
    cwd: &str,
    display_name: Option<&str>,
) -> AgentProfile {
    manager
        .try_create_agent(agent_profile(cwd, display_name))
        .expect("this fixture does not exhaust the suffix space")
}

/// ★A live entry's name and hierarchy come from **the same profile snapshot**★ (else a rename + hierarchy move in between gives a never-existed row: old name + new parent). ★Proves vs cannot★: the two facts are
/// read together here; the absence of a window between reads holds by structure (one lookup), and a deterministic reproduction needs a seam between reads that no longer exist.
#[test]
fn a_live_roster_row_reads_its_name_and_hierarchy_from_one_profile_snapshot() {
    let manager = bare_manager();
    let lead = create(&manager, "C:/lead", Some("lead"));
    let helper = create(&manager, "C:/helper", Some("helper"));
    put_live_session_at(&manager, helper.id, "C:/live/helper");

    assert_eq!(
        manager
            .try_reparent_agent(helper.id, Some(lead.id))
            .expect("save succeeds"),
        crate::profile::Reparent::Moved,
        "premise"
    );
    assert!(
        renamed_ok(
            manager
                .try_rename_agent(helper.id, Some("helper-renamed".into()))
                .expect("save succeeds")
        ),
        "premise"
    );

    let entry = manager
        .roster()
        .into_iter()
        .find(|e| e.id == helper.id)
        .expect("must be in the roster");
    assert_eq!(entry.canonical_name, "helper-renamed", "new name");
    assert_eq!(
        entry.parent,
        Some(lead.id),
        "new parent — not paired with the old name"
    );
    let live = entry.live.as_ref().expect("must be alive");
    assert_eq!(
        live.name, entry.canonical_name,
        "values from one derivation, so they cannot diverge within the entry"
    );
    assert_eq!(
        entry.cwd, "C:/live/helper",
        "the cwd of a live entry is the session cwd (ADR-0101)"
    );
}

/// A manager only for cap tests — **memory** profile storage: `bare_manager`'s file storage writes the whole roster per registration (save under lock), making 512 fills O(n²) disk I/O; only the count decision is looked at.
pub(super) fn capacity_manager() -> AgentManager {
    #[derive(Default)]
    struct MemStore(Mutex<Vec<AgentProfile>>);
    impl crate::profile::ProfileStore for MemStore {
        fn save(
            &self,
            profiles: &crate::profile::StoredProfiles,
        ) -> Result<(), crate::profile::StoreError> {
            *self.0.lock().expect("mem store poisoned") = profiles.profiles.clone();
            Ok(())
        }
        fn load(&self) -> crate::profile::StoredProfiles {
            self.0.lock().expect("mem store poisoned").clone().into()
        }
    }
    let profiles = Arc::new(crate::profile::ProfileRegistry::new(Arc::new(
        MemStore::default(),
    )));
    let tracker = Arc::new(SessionTracker::new(
        crate::session_tracker::TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    AgentManager::new(Arc::new(NoopStatus), profiles, tracker)
        .with_harnesses(Arc::new(crate::backend::stand_in::StandInHarnesses))
}

/// Fills up to just below the cap. The uniqueness-bypassing seam is used only for speed (the normal path scans the roster per registration, O(n²)).
pub(super) fn fill_roster_to(manager: &AgentManager, count: usize) {
    for i in 0..count {
        let mut p = agent_profile(&format!("C:/filler/{i}"), Some(&format!("filler-{i}")));
        p.id = AgentId::new_v4();
        manager.profiles.upsert(p);
    }
    assert_eq!(manager.roster().len(), count, "fill premise");
}

pub(super) fn renamed_ok(o: RenameOutcome) -> bool {
    matches!(o, RenameOutcome::Renamed(_) | RenameOutcome::Unchanged(_))
}

pub(super) fn name_of(manager: &AgentManager, id: AgentId) -> String {
    manager
        .agent_snapshot(id)
        .expect("must be in the roster")
        .canonical_name_when_live()
}

#[test]
fn roster_reports_live_and_dormant_agents_in_one_query() {
    let manager = bare_manager();
    let live_id = AgentId::new_v4();
    put_live_session_at(&manager, live_id, "C:/roster/alpha");
    let dormant = create(&manager, "C:/roster/beta", Some("beta"));

    let roster = manager.roster();
    assert_eq!(roster.len(), 2, "1 live + 1 asleep: {roster:?}");
    let live = roster
        .iter()
        .find(|e| e.id == live_id)
        .expect("the live agent must be in the roster");
    assert!(
        live.live.is_some(),
        "a live entry must have a session attached"
    );
    assert_eq!(
        live.canonical_name, "alpha",
        "the live name comes from AgentInfo (based on session.cwd)"
    );
    let asleep = roster
        .iter()
        .find(|e| e.id == dormant.id)
        .expect("the asleep agent must also be in the same roster");
    assert!(asleep.live.is_none(), "an asleep entry has no session");
    assert_eq!(
        asleep.canonical_name, "beta",
        "the asleep name comes from canonical_name_when_live()"
    );
}

#[test]
fn a_live_namesake_does_not_hide_a_dormant_agent_with_the_same_name() {
    let manager = bare_manager();
    let live_id = AgentId::new_v4();
    put_live_session_at(&manager, live_id, "C:/roster/twin");
    // ★Planted directly, bypassing uniqueness★: the normal path (try_create_agent) would rename it to "twin(1)" under ADR-0120 and this state could not be made; what is looked at is **the axis of the difference**.
    let dormant = agent_profile("C:/elsewhere/quiet", Some("twin"));
    let dormant_id = dormant.id;
    manager.profiles.upsert(dormant);

    let roster = manager.roster();
    assert_eq!(
        roster
            .iter()
            .filter(|e| e.canonical_name == "twin")
            .count(),
        2,
        "both the live same-name and the asleep same-name must be present (subtracting by the name axis would make the asleep one disappear): {roster:?}"
    );
    assert!(
        roster
            .iter()
            .any(|e| e.id == dormant_id && e.live.is_none()),
        "the asleep one must remain since its id is not in the live set: {roster:?}"
    );
}

#[test]
fn two_dormant_agents_sharing_a_name_are_both_reported() {
    let manager = bare_manager();
    manager.profiles.upsert(agent_profile("C:/a", Some("twin")));
    manager.profiles.upsert(agent_profile("C:/b", Some("twin")));

    let roster = manager.roster();
    assert_eq!(
        roster
            .iter()
            .filter(|e| e.canonical_name == "twin" && e.live.is_none())
            .count(),
        2,
        "two asleep entries with the same name stay two: {roster:?}"
    );
}

#[test]
fn a_dormant_agent_with_a_display_name_does_not_depend_on_the_filesystem() {
    // ★Limit of the observation (stated honestly)★: the syscall cannot be counted — a nonexistent cwd makes "the result would differ had canonicalize run" and the unchanged result is asserted.
    let vanished = "C:/engram-does-not-exist-9f1c/never/created";
    assert!(
        dunce::canonicalize(vanished).is_err(),
        "the premise of this test — this path must not exist"
    );
    let manager = bare_manager();
    let p = create(&manager, vanished, Some("Named"));

    let roster = manager.roster();
    let entry = roster.iter().find(|e| e.id == p.id).expect("asleep entry");
    assert_eq!(
        entry.canonical_name, "Named",
        "with an override the cwd derivation (= fs access) is not taken — had the cwd been looked at it would have become 'created'"
    );
}

/// The manager's production files — `manager.rs` and every file under `manager/` ([`manager_production`] fails on one that is not here).
const MANAGER_FILES: [(&str, &str); 13] = [
    ("manager.rs", include_str!("../manager.rs")),
    ("manager/acp_launch.rs", include_str!("acp_launch.rs")),
    ("manager/activation.rs", include_str!("activation.rs")),
    (
        "manager/activation_verdict.rs",
        include_str!("activation_verdict.rs"),
    ),
    ("manager/creation.rs", include_str!("creation.rs")),
    (
        "manager/launch_notices.rs",
        include_str!("launch_notices.rs"),
    ),
    ("manager/prelaunch.rs", include_str!("prelaunch.rs")),
    ("manager/preparing.rs", include_str!("preparing.rs")),
    ("manager/profile_edit.rs", include_str!("profile_edit.rs")),
    ("manager/roster_edit.rs", include_str!("roster_edit.rs")),
    (
        "manager/session_handle.rs",
        include_str!("session_handle.rs"),
    ),
    ("manager/spawn.rs", include_str!("spawn.rs")),
    ("manager/stop.rs", include_str!("stop.rs")),
];

/// [`MANAGER_FILES`] with each file cut before its inline test module.
fn manager_production() -> &'static [(&'static str, &'static str)] {
    static PRODUCTION: OnceLock<Vec<(&str, &str)>> = OnceLock::new();
    PRODUCTION.get_or_init(|| {
        let mut on_disk: Vec<String> = production_sources()
            .into_iter()
            .map(|(file, _)| file)
            .filter(|file| file == "manager.rs" || file.starts_with("manager/"))
            .collect();
        on_disk.sort();
        assert_eq!(
            on_disk,
            MANAGER_FILES.map(|(file, _)| file.to_string()),
            "the source scans do not read every production file of the manager — add the file to `MANAGER_FILES`"
        );
        MANAGER_FILES
            .iter()
            .map(|(file, text)| {
                let (production, tests) = text.split_once("mod tests {").unwrap_or((text, "}"));
                assert!(
                    tests
                        .lines()
                        .filter(|l| !l.is_empty() && !l.starts_with(char::is_whitespace))
                        .eq(["}"]),
                    "{file} has code after its inline test module — the scans do not read it"
                );
                (*file, production)
            })
            .collect()
    })
}

/// The manager's production sources as one text — for the source scans, which count over all of them or cut a body between two
/// function names. The end name must be the function that follows in the same file, or the cut runs on into the next file.
pub(super) fn manager_sources() -> &'static str {
    static JOINED: OnceLock<String> = OnceLock::new();
    JOINED.get_or_init(|| manager_production().iter().map(|(_, text)| *text).collect())
}

/// [`manager_sources`] without one file — for a count of a call that file makes by its own rule:
/// - `manager/preparing.rs`: a pending launch opens its own scope at its entry, and its open starts a budget and delivers its notices
///   itself, with no caller — `.begin_launch()`, `launch_budget()`, `self.deliver_notices(`.
/// - `manager/prelaunch.rs`: the one place that calls the launch check — `.kits.check_in(`.
pub(super) fn manager_sources_without(left_out: &str) -> String {
    let kept: Vec<&str> = manager_production()
        .iter()
        .filter(|(file, _)| *file != left_out)
        .map(|(_, text)| *text)
        .collect();
    assert_eq!(
        kept.len() + 1,
        MANAGER_FILES.len(),
        "`{left_out}` is not a file of the manager"
    );
    kept.concat()
}

/// This crate's production sources — (path under `src/`, body up to the test module with comment lines dropped and whitespace removed).
/// Files that are entirely tests (`tests.rs` · under `tests/`) are left out.
pub(super) fn production_sources() -> Vec<(String, String)> {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read the source folder") {
            let path = entry.expect("source folder entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if name != "tests" {
                    walk(&path, out);
                }
            } else if name.ends_with(".rs") && name != "tests.rs" {
                out.push(path);
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    walk(&src, &mut files);
    assert!(
        files.iter().any(|f| f.ends_with("reaper.rs")),
        "could not scan the source folder: {}",
        src.display()
    );
    files
        .into_iter()
        .map(|file| {
            let text = std::fs::read_to_string(&file).expect("read the source");
            let production = text.split("mod tests {").next().unwrap_or_default();
            let body = production
                .lines()
                .map(str::trim)
                .filter(|l| !l.starts_with("//"))
                .collect::<String>()
                .split_whitespace()
                .collect::<String>();
            let rel = file
                .strip_prefix(&src)
                .expect("under src")
                .to_string_lossy()
                .replace('\\', "/");
            (rel, body)
        })
        .collect()
}

/// Gives the function body between `start` and `end` in the production section **with comment lines removed and all whitespace erased** — rustfmt line splits give the same string; trailing commas
/// (`,}`·`,)`) are folded.
pub(super) fn squashed_production_body(start: &str, end: &str) -> String {
    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");
    let body = production
        .split(start)
        .nth(1)
        .unwrap_or_else(|| {
            panic!("`{start}` is not in the production section — this entry's premise is stale")
        })
        .split(end)
        .next()
        .expect("up to the next function");
    body.lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("//"))
        .collect::<String>()
        .split_whitespace()
        .collect::<String>()
        .replace(",}", "}")
        .replace(",)", ")")
}

/// Every agent's viewer is behind for good, so each pump sleeps at its gate when the shutdown arrives.
// ADR-0562
#[cfg(windows)]
#[test]
fn shutdown_all_ends_several_paused_agents_and_leaves_no_process() {
    use crate::transport::pty::paused_by_a_viewer::on_windows::assert_all_end;
    use crate::transport::pty::paused_by_a_viewer::{Stage, Viewer, GUARD};
    use engram_dashboard_base::testing::wait_until;

    let manager = Arc::new(bare_manager());
    let stages: Vec<Stage> = (0..3).map(|_| Stage::new()).collect();
    let (mut children, mut sessions) = (Vec::new(), Vec::new());
    for stage in &stages {
        let child = stage.child("spew");
        let profile = AgentProfile::new(
            "raw".into(),
            AgentLaunch::Program {
                program: child.program,
                args: child.args,
            },
            child.cwd,
            child.env,
            false,
        );
        let started = manager
            .spawn_agent(&profile, SpawnMode::Fresh)
            .expect("spawn")
            .into_started()
            .expect("this call actually launches (not a duplicate request)");
        let (viewer, paused) = Viewer::new(64 * 1024);
        manager.subscribe(started.id, viewer).expect("subscribe");
        paused.recv_timeout(GUARD).expect("the agent never paused");
        children.push(stage.pin("spew"));
        sessions.push(manager.get_session(started.id).expect("on the roster"));
    }

    let (done_tx, done) = std::sync::mpsc::channel();
    let stopping = manager.clone();
    std::thread::spawn(move || {
        stopping.shutdown_all();
        let _ = done_tx.send(());
    });
    done.recv_timeout(GUARD)
        .expect("the shutdown hangs on a paused agent");
    // Only the pump announces this end, and no viewer ever caught up: every one of them was let go by the stop.
    for session in &sessions {
        assert!(
            wait_until(GUARD, || matches!(session.status(), AgentStatus::Killed)),
            "{:?}",
            session.status()
        );
    }
    assert_all_end(&children);
}

// ── Save refusal · failure — the two registry entries (ADR-0291 R17 · D2 · E1 · E3 · E4 · D8) ─────────────

pub(super) fn scripted_manager() -> (AgentManager, Arc<ScriptedStore>) {
    let store = ScriptedStore::new();
    let profiles = Arc::new(crate::profile::ProfileRegistry::new(store.clone()));
    let tracker = Arc::new(SessionTracker::new(
        crate::session_tracker::TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        },
        Arc::new(|_, _| {}),
    ));
    let manager = AgentManager::new(Arc::new(NoopStatus), profiles, tracker)
        .with_harnesses(Arc::new(crate::backend::stand_in::StandInHarnesses));
    (manager, store)
}

// E4 — the five versions with a caller: save `Err` → `PtyError::Store` · in-memory roster unchanged · dirty not set.

#[test]
fn try_create_agent_registers_nothing_when_the_store_does_not_save() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        store.set(failure);
        let profile = agent_profile("C:/store/create", Some("create"));

        let err = manager
            .try_create_agent(profile.clone())
            .expect_err("a save failure is an error");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert!(manager.agent_snapshot(profile.id).is_none(), "{failure:?}");
        assert!(manager.roster().is_empty(), "{failure:?}");
        assert!(!manager.profiles.is_dirty(), "{failure:?}");
    }
}

#[test]
fn try_delete_agent_keeps_the_agent_when_the_store_does_not_save() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        let agent = create(&manager, "C:/store/delete", Some("delete"));
        store.set(failure);

        let err = manager
            .try_delete_agent(agent.id)
            .expect_err("a save failure is an error");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert!(manager.agent_snapshot(agent.id).is_some(), "{failure:?}");
        assert!(!manager.profiles.is_dirty(), "{failure:?}");
    }
}

#[test]
fn try_rename_agent_keeps_the_name_when_the_store_does_not_save() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        let agent = create(&manager, "C:/store/rename", Some("before"));
        store.set(failure);

        let err = manager
            .try_rename_agent(agent.id, Some("after".into()))
            .expect_err(
                "a save failure is an error — answering `Renamed` would make the caller see a rename that did not happen as done",
            );

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert_eq!(name_of(&manager, agent.id), "before", "{failure:?}");
        assert!(!manager.profiles.is_dirty(), "{failure:?}");
    }
}

#[test]
fn try_reparent_agent_keeps_the_hierarchy_when_the_store_does_not_save() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        let lead = create(&manager, "C:/store/lead", Some("lead"));
        let helper = create(&manager, "C:/store/helper", Some("helper"));
        store.set(failure);

        let err = manager
            .try_reparent_agent(helper.id, Some(lead.id))
            .expect_err("a save failure is an error");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert_eq!(
            manager.agent_snapshot(helper.id).and_then(|p| p.parent_id),
            None,
            "{failure:?}"
        );
        assert!(!manager.profiles.is_dirty(), "{failure:?}");
    }
}

#[test]
fn try_set_agent_auto_restore_keeps_the_flag_when_the_store_does_not_save() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        let agent = create(&manager, "C:/store/auto", Some("auto"));
        assert!(!agent.auto_restore, "premise");
        store.set(failure);

        let err = manager
            .try_set_agent_auto_restore(agent.id, true)
            .expect_err("a save failure is an error");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert_eq!(
            manager.agent_snapshot(agent.id).map(|p| p.auto_restore),
            Some(false),
            "{failure:?}"
        );
        assert!(!manager.profiles.is_dirty(), "{failure:?}");
    }
}

#[test]
fn the_caller_verbs_commit_and_persist_when_the_store_saves() {
    let (manager, store) = scripted_manager();
    let lead = manager
        .try_create_agent(agent_profile("C:/store/ok-lead", Some("lead")))
        .expect("registers when saved");
    let helper = manager
        .try_create_agent(agent_profile("C:/store/ok-helper", Some("helper")))
        .expect("registers when saved");

    assert!(matches!(
        manager.try_rename_agent(helper.id, Some("renamed".into())),
        Ok(RenameOutcome::Renamed(name)) if name == "renamed"
    ));
    assert_eq!(
        manager
            .try_reparent_agent(helper.id, Some(lead.id))
            .expect("saved"),
        crate::profile::Reparent::Moved
    );
    assert!(manager
        .try_set_agent_auto_restore(helper.id, true)
        .expect("saved"));
    let saved = store.disk(helper.id).expect("on disk");
    assert_eq!(saved.display_name.as_deref(), Some("renamed"));
    assert_eq!(saved.parent_id, Some(lead.id));
    assert!(saved.auto_restore);

    manager.try_delete_agent(lead.id).expect("saved");
    assert!(store.disk(lead.id).is_none());
    assert!(manager.agent_snapshot(lead.id).is_none());
}

/// A profile that stays claude so session id clearing and resume branches run, but process opening fails: working folder and child PATH are the same empty folder (a regression past the save `Err` would not launch real claude
/// and the first assertion catches it); the caller deletes `cwd`. ★Blocked by PATH, not program name★: the backend pins `cmd.exe /c claude`, and an empty-folder PATH makes CreateProcessW fail on `cmd.exe` (os error 2) — only
/// the PTY link (JSON output makes std `Command` search System32). ★The folder must exist★ — a missing one is refused before the process opening these tests are about (ADR-0583).
pub(super) fn claude_profile_that_cannot_launch() -> AgentProfile {
    let dir = std::env::temp_dir().join(format!("engram-no-claude-{}", Uuid::new_v4()));
    std::fs::create_dir(&dir).expect("create an empty folder");
    let path = dir.to_string_lossy().to_string();
    AgentProfile::new(
        "raw".into(),
        AgentLaunch::harness(
            "claude",
            crate::profile::AgentOutputFormat::Terminal,
            vec![],
        ),
        dir,
        vec![("PATH".into(), path)],
        false,
    )
}

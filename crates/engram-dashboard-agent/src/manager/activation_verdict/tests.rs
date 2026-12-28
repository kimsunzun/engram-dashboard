use std::sync::atomic::Ordering;

use super::super::launch_budget;
use super::super::tests::{
    agent_profile, bare_manager, link_epoch_fixture, put_live_session, put_session_with_link,
};
use super::*;
use crate::profile::{AgentLaunch, SpawnMode};
use crate::session_id::SessionId;
use crate::types::{CommandSpec, TerminalReason};

/// ★A delivered `Ready` finishes the decision **on the spot**★ — no window wait. A large backstop is given and the elapsed time measured; a decision that waits for time again is caught here.
#[test]
fn a_delivered_ready_ends_the_verdict_at_once() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 7);
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(LinkVerdict {
        epoch: 7,
        resolution: LinkResolution::Ready {
            notices: Vec::new(),
        },
    })
    .expect("deliver");

    let started = Instant::now();
    let verdict = manager.link_activation_verdict(id, 7, &rx, Duration::from_secs(6));
    let elapsed = started.elapsed();

    assert!(
        matches!(verdict, EarlyVerdict::Ready { .. }),
        "the delivered ready signal was not read as success — got {verdict:?}"
    );
    assert!(
        elapsed < Duration::from_secs(1),
        "the decision waited ({elapsed:?}) with an outcome already delivered — the ground of success is the signal, not elapsed time"
    );
}

/// ★A delivered failure comes **carrying its reason**★ — that text is the only entry of the classification (it is in neither tail).
#[test]
fn a_delivered_failure_carries_the_reason_to_the_classifier() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 3);
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(LinkVerdict {
        epoch: 3,
        resolution: LinkResolution::Failed {
            reason: "session/load: no conversation found with this session id".into(),
        },
    })
    .expect("deliver");

    let EarlyVerdict::LinkFailed { reason } =
        manager.link_activation_verdict(id, 3, &rx, Duration::from_secs(6))
    else {
        panic!("the delivered failure was not read as a failure");
    };
    assert_eq!(
        backend::resume_failure_kind(crate::backend::stand_in::harness_for(&codex_app_server_command()).expect("a test harness"), &reason, &crate::backend::CallCtx::capped()),
        Some(AgentFailureKind::NoConversationToResume),
        "the reason does not reach the classification — then the contextual default is stamped as the last failure instead of the cause"
    );
}

/// ★★Another incarnation's outcome is **dropped**★★ — the root of 「the cleanup of a collected incarnation kills the live successor」: without the marker the supervisor found it by id alone and an old
/// outcome became the new session's decision. A mismatch is dropped silently and the decision goes to the backstop **as if nothing happened**.
#[test]
fn a_verdict_from_another_incarnation_is_discarded() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 11);
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(LinkVerdict {
        epoch: 10,
        resolution: LinkResolution::Ready {
            notices: Vec::new(),
        },
    })
    .expect("deliver");

    let verdict = manager.link_activation_verdict(id, 11, &rx, Duration::from_millis(200));
    assert!(
        matches!(verdict, EarlyVerdict::LinkFailed { .. }),
        "a dead incarnation's outcome was used as this incarnation's decision — the cleanup after it kills a live session: got {verdict:?}"
    );
}

/// ★A delivered value **does not lose to the time limit**★ — defect ②: even with the backstop already expired, a value in the channel is the decision (the old shape read state, then time, and
/// **recorded a just-held connection as a failure**). The exact overlap cannot be made, so an expired limit stands in.
#[test]
fn a_delivered_resolution_outranks_an_expired_backstop() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 5);
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(LinkVerdict {
        epoch: 5,
        resolution: LinkResolution::Ready {
            notices: Vec::new(),
        },
    })
    .expect("deliver");

    let verdict = manager.link_activation_verdict(id, 5, &rx, Duration::ZERO);
    assert!(
        matches!(verdict, EarlyVerdict::Ready { .. }),
        "the time limit beat the delivery — a connection that just held is recorded as a failure and dies: got {verdict:?}"
    );
}

/// ★If nobody delivers, the backstop gives up★ — that outcome is not success.
#[test]
fn nothing_delivered_ends_at_the_backstop_as_a_failure() {
    let manager = bare_manager();
    let (id, _kills) = link_epoch_fixture(&manager, 1);
    let (_tx, rx) = std::sync::mpsc::channel();

    let verdict = manager.link_activation_verdict(id, 1, &rx, Duration::from_millis(150));
    assert!(
        matches!(verdict, EarlyVerdict::LinkFailed { .. }),
        "the connection produced no outcome but it fell to success — got {verdict:?}"
    );
}

/// ★A user kill reaches the terminal **without delivery** — not recorded as a resume failure★ (the link does not deliver the kill branch — `deliver_link`); measures the supervisor's terminal branch.
#[test]
fn a_user_kill_reaches_the_verdict_as_terminal_not_as_a_link_failure() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let (core, _kills) = put_session_with_link(&manager, id, 2);
    let (_tx, rx) = std::sync::mpsc::channel();
    core.finish(crate::types::TerminalReason::Killed);

    let verdict = manager.link_activation_verdict(id, 2, &rx, Duration::from_secs(6));
    assert!(
        matches!(
            verdict,
            EarlyVerdict::Terminal {
                status: AgentStatus::Killed,
                ..
            }
        ),
        "a user exit was read as a connection failure — then the user's cancellation is recorded as a resume failure and cleanup runs once more on top of it: got {verdict:?}"
    );
}

/// ★★A user kill **suppresses** delivery and the channel closes — not read as a failure★★: `deliver_link` suppresses **the message** but not **the channel disappearing** (the writer ends, the sending end
/// drops) while `session.kill()` is still in `child.kill()`/`wait()` and the state is `Exiting` (**not terminal**); state-only reading recorded the cancellation as a resume failure.
/// ★Made **deterministically**★: set the intent latch, go `Exiting`, then drop the sending end — the real kill path's states.
#[test]
fn a_kill_that_suppresses_delivery_is_not_read_as_a_link_failure() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let (_core, _kills) = put_session_with_link(&manager, id, 13);
    let session = manager
        .get_session(id)
        .expect("premise: the session is in the roster");

    // Exactly the two lines kill_agent passes before bringing the link down.
    session.set_intent(TerminationIntent::UserKill);
    let _ = session.enter_exiting();
    assert!(
        !matches!(
            session.status(),
            AgentStatus::Exited { .. } | AgentStatus::Killed | AgentStatus::Failed { .. }
        ),
        "premise: not terminal yet — that interval is exactly the window this entry measures"
    );

    // Suppressed delivery = the sending end drops without any message.
    let (tx, rx) = std::sync::mpsc::channel::<LinkVerdict>();
    drop(tx);

    let verdict = manager.link_activation_verdict(id, 13, &rx, Duration::from_secs(6));
    assert!(
        matches!(
            verdict,
            EarlyVerdict::Terminal {
                status: AgentStatus::Killed,
                ..
            }
        ),
        "a channel closed by the user's interrupt was read as a connection failure — then the user's cancellation is recorded as an activation failure and the suppression device does nothing: got {verdict:?}"
    );
}

/// ★★A queued `Ready` **cannot beat** the user's cancellation★★ (opposite sign of the sibling): else a dead agent is **reported as success** (`restore_one` `Resumed`, `activate_profile`
/// `Ok(info)`). ★Not widened to 「the terminal beats delivery」★ — dying by itself is 「a separate event」 (ADR-0201); only **a person's decided outcome** wins.
#[test]
fn a_queued_ready_does_not_outrank_a_user_cancellation() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let (_core, _kills) = put_session_with_link(&manager, id, 21);
    let session = manager
        .get_session(id)
        .expect("premise: the session is in the roster");

    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(LinkVerdict {
        epoch: 21,
        resolution: LinkResolution::Ready {
            notices: Vec::new(),
        },
    })
    .expect("deliver");
    // The user interrupts **after** the delivery stood in the queue.
    session.set_intent(TerminationIntent::UserKill);
    let _ = session.enter_exiting();

    let verdict = manager.link_activation_verdict(id, 21, &rx, Duration::from_secs(6));
    assert!(
        matches!(
            verdict,
            EarlyVerdict::Terminal {
                status: AgentStatus::Killed,
                ..
            }
        ),
        "a queued ready signal beat the user's cancellation — it reports an agent the user just turned off as success: got {verdict:?}"
    );
}

/// ★Even if the terminal outruns delivery, **the reason survives**★ — this link's failure text is in neither tail, and the peer exits in 41–51ms on a real refusal; dropping it would stamp the contextual default (early exit)
/// instead of the cause.
#[test]
fn a_terminal_verdict_still_carries_the_delivered_reason() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let (core, _kills) = put_session_with_link(&manager, id, 9);
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(LinkVerdict {
        epoch: 9,
        resolution: LinkResolution::Failed {
            reason: "session/load: no conversation found with this session id".into(),
        },
    })
    .expect("deliver");
    // The two tails are left **empty** — the real shape of a structured link (the refusal comes over stdout).
    core.finish(crate::types::TerminalReason::Exited { code: Some(1) });

    // ★Whichever branch it falls to, **the reason must be alive**★ — delivery vs terminal observation order is timing and pinning it would flicker; what is measured is 「does the cause reach the classification」.
    let verdict = manager.link_activation_verdict(id, 9, &rx, Duration::from_millis(300));
    let carried = match &verdict {
        EarlyVerdict::LinkFailed { reason } => reason.clone(),
        EarlyVerdict::Terminal { evidence, .. } => evidence.clone(),
        other => panic!("premise: observed as a failure — got {other:?}"),
    };
    assert_eq!(
        backend::resume_failure_kind(crate::backend::stand_in::harness_for(&codex_app_server_command()).expect("a test harness"), &carried, &crate::backend::CallCtx::capped()),
        Some(AgentFailureKind::NoConversationToResume),
        "the delivered reason did not get out of the decision — the contextual default (early exit) is stamped as the last failure instead of the cause: verdict={verdict:?}"
    );
}

fn codex_app_server_command() -> crate::profile::AgentLaunch {
    crate::profile::AgentLaunch::harness(
        "codex",
        crate::profile::AgentOutputFormat::StreamJson,
        vec![],
    )
}

fn claude_terminal_command() -> crate::profile::AgentLaunch {
    crate::profile::AgentLaunch::harness(
        "claude",
        crate::profile::AgentOutputFormat::Terminal,
        vec![],
    )
}

// ── ADR-0172: the decision also stands on **evidence**, not only death ────────────────────────────────

/// ★Regression net of the headline case★ — diagnostics already saying it failed settle at once even with the process alive: real claude for `--resume <empty sid>` **emits the diagnostic at +2.2s and dies at +6.4s**, and
/// the old death-only decision passed the 3s window, **decided success and cleared the earlier record**.
/// ★The clock is not asserted (no flaky recurrence)★: a **very long window** is given and only the outcome is read — a death-waiting implementation (this session never dies) runs to the window's end and emits
/// `Alive`, going red; no timing dependence.
#[test]
fn a_diagnosed_failure_settles_the_verdict_without_waiting_for_the_process_to_die() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let core = put_live_session(&manager, id, 1);
    // The seeding is done outside the assertion (avoiding action-in-assertion).
    core.push_diagnostic("No conversation found with session ID: 8b1c");

    // ★The window is much longer than production (3s)★: this session never dies by itself, so a death-waiting implementation runs to the window's end, emits `Alive` and the assertion goes red; a large value rules
    //   out "passing by hitting the deadline" (cost: a slow red on regression).
    let verdict = manager.early_activation_verdict(
        id,
        crate::backend::stand_in::harness_for(&claude_terminal_command()).expect("a test harness"),
        &launch_budget(),
        Duration::from_secs(30),
        LINK_RESOLUTION_BACKSTOP,
    );

    assert!(
        matches!(
            verdict,
            EarlyVerdict::Diagnosed(AgentFailureKind::NoConversationToResume)
        ),
        "if the diagnostics already said it, it does not wait for the corpse — got {:?}",
        match verdict {
            EarlyVerdict::Diagnosed(k) => format!("Diagnosed({k:?})"),
            EarlyVerdict::Alive =>
                "Alive (the old decision waiting only for death = regression)".into(),
            EarlyVerdict::Terminal { ref status, .. } => format!("Terminal({status:?})"),
            EarlyVerdict::LinkFailed { ref reason } => format!("LinkFailed({reason})"),
            EarlyVerdict::Ready { .. } => "Ready".into(),
        }
    );
    assert!(
        !matches!(
            manager.get_session(id).expect("the session is in the roster").status(),
            AgentStatus::Exited { .. } | AgentStatus::Killed | AgentStatus::Failed { .. }
        ),
        "at decision time this session must still be alive — if it died, this test is measuring the old branch"
    );
}

/// ★False-hit defense★ — with silent diagnostics a live session passes as holding; else an implementation emitting `Diagnosed` for any text would pass the test above and **stamp a successful resume as failure**
/// (ADR-0172 §Impact, fail-open).
#[test]
fn a_live_session_with_nothing_to_say_is_not_diagnosed() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let core = put_live_session(&manager, id, 1);
    // The seeding is done outside the assertion — unknown text is not something to settle.
    core.push_diagnostic("[DEBUG] loading plugins…");

    let verdict = manager.early_activation_verdict(
        id,
        crate::backend::stand_in::harness_for(&claude_terminal_command()).expect("a test harness"),
        &launch_budget(),
        Duration::from_millis(250),
        LINK_RESOLUTION_BACKSTOP,
    );

    assert!(
        matches!(verdict, EarlyVerdict::Alive),
        "unknown diagnostics do not block activation (fail-open) — got {}",
        match verdict {
            EarlyVerdict::Diagnosed(k) => format!("Diagnosed({k:?})"),
            EarlyVerdict::Alive => "Alive".into(),
            EarlyVerdict::Terminal { ref status, .. } => format!("Terminal({status:?})"),
            EarlyVerdict::LinkFailed { ref reason } => format!("LinkFailed({reason})"),
            EarlyVerdict::Ready { .. } => "Ready".into(),
        }
    );
}

/// A harness that could not answer the live classification (busy, late) has not settled the session — it stays `Alive`,
///   never `Diagnosed(Other)`, which would end a live resume (ADR-0441) — and the unanswered polls log one warning for
///   the activation, not one per poll.
#[test]
fn a_live_session_whose_harness_cannot_answer_is_not_diagnosed() {
    struct Unanswering(std::sync::atomic::AtomicUsize);
    impl AgentHarness for Unanswering {
        fn assigns_session_id(&self, _: &crate::profile::AgentLaunch) -> bool {
            false
        }
        fn can_resume_stored_session(&self, _: &crate::profile::AgentLaunch) -> bool {
            true
        }
        fn supports_control_channel(&self) -> bool {
            false
        }
        fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
            false
        }
        #[allow(clippy::too_many_arguments)]
        fn build_spec(
            &self,
            _: &crate::profile::AgentLaunch,
            _: SpawnMode,
            _: Option<SessionId>,
            _: Option<SessionId>,
            _: std::path::PathBuf,
            _: Vec<(String, String)>,
            _: Option<crate::types::ControlEndpoint>,
            _: &crate::launch::LaunchArtifacts,
            _: &CallCtx,
        ) -> Result<CommandSpec, crate::backend::HarnessCallError> {
            Err(crate::backend::HarnessCallError::Refused("unused".into()))
        }
        fn capabilities(&self, command: &crate::profile::AgentLaunch) -> crate::types::BackendCaps {
            crate::backend::stand_in::STAND_INS[0].capabilities(command)
        }
        fn resume_failure_kind(
            &self,
            _: &str,
            _: &CallCtx,
        ) -> Result<Option<AgentFailureKind>, crate::backend::HarnessCallError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Err(crate::backend::HarnessCallError::Unavailable("busy".into()))
        }
    }
    /// Counts the warnings logged on this thread.
    struct Warnings(Arc<std::sync::atomic::AtomicUsize>);
    impl tracing::Subscriber for Warnings {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            if *event.metadata().level() == tracing::Level::WARN {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let core = put_live_session(&manager, id, 1);
    core.push_diagnostic("No conversation found with session ID: 8b1c");

    let harness = Unanswering(std::sync::atomic::AtomicUsize::new(0));
    let warnings = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let verdict = crate::log_capture::with_subscriber(Warnings(warnings.clone()), || {
        manager.early_activation_verdict(
            id,
            &harness,
            &launch_budget(),
            Duration::from_millis(250),
            LINK_RESOLUTION_BACKSTOP,
        )
    });
    assert!(
        harness.0.load(Ordering::SeqCst) >= 2,
        "premise: the window polls more than once"
    );
    assert_eq!(
        warnings.load(Ordering::SeqCst),
        1,
        "one warning per activation"
    );

    assert!(
        matches!(verdict, EarlyVerdict::Alive),
        "an unanswered live classification is not a failure — got {}",
        match verdict {
            EarlyVerdict::Diagnosed(k) => format!("Diagnosed({k:?})"),
            EarlyVerdict::Alive => "Alive".into(),
            EarlyVerdict::Terminal { ref status, .. } => format!("Terminal({status:?})"),
            EarlyVerdict::LinkFailed { ref reason } => format!("LinkFailed({reason})"),
            EarlyVerdict::Ready { .. } => "Ready".into(),
        }
    );
}

/// ★A dead session's evidence includes **the diagnostic stream**★ — a structured session's console ring is empty and only stderr fills; missing it was defect (2) (stream-json is the default, so the classifier ran
/// blind for most agents).
#[test]
fn a_dead_sessions_diagnostic_stream_counts_as_evidence_too() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let core = put_live_session(&manager, id, 1);
    // The seeding is done outside the assertion — the console ring is left **empty** (the real shape of a structured session).
    core.push_diagnostic("No conversation found with session ID: 8b1c");
    core.finish(TerminalReason::Exited { code: Some(1) });

    let verdict = manager.early_activation_verdict(
        id,
        crate::backend::stand_in::harness_for(&claude_terminal_command()).expect("a test harness"),
        &launch_budget(),
        Duration::from_secs(5),
        LINK_RESOLUTION_BACKSTOP,
    );

    let evidence = match verdict {
        EarlyVerdict::Terminal { evidence, .. } => evidence,
        other => panic!(
            "premise: observed in a terminal state — got {}",
            match other {
                EarlyVerdict::Diagnosed(k) => format!("Diagnosed({k:?})"),
                EarlyVerdict::Alive => "Alive".into(),
                EarlyVerdict::LinkFailed { reason } => format!("LinkFailed({reason})"),
                EarlyVerdict::Ready { .. } => "Ready".into(),
                EarlyVerdict::Terminal { .. } => unreachable!(),
            }
        ),
    };
    assert_eq!(
        backend::resume_failure_kind(crate::backend::stand_in::harness_for(&claude_terminal_command()).expect("a test harness"), &evidence, &crate::backend::CallCtx::capped()),
        Some(AgentFailureKind::NoConversationToResume),
        "even with the console ring empty, stderr must set up the classification — got evidence {evidence:?}"
    );
}

/// ★Whether a dead session's output tail is readable — only a real process can say (ADR-0172)★: a session looked up again **inside** the polling loop is removed by the reaper right after `finish` (polling is 100ms), so
/// the tail is empty, classification always falls to the contextual default and 「no conversation to resume」 becomes **dead code** — invisible to a pure dispatch test.
#[cfg(windows)]
#[test]
fn early_verdict_captures_the_dead_sessions_output_tail() {
    use crate::failure::AgentFailureKind;

    // ★A batch file★: portable-pty `CommandBuilder` quotes `&`·`>` individually and breaks them through ConPTY (`tests/activation.rs` fixture); cmd parses a batch directly.
    // ★It lives briefly before dying (ping)★: the subject is reading the ring **after** the reaper removed it; dying at once could lose the first `get_session` race and go red for an unrelated reason.
    let uniq = uuid::Uuid::new_v4();
    let batch = std::env::temp_dir().join(format!("engram-tail-probe-{uniq}.cmd"));
    std::fs::write(
        &batch,
        "@echo off\r\necho No conversation found with session ID: 8b1c\r\nping -n 2 127.0.0.1 >nul\r\nexit /b 1\r\n",
    )
    .expect("batch write");

    let manager = bare_manager();
    let mut draft = agent_profile(&std::env::temp_dir().to_string_lossy(), Some("tail-probe"));
    draft.command = AgentLaunch::Program {
        program: "cmd.exe".into(),
        args: vec!["/c".into(), batch.to_string_lossy().to_string()],
    };
    let profile = manager.try_create_agent(draft).expect("register");
    manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("spawn")
        .into_started()
        .expect("this call actually launches (not a duplicate request)");

    // ★A shell profile, so the diagnostic buffer is empty (the PTY merges stderr into the console)★ — the evidence here is solely **the console tail**, which this test measures.
    let EarlyVerdict::Terminal { status, evidence } = manager.early_activation_verdict(
        profile.id,
        crate::backend::stand_in::harness_for(&claude_terminal_command()).expect("a test harness"),
        &launch_budget(),
        Duration::from_secs(10),
        LINK_RESOLUTION_BACKSTOP,
    ) else {
        panic!("this batch dies immediately (premise)")
    };
    assert!(
        matches!(
            status,
            AgentStatus::Exited { .. } | AgentStatus::Failed { .. } | AgentStatus::Killed
        ),
        "premise: observed in a terminal state — got {status:?}"
    );
    assert!(
        evidence.contains("No conversation found"),
        "the tail must be readable even after the reaper collected the session — if empty, the classification is always the contextual default. got {evidence:?}"
    );
    // That tail actually continues into the classification (claude vocabulary — runs only dispatch without a real claude).
    assert_eq!(
        backend::resume_failure_kind(
            crate::backend::stand_in::harness_for(&claude_terminal_command())
                .expect("a test harness"),
            &evidence,
            &crate::backend::CallCtx::capped()
        ),
        Some(AgentFailureKind::NoConversationToResume),
        "the tail read from the real session must be classified as no conversation to resume"
    );

    let _ = std::fs::remove_file(&batch);
}

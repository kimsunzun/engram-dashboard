use std::sync::{Arc, Mutex};

use uuid::Uuid;

use super::super::spawn::SpawnReservation;
use super::super::tests::{
    bare_manager, bare_manager_with_control, claude_profile_that_cannot_launch, create,
    manager_sources, manager_sources_without, put_retire_probe, put_session_with_link,
    scripted_manager, squashed_production_body, CallLog, LoggingControl, Unavailable,
};
use super::*;
use crate::profile::scripted_store::{Outcome, FAILURES};
use crate::profile::AgentLaunch;
use crate::session_id::SessionId;

/// ★★A Fresh success returns **the state after waiting** — not the spawn-time snapshot★★: `info` is `Running` from right after launch; now stale by up to the backstop, so an agent dead in between would be told alive
/// (WS `Spawned`) and **mail would go to a corpse**. The Resume sibling does the same in `activate_profile`. ★Measured in the source★: running needs a link whose agent dies between ready and the lookup.
#[test]
fn a_fresh_success_reports_the_state_after_the_wait_not_the_spawn_snapshot() {
    let ready = fresh_arm(
        "EarlyVerdict::Ready { notices } =>",
        "EarlyVerdict::LinkFailed",
    );
    assert!(
        ready.contains("self.agent_info_by_id(profile.id)"),
        "the success branch returns the spawn-time snapshot as is — a `Running` stale by the backstop goes to the caller: {ready}"
    );
    assert!(
        ready.contains("AgentStatus::Exited { code: None }"),
        "it does not lower the state when the lookup missed — then a collected session is reported as alive: {ready}"
    );
}

/// ★★The cleanup of a failed activation reaches **only that incarnation**★★ — defect ①: it arrives as late as the decision, and without the marker it would kill **the healthy successor just launched**.
#[test]
fn a_stale_teardown_never_touches_a_live_successor() {
    let manager = bare_manager();
    let id = AgentId::new_v4();
    let (_core, kills) = put_session_with_link(&manager, id, 42);

    // The dead incarnation's (41) cleanup arrives late — what is in the roster now is 42.
    manager.tear_down_failed_activation(id, 41);
    assert_eq!(
        *kills.lock().expect("shutdowns poisoned"),
        0,
        "the dead incarnation's cleanup killed the live successor"
    );

    // Its own incarnation's cleanup runs as is (with only the assertion above, 「doing nothing」 would also pass).
    manager.tear_down_failed_activation(id, 42);
    assert_eq!(
        *kills.lock().expect("shutdowns poisoned"),
        1,
        "its own incarnation's cleanup did not run — the failed session remains with nobody collecting it"
    );
}

#[test]
fn a_failed_activation_teardown_announces_retirement_first_and_only_to_its_own_incarnation() {
    let log: CallLog = Arc::new(Mutex::new(Vec::new()));
    let manager = bare_manager_with_control(Arc::new(LoggingControl(log.clone())));
    let id = AgentId::new_v4();
    let _ = put_retire_probe(&manager, id, 42, &log);

    manager.tear_down_failed_activation(id, 41);
    assert!(
        log.lock().expect("log poisoned").is_empty(),
        "the dead incarnation's cleanup gave the live successor a retreat notice — that marker cannot be undone"
    );

    manager.tear_down_failed_activation(id, 42);
    assert_eq!(
        *log.lock().expect("log poisoned"),
        vec!["begin_retire", "revoke", "exiting", "shutdown"],
        "its own incarnation's cleanup does not start with the retreat notice"
    );
}

/// ★★An activation without an outcome yet is not answered 「running」★★ — where two callers split: on a connection-declaring link a second activation getting `Ok` would **hold different facts** from the
/// first once it fails and collects the incarnation. ★The interval is made by holding the reservation directly★ (`LinkWatch` does exactly this). ★The control group is the point★: without a reservation the same
/// combination must still answer 「running」, else 「always refuse」 passes and breaks ADR-0082's reactivation guard.
#[test]
fn an_unresolved_activation_is_not_reported_to_a_second_caller_as_running() {
    let manager = bare_manager();
    let profile = create(
        &manager,
        "C:/still-establishing",
        Some("still-establishing"),
    );
    let id = profile.id;
    // The incarnation the first request put on the roster.
    let (_core, _kills) = put_session_with_link(&manager, id, 4);

    let settled = manager.activate_profile(&profile, SpawnMode::Fresh);
    assert_eq!(
        settled.as_ref().ok().map(|i| i.id),
        Some(id),
        "premise: an incarnation with an outcome answers running as is (ADR-0082 reactivation guard)"
    );

    // That interval where the first request waits for the outcome — `LinkWatch` holds the reservation.
    let _held = SpawnReservation::reserve(manager.spawning.clone(), id, ReservationHolder::Launch)
        .expect("reservation");
    let during = manager.activate_profile(&profile, SpawnMode::Fresh);
    assert!(
        during.is_err(),
        "answered running for an incarnation whose connection has not stood yet — if the first request decides it a failure and collects it, this caller ends up holding as alive an agent about to die under it: got {:?}",
        during.map(|i| i.id)
    );
}

// ── A launch that loses the reservation to a working-folder change (ADR-0386) ──
// The tests hold the working-folder reservation directly — there is no production test hook.

fn hold_working_folder(manager: &AgentManager, id: AgentId) -> SpawnReservation {
    SpawnReservation::reserve(
        manager.spawning.clone(),
        id,
        ReservationHolder::WorkingFolder,
    )
    .expect("reserve")
}

fn last_failure_of(manager: &AgentManager, id: AgentId) -> Option<AgentFailureKind> {
    manager.agent_snapshot(id).and_then(|p| p.last_failure)
}

/// An earlier failure the refused launch must leave as it is — neither recorded over nor cleared (ADR-0172). A kind
/// only a resume that came up and then exited records: no path that refuses before the spawn writes it, so a record
/// site that writes anything for the refusal (`SpawnFailed` from the default arm, or `Other`) changes it.
const EARLIER: AgentFailureKind = AgentFailureKind::EarlyExitAfterResume;

fn seed_earlier_failure(manager: &AgentManager, id: AgentId) {
    assert!(manager
        .profiles
        .set_last_failure(id, None, Some(EARLIER), None));
}

/// ★An unavailable harness fails the wake with its reason and records it — never a silent fresh start★ (ADR-0082 ·
/// ADR-0441): every activation entry (caller activation, the wake-mode question, boot restore) answers the reason, the
/// entry's last failure is recorded and nothing launches.
#[test]
fn an_unavailable_harness_fails_the_wake_with_its_reason_and_records_it() {
    use crate::harness_lookup::HarnessUnavailable;
    for unavailable in [
        HarnessUnavailable::Unknown,
        HarnessUnavailable::Loading,
        HarnessUnavailable::Untrusted,
        HarnessUnavailable::Error("bad manifest".into()),
        HarnessUnavailable::Disabled("3 traps".into()),
    ] {
        let manager = bare_manager().with_harnesses(Arc::new(Unavailable(unavailable.clone())));
        let mut profile = claude_profile_that_cannot_launch();
        profile.backend_session_id = Some(SessionId::from(Uuid::new_v4()));
        manager.profiles.upsert(profile.clone());
        let reason = format!("agent harness 'claude' unavailable: {unavailable}");

        for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
            seed_earlier_failure(&manager, profile.id);
            let err = manager
                .activate_profile(&profile, mode)
                .expect_err("an unavailable harness");
            assert_eq!(
                err.to_string(),
                PtyError::SpawnFailed(reason.clone()).to_string(),
                "{mode:?}"
            );
            assert_eq!(
                last_failure_of(&manager, profile.id),
                Some(AgentFailureKind::SpawnFailed),
                "{unavailable:?} {mode:?}: recorded"
            );
        }
        seed_earlier_failure(&manager, profile.id);
        assert!(
            manager
                .activation_mode(&profile, false, &launch_budget())
                .is_err(),
            "{unavailable:?}"
        );
        assert_eq!(
            last_failure_of(&manager, profile.id),
            Some(AgentFailureKind::SpawnFailed)
        );
        match manager.restore_one(&profile) {
            RestoreOutcome::Failed { reason: got } => {
                assert_eq!(got, PtyError::SpawnFailed(reason.clone()).to_string())
            }
            other => panic!("{unavailable:?}: {other:?}"),
        }
        assert!(
            manager.list_agents().is_empty(),
            "{unavailable:?}: nothing launched"
        );
        let _ = std::fs::remove_dir(&profile.cwd);
    }
}

/// A wake that ends at its harness drops the rows an earlier refusal kept: they are not why it failed — every activation entry.
// ADR-0583
#[test]
fn a_wake_of_an_unavailable_harness_drops_the_rows_of_an_earlier_refusal() {
    type Entry = fn(&AgentManager, &AgentProfile);
    let entries: [(&str, Entry); 4] = [
        ("fresh", |m, p| {
            assert!(m.activate_profile(p, SpawnMode::Fresh).is_err());
        }),
        ("resume", |m, p| {
            assert!(m.activate_profile(p, SpawnMode::Resume).is_err());
        }),
        ("wake mode", |m, p| {
            assert!(m.activation_mode(p, false, &launch_budget()).is_err());
        }),
        ("restore", |m, p| {
            let outcome = m.restore_one(p);
            assert!(matches!(outcome, RestoreOutcome::Failed { .. }));
        }),
    ];
    let manager = bare_manager().with_harnesses(Arc::new(Unavailable(
        crate::harness_lookup::HarnessUnavailable::Unknown,
    )));
    let profile = claude_profile_that_cannot_launch();
    manager.profiles.upsert(profile.clone());
    let row = crate::launch::working_folder_row(&profile.cwd, "missing").unwrap();
    for (entry, wake) in entries {
        assert!(manager.profiles.set_last_refusal(
            profile.id,
            None,
            AgentFailureKind::Other,
            None,
            vec![row.clone()]
        ));

        wake(&manager, &profile);

        let after = manager.profiles.get(profile.id).unwrap();
        assert!(after.last_refusal.is_empty(), "{entry}");
        assert_eq!(
            after.last_failure,
            Some(AgentFailureKind::SpawnFailed),
            "{entry}"
        );
    }
    let _ = std::fs::remove_dir(&profile.cwd);
}

/// The wake mode asks the harness: a resumable harness with a stored id resumes, an explicit resume resumes, a
/// `Program` launch (no lookup) starts fresh.
#[test]
fn the_wake_mode_asks_the_harness_and_an_explicit_resume_wins() {
    let manager = bare_manager();
    let mut claude = claude_profile_that_cannot_launch();
    assert_eq!(
        manager
            .activation_mode(&claude, false, &launch_budget())
            .unwrap(),
        SpawnMode::Fresh
    );
    claude.backend_session_id = Some(SessionId::from(Uuid::new_v4()));
    assert_eq!(
        manager
            .activation_mode(&claude, false, &launch_budget())
            .unwrap(),
        SpawnMode::Resume
    );
    let mut program = claude.clone();
    program.command = AgentLaunch::program("cmd.exe", vec![]);
    let none = manager.with_harnesses(Arc::new(Unavailable(
        crate::harness_lookup::HarnessUnavailable::Unknown,
    )));
    assert_eq!(
        none.activation_mode(&program, false, &launch_budget())
            .unwrap(),
        SpawnMode::Fresh,
        "a program launch never asks the registry"
    );
    assert_eq!(
        none.activation_mode(&program, true, &launch_budget())
            .unwrap(),
        SpawnMode::Resume
    );
    let _ = std::fs::remove_dir(&claude.cwd);
}

/// The caller activation's in-flight check answers the working-folder variant for both modes — nothing launched,
/// nothing recorded.
#[test]
fn an_activation_during_a_working_folder_change_is_refused_and_records_nothing() {
    let manager = bare_manager();
    let mut profile = claude_profile_that_cannot_launch();
    profile.backend_session_id = Some(SessionId::from(Uuid::new_v4()));
    manager.profiles.upsert(profile.clone());
    seed_earlier_failure(&manager, profile.id);
    let _held = hold_working_folder(&manager, profile.id);

    for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
        let err = manager
            .activate_profile(&profile, mode)
            .expect_err("the working folder is being changed");
        assert!(
            matches!(err, PtyError::WorkingFolderChanging),
            "{mode:?}: {err}"
        );
    }
    assert!(manager.list_agents().is_empty(), "nothing launched");
    assert_eq!(last_failure_of(&manager, profile.id), Some(EARLIER));
    let _ = std::fs::remove_dir(&profile.cwd);
}

/// Past the in-flight check (the spawn verbs and boot restore go straight to the reservation) the reserve branch
/// answers the variant, and neither record site writes a last failure — Fresh through `spawn_fresh_settled`
/// (`note_spawn_result`), Resume through `resume_no_fallback`, which records before it tests `refused_before_spawn`.
/// Boot restore reports both as `Failed`.
#[test]
fn a_launch_losing_the_reservation_to_a_working_folder_change_records_no_last_failure() {
    let manager = bare_manager();
    let fresh = claude_profile_that_cannot_launch();
    manager.profiles.upsert(fresh.clone());
    let mut resume = claude_profile_that_cannot_launch();
    resume.backend_session_id = Some(SessionId::from(Uuid::new_v4()));
    manager.profiles.upsert(resume.clone());
    seed_earlier_failure(&manager, fresh.id);
    seed_earlier_failure(&manager, resume.id);
    let _fresh_held = hold_working_folder(&manager, fresh.id);
    let _resume_held = hold_working_folder(&manager, resume.id);

    assert!(matches!(
        manager.spawn_agent(&fresh, SpawnMode::Fresh),
        Err(PtyError::WorkingFolderChanging)
    ));
    assert!(matches!(
        manager.spawn_fresh_settled(
            &manager.resolve_harness(&fresh, &launch_budget()).unwrap(),
            &fresh,
            Entry::Caller,
        ),
        Err(PtyError::WorkingFolderChanging)
    ));
    assert!(matches!(
        manager.resume_no_fallback(
            &manager.resolve_harness(&resume, &launch_budget()).unwrap(),
            &resume,
            Entry::Caller,
        ),
        Err(PtyError::WorkingFolderChanging)
    ));
    for p in [&fresh, &resume] {
        match manager.restore_one(p) {
            RestoreOutcome::Failed { reason } => assert!(
                reason.contains("working folder is being changed"),
                "{reason}"
            ),
            other => panic!("boot restore reported {other:?}"),
        }
        assert_eq!(last_failure_of(&manager, p.id), Some(EARLIER), "{}", p.id);
    }
    assert!(manager.list_agents().is_empty(), "nothing launched");
    let _ = std::fs::remove_dir(&fresh.cwd);
    let _ = std::fs::remove_dir(&resume.cwd);
}

/// A launch losing to another launch keeps today's answers — the caller activation's in-flight `SpawnFailed`, the
/// spawn verb's `Moot(None)`, boot restore's `Started` — and records nothing.
#[test]
fn a_launch_losing_to_another_launch_keeps_the_double_start_answers() {
    let manager = bare_manager();
    let profile = claude_profile_that_cannot_launch();
    manager.profiles.upsert(profile.clone());
    seed_earlier_failure(&manager, profile.id);
    let _held = SpawnReservation::reserve(
        manager.spawning.clone(),
        profile.id,
        ReservationHolder::Launch,
    )
    .expect("reserve");

    assert!(matches!(
        manager.activate_profile(&profile, SpawnMode::Fresh),
        Err(PtyError::SpawnFailed(_))
    ));
    assert!(matches!(
        manager.spawn_agent(&profile, SpawnMode::Fresh),
        Ok(SpawnOutcome::Moot(None))
    ));
    assert!(matches!(
        manager.restore_one(&profile),
        RestoreOutcome::Started
    ));
    assert_eq!(last_failure_of(&manager, profile.id), Some(EARLIER));
    let _ = std::fs::remove_dir(&profile.cwd);
}

/// Cuts out from the production section only the body of one branch of `spawn_fresh_settled`.
fn fresh_arm(start: &str, end: &str) -> String {
    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");
    let body = production
        .split("fn spawn_fresh_settled(")
        .nth(1)
        .expect("`spawn_fresh_settled` body")
        .split("pub fn restore_all(")
        .next()
        .expect("up to the next function");
    let i = body.find(start).unwrap_or_else(|| {
        panic!("the `{start}` branch is missing — this entry's premise is stale")
    });
    let rest = &body[i..];
    let j = rest
        .find(end)
        .unwrap_or_else(|| panic!("`{end}` is not after it — this entry's premise is stale"));
    rest[..j].to_string()
}

/// ★★A Fresh spawn also claims success only after seeing the connection outcome★★, in **both entries**. ★Measured in the source★: running needs a real agent process that refuses the new session; a regression is
/// **a silent ownerless state** (Running, all input refused, nobody collecting). Both entries: a boot restore that falls behind opens the hole for every chat profile without a resume handle.
#[test]
fn both_fresh_entrances_settle_the_link_before_reporting_success() {
    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");

    let settling = production
        .split("fn spawn_fresh_settled(")
        .nth(1)
        .expect("`spawn_fresh_settled` body")
        .split("pub fn restore_all(")
        .next()
        .expect("up to the next function");
    assert!(
        settling.contains("self.link_activation_verdict("),
        "the Fresh branch does not look at the connection outcome — a refused handshake has no owner: {settling}"
    );
    assert!(
        settling.contains("self.note_spawn_result("),
        "the old record path of links without a connection axis (claude · shell) disappeared — that path is outside this change's scope"
    );

    let activate =
        squashed_production_body("pub fn activate_profile(", "fn note_activation_result(");
    assert!(
        activate.contains(
            "self.activate_through(profile,mode,delivery,Entry::Caller,&launch_budget())"
        ),
        "manual activation does not carry the caller entry into the activation body: {activate}"
    );
    assert!(
        activate.contains("self.spawn_fresh_settled(&harness,profile,entry)"),
        "the Fresh branch of manual activation went back to a verb that does not run the decision, or does not carry the received entry: {activate}"
    );

    let restore = squashed_production_body("fn restore_one(", "fn resume_no_fallback(");
    assert!(
        restore.contains(
            "self.spawn_fresh_settled(&harness,profile,Entry::Internal)"
        ),
        "the non-resume branch of boot restore went back to a verb that does not run the decision, or does not carry the internal entry: {restore}"
    );

    // ★The two entries pass **different entry values** to **the same verb** (ADR-0291 E3)★ — per-entry launch copies would bring back 「the decision splits per entry and one falls behind」 (ADR-0082 · ADR-0201 · ADR-0202).
    assert!(
        activate.contains(".resume_no_fallback(&harness,profile,entry)"),
        "the resume branch of manual activation does not carry the received entry: {activate}"
    );
    assert!(
        restore.contains(".resume_no_fallback(&harness,profile,Entry::Internal)"),
        "the resume branch of boot restore does not carry the internal entry: {restore}"
    );
    let spawn_agent =
        squashed_production_body("pub fn spawn_agent(", "fn spawn_agent_watching_link(");
    assert!(
        spawn_agent.contains("self.spawn_agent_watching_link(&harness,profile,mode,Entry::AdHoc)"),
        "the instant creation entry does not carry the ad-hoc entry: {spawn_agent}"
    );
    for (name, body) in [
        ("activate_profile", activate.as_str()),
        ("spawn_agent", spawn_agent.as_str()),
    ] {
        assert!(
            !body.contains("Entry::Internal"),
            "the entry with a caller `{name}` carries the internal entry — even on a save refusal memory changes and it answers that it changed"
        );
    }
    assert_eq!(
        production.matches("fn spawn_agent_watching_link(").count(),
        1,
        "there are two or more shared launch bodies — per-entry copies split the decision"
    );
    // ADR-0348: the create entrance is the Fresh activation path, not a third spawn body.
    let create = squashed_production_body("pub fn create_and_activate(", "fn assign_new_name(");
    assert!(
        create.contains(
            "self.activate_through(profile,SpawnMode::Fresh,delivery,Entry::Create(still),&launch_budget())"
        ),
        "the create entrance does not run the Fresh activation path with its guarded entry: {create}"
    );
    assert!(
        !create.contains("spawn_agent"),
        "the create entrance reaches a spawn verb directly — it skips the link verdict: {create}"
    );
    // The two verbs pass the received value as is, and the shared body uses that value to choose the entry of ① registration · ③ clearing.
    let fresh = squashed_production_body("fn spawn_fresh_settled(", "pub fn restore_all(");
    assert!(
        fresh.contains("self.spawn_agent_watching_link(harness,profile,SpawnMode::Fresh,entry)"),
        "the Fresh verb does not pass the received entry: {fresh}"
    );
    let resume =
        squashed_production_body("fn resume_no_fallback(", "fn tear_down_failed_activation(");
    for call in [
        "self.spawn_fresh_settled(harness,profile,entry)",
        "self.spawn_agent_watching_link(harness,profile,SpawnMode::Resume,entry)",
    ] {
        assert!(
            resume.contains(call),
            "the resume verb does not pass the received entry (`{call}`)"
        );
    }
    let body = squashed_production_body("fn spawn_agent_watching_link(", "fn spawn_session(");
    for call in [
        "self.register_for_spawn(profile,entry)?;",
        "entry.release_session_id(&self.profiles,profile.id)",
    ] {
        assert!(
            body.contains(call),
            "the shared body does not choose the registry entry by the entry value (`{call}`)"
        );
    }

    assert_eq!(
        production.matches("self.note_spawn_result(").count(),
        1,
        "the callers of the record settled by one spawn grew — that verb is only for links **without** a connection axis, and calling it where there is one is exactly the evidence destruction ADR-0202 blocks"
    );
}

/// ★Fresh's optimistic success does not clear 「the last failure」 either★ (ADR-0202) — as the Resume sibling; Fresh used to read launch as success and clear the earlier record.
#[test]
fn a_fresh_success_does_not_clear_the_failure_record() {
    let ready = fresh_arm(
        "EarlyVerdict::Ready { notices } =>",
        "EarlyVerdict::LinkFailed",
    );
    assert!(
        !ready.contains("note_activation_result"),
        "the Fresh success branch touches the last failure — this decision observes only up to being ready to take input, so erasing old failure evidence with it is an irreversible loss: {ready}"
    );
}

/// ★Both `Ready` arms hand the link's run notices to the reply★ (ADR-0420) — `spawn_fresh_settled` and
/// `resume_no_fallback` each call `with_run_notices` with the verdict's `notices`. ★Measured in the source★: running
/// it needs a real chat agent behind the activation entrance; deleting either call leaves `notices` unused (only a
/// warning), so the run notices would silently stop reaching the reply on that entrance.
#[test]
fn both_ready_arms_hand_the_run_notices_to_the_reply() {
    let squash = |s: String| s.split_whitespace().collect::<String>();
    let call = "Self::with_run_notices(profile.id,launched,notices)";
    let fresh = squash(fresh_arm(
        "EarlyVerdict::Ready { notices } =>",
        "EarlyVerdict::LinkFailed",
    ));
    assert!(
        fresh.contains(call),
        "the Fresh `Ready` arm does not pass the run notices on: {fresh}"
    );
    let resume = squash(resume_arm(
        "EarlyVerdict::Ready { notices } => {",
        "EarlyVerdict::Alive => {",
    ));
    assert!(
        resume.contains(call),
        "the resume `Ready` arm does not pass the run notices on: {resume}"
    );
}

/// ★The Fresh failure branch also does **cleanup first, record later**★ (as the Resume sibling): the record takes the profile mutex, and the reversed order **never kills the child** if it is held; the cleanup must
/// carry the incarnation marker or it kills the live successor.
#[test]
fn a_failed_fresh_link_tears_down_before_it_records() {
    let arm = fresh_arm(
        "EarlyVerdict::LinkFailed { reason } => {",
        "EarlyVerdict::Terminal {",
    );
    let teardown = arm
        .find("tear_down_failed_activation")
        .expect("the Fresh connection failure branch does not call the cleanup — nobody collects the failed session");
    let record = arm
        .find("note_activation_result")
        .expect("the Fresh connection failure branch does not record the failure — the evidence remains nowhere");
    assert!(
        teardown < record,
        "the record precedes the cleanup — if the profile mutex is held, the child never dies: {arm}"
    );
    assert!(
        arm.contains("tear_down_failed_activation(profile.id, incarnation)"),
        "the cleanup is called without the incarnation marker — if another incarnation stood in between, it kills the live successor: {arm}"
    );
}

/// ★A launch that fails after its process started carries no notices out, so no caller records them★ — the
/// fingerprint is recorded at one door, fed only by success returns.
///
/// Why in source: the link verdicts (`LinkFailed` · `Ready`) need a real agent process on the link, which the harness lacks.
/// The non-link post-start failure (an early exit in the resume window) is run in `tests/activation.rs`.
// ADR-0341
// TRD S25 §1-5 「Notices once per agent」
#[test]
fn a_post_start_failure_drops_the_launch_notices_in_source() {
    assert!(
        fresh_arm("EarlyVerdict::Ready { notices } =>", "EarlyVerdict::LinkFailed").contains("launched"),
        "the fresh success no longer carries the notices — the premise of the checks below is stale"
    );
    for (start, end) in [
        (
            "EarlyVerdict::LinkFailed { reason } => {",
            "EarlyVerdict::Terminal {",
        ),
        (
            "EarlyVerdict::Terminal { status, evidence } => {",
            "other =>",
        ),
    ] {
        let arm = fresh_arm(start, end);
        assert!(
            !arm.contains("launched"),
            "a failed fresh arm hands the notices on: {arm}"
        );
    }
    for (start, end) in [
        (
            "EarlyVerdict::Terminal { status, evidence } => {",
            "EarlyVerdict::Diagnosed(kind) => {",
        ),
        (
            "EarlyVerdict::Diagnosed(kind) => {",
            "EarlyVerdict::LinkFailed { reason } => {",
        ),
        (
            "EarlyVerdict::LinkFailed { reason } => {",
            "EarlyVerdict::Ready { notices } => {",
        ),
    ] {
        let arm = resume_arm(start, end);
        assert!(
            !arm.contains("launched"),
            "a failed resume arm hands the notices on: {arm}"
        );
    }
    assert!(resume_arm(
        "EarlyVerdict::Ready { notices } => {",
        "EarlyVerdict::Alive => {"
    )
    .contains("launched"));

    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");
    assert_eq!(
        production.matches(".record_notice_fingerprint(").count(),
        1,
        "a second door records the fingerprint"
    );
    assert_eq!(
        manager_sources_without("manager/preparing.rs")
            .matches("self.deliver_notices(")
            .count(),
        2,
        "the record is reached from other than the two `activate_profile_reporting` successes"
    );
}

/// Cuts out from the production section only the body of one branch of `resume_no_fallback`.
fn resume_arm(start: &str, end: &str) -> String {
    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");
    let body = production
        .split("fn resume_no_fallback(")
        .nth(1)
        .expect("`resume_no_fallback` body")
        .split("fn tear_down_failed_activation(")
        .next()
        .expect("up to the next function");
    let i = body.find(start).unwrap_or_else(|| {
        panic!("the `{start}` branch is missing — this entry's premise is stale")
    });
    let rest = &body[i..];
    let j = rest
        .find(end)
        .unwrap_or_else(|| panic!("`{end}` is not after it — this entry's premise is stale"));
    rest[..j].to_string()
}

/// ★An optimistic success **does not clear** 「the last failure」★ — half the original defect. ★Measured in the source★: the clearing is **one** `note_activation_result(.., None)` call; the outcome
/// is run on a ready link in `manager/acp_launch/tests.rs`. A regression is **silent evidence loss**. ★The `Alive` branch must **keep** that call★ (claude's path, out of scope) — measuring both also catches overstepping.
#[test]
fn an_optimistic_success_does_not_clear_the_failure_record() {
    let ready = resume_arm(
        "EarlyVerdict::Ready { notices } => {",
        "EarlyVerdict::Alive => {",
    );
    assert!(
        !ready.contains("note_activation_result"),
        "the optimistic success branch touches the last failure — this decision observes only up to being ready to take input, so erasing old failure evidence with it is an irreversible loss: {ready}"
    );

    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");
    let body = production
        .split("fn resume_no_fallback(")
        .nth(1)
        .expect("body");
    let alive = &body[body
        .find("EarlyVerdict::Alive => {")
        .expect("the `Alive` branch")..];
    assert!(
        alive.contains("note_activation_result(profile.id, Some(spawned.epoch), None)"),
        "the clearing of links without a connection axis (claude) was removed too — this decision's scope is only links declaring a connection"
    );
}

/// TRD 11a (7): a started process ends the record of the kept refusal **before** the link verdict, in the Fresh and the Resume
/// verb — so a link that never answers does not hold it up. Measured in the source; the outcome on a ready link is run in
/// `manager/acp_launch/tests.rs`, without a link in `tests/activation.rs`.
// ADR-0202
// ADR-0583
#[test]
fn a_started_process_ends_the_refusal_before_the_link_verdict() {
    let fresh = squashed_production_body("fn spawn_fresh_settled(", "pub fn restore_all(");
    let resume =
        squashed_production_body("fn resume_no_fallback(", "fn tear_down_failed_activation(");
    for (verb, body, end) in [
        (
            "spawn_fresh_settled",
            &fresh,
            "self.profiles.end_last_refusal(profile.id,Some(info.epoch))",
        ),
        (
            "resume_no_fallback",
            &resume,
            "self.profiles.end_last_refusal(profile.id,Some(spawned.epoch))",
        ),
    ] {
        let ended = body
            .find(end)
            .unwrap_or_else(|| panic!("{verb} does not end the refusal when a process starts"));
        let verdict = body
            .find("self.link_activation_verdict(")
            .unwrap_or_else(|| {
                panic!("{verb} has no link verdict — this entry's premise is stale")
            });
        assert!(
            ended < verdict,
            "{verb} ends the refusal after the link verdict — it stays until the link answers"
        );
    }
}

/// ★The failure branch does **cleanup first, record later**★ — reversed, the record's profile mutex (possibly held across the session id record's disk write) turns the stall into **「never kills the child」**,
/// disabling the backstop. ★The cleanup must carry **the incarnation marker**★ or it kills the live successor (defect ①).
#[test]
fn the_failed_activation_arm_tears_down_before_it_records() {
    let arm = resume_arm(
        "EarlyVerdict::LinkFailed { reason } => {",
        "EarlyVerdict::Ready { notices } => {",
    );
    let teardown = arm
        .find("tear_down_failed_activation")
        .expect("the connection failure branch does not call the cleanup — nobody collects the failed session");
    let record = arm
        .find("note_activation_result")
        .expect("the connection failure branch does not record the failure");
    assert!(
        teardown < record,
        "the record precedes the cleanup — if the profile mutex is held, the child never dies: {arm}"
    );
    assert!(
        arm.contains("tear_down_failed_activation(profile.id, spawned.epoch)"),
        "the cleanup is called without the incarnation marker — if another incarnation stood in between, it kills the live successor: {arm}"
    );
}

// ── ADR-0172: a duplicate request is not an error but 「nothing to do」, and changes nothing ────────────

/// ★A request to an entry already launching — made **deterministically** by holding the reservation★ (no thread race). Checks: an outcome, not an error · the caller can tell 「I did not launch it」 · **neither record
/// nor clear** (the earlier value stays).
#[test]
fn a_request_that_arrives_while_another_spawn_is_in_flight_is_moot_and_changes_nothing() {
    use crate::failure::AgentFailureKind;

    let manager = bare_manager();
    let profile = create(&manager, "C:/moot-in-flight", Some("moot-in-flight"));
    let id = profile.id;
    // The seeding is done outside the assertion (avoiding action-in-assertion).
    let seeded = manager.profiles.set_last_failure(
        id,
        None,
        Some(AgentFailureKind::NoConversationToResume),
        None,
    );
    assert!(seeded, "premise: the seed actually changes the value");

    // The very situation of another request in progress — held without releasing.
    let _held = SpawnReservation::reserve(manager.spawning.clone(), id, ReservationHolder::Launch)
        .expect("the reservation can be taken");

    let outcome = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .err()
        .map(|e| e.to_string());
    assert!(
        outcome.is_some(),
        "the winner has not yet put it on the roster, so there is no session to return — NotFound is the honest answer"
    );
    assert!(
        manager.list_agents().is_empty(),
        "this request did not launch a process"
    );
    assert_eq!(
        manager.agent_snapshot(id).and_then(|p| p.last_failure),
        Some(AgentFailureKind::NoConversationToResume),
        "there was nothing to do, so it neither records nor clears"
    );
}

/// ★A request to an entry already up — with a real process★. It differs from the sibling above by having **a session to return**, so the caller gets that agent's information even on moot.
#[cfg(windows)]
#[test]
fn a_request_for_an_already_running_agent_is_moot_and_returns_the_live_session() {
    use crate::failure::AgentFailureKind;

    let manager = bare_manager();
    let profile = create(
        &manager,
        &std::env::temp_dir().to_string_lossy(),
        Some("moot-live"),
    );
    let id = profile.id;
    let first = manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("first spawn");
    assert!(
        first.started(),
        "premise: the first request actually launched"
    );

    // Plant a record on the live agent and see that the duplicate request does not touch it.
    // The seeding is done outside the assertion (avoiding action-in-assertion).
    let seeded = manager.profiles.set_last_failure(
        id,
        None,
        Some(AgentFailureKind::EarlyExitAfterResume),
        None,
    );
    assert!(seeded, "premise: the seed actually changes the value");

    let again = manager
        .spawn_agent(&profile, SpawnMode::Fresh)
        .expect("a duplicate request is not an error");
    assert!(!again.started(), "this call launched nothing");
    assert_eq!(
        again.into_info().map(|i| i.id),
        Some(id),
        "even moot returns the live session information"
    );
    assert_eq!(
        manager.agent_snapshot(id).and_then(|p| p.last_failure),
        Some(AgentFailureKind::EarlyExitAfterResume),
        "there was nothing to do, so neither record nor clear"
    );
    assert_eq!(
        manager.list_agents().len(),
        1,
        "there is still one incarnation"
    );

    manager.kill_agent(id).ok();
}

/// When activation holds it clears at once (ADR-0172 decision 4 amended); the axes stay separate — a record must be attachable again to a running entry so the screen's 「running wins」 has a place. ★In-crate★: seeding
/// needs `set_last_failure`, which is `pub(crate)` (the compiler guards the single-write-point boundary).
#[cfg(windows)]
#[test]
fn a_successful_activation_clears_the_last_failure_but_the_axis_stays_separate() {
    use crate::failure::AgentFailureKind;

    let manager = bare_manager();
    let profile = create(
        &manager,
        &std::env::temp_dir().to_string_lossy(),
        Some("clear-on-success"),
    );
    let id = profile.id;
    // The seeding is done outside the assertion (avoiding action-in-assertion).
    let seeded = manager.profiles.set_last_failure(
        id,
        None,
        Some(AgentFailureKind::NoConversationToResume),
        None,
    );
    assert!(seeded, "premise: the seed actually changes the value");

    let info = manager
        .activate_profile(&profile, SpawnMode::Fresh)
        .expect("activation succeeds");
    assert!(
        !matches!(
            info.status,
            AgentStatus::Failed { .. } | AgentStatus::Killed | AgentStatus::Exited { .. }
        ),
        "premise: this session is alive — got {:?}",
        info.status
    );
    assert_eq!(
        manager.agent_snapshot(id).and_then(|p| p.last_failure),
        None,
        "activation held, so it must clear"
    );

    // Axis independence — merged into the state enum, this combination could not be expressed. Seeding is outside the assertion (no action-in-assertion).
    let seeded = manager.profiles.set_last_failure(
        id,
        Some(info.epoch),
        Some(AgentFailureKind::SpawnFailed),
        None,
    );
    assert!(seeded, "premise: the seed actually changes the value");
    assert!(
        manager.list_agents().iter().any(|a| a.id == id),
        "still in the live roster"
    );
    assert_eq!(
        manager.agent_snapshot(id).and_then(|p| p.last_failure),
        Some(AgentFailureKind::SpawnFailed),
        "the running + last failure combination is expressed"
    );

    manager.kill_agent(id).ok();
}

/// One activation, one launch budget: [`launch_budget`] is the launch reply bound from now; the activation entries start
/// it once (a wake through [`AgentManager::activate_profile_reporting`], a create through
/// [`AgentManager::create_and_activate`], [`AgentManager::spawn_agent`], boot restore)
/// or take the caller's ([`AgentManager::activation_mode`] · [`AgentManager::activate_profile_within`]), and every
/// harness call of that activation — the resolve, the spawn body, the resume-failure classification — answers within
/// that same one. Pinned in the source: a fresh budget or the shorter call cap anywhere below the entries fails here.
// ADR-0360
// ADR-0441
#[test]
fn one_activation_runs_its_harness_calls_on_one_launch_budget() {
    let bound = Duration::from_secs(crate::types::LAUNCH_REPLY_BOUND_SECS);
    assert!(
        bound > crate::backend::CALL_CAP,
        "the premise: the budget is longer than the call cap"
    );
    let before = Instant::now();
    let ctx = launch_budget();
    let after = Instant::now();
    assert!(
        ctx.deadline() >= before + bound && ctx.deadline() <= after + bound,
        "the deadline is the launch reply bound from now"
    );

    let src = manager_sources();
    let production = src.split("mod tests {").next().expect("production section");
    assert!(
        !production.contains("CallCtx::capped()"),
        "a launch fell back to the call cap"
    );
    // Exactly the four entries that start a budget of their own.
    for (start, end) in [
        (
            "pub fn activate_profile_reporting(",
            "pub fn activate_profile_within(",
        ),
        ("pub fn create_and_activate(", "fn assign_new_name("),
        ("pub fn spawn_agent(", "fn spawn_agent_watching_link("),
        ("fn restore_one(", "fn resume_no_fallback("),
    ] {
        assert!(
            squashed_production_body(start, end).contains("&launch_budget()"),
            "{start} starts no launch budget"
        );
    }
    assert_eq!(
        manager_sources_without("manager/preparing.rs")
            .matches("launch_budget()")
            .count(),
        5,
        "a launch budget is started somewhere other than the definition and the four entries"
    );
    // Everything below the entries takes the budget it is handed.
    for (start, end, call) in [
        (
            "fn resolve_harness(",
            "fn resolve_for_activation(",
            "crate::harness_lookup::resolve(self.harnesses.as_ref(),&profile.command,call)",
        ),
        (
            "fn resolve_for_activation(",
            "pub fn activation_mode(",
            "self.resolve_harness(profile,call)",
        ),
        (
            "pub fn activation_mode(",
            "pub fn activate_profile(",
            "self.resolve_for_activation(profile,call)",
        ),
        (
            "pub fn activate_profile_within(",
            "fn note_activation_result(",
            "self.resolve_for_activation(profile,call)",
        ),
        (
            "fn spawn_agent_watching_link(",
            "fn spawn_session(",
            "letcall=harness.call;",
        ),
        (
            "fn ensure_registered(",
            "fn register_for_spawn(",
            "self.check_before_create(scope,profile,call)?;",
        ),
        (
            "fn resume_no_fallback(",
            "fn tear_down_failed_activation(",
            "resume_failure_kind(harness.harness(),&reason,&harness.call)",
        ),
        (
            "fn resume_no_fallback(",
            "fn tear_down_failed_activation(",
            "resume_failure_kind(harness.harness(),&evidence,&harness.call)",
        ),
        (
            "fn resume_no_fallback(",
            "fn tear_down_failed_activation(",
            "self.early_activation_verdict(profile.id,harness.harness(),&harness.call,",
        ),
        (
            "fn early_activation_verdict(",
            "fn link_activation_verdict(",
            "resume_failure_kind(harness,&session.diagnostic_tail(),call)",
        ),
    ] {
        let body = squashed_production_body(start, end);
        assert!(
            body.contains(call),
            "{start} does not use the budget it is handed: {body}"
        );
        assert!(
            !body.contains("launch_budget()"),
            "{start} starts a second, independent budget"
        );
    }
}

// E3 · D8 — the entry value of the launch path.

/// ★Same verb, different entry — boot restore launches, manual wake-up refuses (E3)★: under the same save failure boot restore applies the pre-launch change to memory + dirty and launches (the post-launch `auto_restore`
/// raise and the reaper's lowering are internal, in memory); manual activation's save `Err` does not launch and returns `PtyError::Store` with roster and dirty unchanged. ★Real process★: `Started` and the post-launch raise pass
/// only a real spawn.
#[cfg(windows)]
#[test]
fn boot_restore_starts_through_a_failing_store_while_a_manual_wake_refuses() {
    for failure in [
        Outcome::FailsIo,
        Outcome::Refuses(crate::profile::Refusal::Newer { found: 2 }),
    ] {
        let (manager, store) = scripted_manager();
        let profile = create(
            &manager,
            &std::env::temp_dir().to_string_lossy(),
            Some("restore-e3"),
        );
        store.set(failure);

        // The snapshot carries one field different from the roster — that field shows whether the registration (①) was applied.
        let mut restored = profile.clone();
        restored.name = "restored-snapshot".into();
        let outcome = manager.restore_one(&restored);

        assert!(
            matches!(outcome, RestoreOutcome::Started),
            "{failure:?}: {outcome:?}"
        );
        let mem = manager.agent_snapshot(profile.id).expect("in the roster");
        assert_eq!(
            mem.name, "restored-snapshot",
            "{failure:?}: the registration stood in memory"
        );
        assert!(
            mem.auto_restore,
            "{failure:?}: the post-launch raise stood in memory"
        );
        assert!(manager.profiles.is_dirty(), "{failure:?}");
        assert_eq!(
            store.disk(profile.id).map(|p| p.name),
            Some(profile.name.clone()),
            "{failure:?}: the disk is unchanged"
        );

        manager.kill_agent(profile.id).expect("a live session");
        let lowered = (0..250).any(|_| {
            let reaped = manager.list_agents().is_empty()
                && manager
                    .agent_snapshot(profile.id)
                    .is_some_and(|p| !p.auto_restore);
            if !reaped {
                std::thread::sleep(Duration::from_millis(20));
            }
            reaped
        });
        assert!(
            lowered,
            "{failure:?}: the reaper's lowering must stand in memory"
        );
        assert!(manager.profiles.is_dirty(), "{failure:?}");

        let mut woken = profile.clone();
        woken.name = "woken-snapshot".into();
        let err = manager
            .activate_profile(&woken, SpawnMode::Fresh)
            .expect_err("the caller entry stops on a save failure");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert_eq!(
            manager.agent_snapshot(profile.id).map(|p| p.name),
            Some("restored-snapshot".to_string()),
            "{failure:?}: in-memory roster unchanged"
        );
        assert!(
            manager.list_agents().is_empty(),
            "{failure:?}: did not launch"
        );
        assert!(
            manager.profiles.is_dirty(),
            "{failure:?}: the refused request does not clear the pending change"
        );
    }
}

/// ★A resume activation also returns the save `Err` in its original form (caller entry)★ — folded into the restore report as `PtyError::SpawnFailed`, the bus could not tell a save refusal from other failures. Both a
/// resume with a handle and one without (new-conversation branch); the launch stops at registration (①), no process. The copy carries
/// one field different from the roster, because a registration with nothing to save is not refused.
#[test]
fn a_resume_activation_returns_the_store_error_unflattened() {
    for failure in FAILURES {
        for stored in [Some(Uuid::new_v4()), None] {
            let (manager, store) = scripted_manager();
            let mut profile = claude_profile_that_cannot_launch();
            profile.backend_session_id = stored.map(SessionId::from);
            manager.profiles.upsert(profile.clone());
            store.set(failure);
            let mut woken = profile.clone();
            woken.name = "woken-snapshot".into();

            let err = manager
                .activate_profile(&woken, SpawnMode::Resume)
                .expect_err("the caller entry stops on a save failure");

            assert!(
                matches!(err, PtyError::Store(_)),
                "{failure:?} · handle {stored:?}: {err}"
            );
            assert!(
                manager.list_agents().is_empty(),
                "{failure:?} · handle {stored:?}: did not launch"
            );
            assert_eq!(
                manager
                    .agent_snapshot(profile.id)
                    .and_then(|p| p.backend_session_id),
                stored.map(SessionId::from),
                "{failure:?}: in-memory roster unchanged"
            );
            assert_eq!(
                manager
                    .agent_snapshot(profile.id)
                    .and_then(|p| p.last_failure),
                Some(AgentFailureKind::Other),
                "{failure:?} · handle {stored:?}: records the failure before returning the original (E2) — as other, not as a launch \
                 failure"
            );
            assert!(!manager.profiles.is_dirty(), "{failure:?}");
            let _ = std::fs::remove_dir(&profile.cwd);
        }
    }
}

/// ★The save `Err` of a new-conversation activation is also recorded as 「other」★ — no process open was tried, so not `SpawnFailed` (executable · permission). The launch stops at registration (①), whose copy differs from the roster in one field.
// ADR-0291 R17
#[test]
fn a_fresh_activation_the_store_refuses_records_other_not_spawn_failed() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        let profile = claude_profile_that_cannot_launch();
        manager.profiles.upsert(profile.clone());
        store.set(failure);
        let mut woken = profile.clone();
        woken.name = "woken-snapshot".into();

        let err = manager
            .activate_profile(&woken, SpawnMode::Fresh)
            .expect_err("the caller entry stops on a save failure");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        assert_eq!(
            manager
                .agent_snapshot(profile.id)
                .and_then(|p| p.last_failure),
            Some(AgentFailureKind::Other),
            "{failure:?}"
        );
        assert!(
            manager.list_agents().is_empty(),
            "{failure:?}: did not launch"
        );
        let _ = std::fs::remove_dir(&profile.cwd);
    }
}

/// A manual wake-up with nothing to save asks the store nothing, so a store that cannot be written does not refuse it: the launch goes on
/// to open the process, which is where this profile fails.
// ADR-0291 R17 (E3)
#[test]
fn an_unchanged_activation_on_a_store_that_refuses_gets_as_far_as_the_process() {
    for failure in FAILURES {
        for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
            let (manager, store) = scripted_manager();
            let profile = claude_profile_that_cannot_launch();
            manager.profiles.upsert(profile.clone());
            let before = store.attempts();
            store.set(failure);

            let err = manager
                .activate_profile(&profile, mode)
                .expect_err("no process can be opened");

            assert!(
                matches!(err, PtyError::SpawnFailed(_)),
                "{failure:?} · {mode:?}: {err}"
            );
            assert_ne!(
                manager.agent_snapshot(profile.id).map(|p| p.epoch),
                Some(profile.epoch),
                "{failure:?} · {mode:?}: past the registration — read as deleted, it would stop there with the same error kind"
            );
            assert_eq!(store.attempts(), before, "{failure:?} · {mode:?}");
            assert!(!manager.profiles.is_dirty(), "{failure:?} · {mode:?}");
            let _ = std::fs::remove_dir(&profile.cwd);
        }
    }
}

/// ★Partial success of the caller entry is not reverted (D8)★ — if ③ (session id clearing) save is `Err` after ① (registration) saved, the registration stays, the field keeps the old handle, and it does not launch
/// (stops at ③, no process).
/// An on-the-spot creation's registration is a single insert — a just-inserted id is not merged.
#[test]
fn a_caller_spawn_whose_release_save_fails_keeps_the_registration_and_the_old_handle() {
    for failure in FAILURES {
        let (manager, store) = scripted_manager();
        let old = Uuid::new_v4();
        let mut profile = claude_profile_that_cannot_launch();
        profile.display_name = Some("d8".into());
        profile.backend_session_id = Some(SessionId::from(old));
        store.script(&[Outcome::Saves], failure);

        let err = manager
            .spawn_agent(&profile, SpawnMode::Fresh)
            .expect_err("stops on the save failure of the session id clearing");

        assert!(matches!(err, PtyError::Store(_)), "{failure:?}: {err}");
        let mem = manager
            .agent_snapshot(profile.id)
            .expect("the registration is not reverted");
        assert_eq!(
            mem.backend_session_id,
            Some(SessionId::from(old)),
            "{failure:?}: the clearing was not applied, so the old handle remains"
        );
        assert!(mem.old_session_ids.is_empty(), "{failure:?}");
        assert_ne!(
            mem.epoch, profile.epoch,
            "{failure:?}: the new incarnation marker remains in memory"
        );
        assert!(
            manager.list_agents().is_empty(),
            "{failure:?}: did not launch"
        );
        assert!(!manager.profiles.is_dirty(), "{failure:?}");
        assert_eq!(
            store.attempts(),
            2,
            "{failure:?}: only the two saves of registration · clearing"
        );
        assert_eq!(
            store.disk(profile.id).and_then(|p| p.backend_session_id),
            Some(SessionId::from(old)),
            "{failure:?}: the registration was saved"
        );
        let _ = std::fs::remove_dir(&profile.cwd);
    }
}

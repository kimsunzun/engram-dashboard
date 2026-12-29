//! Pending requests and the questions the peer state raises — over fake trust operations, a fake dialog and a manual clock.

use std::sync::mpsc::Receiver;

use engram_dashboard_platform::approval::ApprovalAnswer;
use engram_dashboard_transport::testing::ManualClock;

use super::*;
use crate::ask_user::fakes::{
    eventually, next_dialog, no_dialog, FakeApp, FakeDialogs, FakeLanguage, Shown,
};
use crate::ask_user::Question;
use crate::ask_user::{NoAppRoute, AGENT_PAUSE, DIALOG_RATE};
use crate::link::peer::testing::{pc, source, FakeOps};
use crate::link::peer::trusted::{Helper, ListRefusal, Permission};

mod being_applied;
mod on_the_queue;

struct Rig {
    approvals: Arc<Approvals>,
    ops: Arc<FakeOps>,
    dialogs: Arc<FakeDialogs>,
    shown: Receiver<Shown>,
    clock: Arc<ManualClock>,
}

fn rig_with_app(app: Arc<dyn AppRoute>) -> Rig {
    let ops = Arc::new(FakeOps::default());
    let (dialogs, shown) = FakeDialogs::new();
    let clock = Arc::new(ManualClock::new());
    let approvals = Approvals::start(
        source(ops.clone()),
        dialogs.clone(),
        app,
        Arc::new(FakeLanguage::default()),
        clock.clone(),
        &crate::ask_user::fakes::runtime(),
    );
    Rig {
        approvals,
        ops,
        dialogs,
        shown,
        clock,
    }
}

fn rig() -> Rig {
    rig_with_app(Arc::new(NoAppRoute))
}

fn agent(id: &str) -> Requester {
    Requester {
        id: id.to_string(),
        name: Some("lead".to_string()),
    }
}

fn add(byte: u8, name: &str) -> Change {
    Change::Add(TrustedPeer {
        id: pc(byte),
        name: name.to_string(),
        address: None,
        permission: Permission::Mail,
    })
}

/// ADR-0394 d4 · d6: an agent's request waits, the dialog says who asks and what it allows — the agent quoted with its id prefix, the
///   other PC's full ID grouped, no short fingerprint — and the dialog's approve applies it.
#[test]
fn an_agent_request_is_asked_in_the_dialog_and_its_approval_applies_it() {
    let rig = rig();
    let requested = rig
        .approvals
        .request(add(0x11, "office"), agent("0123456789abcdef"))
        .unwrap();
    assert!(!requested.existing);
    assert_eq!(
        rig.ops.calls(),
        Vec::<String>::new(),
        "nothing applied before the human answers"
    );
    let pending = rig.approvals.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, requested.id);
    assert_eq!(pending[0].kind, Kind::Add);
    assert_eq!(pending[0].expires_in, Some(REQUEST_TTL));

    let shown = next_dialog(&rig.shown);
    assert_eq!(
        shown.heading,
        "Agent \u{201C}lead\u{201D} wants to add a PC"
    );
    assert!(
        shown.body.contains("Agent: 01234567… · \"lead\""),
        "the system-written id comes first: {}",
        shown.body
    );
    assert!(
        shown.body.contains(&pc(0x11).grouped()),
        "the full grouped ID: {}",
        shown.body
    );
    assert!(shown.body.contains("PC name: \"office\""), "{}", shown.body);
    assert!(
        shown.body.contains(&format!("Request: {}", requested.id)),
        "{}",
        shown.body
    );
    assert_eq!(shown.labels, ["Allow", "Deny"], "two answers (ADR-0549)");

    shown.answer(ApprovalAnswer::Approve);
    eventually("the approval was applied", || {
        rig.ops.calls() == ["add office"]
    });
    assert!(
        rig.approvals.pending().is_empty(),
        "the request was consumed"
    );
}

/// Every answer consumes the request before applying it: a second answer finds nothing, and the dialog showing it is dismissed.
#[test]
fn an_answer_consumes_the_request_and_a_second_one_is_ignored() {
    let rig = rig();
    let requested = rig
        .approvals
        .request(add(0x11, "office"), agent("a1"))
        .unwrap();
    let _shown = next_dialog(&rig.shown);

    let answered = rig
        .approvals
        .answer(&requested.id, Decision::Approve, None)
        .unwrap();
    assert_eq!(answered, Answered::Applied(Applied::Done));
    assert_eq!(rig.ops.calls(), ["add office"]);
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::Approve, None),
        Err(NoRequest::Unknown)
    );
    assert_eq!(rig.ops.calls(), ["add office"], "applied once");
    eventually("the dialog left open was dismissed", || {
        rig.dialogs.dismissed() == 1
    });
}

#[test]
fn a_request_expires_after_a_day_and_a_late_answer_is_ignored() {
    let rig = rig();
    let requested = rig
        .approvals
        .request(add(0x11, "office"), agent("a1"))
        .unwrap();
    let _shown = next_dialog(&rig.shown);
    rig.clock.advance(REQUEST_TTL - Duration::from_secs(1));
    rig.approvals.expire();
    assert_eq!(rig.approvals.pending().len(), 1, "not yet");

    rig.clock.advance(Duration::from_secs(1));
    rig.approvals.expire();
    assert!(rig.approvals.pending().is_empty());
    eventually("the expired request's dialog was dismissed", || {
        rig.dialogs.dismissed() == 1
    });
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::Approve, None),
        Err(NoRequest::Unknown)
    );
    assert!(rig.ops.calls().is_empty());
}

#[test]
fn at_most_eight_requests_wait_and_an_identical_one_is_not_added_twice() {
    let rig = rig();
    let first = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let again = rig.approvals.request(add(1, "pc1"), agent("a2")).unwrap();
    assert_eq!(
        again,
        Requested {
            id: first.id.clone(),
            existing: true,
            waits_for_ready: false,
        }
    );
    for byte in 2..=MAX_PENDING as u8 {
        rig.approvals
            .request(add(byte, &format!("pc{byte}")), agent("a1"))
            .unwrap();
    }
    assert_eq!(rig.approvals.pending().len(), MAX_PENDING);
    assert_eq!(
        rig.approvals
            .request(add(0x40, "one-too-many"), agent("a1")),
        Err(Refusal::Full)
    );
}

/// ADR-0467 d1 · d2: a deny records nothing for that agent — the same request asked again at once is recorded and listed, and the
///   dialog shows it only once the per-kind rate allows (the denied one's showing charged it).
#[test]
fn a_denied_request_asked_again_is_recorded_at_once_and_shown_after_the_kind_rate() {
    let rig = rig();
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    next_dialog(&rig.shown).answer(ApprovalAnswer::Deny);
    eventually("the deny was taken", || rig.approvals.pending().is_empty());

    let again = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    assert!(!again.existing, "a new request, not the denied one");
    let listed: Vec<String> = rig.approvals.pending().into_iter().map(|r| r.id).collect();
    assert_eq!(listed, [again.id.clone()], "listed at once");
    // The checkpoint: a request of another kind, asked after it on the same frozen clock, is the dialog the worker shows — the
    //   dialog shows the oldest question it may show, so the add being skipped proves its kind's rate held it back.
    let other = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let skipped_to = next_dialog(&rig.shown);
    assert!(
        skipped_to.body.contains(&format!("Request: {}", other.id)),
        "the add waits out its kind's rate: {}",
        skipped_to.body
    );
    skipped_to.answer(ApprovalAnswer::Deny);
    eventually("the other kind's deny was taken", || {
        rig.approvals.pending().len() == 1
    });

    rig.clock.advance(DIALOG_RATE);
    rig.approvals.route_changed();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.body.contains(&format!("Request: {}", again.id)),
        "{}",
        shown.body
    );
    assert!(rig.ops.calls().is_empty(), "a deny applies nothing");
}

/// `peer.deny --stop_asking true` refuses that agent's gated calls for the rest of the run and drops its other requests.
#[test]
fn deny_and_stop_refuses_that_agent_for_the_run() {
    let rig = rig();
    let first = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    rig.approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let other = rig.approvals.request(add(2, "pc2"), agent("a2")).unwrap();

    rig.approvals
        .answer(&first.id, Decision::DenyAndStop, None)
        .unwrap();
    let left: Vec<String> = rig.approvals.pending().into_iter().map(|r| r.id).collect();
    assert_eq!(left, [other.id], "only the other agent's request stays");
    rig.clock.advance(REQUEST_TTL);
    assert_eq!(
        rig.approvals.request(Change::RegenerateKey, agent("a1")),
        Err(Refusal::Stopped)
    );
}

/// Best-effort origin: after a remote mail reached the agent this run, its request names that PC.
#[test]
fn a_request_after_remote_mail_names_the_origin_pc() {
    let rig = rig();
    rig.approvals.note_mail_from("a1", "home");
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let pending = rig.approvals.pending();
    assert_eq!(pending[0].origin.as_deref(), Some("home"));
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.body.contains("It asks after mail from PC \"home\"."),
        "{}",
        shown.body
    );

    rig.approvals.request(add(2, "pc2"), agent("a2")).unwrap();
    assert_eq!(
        rig.approvals.pending()[1].origin,
        None,
        "another agent got no remote mail"
    );
}

/// While several wait, the dialog answers only the one it shows.
#[test]
fn a_dialog_answer_applies_only_to_the_request_shown() {
    let rig = rig();
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let first = next_dialog(&rig.shown);
    let second = rig.approvals.request(add(2, "pc2"), agent("a1")).unwrap();
    first.answer(ApprovalAnswer::Approve);
    eventually("the shown request was applied", || {
        rig.ops.calls() == ["add pc1"]
    });
    let left: Vec<String> = rig.approvals.pending().into_iter().map(|r| r.id).collect();
    assert_eq!(left, [second.id]);
}

/// The question stays in the app while its UI is built; there the human answers by id.
#[test]
fn with_the_app_showing_the_slot_the_request_waits_there() {
    let app = Arc::new(FakeApp::default());
    app.set_present(true);
    let rig = rig_with_app(app.clone());
    let requested = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    no_dialog(&rig.shown);
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::Done))
    );
    app.set_present(false);
    rig.approvals.route_changed();
    no_dialog(&rig.shown);
}

/// The request the seam shows in the app now, by request id.
fn popup_of(rig: &Rig) -> Option<String> {
    rig.approvals
        .pending()
        .into_iter()
        .find(|row| row.popup)
        .map(|row| row.id)
}

/// ADR-0586 decision 7: a request that came after the popup is not of its set — it is listed but is no popup for a minute after the answer;
///   then it becomes the popup and the change signal rings, so the app hears of it without any request or answer.
#[test]
fn a_request_made_while_a_popup_stands_is_listed_but_not_popped_for_a_minute() {
    let app = Arc::new(FakeApp::default());
    app.set_present(true);
    let rig = rig_with_app(app);
    let first = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    eventually("the first is the popup", || {
        popup_of(&rig) == Some(first.id.clone())
    });
    let second = rig.approvals.request(add(2, "pc2"), agent("a1")).unwrap();
    rig.approvals
        .answer(&first.id, Decision::Deny, None)
        .unwrap();
    eventually("the seam passed over the answer", || {
        rig.approvals.ask.app_settled()
    });
    let rows: Vec<(String, bool)> = rig
        .approvals
        .pending()
        .into_iter()
        .map(|row| (row.id, row.popup))
        .collect();
    assert_eq!(rows, [(second.id.clone(), false)], "listed, not popped");

    let mut changes = rig.approvals.changes();
    changes.borrow_and_update();
    rig.clock.advance(AGENT_PAUSE);
    eventually("the change signal rang", || changes.has_changed().unwrap());
    assert_eq!(popup_of(&rig), Some(second.id));
    assert!(rig.dialogs.asked() == 0, "no dialog on the app route");
}

/// No desktop: the request waits until the app answers it or it expires.
#[test]
fn without_a_desktop_a_request_waits_until_it_expires() {
    let rig = rig();
    rig.dialogs.without_desktop();
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    eventually("the dialog was tried", || rig.dialogs.asked() == 1);
    assert_eq!(rig.approvals.pending().len(), 1);
    rig.clock.advance(REQUEST_TTL);
    assert!(rig.approvals.pending().is_empty());
}

/// ADR-0394 d7 · ADR-0389: a list changed outside Engram raises the accept question (every entry with its full ID, the network
///   settings); accepting re-signs it; a state that no longer needs it withdraws it.
#[test]
fn a_changed_list_raises_the_accept_question_and_accepting_applies_it() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::ListChangedOutside;
        state.peers.push(TrustedPeer {
            id: pc(0x22),
            name: "laptop".to_string(),
            address: Some("10.0.0.5:47120".parse().unwrap()),
            permission: Permission::Mail,
        });
    });
    rig.approvals.sync_state(&rig.ops.snapshot());
    rig.approvals.sync_state(&rig.ops.snapshot());
    let pending = rig.approvals.pending();
    assert_eq!(pending.len(), 1, "asked once");
    assert_eq!(pending[0].kind, Kind::AcceptList);
    assert_eq!(pending[0].agent, None);
    assert_eq!(
        pending[0].expires_in, None,
        "stands while the state needs it"
    );

    let shown = &pending[0].text;
    assert_eq!(shown.heading, "The PC list was changed outside Engram");
    assert!(shown.body.contains(&pc(0x22).grouped()), "{}", shown.body);
    assert!(shown.body.contains("PC name: \"laptop\""), "{}", shown.body);
    assert!(
        shown
            .body
            .contains("Relay server: off (kept: n0's public servers (default))"),
        "{}",
        shown.body
    );
    assert_eq!(approve_the_one(&rig), Answered::Applied(Applied::Done));
    assert_eq!(rig.ops.calls(), ["acceptList"]);

    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.approvals.pending().is_empty(), "ready — nothing to ask");
}

#[test]
fn a_question_the_state_no_longer_needs_is_withdrawn() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = PeerStatus::ListCorrupt("bad".to_string()));
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert_eq!(next_dialog(&rig.shown).heading, "The PC list is damaged.");
    rig.ops.with(|state| state.status = PeerStatus::Ready);
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.approvals.pending().is_empty());
    eventually("its dialog was dismissed", || rig.dialogs.dismissed() == 1);
}

/// ADR-0549 d6 · ADR-0467 d5: "Later" puts the accept question off for 10 min — it stays listed, marked, and is no popup — and then the same
///   request is asked again; "not this run" silences it until the daemon restarts.
#[test]
fn a_question_put_off_stays_listed_and_is_asked_again_when_its_hold_ends() {
    let rig = rig_with_app(app_present());
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.approvals.sync();
    let id = rig.approvals.pending()[0].id.clone();
    eventually("it is the popup", || popup_of(&rig) == Some(id.clone()));
    rig.approvals.answer(&id, Decision::Deny, None).unwrap();
    let listed = || -> Vec<(String, Option<PutOff>)> {
        app_settled(&rig);
        rig.approvals
            .pending()
            .into_iter()
            .map(|row| (row.id, row.put_off))
            .collect()
    };
    let later = [(id.clone(), Some(PutOff::Later))];
    assert_eq!(listed(), later);

    rig.clock.advance(Duration::from_secs(10 * 60 - 1));
    rig.approvals.sync();
    assert_eq!(
        listed(),
        later,
        "still put off a second before the hold ends"
    );
    assert_eq!(popup_of(&rig), None, "no popup while it is put off");

    rig.clock.advance(Duration::from_secs(1));
    rig.approvals.sync();
    assert_eq!(listed(), [(id.clone(), None)], "the mark goes");
    assert_eq!(popup_of(&rig), Some(id.clone()), "asked again");
    assert!(rig.ops.calls().is_empty(), "a deny leaves the feature off");

    rig.approvals
        .answer(&id, Decision::DenyAndStop, None)
        .unwrap();
    rig.clock.advance(REQUEST_TTL);
    rig.approvals.sync();
    assert_eq!(listed(), [(id, Some(PutOff::Run))]);
    assert_eq!(popup_of(&rig), None, "not again this run");
}

fn app_present() -> Arc<FakeApp> {
    let app = Arc::new(FakeApp::default());
    app.set_present(true);
    app
}

/// The app picker has passed over every change so far.
fn app_settled(rig: &Rig) {
    eventually("the app picker passed over every change", || {
        rig.approvals.ask.app_settled()
    });
}

fn status_of_kind(kind: Kind) -> PeerStatus {
    match kind {
        Kind::Adopt => PeerStatus::AdoptOrFresh {
            machines: vec!["m-a".to_string(), "m-b".to_string()],
        },
        _ => PeerStatus::ListChangedOutside,
    }
}

/// ADR-0586 d3: each no to a system question leaves it listed, silent on both routes, and it can still be answered — also with the yes.
#[test]
fn a_no_silences_a_system_question_and_never_unlists_it() {
    for (kind, no, put_off, applied) in [
        (
            Kind::AcceptList,
            Decision::Deny,
            PutOff::Later,
            "acceptList",
        ),
        (
            Kind::AcceptList,
            Decision::DenyAndStop,
            PutOff::Run,
            "acceptList",
        ),
        (Kind::Adopt, Decision::Deny, PutOff::Run, "adopt m-a"),
        (Kind::Adopt, Decision::DenyAndStop, PutOff::Run, "adopt m-a"),
    ] {
        let rig = rig_with_app(app_present());
        rig.ops.with(|state| state.status = status_of_kind(kind));
        rig.approvals.sync();
        let popup = rig.approvals.pending().remove(0);
        eventually("it is the popup", || {
            popup_of(&rig) == Some(popup.id.clone())
        });
        assert_eq!(
            rig.approvals
                .answer(&popup.id, no, Some(popup.presentation)),
            Ok(Answered::PutOff(put_off))
        );
        rig.approvals.sync();
        app_settled(&rig);
        let rows = rig.approvals.pending();
        assert_eq!(rows.len(), 1, "{kind:?} {no:?}");
        let row = &rows[0];
        assert_eq!(
            (&row.id, row.put_off, row.popup, row.waits_for_ready),
            (&popup.id, Some(put_off), false, false)
        );
        assert_ne!(row.presentation, popup.presentation);

        assert_eq!(approve_the_one(&rig), Answered::Applied(Applied::Done));
        assert_eq!(rig.ops.calls(), [applied]);
        rig.approvals.sync();
        assert!(rig.approvals.pending().is_empty(), "the state ended");
    }
}

/// An answer that comes late from a dialog whose question was put off in the app accepts nothing — the question listed now is another
///   asking, not the one that dialog shows.
#[test]
fn a_stale_dialog_cannot_answer_a_question_put_off_since() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.approvals.sync_state(&rig.ops.snapshot());
    let row = rig.approvals.pending()[0].id.clone();
    let asked = lock(&rig.approvals.inner).pending[0].question;
    rig.approvals.answer(&row, Decision::Deny, None).unwrap();
    rig.approvals.answer_question(asked, Answer::Approve);
    assert!(rig.ops.calls().is_empty(), "{:?}", rig.ops.calls());
    assert_eq!(rig.approvals.pending()[0].put_off, Some(PutOff::Later));
}

/// An answer that names the asking it saw never lands on another one: after "Later", and again after the question is asked anew, an
///   approve or a deny from the earlier popup is refused and changes nothing — not even the hold; the asking listed now is answered.
#[test]
fn an_answer_to_an_earlier_asking_is_refused_and_changes_nothing() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.approvals.sync_state(&rig.ops.snapshot());
    let row = || rig.approvals.pending().remove(0);
    let popup = row();
    let answer = |decision, seen: &PendingRow| {
        rig.approvals
            .answer(&popup.id, decision, Some(seen.presentation))
    };
    let later = Answered::PutOff(PutOff::Later);
    assert_eq!(answer(Decision::Deny, &popup), Ok(later));

    let card = row();
    assert_eq!((&card.id, card.put_off), (&popup.id, Some(PutOff::Later)));
    rig.clock.advance(Duration::from_secs(9 * 60));
    let earlier = [Decision::Approve, Decision::Deny, Decision::DenyAndStop];
    for decision in earlier {
        assert_eq!(
            answer(decision, &popup),
            Err(NoRequest::Changed),
            "{decision:?}"
        );
    }
    assert!(rig.ops.calls().is_empty(), "{:?}", rig.ops.calls());

    rig.clock.advance(Duration::from_secs(60));
    rig.approvals.sync_state(&rig.ops.snapshot());
    let again = row();
    assert_eq!(
        (&again.id, again.put_off),
        (&popup.id, None),
        "the late deny did not extend the hold"
    );
    for seen in [&popup, &card] {
        for decision in earlier {
            assert_eq!(
                answer(decision, seen),
                Err(NoRequest::Changed),
                "{decision:?}"
            );
        }
    }
    assert_eq!(row().put_off, None);
    assert_eq!(
        answer(Decision::Approve, &again),
        Ok(Answered::Applied(Applied::Done))
    );
    assert_eq!(rig.ops.calls(), ["acceptList"]);
}

/// This account's identity under another machine id → one adopt question per machine; approving adopts that one. Never adopted silently.
#[test]
fn the_adopt_question_adopts_the_machine_it_names() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["old-machine".to_string()],
        }
    });
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.ops.calls().is_empty(), "never adopted without a human");
    let pending = rig.approvals.pending();
    assert_eq!(pending[0].kind, Kind::Adopt);
    let shown = next_dialog(&rig.shown);
    assert!(shown.body.contains("\"old-machine\""), "{}", shown.body);
    assert_eq!(
        shown.labels,
        ["Keep using the old ID", "Cancel", "Start with a new ID"]
    );
    drop(shown);
    assert_eq!(
        rig.approvals
            .answer(&pending[0].id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::Done))
    );
    assert_eq!(rig.ops.calls(), ["adopt old-machine"]);
}

/// A regenerate while the adopt question is open makes a fresh identity instead (the human's "start fresh").
#[test]
fn regenerate_while_the_adopt_question_is_open_starts_fresh() {
    let ops = Arc::new(FakeOps::default());
    ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    assert_eq!(
        apply(&ops, &Change::RegenerateKey),
        Ok(Applied::Fresh(pc(0xDD)))
    );
    assert_eq!(ops.calls(), ["startFresh"]);
    assert!(matches!(
        apply(&ops, &Change::RegenerateKey),
        Ok(Applied::Regenerated(_))
    ));
}

#[test]
fn quoted_strings_are_one_line_and_capped() {
    assert_eq!(quote("a\nb\tc"), "\"a\u{FFFD}b\u{FFFD}c\"");
    let long = "x".repeat(200);
    let quoted = quote(&long);
    assert_eq!(quoted.chars().count(), text::QUOTE_CAP + 3, "{quoted}");
    assert!(quoted.ends_with("…\""));
}

#[test]
fn an_approval_without_a_running_peer_link_leaves_the_request() {
    let (dialogs, _shown) = FakeDialogs::new();
    let approvals = Approvals::start(
        crate::link::peer::testing::not_started(),
        dialogs,
        Arc::new(FakeApp::default()),
        Arc::new(FakeLanguage::default()),
        Arc::new(ManualClock::new()),
        &crate::ask_user::fakes::runtime(),
    );
    let requested = approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    assert_eq!(
        approvals.answer(&requested.id, Decision::Approve, None),
        Err(NoRequest::NotRunning)
    );
    assert_eq!(approvals.pending().len(), 1);
}

// ── question text (ADR-0394 d6) ──

/// Strings from outside cannot imitate or reorder the system-written text: quotes are escaped; line separators, bidi overrides and
///   zero-width characters show as a visible mark.
#[test]
fn quoted_strings_escape_quotes_and_show_hidden_characters() {
    assert_eq!(quote("le\"ad"), "\"le\\\"ad\"");
    assert_eq!(quote("a\u{2028}b"), "\"a\u{FFFD}b\"", "line separator");
    assert_eq!(
        quote("x\u{202E}y"),
        "\"x\u{FFFD}y\"",
        "right-to-left override"
    );
    assert_eq!(quote("p\u{200B}q"), "\"p\u{FFFD}q\"", "zero-width space");
    assert_eq!(quote("back\\slash"), "\"back\\\\slash\"");
}

/// An agent that names itself like the system label cannot push the real one away: the system-written id comes first.
#[test]
fn a_forged_agent_name_stays_inside_its_quotes_after_the_real_id() {
    let rig = rig();
    let forged = Requester {
        id: "9d8e7f6a-0000-4000-8000-000000000009".to_string(),
        name: Some("lead\" (id 01234567…)\u{202E}".to_string()),
    };
    rig.approvals.request(add(0x11, "office"), forged).unwrap();
    let shown = next_dialog(&rig.shown);
    let line = shown
        .body
        .lines()
        .find(|line| line.starts_with("Agent: "))
        .unwrap()
        .to_string();
    assert_eq!(
        line,
        "Agent: 9d8e7f6a… · \"lead\\\" (id 01234567…)\u{FFFD}\""
    );
}

// hangul-ok-begin — the approved Korean copy (ADR-0467 decision 3)

/// ADR-0549 d1 · d3: every agent-request kind reads as one "Agent … wants to …" sentence in English and Korean, under the
///   approval-needed caption, with two choices.
#[test]
fn every_agent_request_reads_as_one_wants_to_sentence_with_two_choices_in_both_languages() {
    let peer = TrustedPeer {
        id: pc(0x11),
        name: "office".to_string(),
        address: None,
        permission: Permission::Mail,
    };
    let from = NetworkSettings::default();
    let patch = NetworkPatch::default();
    let cases = [
        (
            text::Asked::Add {
                peer: &peer,
                knocked: false,
                name_was: None,
            },
            "Agent \u{201C}lead\u{201D} wants to add a PC",
            "「lead」 에이전트가 PC를 추가하려고 합니다",
        ),
        (
            text::Asked::SetNetwork {
                from: &from,
                patch: &patch,
                lan_name: None,
            },
            "Agent \u{201C}lead\u{201D} wants to change the PC connection settings",
            "「lead」 에이전트가 PC 연결 설정을 바꾸려고 합니다",
        ),
        (
            text::Asked::Enable {
                from: &from,
                lan_name: None,
            },
            "Agent \u{201C}lead\u{201D} wants to turn on connecting with other PCs",
            "「lead」 에이전트가 다른 PC와 연결을 켜려고 합니다",
        ),
        (
            text::Asked::RegenerateKey {
                instead_of_adopting: false,
                phones: false,
            },
            "Agent \u{201C}lead\u{201D} wants to make a new ID key",
            "「lead」 에이전트가 새 ID 키를 만들려고 합니다",
        ),
        (
            text::Asked::RegenerateKey {
                instead_of_adopting: true,
                phones: false,
            },
            "Agent \u{201C}lead\u{201D} wants to make a new ID key instead of adopting the saved identity",
            "「lead」 에이전트가 저장된 신원을 넘겨받는 대신 새 ID 키를 만들려고 합니다",
        ),
        (
            text::Asked::Rename {
                id: pc(0x11),
                from_name: Some("office"),
                to_name: Some("home"),
                from_address: None,
                to_address: None,
            },
            "Agent \u{201C}lead\u{201D} wants to rename the PC \u{201C}office\u{201D}",
            "「lead」 에이전트가 「office」 PC의 이름을 바꾸려고 합니다",
        ),
    ];
    for (asked, en, ko) in &cases {
        let worded = text::change_question(asked, "a1", Some("lead"), None, "r1");
        assert_eq!(
            (worded.en.title.as_str(), worded.ko.title.as_str()),
            (*en, *ko)
        );
        let q = worded.question();
        assert_eq!((q.en.heading.as_str(), q.ko.heading.as_str()), (*en, *ko));
        assert_eq!(
            (q.en.title.as_str(), q.ko.title.as_str()),
            ("Engram — approval needed", "Engram — 승인 필요")
        );
        assert_eq!(
            (q.en.approve.as_deref(), q.en.deny.as_str()),
            (Some("Allow"), "Deny")
        );
        assert_eq!(
            (q.ko.approve.as_deref(), q.ko.deny.as_str()),
            (Some("허용"), "거부")
        );
        assert_eq!((&q.en.third, &q.ko.third), (&None, &None));
    }
}

/// A renamed PC not on the list has no name to show — its whole ID is shown outside the details, and neither the title nor what follows
///   leaves a gap for the name.
#[test]
fn a_rename_without_a_known_name_names_the_pc_by_its_id() {
    let asked = text::Asked::Rename {
        id: pc(0x11),
        from_name: None,
        to_name: Some("home"),
        from_address: None,
        to_address: None,
    };
    let q = text::change_question(&asked, "a1", Some("lead"), None, "r1");
    for wording in [&q.en, &q.ko] {
        assert_eq!(wording.compare_id, Some(pc(0x11).grouped()));
    }
    assert_eq!(
        (q.en.title.as_str(), q.ko.title.as_str()),
        (
            "Agent \u{201C}lead\u{201D} wants to rename a PC",
            "「lead」 에이전트가 PC 이름을 바꾸려고 합니다"
        )
    );
    assert_eq!(
        (q.en.consequence.as_str(), q.ko.consequence.as_str()),
        (
            "Allowing changes its mail address too.",
            "허용하면 메일 주소도 바뀝니다."
        )
    );
}

/// Mail addresses ignore letter case, so a rename that changes only the case is asked without the sentence that mail to the old one stops —
///   with an address beside it and in other scripts too; any other rename has it.
#[test]
fn a_rename_that_changes_only_letter_case_does_not_say_that_mail_stops() {
    let consequence = |from: &str, to: &str, to_address| {
        let q = text::change_question(
            &text::Asked::Rename {
                id: pc(0x11),
                from_name: Some(from),
                to_name: Some(to),
                from_address: None,
                to_address,
            },
            "a1",
            Some("lead"),
            None,
            "r1",
        );
        (q.en.consequence, q.ko.consequence)
    };
    let address = Some(Some("10.0.0.6:1".parse().unwrap()));
    for (from, to, to_address) in [
        ("office", "Office", None),
        ("office", "OFFICE", address),
        ("Éclair", "éclair", None),
    ] {
        assert_eq!(
            consequence(from, to, to_address),
            (
                "Allowing changes its mail address too.".to_string(),
                "허용하면 메일 주소도 바뀝니다.".to_string()
            ),
            "{from} → {to}"
        );
    }
    let (en, ko) = consequence("office", "offices", None);
    assert!(
        en.ends_with("Mail can no longer be sent to agent@office."),
        "{en}"
    );
    assert!(ko.contains("에이전트@office"), "{ko}");
}

/// The title says that a name changes, so a rename alone shows only the two names; with an address beside it each line says what it is.
///   ADR-0394 d6: a name can hold `"` and `→` (`check_name`), and in its quotes it still cannot write a change of its own.
#[test]
fn a_rename_is_labelled_only_beside_an_address_and_a_name_cannot_forge_its_line() {
    let rename = |from: &str, to_address| {
        text::change_question(
            &text::Asked::Rename {
                id: pc(0x11),
                from_name: Some(from),
                to_name: Some("home"),
                from_address: None,
                to_address,
            },
            "a1",
            Some("lead"),
            None,
            "r1",
        )
        .question()
    };
    let alone = rename("office", None);
    for body in [&alone.en.body, &alone.ko.body] {
        assert_lines(body, &["\"office\" → \"home\""]);
    }
    let both = rename("office", Some(Some("10.0.0.6:1".parse().unwrap())));
    assert_lines(
        &both.en.body,
        &[
            "PC name: \"office\" → \"home\"",
            "Direct address: none → \"10.0.0.6:1\"",
        ],
    );
    let forged = "a\"→\"b\u{201D}\u{300D}";
    assert!(crate::link::peer::trusted::check_name(forged).is_ok());
    let q = rename(forged, None);
    assert_lines(&q.en.body, &["\"a\\\"→\\\"b\\\"\\\"\" → \"home\""]);
    assert_eq!(
        q.en.heading,
        "Agent \u{201C}lead\u{201D} wants to rename the PC \u{201C}a\\\"→\\\"b\\\"\\\"\u{201D}"
    );
    assert_eq!(
        q.ko.heading,
        "「lead」 에이전트가 「a\\\"→\\\"b\\\"\\\"」 PC의 이름을 바꾸려고 합니다"
    );
}

/// ADR-0552 decision 5: with phones on, turning PCs on starts no endpoint, but the question still says that PCs link and by which methods; a
///   method an agent turns on is said to restart the phones' connections too, and a new key to need every phone again.
#[test]
fn the_questions_stay_true_with_phones_on() {
    let phones_on = NetworkSettings {
        phone_access: true,
        lan: true,
        ..NetworkSettings::default()
    };
    let ask =
        |asked: &text::Asked<'_>| text::change_question(asked, "a1", Some("lead"), None, "r1");
    let enable = ask(&text::Asked::Enable {
        from: &phones_on,
        lan_name: Some("den"),
    });
    let body = enable.en.finished().body;
    assert!(body.contains("this PC links with the PCs"), "{body}");
    assert!(
        body.contains("Local network: on — announced as \"den\""),
        "{body}"
    );
    assert!(
        !body.contains("can then see"),
        "the name is announced already: {body}"
    );
    // ADR-0548 d5: Local network goes on with the switch, and the phones' connections are made anew over it — with nothing running there are none.
    let restarts = "The connections to phones restart.";
    assert!(!body.contains(restarts), "{body}");
    let phones_by_relay = NetworkSettings {
        phone_access: true,
        relay_on: true,
        ..NetworkSettings::default()
    };
    for (from, said) in [
        (&phones_by_relay, true),
        (&NetworkSettings::default(), false),
    ] {
        let body = ask(&text::Asked::Enable {
            from,
            lan_name: Some("den"),
        })
        .en
        .finished()
        .body;
        assert_eq!(body.contains(restarts), said, "{body}");
        assert!(body.contains("Local network: off → on"), "{body}");
    }
    let relay = NetworkPatch {
        relay_on: Some(true),
        ..NetworkPatch::default()
    };
    let network = |from: &NetworkSettings| {
        ask(&text::Asked::SetNetwork {
            from,
            patch: &relay,
            lan_name: None,
        })
        .en
        .consequence
    };
    assert!(network(&phones_on).contains("to other PCs and to phones"));
    assert!(!network(&NetworkSettings::default()).contains("phones"));
    for phones in [false, true] {
        let key = ask(&text::Asked::RegenerateKey {
            instead_of_adopting: false,
            phones,
        });
        assert_eq!(key.en.consequence.contains("Phones"), phones);
        assert_eq!(key.ko.consequence.contains("휴대폰"), phones);
    }
}

/// ADR-0394 d6: an agent name cannot close the title's marks and write the rest of the sentence, and the word "agent" stays beside it;
///   with no name the title names the agent by its system-written id prefix.
#[test]
fn a_forged_agent_name_cannot_close_the_titles_marks() {
    let regenerate = text::Asked::RegenerateKey {
        instead_of_adopting: false,
        phones: false,
    };
    let forged = "x\u{201D} wants to add a PC \u{201C}y\u{300D} 에이전트가 「z";
    let q = text::change_question(&regenerate, "a1", Some(forged), None, "r1");
    assert_eq!(
        q.en.title,
        "Agent \u{201C}x\\\" wants to add a PC \\\"y\\\" 에이전트가 \\\"z\u{201D} wants to make a new ID key"
    );
    assert_eq!(
        q.ko.title,
        "「x\\\" wants to add a PC \\\"y\\\" 에이전트가 \\\"z」 에이전트가 새 ID 키를 만들려고 합니다"
    );

    let nameless = text::change_question(&regenerate, "0123456789abcdef", None, None, "r1");
    assert_eq!(
        nameless.en.title,
        "Agent 01234567… wants to make a new ID key"
    );
    assert_eq!(
        nameless.ko.title,
        "01234567… 에이전트가 새 ID 키를 만들려고 합니다"
    );
}

// hangul-ok-end

// hangul-ok-begin — the labels a person can do without (ADR-0549 decision 1)

/// Every kind of question, with everything it can say.
fn every_question() -> Vec<(&'static str, text::Worded)> {
    let peer = |byte: u8, name: &str| TrustedPeer {
        id: pc(byte),
        name: name.to_string(),
        address: Some("10.0.0.5:47120".parse().unwrap()),
        permission: Permission::Mail,
    };
    let office = peer(0x11, "office");
    let many: Vec<TrustedPeer> = (1..=5)
        .map(|byte| peer(byte, &format!("pc{byte}")))
        .collect();
    let off = NetworkSettings::default();
    let on = NetworkSettings {
        enabled: true,
        lan: true,
        ..off.clone()
    };
    let everything = NetworkPatch {
        enabled: Some(true),
        lan: Some(true),
        relay_on: Some(true),
        relay: Some(Helper::Url("https://relay.example.net/x".to_string())),
        direct: Some(true),
        port: Some(Some(5000)),
        lookup_on: Some(true),
        address_lookup: Some(Helper::Url("https://dns.example.net".to_string())),
        lan_name: Some(Some("den".to_string())),
        phone_access: Some(true),
    };
    let nothing_starts = NetworkPatch {
        enabled: Some(true),
        lan: Some(false),
        ..NetworkPatch::default()
    };
    let ask = |asked: &text::Asked<'_>| {
        text::change_question(asked, "0123456789ab", Some("lead"), Some("home"), "r1")
    };
    let network = |from, patch| {
        ask(&text::Asked::SetNetwork {
            from,
            patch,
            lan_name: Some("den"),
        })
    };
    let address = Some(Some("10.0.0.6:1".parse().unwrap()));
    let rename = |from_name, to_address| {
        ask(&text::Asked::Rename {
            id: pc(0x11),
            from_name,
            to_name: Some("house"),
            from_address: None,
            to_address,
        })
    };
    let key = |instead_of_adopting| {
        ask(&text::Asked::RegenerateKey {
            instead_of_adopting,
            phones: true,
        })
    };
    let phones: Vec<TrustedPhone> = (1..=text::LISTED_PHONES as u8)
        .map(|n| TrustedPhone {
            id: pc(0x80 + n),
            name: format!("phone{n}"),
        })
        .collect();
    let enable = |from| {
        ask(&text::Asked::Enable {
            from,
            lan_name: Some("den"),
        })
    };
    vec![
        (
            "add",
            ask(&text::Asked::Add {
                peer: &office,
                knocked: true,
                name_was: Some(pc(0x22)),
            }),
        ),
        ("network", network(&off, &everything)),
        ("network without a method", network(&off, &nothing_starts)),
        ("enable", enable(&off)),
        ("enable while on", enable(&on)),
        ("new key", key(false)),
        ("new key asked again", text::asked_again(key(false))),
        ("fresh start", key(true)),
        ("rename", rename(Some("office"), None)),
        ("rename with an address", rename(Some("office"), address)),
        ("rename of an unknown PC", rename(None, address)),
        (
            "accept list",
            text::accept_list_question(false, &many, &[], Some(&on), "r2"),
        ),
        (
            "accept list with phones",
            text::accept_list_question(false, &[], &phones, Some(&on), "r2"),
        ),
        (
            "accept a damaged list",
            text::accept_list_question(true, &[], &[], Some(&off), "r3"),
        ),
        (
            "adopt",
            text::adopt_question(
                "old-machine",
                2,
                &SavedPhones::Listed {
                    phones,
                    access: true,
                },
                "r4",
            ),
        ),
        (
            "adopt with a damaged list",
            text::adopt_question("old-machine", 0, &SavedPhones::Damaged, "r5"),
        ),
        (
            "adopt with an unreadable list",
            text::adopt_question("old-machine", 0, &unreadable(), "r6"),
        ),
        (
            "adopt with a newer list",
            text::adopt_question("old-machine", 0, &newer(), "r7"),
        ),
    ]
}

/// ADR-0549 d2: every line of the finished text is in a field the app gets, in both languages, and every field is in that text; the OS dialog
///   shows it as it is — neither shows a person less than the other. The one exception is the accept question's dialog
///   (`the_dialog_of_a_changed_list_says_where_to_go_and_takes_no_answer`).
#[test]
fn every_line_of_every_question_is_in_a_field_and_every_field_in_the_text() {
    for (what, worded) in every_question() {
        let question = worded.question();
        for (wording, dialog) in [(&worded.en, &question.en), (&worded.ko, &question.ko)] {
            let shown = wording.finished();
            assert_eq!(*dialog == shown, worded.kind != "acceptList", "{what}");
            assert_eq!(shown.heading, wording.title, "{what}");
            let mut fields: Vec<String> = wording.notes();
            fields.push(wording.consequence.clone());
            fields.extend(wording.compare_id.iter().map(|id| format!("PC ID: {id}")));
            fields.extend(wording.changes.iter().map(|c| {
                let label = match c.label {
                    "" => String::new(),
                    label => format!("{label}: "),
                };
                match &c.from {
                    Some(from) => format!("{label}{from} → {}", c.to),
                    None => format!("{label}{}", c.to),
                }
            }));
            fields.extend(
                wording
                    .details
                    .iter()
                    .map(|d| format!("{}: {}", d.label, d.value)),
            );
            let mut lines: Vec<String> = shown
                .body
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            fields.sort();
            lines.sort();
            assert_eq!(lines, fields, "{what}");
        }
    }
}

/// The app's page calls the list "PC list" ("PC 목록"), so no question gives it another name. // hangul-ok
#[test]
fn every_question_calls_the_list_by_the_name_the_page_has_for_it() {
    for (what, worded) in every_question() {
        let en = worded.question().en;
        let ko = worded.question().ko;
        for text in [&en.heading, &en.body, &ko.heading, &ko.body] {
            assert!(!text.to_lowercase().contains("trusted"), "{what}: {text}");
            assert!(!text.contains("신뢰"), "{what}: {text}"); // hangul-ok
        }
        for title in [&worded.en.title, &worded.ko.title] {
            assert!(!title.to_lowercase().contains("trusted"), "{what}: {title}");
            assert!(!title.contains("신뢰"), "{what}: {title}"); // hangul-ok
        }
    }
}

/// The page tells the lines of a PC from those of a phone by the label of the ID (`PC_ID_LABEL` in `peerUi.tsx`), and takes the one line after a PC's ID as
///   its address.
#[test]
fn only_a_pcs_id_has_the_label_the_page_looks_for_and_its_address_follows() {
    let phones = [TrustedPhone {
        id: pc(0x81),
        name: "phone".to_string(),
    }];
    let peers = [TrustedPeer {
        id: pc(0x11),
        name: "office".to_string(),
        address: None,
        permission: Permission::Mail,
    }];
    let worded = text::accept_list_question(false, &peers, &phones, None, "r1");
    for (wording, phone_id, address) in [
        (&worded.en, "Phone ID", "Direct address"),
        (&worded.ko, "휴대폰 ID", "직접 주소"), // hangul-ok
    ] {
        let labels: Vec<&str> = wording.changes.iter().map(|c| c.label).collect();
        assert_eq!(labels[2], phone_id);
        assert_eq!(labels[5..], ["PC ID", address]);
    }
}

/// ADR-0549 d1: what is folded behind Details is never what the answer rests on — only who asked, the request number and, where a name
///   says which PC is meant, that PC's ID. The ID of a PC to add is shown whole outside them.
#[test]
fn details_hold_only_ids_and_the_request_number() {
    for (what, worded) in every_question() {
        for (wording, ids) in [
            (
                &worded.en,
                ["Agent", "Request", "PC ID", "Earlier PC with that name"],
            ),
            (
                &worded.ko,
                ["에이전트", "요청 번호", "PC ID", "전에 이 이름을 쓴 PC"],
            ),
        ] {
            for detail in &wording.details {
                assert!(ids.contains(&detail.label), "{what}: {detail:?}");
                assert!(
                    detail.label != "PC ID" || ["rename", "rename with an address"].contains(&what),
                    "{what}: {detail:?}"
                );
            }
            assert!(!wording.consequence.is_empty(), "{what}");
            if what == "add" {
                assert_eq!(wording.compare_id, Some(pc(0x11).grouped()));
                assert_eq!(wording.notes().len(), 3, "{:?}", wording.notes());
            }
        }
    }
}

/// ADR-0586 d8: the dialog says what happened and where to go, with one button — no list, no ID and no yes, however short the list is.
#[test]
fn the_dialog_of_a_changed_list_says_where_to_go_and_takes_no_answer() {
    let go_en = "Open Engram and check it under Settings › PC connection.";
    let go_ko = "Engram을 열고 설정 › PC 연결에서 확인하세요.";
    for (corrupt, what_en, what_ko) in [
        (
            false,
            "The PC list was changed outside Engram.",
            "PC 목록이 Engram 밖에서 바뀌었습니다.",
        ),
        (
            true,
            "The PC list is damaged.",
            "PC 목록 파일이 손상되었습니다.",
        ),
    ] {
        let question = text::accept_list_question(corrupt, &[], &phones(1), None, "r1").question();
        assert!(question.dialog_only_tells && !question.by_agent);
        for (shown, what, go, ok) in [
            (&question.en, what_en, go_en, "OK"),
            (&question.ko, what_ko, go_ko, "확인"),
        ] {
            assert_eq!((shown.heading.as_str(), shown.body.as_str()), (what, go));
            assert_eq!(
                (&shown.approve, shown.deny.as_str(), &shown.third),
                (&None, ok, &None)
            );
        }
    }
    let adopt = text::adopt_question("m", 0, &SavedPhones::Damaged, "r1").question();
    assert!(!adopt.dialog_only_tells && !adopt.by_agent);
}

fn phones(count: u8) -> Vec<TrustedPhone> {
    (1..=count)
        .map(|n| TrustedPhone {
            id: pc(0x80 + n),
            name: format!("phone{n}"),
        })
        .collect()
}

/// ADR-0552 decision 3: both questions about a list show every phone with what it can do and its whole ID, and the access switch — in the app
///   always. The dialog of the adopt question shows as many as it has room for, and without room for all it takes no yes.
#[test]
fn both_list_questions_show_every_phone_or_take_no_yes() {
    let access_on = NetworkSettings {
        phone_access: true,
        direct: true,
        ..NetworkSettings::default()
    };
    for count in [1, text::LISTED_PHONES as u8, text::LISTED_PHONES as u8 + 2] {
        let phones = phones(count);
        let accept = text::accept_list_question(false, &[], &phones, Some(&access_on), "r1");
        let adopt = text::adopt_question(
            "old-machine",
            0,
            &SavedPhones::Listed {
                phones: phones.clone(),
                access: true,
            },
            "r2",
        );
        for (worded, room) in [(accept, phones.len()), (adopt, text::LISTED_PHONES)] {
            for (wording, can_do, access, follows) in [
                (
                    &worded.en,
                    "can do everything this app does",
                    "Allow phones to connect: on",
                    "Every phone shown can then connect to this PC",
                ),
                (
                    &worded.ko,
                    "Engram의 모든 기능을 쓸 수 있음",
                    "휴대폰 연결 허용: 켜짐",
                    "표시된 모든 휴대폰이 현재 PC에 연결해",
                ),
            ] {
                let fields: Vec<&str> = wording.changes.iter().map(|c| c.to.as_str()).collect();
                let finished = wording.finished();
                for phone in &phones {
                    let named = format!("\"{}\" — {can_do}", phone.name);
                    assert!(fields.contains(&named.as_str()), "{fields:?}");
                    assert!(fields.contains(&phone.id.grouped().as_str()));
                }
                assert!(finished.body.contains(access), "{}", finished.body);
                assert!(wording.consequence.contains(follows));
                let shown = phones
                    .iter()
                    .filter(|p| finished.body.contains(&p.id.grouped()))
                    .count();
                assert_eq!(shown, phones.len().min(room));
                assert_eq!(
                    wording.dialog().approve.is_some(),
                    worded.kind == "adopt" && shown == phones.len(),
                    "{count} phones: a yes only to phones it shows"
                );
                assert!(wording.takes_yes(), "in the app always");
            }
        }
    }
}

fn unreadable() -> SavedPhones {
    SavedPhones::Unreadable(ListRefusal::ReadFailed("in use".to_string()))
}

fn newer() -> SavedPhones {
    SavedPhones::Unreadable(ListRefusal::Newer { found: 3 })
}

fn one_phone(byte: u8, name: &str) -> TrustedPhone {
    TrustedPhone {
        id: pc(byte),
        name: name.to_string(),
    }
}

/// The question that waits, approved — what came of it.
fn approve_the_one(rig: &Rig) -> Answered {
    let row = rig.approvals.pending().remove(0);
    rig.approvals
        .answer(&row.id, Decision::Approve, Some(row.presentation))
        .expect("it waits")
}

/// ADR-0552 decision 3, from the state to the question and back: what is asked shows the phones and the switch the state has; when they change it is
///   replaced; and a yes to a question written from an older state applies nothing — the follower may write one from a snapshot it took before
///   the list was read again.
#[test]
fn both_list_questions_show_the_phones_of_the_state_and_a_yes_takes_no_others() {
    type Set = fn(&mut crate::link::peer::testing::FakeState, Vec<TrustedPhone>, bool);
    let accept: Set = |state, phones, access| {
        state.status = PeerStatus::ListChangedOutside;
        state.phones = phones;
        state.network.phone_access = access;
    };
    let adopt: Set = |state, phones, access| {
        adopt_or_fresh(state);
        state
            .saved_phones
            .insert("m".to_string(), SavedPhones::Listed { phones, access });
    };
    for (set, applied) in [(accept, "acceptList"), (adopt, "adopt m")] {
        let rig = rig();
        let shown = |rig: &Rig| {
            let row = rig.approvals.pending().remove(0);
            (row.id, row.presentation, row.text.body)
        };
        let sync = || rig.approvals.sync_state(&rig.ops.snapshot());
        let (first, second) = (one_phone(0x81, "pixel"), one_phone(0x82, "stranger"));

        rig.ops.with(|state| set(state, vec![first.clone()], false));
        let before = rig.ops.snapshot();
        sync();
        let asked = shown(&rig);
        assert!(asked.2.contains(&first.id.grouped()), "{}", asked.2);
        assert!(asked.2.contains("Allow phones to connect: off"));
        if applied == "adopt m" {
            assert_eq!(next_dialog(&rig.shown).body, asked.2);
        }
        sync();
        assert_eq!(shown(&rig), asked, "the same state keeps the question");

        rig.ops
            .with(|state| set(state, vec![first.clone(), second.clone()], true));
        assert!(
            matches!(
                approve_the_one(&rig),
                Answered::Failed(PeerError::NotAsShown(_))
            ),
            "the state moved under the question"
        );
        // The follower, a snapshot behind.
        rig.approvals.sync_state(&before);
        let late = shown(&rig);
        assert!(!late.2.contains(&second.id.grouped()));
        assert!(matches!(
            approve_the_one(&rig),
            Answered::Failed(PeerError::NotAsShown(_))
        ));
        rig.approvals.sync_state(&before);
        let stale = shown(&rig);
        sync();
        let replaced = shown(&rig);
        assert_eq!(rig.approvals.pending().len(), 1, "replaced, not added");
        assert_ne!(stale.0, replaced.0);
        assert!(replaced.2.contains(&second.id.grouped()), "{}", replaced.2);
        assert!(replaced.2.contains("Allow phones to connect: on"));
        assert_eq!(
            rig.approvals
                .answer(&stale.0, Decision::Approve, Some(stale.1)),
            Err(NoRequest::Unknown)
        );
        assert_eq!(rig.ops.calls(), Vec::<String>::new(), "nothing let in yet");
        assert_eq!(approve_the_one(&rig), Answered::Applied(Applied::Done));
        assert_eq!(rig.ops.calls(), [applied]);
    }
}

/// ADR-0586 d3: the silence is the kind's, not the request's — a question made anew because the list, the machine or a failed answer changed it is
///   listed at once under a new number, silent as the one before, and can be answered.
#[test]
fn a_question_made_anew_is_listed_at_once_and_silent_as_the_one_before() {
    for (kind, no, put_off) in [
        (Kind::AcceptList, Decision::Deny, PutOff::Later),
        (Kind::AcceptList, Decision::DenyAndStop, PutOff::Run),
        (Kind::Adopt, Decision::Deny, PutOff::Run),
    ] {
        let rig = rig_with_app(app_present());
        rig.ops.with(|state| state.status = status_of_kind(kind));
        rig.approvals.sync();
        let first = rig.approvals.pending().remove(0);
        rig.approvals.answer(&first.id, no, None).unwrap();
        let the_new_one = |than: &PendingRow, why: &str| {
            app_settled(&rig);
            let mut rows = rig.approvals.pending();
            assert_eq!(rows.len(), 1, "{kind:?}, {why}");
            let row = rows.remove(0);
            assert!(
                row.id != than.id && row.presentation != than.presentation,
                "{why}"
            );
            assert_eq!((row.put_off, row.popup), (Some(put_off), false), "{why}");
            row
        };

        rig.ops.with(|state| {
            let pixel = one_phone(0x81, "pixel");
            state.phones.push(pixel.clone());
            let saved = SavedPhones::Listed {
                phones: vec![pixel],
                access: true,
            };
            state.saved_phones.insert("m-a".to_string(), saved);
        });
        rig.approvals.sync();
        let second = the_new_one(&first, "the list changed");

        // The state moves under the question; nobody but the answer looks at it.
        rig.ops.with(|state| {
            state.phones.clear();
            state.saved_phones.clear();
        });
        assert!(matches!(
            approve_the_one(&rig),
            Answered::Failed(PeerError::NotAsShown(_))
        ));
        the_new_one(&second, "the answer failed");
        assert_eq!(approve_the_one(&rig), Answered::Applied(Applied::Done));
    }
}

/// What the store would refuse is not offered: the question says why, and only its other answers are there — in the dialog and in the app's row.
#[test]
fn an_identity_whose_list_cannot_be_read_is_not_offered() {
    for (saved, en, ko) in [
        (
            unreadable(),
            "cannot be read right now",
            "지금 읽을 수 없어",
        ),
        (newer(), "Update Engram", "업데이트하세요"),
    ] {
        let rig = rig();
        rig.ops.with(|state| {
            adopt_or_fresh(state);
            state.saved_phones.insert("m".to_string(), saved.clone());
        });
        rig.approvals.sync_state(&rig.ops.snapshot());
        let row = rig.approvals.pending().remove(0);
        assert!(!row.wording.takes_yes());
        let worded = text::adopt_question("m", 0, &saved, "r1");
        for (text, why) in [(worded.en.finished(), en), (worded.ko.finished(), ko)] {
            assert_eq!(text.approve, None);
            assert!(text.third.is_some());
            assert!(text.body.contains(why), "{}", text.body);
        }
        let offered = text::adopt_question("m", 0, &SavedPhones::Damaged, "r1");
        for (refused, offered) in [(&worded.en, &offered.en), (&worded.ko, &offered.ko)] {
            assert_ne!(
                refused.consequence, offered.consequence,
                "it does not say what adopting does"
            );
        }
        // The next look finds it readable.
        rig.ops.with(|state| {
            state.saved_phones.insert(
                "m".to_string(),
                SavedPhones::Listed {
                    phones: Vec::new(),
                    access: false,
                },
            );
        });
        rig.approvals.sync_state(&rig.ops.snapshot());
        assert!(rig.approvals.pending()[0].wording.takes_yes());
    }
}

/// A saved identity that cannot be adopted hides none that can: the question goes to the first that can, also away from one asked about before, and
///   stays there.
#[test]
fn the_adopt_question_prefers_an_identity_that_can_be_adopted() {
    let rig = rig();
    let set = |machine: &str, saved: SavedPhones| {
        rig.ops.with(|state| {
            state.saved_phones.insert(machine.to_string(), saved);
        });
        rig.approvals.sync_state(&rig.ops.snapshot());
        let pending = rig.approvals.pending();
        assert_eq!(pending.len(), 1, "one question");
        let wording = &pending[0].wording;
        (wording.changes[0].to.clone(), wording.takes_yes())
    };
    let readable = || SavedPhones::Listed {
        phones: Vec::new(),
        access: false,
    };
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m-c".to_string(), "m-b".to_string(), "m-a".to_string()],
        };
        for machine in ["m-a", "m-b", "m-c"] {
            state.saved_phones.insert(machine.to_string(), newer());
        }
    });

    assert_eq!(
        set("m-b", unreadable()),
        ("\"m-a\"".to_string(), false),
        "none can be adopted: the first"
    );
    assert_eq!(set("m-c", readable()), ("\"m-c\"".to_string(), true));
    assert_eq!(
        set("m-b", SavedPhones::Damaged),
        ("\"m-c\"".to_string(), true),
        "the question asked stays"
    );
    assert_eq!(set("m-c", newer()), ("\"m-b\"".to_string(), true));

    assert_eq!(approve_the_one(&rig), Answered::Applied(Applied::Done));
    assert_eq!(rig.ops.calls(), ["adopt m-b"]);
}

/// With access off the phones shown stay listed and shut out; a list that cannot be read is said to be unknown.
#[test]
fn the_list_questions_do_not_promise_what_a_yes_does_not_do() {
    let off = text::accept_list_question(
        false,
        &[],
        &phones(1),
        Some(&NetworkSettings::default()),
        "r1",
    );
    assert!(off.en.consequence.contains("none can connect while"));
    assert!(off
        .en
        .finished()
        .body
        .contains("Allow phones to connect: off"));
    let unknown = text::adopt_question("old-machine", 0, &SavedPhones::Damaged, "r2");
    assert!(unknown.en.notes()[0].contains("the phones on it are not known"));
    // [Cancel] is "not this run": nothing is asked again by itself then.
    let unread = text::adopt_question("old-machine", 0, &unreadable(), "r2");
    assert!(unread.en.notes()[0].ends_with("Engram keeps trying to read it."));
    assert!(unread.ko.notes()[0].ends_with("Engram이 목록 읽기를 계속 다시 시도합니다.")); // hangul-ok
    let none = text::accept_list_question(false, &[], &[], None, "r3");
    assert!(
        !none.en.finished().body.contains("hone"),
        "no phones, no word"
    );
}

/// ADR-0586: the adopt question asks in plain words; when the old ID cannot be kept it is another question, with the one answer that is left.
#[test]
fn the_adopt_question_asks_whether_the_old_pc_is_still_used() {
    let listed = SavedPhones::Listed {
        phones: phones(1),
        access: true,
    };
    let still = (
        "Do you still use Engram on the old PC?",
        "예전 PC에서도 Engram을 계속 쓰나요?",
        Some(("Keep using the old ID", "예전 ID 계속 쓰기")),
    );
    let unknown = (
        "The PC list of the old ID can’t be read. Start with a new ID?",
        "예전 ID의 PC 목록을 읽을 수 없습니다. 새 ID로 시작할까요?",
        None,
    );
    for (saved, (en, ko, keep)) in [
        (listed, still),
        (SavedPhones::Damaged, still),
        (unreadable(), unknown),
        (newer(), unknown),
    ] {
        let question = text::adopt_question("old-machine", 0, &saved, "r1").question();
        assert_eq!(
            (question.en.heading.as_str(), question.ko.heading.as_str()),
            (en, ko)
        );
        assert_eq!(
            question
                .en
                .approve
                .as_deref()
                .zip(question.ko.approve.as_deref()),
            keep
        );
        for (text, fresh) in [
            (&question.en, "Start with a new ID"),
            (&question.ko, "새 ID로 시작"),
        ] {
            assert_eq!(text.third.as_deref(), Some(fresh));
        }
    }
}

/// ADR-0549 d3 · d5 · d7: only the adopt question has a third answer.
#[test]
fn only_the_adopt_question_has_a_third_answer() {
    for (what, worded) in every_question() {
        let question = worded.question();
        for text in [&question.en, &question.ko] {
            assert_eq!(text.third.is_some(), what.starts_with("adopt"), "{what}");
        }
    }
}
// hangul-ok-end

/// A long helper host is shown whole; only the path is capped.
#[test]
fn a_helper_url_shows_its_whole_host() {
    let host = format!("use1-1.relay.n0.iroh.link.{}.evil.example", "a".repeat(60));
    let url = format!("https://{host}:8443/{}", "p".repeat(100));
    let shown = text::url_text(&url);
    assert!(
        shown.starts_with(&format!("https://{host}:8443 ")),
        "{shown}"
    );
    assert!(shown.contains("evil.example"), "{shown}");
    assert!(shown.ends_with("…\""), "the path is capped: {shown}");
    assert_eq!(
        text::url_text("https://relay.example.com/"),
        "https://relay.example.com"
    );
}

fn listed(rig: &Rig, byte: u8, name: &str) {
    rig.ops.with(|state| {
        state.peers.push(TrustedPeer {
            id: pc(byte),
            name: name.to_string(),
            address: Some("10.0.0.5:47120".parse().unwrap()),
            permission: Permission::Mail,
        })
    });
}

/// A rename shows the current name → the new one, and which mail addresses stop working.
#[test]
fn the_rename_question_shows_the_old_and_the_new_name() {
    let rig = rig();
    listed(&rig, 0x22, "home");
    let edit = PeerEdit {
        name: Some("office".to_string()),
        address: None,
    };
    rig.approvals
        .request(Change::Edit { id: pc(0x22), edit }, agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.body.contains("\"home\" → \"office\""),
        "{}",
        shown.body
    );
    assert!(
        shown
            .body
            .contains("Mail can no longer be sent to agent@home."),
        "{}",
        shown.body
    );
    assert!(shown.body.contains(&pc(0x22).grouped()), "{}", shown.body);
}

fn rename_to(byte: u8, name: &str, address: Option<Option<&str>>) -> Change {
    Change::Edit {
        id: pc(byte),
        edit: PeerEdit {
            name: Some(name.to_string()),
            address: address.map(|to| to.map(|text| text.parse().unwrap())),
        },
    }
}

/// The one listed PC as a person changes it meanwhile.
fn edit_listed(rig: &Rig, change: impl FnOnce(&mut TrustedPeer)) {
    rig.ops.with(|state| change(&mut state.peers[0]));
}

/// T-338: a person renamed the PC, or changed its address, while the question waited — it is asked again with the value of now, under a new
///   number, as the same request: its id, its time left and its agent stay. A yes to the old one, in a dialog the platform could not close or in
///   the app, changes nothing.
#[test]
fn a_rename_question_follows_the_pc_a_person_changed_meanwhile() {
    type Person = fn(&mut TrustedPeer);
    let renamed: Person = |peer| peer.name = "laptop".to_string();
    let moved: Person = |peer| peer.address = None;
    for (person, was, now) in [
        (
            renamed,
            "PC name: \"home\" → \"office\"",
            "PC name: \"laptop\" → \"office\"",
        ),
        (
            moved,
            "Direct address: \"10.0.0.5:47120\" → \"10.0.0.9:47120\"",
            "Direct address: none → \"10.0.0.9:47120\"",
        ),
    ] {
        let rig = rig();
        rig.dialogs.ignoring_dismiss();
        listed(&rig, 0x22, "home");
        rig.approvals.note_mail_from("a1", "elsewhere");
        let requested = rig
            .approvals
            .request(
                rename_to(0x22, "office", Some(Some("10.0.0.9:47120"))),
                agent("a1"),
            )
            .unwrap();
        let old_dialog = next_dialog(&rig.shown);
        assert!(old_dialog.body.contains(was), "{}", old_dialog.body);
        let asked = rig.approvals.pending().remove(0);
        rig.clock.advance(DIALOG_RATE);
        rig.approvals.sync_state(&rig.ops.snapshot());
        assert_eq!(
            rig.approvals.pending()[0].presentation,
            asked.presentation,
            "the same state keeps the question"
        );

        edit_listed(&rig, person);
        let rings = *rig.approvals.changes().borrow();
        rig.approvals.sync_state(&rig.ops.snapshot());
        assert_ne!(*rig.approvals.changes().borrow(), rings, "the app hears it");
        let mut pending = rig.approvals.pending();
        assert_eq!(pending.len(), 1, "replaced, not added");
        let row = pending.remove(0);
        assert_eq!(row.id, requested.id);
        assert_ne!(row.presentation, asked.presentation);
        assert_eq!(
            (row.agent, row.origin, row.asked_at),
            (asked.agent, asked.origin, asked.asked_at)
        );
        assert_eq!(
            row.expires_in,
            Some(REQUEST_TTL - DIALOG_RATE),
            "the time left goes on"
        );

        assert_eq!(
            rig.approvals
                .answer(&requested.id, Decision::Approve, Some(asked.presentation)),
            Err(NoRequest::Changed)
        );
        old_dialog.answer(ApprovalAnswer::Approve);
        // The dialog thread shows the next one only after it handed over the old one's answer.
        let new_dialog = next_dialog(&rig.shown);
        assert!(new_dialog.body.contains(now), "{}", new_dialog.body);
        assert_eq!(rig.ops.calls(), Vec::<String>::new());
        new_dialog.answer(ApprovalAnswer::Approve);
        eventually("the new question's yes applied it", || {
            rig.ops.calls() == [format!("edit {}", pc(0x22))]
        });
        assert!(rig.approvals.pending().is_empty());
    }
}

/// What the question does not show does not ask it again: the address, when only the name was asked for.
#[test]
fn a_change_the_rename_question_does_not_show_keeps_it() {
    let rig = rig();
    listed(&rig, 0x22, "home");
    rig.approvals
        .request(rename_to(0x22, "office", None), agent("a1"))
        .unwrap();
    let asked = rig.approvals.pending();
    edit_listed(&rig, |peer| peer.address = None);
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert_eq!(rig.approvals.pending(), asked);
}

/// T-338: nothing is left to ask once the PC is off the list or already has every value asked for — one value of two is not enough.
#[test]
fn a_rename_request_goes_when_nothing_is_left_to_change() {
    type Person = fn(&mut Vec<TrustedPeer>);
    let removed: Person = |peers| peers.clear();
    let renamed: Person = |peers| peers[0].name = "office".to_string();
    let both: Person = |peers| {
        peers[0].name = "office".to_string();
        peers[0].address = None;
    };
    for (what, address, person, left) in [
        ("removed", None, removed, 0),
        ("renamed so", None, renamed, 0),
        ("both values there", Some(None), both, 0),
        ("the address still differs", Some(None), renamed, 1),
    ] {
        let rig = rig();
        listed(&rig, 0x22, "home");
        let requested = rig
            .approvals
            .request(rename_to(0x22, "office", address), agent("a1"))
            .unwrap();
        let dialog = next_dialog(&rig.shown);
        rig.ops.with(|state| person(&mut state.peers));
        rig.approvals.sync_state(&rig.ops.snapshot());
        assert_eq!(rig.approvals.pending().len(), left, "{what}");
        eventually("the old dialog was dismissed", || {
            rig.dialogs.dismissed() == 1
        });
        dialog.answer(ApprovalAnswer::Approve);
        if left == 0 {
            assert_eq!(
                rig.approvals.answer(&requested.id, Decision::Approve, None),
                Err(NoRequest::Unknown),
                "{what}"
            );
        }
        assert_eq!(rig.ops.calls(), Vec::<String>::new(), "{what}");
    }
}

/// While the trusted list cannot be used its rows say nothing about the PC: the request stays as it was asked.
#[test]
fn a_rename_request_stays_while_the_list_is_not_usable() {
    for status in [
        PeerStatus::ListChangedOutside,
        PeerStatus::ListCorrupt("broken".to_string()),
        PeerStatus::KeyTransient("busy".to_string()),
    ] {
        let rig = rig();
        listed(&rig, 0x22, "home");
        rig.approvals
            .request(rename_to(0x22, "office", None), agent("a1"))
            .unwrap();
        let asked = rig.approvals.pending().remove(0);
        rig.ops.with(|state| {
            state.peers.clear();
            state.status = status.clone();
        });
        rig.approvals.sync_state(&rig.ops.snapshot());
        let asked = PendingRow {
            waits_for_ready: true,
            ..asked
        };
        assert!(rig.approvals.pending().contains(&asked), "{status:?}");
    }
}

/// The follower may be a snapshot behind: a PC listed since, and a request made about it, are not judged by the older state.
#[test]
fn a_rename_request_is_not_judged_by_a_state_older_than_it() {
    let rig = rig();
    let before = rig.ops.snapshot();
    listed(&rig, 0x22, "home");
    rig.approvals
        .request(rename_to(0x22, "office", None), agent("a1"))
        .unwrap();
    let asked = rig.approvals.pending();
    rig.approvals.sync_state(&before);
    assert_eq!(rig.approvals.pending(), asked);
}

/// ADR-0506 decision 4: a PC ignored this run still counts as one that tried to link — ignoring it before asking to add it does not
///   take the note off the add question.
#[test]
fn the_add_question_marks_a_pc_ignored_this_run() {
    let rig = rig();
    rig.ops.with(|state| {
        crate::link::peer::testing::knock(state, pc(0x33));
        state.knocks.ignore(Visitor::Pc, &pc(0x33), false).unwrap();
        assert!(state.knocks.list().is_empty(), "its row went");
    });
    rig.approvals
        .request(add(0x33, "Office"), agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown
            .body
            .contains("that PC tried to link to this one while it was not on the PC list"),
        "{}",
        shown.body
    );
}

/// The add question marks a PC that knocked uninvited, and a name another ID held earlier this run.
#[test]
fn the_add_question_marks_a_knocker_and_a_reused_name() {
    let rig = rig();
    listed(&rig, 0x22, "office");
    rig.approvals.sync_state(&rig.ops.snapshot());
    rig.ops.with(|state| {
        state.peers.clear();
        crate::link::peer::testing::knock(state, pc(0x33));
    });
    rig.approvals
        .request(add(0x33, "Office"), agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown
            .body
            .contains("that PC tried to link to this one while it was not on the PC list"),
        "{}",
        shown.body
    );
    assert!(
        shown
            .body
            .contains("the name \"Office\" belonged to another PC"),
        "{}",
        shown.body
    );
    assert!(
        shown.body.contains(&format!(
            "Earlier PC with that name: {}",
            pc(0x22).grouped()
        )),
        "{}",
        shown.body
    );
}

/// A network request holds only the fields asked for, shows from → to, and approving it later keeps a change made since.
#[test]
fn a_network_request_merges_with_the_settings_of_the_moment_it_is_approved() {
    let rig = rig();
    let patch = NetworkPatch {
        lan: Some(true),
        ..NetworkPatch::default()
    };
    let requested = rig
        .approvals
        .request(Change::SetNetwork(patch), agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.body.contains("Local network: off → on"),
        "{}",
        shown.body
    );
    assert!(
        !shown.body.contains("Relay server"),
        "unchanged fields are not listed: {}",
        shown.body
    );
    // The human changes the relay meanwhile.
    let relay = Helper::Url("https://relay.example.com".to_string());
    rig.ops.with(|state| state.network.relay = relay.clone());
    rig.approvals
        .answer(&requested.id, Decision::Approve, None)
        .unwrap();
    let network = rig.ops.state.lock().unwrap().network.clone();
    assert!(network.lan);
    assert_eq!(network.relay, relay, "the later relay change stays");
}

/// The accept-list question shows every PC with its full ID, however long the list is.
#[test]
fn the_accept_question_shows_every_pc_with_its_full_id() {
    let rig = rig();
    for byte in 1..=40 {
        listed(&rig, byte, &format!("pc{byte}"));
    }
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.approvals.sync_state(&rig.ops.snapshot());
    let row = &rig.approvals.pending()[0];
    assert!(
        row.text.body.starts_with("PC list: 40"),
        "{}",
        row.text.body
    );
    let ids: Vec<&str> = row
        .wording
        .changes
        .iter()
        .filter(|change| change.label == "PC ID")
        .map(|change| change.to.as_str())
        .collect();
    let all: Vec<String> = (1..=40).map(|byte| pc(byte).grouped()).collect();
    assert_eq!(ids, all);
    for id in &all {
        assert!(row.text.body.contains(id));
    }
}

/// Several machine ids → one adopt question at a time, which counts the others; its third answer starts fresh.
#[test]
fn adopt_asks_one_machine_at_a_time_and_its_third_answer_starts_fresh() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m-b".to_string(), "m-a".to_string(), "m-c".to_string()],
        }
    });
    rig.approvals.sync_state(&rig.ops.snapshot());
    let pending = rig.approvals.pending();
    assert_eq!(pending.len(), 1, "one question, not one per machine id");
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.body.contains("\"m-a\""),
        "the first by name: {}",
        shown.body
    );
    assert!(shown.body.contains("2 other machine ids"), "{}", shown.body);
    assert_eq!(shown.labels[2], "Start with a new ID");
    shown.answer(ApprovalAnswer::Third);
    eventually("started fresh", || rig.ops.calls() == ["startFresh"]);
}

#[test]
fn start_fresh_answers_only_the_adopt_request() {
    let rig = rig();
    let requested = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    assert_eq!(
        rig.approvals
            .answer(&requested.id, Decision::StartFresh, None),
        Err(NoRequest::NotAdopt)
    );
    assert_eq!(rig.approvals.pending().len(), 1, "the request still waits");
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    rig.approvals.sync_state(&rig.ops.snapshot());
    let adopt = rig
        .approvals
        .pending()
        .into_iter()
        .find(|row| row.kind == Kind::Adopt)
        .unwrap();
    assert_eq!(
        rig.approvals.answer(&adopt.id, Decision::StartFresh, None),
        Ok(Answered::Applied(Applied::Fresh(pc(0xDD))))
    );
}

/// While the adopt question is open, an agent's regenerate request says it starts fresh: a new ID and an empty list, the saved identity
///   left as it is (`PeerStore::start_fresh`).
#[test]
fn a_regenerate_request_during_adopt_says_it_starts_fresh_and_keeps_the_saved_identity() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    rig.approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let shown = rig.approvals.pending().remove(0).text;
    assert!(
        shown.heading.contains("instead of adopting"),
        "{}",
        shown.heading
    );
    assert!(
        shown.body.contains("a new ID and an empty PC list"),
        "{}",
        shown.body
    );
    assert!(shown.body.contains("stays as it is"), "{}", shown.body);
    assert!(!shown.body.contains("abandons"), "{}", shown.body);
}

fn adopt_or_fresh(state: &mut crate::link::peer::testing::FakeState) {
    state.status = PeerStatus::AdoptOrFresh {
        machines: vec!["m".to_string()],
    };
}

/// The person makes a new ID key themselves.
fn new_id_by_the_person(rig: &Rig) {
    rig.ops.regenerate().unwrap();
}

/// How many new ID keys were made, by whomever.
fn new_ids(rig: &Rig) -> usize {
    let calls = rig.ops.calls();
    let made = |call: &&String| ["regenerate", "startFresh"].contains(&call.as_str());
    calls.iter().filter(made).count()
}

/// T-221: a new-key request made while the adopt question was open says "instead of adopting"; after an adopt it is asked as what it does then, under
///   a new number — a yes before anybody was asked so applies nothing, and the first yes after it makes the new key.
// ADR-0586 decision 6
#[test]
fn a_fresh_start_request_comes_forward_after_an_adopt_as_a_new_key() {
    let rig = rig();
    rig.ops.with(adopt_or_fresh);
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let before = rig.approvals.pending().remove(0);
    assert!(before.text.heading.contains("instead of adopting"));
    rig.ops.with(|state| {
        state.status = PeerStatus::Ready;
        state.id = Some(pc(0xCC));
    });

    assert_eq!(
        rig.approvals.answer(&first.id, Decision::Approve, None),
        Err(NoRequest::Changed)
    );
    assert_eq!(new_ids(&rig), 0, "the adopted ID stays");
    let rows = rig.approvals.pending();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!((&row.id, row.waits_for_ready), (&first.id, false));
    assert_ne!(row.presentation, before.presentation);
    assert!(
        !row.text.heading.contains("instead of adopting"),
        "{}",
        row.text.heading
    );
    assert!(matches!(
        rig.approvals
            .answer(&first.id, Decision::Approve, Some(row.presentation)),
        Ok(Answered::Applied(Applied::Regenerated(_)))
    ));
    assert_eq!(new_ids(&rig), 1);
}

/// An approval of a new-key request whose operation still stands performs it — no question again.
#[test]
fn a_new_key_request_whose_operation_still_stands_is_applied() {
    let rig = rig();
    let request = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    assert!(matches!(
        rig.approvals.answer(&request.id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::Regenerated(_)))
    ));
    assert!(rig.approvals.pending().is_empty(), "nothing asked again");
}

/// The re-ask keeps "deny and don't ask again": an agent stopped meanwhile is not asked again — the approval still applies nothing.
#[test]
fn a_changed_new_key_request_of_a_stopped_agent_is_not_asked_again() {
    let rig = rig();
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let other = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let taken = take(&rig, &first.id);
    rig.approvals
        .answer(&other.id, Decision::DenyAndStop, None)
        .unwrap();
    new_id_by_the_person(&rig);
    assert_eq!(
        rig.approvals.carry_out(&taken, Decision::Approve),
        Answered::Reasked {
            now: Moved::Id,
            again: Err(Refusal::Stopped),
        }
    );
    assert!(lock(&rig.approvals.inner).pending.is_empty());
    assert_eq!(new_ids(&rig), 1, "the person's");
}

/// The request `id` as a yes takes it, before anything is applied.
fn take(rig: &Rig, id: &str) -> Request {
    let mut inner = lock(&rig.approvals.inner);
    let at = inner.position(id).expect("listed");
    rig.approvals
        .consume(&mut inner, at, Decision::Approve, rig.clock.now())
}

/// The person made a new ID while the dialog stood: its yes, meant for the old one, makes no second — the request is asked again, saying why.
#[test]
fn a_changed_new_key_request_approved_in_the_dialog_is_asked_again() {
    let rig = rig();
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let dialog = next_dialog(&rig.shown);
    new_id_by_the_person(&rig);
    dialog.answer(ApprovalAnswer::Approve);
    eventually("asked again", || {
        let pending = rig.approvals.pending();
        pending.len() == 1 && pending[0].id != first.id
    });
    assert_eq!(new_ids(&rig), 1, "the person's");
    // ADR-0519: the dialog that asks again shows why first (once the dialog rate lets it open).
    rig.clock.advance(DIALOG_RATE);
    rig.approvals.route_changed();
    let again = next_dialog(&rig.shown);
    assert!(
        again.body.starts_with(&format!("{ASKED_AGAIN}\n\n")),
        "{}",
        again.body
    );
}

/// A pending request's question body, in English and in Korean.
fn bodies(rig: &Rig, id: &str) -> (String, String) {
    let inner = lock(&rig.approvals.inner);
    let question = inner
        .pending
        .iter()
        .find(|r| r.id == id)
        .expect("pending")
        .text
        .question();
    (question.en.body, question.ko.body)
}

const ASKED_AGAIN: &str =
    "Asked again — approving the earlier question would have done something else, so nothing was changed.";
// hangul-ok-begin — the Korean copy of the re-ask sentence (ADR-0519)
const ASKED_AGAIN_KO: &str =
    "다시 묻습니다 — 앞의 질문을 승인했다면 다른 작업이 실행되었을 것이므로 아무것도 바꾸지 않았습니다.";
// hangul-ok-end

/// ADR-0519: a question asked again as a new request leads with why, in both languages — also after it was taken back and written anew; the first
///   asking does not, and a re-ask refused asks nothing.
#[test]
fn only_a_question_asked_again_as_a_new_request_leads_with_why() {
    let rig = rig();
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let (en, ko) = bodies(&rig, &first.id);
    assert!(
        !en.contains(ASKED_AGAIN) && !ko.contains(ASKED_AGAIN_KO),
        "{en}"
    );
    new_id_by_the_person(&rig);
    let Ok(Answered::Reasked {
        now: Moved::Id,
        again: Ok(again),
    }) = rig.approvals.answer(&first.id, Decision::Approve, None)
    else {
        panic!("asked again");
    };
    assert!(!again.existing);
    assert_ne!(again.id, first.id, "a new request id");
    let rows = rig.approvals.pending();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (&rows[0].id, &rows[0].agent),
        (&again.id, &Some(agent("a1")))
    );
    let leads_with_why = || {
        let (en, ko) = bodies(&rig, &again.id);
        assert!(en.starts_with(&format!("{ASKED_AGAIN}\n\n")), "{en}");
        assert!(ko.starts_with(&format!("{ASKED_AGAIN_KO}\n\n")), "{ko}");
        assert_eq!(en.matches(ASKED_AGAIN).count(), 1, "one sentence: {en}");
    };
    leads_with_why();
    for status in [PeerStatus::IdentityInUse, PeerStatus::Ready] {
        rig.ops.with(|state| state.status = status.clone());
        rig.approvals.sync();
    }
    assert_ne!(
        rig.approvals.pending()[0].presentation,
        rows[0].presentation
    );
    leads_with_why();

    // Not asked again: no question carries it.
    let rig = self::rig();
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let other = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let taken = take(&rig, &first.id);
    rig.approvals
        .answer(&other.id, Decision::DenyAndStop, None)
        .unwrap();
    new_id_by_the_person(&rig);
    assert!(matches!(
        rig.approvals.carry_out(&taken, Decision::Approve),
        Answered::Reasked {
            again: Err(Refusal::Stopped),
            ..
        }
    ));
    assert!(lock(&rig.approvals.inner).pending.iter().all(|r| !r
        .text
        .question()
        .en
        .body
        .contains(ASKED_AGAIN)));
}

/// ADR-0372: every question is written in Korean too, and the Korean text is not the English one.
#[test]
fn every_question_has_a_korean_text() {
    let q = text::change_question(
        &text::Asked::RegenerateKey {
            instead_of_adopting: false,
            phones: false,
        },
        "a1",
        Some("lead"),
        None,
        "r1",
    )
    .question();
    for (en, ko) in [
        (&q.en.title, &q.ko.title),
        (&q.en.heading, &q.ko.heading),
        (&q.en.body, &q.ko.body),
        (
            q.en.approve.as_ref().unwrap(),
            q.ko.approve.as_ref().unwrap(),
        ),
        (&q.en.deny, &q.ko.deny),
    ] {
        assert!(!ko.is_empty() && ko != en, "{en:?} / {ko:?}");
    }
    let accept = text::accept_list_question(false, &[], &[], None, "r2").question();
    assert_ne!(accept.en.heading, accept.ko.heading);
    let adopt = text::adopt_question("m", 0, &SavedPhones::Damaged, "r3").question();
    assert!(adopt.en.third.is_some() && adopt.ko.third.is_some());
    assert_ne!(adopt.en.third, adopt.ko.third);
    assert!(
        q.en.body.ends_with("Request: r1"),
        "no expiry frozen in the dialog: {}",
        q.en.body
    );
}

// ── round 2 ──

/// A network request lists every field it names, also one equal to the current value — the human sees each value approving writes.
#[test]
fn a_network_request_lists_every_named_field_even_an_equal_one() {
    let rig = rig();
    let patch = NetworkPatch {
        relay: Some(Helper::Default),
        lan: Some(false),
        ..NetworkPatch::default()
    };
    rig.approvals
        .request(Change::SetNetwork(patch), agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.body.contains(
            "Relay server address: n0's public servers (default) → n0's public servers (default)"
        ),
        "{}",
        shown.body
    );
    assert!(
        shown.body.contains("Local network: off → off"),
        "{}",
        shown.body
    );
    assert!(
        !shown.body.contains("This PC's port"),
        "an unnamed field is not listed: {}",
        shown.body
    );
}

/// A named field changed between the request and the approval: the request's value wins (that is what the human approved), and the
///   answer says which field it replaced.
#[test]
fn an_approved_network_request_reports_a_named_field_that_moved_since() {
    let rig = rig();
    let patch = NetworkPatch {
        relay: Some(Helper::Default),
        ..NetworkPatch::default()
    };
    let requested = rig
        .approvals
        .request(Change::SetNetwork(patch), agent("a1"))
        .unwrap();
    rig.ops
        .with(|state| state.network.relay = Helper::Url("https://relay.example.com".to_string()));
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::NetworkMoved(vec!["relay"])))
    );
    assert_eq!(rig.ops.state.lock().unwrap().network.relay, Helper::Default);
}

/// C3: `stop` waits for an answer being applied, and nothing is answered or applied after it began.
#[test]
fn stop_waits_for_an_answer_being_applied_and_nothing_applies_after_it() {
    let rig = rig();
    let (release, hold) = std::sync::mpsc::channel();
    *rig.ops.hold_apply.lock().unwrap() = Some(hold);
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let other = rig.approvals.request(add(2, "pc2"), agent("a2")).unwrap();
    next_dialog(&rig.shown).answer(ApprovalAnswer::Approve);
    eventually("the approval is being applied", || {
        rig.ops
            .apply_entered
            .load(std::sync::atomic::Ordering::SeqCst)
    });

    let approvals = rig.approvals.clone();
    let stopping = std::thread::spawn(move || approvals.stop());
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !stopping.is_finished(),
        "stop waits for the answer being applied"
    );
    release.send(()).unwrap();
    stopping.join().unwrap();
    assert_eq!(
        rig.ops.calls(),
        ["add pc1"],
        "the answer that began before the stop completed"
    );

    *rig.ops.hold_apply.lock().unwrap() = None;
    assert_eq!(
        rig.approvals.answer(&other.id, Decision::Approve, None),
        Err(NoRequest::Unknown),
        "after the stop no request is left to answer"
    );
    assert!(rig.approvals.pending().is_empty());
    assert_eq!(
        rig.approvals.request(add(3, "pc3"), agent("a1")),
        Err(Refusal::Stopping)
    );
    assert_eq!(rig.ops.calls(), ["add pc1"]);
}

/// D1: a no to the adopt question silences the question as a whole for the run — no other machine id is asked instead.
#[test]
fn declining_the_adopt_question_holds_it_for_the_run() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = status_of_kind(Kind::Adopt));
    rig.approvals.sync();
    let shown = next_dialog(&rig.shown);
    assert_eq!(shown.labels[1], "Cancel");
    shown.answer(ApprovalAnswer::Deny);
    eventually("the deny was taken", || {
        rig.approvals.pending()[0].put_off == Some(PutOff::Run)
    });
    rig.clock.advance(REQUEST_TTL);
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m-b".to_string()],
        }
    });
    rig.approvals.sync();
    let rows = rig.approvals.pending();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].wording.changes[0].to, "\"m-b\"");
    assert_eq!(rows[0].put_off, Some(PutOff::Run));
    eventually("the dialog thread saw it all", || {
        rig.approvals.ask.dialog_settled()
    });
    assert_eq!(
        rig.dialogs.asked(),
        1,
        "neither m-a nor m-b is asked again this run"
    );
    assert!(rig.ops.calls().is_empty());
}

/// D3: a stack of combining marks is kept to two per character, and quote look-alikes are escaped like `"`.
#[test]
fn visible_text_caps_combining_marks_and_escapes_quote_lookalikes() {
    let stacked = format!("a{}b", "\u{0301}".repeat(40));
    assert_eq!(text::visible(&stacked, 80), "a\u{0301}\u{0301}\u{FFFD}b");
    for c in [
        '"', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}', '\u{201E}', '\u{201F}', '\u{00AB}',
        '\u{00BB}', '\u{2033}', '\u{2036}', '\u{275D}', '\u{275E}', '\u{301D}', '\u{301E}',
        '\u{301F}', '\u{FF02}', '\u{02BA}', '\u{3003}',
        // The corner brackets mark names in a Korean heading; the rest look like them or like quotes.
        '\u{300C}', '\u{300D}', '\u{300E}', '\u{300F}', '\u{FE41}', '\u{FE42}', '\u{FE43}',
        '\u{FE44}', '\u{FF62}', '\u{FF63}', '\u{02EE}', '\u{231C}', '\u{231D}', '\u{231E}',
        '\u{231F}', '\u{2E22}', '\u{2E23}', '\u{2E24}', '\u{2E25}', '\u{250C}', '\u{2510}',
        '\u{2514}', '\u{2518}',
    ] {
        assert_eq!(
            quote(&format!("x{c}y")),
            "\"x\\\"y\"",
            "U+{:04X} is escaped like a quote",
            u32::from(c)
        );
    }
}

// ── round 3 ──

/// E2: only stacking marks are capped — conjoining jamo and an Indic conjunct keep every code point.
#[test]
fn visible_text_keeps_every_letter_of_a_cluster() {
    let jamo = "\u{1100}\u{1161}\u{11A8}";
    assert_eq!(
        text::visible(jamo, 80),
        jamo,
        "a syllable written in conjoining jamo keeps its final consonant"
    );
    let conjunct = "\u{0915}\u{094D}\u{0937}\u{093F}";
    assert_eq!(text::visible(conjunct, 80), conjunct);
    assert_eq!(quote("\u{2018}x\u{00BB}"), "\"\\\"x\\\"\"");
}

/// E3: shutdown does not wait without end for an apply that hangs — at most `STOP_WAIT`, then it goes on; nothing new gets through.
#[test]
fn stop_waits_for_a_hanging_apply_only_for_its_bound() {
    let rig = rig();
    let (release, hold) = std::sync::mpsc::channel();
    *rig.ops.hold_apply.lock().unwrap() = Some(hold);
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let other = rig.approvals.request(add(2, "pc2"), agent("a2")).unwrap();
    next_dialog(&rig.shown).answer(ApprovalAnswer::Approve);
    eventually("the approval is being applied", || {
        rig.ops
            .apply_entered
            .load(std::sync::atomic::Ordering::SeqCst)
    });
    let started = std::time::Instant::now();
    rig.approvals.stop();
    let waited = started.elapsed();
    assert!(waited >= STOP_WAIT, "it waited its bound: {waited:?}");
    assert!(
        waited < STOP_WAIT * 2 + Duration::from_secs(5),
        "and not much longer: {waited:?}"
    );
    assert_eq!(
        rig.approvals.answer(&other.id, Decision::Approve, None),
        Err(NoRequest::Unknown)
    );
    assert_eq!(
        rig.approvals.request(add(3, "pc3"), agent("a1")),
        Err(Refusal::Stopping)
    );
    release.send(()).unwrap();
    eventually("the hanging apply finishes on its own", || {
        rig.ops.calls() == ["add pc1"]
    });
}

// ── round 4 ──

/// F1: marks outside the stacking blocks are bounded by the per-character limit; one U+FFFD marks what was dropped.
#[test]
fn every_cluster_is_bounded_and_whole_letters_fit() {
    for mark in ['\u{0654}', '\u{0E49}'] {
        let shown = text::visible(&format!("a{}b", mark.to_string().repeat(100)), 80);
        assert_eq!(
            shown.chars().filter(|c| *c == '\u{FFFD}').count(),
            1,
            "{shown:?}"
        );
        assert_eq!(
            shown.chars().count(),
            text::MAX_CLUSTER_CHARS + 2,
            "{shown:?}"
        );
        assert!(shown.ends_with("\u{FFFD}b"), "{shown:?}");
    }
    let jamo = "\u{1100}\u{1161}\u{11A8}";
    assert_eq!(text::visible(jamo, 80), jamo);
    // Seven code points, one grapheme (man, ZWJ, woman, ZWJ, girl, ZWJ, boy).
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}";
    assert_eq!(family.chars().count(), 7);
    let shown = text::visible(family, 80);
    assert_eq!(
        shown.chars().count(),
        7,
        "kept whole (each ZWJ shows as U+FFFD, the invisible-character rule): {shown:?}"
    );
}

/// F2: the request is written from the state the gate checked — not a later read — and a missing "from" reports every named field.
#[test]
fn a_network_request_is_written_from_the_state_the_caller_checked() {
    let rig = rig();
    let patch = NetworkPatch {
        relay: Some(Helper::Url("https://relay.example.net".to_string())),
        ..NetworkPatch::default()
    };
    let seen = rig.ops.snapshot();
    // The state turns unreadable after the check; the request still has the settings that were checked.
    rig.ops.with(|state| state.network_unknown = true);
    let requested = rig
        .approvals
        .request_seen(Change::SetNetwork(patch.clone()), agent("a1"), Some(seen))
        .unwrap();
    rig.ops.with(|state| {
        state.network_unknown = false;
        state.network.relay = Helper::Url("https://relay.example.com".to_string());
    });
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::NetworkMoved(vec!["relay"]))),
        "the drift since the checked state is reported"
    );
    rig.ops.with(|state| state.network_unknown = true);
    assert_eq!(
        rig.approvals
            .request(Change::SetNetwork(patch), agent("a1")),
        Err(Refusal::NetworkUnknown),
        "no known settings — refused"
    );
}

/// C3 QA: the stop gate's own deadline — an answer applied through `answer` on a thread of its own (not the dialog thread), held past the
///   bound: `stop` waits for it `STOP_WAIT` and not much longer. The dialog thread is idle here, so its own stop wait cannot stand in.
#[test]
fn stop_waits_its_own_bound_for_an_answer_applied_off_the_dialog_thread() {
    let rig = rig();
    let (release, hold) = std::sync::mpsc::channel();
    *rig.ops.hold_apply.lock().unwrap() = Some(hold);
    let request = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let approvals = rig.approvals.clone();
    let answering =
        std::thread::spawn(move || approvals.answer(&request.id, Decision::Approve, None));
    eventually("the approval is being applied", || {
        rig.ops
            .apply_entered
            .load(std::sync::atomic::Ordering::SeqCst)
    });
    let started = std::time::Instant::now();
    rig.approvals.stop();
    let waited = started.elapsed();
    assert!(waited >= STOP_WAIT, "it waited its bound: {waited:?}");
    assert!(
        waited < STOP_WAIT + Duration::from_secs(2),
        "and returned soon after it: {waited:?}"
    );
    release.send(()).unwrap();
    assert!(answering.join().unwrap().is_ok());
    assert_eq!(rig.ops.calls(), ["add pc1"]);
}

/// The app's copy of a question follows the language the shell set (ADR-0406), read anew on each `pending()` — a switch re-words
///   the cards on the next broadcast.
#[test]
fn a_pending_rows_question_is_in_the_language_the_shell_set() {
    let ops = Arc::new(FakeOps::default());
    let (dialogs, _shown) = FakeDialogs::new();
    let language = Arc::new(FakeLanguage::default());
    // The app's UI is built, so no dialog takes the question.
    let app = Arc::new(FakeApp::default());
    app.set_present(true);
    let approvals = Approvals::start(
        source(ops.clone()),
        dialogs,
        app,
        language.clone(),
        Arc::new(ManualClock::new()),
        &crate::ask_user::fakes::runtime(),
    );
    approvals.request(add(0x22, "laptop"), agent("a1")).unwrap();
    let (en, ko) = {
        let inner = lock(&approvals.inner);
        let asked = inner.pending[0].text.question();
        (asked.en, asked.ko)
    };
    assert_ne!(en, ko);
    assert_eq!(approvals.pending()[0].text, en);
    language.set(crate::ask_user::Lang::Ko);
    assert_eq!(approvals.pending()[0].text, ko);
    approvals.stop();
}

// ── the network fields of S37's PC connection settings (ADR-0463 · ADR-0394 decision 6) ──

// hangul-ok-begin — the Korean copy of the network question lines (daemon en/ko table, ADR-0406)

/// The question for `patch` over `from`, in English and Korean — Local network announcing "DESKTOP-1".
fn network_question(from: &NetworkSettings, patch: &NetworkPatch) -> (String, String) {
    let asked = text::Asked::SetNetwork {
        from,
        patch,
        lan_name: Some("DESKTOP-1"),
    };
    let q = text::change_question(&asked, "a1", Some("lead"), None, "r1").question();
    (q.en.body, q.ko.body)
}

/// The port External direct opens by default in this build.
fn fixed_port() -> u16 {
    NetworkSettings::default().fixed_port(crate::link::peer::runtime::LinkSettings::dev_build())
}

/// Asserts the question for a patch naming one field shows that field's from → to line in both languages.
fn assert_network_line(from: &NetworkSettings, patch: NetworkPatch, en: &str, ko: &str) {
    let (en_body, ko_body) = network_question(from, &patch);
    assert!(en_body.contains(en), "{en:?} missing from:\n{en_body}");
    assert!(ko_body.contains(ko), "{ko:?} missing from:\n{ko_body}");
}

#[test]
fn a_network_question_shows_the_switch_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            enabled: Some(false),
            ..NetworkPatch::default()
        },
        "Connect with other PCs: off → off",
        "다른 PC와 연결: 꺼짐 → 꺼짐",
    );
}

#[test]
fn a_network_question_shows_same_network_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            lan: Some(true),
            ..NetworkPatch::default()
        },
        "Local network: off → on — announced as \"DESKTOP-1\"",
        "로컬 네트워크: 꺼짐 → 켜짐 — \"DESKTOP-1\"로 알림",
    );
}

#[test]
fn a_network_question_shows_the_relay_switch_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            relay_on: Some(true),
            ..NetworkPatch::default()
        },
        "Relay server: off → on — n0's public servers (default)",
        "릴레이 서버: 꺼짐 → 켜짐 — n0 공개 서버(기본값)",
    );
}

#[test]
fn a_network_question_shows_the_relay_server_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            relay: Some(Helper::Url("https://relay.example.net".to_string())),
            ..NetworkPatch::default()
        },
        "Relay server address: n0's public servers (default) → https://relay.example.net",
        "릴레이 서버 주소: n0 공개 서버(기본값) → https://relay.example.net",
    );
}

#[test]
fn a_network_question_shows_external_direct_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            direct: Some(true),
            ..NetworkPatch::default()
        },
        &format!(
            "External direct connection: off → on — port {}",
            fixed_port()
        ),
        &format!("외부 직접 연결: 꺼짐 → 켜짐 — 포트 {}", fixed_port()),
    );
}

#[test]
fn a_network_question_shows_the_port_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            port: Some(Some(5000)),
            ..NetworkPatch::default()
        },
        "This PC's port: default → 5000",
        "내 포트: 기본값 → 5000",
    );
}

#[test]
fn a_network_question_shows_the_lookup_switch_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            lookup_on: Some(true),
            ..NetworkPatch::default()
        },
        "Address lookup server: off → on — n0's public servers (default)",
        "주소 조회 서버: 꺼짐 → 켜짐 — n0 공개 서버(기본값)",
    );
}

#[test]
fn a_network_question_shows_the_lookup_server_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            address_lookup: Some(Helper::Url("https://dns.example.net/pkarr".to_string())),
            ..NetworkPatch::default()
        },
        "Address lookup server address: n0's public servers (default) → https://dns.example.net \"/pkarr\"",
        "주소 조회 서버 주소: n0 공개 서버(기본값) → https://dns.example.net \"/pkarr\"",
    );
}

#[test]
fn a_network_question_shows_the_lan_name_from_and_to() {
    assert_network_line(
        &NetworkSettings::default(),
        NetworkPatch {
            lan_name: Some(Some("office".to_string())),
            ..NetworkPatch::default()
        },
        "This PC's name on the local network: the computer name (default) → \"office\"",
        "로컬 네트워크에 알리는 이름: 컴퓨터 이름(기본값) → \"office\"",
    );
}

fn enable_question(from: &NetworkSettings, lan_name: Option<&str>) -> Question {
    text::change_question(
        &text::Asked::Enable { from, lan_name },
        "a1",
        None,
        None,
        "r1",
    )
    .question()
}

/// Asserts each of `lines` is a whole line of `body`.
fn assert_lines(body: &str, lines: &[&str]) {
    for line in lines {
        assert!(
            body.lines().any(|l| l == *line),
            "{line:?} is no line of:\n{body}"
        );
    }
}

/// An agent's `--enabled true` alone is the turn-on request: its own kind, and its body lists every method that starts, each with what
///   it announces, contacts or opens. Local network is always one of them: the switch turns it on (ADR-0548 d5).
#[test]
fn the_enable_question_lists_the_methods_that_start_with_it() {
    let patch = NetworkPatch {
        enabled: Some(true),
        ..NetworkPatch::default()
    };
    assert_eq!(Change::SetNetwork(patch.clone()).kind(), Kind::Enable);
    assert_eq!(Kind::Enable.word(), "enable");
    let from = NetworkSettings {
        lan: true,
        relay_on: true,
        relay: Helper::Url("https://relay.example.net".to_string()),
        direct: true,
        port: Some(5000),
        lookup_on: true,
        ..NetworkSettings::default()
    };
    let q = enable_question(&from, Some("DESKTOP-1"));
    assert_eq!(q.kind, "enable");
    assert_lines(
        &q.en.body,
        &[
            "Connect with other PCs: off → on",
            "Local network: on — announced as \"DESKTOP-1\"",
            "Relay server: on — https://relay.example.net",
            "External direct connection: on — port 5000",
            "Address lookup server: on — n0's public servers (default)",
        ],
    );
    assert_lines(
        &q.ko.body,
        &[
            "주소 조회 서버: 켜짐 — n0 공개 서버(기본값)",
            "로컬 네트워크: 켜짐 — \"DESKTOP-1\"로 알림",
        ],
    );
    assert!(
        q.en.body
            .contains("Other devices on the local network can then see this PC's name and ID."),
        "{}",
        q.en.body
    );
    // No name, no computer name and no ID yet: the name comes from the ID approving creates.
    let unnamed = enable_question(&from, None);
    assert_lines(
        &unnamed.en.body,
        &["Local network: on — announced as \"PC-\" and the end of the ID this PC gets"],
    );
    let none_on = enable_question(&NetworkSettings::default(), Some("DESKTOP-1"));
    assert_lines(
        &none_on.en.body,
        &["Local network: off → on — announced as \"DESKTOP-1\""],
    );
    assert!(
        !none_on.en.body.contains("Relay"),
        "nothing of a method that stays off: {}",
        none_on.en.body
    );
    let relay_only = NetworkSettings {
        relay_on: true,
        ..NetworkSettings::default()
    };
    let asked = enable_question(&relay_only, Some("DESKTOP-1"));
    assert_lines(
        &asked.en.body,
        &[
            "Local network: off → on — announced as \"DESKTOP-1\"",
            "Relay server: on — n0's public servers (default)",
        ],
    );
    assert!(
        asked
            .en
            .body
            .contains("Other devices on the local network can then see this PC's name and ID."),
        "{}",
        asked.en.body
    );
    // The same when the request names other fields too.
    let (en, _) = network_question(
        &relay_only,
        &NetworkPatch {
            lookup_on: Some(true),
            ..patch.clone()
        },
    );
    assert_lines(
        &en,
        &["Local network: off → on — announced as \"DESKTOP-1\""],
    );
    // Naming anything besides `enabled: true` is an ordinary network change.
    let more = NetworkPatch {
        lan: Some(true),
        ..patch
    };
    assert_eq!(Change::SetNetwork(more).kind(), Kind::SetNetwork);
}

/// Turning on what is on already changes nothing, and the question does not claim it does.
#[test]
fn the_enable_question_of_a_switch_already_on_says_nothing_changes() {
    let on = NetworkSettings {
        enabled: true,
        ..NetworkSettings::default()
    };
    let q = enable_question(&on, Some("DESKTOP-1"));
    assert_lines(
        &q.en.body,
        &[
            "Connect with other PCs: on → on",
            "It is already on — allowing changes nothing.",
        ],
    );
    assert!(!q.en.body.contains("Local network"), "{}", q.en.body);
}

/// The finished text in both languages, as the app gets it.
fn finished(worded: &text::Worded) -> Question {
    Question {
        en: worded.en.finished(),
        ko: worded.ko.finished(),
        ..worded.question()
    }
}

/// The accept-list question shows the switch and each method with its value; a value kept while its method is off reads as kept, and
///   "turns on connections to other PCs" is said only when the switch is on.
#[test]
fn the_accept_question_shows_the_method_flags_and_says_links_turn_on_only_when_the_switch_is_on() {
    let off = NetworkSettings {
        relay: Helper::Url("https://relay.example.net".to_string()),
        ..NetworkSettings::default()
    };
    let q = finished(&text::accept_list_question(
        false,
        &[],
        &[],
        Some(&off),
        "r1",
    ));
    let direct = format!(
        "External direct connection: off (kept: port {})",
        fixed_port()
    );
    for line in [
        "Connect with other PCs: off",
        "Local network: off",
        "Relay server: off (kept: https://relay.example.net)",
        direct.as_str(),
        "Address lookup server: off (kept: n0's public servers (default))",
        "This PC's name on the local network: the computer name (default)",
    ] {
        assert!(
            q.en.body.contains(line),
            "{line:?} missing from:\n{}",
            q.en.body
        );
    }
    assert!(
        !q.en.body.contains("turns on connections to other PCs"),
        "{}",
        q.en.body
    );
    assert!(q.en.body.contains("stay off until"), "{}", q.en.body);
    assert!(
        q.ko.body
            .contains("릴레이 서버: 꺼짐 (보관된 값: https://relay.example.net)"),
        "{}",
        q.ko.body
    );

    // The switch on with every method off turns nothing on either.
    let switch_only = NetworkSettings {
        enabled: true,
        ..off.clone()
    };
    let q = finished(&text::accept_list_question(
        false,
        &[],
        &[],
        Some(&switch_only),
        "r1",
    ));
    assert!(
        !q.en.body.contains("turns on connections to other PCs"),
        "{}",
        q.en.body
    );

    let on = NetworkSettings {
        enabled: true,
        lookup_on: true,
        ..off
    };
    let q = finished(&text::accept_list_question(
        false,
        &[],
        &[],
        Some(&on),
        "r1",
    ));
    assert!(
        q.en.body.contains("Connect with other PCs: on"),
        "{}",
        q.en.body
    );
    assert!(
        q.en.body
            .contains("Address lookup server: on — n0's public servers (default)"),
        "{}",
        q.en.body
    );
    assert!(
        q.en.body
            .contains("Accepting turns on connections to other PCs"),
        "{}",
        q.en.body
    );
    let damaged = finished(&text::accept_list_question(true, &[], &[], Some(&on), "r1"));
    assert!(
        !damaged
            .en
            .body
            .contains("turns on connections to other PCs"),
        "{}",
        damaged.en.body
    );
}

/// ADR-0548 d5: turning the switch on brings Local network with it, so the switch alone is what is missing while it is off; a method is
///   named only for a switch that is on already, and never for a damaged file, whose defaults have the switch off.
#[test]
fn the_accept_question_names_what_still_has_to_be_turned_on() {
    let off = NetworkSettings::default();
    let switch_only = NetworkSettings {
        enabled: true,
        ..NetworkSettings::default()
    };
    for network in [&off, &switch_only] {
        let q = text::accept_list_question(false, &[], &[], Some(network), "r1");
        assert_eq!(
            q.en.consequence,
            "Accepting keeps this list as it is now. Connections to other PCs stay off until you turn on “Connect with other PCs” or, if it is on, a connection method.",
        );
        assert_eq!(
            q.ko.consequence,
            "받아들이면 지금 목록이 그대로 유지됩니다. 다른 PC와의 연결은 꺼져 있습니다. 연결하려면 「다른 PC와 연결」을 켜세요. 이미 켜져 있으면 연결 방법을 하나 켜세요.",
        );
    }
    let damaged = text::accept_list_question(true, &[], &[], Some(&switch_only), "r1");
    assert_eq!(
        damaged.en.consequence,
        "Accepting starts an empty list with default network settings (the damaged file is set aside). Connections to other PCs stay off until you turn on “Connect with other PCs”.",
    );
    assert_eq!(
        damaged.ko.consequence,
        "받아들이면 빈 목록과 기본 네트워크 설정으로 시작합니다(손상된 파일은 따로 보관됩니다). 다른 PC와의 연결은 꺼져 있습니다. 연결하려면 「다른 PC와 연결」을 켜세요.",
    );
}

/// A change that turns the switch on and names other fields lists every method that starts — also ones kept on that it does not name.
#[test]
fn a_mixed_turn_on_lists_the_kept_methods_that_start() {
    let from = NetworkSettings {
        relay_on: true,
        relay: Helper::Url("https://relay.example.net".to_string()),
        lookup_on: true,
        ..NetworkSettings::default()
    };
    let patch = NetworkPatch {
        enabled: Some(true),
        lan: Some(false),
        ..NetworkPatch::default()
    };
    assert_eq!(Change::SetNetwork(patch.clone()).kind(), Kind::SetNetwork);
    let (en, ko) = network_question(&from, &patch);
    for line in [
        "Connect with other PCs: off → on",
        "Local network: off → off",
        "Relay server: on — https://relay.example.net",
        "Address lookup server: on — n0's public servers (default)",
        "every method shown as on",
    ] {
        assert!(en.contains(line), "{line:?} missing from:\n{en}");
    }
    assert!(
        ko.contains("주소 조회 서버: 켜짐 — n0 공개 서버(기본값)"),
        "{ko}"
    );
    // Local network refused by name with no other method on: nothing starts, and the question says so.
    let (en, ko) = network_question(&NetworkSettings::default(), &patch);
    assert!(en.contains("No connection method is on"), "{en}");
    assert!(ko.contains("켜진 연결 방법이 없습니다"), "{ko}");
    // Not a turn-on: the methods it does not name are not listed.
    let (en, _) = network_question(
        &from,
        &NetworkPatch {
            lan: Some(true),
            ..NetworkPatch::default()
        },
    );
    assert!(!en.contains("Relay server:"), "{en}");
}

/// ADR-0394 d6: a turn-on approved after its methods or servers moved starts nothing the question did not list — refused, nothing
///   written; one that still matches applies.
#[test]
fn an_approved_turn_on_is_refused_when_what_it_starts_moved_since_it_was_asked() {
    for patch in [
        NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        },
        NetworkPatch {
            enabled: Some(true),
            lan: Some(false),
            ..NetworkPatch::default()
        },
    ] {
        let rig = rig();
        let requested = rig
            .approvals
            .request(Change::SetNetwork(patch.clone()), agent("a1"))
            .unwrap();
        rig.ops.with(|state| state.network.lookup_on = true);
        let answered = rig.approvals.answer(&requested.id, Decision::Approve, None);
        assert!(
            matches!(
                answered,
                Ok(Answered::Reasked {
                    now: Moved::Network,
                    again: Ok(_)
                })
            ),
            "{patch:?}: {answered:?}"
        );
        assert!(
            !rig.ops.state.lock().unwrap().network.enabled,
            "nothing written"
        );

        let requested = rig
            .approvals
            .request(Change::SetNetwork(patch.clone()), agent("a1"))
            .unwrap();
        assert_eq!(
            rig.approvals.answer(&requested.id, Decision::Approve, None),
            Ok(Answered::Applied(Applied::Done)),
            "{patch:?}"
        );
        assert!(rig.ops.state.lock().unwrap().network.enabled);
    }
}

/// A network request that moved and is approved in the OS dialog is not used up in silence: nothing is applied, and the dialog asks the
///   same change of the same agent again — why first, then the question as the settings are now — whose yes applies it.
#[test]
fn a_moved_network_request_approved_in_the_dialog_is_asked_again_from_the_settings_now() {
    let visible = "Other devices on the local network can then see this PC's name and ID.";
    let rig = rig();
    let first = rig
        .approvals
        .request(
            Change::SetNetwork(NetworkPatch {
                lan: Some(true),
                ..NetworkPatch::default()
            }),
            agent("a1"),
        )
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(!shown.body.contains(visible), "{}", shown.body);
    // The person turns the switch on while it waits.
    rig.ops.with(|state| state.network.enabled = true);
    shown.answer(ApprovalAnswer::Approve);
    eventually("asked again", || {
        let pending = rig.approvals.pending();
        pending.len() == 1 && pending[0].id != first.id
    });
    assert!(
        !rig.ops.state.lock().unwrap().network.lan,
        "nothing written"
    );
    let row = rig.approvals.pending().remove(0);
    assert_eq!(row.agent, Some(agent("a1")));

    rig.clock.advance(DIALOG_RATE);
    rig.approvals.route_changed();
    let again = next_dialog(&rig.shown);
    assert!(
        again.body.starts_with(&format!("{ASKED_AGAIN}\n\n")),
        "{}",
        again.body
    );
    assert!(again.body.contains(visible), "{}", again.body);
    again.answer(ApprovalAnswer::Approve);
    eventually("applied", || rig.ops.state.lock().unwrap().network.lan);
    assert!(rig.approvals.pending().is_empty());
}

/// ADR-0394 d6: a request asked while the switch was on, approved after it went off, would turn it on unseen — refused, though nothing
///   else moved (what it starts moving is the test above).
#[test]
fn an_approved_request_asked_while_on_does_not_turn_the_switch_back_on() {
    for patch in [
        NetworkPatch {
            enabled: Some(true),
            ..NetworkPatch::default()
        },
        NetworkPatch {
            enabled: Some(true),
            lan: Some(false),
            ..NetworkPatch::default()
        },
    ] {
        let rig = rig();
        rig.ops.with(|state| state.network.enabled = true);
        let requested = rig
            .approvals
            .request(Change::SetNetwork(patch.clone()), agent("a1"))
            .unwrap();
        rig.ops.with(|state| state.network.enabled = false);
        let answered = rig.approvals.answer(&requested.id, Decision::Approve, None);
        assert!(
            matches!(
                answered,
                Ok(Answered::Reasked {
                    now: Moved::Network,
                    again: Ok(_)
                })
            ),
            "{patch:?}: {answered:?}"
        );
        assert!(
            !rig.ops.state.lock().unwrap().network.enabled,
            "nothing written"
        );
    }
}

/// ADR-0394 d6: with the switch on, an approved request that switches a method on starts it only with the server, port or LAN name
///   its question showed — one that moved since is refused, nothing written; one that still matches applies.
#[test]
fn an_approved_method_turn_on_is_refused_when_its_server_port_or_name_moved_since_it_was_asked() {
    type Moved = fn(&mut NetworkSettings);
    let cases: [(NetworkPatch, Moved, fn(&NetworkSettings) -> bool); 4] = [
        (
            NetworkPatch {
                lookup_on: Some(true),
                ..NetworkPatch::default()
            },
            |n| n.address_lookup = Helper::Url("https://dns.example.net".to_string()),
            |n| n.lookup_on,
        ),
        (
            NetworkPatch {
                relay_on: Some(true),
                ..NetworkPatch::default()
            },
            |n| n.relay = Helper::Url("https://relay.example.net".to_string()),
            |n| n.relay_on,
        ),
        (
            NetworkPatch {
                direct: Some(true),
                ..NetworkPatch::default()
            },
            |n| n.port = Some(5000),
            |n| n.direct,
        ),
        (
            NetworkPatch {
                lan: Some(true),
                ..NetworkPatch::default()
            },
            |n| n.lan_name = Some("office".to_string()),
            |n| n.lan,
        ),
    ];
    for (patch, moved, is_on) in cases {
        let rig = rig();
        rig.ops.with(|state| state.network.enabled = true);
        let requested = rig
            .approvals
            .request(Change::SetNetwork(patch.clone()), agent("a1"))
            .unwrap();
        rig.ops.with(|state| moved(&mut state.network));
        let answered = rig.approvals.answer(&requested.id, Decision::Approve, None);
        assert!(
            matches!(
                answered,
                Ok(Answered::Reasked {
                    now: super::Moved::Network,
                    again: Ok(_)
                })
            ),
            "{patch:?}: {answered:?}"
        );
        assert!(
            !is_on(&rig.ops.state.lock().unwrap().network),
            "{patch:?}: nothing written"
        );

        let requested = rig
            .approvals
            .request(Change::SetNetwork(patch.clone()), agent("a1"))
            .unwrap();
        assert_eq!(
            rig.approvals.answer(&requested.id, Decision::Approve, None),
            Ok(Answered::Applied(Applied::Done)),
            "{patch:?}"
        );
        assert!(is_on(&rig.ops.state.lock().unwrap().network), "{patch:?}");
    }
}

/// ADR-0394 d6: the turn-on question names what Local network will announce — the computer name here, the requested name when the
///   request sets one — and a rename before the approval refuses the turn-on.
#[test]
fn the_turn_on_question_names_what_same_network_announces_and_a_rename_since_refuses_it() {
    let rig = rig();
    rig.ops.with(|state| {
        state.computer_name = Some("TEST-PC".to_string());
        state.network.lan = true;
    });
    let enable = NetworkPatch {
        enabled: Some(true),
        ..NetworkPatch::default()
    };
    let requested = rig
        .approvals
        .request(Change::SetNetwork(enable.clone()), agent("a1"))
        .unwrap();
    let body = rig.approvals.pending()[0].text.body.clone();
    assert!(
        body.contains("Local network: on — announced as \"TEST-PC\""),
        "{body}"
    );
    let named = NetworkPatch {
        lan_name: Some(Some("office".to_string())),
        ..enable.clone()
    };
    rig.approvals
        .request(Change::SetNetwork(named), agent("a2"))
        .unwrap();
    let body = rig.approvals.pending()[1].text.body.clone();
    assert!(
        body.contains("Local network: on — announced as \"office\""),
        "{body}"
    );

    rig.ops
        .with(|state| state.network.lan_name = Some("renamed".to_string()));
    let answered = rig.approvals.answer(&requested.id, Decision::Approve, None);
    assert!(
        matches!(
            answered,
            Ok(Answered::Reasked {
                now: Moved::Network,
                again: Ok(_)
            })
        ),
        "{answered:?}"
    );
    assert!(
        !rig.ops.state.lock().unwrap().network.enabled,
        "nothing written"
    );
}
// hangul-ok-end

/// The announced name compared when an enable is approved is the effective one: with no computer name it is `PC-` + the ID end, so a
///   new key between the question and the approval refuses it.
#[test]
fn a_new_key_between_ask_and_approve_refuses_an_enable_whose_announced_name_moved() {
    let rig = rig();
    rig.ops.with(|s| {
        s.computer_name = None;
        s.network.lan = true;
    });
    let enable = Change::SetNetwork(NetworkPatch {
        enabled: Some(true),
        ..NetworkPatch::default()
    });
    let requested = rig.approvals.request(enable, agent("a1")).unwrap();
    rig.ops.with(|s| s.id = Some(pc(0xBB)));
    let answered = rig
        .approvals
        .answer(&requested.id, Decision::Approve, None)
        .unwrap();
    assert!(
        matches!(
            answered,
            Answered::Reasked {
                now: Moved::Network,
                again: Ok(_)
            }
        ),
        "{answered:?}"
    );
    assert!(
        !rig.ops.state.lock().unwrap().network.enabled,
        "nothing written"
    );
}

/// ADR-0506 decision 2 · ADR-0507: a PC that tried to connect raises no question — its knock is a row only, never a request or a dialog.
#[test]
fn a_knock_raises_no_question() {
    let rig = rig();
    rig.ops
        .with(|state| crate::link::peer::testing::knock(state, pc(0x33)));
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.approvals.pending().is_empty());
    no_dialog(&rig.shown);
}

// hangul-ok-begin — the Korean particles after a name (ADR-0509)
/// ADR-0509: at each place a name is followed by a Korean particle, the particle follows the name's last character — a final consonant,
///   none, a ㄹ final (으로/로) — and a name ending in a Latin letter, or no name, takes the pair form; a quoted name is read inside its
///   quotes.
#[test]
fn a_korean_particle_after_a_name_follows_its_last_character() {
    let peer = |name: &str| TrustedPeer {
        id: pc(0x11),
        name: name.to_string(),
        address: None,
        permission: Permission::Mail,
    };
    let ko = |asked: &text::Asked<'_>| {
        text::change_question(asked, "a1", Some("lead"), None, "r1")
            .question()
            .ko
            .body
    };
    for (name, topic) in [
        ("본점", "은"),
        ("회사", "는"),
        ("서울", "은"),
        ("office", "은(는)"),
    ] {
        let p = peer(name);
        let text = ko(&text::Asked::Add {
            peer: &p,
            knocked: false,
            name_was: Some(pc(0x22)),
        });
        assert!(
            text.contains(&format!("이름 \"{name}\"{topic} 다른 PC")),
            "{text}"
        );
    }
    let lan_on = NetworkSettings {
        lan: true,
        ..NetworkSettings::default()
    };
    for (name, direction) in [
        ("본점", "으로"),
        ("회사", "로"),
        ("서울", "로"),
        ("office", "(으)로"),
    ] {
        let announced = ko(&text::Asked::Enable {
            from: &lan_on,
            lan_name: Some(name),
        });
        assert!(
            announced.contains(&format!("\"{name}\"{direction} 알림")),
            "{announced}"
        );
        let renamed = ko(&text::Asked::Rename {
            id: pc(0x11),
            from_name: Some(name),
            to_name: Some("new"),
            from_address: None,
            to_address: None,
        });
        assert!(
            renamed.contains(&format!(
                "에이전트@{name}{direction}는 더 이상 메일을 보낼 수 없습니다."
            )),
            "{renamed}"
        );
    }
}
// hangul-ok-end

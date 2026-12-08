//! Pending requests and the questions the peer state raises — over fake trust operations, a fake dialog and a manual clock.

use std::sync::mpsc::Receiver;

use engram_dashboard_platform::approval::ApprovalAnswer;
use engram_dashboard_transport::testing::ManualClock;

use super::*;
use crate::ask_user::fakes::{
    eventually, next_dialog, no_dialog, FakeApp, FakeDialogs, FakeLanguage, Shown, PATIENCE,
};
use crate::ask_user::{NoAppRoute, DIALOG_RATE};
use crate::link::peer::testing::{pc, source, FakeOps};
use crate::link::peer::trusted::{Helper, Permission};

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
        "Allow agent \u{201C}lead\u{201D} to add PC \u{201C}office\u{201D}?"
    );
    assert!(
        shown
            .body
            .starts_with("An agent (id 01234567…) asks. Its name: \"lead\""),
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
        shown.body.contains(&format!("Request {}", requested.id)),
        "{}",
        shown.body
    );
    assert_eq!(shown.labels[2], "Deny && don't ask again");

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
        .answer(&requested.id, Decision::Approve)
        .unwrap();
    assert_eq!(answered, Answered::Applied(Applied::Done));
    assert_eq!(rig.ops.calls(), ["add office"]);
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::Approve),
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
        rig.approvals.answer(&requested.id, Decision::Approve),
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
            existing: true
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
        skipped_to.body.contains(&format!("Request {}", other.id)),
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
        shown.body.contains(&format!("Request {}", again.id)),
        "{}",
        shown.body
    );
    assert!(rig.ops.calls().is_empty(), "a deny applies nothing");
}

/// "Deny & don't ask again" refuses that agent's gated calls for the rest of the run and drops its other requests.
#[test]
fn deny_and_stop_refuses_that_agent_for_the_run() {
    let rig = rig();
    let first = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    rig.approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let other = rig.approvals.request(add(2, "pc2"), agent("a2")).unwrap();

    rig.approvals
        .answer(&first.id, Decision::DenyAndStop)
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
        rig.approvals.answer(&requested.id, Decision::Approve),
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

/// ADR-0468 d3 (AC14): on the app route the per-kind rate paces the popup as it paces the dialog — a second request of one kind
///   within a minute is listed but is not the popup; when the minute is up it becomes the popup and the change signal rings, so the
///   app hears of it without any request or answer.
#[test]
fn a_second_request_of_one_kind_within_a_minute_is_listed_but_not_popped() {
    let app = Arc::new(FakeApp::default());
    app.set_present(true);
    let rig = rig_with_app(app);
    let first = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    eventually("the first is the popup", || {
        popup_of(&rig) == Some(first.id.clone())
    });
    let second = rig.approvals.request(add(2, "pc2"), agent("a1")).unwrap();
    rig.approvals.answer(&first.id, Decision::Deny).unwrap();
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
    rig.clock.advance(DIALOG_RATE);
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

    let shown = next_dialog(&rig.shown);
    assert_eq!(shown.heading, "The trusted list was changed outside Engram");
    assert!(shown.body.contains(&pc(0x22).grouped()), "{}", shown.body);
    assert!(shown.body.contains("PC name: \"laptop\""), "{}", shown.body);
    assert!(
        shown
            .body
            .contains("Relay server: off (kept: n0's public servers (default))"),
        "{}",
        shown.body
    );
    shown.answer(ApprovalAnswer::Approve);
    eventually("the list was accepted", || {
        rig.ops.calls() == ["acceptList"]
    });

    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.approvals.pending().is_empty(), "ready — nothing to ask");
}

#[test]
fn a_question_the_state_no_longer_needs_is_withdrawn() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = PeerStatus::ListCorrupt("bad".to_string()));
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert_eq!(
        next_dialog(&rig.shown).heading,
        "The trusted list file is damaged"
    );
    rig.ops.with(|state| state.status = PeerStatus::Ready);
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.approvals.pending().is_empty());
    eventually("its dialog was dismissed", || rig.dialogs.dismissed() == 1);
}

/// ADR-0467 d5: "Not now" holds a system question back for 10 min; "not this run" until the daemon restarts.
#[test]
fn not_now_holds_a_system_question_back_until_its_hold_ends_unless_stopped() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.approvals.sync_state(&rig.ops.snapshot());
    next_dialog(&rig.shown).answer(ApprovalAnswer::Deny);
    eventually("the deny was taken", || rig.approvals.pending().is_empty());
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.approvals.pending().is_empty(), "held back");

    rig.clock.advance(Duration::from_secs(10 * 60 - 1));
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(
        rig.approvals.pending().is_empty(),
        "still held a second before the hold ends"
    );
    rig.clock.advance(Duration::from_secs(1));
    rig.approvals.sync_state(&rig.ops.snapshot());
    let again = rig.approvals.pending();
    assert_eq!(again.len(), 1, "asked again when the hold ends");
    assert!(rig.ops.calls().is_empty(), "a deny leaves the feature off");

    rig.approvals
        .answer(&again[0].id, Decision::DenyAndStop)
        .unwrap();
    rig.clock.advance(REQUEST_TTL);
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(rig.approvals.pending().is_empty(), "not again this run");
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
    assert_eq!(shown.labels[0], "Adopt");
    drop(shown);
    assert_eq!(
        rig.approvals.answer(&pending[0].id, Decision::Approve),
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
        approvals.answer(&requested.id, Decision::Approve),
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
    let first_line = shown.body.lines().next().unwrap().to_string();
    assert_eq!(
        first_line,
        "An agent (id 9d8e7f6a…) asks. Its name: \"lead\\\" (id 01234567…)\u{FFFD}\""
    );
}

// hangul-ok-begin — the approved Korean copy (ADR-0467 decision 3)

/// ADR-0467 d3 · d4: every agent-request kind reads as one "Allow agent … to …?" sentence in English and Korean, under the
///   approval-needed title, with the three choices and the line saying "don't ask again" lasts until the daemon restarts.
#[test]
fn every_agent_request_reads_as_one_allow_sentence_with_three_choices_in_both_languages() {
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
            "Allow agent \u{201C}lead\u{201D} to add PC \u{201C}office\u{201D}?",
            "에이전트 「lead」에서 PC 「office」를 추가하도록 허용하시겠습니까?",
        ),
        (
            text::Asked::SetNetwork {
                from: &from,
                patch: &patch,
                lan_name: None,
            },
            "Allow agent \u{201C}lead\u{201D} to change the network settings?",
            "에이전트 「lead」에서 네트워크 설정을 변경하도록 허용하시겠습니까?",
        ),
        (
            text::Asked::Enable {
                from: &from,
                lan_name: None,
            },
            "Allow agent \u{201C}lead\u{201D} to turn on connecting with other PCs?",
            "에이전트 「lead」에서 다른 PC와 연결을 켜도록 허용하시겠습니까?",
        ),
        (
            text::Asked::RegenerateKey {
                instead_of_adopting: false,
            },
            "Allow agent \u{201C}lead\u{201D} to make a new ID key?",
            "에이전트 「lead」에서 새 ID 키를 만들도록 허용하시겠습니까?",
        ),
        (
            text::Asked::RegenerateKey {
                instead_of_adopting: true,
            },
            "Allow agent \u{201C}lead\u{201D} to make a new ID key instead of adopting the saved identity?",
            "에이전트 「lead」에서 저장된 신원을 넘겨받는 대신 새 ID 키를 만들도록 허용하시겠습니까?",
        ),
        (
            text::Asked::Rename {
                id: pc(0x11),
                from_name: Some("office"),
                to_name: Some("home"),
                from_address: None,
                to_address: None,
            },
            "Allow agent \u{201C}lead\u{201D} to rename PC \u{201C}office\u{201D}?",
            "에이전트 「lead」에서 PC 「office」의 이름을 바꾸도록 허용하시겠습니까?",
        ),
    ];
    for (asked, en, ko) in &cases {
        let q = text::change_question(asked, "a1", Some("lead"), None, "r1");
        assert_eq!((q.en.heading.as_str(), q.ko.heading.as_str()), (*en, *ko));
        assert_eq!(
            (q.en.title.as_str(), q.ko.title.as_str()),
            ("Engram — approval needed", "Engram — 승인 필요")
        );
        assert_eq!(
            [&q.en.approve, &q.en.deny, &q.en.deny_and_stop],
            ["Allow", "Deny", "Deny && don't ask again"],
            "`&&` is a literal `&` in a dialog button"
        );
        assert_eq!(
            [&q.ko.approve, &q.ko.deny, &q.ko.deny_and_stop],
            ["허용", "거부", "거부 및 다시 묻지 않음"]
        );
        assert!(
            q.en.body.contains(
                "\u{201C}Deny & don't ask again\u{201D} lasts until the daemon restarts."
            ),
            "{}",
            q.en.body
        );
        assert!(
            q.ko.body
                .contains("「거부 및 다시 묻지 않음」은 데몬을 다시 시작할 때까지 유지됩니다."),
            "{}",
            q.ko.body
        );
    }
}

/// A renamed PC not on the list has no name to show — the heading names it by its grouped ID.
#[test]
fn a_rename_heading_without_a_known_name_names_the_pc_by_its_id() {
    let asked = text::Asked::Rename {
        id: pc(0x11),
        from_name: None,
        to_name: Some("home"),
        from_address: None,
        to_address: None,
    };
    let q = text::change_question(&asked, "a1", Some("lead"), None, "r1");
    assert_eq!(
        q.en.heading,
        format!(
            "Allow agent \u{201C}lead\u{201D} to rename PC {}?",
            pc(0x11).grouped()
        )
    );
    assert_eq!(
        q.ko.heading,
        format!(
            "에이전트 「lead」에서 PC {}의 이름을 바꾸도록 허용하시겠습니까?",
            pc(0x11).grouped()
        )
    );
}

/// ADR-0394 d6: an agent name cannot close the heading's marks and write the rest of the sentence; with no name the heading names the
///   agent by its system-written id prefix.
#[test]
fn a_forged_agent_name_cannot_close_the_headings_marks() {
    let regenerate = text::Asked::RegenerateKey {
        instead_of_adopting: false,
    };
    let forged = "x\u{201D} to add PC \u{201C}y\u{300D}에서 PC 「z";
    let q = text::change_question(&regenerate, "a1", Some(forged), None, "r1");
    assert_eq!(
        q.en.heading,
        "Allow agent \u{201C}x\\\" to add PC \\\"y\\\"에서 PC \\\"z\u{201D} to make a new ID key?"
    );
    assert_eq!(
        q.ko.heading,
        "에이전트 「x\\\" to add PC \\\"y\\\"에서 PC \\\"z」에서 새 ID 키를 만들도록 허용하시겠습니까?"
    );

    let nameless = text::change_question(&regenerate, "0123456789abcdef", None, None, "r1");
    assert_eq!(
        nameless.en.heading,
        "Allow agent 01234567… to make a new ID key?"
    );
    assert_eq!(
        nameless.ko.heading,
        "에이전트 01234567…에서 새 ID 키를 만들도록 허용하시겠습니까?"
    );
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

/// A rename shows the current name → the new one, and which `name@pc` addresses stop working.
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
        shown.body.contains("PC name: \"home\" → \"office\""),
        "{}",
        shown.body
    );
    assert!(
        shown.body.contains("name@home stop resolving"),
        "{}",
        shown.body
    );
    assert!(shown.body.contains(&pc(0x22).grouped()), "{}", shown.body);
}

/// The add question marks a PC that knocked uninvited, and a name another ID held earlier this run.
#[test]
fn the_add_question_marks_a_knocker_and_a_reused_name() {
    let rig = rig();
    listed(&rig, 0x22, "office");
    rig.approvals.sync_state(&rig.ops.snapshot());
    rig.ops.with(|state| {
        state.peers.clear();
        state
            .knocks
            .push(crate::link::peer::testing::knock(pc(0x33)));
    });
    rig.approvals
        .request(add(0x33, "Office"), agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown
            .body
            .contains("that PC tried to link to this one while it was not on the trusted list"),
        "{}",
        shown.body
    );
    assert!(
        shown.body.contains(&format!(
            "belonged to another PC (ID {})",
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
        shown.body.contains("Same network: off → on"),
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
        .answer(&requested.id, Decision::Approve)
        .unwrap();
    let network = rig.ops.state.lock().unwrap().network.clone();
    assert!(network.lan);
    assert_eq!(network.relay, relay, "the later relay change stays");
}

/// The accept-list question lists a bounded number of PCs and counts the rest.
#[test]
fn the_accept_question_lists_a_bounded_number_of_pcs() {
    let rig = rig();
    for byte in 1..=(text::LISTED_PCS as u8 + 3) {
        listed(&rig, byte, &format!("pc{byte}"));
    }
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.approvals.sync_state(&rig.ops.snapshot());
    let shown = next_dialog(&rig.shown);
    assert!(
        shown
            .body
            .starts_with(&format!("Trusted PCs: {}", text::LISTED_PCS + 3)),
        "{}",
        shown.body
    );
    assert_eq!(shown.body.matches("PC name:").count(), text::LISTED_PCS);
    assert!(
        shown.body.contains("3 more — review them in the app"),
        "{}",
        shown.body
    );
    assert_eq!(
        shown.labels[1], "Not now",
        "the default is still not to accept"
    );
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
    assert_eq!(shown.labels[2], "Start fresh");
    shown.answer(ApprovalAnswer::DenyAndStop);
    eventually("started fresh", || rig.ops.calls() == ["startFresh"]);
}

#[test]
fn start_fresh_answers_only_the_adopt_request() {
    let rig = rig();
    let requested = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::StartFresh),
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
        rig.approvals.answer(&adopt.id, Decision::StartFresh),
        Ok(Answered::Applied(Applied::Fresh(pc(0xDD))))
    );
}

/// While the adopt question is open, an agent's regenerate request says it abandons the saved identity.
#[test]
fn a_regenerate_request_during_adopt_says_it_abandons_the_saved_identity() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    rig.approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.heading.contains("instead of adopting"),
        "{}",
        shown.heading
    );
    assert!(
        shown.body.contains("abandons the identity"),
        "{}",
        shown.body
    );
}

/// ADR-0372: every question is written in Korean too, and the Korean text is not the English one.
#[test]
fn every_question_has_a_korean_text() {
    let q = text::change_question(
        &text::Asked::RegenerateKey {
            instead_of_adopting: false,
        },
        "a1",
        Some("lead"),
        None,
        "r1",
    );
    for (en, ko) in [
        (&q.en.title, &q.ko.title),
        (&q.en.heading, &q.ko.heading),
        (&q.en.body, &q.ko.body),
        (&q.en.approve, &q.ko.approve),
        (&q.en.deny, &q.ko.deny),
        (&q.en.deny_and_stop, &q.ko.deny_and_stop),
    ] {
        assert!(!ko.is_empty() && ko != en, "{en:?} / {ko:?}");
    }
    let accept = text::accept_list_question(false, &[], None, "r2");
    assert_ne!(accept.en.heading, accept.ko.heading);
    let adopt = text::adopt_question("m", 0, "r3");
    assert_ne!(adopt.en.deny_and_stop, adopt.ko.deny_and_stop);
    assert!(
        q.en.body.ends_with("Request r1."),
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
        shown.body.contains("Same network: off → off"),
        "{}",
        shown.body
    );
    assert!(
        !shown.body.contains("Listen port"),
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
        rig.approvals.answer(&requested.id, Decision::Approve),
        Ok(Answered::Applied(Applied::NetworkMoved(vec!["relay"])))
    );
    assert_eq!(rig.ops.state.lock().unwrap().network.relay, Helper::Default);
}

/// C3: `stop` waits for an answer being applied, and nothing is answered or applied after it began.
#[test]
fn stop_waits_for_an_answer_being_applied_and_nothing_applies_after_it() {
    let rig = rig();
    let (release, hold) = std::sync::mpsc::channel();
    *rig.ops.hold_add.lock().unwrap() = Some(hold);
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let other = rig.approvals.request(add(2, "pc2"), agent("a2")).unwrap();
    next_dialog(&rig.shown).answer(ApprovalAnswer::Approve);
    eventually("the approval is being applied", || {
        rig.ops
            .add_entered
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

    *rig.ops.hold_add.lock().unwrap() = None;
    assert_eq!(
        rig.approvals.answer(&other.id, Decision::Approve),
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

/// D1: "not this run" on the adopt question holds the question as a whole back — no other machine id is asked instead.
#[test]
fn declining_the_adopt_question_holds_it_for_the_run() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m-a".to_string(), "m-b".to_string()],
        }
    });
    rig.approvals.sync_state(&rig.ops.snapshot());
    let shown = next_dialog(&rig.shown);
    assert_eq!(shown.labels[1], "Not this run");
    shown.answer(ApprovalAnswer::Deny);
    eventually("the deny was taken", || rig.approvals.pending().is_empty());
    rig.clock.advance(REQUEST_TTL);
    rig.approvals.sync_state(&rig.ops.snapshot());
    assert!(
        rig.approvals.pending().is_empty(),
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
    *rig.ops.hold_add.lock().unwrap() = Some(hold);
    rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let other = rig.approvals.request(add(2, "pc2"), agent("a2")).unwrap();
    next_dialog(&rig.shown).answer(ApprovalAnswer::Approve);
    eventually("the approval is being applied", || {
        rig.ops
            .add_entered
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
        rig.approvals.answer(&other.id, Decision::Approve),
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
        rig.approvals.answer(&requested.id, Decision::Approve),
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
    *rig.ops.hold_add.lock().unwrap() = Some(hold);
    let request = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let approvals = rig.approvals.clone();
    let answering = std::thread::spawn(move || approvals.answer(&request.id, Decision::Approve));
    eventually("the approval is being applied", || {
        rig.ops
            .add_entered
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
        let asked = &inner.pending[0].text;
        (asked.en.clone(), asked.ko.clone())
    };
    assert_ne!(en, ko);
    assert_eq!(approvals.pending()[0].text, en);
    language.set(crate::ask_user::Lang::Ko);
    assert_eq!(approvals.pending()[0].text, ko);
    approvals.stop();
}

// ── the network fields of S37's PC connection settings (ADR-0463 · ADR-0394 decision 6) ──

// hangul-ok-begin — the Korean copy of the network question lines (daemon en/ko table, ADR-0406)

/// The question for `patch` over `from`, in English and Korean — Same network announcing "DESKTOP-1".
fn network_question(from: &NetworkSettings, patch: &NetworkPatch) -> (String, String) {
    let asked = text::Asked::SetNetwork {
        from,
        patch,
        lan_name: Some("DESKTOP-1"),
    };
    let q = text::change_question(&asked, "a1", Some("lead"), None, "r1");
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
        "다른 PC와 연결: 끔 → 끔",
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
        "Same network: off → on — announced as \"DESKTOP-1\"",
        "같은 네트워크: 끔 → 켬 — \"DESKTOP-1\"(으)로 알림",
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
        "릴레이 서버: 끔 → 켬 — n0 공용 서버(기본값)",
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
        "릴레이 서버 주소: n0 공용 서버(기본값) → https://relay.example.net",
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
        &format!("외부 직접 연결: 끔 → 켬 — 포트 {}", fixed_port()),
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
        "Listen port: default → 5000",
        "수신 포트: 기본값 → 5000",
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
        "주소 조회 서버: 끔 → 켬 — n0 공용 서버(기본값)",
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
        "주소 조회 서버 주소: n0 공용 서버(기본값) → https://dns.example.net \"/pkarr\"",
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
        "This PC's name on the same network: the computer name (default) → \"office\"",
        "같은 네트워크에 알리는 이 PC 이름: 컴퓨터 이름(기본값) → \"office\"",
    );
}

/// An agent's `--enabled true` alone is the turn-on request: its own kind, and its body lists every method that starts — lookup
///   with its server included — or says that none would.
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
    let q = text::change_question(
        &text::Asked::Enable {
            from: &from,
            lan_name: Some("DESKTOP-1"),
        },
        "a1",
        None,
        None,
        "r1",
    );
    assert_eq!(q.kind, "enable");
    for line in [
        "Same network — announced as \"DESKTOP-1\"",
        "Relay server — https://relay.example.net",
        "External direct connection — port 5000",
        "Address lookup server — n0's public servers (default)",
    ] {
        assert!(
            q.en.body.contains(line),
            "{line:?} missing from:\n{}",
            q.en.body
        );
    }
    for line in [
        "주소 조회 서버 — n0 공용 서버(기본값)",
        "같은 네트워크 — \"DESKTOP-1\"(으)로 알림",
    ] {
        assert!(
            q.ko.body.contains(line),
            "{line:?} missing from:\n{}",
            q.ko.body
        );
    }
    // No name, no computer name and no ID yet: the name comes from the ID approving creates.
    let unnamed = text::change_question(
        &text::Asked::Enable {
            from: &from,
            lan_name: None,
        },
        "a1",
        None,
        None,
        "r1",
    );
    assert!(
        unnamed
            .en
            .body
            .contains("Same network — announced as \"PC-\" and the end of the ID this PC gets"),
        "{}",
        unnamed.en.body
    );
    let none = text::change_question(
        &text::Asked::Enable {
            from: &NetworkSettings::default(),
            lan_name: None,
        },
        "a1",
        None,
        None,
        "r1",
    );
    assert!(
        none.en.body.contains("No connection method is on"),
        "{}",
        none.en.body
    );
    // Naming anything besides `enabled: true` is an ordinary network change.
    let more = NetworkPatch {
        lan: Some(true),
        ..patch
    };
    assert_eq!(Change::SetNetwork(more).kind(), Kind::SetNetwork);
}

/// The accept-list question shows the switch and each method with its value; a value kept while its method is off reads as kept, and
///   "turns peer links on" is said only when the switch is on.
#[test]
fn the_accept_question_shows_the_method_flags_and_says_links_turn_on_only_when_the_switch_is_on() {
    let off = NetworkSettings {
        relay: Helper::Url("https://relay.example.net".to_string()),
        ..NetworkSettings::default()
    };
    let q = text::accept_list_question(false, &[], Some(&off), "r1");
    let direct = format!(
        "External direct connection: off (kept: port {})",
        fixed_port()
    );
    for line in [
        "Connect with other PCs: off",
        "Same network: off",
        "Relay server: off (kept: https://relay.example.net)",
        direct.as_str(),
        "Address lookup server: off (kept: n0's public servers (default))",
        "This PC's name on the same network: the computer name (default)",
    ] {
        assert!(
            q.en.body.contains(line),
            "{line:?} missing from:\n{}",
            q.en.body
        );
    }
    assert!(!q.en.body.contains("turns peer links on"), "{}", q.en.body);
    assert!(q.en.body.contains("stay off until"), "{}", q.en.body);
    assert!(
        q.ko.body
            .contains("릴레이 서버: 끔 (보관된 값: https://relay.example.net)"),
        "{}",
        q.ko.body
    );

    // The switch on with every method off turns nothing on either.
    let switch_only = NetworkSettings {
        enabled: true,
        ..off.clone()
    };
    let q = text::accept_list_question(false, &[], Some(&switch_only), "r1");
    assert!(!q.en.body.contains("turns peer links on"), "{}", q.en.body);

    let on = NetworkSettings {
        enabled: true,
        lookup_on: true,
        ..off
    };
    let q = text::accept_list_question(false, &[], Some(&on), "r1");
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
        q.en.body.contains("Accepting turns peer links on"),
        "{}",
        q.en.body
    );
    let damaged = text::accept_list_question(true, &[], Some(&on), "r1");
    assert!(
        !damaged.en.body.contains("turns peer links on"),
        "{}",
        damaged.en.body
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
        "Connection methods that start:",
        "Relay server — https://relay.example.net",
        "Address lookup server — n0's public servers (default)",
    ] {
        assert!(en.contains(line), "{line:?} missing from:\n{en}");
    }
    assert!(ko.contains("주소 조회 서버 — n0 공용 서버(기본값)"), "{ko}");
    // Not a turn-on: no starting list.
    let (en, _) = network_question(
        &from,
        &NetworkPatch {
            lan: Some(true),
            ..NetworkPatch::default()
        },
    );
    assert!(!en.contains("Connection methods that start"), "{en}");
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
        let answered = rig.approvals.answer(&requested.id, Decision::Approve);
        assert!(
            matches!(answered, Ok(Answered::Failed(PeerError::Conflict(_)))),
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
            rig.approvals.answer(&requested.id, Decision::Approve),
            Ok(Answered::Applied(Applied::Done)),
            "{patch:?}"
        );
        assert!(rig.ops.state.lock().unwrap().network.enabled);
    }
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
        let answered = rig.approvals.answer(&requested.id, Decision::Approve);
        assert!(
            matches!(answered, Ok(Answered::Failed(PeerError::Conflict(_)))),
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
        let answered = rig.approvals.answer(&requested.id, Decision::Approve);
        assert!(
            matches!(answered, Ok(Answered::Failed(PeerError::Conflict(_)))),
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
            rig.approvals.answer(&requested.id, Decision::Approve),
            Ok(Answered::Applied(Applied::Done)),
            "{patch:?}"
        );
        assert!(is_on(&rig.ops.state.lock().unwrap().network), "{patch:?}");
    }
}

/// ADR-0394 d6: the turn-on question names what Same network will announce — the computer name here, the requested name when the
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
        body.contains("Same network — announced as \"TEST-PC\""),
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
        body.contains("Same network — announced as \"office\""),
        "{body}"
    );

    rig.ops
        .with(|state| state.network.lan_name = Some("renamed".to_string()));
    let answered = rig.approvals.answer(&requested.id, Decision::Approve);
    assert!(
        matches!(answered, Ok(Answered::Failed(PeerError::Conflict(_)))),
        "{answered:?}"
    );
    assert!(
        !rig.ops.state.lock().unwrap().network.enabled,
        "nothing written"
    );
}
// hangul-ok-end

// ── incoming cards (ADR-0466 d6) ──

use crate::link::peer::accept::{AcceptWindow, ACCEPT_WINDOW, WINDOW_CLOSED};
use crate::link::peer::nearby::NearbyPc;
use crate::link::peer::runtime::EndpointView;
use crate::link::peer::testing::knock_at;

/// Opens the accept-new window on the fake (its endpoint up) at the fake's time; returns its generation.
fn open_window(rig: &Rig) -> u64 {
    rig.ops
        .with(|s| s.endpoint = EndpointView::Up { addrs: Vec::new() });
    rig.ops.accept_new(true).unwrap().unwrap().generation
}

fn close_window(rig: &Rig) {
    rig.ops.accept.with(AcceptWindow::close);
}

/// The fake's time moved on by `secs`.
fn later(rig: &Rig, secs: u64) -> Instant {
    let mut at = Instant::now();
    rig.ops.with(|s| {
        s.now += Duration::from_secs(secs);
        at = s.now;
    });
    at
}

/// PC `byte` knocked first at `first` and last at `last`.
fn knocked(rig: &Rig, byte: u8, first: Instant, last: Instant) {
    rig.ops.with(|s| {
        s.knocks.retain(|k| k.id != pc(byte));
        s.knocks.push(knock_at(pc(byte), first, last));
    });
}

fn sync(rig: &Rig) {
    rig.approvals.sync_state(&rig.ops.snapshot());
}

/// The incoming cards waiting: (PC, the name shown, the window's generation, request id), oldest first.
fn cards(rig: &Rig) -> Vec<(PeerId, String, u64, String)> {
    lock(&rig.approvals.inner)
        .pending
        .iter()
        .filter_map(|r| match &r.asked {
            Asked::Incoming {
                generation,
                id,
                name,
            } => Some((*id, name.clone(), *generation, r.id.clone())),
            _ => None,
        })
        .collect()
}

fn card_pcs(rig: &Rig) -> Vec<PeerId> {
    cards(rig).into_iter().map(|(id, ..)| id).collect()
}

fn request_of(rig: &Rig, byte: u8) -> String {
    cards(rig)
        .into_iter()
        .find(|(id, ..)| *id == pc(byte))
        .map(|(.., request)| request)
        .expect("a card for that PC")
}

/// Only a knock at or after the window opened makes a card, at most `MAX_INCOMING` of them, the oldest knocks first; the cards are
///   listed as `incoming` and never shown in the OS dialog (app only).
#[test]
fn cards_come_only_from_knocks_inside_an_open_window_at_most_three_oldest_first() {
    let rig = rig();
    let before = rig.ops.state.lock().unwrap().now;
    knocked(&rig, 1, before, before);
    sync(&rig);
    assert!(cards(&rig).is_empty(), "the window is closed");

    later(&rig, 1);
    open_window(&rig);
    sync(&rig);
    assert!(cards(&rig).is_empty(), "PC 1 last knocked before it opened");

    let t = later(&rig, 1);
    // First heard: PC 5 earliest, then 3, 4, 2 — the order cards are admitted in.
    knocked(
        &rig,
        2,
        t + Duration::from_secs(4),
        t + Duration::from_secs(9),
    );
    knocked(
        &rig,
        3,
        t + Duration::from_secs(2),
        t + Duration::from_secs(9),
    );
    knocked(
        &rig,
        4,
        t + Duration::from_secs(3),
        t + Duration::from_secs(9),
    );
    knocked(&rig, 5, before, t + Duration::from_secs(9));
    sync(&rig);
    assert_eq!(card_pcs(&rig), [pc(5), pc(3), pc(4)]);
    let rows = rig.approvals.pending();
    assert!(rows
        .iter()
        .all(|r| r.kind == Kind::Incoming && r.agent.is_none()));
    assert!(
        rows.iter().all(|r| r.expires_in.is_none()),
        "the window bounds them"
    );
    no_dialog(&rig.shown);
}

/// ★Admission is stable★: an admitted card stays while later (even older) knocks wait and while its own knock leaves the 32-row list.
#[test]
fn an_admitted_card_survives_other_knocks_at_the_cap_and_its_knock_leaving_the_list() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    for byte in 1..=3 {
        knocked(&rig, byte, t, t);
    }
    sync(&rig);
    assert_eq!(card_pcs(&rig), [pc(1), pc(2), pc(3)]);

    let earlier = t - Duration::from_secs(60);
    rig.ops.with(|s| s.knocks.clear());
    knocked(&rig, 8, earlier, t + Duration::from_secs(1));
    knocked(&rig, 9, earlier, t + Duration::from_secs(1));
    sync(&rig);
    assert_eq!(
        card_pcs(&rig),
        [pc(1), pc(2), pc(3)],
        "no card was replaced"
    );
}

/// A rotating-key flood stays at the cap.
#[test]
fn a_rotating_key_flood_stays_at_the_cap() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    for byte in 1..=30 {
        knocked(&rig, byte, t, t);
        sync(&rig);
    }
    assert_eq!(cards(&rig).len(), MAX_INCOMING);
    assert_eq!(rig.approvals.pending().len(), MAX_INCOMING);
}

/// Every card is withdrawn when its window closes (whatever closed it — the state shows no window, or another opening), and a new
///   opening asks again with its own generation.
#[test]
fn every_card_is_withdrawn_when_its_window_closes_and_a_new_opening_asks_again() {
    let rig = rig();
    let first = open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    sync(&rig);
    let old_request = request_of(&rig, 1);

    close_window(&rig);
    sync(&rig);
    assert!(cards(&rig).is_empty(), "closed: withdrawn");

    // Closed and opened again between two reads: the card of the earlier opening goes, the new opening asks for itself.
    open_window(&rig);
    sync(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    sync(&rig);
    let (_, _, generation, _) = cards(&rig)[0].clone();
    close_window(&rig);
    let third = open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    sync(&rig);
    let now = cards(&rig);
    assert_eq!(now.len(), 1);
    assert_eq!(now[0].2, third);
    assert!(first < generation && generation < third);
    assert_ne!(now[0].3, old_request);
}

/// The name is frozen when the card is admitted — the nearby name, else the ID end — and approving adds the PC under it.
#[test]
fn approving_a_card_adds_the_pc_under_the_name_it_showed() {
    let rig = rig();
    rig.ops.with(|s| {
        s.nearby = vec![NearbyPc {
            id: pc(1),
            name: Some("laptop".to_string()),
            addrs: Vec::new(),
            last_seen: SystemTime::now(),
        }]
    });
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    knocked(&rig, 2, t, t);
    sync(&rig);
    let names: Vec<String> = cards(&rig).into_iter().map(|(_, name, ..)| name).collect();
    assert_eq!(names, ["laptop".to_string(), pc(2).end()]);
    let card = rig
        .approvals
        .pending()
        .into_iter()
        .find(|r| r.id == request_of(&rig, 1))
        .unwrap();
    assert_eq!(
        card.text.heading,
        "\u{201C}laptop\u{201D} asked to connect. Add this PC?"
    );
    assert!(
        card.text.body.contains(&pc(1).grouped()),
        "{}",
        card.text.body
    );

    // The name nearby changes after admission — the card keeps the one it showed.
    rig.ops
        .with(|s| s.nearby[0].name = Some("other".to_string()));
    sync(&rig);
    let answered = rig
        .approvals
        .answer(&request_of(&rig, 1), Decision::Approve)
        .unwrap();
    assert_eq!(answered, Answered::Applied(Applied::Done));
    assert_eq!(rig.ops.calls(), ["acceptNew true", "acceptIncoming laptop"]);
}

/// A card's name that is taken by a listed PC (any case) or breaks the name rule falls back to the ID end, then `-2` — the card shows
///   the name its add stores.
#[test]
fn a_clashing_or_invalid_card_name_falls_back_to_the_id_end() {
    let rig = rig();
    let end = pc(1).end();
    rig.ops.with(|s| {
        s.peers = vec![
            TrustedPeer {
                id: pc(7),
                name: "LAPTOP".to_string(),
                address: None,
                permission: Permission::Mail,
            },
            TrustedPeer {
                id: pc(8),
                name: end.clone(),
                address: None,
                permission: Permission::Mail,
            },
        ];
        s.nearby = vec![
            NearbyPc {
                id: pc(1),
                name: Some("laptop".to_string()),
                addrs: Vec::new(),
                last_seen: SystemTime::now(),
            },
            NearbyPc {
                id: pc(2),
                name: Some("my pc".to_string()),
                addrs: Vec::new(),
                last_seen: SystemTime::now(),
            },
        ];
    });
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    knocked(&rig, 2, t, t);
    sync(&rig);
    let shown: Vec<String> = cards(&rig).into_iter().map(|(_, name, ..)| name).collect();
    assert_eq!(
        shown,
        [format!("{end}-2"), pc(2).end()],
        "the card shows what is stored"
    );
    let card = rig
        .approvals
        .pending()
        .into_iter()
        .find(|r| r.id == request_of(&rig, 1))
        .unwrap();
    assert_eq!(
        card.text.heading,
        format!("\u{201C}{end}-2\u{201D} asked to connect. Add this PC?")
    );
    for byte in [1, 2] {
        rig.approvals
            .answer(&request_of(&rig, byte), Decision::Approve)
            .unwrap();
    }
    assert_eq!(
        rig.ops.calls()[1..],
        [
            format!("acceptIncoming {end}-2"),
            format!("acceptIncoming {}", pc(2).end())
        ]
    );
}

/// A close that comes first refuses the answer — nothing added; an answer that passed the window's check first is added once, though
///   the window closes while it is being added.
#[test]
fn an_approve_racing_a_close_adds_only_when_it_passed_the_window_first() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    knocked(&rig, 2, t, t);
    sync(&rig);
    let (first, second) = (request_of(&rig, 1), request_of(&rig, 2));

    // Answer first: held inside the add, after the window's check.
    let (release, held) = std::sync::mpsc::channel();
    *rig.ops.hold_add.lock().unwrap() = Some(held);
    let approvals = rig.approvals.clone();
    let answering = std::thread::spawn(move || approvals.answer(&first, Decision::Approve));
    eventually("the add is held", || {
        rig.ops
            .add_entered
            .load(std::sync::atomic::Ordering::SeqCst)
    });
    // Bounded: an add held under the window's lock would block this close for good.
    let (closed_tx, closed) = std::sync::mpsc::channel();
    let ops = rig.ops.clone();
    std::thread::spawn(move || {
        ops.accept.with(AcceptWindow::close);
        let _ = closed_tx.send(());
    });
    closed
        .recv_timeout(PATIENCE)
        .expect("the close did not wait for the add — the window's lock is not held across it");
    release.send(()).unwrap();
    assert_eq!(
        answering.join().unwrap(),
        Ok(Answered::Applied(Applied::Done))
    );
    *rig.ops.hold_add.lock().unwrap() = None;

    // Close first: the second card's answer finds its window closed.
    assert_eq!(
        rig.approvals.answer(&second, Decision::Approve),
        Ok(Answered::Failed(PeerError::Conflict(
            WINDOW_CLOSED.to_string()
        )))
    );
    let added: Vec<PeerId> = rig
        .ops
        .state
        .lock()
        .unwrap()
        .peers
        .iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(
        added,
        [pc(1)],
        "added once, and only the one that passed first"
    );
}

/// The deadline itself is checked when an approved card is added — the actor may not have closed the window yet.
#[test]
fn an_approve_after_the_deadline_adds_nothing_though_the_window_is_not_closed_yet() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    sync(&rig);
    later(&rig, ACCEPT_WINDOW.as_secs());
    assert!(rig.ops.snapshot().accept_new.is_some(), "still open");
    assert_eq!(
        rig.approvals
            .answer(&request_of(&rig, 1), Decision::Approve),
        Ok(Answered::Failed(PeerError::Conflict(
            WINDOW_CLOSED.to_string()
        )))
    );
    assert!(rig.ops.state.lock().unwrap().peers.is_empty());
}

/// A card withdrawn when its window closed is gone — a late answer finds nothing and adds no PC.
#[test]
fn an_answer_after_withdrawal_adds_no_pc() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    sync(&rig);
    let request = request_of(&rig, 1);
    close_window(&rig);
    sync(&rig);
    assert_eq!(
        rig.approvals.answer(&request, Decision::Approve),
        Err(NoRequest::Unknown)
    );
    assert!(rig.ops.state.lock().unwrap().peers.is_empty());
}

/// Ignore — and "don't ask again" on a card — holds that PC off for the rest of that window only: no new card while its knocks go on,
///   no run-wide hold written, and the next window asks again.
#[test]
fn ignoring_a_card_holds_that_pc_off_for_the_rest_of_the_window_only() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    knocked(&rig, 2, t, t);
    sync(&rig);
    assert_eq!(
        rig.approvals.answer(&request_of(&rig, 1), Decision::Deny),
        Ok(Answered::Denied)
    );
    assert_eq!(
        rig.approvals
            .answer(&request_of(&rig, 2), Decision::DenyAndStop),
        Ok(Answered::Denied)
    );
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    knocked(&rig, 2, t, t);
    sync(&rig);
    assert!(cards(&rig).is_empty(), "ignored for this window");
    {
        let inner = lock(&rig.approvals.inner);
        assert!(inner.held_back.is_empty(), "no shared hold");
        assert!(inner.stopped.is_empty());
    }

    close_window(&rig);
    sync(&rig);
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    knocked(&rig, 2, t, t);
    sync(&rig);
    assert_eq!(
        card_pcs(&rig),
        [pc(1), pc(2)],
        "asked again in the next window"
    );
    assert!(rig.ops.state.lock().unwrap().peers.is_empty());
}

/// A card whose PC got listed another way (the add dialog) is no longer wanted.
#[test]
fn a_card_whose_pc_is_listed_now_is_withdrawn() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    sync(&rig);
    rig.ops
        .add(TrustedPeer {
            id: pc(1),
            name: "office".to_string(),
            address: None,
            permission: Permission::Mail,
        })
        .unwrap();
    sync(&rig);
    assert!(cards(&rig).is_empty());
}

/// An agent's request to allow new PCs reads as one sentence and, approved, opens the window.
#[test]
fn an_agents_request_to_allow_new_pcs_opens_the_window_when_approved() {
    let rig = rig();
    rig.ops
        .with(|s| s.endpoint = EndpointView::Up { addrs: Vec::new() });
    let requested = rig
        .approvals
        .request(Change::AcceptNew, agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    assert_eq!(
        shown.heading,
        "Allow agent \u{201C}lead\u{201D} to allow new PCs?"
    );
    assert_eq!(rig.approvals.pending()[0].kind, Kind::AcceptNew);
    assert!(
        rig.ops.snapshot().accept_new.is_none(),
        "not before the answer"
    );
    rig.approvals
        .answer(&requested.id, Decision::Approve)
        .unwrap();
    assert!(rig.ops.snapshot().accept_new.is_some());
}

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
        .answer(&requested.id, Decision::Approve)
        .unwrap();
    assert!(
        matches!(answered, Answered::Failed(PeerError::Conflict(_))),
        "{answered:?}"
    );
    assert!(
        !rig.ops.state.lock().unwrap().network.enabled,
        "nothing written"
    );
}

/// An approved card's PC is not admitted again in that window — also from a snapshot read before its add finished (the knock still in
///   it, the PC not yet listed).
#[test]
fn an_approved_card_is_not_admitted_again_from_a_snapshot_read_before_its_add() {
    let rig = rig();
    open_window(&rig);
    let t = later(&rig, 1);
    knocked(&rig, 1, t, t);
    sync(&rig);
    let stale = rig.ops.snapshot();
    rig.approvals
        .answer(&request_of(&rig, 1), Decision::Approve)
        .unwrap();
    rig.approvals.sync_state(&stale);
    assert!(
        cards(&rig).is_empty(),
        "no second card for the PC just added"
    );
}

/// TRD §3-1: an approved agent request to allow new PCs that meets the endpoint not up fails as `peer.acceptNew --open true` does —
///   no window opens.
#[test]
fn an_approved_request_to_allow_new_pcs_fails_while_the_endpoint_is_not_up() {
    let rig = rig();
    rig.ops
        .with(|s| s.endpoint = EndpointView::Up { addrs: Vec::new() });
    let requested = rig
        .approvals
        .request(Change::AcceptNew, agent("a1"))
        .unwrap();
    rig.ops.with(|s| s.endpoint = EndpointView::Off);
    assert_eq!(
        rig.approvals.answer(&requested.id, Decision::Approve),
        Ok(Answered::Failed(PeerError::Blocked(
            crate::link::peer::runtime::LINK_NOT_RUNNING.to_string()
        )))
    );
    assert!(rig.ops.snapshot().accept_new.is_none(), "no window opened");
}

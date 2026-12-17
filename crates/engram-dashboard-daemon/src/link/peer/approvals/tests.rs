//! Pending requests and the questions the peer state raises — over fake trust operations, a fake dialog and a manual clock.

use std::sync::mpsc::Receiver;

use engram_dashboard_platform::approval::ApprovalAnswer;
use engram_dashboard_transport::testing::ManualClock;

use super::*;
use crate::ask_user::fakes::{
    eventually, next_dialog, no_dialog, FakeApp, FakeDialogs, FakeLanguage, Shown,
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
            "에이전트 「lead」에서 PC 「office」을(를) 추가하도록 허용하시겠습니까?",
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
            ["허용", "거부", "거부하고 다시 묻지 않기"]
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
                .contains("「거부하고 다시 묻지 않기」는 데몬을 다시 시작할 때까지 유지됩니다."),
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

/// ADR-0506 decision 4: a PC ignored this run still counts as one that tried to link — ignoring it before asking to add it does not
///   take the note off the add question.
#[test]
fn the_add_question_marks_a_pc_ignored_this_run() {
    let rig = rig();
    rig.ops.with(|state| {
        crate::link::peer::testing::knock(state, pc(0x33));
        state.knocks.ignore(&pc(0x33), false).unwrap();
        assert!(state.knocks.list().is_empty(), "its row went");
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
    let shown = next_dialog(&rig.shown);
    assert!(
        shown.heading.contains("instead of adopting"),
        "{}",
        shown.heading
    );
    assert!(
        shown.body.contains("a new ID and an empty trusted list"),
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

/// T-221: a new-key request asked as "start fresh" (the adopt question was open) and approved after an adopt in between applies nothing —
///   no new key replaces the adopted one — and is asked again as a new request saying what approving does now; approving that one
///   makes the new key.
#[test]
fn a_fresh_start_request_approved_after_an_adopt_is_asked_again_as_a_new_key() {
    let rig = rig();
    rig.ops.with(adopt_or_fresh);
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    rig.ops.with(|state| {
        state.status = PeerStatus::Ready;
        state.id = Some(pc(0xCC));
    });

    let answered = rig.approvals.answer(&first.id, Decision::Approve).unwrap();
    let Answered::Reasked {
        now: KeyChange::NewKey,
        again: Ok(again),
    } = answered
    else {
        panic!("asked again as a new key: {answered:?}");
    };
    assert!(!again.existing);
    assert_ne!(again.id, first.id, "a new request id");
    assert!(
        !rig.ops.calls().contains(&"regenerate".to_string()),
        "no new key replaced the adopted one: {:?}",
        rig.ops.calls()
    );
    assert_eq!(
        rig.ops.snapshot().id,
        Some(pc(0xCC)),
        "the adopted ID stays"
    );
    let pending = rig.approvals.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, again.id);
    assert_eq!(pending[0].agent, Some(agent("a1")), "the same agent asks");
    assert!(
        !pending[0].text.heading.contains("instead of adopting"),
        "the question now shows a new key: {}",
        pending[0].text.heading
    );

    assert!(matches!(
        rig.approvals.answer(&again.id, Decision::Approve),
        Ok(Answered::Applied(Applied::Regenerated(_)))
    ));
    assert!(rig.ops.calls().contains(&"regenerate".to_string()));
}

/// T-221, the other way: a request asked as a new key and approved after the adopt question opened does not start fresh — it is asked
///   again as "start fresh instead of adopting", and approving that starts fresh.
#[test]
fn a_new_key_request_approved_after_the_adopt_question_opened_is_asked_again_as_a_fresh_start() {
    let rig = rig();
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    rig.ops.with(adopt_or_fresh);

    let answered = rig.approvals.answer(&first.id, Decision::Approve).unwrap();
    let Answered::Reasked {
        now: KeyChange::Fresh,
        again: Ok(again),
    } = answered
    else {
        panic!("asked again as a fresh start: {answered:?}");
    };
    assert!(
        !rig.ops.calls().contains(&"startFresh".to_string()),
        "{:?}",
        rig.ops.calls()
    );
    let row = rig
        .approvals
        .pending()
        .into_iter()
        .find(|row| row.id == again.id)
        .expect("the request asked again");
    assert!(
        row.text.heading.contains("instead of adopting"),
        "{}",
        row.text.heading
    );
    assert_eq!(
        rig.approvals.answer(&again.id, Decision::Approve),
        Ok(Answered::Applied(Applied::Fresh(pc(0xDD))))
    );
}

/// An approval of a new-key request whose operation still stands performs it — no question again.
#[test]
fn a_new_key_request_whose_operation_still_stands_is_applied() {
    let rig = rig();
    rig.ops.with(adopt_or_fresh);
    let request = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    assert_eq!(
        rig.approvals.answer(&request.id, Decision::Approve),
        Ok(Answered::Applied(Applied::Fresh(pc(0xDD))))
    );
    assert!(
        rig.approvals
            .pending()
            .iter()
            .all(|row| row.kind != Kind::RegenerateKey),
        "nothing asked again"
    );
}

/// The re-ask keeps "deny and don't ask again": an agent stopped meanwhile is not asked again — the approval still applies nothing.
#[test]
fn a_changed_new_key_request_of_a_stopped_agent_is_not_asked_again() {
    let rig = rig();
    rig.ops.with(adopt_or_fresh);
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let other = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    // Taken out of the pending list as if answered first, so the stop below cannot drop it.
    rig.ops.with(|state| state.status = PeerStatus::Ready);
    let stop = {
        let mut inner = lock(&rig.approvals.inner);
        let at = inner.pending.iter().position(|r| r.id == first.id).unwrap();
        rig.approvals
            .consume(&mut inner, at, Decision::Approve, rig.clock.now())
    };
    rig.approvals
        .answer(&other.id, Decision::DenyAndStop)
        .unwrap();
    assert_eq!(
        rig.approvals.carry_out(&stop, Decision::Approve),
        Answered::Reasked {
            now: KeyChange::NewKey,
            again: Err(Refusal::Stopped),
        }
    );
    assert!(rig.approvals.pending().is_empty());
    assert!(!rig.ops.calls().contains(&"regenerate".to_string()));
}

/// The OS dialog's approval takes the same path: the request is asked again, nothing applied.
#[test]
fn a_changed_new_key_request_approved_in_the_dialog_is_asked_again() {
    let rig = rig();
    rig.ops.with(adopt_or_fresh);
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let shown = next_dialog(&rig.shown);
    rig.ops.with(|state| state.status = PeerStatus::Ready);
    shown.answer(ApprovalAnswer::Approve);
    eventually("asked again", || {
        let pending = rig.approvals.pending();
        pending.len() == 1 && pending[0].id != first.id
    });
    assert!(!rig.ops.calls().contains(&"regenerate".to_string()));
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
    let text = &inner
        .pending
        .iter()
        .find(|r| r.id == id)
        .expect("pending")
        .text;
    (text.en.body.clone(), text.ko.body.clone())
}

const ASKED_AGAIN: &str =
    "Asked again — approving the earlier question would have done something else, so nothing was changed.";
// hangul-ok-begin — the Korean copy of the re-ask sentence (ADR-0519)
const ASKED_AGAIN_KO: &str =
    "다시 묻습니다 — 앞의 질문을 승인했다면 다른 작업이 실행되었을 것이므로 아무것도 바꾸지 않았습니다.";
// hangul-ok-end

/// ADR-0519: a question asked again as a new request leads with why, in both languages; the first asking does not, a re-ask that
///   found the same change already waiting leaves that question as it was, and a re-ask refused asks nothing.
#[test]
fn only_a_question_asked_again_as_a_new_request_leads_with_why() {
    let rig = rig();
    rig.ops.with(adopt_or_fresh);
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let (en, ko) = bodies(&rig, &first.id);
    assert!(
        !en.contains(ASKED_AGAIN) && !ko.contains(ASKED_AGAIN_KO),
        "{en}"
    );
    rig.ops.with(|state| state.status = PeerStatus::Ready);
    let Ok(Answered::Reasked {
        again: Ok(again), ..
    }) = rig.approvals.answer(&first.id, Decision::Approve)
    else {
        panic!("asked again");
    };
    assert!(!again.existing);
    let (en, ko) = bodies(&rig, &again.id);
    assert!(en.starts_with(&format!("{ASKED_AGAIN}\n\n")), "{en}");
    assert!(ko.starts_with(&format!("{ASKED_AGAIN_KO}\n\n")), "{ko}");
    assert_eq!(en.matches(ASKED_AGAIN).count(), 1, "one sentence: {en}");

    // The same change already waits: that question stays as it was asked.
    let rig = self::rig();
    rig.ops.with(adopt_or_fresh);
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let taken = {
        let mut inner = lock(&rig.approvals.inner);
        let at = inner.pending.iter().position(|r| r.id == first.id).unwrap();
        rig.approvals
            .consume(&mut inner, at, Decision::Approve, rig.clock.now())
    };
    let waiting = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let before = bodies(&rig, &waiting.id);
    rig.ops.with(|state| state.status = PeerStatus::Ready);
    assert_eq!(
        rig.approvals.carry_out(&taken, Decision::Approve),
        Answered::Reasked {
            now: KeyChange::NewKey,
            again: Ok(Requested {
                id: waiting.id.clone(),
                existing: true,
            }),
        }
    );
    assert_eq!(bodies(&rig, &waiting.id), before);
    assert!(!before.0.contains(ASKED_AGAIN), "{}", before.0);

    // Not asked again: no question carries it.
    let rig = self::rig();
    rig.ops.with(adopt_or_fresh);
    let first = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    let other = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    rig.ops.with(|state| state.status = PeerStatus::Ready);
    let taken = {
        let mut inner = lock(&rig.approvals.inner);
        let at = inner.pending.iter().position(|r| r.id == first.id).unwrap();
        rig.approvals
            .consume(&mut inner, at, Decision::Approve, rig.clock.now())
    };
    rig.approvals
        .answer(&other.id, Decision::DenyAndStop)
        .unwrap();
    assert!(matches!(
        rig.approvals.carry_out(&taken, Decision::Approve),
        Answered::Reasked {
            again: Err(Refusal::Stopped),
            ..
        }
    ));
    assert!(lock(&rig.approvals.inner).pending.iter().all(|r| !r
        .text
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
        "같은 네트워크: 끔 → 켬 — \"DESKTOP-1\"로 알림",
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
        "같은 네트워크 — \"DESKTOP-1\"로 알림",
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
///   "turns on connections to other PCs" is said only when the switch is on.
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
    assert!(
        !q.en.body.contains("turns on connections to other PCs"),
        "{}",
        q.en.body
    );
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
        q.en.body
            .contains("Accepting turns on connections to other PCs"),
        "{}",
        q.en.body
    );
    let damaged = text::accept_list_question(true, &[], Some(&on), "r1");
    assert!(
        !damaged
            .en
            .body
            .contains("turns on connections to other PCs"),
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
        let q = text::change_question(asked, "a1", Some("lead"), None, "r1");
        format!("{}\n{}", q.ko.heading, q.ko.body)
    };
    for (name, object, topic) in [
        ("본점", "을", "은"),
        ("회사", "를", "는"),
        ("서울", "을", "은"),
        ("office", "을(를)", "은(는)"),
    ] {
        let p = peer(name);
        let text = ko(&text::Asked::Add {
            peer: &p,
            knocked: false,
            name_was: Some(pc(0x22)),
        });
        assert!(
            text.contains(&format!("PC 「{name}」{object} 추가하도록")),
            "{text}"
        );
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
            renamed.contains(&format!("name@{name}{direction} 적은 주소")),
            "{renamed}"
        );
    }
    let unknown = ko(&text::Asked::Rename {
        id: pc(0x11),
        from_name: None,
        to_name: Some("new"),
        from_address: None,
        to_address: None,
    });
    assert!(unknown.contains("name@(으)로 적은 주소"), "{unknown}");
}
// hangul-ok-end

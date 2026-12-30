//! What the user is shown and when — over the real "ask the user" queue: agents' requests while the peer state blocks them, the set and the pause
//!   of the popup, and the dialog that only tells.

// ADR-0586

use super::*;
use crate::link::peer::identity::Unreadable;

/// Every state that blocks changes.
fn blocks() -> Vec<PeerStatus> {
    vec![
        PeerStatus::KeyUnreadable(Unreadable::MissingUnderList),
        PeerStatus::KeyTransient("busy".to_string()),
        PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        },
        PeerStatus::IdentityInUse,
        PeerStatus::ListRefused(ListRefusal::Newer { found: 9 }),
        PeerStatus::ListChangedOutside,
        PeerStatus::ListCorrupt("bad".to_string()),
        PeerStatus::Unavailable("no sealing".to_string()),
    ]
}

fn enter(rig: &Rig, status: &PeerStatus) {
    rig.ops.with(|state| state.status = status.clone());
    rig.approvals.sync();
}

fn row_of(rig: &Rig, id: &str) -> PendingRow {
    let rows = rig.approvals.pending();
    rows.into_iter().find(|row| row.id == id).expect("listed")
}

fn dialog_settled(rig: &Rig) {
    eventually("the dialog thread passed over every change", || {
        rig.approvals.ask.dialog_settled()
    });
}

fn is_popup(rig: &Rig, id: &str) {
    eventually("it is the popup", || popup_of(rig).as_deref() == Some(id));
}

fn no_agents_popup(rig: &Rig, why: &str) {
    app_settled(rig);
    let rows = rig.approvals.pending();
    assert!(!rows.iter().any(|r| r.popup && r.agent.is_some()), "{why}");
}

fn deny(rig: &Rig, id: &str) {
    assert_eq!(
        rig.approvals.answer(id, Decision::Deny, None),
        Ok(Answered::Denied)
    );
}

/// ADR-0586 d6: while the state blocks, a request is listed and asked on neither route; a yes is refused and leaves it, a no works; once the state is
///   ready it is asked.
#[test]
fn a_request_made_while_the_state_blocks_is_listed_and_asked_once_it_is_ready() {
    for status in blocks() {
        for in_app in [true, false] {
            let app = Arc::new(FakeApp::default());
            app.set_present(in_app);
            let rig = rig_with_app(app);
            enter(&rig, &status);
            let kept = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
            let denied = rig.approvals.request(add(2, "pc2"), agent("a1")).unwrap();
            assert!(kept.waits_for_ready && denied.waits_for_ready);
            let row = row_of(&rig, &kept.id);
            assert_eq!((row.waits_for_ready, row.put_off), (true, None));
            assert_eq!(
                rig.approvals
                    .answer(&kept.id, Decision::Approve, Some(row.presentation)),
                Err(NoRequest::Blocked(status.clone()))
            );
            deny(&rig, &denied.id);
            assert_eq!(row_of(&rig, &kept.id), row, "not used up");
            assert_eq!(rig.ops.calls(), Vec::<String>::new(), "{status:?}");

            // Past every pace: the state alone holds it back.
            rig.clock.advance(AGENT_PAUSE);
            rig.approvals.route_changed();
            no_agents_popup(&rig, "blocked");
            // The question the state itself raises goes to the dialog, but not this one.
            for shown in rig.shown.try_iter() {
                assert!(!shown.body.contains(&kept.id), "{}", shown.body);
            }

            enter(&rig, &PeerStatus::Ready);
            assert!(!row_of(&rig, &kept.id).waits_for_ready);
            if in_app {
                is_popup(&rig, &kept.id);
            } else {
                assert!(next_dialog(&rig.shown).body.contains(&kept.id));
            }
            assert_eq!(
                rig.approvals.answer(&kept.id, Decision::Approve, None),
                Ok(Answered::Applied(Applied::Done))
            );
            rig.approvals.stop();
        }
    }
}

/// ADR-0586 d6: a request on the screen when the block begins is taken back unanswered, on either route, and asked again under a new number once
///   the state is ready — without the pause of an answered set.
#[test]
fn a_request_on_the_screen_is_taken_back_when_the_block_begins() {
    let rig = rig_with_app(app_present());
    let first = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    is_popup(&rig, &first.id);
    let asked = row_of(&rig, &first.id);
    enter(&rig, &PeerStatus::ListChangedOutside);
    // What ends the block has the slot at once.
    let accept = rig.approvals.pending().remove(1);
    assert_eq!(accept.kind, Kind::AcceptList);
    is_popup(&rig, &accept.id);
    assert!(row_of(&rig, &first.id).waits_for_ready);
    assert_eq!(
        rig.approvals.answer(&accept.id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::Done))
    );
    rig.approvals.sync();
    is_popup(&rig, &first.id);
    let again = row_of(&rig, &first.id);
    assert_ne!(again.presentation, asked.presentation);
    assert_eq!(
        rig.approvals
            .answer(&first.id, Decision::Approve, Some(asked.presentation)),
        Err(NoRequest::Changed)
    );

    let rig = super::rig();
    let first = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let _dialog = next_dialog(&rig.shown);
    enter(&rig, &PeerStatus::IdentityInUse);
    eventually("its dialog went", || rig.dialogs.dismissed() == 1);
    rig.clock.advance(DIALOG_RATE);
    enter(&rig, &PeerStatus::Ready);
    assert!(next_dialog(&rig.shown).body.contains(&first.id));
    assert!(rig.ops.calls().is_empty());
}

/// ADR-0586 d6: with an unreadable key a new one is the way out, so that request — and no other — is asked and can be approved.
#[test]
fn a_new_key_request_is_asked_while_the_key_is_unreadable() {
    let rig = rig_with_app(app_present());
    enter(
        &rig,
        &PeerStatus::KeyUnreadable(Unreadable::MissingUnderList),
    );
    let other = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let key = rig
        .approvals
        .request(Change::RegenerateKey, agent("a1"))
        .unwrap();
    assert!(other.waits_for_ready && !key.waits_for_ready);
    is_popup(&rig, &key.id);
    assert!(matches!(
        rig.approvals.answer(&key.id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::Regenerated(_)))
    ));
}

/// ADR-0586 d6: a request that comes forward shows what is true then, not what was during the block, and its first yes is carried out.
#[test]
fn a_request_that_waited_out_a_block_is_written_from_the_state_after_it() {
    let visible = "Other devices on the local network can then see this PC's name and ID.";
    for taken_back in [false, true] {
        let rig = rig_with_app(app_present());
        let change = || {
            Change::SetNetwork(NetworkPatch {
                lan: Some(true),
                ..NetworkPatch::default()
            })
        };
        let early = taken_back.then(|| rig.approvals.request(change(), agent("a1")).unwrap());
        enter(
            &rig,
            &PeerStatus::ListRefused(ListRefusal::Newer { found: 9 }),
        );
        let id = early
            .unwrap_or_else(|| rig.approvals.request(change(), agent("a1")).unwrap())
            .id;
        let during = row_of(&rig, &id);
        assert!(!during.text.body.contains(visible));
        rig.ops.with(|state| state.network.enabled = true);
        enter(&rig, &PeerStatus::Ready);
        let row = row_of(&rig, &id);
        assert!(row.text.body.contains(visible), "{}", row.text.body);
        assert_ne!(row.presentation, during.presentation);
        assert_eq!(
            rig.approvals
                .answer(&id, Decision::Approve, Some(row.presentation)),
            Ok(Answered::Applied(Applied::Done))
        );
        assert!(rig.ops.state.lock().unwrap().network.lan);
    }
}

/// ADR-0586 d6: a new-key request that waited out a block goes when the person made a new ID meanwhile, whichever way — a yes never makes a second.
#[test]
fn a_new_key_request_goes_when_the_person_made_a_new_id_during_the_block() {
    for status in [
        PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        },
        PeerStatus::ListChangedOutside,
    ] {
        let start = || {
            let rig = rig_with_app(app_present());
            let taken_back = rig
                .approvals
                .request(Change::RegenerateKey, agent("a1"))
                .unwrap();
            enter(&rig, &status);
            assert!(row_of(&rig, &taken_back.id).waits_for_ready);
            assert!(
                apply(&rig.ops, &Change::RegenerateKey).is_ok(),
                "the person's own"
            );
            assert_eq!(new_ids(&rig), 1);
            rig.ops.with(|state| state.status = PeerStatus::Ready);
            (rig, taken_back.id)
        };
        let (rig, _) = start();
        rig.approvals.sync();
        assert!(rig.approvals.pending().is_empty(), "{status:?}");

        // A yes that comes before anybody looked at the state.
        let (rig, id) = start();
        assert_eq!(
            rig.approvals.answer(&id, Decision::Approve, None),
            Err(NoRequest::Unknown)
        );
        rig.approvals.sync();
        assert!(rig.approvals.pending().is_empty(), "{status:?}");
        assert_eq!(new_ids(&rig), 1, "{status:?}");
    }
}

/// ADR-0586 d6: the block ends the popup flag with the request, also while the app picker still holds the question taken back.
#[test]
fn a_request_taken_back_is_no_popup_before_the_app_picker_looks_again() {
    let app = Arc::new(FakeApp::default());
    let rig = rig_with_app(app.clone());
    rig.dialogs.without_desktop();
    let request = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    dialog_settled(&rig);
    let changes = rig.approvals.changes();
    // The change signal cannot ring while its value is looked at, so the picker stands in its callback once it has picked.
    let held = changes.borrow();
    app.set_present(true);
    rig.approvals.route_changed();
    eventually("the picker has it", || {
        popup_of(&rig) == Some(request.id.clone())
    });
    rig.ops
        .with(|state| state.status = PeerStatus::IdentityInUse);
    let syncing = std::thread::spawn({
        let approvals = rig.approvals.clone();
        move || approvals.sync()
    });
    eventually("it is taken back", || {
        row_of(&rig, &request.id).waits_for_ready
    });
    assert!(rig.approvals.ask.app_showing().is_some(), "still held");
    assert_eq!(popup_of(&rig), None);
    drop(held);
    syncing.join().unwrap();
}

/// A state read earlier never lands after a later one: whoever reads it lets nobody else read before what follows from it is done.
#[test]
fn an_older_state_never_lands_last() {
    let calls: [fn(&Approvals); 2] = [Approvals::sync, Approvals::look];
    for (older, newer) in [(0, 1), (1, 0), (0, 0)].map(|(a, b)| (calls[a], calls[b])) {
        let rig = rig();
        let request = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
        rig.ops
            .with(|state| state.status = PeerStatus::IdentityInUse);
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let (release, held) = std::sync::mpsc::channel();
        *rig.ops.hold_snapshot.lock().unwrap() = Some((reached_tx, held));
        let run = |call: fn(&Approvals)| {
            let approvals = rig.approvals.clone();
            std::thread::spawn(move || call(&approvals))
        };
        let first = run(older);
        reached.recv().unwrap();
        rig.ops.with(|state| state.status = PeerStatus::Ready);
        assert!(rig.approvals.turn.try_lock().is_err(), "it has the turn");
        let second = run(newer);
        release.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        assert!(!row_of(&rig, &request.id).waits_for_ready);
    }
}

/// A block that begins between the look at the state and the store: the store refuses, and the request is listed again, not used up.
#[test]
fn an_approval_the_store_refuses_for_the_state_leaves_the_request() {
    let rig = rig_with_app(app_present());
    let request = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let before = row_of(&rig, &request.id);
    let (release, held) = std::sync::mpsc::channel();
    *rig.ops.hold_apply.lock().unwrap() = Some(held);
    let answering = std::thread::spawn({
        let (approvals, id) = (rig.approvals.clone(), request.id.clone());
        move || approvals.answer(&id, Decision::Approve, None)
    });
    eventually("the add is under way", || {
        rig.ops.apply_entered.load(Ordering::SeqCst)
    });
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    release.send(()).unwrap();
    assert_eq!(
        answering.join().unwrap(),
        Err(NoRequest::Blocked(PeerStatus::ListChangedOutside))
    );
    let row = row_of(&rig, &request.id);
    assert!(row.waits_for_ready);
    assert_eq!(
        (row.asked_at, row.expires_in),
        (before.asked_at, before.expires_in)
    );
    assert!(rig.ops.calls().is_empty());
}

/// A yes clicked in a dialog as the block begins applies nothing and does not use the request up.
#[test]
fn a_click_that_raced_the_block_leaves_the_request() {
    let rig = rig();
    let request = rig.approvals.request(add(1, "pc1"), agent("a1")).unwrap();
    let dialog = next_dialog(&rig.shown);
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    dialog.answer(ApprovalAnswer::Approve);
    eventually("the click was taken", || {
        row_of(&rig, &request.id).waits_for_ready
    });
    assert!(rig.ops.calls().is_empty());
    rig.clock.advance(DIALOG_RATE);
    enter(&rig, &PeerStatus::Ready);
    assert!(next_dialog(&rig.shown).body.contains(&request.id));
}

/// ADR-0586 d7: the requests waiting when a popup comes up follow each other at once, of one kind or several; one made meanwhile is not among them.
#[test]
fn the_requests_that_waited_follow_each_other_at_once_and_nothing_is_added() {
    let app = Arc::new(FakeApp::default());
    let rig = rig_with_app(app.clone());
    // Open before the app takes questions, so all wait when the first popup comes up.
    rig.dialogs.without_desktop();
    let waiting: Vec<String> = [add(1, "pc1"), Change::RegenerateKey, add(2, "pc2")]
        .into_iter()
        .map(|change| rig.approvals.request(change, agent("a1")).unwrap().id)
        .collect();
    dialog_settled(&rig);
    app.set_present(true);
    rig.approvals.route_changed();
    is_popup(&rig, &waiting[0]);
    let late = rig.approvals.request(add(3, "pc3"), agent("a1")).unwrap();
    for (at, id) in waiting.iter().enumerate() {
        app_settled(&rig);
        assert_eq!(popup_of(&rig).as_ref(), Some(id), "{at}, at once");
        deny(&rig, id);
    }
    no_agents_popup(&rig, "the late one is not of the set");
    rig.clock.advance(AGENT_PAUSE - Duration::from_secs(1));
    rig.approvals.route_changed();
    no_agents_popup(&rig, "a second before the pause ends");
    rig.clock.advance(Duration::from_secs(1));
    is_popup(&rig, &late.id);
}

/// ADR-0586 d7: an agent that asks again after every deny, with two kinds, does not lock the window — after each set no request of any kind comes up for
///   the whole pause; a question the state raises does.
#[test]
fn an_agent_that_asks_two_kinds_again_after_every_deny_leaves_the_window_free() {
    let rig = rig_with_app(app_present());
    let ask_again = || {
        for change in [add(1, "pc1"), Change::RegenerateKey] {
            rig.approvals.request(change, agent("a1")).unwrap();
        }
    };
    ask_again();
    for round in 0..4 {
        eventually("a set comes up", || popup_of(&rig).is_some());
        let mut denied = 0;
        while let Some(id) = popup_of(&rig) {
            deny(&rig, &id);
            ask_again();
            app_settled(&rig);
            denied += 1;
        }
        assert!((1..=2).contains(&denied), "round {round}: {denied}");
        assert_eq!(rig.approvals.pending().len(), 2, "both asked again");
        for _ in 0..59 {
            rig.clock.advance(Duration::from_secs(1));
            ask_again();
            no_agents_popup(&rig, "the window is free");
        }
        if round == 1 {
            // Every request is withheld then, so only the slot itself is looked at.
            enter(&rig, &PeerStatus::ListChangedOutside);
            let accept = rig.approvals.pending().pop().unwrap();
            assert_eq!(accept.kind, Kind::AcceptList);
            is_popup(&rig, &accept.id);
            assert_eq!(
                rig.approvals.answer(&accept.id, Decision::Approve, None),
                Ok(Answered::Applied(Applied::Done))
            );
            rig.approvals.sync();
            no_agents_popup(&rig, "the pause goes on");
        }
        rig.clock.advance(Duration::from_secs(1));
    }
    assert_eq!(rig.dialogs.asked(), 0);
}

/// An agent can change a listed PC's address without asking, which writes its own rename question anew — that ends the set like an answer, so it
///   cannot keep a popup up that way.
#[test]
fn a_question_written_anew_waits_out_the_pause() {
    let rig = rig_with_app(app_present());
    listed(&rig, 0x22, "home");
    let request = rig
        .approvals
        .request(
            rename_to(0x22, "office", Some(Some("10.0.0.9:47120"))),
            agent("a1"),
        )
        .unwrap();
    is_popup(&rig, &request.id);
    edit_listed(&rig, |peer| peer.address = None);
    rig.approvals.sync();
    no_agents_popup(&rig, "written anew");
    rig.clock.advance(AGENT_PAUSE);
    is_popup(&rig, &request.id);
}

/// ADR-0586 d8: closing the dialog of a changed list answers nothing: the question stands, is the app's popup at once, and no dialog comes for
///   that kind again in this run, whatever number the question has by then.
#[test]
fn closing_the_dialog_of_a_changed_list_leaves_the_question_to_the_app() {
    for closing in [ApprovalAnswer::Deny, ApprovalAnswer::Closed] {
        let app = Arc::new(FakeApp::default());
        let rig = rig_with_app(app.clone());
        enter(&rig, &PeerStatus::ListChangedOutside);
        let row = rig.approvals.pending().remove(0);
        let dialog = next_dialog(&rig.shown);
        assert_eq!(dialog.labels, ["OK"]);
        assert_eq!(
            format!("{} {}", dialog.heading, dialog.body),
            "The PC list was changed outside Engram. Open Engram and check it under Settings › PC connection."
        );
        dialog.answer(closing);
        eventually("the dialog ended", || rig.approvals.ask.showing().is_none());
        dialog_settled(&rig);
        assert_eq!(rig.approvals.pending(), [row.clone()], "nothing answered");

        // Another list, a day later: a new question.
        rig.clock.advance(REQUEST_TTL);
        rig.ops.with(|state| {
            state.status = PeerStatus::ListCorrupt("bad".to_string());
            state.phones.push(one_phone(0x81, "pixel"));
        });
        rig.approvals.sync();
        let anew = rig.approvals.pending().remove(0);
        assert_ne!(anew.presentation, row.presentation);
        dialog_settled(&rig);
        assert_eq!(rig.dialogs.asked(), 1, "not again in this run");
        app.set_present(true);
        rig.approvals.route_changed();
        is_popup(&rig, &anew.id);
        assert_eq!(rig.dialogs.dismissed(), 0);
    }
}

/// ADR-0586 d8: the app that takes the questions dismisses that dialog and shows the question at once — no clock holds it back.
#[test]
fn the_app_takes_a_changed_list_over_from_its_dialog() {
    let app = Arc::new(FakeApp::default());
    let rig = rig_with_app(app.clone());
    enter(&rig, &PeerStatus::ListChangedOutside);
    let id = rig.approvals.pending()[0].id.clone();
    let _dialog = next_dialog(&rig.shown);
    app.set_present(true);
    rig.approvals.route_changed();
    is_popup(&rig, &id);
    eventually("the dialog went", || rig.dialogs.dismissed() == 1);
    assert_eq!(rig.approvals.pending()[0].put_off, None);
}

/// ADR-0586 d7: the requests that waited out a block come forward as one set, whatever their kinds — in one step at the queue, so no popup can come up
///   between two of them — and follow each other at once.
#[test]
fn the_requests_that_waited_out_a_block_are_one_set() {
    let rig = rig_with_app(app_present());
    enter(&rig, &PeerStatus::IdentityInUse);
    let network = Change::SetNetwork(NetworkPatch {
        lan: Some(true),
        ..NetworkPatch::default()
    });
    let waiting: Vec<String> = [add(1, "pc1"), Change::RegenerateKey, add(2, "pc2"), network]
        .into_iter()
        .map(|change| rig.approvals.request(change, agent("a1")).unwrap().id)
        .collect();
    app_settled(&rig);
    let wakes = rig.approvals.ask.wakes();
    enter(&rig, &PeerStatus::Ready);
    assert_eq!(rig.approvals.ask.wakes(), wakes + 1, "one step");
    for id in &waiting {
        app_settled(&rig);
        assert_eq!(popup_of(&rig).as_ref(), Some(id), "at once");
        deny(&rig, id);
    }
}

//! What a request keeps while its yes is applied, and what an approval finds that waited for the store: everything here holds the store on the answering
//!   thread and looks at the approvals from beside it.

// ADR-0586

use super::*;

/// An answer waiting for the store.
struct Applying {
    release: std::sync::mpsc::Sender<()>,
    answer: std::thread::JoinHandle<Result<Answered, NoRequest>>,
}

impl Applying {
    /// The store lets it through.
    fn end(self) -> Result<Answered, NoRequest> {
        drop(self.release);
        self.answer.join().unwrap()
    }
}

fn hold_the_store(rig: &Rig) -> std::sync::mpsc::Sender<()> {
    let (release, held) = std::sync::mpsc::channel();
    *rig.ops.hold_apply.lock().unwrap() = Some(held);
    release
}

fn at_the_store(rig: &Rig) {
    eventually("it waits for the store", || {
        rig.ops.apply_entered.swap(false, Ordering::SeqCst)
    });
}

fn approve(rig: &Rig, id: &str) -> Applying {
    let release = hold_the_store(rig);
    let (approvals, id) = (rig.approvals.clone(), id.to_string());
    let answer = std::thread::spawn(move || approvals.answer(&id, Decision::Approve, None));
    at_the_store(rig);
    Applying { release, answer }
}

fn ids(rig: &Rig) -> Vec<String> {
    let rows = rig.approvals.pending();
    rows.into_iter().map(|row| row.id).collect()
}

/// ADR-0586 d6: nothing takes the place of a request being applied — the same request made meanwhile is that one, no other gets its slot, a second
///   answer finds nothing — so a block the store finds puts it back as it was, within the cap.
#[test]
fn a_request_keeps_its_place_while_its_yes_is_applied() {
    let rig = rig();
    let all: Vec<String> = (1..=MAX_PENDING as u8)
        .map(|byte| add(byte, &format!("pc{byte}")))
        .map(|change| rig.approvals.request(change, agent("a1")).unwrap().id)
        .collect();
    let before = rig.approvals.pending();
    let applying = approve(&rig, &all[0]);
    assert_eq!(ids(&rig), all[1..], "not listed");
    assert_eq!(
        rig.approvals.request(add(1, "pc1"), agent("a2")),
        Ok(Requested {
            id: all[0].clone(),
            existing: true,
            waits_for_ready: false,
        })
    );
    assert_eq!(
        rig.approvals.request(add(0x40, "more"), agent("a2")),
        Err(Refusal::Full)
    );
    for decision in [Decision::Approve, Decision::Deny] {
        assert_eq!(
            rig.approvals.answer(&all[0], decision, None),
            Err(NoRequest::Unknown)
        );
    }
    rig.approvals.sync();
    assert_eq!(ids(&rig), all[1..]);

    let block = PeerStatus::ListChangedOutside;
    rig.ops.with(|state| state.status = block.clone());
    assert_eq!(applying.end(), Err(NoRequest::Blocked(block)));
    let after = rig.approvals.pending();
    let agents: Vec<&PendingRow> = after.iter().filter(|row| row.agent.is_some()).collect();
    assert_eq!(agents.len(), MAX_PENDING);
    assert_eq!(
        (&agents[0].id, agents[0].asked_at, &agents[0].agent),
        (&before[0].id, before[0].asked_at, &before[0].agent)
    );
    assert!(agents[0].waits_for_ready);
    assert!(rig.ops.calls().is_empty());

    // Applied, it goes and its slot is free.
    let rig = self::rig();
    let id = rig
        .approvals
        .request(add(1, "pc1"), agent("a1"))
        .unwrap()
        .id;
    assert_eq!(
        approve(&rig, &id).end(),
        Ok(Answered::Applied(Applied::Done))
    );
    assert!(lock(&rig.approvals.inner).pending.is_empty());
}

/// Its agent was stopped while the yes was applied: a block the store finds then does not list it again, and the answer does not say that it waits.
#[test]
fn a_request_of_an_agent_stopped_while_it_was_applied_does_not_wait_again() {
    let rig = rig();
    let id = rig
        .approvals
        .request(add(1, "pc1"), agent("a1"))
        .unwrap()
        .id;
    let other = rig
        .approvals
        .request(add(2, "pc2"), agent("a1"))
        .unwrap()
        .id;
    let applying = approve(&rig, &id);
    assert_eq!(
        rig.approvals.answer(&other, Decision::DenyAndStop, None),
        Ok(Answered::Denied)
    );
    rig.ops
        .with(|state| state.status = PeerStatus::IdentityInUse);
    assert_eq!(
        applying.end(),
        Ok(Answered::Failed(PeerError::Blocked(Blocked::State(
            PeerStatus::IdentityInUse
        ))))
    );
    assert!(lock(&rig.approvals.inner).pending.is_empty());
}

/// ADR-0586 d3: while the yes to a question the state raises is applied, no look at the state writes that question anew; when it ends, what the state
///   needs then is asked at once.
#[test]
fn no_question_of_the_state_is_written_while_the_answer_to_one_is_applied() {
    for status in [
        PeerStatus::ListChangedOutside,
        PeerStatus::ListCorrupt("bad".to_string()),
        PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        },
    ] {
        for another_list in [false, true] {
            let rig = rig();
            rig.ops.with(|state| state.status = status.clone());
            rig.approvals.sync();
            let asked = rig.approvals.pending().remove(0);
            let applying = approve(&rig, &asked.id);
            if another_list {
                rig.ops.with(|state| {
                    state.phones.push(one_phone(0x81, "pixel"));
                    let saved = SavedPhones::Listed {
                        phones: state.phones.clone(),
                        access: false,
                    };
                    state.saved_phones.insert("m".to_string(), saved);
                });
            }
            rig.approvals.sync();
            assert!(rig.approvals.pending().is_empty(), "{status:?}");
            let answered = applying.end();
            let rows = rig.approvals.pending();
            if another_list {
                assert!(
                    matches!(answered, Ok(Answered::Failed(PeerError::NotAsShown(_)))),
                    "{answered:?}"
                );
                assert_eq!(rows.len(), 1, "{status:?}");
                assert_eq!((rows[0].kind, rows[0].put_off), (asked.kind, None));
                assert_ne!(rows[0].presentation, asked.presentation);
            } else {
                assert_eq!(answered, Ok(Answered::Applied(Applied::Done)));
                assert!(rows.is_empty(), "{status:?}");
            }
        }
    }
}

/// The state another yes left behind is asked about when the first ends, though nobody else looks at it then.
#[test]
fn what_the_state_needs_after_an_answer_is_asked_when_it_ends() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    rig.approvals.sync();
    let adopt = rig.approvals.pending().remove(0);
    rig.ops
        .with(|state| state.adopts_into = PeerStatus::ListChangedOutside);
    assert_eq!(
        rig.approvals.answer(&adopt.id, Decision::Approve, None),
        Ok(Answered::Applied(Applied::Done))
    );
    let kinds: Vec<Kind> = rig.approvals.pending().iter().map(|row| row.kind).collect();
    assert_eq!(kinds, [Kind::AcceptList]);
}

/// ADR-0586 d6: a new-key approval that waited for the store meets what happened there — under a block, or for another ID than the one asked about,
///   no new ID is made, and the request still waits: as it was, or asked again. From the app and from the dialog alike.
#[test]
fn an_approved_new_key_that_waited_for_the_store_makes_no_second_new_id() {
    type Happens = fn(&Rig);
    let blocks: Happens = |rig| {
        new_id_by_the_person(rig);
        rig.ops
            .with(|state| state.status = PeerStatus::ListChangedOutside);
    };
    let ready_again: Happens = new_id_by_the_person;
    for (happens, blocked) in [(blocks, true), (ready_again, false)] {
        for in_dialog in [false, true] {
            let rig = rig();
            let change = Change::RegenerateKey;
            let first = rig.approvals.request(change, agent("a1")).unwrap();
            if in_dialog {
                let release = hold_the_store(&rig);
                next_dialog(&rig.shown).answer(ApprovalAnswer::Approve);
                at_the_store(&rig);
                happens(&rig);
                drop(release);
                eventually("the yes ended", || !ids(&rig).is_empty());
            } else {
                let applying = approve(&rig, &first.id);
                happens(&rig);
                let answered = applying.end();
                if blocked {
                    let status = PeerStatus::ListChangedOutside;
                    assert_eq!(answered, Err(NoRequest::Blocked(status)));
                } else {
                    let asked_again = matches!(
                        answered,
                        Ok(Answered::Reasked {
                            now: Moved::Id,
                            again: Ok(_)
                        })
                    );
                    assert!(asked_again, "{answered:?}");
                }
            }
            assert_eq!(new_ids(&rig), 1, "the person's");
            let row = rig.approvals.pending().remove(0);
            assert_eq!(row.kind, Kind::RegenerateKey);
            assert_eq!(
                (row.id == first.id, row.waits_for_ready),
                (blocked, blocked)
            );
        }
    }
}

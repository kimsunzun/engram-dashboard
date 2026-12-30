//! The `phone.*` commands: who may call them, what they answer, and what a phone's own `peer.list` leaves out.
// ADR-0552, ADR-0553

use super::*;

fn add_phone(rig: &Rig, byte: u8, name: &str) {
    run(
        rig,
        PHONE_ADD,
        json!({ "id": id_text(byte), "name": name }),
        &human(),
    )
    .expect("a person's add applies");
}

/// ADR-0553 decision 5: adding, renaming, ignoring and switching access on are for the person at the PC — an agent is refused and ★no request is
///   recorded★; it may list, remove and switch off.
#[test]
fn an_agent_may_only_narrow_who_uses_this_pc_as_a_phone() {
    let rig = rig();
    add_phone(&rig, 0x81, "pixel");
    let taken = run(
        &rig,
        ADD,
        json!({ "id": id_text(0x81), "name": "office" }),
        &agent(),
    )
    .unwrap_err();
    assert!(
        taken.message().contains("already listed"),
        "a phone's key is no PC to ask for"
    );
    rig.ops.with(|state| phone_knock(state, pc(0x82)));
    let before = rig.ops.calls();
    for (name, args) in [
        (PHONE_ADD, json!({ "id": id_text(0x83), "name": "mine" })),
        (PHONE_RENAME, json!({ "name": "pixel", "new_name": "x" })),
        (PHONE_IGNORE, json!({ "id": id_text(0x82) })),
        (PHONE_SET_ACCESS, json!({ "enabled": true })),
    ] {
        let refused = run(&rig, name, args, &agent()).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict, "{name}");
        assert!(refused.message().contains("only the user"), "{name}");
    }
    assert_eq!(rig.ops.calls(), before, "nothing ran");
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["requests"], json!([]), "and nothing was asked");

    let seen = run(&rig, PHONE_LIST, json!({}), &agent()).unwrap();
    assert_eq!(seen["phones"][0]["name"], "pixel");
    let off = run(
        &rig,
        PHONE_SET_ACCESS,
        json!({ "enabled": false }),
        &agent(),
    )
    .unwrap();
    assert_eq!(
        (&off["access"], &off["saved"]),
        (&json!(false), &json!(true))
    );
    let gone = run(&rig, PHONE_REMOVE, json!({ "name": "Pixel" }), &agent()).unwrap();
    assert_eq!(gone["id"], id_text(0x81));
}

/// What a person does from first to last, and what each answer says.
#[test]
fn a_person_adds_renames_and_removes_phones_and_switches_access() {
    let rig = rig();
    rig.ops.with(|state| {
        phone_knock(state, pc(0x81));
        knock(state, pc(0x55));
    });
    let listed = run(&rig, PHONE_LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["access"], false);
    assert_eq!(listed["id"], id_text(0xAA), "what the phone needs");
    assert_eq!(listed["knocks"].as_array().unwrap().len(), 1, "phones only");
    assert_eq!(listed["knocks"][0]["kind"], "phone");
    assert_eq!(listed["knocks"][0]["id"], id_text(0x81));

    let added = run(
        &rig,
        PHONE_ADD,
        json!({ "id": id_text(0x81), "name": " Galaxy S24 " }),
        &human(),
    )
    .unwrap();
    assert_eq!(added["name"], "Galaxy S24");
    assert!(
        added["message"]
            .as_str()
            .unwrap()
            .contains("cannot connect until"),
        "access is still off: {added}"
    );
    let on = run(&rig, PHONE_SET_ACCESS, json!({ "enabled": true }), &human()).unwrap();
    assert_eq!(on["access"], true);
    assert!(
        on["message"].as_str().unwrap().contains("Local network"),
        "no method was on: {on}"
    );
    rig.ops.with(|state| {
        assert!(state.network.lan && state.network.phone_access && !state.network.enabled);
        state.connected_phones.insert(pc(0x81));
    });

    run(
        &rig,
        PHONE_RENAME,
        json!({ "id": id_text(0x81), "new_name": "work" }),
        &human(),
    )
    .unwrap();
    let state = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(state["phone_access"], true);
    assert_eq!(state["phones"][0]["name"], "work");
    assert_eq!(state["phones"][0]["connected"], true);
    assert_eq!(state["knocks"].as_array().unwrap().len(), 1, "the PC's");
    assert_eq!(state["knocks"][0]["kind"], "pc");

    run(&rig, PHONE_REMOVE, json!({ "name": "work" }), &human()).unwrap();
    let missing = run(&rig, PHONE_REMOVE, json!({ "name": "work" }), &human()).unwrap_err();
    assert_eq!(missing.code(), ErrorCode::NotFound);
    for args in [
        json!({}),
        json!({ "name": "a", "id": id_text(0x81) }),
        json!({ "id": "abc" }),
    ] {
        let bad = run(&rig, PHONE_REMOVE, args, &human()).unwrap_err();
        assert_eq!(bad.code(), ErrorCode::InvalidArgument);
    }
}

/// ADR-0552 decision 6: a refused save is said, with what it means after a restart — the phone is out either way.
#[test]
fn a_refused_save_of_a_removal_or_of_access_off_is_said() {
    let rig = rig();
    add_phone(&rig, 0x81, "pixel");
    rig.ops.with(|state| {
        state.network.phone_access = true;
        state.save_fails = true;
    });
    let removed = run(&rig, PHONE_REMOVE, json!({ "name": "pixel" }), &human()).unwrap();
    let off = run(
        &rig,
        PHONE_SET_ACCESS,
        json!({ "enabled": false }),
        &human(),
    )
    .unwrap();
    for answer in [removed, off] {
        assert_eq!(answer["saved"], false, "{answer}");
        let message = answer["message"].as_str().unwrap();
        assert!(
            message.contains("for this run") && message.contains("after a restart"),
            "{message}"
        );
    }
    rig.ops
        .with(|state| assert!(state.phones.is_empty() && !state.network.phone_access));
}

/// `peer.ignore` is open to agents and phones, so it must not reach a phone's row.
#[test]
fn ignoring_a_pc_leaves_a_phones_row_and_the_other_way_round() {
    let rig = rig();
    rig.ops.with(|state| {
        phone_knock(state, pc(0x81));
        knock(state, pc(0x55));
    });
    for (name, id) in [(IGNORE, 0x81), (PHONE_IGNORE, 0x55)] {
        let missing = run(&rig, name, json!({ "id": id_text(id) }), &human()).unwrap_err();
        assert_eq!(missing.code(), ErrorCode::NotFound, "{name}");
    }
    run(&rig, PHONE_IGNORE, json!({ "id": id_text(0x81) }), &human()).unwrap();
    let listed = run(&rig, PHONE_LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["knocks"], json!([]));
}

/// A phone's row shows what the protocol proved, its kind and its ID. A name some device on the network announces for that ID is not taken for the
///   phone's, in `phone.list`, in `peer.list` or in the pushed state.
#[test]
fn a_phone_that_asks_has_no_name_from_the_network() {
    let rig = rig();
    rig.ops.with(|state| {
        phone_knock(state, pc(0x81));
        knock(state, pc(0x55));
        state.nearby = [0x81, 0x55]
            .map(|byte| crate::link::peer::nearby::NearbyPc {
                id: pc(byte),
                name: Some("My phone".to_string()),
                addrs: Vec::new(),
                last_seen: std::time::SystemTime::now(),
            })
            .to_vec();
    });
    let phones = run(&rig, PHONE_LIST, json!({}), &human()).unwrap();
    assert_eq!(phones["knocks"][0]["name"], Value::Null);
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    let pushed = {
        use crate::peer_state::PeerStateSource;
        AppPeerState::new(rig.commands.approvals.clone()).state(Reader::App)
    };
    for knocks in [
        listed["knocks"].clone(),
        serde_json::to_value(pushed.knocks).unwrap(),
    ] {
        for row in knocks.as_array().unwrap() {
            let name = match row["kind"].as_str() {
                Some("phone") => Value::Null,
                _ => json!("My phone"),
            };
            assert_eq!(row["name"], name, "{row}");
        }
        assert_eq!(knocks.as_array().unwrap().len(), 2);
    }
}

/// `peer.list --id` of a listed phone is that phone's row.
#[test]
fn peer_list_narrows_to_a_listed_phone_by_its_id() {
    let rig = rig();
    office(&rig);
    add_phone(&rig, 0x81, "pixel");
    add_phone(&rig, 0x82, "Galaxy S24");
    let one = run(&rig, LIST, json!({ "id": id_text(0x82) }), &human()).unwrap();
    assert_eq!(one["pcs"], json!([]));
    assert_eq!(one["phones"].as_array().unwrap().len(), 1);
    assert_eq!(one["phones"][0]["name"], "Galaxy S24");
    let missing = run(&rig, LIST, json!({ "id": id_text(0x83) }), &human()).unwrap_err();
    assert_eq!(missing.code(), ErrorCode::NotFound);
}

/// "Can connect now" is said only while it is so: the switch, a method and the endpoint, read after the change.
#[test]
fn the_answers_say_what_keeps_the_phones_from_connecting() {
    let rig = rig();
    let on = || {
        let on = run(&rig, PHONE_SET_ACCESS, json!({ "enabled": true }), &human()).unwrap();
        assert_eq!(on["access"], true);
        on["message"].as_str().unwrap().to_string()
    };
    let add = |byte: u8| {
        let args = json!({ "id": id_text(byte), "name": format!("phone {byte}") });
        let added = run(&rig, PHONE_ADD, args, &human()).unwrap();
        added["message"].as_str().unwrap().to_string()
    };
    let now = "can connect now";

    let first = on();
    assert!(first.contains("Local network was turned on"), "{first}");
    assert!(
        first.contains("once this PC's endpoint is up") && !first.contains(now),
        "{first}"
    );
    // Another method on changes nothing about that; with Local network on already there is nothing to tell.
    for (lan, told) in [(false, true), (true, false)] {
        rig.ops.with(|state| {
            state.network.phone_access = false;
            state.network.relay_on = true;
            state.network.lan = lan;
        });
        let said = on();
        assert_eq!(said.contains("Local network was turned on"), told, "{said}");
        assert!(!said.contains("restart"), "no PC was linked: {said}");
    }
    // One endpoint: what ran for the PCs is built anew when Local network goes on, and only then.
    for (lan, told) in [(false, true), (true, false)] {
        rig.ops.with(|state| {
            state.network.enabled = true;
            state.network.phone_access = false;
            state.network.lan = lan;
        });
        let said = on();
        assert_eq!(
            said.contains("the links to other PCs restart"),
            told,
            "{said}"
        );
    }
    rig.ops.with(|state| state.network.enabled = false);
    rig.ops.with(|state| state.network.relay_on = false);
    // On already, and every method was switched off since: it turns nothing on.
    rig.ops.with(|state| state.network.lan = false);
    for said in [on(), add(0x81)] {
        assert!(said.contains("no connection method is on"), "{said}");
        assert!(
            !said.contains("Local network") && !said.contains(now),
            "{said}"
        );
    }
    rig.ops.with(|state| {
        state.network.direct = true;
        state.endpoint = EndpointView::Error(EndpointError::Bind(BindFailure {
            why: "port in use".to_string(),
            port_in_use: None,
        }));
    });
    for said in [on(), add(0x82)] {
        assert!(
            said.contains("port in use") && !said.contains(now),
            "{said}"
        );
    }
    rig.ops
        .with(|state| state.endpoint = EndpointView::Up { addrs: Vec::new() });
    for said in [on(), add(0x83)] {
        assert!(said.contains(now), "{said}");
    }
    rig.ops.with(|state| state.network.phone_access = false);
    let off = add(0x84);
    assert!(
        off.contains("cannot connect until") && !off.contains(now),
        "{off}"
    );
}

/// The relay is asked for only where nothing else reaches this PC from outside.
#[test]
fn the_relay_is_named_only_while_no_method_reaches_outside() {
    let rig = rig();
    let named = |direct: bool, relay_on: bool| {
        rig.ops.with(|state| {
            state.network.phone_access = true;
            state.network.lan = true;
            state.network.direct = direct;
            state.network.relay_on = relay_on;
        });
        let listed = run(&rig, PHONE_LIST, json!({}), &human()).unwrap();
        listed["actions"].to_string().contains("relay server")
    };
    assert!(named(false, false));
    assert!(!named(true, false) && !named(false, true));
}

/// The log says which phone it was, also for a call that named it by its name.
#[test]
fn a_change_is_logged_with_the_phone_it_changed() {
    let rig = rig();
    add_phone(&rig, 0x81, "Galaxy S24");
    let mut out = None;
    // The call site was hit above, outside the capture (`log_capture`, "Observation conditions").
    let logged = crate::log_capture::capture_levels(|| {
        out = Some(run(
            &rig,
            PHONE_REMOVE,
            json!({ "name": "galaxy s24" }),
            &agent(),
        ));
    });
    assert_eq!(out.unwrap().unwrap()["id"], id_text(0x81));
    assert!(
        logged
            .iter()
            .any(|(_, line)| line.contains("phone list change")
                && line.contains(&format!("phone={}", id_text(0x81)))
                && line.contains("command=phone.remove")),
        "{logged:?}"
    );
}

/// ADR-0553 decision 4: a phone reads the list without the open questions, in the rows and in the words.
#[test]
fn a_phones_peer_list_has_no_word_of_the_open_questions() {
    let rig = rig();
    office(&rig);
    run(&rig, SET_NETWORK, json!({ "relay_on": true }), &agent()).unwrap();
    let seen = |caller: &PeerCaller| run(&rig, LIST, json!({ "agents": false }), caller).unwrap();
    assert_eq!(seen(&human())["requests"].as_array().unwrap().len(), 1);
    let phone = seen(&PeerCaller::Phone);
    assert_eq!(phone["requests"], json!([]));
    assert_eq!(phone["pcs"][0]["name"], "office", "the rest is there");
    assert!(!phone["actions"].to_string().contains("request"), "{phone}");

    let pushed = |reader| {
        use crate::peer_state::PeerStateSource;
        AppPeerState::new(rig.commands.approvals.clone()).state(reader)
    };
    assert_eq!(pushed(Reader::App).requests.len(), 1);
    assert!(pushed(Reader::Phone).requests.is_empty());
    assert_eq!(pushed(Reader::Phone).pcs.len(), 1);

    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    assert_eq!(seen(&PeerCaller::Phone)["actions"], json!([]));
}

/// The first `phone.*` call of a fresh PC makes its identity, as `peer.*` does — the phone needs the ID.
#[test]
fn the_first_phone_command_of_a_fresh_pc_makes_its_id() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::NoIdentityYet;
        state.id = None;
    });
    run(&rig, PHONE_SET_ACCESS, json!({ "enabled": true }), &human()).unwrap();
    assert_eq!(rig.ops.calls(), ["ensureIdentity", "phonesOn"]);
    let listed = run(&rig, PHONE_LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["id"], id_text(0xAA));
}

/// ADR-0586 decision 1: `blocked` is only for a state that blocks. A PC whose first key could not be made is none — its page says no state for it.
#[test]
fn a_change_before_the_first_id_is_refused_but_not_as_blocked() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::NoIdentityYet;
        state.id = None;
        state.no_first_key = true;
    });
    let refused = run(
        &rig,
        PHONE_SET_ACCESS,
        json!({ "enabled": false }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert_eq!(args_of(&refused), Value::Null);
    assert!(
        refused.message().contains("no ID yet"),
        "{}",
        refused.message()
    );
}

//! The `peer.*` commands through the same order `call_daemon_command` drives them (argument check → approval gate → handler, first poll
//!   only), over fake trust operations, a fake dialog and a manual clock. The typed caller from the real entrances is pinned in
//!   `control::commands`' tests.

use std::sync::mpsc::Receiver;

use engram_dashboard_command::lint_spec;
use engram_dashboard_transport::testing::ManualClock;
use futures_util::FutureExt as _;
use serde_json::{json, Value};

use super::*;
use crate::ask_user::fakes::{eventually, FakeApp, FakeDialogs, FakeLanguage, Shown};
use crate::link::peer::identity::Unreadable;
use crate::link::peer::runtime::BindFailure;
use crate::link::peer::testing::{knock, not_started, pc, phone_knock, source, FakeOps};
use crate::link::peer::trusted::{BadValue, ListRefusal, NetworkSettings};

mod phones;

struct Rig {
    commands: PeerCommands,
    ops: Arc<FakeOps>,
    app: Arc<FakeApp>,
    _shown: Receiver<Shown>,
}

fn rig() -> Rig {
    let ops = Arc::new(FakeOps::default());
    let (dialogs, shown) = FakeDialogs::new();
    // The app's UI is built, so no dialog opens — these tests answer by command.
    let app = Arc::new(FakeApp::default());
    app.set_present(true);
    let approvals = Approvals::start(
        source(ops.clone()),
        dialogs,
        app.clone(),
        Arc::new(FakeLanguage::default()),
        Arc::new(ManualClock::new()),
        &crate::ask_user::fakes::runtime(),
    );
    Rig {
        commands: PeerCommands::new(approvals),
        ops,
        app,
        _shown: shown,
    }
}

fn human() -> PeerCaller {
    PeerCaller::Human
}

fn agent() -> PeerCaller {
    PeerCaller::Agent(Requester {
        id: "6f1c2a90-0000-4000-8000-000000000001".to_string(),
        name: Some("lead".to_string()),
    })
}

/// What `call_daemon_command` does for a `peer.*` name: argument check, gate, then the handler — which must finish on its first poll.
fn run(rig: &Rig, name: &str, args: Value, caller: &PeerCaller) -> Result<Value, CommandError> {
    let mut args = args;
    rig.commands.check_args(name, &args, caller)?;
    match rig.commands.call(name, &mut args, caller)? {
        PeerCall::Answered(answer) => Ok(answer),
        PeerCall::Run(future) => future
            .now_or_never()
            .expect("a peer.* handler finishes on its first poll"),
    }
}

fn id_text(byte: u8) -> String {
    pc(byte).to_text()
}

fn office(rig: &Rig) {
    run(
        rig,
        ADD,
        json!({ "id": id_text(0x11), "name": "office" }),
        &human(),
    )
    .expect("a human's add applies");
}

#[test]
fn the_table_declares_every_peer_command_and_each_declaration_lints() {
    let rig = rig();
    let mut names: Vec<&str> = rig.commands.specs().map(|spec| spec.name).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "peer.add",
            "peer.approve",
            "peer.deny",
            "peer.edit",
            "peer.ignore",
            "peer.list",
            "peer.redial",
            "peer.regenerateKey",
            "peer.remove",
            "peer.setNetwork",
            "phone.add",
            "phone.ignore",
            "phone.list",
            "phone.remove",
            "phone.rename",
            "phone.setAccess"
        ]
    );
    for spec in COMMAND_SPECS {
        lint_spec(spec).unwrap_or_else(|e| panic!("{}: {e}", spec.name));
    }
}

/// ADR-0394 d1: a human's gated call applies at once.
#[test]
fn a_human_add_applies_at_once() {
    let rig = rig();
    let answer = run(
        &rig,
        ADD,
        json!({ "id": id_text(0x11), "name": "office", "address": "192.168.0.7:47120" }),
        &human(),
    )
    .unwrap();
    assert_eq!(answer["outcome"], "applied");
    assert_eq!(rig.ops.calls(), ["add office"]);
    let added = rig.ops.state.lock().unwrap().peers[0].clone();
    assert_eq!(added.address, Some("192.168.0.7:47120".parse().unwrap()));
}

/// ADR-0394 d1 · d4: an agent's gated call records a request and is answered at once — nothing applied.
#[test]
fn an_agents_gated_calls_only_request_and_return_at_once() {
    let rig = rig();
    office(&rig);
    for (name, args) in [
        (ADD, json!({ "id": id_text(0x22), "name": "laptop" })),
        (SET_NETWORK, json!({ "relay_on": true })),
        (REGENERATE_KEY, json!({})),
        (EDIT, json!({ "name": "office", "new_name": "work" })),
    ] {
        let answer = run(&rig, name, args, &agent()).unwrap();
        assert_eq!(answer["outcome"], "requested", "{name}: {answer}");
        let request = answer["request"].as_str().expect("a request id");
        assert!(
            answer["message"].as_str().unwrap().starts_with(&format!(
                "requested — waiting for the user's approval (request {request})"
            )),
            "{answer}"
        );
        // It can go without an answer (`approvals.rs`).
        let message = answer["message"].as_str().unwrap();
        assert!(message.contains("when it expires"), "{answer}");
        assert!(message.contains("the user stops your requests"), "{answer}");
        assert_eq!(
            message.contains("already has the values"),
            name == EDIT,
            "{answer}"
        );
    }
    let missing = run(&rig, APPROVE, json!({ "request": "none" }), &human()).unwrap_err();
    assert!(
        missing
            .message()
            .contains("the user stopped that agent's requests"),
        "{}",
        missing.message()
    );
    assert_eq!(
        rig.ops.calls(),
        ["add office"],
        "nothing an agent asked for was applied"
    );
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    let kinds: Vec<&str> = listed["requests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["add", "setNetwork", "regenerateKey", "rename"]);
    // Quoted as the dialog quotes it (ADR-0394 d6).
    assert_eq!(listed["requests"][0]["agent_name"], "\"lead\"");
}

/// ADR-0468 d2: `peer.list` marks the one request the app shows as its popup — the oldest of two kinds never shown before; the other
///   waits for the slot.
#[test]
fn peer_list_marks_the_request_the_app_shows() {
    let rig = rig();
    office(&rig);
    // Both are open before the app picker's first pick: it reads the route as off until then.
    rig.app.gone_for_the_app_picker(true);
    run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap();
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x22), "name": "laptop" }),
        &agent(),
    )
    .unwrap();
    rig.app.gone_for_the_app_picker(false);
    rig.commands.approvals.route_changed();
    let popups = || -> Vec<(String, bool)> {
        run(&rig, LIST, json!({}), &agent()).unwrap()["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                (
                    row["kind"].as_str().unwrap().to_string(),
                    row["popup"].as_bool().unwrap(),
                )
            })
            .collect()
    };
    eventually("a row became the popup", || {
        popups().iter().any(|(_, popup)| *popup)
    });
    assert_eq!(
        popups(),
        [
            ("regenerateKey".to_string(), true),
            ("add".to_string(), false)
        ]
    );
}

/// ADR-0394 d1: an address edit and a removal are open to agents.
#[test]
fn an_agents_address_edit_and_removal_apply() {
    let rig = rig();
    office(&rig);
    let edited = run(
        &rig,
        EDIT,
        json!({ "name": "OFFICE", "address": "10.0.0.9:5000" }),
        &agent(),
    )
    .unwrap();
    assert_eq!(edited["outcome"], "applied");
    let removed = run(&rig, REMOVE, json!({ "id": id_text(0x11) }), &agent()).unwrap();
    assert_eq!(removed["saved"], true);
    assert_eq!(removed["name"], "office");
    assert_eq!(
        rig.ops.calls(),
        vec![
            "add office".to_string(),
            format!("edit {}", pc(0x11)),
            format!("remove {}", pc(0x11))
        ]
    );
}

/// ADR-0394 d1: the name a PC has already is no rename — with an address the call is an address edit, alone it changes nothing, and neither
///   asks. A person's edit that repeats the name keeps succeeding (the edit dialog sends an applied name again).
#[test]
fn an_agents_edit_to_the_listed_name_is_no_rename() {
    let rig = rig();
    office(&rig);
    let edited = run(
        &rig,
        EDIT,
        json!({ "name": "office", "new_name": " office ", "address": "10.0.0.9:5000" }),
        &agent(),
    )
    .unwrap();
    assert_eq!(edited["outcome"], "applied");
    let same = json!({ "id": id_text(0x11), "new_name": "office" });
    let refused = run(&rig, EDIT, same.clone(), &agent()).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidArgument);
    assert!(
        refused.message().starts_with("nothing to change"),
        "{}",
        refused.message()
    );
    assert_eq!(
        run(&rig, EDIT, same, &human()).unwrap()["outcome"],
        "applied"
    );
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["requests"], json!([]));
    assert_eq!(listed["pcs"][0]["address"], "10.0.0.9:5000");
    // Another letter case is another name.
    let cased = json!({ "id": id_text(0x11), "new_name": "Office" });
    let asked = run(&rig, EDIT, cased, &agent()).unwrap();
    assert_eq!(asked["outcome"], "requested");
}

/// ADR-0394 d1: a person renames the PC after the gate let the agent's edit through and before the handler ran — the agent's old name must not
///   come back without a question.
#[test]
fn an_agents_edit_let_through_does_not_undo_a_rename_made_meanwhile() {
    let rig = rig();
    office(&rig);
    let mut args = json!({ "id": id_text(0x11), "new_name": "office", "address": "10.0.0.9:5000" });
    let PeerCall::Run(handler) = rig.commands.call(EDIT, &mut args, &agent()).unwrap() else {
        panic!("answered without the handler");
    };
    rig.ops
        .with(|state| state.peers[0].name = "work".to_string());
    let edited = handler.now_or_never().expect("one poll").unwrap();
    assert_eq!(edited["outcome"], "applied");
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["pcs"][0]["name"], "work");
    assert_eq!(listed["pcs"][0]["address"], "10.0.0.9:5000");
}

/// ADR-0394 d1 · d7: approving and denying are human-only.
#[test]
fn an_agent_cannot_approve_or_deny() {
    let rig = rig();
    let request = run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    for name in [APPROVE, DENY] {
        let refused = run(&rig, name, json!({ "request": request }), &agent()).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict, "{name}");
        assert!(
            refused
                .message()
                .starts_with("only a human answers a request"),
            "{}",
            refused.message()
        );
    }
    assert!(rig.ops.calls().is_empty());
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    assert_eq!(
        listed["requests"].as_array().unwrap().len(),
        1,
        "still waiting"
    );
}

#[test]
fn a_human_approves_by_request_id_once() {
    let rig = rig();
    let request = run(
        &rig,
        ADD,
        json!({ "id": id_text(0x22), "name": "laptop" }),
        &agent(),
    )
    .unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    let approved = run(&rig, APPROVE, json!({ "request": request }), &human()).unwrap();
    assert_eq!(approved["outcome"], "applied");
    assert_eq!(rig.ops.calls(), ["add laptop"]);
    let again = run(&rig, APPROVE, json!({ "request": request }), &human()).unwrap_err();
    assert_eq!(again.code(), ErrorCode::NotFound, "{}", again.message());
}

#[test]
fn a_human_deny_with_stop_asking_refuses_that_agents_later_requests() {
    let rig = rig();
    let request = run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    let denied = run(
        &rig,
        DENY,
        json!({ "request": request, "stop_asking": true }),
        &human(),
    )
    .unwrap();
    assert_eq!(denied["outcome"], "denied");
    let refused = run(&rig, SET_NETWORK, json!({ "lan": false }), &agent()).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert!(
        refused.message().contains("until the daemon restarts"),
        "{}",
        refused.message()
    );
    assert!(rig.ops.calls().is_empty());
}

#[test]
fn a_ninth_agent_request_is_refused_with_a_hint_to_ask_the_user() {
    let rig = rig();
    for byte in 1..=MAX_PENDING as u8 {
        run(
            &rig,
            ADD,
            json!({ "id": id_text(byte), "name": format!("pc{byte}") }),
            &agent(),
        )
        .unwrap();
    }
    let refused = run(
        &rig,
        ADD,
        json!({ "id": id_text(0x40), "name": "pc40" }),
        &agent(),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert!(
        refused.message().contains("ask the user"),
        "{}",
        refused.message()
    );
}

/// ADR-0390 d4: the removal holds for the run even when the save is refused — and the answer says so.
#[test]
fn remove_reports_a_refused_save_and_the_removal_holds() {
    let rig = rig();
    office(&rig);
    rig.ops.with(|state| state.save_fails = true);
    let removed = run(&rig, REMOVE, json!({ "name": "office" }), &agent()).unwrap();
    assert_eq!(removed["saved"], false);
    let message = removed["message"].as_str().unwrap();
    assert!(
        message.contains("could not be saved (the disk is full)"),
        "{message}"
    );
    assert!(rig.ops.state.lock().unwrap().peers.is_empty(), "revoked");
}

#[test]
fn a_pc_is_named_by_exactly_one_of_name_and_id_and_a_miss_names_candidates() {
    let rig = rig();
    office(&rig);
    let both = run(
        &rig,
        REMOVE,
        json!({ "name": "office", "id": id_text(0x11) }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(both.code(), ErrorCode::InvalidArgument);
    let neither = run(&rig, REMOVE, json!({}), &human()).unwrap_err();
    assert_eq!(neither.code(), ErrorCode::InvalidArgument);
    let missing = run(&rig, REMOVE, json!({ "name": "home" }), &human()).unwrap_err();
    assert_eq!(missing.code(), ErrorCode::NotFound);
    assert!(
        missing.message().ends_with("candidates: \"office\""),
        "{}",
        missing.message()
    );
}

#[test]
fn add_refuses_what_it_can_tell_is_wrong() {
    let rig = rig();
    office(&rig);
    let cases = [
        (
            json!({ "id": "not-an-id", "name": "x" }),
            ErrorCode::InvalidArgument,
            "id:",
        ),
        (
            json!({ "id": id_text(0xAA), "name": "me" }),
            ErrorCode::InvalidArgument,
            "this PC's own ID",
        ),
        (
            json!({ "id": id_text(0x33), "name": "a@b" }),
            ErrorCode::InvalidArgument,
            "name:",
        ),
        (
            json!({ "id": id_text(0x33), "name": "Office" }),
            ErrorCode::Conflict,
            "already used",
        ),
        (
            json!({ "id": id_text(0x11), "name": "other" }),
            ErrorCode::Conflict,
            "already trusted",
        ),
        (
            json!({ "id": id_text(0x33), "name": "x", "address": "nowhere" }),
            ErrorCode::InvalidArgument,
            "address:",
        ),
    ];
    for (args, code, wording) in cases {
        for caller in [human(), agent()] {
            let refused = run(&rig, ADD, args.clone(), &caller).unwrap_err();
            assert_eq!(refused.code(), code, "{args} {caller:?}");
            assert!(
                refused.message().contains(wording),
                "{args}: {}",
                refused.message()
            );
        }
    }
    let unknown_field = run(
        &rig,
        ADD,
        json!({ "id": id_text(0x33), "nmae": "x" }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(
        unknown_field.code(),
        ErrorCode::InvalidArgument,
        "the entrance check runs first"
    );
    assert_eq!(rig.ops.calls(), ["add office"]);
}

#[test]
fn set_network_replaces_only_the_given_fields() {
    let rig = rig();
    run(
        &rig,
        SET_NETWORK,
        json!({ "port": "5000", "lan": true }),
        &human(),
    )
    .unwrap();
    let network = rig.ops.state.lock().unwrap().network.clone();
    assert_eq!(network.port, Some(5000));
    assert!(network.lan);
    assert_eq!(network.relay, Helper::Default, "kept");
    run(
        &rig,
        SET_NETWORK,
        json!({ "port": "default", "relay": "https://relay.example.com" }),
        &human(),
    )
    .unwrap();
    let network = rig.ops.state.lock().unwrap().network.clone();
    assert_eq!(network.port, None);
    assert_eq!(
        network.relay,
        Helper::Url("https://relay.example.com".to_string())
    );
    assert!(network.lan, "kept");
    for args in [
        json!({}),
        json!({ "port": "0" }),
        json!({ "relay": "ftp://x" }),
        json!({ "relay": "none" }),
        json!({ "address_lookup": "none" }),
        json!({ "lan_name": "two words" }),
        json!({ "lan_name": "" }),
    ] {
        let refused = run(&rig, SET_NETWORK, args.clone(), &human()).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{args}");
    }
}

#[test]
fn regenerate_answers_the_new_id_and_says_every_pc_must_pair_again() {
    let rig = rig();
    let answer = run(&rig, REGENERATE_KEY, json!({}), &human()).unwrap();
    assert_eq!(answer["outcome"], "applied");
    assert_eq!(answer["id"], id_text(0xBB));
    let message = answer["message"].as_str().unwrap();
    assert!(message.contains(&pc(0xBB).grouped()), "{message}");
    assert!(
        message.contains("Every other PC must remove this PC's old ID"),
        "{message}"
    );
    assert!(
        message.contains("The trusted list and the network settings stay as they were"),
        "{message}"
    );
    assert!(!message.contains("accept"), "{message}");
}

/// ADR-0585 decision 3: a new key whose list is not in use says so, with the reason when it could not be written — the person's own call and an
///   approved agent request alike. The new ID is answered all the same.
#[test]
fn a_new_key_answer_says_when_the_trusted_list_is_not_in_use() {
    for (unverified, says) in [
        (
            false,
            "could not be signed with the new key (the disk is full)",
        ),
        (true, "until a human accepts the trusted list"),
    ] {
        for asked in [false, true] {
            if asked && unverified {
                // Nobody can approve it then (ADR-0586 decision 6).
                continue;
            }
            let rig = rig();
            rig.ops.with(|state| {
                state.save_fails = true;
                if unverified {
                    state.status = PeerStatus::ListChangedOutside;
                }
            });
            let answer = if asked {
                let request = run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap();
                let request = request["request"].clone();
                run(&rig, APPROVE, json!({ "request": request }), &human()).unwrap()
            } else {
                run(&rig, REGENERATE_KEY, json!({}), &human()).unwrap()
            };
            assert_eq!(answer["outcome"], "applied");
            assert_eq!(answer["id"], id_text(0xBB));
            let message = answer["message"].as_str().unwrap();
            assert!(message.contains(says), "{message}");
            assert!(
                message.contains("peer links stay off") || message.contains("Peer links stay off"),
                "{message}"
            );
            assert!(!message.contains("stay as they were"), "{message}");
        }
    }
}

/// T-221: every answer that carries a new ID names how it was made — `new_key` or `fresh` — whatever was pressed: the direct
///   [Make a new ID key…] the daemon turns into a fresh start while the adopt question is open, the adopt request's start fresh, and an
///   approved agent request.
#[test]
fn a_new_id_answer_names_the_operation_performed() {
    let rig = rig();
    let direct = run(&rig, REGENERATE_KEY, json!({}), &human()).unwrap();
    assert_eq!(direct["id_change"], "new_key");
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    let turned = run(&rig, REGENERATE_KEY, json!({}), &human()).unwrap();
    assert_eq!(turned["id"], id_text(0xDD));
    assert_eq!(turned["id_change"], "fresh");

    let request = run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap();
    assert_eq!(request["outcome"], "requested");
    assert_eq!(request["id_change"], Value::Null);
    let request = request["request"].clone();
    let approved = run(&rig, APPROVE, json!({ "request": request }), &human()).unwrap();
    assert_eq!(approved["id_change"], "new_key");

    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    rig.commands.approvals.sync_state(&rig.ops.snapshot());
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    let adopt = listed["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "adopt")
        .expect("the adopt request")["request"]
        .clone();
    let fresh = run(
        &rig,
        APPROVE,
        json!({ "request": adopt, "start_fresh": true }),
        &human(),
    )
    .unwrap();
    assert_eq!(fresh["id_change"], "fresh");
    let adopted = {
        rig.ops.with(|state| {
            state.status = PeerStatus::AdoptOrFresh {
                machines: vec!["m".to_string()],
            }
        });
        rig.commands.approvals.sync_state(&rig.ops.snapshot());
        let listed = run(&rig, LIST, json!({}), &human()).unwrap();
        let adopt = listed["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["kind"] == "adopt")
            .expect("the adopt request")["request"]
            .clone();
        run(&rig, APPROVE, json!({ "request": adopt }), &human()).unwrap()
    };
    assert_eq!(
        adopted["id_change"],
        Value::Null,
        "an adopt makes no new ID"
    );
}

/// T-221: an approval of a new-key request asked while this PC had another ID is refused (CONFLICT), applies nothing, and the
///   refusal names the request it is asked again as.
#[test]
fn approving_a_new_key_request_asked_under_another_id_asks_it_again() {
    let rig = rig();
    let request = run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    run(&rig, REGENERATE_KEY, json!({}), &human()).unwrap();
    let made = rig.ops.calls();
    let refused = run(&rig, APPROVE, json!({ "request": request }), &human()).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    let rows = listed["requests"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["kind"], "regenerateKey");
    let again = rows[0]["request"].as_str().unwrap();
    assert_ne!(again, request);
    let message = refused.message();
    assert!(message.starts_with("nothing was changed"), "{message}");
    assert!(
        message.contains(&format!("asked again as request {again}")),
        "{message}"
    );
    assert_eq!(
        args_of(&refused),
        json!({ "reason": "reasked", "reask": "asked", "request": again })
    );
    assert_eq!(rig.ops.calls(), made, "no second new ID");
}

/// The refusal's arguments as one value — `null` when it carries none.
fn args_of(e: &CommandError) -> Value {
    e.args().cloned().map_or(Value::Null, Value::Object)
}

/// ADR-0519: each re-ask outcome is a reason a reader can word — the request asked again, the same change already waiting, or not
///   asked again (no request id then).
#[test]
fn a_re_ask_refusal_names_its_outcome_and_the_request() {
    let asked = |existing| {
        Ok(Requested {
            id: "r7".to_string(),
            existing,
            waits_for_ready: false,
        })
    };
    assert_eq!(
        args_of(&reasked(Moved::Id, asked(false))),
        json!({ "reason": "reasked", "reask": "asked", "request": "r7" })
    );
    assert_eq!(
        args_of(&reasked(Moved::Network, asked(true))),
        json!({ "reason": "reasked", "reask": "pending", "request": "r7" })
    );
    let not_asked = reasked(Moved::Id, Err(Refusal::Full));
    assert_eq!(not_asked.code(), ErrorCode::Conflict);
    assert_eq!(
        args_of(&not_asked),
        json!({ "reason": "reasked", "reask": "not_asked" })
    );
}

/// ADR-0519: an apply failure's own reason gives way — a used-up approval is what a reader words, not the link it found down.
#[test]
fn applied_failed_replaces_the_failures_own_reason() {
    for kind in [NotRunning::Off, NotRunning::Down, NotRunning::Stopping] {
        let e = applied_failed(PeerError::NotRunning(kind));
        assert_eq!(e.code(), ErrorCode::Conflict, "{kind:?}");
        assert_eq!(
            args_of(&e),
            json!({ "reason": "applied_failed" }),
            "{kind:?}"
        );
    }
}

/// ADR-0519: an approval used up whose apply failed says so in its reason, on whatever code the failure has — here a PC removed
///   meanwhile (NOT_FOUND). A turn-on whose methods moved since it was asked did not fail: it is asked again, and the answer names it.
#[test]
fn an_approval_whose_apply_failed_carries_that_reason_on_its_own_code() {
    let rig = rig();
    office(&rig);
    let rename = run(
        &rig,
        EDIT,
        json!({ "name": "office", "new_name": "work" }),
        &agent(),
    )
    .unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    run(&rig, REMOVE, json!({ "name": "office" }), &human()).unwrap();
    let failed = run(&rig, APPROVE, json!({ "request": rename }), &human()).unwrap_err();
    assert_eq!(failed.code(), ErrorCode::NotFound);
    assert_eq!(args_of(&failed), json!({ "reason": "applied_failed" }));

    let turn_on = run(&rig, SET_NETWORK, json!({ "enabled": true }), &agent()).unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    rig.ops.with(|state| state.network.lookup_on = true);
    let moved = run(&rig, APPROVE, json!({ "request": turn_on }), &human()).unwrap_err();
    assert_eq!(moved.code(), ErrorCode::Conflict);
    let args = args_of(&moved);
    assert_eq!(
        (&args["reason"], &args["reask"]),
        (&json!("reasked"), &json!("asked"))
    );
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["requests"][0]["request"], args["request"]);
}

/// T18: one query for the area; the filter narrows it to one PC.
#[test]
fn peer_list_answers_the_whole_area_and_narrows_to_one_pc() {
    let rig = rig();
    office(&rig);
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x22), "name": "laptop" }),
        &human(),
    )
    .unwrap();
    rig.ops.with(|state| knock(state, pc(0x55)));
    run(&rig, SET_NETWORK, json!({ "relay_on": true }), &agent()).unwrap();

    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    let keys: Vec<&str> = listed
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let mut keys = keys;
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "actions",
            "addresses",
            "endpoint",
            "endpoint_error",
            "endpoint_reason",
            "id",
            "knocks",
            "name",
            "nearby",
            "network",
            "pcs",
            "phone_access",
            "phones",
            "reason",
            "requests",
            "retrying",
            "state"
        ]
    );
    assert_eq!(listed["state"], "ready");
    assert_eq!(listed["reason"], Value::Null);
    assert_eq!(listed["id"], id_text(0xAA));
    assert_eq!(listed["endpoint"], "off");
    assert_eq!(listed["network"]["relay"], "default");
    assert_eq!(listed["pcs"].as_array().unwrap().len(), 2);
    assert_eq!(listed["pcs"][0]["online"], "offline");
    assert_eq!(listed["knocks"][0]["id"], id_text(0x55));
    assert_eq!(listed["requests"][0]["kind"], "setNetwork");
    let actions: Vec<&str> = listed["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert!(
        actions
            .iter()
            .any(|a| a.contains("owner confirms its ID another way")),
        "{actions:?}"
    );
    assert!(
        actions
            .iter()
            .any(|a| a.starts_with("1 request(s) from agents wait")),
        "{actions:?}"
    );

    let one = run(&rig, LIST, json!({ "name": "Laptop" }), &agent()).unwrap();
    assert_eq!(one["pcs"].as_array().unwrap().len(), 1);
    assert_eq!(one["pcs"][0]["name"], "laptop");
    assert!(one["knocks"].as_array().unwrap().is_empty());
    let missing = run(&rig, LIST, json!({ "id": id_text(0x77) }), &agent()).unwrap_err();
    assert_eq!(missing.code(), ErrorCode::NotFound);
}

/// Every state that needs a human shows in `peer.list` with the command that resolves it.
#[test]
fn peer_list_names_each_state_that_needs_a_human() {
    let rig = rig();
    let cases: [(PeerStatus, &str, &str); 4] = [
        (
            PeerStatus::KeyUnreadable(Unreadable::MissingUnderList),
            "key_unreadable",
            "peer.regenerateKey",
        ),
        (
            PeerStatus::ListChangedOutside,
            "list_changed_outside",
            "accepts the trusted list",
        ),
        (
            PeerStatus::AdoptOrFresh {
                machines: vec!["m".to_string()],
            },
            "adopt_or_fresh",
            "found under another machine id",
        ),
        (
            PeerStatus::IdentityInUse,
            "identity_in_use",
            "stop that copy",
        ),
    ];
    for (status, word, action) in cases {
        rig.ops.with(|state| state.status = status.clone());
        let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
        assert_eq!(listed["state"], word);
        assert_eq!(listed["reason"], status.to_string());
        assert!(
            listed["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a.as_str().unwrap().contains(action)),
            "{word}: {}",
            listed["actions"]
        );
    }
    rig.ops.with(|state| {
        state.status = PeerStatus::Ready;
        let bad = BadValue::new(Field::AddressLookup, "bad host");
        state.endpoint = EndpointView::Error(EndpointError::HelperRefused(bad));
    });
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    assert_eq!(listed["endpoint"], "error");
    assert!(listed["endpoint_error"]
        .as_str()
        .unwrap()
        .contains("bad host"));
    assert!(listed["actions"][0]
        .as_str()
        .unwrap()
        .contains("peer.setNetwork"));
}

#[test]
fn my_addresses_show_a_bound_address_as_is() {
    let rig = rig();
    rig.ops.with(|state| {
        state.endpoint = EndpointView::Up {
            addrs: vec![
                "127.0.0.1:47121".parse().unwrap(),
                "127.0.0.1:47121".parse().unwrap(),
            ],
        }
    });
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    assert_eq!(listed["addresses"], json!(["127.0.0.1:47121"]));
    assert_eq!(listed["endpoint"], "up");
}

#[test]
fn before_the_peer_link_starts_list_says_so_and_changes_are_refused() {
    let (dialogs, _shown) = FakeDialogs::new();
    let app = Arc::new(FakeApp::default());
    let approvals = Approvals::start(
        not_started(),
        dialogs,
        app.clone(),
        Arc::new(FakeLanguage::default()),
        Arc::new(ManualClock::new()),
        &crate::ask_user::fakes::runtime(),
    );
    let rig = Rig {
        commands: PeerCommands::new(approvals),
        ops: Arc::new(FakeOps::default()),
        app,
        _shown,
    };
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["state"], "not_started");
    // ADR-0550: which PCs are listed is not known, which the app must not read as "none".
    use crate::peer_state::PeerStateSource as _;
    assert_eq!(
        AppPeerState::new(rig.commands.approvals.clone()).agents(),
        None
    );
    for (name, args) in [
        (ADD, json!({ "id": id_text(1), "name": "x" })),
        (REGENERATE_KEY, json!({})),
    ] {
        for caller in [human(), agent()] {
            let refused = run(&rig, name, args.clone(), &caller).unwrap_err();
            assert_eq!(refused.code(), ErrorCode::Conflict, "{name}");
            assert!(refused
                .message()
                .starts_with("the peer link is not running"));
            assert_eq!(
                args_of(&refused),
                json!({ "reason": "link_down" }),
                "{name}"
            );
        }
    }
    // A request recorded before the link landed cannot be approved yet — the same refusal, and it stays.
    let waiting = rig
        .commands
        .approvals
        .request(
            Change::RegenerateKey,
            Requester {
                id: "a1".to_string(),
                name: None,
            },
        )
        .unwrap();
    let refused = run(&rig, APPROVE, json!({ "request": waiting.id }), &human()).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert!(refused
        .message()
        .starts_with("the peer link is not running"));
    assert_eq!(args_of(&refused), json!({ "reason": "link_down" }));
}

/// ADR-0394 d1 (B1): every declared name has an agent rule — a name without one would be refused for agents, and this pins that none
///   is missing.
#[test]
fn every_declared_name_has_an_agent_rule() {
    for spec in COMMAND_SPECS {
        assert!(
            agent_policy(spec.name).is_some(),
            "{} has no agent rule",
            spec.name
        );
    }
    assert_eq!(
        agent_policy("peer.somethingNew"),
        None,
        "an unknown name is not open"
    );
}

/// ADR-0389 d3: the first `peer.*` call of a PC without an identity makes it — `peer.list` then shows an ID to pair with.
#[test]
fn the_first_peer_call_creates_this_pcs_identity() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::NoIdentityYet;
        state.id = None;
    });
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    assert_eq!(listed["state"], "ready");
    assert_eq!(listed["id"], id_text(0xAA));
    assert_eq!(rig.ops.calls(), ["ensureIdentity"]);
    run(&rig, LIST, json!({}), &agent()).unwrap();
    assert_eq!(rig.ops.calls(), ["ensureIdentity"], "made once");
}

/// A PC that only knocked can be looked at by its ID.
#[test]
fn peer_list_by_id_finds_a_pc_that_only_knocked() {
    let rig = rig();
    rig.ops.with(|state| knock(state, pc(0x55)));
    let one = run(&rig, LIST, json!({ "id": id_text(0x55) }), &agent()).unwrap();
    assert_eq!(one["knocks"][0]["id"], id_text(0x55));
    assert!(one["pcs"].as_array().unwrap().is_empty());
}

/// The adopt request's third answer through the command: `peer.approve --start_fresh true`; on any other request it is refused and the
///   request stays.
#[test]
fn approve_with_start_fresh_answers_the_adopt_request() {
    let rig = rig();
    let request = run(
        &rig,
        ADD,
        json!({ "id": id_text(0x22), "name": "laptop" }),
        &agent(),
    )
    .unwrap()["request"]
        .as_str()
        .unwrap()
        .to_string();
    let refused = run(
        &rig,
        APPROVE,
        json!({ "request": request, "start_fresh": true }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidArgument);
    rig.ops.with(|state| {
        state.status = PeerStatus::AdoptOrFresh {
            machines: vec!["m".to_string()],
        }
    });
    rig.commands.approvals.sync_state(&rig.ops.snapshot());
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    let adopt = listed["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["kind"] == "adopt")
        .expect("the adopt request")["request"]
        .as_str()
        .unwrap()
        .to_string();
    let actions = listed["actions"].to_string();
    assert!(
        actions.contains(&format!("answers request {adopt}")),
        "{actions}"
    );
    let fresh = run(
        &rig,
        APPROVE,
        json!({ "request": adopt, "start_fresh": true }),
        &human(),
    )
    .unwrap();
    assert_eq!(fresh["id"], id_text(0xDD));
    assert!(rig.ops.calls().contains(&"startFresh".to_string()));
}

/// ADR-0586 d3: the row and `actions` say which of the two a question put off is; it stays listed and named either way.
#[test]
fn a_question_put_off_is_listed_with_its_word_and_actions_say_so() {
    let adopt = PeerStatus::AdoptOrFresh {
        machines: vec!["m".to_string()],
    };
    for (status, no, outcome, word, says) in [
        (
            PeerStatus::ListChangedOutside,
            json!({}),
            "put_off",
            "later",
            "after about 10 minutes",
        ),
        (
            PeerStatus::ListChangedOutside,
            json!({ "stop_asking": true }),
            "denied",
            "run",
            "until the daemon restarts",
        ),
        (
            adopt,
            json!({}),
            "denied",
            "run",
            "until the daemon restarts",
        ),
    ] {
        let rig = rig();
        rig.ops.with(|state| state.status = status.clone());
        rig.commands.approvals.sync();
        let listed = || run(&rig, LIST, json!({}), &human()).unwrap();
        let request = listed()["requests"][0]["request"].clone();
        assert_eq!(listed()["requests"][0]["put_off"], Value::Null);
        assert!(!listed()["actions"]
            .to_string()
            .contains("put the question off"));

        let mut args = no;
        args["request"] = request.clone();
        let answer = run(&rig, DENY, args, &human()).unwrap();
        assert_eq!(answer["outcome"], outcome);
        assert!(
            answer["message"].as_str().unwrap().contains(says),
            "{answer}"
        );
        let row = &listed()["requests"][0];
        assert_eq!((&row["request"], &row["put_off"]), (&request, &json!(word)));
        let actions = listed()["actions"].to_string();
        assert!(actions.contains("put the question off"), "{actions}");
        assert!(actions.contains(says), "{actions}");
        assert!(actions.contains(request.as_str().unwrap()), "{actions}");
    }
}

/// ADR-0586 d6: an agent hears that its request waits for the state, `peer.list` says so, and an approval is refused for the state with the request
///   still there.
#[test]
fn a_request_the_state_blocks_is_said_to_wait_for_it() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.commands.approvals.sync();
    let asked = run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap();
    assert_eq!(asked["outcome"], "requested");
    let message = asked["message"].as_str().unwrap();
    assert!(
        message.contains("once the peer state is ready"),
        "{message}"
    );
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    let row = &listed["requests"][1];
    assert_eq!(
        (&row["request"], &row["waits_for_ready"]),
        (&asked["request"], &json!(true))
    );
    assert_eq!(listed["requests"][0]["waits_for_ready"], false);
    let actions = listed["actions"].to_string();
    assert!(
        actions.contains("1 request(s) from agents are not shown to the user yet"),
        "{actions}"
    );
    assert!(!actions.contains("wait for a human's answer"), "{actions}");

    let args = json!({ "request": asked["request"] });
    let refused = run(&rig, APPROVE, args.clone(), &human()).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert_eq!(
        args_of(&refused),
        json!({ "reason": "blocked", "state": "list_changed_outside" })
    );
    assert_eq!(
        run(&rig, DENY, args, &human()).unwrap()["outcome"],
        "denied"
    );
}

/// The refusal of `command` with `args`, called by a person.
fn refusal(rig: &Rig, command: &str, args: Value) -> CommandError {
    run(rig, command, args.clone(), &human()).expect_err(&format!("{command} {args}"))
}

/// ADR-0586 d4: every change a blocked state refuses says so with the state's word.
#[test]
fn reason_blocked_names_the_state() {
    let newer = || PeerStatus::ListRefused(ListRefusal::Newer { found: 9 });
    for (status, word) in [
        (PeerStatus::ListChangedOutside, "list_changed_outside"),
        (PeerStatus::ListCorrupt("bad".to_string()), "list_corrupt"),
        (PeerStatus::IdentityInUse, "identity_in_use"),
        (newer(), "list_refused"),
    ] {
        let rig = rig();
        office(&rig);
        rig.ops.with(|state| {
            state.status = status.clone();
            state.network_unknown = status == newer();
        });
        for (command, args) in [
            (ADD, json!({ "id": id_text(0x22), "name": "laptop" })),
            (EDIT, json!({ "name": "office", "address": "none" })),
            (SET_NETWORK, json!({ "lan": true })),
            (PHONE_ADD, json!({ "id": id_text(0x33), "name": "pixel" })),
        ] {
            let refused = refusal(&rig, command, args);
            assert_eq!(refused.code(), ErrorCode::Conflict, "{command}");
            assert_eq!(
                args_of(&refused),
                json!({ "reason": "blocked", "state": word }),
                "{command}"
            );
        }
    }
}

/// ADR-0586 d4: a value its field's own rule refuses names the field — also a value the arguments' parse refuses, for a person and an agent.
#[test]
fn reason_bad_value_names_the_field() {
    let id = || id_text(0x22);
    let cases = [
        (SET_NETWORK, json!({ "relay": "ftp://x" }), "relay"),
        (
            SET_NETWORK,
            json!({ "relay": "https://xn--a.example" }),
            "relay",
        ),
        (SET_NETWORK, json!({ "relay": 5 }), "relay"),
        (
            SET_NETWORK,
            json!({ "address_lookup": "nowhere" }),
            "address_lookup",
        ),
        (
            SET_NETWORK,
            json!({ "address_lookup": "https://xn--a.example" }),
            "address_lookup",
        ),
        (SET_NETWORK, json!({ "port": "70000" }), "port"),
        (SET_NETWORK, json!({ "port": 47120 }), "port"),
        (SET_NETWORK, json!({ "lan_name": "two words" }), "lan_name"),
        (ADD, json!({ "id": id(), "name": "a@b" }), "name"),
        (ADD, json!({ "id": id(), "name": null }), "name"),
        (EDIT, json!({ "name": "office", "new_name": "a b" }), "name"),
        (
            EDIT,
            json!({ "name": "office", "address": "10.0.0.5" }),
            "address",
        ),
        (
            ADD,
            json!({ "id": id(), "name": "x", "address": ["10.0.0.5:1"] }),
            "address",
        ),
    ];
    for (command, args, field) in cases {
        for caller in [human(), agent()] {
            let rig = rig();
            office(&rig);
            let refused = run(&rig, command, args.clone(), &caller).unwrap_err();
            assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{args}");
            assert_eq!(
                args_of(&refused),
                json!({ "reason": "bad_value", "field": field }),
                "{command} {args} {caller:?}"
            );
        }
    }
    for (command, args) in [
        (PHONE_ADD, json!({ "id": id(), "name": " " })),
        (PHONE_ADD, json!({ "id": id(), "name": 5 })),
        (PHONE_RENAME, json!({ "name": "pixel", "new_name": "a@b" })),
    ] {
        let rig = rig();
        rig.ops.with(|state| state.phones.push(pixel()));
        assert_eq!(
            args_of(&refusal(&rig, command, args)),
            json!({ "reason": "bad_value", "field": "name" })
        );
    }
    // No field's rule: the ID, and a switch.
    let rig = rig();
    for args in [
        json!({ "id": "x", "name": "y" }),
        json!({ "id": 5, "name": "y" }),
    ] {
        assert_eq!(args_of(&refusal(&rig, ADD, args)), Value::Null);
    }
    let refused = refusal(&rig, SET_NETWORK, json!({ "lan": "maybe" }));
    assert_eq!(args_of(&refused), Value::Null);
}

fn pixel() -> crate::link::peer::trusted::TrustedPhone {
    crate::link::peer::trusted::TrustedPhone {
        id: pc(0x33),
        name: "pixel".to_string(),
    }
}

/// ADR-0586 d4: what stands against an entry — its name, its ID, or that the ID is this PC's own — with what kind of entry it is about.
#[test]
fn reasons_name_taken_already_listed_and_own_id_carry_the_kind() {
    let rig = rig();
    office(&rig);
    rig.ops.with(|state| state.phones.push(pixel()));
    let mut cases = Vec::new();
    for (id, name, reason, kind) in [
        (0x22, "OFFICE", "name_taken", "pc"),
        (0x11, "other", "already_listed", "pc"),
        (0x33, "other", "already_listed", "phone"),
        (0xAA, "me", "own_id", "pc"),
    ] {
        cases.push((ADD, id, name, reason, kind));
    }
    for (id, name, reason, kind) in [
        (0x22, "PIXEL", "name_taken", "phone"),
        (0x33, "other", "already_listed", "phone"),
        (0x11, "other", "already_listed", "pc"),
        (0xAA, "me", "own_id", "phone"),
    ] {
        cases.push((PHONE_ADD, id, name, reason, kind));
    }
    for (command, id, name, reason, kind) in cases {
        let refused = refusal(&rig, command, json!({ "id": id_text(id), "name": name }));
        assert_eq!(
            args_of(&refused),
            json!({ "reason": reason, "kind": kind }),
            "{command} {name}"
        );
    }
}

/// ADR-0586 d4: a save the file refuses while the state is ready keeps why; a redial the runtime did not take in time says so.
#[test]
fn reasons_list_not_writable_and_link_busy() {
    let rig = rig();
    office(&rig);
    rig.ops.with(|state| {
        state.not_writable = true;
        state.redial = Err(PeerError::Blocked(Blocked::Busy));
    });
    let unsaved = refusal(&rig, ADD, json!({ "id": id_text(0x22), "name": "laptop" }));
    assert_eq!(args_of(&unsaved), json!({ "reason": "list_not_writable" }));
    assert!(unsaved.message().contains("a newer Engram"));
    let busy = refusal(&rig, REDIAL, json!({ "name": "office" }));
    assert_eq!(busy.code(), ErrorCode::Conflict);
    assert_eq!(args_of(&busy), json!({ "reason": "link_busy" }));
}

/// The refusals without a reason keep code and text.
#[test]
fn a_refusal_of_another_kind_carries_no_reason() {
    for e in [
        PeerError::Blocked(Blocked::Other("w".to_string())),
        PeerError::Conflict("w".to_string()),
        PeerError::Invalid(Invalid::Other("w".to_string())),
    ] {
        let refused = refused(e);
        assert_eq!((args_of(&refused), refused.message()), (Value::Null, "w"));
    }
}

/// ADR-0586 d4: the endpoint's failure goes with its reason where the types say it; `retrying` says whether the daemon tries again.
#[test]
fn peer_list_says_why_the_endpoint_does_not_run_and_whether_the_state_is_retried() {
    let bind = |port_in_use| {
        EndpointError::Bind(BindFailure {
            why: "no".to_string(),
            port_in_use,
        })
    };
    let refused = |field| EndpointError::HelperRefused(BadValue::new(field, "no"));
    for (error, reason) in [
        (
            refused(Field::Relay),
            json!({ "reason": "bad_server", "field": "relay", "port": null }),
        ),
        (
            refused(Field::AddressLookup),
            json!({ "reason": "bad_server", "field": "address_lookup", "port": null }),
        ),
        (
            bind(Some(47120)),
            json!({ "reason": "port_in_use", "field": null, "port": 47120 }),
        ),
        (bind(None), Value::Null),
    ] {
        let rig = rig();
        rig.ops.with(|state| {
            state.endpoint = EndpointView::Error(error);
            state.retrying = reason.is_null();
        });
        let listed = run(&rig, LIST, json!({}), &human()).unwrap();
        assert_eq!(listed["endpoint_reason"], reason);
        assert!(listed["endpoint_error"].is_string());
        assert_eq!(listed["retrying"], reason.is_null());
    }
}

/// "Later" does not answer "denied", and an answer that names the asking before it is refused with a reason, whichever command brings
///   it; without the number the asking listed now is answered.
#[test]
fn an_answer_names_the_asking_it_saw_and_later_is_not_a_deny() {
    let rig = rig();
    rig.ops
        .with(|state| state.status = PeerStatus::ListChangedOutside);
    rig.commands.approvals.sync_state(&rig.ops.snapshot());
    let row = || run(&rig, LIST, json!({}), &human()).unwrap()["requests"][0].clone();
    let popup = row();
    let seen = json!({ "request": popup["request"], "presentation": popup["presentation"] });
    let later = run(&rig, DENY, seen.clone(), &human()).unwrap();
    assert_eq!(later["outcome"], "put_off");
    let message = later["message"].as_str().unwrap();
    assert!(!message.contains("denied"), "{message}");
    assert_ne!(row()["presentation"], popup["presentation"]);

    for command in [APPROVE, DENY] {
        let refused = run(&rig, command, seen.clone(), &human()).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict);
        assert_eq!(args_of(&refused), json!({ "reason": "question_changed" }));
    }
    assert_eq!(row()["put_off"], "later", "still as it was");
    run(
        &rig,
        APPROVE,
        json!({ "request": popup["request"] }),
        &human(),
    )
    .unwrap();
    assert!(rig.ops.calls().contains(&"acceptList".to_string()));
}

/// An agent's network request with a server the link refuses is refused at once, not queued for the human.
#[test]
fn a_network_request_the_link_would_refuse_is_refused_at_once() {
    let rig = rig();
    let refused = run(
        &rig,
        SET_NETWORK,
        json!({ "relay": "https://xn--a.example" }),
        &agent(),
    )
    .unwrap_err();
    assert_eq!(
        refused.code(),
        ErrorCode::InvalidArgument,
        "{}",
        refused.message()
    );
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    assert!(listed["requests"].as_array().unwrap().is_empty());
}

/// A stored relay URL the link refuses, kept while relay is off, refuses no change that leaves relay off — switching off included;
///   turning relay on with it while the switch is on is refused.
#[test]
fn a_refused_url_kept_while_its_method_is_off_refuses_no_change_that_leaves_it_off() {
    let rig = rig();
    rig.ops.with(|state| {
        state.network.enabled = true;
        state.network.direct = true;
        state.network.relay = Helper::Url("https://xn--a.example".to_string());
    });
    let refused = run(&rig, SET_NETWORK, json!({ "relay_on": true }), &human()).unwrap_err();
    assert_eq!(
        refused.code(),
        ErrorCode::InvalidArgument,
        "{}",
        refused.message()
    );
    assert!(!rig.ops.state.lock().unwrap().network.relay_on);
    run(&rig, SET_NETWORK, json!({ "enabled": false }), &human())
        .expect("switching off is not refused for a URL that stays off");
    assert!(!rig.ops.state.lock().unwrap().network.enabled);
}

/// A stored relay URL the link refuses, with relay on, refuses no switch-off (relay stays on); turning the switch back on with it is
///   refused.
#[test]
fn a_refused_url_whose_method_stays_on_does_not_refuse_the_switch_going_off() {
    let rig = rig();
    rig.ops.with(|state| {
        state.network.enabled = true;
        state.network.relay_on = true;
        state.network.relay = Helper::Url("https://xn--a.example".to_string());
    });
    run(&rig, SET_NETWORK, json!({ "enabled": false }), &human())
        .expect("switching off is not refused for a URL the endpoint stops using");
    let refused = run(&rig, SET_NETWORK, json!({ "enabled": true }), &human()).unwrap_err();
    assert_eq!(
        refused.code(),
        ErrorCode::InvalidArgument,
        "{}",
        refused.message()
    );
    let network = rig.ops.state.lock().unwrap().network.clone();
    assert!(!network.enabled && network.relay_on);
}

/// E1: while the current settings are not known (the list file could not be read), a network request is refused — the question could
///   not show a true "from", and the approval could not tell what moved.
#[test]
fn a_network_request_is_refused_while_the_settings_are_unknown() {
    let rig = rig();
    rig.ops.with(|state| {
        state.status = PeerStatus::ListRefused(
            crate::link::peer::trusted::ListRefusal::ReadFailed("locked".to_string()),
        );
        state.network_unknown = true;
    });
    for caller in [agent(), human()] {
        let refused = run(&rig, SET_NETWORK, json!({ "relay_on": true }), &caller).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict, "{caller:?}");
        assert!(
            refused
                .message()
                .starts_with("the current network settings are not known"),
            "{}",
            refused.message()
        );
        assert_eq!(
            args_of(&refused),
            json!({ "reason": "blocked", "state": "list_refused" })
        );
    }
    assert!(run(&rig, LIST, json!({}), &agent()).unwrap()["requests"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(rig.ops.calls().is_empty());
}

/// ADR-0391: each PC's agents from its directory copy, sorted by name, with the copy's state; `--agents false` leaves them out.
#[test]
fn peer_list_shows_each_pcs_agents_and_leaves_them_out_on_request() {
    use crate::link::peer::book::Online;
    use crate::link::peer::wire::{AgentState, DirAgent};
    let rig = rig();
    office(&rig);
    for (byte, name) in [(0x22, "laptop"), (0x33, "nas")] {
        run(
            &rig,
            ADD,
            json!({ "id": id_text(byte), "name": name }),
            &human(),
        )
        .unwrap();
    }
    let row = |id: &str, name: &str, state| DirAgent {
        id: id.to_string(),
        name: name.to_string(),
        state,
    };
    rig.ops.with(|state| {
        state.online.insert(pc(0x11), Online::Online);
        state.agents.insert(
            pc(0x11),
            vec![
                row("id-a", "alice", AgentState::Live),
                row("id-b", "bob", AgentState::Sleeping),
            ],
        );
        state
            .agents
            .insert(pc(0x22), vec![row("id-c", "carol", AgentState::Live)]);
    });

    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    let pcs = listed["pcs"].as_array().unwrap();
    assert_eq!(pcs[0]["directory"], "connected");
    assert_eq!(
        pcs[0]["agents"],
        json!([
            { "name": "alice", "id": "id-a", "state": "live" },
            { "name": "bob", "id": "id-b", "state": "sleeping" },
        ])
    );
    assert_eq!(
        pcs[1]["directory"], "disconnected",
        "a copy kept while its PC is offline"
    );
    assert_eq!(pcs[1]["agents"][0]["name"], "carol");
    assert_eq!(pcs[2]["directory"], "unknown", "no copy this run");
    assert_eq!(pcs[2]["agents"], json!([]));

    let bare = run(&rig, LIST, json!({ "agents": false }), &agent()).unwrap();
    assert!(bare["pcs"]
        .as_array()
        .unwrap()
        .iter()
        .all(|pc| pc["agents"] == json!([])));
    assert_eq!(
        bare["pcs"][0]["directory"], "connected",
        "the state stays without the rows"
    );
    let one = run(&rig, LIST, json!({ "name": "office" }), &agent()).unwrap();
    assert_eq!(one["pcs"].as_array().unwrap().len(), 1);
    assert_eq!(one["pcs"][0]["agents"].as_array().unwrap().len(), 2);
}

/// The app's copy of the peer area is `peer.list`'s answer field for field — the app reads one shape from both (ADR-0394): the
///   mapping carries every field, and the copy the hub sends is what `peer.list --agents false` answers.
#[test]
fn the_app_state_serializes_like_the_peer_list_answer() {
    let ok = PeerListOk {
        state: "ready".to_string(),
        retrying: true,
        reason: Some("r".to_string()),
        id: Some("id".to_string()),
        addresses: vec!["10.0.0.2:47120".to_string()],
        network: Some(PeerNetworkRow {
            enabled: true,
            lan: true,
            relay_on: false,
            relay: "default".to_string(),
            direct: true,
            port: Some(1),
            listen_port: 2,
            lookup_on: true,
            address_lookup: "https://dns.example.net".to_string(),
            lan_name: Some("office".to_string()),
        }),
        name: Some("office".to_string()),
        endpoint: "up".to_string(),
        endpoint_error: Some("e".to_string()),
        endpoint_reason: Some(PeerEndpointReason {
            reason: "er".to_string(),
            field: Some("ef".to_string()),
            port: Some(3),
        }),
        pcs: vec![PeerPcRow {
            id: "p".to_string(),
            name: "office".to_string(),
            address: Some("10.0.0.3:47120".to_string()),
            online: "refused".to_string(),
            warning: Some("w".to_string()),
            directory: "connected".to_string(),
            agents: vec![PeerAgentRow {
                name: "alice".to_string(),
                id: "id-a".to_string(),
                state: "live".to_string(),
            }],
            last_connected_ms: Some(7),
            route: Some("direct".to_string()),
            address_in_use: Some("10.0.0.3:5".to_string()),
        }],
        knocks: vec![PeerKnockRow {
            kind: "phone".to_string(),
            id: "k".to_string(),
            name: Some("laptop".to_string()),
            count: 3,
            last_at_ms: 4,
        }],
        phone_access: true,
        phones: vec![PeerPhoneRow {
            id: "h".to_string(),
            name: "pixel".to_string(),
            connected: true,
            last_connected_ms: Some(9),
        }],
        nearby: vec![PeerNearbyRow {
            id: "n".to_string(),
            name: None,
            addresses: vec!["10.0.0.4:5000".to_string()],
            last_seen_ms: 8,
        }],
        requests: vec![PeerRequestRow {
            request: "q".to_string(),
            kind: "add".to_string(),
            summary: "s".to_string(),
            agent_id: Some("a".to_string()),
            agent_name: Some("n".to_string()),
            origin: Some("o".to_string()),
            asked_at_ms: 5,
            expires_in_s: Some(6),
            title: "t".to_string(),
            heading: "h".to_string(),
            lines: vec!["l1".to_string(), String::new(), "l2".to_string()],
            popup: true,
            title_text: Some("tt".to_string()),
            changes: vec![PeerChangeRow {
                label: "l".to_string(),
                from: Some("f".to_string()),
                to: "t".to_string(),
            }],
            consequence: Some("c".to_string()),
            notes: vec!["n1".to_string()],
            details: vec![PeerDetailRow {
                label: "dl".to_string(),
                value: "dv".to_string(),
            }],
            compare_id: Some("ci".to_string()),
            put_off: Some("later".to_string()),
            waits_for_ready: true,
            presentation: Some(9),
            takes_yes: false,
        }],
        actions: vec!["x".to_string()],
    };
    assert_eq!(
        serde_json::to_value(app_state(ok.clone())).unwrap(),
        serde_json::to_value(ok).unwrap()
    );

    use crate::peer_state::PeerStateSource as _;
    let rig = rig();
    office(&rig);
    with_agents(&rig, 0x11, 2);
    run(&rig, REGENERATE_KEY, json!({}), &agent()).unwrap();
    // The app shows the request on the seam's own task — both reads after it, so they see one popup.
    eventually("the request became the popup", || {
        rig.commands.approvals.pending().iter().any(|row| row.popup)
    });
    let app = AppPeerState::new(rig.commands.approvals.clone()).state(Reader::App);
    assert_eq!(
        serde_json::to_value(app).unwrap(),
        run(&rig, LIST, json!({ "agents": false }), &human()).unwrap()
    );
}

/// Puts `count` agent rows in the directory copy of PC `byte` and marks it online.
fn with_agents(rig: &Rig, byte: u8, count: usize) {
    use crate::link::peer::book::Online;
    use crate::link::peer::wire::{AgentState, DirAgent};
    rig.ops.with(|state| {
        state.online.insert(pc(byte), Online::Online);
        state.agents.insert(
            pc(byte),
            (0..count)
                .map(|n| DirAgent {
                    id: format!("id-{n:04}"),
                    name: format!("agent-{n:04}"),
                    state: AgentState::Live,
                })
                .collect(),
        );
    });
}

/// The app's peer state leaves every agent row out, however many a PC lists — they must not grow one push past the shell's message cap
///   (they go in a message of their own, below). The directory word stays.
#[test]
fn the_app_copy_carries_no_agent_rows() {
    use crate::peer_state::PeerStateSource as _;
    let rig = rig();
    office(&rig);
    with_agents(&rig, 0x11, 500);
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["pcs"][0]["agents"].as_array().unwrap().len(), 500);
    let app = AppPeerState::new(rig.commands.approvals.clone()).state(Reader::App);
    assert_eq!(app.pcs.len(), 1);
    assert_eq!(app.pcs[0].agents.len(), 0);
    assert_eq!(app.pcs[0].directory, "connected");
}

/// ADR-0550: the app's agent rows — every listed PC in the list's order, connected or not, each cut at the bound with the rest counted.
///   A PC taken off the list is not in the next one.
#[test]
fn the_app_rows_list_every_pc_and_cut_each_at_the_bound() {
    use crate::peer_state::PeerStateSource as _;
    let rig = rig();
    office(&rig);
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x22), "name": "home" }),
        &human(),
    )
    .unwrap();
    with_agents(&rig, 0x11, APP_AGENT_ROWS + 3);
    let app = AppPeerState::new(rig.commands.approvals.clone());

    let rows = app.agents().expect("the peer link runs");
    let seen: Vec<(&str, usize, u32)> = rows
        .pcs
        .iter()
        .map(|pc| (pc.id.as_str(), pc.agents.len(), pc.omitted))
        .collect();
    let (office, home) = (id_text(0x11), id_text(0x22));
    assert_eq!(
        seen,
        [(office.as_str(), APP_AGENT_ROWS, 3), (home.as_str(), 0, 0)]
    );
    assert_eq!(rows.pcs[0].agents[0].name, "agent-0000");
    assert_eq!(rows.pcs[0].agents[0].state, "live");

    // The link ends: the PC stays, with the last list.
    rig.ops.with(|state| {
        state
            .online
            .insert(pc(0x11), crate::link::peer::book::Online::Offline);
    });
    let rows = app.agents().unwrap();
    assert_eq!(rows.pcs[0].agents.len(), APP_AGENT_ROWS);

    run(&rig, REMOVE, json!({ "name": "office" }), &human()).unwrap();
    let ids: Vec<String> = app
        .agents()
        .unwrap()
        .pcs
        .into_iter()
        .map(|pc| pc.id)
        .collect();
    assert_eq!(ids, [home]);
}

/// `peer.approve` names the network fields an approved request replaced although they had moved — the app shows them (ADR-0394).
#[test]
fn an_approve_answer_names_the_network_fields_that_moved() {
    assert_eq!(
        moved_fields(&Applied::NetworkMoved(vec!["relay", "lan"])),
        vec!["relay".to_string(), "lan".to_string()]
    );
    assert!(moved_fields(&Applied::Done).is_empty());
}

/// A request row carries the question as the dialog shows it (ADR-0394 d6): every value a request would write, the grouped
///   IDs, the flags the dialog raises and what approving allows — so the app's card shows no less than the dialog.
#[test]
fn a_request_row_carries_the_question_the_dialog_shows() {
    let rig = rig();
    office(&rig);
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x44), "name": "home" }),
        &human(),
    )
    .unwrap();
    // A first request lets the approvals see "office" held by 0x11; then the human removes it and an agent asks for the name again.
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x22), "name": "laptop" }),
        &agent(),
    )
    .unwrap();
    run(&rig, REMOVE, json!({ "name": "office" }), &human()).unwrap();
    for (name, args) in [
        (ADD, json!({ "id": id_text(0x33), "name": "office" })),
        (SET_NETWORK, json!({ "relay_on": true })),
        (REGENERATE_KEY, json!({})),
        (EDIT, json!({ "name": "home", "new_name": "house" })),
    ] {
        run(&rig, name, args, &agent()).unwrap();
    }
    let list = run(&rig, LIST, json!({}), &human()).unwrap();
    let text_of = |kind: &str, needle: &str| -> String {
        let row = list["requests"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["kind"] == kind && row["lines"].to_string().contains(needle))
            .unwrap_or_else(|| panic!("no {kind} request mentioning {needle}: {list}"));
        assert!(!row["title"].as_str().unwrap().is_empty());
        assert!(!row["heading"].as_str().unwrap().is_empty());
        row["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line.as_str().unwrap().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let add = text_of("add", &pc(0x33).grouped());
    assert!(
        add.contains("belonged to another PC") && add.contains(&pc(0x11).grouped()),
        "{add}"
    );
    assert!(add.contains("Allowing adds it"), "{add}");
    let network = text_of("setNetwork", "Relay server");
    assert!(network.contains("Relay server: off → on"), "{network}");
    let regenerate = text_of("regenerateKey", "new ID");
    assert!(
        regenerate.contains("every other PC must remove the old ID"),
        "{regenerate}"
    );
    let rename = text_of("rename", "house");
    assert!(rename.contains("\"home\" → \"house\""), "{rename}");
    assert!(rename.contains(&pc(0x44).grouped()), "{rename}");
    // The agent's id comes before its name, and its name is made visible.
    assert!(add.contains("Agent: 6f1c2a90… · \"lead\""), "{add}");

    // The same question in fields (ADR-0549 d2): the title, the change, and the whole ID to compare outside the details.
    let row = list["requests"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["compare_id"] == pc(0x33).grouped())
        .unwrap_or_else(|| panic!("no request shows that ID: {list}"));
    assert_eq!(row["title_text"], row["heading"]);
    assert_eq!(
        row["changes"][0],
        json!({ "label": "PC name", "from": null, "to": "\"office\"" })
    );
    assert!(row["notes"][0]
        .as_str()
        .unwrap()
        .contains("belonged to another PC"));
    assert!(row["consequence"]
        .as_str()
        .unwrap()
        .starts_with("Allowing adds it"));
    assert_eq!(
        row["details"][2],
        json!({ "label": "Request", "value": row["request"] })
    );
}

/// Outside strings in a request row are made visible and bounded before they leave the daemon (ADR-0394 d6).
#[test]
fn a_request_rows_agent_name_is_made_visible_and_capped() {
    let rig = rig();
    let hostile = PeerCaller::Agent(Requester {
        id: "6f1c2a90-0000-4000-8000-000000000002".to_string(),
        name: Some(format!("a\u{202E}b{}", "x".repeat(200))),
    });
    run(&rig, REGENERATE_KEY, json!({}), &hostile).unwrap();
    let list = run(&rig, LIST, json!({}), &human()).unwrap();
    let name = list["requests"][0]["agent_name"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(!name.contains('\u{202E}'), "{name:?}");
    assert!(name.contains('\u{FFFD}'), "{name:?}");
    assert!(name.starts_with('"') && name.ends_with("…\""), "{name:?}");
}

// ── S37 PC connection settings: the switch, the methods, the LAN name, redial ──

#[test]
fn set_network_takes_the_switch_the_method_flags_and_the_lan_name() {
    let rig = rig();
    run(
        &rig,
        SET_NETWORK,
        json!({
            "enabled": true, "lan": true, "relay_on": true, "direct": true, "lookup_on": true,
            "address_lookup": "https://dns.example.net", "lan_name": "office"
        }),
        &human(),
    )
    .unwrap();
    let network = rig.ops.state.lock().unwrap().network.clone();
    assert!(
        network.enabled && network.lan && network.relay_on && network.direct && network.lookup_on
    );
    assert_eq!(
        network.address_lookup,
        Helper::Url("https://dns.example.net".to_string())
    );
    assert_eq!(network.lan_name.as_deref(), Some("office"));
    run(
        &rig,
        SET_NETWORK,
        json!({ "lan_name": "default", "relay_on": false }),
        &human(),
    )
    .unwrap();
    let network = rig.ops.state.lock().unwrap().network.clone();
    assert_eq!(
        network.lan_name, None,
        "default = back to the computer name"
    );
    assert!(
        !network.relay_on && network.lan,
        "only the named fields change"
    );
}

/// An agent's `--enabled true` is a request of its own kind; nothing is applied.
#[test]
fn an_agents_turn_on_is_an_enable_request() {
    let rig = rig();
    let answer = run(&rig, SET_NETWORK, json!({ "enabled": true }), &agent()).unwrap();
    assert_eq!(answer["outcome"], "requested");
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(listed["requests"][0]["kind"], "enable");
    assert!(!rig.ops.state.lock().unwrap().network.enabled);
    let answer = run(&rig, SET_NETWORK, json!({ "lan_name": "office" }), &agent()).unwrap();
    assert_eq!(
        answer["outcome"], "requested",
        "the LAN name is gated like any network change"
    );
    assert!(
        rig.ops.calls().iter().all(|call| call != "setNetwork"),
        "{:?}",
        rig.ops.calls()
    );
}

/// ADR-0548 d5: the switch going on turns Local network on, whatever methods are on — for the page and for an agent's request alike,
///   whose question shows it — unless the call names `lan` or the switch was on already.
#[test]
fn turning_the_switch_on_turns_same_network_on_for_every_caller() {
    let network = |rig: &Rig| rig.ops.state.lock().unwrap().network.clone();
    for (args, before, lan) in [
        (json!({ "enabled": true }), NetworkSettings::default(), true),
        (
            json!({ "enabled": true, "lan": false }),
            NetworkSettings::default(),
            false,
        ),
        (
            json!({ "enabled": true, "relay_on": true }),
            NetworkSettings::default(),
            true,
        ),
        (
            json!({ "enabled": true }),
            NetworkSettings {
                direct: true,
                ..NetworkSettings::default()
            },
            true,
        ),
        (
            json!({ "enabled": true }),
            NetworkSettings {
                enabled: true,
                ..NetworkSettings::default()
            },
            false,
        ),
    ] {
        let rig = rig();
        rig.ops.with(|state| state.network = before.clone());
        run(&rig, SET_NETWORK, args.clone(), &human()).unwrap();
        assert_eq!(network(&rig).lan, lan, "a human's {args} over {before:?}");
        let by_human = network(&rig);

        rig.ops.with(|state| state.network = before.clone());
        let asked = run(&rig, SET_NETWORK, args.clone(), &agent()).unwrap();
        let listed = run(&rig, LIST, json!({}), &human()).unwrap();
        let shows_it = listed["requests"][0]["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|change| {
                change["label"] == "Local network"
                    && change["to"].as_str().unwrap().starts_with("on")
            });
        assert_eq!(shows_it, lan, "the question for {args} over {before:?}");
        run(
            &rig,
            APPROVE,
            json!({ "request": asked["request"] }),
            &human(),
        )
        .unwrap();
        assert_eq!(network(&rig), by_human, "an agent's {args} over {before:?}");
    }
}

/// Phones that could connect without Local network are cut when it goes on with the switch for PCs, and the answer says so — only then.
#[test]
fn turning_the_switch_on_says_when_the_phones_connections_restart() {
    for (args, phone_access, relay_on, lan, told) in [
        (json!({ "enabled": true }), true, true, false, true),
        (json!({ "enabled": true }), true, true, true, false),
        (json!({ "enabled": true }), true, false, false, false),
        (json!({ "enabled": true }), false, true, false, false),
        (
            json!({ "enabled": true, "lan": false }),
            true,
            true,
            false,
            false,
        ),
        (json!({ "lan_name": "office" }), true, true, false, false),
    ] {
        let rig = rig();
        let before = NetworkSettings {
            phone_access,
            relay_on,
            lan,
            ..NetworkSettings::default()
        };
        rig.ops.with(|state| state.network = before.clone());
        let answer = run(&rig, SET_NETWORK, args.clone(), &human()).unwrap();
        let said = answer["message"].as_str().unwrap();
        assert_eq!(
            said.contains("the connections to phones restart"),
            told,
            "{args} over {before:?}: {said}"
        );
    }
}

/// How a PC's link runs: direct with the address in use, over a relay without one, and nothing at all while it is not known.
#[test]
fn peer_list_says_how_a_link_runs_only_when_it_is_known() {
    let rig = rig();
    office(&rig);
    let row = |rig: &Rig| run(rig, LIST, json!({}), &human()).unwrap()["pcs"][0].clone();
    assert_eq!(row(&rig)["route"], Value::Null);
    rig.ops.with(|state| {
        state
            .paths
            .insert(pc(0x11), LinkPath::Direct("10.0.0.9:5".parse().unwrap()));
    });
    assert_eq!(row(&rig)["route"], "direct");
    assert_eq!(row(&rig)["address_in_use"], "10.0.0.9:5");
    rig.ops.with(|state| {
        state.paths.insert(pc(0x11), LinkPath::Relay);
    });
    assert_eq!(row(&rig)["route"], "relay");
    assert_eq!(row(&rig)["address_in_use"], Value::Null);
}

#[test]
fn peer_list_shows_the_name_the_last_link_up_the_nearby_pcs_and_a_knocks_announced_name() {
    use crate::link::peer::nearby::NearbyPc;
    let rig = rig();
    office(&rig);
    let now = std::time::SystemTime::now();
    rig.ops.with(|state| {
        state.name = Some("DESKTOP-1".to_string());
        state.last_connected.insert(pc(0x11), 1_700_000_000_000);
        knock(state, pc(0x33));
        state.nearby = vec![NearbyPc {
            id: pc(0x33),
            name: Some("laptop".to_string()),
            addrs: vec!["192.168.0.9:5000".parse().unwrap()],
            last_seen: now,
        }];
    });
    let listed = run(&rig, LIST, json!({}), &agent()).unwrap();
    assert_eq!(listed["name"], "DESKTOP-1");
    assert_eq!(listed["pcs"][0]["last_connected_ms"], 1_700_000_000_000_i64);
    assert_eq!(listed["knocks"][0]["name"], "laptop");
    assert_eq!(listed["nearby"][0]["id"], id_text(0x33));
    assert_eq!(
        listed["nearby"][0]["addresses"],
        json!(["192.168.0.9:5000"])
    );
    let network = &listed["network"];
    for flag in ["enabled", "lan", "relay_on", "direct", "lookup_on"] {
        assert_eq!(network[flag], false, "{flag} is off by default");
    }
}

#[test]
fn redial_is_open_to_agents_and_says_whether_it_was_needed() {
    let rig = rig();
    office(&rig);
    let answer = run(&rig, REDIAL, json!({ "name": "office" }), &agent()).unwrap();
    assert_eq!(answer["redial"], "requested");
    rig.ops.with(|state| state.redial = Ok(Redialed::NotNeeded));
    let answer = run(&rig, REDIAL, json!({ "id": id_text(0x11) }), &human()).unwrap();
    assert_eq!(answer["redial"], "not_needed");
    let unknown = run(&rig, REDIAL, json!({ "name": "nobody" }), &agent()).unwrap_err();
    assert_eq!(unknown.code(), ErrorCode::NotFound);
    assert_eq!(
        rig.ops
            .calls()
            .iter()
            .filter(|call| call.starts_with("redial"))
            .count(),
        2
    );
}

/// ADR-0519: a link not running is a conflict whose reason says whether the saved settings keep it off; only then do the words tell
///   the caller to turn the switch on.
#[test]
fn redial_with_the_peer_link_not_running_says_off_or_down() {
    let rig = rig();
    office(&rig);
    let refusal = |kind| {
        rig.ops
            .with(|state| state.redial = Err(PeerError::NotRunning(kind)));
        let refused = run(&rig, REDIAL, json!({ "name": "office" }), &agent()).unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Conflict, "{kind:?}");
        refused
    };
    let off = refusal(NotRunning::Off);
    assert_eq!(args_of(&off), json!({ "reason": "link_off" }));
    assert!(
        off.message().contains("Turn on the switch"),
        "{}",
        off.message()
    );
    for kind in [NotRunning::Down, NotRunning::Stopping] {
        let down = refusal(kind);
        assert_eq!(args_of(&down), json!({ "reason": "link_down" }), "{kind:?}");
        assert!(
            !down.message().to_lowercase().contains("turn on"),
            "{kind:?}: {}",
            down.message()
        );
    }
}

// ── the add dialog's entry token ──

fn add_entry(rig: &Rig, byte: u8, name: &str) -> String {
    let added = run(
        rig,
        ADD,
        json!({ "id": id_text(byte), "name": name }),
        &human(),
    )
    .unwrap();
    added["entry"].as_str().expect("an entry token").to_string()
}

fn removals(rig: &Rig) -> usize {
    rig.ops
        .calls()
        .iter()
        .filter(|call| call.starts_with("remove"))
        .count()
}

/// The add dialog's cancel: a matching token removes the PC it added; saved false is reported.
#[test]
fn remove_with_the_entry_peer_add_answered_removes_that_pc() {
    let rig = rig();
    let entry = add_entry(&rig, 0x11, "office");
    let removed = run(
        &rig,
        REMOVE,
        json!({ "id": id_text(0x11), "entry": entry }),
        &human(),
    )
    .unwrap();
    assert_eq!(removed["saved"], true);
    assert!(rig.ops.state.lock().unwrap().peers.is_empty());

    let entry = add_entry(&rig, 0x22, "laptop");
    rig.ops.with(|state| state.save_fails = true);
    let removed = run(
        &rig,
        REMOVE,
        json!({ "id": id_text(0x22), "entry": entry }),
        &human(),
    )
    .unwrap();
    assert_eq!(removed["saved"], false);
}

/// After a remove and a re-add of the same ID the old token names nothing listed → CONFLICT, and nothing is revoked or removed.
#[test]
fn an_old_entry_after_a_re_add_is_a_conflict_and_removes_nothing() {
    let rig = rig();
    let old = add_entry(&rig, 0x11, "office");
    run(&rig, REMOVE, json!({ "id": id_text(0x11) }), &human()).unwrap();
    let new = add_entry(&rig, 0x11, "office");
    assert_ne!(old, new);
    let before = removals(&rig);
    let refused = run(
        &rig,
        REMOVE,
        json!({ "id": id_text(0x11), "entry": old }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert_eq!(removals(&rig), before, "nothing revoked or removed");
    assert_eq!(rig.ops.state.lock().unwrap().peers.len(), 1);
}

/// After a daemon restart the tokens are gone: a PC still listed answers CONFLICT, one removed after the restart NOT_FOUND — no
///   collision; an entry removed elsewhere answers NOT_FOUND. Neither refusal removes anything.
#[test]
fn entry_refusals_after_a_restart_and_after_a_removal_elsewhere() {
    let rig = rig();
    let entry = add_entry(&rig, 0x11, "office");
    // A restart: the list stays, the tokens are memory only.
    rig.ops.with(|state| state.entries.clear());
    let before = removals(&rig);
    let listed = run(
        &rig,
        REMOVE,
        json!({ "id": id_text(0x11), "entry": entry }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(listed.code(), ErrorCode::Conflict);
    assert_eq!(removals(&rig), before);

    run(&rig, REMOVE, json!({ "id": id_text(0x11) }), &human()).unwrap();
    let gone = run(
        &rig,
        REMOVE,
        json!({ "id": id_text(0x11), "entry": entry }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(gone.code(), ErrorCode::NotFound);

    let entry = add_entry(&rig, 0x22, "laptop");
    run(&rig, REMOVE, json!({ "name": "laptop" }), &agent()).unwrap();
    let elsewhere = run(
        &rig,
        REMOVE,
        json!({ "id": id_text(0x22), "entry": entry }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(elsewhere.code(), ErrorCode::NotFound);
}

#[test]
fn an_entry_goes_with_the_id_not_the_name() {
    let rig = rig();
    let entry = add_entry(&rig, 0x11, "office");
    let refused = run(
        &rig,
        REMOVE,
        json!({ "name": "office", "entry": entry }),
        &human(),
    )
    .unwrap_err();
    assert_eq!(refused.code(), ErrorCode::InvalidArgument);
    assert_eq!(rig.ops.state.lock().unwrap().peers.len(), 1);
}

// ── peer.ignore (ADR-0506) ──

/// A PC ID that is none of the one-byte test PCs — the n-th of many.
fn many(n: u32) -> PeerId {
    let mut bytes = [0x9Cu8; 32];
    bytes[..4].copy_from_slice(&n.to_le_bytes());
    PeerId::from_bytes(bytes)
}

/// Runs `peer.ignore --id` inside a log capture (every run of that log line is captured — `log_capture` observation rule ①).
fn ignore(
    rig: &Rig,
    id: &PeerId,
    caller: &PeerCaller,
) -> (Result<Value, CommandError>, Vec<String>) {
    let mut out = None;
    let logged = crate::log_capture::capture_levels(|| {
        out = Some(run(rig, IGNORE, json!({ "id": id.to_text() }), caller));
    });
    let lines = logged.into_iter().map(|(_, line)| line).collect();
    (out.expect("ran"), lines)
}

/// ADR-0506 decisions 4 · 5: an agent may ignore a row (it only narrows) — the row goes, and the call is logged with the caller.
#[test]
fn an_agent_ignores_a_row_and_the_call_is_logged_with_its_caller() {
    let rig = rig();
    rig.ops.with(|state| {
        knock(state, pc(0x55));
        knock(state, pc(0x56));
    });
    let (answer, lines) = ignore(&rig, &pc(0x55), &agent());
    let answer = answer.unwrap();
    assert_eq!(answer["ignored"], true);
    assert!(answer["message"]
        .as_str()
        .unwrap()
        .contains("until the daemon restarts"));
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    let knocks: Vec<&str> = listed["knocks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k["id"].as_str().unwrap())
        .collect();
    assert_eq!(knocks, [id_text(0x56)], "only that row went");
    let line = lines
        .iter()
        .find(|line| line.contains("peer.ignore applied"))
        .unwrap_or_else(|| panic!("{lines:?}"));
    assert!(
        line.contains("caller=6f1c2a90-0000-4000-8000-000000000001"),
        "{line}"
    );
    assert!(line.contains(&format!("pc={}", id_text(0x55))), "{line}");

    let (_, lines) = ignore(&rig, &pc(0x56), &human());
    assert!(
        lines
            .iter()
            .any(|line| line.contains("peer.ignore applied") && line.contains("caller=human")),
        "{lines:?}"
    );
}

/// No row has that ID: NOT_FOUND, logged with the caller like every call.
#[test]
fn ignoring_an_id_without_a_row_is_not_found() {
    let rig = rig();
    let (refused, lines) = ignore(&rig, &pc(0x55), &agent());
    let refused = refused.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::NotFound);
    assert!(
        refused.message().contains("knocks"),
        "{}",
        refused.message()
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("peer.ignore refused") && line.contains("caller=6f1c2a90")),
        "{lines:?}"
    );
}

/// ADR-0506 decision 4: the 256th ignore is taken, the 257th is CONFLICT saying a restart clears the list, and nothing changes.
#[test]
fn the_ignore_after_the_256th_is_a_conflict_and_changes_nothing() {
    let rig = rig();
    for n in 0..256 {
        rig.ops.with(|state| knock(state, many(n)));
        let (answer, _) = ignore(&rig, &many(n), &human());
        assert_eq!(answer.unwrap()["ignored"], true, "ignore {n}");
    }
    rig.ops.with(|state| knock(state, many(256)));
    let (refused, _) = ignore(&rig, &many(256), &human());
    let refused = refused.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert!(
        refused
            .message()
            .contains("restarting the daemon clears the list"),
        "{}",
        refused.message()
    );
    let listed = run(&rig, LIST, json!({}), &human()).unwrap();
    assert_eq!(
        listed["knocks"][0]["id"],
        many(256).to_text(),
        "its row stays"
    );
    let ignored: std::collections::HashSet<PeerId> = rig
        .ops
        .state
        .lock()
        .unwrap()
        .knocks
        .ignored()
        .into_iter()
        .map(|(_, id)| id)
        .collect();
    assert_eq!(
        ignored,
        (0..256).map(many).collect(),
        "all 256 still ignored — none evicted"
    );
}

/// ADR-0506 decision 5: a `peer.ignore` the argument check rejects (no ID, an undeclared field) is logged with its caller and the
///   refusal code too, as is one the handler refuses (an ID that does not parse).
#[test]
fn a_rejected_ignore_call_is_logged_with_its_caller() {
    let rig = rig();
    for args in [
        json!({}),
        json!({ "id": id_text(0x55), "extra": 1 }),
        json!({ "id": "not an id" }),
    ] {
        let mut out = None;
        let logged = crate::log_capture::capture_levels(|| {
            out = Some(run(&rig, IGNORE, args.clone(), &agent()));
        });
        let refused = out.expect("ran").unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{args}");
        assert!(
            logged
                .iter()
                .any(|(_, line)| line.contains("peer.ignore refused")
                    && line.contains("caller=6f1c2a90-0000-4000-8000-000000000001")
                    && line.contains("InvalidArgument")),
            "{args}: {logged:?}"
        );
    }
}

/// ADR-0506 decision 4: adding an ignored PC ends its ignore — once removed again, its attempts are rows again.
#[test]
fn a_later_add_ends_the_ignore() {
    let rig = rig();
    rig.ops.with(|state| knock(state, pc(0x55)));
    ignore(&rig, &pc(0x55), &human()).0.unwrap();
    rig.ops.with(|state| knock(state, pc(0x55)));
    assert!(
        run(&rig, LIST, json!({}), &human()).unwrap()["knocks"]
            .as_array()
            .unwrap()
            .is_empty(),
        "ignored: no row"
    );
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x55), "name": "laptop" }),
        &human(),
    )
    .unwrap();
    run(&rig, REMOVE, json!({ "id": id_text(0x55) }), &human()).unwrap();
    rig.ops.with(|state| knock(state, pc(0x55)));
    assert_eq!(
        run(&rig, LIST, json!({}), &human()).unwrap()["knocks"][0]["id"],
        id_text(0x55),
        "a row again"
    );
}

/// ADR-0506 decision 4: a row left for a PC now listed (a refusal recorded before its add published, not yet forgotten) is never
///   shown, and `peer.ignore` of it is CONFLICT and changes nothing.
#[test]
fn a_listed_pc_shows_no_knock_and_ignoring_it_is_a_conflict() {
    let rig = rig();
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x55), "name": "laptop" }),
        &human(),
    )
    .unwrap();
    rig.ops.with(|state| {
        state.knocks.knock(
            Visitor::Pc,
            pc(0x55),
            std::time::Instant::now(),
            std::time::SystemTime::now(),
            false,
        );
    });
    assert!(
        run(&rig, LIST, json!({}), &human()).unwrap()["knocks"]
            .as_array()
            .unwrap()
            .is_empty(),
        "a listed PC is not a knock"
    );
    let (refused, _) = ignore(&rig, &pc(0x55), &agent());
    let refused = refused.unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Conflict);
    assert!(
        refused.message().contains("is on the trusted list"),
        "{}",
        refused.message()
    );
    assert!(
        rig.ops.state.lock().unwrap().knocks.ignored().is_empty(),
        "nothing ignored"
    );
}

/// ADR-0506 decision 4: a listed PC with no row is NOT_FOUND, as for any ID without a row — and its refusals record none.
#[test]
fn ignoring_a_listed_pc_without_a_row_is_not_found() {
    let rig = rig();
    run(
        &rig,
        ADD,
        json!({ "id": id_text(0x55), "name": "laptop" }),
        &human(),
    )
    .unwrap();
    rig.ops.with(|state| knock(state, pc(0x55)));
    let (refused, _) = ignore(&rig, &pc(0x55), &agent());
    assert_eq!(refused.unwrap_err().code(), ErrorCode::NotFound);
}

/// ADR-0506 decision 2: the accept-new window's command is gone — not in the table, so the entrance answers it as unknown.
#[test]
fn peer_accept_new_is_not_a_command() {
    let rig = rig();
    assert!(!rig.commands.contains("peer.acceptNew"));
}

use uuid::Uuid;

use super::docking::moved;
use super::handlers::without_nulls;
use super::*;
use crate::layout::apply::{self, DockOutcome};

/// ADR-0394: the PC link's trust actions are the webview's human-only commands — the shell table, which every agent can
///   relay into, declares none of them (and no daemon `peer.*` name either).
#[test]
fn the_shell_table_declares_no_peer_command() {
    for spec in COMMAND_SPECS {
        assert!(
            !spec.name.starts_with("peer"),
            "{} must not be relayable through the shell table",
            spec.name
        );
    }
}

// Even if the outcome rows have no result tab (the net for when the apply service contract breaks), an already moved docking answers success — only that field is omitted.
#[test]
fn a_dock_whose_rows_miss_its_tab_still_answers_success_without_tab_index() {
    let tab = Uuid::new_v4();
    let outcome = DockOutcome {
        changed: true,
        tab,
        views: vec![tab],
        window: "main".to_string(),
        slot_ids: Vec::new(),
        emptied: None,
        main_refilled: None,
        reused: false,
        prewarmed: false,
        identity: Some(apply::NewWindow {
            window: "main".to_string(),
            window_id: "main".to_string(),
            number: 1,
        }),
        rows: Vec::new(),
    };

    let m = moved(outcome).expect("success");

    assert!(m.changed);
    assert_eq!(m.tab, tab.to_string());
    assert_eq!(m.tab_index, None);
    let answer = serde_json::to_value(TabMoveOk {
        changed: m.changed,
        window: m.window,
        window_id: m.window_id,
        number: m.number,
        tab: m.tab,
        tab_index: m.tab_index,
        layout: m.layout,
    })
    .map(without_nulls)
    .expect("JSON");
    assert!(answer.get("tab_index").is_none(), "{answer}");
}

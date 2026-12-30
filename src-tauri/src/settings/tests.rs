use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::store::fake::MemFiles;
use super::*;
use crate::daemon_client::link::test_log::with_subscriber;

fn service(files: &MemFiles) -> SettingsService {
    let svc = SettingsService::load(Box::new(files.clone()));
    svc.enable_writes();
    svc
}

fn value_of(svc: &SettingsService, key: &str) -> String {
    svc.effective(key).expect("a key in the table")
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "engram-settings-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ))
}

fn names_in(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_service_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<SettingsService>();
}

// ── load · write gate ──

#[test]
fn loading_never_touches_the_disk() {
    for files in [
        MemFiles::default(),
        MemFiles::with_text(r#"{"theme.default":"light"}"#),
        MemFiles::with_text("{broken"),
        MemFiles::with_text(r#"{"theme.default":"purple"}"#),
    ] {
        let before = files.text();
        let svc = SettingsService::load(Box::new(files.clone()));
        svc.get(None).unwrap();
        let disk = files.disk();
        assert_eq!(disk.text, before);
        assert_eq!(disk.writes, 0);
        assert_eq!(disk.copies, 0);
    }
}

#[test]
fn writes_are_refused_until_enabled() {
    let files = MemFiles::with_text("{broken");
    let svc = SettingsService::load(Box::new(files.clone()));

    assert!(matches!(
        svc.set("theme.default", "light"),
        Err(SettingsError::Internal(_))
    ));
    assert!(matches!(
        svc.reset("chat.style."),
        Err(SettingsError::Internal(_))
    ));
    // Argument errors come before the gate.
    assert!(matches!(
        svc.set("no.such", "x"),
        Err(SettingsError::NotFound(_))
    ));
    assert!(matches!(
        svc.set("theme.default", "purple"),
        Err(SettingsError::InvalidArgument(_))
    ));
    {
        let disk = files.disk();
        assert_eq!(disk.writes, 0);
        assert_eq!(
            disk.copies, 0,
            "nothing is copied aside before the gate either"
        );
    }
    assert_eq!(svc.get(None).unwrap().rev, 0);

    svc.enable_writes();
    assert!(svc.set("theme.default", "light").unwrap().changed);
    assert_eq!(files.disk().writes, 1);
}

// ── set ──

// ADR-0493: one unknown id refuses the whole value — the ids travel in the error, nothing is written and nothing changes.
#[test]
fn an_unknown_confirmation_id_is_refused_with_the_ids_and_writes_nothing() {
    let files = MemFiles::default();
    let svc = service(&files);
    let err = svc
        .set("confirm.hidden", "mount-remove,no-such-confirmation")
        .unwrap_err();
    assert_eq!(
        err,
        SettingsError::UnknownIds {
            message: err.to_string(),
            key: "confirm.hidden".to_string(),
            unknown: vec!["no-such-confirmation".to_string()],
            unknown_count: 1,
            known: vec![
                "agent-stop".to_string(),
                "app.quit".to_string(),
                "detach-default".to_string(),
                "mount-remove".to_string(),
                "terminal-paste".to_string()
            ],
        }
    );
    assert!(err.to_string().starts_with("confirm.hidden: "), "{err}");
    assert_eq!(files.disk().writes, 0);
    assert_eq!(value_of(&svc, "confirm.hidden"), "");
    assert_eq!(svc.get(None).unwrap().rev, 0);
}

// ADR-0493: the Settings reset button and the LLM both clear the set with `reset confirm.hidden`.
#[test]
fn hidden_confirmations_round_trip_through_set_reset_and_a_reload() {
    let files = MemFiles::default();
    let svc = service(&files);
    let set = svc
        .set("confirm.hidden", " mount-remove , DETACH-DEFAULT ")
        .unwrap();
    assert_eq!(set.value, "detach-default,mount-remove");
    assert!(set.changed);
    assert_eq!(
        value_of(&service(&files), "confirm.hidden"),
        "detach-default,mount-remove",
        "survives a reload"
    );

    let reset = svc.reset("confirm.hidden").unwrap();
    assert_eq!(reset.reset, vec!["confirm.hidden".to_string()]);
    assert_eq!(
        reset.changed,
        vec![SettingItem {
            key: "confirm.hidden".to_string(),
            value: String::new(),
            is_default: true,
        }]
    );
    assert_eq!(value_of(&svc, "confirm.hidden"), "");
    assert_eq!(value_of(&service(&files), "confirm.hidden"), "");
}

#[test]
fn set_writes_the_canonical_value_and_bumps_rev() {
    let files = MemFiles::default();
    let svc = service(&files);
    let out = svc.set("chat.style.fontSize", " 15.0PX ").unwrap();
    assert_eq!(
        out,
        SetOutcome {
            rev: 1,
            key: "chat.style.fontSize".into(),
            value: "15px".into(),
            changed: true,
        }
    );
    assert_eq!(value_of(&svc, "chat.style.fontSize"), "15px");
    assert_eq!(
        files.json(),
        serde_json::json!({"$version": 1, "chat.style.fontSize": "15px"})
    );
}

#[test]
fn the_same_value_is_not_written() {
    let files = MemFiles::default();
    let svc = service(&files);
    svc.set("theme.default", "light").unwrap();
    let out = svc.set("theme.default", "LIGHT").unwrap();
    assert!(!out.changed);
    assert_eq!(out.rev, 1);
    assert_eq!(out.value, "light");
    assert_eq!(files.disk().writes, 1);
}

#[test]
fn setting_the_default_on_a_default_key_is_not_written() {
    let files = MemFiles::default();
    let svc = service(&files);
    let out = svc.set("theme.default", "dark").unwrap();
    assert!(!out.changed);
    assert_eq!(out.rev, 0);
    assert_eq!(files.disk().writes, 0);
    assert_eq!(files.text(), None, "does not create the file");
}

#[test]
fn setting_the_default_value_removes_the_key_from_the_file() {
    let files = MemFiles::with_text(r#"{"$version":1,"theme.default":"light","x.y":1}"#);
    let svc = service(&files);
    let out = svc.set("theme.default", "Dark").unwrap();
    assert!(out.changed);
    assert_eq!(out.value, "dark");
    assert_eq!(files.json(), serde_json::json!({"$version": 1, "x.y": 1}));
    let item = &svc.get(Some("theme.default")).unwrap().items[0];
    assert!(item.is_default);
}

#[test]
fn set_argument_errors() {
    let files = MemFiles::default();
    let svc = service(&files);
    assert!(matches!(
        svc.set("theme.unknown", "dark"),
        Err(SettingsError::NotFound(_))
    ));
    assert!(matches!(
        svc.set("chat.style.", "1px"),
        Err(SettingsError::InvalidArgument(_))
    ));
    match svc.set("chat.style.fontSize", "48rem") {
        Err(SettingsError::InvalidArgument(msg)) => {
            assert!(msg.starts_with("chat.style.fontSize: "), "{msg}");
            assert!(msg.contains("range"), "{msg}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(files.disk().writes, 0);
}

#[test]
fn a_failed_disk_write_leaves_memory_rev_and_file_unchanged() {
    let original = r#"{"$version":1,"theme.default":"light"}"#;
    let files = MemFiles::with_text(original);
    let svc = service(&files);
    files.disk().fail_write = true;

    assert!(matches!(
        svc.set("theme.default", "e-ink"),
        Err(SettingsError::Internal(_))
    ));
    assert!(matches!(
        svc.reset("theme.default"),
        Err(SettingsError::Internal(_))
    ));
    assert_eq!(value_of(&svc, "theme.default"), "light");
    assert_eq!(svc.get(None).unwrap().rev, 0);
    assert_eq!(files.text().as_deref(), Some(original));

    files.disk().fail_write = false;
    assert_eq!(svc.set("theme.default", "e-ink").unwrap().rev, 1);
}

// ── file tolerance ──

#[test]
fn unknown_keys_survive_every_write() {
    let files = MemFiles::with_text(r#"{"$version":1,"future.key":{"deep":[1,2]},"zz":"keep"}"#);
    let svc = service(&files);
    svc.set("theme.default", "light").unwrap();
    svc.set("chat.style.userPy", "9px").unwrap();
    svc.reset("chat.style.").unwrap();
    let doc = files.json();
    assert_eq!(doc["future.key"], serde_json::json!({"deep": [1, 2]}));
    assert_eq!(doc["zz"], "keep");
    assert_eq!(doc["theme.default"], "light");
}

#[test]
fn an_unusable_file_is_untouched_until_the_first_write_then_copied_aside() {
    let files = MemFiles::with_text("{not json");
    let svc = service(&files);
    assert_eq!(value_of(&svc, "theme.default"), "dark");
    assert_eq!(files.text().as_deref(), Some("{not json"));

    svc.set("theme.default", "light").unwrap();
    assert_eq!(files.disk().corrupt.as_deref(), Some("{not json"));
    assert_eq!(
        files.json(),
        serde_json::json!({"$version": 1, "theme.default": "light"})
    );

    // The next write is on top of a healthy file — if it is copied aside again, the only copy is overwritten by the new file.
    svc.set("chat.style.userPy", "9px").unwrap();
    let disk = files.disk();
    assert_eq!(disk.copies, 1);
    assert_eq!(disk.corrupt.as_deref(), Some("{not json"));
}

#[test]
fn rmw_keeps_a_key_written_by_someone_else_between_writes() {
    let files = MemFiles::default();
    let svc = service(&files);
    svc.set("theme.default", "light").unwrap();

    // An editor outside the app adds another key.
    let mut doc = files.json();
    doc["chat.style.fontSize"] = "20px".into();
    files.disk().text = Some(doc.to_string());

    svc.set("chat.style.userPy", "9px").unwrap();
    assert_eq!(
        files.json(),
        serde_json::json!({
            "$version": 1,
            "theme.default": "light",
            "chat.style.fontSize": "20px",
            "chat.style.userPy": "9px",
        })
    );
    // It is not reflected while running — it is read at the next load.
    assert_eq!(value_of(&svc, "chat.style.fontSize"), "13px");
    let reloaded = SettingsService::load(Box::new(files.clone()));
    assert_eq!(value_of(&reloaded, "chat.style.fontSize"), "20px");
}

#[test]
fn rev_rises_by_one_only_on_actual_writes() {
    let files = MemFiles::default();
    let svc = service(&files);
    let mut revs = vec![svc.get(None).unwrap().rev];
    revs.push(svc.set("theme.default", "light").unwrap().rev);
    revs.push(svc.set("theme.default", "light").unwrap().rev);
    revs.push(svc.set("chat.style.userPy", "9px").unwrap().rev);
    revs.push(svc.reset("theme.").unwrap().rev);
    revs.push(svc.reset("theme.").unwrap().rev);
    revs.push(svc.set("chat.style.userPy", "7px").unwrap().rev);
    assert_eq!(revs, vec![0, 1, 1, 2, 3, 3, 4]);
    assert_eq!(files.disk().writes, 4);
}

#[test]
fn concurrent_writes_to_different_keys_all_land() {
    let files = MemFiles::default();
    let svc = std::sync::Arc::new(service(&files));
    let keys = [
        "chat.style.userPy",
        "chat.style.userPx",
        "chat.style.userMy",
    ];
    let handles: Vec<_> = keys
        .into_iter()
        .map(|key| {
            let svc = svc.clone();
            std::thread::spawn(move || svc.set(key, "11px").unwrap())
        })
        .collect();
    let mut revs: Vec<u64> = handles.into_iter().map(|h| h.join().unwrap().rev).collect();
    revs.sort_unstable();
    assert_eq!(revs, vec![1, 2, 3]);
    let doc = files.json();
    for key in keys {
        assert_eq!(doc[key], "11px", "{key}");
    }
}

// ── reset ──

#[test]
fn reset_by_prefix_lists_every_key_but_only_reports_actual_changes() {
    let files = MemFiles::with_text(
        r#"{"$version":1,"theme.default":"light","chat.style.userPy":"9px","chat.style.fontSize":"bad","x":1}"#,
    );
    let svc = service(&files);
    let out = svc.reset("chat.style.").unwrap();
    assert_eq!(out.rev, 1);
    assert_eq!(out.reset.len(), 11);
    assert_eq!(out.reset[0], "chat.style.railRowPt", "table order");
    assert_eq!(
        out.changed,
        vec![SettingItem {
            key: "chat.style.userPy".into(),
            value: "7px".into(),
            is_default: true,
        }]
    );
    // Unusable values that had been collapsed are removed too. Keys outside the selector stay as they are.
    assert_eq!(
        files.json(),
        serde_json::json!({"$version": 1, "theme.default": "light", "x": 1})
    );
}

#[test]
fn reset_with_nothing_in_memory_or_on_disk_does_not_write() {
    let files = MemFiles::with_text(r#"{"x":1}"#);
    let svc = service(&files);
    let out = svc.reset("chat.style.fontSize").unwrap();
    assert_eq!(out.rev, 0);
    assert_eq!(out.reset, vec!["chat.style.fontSize".to_string()]);
    assert!(out.changed.is_empty());
    assert_eq!(files.disk().writes, 0);
}

#[test]
fn reset_needs_a_matching_selector() {
    let files = MemFiles::default();
    let svc = service(&files);
    for selector in ["", ".", "chat.style", "no.such.", "THEME.DEFAULT"] {
        assert!(
            matches!(svc.reset(selector), Err(SettingsError::NotFound(_))),
            "{selector:?}"
        );
    }
}

// ── get · schema · effective ──

#[test]
fn get_returns_items_in_table_order_with_default_flags() {
    let files = MemFiles::with_text(r#"{"chat.style.lineHeight":"1.6"}"#);
    let svc = service(&files);
    let all = svc.get(None).unwrap();
    assert_eq!(all.rev, 0);
    assert_eq!(all.items.len(), 16);
    assert_eq!(all.items[0].key, "theme.default");
    let line = all
        .items
        .iter()
        .find(|i| i.key == "chat.style.lineHeight")
        .unwrap();
    assert_eq!((line.value.as_str(), line.is_default), ("1.6", false));
    assert!(all
        .items
        .iter()
        .filter(|i| i.key != "chat.style.lineHeight")
        .all(|i| i.is_default));

    assert_eq!(svc.get(Some("chat.style.")).unwrap().items.len(), 11);
    assert_eq!(svc.get(Some("theme.default")).unwrap().items.len(), 1);
    assert!(matches!(
        svc.get(Some("nope")),
        Err(SettingsError::NotFound(_))
    ));
}

#[test]
fn schema_describes_each_key() {
    let svc = service(&MemFiles::default());
    assert_eq!(svc.schema(None).unwrap().len(), 16);
    let theme = svc.schema(Some("theme.default")).unwrap();
    assert_eq!(
        theme,
        vec![SchemaItem {
            key: "theme.default".into(),
            kind: "choice",
            default: "dark".into(),
            choices: Some(vec!["dark".into(), "light".into(), "e-ink".into()]),
            min: None,
            max: None,
            description: "theme of windows without a per-window override".into(),
        }]
    );
    let font = &svc.schema(Some("chat.style.fontSize")).unwrap()[0];
    assert_eq!(font.min.as_deref(), Some("8px, 0.5rem, 0.5em"));
    assert!(matches!(
        svc.schema(Some("chat.")),
        Ok(items) if items.len() == 11
    ));
    assert!(matches!(
        svc.schema(Some("x.")),
        Err(SettingsError::NotFound(_))
    ));
}

#[test]
fn effective_is_none_for_unknown_keys_and_prefixes() {
    let svc = service(&MemFiles::default());
    assert_eq!(svc.effective("theme.default").as_deref(), Some("dark"));
    assert_eq!(svc.effective("chat.style."), None);
    assert_eq!(svc.effective("nope"), None);
}

#[test]
fn outcomes_serialize_with_snake_case_fields() {
    let item = SettingItem {
        key: "theme.default".into(),
        value: "dark".into(),
        is_default: true,
    };
    assert_eq!(
        serde_json::to_value(&item).unwrap(),
        serde_json::json!({"key": "theme.default", "value": "dark", "is_default": true})
    );
}

// ── notification entry points (set_and_notify · reset_and_notify) ──

#[derive(Default)]
struct Heard {
    changed: Mutex<Vec<SettingsSnapshot>>,
    order: Mutex<Vec<&'static str>>,
}

impl SettingsEvents for Heard {
    fn changed(&self, change: &SettingsSnapshot) {
        self.changed.lock().unwrap().push(change.clone());
        self.order.lock().unwrap().push("changed");
    }

    fn theme_default_changed(&self) {
        self.order.lock().unwrap().push("theme");
    }

    fn ui_language_changed(&self) {
        self.order.lock().unwrap().push("language");
    }

    fn daemon_start_on_launch_changed(&self) {
        self.order.lock().unwrap().push("start_on_launch");
    }

    fn zoom_default_changed(&self) {
        self.order.lock().unwrap().push("zoom");
    }
}

impl Heard {
    fn changes(&self) -> Vec<SettingsSnapshot> {
        self.changed.lock().unwrap().clone()
    }

    fn order(&self) -> Vec<&'static str> {
        self.order.lock().unwrap().clone()
    }
}

#[test]
fn the_theme_key_constant_names_a_key_in_the_table() {
    assert_eq!(
        registry::find(THEME_DEFAULT).map(|d| d.key),
        Some(THEME_DEFAULT)
    );
}

#[test]
fn a_changing_set_is_announced_once_with_its_rev_and_theme_last() {
    let files = MemFiles::default();
    let svc = service(&files);
    let heard = Heard::default();

    let out = set_and_notify(&svc, &heard, "theme.default", "LIGHT").unwrap();

    assert_eq!(out.rev, 1);
    assert_eq!(
        heard.changes(),
        vec![SettingsSnapshot {
            rev: 1,
            items: vec![SettingItem {
                key: "theme.default".to_string(),
                value: "light".to_string(),
                is_default: false,
            }],
        }]
    );
    assert_eq!(heard.order(), vec!["changed", "theme"]);
}

#[test]
fn setting_the_default_value_announces_it_as_default() {
    let files = MemFiles::with_text(r#"{"chat.style.fontSize":"15px"}"#);
    let svc = service(&files);
    let heard = Heard::default();

    set_and_notify(&svc, &heard, "chat.style.fontSize", "13px").unwrap();

    let changes = heard.changes();
    assert_eq!(changes.len(), 1);
    assert!(changes[0].items[0].is_default, "{changes:?}");
    assert_eq!(
        heard.order(),
        vec!["changed"],
        "no theme push unless it is a theme key"
    );
}

#[test]
fn a_set_that_changes_nothing_or_fails_is_silent() {
    let files = MemFiles::default();
    let svc = service(&files);
    let heard = Heard::default();

    assert!(
        !set_and_notify(&svc, &heard, "theme.default", "dark")
            .unwrap()
            .changed
    );
    assert!(set_and_notify(&svc, &heard, "no.such", "x").is_err());
    assert!(set_and_notify(&svc, &heard, "theme.default", "purple").is_err());
    files.disk().fail_write = true;
    assert!(set_and_notify(&svc, &heard, "theme.default", "light").is_err());

    assert!(heard.order().is_empty(), "{:?}", heard.order());
}

#[test]
fn a_reset_announces_only_the_keys_it_changed() {
    let files = MemFiles::with_text(
        r#"{"theme.default":"e-ink","chat.style.fontSize":"15px","chat.style.userPx":"4px"}"#,
    );
    let svc = service(&files);
    let heard = Heard::default();

    let out = reset_and_notify(&svc, &heard, "chat.style.").unwrap();

    assert_eq!(out.reset.len(), 11);
    let changes = heard.changes();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].rev, out.rev);
    let keys: Vec<&str> = changes[0].items.iter().map(|i| i.key.as_str()).collect();
    assert_eq!(keys, vec!["chat.style.userPx", "chat.style.fontSize"]);
    assert_eq!(heard.order(), vec!["changed"]);

    // Already all defaults — neither writes nor notifies.
    reset_and_notify(&svc, &heard, "chat.style.").unwrap();
    assert_eq!(heard.changes().len(), 1);

    reset_and_notify(&svc, &heard, "theme.").unwrap();
    assert_eq!(heard.order(), vec!["changed", "changed", "theme"]);
}

#[test]
fn the_ui_language_key_constant_names_a_key_whose_choices_are_the_shell_languages() {
    let svc = service(&MemFiles::default());
    let schema = svc.schema(Some(UI_LANGUAGE)).unwrap();
    let codes: Vec<String> = crate::ui_text::Lang::ALL
        .iter()
        .map(|lang| lang.code().to_string())
        .collect();
    assert_eq!(schema.len(), 1);
    assert_eq!(schema[0].key, UI_LANGUAGE);
    assert_eq!(schema[0].choices, Some(codes));
    assert_eq!(schema[0].default, crate::ui_text::Lang::default().code());
}

// ADR-0442: the launch reads the effective value — the stored one, else the default.
#[test]
fn the_launch_reads_the_effective_start_on_launch_value() {
    assert!(
        service(&MemFiles::default()).starts_daemon_on_launch(),
        "default on"
    );
    let off = service(&MemFiles::with_text(r#"{"daemon.startOnLaunch":"false"}"#));
    assert!(!off.starts_daemon_on_launch());
    let on = service(&MemFiles::with_text(r#"{"daemon.startOnLaunch":"true"}"#));
    assert!(on.starts_daemon_on_launch());
}

// T-234 · ADR-0513: each Quit click asks unless `app.quit` is in the effective `confirm.hidden` — the stored set, else none.
#[test]
fn a_quit_click_asks_unless_the_quit_id_is_in_the_hidden_set() {
    assert!(service(&MemFiles::default()).confirms_quit(), "default on");
    let hidden = service(&MemFiles::with_text(r#"{"confirm.hidden":"app.quit"}"#));
    assert!(!hidden.confirms_quit());
    let others = service(&MemFiles::with_text(
        r#"{"confirm.hidden":"detach-default,mount-remove"}"#,
    ));
    assert!(others.confirms_quit(), "other hidden ids leave Quit asking");
    let svc = service(&MemFiles::default());
    svc.set("confirm.hidden", "app.quit").unwrap();
    assert!(!svc.confirms_quit(), "a write is read by the next click");
}

// T-234: the old `app.confirmQuit` is dropped with no migration — a stored value hides nothing, is no key, and the load goes on.
#[test]
fn a_stored_app_confirm_quit_value_is_ignored() {
    let svc = service(&MemFiles::with_text(r#"{"app.confirmQuit":"false"}"#));
    assert!(svc.confirms_quit());
    assert_eq!(svc.effective("app.confirmQuit"), None);
    assert!(matches!(
        svc.set("app.confirmQuit", "true"),
        Err(SettingsError::NotFound(_))
    ));
}

// T-234: the tray Quit's "Don't ask again" adds its id to the set read at the write, keeping the ids already there.
#[test]
fn hiding_a_confirmation_adds_its_id_and_keeps_the_others() {
    let files = MemFiles::with_text(r#"{"confirm.hidden":"mount-remove"}"#);
    let svc = service(&files);
    let heard = Heard::default();
    let added = hide_confirm_and_notify(&svc, &heard, QUIT_CONFIRM_ID).unwrap();
    assert_eq!(
        (added.value.as_str(), added.changed),
        ("app.quit,mount-remove", true)
    );
    assert!(!svc.confirms_quit());
    assert_eq!(
        value_of(&service(&files), "confirm.hidden"),
        "app.quit,mount-remove",
        "survives a reload"
    );
    let again = hide_confirm_and_notify(&svc, &heard, QUIT_CONFIRM_ID).unwrap();
    assert!(!again.changed);
    assert_eq!(
        heard.changes(),
        vec![SettingsSnapshot {
            rev: 1,
            items: vec![SettingItem {
                key: "confirm.hidden".to_string(),
                value: "app.quit,mount-remove".to_string(),
                is_default: false,
            }],
        }],
        "one notification, for the write that changed the set"
    );
    assert!(matches!(
        hide_confirm_and_notify(&svc, &heard, "no-such-confirmation"),
        Err(SettingsError::UnknownIds { .. })
    ));
    for not_one in ["", " ", "detach-default,mount-remove"] {
        assert!(
            matches!(
                hide_confirm_and_notify(&svc, &heard, not_one),
                Err(SettingsError::InvalidArgument(_))
            ),
            "{not_one:?}"
        );
    }
    let tray_then_window = service(&MemFiles::default());
    hide_confirm_and_notify(&tray_then_window, &heard, QUIT_CONFIRM_ID).unwrap();
    hide_confirm_and_notify(&tray_then_window, &heard, " Mount-Remove ").unwrap();
    assert_eq!(
        value_of(&tray_then_window, "confirm.hidden"),
        "app.quit,mount-remove",
        "a window's add after the tray's keeps both, in the table spelling"
    );
    assert_eq!(value_of(&svc, "confirm.hidden"), "app.quit,mount-remove");
}

// T-234: the reset button's and the LLM's `reset confirm.hidden` brings the Quit confirmation back with every other one.
#[test]
fn resetting_the_hidden_set_brings_the_quit_confirmation_back() {
    let svc = service(&MemFiles::default());
    svc.set("confirm.hidden", "app.quit,mount-remove").unwrap();
    assert!(!svc.confirms_quit());
    svc.reset("confirm.hidden").unwrap();
    assert!(svc.confirms_quit());
    assert_eq!(value_of(&svc, "confirm.hidden"), "");
}

#[test]
fn the_ui_language_hook_fires_on_a_changing_set_and_reset_of_that_key_only() {
    let files = MemFiles::default();
    let svc = service(&files);
    let heard = Heard::default();

    set_and_notify(&svc, &heard, "ui.language", "KO").unwrap();
    assert_eq!(heard.order(), vec!["changed", "language"]);

    // The same value again — nothing changed, so no hook.
    set_and_notify(&svc, &heard, "ui.language", "ko").unwrap();
    assert!(set_and_notify(&svc, &heard, "ui.language", "fr").is_err());
    set_and_notify(&svc, &heard, "theme.default", "light").unwrap();
    assert_eq!(
        heard.order(),
        vec!["changed", "language", "changed", "theme"],
        "another key does not call the language hook"
    );

    reset_and_notify(&svc, &heard, "ui.language").unwrap();
    assert_eq!(heard.order()[4..], ["changed", "language"]);
    reset_and_notify(&svc, &heard, "ui.language").unwrap();
    assert_eq!(heard.order().len(), 6, "already the default — no hook");
}

#[test]
fn a_prefix_reset_that_covers_the_ui_language_fires_its_hook() {
    let files = MemFiles::with_text(r#"{"ui.language":"ko","chat.style.fontSize":"15px"}"#);
    let svc = service(&files);
    let heard = Heard::default();

    reset_and_notify(&svc, &heard, "chat.").unwrap();
    assert_eq!(
        heard.order(),
        vec!["changed"],
        "a prefix that does not cover the language key"
    );

    reset_and_notify(&svc, &heard, "ui.").unwrap();
    assert_eq!(heard.order(), vec!["changed", "changed", "language"]);
    assert_eq!(value_of(&svc, "ui.language"), "en");
}

// ADR-0589
#[test]
fn the_zoom_hook_fires_on_a_changing_set_and_reset_of_that_key_only() {
    let svc = service(&MemFiles::default());
    let heard = Heard::default();

    set_and_notify(&svc, &heard, ZOOM_DEFAULT, "125").unwrap();
    set_and_notify(&svc, &heard, ZOOM_DEFAULT, "125").unwrap();
    set_and_notify(&svc, &heard, "ui.language", "ko").unwrap();
    reset_and_notify(&svc, &heard, "zoom.").unwrap();
    reset_and_notify(&svc, &heard, ZOOM_DEFAULT).unwrap();

    assert_eq!(
        heard.order(),
        ["changed", "zoom", "changed", "language", "changed", "zoom"]
    );
}

// ADR-0444 decision 6: the tray check follows every writer of the key.
#[test]
fn the_start_on_launch_hook_fires_on_a_changing_set_toggle_and_reset_of_that_key_only() {
    let svc = service(&MemFiles::default());
    let heard = Heard::default();

    set_and_notify(&svc, &heard, DAEMON_START_ON_LAUNCH, "false").unwrap();
    assert_eq!(heard.order(), vec!["changed", "start_on_launch"]);
    set_and_notify(&svc, &heard, DAEMON_START_ON_LAUNCH, "false").unwrap();
    set_and_notify(&svc, &heard, "ui.language", "ko").unwrap();
    assert_eq!(
        heard.order(),
        vec!["changed", "start_on_launch", "changed", "language"],
        "no change, or another key — no start-on-launch hook"
    );

    toggle_and_notify(&svc, &heard, DAEMON_START_ON_LAUNCH).unwrap();
    toggle_and_notify(&svc, &heard, DAEMON_START_ON_LAUNCH).unwrap();
    assert_eq!(
        heard.order()[4..],
        ["changed", "start_on_launch", "changed", "start_on_launch"]
    );
    // Two toggles from "false" end on "false" — the reset changes it back.
    reset_and_notify(&svc, &heard, "daemon.").unwrap();
    assert_eq!(heard.order()[8..], ["changed", "start_on_launch"]);
    reset_and_notify(&svc, &heard, DAEMON_START_ON_LAUNCH).unwrap();
    assert_eq!(heard.order().len(), 10, "already the default — no hook");
}

// ADR-0444 decision 6: a toggle writes the inverse of the effective value it read — two toggles end where they started, and the
//   answer and the notification carry the value written.
#[test]
fn a_toggle_writes_the_inverse_of_the_effective_value() {
    let files = MemFiles::default();
    let svc = service(&files);
    let heard = Heard::default();

    let off = toggle_and_notify(&svc, &heard, DAEMON_START_ON_LAUNCH).unwrap();
    assert_eq!(
        (off.value.as_str(), off.changed, off.rev),
        ("false", true, 1)
    );
    assert!(!svc.starts_daemon_on_launch());
    let on = toggle_and_notify(&svc, &heard, DAEMON_START_ON_LAUNCH).unwrap();
    assert_eq!((on.value.as_str(), on.changed, on.rev), ("true", true, 2));
    assert!(svc.starts_daemon_on_launch());
    let values: Vec<String> = heard
        .changes()
        .into_iter()
        .map(|change| change.items[0].value.clone())
        .collect();
    assert_eq!(values, ["false", "true"]);
    assert_eq!(
        SettingsService::load(Box::new(files.clone())).effective(DAEMON_START_ON_LAUNCH),
        Some("true".to_string()),
        "the default again — written back to the file as no key"
    );
}

#[test]
fn only_a_true_false_key_toggles_and_a_closed_service_writes_nothing() {
    let svc = service(&MemFiles::default());
    let heard = Heard::default();
    assert!(matches!(
        toggle_and_notify(&svc, &heard, "theme.default"),
        Err(SettingsError::InvalidArgument(_))
    ));
    assert!(matches!(
        toggle_and_notify(&svc, &heard, "daemon."),
        Err(SettingsError::NotFound(_))
    ));
    let closed = SettingsService::load(Box::new(MemFiles::default()));
    assert!(matches!(
        toggle_and_notify(&closed, &heard, DAEMON_START_ON_LAUNCH),
        Err(SettingsError::Internal(_))
    ));
    assert!(heard.order().is_empty());
    assert_eq!(value_of(&svc, "theme.default"), "dark");
}

// ── real disk ──

#[test]
fn real_disk_round_trip_creates_the_folder_only_on_the_first_write() {
    let root = temp_dir("roundtrip");
    let dir = root.join("shell").join("config");

    let svc = SettingsService::load_from_dir(&dir);
    assert!(!root.exists(), "loading does not create the folder");
    svc.enable_writes();
    svc.set("theme.default", "light").unwrap();

    let path = dir.join("settings.json");
    let text = std::fs::read_to_string(&path).expect("file");
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&text).unwrap(),
        serde_json::json!({"$version": 1, "theme.default": "light"})
    );
    let names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec!["settings.json".to_string()],
        "a temporary file remained"
    );

    let reloaded = SettingsService::load_from_dir(&dir);
    assert_eq!(value_of(&reloaded, "theme.default"), "light");

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn real_disk_corrupt_file_is_kept_on_load_and_copied_aside_on_first_write() {
    let dir = temp_dir("corrupt");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    let copy = dir.join("settings.json.corrupt");
    std::fs::write(&path, b"\xff\xfe not utf-8").unwrap();
    std::fs::write(&copy, b"earlier copy").unwrap();

    let svc = SettingsService::load_from_dir(&dir);
    assert_eq!(value_of(&svc, "theme.default"), "dark");
    assert_eq!(std::fs::read(&path).unwrap(), b"\xff\xfe not utf-8");

    svc.enable_writes();
    svc.set("theme.default", "e-ink").unwrap();
    assert_eq!(
        names_in(&dir),
        vec!["settings.json", "settings.json.corrupt"]
    );
    assert_eq!(
        std::fs::read(&copy).unwrap(),
        b"\xff\xfe not utf-8",
        "the copy made earlier is overwritten"
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&path).unwrap())
            .unwrap(),
        serde_json::json!({"$version": 1, "theme.default": "e-ink"})
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn real_disk_oversized_file_counts_as_unusable() {
    let dir = temp_dir("oversized");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    let big = format!(
        "{{\"theme.default\":\"light\",\"pad\":\"{}\"}}",
        "x".repeat(64 * 1024)
    );
    std::fs::write(&path, &big).unwrap();

    let svc = SettingsService::load_from_dir(&dir);
    assert_eq!(
        value_of(&svc, "theme.default"),
        "dark",
        "exceeding the limit cannot be written at all"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), big);

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn real_disk_large_broken_file_is_copied_aside_whole() {
    let dir = temp_dir("huge");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    let broken = vec![b'x'; 2 * 1024 * 1024];
    std::fs::write(&path, &broken).unwrap();

    let svc = SettingsService::load_from_dir(&dir);
    svc.enable_writes();
    svc.set("theme.default", "light").unwrap();

    assert_eq!(
        names_in(&dir),
        vec!["settings.json", "settings.json.corrupt"]
    );
    assert_eq!(
        std::fs::read(dir.join("settings.json.corrupt")).unwrap(),
        broken
    );
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(&path).unwrap())
            .unwrap(),
        serde_json::json!({"$version": 1, "theme.default": "light"})
    );

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn real_disk_bom_and_float_version_load() {
    let dir = temp_dir("bom");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("settings.json"),
        b"\xef\xbb\xbf{\"$version\": 1.0, \"theme.default\": \"light\"}",
    )
    .unwrap();

    let svc = SettingsService::load_from_dir(&dir);
    assert_eq!(value_of(&svc, "theme.default"), "light");

    std::fs::remove_dir_all(&dir).ok();
}

// ── writes on top of an unusable file · a vanished file ──

#[test]
fn a_write_over_a_file_broken_by_hand_keeps_the_values_memory_shows() {
    let files = MemFiles::with_text(r#"{"theme.default":"light","chat.style.userPy":"9px"}"#);
    let svc = service(&files);
    files.disk().text = Some("{broken".to_string());

    svc.set("chat.style.fontSize", "15px").unwrap();

    assert_eq!(files.disk().corrupt.as_deref(), Some("{broken"));
    assert_eq!(
        files.json(),
        serde_json::json!({
            "$version": 1,
            "theme.default": "light",
            "chat.style.userPy": "9px",
            "chat.style.fontSize": "15px",
        })
    );
}

#[test]
fn a_reset_over_a_broken_file_keeps_the_other_values_memory_shows() {
    let files = MemFiles::with_text(r#"{"theme.default":"light","chat.style.userPy":"9px"}"#);
    let svc = service(&files);
    files.disk().unusable = true;

    let out = svc.reset("theme.").unwrap();

    assert_eq!(out.rev, 1);
    assert_eq!(files.disk().copies, 1);
    assert_eq!(
        files.json(),
        serde_json::json!({"$version": 1, "chat.style.userPy": "9px"})
    );
}

#[test]
fn a_write_after_the_file_was_deleted_keeps_the_values_memory_shows() {
    let files = MemFiles::with_text(r#"{"theme.default":"light","chat.style.userPy":"9px"}"#);
    let svc = service(&files);
    files.disk().text = None;

    svc.set("chat.style.fontSize", "15px").unwrap();

    assert_eq!(files.disk().copies, 0);
    assert_eq!(
        files.json(),
        serde_json::json!({
            "$version": 1,
            "theme.default": "light",
            "chat.style.userPy": "9px",
            "chat.style.fontSize": "15px",
        })
    );
}

#[test]
fn the_file_is_never_absent_when_the_replace_fails_after_the_copy() {
    let files = MemFiles::with_text("{broken");
    let svc = service(&files);
    files.disk().fail_write = true;

    assert!(matches!(
        svc.set("theme.default", "light"),
        Err(SettingsError::Internal(_))
    ));

    let disk = files.disk();
    assert_eq!(disk.text.as_deref(), Some("{broken"));
    assert_eq!(disk.corrupt.as_deref(), Some("{broken"));
    drop(disk);
    assert_eq!(value_of(&svc, "theme.default"), "dark");
    assert_eq!(svc.get(None).unwrap().rev, 0);
}

#[test]
fn a_replace_that_keeps_failing_keeps_one_copy_of_the_broken_file() {
    let files = MemFiles::with_text("{broken");
    let svc = service(&files);
    files.disk().fail_write = true;

    for _ in 0..3 {
        assert!(matches!(
            svc.set("theme.default", "light"),
            Err(SettingsError::Internal(_))
        ));
    }
    assert_eq!(files.disk().corrupt.as_deref(), Some("{broken"));

    files.disk().fail_write = false;
    svc.set("theme.default", "light").unwrap();
    svc.set("chat.style.userPy", "9px").unwrap();
    assert_eq!(
        files.disk().corrupt.as_deref(),
        Some("{broken"),
        "a write after the swap does not overwrite the copy with the new file"
    );
    assert_eq!(
        files.json(),
        serde_json::json!({"$version": 1, "theme.default": "light", "chat.style.userPy": "9px"})
    );
}

#[test]
fn a_failed_copy_aside_fails_the_write_and_changes_nothing() {
    let files = MemFiles::with_text("{broken");
    let svc = service(&files);
    files.disk().fail_copy = true;

    assert!(matches!(
        svc.set("theme.default", "light"),
        Err(SettingsError::Internal(_))
    ));

    assert_eq!(files.text().as_deref(), Some("{broken"));
    assert_eq!(files.disk().writes, 0);
    assert_eq!(value_of(&svc, "theme.default"), "dark");
    assert_eq!(svc.get(None).unwrap().rev, 0);
}

#[test]
fn a_write_that_would_exceed_the_read_cap_is_refused() {
    let pad = "x".repeat(64 * 1024 - 20);
    let original = format!("{{\"pad\":\"{pad}\"}}");
    let files = MemFiles::with_text(&original);
    let svc = service(&files);

    assert!(matches!(
        svc.set("theme.default", "light"),
        Err(SettingsError::Internal(_))
    ));

    assert_eq!(files.text().as_deref(), Some(original.as_str()));
    assert_eq!(value_of(&svc, "theme.default"), "dark");
    assert_eq!(svc.get(None).unwrap().rev, 0);
}

// ── whether to write by the file, changed by the effective value ──

#[test]
fn set_rewrites_a_file_that_disagrees_without_announcing() {
    let files = MemFiles::default();
    let svc = service(&files);
    // An edit from outside the app — memory stays at the default.
    files.disk().text = Some(r#"{"theme.default":"light","x":1}"#.to_string());
    let heard = Heard::default();

    let out = set_and_notify(&svc, &heard, "theme.default", "dark").unwrap();

    assert!(!out.changed);
    assert_eq!(out.rev, 0);
    assert!(heard.order().is_empty(), "{:?}", heard.order());
    assert_eq!(files.json(), serde_json::json!({"$version": 1, "x": 1}));
    assert_eq!(files.disk().writes, 1);
    assert_eq!(svc.get(None).unwrap().rev, 0);
}

#[test]
fn set_rewrites_a_non_canonical_spelling_without_announcing() {
    let files = MemFiles::with_text(r#"{"theme.default":"LIGHT"}"#);
    let svc = service(&files);
    let heard = Heard::default();

    let out = set_and_notify(&svc, &heard, "theme.default", "light").unwrap();

    assert!(!out.changed);
    assert!(heard.order().is_empty());
    assert_eq!(
        files.json(),
        serde_json::json!({"$version": 1, "theme.default": "light"})
    );
}

#[test]
fn reset_clears_a_folded_bad_value_without_announcing() {
    let files = MemFiles::with_text(r#"{"theme.default":"purple","x":1}"#);
    let svc = service(&files);
    let heard = Heard::default();

    let out = reset_and_notify(&svc, &heard, "theme.default").unwrap();

    assert_eq!(out.rev, 0);
    assert!(out.changed.is_empty());
    assert!(heard.order().is_empty());
    assert_eq!(files.json(), serde_json::json!({"$version": 1, "x": 1}));
    assert_eq!(files.disk().writes, 1);
}

#[test]
fn a_change_the_file_already_holds_is_committed_without_a_write() {
    let files = MemFiles::with_text(r#"{"theme.default":"light"}"#);
    let svc = service(&files);
    // That key was removed from outside — the file is already at the target (default).
    files.disk().text = Some(r#"{"$version":1}"#.to_string());
    let heard = Heard::default();

    let out = set_and_notify(&svc, &heard, "theme.default", "dark").unwrap();

    assert!(out.changed);
    assert_eq!(out.rev, 1);
    assert_eq!(heard.order(), vec!["changed", "theme"]);
    assert_eq!(files.disk().writes, 0);
    assert_eq!(value_of(&svc, "theme.default"), "dark");
}

#[test]
fn an_unreadable_file_falls_back_to_memory_for_the_write_decision() {
    let files = MemFiles::with_text(r#"{"theme.default":"light"}"#);
    let svc = service(&files);
    files.disk().fail_read = true;

    let same = svc.set("theme.default", "light").unwrap();
    assert!(!same.changed);
    assert!(svc.reset("chat.style.").unwrap().changed.is_empty());
    assert_eq!(files.disk().writes, 0);

    let err = svc.set("theme.default", "e-ink").unwrap_err();
    assert!(
        matches!(&err, SettingsError::Unreadable(message) if message.contains("could not read") && !message.contains("could not write")),
        "a read failure is not reported as a write failure: {err:?}"
    );
    assert_eq!(value_of(&svc, "theme.default"), "light");
}

#[test]
fn an_unusable_file_is_not_rewritten_for_a_no_op() {
    let files = MemFiles::with_text("{broken");
    let svc = service(&files);

    assert!(!svc.set("theme.default", "dark").unwrap().changed);
    assert!(svc.reset("theme.").unwrap().changed.is_empty());

    let disk = files.disk();
    assert_eq!(disk.writes, 0);
    assert_eq!(disk.copies, 0);
    assert_eq!(disk.text.as_deref(), Some("{broken"));
}

// ── a file written by a newer version (ADR-0291 R2) ──

/// A write on top of a file written by a newer version is `Conflict` and is neither overwritten nor copied aside — memory · `rev` · notification as they are.
#[test]
fn a_newer_version_file_refuses_writes_with_conflict_and_is_left_alone() {
    let text = r#"{"$version":2,"theme.default":"light"}"#;
    let files = MemFiles::with_text(text);
    let svc = service(&files);
    let heard = Heard::default();
    assert_eq!(
        value_of(&svc, "theme.default"),
        "dark",
        "a newer version is not read"
    );

    assert!(matches!(
        set_and_notify(&svc, &heard, "theme.default", "e-ink"),
        Err(SettingsError::Conflict(_))
    ));
    // A call that does not change the effective value cannot judge the file, so it does not write — and it is not a rejection either.
    assert!(!svc.set("chat.style.fontSize", "13px").unwrap().changed);
    assert!(reset_and_notify(&svc, &heard, "chat.style.")
        .unwrap()
        .changed
        .is_empty());

    let disk = files.disk();
    assert_eq!(disk.text.as_deref(), Some(text));
    assert_eq!((disk.writes, disk.copies), (0, 0));
    drop(disk);
    assert!(heard.order().is_empty(), "{:?}", heard.order());
    assert_eq!(value_of(&svc, "theme.default"), "dark");
}

/// A file that changed to a newer version while running is also re-read at every write and rejected, and once it is cleared away the next write goes through (ADR-0291 R16).
#[test]
fn a_file_that_turns_newer_while_running_is_refused_until_it_is_replaced() {
    let files = MemFiles::with_text(r#"{"theme.default":"light"}"#);
    let svc = service(&files);
    let newer = r#"{"$version":2}"#;
    files.disk().text = Some(newer.to_string());

    assert!(matches!(
        svc.reset("theme."),
        Err(SettingsError::Conflict(_))
    ));
    assert_eq!(value_of(&svc, "theme.default"), "light");
    assert_eq!(files.text().as_deref(), Some(newer));

    files.disk().text = None;
    assert!(svc.set("theme.default", "e-ink").unwrap().changed);
    assert_eq!(
        files.json(),
        serde_json::json!({"$version": 1, "theme.default": "e-ink"})
    );
}

// ── locks — reads do not wait for writes, and notifications go out in rev order ──

/// A disk that signals `entered` at every write and stops until it receives one from `release` (it does not stop when the sender is gone).
struct GatedFiles {
    inner: MemFiles,
    entered: Sender<()>,
    release: Receiver<()>,
}

impl SettingsFiles for GatedFiles {
    fn read(&self) -> io::Result<String> {
        self.inner.read()
    }

    fn write_atomic(&self, text: &str) -> io::Result<()> {
        let _ = self.entered.send(());
        let _ = self.release.recv();
        self.inner.write_atomic(text)
    }

    fn copy_aside(&self) -> io::Result<std::path::PathBuf> {
        self.inner.copy_aside()
    }

    fn origin(&self) -> String {
        self.inner.origin()
    }
}

fn gated_service() -> (Receiver<()>, Sender<()>, Arc<SettingsService>) {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let svc = SettingsService::load(Box::new(GatedFiles {
        inner: MemFiles::default(),
        entered: entered_tx,
        release: release_rx,
    }));
    svc.enable_writes();
    (entered_rx, release_tx, Arc::new(svc))
}

#[test]
fn readers_do_not_wait_for_a_write_in_flight() {
    let (entered, release, svc) = gated_service();
    let writer = {
        let svc = Arc::clone(&svc);
        std::thread::spawn(move || svc.set("theme.default", "light").unwrap())
    };
    entered.recv().unwrap();

    let (read_tx, read_rx) = mpsc::channel();
    {
        let svc = Arc::clone(&svc);
        std::thread::spawn(move || {
            let snapshot = svc.get(Some("theme.default")).unwrap();
            let effective = svc.effective("theme.default");
            let _ = read_tx.send((snapshot, effective));
        });
    }
    // A bound reached only on failure — if a read queues behind a write, it cuts here and releases the write.
    let read = read_rx.recv_timeout(Duration::from_secs(10));
    release.send(()).unwrap();
    let (snapshot, effective) =
        read.expect("the read waited for the in-progress write's disk wait");

    assert_eq!(snapshot.rev, 0);
    assert_eq!(snapshot.items[0].value, "dark");
    assert_eq!(effective.as_deref(), Some("dark"));
    assert_eq!(writer.join().unwrap().rev, 1);
    assert_eq!(svc.get(None).unwrap().rev, 1);
}

struct ReadingEvents {
    svc: Arc<SettingsService>,
    /// (notification rev, the `get` rev at that point, the effective value at that point, whether the notification order lock was held, whether the write serialization lock was held).
    seen: Mutex<Vec<(u64, u64, Option<String>, bool, bool)>>,
    theme: Mutex<Vec<(bool, bool, bool)>>,
    language: Mutex<Vec<(bool, bool, bool, Option<String>)>>,
}

impl SettingsEvents for ReadingEvents {
    fn changed(&self, change: &SettingsSnapshot) {
        let snapshot = self.svc.get(None).unwrap();
        let effective = self.svc.effective(&change.items[0].key);
        let announce_held = self.svc.announce.try_lock().is_err();
        let io_held = self.svc.io.try_lock().is_err();
        self.seen.lock().unwrap().push((
            change.rev,
            snapshot.rev,
            effective,
            announce_held,
            io_held,
        ));
    }

    fn theme_default_changed(&self) {
        let held = (
            self.svc.announce.try_lock().is_err(),
            self.svc.io.try_lock().is_err(),
            self.svc.state.try_lock().is_err(),
        );
        self.theme.lock().unwrap().push(held);
    }

    fn ui_language_changed(&self) {
        // Read first — a `try_lock` guard lives to the end of its statement, and `effective` takes the state lock.
        let effective = self.svc.effective(UI_LANGUAGE);
        let held = (
            self.svc.announce.try_lock().is_err(),
            self.svc.io.try_lock().is_err(),
            self.svc.state.try_lock().is_err(),
            effective,
        );
        self.language.lock().unwrap().push(held);
    }

    fn daemon_start_on_launch_changed(&self) {}

    fn zoom_default_changed(&self) {}
}

#[test]
fn a_notification_may_read_the_service_and_sees_its_own_write() {
    let svc = Arc::new(service(&MemFiles::default()));
    let events = ReadingEvents {
        svc: Arc::clone(&svc),
        seen: Mutex::default(),
        theme: Mutex::default(),
        language: Mutex::default(),
    };

    set_and_notify(&svc, &events, "theme.default", "light").unwrap();
    reset_and_notify(&svc, &events, "theme.").unwrap();

    assert_eq!(
        *events.seen.lock().unwrap(),
        vec![
            (1, 1, Some("light".to_string()), true, false),
            (2, 2, Some("dark".to_string()), true, false),
        ],
        "the notification goes out holding only the notification-order lock, and reading there shows its own write"
    );
    assert_eq!(
        *events.theme.lock().unwrap(),
        vec![(false, false, false); 2],
        "the theme push is called while holding no lock at all"
    );
}

#[test]
fn the_language_hook_holds_no_service_lock_and_sees_the_stored_value() {
    let svc = Arc::new(service(&MemFiles::default()));
    let events = ReadingEvents {
        svc: Arc::clone(&svc),
        seen: Mutex::default(),
        theme: Mutex::default(),
        language: Mutex::default(),
    };

    set_and_notify(&svc, &events, "ui.language", "ko").unwrap();
    reset_and_notify(&svc, &events, "ui.").unwrap();

    assert_eq!(
        *events.language.lock().unwrap(),
        vec![
            (false, false, false, Some("ko".to_string())),
            (false, false, false, Some("en".to_string())),
        ]
    );
}

/// Inside the first notification it stops until it receives `hold` (it signals through `in_first` that it was entered), and records the notification rev.
struct HoldingEvents {
    heard: Mutex<Vec<u64>>,
    in_first: Mutex<Option<Sender<()>>>,
    hold: Mutex<Option<Receiver<()>>>,
}

impl SettingsEvents for HoldingEvents {
    fn changed(&self, change: &SettingsSnapshot) {
        let hold = self.hold.lock().unwrap().take();
        if let Some(hold) = hold {
            if let Some(in_first) = self.in_first.lock().unwrap().take() {
                let _ = in_first.send(());
            }
            let _ = hold.recv();
        }
        self.heard.lock().unwrap().push(change.rev);
    }

    fn theme_default_changed(&self) {}

    fn ui_language_changed(&self) {}

    fn daemon_start_on_launch_changed(&self) {}

    fn zoom_default_changed(&self) {}
}

/// Does not catch the regression every time: with the order lock missing, B's notification may go out before A is released or after (scheduler's call); with the fixed code it is always green.
#[test]
fn notifications_leave_in_rev_order_across_writers() {
    let (entered, release, svc) = gated_service();
    release.send(()).unwrap();
    release.send(()).unwrap();
    let (in_first_tx, in_first_rx) = mpsc::channel();
    let (hold_tx, hold_rx) = mpsc::channel();
    let events = Arc::new(HoldingEvents {
        heard: Mutex::default(),
        in_first: Mutex::new(Some(in_first_tx)),
        hold: Mutex::new(Some(hold_rx)),
    });
    let write = |key: &'static str| {
        let svc = Arc::clone(&svc);
        let events = Arc::clone(&events);
        std::thread::spawn(move || set_and_notify(&svc, &*events, key, "9px").unwrap())
    };

    // A commits rev 1 and stops inside that notification.
    let first = write("chat.style.userPy");
    entered.recv().unwrap();
    in_first_rx.recv().unwrap();
    // Meanwhile B enters the disk write — B's commit · notification cannot go out until A's notification ends.
    let second = write("chat.style.userPx");
    entered.recv().unwrap();
    hold_tx.send(()).unwrap();

    assert_eq!(first.join().unwrap().rev, 1);
    assert_eq!(second.join().unwrap().rev, 2);
    assert_eq!(*events.heard.lock().unwrap(), vec![1, 2]);
}

// ADR-0444 decision 6: a toggle that starts while a `set` of the same key is in its disk write reads the value that set leaves.
// Does not catch the regression every time: a toggle reading outside `io` might still read after the set committed (scheduler's
//   call); with the fixed code it is always green.
#[test]
fn a_toggle_racing_a_set_reads_the_value_the_set_left() {
    let (entered, release, svc) = gated_service();
    let set = {
        let svc = Arc::clone(&svc);
        std::thread::spawn(move || svc.set(DAEMON_START_ON_LAUNCH, "false").unwrap())
    };
    entered.recv().unwrap();
    let toggle = {
        let svc = Arc::clone(&svc);
        std::thread::spawn(move || {
            toggle_and_notify(&svc, &Heard::default(), DAEMON_START_ON_LAUNCH).unwrap()
        })
    };
    release.send(()).unwrap();
    release.send(()).unwrap();

    assert_eq!(set.join().unwrap().value, "false");
    let toggled = toggle.join().unwrap();
    assert_eq!(
        toggled.value, "true",
        "the inverse of the set's \"false\", not of the default"
    );
    assert!(svc.starts_daemon_on_launch());
}

// ── load log — goes out after the logger is up (enable_writes) ──

#[derive(Debug, Clone, PartialEq)]
struct Line {
    level: tracing::Level,
    message: String,
    fields: Vec<(String, String)>,
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<Line>>>);

impl Captured {
    fn lines(&self) -> Vec<Line> {
        self.0.lock().unwrap().clone()
    }
}

struct Fields<'a>(&'a mut Line);

impl tracing::field::Visit for Fields<'_> {
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0
            .fields
            .push((field.name().to_string(), value.to_string()));
    }

    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let text = format!("{value:?}");
        if field.name() == "message" {
            self.0.message = text;
        } else {
            self.0.fields.push((field.name().to_string(), text));
        }
    }
}

impl tracing::Subscriber for Captured {
    fn register_callsite(
        &self,
        _: &'static tracing::Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = Line {
            level: *event.metadata().level(),
            message: String::new(),
            fields: Vec::new(),
        };
        event.record(&mut Fields(&mut line));
        self.0.lock().unwrap().push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

fn field<'a>(line: &'a Line, name: &str) -> Option<&'a str> {
    line.fields
        .iter()
        .find(|(field, _)| field == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn load_notes_wait_for_enable_writes_and_carry_no_values() {
    let files = MemFiles::with_text(
        r#"{"theme.default":"purple","chat.style.userPy":"9px","future.key":"secret"}"#,
    );
    let captured = Captured::default();

    let svc = with_subscriber(captured.clone(), || {
        SettingsService::load(Box::new(files.clone()))
    });
    assert!(
        captured.lines().is_empty(),
        "loading emits no log (there is no logger yet): {:?}",
        captured.lines()
    );

    with_subscriber(captured.clone(), || {
        svc.enable_writes();
        svc.enable_writes();
    });

    let lines = captured.lines();
    let warns: Vec<&Line> = lines
        .iter()
        .filter(|line| line.level == tracing::Level::WARN)
        .collect();
    assert_eq!(warns.len(), 1, "{lines:?}");
    assert_eq!(field(warns[0], "key"), Some("theme.default"));
    assert_eq!(field(warns[0], "source"), Some("memory"));
    assert_eq!(field(warns[0], "module"), Some("settings"));
    let summary: Vec<&Line> = lines
        .iter()
        .filter(|line| line.level == tracing::Level::DEBUG)
        .collect();
    assert_eq!(
        summary.len(),
        1,
        "the second call does not emit again: {lines:?}"
    );
    assert_eq!(field(summary[0], "overrides"), Some("1"));
    assert_eq!(field(summary[0], "unknown"), Some("1"));
    let all = format!("{lines:?}");
    assert!(!all.contains("purple") && !all.contains("secret"), "{all}");
}

#[test]
fn an_unusable_file_is_reported_as_an_error_once_writes_are_enabled() {
    let svc = SettingsService::load(Box::new(MemFiles::with_text("{broken")));
    let captured = Captured::default();

    with_subscriber(captured.clone(), || svc.enable_writes());

    let errors: Vec<Line> = captured
        .lines()
        .into_iter()
        .filter(|line| line.level == tracing::Level::ERROR)
        .collect();
    assert_eq!(errors.len(), 1, "{:?}", captured.lines());
    assert_eq!(field(&errors[0], "source"), Some("memory"));
}

#[test]
fn a_copied_aside_file_is_logged_as_a_warning_with_where_it_went() {
    let files = MemFiles::with_text("{broken");
    let svc = service(&files);
    let captured = Captured::default();

    with_subscriber(captured.clone(), || {
        svc.set("theme.default", "light").unwrap();
    });

    let lines = captured.lines();
    let warns: Vec<&Line> = lines
        .iter()
        .filter(|line| line.level == tracing::Level::WARN)
        .collect();
    assert_eq!(warns.len(), 1, "{lines:?}");
    assert_eq!(field(warns[0], "copied_to"), Some("memory.corrupt"));
    assert_eq!(field(warns[0], "source"), Some("memory"));
    assert!(
        !lines.iter().any(|line| line.level == tracing::Level::ERROR),
        "{lines:?}"
    );
}

// ── isolation — this module knows neither Tauri nor an async runtime (so tests run without an app) ──

#[test]
fn the_settings_module_names_neither_tauri_nor_tokio() {
    // Write the needles split up — this file is also among the files scanned.
    let needles = [
        concat!("tau", "ri::"),
        concat!("tok", "io::"),
        concat!("use ", "tauri"),
        concat!("use ", "tokio"),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("settings");
    let mut pending = vec![root];
    let mut scanned = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("settings folder") {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            for (number, line) in text.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                for needle in needles {
                    assert!(
                        !code.contains(needle),
                        "{}:{}: `{needle}` — the settings module knows nothing of the shell runtime",
                        path.display(),
                        number + 1
                    );
                }
            }
            scanned.push(path);
        }
    }
    assert!(
        scanned.iter().any(|path| path.ends_with("mod.rs")) && scanned.len() >= 4,
        "no files were scanned — was the folder moved: {scanned:?}"
    );
}

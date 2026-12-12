//! The Tauri adapter of the library view-state notices, the find-and-focus report and the library screen's invoke onto the shell
//! table (`crate::layout::library_view` · `crate::layout::find_focus` — the rules live there). What remains here: the layout lock,
//! the calling window from Tauri, and the events — emitted after the lock is released (ADR-0006).
// ADR-0428 · ADR-0493 · ADR-0499

use std::sync::Arc;

use engram_dashboard_command::CommandError;
use tauri::{AppHandle, Emitter, Manager, State, Window};
use uuid::Uuid;

use crate::commands::popout::is_popup_label;
use crate::daemon_client::DaemonClient;
use crate::launch_block::is_block_label;

use crate::layout::library_view::{
    self, AgentPresetsCollapse, AgentPresetsNotice, LibraryCollapseNotice, LibrarySelection,
    LibraryViewNotice, ViewStateEvents,
};
use crate::layout::manager::{WindowLabel, MAIN_WINDOW_LABEL};
use crate::layout::LayoutState;

/// Shell → the windows showing one library number: that number's view state (`emit_to` each such window's label).
pub const EVT_LIBRARY_VIEW: &str = "library-view:updated";
/// Shell → every window: the open library slots in recency order with their selection kinds.
pub const EVT_LIBRARY_SELECTION: &str = "library-views:selection";
/// Shell → the windows showing a library slot: the detail toggles shared by Library 1–4.
pub const EVT_LIBRARY_COLLAPSE: &str = "library-views:collapse";
/// Shell → the windows showing an agent preset slot, and every launch-block window: the shared area headers.
pub const EVT_AGENT_PRESETS_COLLAPSE: &str = "agent-presets:collapse";

pub(crate) struct TauriViewEvents {
    app: AppHandle,
}

impl TauriViewEvents {
    pub(crate) fn new(app: AppHandle) -> Self {
        TauriViewEvents { app }
    }

    fn emit_to<T: serde::Serialize + Clone>(
        &self,
        windows: &[WindowLabel],
        event: &str,
        payload: &T,
    ) {
        for window in windows {
            if let Err(e) = self.app.emit_to(window.as_str(), event, payload.clone()) {
                tracing::warn!(window = %window, "{event} emit failed: {e}");
            }
        }
    }
}

impl ViewStateEvents for TauriViewEvents {
    fn library_view_updated(&self, windows: &[WindowLabel], notice: &LibraryViewNotice) {
        self.emit_to(windows, EVT_LIBRARY_VIEW, notice);
    }

    fn library_selection(&self, selection: &LibrarySelection) {
        if let Err(e) = self.app.emit(EVT_LIBRARY_SELECTION, selection) {
            tracing::warn!("{EVT_LIBRARY_SELECTION} emit failed: {e}");
        }
    }

    fn library_collapse(&self, windows: &[WindowLabel], notice: &LibraryCollapseNotice) {
        self.emit_to(windows, EVT_LIBRARY_COLLAPSE, notice);
    }

    fn agent_presets_collapse(&self, windows: &[WindowLabel], notice: &AgentPresetsNotice) {
        let open: Vec<String> = self.app.webview_windows().into_keys().collect();
        self.emit_to(
            &with_block_windows(windows, &open),
            EVT_AGENT_PRESETS_COLLAPSE,
            notice,
        );
    }
}

/// `windows` and every open launch-block window not among them — a block window shows one agent's preset editor but holds no
/// slot, so the layout never names it, and its area heads would otherwise stay as they were after its own fold write.
fn with_block_windows(windows: &[WindowLabel], open: &[String]) -> Vec<WindowLabel> {
    let mut targets = windows.to_vec();
    targets.extend(
        open.iter()
            .filter(|label| is_block_label(label) && !windows.contains(label))
            .cloned(),
    );
    targets
}

/// The layout notice adapter's step after a model change's notices: the selection summary, when the change moved it
/// (`library_view::publish_selection`). Call with the layout lock released.
pub(crate) fn publish_selection(app: &AppHandle) {
    if let Some(state) = app.try_state::<LayoutState>() {
        library_view::publish_selection(&state, &TauriViewEvents::new(app.clone()));
    }
}

/// A Library or Agent Presets slot's window reports that the slot got the focus inside it (`at_ms` = when, epoch ms) — sent
/// only when the focused slot changes or the window gains focus with one focused. A report that is not recorded (another
/// window, a stale generation, an earlier time) is no error — the module rules. When the order of the library slots changes,
/// every window hears the new selection summary.
#[tauri::command]
pub fn slot_focus_report(
    window: Window,
    app: AppHandle,
    state: State<'_, LayoutState>,
    slot_id: Uuid,
    generation: u64,
    at_ms: u64,
) -> Result<(), String> {
    let news = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        if let Err(dropped) = mgr.report_focus(slot_id, generation, at_ms, window.label()) {
            tracing::debug!(window = %window.label(), slot = %slot_id, ?dropped, "focus report not recorded");
            return Ok(());
        }
        library_view::ViewNews {
            selection: mgr.selection_news(),
            ..library_view::ViewNews::default()
        }
    };
    library_view::tell(&TauriViewEvents::new(app), &news);
    Ok(())
}

/// Everything the library screens draw from at mount — the four numbers' states, the shared toggles, the agent preset headers
/// and the selection summary (later changes come as the events above, each with a revision: one not above `revision` is
/// already in this read).
#[derive(Debug, Clone, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ViewStates {
    #[ts(type = "number")]
    pub revision: u64,
    pub libraries: Vec<LibraryViewNotice>,
    pub library_collapse: std::collections::BTreeMap<String, bool>,
    pub agent_presets: AgentPresetsCollapse,
    pub selection: LibrarySelection,
}

#[tauri::command]
pub fn view_states(state: State<'_, LayoutState>) -> Result<ViewStates, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    Ok(ViewStates {
        revision: mgr.notice_revision(),
        libraries: crate::layout::types::LIBRARY_NUMBERS
            .map(|number| mgr.library_view_notice(number).1)
            .collect(),
        library_collapse: mgr.library_collapse().clone(),
        agent_presets: mgr.agent_presets_collapse(),
        selection: mgr.library_selection(),
    })
}

/// The library screen's one invoke for the shell table commands it sends ([`library_view::SCREEN_COMMANDS`]) — it runs the
/// table's own handler, so the answer and a refusal (`{code, message, retry, args?}`) are the bus command's. Not a bus command
/// and not on the catalog: the LLM calls the same names over the bus.
/// Why not `forward_daemon_command` (the bus round trip): view state is the shell's own, so a screen gesture must work with the
/// daemon down and needs no daemon hop.
#[tauri::command]
pub async fn library_screen_command(
    window: Window,
    client: State<'_, Arc<DaemonClient>>,
    name: String,
    args: serde_json::Value,
) -> Result<serde_json::Value, CommandError> {
    run_screen_command(window.label(), &name, args, |name, args| {
        client.run_own_command(name, args)
    })
    .await
}

/// The invoke apart from Tauri: the window and argument checks, then `run` (the shell table's own handler) only when both pass.
async fn run_screen_command<F>(
    label: &str,
    name: &str,
    args: serde_json::Value,
    run: impl FnOnce(&str, serde_json::Value) -> Result<F, CommandError>,
) -> Result<serde_json::Value, CommandError>
where
    F: std::future::Future<Output = Result<serde_json::Value, CommandError>>,
{
    check_screen_window(label, name)?;
    check_screen_command(name, &args)?;
    run(name, args)?.await
}

/// What a launch-block window's agent preset editor sends (ADR-0499): a row's double-click (`libraryView.reveal`, find-and-focus),
/// the graph brought forward after "Show in reference graph" (`slot.focusLast`) and an area fold (`agentPresets.setCollapse`).
const BLOCK_WINDOW_COMMANDS: [&str; 3] = [
    "libraryView.reveal",
    "slot.focusLast",
    "agentPresets.setCollapse",
];

/// The main window and slot pop-outs show the library screens and send every screen command; a launch-block window
/// (`launch-blocked-*`) sends only [`BLOCK_WINDOW_COMMANDS`]; any other window none.
fn check_screen_window(label: &str, name: &str) -> Result<(), CommandError> {
    let open = if label == MAIN_WINDOW_LABEL || is_popup_label(label) {
        true
    } else {
        is_block_label(label) && BLOCK_WINDOW_COMMANDS.contains(&name)
    };
    if open {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "the library screen command {name:?} is not open to window {label:?}"
        )))
    }
}

/// The arguments the screen sends per command; every other field is refused here (`SCREEN_COMMANDS` doc — an agent field passes only as
/// an id).
fn screen_args(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "libraryView.navigate" => &["number", "folder"],
        "libraryView.back" | "libraryView.forward" => &["number"],
        "libraryView.select" => &["number", "paths", "kinds"],
        "libraryView.setLayout" => &[
            "number",
            "widths",
            "sort_column",
            "sort_descending",
            "filter",
            "expanded",
            "show_builtin",
        ],
        "libraryView.setCollapse" => &["id", "open"],
        "libraryView.open" => &["number", "view_id", "slot_id"],
        "libraryView.reveal" => &["number", "path"],
        "slot.focusLast" => &["kind", "number", "agent", "exclude", "slot_id"],
        "agentPresets.open" => &["agent"],
        "agentPresets.setCollapse" => &["area", "collapsed"],
        _ => return None,
    })
}

fn check_screen_command(name: &str, args: &serde_json::Value) -> Result<(), CommandError> {
    let (true, Some(allowed)) = (
        library_view::SCREEN_COMMANDS.contains(&name),
        screen_args(name),
    ) else {
        return Err(CommandError::invalid_argument(format!(
            "not a library screen command: {name:?} — it sends {}",
            library_view::SCREEN_COMMANDS.join(", ")
        )));
    };
    let serde_json::Value::Object(given) = args else {
        return Err(CommandError::invalid_argument(format!(
            "arguments of {name} must be an object"
        )));
    };
    let foreign: Vec<&String> = given
        .keys()
        .filter(|key| !allowed.contains(&key.as_str()))
        .collect();
    if !foreign.is_empty() {
        return Err(CommandError::invalid_argument(format!(
            "not an argument the library screen sends to {name}: {foreign:?} — it sends {}",
            allowed.join(", ")
        )));
    }
    // `SCREEN_COMMANDS` doc: an agent field reaches the handler with no daemon resolution, so only an id passes.
    match given.get("agent") {
        Some(serde_json::Value::String(id)) if Uuid::parse_str(id).is_ok() => Ok(()),
        None | Some(serde_json::Value::Null) => Ok(()),
        Some(other) => Err(CommandError::invalid_argument(format!(
            "agent of {name} must be an agent id (UUID) on the library screen path, not {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_command::ErrorCode;

    // Pinned apart from the production list: growing `SCREEN_COMMANDS` must be a decision that edits this test too.
    const INTENDED: [&str; 11] = [
        "agentPresets.open",
        "agentPresets.setCollapse",
        "libraryView.back",
        "libraryView.forward",
        "libraryView.navigate",
        "libraryView.open",
        "libraryView.reveal",
        "libraryView.select",
        "libraryView.setCollapse",
        "libraryView.setLayout",
        "slot.focusLast",
    ];

    #[test]
    fn the_screen_sends_exactly_the_intended_commands() {
        let mut listed = library_view::SCREEN_COMMANDS;
        listed.sort_unstable();
        assert_eq!(listed, INTENDED);
        for name in INTENDED {
            assert!(screen_args(name).is_some(), "{name} has an argument list");
        }
    }

    #[test]
    fn the_screen_invoke_refuses_every_other_shell_command() {
        for name in INTENDED {
            assert!(
                check_screen_command(name, &serde_json::json!({})).is_ok(),
                "{name}"
            );
        }
        for name in [
            "slot.openUnique",
            "libraryView.get",
            "window.close",
            "settings.set",
            "",
        ] {
            let refused = check_screen_command(name, &serde_json::json!({})).unwrap_err();
            assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{name}");
        }
    }

    #[test]
    fn the_screen_invoke_refuses_a_field_the_screen_never_sends() {
        let ok = serde_json::json!({ "number": 2, "view_id": "v", "slot_id": "s" });
        assert!(check_screen_command("libraryView.open", &ok).is_ok());
        for args in [
            serde_json::json!({ "number": 2, "slot_of": "agent-name" }),
            serde_json::json!({ "number": 2, "at": "left" }),
            serde_json::json!({ "number": 2, "window": "main" }),
            serde_json::json!([2]),
        ] {
            let refused = check_screen_command("libraryView.open", &args).unwrap_err();
            assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{args}");
        }
        let refused = check_screen_command(
            "libraryView.navigate",
            &serde_json::json!({ "number": 1, "folder": "m", "x": 1 }),
        )
        .unwrap_err();
        assert!(refused.message().contains("\"x\""), "{}", refused.message());
    }

    #[test]
    fn agent_presets_open_from_the_screen_takes_only_an_agent_id() {
        let id = "6f1c2b8e-1d2a-4c3b-9e4f-0a1b2c3d4e5f";
        assert!(
            check_screen_command("agentPresets.open", &serde_json::json!({ "agent": id })).is_ok()
        );
        for args in [
            serde_json::json!({ "agent": "reviewer" }),
            serde_json::json!({ "agent": id, "slot_of": id }),
            serde_json::json!({ "agent": id, "at": "left" }),
        ] {
            let refused = check_screen_command("agentPresets.open", &args).unwrap_err();
            assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{args}");
        }
    }

    #[test]
    fn agent_presets_set_collapse_from_the_screen_takes_its_area_and_state() {
        assert!(check_screen_command(
            "agentPresets.setCollapse",
            &serde_json::json!({ "area": "Presets", "collapsed": true })
        )
        .is_ok());
        let refused = check_screen_command(
            "agentPresets.setCollapse",
            &serde_json::json!({ "area": "Presets", "collapsed": true, "window": "main" }),
        )
        .unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidArgument);
    }

    // ADR-0503 d8: "Show in reference graph" brings forward exactly the viewer the request went to.
    #[test]
    fn slot_focus_last_from_the_screen_may_name_the_exact_slot() {
        let exact = serde_json::json!({
            "kind": "ReferenceGraph",
            "slot_id": "6f1c2b8e-1d2a-4c3b-9e4f-0a1b2c3d4e5f"
        });
        assert!(check_screen_command("slot.focusLast", &exact).is_ok());
        let refused = check_screen_command(
            "slot.focusLast",
            &serde_json::json!({ "kind": "ReferenceGraph", "slot": "x" }),
        )
        .unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidArgument);
    }

    #[test]
    fn slot_focus_last_from_the_screen_takes_only_an_agent_id() {
        let id = "6f1c2b8e-1d2a-4c3b-9e4f-0a1b2c3d4e5f";
        assert!(check_screen_command(
            "slot.focusLast",
            &serde_json::json!({ "kind": "AgentPresets", "agent": id })
        )
        .is_ok());
        for agent in [serde_json::json!("reviewer"), serde_json::json!(7)] {
            let refused = check_screen_command(
                "slot.focusLast",
                &serde_json::json!({ "kind": "AgentPresets", "agent": agent }),
            )
            .unwrap_err();
            assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{agent}");
        }
        let refused = check_screen_command(
            "libraryView.reveal",
            &serde_json::json!({ "path": "team/a.md", "window": "main" }),
        )
        .unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidArgument);
    }

    #[tokio::test]
    async fn the_invoke_runs_the_table_only_past_both_checks() {
        let ran = std::cell::RefCell::new(Vec::new());
        let invoke = |label, name, args| {
            run_screen_command(label, name, args, |name, args| {
                ran.borrow_mut().push((name.to_owned(), args));
                Ok(std::future::ready(Ok(serde_json::json!({ "moved": true }))))
            })
        };
        let refused = [
            (
                "launch-blocked-1",
                "libraryView.back",
                serde_json::json!({ "number": 1 }),
            ),
            (MAIN_WINDOW_LABEL, "window.close", serde_json::json!({})),
            (
                MAIN_WINDOW_LABEL,
                "libraryView.back",
                serde_json::json!({ "number": 1, "window": "main" }),
            ),
            (
                "slot-popup-3",
                "slot.focusLast",
                serde_json::json!({ "kind": "AgentPresets", "agent": "reviewer" }),
            ),
        ];
        for (label, name, args) in refused {
            let err = invoke(label, name, args).await.unwrap_err();
            assert_eq!(err.code(), ErrorCode::InvalidArgument, "{label} {name}");
        }
        assert!(
            ran.borrow().is_empty(),
            "a refused invoke ran {:?}",
            ran.borrow()
        );
        let answer = invoke(
            "slot-popup-3",
            "libraryView.back",
            serde_json::json!({ "number": 1 }),
        )
        .await
        .unwrap();
        assert_eq!(answer, serde_json::json!({ "moved": true }));
        invoke(
            "launch-blocked-1",
            "libraryView.reveal",
            serde_json::json!({ "path": "team/a.md" }),
        )
        .await
        .unwrap();
        assert_eq!(
            *ran.borrow(),
            [
                (
                    "libraryView.back".to_owned(),
                    serde_json::json!({ "number": 1 })
                ),
                (
                    "libraryView.reveal".to_owned(),
                    serde_json::json!({ "path": "team/a.md" })
                )
            ]
        );
    }

    #[test]
    fn the_main_window_and_slot_popouts_may_send_every_screen_command() {
        for name in INTENDED {
            assert!(
                check_screen_window(MAIN_WINDOW_LABEL, name).is_ok(),
                "{name}"
            );
            assert!(check_screen_window("slot-popup-3", name).is_ok(), "{name}");
        }
    }

    #[test]
    fn a_block_window_may_send_only_what_its_agent_editor_sends() {
        let mut sent: Vec<&str> = INTENDED
            .into_iter()
            .filter(|name| check_screen_window("launch-blocked-1", name).is_ok())
            .collect();
        sent.sort_unstable();
        assert_eq!(
            sent,
            [
                "agentPresets.setCollapse",
                "libraryView.reveal",
                "slot.focusLast"
            ]
        );
        let refused = check_screen_window("launch-blocked-1", "agentPresets.open").unwrap_err();
        assert_eq!(refused.code(), ErrorCode::InvalidArgument);
        assert!(
            refused.message().contains("agentPresets.open"),
            "{}",
            refused.message()
        );
    }

    #[test]
    fn any_other_window_may_send_none() {
        for label in ["spare", "x-slot-popup-1", "x-launch-blocked-1", ""] {
            for name in INTENDED {
                let refused = check_screen_window(label, name).unwrap_err();
                assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{label} {name}");
            }
        }
    }

    #[test]
    fn the_fold_notice_also_reaches_every_open_block_window_once() {
        let open = [
            "main".to_owned(),
            "slot-popup-2".to_owned(),
            "launch-blocked-1".to_owned(),
            "launch-blocked-4".to_owned(),
        ];
        assert_eq!(
            with_block_windows(
                &["slot-popup-2".to_owned(), "launch-blocked-4".to_owned()],
                &open
            ),
            ["slot-popup-2", "launch-blocked-4", "launch-blocked-1"]
        );
        assert_eq!(
            with_block_windows(&[], &open),
            ["launch-blocked-1", "launch-blocked-4"]
        );
        assert!(with_block_windows(&[], &open[..2]).is_empty());
    }
}

//! The Tauri adapter of the library view-state notices, the find-and-focus report and the library screen's invoke onto the shell
//! table (`crate::layout::library_view` · `crate::layout::find_focus` — the rules live there). What remains here: the layout lock,
//! the calling window from Tauri, and the events — emitted after the lock is released (ADR-0006).
// ADR-0428 · ADR-0493

use std::sync::Arc;

use engram_dashboard_command::CommandError;
use tauri::{AppHandle, Emitter, Manager, State, Window};
use uuid::Uuid;

use crate::daemon_client::DaemonClient;

use crate::layout::library_view::{
    self, AgentPresetsCollapse, AgentPresetsNotice, LibraryCollapseNotice, LibrarySelection,
    LibraryViewNotice, ViewStateEvents,
};
use crate::layout::manager::WindowLabel;
use crate::layout::LayoutState;

/// Shell → the windows showing one library number: that number's view state (`emit_to` each such window's label).
pub const EVT_LIBRARY_VIEW: &str = "library-view:updated";
/// Shell → every window: the open library slots in recency order with their selection kinds.
pub const EVT_LIBRARY_SELECTION: &str = "library-views:selection";
/// Shell → the windows showing a library slot: the detail toggles shared by Library 1–4.
pub const EVT_LIBRARY_COLLAPSE: &str = "library-views:collapse";
/// Shell → the windows showing an agent preset slot: the shared area headers.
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
        self.emit_to(windows, EVT_AGENT_PRESETS_COLLAPSE, notice);
    }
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
#[tauri::command]
pub async fn library_screen_command(
    client: State<'_, Arc<DaemonClient>>,
    name: String,
    args: serde_json::Value,
) -> Result<serde_json::Value, CommandError> {
    check_screen_command(&name)?;
    client.run_own_command(&name, args)?.await
}

fn check_screen_command(name: &str) -> Result<(), CommandError> {
    if library_view::SCREEN_COMMANDS.contains(&name) {
        Ok(())
    } else {
        Err(CommandError::invalid_argument(format!(
            "not a library screen command: {name:?} — it sends {}",
            library_view::SCREEN_COMMANDS.join(", ")
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_command::ErrorCode;

    #[test]
    fn the_screen_invoke_refuses_every_other_shell_command() {
        for name in library_view::SCREEN_COMMANDS {
            assert!(check_screen_command(name).is_ok(), "{name}");
        }
        for name in [
            "libraryView.open",
            "libraryView.reveal",
            "libraryView.get",
            "window.close",
            "settings.set",
            "",
        ] {
            let refused = check_screen_command(name).unwrap_err();
            assert_eq!(refused.code(), ErrorCode::InvalidArgument, "{name}");
        }
    }
}

//! "Go to location" on an agent (`crate::agent_place`), and a tab window's answer about its agent tree.
// ADR-0591

use std::sync::Arc;

use engram_dashboard_command::CommandError;
use tauri::{AppHandle, Emitter, State, WebviewWindow};
use uuid::Uuid;

use crate::agent_place::{self, AgentPlace, AgentPlacePort, RowAsk, RowAsks, EVT_SHOW_ROW};
use crate::daemon_client::DaemonClient;
use crate::layout::window_ctl::{WindowAction, WindowControl};
use crate::layout::LayoutState;
use crate::light_window::{LightWindows, PortFuture};

struct TauriPlaces<'a> {
    app: &'a AppHandle,
    client: &'a DaemonClient,
    control: &'a dyn WindowControl,
}

impl AgentPlacePort for TauriPlaces<'_> {
    fn focus_slot(&self, agent: Uuid) -> PortFuture<'_, Result<bool, CommandError>> {
        Box::pin(async move {
            // The table's own handler, as `library_screen_command` runs it.
            let args = serde_json::json!({ "kind": "AgentPresets", "agent": agent });
            let answer = self.client.run_own_command("slot.focusLast", args)?.await?;
            answer["found"].as_bool().ok_or_else(|| {
                CommandError::internal("slot.focusLast did not say whether it found an area")
            })
        })
    }

    fn ask_row(&self, window: &str, ask: RowAsk) {
        if let Err(e) = self.app.emit_to(window, EVT_SHOW_ROW, ask) {
            tracing::warn!(window, error = %e, "{EVT_SHOW_ROW} emit failed");
        }
    }

    fn bring_forward(&self, window: &str) -> Result<(), String> {
        self.control.apply(window, WindowAction::Raise).map(|_| ())
    }
}

/// A person's press in the calling window.
#[tauri::command]
pub async fn show_agent_place(
    app: AppHandle,
    window: WebviewWindow,
    windows: State<'_, Arc<LightWindows>>,
    layout: State<'_, LayoutState>,
    asks: State<'_, RowAsks>,
    client: State<'_, Arc<DaemonClient>>,
    control: State<'_, Arc<dyn WindowControl>>,
    agent: Uuid,
) -> Result<AgentPlace, CommandError> {
    let places = TauriPlaces {
        app: &app,
        client: &client,
        control: control.as_ref(),
    };
    agent_place::show(&windows, &layout, &asks, &places, window.label(), agent).await
}

/// The calling tab window's answer to question `ask` of [`EVT_SHOW_ROW`]: whether its tree has the row. `true` = it was chosen and selects the row ([`RowAsks::answer`]).
#[tauri::command]
pub fn agent_row_found(
    window: WebviewWindow,
    asks: State<'_, RowAsks>,
    ask: u64,
    found: bool,
) -> bool {
    asks.answer(window.label(), ask, found)
}

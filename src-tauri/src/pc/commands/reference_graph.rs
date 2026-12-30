//! `reference_graph_show` on a PC, and what the graph window's page asks for itself (`crate::reference_graph_window`).
// ADR-0591 · ADR-0427

use std::sync::Arc;

use engram_dashboard_command::CommandError;
use tauri::{AppHandle, State, WebviewWindow};
use uuid::Uuid;

use crate::commands::reference_graph::{deadline_for, tell_viewer};
use crate::layout::reference_graph::{GraphShowRequest, GraphShown};
use crate::layout::LayoutState;
use crate::light_window::{Asker, BlockAnchor, LightWindows};
use crate::reference_graph_window::{self, GraphAsk};
use crate::view_commands::ViewCommandBridge;

/// Hands `request` to one graph viewer and answers where it went. `human` = a person asked in the calling window: always the graph window, beside
/// the calling window, with the focus. Else an LLM: `viewer` = `"window"` asks for the graph window. `request_id` = the bus call it runs
/// for.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn reference_graph_show(
    app: AppHandle,
    window: WebviewWindow,
    windows: State<'_, Arc<LightWindows>>,
    layout: State<'_, LayoutState>,
    bridge: State<'_, Arc<ViewCommandBridge>>,
    request_id: Option<String>,
    request: GraphShowRequest,
    human: bool,
    viewer: Option<GraphPlaceWord>,
) -> Result<GraphShown, CommandError> {
    let asker = if human {
        Asker {
            window: Some(window.label().to_owned()),
            anchor: client_area(&window),
            focus: true,
        }
    } else {
        Asker::default()
    };
    let ask = GraphAsk {
        request,
        asker,
        in_window: matches!(viewer, Some(GraphPlaceWord::Window)),
    };
    let sent = reference_graph_window::show(&windows, &layout, ask, || {
        deadline_for(&bridge, window.label(), request_id.as_deref())
    })
    .await?;
    tell_viewer(&app, &sent.shown.window, sent.viewer);
    Ok(sent.shown)
}

/// A viewer an LLM asks for by name.
#[derive(Debug, Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphPlaceWord {
    Window,
}

/// The whole client area of `window` in its own px; `None` = it cannot be read, and the graph window goes over the middle of its owner.
fn client_area(window: &WebviewWindow) -> Option<BlockAnchor> {
    let size = window
        .inner_size()
        .ok()?
        .to_logical::<f64>(window.scale_factor().ok()?);
    Some(BlockAnchor {
        x: 0.0,
        y: 0.0,
        w: size.width,
        h: size.height,
    })
}

/// The viewer id the calling graph window registers with.
#[tauri::command]
pub fn reference_graph_window_viewer(
    window: WebviewWindow,
    layout: State<'_, LayoutState>,
) -> Result<Uuid, String> {
    let mgr = layout.0.lock().map_err(|e| e.to_string())?;
    mgr.graph_window_viewer(window.label())
        .ok_or_else(|| format!("{} is not the graph window", window.label()))
}

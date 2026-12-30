//! The Tauri side of the graph viewers' memory (`crate::layout::reference_graph` — the rules live there): the calls of a mounted viewer, the
//! bridge's deadline for a request id, and the event that tells one window's viewer to take its request — emitted after the layout lock is
//! released (ADR-0006). `reference_graph_show` itself is the PC's and the phone's own (`crate::pc::commands::reference_graph` ·
//! `crate::mobile::invokes`): only a PC opens a window for it.
// ADR-0427 · ADR-0594

use std::time::Instant;

use engram_dashboard_command::{CommandError, ErrorCode};
use tauri::{AppHandle, Emitter, State, Window};
use uuid::Uuid;

use crate::layout::apply;
use crate::layout::reference_graph::{GraphShown, GraphViewerError, HeldGraphRequest};
use crate::layout::LayoutState;
use crate::view_commands::ViewCommandBridge;

/// Shell → one window: "the viewer of `slot` has a request to take". The viewer listens with its own window label as
/// the target (`src/slots/reference-graph/showChannel.ts`) — the two lines are a pair, as `command:request` is.
pub const EVT_GRAPH_REQUEST: &str = "reference-graph:request";

#[derive(Clone, serde::Serialize)]
struct GraphRequestNotice {
    slot: Uuid,
}

/// The bridge's deadline for `request_id` (sent to window `label`): `None` without a request id (a call from inside the
/// window — nobody waits on a bridge deadline). A round trip that no longer waits counts as past its deadline.
pub(crate) fn deadline_for(
    bridge: &ViewCommandBridge,
    label: &str,
    request_id: Option<&str>,
) -> Result<Option<Instant>, GraphViewerError> {
    request_id
        .map(|id| {
            bridge
                .deadline_of(label, id)
                .ok_or(GraphViewerError::PastDeadline)
        })
        .transpose()
}

/// Tells the viewer of `shown` to take its request.
pub(crate) fn tell_viewer(app: &AppHandle, shown: &GraphShown) {
    let GraphShown { window, slot, .. } = shown;
    // `emit_to` succeeds with no listener too — a viewer still mounting takes the request right after it registers.
    if let Err(e) = app.emit_to(
        window.as_str(),
        EVT_GRAPH_REQUEST,
        GraphRequestNotice { slot: *slot },
    ) {
        tracing::warn!(%window, %slot, "reference graph request notice emit failed: {e}");
    }
    tracing::info!(%window, %slot, "reference graph request queued");
}

// The five viewer calls below take the calling window from Tauri (never an argument) and act only when the slot's
// tab is in that window now — a call still in flight from the window a tab just left is refused or ignored.

#[tauri::command]
pub fn reference_graph_register(
    window: Window,
    state: State<'_, LayoutState>,
    slot_id: Uuid,
    instance: String,
) -> Result<Option<String>, String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.register_graph_viewer(slot_id, instance, window.label())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reference_graph_unregister(
    window: Window,
    state: State<'_, LayoutState>,
    slot_id: Uuid,
    instance: String,
) -> Result<(), String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.unregister_graph_viewer(slot_id, &instance, window.label());
    Ok(())
}

/// A pointer-down or wheel in the viewer — `at_ms` = when it happened (epoch ms). A touch that is not kept is no
/// error (a stale instance, another window or an earlier time — the module rules).
#[tauri::command]
pub fn reference_graph_touch(
    window: Window,
    state: State<'_, LayoutState>,
    slot_id: Uuid,
    instance: String,
    at_ms: u64,
) -> Result<(), String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.touch_graph_viewer(slot_id, &instance, at_ms, window.label());
    Ok(())
}

#[tauri::command]
pub fn reference_graph_take(
    window: Window,
    state: State<'_, LayoutState>,
    slot_id: Uuid,
    instance: String,
) -> Result<Option<HeldGraphRequest>, String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    Ok(mgr.take_graph_request(slot_id, &instance, window.label()))
}

/// What the viewer shows now — `view` is its own text, `applied` the newest request it is done with. A report that is not kept because the
/// viewer is not the slot's any more is no error (the module rules).
#[tauri::command]
pub fn reference_graph_report(
    window: Window,
    state: State<'_, LayoutState>,
    slot_id: Uuid,
    instance: String,
    view: String,
    applied: Option<u64>,
) -> Result<(), String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.report_graph_view(slot_id, &instance, view, applied, window.label())
        .map_err(|e| e.to_string())
}

/// A refusal of [`apply::show_in_graph_slot`] · [`apply::show_reference_graph`]: no empty area is `CONFLICT` with `args.reason` =
/// [`apply::NO_EMPTY_SLOT_REASON`] (the screen words it; the LLM reads the text), no UI is `CONFLICT` (ADR-0447), anything else `INTERNAL` with its text.
// ADR-0503 d7 · ADR-0059
pub fn open_refusal(refused: apply::OpenGraphError) -> CommandError {
    match refused {
        apply::OpenGraphError::NoEmptySlot(text) => {
            let mut args = serde_json::Map::new();
            args.insert(
                "reason".to_string(),
                serde_json::Value::String(apply::NO_EMPTY_SLOT_REASON.to_string()),
            );
            CommandError::of(ErrorCode::Conflict, text).with_args(args)
        }
        apply::OpenGraphError::NoUi(text) => CommandError::of(ErrorCode::Conflict, text),
        refused @ (apply::OpenGraphError::Refused(_) | apply::OpenGraphError::NotRaised { .. }) => {
            CommandError::internal(refused.to_string())
        }
    }
}

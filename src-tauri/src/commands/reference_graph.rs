//! The Tauri adapter of `referenceGraph.show`'s shell memory (`crate::layout::reference_graph` — the rules live there).
//! What remains here: the layout lock, the bridge's deadline for a request id, and the event that tells one window's
//! viewer to take its request — emitted after the lock is released (ADR-0006).
// ADR-0427

use std::sync::Arc;
use std::time::Instant;

use engram_dashboard_command::{CommandError, ErrorCode};
use tauri::{AppHandle, Emitter, State, Window};
use uuid::Uuid;

use crate::commands::layout::{RouterSubs, TauriEvents};
use crate::daemon_client::DaemonClient;
use crate::layout::apply;
use crate::layout::reference_graph::{GraphShowRequest, GraphViewerOpened};
use crate::layout::LayoutState;
use crate::output_router::OutputRouter;
use crate::view_commands::ViewCommandBridge;

/// Shell → one window: "the viewer of `slot` has a request to take". The viewer listens with its own window label as
/// the target (`src/slots/reference-graph/showChannel.ts`) — the two lines are a pair, as `command:request` is.
pub const EVT_GRAPH_REQUEST: &str = "reference-graph:request";

#[derive(Clone, serde::Serialize)]
struct GraphRequestNotice {
    slot: Uuid,
}

/// The bridge's deadline for `request_id` (sent to `window`): `None` without a request id (a call from inside the
/// window — nobody waits on a bridge deadline), `Err` when that round trip is no longer waiting.
fn deadline_for(
    bridge: &ViewCommandBridge,
    window: &Window,
    request_id: Option<String>,
) -> Result<Option<Instant>, String> {
    match request_id {
        None => Ok(None),
        Some(id) => bridge
            .deadline_of(window.label(), &id)
            .map(Some)
            .ok_or_else(|| {
                "past this call's deadline (or no such request is waiting) — nothing was changed"
                    .to_string()
            }),
    }
}

// The four viewer calls below take the calling window from Tauri (never an argument) and act only when the slot's
// tab is in that window now — a call still in flight from the window a tab just left is refused or ignored.

#[tauri::command]
pub fn reference_graph_register(
    window: Window,
    state: State<'_, LayoutState>,
    slot_id: Uuid,
    instance: String,
) -> Result<(), String> {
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
) -> Result<Option<GraphShowRequest>, String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    Ok(mgr.take_graph_request(slot_id, &instance, window.label()))
}

#[tauri::command]
pub fn reference_graph_last_touched(state: State<'_, LayoutState>) -> Result<Option<Uuid>, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    Ok(mgr.last_touched_graph())
}

/// The refusal `reference_graph_open` answers: no empty area is `CONFLICT` with `args.reason` =
/// [`apply::NO_EMPTY_SLOT_REASON`] (the screen words it; the LLM reads the text), anything else `INTERNAL` with its text.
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
        apply::OpenGraphError::Refused(text) => CommandError::internal(text),
    }
}

/// Opens a viewer in main's active tab (`apply::open_reference_graph`) unless one exists by now, refused past the
/// request's deadline. A refusal is `{code, message, retry, args?}` ([`open_refusal`]).
#[tauri::command]
pub fn reference_graph_open(
    window: Window,
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    bridge: State<'_, Arc<ViewCommandBridge>>,
    request_id: Option<String>,
) -> Result<GraphViewerOpened, CommandError> {
    let deadline = deadline_for(&bridge, &window, request_id).map_err(CommandError::internal)?;
    let opened = apply::open_reference_graph(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        deadline,
    )
    .map_err(open_refusal)?;
    if opened.opened {
        tracing::info!(window = %opened.window, slot = %opened.slot, "reference graph viewer opened");
    }
    Ok(opened)
}

/// Holds `request` for the viewer of `slot_id` and tells that slot's window; answers the window label. Refused past
/// the request's deadline or when the slot no longer holds a Reference Graph.
#[tauri::command]
pub fn reference_graph_send(
    window: Window,
    app: AppHandle,
    state: State<'_, LayoutState>,
    bridge: State<'_, Arc<ViewCommandBridge>>,
    request_id: Option<String>,
    slot_id: Uuid,
    request: GraphShowRequest,
) -> Result<String, String> {
    let deadline = deadline_for(&bridge, &window, request_id)?;
    let target = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        mgr.queue_graph_request(slot_id, request, deadline, Instant::now())
            .map_err(|e| e.to_string())?
    };
    // `emit_to` succeeds with no listener too — a viewer still mounting takes the request right after it registers.
    if let Err(e) = app.emit_to(
        target.as_str(),
        EVT_GRAPH_REQUEST,
        GraphRequestNotice { slot: slot_id },
    ) {
        tracing::warn!(window = %target, slot = %slot_id, "reference graph request notice emit failed: {e}");
    }
    tracing::info!(window = %target, slot = %slot_id, "reference graph request queued");
    Ok(target)
}

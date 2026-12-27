use uuid::Uuid;

use super::ports::WindowTabsPayload;
use crate::layout::manager::MAIN_WINDOW_LABEL;
use crate::layout::rows::{self, LayoutRow, RowFilter};
use crate::layout::spatial::{resolve_spatial as resolve_spatial_token, SpatialToken};
use crate::layout::tree::SplitInfo;
use crate::layout::types::ViewSnapshot;
use crate::layout::LayoutState;

// ── Layout rows · place lookup ──────────────────────────────────────────

/// The display name of agent `agent_id` (shell name ledger); `None` if not in the ledger or the lock is poisoned. ★For display such as error text only★: do not use it to pick an agent by name (the resolver is the daemon alone — ADR-0132 · ADR-0308). (TRD S28 §4-5)
pub fn agent_display_name(state: &LayoutState, agent_id: Uuid) -> Option<String> {
    let mgr = state.0.lock().ok()?;
    mgr.agent_name(&agent_id.to_string()).map(str::to_owned)
}

/// Takes [`rows::layout_rows`] in one lock. ★Query only★: no mutation, no notification.
// ADR-0307
pub fn layout_rows(state: &LayoutState, filter: &RowFilter) -> Result<Vec<LayoutRow>, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    Ok(rows::layout_rows(&mgr, filter))
}

// ── Five read-only ────────────────────────────────────────────────────────────

// The path by which the LLM finds a split id — the snapshot (`get_view`) is a recursive type, so it cannot be carried on the command bus.
// ADR-0227
pub fn list_splits(state: &LayoutState, view_id: Uuid) -> Result<Vec<SplitInfo>, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.list_splits(view_id).map_err(|e| e.to_string())
}

// For the popup pull↔listen race. ★Query only★ — no mutation, no notification (version not raised).
pub fn get_view(state: &LayoutState, view_id: Uuid) -> Result<ViewSnapshot, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.snapshot(view_id).map_err(|e| e.to_string())
}

// Why needed: when a window mounts it must settle its own active tab (a popup knows its own window only by its own window label, and the
// active tab is backend authority), but the write path notifies only right after a change → right after boot/mount it takes
// `{tabs,active,version}` with this query and does the initial render (§3-3/G3).
pub fn list_tabs(state: &LayoutState, window: &str) -> Result<WindowTabsPayload, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.list_tabs(window)
        .map(Into::into)
        .map_err(|e| e.to_string())
}

pub fn list_windows(state: &LayoutState) -> Result<Vec<String>, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    Ok(mgr.list_windows())
}

// ★Spatial/direction token → slot id resolution (backend-authority resolver)★. If `view_id` is given, that View; if not,
// the active tab View of `window` (main if unspecified) is the target. Unknown token / nonexistent View → Err (fail-loud).
// ADR-0068
pub fn resolve_spatial(
    state: &LayoutState,
    token: &str,
    window: Option<&str>,
    view_id: Option<Uuid>,
) -> Result<Option<Uuid>, String> {
    let tok = SpatialToken::parse(token)
        .ok_or_else(|| format!("unknown spatial token: '{token}' (top-left/top-right/bottom-left/bottom-right/left/right/up/down)"))?;
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    let vid = match view_id {
        Some(v) => v,
        None => {
            let label = window.unwrap_or(MAIN_WINDOW_LABEL);
            mgr.list_tabs(label).map_err(|e| e.to_string())?.active
        }
    };
    let v = mgr
        .views
        .get(&vid)
        .ok_or_else(|| format!("view not found: {vid}"))?;
    Ok(resolve_spatial_token(&v.layout, v.focused_slot_id, tok))
}

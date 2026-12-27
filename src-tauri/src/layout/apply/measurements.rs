use crate::layout::types::UiMetrics;
use crate::layout::LayoutState;

// ── Two measurement reports ────────────────────────────────────────────────────────────
//
// `window` is the window label of the webview that reported — the thin wrapper takes it from the window Tauri supplied and passes it (not received as an argument).
// Ignoring 0 size · range rejection and keeping the previous value are borne by the manager (`ViewManager::set_window_canvas` · `set_ui_metrics`)
// .
// ADR-0227

pub fn report_window_canvas(
    state: &LayoutState,
    window: &str,
    w: u32,
    h: u32,
) -> Result<(), String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.set_window_canvas(window, w, h)
        .map_err(|e| e.to_string())
}

pub fn report_ui_metrics(
    state: &LayoutState,
    window: &str,
    metrics: UiMetrics,
) -> Result<(), String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    mgr.set_ui_metrics(window, metrics)
        .map_err(|e| e.to_string())
}

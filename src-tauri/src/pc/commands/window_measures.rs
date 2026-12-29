//! What a window webview measures of itself and reports — its canvas, its area-frame metrics and its minimum size.

use std::sync::Arc;

use tauri::{AppHandle, State, Window};

use crate::layout::{LayoutState, UiMetrics};
use crate::pc::spare::SpareState;

// ── measurement reports (webview → shell) ─────────────────────────────────────────────────────
// Neither is a bus command — on the bus the LLM could forge the canvas · metrics. They neither raise nor announce the version.
// ADR-0227
// For a window of the spare window pool (outside the model) both are recorded in the pool instead of the model (TRD S21-slot-docking §3-9 「pool」) — the model rejects an unknown label, and unrecorded there would be no measurement to move over when it is taken in.

/// The window webview tells the size of its own tab content area (integer CSS px) — `invoke('report_window_canvas', { w, h })`. It does not take the window label as an argument: one wrongly written label would overwrite another window's canvas; the injected [`Window`] is the sole authority (same rule as `report_view_commands`). `w` or `h` 0 is ignored and the previous value kept (`Ok`). A window in neither the tab model nor the spare window pool is `Err`.
#[tauri::command]
pub fn report_window_canvas(
    window: Window,
    state: State<'_, LayoutState>,
    spare: State<'_, Arc<SpareState>>,
    w: u32,
    h: u32,
) -> Result<(), String> {
    spare.report_canvas(&state, window.label(), w, h)
}

/// The window webview tells the basic metrics of the area frame — `invoke('report_ui_metrics', { metrics })`. The contract (units · range) is canonical in the [`UiMetrics`] docs; out of range is `Err` with the previous value kept. The window label comes, as in `report_window_canvas`, from the injected [`Window`].
#[tauri::command]
pub fn report_ui_metrics(
    window: Window,
    state: State<'_, LayoutState>,
    spare: State<'_, Arc<SpareState>>,
    metrics: UiMetrics,
) -> Result<(), String> {
    spare.report_metrics(&state, window.label(), metrics)
}

/// The window webview reports the minimum window size counted from its own title row (integer window px — its page px times the window's zoom, ADR-0578; applied to a normal-size window only) — `invoke('report_window_min_width', { width, height, seq, epoch })` (TRD S26-window-chrome §7-7).
/// - No window label argument — the injected [`Window`] is the sole authority (same rule as `report_window_canvas`). Not a bus command: a measurement report, not a value for the LLM to forge (ADR-0227).
/// - `seq` rises on every send within that web page (retries included); `epoch` = wall-clock ms at which that page loaded (`Math.floor(performance.timeOrigin)` — a later reload is larger). An older `epoch` than accepted, or the same `epoch` with a sequence not newer than accepted, is not recorded and `Ok` — an old attempt the web left on a deadline (including from the page before a reload) arriving late cannot overwrite the last sent value.
/// - Width or height outside 1~4096 → `Err`, that window's previous value kept.
/// - Do not make it async — it must run on the main thread so `Destroyed` cannot come between the window check and the recording (`crate::pc::chrome`).
// ADR-0303
#[tauri::command]
pub fn report_window_min_width(
    app: AppHandle,
    window: Window,
    width: u32,
    height: u32,
    seq: u32,
    epoch: u64,
) -> Result<(), String> {
    crate::pc::chrome::report_min_size(
        &app,
        window.label(),
        width,
        height,
        crate::pc::chrome::MinOrder { epoch, seq },
    )
}

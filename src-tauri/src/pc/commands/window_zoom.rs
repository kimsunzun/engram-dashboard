//! The zoom keys of one window (Ctrl+=, Ctrl+-, Ctrl+0) — an LLM names the level it wants on the bus (`window.setZoom`). A phone refuses it (`crate::mobile::invokes`).
// ADR-0578

use std::sync::Arc;

use tauri::{State, Window};

use crate::layout::window_ctl::WindowControl;
use crate::layout::zoom::{self, WindowZoom, ZoomStep};
use crate::layout::LayoutState;

/// One step of the calling window; answers the level it has now and whether the step changed it. A window not in the tab model is `Err`.
#[tauri::command]
pub fn zoom_window(
    window: Window,
    state: State<'_, LayoutState>,
    control: State<'_, Arc<dyn WindowControl>>,
    step: ZoomStep,
) -> Result<WindowZoom, String> {
    zoom::step_window_zoom(&state, &**control, window.label(), step).map_err(|e| e.to_string())
}

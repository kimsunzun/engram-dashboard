//! One zoom step of a window (Ctrl+=, Ctrl+-, Ctrl+0, Ctrl+wheel, the buttons of the zoom box) — an LLM names the percentage it wants on the bus (`window.setZoom`). A phone refuses it (`crate::mobile::invokes`).
// ADR-0578

use std::sync::Arc;

use tauri::{State, Window};

use crate::layout::window_ctl::WindowControl;
use crate::layout::zoom::{self, WindowZoom, ZoomStep};
use crate::layout::LayoutState;

/// One step of the calling window; answers the zoom it has now and whether the step changed it. A window not in the tab model is `Err`.
#[tauri::command]
pub fn zoom_window(
    window: Window,
    state: State<'_, LayoutState>,
    control: State<'_, Arc<dyn WindowControl>>,
    step: ZoomStep,
) -> Result<WindowZoom, String> {
    zoom::step_window_zoom(&state, &**control, window.label(), step).map_err(|e| e.to_string())
}

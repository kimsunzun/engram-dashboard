//! The invokes of a light window's page (`crate::light_window`): what it is, and its close. Each acts on the calling window only — the injected window is the
//! sole authority, so a page cannot close another window by naming it.
// ADR-0591

use std::sync::Arc;

use tauri::{Manager, State, WebviewWindow};

use crate::light_window::{is_light_label, LightWindowView, LightWindows};

/// The calling light window's kind and a close already asked — `Err` when the caller is not an open light window.
#[tauri::command]
pub fn light_window_view(
    window: WebviewWindow,
    windows: State<'_, Arc<LightWindows>>,
) -> Result<LightWindowView, String> {
    windows
        .view_of(window.label())
        .ok_or_else(|| format!("{} is not an open light window", window.label()))
}

/// × and Esc: asks the calling light window to close; asked again, it is destroyed at once.
#[tauri::command]
pub fn close_light_window(window: WebviewWindow) -> Result<(), String> {
    if !is_light_label(window.label()) {
        return Err(format!("{} is not a light window", window.label()));
    }
    crate::pc::windows::light_window::request_close(window.app_handle(), window.label());
    Ok(())
}

/// The page's answer to close `ask` ([`LightWindows::settle_close`]).
#[tauri::command]
pub fn settle_light_window_close(
    window: WebviewWindow,
    windows: State<'_, Arc<LightWindows>>,
    ask: u64,
    close: bool,
) {
    windows.settle_close(window.label(), ask, close);
}

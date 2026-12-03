//! tray command — a §5 control surface through which the LLM/cdp invokes tray menu actions.
//!
//! Daemon on/off is not here: start and status are `daemon_start` / `daemon_status` (commands/discovery.rs), and the stop
//! is the shell's stop path (`daemon_client::shutdown`) that the tray menu calls.

use crate::commands::window_ctl::TauriWindowControl;
use crate::layout::window_ctl::{Activation, WindowControl};
use crate::tray::actions;

/// Revive main and all pop-out windows — a show that does not steal focus, the same as bus `window.showAll` (ADR-0229 · TRD
/// S26-window-chrome §6-2 「which branch is whose」): a window before first paint is skipped, and focus is given only to main when our app is already the foreground.
/// With no UI yet (a tray-only launch) it starts the one UI build instead, whose windows show and take the foreground at first paint like a launch (ADR-0443).
/// ★Do not revert it to the tray left-click (press branch)★ — this is a surface called by the LLM · cdp, and the press branch would become a second way to steal
/// another app's foreground.
#[tauri::command]
pub fn show_main_ui(app: tauri::AppHandle) {
    TauriWindowControl::new(app).show_all(Activation::NoSteal);
}

/// Hide main and all pop-out windows — the same action as main X (ADR-0229).
#[tauri::command]
pub fn hide_main_ui(app: tauri::AppHandle) {
    actions::hide_main_ui(&app);
}

// Full app quit (best-effort daemon graceful stop, then exit). Same as the tray "full quit" item.
#[tauri::command]
pub fn quit_app(app: tauri::AppHandle) {
    actions::quit_app(&app);
}

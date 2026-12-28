//! Invokes `show_main_ui` · `hide_main_ui` — the older pair that does two of `window_control`'s actions (`commands::window_ctl`).

use tauri::AppHandle;

use crate::commands::window_ctl::show_all_invoke;
use crate::layout::window_ctl::{Activation, WindowControl};
use crate::pc::windows::ui_windows::AskedBy;
use crate::pc::windows::window_ctl::TauriWindowControl;

/// Revive main and all pop-out windows — a show that does not steal focus, the same as bus `window.showAll` (ADR-0229 · TRD
/// S26-window-chrome §6-2 「which branch is whose」): a window before first paint is skipped, and focus is given only to main when our app is already the foreground.
/// With no UI (a tray-only launch, or after Close windows) it starts the UI build instead, whose windows show and take the foreground at first paint like a launch (ADR-0443).
/// Answers as bus `window.showAll` does (`layout::commands::show_all_reply`): `{ focused, ui }` with `ui` = `shown` · `building` (call again); `Err` = that command's error text (the UI cannot open in this session · Engram is quitting · the show job gave no answer).
/// Stays sync: it no longer waits for a build, and the show it runs is a main-thread job anyway.
/// ★Do not revert it to the tray left-click (press branch)★ — this is a surface called by the LLM · cdp, and the press branch would become a second way to steal
/// another app's foreground.
#[tauri::command]
pub fn show_main_ui(app: AppHandle) -> Result<ShowMainUiReply, String> {
    let (focused, ui) =
        show_all_invoke(TauriWindowControl::new(app).show_all(Activation::NoSteal))?;
    Ok(ShowMainUiReply { focused, ui })
}

/// The answer of invoke `show_main_ui` — the fields of bus `window.showAll`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ShowMainUiReply {
    pub focused: bool,
    pub ui: String,
}

/// Hide main and all pop-out windows — the same action as main X (ADR-0229), but a command's: it never shows the first-hide notice (ADR-0456).
#[tauri::command]
pub fn hide_main_ui(app: AppHandle) {
    crate::pc::windows::ui_windows::hide_main_ui(&app, AskedBy::Command);
}
// ADR-0451: no quit invoke — Quit stops the daemon, so only the tray 「Quit」 item (a person) runs it; a page (LLM · cdp) cannot.

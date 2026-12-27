//! autostart command — §5 LLM/cdp control surface.
//!
//! ## What (ADR-0027 §53~55, ADR-0029, ADR-0455)
//! - `set_autostart`/`get_autostart`: toggle/query start at sign-in (this install's registry `Run` value on Windows —
//!   `crate::pc::sign_in`). They go through the **same entry** as the tray CheckMenuItem — the two acting parties (a human's tray
//!   click / an LLM invoke) see the same value.
//!
//! ADR-0029: the mode concept was removed (embedded/daemon unified). The old `set_mode` (mode self-relaunch switch) was deleted.

// Enable = register with the tray-only launch argument (`--hidden`), disable = delete. Written under the tray toggle's lock, and
// the tray's check follows (ADR-0444).
#[tauri::command]
pub fn set_autostart(app: tauri::AppHandle, enable: bool) -> Result<(), String> {
    crate::pc::sign_in::autostart::set_autostart(&app, enable)
}

// Query whether start at sign-in is on (the entry exists and Task Manager has not turned it off).
#[tauri::command]
pub fn get_autostart(app: tauri::AppHandle) -> Result<bool, String> {
    crate::pc::sign_in::autostart::autostart_enabled(&app)
}

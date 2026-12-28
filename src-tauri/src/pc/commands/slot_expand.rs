//! One slot over the whole tab and back (Ctrl+Shift+Enter, the slot menu) — a phone refuses it (`crate::mobile::invokes`).
// ADR-0574

use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::commands::layout::TauriEvents;
use crate::layout::{apply, LayoutState};

/// Answers whether the slot fills the tab now.
#[tauri::command]
pub fn toggle_slot_expand(
    app: AppHandle,
    state: State<'_, LayoutState>,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<bool, String> {
    apply::toggle_slot_expand(&state, &TauriEvents { app: &app }, view_id, slot_id)
}

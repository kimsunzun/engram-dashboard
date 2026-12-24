//! The Tauri adapter of the keybindings file — two commands and the change notification. No logic here: the rows, the disk checks
//!   and `rev` belong to `crate::keybindings`; this file answers, runs the write on the blocking pool and emits.
// ADR-0528 · ADR-0529

use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use crate::keybindings::{
    write_and_notify, KeybindingsEvents, KeybindingsService, KeybindingsSnapshot,
    KeybindingsWriteError, KeybindingsWriteErrorKind, KeybindingsWritten,
};

/// The published keybindings changed — the same [`KeybindingsSnapshot`] to every webview (main and pop-outs); a window applies it
/// when its `rev` is newer than the one it holds.
// ADR-0529: sent after each own write and each reload a write's disk check publishes — never for a hand edit on its own.
const EVT_KEYBINDINGS_CHANGED: &str = "keybindings:changed";

/// The published state — what the shell loaded, last wrote or last published. It does not read the file.
#[tauri::command]
pub fn keybindings_get(keybindings: State<'_, Arc<KeybindingsService>>) -> KeybindingsSnapshot {
    keybindings.get()
}

/// Replaces the user's rows with the list `rows` describes — each entry `{ keep: i }` (row `i` of the snapshot at `expectedRev`, its
/// stored value) or `{ row: … }` (written as given), `crate::keybindings::KeybindingsEntry` — when `expectedRev` is the current `rev`
/// and the file is as the shell last saw it. The answer carries the new snapshot and the recovery copy's outcome; the typed error says
/// why nothing was written ([`KeybindingsWriteErrorKind`]). A non-array `rows` is refused by argument decoding; malformed entries
/// are `invalid` only after the rev and disk checks. Runs on the blocking pool: the write waits for the disk `sync_all` (same reason
/// as `settings_set`).
#[tauri::command]
pub async fn keybindings_write(
    app: AppHandle,
    keybindings: State<'_, Arc<KeybindingsService>>,
    expected_rev: u64,
    rows: Vec<serde_json::Value>,
) -> Result<KeybindingsWritten, KeybindingsWriteError> {
    let events = TauriKeybindingsEvents { app };
    let keybindings = Arc::clone(&keybindings);
    // The write outlives the answer — if the caller goes away, the write and its notification still go through.
    match tauri::async_runtime::spawn_blocking(move || {
        write_and_notify(&keybindings, &events, expected_rev, rows)
    })
    .await
    {
        Ok(outcome) => outcome,
        Err(e) => Err(KeybindingsWriteError {
            kind: KeybindingsWriteErrorKind::Internal,
            message: format!("keybindings write did not finish: {e}"),
        }),
    }
}

struct TauriKeybindingsEvents {
    app: AppHandle,
}

impl KeybindingsEvents for TauriKeybindingsEvents {
    // Log only: the change is already on disk and published; a window that missed it gets it from `keybindings_get` or the next change.
    fn changed(&self, snapshot: &KeybindingsSnapshot) {
        if let Err(e) = self.app.emit(EVT_KEYBINDINGS_CHANGED, snapshot) {
            tracing::warn!(
                module = "keybindings",
                event = EVT_KEYBINDINGS_CHANGED,
                rev = snapshot.rev,
                "failed to send the keybindings change notification: {e}"
            );
        }
    }
}

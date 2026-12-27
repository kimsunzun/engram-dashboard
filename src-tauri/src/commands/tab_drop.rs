//! The Tauri side of a tab drop that a PC and a phone share: focusing the window that got the tab, and the notice of the result (`tab_drop:done`). The invoke `tab_drop` itself reads the input of its own side.
// ADR-0296

use tauri::{AppHandle, Emitter, Manager};

use crate::tab_drop::wire::TabDropDone;
use crate::tab_drop::DropShell;

pub const EVT_TAB_DROP_DONE: &str = "tab_drop:done";

pub(crate) struct TauriDropShell<'a> {
    pub(crate) app: &'a AppHandle,
}

impl DropShell for TauriDropShell<'_> {
    // During a drag on this path the key watch does not run — nobody reads as a release the Alt that `set_focus` synthesizes.
    fn focus(&self, label: &str) {
        let focused = match self.app.get_webview_window(label) {
            Some(window) => window.set_focus().map_err(|e| e.to_string()),
            None => Err("window not found".to_owned()),
        };
        if let Err(e) = focused {
            tracing::debug!(
                module = "dock",
                window = label,
                "could not focus the window holding the moved tab: {e}"
            );
        }
    }

    fn done(&self, source: &str, done: &TabDropDone) {
        // `emit_to` to a nonexistent label reaches no one without an error — checked first so that the skip can be logged.
        if self.app.get_webview_window(source).is_none() {
            tracing::debug!(
                module = "dock",
                window = source,
                drag = %done.drag,
                "no source window; skipping {EVT_TAB_DROP_DONE}"
            );
            return;
        }
        if let Err(e) = self.app.emit_to(source, EVT_TAB_DROP_DONE, done) {
            tracing::warn!(
                module = "dock",
                window = source,
                drag = %done.drag,
                "{EVT_TAB_DROP_DONE} emit failed: {e}"
            );
        }
    }
}

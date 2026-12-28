//! What shared code tells the side it runs on: OS window titles and the tray on a PC, a change of its state on a phone ([`ShellSurface`]). Shared code names
//! only the trait; the implementation is plugged in at start.
// ADR-0551

use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::layout::WindowTabsPayload;
use crate::ui_text::Lang;

/// One push per change. An implementation does what it has a surface for; the rest stay empty.
/// - Call without any lock held that an implementation could need (the layout's above all): called on the main thread, an implementation's main-thread job runs on the spot
///   (tauri-runtime-wry 2.11.3 `send_user_message`).
/// - A call never waits for the main thread. Calls from other threads take effect in the order they are made.
pub trait ShellSurface: Send + Sync {
    /// The tab notice `payload` was sent to the page — its `title` is the OS window's.
    fn tabs_changed(&self, _payload: &WindowTabsPayload) {}

    /// Something a status view shows changed; the implementation reads the values itself.
    fn status_changed(&self) {}

    /// The effective `ui.language` is now `lang`.
    fn language_changed(&self, _lang: Lang) {}
}

/// This process's surface — registered by `Shell::manage`, before the boot stage and any window, so every caller finds it.
pub(crate) fn of(app: &AppHandle) -> Arc<dyn ShellSurface> {
    app.state::<Arc<dyn ShellSurface>>().inner().clone()
}

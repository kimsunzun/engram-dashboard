//! The app's OS windows — whether the UI exists, building, placing, showing and hiding them, and the Tauri side of the window ports.
// ADR-0551

// The launch-block window — its host and its placing (`crate::launch_block`).
pub(crate) mod block_window;
// The one finish of every window the PC builds — webview environment, then caption styling.
pub(crate) mod caption_style;
pub(crate) mod first_paint;
pub mod placement;
pub mod popout;
pub(crate) mod ui_host;
// Showing and hiding the app's windows, for every caller, and the record of which are on screen (ADR-0229).
pub(crate) mod ui_windows;
// The Tauri adapter of the window-state port (TRD S26-window-chrome §6-2).
pub(crate) mod window_ctl;

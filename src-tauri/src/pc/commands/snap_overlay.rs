// ADR-0304 — snap overlay feature
//! The Tauri adapter of the snap layout overlay — invoke `report_max_button_rect` (TRD S26-window-chrome §8-4). Behind the shell feature `snap-overlay`, default off (user decision Q1 2026-10-24): this file · its module declaration (`pc/commands/mod.rs`) · the invoke registration (`pc/run.rs`) are compiled only with it. Without it the window fact `caption.snap_overlay` is false (`caption_chrome` of `pc/commands/tab_drop.rs`), so the web does not call this invoke.
//! - When the web reports its own maximize-button rectangle (physical px of this window's client), platform `window::snap` places or moves the overlay there, and `rect: null` lifts it. The overlay takes the cursor, so hover changes return to that window as the event [`EVT_SNAP_HOVER`] (body = bool) — the web draws the button hover with it (`src/components/layout/titleRow/snapOverlay.ts`).
//! - No window label argument — the injected window is the sole authority (same rule as `report_window_min_width`). Not a bus command: a measurement report (ADR-0227).
//! - Do not make it async: a synchronous command runs on the main thread, and the overlay window must be built on the parent window's thread (main) (`window::snap` head of platform 「thread」); from another thread platform's parent-window-thread guard (`on_parent_thread`) does nothing and rejects with `Err`, and the overlay never stands.
//! - No OS `cfg` — per-OS differences live in platform (ADR-0266 · TRD §8-3).

use engram_dashboard_platform::window::{snap, PhysRect};
use tauri::{Emitter, WebviewWindow};

/// Overlay hover change — shell → that window. Body = bool (true = entered). Paired with the same-named constant on the web (`snapOverlay.ts`).
pub const EVT_SNAP_HOVER: &str = "window:snap-hover";

/// Maximize-button rectangle — physical px of this window's client (the value the web fitted to the outside by multiplying CSS px by `devicePixelRatio`).
#[derive(Debug, Clone, Copy, serde::Deserialize)]
pub struct MaxButtonRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// `invoke('report_max_button_rect', { rect })` — a present `rect` places or moves the overlay, `null` lifts it. Width · height under 1, or an OS call failure, is `Err` (that window's overlay stays as is).
#[tauri::command]
pub fn report_max_button_rect(
    window: WebviewWindow,
    rect: Option<MaxButtonRect>,
) -> Result<(), String> {
    let Some(r) = rect else {
        return snap::remove_overlay(&window).map_err(|e| e.to_string());
    };
    let emitter = window.clone();
    snap::place_overlay(
        &window,
        PhysRect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        },
        Box::new(move |hover| {
            if let Err(e) = emitter.emit_to(emitter.label(), EVT_SNAP_HOVER, hover) {
                tracing::warn!(
                    window = emitter.label(),
                    "{EVT_SNAP_HOVER} emit failed: {e}"
                );
            }
        }),
    )
    .map_err(|e| e.to_string())
}

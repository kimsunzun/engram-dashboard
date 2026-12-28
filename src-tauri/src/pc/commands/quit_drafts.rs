//! The quit held for unwritten preset drafts (`crate::layout::preset_drafts`) — tray Quit's step before the daemon is stopped, the question in main, and the invokes that read and cancel the hold.
// ADR-0525 · ADR-0338 decisions 2 · 10

use std::sync::Arc;

use tauri::{AppHandle, Manager, State};

use crate::layout::preset_drafts::{PresetDrafts, QuitHeld, QuitStep};

/// Tray Quit's step before the daemon is stopped: the final draft writes, on the main thread without waiting. `true` = held —
/// either main comes forward and asks about the drafts that could not be written (or are still saving), or saves in flight are
/// waited for on the async runtime, unasked; the quit runs again once the hold ends (`commands::preset_drafts::TauriDraftEvents::quit_unblocked`).
// ADR-0338 decision 10
pub(crate) fn quit_held_by_drafts(app: &AppHandle) -> bool {
    let Some(drafts) = app.try_state::<Arc<PresetDrafts>>() else {
        return false;
    };
    match drafts.hold_quit() {
        QuitStep::Go => false,
        QuitStep::Held(held) => {
            tracing::warn!(
                module = "preset_drafts",
                drafts = held.drafts.len(),
                saving = held.drafts.iter().filter(|draft| draft.saving).count(),
                "quit held: draft files not written or saves still out"
            );
            show_quit_question(app);
            true
        }
        QuitStep::Waiting(hold) => {
            tracing::info!(
                module = "preset_drafts",
                hold,
                "quit waits for draft saves in flight"
            );
            let drafts = drafts.inner().clone();
            tauri::async_runtime::spawn(async move { drafts.wait_out_saves(hold).await });
            true
        }
    }
}

/// Whether a held quit's question is up in main: some drafts were not written, or their saves ran out of time. A quit that waits
/// for saves unasked has none.
pub(crate) fn quit_question_up(app: &AppHandle) -> bool {
    app.try_state::<Arc<PresetDrafts>>()
        .is_some_and(|drafts| drafts.quit_held().is_some())
}

/// Brings main forward, where a held quit's question is.
pub(crate) fn show_quit_question(app: &AppHandle) {
    crate::pc::windows::ui_windows::show_main_ui(
        app,
        crate::layout::window_ctl::Activation::TrayClick,
        crate::pc::windows::ui_windows::AskedBy::Person,
    );
}

/// The quit hold the person is asked about — main reads it on mount, since a UI built by the hold misses the event.
#[tauri::command]
pub fn draft_quit_held(drafts: State<'_, Arc<PresetDrafts>>) -> Option<QuitHeld> {
    drafts.quit_held()
}

/// [Cancel] in the held quit `hold`: that hold (or its quit already posted) ends and tray Quit asks again next time; a stale or
/// repeated [Cancel] changes nothing (`false`). There is no "go on" invoke — the quit goes on by itself once every held draft is
/// answered (ADR-0451: no page starts a quit).
#[tauri::command]
pub fn draft_quit_cancel(drafts: State<'_, Arc<PresetDrafts>>, hold: u64) -> bool {
    let cancelled = drafts.cancel_quit(hold);
    if cancelled {
        crate::pc::app_exit::rearm();
        tracing::info!(module = "preset_drafts", hold, "held quit cancelled");
    }
    cancelled
}

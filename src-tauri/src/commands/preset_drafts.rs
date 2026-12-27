//! The Tauri side of the preset edit drafts (`crate::layout::preset_drafts` — the rules live there): the webview invokes (screen
//! only — not bus commands, so the LLM cannot reach a person's draft, G52), the daemon requests over the shell's own connection
//! (the path `commands::launch_block` reads with), the events, the daemon identity read on each connect and the quit's hold.
// ADR-0525 · ADR-0338 decisions 2 · 10

use std::sync::Arc;

use engram_dashboard_command::ErrorCode;
use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::daemon_client::protocol_state;
use crate::daemon_client::{DaemonClient, PinnedFailure};
use crate::launch_block::SourceRefusal;
use crate::layout::preset_drafts::{
    ApplyMapAnswer, DaemonFailure, DraftDaemon, DraftEvents, DraftList, DraftNotice, DraftRefusal,
    DraftSnapshot, DraftsChanged, DraftsUnwritten, ForgetAnswer, MapRow, PresetDrafts, QuitHeld,
    QuitStep, RefreshAnswer, RevertAnswer, SaveAnswer,
};
use crate::layout::MAIN_WINDOW_LABEL;

/// Shell → each window holding a view of the draft: the whole entry (and a structural rewrite's map).
pub const EVT_DRAFT_UPDATED: &str = "preset-draft:updated";
/// Shell → every window: one draft's `dirty` · `saving`.
pub const EVT_DRAFTS_CHANGED: &str = "drafts:changed";
/// Shell → every window: drafts could not be written to disk, or can again.
pub const EVT_DRAFTS_UNWRITTEN: &str = "drafts:unwritten";
/// Shell → main: the quit waits on drafts whose final write failed or whose save is still out.
pub const EVT_DRAFTS_QUIT_HELD: &str = "drafts:quit-held";

// ── Daemon ────────────────────────────────────────────────────────────────────────────────────

pub(crate) struct DaemonDrafts {
    pub(crate) client: Arc<DaemonClient>,
}

impl DaemonDrafts {
    /// One request bound to connection `on` (`None` = the live one); answers its value and the generation it went out on.
    async fn request(
        &self,
        on: Option<u64>,
        name: &str,
        args: Value,
    ) -> Result<(u64, Value), DaemonFailure> {
        let cmd = protocol_state::daemon_command(name, args)
            .map_err(|e| DaemonFailure::NoAnswer(e.to_string()))?;
        let (link, reply) = match self.client.send_command_on(cmd, on).await {
            Ok((link, event)) => (link, Ok(event)),
            Err(PinnedFailure::LinkChanged) => return Err(DaemonFailure::LinkChanged),
            Err(PinnedFailure::Failed(failure)) => (0, Err(failure)),
        };
        let value = crate::commands::launch_block::daemon_answer(reply).map_err(failure_of)?;
        Ok((link, value))
    }
}

fn failure_of(refusal: SourceRefusal) -> DaemonFailure {
    match refusal {
        // The daemon's own "no outcome" answers: a save may still have been applied (the same two codes as `isNoAnswer` in
        //   `src/lib/refusalCode.ts`).
        SourceRefusal::Refused { code, message, .. }
            if [ErrorCode::Timeout, ErrorCode::OutcomeUnknown]
                .iter()
                .any(|unknown| unknown.as_str() == code) =>
        {
            DaemonFailure::NoAnswer(format!("{code}: {message}"))
        }
        SourceRefusal::Refused {
            code,
            message,
            args,
        } => DaemonFailure::Refused {
            code,
            message,
            args,
        },
        // Not sent, no answer, or an answer that could not be read — for a save the outcome is unknown either way.
        SourceRefusal::Unreachable(why) | SourceRefusal::Unreadable(why) => {
            DaemonFailure::NoAnswer(why)
        }
    }
}

fn answer_object(value: Value, name: &str) -> Result<Map<String, Value>, DaemonFailure> {
    match value {
        Value::Object(map) => Ok(map),
        _ => Err(DaemonFailure::NoAnswer(format!(
            "{name} answered no object"
        ))),
    }
}

fn answer_text(map: &Map<String, Value>, field: &str, name: &str) -> Result<String, DaemonFailure> {
    map.get(field)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| DaemonFailure::NoAnswer(format!("{name} answered no {field}")))
}

// Reads only `daemon_id` (`library.status`), `rev` (`preset.save`) and the lists the draft stores (`preset.get`); the producer is
//   the agent crate's `LibraryStatusOk` · `PresetSaveOk` · `PresetGetOk`. The shell does not depend on that crate (ADR-0270), so a
//   renamed field there compiles and its answers read as no answer here.
impl DraftDaemon for DaemonDrafts {
    fn daemon_id(&self) -> BoxFuture<'_, Result<(u64, String), DaemonFailure>> {
        Box::pin(async move {
            let (link, status) = self.request(None, "library.status", json!({})).await?;
            let status = answer_object(status, "library.status")?;
            Ok((link, answer_text(&status, "daemon_id", "library.status")?))
        })
    }

    fn preset_get<'a>(
        &'a self,
        link: u64,
        path: &'a str,
    ) -> BoxFuture<'a, Result<Map<String, Value>, DaemonFailure>> {
        Box::pin(async move {
            let (_, read) = self
                .request(Some(link), "preset.get", json!({ "path": path }))
                .await?;
            answer_object(read, "preset.get")
        })
    }

    fn preset_save(
        &self,
        link: u64,
        args: Map<String, Value>,
    ) -> BoxFuture<'_, Result<String, DaemonFailure>> {
        Box::pin(async move {
            let (_, saved) = self
                .request(Some(link), "preset.save", Value::Object(args))
                .await?;
            answer_text(&answer_object(saved, "preset.save")?, "rev", "preset.save")
        })
    }
}

/// Follows the daemon connection: each newly opened one (by generation — a drop and a reconnect between two looks count too)
/// reads the connected daemon's id, and none open forgets it. Runs for the app's life.
// ADR-0525 decision 2
pub(crate) async fn follow_daemon_identity(drafts: Arc<PresetDrafts>, client: Arc<DaemonClient>) {
    let mut opened = client.subscribe_opened();
    let mut seen: Option<u64> = None;
    loop {
        opened.borrow_and_update();
        let now = client.opened_generation();
        if now != seen {
            seen = now;
            match now {
                Some(link) => drafts.link_up(link).await,
                None => drafts.link_down(),
            }
        }
        if opened.changed().await.is_err() {
            return;
        }
    }
}

// ── Events ────────────────────────────────────────────────────────────────────────────────────

pub(crate) struct TauriDraftEvents {
    pub(crate) app: AppHandle,
}

impl DraftEvents for TauriDraftEvents {
    fn updated(&self, windows: &[String], notice: &DraftNotice) {
        for window in windows {
            if let Err(e) = self.app.emit_to(window.as_str(), EVT_DRAFT_UPDATED, notice) {
                tracing::warn!(window = %window, "{EVT_DRAFT_UPDATED} emit failed: {e}");
            }
        }
    }

    fn changed(&self, change: &DraftsChanged) {
        if let Err(e) = self.app.emit(EVT_DRAFTS_CHANGED, change) {
            tracing::warn!("{EVT_DRAFTS_CHANGED} emit failed: {e}");
        }
    }

    fn unwritten(&self, notice: &DraftsUnwritten) {
        if let Err(e) = self.app.emit(EVT_DRAFTS_UNWRITTEN, notice) {
            tracing::warn!("{EVT_DRAFTS_UNWRITTEN} emit failed: {e}");
        }
    }

    fn quit_held(&self, held: &QuitHeld) {
        if let Err(e) = self
            .app
            .emit_to(MAIN_WINDOW_LABEL, EVT_DRAFTS_QUIT_HELD, held)
        {
            tracing::warn!("{EVT_DRAFTS_QUIT_HELD} emit failed: {e}");
        }
    }

    // The quit runs again only if [Cancel] did not name this hold while the callback waited for the main thread (`take_resume`).
    fn quit_unblocked(&self, hold: u64) {
        tracing::info!(
            module = "preset_drafts",
            hold,
            "quit hold ended; the quit runs again"
        );
        let app = self.app.clone();
        let posted = self.app.run_on_main_thread(move || {
            let go_on = app
                .try_state::<Arc<PresetDrafts>>()
                .is_some_and(|drafts| drafts.take_resume(hold));
            if go_on {
                crate::app_exit::quit_app(&app);
            } else {
                tracing::info!(
                    module = "preset_drafts",
                    hold,
                    "held quit cancelled before it went on"
                );
            }
        });
        if let Err(e) = posted {
            tracing::error!(
                module = "preset_drafts",
                "held quit could not reach the main thread; not quitting: {e}"
            );
            crate::app_exit::rearm();
        }
    }
}

/// The `Destroyed` arm's part (`lib.rs`): a gone window's views go with it.
pub(crate) fn on_window_destroyed(app: &AppHandle, label: &str) {
    if let Some(drafts) = app.try_state::<Arc<PresetDrafts>>() {
        drafts.window_destroyed(label);
    }
}

// ── Quit ──────────────────────────────────────────────────────────────────────────────────────

/// Tray Quit's step before the daemon is stopped: the final draft writes, on the main thread without waiting. `true` = held —
/// either main comes forward and asks about the drafts that could not be written (or are still saving), or saves in flight are
/// waited for on the async runtime, unasked; the quit runs again once the hold ends ([`TauriDraftEvents::quit_unblocked`]).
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
    crate::ui_windows::show_main_ui(
        app,
        crate::layout::window_ctl::Activation::TrayClick,
        crate::ui_windows::AskedBy::Person,
    );
}

// ── Webview invokes ───────────────────────────────────────────────────────────────────────────

#[tauri::command]
pub async fn draft_open(
    window: WebviewWindow,
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    path: String,
) -> Result<DraftSnapshot, DraftRefusal> {
    drafts.open(window.label(), &daemon_id, &path)
}

/// What a view read: the lists in the stored shape and the file's `rev`.
#[derive(Deserialize)]
pub struct RefreshFile {
    lists: Map<String, Value>,
    rev: String,
}

#[tauri::command]
pub async fn draft_refresh(
    window: WebviewWindow,
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    path: String,
    seen_rev: u64,
    file: RefreshFile,
) -> Result<RefreshAnswer, DraftRefusal> {
    drafts.refresh(
        window.label(),
        &daemon_id,
        &path,
        seen_rev,
        file.lists,
        file.rev,
    )
}

#[tauri::command]
pub async fn draft_write(
    window: WebviewWindow,
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    path: String,
    current: Map<String, Value>,
) -> Result<u64, DraftRefusal> {
    drafts.write(window.label(), &daemon_id, &path, current)
}

#[tauri::command]
pub async fn draft_close(
    window: WebviewWindow,
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    path: String,
) -> Result<(), DraftRefusal> {
    drafts.close(window.label(), &daemon_id, &path)
}

#[tauri::command]
pub async fn draft_save(
    window: WebviewWindow,
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    path: String,
) -> Result<SaveAnswer, DraftRefusal> {
    drafts.save(Some(window.label()), &daemon_id, &path).await
}

#[tauri::command]
pub async fn draft_revert(
    window: WebviewWindow,
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    path: String,
) -> Result<RevertAnswer, DraftRefusal> {
    drafts.revert(Some(window.label()), &daemon_id, &path)
}

#[tauri::command]
pub async fn draft_save_all(
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
) -> Result<Vec<SaveAnswer>, DraftRefusal> {
    drafts.save_all(&daemon_id).await
}

#[tauri::command]
pub async fn draft_discard_all(
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
) -> Result<Vec<RevertAnswer>, DraftRefusal> {
    drafts.discard_all(&daemon_id)
}

#[tauri::command]
pub async fn draft_apply_map(
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    mapping: Vec<MapRow>,
    removed: Vec<String>,
    written: Vec<String>,
    trashed: Vec<String>,
) -> Result<ApplyMapAnswer, DraftRefusal> {
    drafts.apply_map(&daemon_id, mapping, removed, written, trashed)
}

#[tauri::command]
pub async fn draft_forget(
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
    paths: Vec<String>,
) -> Result<ForgetAnswer, DraftRefusal> {
    drafts.forget(&daemon_id, paths)
}

#[tauri::command]
pub async fn draft_list(
    drafts: State<'_, Arc<PresetDrafts>>,
    daemon_id: String,
) -> Result<DraftList, DraftRefusal> {
    drafts.list(&daemon_id)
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
        crate::app_exit::rearm();
        tracing::info!(module = "preset_drafts", hold, "held quit cancelled");
    }
    cancelled
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(code: &str) -> SourceRefusal {
        SourceRefusal::Refused {
            code: code.to_owned(),
            message: "why".to_owned(),
            args: None,
        }
    }

    /// The daemon's own "no outcome" answers leave a save's outcome unknown, as a lost connection does; any other code is a refusal.
    #[test]
    fn an_answer_that_leaves_the_outcome_unknown_is_no_refusal() {
        for code in ["TIMEOUT", "OUTCOME_UNKNOWN"] {
            assert_eq!(
                failure_of(refused(code)),
                DaemonFailure::NoAnswer(format!("{code}: why"))
            );
        }
        for code in ["NOT_FOUND", "CONFLICT", "INTERNAL"] {
            assert_eq!(
                failure_of(refused(code)),
                DaemonFailure::Refused {
                    code: code.to_owned(),
                    message: "why".to_owned(),
                    args: None,
                }
            );
        }
        for lost in [
            SourceRefusal::Unreachable("lost".to_owned()),
            SourceRefusal::Unreadable("lost".to_owned()),
        ] {
            assert_eq!(failure_of(lost), DaemonFailure::NoAnswer("lost".to_owned()));
        }
    }
}

//! The Tauri side of the preset edit drafts (`crate::layout::preset_drafts` — the rules live there): the webview invokes (screen
//! only — not bus commands, so the LLM cannot reach a person's draft, G52), the daemon requests over the shell's own connection
//! (the path `commands::launch_block` reads with), the events and the daemon identity read on each connect (the quit's hold = `pc::commands::quit_drafts`).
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
    RefreshAnswer, RevertAnswer, SaveAnswer,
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

/// Both halves of a held quit's end — what the app does once the hold is over. The quit itself is the app's, handed in where
/// [`TauriDraftEvents`] is built.
// ADR-0551
pub(crate) struct HeldQuit {
    /// Runs the quit again — on the main thread, after the hold was taken.
    pub(crate) go_on: Arc<dyn Fn() + Send + Sync>,
    /// Lets the next Quit click ask again — the quit could not be posted; without it every later click would be ignored.
    pub(crate) rearm: Arc<dyn Fn() + Send + Sync>,
}

impl HeldQuit {
    /// Hold `hold` ended: `post` hands a job to the main thread, where the quit runs again only if `take` still gets the hold.
    fn resume<E: std::fmt::Display>(
        &self,
        hold: u64,
        post: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), E>,
        take: impl FnOnce() -> bool + Send + 'static,
    ) {
        let go_on = Arc::clone(&self.go_on);
        let posted = post(Box::new(move || {
            if take() {
                go_on();
            } else {
                tracing::info!(
                    module = "preset_drafts",
                    hold,
                    "held quit cancelled before it went on"
                );
            }
        }));
        if let Err(e) = posted {
            tracing::error!(
                module = "preset_drafts",
                "held quit could not reach the main thread; not quitting: {e}"
            );
            (self.rearm)();
        }
    }
}

pub(crate) struct TauriDraftEvents {
    pub(crate) app: AppHandle,
    pub(crate) held_quit: HeldQuit,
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
        self.held_quit.resume(
            hold,
            |job| self.app.run_on_main_thread(job),
            move || {
                app.try_state::<Arc<PresetDrafts>>()
                    .is_some_and(|drafts| drafts.take_resume(hold))
            },
        );
    }
}

/// The `Destroyed` arm's part (`pc::run`): a gone window's views go with it.
pub(crate) fn on_window_destroyed(app: &AppHandle, label: &str) {
    if let Some(drafts) = app.try_state::<Arc<PresetDrafts>>() {
        drafts.window_destroyed(label);
    }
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

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use engram_dashboard_base::sync;

    use super::*;

    type Log = Arc<Mutex<Vec<&'static str>>>;

    fn note(log: &Log, call: &'static str) -> impl Fn() + Send + Sync + 'static {
        let log = log.clone();
        move || sync::lock(&log).push(call)
    }

    fn held_quit(log: &Log) -> HeldQuit {
        HeldQuit {
            go_on: Arc::new(note(log, "go_on")),
            rearm: Arc::new(note(log, "rearm")),
        }
    }

    /// The hold's take, answering `taken`.
    fn take(log: &Log, taken: bool) -> impl FnOnce() -> bool + Send + 'static {
        let noted = note(log, "take");
        move || {
            noted();
            taken
        }
    }

    // ADR-0338 decision 10
    #[test]
    fn a_held_quit_goes_on_in_the_posted_job_and_only_with_its_hold_taken() {
        for (taken, expected) in [(true, vec!["take", "go_on"]), (false, vec!["take"])] {
            let log = Log::default();
            let mut posted = None;
            held_quit(&log).resume(
                1,
                |job| {
                    posted = Some(job);
                    Ok::<(), String>(())
                },
                take(&log, taken),
            );
            assert!(sync::lock(&log).is_empty(), "nothing before the job runs");
            posted.expect("a posted job")();
            assert_eq!(*sync::lock(&log), expected);
        }
    }

    #[test]
    fn a_held_quit_that_cannot_be_posted_lets_quit_ask_again() {
        let log = Log::default();
        held_quit(&log).resume(1, |_job| Err("the event loop is gone"), take(&log, true));
        assert_eq!(*sync::lock(&log), ["rearm"]);
    }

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

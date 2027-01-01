//! Run lifetime of screen state — the boot stage (TRD S21-storage §6-5 ⓪–⑥) · starting the recorder (⑦) · attaching the answer to disk (§6-7 ⑤) · normal shutdown (§6-6). The field the four share is [`StateSession`]; the recorder's snapshot source is [`LiveSource`].
//! - The PC runs the stage ([`Boot::start`]) in the setup of a plugin (`pc::run`) registered right after the single-instance plugin: plugin setup runs inside `build()` in registration order and the single-instance plugin ends the second instance there (§6-5 facts ① · ③); only after that may the disk be changed, and the settings window (main) is created later, so the model a window first pulls is the decided one.
//! - The stage does not return `Err` — a plugin setup that did would stop the build and the app would not come up (N7 · D8); failures are logged and it continues.
//! - The restore service state is decided in one place, ⑥ (I5): no window exists yet, so every window's first `restore_status` pull sees the decided value. Decided in the user setup, one would have to keep by hand that it precedes the window-creating step (⑧ — `pc::windows::placement::restore_windows`).
//! - The shell run lock is released explicitly by [`StateSession::shutdown`]: when the event loop ends it calls `process::exit` at once (tao `platform_impl/windows/event_loop.rs` `run`), dropping neither managed state nor this field — relying on that would release the lock only when the OS withdraws the handle and a waiting new instance would block that much longer (`Drop` in `lock.rs`).

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use engram_dashboard_base::file::Claim;
use engram_dashboard_base::time::SystemClock;
use engram_dashboard_base::{logging, sync};
use tauri::{AppHandle, Emitter};

use super::boot::{
    self, BootModel, BootPlan, FsBootFiles, Guard, StateAside, UncleanEnd, CRASH_COPY_FILE,
    STATE_FILE,
};
use super::convert::{to_persisted, RestoreWarning, StateRevision};
use super::lock::{self, StateLock};
use super::restore::{
    CrashCopy, CrashCopyStatus, RestoreNotifier, RestoreService, StateFileStatus,
    EVT_RESTORE_CHANGED,
};
use super::saver::{self, CloseFlag, RequestOutcome, SaveOutcome, SaverClock, SaverHandle};
use super::schema::Screen;
use crate::data_layout::DataLayout;
use crate::layout::zoom::Zoom;
use crate::layout::{LabelSource, LayoutState, ViewManager, MAIN_WINDOW_LABEL};
use crate::settings::{SettingsService, ZOOM_DEFAULT};

/// What the boot stage fills — the same instances `Shell::manage` registers, so they exist before the first invoke (ADR-0102).
pub struct Boot {
    pub layout: LayoutState,
    /// Must be the same issuer as runtime popouts so labels do not overlap (§6-3).
    pub labels: Arc<dyn LabelSource>,
    pub session: Arc<StateSession>,
    pub restore: Arc<RestoreService>,
    /// The loaded settings — the boot model takes the effective `ui.language` and `zoom.default` before anything reads a name or a zoom from it.
    pub settings: Arc<SettingsService>,
    /// Why the data folder cannot be written, when the runner checked it and it cannot: the stage reads what is there and writes nothing beside the log.
    pub unwritable: Option<String>,
    /// The runner's rule for a state without a clean-exit mark — called once, with the log up and before the state is read.
    // ADR-0557
    pub unclean_end: Box<dyn Fn() -> UncleanEnd>,
}

/// Emits [`EVT_RESTORE_CHANGED`] to the main window when the restore state changes, and tells the shell surface. ⑥ has no window, so no receiver — the window sees the decided value with its first `restore_status` pull (I5).
struct TauriRestoreNotifier {
    app: AppHandle,
}

impl RestoreNotifier for TauriRestoreNotifier {
    fn changed(&self, status: CrashCopyStatus) {
        if let Err(e) = self
            .app
            .emit_to(MAIN_WINDOW_LABEL, EVT_RESTORE_CHANGED, status)
        {
            tracing::warn!(
                module = "state",
                ?status,
                error = %e,
                "could not notify the main window of the restore status change"
            );
        }
        // ADR-0460 decision 5: the tray greys out Close windows while the crash-copy question is open.
        crate::shell_surface::of(&self.app).status_changed();
    }
}

impl Boot {
    /// `paths` = the data folder of this run.
    pub(crate) fn start(self, app: &AppHandle, paths: DataLayout) {
        self.restore
            .set_notifier(Arc::new(TauriRestoreNotifier { app: app.clone() }));
        self.run(paths);
    }

    fn run(self, paths: DataLayout) {
        // ⓪ Writes to a different file from the daemon (`app-*.log`) — two processes sharing one file mix lines. The folder is the same data folder as the daemon, so a startup failure's two logs gather in one place.
        let log_file = logging::init_logging_with_file(&paths.logs_dir(), logging::LogKind::App);
        // If the primary folder is unusable the log path can fall under `%TEMP%`, so apart from the return value nothing tells where it writes (same reason as "decide the data folder" in the daemon's `run()`).
        tracing::info!(
            data_dir = %paths.root().display(),
            log_file = ?log_file,
            "app log file decided"
        );
        if let Some(reason) = &self.unwritable {
            tracing::error!(
                module = "state",
                data_dir = %paths.root().display(),
                %reason,
                "data folder not writable; screen state, settings and keybindings are not saved"
            );
        }
        self.run_steps(&paths.shell_run_dir(), &paths.shell_state_dir());
    }

    fn run_steps(&self, run_dir: &Path, state_dir: &Path) {
        let files = FsBootFiles::in_dir(state_dir);
        let mut plan = match &self.unwritable {
            None => {
                self.session.hold_lock(lock::acquire(run_dir));
                boot::prepare(&files, (self.unclean_end)())
            }
            // No lock: its file is a write, too, and this run has no last write another start would have to wait for.
            Some(reason) => boot::prepare_unwritable(&files, reason, (self.unclean_end)()),
        };

        let (mut model, main_is_new) = match &plan.model {
            BootModel::Default => (ViewManager::new(), true),
            BootModel::Restore(file) => {
                let mut restored =
                    ViewManager::from_persisted(file.windows.clone(), self.labels.as_ref());
                restored.warnings.iter().for_each(report_restore_warning);
                // ADR-0428
                restored.layout.restore_panels(file.panels.clone());
                // ADR-0587
                restored
                    .layout
                    .restore_settings_window_size(file.settings_window_size.map(Into::into));
                // ADR-0603
                restored
                    .layout
                    .restore_closed_terminals(file.closed_terminals.clone());
                (restored.layout, restored.main_is_new)
            }
        };
        // Before the run marker (it saves the names) and the swap — so a restart in Korean shows Korean names and titles from the first frame. Nobody has seen this model, so the windows it reports need no notification.
        // ADR-0373
        model.set_language(crate::ui_language::effective(&self.settings));
        // ADR-0589: here for the same reason; it moves no restored window.
        model.start_default_zoom(
            Zoom::of_setting(self.settings.effective(ZOOM_DEFAULT)),
            main_is_new,
        );
        let marker = boot::write_run_marker(
            &files,
            &mut plan,
            Screen {
                windows: to_persisted(&model),
                panels: model.saved_panels(),
                settings_window_size: model.settings_window_size().map(Into::into),
                closed_terminals: model.closed_terminals(),
            },
            SystemClock.wall_ms(),
        );
        let claim = boot::saver_claim(&plan, marker);

        let revision = {
            // Nobody takes this lock before the boot stage, so it cannot be poisoned; even if it were, the model is swapped whole.
            let mut layout = sync::lock(&self.layout.0);
            *layout = model;
            StateRevision::of(&layout)
        };

        let state_file = state_file_status(&plan);
        let BootPlan {
            model,
            crash_copy,
            carry_resolved,
            guard,
            ..
        } = plan;
        // Guard contract (§6-5 ③): this run saves ≡ not a guard. A guard has no recorder, so the answer is not attached to disk — guard ⅱ's source is the in-memory text the decision carried (L2).
        let saves = guard.is_none();
        let ask = crash_copy.is_some();
        self.restore.set_boot(
            crash_copy.map(|copy| CrashCopy {
                text: copy.text,
                hash: copy.hash,
                file: copy.file,
            }),
            state_file,
            saves,
        );

        let saver = saves.then(|| PendingSaver {
            source: LiveSource::new(self.layout.clone()),
            files: saver::Fs::new(state_dir.join(STATE_FILE), state_dir.join(CRASH_COPY_FILE)),
            revision,
            carry_resolved,
            claim,
        });
        tracing::info!(
            module = "state",
            restore = matches!(model, BootModel::Restore(_)),
            ask,
            state_file = state_file.as_wire(),
            marker = ?marker,
            saver = saver.is_some(),
            "boot stage — model · restore status decided"
        );
        self.session.cell().saver_start = saver;
    }
}

// TRD S21-storage §6-5 — read from the plan after the decision (③) · action (④) · run marker (⑤ — carries a guard if the re-decision just before the write rejects) are finished.
fn state_file_status(plan: &BootPlan) -> StateFileStatus {
    match plan.guard {
        Some(Guard::StateUnreadable(_)) => return StateFileStatus::Unreadable,
        // ADR-0291 R2
        Some(Guard::StateNewer { .. }) => return StateFileStatus::Newer,
        Some(Guard::FolderUnwritable(_)) => return StateFileStatus::FolderUnwritable,
        Some(Guard::CrashCopyNotWritten(_)) | None => {}
    }
    match plan.state_aside {
        Some(StateAside::CopiedAside) => StateFileStatus::CorruptCopiedAside,
        Some(StateAside::NotCopied) => StateFileStatus::CorruptNotCopied,
        None => StateFileStatus::Ok,
    }
}

pub(super) fn report_restore_warning(warning: &RestoreWarning) {
    match warning {
        RestoreWarning::Internal(_) => {
            tracing::error!(module = "state", %warning, "screen state restore")
        }
        _ => tracing::warn!(module = "state", %warning, "screen state restore"),
    }
}

/// The field shared by the boot stage · user setup · `RunEvent::Exit`. The lock is a leaf — while holding it, take or wait for no other lock (`settled`'s wait stands after releasing it).
#[derive(Default)]
pub struct StateSession {
    cell: Mutex<SessionCell>,
    /// Wakes when starting (`starting`) ends (loaded · could not start · shutdown) — the answer waits for that end ([`StateSession::resolve_crash_copy`]).
    settled: Condvar,
}

#[derive(Default)]
struct SessionCell {
    lock: Option<StateLock>,
    /// Set by boot stage ⑥ and taken out by ⑦ ([`StateSession::start_saver`]). `None` = guard (N3 — this run does not save) · already taken out.
    saver_start: Option<PendingSaver>,
    /// The recorder's closed flag between taking out the material and loading it into the field — [`StateSession::shutdown`] sets it before releasing the shell run lock; unset, a not-yet-loaded recorder would write after the lock is released and overwrite the file of a new instance that passed the gate meanwhile.
    starting: Option<CloseFlag>,
    saver: Option<SaverHandle>,
    closed: bool,
}

struct PendingSaver {
    source: LiveSource,
    files: saver::Fs,
    revision: StateRevision,
    carry_resolved: Option<String>,
    claim: Claim,
}

enum Published {
    Ready(SaverHandle),
    Absent,
    StillStarting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolveResult {
    Durable,
    /// Not attached to disk — no recorder (guard · could not start · already ended · another starting thread could not load it within the deadline) · write failure · closed · deadline exceeded.
    NotDurable,
}

impl StateSession {
    fn cell(&self) -> MutexGuard<'_, SessionCell> {
        // Only four `Option`s and one flag, so no half-changed state; a shutdown path that cannot release the lock would be worse.
        sync::lock(&self.cell)
    }

    fn hold_lock(&self, lock: Option<StateLock>) {
        self.cell().lock = lock;
    }

    /// Boot stage ⑦ — does nothing if it was a guard or already started (including an answer that came before ⑦ and started it first — [`Self::resolve_crash_copy`]).
    pub fn start_saver(&self) {
        let Some((pending, closed)) = self.take_pending() else {
            return;
        };
        match saver::spawn(
            pending.source,
            pending.files,
            SystemClock,
            pending.revision,
            pending.carry_resolved,
            pending.claim,
            closed,
        ) {
            Ok(handle) => self.publish_saver(handle),
            Err(e) => {
                self.end_start(|_| {});
                tracing::error!(
                    module = "state",
                    error = %e,
                    "could not start the writer thread — this run saves no more screen state"
                );
            }
        }
    }

    // Takes out the material to start and sets that recorder's closed flag in the field as 「starting」 — the taker must always finish with [`Self::publish_saver`] or [`Self::end_start`] (else the answer waits until the deadline).
    fn take_pending(&self) -> Option<(PendingSaver, CloseFlag)> {
        let mut cell = self.cell();
        let pending = cell.saver_start.take()?;
        let closed = CloseFlag::default();
        cell.starting = Some(closed.clone());
        Some((pending, closed))
    }

    fn end_start<T>(&self, then: impl FnOnce(&mut SessionCell) -> T) -> T {
        let out = {
            let mut cell = self.cell();
            cell.starting = None;
            then(&mut cell)
        };
        self.settled.notify_all();
        out
    }

    // Loads the started recorder into the field — if [`Self::shutdown`] ran during starting (outside the lock) it is not loaded (shutdown already closed that recorder via `starting`).
    fn publish_saver(&self, handle: SaverHandle) {
        let published = self.end_start(|cell| {
            if cell.closed {
                false
            } else {
                cell.saver = Some(handle.clone());
                true
            }
        });
        if !published {
            handle.close();
            tracing::info!(
                module = "state",
                "the exit ran while the writer was starting, so that writer is closed — nothing is written"
            );
        }
    }

    /// Passes the answered copy's hash to the recorder (`Resolve`) and waits until the deadline ([`saver::REPLY_DEADLINE`]) (TRD §6-7 ⑤).
    /// If the recorder does not exist yet it first calls ⑦ ([`Self::start_saver`]), so an answer before ⑦ does not become `NotDurable` with a recorder about to come up (not today's boot order — windows are created in ⑧ after ⑦); after a guard · already started · shutdown that call does nothing. If another thread (⑦ · another answer) is starting it waits until loaded or failed, sharing one deadline with the `Resolve` wait — else it would see no recorder and the answer would not attach to disk.
    /// Waits holding no lock, and the caller must not hold the layout lock: the recorder takes it to snapshot (`saver::SnapshotSource`), so held, the answer always exceeds the deadline.
    pub fn resolve_crash_copy(&self, hash: String) -> ResolveResult {
        self.resolve_within(hash, saver::REPLY_DEADLINE)
    }

    fn resolve_within(&self, hash: String, deadline: Duration) -> ResolveResult {
        let until = Instant::now() + deadline;
        let started = self.cell().saver.is_some();
        if !started {
            self.start_saver();
        }
        let saver = match self.published_saver(until) {
            Published::Ready(saver) => saver,
            Published::Absent => {
                tracing::info!(
                    module = "state",
                    hash = %hash,
                    "there is no writer, so the answer is not attached to disk"
                );
                return ResolveResult::NotDurable;
            }
            Published::StillStarting => {
                tracing::warn!(
                    module = "state",
                    hash = %hash,
                    "the writer did not start within the deadline, so the answer is not attached to disk"
                );
                return ResolveResult::NotDurable;
            }
        };
        let left = until.saturating_duration_since(Instant::now());
        match saver.resolve(hash.clone(), left) {
            RequestOutcome::Done(SaveOutcome::Written) => ResolveResult::Durable,
            outcome => {
                tracing::warn!(
                    module = "state",
                    hash = %hash,
                    ?outcome,
                    "could not attach the answer to disk within the deadline"
                );
                ResolveResult::NotDurable
            }
        }
    }

    // If starting, waits for its end (loaded · could not start · shutdown) until `until` and returns the recorder that was loaded. The field lock is released while waiting — the starter must take it to load. The caller leaves the log (one line per branch).
    fn published_saver(&self, until: Instant) -> Published {
        let mut cell = self.cell();
        while cell.starting.is_some() && !cell.closed {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Published::StillStarting;
            }
            cell = sync::wait_timeout(&self.settled, cell, left).0;
        }
        match cell.saver.clone() {
            Some(saver) => Published::Ready(saver),
            None => Published::Absent,
        }
    }

    /// Writes the screen's unsaved changes at once and goes on as before — no mark, the recorder keeps running. For an app that the system may end from here on without a word. Waits for the write until the deadline ([`saver::REPLY_DEADLINE`]); call it holding no lock. With no recorder (guard · not started · ended) there is nothing to write.
    // ADR-0557
    pub fn save_now(&self) {
        let saver = self.cell().saver.clone();
        let Some(saver) = saver else {
            return;
        };
        match saver.save_now(saver::REPLY_DEADLINE) {
            // A failed write is logged by the recorder, which makes it again.
            RequestOutcome::Done(_) => {}
            outcome @ (RequestOutcome::TimedOut | RequestOutcome::SaverGone) => tracing::warn!(
                module = "state",
                ?outcome,
                "save_now got no answer; screen state may not be on disk"
            ),
        }
    }

    /// `RunEvent::Exit` — waits for the normal shutdown write (`Final`) until the deadline ([`saver::REPLY_DEADLINE`]) and then releases the shell run lock (§6-6); with no recorder (guard · could not start) it only releases the lock (N7). A second call does nothing. Called on the main thread, waiting holding no lock: the recorder takes the layout lock to snapshot (`saver::SnapshotSource`).
    pub fn shutdown(&self) {
        let (saver, lock) = {
            let mut cell = self.cell();
            if std::mem::replace(&mut cell.closed, true) {
                return;
            }
            cell.saver_start = None;
            // Before releasing the lock — a recorder that is starting is not loaded yet, so the `Final` below does not reach it (field head `starting`).
            if let Some(starting) = cell.starting.take() {
                starting.close();
            }
            (cell.saver.take(), cell.lock.take())
        };
        self.settled.notify_all();
        match saver.map(|saver| saver.finish(saver::REPLY_DEADLINE)) {
            Some(RequestOutcome::Done(SaveOutcome::Written)) => {
                tracing::info!(module = "state", "recorded the normal exit")
            }
            Some(RequestOutcome::TimedOut) => {}
            Some(outcome) => tracing::warn!(
                module = "state",
                ?outcome,
                "could not record the normal exit — the next boot reads it as an abnormal exit"
            ),
            None => tracing::info!(
                module = "state",
                "no writer, so it ends without the normal exit write"
            ),
        }
        drop(lock);
    }
}

pub struct LiveSource {
    layout: LayoutState,
}

impl LiveSource {
    pub fn new(layout: LayoutState) -> Self {
        Self { layout }
    }
}

impl saver::SnapshotSource for LiveSource {
    type Revision = StateRevision;

    fn revision(&self) -> StateRevision {
        let layout = sync::lock(&self.layout.0);
        StateRevision::of(&layout)
    }

    fn snapshot(&self) -> Result<Screen, String> {
        // A poisoned model is not used — a panicked change may remain half-done, and if used, the next boot restores that shape.
        let layout = self
            .layout
            .0
            .lock()
            .map_err(|_| "the layout lock is poisoned".to_string())?;
        Ok(Screen {
            windows: to_persisted(&layout),
            panels: layout.saved_panels(),
            settings_window_size: layout.settings_window_size().map(Into::into),
            closed_terminals: layout.closed_terminals(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::path::PathBuf;

    use futures_util::FutureExt;

    use super::*;
    use crate::layout::labels::{popup_label, PopupCounter};
    use crate::layout::{
        tree, LayoutEvents, SlotContent, TabName, ViewSnapshot, WindowBounds, WindowTabsPayload,
    };
    use crate::state::codec;
    use crate::state::landing::{Landing, MonitorArea};
    use crate::state::lock::LOCK_FILE;
    use crate::state::restore::{
        AnswerEnd, RestoreCoordinator, RestorePorts, RestoreStatusView, RestoreWindows,
        SubscriptionSource,
    };
    use crate::state::saver::SnapshotSource;
    use crate::state::schema::{StateFile, STATE_VERSION};
    use crate::theme::{EffectiveThemes, ThemeControl, ThemeWindows, UiSettingsPayload};
    use crate::ui_text::Lang;
    use crate::ui_theme::UiTheme;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engram-state-boot-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("clock")
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp folder");
        dir
    }

    fn source() -> (LiveSource, LayoutState) {
        let layout = LayoutState::new();
        (LiveSource::new(layout.clone()), layout)
    }

    fn main_view(layout: &LayoutState) -> uuid::Uuid {
        layout.0.lock().unwrap().windows[MAIN_WINDOW_LABEL].active
    }

    fn read_state(dir: &Path) -> StateFile {
        let text = std::fs::read_to_string(dir.join(STATE_FILE)).expect("state.json");
        codec::decode(&text).expect("state file").0
    }

    fn lock_is_free(run_dir: &Path) -> bool {
        let file = OpenOptions::new()
            .write(true)
            .open(run_dir.join(LOCK_FILE))
            .expect("lock file");
        let free = file.try_lock().is_ok();
        if free {
            file.unlock().expect("release the held lock");
        }
        free
    }

    fn boot(layout: &LayoutState) -> (Boot, Arc<StateSession>) {
        let session = Arc::new(StateSession::default());
        let boot = Boot {
            layout: layout.clone(),
            labels: Arc::new(PopupCounter::default()),
            session: session.clone(),
            restore: Arc::new(RestoreService::new()),
            settings: Arc::new(SettingsService::load_from_dir(
                &temp_dir("settings").join("absent"),
            )),
            unwritable: None,
            unclean_end: Box::new(|| UncleanEnd::Ask),
        };
        (boot, session)
    }

    #[derive(Default)]
    struct Notices(Mutex<Vec<CrashCopyStatus>>);

    impl RestoreNotifier for Notices {
        fn changed(&self, status: CrashCopyStatus) {
            self.0.lock().unwrap().push(status);
        }
    }

    impl Notices {
        fn seen(&self) -> Vec<CrashCopyStatus> {
            self.0.lock().unwrap().clone()
        }
    }

    fn listen(boot: &Boot) -> Arc<Notices> {
        let notices = Arc::new(Notices::default());
        boot.restore.set_notifier(notices.clone());
        notices
    }

    fn previous_run(clean_exit: bool, resolved: Option<String>) -> (String, uuid::Uuid) {
        let mut previous = ViewManager::new();
        let view = previous.windows[MAIN_WINDOW_LABEL].active;
        previous.rename_tab(view, "Last tab".into()).unwrap();
        let text = codec::encode(&StateFile {
            panels: Default::default(),
            settings_window_size: None,
            closed_terminals: Vec::new(),
            version: STATE_VERSION,
            saved_at_ms: 1,
            clean_exit,
            resolved_crash_copy: resolved,
            windows: to_persisted(&previous),
        })
        .unwrap();
        (text, view)
    }

    // ── snapshot source ──

    #[test]
    fn revision_moves_with_layout_and_attrs() {
        let (source, layout) = source();
        let start = source.revision();
        assert_eq!(source.revision(), start, "the same when nothing changed");

        let view = main_view(&layout);
        layout
            .0
            .lock()
            .unwrap()
            .rename_tab(view, "New name".into())
            .unwrap();
        let after_layout = source.revision();
        assert_ne!(after_layout.layout, start.layout);

        layout
            .0
            .lock()
            .unwrap()
            .set_window_theme(MAIN_WINDOW_LABEL, Some(UiTheme::Light))
            .unwrap();
        let after_attrs = source.revision();
        assert_ne!(after_attrs.attrs, after_layout.attrs);
        assert_eq!(after_attrs.layout, after_layout.layout);
    }

    #[test]
    fn snapshot_carries_the_model() {
        let (source, layout) = source();
        let view = main_view(&layout);
        layout
            .0
            .lock()
            .unwrap()
            .rename_tab(view, "Tab to save".into())
            .unwrap();
        layout
            .0
            .lock()
            .unwrap()
            .set_window_theme(MAIN_WINDOW_LABEL, Some(UiTheme::EInk))
            .unwrap();

        let screen = source.snapshot().expect("snapshot");
        let expected = to_persisted(&layout.0.lock().unwrap());
        assert_eq!(screen.windows, expected);
        assert_eq!(screen.panels, layout.0.lock().unwrap().saved_panels());
    }

    // ADR-0587: a person's resize raises the number the recorder watches and is in the snapshot, so a quit right after it loses nothing.
    #[test]
    fn a_resized_settings_window_raises_the_revision_and_is_in_the_snapshot() {
        let (source, layout) = source();
        {
            let mut mgr = layout.0.lock().unwrap();
            let view = mgr.create_window("slot-popup-1").unwrap();
            let slot = crate::layout::tree::first_slot_id(&mgr.snapshot(view).unwrap().layout);
            let content = crate::layout::SlotContent::Settings {
                tab: "general".to_string(),
            };
            mgr.set_slot_content(view, slot, content).unwrap();
        }
        let resize = |w: f64| {
            let seen = crate::layout::WindowPlacement {
                minimized: false,
                maximized: false,
                fullscreen: false,
                scale: 1.0,
                bounds: WindowBounds::new(0.0, 0.0, w, 750.0),
            };
            let mut mgr = layout.0.lock().unwrap();
            mgr.observe_window_placement("slot-popup-1", seen).unwrap();
        };
        resize(970.0);
        assert_eq!(source.snapshot().unwrap().settings_window_size, None);
        let before = source.revision();
        resize(1200.0);
        assert_ne!(source.revision(), before);
        assert_eq!(
            source.snapshot().unwrap().settings_window_size,
            Some((1200.0, 750.0).into())
        );
    }

    #[test]
    fn a_poisoned_layout_lock_fails_the_snapshot_without_panicking() {
        let (source, layout) = source();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _guard = layout.0.lock().unwrap();
            panic!("poison");
        }));
        assert!(layout.0.is_poisoned());

        assert!(source.snapshot().is_err());
        let _ = source.revision();
    }

    // ── boot stage ①–⑥ · ⑦ · shutdown ──

    #[test]
    fn a_clean_previous_run_is_restored_marked_and_closed_cleanly() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let saved_tab = {
            let mut previous = ViewManager::new();
            let view = previous.windows[MAIN_WINDOW_LABEL].active;
            previous.rename_tab(view, "Last tab".into()).unwrap();
            previous.create_window("slot-popup-7").unwrap();
            previous
                .set_window_theme(MAIN_WINDOW_LABEL, Some(UiTheme::Dark))
                .unwrap();
            let text = codec::encode(&StateFile {
                panels: Default::default(),
                settings_window_size: None,
                closed_terminals: Vec::new(),
                version: STATE_VERSION,
                saved_at_ms: 1,
                clean_exit: true,
                resolved_crash_copy: None,
                windows: to_persisted(&previous),
            })
            .unwrap();
            std::fs::write(state_dir.join(STATE_FILE), text).unwrap();
            view
        };

        let layout = LayoutState::new();
        let (boot, session) = boot(&layout);
        let notices = listen(&boot);
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(
            notices.seen(),
            [CrashCopyStatus::None],
            "⑥ decides once (I5)"
        );
        {
            let mgr = layout.0.lock().unwrap();
            assert_eq!(
                mgr.views[&saved_tab].name,
                TabName::Named("Last tab".into())
            );
            assert_eq!(mgr.windows.len(), 2, "main + the restored popout");
            assert!(
                mgr.windows.contains_key(&popup_label(1)),
                "the popout receives a new label from this run's issuer"
            );
            assert_eq!(
                mgr.window_attrs(MAIN_WINDOW_LABEL).unwrap().theme,
                Some(UiTheme::Dark)
            );
        }
        let marker = read_state(&state_dir);
        assert!(!marker.clean_exit, "run marker");
        assert_eq!(marker.windows.len(), 2, "main · popout");
        assert!(!lock_is_free(&run_dir), "the lock is held until exit");

        session.start_saver();
        session.shutdown();
        assert!(read_state(&state_dir).clean_exit, "normal exit write");
        assert!(lock_is_free(&run_dir), "the exit releases the lock");
        session.shutdown();
    }

    /// The terminals of a saved screen are on the screen from the start, so the first write that takes one away closes it; the closes it had noted
    /// are still to be told. A screen that is not read closes nothing.
    // ADR-0603
    #[test]
    fn a_boot_model_knows_its_terminals_and_its_closed_ones_and_an_unread_screen_closes_none() {
        let id = uuid::Uuid::from_u128;
        let mut previous = ViewManager::new();
        let view = previous.windows[MAIN_WINDOW_LABEL].active;
        let slot = tree::first_slot_id(&previous.views[&view].layout);
        let content = SlotContent::Terminal {
            terminal_id: id(1),
            shell: engram_dashboard_protocol::ShellKind::PowerShell,
        };
        previous
            .set_slot_content(view, slot, content.clone())
            .unwrap();
        let text = codec::encode(&StateFile {
            panels: Default::default(),
            settings_window_size: None,
            closed_terminals: vec![id(1), id(2)],
            version: STATE_VERSION,
            saved_at_ms: 1,
            clean_exit: true,
            resolved_crash_copy: None,
            windows: to_persisted(&previous),
        })
        .unwrap();

        for (saved, closed_first, closed_then) in [
            (text.clone(), vec![id(2)], vec![id(1), id(2)]),
            (
                text.replace("\"version\": 1", "\"version\": 2"),
                vec![],
                vec![],
            ),
            ("{broken".to_owned(), vec![], vec![]),
        ] {
            let (run_dir, state_dir) = (temp_dir("run"), temp_dir("state"));
            std::fs::write(state_dir.join(STATE_FILE), &saved).unwrap();
            let layout = LayoutState::new();
            let (boot, session) = boot(&layout);
            boot.run_steps(&run_dir, &state_dir);

            {
                let mut mgr = layout.0.lock().unwrap();
                assert_eq!(mgr.closed_terminals(), closed_first);
                let view = mgr.windows[MAIN_WINDOW_LABEL].active;
                let slot = tree::first_slot_id(&mgr.views[&view].layout);
                let read = mgr.slot_content(view, slot).unwrap() == content;
                assert_eq!(read, !closed_first.is_empty());
                mgr.set_slot_content(view, slot, SlotContent::Empty)
                    .unwrap();
                mgr.note_closed_terminals();
                assert_eq!(mgr.closed_terminals(), closed_then);
            }
            // The next start hears of what this one could not tell.
            session.start_saver();
            session.shutdown();
            if boot.restore.status().saves {
                assert_eq!(read_state(&state_dir).closed_terminals, closed_then);
            }
        }
    }

    #[test]
    fn a_first_boot_writes_the_default_model_as_the_marker() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state").join("absent");
        let layout = LayoutState::new();
        let (boot, _session) = boot(&layout);
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(
            boot.restore.status().state_file,
            StateFileStatus::Ok,
            "a missing file is ok"
        );
        assert!(boot.restore.status().saves, "not a guard — it saves");
        let marker = read_state(&state_dir);
        assert!(!marker.clean_exit);
        assert_eq!(
            marker.windows,
            to_persisted(&layout.0.lock().unwrap()),
            "what the marker holds is the memory model"
        );
    }

    #[test]
    fn a_korean_setting_names_the_boot_model_in_korean_before_any_write() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state").join("absent");
        let config = temp_dir("settings-ko");
        std::fs::write(config.join("settings.json"), r#"{"ui.language":"ko"}"#).unwrap();
        let layout = LayoutState::new();
        let (mut boot, _session) = boot(&layout);
        boot.settings = Arc::new(SettingsService::load_from_dir(&config));
        boot.run_steps(&run_dir, &state_dir);

        let mgr = layout.0.lock().unwrap();
        assert_eq!(mgr.language(), Lang::Ko);
        let tabs = mgr.list_tabs(MAIN_WINDOW_LABEL).unwrap();
        assert_eq!(tabs.tabs[0].name, "빈 칸"); // hangul-ok: the Korean UI table
        assert_eq!(
            crate::layout::apply::WindowTabsPayload::from(tabs).title,
            "빈 칸 - Engram:1" // hangul-ok: the Korean UI table
        );
        assert_eq!(
            read_state(&state_dir).windows,
            to_persisted(&mgr),
            "the run marker saved the Korean names"
        );
    }

    // ADR-0589: only a main with nothing saved starts at the default; a restored window keeps the zoom it was saved with, also one at 100%.
    #[test]
    fn the_boot_model_takes_the_default_zoom_and_moves_no_restored_window() {
        let saved = |with_main: bool| {
            let mut previous = ViewManager::new();
            previous.create_window("slot-popup-7").unwrap();
            let mut windows = to_persisted(&previous);
            windows.retain(|entry| with_main || entry.id != MAIN_WINDOW_LABEL);
            codec::encode(&StateFile {
                panels: Default::default(),
                settings_window_size: None,
                closed_terminals: Vec::new(),
                version: STATE_VERSION,
                saved_at_ms: 1,
                clean_exit: true,
                resolved_crash_copy: None,
                windows,
            })
            .unwrap()
        };
        for (text, stored, main, default) in [
            (None, "125", 125, 125),
            (Some(saved(true)), "125", 100, 125),
            (Some(saved(false)), "125", 125, 125),
            (None, "120", 100, 100),
        ] {
            let run_dir = temp_dir("run");
            let state_dir = temp_dir("state");
            let restored = text.is_some();
            if let Some(text) = text {
                std::fs::write(state_dir.join(STATE_FILE), text).unwrap();
            }
            let config = temp_dir("settings-zoom");
            let settings = format!(r#"{{"zoom.default":"{stored}"}}"#);
            std::fs::write(config.join("settings.json"), &settings).unwrap();
            let layout = LayoutState::new();
            let (mut boot, _session) = boot(&layout);
            boot.settings = Arc::new(SettingsService::load_from_dir(&config));
            boot.run_steps(&run_dir, &state_dir);

            let mgr = layout.0.lock().unwrap();
            assert_eq!(mgr.default_zoom().percent(), default, "{stored}");
            for (label, window) in &mgr.windows {
                let percent = if label == MAIN_WINDOW_LABEL {
                    main
                } else {
                    100
                };
                assert_eq!(window.attrs.zoom.percent(), percent, "{label}, {stored}");
            }
            assert_eq!(mgr.windows.len(), if restored { 2 } else { 1 });
            assert_eq!(
                read_state(&state_dir).windows,
                to_persisted(&mgr),
                "the run marker saved it"
            );
            assert_eq!(
                std::fs::read_to_string(config.join("settings.json")).unwrap(),
                settings,
                "the file stays as it is"
            );
        }
    }

    #[test]
    fn the_default_setting_boots_in_english() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state").join("absent");
        let layout = LayoutState::new();
        let (boot, _session) = boot(&layout);
        boot.run_steps(&run_dir, &state_dir);

        let mgr = layout.0.lock().unwrap();
        assert_eq!(mgr.language(), Lang::En);
        assert_eq!(
            mgr.list_tabs(MAIN_WINDOW_LABEL).unwrap().tabs[0].name,
            "Empty slot"
        );
    }

    #[test]
    fn an_unreadable_state_file_guards_the_run_and_never_starts_a_saver() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        // A folder is neither 「none」 nor 「unusable file」 but a read IO failure (I3) — guard.
        std::fs::create_dir(state_dir.join(STATE_FILE)).unwrap();
        let layout = LayoutState::new();
        let (boot, session) = boot(&layout);
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(boot.restore.status().crash_copy, CrashCopyStatus::None);
        assert_eq!(
            boot.restore.status().state_file,
            StateFileStatus::Unreadable,
            "guard ⅰ — ⑥ decides even without a copy"
        );
        assert!(!boot.restore.status().saves, "guard ⅰ — does not save");
        assert!(session.cell().saver_start.is_none(), "no writer material");
        assert!(
            state_dir.join(STATE_FILE).is_dir(),
            "does not write the run marker"
        );
        session.start_saver();
        assert!(session.cell().saver.is_none(), "⑦ starts nothing");

        session.shutdown();
        assert!(
            lock_is_free(&run_dir),
            "even with a guard the exit releases the lock"
        );
        assert!(state_dir.join(STATE_FILE).is_dir());
    }

    /// ADR-0291 R2: a `state.json` written by a newer version is a guard — announced as `newer` · without a recorder · file bytes as they are.
    #[test]
    fn a_newer_state_file_is_reported_as_newer_and_left_byte_for_byte() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let newer = r#"{"version":2,"saved_at_ms":1,"clean_exit":true,"windows":[]}"#;
        std::fs::write(state_dir.join(STATE_FILE), newer).unwrap();
        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(boot.restore.status().state_file, StateFileStatus::Newer);
        assert!(!boot.restore.status().saves, "guard — does not save");
        assert!(session.cell().saver_start.is_none(), "no writer material");
        session.shutdown();
        assert_eq!(
            std::fs::read_to_string(state_dir.join(STATE_FILE)).unwrap(),
            newer
        );
        assert!(
            !state_dir.join("state.json.corrupt").exists(),
            "not copied aside"
        );
    }

    #[test]
    fn an_unusable_state_file_kept_aside_is_reported_from_the_first_status() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        std::fs::write(state_dir.join(STATE_FILE), "{broken").unwrap();
        let (boot, session) = boot(&LayoutState::new());
        let notices = listen(&boot);
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(
            boot.restore.status().state_file,
            StateFileStatus::CorruptCopiedAside
        );
        assert!(
            boot.restore.status().saves,
            "an unusable file is not a guard — it saves"
        );
        assert_eq!(
            notices.seen(),
            [CrashCopyStatus::None],
            "⑥ decides even without a copy"
        );
        assert_eq!(
            std::fs::read_to_string(state_dir.join("state.json.corrupt")).unwrap(),
            "{broken"
        );
        session.shutdown();
    }

    #[test]
    fn an_unusable_state_file_that_could_not_be_kept_aside_is_reported_as_such() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        std::fs::write(state_dir.join(STATE_FILE), "{broken").unwrap();
        // A non-empty folder is in the place to copy aside — the rename that swaps it for a file fails.
        let blocker = state_dir.join("state.json.corrupt");
        std::fs::create_dir(&blocker).unwrap();
        std::fs::write(blocker.join("x"), "x").unwrap();
        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(
            boot.restore.status().state_file,
            StateFileStatus::CorruptNotCopied
        );
        assert!(
            boot.restore.status().saves,
            "a copy-aside failure is not a guard either (D8)"
        );
        assert!(
            !read_state(&state_dir).clean_exit,
            "the run marker replaced the original (D8)"
        );
        session.shutdown();
    }

    #[test]
    fn the_state_file_status_reads_the_state_file_only() {
        let plan = |guard: Option<Guard>, state_aside: Option<StateAside>| BootPlan {
            model: BootModel::Default,
            actions: Vec::new(),
            crash_copy: None,
            carry_resolved: None,
            guard,
            state_aside,
            claim: Claim::NotYet,
        };
        let unreadable = || Some(Guard::StateUnreadable("locked".into()));
        let not_written = || Some(Guard::CrashCopyNotWritten("a newer version's copy".into()));
        for (guard, aside, expected) in [
            (None, None, StateFileStatus::Ok),
            (unreadable(), None, StateFileStatus::Unreadable),
            (
                Some(Guard::StateNewer { found: 2 }),
                None,
                StateFileStatus::Newer,
            ),
            (not_written(), None, StateFileStatus::Ok),
            (
                None,
                Some(StateAside::CopiedAside),
                StateFileStatus::CorruptCopiedAside,
            ),
            (
                None,
                Some(StateAside::NotCopied),
                StateFileStatus::CorruptNotCopied,
            ),
        ] {
            let label = format!("{guard:?} · {aside:?}");
            assert_eq!(state_file_status(&plan(guard, aside)), expected, "{label}");
        }
    }

    // ── crash copy · restore service (⑥) · attaching the answer to the disk ──

    #[test]
    fn an_unclean_previous_run_becomes_the_crash_copy_and_awaits_an_answer() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, saved_tab) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();

        let layout = LayoutState::new();
        let (boot, session) = boot(&layout);
        let notices = listen(&boot);
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(
            std::fs::read_to_string(state_dir.join(CRASH_COPY_FILE)).unwrap(),
            raw,
            "copy = the previous run's state.json raw text"
        );
        assert_eq!(
            notices.seen(),
            [CrashCopyStatus::Awaiting],
            "⑥ decides once (I5)"
        );
        assert_eq!(boot.restore.status().windows, Some(1), "main only");
        let status = boot.restore.status();
        assert!(status.saves, "not a guard — this run saves");
        assert_eq!(status.durable, Some(true), "while asking it equals saves");
        assert!(
            !layout.0.lock().unwrap().views.contains_key(&saved_tab),
            "the default screen while asking"
        );
        assert!(!read_state(&state_dir).clean_exit, "run marker");
        {
            let ticket = boot.restore.begin_answer().unwrap();
            assert_eq!(ticket.copy().text, raw);
        }

        session.start_saver();
        let hash = codec::crash_copy_hash(&raw);
        assert_eq!(
            session.resolve_crash_copy(hash.clone()),
            ResolveResult::Durable
        );
        assert!(
            !state_dir.join(CRASH_COPY_FILE).exists(),
            "after attaching the answer to disk the copy is removed"
        );
        assert_eq!(read_state(&state_dir).resolved_crash_copy, Some(hash));
        session.shutdown();
        assert!(lock_is_free(&run_dir));
    }

    #[test]
    fn an_unanswered_copy_survives_a_clean_exit_and_is_asked_again() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
        {
            let (boot, session) = boot(&LayoutState::new());
            boot.run_steps(&run_dir, &state_dir);
            session.start_saver();
            session.shutdown();
        }
        assert!(read_state(&state_dir).clean_exit);

        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(
            std::fs::read_to_string(state_dir.join(CRASH_COPY_FILE)).unwrap(),
            raw,
            "a normal exit does not remove the copy (D6)"
        );
        assert_eq!(boot.restore.status().crash_copy, CrashCopyStatus::Awaiting);
        session.shutdown();
    }

    #[test]
    fn a_crash_copy_that_cannot_be_read_guards_the_run_and_asks_from_memory() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
        // A folder is neither 「none」 nor 「unusable file」 but a read IO failure (I3) — it is not known whether it may be overwritten.
        std::fs::create_dir(state_dir.join(CRASH_COPY_FILE)).unwrap();

        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);

        let status = boot.restore.status();
        assert!(!status.saves, "guard ⅱ — this run does not save");
        assert_eq!(status.durable, Some(false), "while asking it equals saves");
        assert_eq!(
            status.state_file,
            StateFileStatus::Ok,
            "guard ⅱ is not put into state_file"
        );
        {
            let ticket = boot
                .restore
                .begin_answer()
                .expect("asks even under guard ⅱ");
            assert_eq!(
                ticket.copy().text,
                raw,
                "restore source = the state.json raw text in memory (L2)"
            );
        }
        assert!(
            session.cell().saver_start.is_none(),
            "guard — no writer material"
        );
        assert_eq!(
            std::fs::read_to_string(state_dir.join(STATE_FILE)).unwrap(),
            raw,
            "the state.json bytes on disk as is"
        );
        session.start_saver();
        assert_eq!(
            session.resolve_crash_copy(codec::crash_copy_hash(&raw)),
            ResolveResult::NotDurable
        );
        session.shutdown();
    }

    // For guard ⅱ, once `state_file` has answered `ok`, the only field that carries that fact is `saves` (guard ⅱ notice — ADR-0276).
    #[test]
    fn a_run_that_could_not_write_the_crash_copy_still_says_so_after_the_answer() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
        std::fs::create_dir(state_dir.join(CRASH_COPY_FILE)).unwrap();

        let layout = LayoutState::new();
        let (boot, session) = boot(&layout);
        let coordinator = RestoreCoordinator::new(
            boot.restore.clone(),
            layout,
            session.clone(),
            boot.labels.clone(),
        );
        boot.run_steps(&run_dir, &state_dir);
        session.start_saver();

        let reply = coordinator.answer(false).expect("decline");

        assert!(!reply.durable, "no writer");
        assert_eq!(
            boot.restore.status(),
            RestoreStatusView {
                crash_copy: CrashCopyStatus::Answered,
                saved_at_ms: None,
                windows: None,
                tabs: None,
                durable: None,
                saves: false,
                state_file: StateFileStatus::Ok,
            }
        );
        session.shutdown();
    }

    #[test]
    fn an_unreadable_state_file_with_an_unanswered_copy_asks_without_durability() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(CRASH_COPY_FILE), &raw).unwrap();
        // A folder is neither 「none」 nor 「unusable file」 but a read IO failure (I3) — guard ⅰ.
        std::fs::create_dir(state_dir.join(STATE_FILE)).unwrap();

        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);

        let status = boot.restore.status();
        assert_eq!(status.crash_copy, CrashCopyStatus::Awaiting);
        assert!(!status.saves);
        assert_eq!(status.durable, Some(false));
        assert_eq!(status.state_file, StateFileStatus::Unreadable);

        let ticket = boot.restore.begin_answer().unwrap();
        boot.restore.finish_answer(ticket, AnswerEnd::Answered);
        let answered = boot.restore.status();
        assert!(!answered.saves, "unchanged even after answering");
        assert_eq!(answered.state_file, StateFileStatus::Unreadable);
        session.shutdown();
    }

    #[test]
    fn an_answered_hash_rides_the_marker_and_the_saver_when_the_copy_cannot_be_read() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(true, Some("h".into()));
        std::fs::write(state_dir.join(STATE_FILE), raw).unwrap();
        std::fs::create_dir(state_dir.join(CRASH_COPY_FILE)).unwrap();

        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);

        assert_eq!(boot.restore.status().crash_copy, CrashCopyStatus::None);
        assert_eq!(read_state(&state_dir).resolved_crash_copy, Some("h".into()));
        assert_eq!(
            session
                .cell()
                .saver_start
                .as_ref()
                .and_then(|pending| pending.carry_resolved.clone()),
            Some("h".into())
        );
        session.shutdown();
    }

    #[test]
    fn an_answer_before_the_saver_step_starts_the_saver_and_sticks_to_disk() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();

        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);
        assert!(session.cell().saver.is_none(), "before ⑦");

        let hash = codec::crash_copy_hash(&raw);
        assert_eq!(
            session.resolve_crash_copy(hash.clone()),
            ResolveResult::Durable
        );
        assert!(!state_dir.join(CRASH_COPY_FILE).exists());
        assert_eq!(read_state(&state_dir).resolved_crash_copy, Some(hash));
        assert!(
            session.cell().saver_start.is_none(),
            "the answer used ⑦'s material"
        );

        session.start_saver();
        session.shutdown();
        assert!(
            read_state(&state_dir).clean_exit,
            "the writer the answer started records the normal exit"
        );
        assert!(lock_is_free(&run_dir));
    }

    /// "Start new session" closes the old screen's terminals, but for one this run shows, once the discard is on disk, and wakes who tells the daemon,
    /// before any UI build too. A discard the writer could not save closes none: the old screen can be asked about again.
    // ADR-0603
    #[test]
    fn start_new_session_closes_the_old_screens_terminals_once_the_discard_is_saved() {
        let id = uuid::Uuid::from_u128;
        let terminal = |n| SlotContent::Terminal {
            terminal_id: id(n),
            shell: engram_dashboard_protocol::ShellKind::Cmd,
        };
        let main_slot = |mgr: &ViewManager| {
            let view = mgr.windows[MAIN_WINDOW_LABEL].active;
            (view, tree::first_slot_id(&mgr.views[&view].layout))
        };
        let mut previous = ViewManager::new();
        let (view, slot) = main_slot(&previous);
        let beside = previous
            .split_slot(view, slot, crate::layout::SplitDir::LeftRight)
            .unwrap();
        for (slot, n) in [(slot, 1), (beside, 2)] {
            previous.set_slot_content(view, slot, terminal(n)).unwrap();
        }
        let raw = codec::encode(&StateFile {
            panels: Default::default(),
            settings_window_size: None,
            closed_terminals: vec![id(3)],
            version: STATE_VERSION,
            saved_at_ms: 1,
            clean_exit: false,
            resolved_crash_copy: None,
            windows: to_persisted(&previous),
        })
        .unwrap();

        for saved in [true, false] {
            let (run_dir, state_dir) = (temp_dir("run"), temp_dir("state"));
            std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
            let layout = LayoutState::new();
            let (boot, session) = boot(&layout);
            let coordinator = RestoreCoordinator::new(
                boot.restore.clone(),
                layout.clone(),
                session.clone(),
                boot.labels.clone(),
            );
            let terminals = Arc::new(crate::terminals::Terminals::default());
            coordinator.attach_terminals(terminals.clone());
            boot.run_steps(&run_dir, &state_dir);
            session.start_saver();
            {
                let mut mgr = layout.0.lock().unwrap();
                let (view, slot) = main_slot(&mgr);
                mgr.set_slot_content(view, slot, terminal(2)).unwrap();
                mgr.note_closed_terminals();
            }
            if !saved {
                // Neither read nor replaced: the write is refused.
                std::fs::remove_file(state_dir.join(STATE_FILE)).unwrap();
                std::fs::create_dir(state_dir.join(STATE_FILE)).unwrap();
            }

            let reply = coordinator.answer(false).expect("declined");

            assert_eq!(reply.durable, saved);
            let closed = layout.0.lock().unwrap().closed_terminals();
            let expected = if saved { vec![id(1), id(3)] } else { vec![] };
            assert_eq!(closed, expected, "saved={saved}");
            assert_eq!(terminals.woken().now_or_never().is_some(), saved);
            session.shutdown();
        }
    }

    // The file here is one a writable folder would restore and save over.
    #[test]
    fn an_unwritable_folder_has_its_own_status_and_starts_no_saver() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, saved_tab) = previous_run(true, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();

        let layout = LayoutState::new();
        let (mut boot, session) = boot(&layout);
        boot.unwritable = Some("read-only".into());
        boot.run_steps(&run_dir, &state_dir);

        let status = boot.restore.status();
        assert_eq!(status.state_file, StateFileStatus::FolderUnwritable);
        assert_eq!(status.state_file.as_wire(), "folder_unwritable");
        assert!(!status.saves);
        assert!(session.cell().saver_start.is_none());
        assert!(
            layout.0.lock().unwrap().views.contains_key(&saved_tab),
            "what could be read is still shown"
        );
        session.shutdown();
    }

    #[test]
    fn an_unwritable_folder_gets_no_file_and_still_asks_about_an_unclean_exit() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
        let names = |dir: &Path| -> Vec<_> {
            std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect()
        };

        let (mut boot, session) = boot(&LayoutState::new());
        boot.unwritable = Some("read-only".into());
        boot.run_steps(&run_dir, &state_dir);

        let status = boot.restore.status();
        assert_eq!(status.state_file, StateFileStatus::FolderUnwritable);
        assert_eq!(status.crash_copy, CrashCopyStatus::Awaiting);
        session.shutdown();
        assert!(names(&run_dir).is_empty(), "no lock file");
        assert_eq!(names(&state_dir), [STATE_FILE], "no crash copy");
        assert_eq!(
            std::fs::read_to_string(state_dir.join(STATE_FILE)).unwrap(),
            raw,
            "no run marker"
        );
    }

    // ADR-0557
    #[test]
    fn save_now_puts_the_screen_on_disk_without_a_mark_and_the_session_goes_on() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let layout = LayoutState::new();
        let (boot, session) = boot(&layout);
        boot.run_steps(&run_dir, &state_dir);
        session.start_saver();
        let rename = |name: &str| {
            let view = main_view(&layout);
            layout
                .0
                .lock()
                .unwrap()
                .rename_tab(view, name.into())
                .unwrap();
            to_persisted(&layout.0.lock().unwrap())
        };

        let first = rename("Before the pause");
        session.save_now();
        let written = read_state(&state_dir);
        assert_eq!(written.windows, first);
        assert!(!written.clean_exit);
        assert!(!lock_is_free(&run_dir), "the session is still open");

        let second = rename("After the pause");
        session.save_now();
        assert_eq!(read_state(&state_dir).windows, second);
        let third = rename("At the end");
        session.shutdown();
        let written = read_state(&state_dir);
        assert_eq!(written.windows, third);
        assert!(written.clean_exit);

        session.save_now();
        assert!(read_state(&state_dir).clean_exit, "nothing after the end");
    }

    #[test]
    fn save_now_writes_nothing_in_a_run_that_does_not_save() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let layout = LayoutState::new();
        let (mut boot, session) = boot(&layout);
        boot.unwritable = Some("read-only".into());
        boot.run_steps(&run_dir, &state_dir);
        session.start_saver();
        let view = main_view(&layout);
        layout
            .0
            .lock()
            .unwrap()
            .rename_tab(view, "Lost".into())
            .unwrap();

        session.save_now();

        assert!(!state_dir.join(STATE_FILE).exists());
        session.shutdown();
    }

    #[test]
    fn resolving_without_a_saver_is_not_durable() {
        let session = StateSession::default();
        assert_eq!(
            session.resolve_crash_copy("h".into()),
            ResolveResult::NotDurable
        );
    }

    #[test]
    fn shutdown_without_a_saver_still_releases_the_lock() {
        let run_dir = temp_dir("run");
        let session = StateSession::default();
        session.hold_lock(lock::acquire(&run_dir));
        assert!(!lock_is_free(&run_dir));

        session.shutdown();
        assert!(lock_is_free(&run_dir));
    }

    #[test]
    fn a_saver_started_while_shutdown_ran_is_closed_instead_of_published() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);
        let marker = std::fs::read_to_string(state_dir.join(STATE_FILE)).unwrap();

        // Pries open the gap of `start_saver` by hand — shutdown runs while the material is taken out and started outside the lock.
        let handle = spawn_pending(&session);
        let witness = handle.clone();
        session.shutdown();
        assert!(lock_is_free(&run_dir), "the exit released the lock");
        // Look before loading — now that the lock is released it must already be closed (shutdown set it before the lock).
        assert_eq!(
            witness.resolve(codec::crash_copy_hash(&raw), saver::REPLY_DEADLINE),
            RequestOutcome::Done(SaveOutcome::Skipped),
            "a writer not loaded after the lock was released does not write"
        );
        session.publish_saver(handle);

        assert!(
            session.cell().saver.is_none(),
            "not loaded into a closed session"
        );
        assert!(session.cell().starting.is_none());
        assert_eq!(
            session.resolve_crash_copy(codec::crash_copy_hash(&raw)),
            ResolveResult::NotDurable
        );
        assert_eq!(
            std::fs::read_to_string(state_dir.join(STATE_FILE)).unwrap(),
            marker,
            "state.json unchanged after the exit"
        );
        assert!(
            state_dir.join(CRASH_COPY_FILE).exists(),
            "the copy unchanged too"
        );
    }

    fn spawn_pending(session: &StateSession) -> SaverHandle {
        let (pending, closed) = session.take_pending().expect("writer material");
        saver::spawn(
            pending.source,
            pending.files,
            SystemClock,
            pending.revision,
            pending.carry_resolved,
            pending.claim,
            closed,
        )
        .expect("writer thread")
    }

    fn booted_with_copy() -> (Arc<StateSession>, PathBuf, PathBuf, String) {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, _) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
        let (boot, session) = boot(&LayoutState::new());
        boot.run_steps(&run_dir, &state_dir);
        (session, run_dir, state_dir, codec::crash_copy_hash(&raw))
    }

    #[test]
    fn a_shutdown_between_taking_the_materials_and_spawning_closes_the_saver_first() {
        let (session, run_dir, state_dir, hash) = booted_with_copy();
        let marker = std::fs::read_to_string(state_dir.join(STATE_FILE)).unwrap();

        let (pending, closed) = session.take_pending().expect("writer material");
        session.shutdown();
        assert!(lock_is_free(&run_dir));
        let handle = saver::spawn(
            pending.source,
            pending.files,
            SystemClock,
            pending.revision,
            pending.carry_resolved,
            pending.claim,
            closed,
        )
        .expect("writer thread");

        assert_eq!(
            handle.resolve(hash, saver::REPLY_DEADLINE),
            RequestOutcome::Done(SaveOutcome::Skipped),
            "a writer started after the lock was released is closed from the start"
        );
        session.publish_saver(handle);
        assert_eq!(
            std::fs::read_to_string(state_dir.join(STATE_FILE)).unwrap(),
            marker
        );
    }

    #[test]
    fn an_answer_while_another_thread_starts_the_saver_waits_for_it_and_sticks_to_disk() {
        let (session, run_dir, state_dir, hash) = booted_with_copy();
        let handle = spawn_pending(&session);

        let answer = {
            let session = session.clone();
            let hash = hash.clone();
            std::thread::spawn(move || session.resolve_crash_copy(hash))
        };
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            !answer.is_finished(),
            "while starting, it does not end saying there is no writer but waits"
        );
        session.publish_saver(handle);

        assert_eq!(answer.join().unwrap(), ResolveResult::Durable);
        assert_eq!(read_state(&state_dir).resolved_crash_copy, Some(hash));
        session.shutdown();
        assert!(lock_is_free(&run_dir));
    }

    #[test]
    fn an_answer_gives_up_at_the_deadline_on_a_saver_that_never_lands() {
        let (session, _run_dir, _state_dir, hash) = booted_with_copy();
        let handle = spawn_pending(&session);

        let started = Instant::now();
        assert_eq!(
            session.resolve_within(hash, Duration::from_millis(100)),
            ResolveResult::NotDurable
        );
        assert!(started.elapsed() >= Duration::from_millis(100));

        session.publish_saver(handle);
        session.shutdown();
    }

    #[test]
    fn a_shutdown_wakes_an_answer_waiting_on_the_saver_start() {
        let (session, _run_dir, _state_dir, hash) = booted_with_copy();
        let handle = spawn_pending(&session);

        let answer = {
            let session = session.clone();
            std::thread::spawn(move || {
                let started = Instant::now();
                (session.resolve_crash_copy(hash), started.elapsed())
            })
        };
        std::thread::sleep(Duration::from_millis(50));
        session.shutdown();

        let (result, waited) = answer.join().unwrap();
        assert_eq!(result, ResolveResult::NotDurable);
        assert!(
            waited < saver::REPLY_DEADLINE,
            "does not stand until the deadline"
        );
        session.publish_saver(handle);
    }

    // ── restore coordinator — from the boot stage until the answer attaches to the disk ──

    struct NoWindows;

    impl RestoreWindows for NoWindows {
        fn app_has_focus(&self) -> bool {
            false
        }
        fn monitors(&self) -> Vec<MonitorArea> {
            Vec::new()
        }
        fn open_hidden(
            &self,
            _label: &str,
            _at: Option<(WindowBounds, Landing)>,
            _maximized: bool,
            _zoom: Zoom,
        ) -> Result<(), String> {
            Ok(())
        }
        fn visibility(&self, _label: &str) -> Option<bool> {
            Some(true)
        }
        fn place_main(&self, _at: Option<(WindowBounds, Landing)>, _maximized: bool, _zoom: Zoom) {}
        fn set_shown(&self, _label: &str, _shown: bool) {}
        fn record_placement(&self, _label: &str) {}
        fn focus(&self, _label: &str) {}
        fn destroy(&self, _label: &str) -> Result<(), String> {
            Ok(())
        }
        fn require_built(&self) -> Result<(), String> {
            Ok(())
        }
    }

    struct NoSubscriptions;

    impl SubscriptionSource for NoSubscriptions {
        fn current(&self) -> Option<Arc<dyn crate::layout::SubscriptionSync>> {
            None
        }
    }

    struct NoThemeWindows;

    impl ThemeWindows for NoThemeWindows {
        fn labels(&self) -> Vec<String> {
            Vec::new()
        }
        fn send(&self, _label: &str, _payload: UiSettingsPayload) -> Result<(), String> {
            Ok(())
        }
    }

    struct NoEvents;

    impl LayoutEvents for NoEvents {
        fn layout_updated(&self, _snapshot: &ViewSnapshot) {}
        fn window_tabs_updated(&self, _tabs: &WindowTabsPayload) {}
    }

    fn coordinator(
        boot: &Boot,
        session: &Arc<StateSession>,
        state_dir: &Path,
    ) -> RestoreCoordinator {
        let coordinator = RestoreCoordinator::new(
            boot.restore.clone(),
            boot.layout.clone(),
            session.clone(),
            boot.labels.clone(),
        );
        coordinator.attach(RestorePorts {
            windows: Arc::new(NoWindows),
            events: Arc::new(NoEvents),
            subs: Arc::new(NoSubscriptions),
            // Settings with writes not opened — the load does not create a missing folder.
            themes: ThemeControl::new(
                Arc::new(EffectiveThemes::new(
                    Arc::new(crate::settings::SettingsService::load_from_dir(
                        &state_dir.join("no-settings"),
                    )),
                    boot.layout.clone(),
                )),
                Arc::new(NoThemeWindows),
            ),
        });
        coordinator
    }

    #[test]
    fn an_accepted_crash_copy_is_restored_and_sticks_to_disk() {
        let run_dir = temp_dir("run");
        let state_dir = temp_dir("state");
        let (raw, saved_tab) = previous_run(false, None);
        std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();

        let layout = LayoutState::new();
        let (boot, session) = boot(&layout);
        let coordinator = coordinator(&boot, &session, &state_dir);
        boot.run_steps(&run_dir, &state_dir);
        session.start_saver();

        let reply = coordinator.answer(true).expect("accept");

        assert!(
            reply.durable,
            "the write carrying the answer was issued within the deadline"
        );
        assert_eq!(reply.restored_windows, 1);
        assert!(
            layout.0.lock().unwrap().views.contains_key(&saved_tab),
            "the copy's screen"
        );
        assert!(
            !state_dir.join(CRASH_COPY_FILE).exists(),
            "the copy is removed"
        );
        let written = read_state(&state_dir);
        assert_eq!(
            written.resolved_crash_copy,
            Some(codec::crash_copy_hash(&raw))
        );
        assert_eq!(
            written.windows,
            to_persisted(&layout.0.lock().unwrap()),
            "the write with the answer attached holds the accepted screen"
        );
        session.shutdown();
        assert!(lock_is_free(&run_dir));
    }

    // ── a phone's starts — the boot decision with the count of starts (ADR-0557), each run ended by a kill ──

    use crate::mobile_in_tests::starts::{PageShows, Starts, SETTLE_AFTER};

    struct TellsStarts(Arc<Starts>);

    impl RestoreNotifier for TellsStarts {
        fn changed(&self, _status: CrashCopyStatus) {
            self.0.question_changed();
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Step {
        Shows(PageShows),
        Suspend,
        Resume,
        Wait(Duration),
        Answer(bool),
    }

    /// One start: whether it asks, whether it shows the tab of the first run right away, and what happens until the kill.
    type Start = (bool, bool, &'static [Step]);

    #[tokio::test(start_paused = true)]
    async fn a_phone_asks_only_after_three_starts_in_a_row_that_did_not_settle() {
        use PageShows::{ErrorPage, Tabs, TabsNotLoaded};
        use Step::*;
        const SECOND: Duration = Duration::from_secs(1);
        const SETTLED: &[Step] = &[Shows(Tabs), Wait(SETTLE_AFTER)];
        const ASKS: Start = (true, false, &[]);
        const RESTORES: Start = (false, true, &[]);
        const KILLED: Start = (false, true, &[Shows(Tabs), Wait(SECOND)]);
        const LEFT_EARLY: Start = (false, true, &[Suspend]);
        const NOT_LOADED: Start = (
            false,
            true,
            &[Shows(TabsNotLoaded), Wait(SETTLE_AFTER), Suspend],
        );
        const BROKE: Start = (
            false,
            true,
            &[
                Shows(Tabs),
                Wait(SECOND),
                Shows(ErrorPage),
                Wait(SETTLE_AFTER),
                Suspend,
            ],
        );
        const EMPTY: Start = (false, false, &[]);
        let table: &[(&str, &[Start])] = &[
            (
                "settled every time",
                &[(false, true, SETTLED), (false, true, SETTLED), RESTORES],
            ),
            (
                "killed twice, then a good start",
                &[
                    RESTORES,
                    RESTORES,
                    (false, true, SETTLED),
                    RESTORES,
                    RESTORES,
                    RESTORES,
                    ASKS,
                ],
            ),
            (
                "killed one second after the tabs",
                &[KILLED, KILLED, KILLED, ASKS],
            ),
            (
                "suspended one second after the tabs",
                &[
                    (false, true, &[Shows(Tabs), Wait(SECOND), Suspend]),
                    (false, true, &[Shows(Tabs), Wait(SECOND), Suspend, Resume]),
                    (false, true, &[Shows(Tabs), Suspend]),
                    RESTORES,
                ],
            ),
            (
                "suspended before the tabs",
                &[LEFT_EARLY, LEFT_EARLY, LEFT_EARLY, ASKS],
            ),
            (
                "tabs not loaded",
                &[NOT_LOADED, NOT_LOADED, NOT_LOADED, ASKS],
            ),
            ("error page after the tabs", &[BROKE, BROKE, BROKE, ASKS]),
            (
                "answered Yes",
                &[
                    RESTORES,
                    RESTORES,
                    RESTORES,
                    (
                        true,
                        false,
                        &[Shows(Tabs), Answer(true), Wait(SETTLE_AFTER)],
                    ),
                    RESTORES,
                    RESTORES,
                    RESTORES,
                    ASKS,
                ],
            ),
            (
                "answered No",
                &[
                    RESTORES,
                    RESTORES,
                    RESTORES,
                    (
                        true,
                        false,
                        &[Shows(Tabs), Answer(false), Wait(SETTLE_AFTER)],
                    ),
                    EMPTY,
                    EMPTY,
                    EMPTY,
                    ASKS,
                ],
            ),
            (
                "never answered: the copy keeps asking and the start does not settle",
                &[
                    RESTORES,
                    RESTORES,
                    RESTORES,
                    (true, false, &[Shows(Tabs), Wait(SETTLE_AFTER), Suspend]),
                    (true, false, &[Shows(Tabs), Wait(SETTLE_AFTER), Suspend]),
                    (true, false, &[Shows(Tabs), Answer(true), Suspend]),
                    RESTORES,
                ],
            ),
        ];
        for (name, starts) in table {
            let (run_dir, state_dir) = (temp_dir("run"), temp_dir("state"));
            let (raw, first_tab) = previous_run(false, None);
            std::fs::write(state_dir.join(STATE_FILE), &raw).unwrap();
            for (i, (asks, shows_first_tab, steps)) in starts.iter().enumerate() {
                let layout = LayoutState::new();
                let (mut boot, session) = boot(&layout);
                let coordinator = Arc::new(coordinator(&boot, &session, &state_dir));
                let question = coordinator.clone();
                let starts = Arc::new(Starts::new(&state_dir, move || question.question_open()));
                boot.restore
                    .set_notifier(Arc::new(TellsStarts(starts.clone())));
                let counting = starts.clone();
                boot.unclean_end = Box::new(move || counting.begin(true));
                boot.run_steps(&run_dir, &state_dir);
                session.start_saver();
                let settling = tokio::spawn({
                    let starts = starts.clone();
                    async move { starts.settle_in_time().await }
                });

                let at = format!("{name}, start {}", i + 1);
                assert_eq!(coordinator.question_open(), *asks, "{at}: asks");
                assert_eq!(
                    layout.0.lock().unwrap().views.contains_key(&first_tab),
                    *shows_first_tab,
                    "{at}: the saved screen"
                );
                for step in *steps {
                    match *step {
                        Shows(shows) => starts.page_shows(shows),
                        Suspend => {
                            session.save_now();
                            starts.set_suspended(true);
                        }
                        Resume => starts.set_suspended(false),
                        // One tick more, so that what is due at the end has run.
                        Wait(time) => tokio::time::sleep(time + Duration::from_millis(1)).await,
                        Answer(accept) => {
                            assert!(coordinator.answer(accept).expect("answer").durable, "{at}");
                        }
                    }
                }

                // The kill: nothing is written, the lock goes with the process. The notifier is a cycle that would keep the session.
                boot.restore.set_notifier(Arc::new(Notices::default()));
                settling.abort();
                let _ = settling.await;
            }
        }
    }
}

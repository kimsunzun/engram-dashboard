//! Whether the WebView UI exists, the one sequence that builds it ([`UiHost::build_ui`]) and Close windows, which unloads it ([`unload_ui`]).
//! - Phases: `Absent` → `Building` → `Built`, or `Building` → `Failed` (terminal for the process). `Built` → `Unloading` (Close windows destroys every window) → `Absent` at Tauri's empty-store exit request ([`UiHost::windows_gone`]); from `Absent` the next show builds again exactly as after a tray-only boot. Only `Absent` starts a build, only `Built` starts an unload.
//! - UI-access ports ask [`require_ui`] first (ADR-0447): with no UI (`Absent`, `Unloading` or `Failed`) a command that needs an OS window or the webview is refused with [`UI_NOT_OPEN`]; during `Building` it passes. A restore accept needs `Built` ([`require_built`]).
//! - During `Unloading` a show is remembered (the strongest asked) and claims the rebuild together with `Absent`; a hide does nothing; Close windows again destroys what is left and forgets the show.
//! - Every show and hide asks [`gate`] first (the table is [`decide`]): a show in `Absent` starts the build; during `Building` show and hide act on the windows that exist then and nothing is kept for windows built later — known limit (ADR-0443 decision 5): a hide also misses a window created but not yet held for first paint, which first paint then reveals — that reveal marks it visible in usage interest again (`first_paint`), so usage stays consistent; in `Failed` they do nothing except a person's show, which gets the restart box (at most one on screen).
//! - Exiting flag ([`UiHost::mark_exiting`]): from then on no build starts, no box shows, a running build stops before its next step, and `state::placement::open_restored_popouts` removes nothing from the model.
//! - The build uses only the instances setup made ([`UiBuildInputs`], handed over once in setup) and re-creates none: a second `ThemeControl` would break the push-order lock inside the one `EffectiveThemes`.
//! - The state lock is a leaf: no window call, log or other lock while it is held. The restore state is read before it is taken.
//! - Known limit: the Windows dialog backend (rfd) runs an already-launched restart box on its own thread, so a box launched just before Quit can still appear; the process exit closes it.
//! - Known limit: a WebView2 install between Tauri's runtime init (its "installed" lookup) and setup's lookup ([`UiBuildInputs::webview_runtime_found`]) could still give both Tauri's dialog and the restart box. That window spans plugin init and setup up to the lookup, including up to `state::lock::LOCK_WAIT` (3 s) while the boot plugin waits for a previous instance's run lock.
//! - Callers: boot setup builds inline on the main thread before the event loop runs; a runtime build runs on a blocking worker — building a window inside a synchronous handler deadlocks on Windows (`commands::spare`), and the show requests come from main-thread handlers that only post.
// ADR-0443 · ADR-0460

use std::sync::{Arc, Mutex, OnceLock};

use engram_dashboard_base::sync;
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::daemon_client::DaemonClient;
use crate::layout::window_ctl::{Activation, UnloadAll};
use crate::layout::LayoutState;
use crate::output_router::{AgentKey, OutputRouter};
use crate::state::placement::MainWindowFailed;
use crate::state::restore::RestoreCoordinator;
use crate::theme::ThemeControl;
use crate::webview_env::WebviewEnv;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum UiPhase {
    #[default]
    Absent,
    Building,
    Built,
    /// Close windows destroyed every window; the last one's `Destroyed` leads to `Absent` ([`UiHost::windows_gone`]).
    Unloading,
    Failed,
}

/// A show or hide of the whole UI — every show path and every hide path is one of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiRequest {
    Show(Activation),
    Hide,
}

/// What a request does in the phase it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UiAction {
    /// The phase moved to `Building`; the caller starts the build for this show.
    StartBuild(Activation),
    /// Run today's show or hide path on the windows that exist now.
    ExistingWindows,
    /// Show the restart box; the box slot is taken.
    RestartBox,
    /// `Unloading`: the show is kept (the strongest asked) and claims the rebuild at `Absent`.
    RememberShow(Activation),
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildUiError {
    /// The phase was not `Absent` or the app is exiting; nothing was built.
    NotAbsent,
    /// Setup has not handed over the build inputs; nothing was built and the phase is unchanged.
    NoInputs,
    /// Main could not be created; the phase is `Failed` and no step after main ran.
    MainWindowFailed,
    /// The app started exiting during the build; it stopped before its next step and the phase stays `Building`.
    Exiting,
}

/// The refusal every UI-access port answers while no UI exists — it names the command that opens the UI.
// ADR-0447 decision 1
pub(crate) const UI_NOT_OPEN: &str =
    "the Engram UI is not open — open it with window.showAll, then retry";

/// The refusal of a request that needs the built UI (a restore accept) while a build runs.
pub(crate) const UI_OPENING: &str =
    "the Engram UI is still opening — retry once window.showAll answers ui shown";

/// The UI-presence decision: `Absent` · `Unloading` · `Failed` refuse with [`UI_NOT_OPEN`]; `Building` · `Built` pass.
// ADR-0447 decision 3: a request during a build passes (ADR-0443 decision 5) — `state::placement::open_restored_popouts` tolerates the windows such a request opens.
// ADR-0460 decision 2: `Unloading` refuses like `Absent`, so no creation starts while the windows go.
pub(crate) fn ui_gate(phase: UiPhase) -> Result<(), &'static str> {
    match phase {
        UiPhase::Absent | UiPhase::Unloading | UiPhase::Failed => Err(UI_NOT_OPEN),
        UiPhase::Building | UiPhase::Built => Ok(()),
    }
}

/// The decision for a request that needs the built UI: `Built` passes, `Building` refuses with [`UI_OPENING`], no UI with [`UI_NOT_OPEN`].
// ADR-0460 decision 5: a restore accept needs `Built` (amends ADR-0447 decision 3), so a restore never overlaps an unload or a rebuild.
pub(crate) fn built_gate(phase: UiPhase) -> Result<(), &'static str> {
    match phase {
        UiPhase::Built => Ok(()),
        UiPhase::Building => Err(UI_OPENING),
        UiPhase::Absent | UiPhase::Unloading | UiPhase::Failed => Err(UI_NOT_OPEN),
    }
}

/// What a request found when it ran: the phase before its own transition, or `Exiting` (the exiting flag was set — every request does nothing).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestFound {
    Phase(UiPhase),
    Exiting,
}

/// The request × phase table. The exiting flag overrides every cell with `Nothing`.
// ADR-0443: requests during a build get no special handling — they act on the windows that exist (decision 5); `Failed` is terminal and only a person's show answers, with the restart box (decision 8).
// ADR-0460: a show during `Unloading` runs at `Absent`; a hide then does nothing.
fn decide(phase: UiPhase, exiting: bool, request: UiRequest) -> UiAction {
    if exiting {
        return UiAction::Nothing;
    }
    match (request, phase) {
        (UiRequest::Show(how), UiPhase::Absent) => UiAction::StartBuild(how),
        (_, UiPhase::Building | UiPhase::Built) => UiAction::ExistingWindows,
        (UiRequest::Show(how), UiPhase::Unloading) => UiAction::RememberShow(how),
        (UiRequest::Show(Activation::TrayClick), UiPhase::Failed) => UiAction::RestartBox,
        (UiRequest::Show(Activation::NoSteal), UiPhase::Failed)
        | (UiRequest::Hide, UiPhase::Absent | UiPhase::Unloading | UiPhase::Failed) => {
            UiAction::Nothing
        }
    }
}

/// The stronger of a remembered show and a new one — a person's click wins over a show that does not steal focus.
fn stronger(kept: Option<Activation>, asked: Activation) -> Activation {
    match (kept, asked) {
        (Some(Activation::TrayClick), _) | (_, Activation::TrayClick) => Activation::TrayClick,
        (Some(Activation::NoSteal) | None, Activation::NoSteal) => Activation::NoSteal,
    }
}

/// What Close windows does in the phase it found — `copy_open` = the crash-copy question is unresolved. `Unloading` = destroy every window now (`Built` starts the unload, `Unloading` retries).
// ADR-0460 decisions 1, 5, 6: only `Built` unloads, never while the crash-copy question is open; the answer never waits for `Absent`.
fn decide_unload(phase: UiPhase, exiting: bool, copy_open: bool) -> UnloadAll {
    if exiting {
        return UnloadAll::Quitting;
    }
    match phase {
        UiPhase::Built if copy_open => UnloadAll::CrashCopyOpen,
        UiPhase::Built | UiPhase::Unloading => UnloadAll::Unloading,
        UiPhase::Absent => UnloadAll::Absent,
        UiPhase::Building => UnloadAll::Building,
        UiPhase::Failed => UnloadAll::Failed,
    }
}

/// What the empty-store exit request did ([`UiCore::windows_gone`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gone {
    /// The phase was not `Unloading`; nothing ran.
    Ignored,
    Absent,
    /// `Absent`, then a remembered show claimed the rebuild (`Building`); the caller starts it.
    Rebuild(Activation),
}

/// Whether the first failure of a runtime build shows the restart box: only for a person's open, and not when Tauri already showed its own missing-WebView2 dialog.
// ADR-0443 decision 8 · ADR-0446 rule b: a failure an LLM or bus request caused shows no box; the next person's open shows it.
fn failure_shows_box(how: Activation, tauri_dialog_shown: bool) -> bool {
    how == Activation::TrayClick && !tauri_dialog_shown
}

#[derive(Debug, Default)]
struct UiState {
    phase: UiPhase,
    exiting: bool,
    box_open: bool,
    /// A show asked during `Unloading` (the strongest), claimed at `Absent`.
    pending_show: Option<Activation>,
}

/// The pure part of [`UiHost`] — the state and the build order, with no Tauri (ADR-0012 seam).
#[derive(Debug, Default)]
struct UiCore {
    state: Mutex<UiState>,
}

impl UiCore {
    #[cfg(test)]
    fn request(&self, request: UiRequest) -> UiAction {
        self.request_seen(request).1
    }

    /// One request against the table ([`decide`]) — a build start moves the phase to `Building`, a restart box takes the box slot (none while one is on screen) — giving what the request found (the phase before its own transition, or the exiting flag) and its action.
    fn request_seen(&self, request: UiRequest) -> (RequestFound, UiAction) {
        let mut state = sync::lock(&self.state);
        let found = match state.exiting {
            true => RequestFound::Exiting,
            false => RequestFound::Phase(state.phase),
        };
        let action = decide(state.phase, state.exiting, request);
        match action {
            UiAction::StartBuild(_) => state.phase = UiPhase::Building,
            UiAction::RestartBox if state.box_open => return (found, UiAction::Nothing),
            UiAction::RestartBox => state.box_open = true,
            UiAction::RememberShow(how) => {
                state.pending_show = Some(stronger(state.pending_show, how));
            }
            UiAction::ExistingWindows | UiAction::Nothing => {}
        }
        (found, action)
    }

    /// Close windows against [`decide_unload`] — an unload moves the phase to `Unloading` (from `Built`) and forgets a remembered show (a retry); answers what it found and the answer.
    fn request_unload(&self, copy_open: bool) -> (RequestFound, UnloadAll) {
        let mut state = sync::lock(&self.state);
        let found = match state.exiting {
            true => RequestFound::Exiting,
            false => RequestFound::Phase(state.phase),
        };
        let answer = decide_unload(state.phase, state.exiting, copy_open);
        if answer == UnloadAll::Unloading {
            state.phase = UiPhase::Unloading;
            state.pending_show = None;
        }
        (found, answer)
    }

    /// The step at Tauri's empty-store exit request — only while `Unloading`: routes dropped, usage marked hidden, then `Absent` and, unless exiting, the remembered show's claim (`Building`) in the same lock, so no other request claims a build in between.
    // ADR-0460 decision 4: at `Absent`, not at the unload's start — a first-paint reveal or a restore show during `Unloading` cannot leave a window marked visible.
    fn windows_gone(&self, steps: &impl AbsentSteps) -> Gone {
        if self.phase() != UiPhase::Unloading {
            return Gone::Ignored;
        }
        steps.drop_routes();
        steps.mark_hidden();
        let mut state = sync::lock(&self.state);
        state.phase = UiPhase::Absent;
        let pending = state.pending_show.take();
        match pending {
            Some(how) if !state.exiting => {
                state.phase = UiPhase::Building;
                Gone::Rebuild(how)
            }
            _ => Gone::Absent,
        }
    }

    fn mark_exiting(&self) {
        sync::lock(&self.state).exiting = true;
    }

    fn is_exiting(&self) -> bool {
        sync::lock(&self.state).exiting
    }

    fn phase(&self) -> UiPhase {
        sync::lock(&self.state).phase
    }

    /// Takes the box slot for a runtime build's first failure — `false` while exiting or while a box is on screen.
    fn claim_box(&self) -> bool {
        let mut state = sync::lock(&self.state);
        let free = !state.exiting && !state.box_open;
        if free {
            state.box_open = true;
        }
        free
    }

    fn box_closed(&self) {
        sync::lock(&self.state).box_open = false;
    }

    /// The last check right before a claimed box is shown — `false` once exiting, and the slot is freed.
    fn box_may_show(&self) -> bool {
        let mut state = sync::lock(&self.state);
        if state.exiting {
            state.box_open = false;
        }
        !state.exiting
    }

    /// A claimed build that cannot run ends `Failed`.
    fn fail_claimed(&self) {
        sync::lock(&self.state).phase = UiPhase::Failed;
    }

    /// Claims the build (`Absent` → `Building`) and runs it.
    fn build(&self, steps: &impl UiBuildSteps) -> Result<(), BuildUiError> {
        let refused = {
            let mut state = sync::lock(&self.state);
            if state.phase == UiPhase::Absent && !state.exiting {
                state.phase = UiPhase::Building;
                None
            } else {
                Some(state.phase)
            }
        };
        if let Some(seen) = refused {
            tracing::info!(module = "ui_host", phase = ?seen, "build_ui skipped: UI not absent or app exiting");
            return Err(BuildUiError::NotAbsent);
        }
        self.run_claimed(steps)
    }

    /// The build after its claim: usage marks → main + pop-outs → titles → resync → restore ports → `Built` → approval route told → spare. A main failure ends in `Failed` (told the same way) with the usage marks put back to hidden.
    fn run_claimed(&self, steps: &impl UiBuildSteps) -> Result<(), BuildUiError> {
        // Transitions are logged after the state lock is released (leaf lock); a build that stalls leaves its last transition.
        tracing::info!(module = "ui_host", "ui phase Absent -> Building");
        let cut = || {
            let exiting = self.is_exiting();
            if exiting {
                tracing::info!(module = "ui_host", "build_ui stopped: app exiting");
            }
            exiting
        };
        if cut() {
            return Err(BuildUiError::Exiting);
        }
        // Show order: interest first, OS after (`tray::actions::for_each_ui_window`). A `--hidden` boot marked every model window hidden.
        steps.mark_usage(true);
        if cut() {
            return Err(BuildUiError::Exiting);
        }
        if steps.open_windows(&|| self.is_exiting()).is_err() {
            sync::lock(&self.state).phase = UiPhase::Failed;
            tracing::warn!(
                module = "ui_host",
                "ui phase Building -> Failed (main window)"
            );
            steps.phase_changed(UiPhase::Failed);
            steps.mark_usage(false);
            return Err(BuildUiError::MainWindowFailed);
        }
        let before_built: [&dyn Fn(); 3] = [
            &|| steps.sync_titles(),
            &|| steps.resync_subscriptions(),
            // ★After ⑨★: an accept opens the copy's pop-outs, whose labels can be ⑨'s; run alongside ⑨, one side's open fails on a label the other just created — ⑨ would then remove that pop-out from the model and orphan its window (⑨ skips only a window already open when it gets there — `state::placement::open_restored_popouts`).
            &|| steps.attach_restore_ports(),
        ];
        for step in before_built {
            if cut() {
                return Err(BuildUiError::Exiting);
            }
            step();
        }
        let built = {
            let mut state = sync::lock(&self.state);
            if !state.exiting {
                state.phase = UiPhase::Built;
            }
            !state.exiting
        };
        if !built {
            tracing::info!(module = "ui_host", "build_ui stopped: app exiting");
            return Err(BuildUiError::Exiting);
        }
        tracing::info!(module = "ui_host", "ui phase Building -> Built");
        steps.phase_changed(UiPhase::Built);
        steps.build_spare();
        Ok(())
    }
}

/// The instances the build uses — the same ones setup made for the command table and the human paths.
pub(crate) struct UiBuildInputs {
    pub(crate) app: AppHandle,
    pub(crate) webview_env: Arc<WebviewEnv>,
    pub(crate) layout: LayoutState,
    pub(crate) themes: ThemeControl,
    pub(crate) router: Arc<OutputRouter>,
    /// `None` when the client runtime could not be created — the subscription resync and the usage marks are skipped, as everywhere else without a client.
    pub(crate) client: Option<Arc<DaemonClient>>,
    pub(crate) restore: Arc<RestoreCoordinator>,
    /// Whether the WebView runtime was found at startup (`tauri::webview_version`, read once in setup). tauri-runtime-wry decides "not installed" once, at runtime init, and shows its own dialog from that result on every window creation — a fresh lookup at failure time would disagree after an install in between and show a second box.
    pub(crate) webview_runtime_found: bool,
}

/// Managed in the builder, before any window exists; setup hands it the build inputs ([`Self::provide`]).
#[derive(Default)]
pub(crate) struct UiHost {
    core: UiCore,
    inputs: OnceLock<UiBuildInputs>,
}

impl UiHost {
    pub(crate) fn provide(&self, inputs: UiBuildInputs) {
        if self.inputs.set(inputs).is_err() {
            tracing::error!(
                module = "ui_host",
                "UiHost::provide called twice; the first inputs are kept"
            );
        }
    }

    /// Builds the UI if none exists yet, on the calling thread: main → pop-outs + theme push → OS titles → subscription resync → restore ports attached → `Built` → approval route told → spare. `Err(MainWindowFailed)` = main could not be created; the caller decides what follows (a boot exits — ADR-0283).
    pub(crate) fn build_ui(&self) -> Result<(), BuildUiError> {
        let Some(inputs) = self.inputs.get() else {
            tracing::error!(
                module = "ui_host",
                "build_ui before UiHost::provide; nothing built"
            );
            return Err(BuildUiError::NoInputs);
        };
        self.core.build(&TauriBuildSteps(inputs))
    }

    /// [`ui_gate`] on the current phase — a read under the leaf lock; it never waits or builds, so any thread may call it.
    pub(crate) fn require_ui(&self) -> Result<(), String> {
        ui_gate(self.core.phase()).map_err(str::to_owned)
    }

    /// Tauri's empty-store exit request (`code: None`, prevented in `lib.rs`), on the main thread: while `Unloading` the UI becomes `Absent` ([`UiCore::windows_gone`]) and a remembered show starts the rebuild; the tray re-renders. Tauri raises it after the last window's `Destroyed` handlers ran, so main's label is free again for the rebuild.
    // ADR-0460 decision 4
    pub(crate) fn windows_gone(self: &Arc<Self>) {
        // No inputs = setup never handed them over, so no build ran and the phase cannot be `Unloading`.
        let Some(inputs) = self.inputs.get() else {
            return;
        };
        match self.core.windows_gone(&TauriAbsentSteps(inputs)) {
            Gone::Ignored => {}
            Gone::Absent => {
                tracing::info!(module = "ui_host", "ui phase Unloading -> Absent");
                crate::tray::post_render(&inputs.app);
            }
            Gone::Rebuild(how) => {
                tracing::info!(
                    module = "ui_host",
                    ?how,
                    "ui phase Unloading -> Absent -> Building (remembered show)"
                );
                self.clone().spawn_build(how);
                crate::tray::post_render(&inputs.app);
            }
        }
    }

    /// Set at Quit's start — before tao's posted exit, so a relaunch or tray click dispatched before it starts nothing — and again on an exit request that goes on and at `Exit` (other exits, e.g. a boot failure).
    // ADR-0443 decision 9
    pub(crate) fn mark_exiting(&self) {
        match self.inputs.get() {
            Some(inputs) => mark_exiting_holding(&inputs.layout, || self.core.mark_exiting()),
            // Before setup handed the inputs no build can run, so there is no removal to wait for.
            None => self.core.mark_exiting(),
        }
    }

    /// The runtime build after [`UiCore::request` claimed it, on a blocking worker; a main failure leaves the phase `Failed` and may show the restart box.
    fn spawn_build(self: Arc<Self>, how: Activation) {
        tauri::async_runtime::spawn_blocking(move || {
            let Some(inputs) = self.inputs.get() else {
                // Failed, not left Building — a claim nobody builds would answer every later show with zero windows.
                self.core.fail_claimed();
                tracing::error!(
                    module = "ui_host",
                    "runtime build before UiHost::provide; nothing built, ui phase Building -> Failed"
                );
                return;
            };
            let outcome = self.core.run_claimed(&TauriBuildSteps(inputs));
            crate::tray::post_render(&inputs.app);
            if outcome == Err(BuildUiError::MainWindowFailed)
                && failure_shows_box(how, tauri_dialog_shown(inputs.webview_runtime_found))
                && self.core.claim_box()
            {
                show_restart_box(&inputs.app, self.clone());
            }
        });
    }
}

/// Runs `mark` (the exiting flag set) while holding the layout lock — the lock `state::placement::open_restored_popouts` holds across its exiting check and its model removal, so a Quit lands wholly before or wholly after that removal. Lock order layout → UiHost, as on that path; no path takes the UiHost lock and then the layout lock.
// ADR-0443 decision 9
fn mark_exiting_holding(layout: &LayoutState, mark: impl FnOnce()) {
    // A poisoned lock still hands its guard over inside the error, so the flag is set under the lock either way.
    let _layout = layout.0.lock();
    mark();
}

/// Whether tauri-runtime-wry already showed its own modal "Could not find the WebView2 Runtime." — release builds only (tauri-runtime-wry 2.11.3 `create_webview`), from the startup lookup it also uses ([`UiBuildInputs::webview_runtime_found`]).
fn tauri_dialog_shown(webview_runtime_found: bool) -> bool {
    !cfg!(debug_assertions) && !webview_runtime_found
}

/// The restart box — non-blocking (`show`, never `blocking_show` — `daemon_client::refusal::TauriRefusalBox`); the slot is freed when it closes.
/// The exiting re-check and the plugin's native show run in one main-thread job, so a Quit (main thread) cannot slip between them: the plugin's own `run_on_main_thread` runs inline when called on the main thread (tauri-runtime-wry 2.11.3 `send_user_message`), and a post from the main thread itself (the `gate` path) runs inline too.
fn show_restart_box(app: &AppHandle, ui: Arc<UiHost>) {
    let main = app.clone();
    let slot = ui.clone();
    let posted = app.run_on_main_thread(move || {
        if !ui.core.box_may_show() {
            tracing::info!(module = "ui_host", "restart box dropped: app exiting");
            return;
        }
        let lang = crate::ui_language::current(&main);
        tracing::info!(module = "ui_host", "restart box shown");
        main.dialog()
            .message(crate::ui_text::ui_failed_body(lang))
            .title(crate::ui_text::ui_failed_title(lang))
            .kind(MessageDialogKind::Error)
            .show(move |_| ui.core.box_closed());
    });
    if let Err(e) = posted {
        slot.core.box_closed();
        tracing::warn!(
            module = "ui_host",
            "could not post the restart box to the main thread: {e}"
        );
    }
}

fn managed(app: &AppHandle) -> Option<tauri::State<'_, Arc<UiHost>>> {
    use tauri::Manager;
    app.try_state::<Arc<UiHost>>()
}

/// Runs `request` and its side effect (the build start on a worker, or the restart box); answers what it found and its action. Never builds or waits on the calling thread.
fn run_request(app: &AppHandle, ui: &Arc<UiHost>, request: UiRequest) -> (RequestFound, UiAction) {
    let (found, action) = ui.core.request_seen(request);
    match action {
        UiAction::ExistingWindows => {}
        UiAction::StartBuild(how) => {
            tracing::info!(module = "ui_host", ?request, "ui build requested");
            ui.clone().spawn_build(how);
            crate::tray::post_render(app);
        }
        UiAction::RestartBox => show_restart_box(app, ui.clone()),
        UiAction::RememberShow(_) => {
            tracing::info!(
                module = "ui_host",
                ?request,
                "ui show remembered until the unload ends"
            );
        }
        UiAction::Nothing => {
            tracing::info!(
                module = "ui_host",
                ?request,
                ?found,
                "ui request does nothing in this phase"
            );
        }
    }
    (found, action)
}

/// The entry every show and hide path calls first — `true` = run today's path on the windows that exist now. A show in `Absent` starts the build on a worker and returns `false`. Main thread only (tray, X and single-instance handlers, `commands::window_ctl::TauriWindowControl` main-thread jobs); it never builds or waits here.
pub(crate) fn gate(app: &AppHandle, request: UiRequest) -> bool {
    gate_seen(app, request).1
}

/// [`gate`] that also answers what the request found — the show job of `commands::window_ctl::TauriWindowControl` answers from it. With no managed host it found `Built` and runs.
pub(crate) fn gate_seen(app: &AppHandle, request: UiRequest) -> (RequestFound, bool) {
    let Some(ui) = managed(app) else {
        tracing::error!(
            module = "ui_host",
            ?request,
            "UiHost not managed; running the request on the existing windows"
        );
        return (RequestFound::Phase(UiPhase::Built), true);
    };
    let (found, action) = run_request(app, ui.inner(), request);
    (found, action == UiAction::ExistingWindows)
}

/// The request of an LLM show entry (bus `window.showAll`, invoke `show_main_ui`, invoke `window_control` `show_all`): runs it like [`gate`] but leaves today's show path to the caller, and answers what the request found — `Phase(Absent)` = this request started the build; `Exiting` = the app is quitting and nothing was built. Any thread: the caller posts the show to the main thread, whose [`gate`] decides again.
// ADR-0443: no LLM show waits for the build — the caller answers from this at once.
pub(crate) fn request_llm_show(app: &AppHandle, how: Activation) -> RequestFound {
    let Some(ui) = managed(app) else {
        tracing::error!(
            module = "ui_host",
            "UiHost not managed; answering the LLM show as if the UI were built"
        );
        return RequestFound::Phase(UiPhase::Built);
    };
    run_request(app, ui.inner(), UiRequest::Show(how)).0
}

/// The one UI-presence check every UI-access port calls first ([`UiHost::require_ui`] of the managed host); each port answers its own error type carrying this text.
pub(crate) fn require_ui(app: &AppHandle) -> Result<(), String> {
    match managed(app) {
        Some(ui) => ui.require_ui(),
        None => {
            tracing::error!(
                module = "ui_host",
                "UiHost not managed; the UI-presence check passes"
            );
            Ok(())
        }
    }
}

/// [`built_gate`] on the managed host's phase — the restore accept's check (`state::placement::TauriRestoreWindows`).
pub(crate) fn require_built(app: &AppHandle) -> Result<(), String> {
    match managed(app) {
        Some(ui) => built_gate(ui.core.phase()).map_err(str::to_owned),
        None => {
            tracing::error!(
                module = "ui_host",
                "UiHost not managed; the built-UI check passes"
            );
            Ok(())
        }
    }
}

/// The managed host's phase — `None` when no host is managed.
pub(crate) fn phase(app: &AppHandle) -> Option<UiPhase> {
    managed(app).map(|ui| ui.core.phase())
}

/// Close windows (tray item · bus `window.unloadAll`), on the main thread: reads the crash-copy question, takes the decision ([`decide_unload`]) and, when it unloads, destroys every window and re-renders the tray. Answers at once — `Absent` comes later ([`UiHost::windows_gone`]).
// ADR-0460 decision 7: a destroy that fails is logged and nothing is rolled back — Close windows again retries, Quit still works.
pub(crate) fn unload_ui(app: &AppHandle) -> UnloadAll {
    use tauri::Manager;
    let Some(ui) = managed(app) else {
        tracing::error!(
            module = "ui_host",
            "UiHost not managed; close windows does nothing"
        );
        return UnloadAll::Failed;
    };
    // Read before the UiHost lock (a leaf). The question only moves from open to answered, so an "answered" read here stays true.
    let copy_open = ui
        .inputs
        .get()
        .is_some_and(|inputs| inputs.restore.question_open());
    let (found, answer) = ui.core.request_unload(copy_open);
    tracing::info!(module = "ui_host", ?found, ?answer, "close windows");
    if answer == UnloadAll::Unloading {
        for (label, window) in app.webview_windows() {
            if let Err(e) = window.destroy() {
                tracing::warn!(
                    module = "ui_host",
                    label,
                    "close windows: destroy failed: {e}"
                );
            }
        }
        crate::tray::post_render(app);
    }
    answer
}

/// Read under the layout lock by `commands::popout::drop_window_in_model` (order layout → UiHost): a model pop-out destroyed while unloading stays in the model.
pub(crate) fn is_unloading(app: &AppHandle) -> bool {
    managed(app).is_some_and(|ui| ui.core.phase() == UiPhase::Unloading)
}

/// Sets every model window's usage-interest visibility mark — a window with no OS window counts as visible (`daemon_client::usage_interest` header), so a `--hidden` boot marks them hidden or the usage subscription would stay on with no UI.
// ADR-0443 decision 2
pub(crate) fn mark_model_windows(layout: &LayoutState, client: &DaemonClient, visible: bool) {
    match layout.0.lock() {
        Ok(mgr) => {
            for label in mgr.windows.keys() {
                client.usage_window_visibility(label, visible, &mgr);
            }
        }
        Err(_) => tracing::error!(
            module = "ui_host",
            visible,
            "the layout lock is poisoned, so the usage-interest marks were not set"
        ),
    }
}

/// Empties the router, then sends Unsubscribe for every agent it held — router first, as `commands::popout::drop_window_in_model` does, so a replay request taken in between finds no target. Call under the layout lock (`OutputRouter::rebuild`'s contract).
fn unroute(router: &OutputRouter, mut unsubscribe: impl FnMut(AgentKey)) {
    for agent in router.clear() {
        unsubscribe(agent);
    }
}

/// The steps at `Absent`, in the order [`UiCore::windows_gone`] calls them — a seam so the order is tested without windows (ADR-0012). The result is what a tray-only boot has.
trait AbsentSteps {
    /// Under the layout lock: [`unroute`].
    fn drop_routes(&self);
    /// Every model window marked hidden for usage interest ([`mark_model_windows`] — it takes the layout lock itself).
    fn mark_hidden(&self);
}

struct TauriAbsentSteps<'a>(&'a UiBuildInputs);

impl AbsentSteps for TauriAbsentSteps<'_> {
    fn drop_routes(&self) {
        let inputs = self.0;
        // A poisoned lock still hands its guard over inside the error; the router is emptied under the lock either way.
        let _layout = inputs.layout.0.lock();
        unroute(&inputs.router, |agent| {
            if let Some(client) = &inputs.client {
                client.unsubscribe(agent);
            }
        });
    }

    fn mark_hidden(&self) {
        if let Some(client) = &self.0.client {
            mark_model_windows(&self.0.layout, client, false);
        }
    }
}

/// The steps of one build, in the order [`UiCore::run_claimed`] calls them — a seam so the order is tested without windows (ADR-0012).
trait UiBuildSteps {
    /// Every model window's usage-interest mark — visible before the windows, hidden again if main fails.
    fn mark_usage(&self, visible: bool);
    /// Boot steps ⑧ ⑨ — main, then the saved pop-outs and one theme push. `exiting` is read by ⑨ right before it removes a pop-out it could not open. `Err` = main could not be created (no pop-out opened).
    fn open_windows(&self, exiting: &dyn Fn() -> bool) -> Result<(), MainWindowFailed>;
    fn sync_titles(&self);
    /// Boot step ⑩ — router and usage interest recomputed once with the final window set.
    fn resync_subscriptions(&self);
    fn attach_restore_ports(&self);
    /// The phase a build ended in (`Built` or `Failed`), told after it is published — the daemon's approval route follows it
    ///   (`daemon_client::peer_watch`, ADR-0468). `Building` is not told: it wants what `Absent` wanted.
    fn phase_changed(&self, phase: UiPhase);
    fn build_spare(&self);
}

struct TauriBuildSteps<'a>(&'a UiBuildInputs);

impl UiBuildSteps for TauriBuildSteps<'_> {
    fn mark_usage(&self, visible: bool) {
        if let Some(client) = &self.0.client {
            mark_model_windows(&self.0.layout, client, visible);
        }
    }

    fn open_windows(&self, exiting: &dyn Fn() -> bool) -> Result<(), MainWindowFailed> {
        let inputs = self.0;
        crate::state::placement::restore_windows(
            &inputs.app,
            &inputs.webview_env,
            &inputs.layout,
            &inputs.themes,
            exiting,
        )
    }

    // Apply the OS title once to each built window, after ⑨ removed the popouts it could not open from the model. Without it the title stays at the build-time "Engram" until the next tab change. (TRD S26-window-chrome §4-4 ③)
    fn sync_titles(&self) {
        if let Err(e) = crate::layout::apply::sync_titles(
            &self.0.layout,
            &crate::commands::layout::TauriEvents { app: &self.0.app },
        ) {
            tracing::warn!("could not apply the window titles after boot (applied on the next tab change): {e}");
        }
    }

    // The boot-stage plugin runs before the client and could not call it, and it must follow ⑨ (popout removal). Without it, agent output of restored slots goes to no window until the next layout change.
    fn resync_subscriptions(&self) {
        let inputs = self.0;
        if let Some(client) = &inputs.client {
            match inputs.layout.0.lock() {
                Ok(mgr) => crate::layout::SubscriptionSync::resync(
                    &crate::commands::layout::RouterSubs {
                        router: &inputs.router,
                        client,
                    },
                    &mgr,
                ),
                Err(_) => {
                    tracing::error!("the layout lock is poisoned, so the post-boot subscription recompute could not run")
                }
            }
        }
    }

    // Restore coordinator ports (TRD S21-storage §6-7). They hold only an `AppHandle`, so a rebuild after Close windows keeps the first ones (ADR-0460).
    fn attach_restore_ports(&self) {
        let inputs = self.0;
        if inputs.restore.ports_attached() {
            return;
        }
        inputs.restore.attach(crate::state::restore::RestorePorts {
            windows: Arc::new(crate::state::placement::TauriRestoreWindows::new(
                inputs.app.clone(),
            )),
            events: Arc::new(crate::commands::layout::OwnedEvents {
                app: inputs.app.clone(),
            }),
            subs: Arc::new(crate::commands::layout::AppSubscriptions {
                app: inputs.app.clone(),
            }),
            themes: inputs.themes.clone(),
        });
    }

    fn phase_changed(&self, phase: UiPhase) {
        if let Some(client) = &self.0.client {
            client.peer_ui_phase_changed(phase);
        }
    }

    // ★Built on a worker thread★: in a boot the event loop creates windows after setup returns. The spare is written to the pool before it is built so the tray show and hide do not see it, and it comes after main (⑧) so the first window does not change.
    // ADR-0295 · ADR-0299 (TRD S21-slot-docking §3-9)
    fn build_spare(&self) {
        crate::commands::spare::spawn_spare_build(&self.0.app);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const SHOWS: [UiRequest; 2] = [
        UiRequest::Show(Activation::TrayClick),
        UiRequest::Show(Activation::NoSteal),
    ];
    const REQUESTS: [UiRequest; 3] = [SHOWS[0], SHOWS[1], UiRequest::Hide];
    const PHASES: [UiPhase; 5] = [
        UiPhase::Absent,
        UiPhase::Building,
        UiPhase::Built,
        UiPhase::Unloading,
        UiPhase::Failed,
    ];

    fn core_in(phase: UiPhase) -> UiCore {
        let core = UiCore::default();
        sync::lock(&core.state).phase = phase;
        core
    }

    #[test]
    fn the_request_table_covers_three_requests_by_five_phases() {
        use Activation::{NoSteal, TrayClick};
        use UiAction::*;
        let tray = UiRequest::Show(TrayClick);
        let llm = UiRequest::Show(NoSteal);
        let table = [
            (tray, UiPhase::Absent, StartBuild(TrayClick)),
            (tray, UiPhase::Building, ExistingWindows),
            (tray, UiPhase::Built, ExistingWindows),
            (tray, UiPhase::Unloading, RememberShow(TrayClick)),
            (tray, UiPhase::Failed, RestartBox),
            (llm, UiPhase::Absent, StartBuild(NoSteal)),
            (llm, UiPhase::Building, ExistingWindows),
            (llm, UiPhase::Built, ExistingWindows),
            (llm, UiPhase::Unloading, RememberShow(NoSteal)),
            (llm, UiPhase::Failed, Nothing),
            (UiRequest::Hide, UiPhase::Absent, Nothing),
            (UiRequest::Hide, UiPhase::Building, ExistingWindows),
            (UiRequest::Hide, UiPhase::Built, ExistingWindows),
            (UiRequest::Hide, UiPhase::Unloading, Nothing),
            (UiRequest::Hide, UiPhase::Failed, Nothing),
        ];
        assert_eq!(table.len(), REQUESTS.len() * PHASES.len());
        for (request, phase, want) in table {
            assert_eq!(
                decide(phase, false, request),
                want,
                "{request:?} in {phase:?}"
            );
        }
    }

    #[test]
    fn the_exiting_flag_overrides_every_cell_with_nothing() {
        for request in REQUESTS {
            for phase in PHASES {
                assert_eq!(
                    decide(phase, true, request),
                    UiAction::Nothing,
                    "{request:?} in {phase:?}"
                );
            }
        }
    }

    #[test]
    fn a_show_in_absent_claims_the_build_and_later_shows_act_on_the_existing_windows() {
        let core = UiCore::default();

        assert_eq!(
            core.request(SHOWS[1]),
            UiAction::StartBuild(Activation::NoSteal)
        );
        assert_eq!(core.phase(), UiPhase::Building);
        for request in REQUESTS {
            assert_eq!(
                core.request(request),
                UiAction::ExistingWindows,
                "{request:?}"
            );
        }
        assert_eq!(
            core.phase(),
            UiPhase::Building,
            "a request during a build changes nothing"
        );
    }

    #[test]
    fn concurrent_shows_start_one_build() {
        let core = UiCore::default();
        let start = std::sync::Barrier::new(8);

        let actions: Vec<UiAction> = std::thread::scope(|s| {
            let runs: Vec<_> = (0..8)
                .map(|i| {
                    let (core, start) = (&core, &start);
                    s.spawn(move || {
                        start.wait();
                        core.request(SHOWS[i % 2])
                    })
                })
                .collect();
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        });

        let starts = actions
            .iter()
            .filter(|a| matches!(a, UiAction::StartBuild(_)))
            .count();
        assert_eq!(starts, 1, "{actions:?}");
        assert!(
            actions
                .iter()
                .all(|a| matches!(a, UiAction::StartBuild(_) | UiAction::ExistingWindows)),
            "{actions:?}"
        );
        assert_eq!(core.phase(), UiPhase::Building);
    }

    #[test]
    fn a_person_s_show_in_failed_gets_one_restart_box_at_a_time() {
        let core = core_in(UiPhase::Failed);

        assert_eq!(core.request(SHOWS[0]), UiAction::RestartBox);
        assert_eq!(
            core.request(SHOWS[0]),
            UiAction::Nothing,
            "a box is already on screen"
        );
        core.box_closed();
        assert_eq!(
            core.request(SHOWS[0]),
            UiAction::RestartBox,
            "one box per open"
        );
        assert_eq!(core.phase(), UiPhase::Failed, "Failed is terminal");
    }

    // ADR-0447 decision 1 · 3 · ADR-0460 decision 2
    #[test]
    fn the_ui_gate_refuses_with_no_ui_and_passes_during_and_after_the_build() {
        for (phase, passes) in [
            (UiPhase::Absent, false),
            (UiPhase::Building, true),
            (UiPhase::Built, true),
            (UiPhase::Unloading, false),
            (UiPhase::Failed, false),
        ] {
            let gate = ui_gate(phase);
            assert_eq!(gate.is_ok(), passes, "{phase:?}");
            if let Err(text) = gate {
                assert_eq!(text, UI_NOT_OPEN, "{phase:?}");
            }
        }
        let host = UiHost::default();
        assert_eq!(
            host.require_ui(),
            Err(UI_NOT_OPEN.to_owned()),
            "a fresh host has no UI"
        );
        sync::lock(&host.core.state).phase = UiPhase::Built;
        assert_eq!(host.require_ui(), Ok(()));
    }

    // The daemon's and the CLI's unknown-command clauses and the shell's `window.showAll` declaration name the same command (`tests/layout_commands.rs` pins the declaration).
    #[test]
    fn the_refusal_names_the_command_that_opens_the_ui() {
        assert!(UI_NOT_OPEN.contains("window.showAll"), "{UI_NOT_OPEN}");
    }

    /// The phase an LLM show's request found decides its immediate answer (`commands::window_ctl`); here the request's own effect.
    #[test]
    fn an_llm_show_reports_the_phase_it_found_and_starts_at_most_one_build() {
        let llm = UiRequest::Show(Activation::NoSteal);
        let core = UiCore::default();

        assert_eq!(
            core.request_seen(llm),
            (
                RequestFound::Phase(UiPhase::Absent),
                UiAction::StartBuild(Activation::NoSteal)
            ),
            "no UI: this request starts the build"
        );
        assert_eq!(
            core.request_seen(llm),
            (
                RequestFound::Phase(UiPhase::Building),
                UiAction::ExistingWindows
            ),
            "a build runs: no second build"
        );
        assert_eq!(
            core_in(UiPhase::Built).request_seen(llm),
            (
                RequestFound::Phase(UiPhase::Built),
                UiAction::ExistingWindows
            )
        );
        assert_eq!(
            core_in(UiPhase::Unloading).request_seen(llm),
            (
                RequestFound::Phase(UiPhase::Unloading),
                UiAction::RememberShow(Activation::NoSteal)
            ),
            "unloading: the show waits for Absent"
        );
        let failed = core_in(UiPhase::Failed);
        assert_eq!(
            failed.request_seen(llm),
            (RequestFound::Phase(UiPhase::Failed), UiAction::Nothing)
        );
        assert!(
            !sync::lock(&failed.state).box_open,
            "no box for an LLM show"
        );
    }

    /// The ordering behind the `commands::window_ctl` show job answering "quitting": an LLM show finds `Built` and queues its main-thread job; Quit sets the exiting flag; the job's own gate then finds `Exiting` and skips the show.
    #[test]
    fn a_show_queued_in_built_is_skipped_by_its_job_once_quit_set_the_flag() {
        let llm = UiRequest::Show(Activation::NoSteal);
        let core = core_in(UiPhase::Built);

        assert_eq!(
            core.request_seen(llm),
            (
                RequestFound::Phase(UiPhase::Built),
                UiAction::ExistingWindows
            ),
            "the request: run today's show"
        );
        core.mark_exiting();
        assert_eq!(
            core.request_seen(llm),
            (RequestFound::Exiting, UiAction::Nothing),
            "the job's gate after Quit: no show"
        );
    }

    /// The ordering behind the `commands::window_ctl` show job answering "building" after it ran: an LLM show finds `Built` and queues its job; Close windows unloads, the windows go and an open starts the rebuild; the job's own gate then finds `Building` — main may not exist yet.
    #[test]
    fn a_show_queued_in_built_finds_building_once_close_windows_and_an_open_started_a_rebuild() {
        let llm = UiRequest::Show(Activation::NoSteal);
        let core = core_in(UiPhase::Built);

        assert_eq!(
            core.request_seen(llm).0,
            RequestFound::Phase(UiPhase::Built)
        );
        assert_eq!(core.request_unload(false).1, UnloadAll::Unloading);
        assert_eq!(core.windows_gone(&GoneSteps::new(&core)), Gone::Absent);
        assert_eq!(
            core.request(UiRequest::Show(Activation::TrayClick)),
            UiAction::StartBuild(Activation::TrayClick)
        );
        assert_eq!(
            core.request_seen(llm),
            (
                RequestFound::Phase(UiPhase::Building),
                UiAction::ExistingWindows
            ),
            "the job's gate: the show runs on the windows that exist, and found Building"
        );
    }

    /// An LLM show after Quit set the exiting flag is told so — its caller answers "quitting", not "building" or "shown" (`commands::window_ctl` `show_step`).
    #[test]
    fn an_llm_show_while_quitting_reports_exiting_and_builds_nothing() {
        let llm = UiRequest::Show(Activation::NoSteal);
        for phase in PHASES {
            let core = core_in(phase);
            core.mark_exiting();

            assert_eq!(
                core.request_seen(llm),
                (RequestFound::Exiting, UiAction::Nothing),
                "{phase:?}"
            );
            assert_eq!(core.phase(), phase, "{phase:?}: no build started");
        }
    }

    #[test]
    fn an_llm_show_in_failed_shows_no_box_and_takes_no_slot() {
        let core = core_in(UiPhase::Failed);

        assert_eq!(core.request(SHOWS[1]), UiAction::Nothing);
        assert_eq!(
            core.request(SHOWS[0]),
            UiAction::RestartBox,
            "the next person's open shows the box"
        );
    }

    #[test]
    fn only_a_person_s_first_failure_without_tauri_s_dialog_shows_the_box() {
        assert!(failure_shows_box(Activation::TrayClick, false));
        assert!(
            !failure_shows_box(Activation::TrayClick, true),
            "Tauri's missing-runtime dialog already showed"
        );
        assert!(!failure_shows_box(Activation::NoSteal, false));
        assert!(!failure_shows_box(Activation::NoSteal, true));
    }

    #[test]
    fn the_failure_box_slot_is_refused_while_a_box_is_open_or_the_app_exits() {
        let core = core_in(UiPhase::Failed);
        assert!(core.claim_box());
        assert!(!core.claim_box());
        core.box_closed();
        core.mark_exiting();
        assert!(!core.claim_box());
        assert_eq!(core.request(SHOWS[0]), UiAction::Nothing);
    }

    #[test]
    fn the_exiting_flag_is_set_while_the_layout_lock_is_held() {
        let layout = LayoutState::new();
        let core = UiCore::default();
        let mut held_at_mark = None;

        mark_exiting_holding(&layout, || {
            held_at_mark = Some(layout.0.try_lock().is_err());
            core.mark_exiting();
        });

        assert_eq!(held_at_mark, Some(true), "marked outside the layout lock");
        assert!(core.is_exiting());
        assert!(
            layout.0.try_lock().is_ok(),
            "the lock is released after the mark"
        );
    }

    #[test]
    fn a_box_claimed_before_quit_is_dropped_at_its_show_and_frees_the_slot() {
        let core = core_in(UiPhase::Failed);
        assert!(core.claim_box());
        assert!(core.box_may_show(), "not exiting: shown");

        core.box_closed();
        assert!(core.claim_box());
        core.mark_exiting();
        assert!(!core.box_may_show());
        assert!(!sync::lock(&core.state).box_open, "slot freed");
    }

    // The pure decision only. That `spawn_build` passes the setup-time lookup (`UiBuildInputs::webview_runtime_found`) rather than a fresh one is covered by code review only.
    #[test]
    fn tauri_dialog_shown_only_in_a_release_build_without_the_runtime() {
        // Debug builds: Tauri shows no dialog, so the shell box is never suppressed.
        assert_eq!(tauri_dialog_shown(false), !cfg!(debug_assertions));
        assert!(!tauri_dialog_shown(true));
    }

    #[test]
    fn a_claim_that_cannot_build_ends_failed_not_building() {
        let core = UiCore::default();
        assert_eq!(
            core.request(SHOWS[0]),
            UiAction::StartBuild(Activation::TrayClick)
        );

        core.fail_claimed();

        assert_eq!(core.phase(), UiPhase::Failed);
        assert_eq!(core.request(SHOWS[0]), UiAction::RestartBox);
    }

    #[test]
    fn after_the_exiting_flag_no_request_starts_a_build_and_no_build_runs() {
        let core = UiCore::default();
        core.mark_exiting();

        for request in REQUESTS {
            assert_eq!(core.request(request), UiAction::Nothing, "{request:?}");
        }
        let steps = Recorder::new(&core);
        assert_eq!(core.build(&steps), Err(BuildUiError::NotAbsent));
        assert!(steps.steps().is_empty());
        assert_eq!(core.phase(), UiPhase::Absent);
    }

    /// Records each step with the phase it saw; `main_fails` makes the window step fail and `exit_at` marks the app exiting inside that step.
    struct Recorder<'a> {
        core: &'a UiCore,
        main_fails: bool,
        exit_at: Option<&'static str>,
        steps: Mutex<Vec<String>>,
    }

    impl<'a> Recorder<'a> {
        fn new(core: &'a UiCore) -> Self {
            Self {
                core,
                main_fails: false,
                exit_at: None,
                steps: Mutex::new(Vec::new()),
            }
        }

        fn note(&self, step: &str) {
            let phase = self.core.phase();
            self.steps.lock().unwrap().push(format!("{step}:{phase:?}"));
            if self.exit_at == Some(step) {
                self.core.mark_exiting();
            }
        }

        fn steps(&self) -> Vec<String> {
            self.steps.lock().unwrap().clone()
        }
    }

    impl UiBuildSteps for Recorder<'_> {
        fn mark_usage(&self, visible: bool) {
            self.note(&format!("usage({visible})"));
        }
        fn open_windows(&self, exiting: &dyn Fn() -> bool) -> Result<(), MainWindowFailed> {
            self.note("windows");
            if exiting() {
                self.steps
                    .lock()
                    .unwrap()
                    .push("windows saw exiting".into());
            }
            if self.main_fails {
                Err(MainWindowFailed)
            } else {
                Ok(())
            }
        }
        fn sync_titles(&self) {
            self.note("titles");
        }
        fn resync_subscriptions(&self) {
            self.note("resync");
        }
        fn attach_restore_ports(&self) {
            self.note("restore_attach");
        }
        fn phase_changed(&self, phase: UiPhase) {
            self.note(&format!("phase({phase:?})"));
        }
        fn build_spare(&self) {
            self.note("spare");
        }
    }

    #[test]
    fn build_ui_marks_usage_then_runs_windows_titles_resync_restore_attach_then_publishes_built_before_the_spare(
    ) {
        let core = UiCore::default();
        let steps = Recorder::new(&core);

        assert_eq!(core.build(&steps), Ok(()));

        assert_eq!(
            steps.steps(),
            [
                "usage(true):Building",
                "windows:Building",
                "titles:Building",
                "resync:Building",
                "restore_attach:Building",
                "phase(Built):Built",
                "spare:Built",
            ]
        );
        assert_eq!(core.phase(), UiPhase::Built);
        for request in REQUESTS {
            assert_eq!(
                core.request(request),
                UiAction::ExistingWindows,
                "after Built: {request:?}"
            );
        }
    }

    #[test]
    fn a_runtime_build_runs_after_the_show_claimed_it() {
        let core = UiCore::default();
        assert_eq!(
            core.request(SHOWS[0]),
            UiAction::StartBuild(Activation::TrayClick)
        );
        let steps = Recorder::new(&core);

        assert_eq!(core.run_claimed(&steps), Ok(()));

        assert_eq!(
            steps.steps().first().map(String::as_str),
            Some("usage(true):Building")
        );
        assert_eq!(core.phase(), UiPhase::Built);
    }

    #[test]
    fn a_main_window_failure_fails_the_phase_puts_the_usage_marks_back_and_runs_no_later_step() {
        let core = UiCore::default();
        let steps = Recorder {
            main_fails: true,
            ..Recorder::new(&core)
        };

        assert_eq!(core.build(&steps), Err(BuildUiError::MainWindowFailed));

        assert_eq!(
            steps.steps(),
            [
                "usage(true):Building",
                "windows:Building",
                "phase(Failed):Failed",
                "usage(false):Failed"
            ]
        );
        assert_eq!(core.phase(), UiPhase::Failed);
        let again = Recorder::new(&core);
        assert_eq!(
            core.build(&again),
            Err(BuildUiError::NotAbsent),
            "Failed is terminal"
        );
        assert!(again.steps().is_empty());
        assert_ne!(
            core.request(SHOWS[0]),
            UiAction::StartBuild(Activation::TrayClick)
        );
    }

    #[test]
    fn exiting_during_a_build_stops_it_before_its_next_step() {
        let core = UiCore::default();
        let steps = Recorder {
            exit_at: Some("titles"),
            ..Recorder::new(&core)
        };

        assert_eq!(core.build(&steps), Err(BuildUiError::Exiting));

        assert_eq!(
            steps.steps(),
            [
                "usage(true):Building",
                "windows:Building",
                "titles:Building"
            ]
        );
        assert_eq!(core.phase(), UiPhase::Building, "never published Built");
    }

    #[test]
    fn the_window_step_reads_the_exiting_flag_live() {
        let core = UiCore::default();
        let steps = Recorder {
            exit_at: Some("windows"),
            ..Recorder::new(&core)
        };

        assert_eq!(core.build(&steps), Err(BuildUiError::Exiting));

        assert_eq!(
            steps.steps(),
            [
                "usage(true):Building",
                "windows:Building",
                "windows saw exiting"
            ]
        );
    }

    #[test]
    fn only_an_absent_ui_starts_a_build() {
        for from in [
            UiPhase::Building,
            UiPhase::Built,
            UiPhase::Unloading,
            UiPhase::Failed,
        ] {
            let core = core_in(from);
            let steps = Recorder::new(&core);

            assert_eq!(core.build(&steps), Err(BuildUiError::NotAbsent), "{from:?}");

            assert!(steps.steps().is_empty(), "{from:?}");
            assert_eq!(core.phase(), from, "{from:?}");
        }
    }

    /// Counts window steps across threads.
    struct Counter(AtomicUsize);

    impl UiBuildSteps for Counter {
        fn mark_usage(&self, _: bool) {}
        fn open_windows(&self, _: &dyn Fn() -> bool) -> Result<(), MainWindowFailed> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn sync_titles(&self) {}
        fn resync_subscriptions(&self) {}
        fn attach_restore_ports(&self) {}
        fn phase_changed(&self, _: UiPhase) {}
        fn build_spare(&self) {}
    }

    #[test]
    fn concurrent_builds_start_one() {
        let core = UiCore::default();
        let steps = Counter(AtomicUsize::new(0));
        let start = std::sync::Barrier::new(8);

        let outcomes: Vec<_> = std::thread::scope(|s| {
            let runs: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        core.build(&steps)
                    })
                })
                .collect();
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        });

        assert_eq!(steps.0.load(Ordering::SeqCst), 1);
        assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
        assert_eq!(core.phase(), UiPhase::Built);
    }

    // ── Close windows (ADR-0460) ──

    // ADR-0460 decision 5
    #[test]
    fn the_built_gate_passes_only_a_built_ui() {
        for (phase, want) in [
            (UiPhase::Absent, Err(UI_NOT_OPEN)),
            (UiPhase::Building, Err(UI_OPENING)),
            (UiPhase::Built, Ok(())),
            (UiPhase::Unloading, Err(UI_NOT_OPEN)),
            (UiPhase::Failed, Err(UI_NOT_OPEN)),
        ] {
            assert_eq!(built_gate(phase), want, "{phase:?}");
        }
        assert!(UI_OPENING.contains("window.showAll"), "{UI_OPENING}");
    }

    // ADR-0460 decisions 1, 5, 6
    #[test]
    fn close_windows_unloads_only_a_built_ui_and_never_while_the_crash_copy_question_is_open() {
        use UnloadAll::*;
        let table = [
            (UiPhase::Absent, false, Absent),
            (UiPhase::Absent, true, Absent),
            (UiPhase::Building, false, Building),
            (UiPhase::Building, true, Building),
            (UiPhase::Built, false, Unloading),
            (UiPhase::Built, true, CrashCopyOpen),
            (UiPhase::Unloading, false, Unloading),
            (UiPhase::Unloading, true, Unloading),
            (UiPhase::Failed, false, Failed),
            (UiPhase::Failed, true, Failed),
        ];
        assert_eq!(table.len(), PHASES.len() * 2);
        for (phase, copy_open, want) in table {
            assert_eq!(
                decide_unload(phase, false, copy_open),
                want,
                "{phase:?} copy_open={copy_open}"
            );
            assert_eq!(decide_unload(phase, true, copy_open), Quitting, "{phase:?}");
        }
    }

    #[test]
    fn close_windows_moves_built_to_unloading_and_a_refusal_changes_no_phase() {
        let core = core_in(UiPhase::Built);
        assert_eq!(
            core.request_unload(false),
            (RequestFound::Phase(UiPhase::Built), UnloadAll::Unloading)
        );
        assert_eq!(core.phase(), UiPhase::Unloading);

        for phase in [UiPhase::Absent, UiPhase::Building, UiPhase::Failed] {
            let core = core_in(phase);
            assert_ne!(core.request_unload(false).1, UnloadAll::Unloading);
            assert_eq!(core.phase(), phase, "{phase:?}");
        }
        let open = core_in(UiPhase::Built);
        assert_eq!(open.request_unload(true).1, UnloadAll::CrashCopyOpen);
        assert_eq!(
            open.phase(),
            UiPhase::Built,
            "the copy question keeps the UI"
        );
        let quitting = core_in(UiPhase::Built);
        quitting.mark_exiting();
        assert_eq!(
            quitting.request_unload(false),
            (RequestFound::Exiting, UnloadAll::Quitting)
        );
        assert_eq!(quitting.phase(), UiPhase::Built);
    }

    // ADR-0460: a show during the unload is kept once, the strongest asked; a hide is a no-op.
    #[test]
    fn shows_during_the_unload_are_remembered_once_with_the_strongest_activation() {
        let core = core_in(UiPhase::Unloading);
        core.request(SHOWS[1]);
        assert_eq!(
            sync::lock(&core.state).pending_show,
            Some(Activation::NoSteal)
        );
        core.request(SHOWS[0]);
        core.request(SHOWS[1]);
        assert_eq!(
            sync::lock(&core.state).pending_show,
            Some(Activation::TrayClick),
            "a person's click is not weakened by a later LLM show"
        );
        assert_eq!(core.request(UiRequest::Hide), UiAction::Nothing);
        assert_eq!(
            sync::lock(&core.state).pending_show,
            Some(Activation::TrayClick),
            "a hide does not forget the show"
        );
        assert_eq!(core.phase(), UiPhase::Unloading);
    }

    #[test]
    fn close_windows_again_retries_and_forgets_a_remembered_show() {
        let core = core_in(UiPhase::Unloading);
        core.request(SHOWS[0]);

        assert_eq!(
            core.request_unload(false),
            (
                RequestFound::Phase(UiPhase::Unloading),
                UnloadAll::Unloading
            )
        );

        assert_eq!(core.phase(), UiPhase::Unloading);
        assert_eq!(sync::lock(&core.state).pending_show, None);
    }

    /// Records each step with the phase it saw.
    struct GoneSteps<'a> {
        core: &'a UiCore,
        steps: Mutex<Vec<String>>,
    }

    impl<'a> GoneSteps<'a> {
        fn new(core: &'a UiCore) -> Self {
            Self {
                core,
                steps: Mutex::new(Vec::new()),
            }
        }

        fn steps(&self) -> Vec<String> {
            self.steps.lock().unwrap().clone()
        }
    }

    impl AbsentSteps for GoneSteps<'_> {
        fn drop_routes(&self) {
            let phase = self.core.phase();
            self.steps.lock().unwrap().push(format!("routes:{phase:?}"));
        }
        fn mark_hidden(&self) {
            let phase = self.core.phase();
            self.steps.lock().unwrap().push(format!("hidden:{phase:?}"));
        }
    }

    // ADR-0460 decision 4
    #[test]
    fn all_windows_gone_drops_routes_then_marks_usage_hidden_then_publishes_absent() {
        let core = core_in(UiPhase::Unloading);
        let steps = GoneSteps::new(&core);

        assert_eq!(core.windows_gone(&steps), Gone::Absent);

        assert_eq!(steps.steps(), ["routes:Unloading", "hidden:Unloading"]);
        assert_eq!(core.phase(), UiPhase::Absent);
        assert_eq!(
            core.request(SHOWS[0]),
            UiAction::StartBuild(Activation::TrayClick),
            "from Absent a show builds again"
        );
    }

    #[test]
    fn the_empty_store_exit_request_outside_unloading_does_nothing() {
        for phase in [
            UiPhase::Absent,
            UiPhase::Building,
            UiPhase::Built,
            UiPhase::Failed,
        ] {
            let core = core_in(phase);
            let steps = GoneSteps::new(&core);

            assert_eq!(core.windows_gone(&steps), Gone::Ignored, "{phase:?}");

            assert!(steps.steps().is_empty(), "{phase:?}");
            assert_eq!(core.phase(), phase, "{phase:?}");
        }
    }

    #[test]
    fn a_remembered_show_claims_the_rebuild_with_absent_in_one_step() {
        let core = core_in(UiPhase::Unloading);
        core.request(SHOWS[1]);
        let steps = GoneSteps::new(&core);

        assert_eq!(
            core.windows_gone(&steps),
            Gone::Rebuild(Activation::NoSteal)
        );

        assert_eq!(core.phase(), UiPhase::Building, "claimed with Absent");
        assert_eq!(sync::lock(&core.state).pending_show, None);
        assert_eq!(
            core.request(SHOWS[0]),
            UiAction::ExistingWindows,
            "no second build"
        );
        let build = Recorder::new(&core);
        assert_eq!(core.run_claimed(&build), Ok(()));
        assert_eq!(core.phase(), UiPhase::Built);
    }

    #[test]
    fn exiting_wins_over_a_remembered_show_at_absent() {
        let core = core_in(UiPhase::Unloading);
        core.request(SHOWS[0]);
        core.mark_exiting();
        let steps = GoneSteps::new(&core);

        assert_eq!(core.windows_gone(&steps), Gone::Absent);

        assert_eq!(core.phase(), UiPhase::Absent, "no build claimed");
    }

    #[test]
    fn the_router_is_emptied_before_any_unsubscribe() {
        let router = OutputRouter::new();
        let (a, b) = (uuid::Uuid::from_u128(1), uuid::Uuid::from_u128(2));
        router.set_visible_agents_for_test(&[b, a]);
        let mut sent = Vec::new();

        unroute(&router, |agent| {
            assert!(
                router.targets(a).is_empty() && router.targets(b).is_empty(),
                "unsubscribed while the router still routed"
            );
            sent.push(agent);
        });

        assert_eq!(sent, [a, b]);
        assert!(router.clear().is_empty(), "nothing left to unsubscribe");
    }

    #[test]
    fn build_ui_before_the_inputs_are_handed_over_builds_nothing() {
        let host = UiHost::default();

        assert_eq!(host.build_ui(), Err(BuildUiError::NoInputs));

        assert_eq!(host.core.phase(), UiPhase::Absent);
    }
}

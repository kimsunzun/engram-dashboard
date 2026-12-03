//! Whether the WebView UI exists, and the one sequence that builds it ([`UiHost::build_ui`]).
//! - Phases: `Absent` → `Building` → `Built`, or `Building` → `Failed`. `Built` and `Failed` are terminal for the process — the UI is never freed again. Only `Absent` starts a build (one build per process).
//! - Every show and hide asks [`gate`] first (the table is [`decide`]): a show in `Absent` starts the build; during `Building` show and hide act on the windows that exist then and nothing is kept for windows built later — known limit (ADR-0443 decision 5): a hide also misses a window created but not yet held for first paint, which first paint then reveals — that reveal marks it visible in usage interest again (`first_paint`), so usage stays consistent; in `Failed` they do nothing except a person's show, which gets the restart box (at most one on screen).
//! - Exiting flag ([`UiHost::mark_exiting`]): from then on no build starts, no box shows, a running build stops before its next step, and `state::placement::open_restored_popouts` removes nothing from the model.
//! - The build uses only the instances setup made ([`UiBuildInputs`], handed over once in setup) and re-creates none: a second `ThemeControl` would break the push-order lock inside the one `EffectiveThemes`.
//! - The state lock is a leaf: no window call, log or other lock while it is held.
//! - Known limit: the Windows dialog backend (rfd) runs an already-launched restart box on its own thread, so a box launched just before Quit can still appear; the process exit closes it.
//! - Known limit: a WebView2 install between Tauri's runtime init (its "installed" lookup) and setup's lookup ([`UiBuildInputs::webview_runtime_found`]) could still give both Tauri's dialog and the restart box. That window spans plugin init and setup up to the lookup, including up to `state::lock::LOCK_WAIT` (3 s) while the boot plugin waits for a previous instance's run lock.
//! - Callers: boot setup builds inline on the main thread before the event loop runs; a runtime build runs on a blocking worker — building a window inside a synchronous handler deadlocks on Windows (`commands::spare`), and the show requests come from main-thread handlers that only post.
// ADR-0443

use std::sync::{Arc, Mutex, OnceLock};

use engram_dashboard_base::sync;
use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

use crate::daemon_client::DaemonClient;
use crate::layout::window_ctl::Activation;
use crate::layout::LayoutState;
use crate::output_router::OutputRouter;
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

/// The request × phase table. The exiting flag overrides every cell with `Nothing`.
// ADR-0443: requests during a build get no special handling — they act on the windows that exist (decision 5); `Failed` is terminal and only a person's show answers, with the restart box (decision 8).
fn decide(phase: UiPhase, exiting: bool, request: UiRequest) -> UiAction {
    if exiting {
        return UiAction::Nothing;
    }
    match (request, phase) {
        (UiRequest::Show(how), UiPhase::Absent) => UiAction::StartBuild(how),
        (_, UiPhase::Building | UiPhase::Built) => UiAction::ExistingWindows,
        (UiRequest::Show(Activation::TrayClick), UiPhase::Failed) => UiAction::RestartBox,
        (UiRequest::Show(Activation::NoSteal), UiPhase::Failed)
        | (UiRequest::Hide, UiPhase::Absent | UiPhase::Failed) => UiAction::Nothing,
    }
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
}

/// The pure part of [`UiHost`] — the state and the build order, with no Tauri (ADR-0012 seam).
#[derive(Debug, Default)]
struct UiCore {
    state: Mutex<UiState>,
}

impl UiCore {
    fn request(&self, request: UiRequest) -> UiAction {
        let mut state = sync::lock(&self.state);
        let action = decide(state.phase, state.exiting, request);
        match action {
            UiAction::StartBuild(_) => state.phase = UiPhase::Building,
            UiAction::RestartBox if state.box_open => return UiAction::Nothing,
            UiAction::RestartBox => state.box_open = true,
            UiAction::ExistingWindows | UiAction::Nothing => {}
        }
        action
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

    /// The build after its claim: usage marks → main + pop-outs → titles → resync → restore ports → `Built` → spare. A main failure ends in `Failed` with the usage marks put back to hidden.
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
            steps.mark_usage(false);
            return Err(BuildUiError::MainWindowFailed);
        }
        let before_built: [&dyn Fn(); 3] = [
            &|| steps.sync_titles(),
            &|| steps.resync_subscriptions(),
            // ★After ⑨★: `open_restored_popouts` runs once per process; an accept committed before it would fail recreating the window the accept already created, remove that pop-out from the model and orphan the OS window (docs in `state::placement`).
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

    /// Builds the UI if none exists yet, on the calling thread: main → pop-outs + theme push → OS titles → subscription resync → restore ports attached → `Built` → spare. `Err(MainWindowFailed)` = main could not be created; the caller decides what follows (a boot exits — ADR-0283).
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

/// The entry every show and hide path calls first — `true` = run today's path on the windows that exist now. A show in `Absent` starts the build on a worker and returns `false`. Main thread only (tray, X and single-instance handlers, `commands::window_ctl::TauriWindowControl` main-thread jobs); it never builds or waits here.
pub(crate) fn gate(app: &AppHandle, request: UiRequest) -> bool {
    use tauri::Manager;
    let Some(ui) = app.try_state::<Arc<UiHost>>() else {
        tracing::error!(
            module = "ui_host",
            ?request,
            "UiHost not managed; running the request on the existing windows"
        );
        return true;
    };
    match ui.core.request(request) {
        UiAction::ExistingWindows => return true,
        UiAction::StartBuild(how) => {
            tracing::info!(module = "ui_host", ?request, "ui build requested");
            ui.inner().clone().spawn_build(how);
        }
        UiAction::RestartBox => show_restart_box(app, ui.inner().clone()),
        UiAction::Nothing => {
            tracing::info!(module = "ui_host", ?request, phase = ?ui.core.phase(), "ui request does nothing in this phase");
        }
    }
    false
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

    // Restore coordinator ports (TRD S21-storage §6-7).
    fn attach_restore_ports(&self) {
        let inputs = self.0;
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
    const PHASES: [UiPhase; 4] = [
        UiPhase::Absent,
        UiPhase::Building,
        UiPhase::Built,
        UiPhase::Failed,
    ];

    fn core_in(phase: UiPhase) -> UiCore {
        let core = UiCore::default();
        sync::lock(&core.state).phase = phase;
        core
    }

    #[test]
    fn the_request_table_covers_three_requests_by_four_phases() {
        use Activation::{NoSteal, TrayClick};
        use UiAction::*;
        let tray = UiRequest::Show(TrayClick);
        let llm = UiRequest::Show(NoSteal);
        let table = [
            (tray, UiPhase::Absent, StartBuild(TrayClick)),
            (tray, UiPhase::Building, ExistingWindows),
            (tray, UiPhase::Built, ExistingWindows),
            (tray, UiPhase::Failed, RestartBox),
            (llm, UiPhase::Absent, StartBuild(NoSteal)),
            (llm, UiPhase::Building, ExistingWindows),
            (llm, UiPhase::Built, ExistingWindows),
            (llm, UiPhase::Failed, Nothing),
            (UiRequest::Hide, UiPhase::Absent, Nothing),
            (UiRequest::Hide, UiPhase::Building, ExistingWindows),
            (UiRequest::Hide, UiPhase::Built, ExistingWindows),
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
        for from in [UiPhase::Building, UiPhase::Built, UiPhase::Failed] {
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

    #[test]
    fn build_ui_before_the_inputs_are_handed_over_builds_nothing() {
        let host = UiHost::default();

        assert_eq!(host.build_ui(), Err(BuildUiError::NoInputs));

        assert_eq!(host.core.phase(), UiPhase::Absent);
    }
}

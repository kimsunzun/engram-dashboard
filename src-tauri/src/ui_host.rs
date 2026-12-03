//! Whether the WebView UI exists, and the one sequence that builds it ([`UiHost::build_ui`]).
//! - Phases: `Absent` → `Building` → `Built`, or `Building` → `Failed`. `Built` and `Failed` are terminal for the process — the UI is never freed again. Only `Absent` starts a build (one build per process).
//! - The build uses only the instances setup made ([`UiBuildInputs`], handed over once in setup) and re-creates none: a second `ThemeControl` would break the push-order lock inside the one `EffectiveThemes`.
//! - The phase lock is a leaf: no window call, log or other lock while it is held.
//! - Caller: boot setup, on the main thread before the event loop runs, so the completion step runs inline.
// ADR-0443

use std::sync::{Arc, Mutex, OnceLock};

use engram_dashboard_base::sync;
use tauri::AppHandle;

use crate::daemon_client::DaemonClient;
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

/// How a build shows its windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reveal {
    /// Main and pop-outs are held hidden and shown at their first paint, like a visible boot.
    Launch,
    /// Main is built hidden without focus and waits for a show (`--hidden` boot). Pop-outs are still held for first paint; the boot's final hide withdraws that hold (`state::placement::restore_windows`).
    Hidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildUiError {
    /// The phase was not `Absent`; nothing was built.
    NotAbsent,
    /// Setup has not handed over the build inputs; nothing was built and the phase is unchanged.
    NoInputs,
    /// Main could not be created; the phase is `Failed` and no step after main ran.
    MainWindowFailed,
}

/// The instances the build uses — the same ones setup made for the command table and the human paths.
pub(crate) struct UiBuildInputs {
    pub(crate) app: AppHandle,
    pub(crate) webview_env: Arc<WebviewEnv>,
    pub(crate) layout: LayoutState,
    pub(crate) themes: ThemeControl,
    pub(crate) router: Arc<OutputRouter>,
    /// `None` when the client runtime could not be created — the subscription resync is skipped, as everywhere else without a client.
    pub(crate) client: Option<Arc<DaemonClient>>,
    pub(crate) restore: Arc<RestoreCoordinator>,
}

/// Managed in the builder, before any window exists; setup hands it the build inputs ([`Self::provide`]).
#[derive(Default)]
pub(crate) struct UiHost {
    phase: Mutex<UiPhase>,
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

    /// Builds the UI if none exists yet: main → pop-outs + theme push → OS titles → subscription resync → restore ports attached → `Built` → spare. `Err(MainWindowFailed)` = main could not be created; the caller decides what follows (a boot exits — ADR-0283).
    pub(crate) fn build_ui(&self, reveal: Reveal) -> Result<(), BuildUiError> {
        let Some(inputs) = self.inputs.get() else {
            tracing::error!(
                module = "ui_host",
                "build_ui before UiHost::provide; nothing built"
            );
            return Err(BuildUiError::NoInputs);
        };
        run_build(&self.phase, &TauriBuildSteps(inputs), reveal)
    }
}

/// The steps of one build, in the order [`run_build`] calls them — a seam so the order is tested without windows (ADR-0012).
trait UiBuildSteps {
    /// Boot steps ⑧ ⑨ — main, then the saved pop-outs and one theme push. `Err` = main could not be created (no pop-out opened).
    fn open_windows(&self, reveal: Reveal) -> Result<(), MainWindowFailed>;
    fn sync_titles(&self);
    /// Boot step ⑩ — router and usage interest recomputed once with the final window set.
    fn resync_subscriptions(&self);
    fn attach_restore_ports(&self);
    fn build_spare(&self);
}

fn run_build(
    phase: &Mutex<UiPhase>,
    steps: &impl UiBuildSteps,
    reveal: Reveal,
) -> Result<(), BuildUiError> {
    let seen = {
        let mut phase = sync::lock(phase);
        let seen = *phase;
        if seen == UiPhase::Absent {
            *phase = UiPhase::Building;
        }
        seen
    };
    if seen != UiPhase::Absent {
        tracing::info!(module = "ui_host", phase = ?seen, "build_ui skipped: UI not absent");
        return Err(BuildUiError::NotAbsent);
    }
    // Transitions are logged after the phase lock is released (leaf lock); a build that stalls leaves its last transition.
    tracing::info!(module = "ui_host", ?reveal, "ui phase Absent -> Building");
    if steps.open_windows(reveal).is_err() {
        *sync::lock(phase) = UiPhase::Failed;
        tracing::warn!(
            module = "ui_host",
            ?reveal,
            "ui phase Building -> Failed (main window)"
        );
        return Err(BuildUiError::MainWindowFailed);
    }
    steps.sync_titles();
    steps.resync_subscriptions();
    // ★After ⑨★: `open_restored_popouts` is boot-only; an accept committed before it would fail recreating the window the accept already created, remove that pop-out from the model and orphan the OS window (docs in `state::placement`).
    steps.attach_restore_ports();
    // Completion — inline: the only caller is setup on the main thread.
    *sync::lock(phase) = UiPhase::Built;
    tracing::info!(module = "ui_host", ?reveal, "ui phase Building -> Built");
    steps.build_spare();
    Ok(())
}

/// `restore_windows`' `boot_hidden` flag for a reveal: only `Hidden` builds main hidden without a first-paint show.
fn hides_main(reveal: Reveal) -> bool {
    match reveal {
        Reveal::Launch => false,
        Reveal::Hidden => true,
    }
}

struct TauriBuildSteps<'a>(&'a UiBuildInputs);

impl UiBuildSteps for TauriBuildSteps<'_> {
    fn open_windows(&self, reveal: Reveal) -> Result<(), MainWindowFailed> {
        let inputs = self.0;
        crate::state::placement::restore_windows(
            &inputs.app,
            &inputs.webview_env,
            hides_main(reveal),
            &inputs.layout,
            &inputs.themes,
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

    // ★Built on a worker thread★: in a boot the event loop creates windows after setup returns. The spare is written to the pool before it is built so the `--hidden` hide and the tray do not see it, and it comes after main (⑧) so the first window does not change.
    // ADR-0295 · ADR-0299 (TRD S21-slot-docking §3-9)
    fn build_spare(&self) {
        crate::commands::spare::spawn_spare_build(&self.0.app);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Records each step with the phase it saw; `main_fails` makes the window step fail.
    struct Recorder<'a> {
        phase: &'a Mutex<UiPhase>,
        main_fails: bool,
        steps: Mutex<Vec<String>>,
    }

    impl<'a> Recorder<'a> {
        fn new(phase: &'a Mutex<UiPhase>, main_fails: bool) -> Self {
            Self {
                phase,
                main_fails,
                steps: Mutex::new(Vec::new()),
            }
        }

        fn note(&self, step: &str) {
            let phase = *self.phase.lock().unwrap();
            self.steps.lock().unwrap().push(format!("{step}:{phase:?}"));
        }

        fn steps(&self) -> Vec<String> {
            self.steps.lock().unwrap().clone()
        }
    }

    impl UiBuildSteps for Recorder<'_> {
        fn open_windows(&self, reveal: Reveal) -> Result<(), MainWindowFailed> {
            self.note(&format!("windows({reveal:?})"));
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
    fn build_ui_runs_windows_titles_resync_restore_attach_then_publishes_built_before_the_spare() {
        let phase = Mutex::new(UiPhase::Absent);
        let steps = Recorder::new(&phase, false);

        assert_eq!(run_build(&phase, &steps, Reveal::Launch), Ok(()));

        assert_eq!(
            steps.steps(),
            [
                "windows(Launch):Building",
                "titles:Building",
                "resync:Building",
                "restore_attach:Building",
                "spare:Built",
            ]
        );
        assert_eq!(*phase.lock().unwrap(), UiPhase::Built);
    }

    #[test]
    fn build_ui_passes_its_reveal_to_the_window_step() {
        let phase = Mutex::new(UiPhase::Absent);
        let steps = Recorder::new(&phase, false);

        assert_eq!(run_build(&phase, &steps, Reveal::Hidden), Ok(()));

        assert_eq!(steps.steps()[0], "windows(Hidden):Building");
    }

    #[test]
    fn a_main_window_failure_fails_the_phase_and_runs_no_later_step() {
        let phase = Mutex::new(UiPhase::Absent);
        let steps = Recorder::new(&phase, true);

        assert_eq!(
            run_build(&phase, &steps, Reveal::Launch),
            Err(BuildUiError::MainWindowFailed)
        );

        assert_eq!(steps.steps(), ["windows(Launch):Building"]);
        assert_eq!(*phase.lock().unwrap(), UiPhase::Failed);
    }

    #[test]
    fn only_an_absent_ui_starts_a_build() {
        for from in [UiPhase::Building, UiPhase::Built, UiPhase::Failed] {
            let phase = Mutex::new(from);
            let steps = Recorder::new(&phase, false);

            assert_eq!(
                run_build(&phase, &steps, Reveal::Launch),
                Err(BuildUiError::NotAbsent),
                "{from:?}"
            );

            assert!(steps.steps().is_empty(), "{from:?}");
            assert_eq!(*phase.lock().unwrap(), from, "{from:?}");
        }
    }

    /// Counts window steps across threads.
    struct Counter(AtomicUsize);

    impl UiBuildSteps for Counter {
        fn open_windows(&self, _: Reveal) -> Result<(), MainWindowFailed> {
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
        let phase = Mutex::new(UiPhase::Absent);
        let steps = Counter(AtomicUsize::new(0));
        let start = std::sync::Barrier::new(8);

        let outcomes: Vec<_> = std::thread::scope(|s| {
            let runs: Vec<_> = (0..8)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        run_build(&phase, &steps, Reveal::Launch)
                    })
                })
                .collect();
            runs.into_iter().map(|run| run.join().unwrap()).collect()
        });

        assert_eq!(steps.0.load(Ordering::SeqCst), 1);
        assert_eq!(outcomes.iter().filter(|o| o.is_ok()).count(), 1);
        assert_eq!(*phase.lock().unwrap(), UiPhase::Built);
    }

    #[test]
    fn only_a_hidden_reveal_creates_main_hidden() {
        assert!(!hides_main(Reveal::Launch));
        assert!(hides_main(Reveal::Hidden));
    }

    #[test]
    fn build_ui_before_the_inputs_are_handed_over_builds_nothing() {
        let host = UiHost::default();

        assert_eq!(host.build_ui(Reveal::Launch), Err(BuildUiError::NoInputs));

        assert_eq!(*host.phase.lock().unwrap(), UiPhase::Absent);
    }
}

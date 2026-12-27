//! Quitting the app: the final draft writes, the exiting flag, the end of the daemon, then the exit ([`quit_app`]). The daemon =
//! a child this app spawned that has not published yet, and the one `daemon.json` names, whoever started it.
//! Asking the person first is the caller's (`tray::quit`); the flag that says one is being asked about, under way or held is
//! here ([`ASKING`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tauri::{AppHandle, Manager};

use crate::commands::preset_drafts::HeldQuit;
use crate::pc::daemon::control::DaemonControl;
use crate::pc::daemon::local::LocalDaemon;
use crate::pc::daemon::shutdown::{StopOrigin, StopOutcome, StopPlan};
use crate::pc::windows::ui_host::UiHost;

/// A quit confirmation is open, or the quit it confirmed is under way or held for drafts — a further Quit click starts no second quit.
// One flag for all of it: a cancelled hold must also clear the mark its confirmation left, or Quit clicks would stay ignored.
// ADR-0456 · ADR-0338 decision 10
pub(crate) static ASKING: AtomicBool = AtomicBool::new(false);

/// A quit held for drafts (`pc::commands::quit_drafts::quit_held_by_drafts`): no Quit click starts another until it ends.
pub(crate) fn hold() {
    hold_flag(&ASKING);
}

pub(crate) fn hold_flag(asking: &AtomicBool) {
    asking.store(true, Ordering::Release);
}

/// The held quit was cancelled — the next Quit click asks again.
pub(crate) fn rearm() {
    rearm_flag(&ASKING);
}

pub(crate) fn rearm_flag(asking: &AtomicBool) {
    asking.store(false, Ordering::Release);
}

/// The two halves the preset drafts end a held quit with (`commands::preset_drafts::HeldQuit`).
pub(crate) fn held_quit(app: &AppHandle) -> HeldQuit {
    let app = app.clone();
    HeldQuit {
        go_on: Arc::new(move || quit_app(&app)),
        rearm: Arc::new(rearm),
    }
}

// Quit the whole app — write the preset drafts (a failed write or a save in flight holds the quit here, ADR-0338 decision 10 — `pc::commands::quit_drafts::quit_held_by_drafts`), set the UI exiting flag, end the daemon, then exit whatever the outcome (ADR-0026 · ADR-0445): close the launch admission, wait for a launch call in flight (no cutoff), end a spawned daemon that has not published, then stop the one `daemon.json` names, whoever started it, on the one stop path's `Exit` plan — at most 4 s on this thread, with the identity-checked kill at its bound on Windows (unix never kills; a daemon that does not stop outlives the app there — ADR-0024). The stop runs on the daemon client's runtime, the only runtime the shell owns — with no client (setup failed to build it) there is nothing to end, only the exit (R10).
// ADR-0451: only a person quits — the tray 「Quit」 item leads here; no command and no invoke.
pub(crate) fn quit_app(app: &AppHandle) {
    let ui = app.try_state::<Arc<UiHost>>();
    let daemon = app.try_state::<Arc<LocalDaemon>>();
    let quit = quit_in_order(
        || crate::pc::commands::quit_drafts::quit_held_by_drafts(app),
        hold,
        || {
            if let Some(ui) = &ui {
                ui.mark_exiting();
            }
        },
        daemon
            .as_ref()
            .map(|daemon| daemon.inner().as_ref() as &dyn DaemonControl),
    );
    if quit.is_ok() {
        app.exit(0);
    }
}

/// [`quit_in_order`] stopped at the drafts: nothing else was done.
#[derive(Debug, PartialEq, Eq)]
struct DraftsHeld;

// The order of [`quit_app`] before its exit: the final draft writes (a failure or a save in flight holds the quit — nothing after them runs), the exiting flag, then the spawned, unpublished daemon, then the daemon stop.
// ADR-0443 decision 9: a relaunch's `WM_COPYDATA` (a cross-process sent message) and a queued tray click are dispatched before tao's posted `RequestExit` that `app.exit(0)` sends — a flag set only at `ExitRequested` would let them start a UI build during quit.
// ADR-0338 decision 10: the drafts are written before the daemon is stopped — the close question's [Save] needs the daemon.
// A held quit lets no further Quit click start another (`hold_clicks`) until the person answers it or cancels.
fn quit_in_order(
    drafts_held: impl FnOnce() -> bool,
    hold_clicks: impl FnOnce(),
    mark_exiting: impl FnOnce(),
    client: Option<&dyn DaemonControl>,
) -> Result<Option<StopOutcome>, DraftsHeld> {
    if drafts_held() {
        hold_clicks();
        return Err(DraftsHeld);
    }
    mark_exiting();
    Ok(stop_before_exit(client))
}

// The daemon half of [`quit_app`] — `None` = no client, nothing stopped (R10).
// ADR-0445 decision 4: the admission closes and a spawned, unpublished daemon is ended before the stop reads `daemon.json` — a start
//   spawning after that read would outlive the app.
// `pub` for the real-daemon run of it (`tests/stop_smoke.rs`).
pub fn stop_before_exit(client: Option<&dyn DaemonControl>) -> Option<StopOutcome> {
    let Some(client) = client else {
        tracing::warn!(
            module = "app_exit",
            "quit_app: no daemon client — exiting without stopping the daemon"
        );
        return None;
    };
    client.end_unpublished();
    let outcome = client.stop(StopPlan::Exit, StopOrigin::AppExit);
    tracing::info!(
        module = "app_exit",
        ?outcome,
        "quit_app: daemon stop done — exiting"
    );
    Some(outcome)
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;
    use crate::daemon_client::test_support::FakeControl;
    use crate::pc::discovery::{DiscoveryError, LaunchGate};

    // R10: without a client quit skips the stop; with one it stops through the real `LocalDaemon` from a blocking thread (an unconnected one finds no daemon to stop). The plan it picks is `quit_stops_on_the_exit_plan`'s.
    // ADR-0445: its launch admission is open before the quit and closed after it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn quit_stops_through_the_client_and_skips_without_one() {
        assert_eq!(stop_before_exit(None), None);
        let daemon = Arc::new(LocalDaemon::unconnected(tokio::runtime::Handle::current()));
        let admitted = daemon.launch_admission().launch(&mut || Ok(None));
        assert!(matches!(admitted, Ok(None)), "{admitted:?}");

        let quitting = daemon.clone();
        let outcome =
            tokio::task::spawn_blocking(move || stop_before_exit(Some(quitting.as_ref())))
                .await
                .unwrap();
        assert_eq!(outcome, Some(StopOutcome::NoTarget));

        let mut launched = false;
        let refused = daemon.launch_admission().launch(&mut || {
            launched = true;
            Ok(None)
        });
        assert!(
            matches!(refused, Err(DiscoveryError::LaunchClosed)),
            "{refused:?}"
        );
        assert!(!launched, "refused without running the launch");
    }

    /// A client that writes its stop into a log shared with the exiting mark.
    struct OrderClient<'a>(&'a RefCell<Vec<String>>);

    impl DaemonControl for OrderClient<'_> {
        fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome {
            self.0
                .borrow_mut()
                .push(format!("stop:{plan:?}:{origin:?}"));
            StopOutcome::NoTarget
        }

        fn attach_in_background(&self) {
            self.0.borrow_mut().push("attach".into());
        }

        fn end_unpublished(&self) {
            self.0.borrow_mut().push("end_unpublished".into());
        }
    }

    // ADR-0445 decision 4: the unpublished daemon is ended before the stop reads `daemon.json`. Covers the helper's order only. That `quit_app` passes `UiHost::mark_exiting` in is not observed by any test or GUI scene (G13 checks the daemon shutdown, not this flag) — code review only.
    #[test]
    fn quit_in_order_marks_exiting_before_the_daemon_stop() {
        let log = RefCell::new(Vec::new());
        let quit = quit_in_order(
            || {
                log.borrow_mut().push("drafts".into());
                false
            },
            || log.borrow_mut().push("hold".into()),
            || log.borrow_mut().push("exiting".into()),
            Some(&OrderClient(&log)),
        );
        assert_eq!(quit, Ok(Some(StopOutcome::NoTarget)));
        assert_eq!(
            log.into_inner(),
            ["drafts", "exiting", "end_unpublished", "stop:Exit:AppExit"]
        );

        let marked = Cell::new(false);
        assert_eq!(
            quit_in_order(|| false, || (), || marked.set(true), None),
            Ok(None)
        );
        assert!(marked.get(), "set even with no client");
    }

    // ADR-0338 decision 10: a failed final draft write holds the quit before the exiting flag and the daemon stop, and holds
    //   tray Quit clicks until it is answered.
    #[test]
    fn a_quit_held_by_the_drafts_holds_the_clicks_and_stops_nothing() {
        let log = RefCell::new(Vec::new());
        let quit = quit_in_order(
            || true,
            || log.borrow_mut().push("hold".into()),
            || log.borrow_mut().push("exiting".into()),
            Some(&OrderClient(&log)),
        );
        assert_eq!(quit, Err(DraftsHeld));
        assert_eq!(log.into_inner(), ["hold"]);
    }

    #[test]
    fn quit_stops_on_the_exit_plan() {
        let client = FakeControl::new(StopOutcome::Timeout);
        assert_eq!(
            stop_before_exit(Some(&client)),
            Some(StopOutcome::Timeout),
            "the outcome does not change the exit"
        );
        assert_eq!(client.calls(), ["end_unpublished", "stop:Exit:AppExit"]);
    }
}

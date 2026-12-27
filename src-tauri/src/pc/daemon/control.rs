//! What turning the daemon on and off asks of [`LocalDaemon`] — shared by the tray's daemon item (`crate::pc::tray`) and the app's
//! quit (`crate::pc::app_exit`), neither of which depends on the other for it.

use super::local::LocalDaemon;
use super::shutdown::{StopOrigin, StopOutcome, StopPlan};

/// A seam so the callers' order is tested without a runtime or a daemon (ADR-0012); the real one is [`LocalDaemon`], each call blocking or firing as the method it names.
pub trait DaemonControl {
    fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome;
    fn attach_in_background(&self);
    /// Quit's half before its stop — [`LocalDaemon::end_unpublished_for_quit`].
    fn end_unpublished(&self);
}

impl DaemonControl for LocalDaemon {
    fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome {
        self.stop_daemon_blocking(plan, origin)
    }

    fn attach_in_background(&self) {
        self.client().ensure_in_background();
    }

    fn end_unpublished(&self) {
        self.end_unpublished_for_quit();
    }
}

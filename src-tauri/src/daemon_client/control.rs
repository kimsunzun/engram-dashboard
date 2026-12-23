//! What turning the daemon on and off asks of the daemon client — shared by the tray's daemon item (`crate::tray`) and the app's
//! quit (`crate::app_exit`), neither of which depends on the other for it.

use std::sync::Arc;

use super::shutdown::{StopOrigin, StopOutcome, StopPlan};
use super::DaemonClient;

/// A seam so the callers' order is tested without a runtime or a daemon (ADR-0012); the real one is the `Arc<DaemonClient>` impl, each call blocking or firing as the [`DaemonClient`] method it names.
pub trait DaemonControl {
    fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome;
    fn attach_in_background(&self);
    /// Quit's half before its stop — [`DaemonClient::end_unpublished_for_quit`].
    fn end_unpublished(&self);
}

impl DaemonControl for Arc<DaemonClient> {
    fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome {
        self.stop_daemon_blocking(plan, origin)
    }

    fn attach_in_background(&self) {
        self.ensure_in_background();
    }

    fn end_unpublished(&self) {
        self.end_unpublished_for_quit();
    }
}

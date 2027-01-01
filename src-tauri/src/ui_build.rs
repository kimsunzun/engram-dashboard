//! The parts of a UI build that do not make a window: the usage-interest marks of the model's windows, and the steps after the windows exist — OS titles, subscription resync, restore ports. The caller owns their order and holds no lock.

use std::sync::Arc;

use tauri::AppHandle;

use crate::daemon_client::DaemonClient;
use crate::layout::LayoutState;
use crate::output_router::OutputRouter;
use crate::state::restore::{RestoreCoordinator, RestorePorts, RestoreWindows};
use crate::theme::ThemeControl;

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

// Apply the OS title once to each built window, after ⑨ removed the popouts it could not open from the model. Without it the title stays at the build-time "Engram" until the next tab change. (TRD S26-window-chrome §4-4 ③)
pub(crate) fn sync_titles(app: &AppHandle, layout: &LayoutState) {
    if let Err(e) =
        crate::layout::apply::sync_titles(layout, &crate::commands::layout::TauriEvents { app })
    {
        tracing::warn!(
            "could not apply the window titles after boot (applied on the next tab change): {e}"
        );
    }
}

// The boot-stage plugin runs before the client and could not call it, and it must follow ⑨ (popout removal). Without it, agent output of restored slots goes to no window until the next layout change.
pub(crate) fn resync_subscriptions(
    layout: &LayoutState,
    router: &OutputRouter,
    client: &DaemonClient,
) {
    match layout.0.lock() {
        Ok(mut mgr) => crate::layout::SubscriptionSync::resync(
            &crate::commands::layout::RouterSubs { router, client },
            &mut mgr,
        ),
        Err(_) => {
            tracing::error!("the layout lock is poisoned, so the post-boot subscription recompute could not run")
        }
    }
}

// Restore coordinator ports (TRD S21-storage §6-7); `windows` = its OS window port. They hold only an `AppHandle`, so a rebuild after Close windows keeps the first ones (ADR-0460).
pub(crate) fn attach_restore_ports(
    app: &AppHandle,
    restore: &RestoreCoordinator,
    windows: Arc<dyn RestoreWindows>,
    themes: &ThemeControl,
) {
    if restore.ports_attached() {
        return;
    }
    restore.attach(RestorePorts {
        windows,
        events: Arc::new(crate::commands::layout::OwnedEvents { app: app.clone() }),
        subs: Arc::new(crate::commands::layout::AppSubscriptions { app: app.clone() }),
        themes: themes.clone(),
    });
}

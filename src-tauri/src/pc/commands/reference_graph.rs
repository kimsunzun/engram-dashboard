//! `reference_graph_show` on a PC (`apply::show_reference_graph`).
// ADR-0594 · ADR-0427

use std::sync::Arc;

use engram_dashboard_command::CommandError;
use tauri::{AppHandle, State, WebviewWindow};

use crate::commands::layout::{RouterSubs, TauriEvents};
use crate::commands::library_view::TauriViewEvents;
use crate::commands::reference_graph::{deadline_for, open_refusal, tell_viewer};
use crate::daemon_client::DaemonClient;
use crate::layout::apply::{self, GraphAsker, OpenGraphError};
use crate::layout::labels::PopupCounter;
use crate::layout::reference_graph::{GraphShowRequest, GraphShown};
use crate::layout::window_ctl::WindowControl;
use crate::layout::{LayoutState, WindowHost, MAIN_WINDOW_LABEL};
use crate::light_window::LightWindows;
use crate::output_router::OutputRouter;
use crate::view_commands::ViewCommandBridge;

/// Hands `request` to one graph viewer and answers where it went. `human` = a person asked in the calling window, a tab window or a light one: that
/// graph comes forward. Else an LLM, whose window is main. `request_id` = the bus call it runs for. On the blocking pool: it may build a window, waits for an
/// earlier call's and for the raise job (as `open_settings`).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn reference_graph_show(
    app: AppHandle,
    window: WebviewWindow,
    windows: State<'_, Arc<LightWindows>>,
    layout: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    counter: State<'_, Arc<PopupCounter>>,
    host: State<'_, Arc<dyn WindowHost>>,
    control: State<'_, Arc<dyn WindowControl>>,
    bridge: State<'_, Arc<ViewCommandBridge>>,
    request_id: Option<String>,
    request: GraphShowRequest,
    human: bool,
) -> Result<GraphShown, CommandError> {
    let (windows, layout) = (windows.inner().clone(), layout.inner().clone());
    let (router, client) = (router.inner().clone(), client.inner().clone());
    let (counter, host) = (counter.inner().clone(), host.inner().clone());
    let (control, bridge) = (control.inner().clone(), bridge.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let from = if human {
            window.label()
        } else {
            MAIN_WINDOW_LABEL
        };
        let asker = GraphAsker {
            window: from,
            zoom_level: windows.zoom_level(from),
            person: human,
        };
        let shown = apply::show_reference_graph(
            &layout,
            &RouterSubs {
                router: &router,
                client: &client,
            },
            &TauriEvents { app: &app },
            &TauriViewEvents::new(app.clone()),
            &*host,
            &*counter,
            &*control,
            &request,
            asker,
            || deadline_for(&bridge, window.label(), request_id.as_deref()),
            u64::try_from(engram_dashboard_base::time::now_epoch_ms()).unwrap_or(0),
        );
        if let Ok(shown) | Err(OpenGraphError::NotRaised { shown, .. }) = &shown {
            tell_viewer(&app, shown);
        }
        shown.map_err(open_refusal)
    })
    .await
    .map_err(|e| {
        CommandError::internal(format!("showing the reference graph did not finish: {e}"))
    })?
}

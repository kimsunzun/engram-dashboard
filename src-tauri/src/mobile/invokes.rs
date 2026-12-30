//! The invokes a phone answers in its own way, under the names the PC's have (`crate::pc::commands`); what they answer without Tauri is in [`super::answers`].
//! The page sends both sides the same arguments and reads the same answer. `src/device/phoneInvokes.test.ts` compares the two sides and lists where a phone differs.
//! Not in the PC's test build: Tauri exports the helper macros of every command from the crate root, where the PC's of the same names stand.
// ADR-0551

use std::sync::Arc;

use engram_dashboard_command::CommandError;
use tauri::{AppHandle, State, Window};
use uuid::Uuid;

use crate::commands::daemon_link::DaemonStatusDto;
use crate::commands::layout::{RouterSubs, TauriEvents};
use crate::commands::library_view::TauriViewEvents;
use crate::commands::reference_graph::{deadline_for, open_refusal, tell_viewer};
use crate::commands::tab_drop::TauriDropShell;
use crate::daemon_client::DaemonClient;
use crate::launch_block::{asked_agent, LaunchBlocks, ShowBlockedAnswer, ShowBlockedRefusal};
use crate::layout::labels::PopupCounter;
use crate::layout::reference_graph::{GraphShowRequest, GraphShown};
use crate::layout::window_ctl::WindowControl;
use crate::layout::zoom::WindowZoom;
use crate::layout::{apply, LayoutState, UiMetrics};
use crate::output_router::OutputRouter;
use crate::tab_drop::wire::{TabDrop, TabDropReply};
use crate::tab_drop::{self, DropBook, DropPorts};
use crate::view_commands::ViewCommandBridge;
use crate::window_facts::{WindowFrame, WindowRoleReply};

use super::answers::{ask_the_pc, presets_refused, status_of, FRAME, NO_POINTER, ROLE};
use super::link::PhoneLink;
use super::starts::{PageShows, Starts};
use super::window::OneWindow;

// ── The daemon ───────────────────────────────────────────────────────────────────────────────

/// The PC's explicit start; a phone starts no daemon, so it asks the PC to let it in. The PC's options (`timeout_ms`, `console`) are not read.
#[tauri::command]
pub(crate) async fn daemon_start(
    link: State<'_, Arc<PhoneLink>>,
    client: State<'_, Arc<DaemonClient>>,
) -> Result<(), String> {
    ask_the_pc(&link, &client).await
}

/// Alive = connected: from here nothing else of a daemon can be seen.
#[tauri::command]
pub(crate) fn daemon_status(client: State<'_, Arc<DaemonClient>>) -> DaemonStatusDto {
    status_of(client.status().state)
}

// ── A refused start ──────────────────────────────────────────────────────────────────────────

/// The PC's `show_launch_blocked` without a window of its own: `Opened` tells the page to show the reasons in its dialog. The PC's `anchor` is not read.
#[tauri::command]
pub(crate) async fn show_launch_blocked(
    blocks: State<'_, Arc<LaunchBlocks>>,
    agent_id: String,
) -> Result<ShowBlockedAnswer, ShowBlockedRefusal> {
    blocks
        .show_in_page(&asked_agent(&agent_id)?)
        .await
        .map(ShowBlockedAnswer::from)
        .map_err(ShowBlockedRefusal::from)
}

// ── An agent's presets ───────────────────────────────────────────────────────────────────────

/// The PC's `show_agent_presets` without a window of its own: one more preset area, in the first empty one of the visible tab. The PC's `anchor` is not read.
// ADR-0591
#[tauri::command]
pub(crate) async fn show_agent_presets(
    app: AppHandle,
    layout: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    control: State<'_, Arc<dyn WindowControl>>,
    agent: Uuid,
) -> Result<(), CommandError> {
    apply::open_agent_presets(
        &layout,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &TauriViewEvents::new(app.clone()),
        &OneWindow,
        control.as_ref(),
        agent.to_string(),
        None,
        u64::try_from(engram_dashboard_base::time::now_epoch_ms()).unwrap_or(0),
    )
    .map(|_| ())
    .map_err(presets_refused)
}

// ── The reference graph ──────────────────────────────────────────────────────────────────────

/// The PC's `reference_graph_show` without a window of its own, for a person too: the graph slot there is, else a new one in the first empty area of the
/// visible tab. The PC's `human` and `viewer` are not read.
// ADR-0591
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) fn reference_graph_show(
    app: AppHandle,
    window: Window,
    layout: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    bridge: State<'_, Arc<ViewCommandBridge>>,
    request_id: Option<String>,
    request: GraphShowRequest,
) -> Result<GraphShown, CommandError> {
    let deadline = deadline_for(&bridge, window.label(), request_id.as_deref())
        .map_err(|e| CommandError::internal(e.to_string()))?;
    let shown = apply::show_in_graph_slot(
        &layout,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        request,
        deadline,
    )
    .map_err(open_refusal)?;
    if let Some(viewer) = shown.slot {
        tell_viewer(&app, &shown.window, viewer);
    }
    Ok(shown)
}

// ── What the page measures ───────────────────────────────────────────────────────────────────

#[tauri::command]
pub(crate) fn report_window_canvas(
    window: Window,
    state: State<'_, LayoutState>,
    w: u32,
    h: u32,
) -> Result<(), String> {
    apply::report_window_canvas(&state, window.label(), w, h)
}

#[tauri::command]
pub(crate) fn report_ui_metrics(
    window: Window,
    state: State<'_, LayoutState>,
    metrics: UiMetrics,
) -> Result<(), String> {
    apply::report_ui_metrics(&state, window.label(), metrics)
}

/// The system sizes the window, so a minimum is accepted and not used.
#[tauri::command]
pub(crate) fn report_window_min_width() {}

/// The window is shown from the start; nothing waits for its first paint.
#[tauri::command]
pub(crate) fn webview_painted() {}

/// What main shows after a start or a redraw — it decides whether this start settles.
// ADR-0557
#[tauri::command]
pub(crate) fn report_start(starts: State<'_, Arc<Starts>>, shows: PageShows) {
    starts.page_shows(shows);
}

// ── The window ───────────────────────────────────────────────────────────────────────────────

#[tauri::command]
pub(crate) fn window_role() -> WindowRoleReply {
    ROLE
}

#[tauri::command]
pub(crate) fn window_frame() -> WindowFrame {
    FRAME
}

/// The PC's `tab_drop` with its answer, for targets inside the window.
// ADR-0296
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn tab_drop(
    window: Window,
    app: AppHandle,
    layout: State<'_, LayoutState>,
    book: State<'_, Arc<DropBook>>,
    router: State<'_, Arc<OutputRouter>>,
    counter: State<'_, Arc<PopupCounter>>,
    client: State<'_, Arc<DaemonClient>>,
    drop: TabDrop,
) -> Result<TabDropReply, String> {
    let ports = DropPorts {
        state: &layout,
        subs: &RouterSubs {
            router: &router,
            client: &client,
        },
        events: &TauriEvents { app: &app },
        host: &OneWindow,
        labels: &**counter,
        shell: &TauriDropShell { app: &app },
    };
    Ok(tab_drop::handle(
        &book,
        &ports,
        drop,
        window.label(),
        &NO_POINTER,
        &tab_drop::source_frame(None),
        None,
    ))
}

/// The PC's zoom keys, which a keyboard on a phone has too: the page there has one size.
// ADR-0578
#[tauri::command]
pub(crate) fn zoom_window() -> Result<WindowZoom, String> {
    Err("the window cannot be zoomed on a phone".to_owned())
}

/// The PC's Ctrl+Shift+Enter; the slot menu does not offer it on a phone.
// ADR-0574
#[tauri::command]
pub(crate) fn toggle_slot_expand() -> Result<bool, String> {
    Err("a slot cannot fill its tab on a phone".to_owned())
}

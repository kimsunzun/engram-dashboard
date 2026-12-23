//! tray — the Tauri-integrated tray module (ADR-0026: tray integrated into the app, 2 processes). Run on Windows only so far; what a click on the icon does is the platform crate's answer per OS (ADR-0541). `build_tray(app)` is called once in `setup()`.
// hangul-ok-begin
//! ## Structure (3 layers — CLAUDE.md 「코어 격리」 · 「LLM-우선 제어」)
// hangul-ok-end
//! - [`core`] — pure (no OS/Tauri/discovery): the MenuAction intent enum, menu_id↔action mapping, the daemon item and the menu's item views, IconState, `to_grayscale_rgba`. The unit-test target.
//! - [`actions`] — the impure side effects of the tray's own items (`refresh_tray_icon`, the daemon-op watch's steps, the check-item toggles, the tray's failure boxes). A click whose effect other callers share calls that shared function: the windows `crate::ui_windows`, the quit `crate::app_exit`, the sign-in entry `crate::sign_in::autostart`.
//! - [`notices`] — the first-hide notice (once per data folder); [`quit`] — the Quit confirmation in front of `quit_app` (ADR-0456).
//! - This file (`mod.rs`) — Tauri wiring: TrayIconBuilder, menu creation, `on_menu_event` dispatch, the two icon sets (TrayIcons state), the menu item handles (TrayItems state) and the one render that writes them ([`post_render`] — ADR-0444).

pub mod actions;
pub mod core;
pub(crate) mod notices;
pub(crate) mod quit;

use std::sync::{Arc, Mutex};

use engram_dashboard_base::sync;
use engram_dashboard_platform::tray::IconClick;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager, Wry};

use engram_dashboard_protocol::DaemonInfo;

use actions::{LivenessState, TRAY_ID};
use core::{DaemonItem, DaemonRequest, MenuAction, MenuView, UiView, WindowRequest};

use crate::daemon_client::control::DaemonControl;
use crate::daemon_client::op::DaemonOp;
use crate::daemon_client::shutdown::{StopOrigin, StopOutcome, StopPlan};
use crate::daemon_client::start::{StartOrigin, StartToken};
use crate::daemon_client::DaemonClient;
use crate::discovery::DiscoveryError;
use crate::layout::window_ctl::Activation;
use crate::settings::SettingsService;
use crate::state::restore::RestoreCoordinator;
use crate::ui_host::UiPhase;
use crate::ui_language::TrayMenuText;
use crate::ui_text::Lang;
use crate::ui_windows::{self, AskedBy};

// Two tray icon sets: color (daemon alive) · gray (dead). Created once in setup and managed as state — redoing the .ico decode/grayscale at every update is wasteful, so refresh's `set_icon` only swaps one of the two (`Image<'static>` is an internal Cow, clone is cheap; `set_icon` needs ownership).
pub struct TrayIcons {
    pub active: Image<'static>,
    pub inactive: Image<'static>,
}

const ICON_ICO: &[u8] = include_bytes!("../../icons/icon.ico");

// Create the two tray icon sets. Color = .ico decode via Tauri `Image::from_bytes` (image-ico feature, no separate image crate); gray = the decoded RGBA converted with `core::to_grayscale_rgba` and rebuilt with `Image::new_owned`.
fn build_icons() -> tauri::Result<TrayIcons> {
    let active = Image::from_bytes(ICON_ICO)?;
    let (w, h) = (active.width(), active.height());
    let gray_rgba = core::to_grayscale_rgba(active.rgba(), w, h);
    let inactive = Image::new_owned(gray_rgba, w, h);
    let active = active.to_owned();
    Ok(TrayIcons { active, inactive })
}

/// The menu item handles and the daemon item as last rendered. [`build_tray`] manages them right after it makes the menu, before
///   `TrayIconBuilder::build` — so they stay managed even if that last call fails.
// ADR-0373 · ADR-0444
pub(crate) struct TrayItems {
    window: MenuItem<Wry>,
    close: MenuItem<Wry>,
    daemon: MenuItem<Wry>,
    autostart: CheckMenuItem<Wry>,
    start_on_launch: CheckMenuItem<Wry>,
    quit: MenuItem<Wry>,
    /// The last render — a click on the daemon item acts on its daemon state and a click on the window item on its UI view (ADR-0444
    ///   decision 5), and an unreadable sign-in entry keeps its mark ([`core::sign_in_mark`]).
    rendered: Mutex<MenuView>,
    /// The last sign-in read failure logged — the same failure is logged once, not at every render.
    sign_in_failure: Mutex<Option<String>>,
}

impl TrayItems {
    // Called on the main thread, where the setters run in place (from another thread they would wait for the main thread).
    fn render(&self, lang: Lang, view: MenuView) {
        *sync::lock(&self.rendered) = view;
        for item in core::item_views(lang, view) {
            let result = match item.action {
                MenuAction::ToggleMainWindow => self.window.set_text(item.text),
                MenuAction::CloseWindows => self
                    .close
                    .set_text(item.text)
                    .and_then(|()| self.close.set_enabled(item.enabled)),
                MenuAction::ToggleDaemon => self
                    .daemon
                    .set_text(item.text)
                    .and_then(|()| self.daemon.set_enabled(item.enabled)),
                MenuAction::ToggleAutostart => render_check(&self.autostart, item),
                MenuAction::ToggleStartOnLaunch => render_check(&self.start_on_launch, item),
                MenuAction::QuitApp => self.quit.set_text(item.text),
            };
            if let Err(e) = result {
                tracing::warn!(
                    module = "tray",
                    item = item.action.menu_id(),
                    "could not render a menu item: {e}"
                );
            }
        }
        tracing::info!(
            module = "tray",
            ui = ?view.ui,
            copy_open = view.copy_open,
            daemon = ?view.daemon,
            enabled = view.daemon.enabled(),
            sign_in = view.sign_in,
            start_on_launch = view.start_on_launch,
            lang = lang.code(),
            "tray menu rendered"
        );
    }
}

fn render_check(check: &CheckMenuItem<Wry>, item: core::ItemView) -> tauri::Result<()> {
    check.set_text(item.text)?;
    match item.checked {
        Some(checked) => check.set_checked(checked),
        None => Ok(()),
    }
}

/// The menu's values now — each read when the render runs, never carried from the event that asked for it, so an older event's
///   render cannot overwrite a newer value.
// ADR-0444 decision 6: a check click's render reads the effective value here, not the value its toggle wrote.
fn current_view(
    app: &AppHandle,
    last: MenuView,
    sign_in_failure: &Mutex<Option<String>>,
) -> MenuView {
    let (alive, applied_find) = app
        .try_state::<LivenessState>()
        .map_or((None, 0), |liveness| liveness.alive_and_applied_find());
    let (op, found) =
        app.try_state::<Arc<DaemonClient>>()
            .map_or((DaemonOp::Idle, None), |client| {
                let state = *client.daemon_op().borrow();
                (state.op, state.last_found.map(|found| found.seq))
            });
    let sign_in = crate::sign_in::autostart::autostart_enabled(app);
    // The lock is a leaf: released before the log line.
    let first = note_failure(&mut sync::lock(sign_in_failure), &sign_in);
    let sign_in_read = match sign_in {
        Ok(enabled) => Some(enabled),
        Err(e) if first => {
            tracing::warn!(
                module = "tray",
                "could not read the autostart entry for the menu: {e}"
            );
            None
        }
        Err(_) => None,
    };
    let start_on_launch = app
        .try_state::<Arc<SettingsService>>()
        .is_none_or(|settings| settings.starts_daemon_on_launch());
    // ADR-0460 decision 6: each read under its own leaf lock, none held together.
    let phase = crate::ui_host::phase(app).unwrap_or(UiPhase::Absent);
    let copy_open = app
        .try_state::<Arc<RestoreCoordinator>>()
        .is_some_and(|restore| restore.question_open());
    MenuView {
        ui: core::ui_view(phase, ui_windows::main_shown(app)),
        copy_open,
        daemon: core::daemon_item(core::shown_alive(alive, op, found, applied_find), op),
        sign_in: core::sign_in_mark(sign_in_read, last.sign_in),
        start_on_launch,
    }
}

/// Records a read's outcome — true when it is a failure other than the last one recorded (a success clears the record, so the
///   failure coming back is logged again).
fn note_failure(last: &mut Option<String>, read: &Result<bool, String>) -> bool {
    match read {
        Ok(_) => {
            *last = None;
            false
        }
        Err(e) if last.as_deref() == Some(e.as_str()) => false,
        Err(e) => {
            *last = Some(e.clone());
            true
        }
    }
}

/// The one writer of every menu item's text, enabled state and check mark (ADR-0444 decision 4). Main thread only. No items =
///   `build_tray` failed before it made the menu (tolerated — the app runs without a tray).
fn render(app: &AppHandle, lang: Lang) {
    if let Some(items) = app.try_state::<TrayItems>() {
        let last = *sync::lock(&items.rendered);
        items.render(lang, current_view(app, last, &items.sign_in_failure));
    }
}

/// Posts [`render`] in the effective `ui.language` to the main thread and returns — every item change, check hook and check click
///   calls it. Posts run first in, first out; from the main thread the post runs in place.
pub(crate) fn post_render(app: &AppHandle) {
    let handle = app.clone();
    let posted = app.run_on_main_thread(move || {
        let lang = crate::ui_language::current(&handle);
        render(&handle, lang);
    });
    if let Err(e) = posted {
        tracing::warn!(
            module = "tray",
            "could not post the menu render to the main thread: {e}"
        );
    }
}

/// The tray side of a `ui.language` change — posts the render in `lang` to the main thread and returns without waiting, so the settings reply is not held by a busy main thread. Main-thread posts run first in, first out, so they land in the hook's order.
// ADR-0444 decision 4: ADR-0373's relabel step is the render, so a language change keeps every item's state.
pub(crate) struct TauriTrayText<'a>(pub &'a AppHandle);

impl TrayMenuText for TauriTrayText<'_> {
    fn relabel(&self, lang: Lang) {
        let app = self.0.clone();
        let posted = self.0.run_on_main_thread(move || render(&app, lang));
        if let Err(e) = posted {
            tracing::warn!(
                module = "tray",
                lang = lang.code(),
                "could not post the menu relabel to the main thread: {e}"
            );
        }
    }
}

/// Whether a left click on the icon opens the menu. Linux ignores it — the panel opens the menu there.
// ADR-0541
const fn menu_on_left_click(icon_click: IconClick) -> bool {
    match icon_click {
        IconClick::LeftOpensWindow => false,
        IconClick::OpensMenu | IconClick::MenuOnly => true,
    }
}

/// Whether this mouse event on the icon shows the windows. A click fires Down and Up, so only the release counts — both would
///   show them twice.
// ADR-0541
fn click_shows_windows(
    icon_click: IconClick,
    button: MouseButton,
    state: MouseButtonState,
) -> bool {
    match icon_click {
        IconClick::LeftOpensWindow => button == MouseButton::Left && state == MouseButtonState::Up,
        IconClick::OpensMenu | IconClick::MenuOnly => false,
    }
}

// Create and wire the tray (once in setup): manage the two icon sets and attach the menu · handler. Menu (ADR-0444 · ADR-0460): Hide / Open main window / Close windows / ──separator── / the daemon item / ──separator── / Start at sign-in / Start daemon on launch / ──separator── / Quit — ids and order from `core::MenuAction` (pure); the items are made blank and [`render`] writes their text, enabled state and marks. Click → `action_for_menu_id` → dispatch. Where a left click opens the window it shows the UI too ([`click_shows_windows`]); hide is main's X or the window item.
pub fn build_tray(app: &App) -> tauri::Result<()> {
    let icon_click = engram_dashboard_platform::tray::icon_click();
    let icons = build_icons()?;
    let initial = icons.inactive.clone();
    app.manage(icons);

    let handle = app.handle();
    let item = |a: MenuAction| MenuItem::with_id(handle, a.menu_id(), "", true, None::<&str>);
    // ADR-0027 §55: autostart is a check item; the render reads whether it is registered. The registration argument (`--hidden`, no mode argument — ADR-0029) is in the entry's data (`sign_in` — ADR-0455).
    let check =
        |a: MenuAction| CheckMenuItem::with_id(handle, a.menu_id(), "", true, false, None::<&str>);
    let window = item(MenuAction::ToggleMainWindow)?;
    let close = item(MenuAction::CloseWindows)?;
    let daemon = item(MenuAction::ToggleDaemon)?;
    let autostart = check(MenuAction::ToggleAutostart)?;
    let start_on_launch = check(MenuAction::ToggleStartOnLaunch)?;
    let quit = item(MenuAction::QuitApp)?;
    let menu = Menu::with_items(
        handle,
        &[
            &window,
            &close,
            &PredefinedMenuItem::separator(handle)?,
            &daemon,
            &PredefinedMenuItem::separator(handle)?,
            &autostart,
            &start_on_launch,
            &PredefinedMenuItem::separator(handle)?,
            &quit,
        ],
    )?;

    app.manage(TrayItems {
        window,
        close,
        daemon,
        autostart,
        start_on_launch,
        quit,
        // Before the first render: an unreadable sign-in entry shows unchecked.
        rendered: Mutex::new(MenuView {
            ui: UiView::Absent,
            copy_open: false,
            daemon: DaemonItem::Start,
            sign_in: false,
            start_on_launch: true,
        }),
        sign_in_failure: Mutex::new(None),
    });
    render(handle, crate::ui_language::current(handle));

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(initial)
        .tooltip("Engram")
        .menu(&menu)
        // The default is true, so the value is always given (Tauri 2.11: `menu_on_left_click` is deprecated → `show_menu_on_left_click`).
        .show_menu_on_left_click(menu_on_left_click(icon_click))
        .on_menu_event(|app, event| dispatch_menu(app, event.id.as_ref()))
        // Brings back all UI windows, or builds the UI on the first click after a tray-only launch (user request, ADR-0229 · ADR-0443). `ui_windows::show_main_ui` is the same function the commands and a relaunch call (CLAUDE.md "LLM-first control"). A person's press, so it is the "click" branch (TRD S26-window-chrome §6-2).
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button,
                button_state,
                ..
            } = event
            {
                if click_shows_windows(icon_click, button, button_state) {
                    ui_windows::show_main_ui(
                        tray.app_handle(),
                        Activation::TrayClick,
                        AskedBy::Tray,
                    );
                }
            }
        })
        .build(app)?;

    actions::refresh_tray_icon(&app.handle().clone());
    Ok(())
}

// The periodic daemon-liveness observer (spawned once in setup). Fixes the stuck-gray bug: even if the daemon starts or dies externally after boot, the tray icon · emit follow within ≤PROBE_INTERVAL.
// Periodic probe = ADR-0028 "observer impl behind the bus (pre-flip)": this polling is not a temporary workaround but the single push source Rust owns. At the flip stage, when liveness comes directly from daemon connection (WS) events, the probe mechanism is replaced by those events but the bus/subscriber shape — "the Rust observer detects a change and pushes to the tray (native) and the WebView (emit)" — is unchanged; the frontend later subscribes to `daemon-status-changed` (ADR-0028 single push channel).
// Division of labor with the stop-end push: the stuck-gray race right after a stop is blocked by the stop flight's end (`spawn_daemon_op_watch` — gray at once, alive probes of that daemon suppressed); this observer complements it — immediacy is the stop end's, external changes (daemon appearing after boot · crash) are the observer's within ≤PROBE_INTERVAL.
// Error isolation: neither probe nor publish may kill the observer thread, so results are ignored (errors are internal warns) and it loops forever (a panic is not caught — the hook turns a shell panic into a shell exit, ADR-0292). Change decision · duplicate blocking · suppression window · stale-read drop belong to `LivenessState` behind `actions::probe_daemon_liveness`; the observer only calls that probe. The initial icon is set by build_tray's refresh with publish first setting `last`, so the observer's first loop giving the same value is ignored (no change).
pub fn spawn_daemon_observer(app: &AppHandle) {
    const PROBE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(3);

    let app = app.clone();
    std::thread::Builder::new()
        .name("engram-daemon-observer".into())
        .spawn(move || {
            let data_dir = crate::discovery::default_data_dir();
            loop {
                // ADR-0028
                actions::probe_daemon_liveness(&app, &data_dir);
                std::thread::sleep(PROBE_INTERVAL);
            }
        })
        .map_err(|e| tracing::warn!("[tray] daemon observer thread spawn failed: {e}"))
        .ok();
}

/// Applies each stop flight's end and each daemon a start found to the tray's liveness (ADR-0444), whatever the origin (tray, quit,
///   the launch start, a request), and renders the menu for every change (a start or stop beginning or
///   ending): a thread waits on the client's `daemon_op` watch and runs [`actions::OpWatch::steps`] for each value it reads, the
///   value present when it starts included. Spawned once in setup after [`build_tray`]; with no client there is no operation to
///   follow.
pub fn spawn_daemon_op_watch(app: &AppHandle) {
    let Some(client) = app.try_state::<Arc<DaemonClient>>() else {
        return;
    };
    let mut op = client.daemon_op();
    let app = app.clone();
    std::thread::Builder::new()
        .name("engram-daemon-op".into())
        .spawn(move || {
            let mut watch = actions::OpWatch::new();
            loop {
                let state = *op.borrow_and_update();
                for step in watch.steps(state) {
                    actions::run_watch_step(&app, step);
                }
                // Ends with the client's watch (never in production — the client lives as long as the app).
                if tauri::async_runtime::block_on(op.changed()).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| tracing::warn!("[tray] daemon op watch thread spawn failed: {e}"))
        .ok();
}

// Menu click id → MenuAction → action; each arm calls the one function of its effect — the tray's own in `actions`, a shared one where it lives.
// Daemon on/off blocks for seconds (the one start's search · the stop flight's bound) and `on_menu_event` is on the main thread, so a direct call would freeze the tray · windows — it goes to a `spawn_blocking` worker. A start's found daemon and a stop's end reach the icon through [`spawn_daemon_op_watch`]; a start also probes with `refresh_tray_icon` (main-thread `set_icon`) when it answered.
fn dispatch_menu(app: &AppHandle, menu_id: &str) {
    let Some(action) = core::action_for_menu_id(menu_id) else {
        tracing::warn!("[tray] unknown menu id: {menu_id}");
        return;
    };
    match action {
        MenuAction::ToggleMainWindow => click_window_item(app),
        // ADR-0460 decision 6: no box — a destroy failure is a log line, and the item stays enabled while unloading so a second press retries.
        MenuAction::CloseWindows => {
            crate::ui_host::unload_ui(app);
        }
        MenuAction::ToggleDaemon => click_daemon_item(app),
        MenuAction::ToggleAutostart => actions::toggle_autostart(app),
        MenuAction::ToggleStartOnLaunch => actions::toggle_start_on_launch(app),
        MenuAction::QuitApp => quit::quit_clicked(app),
    }
}

/// A click on the window item — acts on the label last rendered ([`core::window_click`]): a person's hide (the first-hide notice may show) or a person's show.
// ADR-0444 decision 5 · ADR-0456
fn click_window_item(app: &AppHandle) {
    let rendered = app
        .try_state::<TrayItems>()
        .map_or(UiView::Absent, |items| sync::lock(&items.rendered).ui);
    match core::window_click(rendered) {
        WindowRequest::Hide => ui_windows::hide_main_ui(app, AskedBy::Tray),
        WindowRequest::Show => {
            ui_windows::show_main_ui(app, Activation::TrayClick, AskedBy::Tray);
        }
    }
}

/// A click on the daemon item — acts on the item last rendered ([`core::daemon_click`]); the operation in flight is read from the client's watch, no probe.
fn click_daemon_item(app: &AppHandle) {
    let rendered = app
        .try_state::<TrayItems>()
        .map(|items| sync::lock(&items.rendered).daemon);
    let client = app
        .try_state::<Arc<DaemonClient>>()
        .map(|client| client.inner().clone());
    let op = client
        .as_ref()
        .map_or(DaemonOp::Idle, |client| client.daemon_op().borrow().op);
    match rendered.and_then(|item| core::daemon_click(item, op)) {
        Some(request) => spawn_daemon_action(app, client, request),
        None => tracing::info!(?rendered, ?op, "[tray] daemon item click ignored"),
    }
}

fn spawn_daemon_action(app: &AppHandle, client: Option<Arc<DaemonClient>>, request: DaemonRequest) {
    let app = app.clone();
    // ADR-0442: taken here on the main thread, so the start shows as starting before the worker runs.
    let token = match request {
        DaemonRequest::Start => client.as_ref().map(|client| client.start_token()),
        DaemonRequest::Stop => None,
    };
    // A worker panic is not guarded (intentional): in the production shell the hook turns a panic in the closure below into a shell exit (ADR-0292), so an RAII drop guard (SignalOnDrop) to revive the icon update has no place. In a test build without the hook a panic before set/refresh only misses that click's icon update, and the next on/off click's probe recovers the state.
    tauri::async_runtime::spawn_blocking(move || {
        let tray_client = client.as_ref().map(|client| client as &dyn DaemonControl);
        match request {
            DaemonRequest::Start => {
                let failed = start_daemon(tray_client, || launch_daemon(client.as_deref(), token));
                actions::refresh_tray_icon(&app);
                // ADR-0444 decision 7: after the start returned — its token and the start serialization are released, so a box
                //   left open holds neither.
                if let Some(cause) = failed {
                    actions::report_start_failure(&app, &cause);
                }
            }
            DaemonRequest::Stop => {
                if stop_daemon(tray_client).is_none() {
                    actions::refresh_tray_icon(&app);
                }
            }
        }
    });
}

/// Why a tray start found no daemon.
#[derive(Debug)]
enum TrayStartError {
    /// Quit closed the launch admission (ADR-0445) — the app is quitting.
    Closed,
    /// The cause text.
    Failed(String),
}

/// Tray 「Start daemon」 (R10): `launch` = the one start, which attaches to the daemon it found; after a failed or timed-out start the link attaches in the background — a daemon that comes up later is found by its retries. A start refused because the app is quitting attaches nothing, like the launch start. A stop in flight is not waited out (`daemon_client::shutdown`). Returns the cause of a failure the person is told about — `None` for a start that found its daemon or was refused by Quit (ADR-0444 decision 7: no box then).
fn start_daemon(
    client: Option<&dyn DaemonControl>,
    launch: impl FnOnce() -> Result<DaemonInfo, TrayStartError>,
) -> Option<String> {
    match launch() {
        Ok(info) => {
            tracing::info!(pid = info.pid, port = info.port, "[tray] daemon start done");
            None
        }
        Err(TrayStartError::Closed) => {
            tracing::info!("[tray] daemon start refused — the app is quitting");
            None
        }
        Err(TrayStartError::Failed(cause)) => {
            tracing::warn!("[tray] daemon start failed: {cause}");
            match client {
                Some(client) => client.attach_in_background(),
                None => tracing::warn!("[tray] no daemon client — not attaching after the start"),
            }
            Some(cause)
        }
    }
}

/// The one start, origin `Tray` (ADR-0442) — blocks up to the start's bound. Never spawn the daemon directly with `std::process::Command` (ADR-0024 C1): the start spawns only through the platform's detached launch (WMI `Win32_Process.Create` on Windows), as a child of WmiPrvSE that does not inherit the app Job (KILL_ON_JOB_CLOSE); a direct spawn would kill the daemon with the app on exit.
fn launch_daemon(
    client: Option<&DaemonClient>,
    token: Option<StartToken>,
) -> Result<DaemonInfo, TrayStartError> {
    let (Some(client), Some(token)) = (client, token) else {
        return Err(TrayStartError::Failed(
            "no daemon client — the daemon is not started".to_owned(),
        ));
    };
    client
        .start_blocking(token, StartOrigin::Tray)
        .map_err(|e| match e {
            DiscoveryError::LaunchClosed => TrayStartError::Closed,
            e => TrayStartError::Failed(e.to_string()),
        })
}

/// Tray 「Stop daemon」 (R10) — the `User` plan; `None` = no client, the stop is skipped with a warn (the caller probes the icon). Its end reaches the icon through the client's op watch ([`spawn_daemon_op_watch`] — ADR-0444), whatever the outcome.
fn stop_daemon(client: Option<&dyn DaemonControl>) -> Option<StopOutcome> {
    let Some(client) = client else {
        tracing::warn!("[tray] no daemon client — the daemon stop is skipped");
        return None;
    };
    let outcome = client.stop(StopPlan::User, StopOrigin::Tray);
    tracing::info!(?outcome, "[tray] daemon stop done");
    Some(outcome)
}

#[cfg(test)]
mod tests {
    use engram_dashboard_protocol::PROTOCOL_VERSION;

    use super::*;
    use crate::daemon_client::test_support::FakeControl;

    #[test]
    fn the_menu_opens_on_a_left_click_except_where_that_click_opens_the_window() {
        for (icon_click, opens) in [
            (IconClick::LeftOpensWindow, false),
            (IconClick::OpensMenu, true),
            (IconClick::MenuOnly, true),
        ] {
            assert_eq!(menu_on_left_click(icon_click), opens, "{icon_click:?}");
        }
    }

    #[test]
    fn only_the_left_release_shows_the_windows_and_only_where_a_click_opens_them() {
        for icon_click in [
            IconClick::LeftOpensWindow,
            IconClick::OpensMenu,
            IconClick::MenuOnly,
        ] {
            for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
                for state in [MouseButtonState::Down, MouseButtonState::Up] {
                    let expected = (icon_click, button, state)
                        == (
                            IconClick::LeftOpensWindow,
                            MouseButton::Left,
                            MouseButtonState::Up,
                        );
                    assert_eq!(
                        click_shows_windows(icon_click, button, state),
                        expected,
                        "{icon_click:?} {button:?} {state:?}"
                    );
                }
            }
        }
    }

    // A sign-in read failure is logged once while it repeats, and again after a success.
    #[test]
    fn a_repeated_sign_in_read_failure_is_noted_once() {
        let mut last = None;
        let failed: Result<bool, String> = Err("unavailable".into());
        assert!(note_failure(&mut last, &failed));
        assert!(!note_failure(&mut last, &failed));
        assert!(note_failure(&mut last, &Err("another".into())));
        assert!(!note_failure(&mut last, &Ok(true)));
        assert!(note_failure(&mut last, &Err("another".into())));
    }

    // ADR-0442: the one start attaches to the daemon it found; only a failed start leaves the attach to the link's background retries.
    //   ADR-0445: a start refused because the app is quitting attaches nothing, like the launch start.
    //   ADR-0444 decision 7: only the failed start hands back a cause for the person — a refused one shows no box.
    #[test]
    fn start_attaches_in_the_background_only_after_a_failed_start() {
        let launched: [(Result<DaemonInfo, TrayStartError>, &[&str], Option<&str>); 3] = [
            (
                Ok(crate::discovery::tests::info(1001, PROTOCOL_VERSION)),
                &["launch"],
                None,
            ),
            (
                Err(TrayStartError::Failed("timed out".into())),
                &["launch", "attach"],
                Some("timed out"),
            ),
            (Err(TrayStartError::Closed), &["launch"], None),
        ];
        for (launch, expected, cause) in launched {
            let client = FakeControl::new(StopOutcome::NoTarget);
            let calls = client.calls.clone();
            let failed = start_daemon(Some(&client), move || {
                calls.lock().unwrap().push("launch".into());
                launch
            });
            assert_eq!(client.calls(), expected);
            assert_eq!(failed.as_deref(), cause);
        }
    }

    #[test]
    fn the_tray_start_without_a_client_starts_nothing() {
        assert!(launch_daemon(None, None).is_err());
    }

    #[test]
    fn start_without_a_client_still_launches() {
        let mut launched = false;
        let failed = start_daemon(None, || {
            launched = true;
            Err(TrayStartError::Failed(
                "daemon exe lookup failed: none".into(),
            ))
        });
        assert!(launched);
        assert_eq!(failed.as_deref(), Some("daemon exe lookup failed: none"));
    }

    #[test]
    fn stop_runs_the_user_plan() {
        for outcome in [
            StopOutcome::Closed,
            StopOutcome::Killed,
            StopOutcome::Timeout,
            StopOutcome::NoTarget,
        ] {
            let client = FakeControl::new(outcome);
            assert_eq!(stop_daemon(Some(&client)), Some(outcome));
            assert_eq!(client.calls(), ["stop:User:Tray"]);
        }
    }

    #[test]
    fn stop_without_a_client_skips() {
        assert_eq!(stop_daemon(None), None);
    }
}

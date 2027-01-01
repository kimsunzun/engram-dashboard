//! The PC's run ([`run`]): what differs from the shared start-up (`crate::shell`) — the Tauri plugins with the single-instance gate, the tray-only launch, window events, the exit policy, the sign-in entry, the UI build, the tray and its observers, and the start of (or the attach to) this machine's daemon.
//! - ADR-0029: the app is the daemon's resident client shell (window/tray/local control commands + daemon discovery); the daemon hosts the agents.
// ADR-0551

use tauri::Manager;

use crate::state::boot::UncleanEnd;

/// The process exit code of a start that could not create the main window (setup ⑧).
const STARTUP_FAILED_EXIT_CODE: i32 = 1;

/// The argv token of a tray-only launch (sign-in autostart registration · `engram-tray.exe`). Matched exactly.
/// engram-tray copies this value (`crates/engram-dashboard-tray-launch/src/main.rs` `HIDDEN_ARG`) — change both.
pub(crate) const HIDDEN_ARG: &str = "--hidden";

/// The name of the plugin whose setup runs the boot stage.
const BOOT_PLUGIN_NAME: &str = "engram-state-boot";

fn is_hidden_launch<S: AsRef<str>>(args: impl IntoIterator<Item = S>) -> bool {
    args.into_iter().any(|a| a.as_ref() == HIDDEN_ARG)
}

/// What setup does about the UI in each launch mode — the rest of setup is the same in both.
#[derive(Debug, PartialEq, Eq)]
enum BootUi {
    /// Build the UI inside setup, on the main thread (`ui_host`).
    Build,
    /// Build no window; mark every model window hidden in usage interest. The first show builds the UI.
    TrayOnly,
}

// ADR-0443 decision 2: a `--hidden` launch builds no WebView window — no main, no restored pop-out, no spare.
fn boot_ui(hidden: bool) -> BootUi {
    if hidden {
        BootUi::TrayOnly
    } else {
        BootUi::Build
    }
}

/// The single-instance callback: a relaunch with `--hidden` does nothing, any other relaunch calls `show`.
// ADR-0443: a `--hidden` relaunch never hides an open UI nor opens a closed one; any other relaunch is a person's launch.
fn on_relaunch(argv: &[String], show: impl FnOnce()) {
    if is_hidden_launch(argv) {
        tracing::info!("relaunch with --hidden ignored");
    } else {
        show();
    }
}

/// `RunEvent::ExitRequested`: `code: None` calls `prevent`, then `windows_gone`; `code: Some(_)` calls only `mark_exiting` and the exit goes on.
// ADR-0443: zero windows never end the app — `None` is raised only when the last window is destroyed (tauri-runtime-wry 2.11.3), and a prevented request is not an exit, so it sets no exiting marker (the spare pool keeps rebuilding). Only `app.exit` (tray Quit · boot main failure) exits.
// ADR-0460 decision 4: that same `None` is the "every window is gone" signal Close windows waits for (`pc::windows::ui_host::UiHost::windows_gone` — a no-op unless unloading).
fn on_exit_request(
    code: Option<i32>,
    prevent: impl FnOnce(),
    windows_gone: impl FnOnce(),
    mark_exiting: impl FnOnce(),
) {
    match code {
        None => {
            prevent();
            windows_gone();
        }
        Some(_) => mark_exiting(),
    }
}

/// What the launch does about the daemon — the same in every launch mode (ADR-0442).
#[derive(Debug, PartialEq, Eq)]
enum LaunchDaemon {
    /// The one start, origin `Launch`.
    Start,
    /// No start — attach to a daemon left running.
    AttachOnly,
}

/// `start_on_launch` = the effective `daemon.startOnLaunch`, read once from the settings loaded before the builder.
fn launch_daemon_plan(start_on_launch: bool) -> LaunchDaemon {
    if start_on_launch {
        LaunchDaemon::Start
    } else {
        LaunchDaemon::AttachOnly
    }
}

/// The first moment an `AppHandle` exists past the single-instance gate: the surface gets it, then the boot stage runs. The setup does not return `Err` — with `Err` the build stops and the app does not come up (N7 · D8).
fn boot_plugin(
    shell: crate::shell::Shell,
    surface: std::sync::Arc<crate::pc::surface::DesktopSurface>,
) -> tauri::plugin::TauriPlugin<tauri::Wry> {
    tauri::plugin::Builder::new(BOOT_PLUGIN_NAME)
        .setup(move |app, _api| {
            surface.attach(app.clone());
            // An unwritable folder shows here as the daemon that cannot start (ADR-0134 decision 4).
            // ADR-0557 decision 5: a PC run that left no mark ended abnormally.
            shell.boot(app, None, Box::new(|| UncleanEnd::Ask));
            Ok(())
        })
        .build()
}

pub(crate) fn run() {
    // ★Before anything else★: every panic after this leaves a reason line and ends the shell. The file log is opened later by the boot plugin (`state/boot_plugin.rs` ⓪), so an earlier panic leaves no line in the file (only the std default hook's stderr; release builds have no console).
    // ADR-0292
    engram_dashboard_base::panic::install_hook();

    // ADR-0443: a tray-only launch (`--hidden` — sign-in autostart · `engram-tray.exe`) keeps only the tray resident, without a window.
    let hidden = is_hidden_launch(std::env::args());

    // ── What both sides start with (`crate::shell`) — the boot-stage plugin · setup · exit work on the same set ──
    // ★Only reads here★ — the reason is at `Shell::load`.
    let paths = crate::pc::discovery::resolve_data_layout();
    let shell = crate::shell::Shell::load(paths.clone());
    // It gets the app handle first thing in the boot plugin's setup.
    // ADR-0551
    let surface = std::sync::Arc::new(crate::pc::surface::DesktopSurface::new());
    let webview_env = std::sync::Arc::new(crate::webview_env::WebviewEnv::new(
        paths.webview_dir(),
        crate::pc::discovery::webview_dir::fs_check,
    ));
    let setup_webview_env = webview_env.clone();
    // On the builder, before any window can exist (ADR-0102).
    let mut builder = shell.manage(tauri::Builder::default(), webview_env, surface.clone());

    // ── The state only a PC has, on the builder for the same reason ──
    builder = builder.manage(crate::pc::windows::placement::DeferredMaximize::default());
    // Windows built hidden that wait for the first-paint notice; must exist before any window is created (otherwise they show right away) and before the prewarm pool, which holds its handle (the app handle is plugged in at the start of setup).
    let first_paint =
        std::sync::Arc::new(crate::pc::windows::first_paint::FirstPaintGate::default());
    let spare_paint_gate = std::sync::Arc::new(
        crate::pc::windows::first_paint::SparePaintGate::new(first_paint.clone()),
    );
    let setup_spare_paint_gate = spare_paint_gate.clone();
    builder = builder.manage(first_paint);
    // The prewarm window state (pool · exit marker), for the same reason (ADR-0102): the webview's first measurement reports and `window_role` see it. (TRD S21-slot-docking §3-9)
    builder = builder.manage(std::sync::Arc::new(crate::pc::spare::SpareState::new(
        crate::pc::spare::SpareSeams::new(spare_paint_gate),
    )));
    // The OS title version last applied per window — must exist before any tab notice arrives (titles arriving while it is absent are passed over unapplied). (TRD S26-window-chrome §4-4)
    builder = builder.manage(crate::pc::chrome::ChromeState::default());
    builder = builder.manage(crate::agent_place::RowAsks::default());
    // ADR-0443 · ADR-0460: whether the UI exists, its build entry and Close windows — managed before any window; setup hands it the build inputs.
    let ui_host = std::sync::Arc::new(crate::pc::windows::ui_host::UiHost::default());
    let setup_ui_host = ui_host.clone();
    let exit_ui_host = ui_host.clone();
    builder = builder.manage(ui_host);

    // The single-instance plugin is registered first (plugin convention), always (ADR-0029).
    // ★"Global single" = the bundle identifier★: the plugin names the Windows mutex `{identifier}-sim` (tauri-plugin-single-instance 2.4.2 `platform_impl/windows.rs:67`), so two builds sharing the identifier kill each other. The dev build splits the identifier through the `src-tauri/tauri.dev.conf.json` overlay and coexists with the release. ★Do not unify the two identifiers★.
    // A second run without `--hidden` is a person running the app again — the same show as a tray click (`on_relaunch`). (TRD S26-window-chrome §6-2)
    builder = builder.plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
        on_relaunch(&argv, || {
            crate::pc::windows::ui_windows::show_main_ui(
                app,
                crate::layout::window_ctl::Activation::TrayClick,
                crate::pc::windows::ui_windows::AskedBy::Person,
            );
        });
    }));
    // ★Right after the single instance★: log init, shell run lock, state file decision and model fill happen after the gate and before any window (canonical = the head of `state::boot_plugin`). (TRD S21-storage §6-5)
    builder = builder.plugin(boot_plugin(shell.clone(), surface));
    builder = builder.plugin(tauri_plugin_opener::init());
    // Native folder picker — the shell's invoke `os_pick_folder` (`pc/commands/local_os.rs`, ADR-0492) calls it through the Rust API; the webview holds no dialog permission.
    // ★Not a plugin only for folder picking★: the command refusal box (`daemon_client/refusal.rs`) uses it through the Rust API, and `dialog()` panics without this registration — do not remove it even if folder picking goes.
    builder = builder.plugin(tauri_plugin_dialog::init());
    // The page reads the clipboard for a terminal's Paste menu; `capabilities/clipboard.json` says which windows may.
    // ADR-0584
    builder = builder.plugin(tauri_plugin_clipboard_manager::init());

    // ADR-0455: kept registered only for `sign_in`'s other-OS path (`platform` answers `Unsupported` there); on Windows it is never called.
    //   Registration ≠ activation: default OFF.
    builder = builder.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        Some(vec![HIDDEN_ARG]),
    ));

    let setup_shell = shell.clone();
    // The marker that the start failed — setup ⑧ sets it and the exit event reads it (`run` below).
    let startup_failed = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let setup_startup_failed = startup_failed.clone();
    builder
        .setup(move |app| {
            // The log was already opened by the boot-stage plugin.

            // The app handle the prewarm pool's first-paint door uses to hand confirm ③'s show to the main thread — before any window is created (⑧, prewarm build). (TRD S21-storage §6-5)
            setup_spare_paint_gate.attach(app.handle().clone());

            // ── Webview folder decision — before any window is created ─────────────────
            // After the single-instance gate, so a write check (probe) is fine. (TRD S21-storage §4)
            setup_webview_env.chosen_dir();

            // ── ADR-0026 step 2: native tray wiring ─────────────────────────────────────
            // ADR-0029: the app always has a tray (no mode gate).
            // ADR-0028: the single owned state of the daemon liveness push; it is managed first so build_tray's initial refresh goes through publish (duplicate blocking, suppression window).
            app.manage(crate::pc::tray::actions::LivenessState::default());
            // ADR-0444: the windows on screen (the tray Start failure's routing) and the 「Start at sign-in」 write lock.
            app.manage(crate::pc::windows::ui_windows::ShownWindows::default());
            app.manage(crate::pc::sign_in::autostart::AutostartLock::default());
            // ADR-0455: reconcile steps 1–2 inline, before the tray and any window — no tray click, render or invoke can race them.
            app.manage(crate::pc::sign_in::start(
                app.handle(),
                &paths.shell_config_dir(),
            ));
            // ADR-0456: the first-hide notice flag, read once before any window can hide.
            app.manage(crate::pc::tray::notices::Notices::load(
                &paths.shell_state_dir(),
            ));

            // ── Everything the windows talk to (`Shell::connect`), the daemon client included ──
            // Before the UI build and the tray, so it all stands before the first window.
            let mut local_link = None;
            let connected = setup_shell.connect(
                app.handle(),
                crate::shell::ConnectParts {
                    link: |rt: &tokio::runtime::Handle, clock| {
                        let (link, local) =
                            crate::pc::daemon::local::LocalLink::parts(rt, clock, paths.root());
                        local_link = Some(local);
                        link
                    },
                    windows: std::sync::Arc::new(crate::pc::windows::popout::TauriWindowHost {
                        app: app.handle().clone(),
                    }),
                    window_control: std::sync::Arc::new(
                        crate::pc::windows::window_ctl::TauriWindowControl::new(
                            app.handle().clone(),
                        ),
                    ),
                    light_windows: std::sync::Arc::new(
                        crate::pc::windows::light_window::TauriLightWindows::new(
                            app.handle().clone(),
                        ),
                    ),
                    held_quit: crate::pc::app_exit::held_quit(app.handle()),
                },
            );
            // The start and stop of this machine's daemon around that client (`LocalDaemon`, ADR-0551), whose boot hold is on before any window exists. The launch start (or attach) runs after the tray below.
            if let (Some(client), Some(local)) = (&connected.client, local_link) {
                let local = crate::pc::daemon::local::LocalDaemon::on_link(client.clone(), local);
                // ADR-0372: the daemon's own dialogs speak the user's language — sent on every connection, again on each change
                //   (`ui_language_changed`).
                client.set_ui_language(crate::ui_language::effective(&setup_shell.settings).code());
                app.manage(std::sync::Arc::new(local));
            }

            // ── Boot stages ⑧ ⑨ ⑩, the restore ports and the spare: the UI build (`ui_host`) ──
            // The first window is created here or by the first show (`"create": false` in the config). (TRD S21-storage §4 · §6-5)
            setup_ui_host.provide(crate::pc::windows::ui_host::UiBuildInputs {
                app: app.handle().clone(),
                webview_env: setup_webview_env.clone(),
                layout: setup_shell.layout.clone(),
                themes: connected.themes,
                router: connected.router,
                client: connected.client.clone(),
                restore: setup_shell.restore_coordinator.clone(),
                webview_runtime_found: tauri::webview_version().is_ok(),
            });
            match boot_ui(hidden) {
                BootUi::Build => {
                    if setup_ui_host.build_ui()
                        == Err(crate::pc::windows::ui_host::BuildUiError::MainWindowFailed)
                    {
                        // ADR-0283
                        // If main cannot be created the app ends: an exit request, not a panic, so the exit event (`RunEvent::Exit`, `run` below) does the writer `Final` and the shell run lock release, and the set marker decides the exit code. Setup ends here since the remaining stages are of no use to an app about to end.
                        setup_startup_failed.store(true, std::sync::atomic::Ordering::SeqCst);
                        app.handle().exit(STARTUP_FAILED_EXIT_CODE);
                        return Ok(());
                    }
                }
                // Before the launch start below, so the first usage subscription the link sends is already off.
                BootUi::TrayOnly => {
                    if let Some(client) = &connected.client {
                        crate::ui_build::mark_model_windows(&setup_shell.layout, client, false);
                    }
                }
            }
            if let Err(e) = crate::pc::tray::build_tray(app) {
                tracing::warn!("failed to create the tray (the app continues): {e}");
            }
            // ADR-0455: reconcile step 3 (other installs' dead entries) once on a worker, after the tray.
            crate::pc::sign_in::spawn_cleanup(app.handle());
            // ADR-0028: daemon liveness cycle (external changes reach the tray and emit too); after build_tray settles the initial icon it pushes only changes.
            crate::pc::tray::spawn_daemon_observer(&app.handle().clone());
            // ADR-0444: every stop flight's end reaches the tray icon, whatever the stop's origin.
            crate::pc::tray::spawn_daemon_op_watch(&app.handle().clone());

            // ADR-0442: the app process starts the daemon at launch in every launch mode when `daemon.startOnLaunch` is on — the token is taken here on the main thread, the start runs on a worker and refreshes the tray icon when it answered; off → it only attaches to a daemon left running. After the command table (the first `LinkUp` registers the shell commands) and after the tray.
            if let Some(daemon) =
                app.try_state::<std::sync::Arc<crate::pc::daemon::local::LocalDaemon>>()
            {
                let daemon = daemon.inner().clone();
                match launch_daemon_plan(setup_shell.settings.starts_daemon_on_launch()) {
                    LaunchDaemon::Start => {
                        let token = daemon.start_token();
                        let app = app.handle().clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            daemon.launch_start_blocking(token);
                            crate::pc::tray::actions::refresh_tray_icon(&app);
                        });
                    }
                    LaunchDaemon::AttachOnly => daemon.attach_at_launch(),
                }
            }
            Ok(())
        })
        // ADR-0026: main X (WM_CLOSE) = hide (stays in the tray); the real exit is only the tray's exit item (`app.exit(0)`). CloseRequested is a Rust-side event, so the JS capability `core:window:allow-close` is not needed.
        .on_window_event(move |window, event| {
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let label = window.label();
                    // ADR-0229: there is one hide path — hiding the window separately here would split which windows each entry hides.
                    if label == crate::layout::MAIN_WINDOW_LABEL {
                        api.prevent_close();
                        crate::pc::windows::ui_windows::hide_main_ui(
                            window.app_handle(),
                            crate::pc::windows::ui_windows::AskedBy::Person,
                        );
                    } else if crate::light_window::is_light_label(label) {
                        // ADR-0591: Alt+F4 waits for the edits its page sent, as × does.
                        api.prevent_close();
                        crate::pc::windows::light_window::request_close(window.app_handle(), label);
                    } else if crate::layout::labels::is_popup_label(label) {
                        // A popout removes the model first on a close request and puts a tombstone on the label, blocking a confirm that would attach to a closing window. ★Premise: a popout's close request is never reverted★ — cancelling happens only in the main and light-window branches above, the frontend has no close-request listener, and the runtime closes the window as soon as this callback returns (tauri-runtime-wry 2.11.3 `on_close_requested` → `on_window_close`). If a listener or close cancel appears, the removed window survives; then change to "closing mark + release if blocked". Check (every `/engram-qa`, repo root): `rg -i "close.?requested" src/` → 0 lines · `rg "prevent[_]close" src-tauri/src/` → 2 lines (the main and light-window branches above). (TRD S21-slot-docking 5.8th edition §1-2)
                        let app = window.app_handle();
                        // If one is missing (extreme init failure), skip — same as the `Destroyed` branch below.
                        if let (Some(state), Some(router), Some(client)) = (
                            app.try_state::<crate::layout::LayoutState>(),
                            app.try_state::<std::sync::Arc<crate::output_router::OutputRouter>>(),
                            app.try_state::<std::sync::Arc<crate::daemon_client::DaemonClient>>(),
                        ) {
                            crate::pc::windows::popout::close_requested_popup_window(
                                label, &state, &router, &client,
                            );
                        }
                    }
                }
                // ★Popup window Destroyed cleanup (lifetime/leak critical)★: runs when a popup is actually destroyed (normal close, program destroy or Close windows). Main is destroyed only by Close windows (its X only hides it, above); it has no model part, so only the lines before the pop-out branch and the three lines after it (light window, preset-draft view and spare cleanup) run for it. A forced process kill takes all state with it, so this path is not taken (accepted). ADR-0046 · ADR-0460.
                tauri::WindowEvent::Destroyed => {
                    let label = window.label().to_string();
                    crate::pc::windows::ui_windows::note_shown(window.app_handle(), &label, false);
                    // Outside the popout/state conditions below, so even if those filter the window out its title ledger entry does not remain (TRD S26-window-chrome §4-4).
                    crate::pc::chrome::forget(window.app_handle(), &label);
                    // Main too: a main destroyed by Close windows before its first paint would leave its hold armed.
                    crate::pc::windows::first_paint::cancel_hold(window.app_handle(), &label);
                    if crate::layout::labels::is_popup_label(&label) {
                        let app = window.app_handle();
                        crate::pc::windows::placement::forget_deferred_maximize(app, &label);
                        crate::pc::commands::tab_drop::forget_window_frame(app, &label);
                        // The cleanup frees the window number inside one lock with the tombstone and subscription cleanup. If one is missing (extreme init failure) the cleanup is skipped and only the number is freed, or it would stay taken until the run ends (TRD S26-window-chrome §4-1).
                        if let (Some(state), Some(router), Some(registry), Some(client)) = (
                            app.try_state::<crate::layout::LayoutState>(),
                            app.try_state::<std::sync::Arc<crate::output_router::OutputRouter>>(),
                            app.try_state::<crate::output_channel::WindowChannelRegistry>(),
                            app.try_state::<std::sync::Arc<crate::daemon_client::DaemonClient>>(),
                        ) {
                            crate::pc::windows::popout::cleanup_popup_window(
                                &label,
                                &state,
                                &router,
                                &registry,
                                &client,
                                || crate::pc::windows::ui_host::is_unloading(app),
                            );
                        } else if let Some(state) = app.try_state::<crate::layout::LayoutState>() {
                            crate::layout::release_window_number(&state, &label, || {
                                crate::pc::windows::ui_host::is_unloading(app)
                            });
                        }
                    }
                    // A gone light window leaves its ledger entry, so the next show opens a new one (`crate::light_window`).
                    crate::pc::windows::light_window::on_window_destroyed(
                        window.app_handle(),
                        &label,
                    );
                    // A gone window's preset draft views go with it (`crate::preset_drafts`) — main's too, after Close windows.
                    crate::commands::preset_drafts::on_window_destroyed(
                        window.app_handle(),
                        &label,
                    );
                    // Prewarm pool: a pool window is removed and rebuilt, and an adopted window waiting to be shown completes that rebuild (same completion as the handed-over show and the safety deadline — once per label). (TRD S21-slot-docking §3-9)
                    crate::pc::commands::spare::on_spare_window_destroyed(
                        window.app_handle(),
                        &label,
                    );
                }
                // Window position record — reads the getters again instead of the event value (minimized/maximized are needed too). Spare-pool windows are outside the model and not written.
                // ADR-0295 (TRD S21-storage §6-3; TRD S21-slot-docking §3-9)
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    if !crate::pc::commands::spare::is_spare_window(
                        window.app_handle(),
                        window.label(),
                    ) {
                        crate::pc::windows::placement::record(window);
                    }
                    // Applies the recorded OS minimum size to a window that returned to normal size from maximized/minimized/full screen (not applied while in one of them; reason = the head of the `crate::pc::chrome` ledger). Prewarm windows report too, so they are not excluded. (TRD S26-window-chrome §7-7)
                    // A settings window on another work area gets its minimum cut again, moved or resized (ADR-0587).
                    if matches!(event, tauri::WindowEvent::Resized(_)) {
                        crate::pc::chrome::on_resized(window);
                    } else {
                        crate::pc::chrome::on_moved(window);
                    }
                }
                // The foreground field of the window facts (title bar dimming): pushed with the event's value. When another of our windows comes to the front, both its `Focused(true)` and the old one's `Focused(false)` arrive and each pushes. Windows outside the model (prewarm) are skipped by the pushing side. (TRD S26-window-chrome §6-5)
                tauri::WindowEvent::Focused(focused) => {
                    crate::pc::commands::tab_drop::push_window_focus(window, *focused);
                    // A light window's page hears the event itself; the shell keeps it for a page that loads later.
                    crate::pc::windows::light_window::on_focus_changed(window, *focused);
                }
                _ => {}
            }
        })
        // The invokes only a PC has, or answers in its own way; the shared ones are in the macro.
        .invoke_handler(crate::shell::invoke_handler![
            crate::pc::commands::discovery::discover_daemon,
            crate::pc::commands::discovery::daemon_start,
            crate::pc::commands::discovery::daemon_status,
            crate::pc::commands::discovery::read_daemon_info,
            crate::pc::commands::main_ui::show_main_ui,
            crate::pc::commands::main_ui::hide_main_ui,
            crate::pc::commands::slot_expand::toggle_slot_expand,
            crate::pc::commands::window_zoom::zoom_window,
            crate::pc::commands::autostart::set_autostart,
            crate::pc::commands::autostart::get_autostart,
            // Measurement reports (webview → shell) — not bus commands (ADR-0227).
            crate::pc::commands::window_measures::report_window_canvas,
            crate::pc::commands::window_measures::report_ui_metrics,
            // First-paint notice (webview → shell) — not a bus command (`first_paint`).
            crate::pc::commands::first_paint::webview_painted,
            // The calling window's role (spare pool) — wiring inside the webview, not a bus command. (TRD S21-slot-docking §3-9)
            crate::pc::commands::spare::window_role,
            // Tab drop · window facts (webview → shell, ADR-0296) — not bus commands (end of a mouse drop, wiring inside the webview — TRD S21-slot-docking §3-6). The LLM command for the same action is T-65 `tab.dock`.
            crate::pc::commands::tab_drop::tab_drop,
            crate::pc::commands::tab_drop::window_frame,
            // Minimum window size report (webview → shell) — a measurement report, not a bus command (ADR-0227). (TRD S26-window-chrome §7-7)
            crate::pc::commands::window_measures::report_window_min_width,
            // Maximize button rectangle report (webview → shell) — places the snap layout overlay there; a measurement report, not a bus command (ADR-0227). ★Behind the shell feature `snap-overlay` (default off)★. (TRD S26-window-chrome §8-4)
            #[cfg(feature = "snap-overlay")]
            crate::pc::commands::snap_overlay::report_max_button_rect,
            // ADR-0492: local OS requests (webview → shell) — screen only, not bus commands.
            crate::pc::commands::local_os::os_pick_folder,
            crate::pc::commands::local_os::os_open_path,
            crate::pc::commands::local_os::os_reveal,
            // The launch-block window: the human show request (the same service as the bus `agentPresets.showBlocked`), its page's read.
            crate::pc::commands::launch_block::show_launch_blocked,
            crate::pc::commands::launch_block::launch_blocked_view,
            // The preset window: the agent tree's "Presets…" (the same function as the bus `agentPresets.open` without an area).
            crate::pc::commands::agent_presets::show_agent_presets,
            // The reference graph: a request to one viewer.
            crate::pc::commands::reference_graph::reference_graph_show,
            // An agent's "Go to location", and a tab window's answer about its tree.
            crate::pc::commands::agent_place::show_agent_place,
            crate::pc::commands::agent_place::agent_row_found,
            // Every light window's page: what it is, and its close (ADR-0591).
            crate::pc::commands::light_window::light_window_view,
            crate::pc::commands::light_window::close_light_window,
            crate::pc::commands::light_window::settle_light_window_close,
            // The quit held for unwritten drafts — its read and its [Cancel] (it goes on by itself once answered; no invoke quits).
            crate::pc::commands::quit_drafts::draft_quit_held,
            crate::pc::commands::quit_drafts::draft_quit_cancel,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        // ADR-0029: no in-proc agents, so nothing to reap at exit (the daemon handles its own agents). Here: the normal exit write of the screen state, releasing the shell run lock, and deciding the exit code if the start failed — the tray's exit item (`app.exit(0)`) also emits this event. (TRD S21-storage §6-6)
        .run(move |handle, event| {
            // While exiting, a vanished spare window is not rebuilt and `UiHost` starts no build: both markers are set on an exit request that goes on (`on_exit_request`) and at `Exit`, never on a prevented one. (TRD S21-slot-docking §3-9)
            if let tauri::RunEvent::ExitRequested { code, api, .. } = &event {
                on_exit_request(
                    *code,
                    || {
                        api.prevent_exit();
                        tracing::warn!("ExitRequested code=None prevented; app keeps running");
                    },
                    || exit_ui_host.windows_gone(),
                    || {
                        crate::pc::commands::spare::on_app_exiting(handle);
                        exit_ui_host.mark_exiting();
                    },
                );
            }
            if let tauri::RunEvent::Exit = event {
                crate::pc::commands::spare::on_app_exiting(handle);
                exit_ui_host.mark_exiting();
                shell.shutdown();
                // An exit request's code does not become the process exit code (tauri-runtime-wry 2.11.3 ends it with `ControlFlow::Exit`, tao 0.35 = code 0), so exit directly here. Plugins' exit handling (releasing the single-instance mutex) ran before this callback; the only thing skipped is Tauri's later `cleanup_before_exit` (tray icon removal, hiding windows), and this path ends setup before creating the tray and has no main, so there is nothing to remove.
                if startup_failed.load(std::sync::atomic::Ordering::SeqCst) {
                    std::process::exit(STARTUP_FAILED_EXIT_CODE);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn argv(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    /// (prevent calls, windows-gone calls, mark_exiting calls) for one exit request.
    fn exit_request_calls(code: Option<i32>) -> (u32, u32, u32) {
        let prevented = Cell::new(0);
        let gone = Cell::new(0);
        let marked = Cell::new(0);
        on_exit_request(
            code,
            || prevented.set(prevented.get() + 1),
            || {
                assert_eq!(prevented.get(), 1, "prevented before the unload step");
                gone.set(gone.get() + 1);
            },
            || marked.set(marked.get() + 1),
        );
        (prevented.get(), gone.get(), marked.get())
    }

    /// No invoke a page (LLM · cdp) can call stops the daemon: Quit and the daemon stop are tray items only. Both halves of the registered list are read — the
    /// shared one in `shell.rs` and the PC's in this file's production part — so a re-added `quit_app` (or a stop invoke) under any of these names turns this red.
    // ADR-0451
    #[test]
    fn no_registered_invoke_quits_the_app_or_stops_the_daemon() {
        let source = include_str!("run.rs");
        let production = &source[..source.find("#[cfg(test)]").expect("the test module")];
        let list_in = |source: &'static str, start: &str, end: &str| {
            let start = source.find(start).expect("the invoke list");
            let list = &source[start..];
            &list[..list.find(end).expect("the list ends")]
        };
        let shared = list_in(
            include_str!("../shell.rs"),
            "tauri::generate_handler![",
            "$($extra)*",
        );
        let of_the_pc = list_in(production, "shell::invoke_handler![", "])");
        for (list, one_of_it) in [
            (shared, "crate::commands::forward_daemon_command,"),
            (of_the_pc, "crate::pc::commands::main_ui::show_main_ui,"),
        ] {
            assert!(list.contains(one_of_it), "{list}");
            for name in ["quit_app", "daemon_shutdown", "daemon_stop", "stop_daemon"] {
                assert!(!list.contains(name), "{name} is registered: {list}");
            }
        }
    }

    /// A destroyed light window leaves its ledger entry — the `Destroyed` arm hands every label to the light windows' cleanup
    /// (which ignores other labels), outside the pop-out condition. Read from this file's production part.
    #[test]
    fn the_destroyed_arm_hands_every_label_to_the_light_window_cleanup() {
        // A Windows checkout can have CRLF line ends, and the search below spans a line break.
        let source = include_str!("run.rs").replace("\r\n", "\n");
        let production = &source[..source.find("#[cfg(test)]").expect("the test module")];
        let start = production
            .find("tauri::WindowEvent::Destroyed =>")
            .expect("the Destroyed arm");
        let arm = &production[start
            ..start
                + production[start..]
                    .find("tauri::WindowEvent::Moved")
                    .expect("the next arm")];
        let cleanup = arm
            .find("crate::pc::windows::light_window::on_window_destroyed(")
            .expect("the light window cleanup is called");
        let popup_gate = arm
            .find("if crate::layout::labels::is_popup_label(")
            .expect("the pop-out gate");
        let popup_end = popup_gate
            + arm[popup_gate..]
                .find("\n                    }\n")
                .expect("the gate's end");
        assert!(
            cleanup > popup_end,
            "the cleanup must not sit inside the pop-out condition: {arm}"
        );
    }

    fn relaunch_shows(args: &[&str]) -> bool {
        let shown = Cell::new(false);
        on_relaunch(&argv(args), || shown.set(true));
        shown.get()
    }

    #[test]
    fn exit_request_without_a_code_is_prevented_and_sets_no_exiting_marker() {
        assert_eq!(exit_request_calls(None), (1, 1, 0));
    }

    #[test]
    fn exit_request_with_a_code_proceeds_and_sets_the_exiting_marker() {
        for code in [0, STARTUP_FAILED_EXIT_CODE] {
            assert_eq!(exit_request_calls(Some(code)), (0, 0, 1), "code {code}");
        }
    }

    #[test]
    fn relaunch_with_hidden_does_not_show() {
        assert!(!relaunch_shows(&[
            "C:\\Engram\\engram-dashboard.exe",
            "--hidden"
        ]));
        assert!(!relaunch_shows(&[
            "engram-dashboard.exe",
            "--other",
            "--hidden"
        ]));
    }

    #[test]
    fn relaunch_without_hidden_shows() {
        assert!(relaunch_shows(&["C:\\Engram\\engram-dashboard.exe"]));
        assert!(relaunch_shows(&["engram-dashboard.exe", "--other"]));
        assert!(relaunch_shows(&[]));
    }

    #[test]
    fn the_launch_starts_the_daemon_only_when_the_setting_is_on() {
        assert_eq!(launch_daemon_plan(true), LaunchDaemon::Start);
        assert_eq!(launch_daemon_plan(false), LaunchDaemon::AttachOnly);
    }

    // ADR-0584 decision 7
    #[test]
    fn only_the_apps_own_page_in_a_window_with_slots_reads_the_clipboard_and_no_page_does_more() {
        use tauri::ipc::Origin;

        let mut context: tauri::Context<tauri::Wry> = tauri::generate_context!();
        let authority = context.runtime_authority_mut();
        let allowed = |command: &str, window: &str, origin: &Origin| {
            let command = format!("plugin:clipboard-manager|{command}");
            authority
                .resolve_access(&command, window, window, origin)
                .is_some()
        };
        let foreign = Origin::Remote {
            url: "https://example.com/".parse().expect("a url"),
        };
        for window in ["main", "slot-popup-1"] {
            assert!(allowed("read_text", window, &Origin::Local), "{window}");
            assert!(!allowed("read_text", window, &foreign), "{window}");
            for command in [
                "write_text",
                "read_image",
                "write_image",
                "write_html",
                "clear",
            ] {
                assert!(
                    !allowed(command, window, &Origin::Local),
                    "{window} {command}"
                );
            }
        }
        assert!(!allowed("read_text", "light-1", &Origin::Local));
        // A capability without `platforms` holds on a phone too, whose build this test does not see.
        let file: serde_json::Value =
            serde_json::from_str(include_str!("../../capabilities/clipboard.json")).expect("json");
        assert_eq!(file.get("platforms"), None);
    }

    #[test]
    fn the_page_knows_the_words_for_a_clipboard_without_text() {
        let words = arboard::Error::ContentNotAvailable.to_string();
        assert!(
            include_str!("../../../src/lib/readClipboardText.ts").contains(&format!("'{words}'")),
            "{words}"
        );
    }

    // The setup arms behind the mapping (TrayOnly builds nothing, Build builds inline) are checked by GUI scenes G1 and G9.
    #[test]
    fn boot_ui_maps_a_hidden_launch_to_tray_only_and_any_other_launch_to_build() {
        assert_eq!(boot_ui(true), BootUi::TrayOnly);
        assert_eq!(boot_ui(false), BootUi::Build);
    }

    #[test]
    fn only_the_exact_hidden_token_counts_as_hidden() {
        for token in ["--hidden=1", "--HIDDEN", "-hidden", "hidden", " --hidden"] {
            assert!(
                relaunch_shows(&["engram-dashboard.exe", token]),
                "{token:?}"
            );
            assert!(!is_hidden_launch([token]), "{token:?}");
        }
        assert!(is_hidden_launch(["engram-dashboard.exe", "--hidden"]));
    }
}

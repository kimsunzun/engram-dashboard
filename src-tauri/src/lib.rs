pub mod commands;
pub mod daemon_client;
pub mod data_layout;
mod file_hooks;
// The user's keybindings file — stored, checked against the disk and broadcast; rows are the frontend's (ADR-0528).
pub mod keybindings;
// The launch-block window — the reasons of the last refused screen launch per agent, the show decision and the window ledger.
pub mod launch_block;
pub mod layout;
pub mod output_channel;
pub mod output_router;
// The parts only a PC has; shared code never names a path into it (ADR-0551).
#[cfg(desktop)]
pub mod pc;
pub mod settings;
// What shared code tells the parts only a PC has — window titles and the tray (ADR-0551).
mod shell_surface;
pub mod state;
// The shell's part of tab drop — the one drop command after a drag ends (ADR-0296).
pub mod tab_drop;
pub mod theme;
// The parts of a UI build that do not make a window — usage marks, titles, subscription resync, restore ports.
mod ui_build;
// The shell-made UI text in both UI languages, and applying a `ui.language` change to it (ADR-0373).
mod ui_language;
pub mod ui_text;
// ADR-0155: the shell-side leg of commands owned by the webview (registration proxy + the last hop of the two-stage delivery).
pub mod view_commands;
mod webview_env;
// What a webview is told about its own window — the window facts (ADR-0296) and its role.
pub mod window_facts;

// ADR-0029: the app is the daemon's resident client shell (window/tray/local control commands + daemon discovery); the daemon hosts the agents.
use tauri::Manager;

/// The process exit code of a start that could not create the main window (setup ⑧).
const STARTUP_FAILED_EXIT_CODE: i32 = 1;

/// The argv token of a tray-only launch (sign-in autostart registration · `engram-tray.exe`). Matched exactly.
/// engram-tray copies this value (`crates/engram-dashboard-tray-launch/src/main.rs` `HIDDEN_ARG`) — change both.
const HIDDEN_ARG: &str = "--hidden";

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

// Daemon agent list and `agent.list` answers → the tab auto-name ledger; the connection task calls it after the frontend notice. The layout must be the same instance as human clicks and the bus (ADR-0035: one layout authority). (TRD S26-window-chrome §4-3)
struct LayoutAgentNames {
    layout: crate::layout::LayoutState,
    app: tauri::AppHandle,
}

impl crate::daemon_client::AgentNamesSink for LayoutAgentNames {
    fn agents(&self, agents: &[engram_dashboard_protocol::AgentInfo]) {
        // A running agent's last screen launch no longer blocks — whoever started it (`crate::launch_block`).
        if let Some(reasons) = self
            .app
            .try_state::<std::sync::Arc<crate::launch_block::LaunchBlockedReasons>>()
        {
            reasons.forget_started(
                crate::launch_block::running_agents(agents)
                    .iter()
                    .map(String::as_str),
            );
        }
        let names: Vec<(String, String)> = agents
            .iter()
            .map(|agent| (agent.id.to_string(), agent.name.clone()))
            .collect();
        if let Err(e) = crate::layout::apply::agent_names_updated(
            &self.layout,
            &crate::commands::layout::TauriEvents { app: &self.app },
            &names,
        ) {
            tracing::warn!(
                "could not update the agent name ledger (tab names follow from the next list): {e}"
            );
        }
    }

    fn ask_roster(&self, new_link: bool) -> Option<u64> {
        match crate::layout::apply::ask_agent_roster(&self.layout, new_link) {
            Ok(ask) => Some(ask),
            Err(e) => {
                tracing::warn!("agent.list ask not numbered — not sent (ask_roster): {e}");
                None
            }
        }
    }

    fn roster(&self, ask: u64, names: &[(String, String)]) {
        if let Err(e) = crate::layout::apply::agent_roster_answered(
            &self.layout,
            &crate::commands::layout::TauriEvents { app: &self.app },
            ask,
            names,
        ) {
            tracing::warn!("agent.list answer not applied to the agent name ledger (roster): {e}");
        }
    }
}

// ── run() ────────────────────────────────────────────────────────────────────

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // ★Before anything else★: every panic after this leaves a reason line and ends the shell. The file log is opened later by the boot plugin (`state/boot_plugin.rs` ⓪), so an earlier panic leaves no line in the file (only the std default hook's stderr; release builds have no console).
    // ADR-0292
    engram_dashboard_base::panic::install_hook();

    // ADR-0443: a tray-only launch (`--hidden` — sign-in autostart · `engram-tray.exe`) keeps only the tray resident, without a window.
    let hidden = is_hidden_launch(std::env::args());

    // ── Screen state (TRD S21-storage §6) — the boot-stage plugin · user setup · exit see the same instance ──
    let layout = crate::layout::LayoutState::new();
    let labels = std::sync::Arc::new(crate::layout::labels::PopupCounter::default());
    let state_session = std::sync::Arc::new(crate::state::boot_plugin::StateSession::default());
    let restore = std::sync::Arc::new(crate::state::restore::RestoreService::new());
    // The single path that answers the crash copy (TRD S21-storage §6-7) — humans (the Tauri wrapper) and LLMs (the bus) see the same instance.
    let restore_coordinator = std::sync::Arc::new(crate::state::restore::RestoreCoordinator::new(
        restore.clone(),
        layout.clone(),
        state_session.clone(),
        labels.clone(),
    ));

    // ── Shell settings load — before the boot stage plugin, which reads the UI language (ADR-0373) ──
    // ★Only reads here★: loading creates or changes no files or folders; writes open after setup's `enable_writes`. The single-instance gate decides inside build, so changing the disk here would let a second instance that is about to exit change it too.
    let settings = std::sync::Arc::new(crate::settings::SettingsService::load_from_dir(
        &crate::pc::discovery::resolve_data_layout().shell_config_dir(),
    ));
    // Read-only too, for the same reason; writes open after setup's `enable_writes`.
    let keybindings = std::sync::Arc::new(crate::keybindings::KeybindingsService::load_from_dir(
        &crate::pc::discovery::resolve_data_layout().shell_config_dir(),
    ));

    let mut builder = tauri::Builder::default();
    // Managed before any plugin; it gets the app handle first thing in the boot plugin's setup.
    // ADR-0551
    let surface = std::sync::Arc::new(crate::pc::surface::DesktopSurface::new());
    let boot_surface = surface.clone();
    builder = builder.manage(surface as std::sync::Arc<dyn crate::shell_surface::ShellSurface>);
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
    // ★Right after the single instance★: log init, shell run lock, state file decision and model fill happen after the gate and before any window (canonical = that module's head). (TRD S21-storage §6-5)
    builder = builder.plugin(crate::state::boot_plugin::init(
        crate::state::boot_plugin::Boot {
            layout: layout.clone(),
            labels: labels.clone(),
            session: state_session.clone(),
            restore: restore.clone(),
            settings: settings.clone(),
        },
        crate::pc::discovery::resolve_data_layout(),
        move |app| boot_surface.attach(app.clone()),
    ));
    builder = builder.plugin(tauri_plugin_opener::init());
    // Native folder picker — the shell's invoke `os_pick_folder` (`pc/commands/local_os.rs`, ADR-0492) calls it through the Rust API; the webview holds no dialog permission.
    // ★Not a plugin only for folder picking★: the command refusal box (`daemon_client/refusal.rs`) uses it through the Rust API, and `dialog()` panics without this registration — do not remove it even if folder picking goes.
    builder = builder.plugin(tauri_plugin_dialog::init());

    // ADR-0455: kept registered only for `sign_in`'s other-OS path (`platform` answers `Unsupported` there); on Windows it is never called.
    //   Registration ≠ activation: default OFF.
    builder = builder.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        Some(vec![HIDDEN_ARG]),
    ));

    // ADR-0102: ★LayoutState must be managed pre-build (in the builder), not in setup()★. A webview loads JS as soon as its window exists and invokes `list_tabs`; with the state unregistered the command fails and main has no recovery path (`window:tabs-updated` fires only on tab changes), so it sticks on the loading placeholder forever (this happened when registration was in setup() and Tauri created the settings window before setup()). Registered in the builder, the state exists before any window regardless of order inside setup(). `LayoutState::new()` needs no app handle or runtime, so this is possible.
    //   ★Do not move it to setup★. DaemonClient needs the tokio runtime, so it stays in setup (registered before ⑧, which creates windows).
    //   The model inside is swapped for the one the boot-stage plugin decided before the windows (⑥). (TRD S21-storage §6-5 ⑥)
    let setup_layout = layout.clone();
    builder = builder.manage(layout);
    builder = builder.manage(labels.clone());
    builder = builder.manage(crate::pc::windows::placement::DeferredMaximize::default());
    // The restore status, for the same reason (ADR-0102): a window's first `restore_status` pull sees the value boot stage ⑥ decided.
    builder = builder.manage(restore);
    // The coordinator, for the same reason (ADR-0102). The window port, notices and subscription source need an `AppHandle`, so they are plugged in by the UI build after the restored pop-outs (`ui_host`); an accept before that is `INTERNAL` (copy kept, can answer again) and a refusal stands without the port (`RestoreCoordinator` docs).
    let setup_restore = restore_coordinator.clone();
    builder = builder.manage(restore_coordinator);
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
    // The tab drop ledger and the window facts last emitted per window (ADR-0296), for the same reason (ADR-0102): the webview's `window_frame` pull on mount and the first position record see them. (TRD S21-slot-docking §3-4 · §3-8)
    builder = builder.manage(std::sync::Arc::new(crate::tab_drop::DropBook::default()));
    builder = builder.manage(std::sync::Arc::new(
        crate::window_facts::FrameBook::default(),
    ));
    // The OS title version last applied per window — must exist before any tab notice arrives (titles arriving while it is absent are passed over unapplied). (TRD S26-window-chrome §4-4)
    builder = builder.manage(crate::pc::chrome::ChromeState::default());

    // ── Shell settings + effective theme (TRD S21-storage §5-3 · §5-6) ─────────────────────────────
    // ★Managed in the builder for the same reason as LayoutState (ADR-0102)★: without the state at the webview's first `get_ui_settings` / `settings_get`, that window freezes on the defaults.
    // ★One per shell★: the lock that keeps the push order is inside it (human and LLM paths share the instance). The window theme is read from the screen state model above. (TRD S21-storage §5-6)
    let themes = std::sync::Arc::new(crate::theme::EffectiveThemes::new(
        settings.clone(),
        setup_layout.clone(),
    ));
    builder = builder.manage(settings.clone()).manage(themes.clone());
    // The keybindings, for the same reason (ADR-0102): every window pulls `keybindings_get` as it loads.
    builder = builder.manage(keybindings.clone());
    // One `ui.language` hook — the human path's and the LLM path's settings writes queue on the same instance (ADR-0373).
    builder = builder.manage(std::sync::Arc::new(
        crate::ui_language::LanguageHook::default(),
    ));

    // ── Webview environment (TRD S21-storage §4) — all code that creates windows gets folders · arguments from this instance ──
    // ★Managed in the builder (same reason as LayoutState above — ADR-0102)★ — it must exist before the invoke that creates a popout.
    let webview_env = std::sync::Arc::new(crate::webview_env::WebviewEnv::new(
        crate::pc::discovery::resolve_data_layout().webview_dir(),
        crate::pc::discovery::webview_dir::fs_check,
    ));
    let setup_webview_env = webview_env.clone();
    builder = builder.manage(webview_env);

    // The block reasons of each agent's last refused screen launch — managed in the builder: the webview's activation carrier
    //   (`forward_daemon_command`) writes it from a window's first command on.
    let launch_reasons = std::sync::Arc::new(crate::launch_block::LaunchBlockedReasons::default());
    builder = builder.manage(launch_reasons.clone());

    // ADR-0443 · ADR-0460: whether the UI exists, its build entry and Close windows — managed before any window; setup hands it the build inputs.
    let ui_host = std::sync::Arc::new(crate::pc::windows::ui_host::UiHost::default());
    let setup_ui_host = ui_host.clone();
    let exit_ui_host = ui_host.clone();
    builder = builder.manage(ui_host);

    let exit_session = state_session.clone();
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

            // ── Boot stage ⑦: start the writer (not started under a guard — §6-5 ③) ─────────────────────
            state_session.start_saver();

            // Past the single-instance gate, so changing the disk is fine. The logger is up, so the logs loading collected (unwritable `settings.json`, folded values) go out here.
            settings.enable_writes();
            keybindings.enable_writes();

            // The window theme handle — the command table, boot push and restore coordinator hold the same one. (TRD S21-storage §5-6)
            let theme_control =
                crate::commands::settings::theme_control(app.handle().clone(), themes.clone());

            // ── ADR-0026 step 2: native tray wiring ─────────────────────────────────────
            // ADR-0029: the app always has a tray (no mode gate).
            // ADR-0028: the single owned state of the daemon liveness push; it is managed first so build_tray's initial refresh goes through publish (duplicate blocking, suppression window).
            app.manage(pc::tray::actions::LivenessState::default());
            // ADR-0444: the windows on screen (the tray Start failure's routing) and the 「Start at sign-in」 write lock.
            app.manage(crate::pc::windows::ui_windows::ShownWindows::default());
            app.manage(crate::pc::sign_in::autostart::AutostartLock::default());
            // ADR-0455: reconcile steps 1–2 inline, before the tray and any window — no tray click, render or invoke can race them.
            app.manage(crate::pc::sign_in::start(
                app.handle(),
                &crate::pc::discovery::resolve_data_layout().shell_config_dir(),
            ));
            // ADR-0456: the first-hide notice flag, read once before any window can hide.
            app.manage(pc::tray::notices::Notices::load(
                &crate::pc::discovery::resolve_data_layout().shell_state_dir(),
            ));

            // ── Output plane (ADR-0046 — stateless pass-through): OutputRouter + window Channel registry ──
            // ★Two shared Arcs★: router and registry, the same instance on both sides.
            // ★No mirror buffer★: remount or a new window re-replays the daemon ring in full (view-driven, ADR-0046).
            let router = std::sync::Arc::new(crate::output_router::OutputRouter::new());
            let registry: crate::output_channel::WindowChannelRegistry = Default::default();
            app.manage(router.clone());
            app.manage(registry.clone());

            // ── The leg of webview-owned commands (ADR-0155) ──
            // ★Created before DaemonClient★: it is passed along when the table is plugged in (the registration packet carries both layers at once), and the invoke handler receiving the boot report must see the same object. (TRD §6)
            let view_commands = std::sync::Arc::new(crate::view_commands::ViewCommandBridge::new(
                std::sync::Arc::new(crate::view_commands::TauriViewDispatch(app.handle().clone())),
            ));
            app.manage(view_commands.clone());

            // ── The two window ports — invokes take them as state, the command table as arguments ──
            // Managed before the first window and with or without a daemon client: the drawn caption buttons work without a daemon.
            // ADR-0551
            let windows: std::sync::Arc<dyn crate::layout::WindowHost> =
                std::sync::Arc::new(crate::pc::windows::popout::OwnedWindowHost {
                    app: app.handle().clone(),
                });
            let window_control: std::sync::Arc<dyn crate::layout::window_ctl::WindowControl> =
                std::sync::Arc::new(crate::pc::windows::window_ctl::TauriWindowControl::new(
                    app.handle().clone(),
                ));
            app.manage(windows.clone());
            app.manage(window_control.clone());

            // ── DaemonClient (single authority of the daemon WS connection) registration ──────────
            // A client owning a dedicated multithreaded runtime (setup is outside a tokio context — `daemon_client::client_runtime`), and around it the start and stop of this machine's daemon (`LocalDaemon`, ADR-0551), whose boot hold is on before any window exists.
            // Only the cmd plane is wired here; the launch start (or attach) runs after the tray below — windows only attach (ADR-0442).
            match crate::daemon_client::client_runtime() {
                Ok(rt) => {
                    let local = crate::pc::daemon::local::LocalDaemon::new_real(
                        rt,
                        router.clone(),
                        registry.clone(),
                        app.handle().clone(),
                        std::sync::Arc::new(LayoutAgentNames {
                            layout: setup_layout.clone(),
                            app: app.handle().clone(),
                        }),
                    );
                    let client = local.client().clone();
                    // The launch-block windows — one instance for the bus table, the webview invokes and the `Destroyed` arm; its reasons
                    //   store is the one `forward_daemon_command` writes.
                    let launch_blocks = std::sync::Arc::new(crate::launch_block::LaunchBlocks::new(
                        launch_reasons.clone(),
                        std::sync::Arc::new(crate::commands::launch_block::DaemonBlockedSource {
                            client: client.clone(),
                        }),
                        std::sync::Arc::new(crate::pc::windows::block_window::TauriBlockWindows {
                            app: app.handle().clone(),
                        }),
                    ));
                    app.manage(launch_blocks.clone());
                    // ADR-0525: the preset edit drafts — one store for every window's invokes, the app's quit and the `Destroyed` arm;
                    //   it saves over this client and keeps its files in the shell state folder.
                    let drafts = std::sync::Arc::new(crate::layout::preset_drafts::PresetDrafts::new(
                        std::sync::Arc::new(crate::commands::preset_drafts::DaemonDrafts {
                            client: client.clone(),
                        }),
                        std::sync::Arc::new(crate::commands::preset_drafts::TauriDraftEvents {
                            app: app.handle().clone(),
                            held_quit: crate::pc::app_exit::held_quit(app.handle()),
                        }),
                        std::sync::Arc::new(crate::layout::preset_drafts::DirDisk::new(
                            crate::pc::discovery::resolve_data_layout()
                                .shell_state_dir()
                                .join("drafts"),
                        )),
                        std::sync::Arc::new(std::time::Instant::now),
                    ));
                    app.manage(drafts.clone());
                    tauri::async_runtime::spawn(drafts.clone().run_checkpoints());
                    tauri::async_runtime::spawn(
                        crate::commands::preset_drafts::follow_daemon_identity(
                            drafts,
                            client.clone(),
                        ),
                    );
                    // ── Plug the command table into that client (ADR-0155 decisions 4·5) ──
                    // ★The order is the contract★: the table's spawn port holds this client, so the client must be up first; and the connection is not up yet, so the table is plugged in before the first envelope. If missed, commands the daemon delivered come back with a "no table" error.
                    // ★Passes the **same** state · router · issuer as human clicks★, or a window an LLM created would not be in the list a person sees (ADR-0035).
                    match app.try_state::<crate::layout::LayoutState>() {
                        Some(state) => client.install_command_table(
                            crate::layout::commands::make_table(
                                crate::commands::layout::command_ports(
                                    app.handle().clone(),
                                    state.inner().clone(),
                                    router.clone(),
                                    labels.clone(),
                                    client.clone(),
                                    settings.clone(),
                                    theme_control.clone(),
                                    setup_restore.clone(),
                                    launch_blocks,
                                    windows,
                                    window_control,
                                ),
                            ),
                            crate::layout::commands::CATALOG_VERSION,
                            view_commands.clone(),
                        ),
                        // Not reached while LayoutState is managed in the builder (ADR-0102); if it is, that registration is gone, so do not pass over it silently.
                        None => tracing::error!(
                            "LayoutState not registered — could not plug in the layout command table (commands the daemon delivers will fail)"
                        ),
                    }
                    // ADR-0372: the daemon's own dialogs speak the user's language — sent on every connection, again on each change
                    //   (`ui_language_changed`).
                    client.set_ui_language(crate::ui_text::Lang::from_settings(&settings).code());
                    app.manage(client);
                    app.manage(std::sync::Arc::new(local));
                }
                Err(e) => {
                    tracing::warn!("failed to create the DaemonClient runtime (no daemon commands, app continues): {e}")
                }
            }

            // ── Boot stages ⑧ ⑨ ⑩, the restore ports and the spare: the UI build (`ui_host`) ──
            // The first window is created here or by the first show (`"create": false` in the config). (TRD S21-storage §4 · §6-5)
            setup_ui_host.provide(crate::pc::windows::ui_host::UiBuildInputs {
                app: app.handle().clone(),
                webview_env: setup_webview_env.clone(),
                layout: setup_layout.clone(),
                themes: theme_control,
                router: router.clone(),
                client: app
                    .try_state::<std::sync::Arc<crate::daemon_client::DaemonClient>>()
                    .map(|client| client.inner().clone()),
                restore: setup_restore.clone(),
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
                    if let Some(client) =
                        app.try_state::<std::sync::Arc<crate::daemon_client::DaemonClient>>()
                    {
                        crate::ui_build::mark_model_windows(&setup_layout, &client, false);
                    }
                }
            }
            if let Err(e) = pc::tray::build_tray(app) {
                tracing::warn!("failed to create the tray (the app continues): {e}");
            }
            // ADR-0455: reconcile step 3 (other installs' dead entries) once on a worker, after the tray.
            crate::pc::sign_in::spawn_cleanup(app.handle());
            // ADR-0028: daemon liveness cycle (external changes reach the tray and emit too); after build_tray settles the initial icon it pushes only changes.
            pc::tray::spawn_daemon_observer(&app.handle().clone());
            // ADR-0444: every stop flight's end reaches the tray icon, whatever the stop's origin.
            pc::tray::spawn_daemon_op_watch(&app.handle().clone());

            // ADR-0442: the app process starts the daemon at launch in every launch mode when `daemon.startOnLaunch` is on — the token is taken here on the main thread, the start runs on a worker and refreshes the tray icon when it answered; off → it only attaches to a daemon left running. After the command table (the first `LinkUp` registers the shell commands) and after the tray.
            if let Some(daemon) =
                app.try_state::<std::sync::Arc<crate::pc::daemon::local::LocalDaemon>>()
            {
                let daemon = daemon.inner().clone();
                match launch_daemon_plan(settings.starts_daemon_on_launch()) {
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
                    } else if crate::layout::labels::is_popup_label(label) {
                        // A popout removes the model first on a close request and puts a tombstone on the label, blocking a confirm that would attach to a closing window. ★Premise: a popout's close request is never reverted★ — cancelling happens only in the main branch above, the frontend has no close-request listener, and the runtime closes the window as soon as this callback returns (tauri-runtime-wry 2.11.3 `on_close_requested` → `on_window_close`). If a listener or close cancel appears, the removed window survives; then change to "closing mark + release if blocked". Check (every `/engram-qa`, repo root): `rg -i "close.?requested" src/` → 0 lines · `rg "prevent[_]close" src-tauri/src/` → 1 line (the main branch above). (TRD S21-slot-docking 5.8th edition §1-2)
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
                // ★Popup window Destroyed cleanup (lifetime/leak critical)★: runs when a popup is actually destroyed (normal close, program destroy or Close windows). Main is destroyed only by Close windows (its X only hides it, above); it has no model part, so only the lines before the pop-out branch and the three lines after it (launch-block, preset-draft view and spare cleanup) run for it. A forced process kill takes all state with it, so this path is not taken (accepted). ADR-0046 · ADR-0460.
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
                    // A gone block window leaves its agent's ledger entry, so the next show opens a new one (`crate::launch_block`).
                    crate::pc::windows::block_window::on_window_destroyed(window.app_handle(), &label);
                    // A gone window's preset draft views go with it (`crate::layout::preset_drafts`) — main's too, after Close windows.
                    crate::commands::preset_drafts::on_window_destroyed(window.app_handle(), &label);
                    // Prewarm pool: a pool window is removed and rebuilt, and an adopted window waiting to be shown completes that rebuild (same completion as the handed-over show and the safety deadline — once per label). (TRD S21-slot-docking §3-9)
                    crate::pc::commands::spare::on_spare_window_destroyed(window.app_handle(), &label);
                }
                // Window position record — reads the getters again instead of the event value (minimized/maximized are needed too). Spare-pool windows are outside the model and not written.
                // ADR-0295 (TRD S21-storage §6-3; TRD S21-slot-docking §3-9)
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
                    if !crate::pc::commands::spare::is_spare_window(window.app_handle(), window.label()) {
                        crate::pc::windows::placement::record(window);
                    }
                    // Applies the recorded OS minimum size to a window that returned to normal size from maximized/minimized (not applied while maximized/minimized; reason = the head of the `crate::pc::chrome` ledger). Prewarm windows report too, so they are not excluded. (TRD S26-window-chrome §7-7)
                    if matches!(event, tauri::WindowEvent::Resized(_)) {
                        crate::pc::chrome::on_resized(window);
                    }
                }
                // The foreground field of the window facts (title bar dimming): pushed with the event's value. When another of our windows comes to the front, both its `Focused(true)` and the old one's `Focused(false)` arrive and each pushes. Windows outside the model (prewarm) are skipped by the pushing side. (TRD S26-window-chrome §6-5)
                tauri::WindowEvent::Focused(focused) => {
                    crate::pc::commands::tab_drop::push_window_focus(window, *focused);
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            pc::commands::discovery::discover_daemon,
            pc::commands::discovery::daemon_start,
            pc::commands::discovery::daemon_status,
            pc::commands::discovery::read_daemon_info,
            commands::daemon_connect,
            commands::daemon_ensure,
            commands::daemon_close,
            commands::daemon_connection_state,
            commands::forward_daemon_command,
            commands::get_usage_snapshot,
            commands::peer_state_cached,
            commands::peer_agents_cached,
            pc::commands::main_ui::show_main_ui,
            pc::commands::main_ui::hide_main_ui,
            pc::commands::autostart::set_autostart,
            pc::commands::autostart::get_autostart,
            commands::create_tab,
            commands::create_window,
            commands::switch_tab,
            // Restoring the original selection of a tab drag (webview → shell) — not a bus command. (TRD S21-slot-docking §4-6)
            commands::switch_tab_if,
            commands::close_tab,
            commands::split_slot,
            commands::set_split_ratio,
            commands::close_slot,
            commands::focus_slot,
            commands::rename_tab,
            commands::assign_agent,
            commands::set_slot_content,
            commands::set_usage_slot,
            // The ⚙ button — the same apply function as the bus `settings.open` (ADR-0462).
            commands::open_settings,
            commands::spawn_into,
            commands::get_view,
            commands::list_tabs,
            commands::list_windows,
            commands::resolve_spatial,
            // Measurement reports (webview → shell) — not bus commands (ADR-0227).
            pc::commands::window_measures::report_window_canvas,
            pc::commands::window_measures::report_ui_metrics,
            // First-paint notice (webview → shell) — not a bus command (`first_paint`).
            pc::commands::first_paint::webview_painted,
            // The calling window's role (spare pool) — wiring inside the webview, not a bus command. (TRD S21-slot-docking §3-9)
            pc::commands::spare::window_role,
            // Tab drop · window facts (webview → shell, ADR-0296) — not bus commands (end of a mouse drop, wiring inside the webview — TRD S21-slot-docking §3-6). The LLM command for the same action is T-65 `tab.dock`.
            pc::commands::tab_drop::tab_drop,
            pc::commands::tab_drop::window_frame,
            // Window state (human path — web buttons · registry) — the same service as the bus `window.*`. ★No separate window-close-only invoke★: main's close is hiding all windows (§5-4), so two close paths would split that decision. (TRD S26-window-chrome §6-4)
            commands::window_ctl::window_control,
            // Minimum window size report (webview → shell) — a measurement report, not a bus command (ADR-0227). (TRD S26-window-chrome §7-7)
            pc::commands::window_measures::report_window_min_width,
            // Maximize button rectangle report (webview → shell) — places the snap layout overlay there; a measurement report, not a bus command (ADR-0227). ★Behind the shell feature `snap-overlay` (default off)★. (TRD S26-window-chrome §8-4)
            #[cfg(feature = "snap-overlay")]
            pc::commands::snap_overlay::report_max_button_rect,
            // Boot query — the pushing side (`window.setTheme` · writing `theme.default` · boot · restore accept) is separate
            //   (`commands/settings.rs` 「why there are two places that read the per-window theme」).
            commands::get_ui_settings,
            // Shell settings — the same service as the bus `settings.*` (ADR-0081 decision 3).
            commands::settings_get,
            commands::settings_set,
            commands::settings_reset,
            commands::settings_hide_confirm,
            commands::settings_schema,
            // ADR-0528: the keybindings file — the frontend's keymap client reads and writes through these two.
            commands::keybindings_get,
            commands::keybindings_write,
            // Crash copy — the same coordinator as the bus `restore.*`. (TRD S21-storage §6-7)
            commands::restore_status,
            commands::restore_answer,
            // Webview-owned commands (ADR-0155) — the pair of boot report and outcome collection (`commands/view_bus.rs`).
            commands::report_view_commands,
            commands::report_command_outcome,
            commands::reference_graph_register,
            commands::reference_graph_unregister,
            commands::reference_graph_touch,
            commands::reference_graph_take,
            commands::reference_graph_last_touched,
            commands::reference_graph_open,
            commands::reference_graph_send,
            // ADR-0428: find-and-focus reports of Library · Agent Presets slots and the library screens' mount read.
            commands::slot_focus_report,
            commands::view_states,
            // The library screen's view-state writes and its "Library n" open — the shell table's own handlers, not new verbs.
            commands::library_screen_command,
            // ADR-0492: local OS requests (webview → shell) — screen only, not bus commands.
            pc::commands::local_os::os_pick_folder,
            pc::commands::local_os::os_open_path,
            pc::commands::local_os::os_reveal,
            // The launch-block window: the human show request (the same service as the bus `agentPresets.showBlocked`), its page's read and close.
            pc::commands::launch_block::show_launch_blocked,
            pc::commands::launch_block::launch_blocked_view,
            pc::commands::launch_block::close_launch_blocked,
            // ADR-0525: the preset edit drafts — screen only, not bus commands (the LLM cannot reach a person's draft, G52).
            commands::preset_drafts::draft_open,
            commands::preset_drafts::draft_refresh,
            commands::preset_drafts::draft_write,
            commands::preset_drafts::draft_close,
            commands::preset_drafts::draft_save,
            commands::preset_drafts::draft_revert,
            commands::preset_drafts::draft_save_all,
            commands::preset_drafts::draft_discard_all,
            commands::preset_drafts::draft_apply_map,
            commands::preset_drafts::draft_forget,
            commands::preset_drafts::draft_list,
            // The quit held for unwritten drafts — its read and its [Cancel] (it goes on by itself once answered; no invoke quits).
            pc::commands::quit_drafts::draft_quit_held,
            pc::commands::quit_drafts::draft_quit_cancel,
            commands::agent_spawn,
            commands::agent_kill,
            commands::agent_interrupt,
            commands::agent_write_stdin,
            commands::agent_resize,
            commands::set_envelope_format,
            commands::subscribe_output,
            commands::request_replay,
            commands::move_slot_to_window,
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
                exit_session.shutdown();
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

    /// No invoke a page (LLM · cdp) can call stops the daemon: Quit and the daemon stop are tray items only. The registered list is read from this file's
    /// production part, so a re-added `quit_app` (or a stop invoke) under any of these names turns this red.
    // ADR-0451
    #[test]
    fn no_registered_invoke_quits_the_app_or_stops_the_daemon() {
        let source = include_str!("lib.rs");
        let production = &source[..source.find("#[cfg(test)]").expect("the test module")];
        let start = production
            .find("generate_handler![")
            .expect("the invoke list");
        let list =
            &production[start..start + production[start..].find("])").expect("the list ends")];
        assert!(
            list.contains("pc::commands::main_ui::show_main_ui,"),
            "{list}"
        );
        for name in ["quit_app", "daemon_shutdown", "daemon_stop", "stop_daemon"] {
            assert!(!list.contains(name), "{name} is registered: {list}");
        }
    }

    /// A destroyed block window leaves its agent's ledger entry — the `Destroyed` arm hands every label to the launch-block cleanup
    /// (which ignores other labels), outside the pop-out condition. Read from this file's production part.
    #[test]
    fn the_destroyed_arm_hands_every_label_to_the_block_window_cleanup() {
        // A Windows checkout can have CRLF line ends, and the search below spans a line break.
        let source = include_str!("lib.rs").replace("\r\n", "\n");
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
            .find("crate::pc::windows::block_window::on_window_destroyed(")
            .expect("the block window cleanup is called");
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

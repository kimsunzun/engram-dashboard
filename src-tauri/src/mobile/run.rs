//! The phone's run ([`run`]): what differs from the shared start-up (`crate::shell`) — where the data folder is, the one window, and its shown state.
//! - The whole start-up runs in the setup of the first plugin: the data folder is known from Tauri's path API only, which needs an app handle, and no window exists yet (ADR-0102).
//! - No exit is prevented here. Back never reaches the shell: the activity sends itself to the background (`MainActivity.kt`).
// ADR-0551

use std::path::Path;
use std::sync::{Arc, OnceLock};

use tauri::plugin::PluginApi;
use tauri::{AppHandle, Manager, RunEvent, WebviewWindowBuilder, WindowEvent, Wry};

use super::window::{NoBlockWindows, OneWindow, OneWindowRestore, PhoneWindow, Shown};
use crate::data_layout::DataLayout;
use crate::layout::MAIN_WINDOW_LABEL;
use crate::shell::{ConnectParts, Connected, Shell};
use crate::shell_surface::ShellSurface;
use crate::webview_env::{Backdrop, WebviewEnv};

/// The name of the plugin whose setup runs the start-up.
const START_PLUGIN_NAME: &str = "engram-phone-start";

/// A phone has no title bar text and no tray.
struct NoSurface;

impl ShellSurface for NoSurface {}

/// What the start-up made that the window, the events and the exit go on with.
struct Started {
    shell: Shell,
    connected: Connected,
    webview_env: Arc<WebviewEnv>,
}

/// The write check of the data folder; the folder itself is made when it is missing.
fn check_writable(root: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(root)?;
    engram_dashboard_base::writable::probe_write_in(root)
}

fn start(
    app: &AppHandle,
    api: &PluginApi<Wry, ()>,
    shown: Arc<Shown>,
) -> Result<Started, Box<dyn std::error::Error>> {
    // Nothing falls back to another folder: an app that saves somewhere else, or nowhere, without a word is worse than one that does not start.
    let root = app.path().app_data_dir()?;
    let unwritable = check_writable(&root).err().map(|e| e.to_string());
    let paths = DataLayout::new(&root);
    let link_dir = paths.shell_state_dir();
    // Android decides where its WebView keeps data and ignores a folder given to it, so there is nothing to check.
    let webview_env = Arc::new(WebviewEnv::new(paths.webview_dir(), |_| Ok(())));
    let shell = Shell::load(paths);
    shell.manage(app.clone(), webview_env.clone(), Arc::new(NoSurface));
    shell.boot(app, unwritable);
    let phone_link = super::link::start(app, api, &link_dir)?;
    let connected = shell.connect(
        app,
        ConnectParts {
            link: |rt: &tokio::runtime::Handle, _| phone_link.parts(rt),
            windows: Arc::new(OneWindow),
            window_control: Arc::new(PhoneWindow { shown }),
            block_windows: Arc::new(NoBlockWindows),
            // Nothing quits a phone app from inside, so no quit is ever held.
            held_quit: crate::commands::preset_drafts::HeldQuit {
                go_on: Arc::new(|| {}),
                rearm: Arc::new(|| {}),
            },
        },
    );
    if let Some(client) = &connected.client {
        // ADR-0372
        client.set_ui_language(crate::ui_text::Lang::from_settings(&shell.settings).code());
        phone_link.attach(client.clone());
    }
    Ok(Started {
        shell,
        connected,
        webview_env,
    })
}

/// Builds the one window from its declaration in the config, then does what follows a built UI.
fn open_window(app: &AppHandle, started: &Started) -> Result<(), Box<dyn std::error::Error>> {
    let Started {
        shell,
        connected,
        webview_env,
    } = started;
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|config| config.label == MAIN_WINDOW_LABEL)
        .ok_or("the config has no declaration for the main window")?;
    let builder = WebviewWindowBuilder::from_config(app, config)?;
    // ADR-0054
    webview_env
        .finish(builder, Backdrop::for_window(app, MAIN_WINDOW_LABEL))
        .build()?;
    if let Some(client) = &connected.client {
        crate::ui_build::resync_subscriptions(&shell.layout, &connected.router, client);
    }
    crate::ui_build::attach_restore_ports(
        app,
        &shell.restore_coordinator,
        Arc::new(OneWindowRestore),
        &connected.themes,
    );
    if let Some(client) = &connected.client {
        client.peer_ui_phase_changed(true);
    }
    Ok(())
}

pub(crate) fn run() {
    // Before anything else: every panic after this leaves a reason line and ends the app.
    // ADR-0292
    engram_dashboard_base::panic::install_hook();

    let shown = Arc::new(Shown::default());
    let started: Arc<OnceLock<Started>> = Arc::default();

    let plugin_shown = shown.clone();
    let plugin_started = started.clone();
    let start_plugin = tauri::plugin::Builder::<Wry>::new(START_PLUGIN_NAME)
        .setup(move |app, api| {
            let made = start(app, &api, plugin_shown)?;
            // A plugin's setup runs once.
            let _ = plugin_started.set(made);
            Ok(())
        })
        .build();
    let setup_started = started.clone();
    tauri::Builder::default()
        .plugin(start_plugin)
        .plugin(tauri_plugin_opener::init())
        // The command refusal box (`daemon_client/refusal.rs`) panics without it.
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let started = setup_started.get().ok_or("the start-up did not run")?;
            open_window(app.handle(), started)
        })
        .on_window_event(move |window, event| {
            let in_front = match event {
                WindowEvent::Resumed => true,
                WindowEvent::Suspended => false,
                _ => return,
            };
            shown.set(in_front);
            super::link::front(window, in_front);
        })
        // The invokes a phone has beside the shared ones. What only a PC has is absent, and the page has to treat that.
        // ADR-0551
        .invoke_handler(crate::shell::invoke_handler![
            super::invokes::daemon_start,
            super::invokes::daemon_status,
            super::invokes::report_window_canvas,
            super::invokes::report_ui_metrics,
            super::invokes::report_window_min_width,
            super::invokes::webview_painted,
            super::invokes::window_role,
            super::invokes::window_frame,
            super::invokes::tab_drop,
            super::background::app_to_background,
            super::link::invokes::phone_link_state,
            super::link::invokes::phone_link_set_pc,
            super::link::invokes::phone_link_remove_pc,
            super::link::invokes::phone_link_ask_again,
            super::link::invokes::phone_link_set_methods,
            super::link::invokes::phone_link_new_id,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(move |_, event| {
            if let RunEvent::Exit = event {
                if let Some(started) = started.get() {
                    started.shell.shutdown();
                }
            }
        });
}

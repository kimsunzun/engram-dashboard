//! The start-up that every runner of the shell shares, as phases ([`Shell`]); a runner calls them in its own order (the PC's = `pc::run`).
//! - What only one side has comes in as a value or a trait object ([`ConnectParts`], the surface, the webview environment) — this file names neither `pc` nor `mobile`.
//! - The runner keeps what differs: the Tauri plugins, window events, the exit policy, building the UI, the sign-in entry and the tray, and starting a daemon or attaching to one.
// ADR-0551

use std::sync::Arc;

use engram_dashboard_transport::{Clock, SystemClock};
use tauri::{AppHandle, Manager, Wry};
use tokio::runtime::Handle;

use crate::commands::preset_drafts::HeldQuit;
use crate::daemon_client::{DaemonClient, LinkParts};
use crate::data_layout::DataLayout;
use crate::keybindings::KeybindingsService;
use crate::launch_block::{BlockWindowHost, LaunchBlockedReasons};
use crate::layout::labels::PopupCounter;
use crate::layout::window_ctl::WindowControl;
use crate::layout::{LayoutState, WindowHost};
use crate::output_router::OutputRouter;
use crate::settings::SettingsService;
use crate::shell_surface::ShellSurface;
use crate::state::boot::UncleanEnd;
use crate::state::boot_plugin::{Boot, StateSession};
use crate::state::restore::{RestoreCoordinator, RestoreService, StateFileStatus};
use crate::theme::{EffectiveThemes, ThemeControl};
use crate::webview_env::WebviewEnv;

/// Where [`Shell::manage`] registers the state — an app still being built, or a running one.
pub(crate) trait StateRegistry: Sized {
    fn register<T: Send + Sync + 'static>(self, state: T) -> Self;
}

impl StateRegistry for tauri::Builder<Wry> {
    fn register<T: Send + Sync + 'static>(self, state: T) -> Self {
        self.manage(state)
    }
}

impl StateRegistry for AppHandle {
    fn register<T: Send + Sync + 'static>(self, state: T) -> Self {
        note_registration::<T>(self.manage(state));
        self
    }
}

/// `taken` = what the handle's `manage` answered. The builder's panics on a second value of one type; the handle's keeps the first and answers `false`, so it is said here.
fn note_registration<T>(taken: bool) {
    if !taken {
        tracing::error!(
            state = std::any::type_name::<T>(),
            "state already managed; the first one stays"
        );
    }
}

/// The instances every phase works on — one set per process; a clone shares them. The phases run in this order: [`Self::load`] · [`Self::manage`] · [`Self::boot`] · [`Self::connect`] · [`Self::shutdown`].
#[derive(Clone)]
pub(crate) struct Shell {
    paths: DataLayout,
    pub(crate) layout: LayoutState,
    labels: Arc<PopupCounter>,
    pub(crate) session: Arc<StateSession>,
    restore: Arc<RestoreService>,
    /// The single path that answers the crash copy (TRD S21-storage §6-7) — humans (the Tauri wrapper) and LLMs (the bus) see the same instance.
    pub(crate) restore_coordinator: Arc<RestoreCoordinator>,
    pub(crate) settings: Arc<SettingsService>,
    keybindings: Arc<KeybindingsService>,
    /// ★One per shell★: the lock that keeps the push order is inside it (human and LLM paths share the instance). The window theme is read from the screen state model above. (TRD S21-storage §5-6)
    themes: Arc<EffectiveThemes>,
    /// The block reasons of each agent's last refused screen launch.
    launch_reasons: Arc<LaunchBlockedReasons>,
}

/// What [`Shell::connect`] gets from the runner.
pub(crate) struct ConnectParts<L> {
    /// Makes the client's link on the client's runtime and clock — called once, before the client exists, and not at all when the runtime could not be made.
    pub(crate) link: L,
    pub(crate) windows: Arc<dyn WindowHost>,
    pub(crate) window_control: Arc<dyn WindowControl>,
    pub(crate) block_windows: Arc<dyn BlockWindowHost>,
    pub(crate) held_quit: HeldQuit,
    /// Whether this device opens plain terminals; one that does not only shows open ones.
    // ADR-0603
    pub(crate) opens_terminals: bool,
}

/// What [`Shell::connect`] made that the runner goes on with.
pub(crate) struct Connected {
    pub(crate) router: Arc<OutputRouter>,
    /// The window theme handle — the command table, boot push and restore coordinator hold the same one. (TRD S21-storage §5-6)
    pub(crate) themes: ThemeControl,
    /// `None` = the client's runtime could not be made; the app runs on without daemon commands.
    pub(crate) client: Option<Arc<DaemonClient>>,
}

impl Shell {
    /// Reads the settings and the keybindings of the data folder `paths` and makes the rest empty.
    // ★Only reads here★: loading creates or changes no files or folders; writes open in `connect`. The single-instance gate decides inside build, so changing the disk here would let a second instance that is about to exit change it too.
    pub(crate) fn load(paths: DataLayout) -> Self {
        // ── Screen state (TRD S21-storage §6) — the boot stage · connect · exit see the same instance ──
        let layout = LayoutState::new();
        let labels = Arc::new(PopupCounter::default());
        let session = Arc::new(StateSession::default());
        let restore = Arc::new(RestoreService::new());
        let restore_coordinator = Arc::new(RestoreCoordinator::new(
            restore.clone(),
            layout.clone(),
            session.clone(),
            labels.clone(),
        ));
        // Before the boot stage, which reads the UI language (ADR-0373).
        let settings = Arc::new(SettingsService::load_from_dir(&paths.shell_config_dir()));
        let keybindings = Arc::new(KeybindingsService::load_from_dir(&paths.shell_config_dir()));
        let themes = Arc::new(EffectiveThemes::new(settings.clone(), layout.clone()));
        Self {
            paths,
            layout,
            labels,
            session,
            restore,
            restore_coordinator,
            settings,
            keybindings,
            themes,
            launch_reasons: Arc::new(LaunchBlockedReasons::default()),
        }
    }

    /// Registers the state a window's page asks for from its first command on — call it before any window exists. `webview_env` comes in ready: whether its folder can be written is checked by the runner's side.
    // ADR-0102: ★LayoutState must be managed pre-build (in the builder), not in setup()★. A webview loads JS as soon as its window exists and invokes `list_tabs`; with the state unregistered the command fails and main has no recovery path (`window:tabs-updated` fires only on tab changes), so it sticks on the loading placeholder forever (this happened when registration was in setup() and Tauri created the settings window before setup()). Registered in the builder, the state exists before any window regardless of order inside setup(). `LayoutState::new()` needs no app handle or runtime, so this is possible.
    //   ★Do not move it to setup★. DaemonClient needs the tokio runtime, so it stays in `connect` (registered before ⑧, which creates windows).
    //   The model inside is swapped for the one the boot-stage plugin decided before the windows (⑥). (TRD S21-storage §6-5 ⑥)
    pub(crate) fn manage<R: StateRegistry>(
        &self,
        registry: R,
        webview_env: Arc<WebviewEnv>,
        surface: Arc<dyn ShellSurface>,
    ) -> R {
        registry
            // ADR-0551
            .register(surface)
            .register(self.layout.clone())
            .register(self.labels.clone())
            // The restore status, for the same reason (ADR-0102): a window's first `restore_status` pull sees the value boot stage ⑥ decided.
            .register(self.restore.clone())
            // The coordinator, for the same reason (ADR-0102). The window port, notices and subscription source need an `AppHandle`, so they are plugged in by the UI build after the restored pop-outs (`ui_host`); an accept before that is `INTERNAL` (copy kept, can answer again) and a refusal stands without the port (`RestoreCoordinator` docs).
            .register(self.restore_coordinator.clone())
            // The tab drop ledger and the window facts last emitted per window (ADR-0296), for the same reason (ADR-0102): the webview's `window_frame` pull on mount and the first position record see them. (TRD S21-slot-docking §3-4 · §3-8)
            .register(Arc::new(crate::tab_drop::DropBook::default()))
            .register(Arc::new(crate::window_facts::FrameBook::default()))
            // ── Shell settings + effective theme (TRD S21-storage §5-3 · §5-6) ─────────────────────────────
            // ★Managed for the same reason as LayoutState (ADR-0102)★: without the state at the webview's first `get_ui_settings` / `settings_get`, that window freezes on the defaults.
            .register(self.settings.clone())
            .register(self.themes.clone())
            // The keybindings, for the same reason (ADR-0102): every window pulls `keybindings_get` as it loads.
            .register(self.keybindings.clone())
            // One `ui.language` hook — the human path's and the LLM path's settings writes queue on the same instance (ADR-0373).
            .register(Arc::new(crate::ui_language::LanguageHook::default()))
            // ── Webview environment (TRD S21-storage §4) — all code that creates windows gets folders · arguments from this instance ──
            // It must exist before the invoke that creates a popout (ADR-0102).
            .register(webview_env)
            // The webview's activation carrier (`forward_daemon_command`) writes it from a window's first command on.
            .register(self.launch_reasons.clone())
    }

    /// The boot stage (TRD S21-storage §6-5 ⓪–⑥): log init, shell run lock, state file decision and model fill. Call it once, past the single-instance gate and before any window (canonical = the head of `state::boot_plugin`). `unwritable` = why the runner found the data folder unwritable ([`Boot::unwritable`]); `unclean_end` = its rule for a state without a clean-exit mark ([`Boot::unclean_end`]).
    pub(crate) fn boot(
        &self,
        app: &AppHandle,
        unwritable: Option<String>,
        unclean_end: Box<dyn Fn() -> UncleanEnd>,
    ) {
        Boot {
            layout: self.layout.clone(),
            labels: self.labels.clone(),
            session: self.session.clone(),
            restore: self.restore.clone(),
            settings: self.settings.clone(),
            unwritable,
            unclean_end,
        }
        .start(app, self.paths.clone());
    }

    /// Opens the writes (not for an unwritable data folder), then makes and manages the output plane, the view bridge, the two window ports, and — when the client's runtime can be made — the daemon client with what needs it: launch blocks, preset drafts and the command table. Call it once, after [`Self::boot`] and before any window.
    /// It dials nothing and sends the daemon no UI language: the runner does both once it holds the client.
    pub(crate) fn connect(
        &self,
        app: &AppHandle,
        parts: ConnectParts<impl FnOnce(&Handle, Arc<dyn Clock>) -> LinkParts>,
    ) -> Connected {
        let ConnectParts {
            link,
            windows,
            window_control,
            block_windows,
            held_quit,
            opens_terminals,
        } = parts;

        // ── Boot stage ⑦: start the writer (not started under a guard — §6-5 ③) ─────────────────────
        self.session.start_saver();

        self.open_writes();

        let themes = crate::commands::settings::theme_control(app.clone(), self.themes.clone());

        // ── Output plane (ADR-0046, ADR-0560 — frames pass through, the connection driver joins those of a few milliseconds into one message): OutputRouter + window Channel registry ──
        // ★Two shared Arcs★: router and registry, the same instance on both sides.
        // ★No mirror buffer★: remount or a new window re-replays the daemon ring in full (view-driven, ADR-0046).
        let router = Arc::new(OutputRouter::new());
        let registry: crate::output_channel::WindowChannelRegistry = Default::default();
        app.manage(router.clone());
        app.manage(registry.clone());

        // ── The leg of webview-owned commands (ADR-0155) ──
        // ★Created before DaemonClient★: it is passed along when the table is plugged in (the registration packet carries both layers at once), and the invoke handler receiving the boot report must see the same object. (TRD §6)
        let view_commands = Arc::new(crate::view_commands::ViewCommandBridge::new(Arc::new(
            crate::view_commands::TauriViewDispatch(app.clone()),
        )));
        app.manage(view_commands.clone());

        // ── The two window ports — invokes take them as state, the command table as arguments ──
        // Managed before the first window and with or without a daemon client: the drawn caption buttons work without a daemon.
        // ADR-0551
        app.manage(windows.clone());
        app.manage(window_control.clone());

        // ── DaemonClient (single authority of the daemon WS connection) registration ──────────
        // A client owning a dedicated multithreaded runtime (setup is outside a tokio context — `daemon_client::client_runtime`).
        // Only the cmd plane is wired here; the runner starts a daemon or attaches later — windows only attach (ADR-0442).
        let client = match crate::daemon_client::client_runtime() {
            Ok(rt) => {
                let clock: Arc<dyn Clock> = Arc::new(SystemClock);
                let link = link(rt.handle(), clock.clone());
                let client = Arc::new(DaemonClient::new_real_with_owned_runtime(
                    rt,
                    clock,
                    link,
                    router.clone(),
                    registry,
                    app.clone(),
                    Arc::new(LayoutAgentNames {
                        layout: self.layout.clone(),
                        app: app.clone(),
                    }),
                ));
                // The launch-block windows — one instance for the bus table, the webview invokes and the `Destroyed` arm; its reasons
                //   store is the one `forward_daemon_command` writes.
                let launch_blocks = Arc::new(crate::launch_block::LaunchBlocks::new(
                    self.launch_reasons.clone(),
                    Arc::new(crate::commands::launch_block::DaemonBlockedSource {
                        client: client.clone(),
                    }),
                    block_windows,
                ));
                app.manage(launch_blocks.clone());
                // ADR-0525: the preset edit drafts — one store for every window's invokes, the app's quit and the `Destroyed` arm;
                //   it saves over this client and keeps its files in the shell state folder.
                let drafts = Arc::new(crate::preset_drafts::PresetDrafts::new(
                    Arc::new(crate::commands::preset_drafts::DaemonDrafts {
                        client: client.clone(),
                    }),
                    Arc::new(crate::commands::preset_drafts::TauriDraftEvents {
                        app: app.clone(),
                        held_quit,
                    }),
                    Arc::new(crate::preset_drafts::DirDisk::new(
                        self.paths.shell_state_dir().join("drafts"),
                    )),
                    Arc::new(std::time::Instant::now),
                ));
                app.manage(drafts.clone());
                tauri::async_runtime::spawn(drafts.clone().run_checkpoints());
                tauri::async_runtime::spawn(
                    crate::commands::preset_drafts::follow_daemon_identity(drafts, client.clone()),
                );
                // ADR-0603: the plain terminals — one port for the page's invoke and the bus, and the loop that empties slots and tells of closes.
                let terminals: Arc<dyn crate::layout::apply::TerminalHost> =
                    Arc::new(crate::commands::terminals::DaemonTerminals {
                        client: client.clone(),
                        opens: opens_terminals,
                    });
                app.manage(terminals.clone());
                self.restore_coordinator
                    .attach_terminals(client.terminals().clone());
                tauri::async_runtime::spawn({
                    let (layout, host) = (self.layout.clone(), terminals.clone());
                    let subs = crate::commands::layout::OwnedSubs {
                        router: router.clone(),
                        client: client.clone(),
                    };
                    let events = crate::commands::layout::OwnedEvents { app: app.clone() };
                    let opened = client.subscribe_opened();
                    async move {
                        let host = host.as_ref();
                        crate::layout::apply::follow_terminals(
                            &layout, &subs, &events, host, opened,
                        )
                        .await;
                    }
                });
                // ── Plug the command table into that client (ADR-0155 decisions 4·5) ──
                // ★The order is the contract★: the table's spawn port holds this client, so the client must be up first; and the connection is not up yet, so the table is plugged in before the first envelope. If missed, commands the daemon delivered come back with a "no table" error.
                // ★Passes the **same** state · router · issuer as human clicks★, or a window an LLM created would not be in the list a person sees (ADR-0035).
                match app.try_state::<crate::layout::LayoutState>() {
                    Some(state) => client.install_command_table(
                        crate::bus::make_table(crate::commands::layout::command_ports(
                            app.clone(),
                            state.inner().clone(),
                            router.clone(),
                            self.labels.clone(),
                            client.clone(),
                            self.settings.clone(),
                            themes.clone(),
                            self.restore_coordinator.clone(),
                            launch_blocks,
                            windows,
                            window_control,
                            terminals,
                        )),
                        crate::bus::CATALOG_VERSION,
                        view_commands,
                    ),
                    // Not reached while `manage` ran (ADR-0102); if it is, that registration is gone, so do not pass over it silently.
                    None => tracing::error!(
                        "LayoutState not registered — shell command table not installed"
                    ),
                }
                app.manage(client.clone());
                Some(client)
            }
            Err(e) => {
                tracing::warn!("failed to create the DaemonClient runtime (no daemon commands, app continues): {e}");
                None
            }
        };
        Connected {
            router,
            themes,
            client,
        }
    }

    /// Opens the writes of the settings and the keybindings, unless the boot stage was told that the data folder cannot be written.
    // Past the single-instance gate, so changing the disk is fine. The logger is up, so the logs loading collected (unwritable `settings.json`, folded values) go out here.
    fn open_writes(&self) {
        if self.restore.status().state_file == StateFileStatus::FolderUnwritable {
            self.settings.log_load();
            self.keybindings.log_load();
        } else {
            self.settings.enable_writes();
            self.keybindings.enable_writes();
        }
    }

    /// The normal exit write of the screen state, then the release of the shell run lock ([`StateSession::shutdown`]). Terminal — a second call does nothing.
    pub(crate) fn shutdown(&self) {
        self.session.shutdown();
    }
}

/// The app's one invoke handler: the invokes both sides have, then the runner's own (`$extra` — entries as in `generate_handler!`, their `#[cfg]` included).
/// One list, because a second `invoke_handler` call on the builder replaces the first.
// ADR-0551
macro_rules! invoke_handler {
    ($($extra:tt)*) => {
        tauri::generate_handler![
            crate::commands::daemon_connect,
            crate::commands::daemon_ensure,
            crate::commands::daemon_close,
            crate::commands::daemon_connection_state,
            crate::commands::forward_daemon_command,
            crate::commands::get_usage_snapshot,
            crate::commands::peer_state_cached,
            crate::commands::peer_agents_cached,
            crate::commands::create_tab,
            crate::commands::create_window,
            crate::commands::switch_tab,
            // Restoring the original selection of a tab drag (webview → shell) — not a bus command. (TRD S21-slot-docking §4-6)
            crate::commands::switch_tab_if,
            crate::commands::close_tab,
            crate::commands::split_slot,
            crate::commands::set_split_ratio,
            crate::commands::close_slot,
            crate::commands::focus_slot,
            crate::commands::collapse_slot,
            crate::commands::rename_tab,
            crate::commands::assign_agent,
            crate::commands::set_slot_content,
            crate::commands::set_usage_slot,
            // The ⚙ button — the same apply function as the bus `settings.open` (ADR-0462).
            crate::commands::open_settings,
            crate::commands::spawn_into,
            // ADR-0603
            crate::commands::open_terminal,
            crate::commands::terminals_leaving,
            crate::commands::terminal_list_cached,
            crate::commands::shown_terminals,
            crate::commands::get_view,
            crate::commands::list_tabs,
            crate::commands::list_windows,
            crate::commands::resolve_spatial,
            // Window state (human path — web buttons · registry) — the same service as the bus `window.*`. ★No separate window-close-only invoke★: main's close is hiding all windows (§5-4), so two close paths would split that decision. (TRD S26-window-chrome §6-4)
            crate::commands::window_ctl::window_control,
            // Boot query — the pushing side (`window.setTheme` · writing `theme.default` · boot · restore accept) is separate
            //   (`commands/settings.rs` 「why there are two places that read the per-window theme」).
            crate::commands::get_ui_settings,
            // Shell settings — the same service as the bus `settings.*` (ADR-0081 decision 3).
            crate::commands::settings_get,
            crate::commands::settings_set,
            crate::commands::settings_reset,
            crate::commands::settings_hide_confirm,
            crate::commands::settings_schema,
            // ADR-0528: the keybindings file — the frontend's keymap client reads and writes through these two.
            crate::commands::keybindings_get,
            crate::commands::keybindings_write,
            // Crash copy — the same coordinator as the bus `restore.*`. (TRD S21-storage §6-7)
            crate::commands::restore_status,
            crate::commands::restore_answer,
            // Webview-owned commands (ADR-0155) — the pair of boot report and outcome collection (`commands/view_bus.rs`).
            crate::commands::report_view_commands,
            crate::commands::report_command_outcome,
            crate::commands::reference_graph_register,
            crate::commands::reference_graph_unregister,
            crate::commands::reference_graph_touch,
            crate::commands::reference_graph_take,
            crate::commands::reference_graph_last_touched,
            crate::commands::reference_graph_open,
            crate::commands::reference_graph_send,
            // ADR-0428: find-and-focus reports of Library · Agent Presets slots and the library screens' mount read.
            crate::commands::slot_focus_report,
            crate::commands::view_states,
            // The library screen's view-state writes and its "Library n" open — the shell table's own handlers, not new verbs.
            crate::commands::library_screen_command,
            // ADR-0525: the preset edit drafts — screen only, not bus commands (the LLM cannot reach a person's draft, G52).
            crate::commands::preset_drafts::draft_open,
            crate::commands::preset_drafts::draft_refresh,
            crate::commands::preset_drafts::draft_write,
            crate::commands::preset_drafts::draft_close,
            crate::commands::preset_drafts::draft_save,
            crate::commands::preset_drafts::draft_revert,
            crate::commands::preset_drafts::draft_save_all,
            crate::commands::preset_drafts::draft_discard_all,
            crate::commands::preset_drafts::draft_apply_map,
            crate::commands::preset_drafts::draft_list,
            crate::commands::agent_spawn,
            crate::commands::agent_kill,
            crate::commands::agent_interrupt,
            crate::commands::agent_write_stdin,
            crate::commands::agent_resize,
            crate::commands::set_envelope_format,
            crate::commands::subscribe_output,
            crate::commands::request_replay,
            crate::commands::move_slot_to_window,
            $($extra)*
        ]
    };
}
pub(crate) use invoke_handler;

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

#[cfg(test)]
mod tests {
    use std::any::type_name;
    use std::sync::Mutex;

    use super::*;

    /// Keeps the type of each registered state, in order.
    #[derive(Default)]
    struct Recorder(Vec<&'static str>);

    impl StateRegistry for Recorder {
        fn register<T: Send + Sync + 'static>(mut self, _state: T) -> Self {
            self.0.push(type_name::<T>());
            self
        }
    }

    struct NoSurface;

    impl ShellSurface for NoSurface {}

    // ADR-0102: a state missing here fails a window's first invoke, and nothing at compile time says so.
    #[test]
    fn manage_registers_each_state_a_window_needs_exactly_once() {
        let dir = tempfile::tempdir().unwrap();
        let paths = DataLayout::new(dir.path());
        let webview_env = Arc::new(WebviewEnv::new(paths.webview_dir(), |_| Ok(())));
        let Recorder(mut registered) =
            Shell::load(paths).manage(Recorder::default(), webview_env, Arc::new(NoSurface));

        let mut expected = [
            type_name::<Arc<dyn ShellSurface>>(),
            type_name::<LayoutState>(),
            type_name::<Arc<PopupCounter>>(),
            type_name::<Arc<RestoreService>>(),
            type_name::<Arc<RestoreCoordinator>>(),
            type_name::<Arc<crate::tab_drop::DropBook>>(),
            type_name::<Arc<crate::window_facts::FrameBook>>(),
            type_name::<Arc<SettingsService>>(),
            type_name::<Arc<EffectiveThemes>>(),
            type_name::<Arc<KeybindingsService>>(),
            type_name::<Arc<crate::ui_language::LanguageHook>>(),
            type_name::<Arc<WebviewEnv>>(),
            type_name::<Arc<LaunchBlockedReasons>>(),
        ];
        registered.sort_unstable();
        expected.sort_unstable();
        assert_eq!(registered, expected);
    }

    #[test]
    fn settings_and_keybindings_are_written_only_where_the_boot_stage_found_a_folder_it_can_write()
    {
        struct Quiet;
        impl crate::keybindings::KeybindingsEvents for Quiet {
            fn changed(&self, _: &crate::keybindings::KeybindingsSnapshot) {}
        }
        for (state_file, writes) in [
            (StateFileStatus::Ok, true),
            (StateFileStatus::FolderUnwritable, false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let shell = Shell::load(DataLayout::new(dir.path()));
            shell.restore.set_boot(None, state_file, writes);
            shell.open_writes();

            assert_eq!(shell.settings.set("ui.language", "ko").is_ok(), writes);
            let row = serde_json::json!({ "row": { "key": "ctrl+k", "command": "tab.new" } });
            let written =
                crate::keybindings::write_and_notify(&shell.keybindings, &Quiet, 0, vec![row]);
            assert_eq!(written.is_ok(), writes, "{written:?}");
            let is_empty = std::fs::read_dir(dir.path()).unwrap().next().is_none();
            assert_eq!(is_empty, !writes);
        }
    }

    // The log half of the handle's registration; that Tauri answers `false` to a second value of one type is its contract, not measured here.
    #[test]
    fn a_second_state_of_one_type_is_logged_and_a_first_one_is_not() {
        let lines = Arc::new(Mutex::new(Vec::new()));
        crate::daemon_client::link::test_log::capture(lines.clone(), || {
            note_registration::<LayoutState>(true);
            note_registration::<PopupCounter>(false);
        });
        let lines = lines.lock().unwrap();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].starts_with("level=ERROR "), "{lines:?}");
        assert!(lines[0].contains(type_name::<PopupCounter>()), "{lines:?}");
    }
}

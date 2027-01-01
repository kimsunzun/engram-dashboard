//! Layout invoke shell + the Tauri adapters of its ports — §5 LLM control surface (ADR-0035/0057). No logic in this file: every `#[tauri::command]` is a thin shell calling the transport-neutral apply service (`crate::layout::apply`), where lock discipline · order · validation live (ADR-0081 decision 3 — a human click and a relayed LLM call land on the same function). What remains is 3 kinds of translation into the Tauri world (notification emit (+ OS window title — `crate::shell_surface`) · subscription resync · daemon spawn; the window host and control arrive as state) and unpacking the window argument (same resolver as the bus — [`resolve_window`]).
//! Event: per-window `window:tabs-updated` (ADR-0057); `view:closed` is retired end to end (§5-2/G2); `layout:updated` (view snapshot) is kept.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, State, Window};
use uuid::Uuid;

use engram_dashboard_command::CommandError;
use engram_dashboard_protocol::{
    AgentCommand, AgentEvent, AgentOutputFormat, AgentSpawnCommand, AgentStatus, RequestId,
    SpawnDelivery,
};

use crate::commands::settings::TauriSettingsEvents;
use crate::daemon_client::protocol_state::CommandFailure;
use crate::daemon_client::DaemonClient;
use crate::layout::apply;
use crate::layout::labels::PopupCounter;
use crate::layout::window_arg;
use crate::layout::window_ctl::WindowControl;
use crate::layout::{
    AgentSpawner, LayoutEvents, LayoutState, NewWindow, SlotContent, SlotMove, SpawnChoice,
    SpawnRefusal, SpawnedAgent, SplitDir, SplitRatioApplied, SubscriptionSync, ViewManager,
    ViewSnapshot, WindowHost, WindowTabsPayload,
};
use crate::output_router::{OutputRouter, SubscriptionDelta};
use crate::settings::SettingsService;
use crate::state::restore::RestoreCoordinator;
use crate::theme::ThemeControl;

const EVT_LAYOUT_UPDATED: &str = "layout:updated";
// The frontend reacts only when `label` matches its own window (§7-1).
const EVT_WINDOW_TABS_UPDATED: &str = "window:tabs-updated";

// Called holding the ViewManager lock — queues the subscription cleanup delta on the DaemonClient (fire-and-forget), inside the same critical section as the rebuild so queue order = rebuild order (no interleaving of concurrent invokes). The method only sends to the connection driver's actor (no await, no network, no other lock), so calling it under the lock keeps ADR-0006. With no open connection the client does nothing.
pub(crate) fn send_subscription_delta(client: &DaemonClient, delta: SubscriptionDelta) {
    for agent_id in delta.to_unsubscribe {
        client.unsubscribe(agent_id);
    }
}

/// Resolve the window argument into the label of a window currently in the model — the same resolver as the bus verbs (TRD S26-window-chrome §4-5). The web passes its own window label, so it passes through as is. The layout lock is held only while resolving.
pub(crate) fn resolve_window(state: &LayoutState, window: &str) -> Result<String, String> {
    let mgr = state.0.lock().map_err(|e| e.to_string())?;
    window_arg::resolve(&mgr, window).map_err(|e| e.to_string())
}

pub(crate) fn emit_window_tabs(app: &AppHandle, tabs: &WindowTabsPayload) {
    if let Err(e) = app.emit(EVT_WINDOW_TABS_UPDATED, tabs) {
        tracing::warn!("[layout] {EVT_WINDOW_TABS_UPDATED} emit failed: {e}");
    }
}

// ── Tauri adapters of the apply service's ports ──────────────────────────────────────────

pub(crate) struct TauriEvents<'a> {
    pub app: &'a AppHandle,
}

// ADR-0493: each notice is followed by the library selection summary when the model change moved it (opening, closing or moving a
//   library slot changes the order) — it takes the layout lock again, which this port's callers have released (contract above).
impl LayoutEvents for TauriEvents<'_> {
    fn layout_updated(&self, snapshot: &ViewSnapshot) {
        if let Err(e) = self.app.emit(EVT_LAYOUT_UPDATED, snapshot) {
            tracing::warn!("[layout] {EVT_LAYOUT_UPDATED} emit failed: {e}");
        }
        crate::commands::library_view::publish_selection(self.app);
    }

    // The title in the payload is also applied to the OS window — the web does not read that field (TRD S26-window-chrome §4-4).
    fn window_tabs_updated(&self, tabs: &WindowTabsPayload) {
        emit_window_tabs(self.app, tabs);
        crate::shell_surface::of(self.app).tabs_changed(tabs);
        crate::commands::library_view::publish_selection(self.app);
    }
}

pub(crate) struct RouterSubs<'a> {
    pub router: &'a OutputRouter,
    pub client: &'a DaemonClient,
}

impl SubscriptionSync for RouterSubs<'_> {
    fn resync(&self, mgr: &ViewManager) {
        send_subscription_delta(self.client, self.router.rebuild(mgr));
        self.client.usage_layout_changed(mgr);
    }
}

// Interpreting the spawn response (which frame is success) is a transport contract, so it is the adapter's job.
//
// The chosen harness id and mode go on the wire as is — the daemon checks them; with none chosen it refuses (there is no
//   default on either side).
// `delivery` = who records the reply's notices as shown (`SpawnByCwd.delivery`): the bus spawner's reply (`OwnedSpawner`), or the
//   webview's popup acknowledgement for the Tauri `spawn_into`.
// ADR-0348 (M13)
// ADR-0491
pub(crate) struct DaemonSpawner<'a> {
    pub(crate) client: &'a DaemonClient,
    pub(crate) delivery: SpawnDelivery,
}

impl AgentSpawner for DaemonSpawner<'_> {
    fn spawn_by_cwd<'a>(
        &'a self,
        cwd: String,
        choice: Option<SpawnChoice>,
    ) -> Pin<Box<dyn Future<Output = Result<SpawnedAgent, SpawnRefusal>> + Send + 'a>> {
        Box::pin(async move {
            let reply = self
                .client
                .send_command_with_origin(AgentCommand::SpawnByCwd {
                    cwd,
                    launch: choice.map(|SpawnChoice { harness, mode }| {
                        AgentSpawnCommand::Harness {
                            harness,
                            mode,
                            extra_args: Vec::new(),
                        }
                    }),
                    request_id: RequestId::new(),
                    delivery: self.delivery,
                })
                .await;
            match reply {
                Ok(AgentEvent::Spawned {
                    agent,
                    notices,
                    notice_token,
                    notices_changed,
                    ..
                }) => Ok(SpawnedAgent {
                    id: agent.id.to_string(),
                    notices: notices.unwrap_or_default(),
                    // ADR-0475
                    runtime: match agent.status {
                        AgentStatus::Preparing { runtime } => Some(runtime),
                        _ => None,
                    },
                    notice_token,
                    notices_changed,
                }),
                // ADR-0279: daemon rejection messages (including policy rejections) go through without a prefix.
                // ADR-0348: the block reasons and the created-asleep id travel next to the text, as received.
                Err(CommandFailure::Daemon {
                    message,
                    launch_blocked,
                    created_agent_id,
                }) => Err(SpawnRefusal {
                    message,
                    launch_blocked,
                    created_agent_id,
                    live_agent_id: None,
                    notices: Vec::new(),
                }),
                // A reply timeout (the link's round-trip cap) arrives here too.
                Err(CommandFailure::Local(message)) => Err(message.into()),
                Ok(other) => {
                    Err(format!("unexpected spawn response (expected Spawned): {other:?}").into())
                }
            }
        })
    }
}

// ── Owning adapters held by the command table ──────────────────────────────────────────────
// Reuses the same implementation as the three adapters above: the table's handlers must be `'static`, so they cannot hold borrowed references, yet writing the emit · subscription resync · spawn logic twice would diverge the human path and the LLM path again (the very 2 code paths ADR-0081 decision 3 meant to eliminate). So the owning type lends its own to the implementation above — one copy of the logic.

pub(crate) struct OwnedEvents {
    pub(crate) app: AppHandle,
}

impl LayoutEvents for OwnedEvents {
    fn layout_updated(&self, snapshot: &ViewSnapshot) {
        TauriEvents { app: &self.app }.layout_updated(snapshot);
    }

    fn window_tabs_updated(&self, tabs: &WindowTabsPayload) {
        TauriEvents { app: &self.app }.window_tabs_updated(tabs);
    }
}

// Opened inside the crate so that shell unit tests can stand up the bus path (table → apply service → this adapter → real socket) without a window.
pub(crate) struct OwnedSubs {
    pub(crate) router: Arc<OutputRouter>,
    pub(crate) client: Arc<DaemonClient>,
}

impl SubscriptionSync for OwnedSubs {
    fn resync(&self, mgr: &ViewManager) {
        RouterSubs {
            router: &self.router,
            client: &self.client,
        }
        .resync(mgr);
    }
}

// The subscription source of the restore coordinator — finds the router · daemon client from the `AppHandle` each time (as window-destroy cleanup does on every event); the coordinator port is plugged in once at shell setup, so finding and holding them then would miss a client registered later.
pub(crate) struct AppSubscriptions {
    pub(crate) app: AppHandle,
}

impl crate::state::restore::SubscriptionSource for AppSubscriptions {
    fn current(&self) -> Option<Arc<dyn SubscriptionSync>> {
        let router = self.app.try_state::<Arc<OutputRouter>>()?;
        let client = self.app.try_state::<Arc<DaemonClient>>()?;
        Some(Arc::new(OwnedSubs {
            router: router.inner().clone(),
            client: client.inner().clone(),
        }))
    }
}

/// The bus table's spawner (`agent.spawnInto`) — its answer carries the notices to the caller, so the reply records them.
pub(crate) struct OwnedSpawner {
    pub(crate) client: Arc<DaemonClient>,
}

impl AgentSpawner for OwnedSpawner {
    fn spawn_by_cwd<'a>(
        &'a self,
        cwd: String,
        choice: Option<SpawnChoice>,
    ) -> Pin<Box<dyn Future<Output = Result<SpawnedAgent, SpawnRefusal>> + Send + 'a>> {
        Box::pin(async move {
            // ADR-0348 (M13)
            DaemonSpawner {
                client: &self.client,
                delivery: SpawnDelivery::ReplyRecorded,
            }
            .spawn_by_cwd(cwd, choice)
            .await
        })
    }
}

/// The bundle of ports the shell's command table holds — made once by `shell::Shell::connect`. It receives the same state · router · issuer as the human click path: a different instance would leave an LLM-made window out of the list the human sees and collide labels (the concrete form of the single ADR-0035 layout authority). The settings service and the effective theme · restore coordinator likewise take the very instance `Shell::manage` registered (else the two paths see different values · push orders · in-progress markers), and `windows` · `control` are the two window ports it manages.
#[allow(clippy::too_many_arguments)]
pub fn command_ports(
    app: AppHandle,
    state: LayoutState,
    router: Arc<OutputRouter>,
    labels: Arc<PopupCounter>,
    client: Arc<DaemonClient>,
    settings: Arc<SettingsService>,
    themes: ThemeControl,
    restore: Arc<RestoreCoordinator>,
    launch_blocks: Arc<crate::launch_block::LaunchBlocks>,
    light_windows: Arc<crate::light_window::LightWindows>,
    windows: Arc<dyn WindowHost>,
    control: Arc<dyn WindowControl>,
) -> crate::bus::ShellPorts {
    crate::bus::ShellPorts {
        state,
        subs: Arc::new(OwnedSubs {
            router: Arc::clone(&router),
            client: Arc::clone(&client),
        }),
        events: Arc::new(OwnedEvents { app: app.clone() }),
        windows,
        labels,
        spawner: Arc::new(OwnedSpawner { client }),
        control,
        themes: themes.clone(),
        settings,
        settings_events: Arc::new(TauriSettingsEvents::new(app.clone(), themes)),
        restore,
        view_events: Arc::new(crate::commands::library_view::TauriViewEvents::new(app)),
        launch_blocks,
        light_windows,
    }
}

// ADR-0057

#[tauri::command]
pub fn create_tab(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    window: String,
    name: Option<String>,
) -> Result<Uuid, String> {
    let window = resolve_window(&state, &window)?;
    apply::create_tab(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &window,
        name,
    )
}

// Create an empty new window (1 empty tab) + build the webview (D-6); on success the new window's label · persistent id · number ([`NewWindow`]). `async fn` required: avoids a WebviewWindowBuilder deadlock (build outside the lock).
#[tauri::command]
pub async fn create_window(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    counter: State<'_, Arc<PopupCounter>>,
    client: State<'_, Arc<DaemonClient>>,
    host: State<'_, Arc<dyn WindowHost>>,
) -> Result<NewWindow, String> {
    apply::create_window(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &**host,
        &**counter,
    )
}

#[tauri::command]
pub fn switch_tab(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    window: String,
    view: Uuid,
) -> Result<(), String> {
    let window = resolve_window(&state, &window)?;
    apply::switch_tab(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &window,
        view,
    )
}

// Only for restoring the original selection after a tab drag (web → shell · TRD S21-slot-docking §4-6) — not a bus command (the LLM uses `tab.switch` · §3-6).
#[tauri::command]
pub fn switch_tab_if(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    window: String,
    view: Uuid,
    expect: Uuid,
) -> Result<bool, String> {
    let window = resolve_window(&state, &window)?;
    apply::switch_tab_if(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &window,
        view,
        expect,
    )
}

// Close tab `view` of window `window` (§5-2 state machine).
#[tauri::command]
pub async fn close_tab(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    host: State<'_, Arc<dyn WindowHost>>,
    window: String,
    view: Uuid,
) -> Result<(), String> {
    let window = resolve_window(&state, &window)?;
    apply::close_tab(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &**host,
        &window,
        view,
    )
}

#[tauri::command]
pub fn split_slot(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    view_id: Uuid,
    slot_id: Uuid,
    dir: SplitDir,
) -> Result<Uuid, String> {
    apply::split_slot(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        view_id,
        slot_id,
        dir,
    )
}

// JS: `invoke('set_split_ratio', { viewId, splitId, ratio })` — ratio = the share of the a-side (left/top) area. The outcome · meaning of the returned version is in the `SplitRatioApplied` docs (carried in the bindings).
// ADR-0227
#[tauri::command]
pub fn set_split_ratio(
    app: AppHandle,
    state: State<'_, LayoutState>,
    view_id: Uuid,
    split_id: Uuid,
    ratio: f64,
) -> Result<SplitRatioApplied, String> {
    apply::set_split_ratio(&state, &TauriEvents { app: &app }, view_id, split_id, ratio)
}

#[tauri::command]
pub fn close_slot(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<(), String> {
    apply::close_slot(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        view_id,
        slot_id,
    )
}

// It does not take router/client State — focus movement does not change output routing (ADR-0066, the reason is in the apply service).
#[tauri::command]
pub fn focus_slot(
    app: AppHandle,
    state: State<'_, LayoutState>,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<(), String> {
    apply::focus_slot(&state, &TauriEvents { app: &app }, view_id, slot_id)
}

/// Shows every slot of the tab again (the tab's button, F6 and the leave prompt).
// ADR-0574
#[tauri::command]
pub fn collapse_slot(
    app: AppHandle,
    state: State<'_, LayoutState>,
    view_id: Uuid,
) -> Result<(), String> {
    apply::collapse_slot(&state, &TauriEvents { app: &app }, view_id)
}

#[tauri::command]
pub fn rename_tab(
    app: AppHandle,
    state: State<'_, LayoutState>,
    view_id: Uuid,
    name: String,
) -> Result<(), String> {
    apply::rename_tab(&state, &TauriEvents { app: &app }, view_id, name)
}

#[tauri::command]
pub fn assign_agent(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    view_id: Uuid,
    slot_id: Uuid,
    agent_id: String,
) -> Result<(), String> {
    apply::assign_agent(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        view_id,
        slot_id,
        agent_id,
    )
}

#[tauri::command]
pub fn set_slot_content(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    view_id: Uuid,
    slot_id: Uuid,
    content: SlotContent,
) -> Result<(), String> {
    apply::set_slot_content(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        view_id,
        slot_id,
        content,
    )
}

/// The ⚙ button's answer — where the settings slot is; `pending` = its reused window was before its first paint, so it was not
/// brought forward (it shows soon). The bus `settings.open` answers the same fields plus the layout rows.
// ADR-0462
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct SettingsShown {
    pub window: String,
    pub window_id: String,
    pub number: u32,
    #[ts(type = "string")]
    pub view_id: Uuid,
    #[ts(type = "string")]
    pub slot_id: Uuid,
    pub reused: bool,
    pub pending: bool,
}

/// ⚙ → `apply::open_settings` — the same function as the bus `settings.open` (ADR-0462). On the blocking pool: it may build a
/// window (an `async fn` alone still runs the build on a runtime worker — the `window_control` reason) and waits for the raise job.
/// The settings window opens over the calling window.
// ADR-0587: that window is the webview's own — the page does not name it.
#[tauri::command]
pub async fn open_settings(
    app: AppHandle,
    window: Window,
    host: State<'_, Arc<dyn WindowHost>>,
    control: State<'_, Arc<dyn WindowControl>>,
    tab: Option<String>,
) -> Result<SettingsShown, String> {
    // ADR-0292: `try_state`, not `state` — the daemon client is managed only when its runtime builds (`Shell::connect`), and a
    //   panic in this command would end the shell.
    let (Some(state), Some(router), Some(client), Some(counter)) = (
        app.try_state::<LayoutState>(),
        app.try_state::<Arc<OutputRouter>>(),
        app.try_state::<Arc<DaemonClient>>(),
        app.try_state::<Arc<PopupCounter>>(),
    ) else {
        return Err(
            "settings cannot be opened: the layout, output router, daemon client or window numbering is not registered"
                .to_string(),
        );
    };
    let (state, router, client, counter) = (
        state.inner().clone(),
        router.inner().clone(),
        client.inner().clone(),
        counter.inner().clone(),
    );
    let (host, control) = (host.inner().clone(), control.inner().clone());
    tauri::async_runtime::spawn_blocking(move || {
        let opened = apply::open_settings(
            &state,
            &RouterSubs {
                router: &router,
                client: &client,
            },
            &TauriEvents { app: &app },
            &*host,
            &*counter,
            &*control,
            Some(window.label()),
            tab.as_deref(),
        )
        .map_err(|e| e.to_string())?;
        Ok(SettingsShown {
            window: opened.window.window,
            window_id: opened.window.window_id,
            number: opened.window.number,
            view_id: opened.view,
            slot_id: opened.slot,
            reused: opened.reused,
            pending: opened.pending,
        })
    })
    .await
    .map_err(|e| format!("opening settings did not finish: {e}"))?
}

/// Write the display fields of a usage slot field by field — only given fields change, a `None` field keeps the slot's current value; a slot that was not usage becomes usage with `None` fields `true` (the same apply function as Usage in bus `layout.setSlotContent`).
/// Do not substitute by sending a whole content through `set_slot_content`: the content the webview holds is stale until the broadcast arrives and would revert other fields to old values (a Claude off right after Codex on turns Codex back off). Reading and writing in one lock is the apply service's responsibility. A nonexistent view·slot is `Err`.
// ADR-0258
#[tauri::command]
pub fn set_usage_slot(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    view_id: Uuid,
    slot_id: Uuid,
    show_claude: Option<bool>,
    show_codex: Option<bool>,
) -> Result<(), String> {
    apply::set_usage_slot(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        view_id,
        slot_id,
        show_claude,
        show_codex,
    )
}

// ── composite command: spawn_into (D-7 placement-directed spawn) ──────────────────────────────

/// The answer of invoke `spawn_into`: the new agent's id and the daemon's launch notice rows as received
/// (`{code, args, line?, text}` — the shell does not know the agent types, ADR-0270). `notice_token` = what the popup
/// sends back in `agent.noticesShown` once it showed the set (`null` = nothing to acknowledge — also for a changed empty
/// set, which the daemon records at once, ADR-0503 d2); `notices_changed` = the set differs from the one recorded as shown
/// (also when it is empty, which the popup acknowledges nothing for), or this launch dropped the agent's set handed out
/// for acknowledgement and not acknowledged yet — either way the flag drops a set still waiting for that agent.
// ADR-0348
// ADR-0491
#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct SpawnIntoAnswer {
    pub agent_id: String,
    #[ts(type = "Array<unknown>")]
    pub notices: Vec<serde_json::Value>,
    pub notice_token: Option<String>,
    pub notices_changed: bool,
}

impl From<SpawnedAgent> for SpawnIntoAnswer {
    fn from(out: SpawnedAgent) -> Self {
        Self {
            agent_id: out.id,
            notices: out.notices,
            notice_token: out.notice_token,
            notices_changed: out.notices_changed,
        }
    }
}

/// The refusal of invoke `spawn_into` — [`SpawnRefusal`] as the webview receives it: `message` = the whole text;
/// `launch_blocked` = the daemon's `{"reasons": […]}` verbatim; `created_agent_id` = created, asleep and not placed;
/// `live_agent_id` = started but not placed; `notices` = the rows of a spawn that did start.
// ADR-0348
#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct SpawnIntoRefusal {
    pub message: String,
    #[ts(type = "Record<string, unknown> | null")]
    pub launch_blocked: Option<serde_json::Map<String, serde_json::Value>>,
    pub created_agent_id: Option<String>,
    pub live_agent_id: Option<String>,
    #[ts(type = "Array<unknown>")]
    pub notices: Vec<serde_json::Value>,
}

impl From<SpawnRefusal> for SpawnIntoRefusal {
    fn from(refusal: SpawnRefusal) -> Self {
        Self {
            message: refusal.message,
            launch_blocked: refusal.launch_blocked,
            created_agent_id: refusal.created_agent_id.map(|id| id.to_string()),
            live_agent_id: refusal.live_agent_id,
            notices: refusal.notices,
        }
    }
}

// Spawn an agent on the daemon and assign it to a tab slot of `window`. Order · slot policy · failure visibility are owned by the apply service.
#[tauri::command]
pub async fn spawn_into(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    client: State<'_, Arc<DaemonClient>>,
    window: String,
    tab: Option<Uuid>,
    slot: Option<Uuid>,
    harness: Option<String>,
    mode: Option<AgentOutputFormat>,
    cwd: String,
) -> Result<SpawnIntoAnswer, SpawnIntoRefusal> {
    let window = resolve_window(&state, &window).map_err(SpawnRefusal::from)?;
    apply::spawn_into_placed(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        // ADR-0491: the webview's popup records the set by acknowledging it.
        &DaemonSpawner {
            client: &client,
            delivery: SpawnDelivery::PopupAcknowledged,
        },
        Some(&window),
        tab,
        slot,
        harness,
        mode,
        cwd,
    )
    .await
    .map(|placed| SpawnIntoAnswer::from(placed.out))
    .map_err(SpawnIntoRefusal::from)
}

// ── read-only queries ───────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_view(state: State<'_, LayoutState>, view_id: Uuid) -> Result<ViewSnapshot, String> {
    apply::get_view(&state, view_id)
}

#[tauri::command]
pub fn list_tabs(
    state: State<'_, LayoutState>,
    window: String,
) -> Result<WindowTabsPayload, CommandError> {
    tabs_of(&state, &window)
}

// The one invoke here whose refusal carries a code, the bus verbs' own: the page's `tab.next` · `tab.previous` · `tab.switchByIndex` are on the bus and hand the window argument to it (`listTabsOf` in `src/commands/tabCommands.ts`).
fn tabs_of(state: &LayoutState, window: &str) -> Result<WindowTabsPayload, CommandError> {
    let label = {
        let mgr = state
            .0
            .lock()
            .map_err(|e| CommandError::internal(e.to_string()))?;
        window_arg::resolve(&mgr, window).map_err(crate::bus::window_arg_error)?
    };
    apply::list_tabs(state, &label).map_err(crate::bus::not_applied)
}

#[tauri::command]
pub fn list_windows(state: State<'_, LayoutState>) -> Result<Vec<String>, String> {
    apply::list_windows(&state)
}

#[tauri::command]
pub fn resolve_spatial(
    state: State<'_, LayoutState>,
    token: String,
    window: Option<String>,
    view_id: Option<Uuid>,
) -> Result<Option<Uuid>, String> {
    let window = window
        .map(|window| resolve_window(&state, &window))
        .transpose()?;
    apply::resolve_spatial(&state, &token, window.as_deref(), view_id)
}

// §5 LLM control surface: a human right-click (`slot.popout` of the frontend registry → `viewStore.moveSlotToWindow` invoke) and the LLM (`slot.popout` of the bus) land on the same apply service — no MOVE logic is in this file (`apply::move_slot_to_window`).
// The two paths join only in the backend: before the invoke the frontend clears the slot's render mode override (`clearRenderMode` in `src/store/viewStore.ts`), the bus path has no such step, so a dead slot id's override remains in the webview. `slot.close` · `slot.assignAgent` · `layout.setSlotContent` have the same gap. Resolving it belongs to a follow-up that lifts webview-owned state into the backend — do not imitate it here (the shell holds no such state).
// MOVE a slot to a new tab of another window — logic · lock discipline · rollback are owned by the apply service. `async fn` required: avoids a WebviewWindowBuilder deadlock (a new-window target is built in the service's phase B).
#[tauri::command]
pub async fn move_slot_to_window(
    app: AppHandle,
    state: State<'_, LayoutState>,
    router: State<'_, Arc<OutputRouter>>,
    counter: State<'_, Arc<PopupCounter>>,
    client: State<'_, Arc<DaemonClient>>,
    host: State<'_, Arc<dyn WindowHost>>,
    view_id: Uuid,
    slot_id: Uuid,
    to_window: Option<String>,
) -> Result<SlotMove, String> {
    let to_window = to_window
        .map(|window| resolve_window(&state, &window))
        .transpose()?;
    apply::move_slot_to_window(
        &state,
        &RouterSubs {
            router: &router,
            client: &client,
        },
        &TauriEvents { app: &app },
        &**host,
        &**counter,
        view_id,
        slot_id,
        to_window,
    )
}

#[cfg(test)]
mod tests {
    // The production part of this file, whitespace removed — the test module (which spells both values) cut off.
    fn squashed_item(head: &str) -> String {
        let source = include_str!("layout.rs");
        let production = &source[..source.find("#[cfg(test)]").expect("the test module")];
        let start = production
            .find(head)
            .unwrap_or_else(|| panic!("{head} not found"));
        let item = &production[start..];
        let end = item.find("\n}").expect("the item ends at column 0");
        item[..end].split_whitespace().collect()
    }

    /// The webview reads `{code, message}`; the message keeps the start that `isNotFound` (`src/commands/closeRefusal.ts`) looks for.
    #[test]
    fn a_list_tabs_refusal_carries_the_code_the_bus_verbs_give_it() {
        let state = crate::layout::LayoutState::new();
        let closed = "slot-popup-0a1b2c3d-1";
        {
            let mut mgr = state.0.lock().unwrap();
            mgr.create_window(closed).unwrap();
            mgr.close_window(closed).unwrap();
        }
        let refusal = |window: &str| {
            let error = super::tabs_of(&state, window).expect_err(window);
            let wire = serde_json::to_value(&error).unwrap();
            let text = |field: &str| wire[field].as_str().expect(field).to_string();
            (text("code"), text("message"))
        };
        let (code, message) = refusal("2");
        assert_eq!(code, "INVALID_ARGUMENT");
        assert!(
            message.starts_with("a window number is not accepted"),
            "{message}"
        );
        for gone in [
            closed,
            "slot-popup-ffffffff-1",
            &uuid::Uuid::new_v4().to_string(),
        ] {
            let (code, message) = refusal(gone);
            assert_eq!(code, "CONFLICT", "{gone}");
            assert!(
                message.starts_with(&format!("window not found: {gone}")),
                "{message}"
            );
        }
        assert_eq!(super::tabs_of(&state, "main").unwrap().label, "main");
    }

    /// The invoke refusal carries every structured field of the apply service's refusal, as the webview reads them —
    /// the block reasons verbatim, the created-asleep and the started-unplaced ids, the started spawn's notice rows.
    // ADR-0348
    #[test]
    fn the_spawn_into_refusal_keeps_every_structured_field() {
        let created = uuid::Uuid::new_v4();
        let blocked =
            serde_json::json!({ "reasons": [{ "kind": "broken", "code": "yaml-syntax" }] })
                .as_object()
                .cloned();
        let row = serde_json::json!({ "code": "missing-item-skipped", "args": {}, "text": "t" });
        let refusal = super::SpawnIntoRefusal::from(crate::layout::SpawnRefusal {
            message: "refused".into(),
            launch_blocked: blocked.clone(),
            created_agent_id: Some(created),
            live_agent_id: Some("live".into()),
            notices: vec![row.clone()],
        });
        assert_eq!(
            serde_json::to_value(&refusal).unwrap(),
            serde_json::json!({
                "message": "refused",
                "launch_blocked": blocked,
                "created_agent_id": created.to_string(),
                "live_agent_id": "live",
                "notices": [row],
            })
        );
    }

    /// The invoke answer carries the spawn's notices, acknowledgement token and changed flag as the popup reads them.
    // ADR-0491
    #[test]
    fn the_spawn_into_answer_carries_the_notice_token_and_the_changed_flag() {
        let row = serde_json::json!({ "code": "c", "args": {}, "text": "t" });
        let answer = super::SpawnIntoAnswer::from(crate::layout::SpawnedAgent {
            id: "a1".into(),
            notices: vec![row.clone()],
            notice_token: Some("t-1".into()),
            notices_changed: true,
            runtime: None,
        });
        assert_eq!(
            serde_json::to_value(&answer).unwrap(),
            serde_json::json!({
                "agent_id": "a1",
                "notices": [row],
                "notice_token": "t-1",
                "notices_changed": true,
            })
        );
    }

    /// A tab notice goes to the page first, then to the shell surface (the OS window title), then the library selection follows.
    // ADR-0551
    #[test]
    fn a_tab_notice_is_emitted_before_the_shell_surface_gets_its_title() {
        let item = squashed_item("impl LayoutEvents for TauriEvents");
        let body = &item[item.find("fnwindow_tabs_updated").expect("the notice")..];
        let at = |call: &str| {
            body.find(call)
                .unwrap_or_else(|| panic!("{call} not found: {body}"))
        };
        let (event, title, selection) = (
            at("emit_window_tabs(self.app,tabs);"),
            at("shell_surface::of(self.app).tabs_changed(tabs);"),
            at("publish_selection(self.app);"),
        );
        assert!(event < title && title < selection, "{body}");
    }

    /// ★Each spawner asks for its own delivery mode★ — the bus spawner's reply records the notices (its caller reads
    /// them), the Tauri `spawn_into` leaves the record to the webview popup's acknowledgement. Swap them and the bus
    /// caller's set shows again on every launch, or the screen's set is recorded with nobody having seen it.
    // ADR-0348 (M13)
    // ADR-0491
    #[test]
    fn the_bus_spawner_records_on_its_reply_and_the_tauri_spawn_into_on_the_popup() {
        let tauri = squashed_item("pub async fn spawn_into(");
        assert!(
            tauri.contains("delivery:SpawnDelivery::PopupAcknowledged"),
            "{tauri}"
        );
        assert_eq!(tauri.matches("delivery:").count(), 1, "{tauri}");

        let bus = squashed_item("impl AgentSpawner for OwnedSpawner");
        assert!(
            bus.contains("delivery:SpawnDelivery::ReplyRecorded"),
            "{bus}"
        );
        assert_eq!(bus.matches("delivery:").count(), 1, "{bus}");
    }
}

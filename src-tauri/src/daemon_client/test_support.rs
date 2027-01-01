//! Test doubles and builders shared by the daemon client's suites and its callers' — the frontend-event recorder, the
//! shell's command table on a client, the usage-slot layout helpers, the daemon on / off recorder.

use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use engram_dashboard_command::{CommandEnvelope, CommandTable, OwnerToken};
use engram_dashboard_protocol::{
    AgentBackendKind, AgentEvent, AgentId, AgentInfo, AgentProfile, AgentStatus, RestoreReport,
    UsageLimitSnapshot, UsageVendorState,
};

use super::events::DaemonEvents;
use super::usage_interest::InterestAction;
use super::{Band, ConnectionState, ConnectionStatus, DaemonClient, SharedUsageInterest};
use crate::bus::{make_table, ShellPorts, CATALOG_VERSION};
use crate::commands::layout::OwnedSubs;
use crate::layout::labels::PopupCounter;
use crate::layout::window_ctl::{
    Activation, Applied, HideOrigin, OsWindowState, ShowAll, UnloadAll, WindowAction, WindowControl,
};
use crate::layout::{
    tree, AgentSpawner, LayoutEvents, LayoutState, MoveFailed, MoveStep, SlotContent, SpareClaim,
    SpawnRefusal, SpawnedAgent, ViewManager, ViewSnapshot, WindowHost, WindowPlace,
    WindowTabsPayload, MAIN_WINDOW_LABEL,
};
use crate::pc::daemon::control::DaemonControl;
use crate::pc::daemon::shutdown::{StopOrigin, StopOutcome, StopPlan};
use crate::settings::{SettingsEvents, SettingsService, SettingsSnapshot};
use crate::theme::{EffectiveThemes, ThemeControl, ThemeWindows, UiSettingsPayload};

// A fake writing each firing as one line in the order it came — a Vec, not a set: half of what this harness buys is order (the connection state must go out before the broadcast so the frontend receives the list after it registers the output Channel).
#[derive(Default)]
pub(crate) struct RecordingEvents {
    seen: std::sync::Mutex<Vec<String>>,
    // Hooks run one per `Connected` notice, front first (none left = nothing runs). They run synchronously on the connection driver's actor at the moment `Connected` is shown — the one handle on that moment without a wall clock. Do not panic inside a hook: the actor dies and the test ends on a timeout instead of an assertion; hand what you observed out and assert in the test body.
    on_connected: std::sync::Mutex<std::collections::VecDeque<Box<dyn FnOnce() + Send>>>,
    // `agent.list` asks handed out so far; off (`None`), the driver sends no ask — the tests measuring other writes see none.
    roster_asks: std::sync::Mutex<Option<u64>>,
}

impl RecordingEvents {
    pub(crate) fn record(&self, line: String) {
        self.seen
            .lock()
            .expect("recording events poisoned")
            .push(line);
    }

    pub(crate) fn seen(&self) -> Vec<String> {
        self.seen.lock().expect("recording events poisoned").clone()
    }

    /// Turns `agent.list` asks on — each ask is numbered from 1 and recorded as `ask:<ask>:<new_link>`, its answer as `roster:<ask>:<id>=<name>,…`.
    pub(crate) fn take_roster(&self) {
        *self.roster_asks.lock().expect("recording events poisoned") = Some(0);
    }

    pub(crate) fn then_on_connected(&self, hook: impl FnOnce() + Send + 'static) {
        self.on_connected
            .lock()
            .expect("recording events poisoned")
            .push_back(Box::new(hook));
    }
}

const STATUS_TAG: &str = "status:";

/// One emitted status as the record writes it: `status:<state word>:<band>` — the state's serialized word (what the frontend receives) and the band as `none` · `not_connected` · `refused` · `version` · `version_can_stop` · `other_account` · `account_unverified` · `no_pc_added` · `not_added` · `removed` · `access_off` · `other_version` · `unprotected_volume` · `volume_unreadable` — then `:<cause>` when a start failure cause rides along.
pub(crate) fn status_line(status: &ConnectionStatus) -> String {
    let word = serde_json::to_value(status.state).expect("a state word");
    let band = match status.band {
        None => "none",
        Some(Band::NotConnected { refused: false }) => "not_connected",
        Some(Band::NotConnected { refused: true }) => "refused",
        Some(Band::Version { can_stop: false }) => "version",
        Some(Band::Version { can_stop: true }) => "version_can_stop",
        Some(Band::Account { unverified: false }) => "other_account",
        Some(Band::Account { unverified: true }) => "account_unverified",
        Some(Band::NoPcAdded) => "no_pc_added",
        Some(Band::NotAdded { removed: false }) => "not_added",
        Some(Band::NotAdded { removed: true }) => "removed",
        Some(Band::AccessOff) => "access_off",
        Some(Band::OtherVersion { .. }) => "other_version",
        Some(Band::Volume { unreadable: false }) => "unprotected_volume",
        Some(Band::Volume { unreadable: true }) => "volume_unreadable",
    };
    let line = format!("{STATUS_TAG}{}:{band}", word.as_str().expect("a string"));
    match &status.cause {
        Some(cause) => format!("{line}:{cause}"),
        None => line,
    }
}

pub(crate) fn status_lines(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.starts_with(STATUS_TAG))
        .cloned()
        .collect()
}

pub(crate) fn state_edges(lines: &[String]) -> Vec<String> {
    let mut edges: Vec<String> = Vec::new();
    for line in lines {
        let Some(rest) = line.strip_prefix(STATUS_TAG) else {
            continue;
        };
        let word = rest.split(':').next().unwrap_or("");
        let edge = format!("state:{word}");
        if edges.last() != Some(&edge) {
            edges.push(edge);
        }
    }
    edges
}

impl DaemonEvents for RecordingEvents {
    // Every emit is recorded raw — a duplicated emit shows as a repeated line.
    fn connection_status(&self, status: &ConnectionStatus) {
        self.record(status_line(status));
        if status.state == ConnectionState::Connected {
            let hook = self
                .on_connected
                .lock()
                .expect("recording events poisoned")
                .pop_front();
            if let Some(hook) = hook {
                hook();
            }
        }
    }

    fn daemon_replaced(&self) {
        self.record("daemon_replaced".to_string());
    }

    fn agent_list_updated(&self, agents: &[AgentInfo]) {
        self.record(format!("agent_list:{}", agents.len()));
    }

    fn status_changed(&self, agent_id: &AgentId, status: &AgentStatus, epoch: u32) {
        self.record(format!("agent_status:{agent_id}:{status:?}:{epoch}"));
    }

    fn restore_result(&self, _report: &RestoreReport) {
        self.record("restore".to_string());
    }

    fn output_lost(&self, agent_id: &AgentId) {
        self.record(format!("output_lost:{agent_id}"));
    }

    fn profile_list_updated(&self, profiles: &[AgentProfile]) {
        self.record(format!("profile_list:{}", profiles.len()));
    }

    fn library_changed(&self) {
        self.record("library_changed".to_string());
    }

    fn harnesses_changed(&self, revision: u64) {
        self.record(format!("harnesses_changed:{revision}"));
    }

    fn runtime_changed(
        &self,
        snapshot: &engram_dashboard_protocol::RuntimeSnapshot,
        socket_epoch: u64,
    ) {
        self.record(format!(
            "runtime_changed:{}:{socket_epoch}",
            snapshot.revision
        ));
    }

    fn usage_limits_updated(
        &self,
        snapshot: &UsageLimitSnapshot,
        labels: &[String],
        socket_epoch: u64,
    ) {
        self.record(format!(
            "usage:{:?}:{}:{}:{socket_epoch}",
            snapshot.vendor,
            snapshot.revision,
            labels.join(",")
        ));
    }

    fn peer_state_updated(&self, state: &engram_dashboard_protocol::PeerState) {
        self.record(format!("peers:{}:{}", state.state, state.pcs.len()));
    }

    fn peer_agents_updated(&self, agents: &engram_dashboard_protocol::PeerAgents) {
        let ids: Vec<&str> = agents.pcs.iter().map(|pc| pc.id.as_str()).collect();
        self.record(format!("peer-agents:{}", ids.join(",")));
    }
}

// The name-ledger port is written into the same one-line record — the order against frontend notifications is measured in one list.
impl super::AgentNamesSink for RecordingEvents {
    fn agents(&self, agents: &[AgentInfo]) {
        let names: Vec<String> = agents
            .iter()
            .map(|agent| format!("{}={}", agent.id, agent.name))
            .collect();
        self.record(format!("names:{}", names.join(",")));
    }

    fn ask_roster(&self, new_link: bool) -> Option<u64> {
        let ask = {
            let mut asks = self.roster_asks.lock().expect("recording events poisoned");
            let ask = asks.as_mut()?;
            *ask += 1;
            *ask
        };
        self.record(format!("ask:{ask}:{new_link}"));
        Some(ask)
    }

    fn roster(&self, ask: u64, names: &[(String, String)]) {
        let rows: Vec<String> = names
            .iter()
            .map(|(id, name)| format!("{id}={name}"))
            .collect();
        self.record(format!("roster:{ask}:{}", rows.join(",")));
    }
}

pub(crate) fn wire_agent(id: AgentId, name: &str) -> AgentInfo {
    use engram_dashboard_protocol::{
        Capabilities, ControlCaps, InputCaps, ModelCaps, OutputCaps, SessionCaps,
    };
    AgentInfo {
        id,
        name: name.to_string(),
        cwd: "C:\\work".to_string(),
        status: AgentStatus::Running,
        cols: 80,
        rows: 24,
        epoch: 1,
        capabilities: Capabilities {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: true,
                structured: false,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: true,
                interrupt: false,
                cancel: false,
                graceful_shutdown: false,
            },
            session: SessionCaps {
                resume: false,
                snapshot: false,
                cwd_env: false,
            },
            model: ModelCaps {
                select: false,
                temperature: false,
                max_tokens: false,
            },
        },
    }
}

// Recomputes the interest for the layout 「main's active tab = one usage slot」. The nudge is decided by the caller — a spot that does not use the result
// drops it with `let _ =` (the nudge has nothing to do before connecting, or the test injects the nudge directly).
pub(crate) fn relayout(
    usage: &SharedUsageInterest,
    show_claude: bool,
    show_codex: bool,
) -> InterestAction {
    let mut mgr = ViewManager::new();
    let view = mgr.windows[MAIN_WINDOW_LABEL].active;
    let slot = tree::first_slot_id(&mgr.views[&view].layout);
    mgr.set_slot_content(
        view,
        slot,
        SlotContent::Usage {
            show_claude,
            show_codex,
        },
    )
    .unwrap();
    usage.lock().recompute(&mgr, Instant::now())
}

pub(crate) fn usage_update(
    vendor: AgentBackendKind,
    revision: u64,
    subscribed: &[AgentBackendKind],
) -> AgentEvent {
    AgentEvent::UsageLimitsUpdated {
        snapshot: UsageLimitSnapshot {
            vendor,
            account_key: "default".into(),
            five_hour: None,
            weekly: None,
            model_scoped: Vec::new(),
            plan: None,
            in_flight: false,
            state: UsageVendorState::Ready,
            revision,
        },
        subscribed: subscribed.to_vec(),
    }
}

pub(crate) const POPUP: &str = "slot-popup-7";

pub(crate) struct NoLayoutEvents;

impl LayoutEvents for NoLayoutEvents {
    fn layout_updated(&self, _snapshot: &ViewSnapshot) {}
    fn window_tabs_updated(&self, _tabs: &WindowTabsPayload) {}
}

struct NoWindows;

const NO_OS_WINDOW: &str = "this test has no OS window";

impl WindowHost for NoWindows {
    fn can_open(&self) -> bool {
        true
    }
    fn open(&self, _label: &str, _zoom_level: i8) -> Result<(), String> {
        Err(NO_OS_WINDOW.to_string())
    }
    fn open_at(
        &self,
        _label: &str,
        _at: &WindowPlace,
        _activate: bool,
        _zoom_level: i8,
    ) -> Result<(), String> {
        Err(NO_OS_WINDOW.to_string())
    }
    fn close(&self, _label: &str) {}
    fn is_open(&self, _label: &str) -> bool {
        false
    }
    fn move_window(&self, _label: &str, _at: &WindowPlace) -> Result<(), MoveFailed> {
        Err(MoveFailed {
            step: MoveStep::Position,
            error: NO_OS_WINDOW.to_string(),
        })
    }
    fn claim_spare(&self) -> Option<SpareClaim> {
        None
    }
    fn committed(&self, _claim: &SpareClaim) {}
    fn release_spare(&self, _claim: &SpareClaim) {}
    fn require_ui(&self) -> Result<(), String> {
        Ok(())
    }
}

struct NoWindowControl;

impl WindowControl for NoWindowControl {
    fn apply(&self, _label: &str, _action: WindowAction) -> Result<Applied, String> {
        Err(NO_OS_WINDOW.to_string())
    }
    fn show_all(&self, _how: Activation) -> ShowAll {
        ShowAll::Shown { focused: false }
    }
    fn hide_all(&self, _origin: HideOrigin) {}
    fn apply_zoom(&self, _label: &str) {}
    fn unload_all(&self) -> UnloadAll {
        UnloadAll::Absent
    }
    fn state(&self, _label: &str) -> Option<OsWindowState> {
        None
    }
}

struct NoSpawner;

impl AgentSpawner for NoSpawner {
    fn spawn_by_cwd<'a>(
        &'a self,
        _cwd: String,
        _choice: Option<crate::layout::SpawnChoice>,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<SpawnedAgent, SpawnRefusal>> + Send + 'a>>
    {
        Box::pin(async { Err("this test does not spawn".to_string().into()) })
    }
}

struct NoThemeWindows;

impl ThemeWindows for NoThemeWindows {
    fn labels(&self) -> Vec<String> {
        Vec::new()
    }
    fn send(&self, _label: &str, _payload: UiSettingsPayload) -> Result<(), String> {
        Err("this test has no webview window".to_string())
    }
}

struct NoSettingsEvents;

struct NoViewEvents;

impl crate::layout::library_view::ViewStateEvents for NoViewEvents {
    fn library_view_updated(
        &self,
        _windows: &[String],
        _notice: &crate::layout::library_view::LibraryViewNotice,
    ) {
    }
    fn library_selection(&self, _selection: &crate::layout::library_view::LibrarySelection) {}
    fn library_collapse(
        &self,
        _windows: &[String],
        _notice: &crate::layout::library_view::LibraryCollapseNotice,
    ) {
    }
    fn agent_presets_collapse(
        &self,
        _windows: &[String],
        _notice: &crate::layout::library_view::AgentPresetsNotice,
    ) {
    }
}

impl SettingsEvents for NoSettingsEvents {
    fn changed(&self, _change: &SettingsSnapshot) {}
    fn theme_default_changed(&self) {}
    fn ui_language_changed(&self) {}
    fn daemon_start_on_launch_changed(&self) {}
    fn zoom_default_changed(&self) {}
}

// The shell's command table with the same subscription-resync adapter as the production one (`OwnedSubs` — passed to the human path's `RouterSubs`).
pub(crate) fn bus_table(state: &LayoutState, client: &Arc<DaemonClient>) -> CommandTable {
    // Does not open writes — this test does not touch settings, and loading does not create a folder that does not exist.
    let settings = Arc::new(SettingsService::load_from_dir(
        &std::env::temp_dir().join("engram-dashboard-no-settings"),
    ));
    let themes = ThemeControl::new(
        Arc::new(EffectiveThemes::new(Arc::clone(&settings), state.clone())),
        Arc::new(NoThemeWindows),
    );
    let light_windows = Arc::new(crate::light_window::LightWindows::new(Arc::new(
        NoBlockPorts,
    )));
    make_table(ShellPorts {
        state: state.clone(),
        subs: Arc::new(OwnedSubs {
            router: client.router.clone(),
            client: Arc::clone(client),
        }),
        events: Arc::new(NoLayoutEvents),
        windows: Arc::new(NoWindows),
        labels: Arc::new(PopupCounter::default()),
        spawner: Arc::new(NoSpawner),
        control: Arc::new(NoWindowControl),
        themes,
        settings,
        settings_events: Arc::new(NoSettingsEvents),
        // A coordinator with no port plugged in — this test does not answer restores.
        restore: Arc::new(crate::state::restore::RestoreCoordinator::new(
            Arc::new(crate::state::restore::RestoreService::new()),
            state.clone(),
            Arc::default(),
            Arc::new(PopupCounter::default()),
        )),
        view_events: Arc::new(NoViewEvents),
        launch_blocks: Arc::new(crate::launch_block::LaunchBlocks::new(
            Arc::default(),
            Arc::new(NoBlockPorts),
            Arc::clone(&light_windows),
            Arc::new(NoBlockPorts),
        )),
        light_windows,
    })
}

// These suites never ask agentPresets.showBlocked — both ports refuse, so a stray call fails loudly instead of opening anything.
struct NoBlockPorts;

impl crate::launch_block::BlockedSource for NoBlockPorts {
    fn launch_blocks<'a>(
        &'a self,
        _agent: &'a str,
    ) -> crate::light_window::PortFuture<
        'a,
        Result<crate::launch_block::DryRun, crate::launch_block::SourceRefusal>,
    > {
        Box::pin(async {
            Err(crate::launch_block::SourceRefusal::Unreachable(
                "no daemon in this harness".into(),
            ))
        })
    }

    fn attachments<'a>(
        &'a self,
        _agent: &'a str,
    ) -> crate::light_window::PortFuture<
        'a,
        Result<crate::launch_block::Attachments, crate::launch_block::SourceRefusal>,
    > {
        Box::pin(async {
            Err(crate::launch_block::SourceRefusal::Unreachable(
                "no daemon in this harness".into(),
            ))
        })
    }
}

impl crate::launch_block::BlockViewPush for NoBlockPorts {
    fn refresh(&self, _label: &str, _view: &crate::launch_block::BlockView) {}
}

impl crate::light_window::LightWindowHost for NoBlockPorts {
    fn require_ui(&self) -> Result<(), String> {
        Err("no UI in this harness".into())
    }
    fn zoom_level(&self, _window: &str) -> i8 {
        0
    }
    fn agent_name(&self, _agent: &str) -> Option<String> {
        None
    }
    fn owner_state(&self, _owner: &str) -> Option<crate::layout::window_ctl::OsWindowState> {
        None
    }
    fn raise_owner(&self, _owner: &str) -> Result<(), String> {
        Err("no windows in this harness".into())
    }
    fn open(&self, _request: &crate::light_window::OpenLightWindow) -> Result<(), String> {
        Err("no windows in this harness".into())
    }
    fn raise<'a>(
        &'a self,
        _label: &'a str,
        _focus: bool,
        _held: crate::light_window::LedgerStep,
    ) -> crate::light_window::PortFuture<'a, bool> {
        Box::pin(async { false })
    }
    fn retitle(&self, _label: &str, _named: crate::light_window::TitleStep) {}
    fn ask_close(&self, _label: &str, _ask: crate::light_window::CloseAsk) {}
    fn destroy(&self, _label: &str, _leaves: crate::light_window::LedgerStep) {}
}

// One shell command the daemon delivers (the shape in which an LLM's `engram layout.setSlotContent …` reaches the shell).
pub(crate) fn bus_request(name: &str, args: serde_json::Value) -> AgentEvent {
    let envelope = CommandEnvelope {
        name: name.to_string(),
        request_id: engram_dashboard_command::RequestId::new(),
        owner: OwnerToken::new("shell"),
        proto_ver: CATALOG_VERSION,
        args,
    };
    AgentEvent::CommandRequest {
        envelope: serde_json::value::to_raw_value(&envelope).expect("envelope serialization"),
    }
}

// The first slot of the `window` active tab.
pub(crate) fn active_slot(state: &LayoutState, window: &str) -> (uuid::Uuid, uuid::Uuid) {
    let mgr = state.0.lock().unwrap();
    let view = mgr.windows[window].active;
    (view, tree::first_slot_id(&mgr.views[&view].layout))
}

// A host where the window build always succeeds — a slot move passes phase B and reaches phase C.
pub(crate) struct OpenWindows;

impl WindowHost for OpenWindows {
    fn can_open(&self) -> bool {
        true
    }
    fn open(&self, _label: &str, _zoom_level: i8) -> Result<(), String> {
        Ok(())
    }
    fn open_at(
        &self,
        _label: &str,
        _at: &WindowPlace,
        _activate: bool,
        _zoom_level: i8,
    ) -> Result<(), String> {
        Ok(())
    }
    fn close(&self, _label: &str) {}
    fn is_open(&self, _label: &str) -> bool {
        true
    }
    fn move_window(&self, _label: &str, _at: &WindowPlace) -> Result<(), MoveFailed> {
        Ok(())
    }
    fn claim_spare(&self) -> Option<SpareClaim> {
        None
    }
    fn committed(&self, _claim: &SpareClaim) {}
    fn release_spare(&self, _claim: &SpareClaim) {}
    fn require_ui(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Records each daemon on / off call in order; every stop answers `outcome`.
pub(crate) struct FakeControl {
    pub(crate) calls: Arc<std::sync::Mutex<Vec<String>>>,
    outcome: StopOutcome,
}

impl FakeControl {
    pub(crate) fn new(outcome: StopOutcome) -> Self {
        Self {
            calls: Arc::default(),
            outcome,
        }
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn note(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }
}

impl DaemonControl for FakeControl {
    fn stop(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome {
        self.note(format!("stop:{plan:?}:{origin:?}"));
        self.outcome
    }

    fn attach_in_background(&self) {
        self.note("attach".into());
    }

    fn end_unpublished(&self) {
        self.note("end_unpublished".into());
    }
}

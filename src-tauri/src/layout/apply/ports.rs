use std::future::Future;
use std::pin::Pin;

use engram_dashboard_protocol::{AgentOutputFormat, ShellKind, TerminalId, TerminalInfo};
use uuid::Uuid;

use crate::layout::manager::{ViewManager, WindowBounds, WindowLabel, WindowTabsSnapshot};
use crate::layout::tab_name::window_title;
use crate::layout::types::{ViewMeta, ViewSnapshot};
use crate::layout::zoom::Zoom;
use crate::terminals::Terminals;

/// Per-window tab bar notice payload (ADR-0057). The frontend reacts only when `label` matches its own window (§7-1) and discards stale notices by `version`. Field names are the wire contract; the frontend reads by these names.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct WindowTabsPayload {
    pub label: String,
    /// That window's persisted identity — main = `main`, popout = UUID. Unlike the label, it is the same window across runs.
    pub window_id: String,
    /// Window number — main = 1, popouts ≥ 2. Does not change while the window entry is in the model. (TRD S26-window-chrome §4-1)
    pub number: u32,
    /// That window's OS title, built from the active tab's visible name and the number. The web does not read it; the shell's notice adapter applies it to the OS window together with `version` (`crate::pc::chrome`). (TRD S26-window-chrome §4-4)
    pub title: String,
    pub tabs: Vec<ViewMeta>,
    pub active: Uuid,
    pub version: u64,
}

impl From<WindowTabsSnapshot> for WindowTabsPayload {
    fn from(s: WindowTabsSnapshot) -> Self {
        let active_name = s
            .tabs
            .iter()
            .find(|meta| meta.id == s.active)
            .map(|meta| meta.name.as_str());
        let title = window_title(active_name, Some(s.number));
        WindowTabsPayload {
            label: s.label,
            window_id: s.window_id,
            number: s.number,
            title,
            tabs: s.tabs,
            active: s.active,
            version: s.version,
        }
    }
}

/// A port that bundles the routing table recompute + firing the unsubscribe of agents no longer visible in any window into one action.
///
/// ★Call convention★: the apply service calls it **while holding the ViewManager lock**; the recompute and the firing must be in one critical section for "compute order = firing order" to hold, or a stale unsubscribe kills an agent re-added in the gap (F1/F2). The ground is the call contract of `output_router::rebuild` (RMW serialization), canonical in that function's comment, not an ADR clause (ADR-0006 has no subscription delta clause). The implementation must be synchronous and non-blocking (no await · network).
///
/// ★The recompute of the usage interest derived from the layout happens here too★: the writes receiving this port are exactly the writes that change slot content · tabs · windows, so every place the interest can change comes here. What that recompute does (in-memory computation · non-blocking nudge · starting a timer task) is within the contract above. (TRD S21 usage-limit-slot §1-7)
///
/// ★So is the comparison that tells a closed terminal★ ([`ViewManager::note_closed_terminals`], which is why the model comes in mutable): every place a terminal can leave the screen comes here too. An implementation calls it and wakes who tells the daemon.
// ADR-0603
pub trait SubscriptionSync: Send + Sync {
    fn resync(&self, mgr: &mut ViewManager);
}

/// The frontend notice port — the production implementation also applies the tab list's `title` to the OS window (`crate::pc::chrome`). ★Called only while not holding the lock★ (ADR-0006). The implementation swallows failures: a lost notice is no reason to revert a layout mutation (the frontend recovers by a read-only pull; the OS title is fixed by that window's next tab notice). (TRD S26-window-chrome §4-4)
pub trait LayoutEvents: Send + Sync {
    fn layout_updated(&self, snapshot: &ViewSnapshot);
    fn window_tabs_updated(&self, tabs: &WindowTabsPayload);
}

/// Where the window port places a window (a new window · the window to move in docking).
///
/// - `pos` = **physical** outer top-left (the unit of `outer_position`; a logical position points at two monitors with one value when scales differ — `state::landing` head). `None` = no position picked.
/// - `size` = **logical** inner size. `None` = no size picked. (TRD S21-slot-docking §3-3 · §3-5)
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPlace {
    pub pos: Option<(i32, i32)>,
    pub size: Option<(f64, f64)>,
}

/// One setter step of the window port, applied in this order (position → size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveStep {
    Position,
    Size,
}

/// The step that could not be applied and its reason (the sentence the OS or runtime gave).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveFailed {
    pub step: MoveStep,
    pub error: String,
}

/// The claim ticket of a hidden prewarm window the window port handed over to one caller. [`WindowHost::claim_spare`] gives it and the caller returns it once with [`WindowHost::committed`] or [`WindowHost::release_spare`] (if `open` · `open_at` of the handed-over window is `Err`, neither is called — the window port already reaped it).
///
/// - `label` = the handed-over window's label; the new window opens with it (no [`LabelSource::next_label`] call).
/// - `generation` = the adoption number drawn anew at every handover. The window port listens only when the ticket matches the current handover in both label and number, so if the same label was handed over again after being taken back, the earlier ticket is stale and a no-op.
// I27
// ADR-0299 (TRD S21-slot-docking §3-9)
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpareClaim {
    pub label: WindowLabel,
    pub generation: u32,
}

/// The OS window host port. ★All called only outside the lock★ — window creation · setters · getters are OS calls, and moving `open` · `record_placement` · `close` · `committed` inside the lock deadlocks right there.
///
/// - `open`: the window build requires the event loop · lock.
/// - `record_placement`: the implementation calls the window getters (OS calls) and then takes the same ViewManager lock to record.
/// - `committed`: the implementation takes the same ViewManager lock and moves the measurements the handed-over window holds into the model.
/// - `close`: when the implementation destroys the OS window, that window's `Destroyed` handler takes **the same ViewManager lock** again (`pc::windows::popout::destroy_window` → `Destroyed` → `cleanup_popup_window` → `state.0.lock()`); a worker thread calling it holding the guard makes destroy wait for the event loop while the event loop waits for the guard. An already closed label is a no-op.
/// - `is_open`: whether the **OS window** is alive, not the model. The two can diverge (the OS window vanished without a close request but the `Destroyed` cleanup has not removed the model entry yet); only this answer filters that moment, and the model re-validation of `insert_tab_into` lets that state pass.
///
/// Pop-out releases the lock once between the window check and the model mutation. No debris remains if the user closes the target window in that gap because a popout's close request first removes the window from the model and tombstones the label in one lock (`pc::windows::popout::close_requested_popup_window`; `window.close` of a window outside the model does the same — `window_ctl::close`). An existing-window target then fails at phase C's `insert_tab_into`, a new-window target at `attach_view_as_new_window`, and both roll back (the slot to move stays at the source). That premise (a popout's close request is not reverted) and its check command are in the `CloseRequested` handler of `pc::run`.
pub trait WindowHost: Send + Sync {
    /// Whether this app can have another window at all — the same answer for the whole run. Where it is false, `open` · `open_at` always refuse and `claim_spare` is `None`. Code that needs a new window asks this before it changes the model ([`new_window_label`](super::windows::new_window_label)).
    // ADR-0558
    fn can_open(&self) -> bool;
    /// `zoom` = what the window's page starts with. If the window's entry in the model gets another one, the caller calls [`Self::apply_zoom`].
    // ADR-0578
    fn open(&self, label: &str, zoom: Zoom) -> Result<(), String>;
    /// Like [`Self::open`] but picks position · activation. `at.pos` absent or overlapping no monitor → the label's default position; `at.size` absent → the default popout size. `activate = false` = create without taking focus. `Err` = the window could not be created, or its picked position could not be applied and the window was reaped; either way no window is up and the caller ends without changing the model.
    fn open_at(
        &self,
        label: &str,
        at: &WindowPlace,
        activate: bool,
        zoom: Zoom,
    ) -> Result<(), String>;
    /// Where a settings window of logical size `size` opens over window `over`, to be given to [`Self::open_at`] · [`Self::move_window`]; `normal` = the normal place `over` has in the model, used when it cannot be seen. Moves nothing. `None` = this host places none (the default), and the window opens as any other.
    // ADR-0587
    fn place_over(
        &self,
        _over: Option<&str>,
        _normal: Option<WindowBounds>,
        _size: (f64, f64),
    ) -> Option<WindowPlace> {
        None
    }
    /// Whether a window at `normal` lies on a monitor at least in part. Default = yes: nothing to rescue.
    // ADR-0587
    fn on_a_monitor(&self, _normal: WindowBounds) -> bool {
        true
    }
    fn close(&self, label: &str);
    fn is_open(&self, label: &str) -> bool;
    /// Moves an up window to `at`: position → size, ★stops at the first failure★ and returns that step. An empty field or a position overlapping no monitor skips that step. Overlap is measured with the size the window will have after moving (`at.size`, else its normal size). A missing window fails the position step. A window in full screen leaves it first, unless both steps are skipped (ADR-0580). For a maximized window the position step unmaximizes: a visible window shows at normal size, a hidden one flickers briefly with `SW_RESTORE` then `SW_HIDE` and stays hidden (tao 0.35.3 `platform_impl/windows/window_state.rs` `apply_diff`; not GUI-verified). On failure the window may be half moved or unmaximized and there is no port to revert it (reuse docking leaves it where it was dropped — [`dock_tab`](super::dock_tab)).
    fn move_window(&self, label: &str, at: &WindowPlace) -> Result<(), MoveFailed>;
    /// Called once after a window opened with `open` · `open_at` enters the model; records its first position in the model (so even a never-dragged window opens there at the next boot). Also called once after reuse docking moves a window (`dock_tab`). Default = does nothing. (TRD S21-storage §6-3)
    fn record_placement(&self, _label: &str) {}
    /// Gives the window the zoom its entry in the model has, as `WindowControl::apply_zoom` — called before `record_placement` for a window whose entry got another zoom than it was opened with. Default = does nothing.
    // ADR-0589
    fn apply_zoom(&self, _label: &str) {}
    /// Asked before opening a window with a new label: a hidden prewarm window handed over to this caller, or `None` (build a new one). `open` · `open_at` of that label then place that window instead of building (same `Err` contract, after reaping it); the window stays hidden outside the model meanwhile. ★Do not call from the main thread★: it waits for a prewarm window being built, and that build runs on the main thread. (TRD S21-slot-docking §3-9)
    fn claim_spare(&self) -> Option<SpareClaim>;
    /// The handed-over window's entry entered the model and its notice was emitted, so it may now draw and show. Called before `record_placement`, and even if that label left the model meanwhile (closing it is the implementation's job). No-op for a stale ticket.
    fn committed(&self, claim: &SpareClaim);
    /// Takes back the handed-over window before the confirm (a rollback that could not insert into the model); it can be handed over again while hidden. No-op for a stale ticket. Rolling back a newly built window is [`Self::close`], which always closes, even for a prewarm window label.
    fn release_spare(&self, claim: &SpareClaim);
    /// Whether a UI exists to put windows in — `Err` = the refusal text (the UI is not open). The real port's `open` · `open_at` · `move_window` · `claim_spare` check it themselves first; a path that would change the model before it reaches one of them asks this at its start.
    // ADR-0447
    fn require_ui(&self) -> Result<(), String>;
}

/// The refusal of everything that needs a second window where [`WindowHost::can_open`] is false.
pub const ONE_WINDOW: &str = "Engram has one window on a phone; no other window can open";

/// The new window label issuing port. ★Monotonic★: reusing a closed label makes a window of that label impossible to create again. Split from `WindowHost` because paths that only close windows (`close_tab` · `close_window`) should not depend on the issuer.
///
/// A new window's first tab is not given a name (it is auto-named); building one from the label form would make the OS title · tab bar show "Popup N" instead of the slot content.
///
/// ★Called only outside the lock★. Do not rely on today's implementation being pure: an implementation touching state inside the lock deadlocks with `Destroyed → cleanup_popup_window → state.0.lock()`. (TRD S26-window-chrome §3-1)
pub trait LabelSource: Send + Sync {
    fn next_label(&self) -> String;
}

/// Agent spawn port — creates a new agent for `cwd` and starts it. ★Awaited with no lock held★ (a daemon round trip).
///
/// The refusal goes out to the caller as is (fail-loud). Reading the reply (which frame is success) is the
/// implementation's job — that is a transport contract this service does not know.
///
/// `choice` = what to start, passed on unchecked: the daemon is the one authority on harness ids (it folds the id and
/// refuses one it does not accept with the unknown-harness wording — ADR-0441); a list of its own here could drift from
/// the daemon's. `None` = not chosen — **the daemon refuses it** (the shell invents no default).
pub trait AgentSpawner: Send + Sync {
    fn spawn_by_cwd<'a>(
        &'a self,
        cwd: String,
        choice: Option<SpawnChoice>,
    ) -> Pin<Box<dyn Future<Output = Result<SpawnedAgent, SpawnRefusal>> + Send + 'a>>;
}

/// The daemon's part of plain terminals in slots. ★Awaited with no lock held★ (a daemon round trip).
// ADR-0603
pub trait TerminalHost: Send + Sync {
    /// The daemon's terminals as this shell last heard them, with the opens under way.
    fn terminals(&self) -> &Terminals;
    /// Opens a new terminal under `id`, which the caller made. `cwd` absent = the user's home. `start` = its shell is started now, and `Ok` also when
    /// that failed: the row then says so; without it the slot that shows it starts it.
    fn open(
        &self,
        id: TerminalId,
        shell: ShellKind,
        cwd: Option<String>,
        start: bool,
    ) -> Pin<Box<dyn Future<Output = Result<TerminalInfo, NotOpened>> + Send + '_>>;
    /// Tells the daemon that this shell shows a terminal that is open already, whatever its state. ★Never opens one★: one that ended meanwhile is
    /// refused. Whether it is gone is the newest list's to say, not the refusal's.
    fn show(
        &self,
        id: TerminalId,
    ) -> Pin<Box<dyn Future<Output = Result<TerminalInfo, NotOpened>> + Send + '_>>;
    /// The connection that takes commands now, by the marker its lists carry ([`crate::terminals::TerminalListView::socket_epoch`]).
    fn link(&self) -> Option<u64>;
    /// Tells the daemon that no slot shows the terminal any more. `Ok` = it accepted that, also for an id it does not know.
    fn close(
        &self,
        id: TerminalId,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>>;
}

/// Why [`TerminalHost`] has no terminal to place.
// ADR-0603
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotOpened {
    /// The daemon refused, or nothing was sent: it opened nothing, or takes the terminal as shown no more than before.
    #[error("{0}")]
    Refused(String),
    /// It was sent and no answer came: the terminal may be open.
    #[error("{0}")]
    NoAnswer(String),
}

/// What a by-cwd spawn starts: the harness id as typed and its mode (`None` = the harness's default).
// ADR-0441
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnChoice {
    pub harness: String,
    pub mode: Option<AgentOutputFormat>,
}

impl SpawnChoice {
    /// The choice a `harness` argument makes — a blank or absent one chooses nothing (the daemon refuses that).
    pub fn of(harness: Option<String>, mode: Option<AgentOutputFormat>) -> Option<Self> {
        harness
            .filter(|word| !word.trim().is_empty())
            .map(|harness| SpawnChoice { harness, mode })
    }
}

/// A started agent. `notices` = the daemon's launch notice rows (`AgentEvent::Spawned.notices`, `[]` when absent),
/// passed on undecoded — the shell does not know the agent types (ADR-0270). `runtime` = the adapter a preparing agent waits
/// for (its status was `Preparing` — no process yet; it starts once the adapter is installed), `None` when it started.
/// `notice_token` · `notices_changed` = the reply's acknowledgement token and changed flag, as received
/// (`Spawned.notice_token` · `notices_changed`).
// ADR-0348
// ADR-0475
// ADR-0491
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnedAgent {
    pub id: String,
    pub notices: Vec<serde_json::Value>,
    pub runtime: Option<engram_dashboard_protocol::RuntimeRef>,
    pub notice_token: Option<String>,
    pub notices_changed: bool,
}

/// Why a spawn-and-place did not end placed. `message` is the whole text (`Display`); the other fields are the
/// structured part a bus answer carries as `args`:
/// - `launch_blocked` = the daemon's `{"reasons": […]}` object, verbatim;
/// - `created_agent_id` = the daemon added this agent to the roster and it did not start — it is asleep and not placed;
/// - `live_agent_id` = a spawn succeeded before the placement failed — this agent runs and is not placed;
/// - `notices` = the rows of that spawn — a reply-recorded spawn (the bus `agent.spawnInto`) recorded them as shown,
///   so they must reach the caller with the failure; a popup-acknowledged one (the Tauri `spawn_into`) carries no
///   token here, so nothing records them and they show again on the next launch (ADR-0491).
///
/// A refusal of the shell's own (validation, placement) has only `message` and, after a spawn, `live_agent_id` and
/// `notices`.
// ADR-0348
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct SpawnRefusal {
    pub message: String,
    pub launch_blocked: Option<serde_json::Map<String, serde_json::Value>>,
    pub created_agent_id: Option<engram_dashboard_protocol::AgentId>,
    pub live_agent_id: Option<String>,
    pub notices: Vec<serde_json::Value>,
}

impl From<String> for SpawnRefusal {
    fn from(message: String) -> Self {
        SpawnRefusal {
            message,
            launch_blocked: None,
            created_agent_id: None,
            live_agent_id: None,
            notices: Vec::new(),
        }
    }
}

//! The launch-block window's shell side: the reasons the shell keeps from each agent's last refused launch
//! made on the screen, the decision of the explicit show request `agentPresets.showBlocked` (bus) · `show_launch_blocked`
//! (the webview's human path), and the one-window-per-agent ledger of the block windows.
//!
//! - **Who writes the reasons**: only the webview's activation carrier (`commands::agent::forward_daemon_command`) through
//!   [`LaunchBlockedReasons::observe`]. An LLM's or the CLI's launch (`agent.spawn` on the daemon bus, the shell bus
//!   `agent.spawnInto`) never passes through it, so it never writes or raises anything here — its refusal stays an error
//!   reply (failure-reporting rule b, ADR-0446).
//! - **Who clears them**: the same carrier, when a later screen launch of that agent starts or is refused for another reason;
//!   and the `lib.rs` agent-list port when the daemon shows the agent running — a refusal of a launch sent before that is
//!   dropped, not kept ([`LaunchBlockedReasons::observe`]).
//! - **Nothing opens by itself**: a refused launch only records; a window opens only on an explicit show request.
//! - **At most one window per agent**: the show requests of one agent run one at a time ([`LaunchBlocks::show`]), so a
//!   second request finds the first one's window and reuses it. The entry leaves on × · Esc and on the window's `Destroyed`
//!   ([`LaunchBlocks::forget_window`]), when a reuse finds its window gone ([`BlockWindowHost::raise`] answers `false` — a fresh
//!   window replaces it), on a [`BlockedShown::NoWindow`] answer (the window is closed), or when its build fails.
//! - **Reasons are codes + args** (PRD R49): the rows go to the window and to the caller as the daemon sent them — the
//!   shell reads none of their fields (ADR-0270 — it does not know the agent crate's row type).
// ADR-0446 · ADR-0348

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use engram_dashboard_base::sync;
use engram_dashboard_protocol::{AgentCommand, AgentEvent};
use serde_json::Value;

use crate::daemon_client::protocol_state::CommandFailure;
use crate::state::placement::MonitorArea;

/// The label prefix of every block window — the `Destroyed` arm and the close invoke recognise a block window by it, and
/// `capabilities/launch-blocked.json` grants these windows their IPC by the same glob (change them together).
pub const BLOCK_LABEL_PREFIX: &str = "launch-blocked-";

/// The page of a block window (`src/pages/LaunchBlockedPage.tsx`, picked in `src/main.tsx` before the app root).
pub const BLOCK_WINDOW_URL: &str = "index.html#/launch-blocked";

/// The event a reused block window receives with its new [`BlockView`] (`LaunchBlockedPage.tsx` listens to it).
pub const EVT_BLOCK_VIEW: &str = "launch-blocked:updated";

/// The logical size of a block window — room for the agent's preset editor (problem list, working folder, presets).
pub const BLOCK_WINDOW_SIZE: (f64, f64) = (420.0, 520.0);

/// The CSS px between the anchoring row and the window.
const ANCHOR_GAP: f64 = 4.0;

pub fn is_block_label(label: &str) -> bool {
    label.starts_with(BLOCK_LABEL_PREFIX)
}

// ── Reasons of the last refused screen launch ────────────────────────────────────────────────

/// What one relayed activation says about its agent.
#[derive(Debug, Clone, PartialEq)]
pub enum LaunchSeen {
    /// The launch was refused with block reasons — the daemon's `launch_blocked.reasons` rows, as received.
    Blocked { agent: String, reasons: Vec<Value> },
    /// The launch started, or the daemon refused it for something other than a block: its last launch has no reasons.
    Cleared { agent: String },
}

/// What an activation relayed for the webview means here — `None` = not an activation, or no agent to key it by (a
/// create refused before it added the agent), or no daemon answer (a local failure: the outcome is unknown, so what is
/// held stays).
/// `Spawn` · `SpawnProfile` carry the agent's id as `profile_id` (one id space — `protocolClient.ts` `spawnProfile`);
/// `SpawnByCwd` names its agent only in the answer.
pub fn launch_seen(
    cmd: &AgentCommand,
    reply: &Result<AgentEvent, CommandFailure>,
) -> Option<LaunchSeen> {
    let asked = match cmd {
        AgentCommand::Spawn { profile_id, .. } | AgentCommand::SpawnProfile { profile_id, .. } => {
            Some(profile_id.to_string())
        }
        AgentCommand::SpawnByCwd { .. } => None,
        _ => return None,
    };
    match reply {
        Ok(AgentEvent::Spawned { agent, .. }) => Some(LaunchSeen::Cleared {
            agent: agent.id.to_string(),
        }),
        // A daemon before ADR-0491 answered `Spawn` with `Ack` once its agent started; the version check refuses such a
        //   daemon now, so the arm only keeps an `Ack` read as a start.
        Ok(AgentEvent::Ack { .. }) => asked.map(|agent| LaunchSeen::Cleared { agent }),
        Ok(_) => None,
        Err(CommandFailure::Daemon {
            launch_blocked,
            created_agent_id,
            ..
        }) => {
            let agent = asked.or_else(|| created_agent_id.map(|id| id.to_string()))?;
            let reasons = launch_blocked
                .as_ref()
                .and_then(|blocked| blocked.get("reasons"))
                .and_then(Value::as_array)
                .filter(|rows| !rows.is_empty())
                .cloned();
            Some(match reasons {
                Some(reasons) => LaunchSeen::Blocked { agent, reasons },
                None => LaunchSeen::Cleared { agent },
            })
        }
        Err(CommandFailure::Local(_)) => None,
    }
}

/// The ids of the agents a live list (the daemon's `AgentListUpdated`, which also carries ended sessions) shows running.
pub fn running_agents(agents: &[engram_dashboard_protocol::AgentInfo]) -> Vec<String> {
    agents
        .iter()
        .filter(|agent| {
            matches!(
                agent.status,
                engram_dashboard_protocol::AgentStatus::Running
            )
        })
        .map(|agent| agent.id.to_string())
        .collect()
}

/// When a screen launch was sent, in the store's count of running clears — taken by [`LaunchBlockedReasons::mark`] as the
/// launch is handed to the connection (`DaemonClient::send_command_on_sent` — not before a wait for the connection to open)
/// and handed back with the reply to [`LaunchBlockedReasons::observe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchMark(u64);

/// Per agent, the block reasons of its last launch made on the screen. Written only by
/// `commands::agent::forward_daemon_command` (module head); cleared by it and by [`Self::forget_started`]; read by
/// [`LaunchBlocks::show`]. Kept in memory until the shell
/// exits — the daemon keeps its own `last_refusal` for the roster summary.
#[derive(Default)]
pub struct LaunchBlockedReasons {
    state: Mutex<ReasonsState>,
}

#[derive(Default)]
struct ReasonsState {
    held: HashMap<String, Vec<Value>>,
    /// How many running clears ([`LaunchBlockedReasons::forget_started`]) have run.
    clears: u64,
    /// agent id → the `clears` count of the last clear that saw it running.
    started_at: HashMap<String, u64>,
}

impl LaunchBlockedReasons {
    pub fn mark(&self) -> LaunchMark {
        LaunchMark(sync::lock(&self.state).clears)
    }

    /// Shows the store what the reply of a screen launch sent at `sent` says. A refusal of a launch sent before the agent was
    /// last seen running is older than that start: it is dropped, or it would bring back what the start cleared.
    pub fn observe(&self, seen: LaunchSeen, sent: LaunchMark) {
        let mut state = sync::lock(&self.state);
        match seen {
            LaunchSeen::Blocked { agent, reasons } => {
                if state
                    .started_at
                    .get(&agent)
                    .is_some_and(|&started| started > sent.0)
                {
                    tracing::debug!(
                        agent = %agent,
                        "launch_block: a refusal older than the agent's last start dropped"
                    );
                } else {
                    state.held.insert(agent, reasons);
                }
            }
            LaunchSeen::Cleared { agent } => {
                state.held.remove(&agent);
            }
        }
    }

    /// Drops the reasons of every agent in `started` — the agents the daemon's live list shows running, whoever started them
    /// (the `lib.rs` agent-list port calls it): a start by an LLM or the CLI also ends what the last screen launch met.
    pub fn forget_started<'a>(&self, started: impl IntoIterator<Item = &'a str>) {
        let mut state = sync::lock(&self.state);
        state.clears += 1;
        let clear = state.clears;
        for agent in started {
            state.held.remove(agent);
            state.started_at.insert(agent.to_owned(), clear);
        }
    }

    pub fn held(&self, agent: &str) -> Option<Vec<Value>> {
        sync::lock(&self.state).held.get(agent).cloned()
    }
}

// ── Ports ──────────────────────────────────────────────────────────────────────────────────

pub type PortFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A daemon read failed — the daemon's own `code` + `args` (`Refused`), or no daemon answer that reads (`Unreachable` ·
/// `Unreadable`).
#[derive(Debug, Clone, PartialEq)]
pub enum SourceRefusal {
    Refused {
        code: String,
        message: String,
        args: Option<serde_json::Map<String, Value>>,
    },
    Unreachable(String),
    Unreadable(String),
}

/// The daemon's `agent.launchBlocks` answer: the rows a start would be refused with now.
#[derive(Debug, Clone, PartialEq)]
pub struct DryRun {
    pub reasons: Vec<Value>,
}

/// What is attached to the agent — two fields of the daemon's `agent.presets` answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Attachments {
    pub name: String,
    /// The library presets attached — `built-in/default` is not among them (it is that answer's `default_preset`).
    pub presets: Vec<String>,
}

/// The daemon reads the decision needs. Real one = `commands::launch_block::DaemonBlockedSource`.
pub trait BlockedSource: Send + Sync {
    /// `agent.launchBlocks {target}` — the launch check without launching (prepares and starts nothing).
    fn launch_blocks<'a>(&'a self, agent: &'a str)
        -> PortFuture<'a, Result<DryRun, SourceRefusal>>;
    /// `agent.presets {target}`.
    fn attachments<'a>(
        &'a self,
        agent: &'a str,
    ) -> PortFuture<'a, Result<Attachments, SourceRefusal>>;
}

/// The row a request is anchored to — its rectangle in CSS px of the calling window's client area
/// (`getBoundingClientRect` of the agent tree row).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct BlockAnchor {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl BlockAnchor {
    /// Outside input (the webview): four finite numbers, the size not negative.
    pub fn checked(self) -> Result<Self, String> {
        let finite = [self.x, self.y, self.w, self.h]
            .iter()
            .all(|v| v.is_finite());
        if finite && self.w >= 0.0 && self.h >= 0.0 {
            Ok(self)
        } else {
            Err(format!(
                "anchor must be four finite numbers with a size not below 0, got {self:?}"
            ))
        }
    }
}

/// One block window to build.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenBlockWindow {
    pub label: String,
    pub agent_name: String,
    /// The anchor and the label of the window it is measured in; `None` = the default place (centred on main).
    pub anchor: Option<(String, BlockAnchor)>,
    /// `true` = a person asked (activated when shown); `false` = an LLM asked — shown without taking the foreground
    /// (ADR-0302 decision 5).
    pub focus: bool,
}

/// The OS-window side. Real one = `commands::launch_block::TauriBlockWindows`.
pub trait BlockWindowHost: Send + Sync {
    /// ADR-0447: `Err` = no UI (its text is the refusal).
    fn require_ui(&self) -> Result<(), String>;
    /// Builds the window hidden and holds it for its first paint. `Err` = no window was left behind.
    fn open(&self, request: &OpenBlockWindow) -> Result<(), String>;
    /// Brings block window `label` forward (`focus` as in [`OpenBlockWindow::focus`]) if it is still open — the OS window
    /// exists and the ledger still holds `label` — and answers whether it did. The check and the raise run where × · Esc
    /// and `Destroyed` run (the main thread), so no close falls between them; `false` = nothing raised — the window is gone, or
    /// the main thread could not be reached (the event loop ended), in which case it may still exist.
    fn raise<'a>(&'a self, label: &'a str, focus: bool) -> PortFuture<'a, bool>;
    /// Destroys block window `label`; a gone label does nothing.
    fn close(&self, label: &str);
    /// Hands an open block window its new content.
    fn refresh(&self, label: &str, view: &BlockView);
}

// ── The show request ───────────────────────────────────────────────────────────────────────

/// What a block window shows — read by its page (`launch_blocked_view`) and pushed on reuse ([`EVT_BLOCK_VIEW`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct BlockView {
    /// Rises with every change of this window's view (taken under the ledger lock) — the page keeps the highest it has seen,
    /// so a late read or two pushes sent in reverse order never show an older list.
    #[ts(type = "number")]
    pub revision: u64,
    pub agent_id: String,
    pub agent_name: String,
    /// The block rows as the daemon sent them (`busTypes.ts` `ProblemRow`).
    #[ts(type = "Array<unknown>")]
    pub reasons: Vec<Value>,
}

/// How a show request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub enum BlockedShown {
    /// A block window was opened.
    Opened,
    /// The agent's block window was already open: its list was replaced and it was brought forward.
    Reused,
    /// Nothing blocks the agent (the dry run found no reason) — nothing opened.
    NotBlocked,
    /// Blocked, but the agent has no library preset attached (only `built-in/default`, or nothing): no window; the
    /// reasons are in the answer and the agent tree row shows them (PRD R61 · SD20).
    NoWindow,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub shown: BlockedShown,
    pub reasons: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShowRefusal {
    /// ADR-0447: no UI — refused before anything is asked or changed.
    NoUi(String),
    /// A daemon read failed — nothing opened.
    Source(SourceRefusal),
    /// The window could not be built — nothing left open.
    NotOpened(String),
}

/// The answer of `show_launch_blocked` — the bus `agentPresets.showBlocked` answer's two fields.
#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ShowBlockedAnswer {
    pub shown: BlockedShown,
    #[ts(type = "Array<unknown>")]
    pub reasons: Vec<Value>,
}

/// The refusal of `show_launch_blocked`: a bus code (as `agentPresets.showBlocked` refuses), the text, and the daemon's args when
/// it refused with some.
#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct ShowBlockedRefusal {
    pub code: String,
    pub message: String,
    #[ts(type = "Record<string, unknown> | null")]
    pub args: Option<serde_json::Map<String, Value>>,
}

/// One mapping of a show refusal to a bus code, for the invoke and the bus command (`layout::commands` builds its error
/// from it).
impl From<ShowRefusal> for ShowBlockedRefusal {
    fn from(refusal: ShowRefusal) -> Self {
        let (code, message, args) = match refusal {
            // ADR-0447: the same code and text as the other show commands with no UI.
            ShowRefusal::NoUi(text) => ("CONFLICT".to_owned(), text, None),
            ShowRefusal::Source(SourceRefusal::Refused {
                code,
                message,
                args,
            }) => {
                let code = if matches!(code.as_str(), "NOT_FOUND" | "CONFLICT") {
                    code
                } else {
                    "INTERNAL".to_owned()
                };
                (code, message, args)
            }
            ShowRefusal::Source(SourceRefusal::Unreachable(why)) => (
                "INTERNAL".to_owned(),
                format!("could not ask the daemon whether the agent is blocked: {why}"),
                None,
            ),
            ShowRefusal::Source(SourceRefusal::Unreadable(why)) => (
                "INTERNAL".to_owned(),
                format!("the daemon's answer did not read: {why}"),
                None,
            ),
            ShowRefusal::NotOpened(why) => (
                "INTERNAL".to_owned(),
                format!("the block window did not open: {why}"),
                None,
            ),
        };
        ShowBlockedRefusal {
            code,
            message,
            args,
        }
    }
}

impl From<Shown> for ShowBlockedAnswer {
    fn from(shown: Shown) -> Self {
        Self {
            shown: shown.shown,
            reasons: shown.reasons,
        }
    }
}

struct BlockEntry {
    label: String,
    view: BlockView,
}

#[derive(Default)]
struct Ledger {
    /// agent id → its block window.
    entries: HashMap<String, BlockEntry>,
    /// The last [`BlockView::revision`] handed out.
    revision: u64,
    /// The last label number handed out — labels are never reused within a run.
    labels: u64,
}

/// The show decision and the block-window ledger — one per shell, shared by the bus table (`LayoutPorts::launch_blocks`),
/// the webview invokes and the `Destroyed` arm.
pub struct LaunchBlocks {
    reasons: Arc<LaunchBlockedReasons>,
    source: Arc<dyn BlockedSource>,
    host: Arc<dyn BlockWindowHost>,
    /// agent id → its show turn ([`Self::show`]). Never pruned — one small entry per distinct id ever asked about (the bus
    /// accepts any UUID, so an id that is not a real agent leaves one too).
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// A leaf lock: no port is called and nothing is awaited under it.
    ledger: Mutex<Ledger>,
}

impl LaunchBlocks {
    pub fn new(
        reasons: Arc<LaunchBlockedReasons>,
        source: Arc<dyn BlockedSource>,
        host: Arc<dyn BlockWindowHost>,
    ) -> Self {
        Self {
            reasons,
            source,
            host,
            turns: Mutex::default(),
            ledger: Mutex::default(),
        }
    }

    /// "Show the launch-block view of `agent` (an id) if it is blocked". The reasons: with its window open, the current verdict
    /// (the daemon's dry run `agent.launchBlocks` — an open window's list is refreshed, never re-shown from what was kept); else
    /// those of its last refused screen launch when the shell holds them; else the dry run. No reason →
    /// [`BlockedShown::NotBlocked`] (an open window's list is emptied); no library preset attached → [`BlockedShown::NoWindow`]
    /// (an open window is closed); else its block window opens, or the open one is reused with these reasons. Takes no reasons
    /// from its caller.
    ///
    /// The requests of one agent run one at a time, each whole — from reading whether its window is open to opening or reusing
    /// it — so no other show changes that agent's window or list meanwhile; only its close (× · Esc, `Destroyed`) can, and the
    /// reuse answers `Reused` only for a window [`BlockWindowHost::raise`] found still open. Requests of different agents run
    /// side by side.
    ///
    /// Never call it on the main thread or block the main thread on it: the reuse awaits a closure posted to the main thread
    /// (`commands::launch_block::TauriBlockWindows::raise`), which would then never run.
    // ADR-0497
    pub async fn show(
        &self,
        agent: &str,
        anchor: Option<(String, BlockAnchor)>,
        focus: bool,
    ) -> Result<Shown, ShowRefusal> {
        // ADR-0447: asked before any daemon read, so a refusal changes nothing.
        self.host.require_ui().map_err(ShowRefusal::NoUi)?;
        let turn = Arc::clone(sync::lock(&self.turns).entry(agent.to_owned()).or_default());
        let _turn = turn.lock().await;
        let open = sync::lock(&self.ledger).entries.contains_key(agent);
        let held = if open { None } else { self.reasons.held(agent) };
        let reasons = match held {
            Some(held) => held,
            None => {
                self.source
                    .launch_blocks(agent)
                    .await
                    .map_err(ShowRefusal::Source)?
                    .reasons
            }
        };
        if reasons.is_empty() {
            if let Some((label, view)) = self.replace_view(agent, None, &reasons) {
                self.host.refresh(&label, &view);
            }
            return Ok(Shown {
                shown: BlockedShown::NotBlocked,
                reasons,
            });
        }
        let attached = self
            .source
            .attachments(agent)
            .await
            .map_err(ShowRefusal::Source)?;
        // PRD R61 · SD20 (the user's decision): never a window for an agent with no library preset — a refusal of such an
        //   agent is about its working folder or command line, and its agent tree row shows it. An emptied window would say
        //   nothing blocks it.
        if attached.presets.is_empty() {
            let label = sync::lock(&self.ledger)
                .entries
                .remove(agent)
                .map(|entry| entry.label);
            if let Some(label) = label {
                self.host.close(&label);
            }
            return Ok(Shown {
                shown: BlockedShown::NoWindow,
                reasons,
            });
        }
        // ADR-0447: the daemon reads took time — the UI may have gone meanwhile.
        self.host.require_ui().map_err(ShowRefusal::NoUi)?;
        if let Some((label, view)) = self.replace_view(agent, Some(&attached.name), &reasons) {
            self.host.refresh(&label, &view);
            if self.host.raise(&label, focus).await {
                return Ok(Shown {
                    shown: BlockedShown::Reused,
                    reasons,
                });
            }
            self.forget_window(&label);
        }
        self.open(agent, attached.name, reasons, anchor, focus)
    }

    /// Gives `agent`'s open window `reasons` (and `agent_name` when given) under a new revision — its label and new view, or
    /// `None` when it has no window open.
    fn replace_view(
        &self,
        agent: &str,
        agent_name: Option<&str>,
        reasons: &[Value],
    ) -> Option<(String, BlockView)> {
        let mut guard = sync::lock(&self.ledger);
        let ledger = &mut *guard;
        let entry = ledger.entries.get_mut(agent)?;
        ledger.revision += 1;
        entry.view.revision = ledger.revision;
        entry.view.reasons = reasons.to_vec();
        if let Some(name) = agent_name {
            entry.view.agent_name = name.to_owned();
        }
        Some((entry.label.clone(), entry.view.clone()))
    }

    /// Opens `agent`'s block window. The entry goes in before the build — the page reads its view (`launch_blocked_view`)
    /// as soon as it loads, which may be before `open` returns — and leaves if the build fails.
    fn open(
        &self,
        agent: &str,
        agent_name: String,
        reasons: Vec<Value>,
        anchor: Option<(String, BlockAnchor)>,
        focus: bool,
    ) -> Result<Shown, ShowRefusal> {
        let label = {
            let mut guard = sync::lock(&self.ledger);
            let ledger = &mut *guard;
            ledger.revision += 1;
            ledger.labels += 1;
            let label = format!("{BLOCK_LABEL_PREFIX}{}", ledger.labels);
            ledger.entries.insert(
                agent.to_owned(),
                BlockEntry {
                    label: label.clone(),
                    view: BlockView {
                        revision: ledger.revision,
                        agent_id: agent.to_owned(),
                        agent_name: agent_name.clone(),
                        reasons: reasons.clone(),
                    },
                },
            );
            label
        };
        let request = OpenBlockWindow {
            label: label.clone(),
            agent_name,
            anchor,
            focus,
        };
        if let Err(why) = self.host.open(&request) {
            self.forget_window(&label);
            return Err(ShowRefusal::NotOpened(why));
        }
        Ok(Shown {
            shown: BlockedShown::Opened,
            reasons,
        })
    }

    /// The content of block window `label` — `None` for a label that is not an open block window.
    pub fn view_of(&self, label: &str) -> Option<BlockView> {
        sync::lock(&self.ledger)
            .entries
            .values()
            .find(|entry| entry.label == label)
            .map(|entry| entry.view.clone())
    }

    /// Drops the entry of block window `label` — its close was asked (`close_launch_blocked`: the OS destroy only posts, so a
    /// show in that gap must open a fresh window, not reuse the dying one), it is gone (`Destroyed`, or found gone by
    /// [`BlockWindowHost::raise`]), or its build failed. A later show of that agent opens a new window under a new label.
    pub fn forget_window(&self, label: &str) {
        sync::lock(&self.ledger)
            .entries
            .retain(|_, entry| entry.label != label);
    }
}

// ── Placement ──────────────────────────────────────────────────────────────────────────────

/// A window's client area in physical px and its scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientFrame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f64,
}

fn usable(m: &MonitorArea) -> bool {
    m.scale.is_finite() && m.scale > 0.0 && m.w > 0 && m.h > 0
}

fn holds(m: &MonitorArea, (x, y): (f64, f64)) -> bool {
    x >= f64::from(m.x)
        && x < f64::from(m.x) + f64::from(m.w)
        && y >= f64::from(m.y)
        && y < f64::from(m.y) + f64::from(m.h)
}

/// The usable monitor holding `point`, else the one nearest to it.
fn nearest(monitors: &[MonitorArea], point: (f64, f64)) -> Option<MonitorArea> {
    let distance = |m: &MonitorArea| {
        let dx = (f64::from(m.x) - point.0)
            .max(point.0 - (f64::from(m.x) + f64::from(m.w)))
            .max(0.0);
        let dy = (f64::from(m.y) - point.1)
            .max(point.1 - (f64::from(m.y) + f64::from(m.h)))
            .max(0.0);
        dx * dx + dy * dy
    };
    let usable = monitors.iter().filter(|m| usable(m));
    usable
        .clone()
        .find(|m| holds(m, point))
        .or_else(|| usable.min_by(|a, b| distance(a).total_cmp(&distance(b))))
        .copied()
}

/// The physical top-left of a block window of logical `size`, always inside a monitor (`None` = no usable monitor known — the
/// builder's own place stands).
/// - With a usable `frame` and an `anchor`: on the monitor of the row's own rectangle (nearest if none holds it), right of the
///   row, or left of it when that monitor has no room on the right; top aligned with the row.
/// - With a usable `frame` and no anchor: centred on the frame.
/// - With no usable frame — none given, a minimized window (its client area reads about (-32000, -32000) and 0×0) or one no
///   monitor holds: centred on `primary` (else the first usable monitor), and the anchor is dropped with its frame.
/// The anchor unfolds with the frame's scale; the window is sized with its monitor's scale, so a row on a monitor with another
/// DPI than the frame's is still met. Last, the window is clamped into its monitor — a huge but finite anchor lands at an edge.
pub fn place_block_window(
    anchor: Option<BlockAnchor>,
    frame: Option<ClientFrame>,
    monitors: &[MonitorArea],
    primary: Option<MonitorArea>,
    size: (f64, f64),
) -> Option<(i32, i32)> {
    let frame = frame.filter(|f| {
        let centre = (
            f64::from(f.x) + f64::from(f.w) / 2.0,
            f64::from(f.y) + f64::from(f.h) / 2.0,
        );
        f.w > 0
            && f.h > 0
            && f.scale.is_finite()
            && f.scale > 0.0
            && monitors.iter().any(|m| usable(m) && holds(m, centre))
    });
    let (monitor, at) = match frame {
        Some(f) => {
            let s = f.scale;
            match anchor {
                Some(a) => {
                    let left = f64::from(f.x) + a.x * s;
                    let right = f64::from(f.x) + (a.x + a.w) * s;
                    let top = f64::from(f.y) + a.y * s;
                    let m = nearest(monitors, ((left + right) / 2.0, top + a.h * s / 2.0))?;
                    let pw = size.0 * m.scale;
                    let gap = ANCHOR_GAP * s;
                    let x = if right + gap + pw <= f64::from(m.x) + f64::from(m.w) {
                        right + gap
                    } else {
                        left - gap - pw
                    };
                    (m, (x, top))
                }
                None => {
                    let centre = (
                        f64::from(f.x) + f64::from(f.w) / 2.0,
                        f64::from(f.y) + f64::from(f.h) / 2.0,
                    );
                    let m = nearest(monitors, centre)?;
                    let at = (
                        centre.0 - size.0 * m.scale / 2.0,
                        centre.1 - size.1 * m.scale / 2.0,
                    );
                    (m, at)
                }
            }
        }
        None => {
            let m = primary
                .filter(usable)
                .or_else(|| monitors.iter().find(|m| usable(m)).copied())?;
            let at = (
                f64::from(m.x) + (f64::from(m.w) - size.0 * m.scale) / 2.0,
                f64::from(m.y) + (f64::from(m.h) - size.1 * m.scale) / 2.0,
            );
            (m, at)
        }
    };
    let (pw, ph) = (size.0 * monitor.scale, size.1 * monitor.scale);
    let (left, top) = (f64::from(monitor.x), f64::from(monitor.y));
    let x = at.0.min(left + f64::from(monitor.w) - pw).max(left);
    let y = at.1.min(top + f64::from(monitor.h) - ph).max(top);
    Some((x.round() as i32, y.round() as i32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_protocol::{AgentId, RequestId};
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn row(code: &str) -> Value {
        json!({ "kind": "broken", "item": "team/a.yaml", "via": [], "code": code, "args": {} })
    }

    // ── launch_seen · the store ──

    fn spawn_profile(agent: AgentId) -> AgentCommand {
        AgentCommand::SpawnProfile {
            profile_id: agent,
            resume: false,
            request_id: RequestId::new(),
        }
    }

    fn refused(
        reasons: Option<Vec<Value>>,
        created: Option<AgentId>,
    ) -> Result<AgentEvent, CommandFailure> {
        Err(CommandFailure::Daemon {
            message: "refused".into(),
            launch_blocked: reasons
                .map(|rows| json!({ "reasons": rows }).as_object().cloned().unwrap()),
            created_agent_id: created,
        })
    }

    #[test]
    fn a_refused_activation_is_seen_as_blocked_with_its_rows_and_a_start_as_cleared() {
        let agent = AgentId::new_v4();
        let id = agent.to_string();
        assert_eq!(
            launch_seen(
                &spawn_profile(agent),
                &refused(Some(vec![row("yaml-syntax")]), None)
            ),
            Some(LaunchSeen::Blocked {
                agent: id.clone(),
                reasons: vec![row("yaml-syntax")]
            })
        );
        let spawn = AgentCommand::Spawn {
            profile_id: agent,
            request_id: RequestId::new(),
        };
        assert_eq!(
            launch_seen(
                &spawn,
                &Ok(AgentEvent::Ack {
                    request_id: RequestId::new()
                })
            ),
            Some(LaunchSeen::Cleared { agent: id.clone() })
        );
        // ADR-0491: `Spawn` answers `Spawned` — a start too.
        assert_eq!(
            launch_seen(
                &spawn,
                &Ok(AgentEvent::Spawned {
                    request_id: RequestId::new(),
                    agent: crate::daemon_client::test_support::wire_agent(agent, "a"),
                    notices: None,
                    notice_token: Some("t-1".into()),
                    notices_changed: true,
                })
            ),
            Some(LaunchSeen::Cleared { agent: id.clone() })
        );
        // A refusal for another cause: the last launch has no block reasons.
        assert_eq!(
            launch_seen(&spawn_profile(agent), &refused(None, None)),
            Some(LaunchSeen::Cleared { agent: id.clone() })
        );
        assert_eq!(
            launch_seen(&spawn_profile(agent), &refused(Some(vec![]), None)),
            Some(LaunchSeen::Cleared { agent: id })
        );
    }

    #[test]
    fn no_daemon_answer_a_create_with_no_agent_and_other_commands_are_not_seen() {
        let agent = AgentId::new_v4();
        assert_eq!(
            launch_seen(
                &spawn_profile(agent),
                &Err(CommandFailure::Local("not connected".into()))
            ),
            None
        );
        let by_cwd = AgentCommand::SpawnByCwd {
            cwd: "C:/p".into(),
            backend: None,
            request_id: RequestId::new(),
            delivery: engram_dashboard_protocol::SpawnDelivery::PopupAcknowledged,
        };
        assert_eq!(
            launch_seen(&by_cwd, &refused(Some(vec![row("x")]), None)),
            None
        );
        let created = AgentId::new_v4();
        assert_eq!(
            launch_seen(&by_cwd, &refused(Some(vec![row("x")]), Some(created))),
            Some(LaunchSeen::Blocked {
                agent: created.to_string(),
                reasons: vec![row("x")]
            })
        );
        let kill = AgentCommand::Kill {
            agent_id: agent,
            request_id: RequestId::new(),
        };
        assert_eq!(
            launch_seen(&kill, &refused(Some(vec![row("x")]), None)),
            None
        );
    }

    #[test]
    fn the_store_keeps_an_agents_last_block_until_it_is_cleared_and_leaves_others_alone() {
        let store = LaunchBlockedReasons::default();
        store.observe(
            LaunchSeen::Blocked {
                agent: "a".into(),
                reasons: vec![row("one")],
            },
            store.mark(),
        );
        store.observe(
            LaunchSeen::Blocked {
                agent: "b".into(),
                reasons: vec![row("two")],
            },
            store.mark(),
        );
        store.observe(
            LaunchSeen::Blocked {
                agent: "a".into(),
                reasons: vec![row("three")],
            },
            store.mark(),
        );
        assert_eq!(store.held("a"), Some(vec![row("three")]));
        store.observe(LaunchSeen::Cleared { agent: "a".into() }, store.mark());
        assert_eq!(store.held("a"), None);
        assert_eq!(store.held("b"), Some(vec![row("two")]));
    }

    // ── The show decision ──

    #[derive(Default)]
    struct Source {
        dry: Mutex<HashMap<String, Vec<Value>>>,
        presets: Mutex<HashMap<String, Vec<String>>>,
        refuse: Mutex<Option<SourceRefusal>>,
        asked: Mutex<Vec<String>>,
    }

    impl BlockedSource for Source {
        fn launch_blocks<'a>(
            &'a self,
            agent: &'a str,
        ) -> PortFuture<'a, Result<DryRun, SourceRefusal>> {
            Box::pin(async move {
                sync::lock(&self.asked).push(format!("launchBlocks {agent}"));
                if let Some(refusal) = sync::lock(&self.refuse).clone() {
                    return Err(refusal);
                }
                Ok(DryRun {
                    reasons: sync::lock(&self.dry)
                        .get(agent)
                        .cloned()
                        .unwrap_or_default(),
                })
            })
        }

        fn attachments<'a>(
            &'a self,
            agent: &'a str,
        ) -> PortFuture<'a, Result<Attachments, SourceRefusal>> {
            Box::pin(async move {
                sync::lock(&self.asked).push(format!("presets {agent}"));
                Ok(Attachments {
                    name: format!("name-of-{agent}"),
                    presets: sync::lock(&self.presets)
                        .get(agent)
                        .cloned()
                        .unwrap_or_default(),
                })
            })
        }
    }

    #[derive(Default)]
    struct Host {
        no_ui: AtomicBool,
        fail_open: AtomicBool,
        /// `raise` finds the window gone — × · Esc or `Destroyed` came first.
        gone_on_raise: AtomicBool,
        opened: Mutex<Vec<OpenBlockWindow>>,
        raised: Mutex<Vec<(String, bool)>>,
        refreshed: Mutex<Vec<(String, BlockView)>>,
        closed: Mutex<Vec<String>>,
    }

    impl BlockWindowHost for Host {
        fn require_ui(&self) -> Result<(), String> {
            if self.no_ui.load(Ordering::SeqCst) {
                Err("no UI".into())
            } else {
                Ok(())
            }
        }
        fn open(&self, request: &OpenBlockWindow) -> Result<(), String> {
            if self.fail_open.load(Ordering::SeqCst) {
                return Err("build failed".into());
            }
            sync::lock(&self.opened).push(request.clone());
            Ok(())
        }
        fn raise<'a>(&'a self, label: &'a str, focus: bool) -> PortFuture<'a, bool> {
            sync::lock(&self.raised).push((label.to_owned(), focus));
            let raised = !self.gone_on_raise.load(Ordering::SeqCst);
            Box::pin(async move { raised })
        }
        fn close(&self, label: &str) {
            sync::lock(&self.closed).push(label.to_owned());
        }
        fn refresh(&self, label: &str, view: &BlockView) {
            sync::lock(&self.refreshed).push((label.to_owned(), view.clone()));
        }
    }

    struct World {
        reasons: Arc<LaunchBlockedReasons>,
        source: Arc<Source>,
        host: Arc<Host>,
        blocks: LaunchBlocks,
    }

    fn world() -> World {
        let reasons = Arc::new(LaunchBlockedReasons::default());
        let source = Arc::new(Source::default());
        let host = Arc::new(Host::default());
        let blocks = LaunchBlocks::new(
            Arc::clone(&reasons),
            Arc::clone(&source) as Arc<dyn BlockedSource>,
            Arc::clone(&host) as Arc<dyn BlockWindowHost>,
        );
        World {
            reasons,
            source,
            host,
            blocks,
        }
    }

    impl World {
        fn attach(&self, agent: &str) {
            sync::lock(&self.source.presets).insert(agent.into(), vec!["team/review.yaml".into()]);
        }
        fn hold(&self, agent: &str, reasons: Vec<Value>) {
            self.reasons.observe(
                LaunchSeen::Blocked {
                    agent: agent.into(),
                    reasons,
                },
                self.reasons.mark(),
            );
        }
        fn asked(&self) -> Vec<String> {
            sync::lock(&self.source.asked).clone()
        }
        fn opened(&self) -> Vec<OpenBlockWindow> {
            sync::lock(&self.host.opened).clone()
        }
    }

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn held_reasons_of_the_last_screen_launch_open_the_window_without_a_dry_run() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("yaml-syntax")]);
        sync::lock(&w.source.dry).insert("a".into(), vec![row("other")]);

        let shown = run(w.blocks.show("a", None, true)).unwrap();

        assert_eq!(shown.shown, BlockedShown::Opened);
        assert_eq!(shown.reasons, vec![row("yaml-syntax")]);
        assert_eq!(
            w.asked(),
            vec!["presets a"],
            "no dry run while reasons are held"
        );
        let opened = w.opened();
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].agent_name, "name-of-a");
        assert!(opened[0].focus);
        assert!(is_block_label(&opened[0].label));
        let view = w.blocks.view_of(&opened[0].label).unwrap();
        assert_eq!(
            (
                view.agent_id.as_str(),
                view.agent_name.as_str(),
                view.reasons
            ),
            ("a", "name-of-a", vec![row("yaml-syntax")])
        );
    }

    #[test]
    fn without_held_reasons_the_dry_run_decides() {
        let w = world();
        w.attach("a");
        sync::lock(&w.source.dry).insert("a".into(), vec![row("command-line-too-long")]);

        let shown = run(w.blocks.show("a", None, false)).unwrap();

        assert_eq!(shown.shown, BlockedShown::Opened);
        assert_eq!(shown.reasons, vec![row("command-line-too-long")]);
        assert_eq!(w.asked(), vec!["launchBlocks a", "presets a"]);
        assert!(
            !w.opened()[0].focus,
            "an LLM's request does not take the foreground"
        );
    }

    #[test]
    fn a_dry_run_with_no_reason_answers_not_blocked_and_opens_nothing() {
        let w = world();
        w.attach("a");

        let shown = run(w.blocks.show("a", None, true)).unwrap();

        assert_eq!(shown.shown, BlockedShown::NotBlocked);
        assert!(shown.reasons.is_empty());
        assert_eq!(w.asked(), vec!["launchBlocks a"]);
        assert!(w.opened().is_empty());
    }

    // PRD R61 · SD20: an agent with no library preset (only built-in/default, or nothing) never gets the window.
    #[test]
    fn a_blocked_agent_with_no_library_preset_gets_its_reasons_but_no_window() {
        let w = world();
        w.hold("a", vec![row("working-folder-missing")]);

        let shown = run(w.blocks.show("a", None, true)).unwrap();

        assert_eq!(shown.shown, BlockedShown::NoWindow);
        assert_eq!(shown.reasons, vec![row("working-folder-missing")]);
        assert!(w.opened().is_empty());
    }

    // ADR-0447
    #[test]
    fn with_no_ui_the_request_is_refused_before_anything_is_asked_or_opened() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("x")]);
        w.host.no_ui.store(true, Ordering::SeqCst);

        assert_eq!(
            run(w.blocks.show("a", None, true)),
            Err(ShowRefusal::NoUi("no UI".into()))
        );
        assert!(w.asked().is_empty());
        assert!(w.opened().is_empty());
        assert_eq!(w.reasons.held("a"), Some(vec![row("x")]), "nothing changed");
    }

    #[test]
    fn a_daemon_refusal_of_the_read_is_the_answer_and_nothing_opens() {
        let w = world();
        let refusal = SourceRefusal::Refused {
            code: "NOT_FOUND".into(),
            message: "no such agent".into(),
            args: None,
        };
        *sync::lock(&w.source.refuse) = Some(refusal.clone());

        assert_eq!(
            run(w.blocks.show("a", None, true)),
            Err(ShowRefusal::Source(refusal))
        );
        assert!(w.opened().is_empty());
    }

    // TRD §1-7 ②: an open window's list is refreshed from the current verdict (the dry run), never re-shown from held rows.
    #[test]
    fn a_second_request_for_the_same_agent_reuses_its_window_with_the_current_verdict() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("one")]);
        run(w.blocks.show("a", None, true)).unwrap();
        let first_revision = w.blocks.view_of(&w.opened()[0].label).unwrap().revision;
        sync::lock(&w.source.dry).insert("a".into(), vec![row("two")]);

        let shown = run(w.blocks.show("a", None, false)).unwrap();
        assert!(
            w.asked().contains(&"launchBlocks a".to_owned()),
            "the open window asks the current verdict"
        );

        assert_eq!(shown.shown, BlockedShown::Reused);
        let opened = w.opened();
        assert_eq!(opened.len(), 1, "at most one window per agent");
        let label = opened[0].label.clone();
        assert_eq!(
            sync::lock(&w.host.raised).clone(),
            vec![(label.clone(), false)]
        );
        let refreshed = sync::lock(&w.host.refreshed).clone();
        assert_eq!(refreshed.len(), 1);
        assert_eq!(refreshed[0].0, label);
        assert_eq!(refreshed[0].1.reasons, vec![row("two")]);
        assert_eq!(w.blocks.view_of(&label).unwrap().reasons, vec![row("two")]);
        assert!(
            refreshed[0].1.revision > first_revision,
            "a newer view carries a higher revision"
        );
    }

    #[test]
    fn an_open_window_whose_agent_is_no_longer_blocked_is_emptied_and_the_answer_is_not_blocked() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("one")]);
        run(w.blocks.show("a", None, true)).unwrap();
        let label = w.opened()[0].label.clone();

        let shown = run(w.blocks.show("a", None, true)).unwrap();

        assert_eq!(shown.shown, BlockedShown::NotBlocked);
        assert_eq!(
            w.blocks.view_of(&label).unwrap().reasons,
            Vec::<Value>::new()
        );
        let refreshed = sync::lock(&w.host.refreshed).clone();
        assert_eq!(refreshed.len(), 1);
        assert!(refreshed[0].1.reasons.is_empty());
        assert!(
            sync::lock(&w.host.raised).is_empty(),
            "nothing to raise for"
        );
    }

    #[test]
    fn a_running_agent_in_the_live_list_ends_its_held_reasons_whoever_started_it() {
        use engram_dashboard_protocol::{AgentInfo, AgentStatus};
        let store = LaunchBlockedReasons::default();
        let (running, ended) = (AgentId::new_v4(), AgentId::new_v4());
        for agent in [running, ended] {
            store.observe(
                LaunchSeen::Blocked {
                    agent: agent.to_string(),
                    reasons: vec![row("x")],
                },
                store.mark(),
            );
        }
        let info = |id: AgentId, status: AgentStatus| AgentInfo {
            status,
            ..crate::daemon_client::test_support::wire_agent(id, "n")
        };
        let live = [
            info(running, AgentStatus::Running),
            info(ended, AgentStatus::Exited { code: Some(1) }),
        ];
        store.forget_started(running_agents(&live).iter().map(String::as_str));
        assert_eq!(store.held(&running.to_string()), None);
        assert_eq!(store.held(&ended.to_string()), Some(vec![row("x")]));
    }

    #[test]
    fn two_agents_get_two_windows() {
        let w = world();
        for agent in ["a", "b"] {
            w.attach(agent);
            w.hold(agent, vec![row("x")]);
            assert_eq!(
                run(w.blocks.show(agent, None, true)).unwrap().shown,
                BlockedShown::Opened
            );
        }
        let opened = w.opened();
        assert_eq!(opened.len(), 2);
        assert_ne!(opened[0].label, opened[1].label);
    }

    #[test]
    fn a_destroyed_window_leaves_the_ledger_and_the_next_request_opens_a_new_one() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("x")]);
        run(w.blocks.show("a", None, true)).unwrap();
        let first = w.opened()[0].label.clone();

        w.blocks.forget_window(&first);

        assert_eq!(w.blocks.view_of(&first), None);
        assert_eq!(
            run(w.blocks.show("a", None, true)).unwrap().shown,
            BlockedShown::Opened
        );
        let opened = w.opened();
        assert_eq!(opened.len(), 2);
        assert_ne!(opened[1].label, first, "a label is never reused");
    }

    #[test]
    fn a_failed_build_leaves_no_entry_behind() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("x")]);
        w.host.fail_open.store(true, Ordering::SeqCst);

        assert_eq!(
            run(w.blocks.show("a", None, true)),
            Err(ShowRefusal::NotOpened("build failed".into()))
        );

        w.host.fail_open.store(false, Ordering::SeqCst);
        assert_eq!(
            run(w.blocks.show("a", None, true)).unwrap().shown,
            BlockedShown::Opened,
            "the failed build's entry would have made this a reuse of a window that never opened"
        );
    }

    #[test]
    fn the_anchor_is_handed_to_the_window_with_its_frame_label() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("x")]);
        let anchor = BlockAnchor {
            x: 10.0,
            y: 120.0,
            w: 200.0,
            h: 24.0,
        };
        run(w.blocks.show("a", Some(("main".into(), anchor)), true)).unwrap();
        assert_eq!(w.opened()[0].anchor, Some(("main".into(), anchor)));
    }

    #[test]
    fn an_anchor_with_a_non_finite_or_negative_value_is_refused() {
        let ok = BlockAnchor {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        assert!(ok.checked().is_ok());
        assert!(BlockAnchor { x: f64::NAN, ..ok }.checked().is_err());
        assert!(BlockAnchor { w: -1.0, ..ok }.checked().is_err());
        assert!(BlockAnchor {
            y: f64::INFINITY,
            ..ok
        }
        .checked()
        .is_err());
    }

    // ── Refusal codes ──

    #[test]
    fn a_refusal_maps_to_the_bus_code_the_show_commands_use() {
        let parts = ShowBlockedRefusal::from(ShowRefusal::NoUi("ui".into()));
        assert_eq!(
            (parts.code.as_str(), parts.message.as_str()),
            ("CONFLICT", "ui")
        );

        let args = json!({ "code": "library-unavailable" })
            .as_object()
            .cloned();
        for (daemon, outer) in [
            ("NOT_FOUND", "NOT_FOUND"),
            ("CONFLICT", "CONFLICT"),
            ("TIMEOUT", "INTERNAL"),
        ] {
            let parts = ShowBlockedRefusal::from(ShowRefusal::Source(SourceRefusal::Refused {
                code: daemon.into(),
                message: "m".into(),
                args: args.clone(),
            }));
            assert_eq!(parts.code, outer, "{daemon}");
            assert_eq!(parts.args, args, "the daemon's args pass through");
        }
        for refusal in [
            ShowRefusal::Source(SourceRefusal::Unreachable("down".into())),
            ShowRefusal::Source(SourceRefusal::Unreadable("bad".into())),
            ShowRefusal::NotOpened("no".into()),
        ] {
            assert_eq!(ShowBlockedRefusal::from(refusal).code, "INTERNAL");
        }
    }

    // ── Placement ──

    fn monitor(x: i32, y: i32, w: u32, h: u32, scale: f64) -> MonitorArea {
        MonitorArea { x, y, w, h, scale }
    }

    const FRAME: ClientFrame = ClientFrame {
        x: 100,
        y: 50,
        w: 1200,
        h: 800,
        scale: 1.0,
    };
    const SIZE: (f64, f64) = BLOCK_WINDOW_SIZE;

    fn screen() -> MonitorArea {
        monitor(0, 0, 1920, 1080, 1.0)
    }

    fn row_at(x: f64, y: f64, w: f64) -> BlockAnchor {
        BlockAnchor { x, y, w, h: 24.0 }
    }

    #[test]
    fn an_anchored_window_sits_right_of_the_row_top_aligned() {
        let at = place_block_window(
            Some(row_at(0.0, 200.0, 250.0)),
            Some(FRAME),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((100 + 250 + 4, 50 + 200)));
    }

    #[test]
    fn an_anchored_window_with_no_room_on_the_right_goes_left_of_the_row() {
        let frame = ClientFrame {
            x: 1000,
            w: 800,
            ..FRAME
        };
        let at = place_block_window(
            Some(row_at(500.0, 0.0, 200.0)),
            Some(frame),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((1000 + 500 - 4 - 420, 50)));
    }

    // A row ending at the monitor's right edge: the monitor is the row's own, so the window flips left and stays on screen.
    #[test]
    fn a_row_ending_at_the_monitors_right_edge_flips_the_window_left_on_that_monitor() {
        let frame = ClientFrame {
            x: 0,
            y: 0,
            w: 1920,
            h: 1040,
            scale: 1.0,
        };
        let at = place_block_window(
            Some(row_at(1700.0, 300.0, 218.0)),
            Some(frame),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((1700 - 4 - 420, 300)));
    }

    #[test]
    fn without_an_anchor_the_window_is_centred_on_the_frame() {
        let at = place_block_window(None, Some(FRAME), &[screen()], None, SIZE);
        assert_eq!(at, Some((100 + 600 - 210, 50 + 400 - 260)));
    }

    // DPI: the anchor is unfolded with the frame's scale, the window is sized with the scale of the monitor it lands on.
    #[test]
    fn the_anchor_uses_the_frames_scale_and_the_size_the_landing_monitors() {
        let frame = ClientFrame {
            scale: 1.5,
            ..FRAME
        };
        let monitors = [
            monitor(0, 0, 1920, 1080, 1.5),
            monitor(1920, 0, 1920, 1080, 1.0),
        ];
        let at = place_block_window(
            Some(row_at(0.0, 100.0, 200.0)),
            Some(frame),
            &monitors,
            None,
            SIZE,
        );
        assert_eq!(at, Some((100 + 306, 50 + 150)));

        let frame = ClientFrame {
            scale: 2.0,
            ..FRAME
        };
        let (_, y) = place_block_window(
            Some(row_at(0.0, 950.0, 200.0)),
            Some(frame),
            &[monitor(0, 0, 3840, 2160, 2.0)],
            None,
            SIZE,
        )
        .unwrap();
        assert_eq!(y, 2160 - 1040);
    }

    // A minimized main reads about (-32000, -32000) and 0×0: treated as no frame — centred on the primary monitor, on screen.
    #[test]
    fn a_minimized_or_unheld_frame_centres_the_window_on_the_primary_monitor() {
        let primary = monitor(1920, 0, 2560, 1440, 1.0);
        let monitors = [screen(), primary];
        let centred = Some((1920 + (2560 - 420) / 2, (1440 - 520) / 2));
        let minimized = ClientFrame {
            x: -32000,
            y: -32000,
            w: 0,
            h: 0,
            scale: 1.0,
        };
        let anchor = Some(row_at(10.0, 10.0, 100.0));
        assert_eq!(
            place_block_window(anchor, Some(minimized), &monitors, Some(primary), SIZE),
            centred
        );
        let unheld = ClientFrame {
            x: -32000,
            y: -32000,
            ..FRAME
        };
        assert_eq!(
            place_block_window(None, Some(unheld), &monitors, Some(primary), SIZE),
            centred
        );
        assert_eq!(
            place_block_window(None, None, &monitors, Some(primary), SIZE),
            centred
        );
        // No primary known: the first usable monitor.
        assert_eq!(
            place_block_window(None, None, &monitors, None, SIZE),
            Some(((1920 - 420) / 2, (1080 - 520) / 2))
        );
        assert_eq!(place_block_window(None, None, &[], None, SIZE), None);
    }

    #[test]
    fn a_huge_but_finite_anchor_is_clamped_into_the_nearest_monitor() {
        let at = place_block_window(
            Some(row_at(1.0e7, 1.0e7, 10.0)),
            Some(FRAME),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((1920 - 420, 1080 - 520)));
        let frame = ClientFrame {
            x: 0,
            y: 10,
            w: 100,
            h: 100,
            scale: 1.0,
        };
        assert_eq!(
            place_block_window(
                None,
                Some(frame),
                &[monitor(0, 0, 1000, 1000, 1.0)],
                None,
                SIZE
            ),
            Some((0, 0))
        );
    }

    #[test]
    fn a_refusal_sent_before_the_agents_last_start_does_not_bring_its_reasons_back() {
        let store = LaunchBlockedReasons::default();
        let before = store.mark();
        store.forget_started(["a"]);
        store.observe(
            LaunchSeen::Blocked {
                agent: "a".into(),
                reasons: vec![row("old")],
            },
            before,
        );
        assert_eq!(store.held("a"), None, "older than the start");

        // Another agent's start does not touch this one; a launch sent after the start is kept.
        let after = store.mark();
        store.forget_started(["b"]);
        store.observe(
            LaunchSeen::Blocked {
                agent: "a".into(),
                reasons: vec![row("new")],
            },
            after,
        );
        assert_eq!(store.held("a"), Some(vec![row("new")]));
    }

    #[test]
    fn a_blocked_agent_with_no_library_preset_closes_its_open_window() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("one")]);
        run(w.blocks.show("a", None, true)).unwrap();
        let label = w.opened()[0].label.clone();
        sync::lock(&w.source.presets).remove("a");
        sync::lock(&w.source.dry).insert("a".into(), vec![row("folder")]);

        let shown = run(w.blocks.show("a", None, true)).unwrap();

        assert_eq!(shown.shown, BlockedShown::NoWindow);
        assert_eq!(shown.reasons, vec![row("folder")]);
        assert_eq!(w.blocks.view_of(&label), None, "its entry left");
        assert_eq!(sync::lock(&w.host.closed).clone(), vec![label]);
        assert!(
            sync::lock(&w.host.refreshed).is_empty(),
            "closed, not emptied"
        );
    }

    // × · Esc or `Destroyed` after the show read the open window and before its raise: no `Reused` for a gone window.
    #[test]
    fn a_window_the_reuse_raise_finds_gone_is_replaced_by_a_fresh_one() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("one")]);
        run(w.blocks.show("a", None, true)).unwrap();
        let first = w.opened()[0].label.clone();
        w.host.gone_on_raise.store(true, Ordering::SeqCst);
        sync::lock(&w.source.dry).insert("a".into(), vec![row("two")]);

        let shown = run(w.blocks.show("a", None, true)).unwrap();

        assert_eq!(shown.shown, BlockedShown::Opened);
        assert_eq!(shown.reasons, vec![row("two")]);
        let labels: Vec<String> = w
            .opened()
            .into_iter()
            .map(|request| request.label)
            .collect();
        let second = format!("{BLOCK_LABEL_PREFIX}2");
        assert_eq!(labels, vec![first.clone(), second.clone()]);
        assert_eq!(
            sync::lock(&w.host.raised).clone(),
            vec![(first.clone(), true)]
        );
        assert_eq!(w.blocks.view_of(&first), None);
        assert_eq!(w.blocks.view_of(&second).unwrap().reasons, vec![row("two")]);
    }

    /// A source whose first read of a gated agent signals `entered`, then waits for the test's release.
    #[derive(Default)]
    struct GatedSource {
        inner: Source,
        entered: tokio::sync::Notify,
        gates: Mutex<HashMap<String, tokio::sync::oneshot::Receiver<()>>>,
    }

    impl GatedSource {
        fn gate(&self, agent: &str) -> tokio::sync::oneshot::Sender<()> {
            let (release, gate) = tokio::sync::oneshot::channel();
            sync::lock(&self.gates).insert(agent.into(), gate);
            release
        }

        async fn pass(&self, agent: &str) {
            let gate = sync::lock(&self.gates).remove(agent);
            if let Some(release) = gate {
                self.entered.notify_one();
                release.await.unwrap();
            }
        }
    }

    impl BlockedSource for GatedSource {
        fn launch_blocks<'a>(
            &'a self,
            agent: &'a str,
        ) -> PortFuture<'a, Result<DryRun, SourceRefusal>> {
            Box::pin(async move {
                self.pass(agent).await;
                self.inner.launch_blocks(agent).await
            })
        }

        fn attachments<'a>(
            &'a self,
            agent: &'a str,
        ) -> PortFuture<'a, Result<Attachments, SourceRefusal>> {
            Box::pin(async move {
                self.pass(agent).await;
                self.inner.attachments(agent).await
            })
        }
    }

    struct GatedWorld {
        reasons: Arc<LaunchBlockedReasons>,
        source: Arc<GatedSource>,
        host: Arc<Host>,
        blocks: Arc<LaunchBlocks>,
    }

    fn gated_world() -> GatedWorld {
        let reasons = Arc::new(LaunchBlockedReasons::default());
        let source = Arc::new(GatedSource::default());
        let host = Arc::new(Host::default());
        let blocks = Arc::new(LaunchBlocks::new(
            Arc::clone(&reasons),
            Arc::clone(&source) as Arc<dyn BlockedSource>,
            Arc::clone(&host) as Arc<dyn BlockWindowHost>,
        ));
        GatedWorld {
            reasons,
            source,
            host,
            blocks,
        }
    }

    impl GatedWorld {
        fn attach(&self, agent: &str) {
            sync::lock(&self.source.inner.presets).insert(agent.into(), vec!["team/p.yaml".into()]);
        }
        fn hold(&self, agent: &str, reasons: Vec<Value>) {
            self.reasons.observe(
                LaunchSeen::Blocked {
                    agent: agent.into(),
                    reasons,
                },
                self.reasons.mark(),
            );
        }
        fn spawn_show(
            &self,
            agent: &'static str,
            focus: bool,
        ) -> tokio::task::JoinHandle<Result<Shown, ShowRefusal>> {
            let blocks = Arc::clone(&self.blocks);
            tokio::spawn(async move { blocks.show(agent, None, focus).await })
        }
    }

    /// Yields to the other tasks of the current-thread runtime until `done` holds (a bounded number of turns).
    async fn settle(what: &str, done: impl Fn() -> bool) {
        for _ in 0..10_000 {
            if done() {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("not reached: {what}");
    }

    #[test]
    fn two_shows_of_one_agent_at_once_open_one_window_and_the_second_reuses_it_with_the_current_list(
    ) {
        let w = gated_world();
        w.attach("a");
        w.hold("a", vec![row("one")]);
        sync::lock(&w.source.inner.dry).insert("a".into(), vec![row("two")]);
        let release = w.source.gate("a");
        run(async {
            let first = w.spawn_show("a", true);
            // The first holds its turn and waits in its attachments read (held reasons — no dry run).
            w.source.entered.notified().await;
            let second = w.spawn_show("a", false);
            let turn = Arc::clone(&sync::lock(&w.blocks.turns)["a"]);
            // The map, the first, this test and the second: the second has its turn handle and waits on it.
            settle("the second waits for the first's turn", || {
                Arc::strong_count(&turn) == 4
            })
            .await;
            assert!(sync::lock(&w.host.opened).is_empty(), "nothing built yet");
            release.send(()).unwrap();

            let first = first.await.unwrap().unwrap();
            let second = second.await.unwrap().unwrap();
            assert_eq!(first.shown, BlockedShown::Opened);
            assert_eq!(first.reasons, vec![row("one")]);
            assert_eq!(second.shown, BlockedShown::Reused);
            assert_eq!(
                second.reasons,
                vec![row("two")],
                "the open window's current verdict"
            );
        });
        let opened = sync::lock(&w.host.opened).clone();
        assert_eq!(opened.len(), 1, "one window");
        assert_eq!(
            w.blocks.view_of(&opened[0].label).unwrap().reasons,
            vec![row("two")],
            "the panel shows what the second answered"
        );
        let refreshed = sync::lock(&w.host.refreshed).clone();
        assert_eq!(refreshed.last().unwrap().1.reasons, vec![row("two")]);
        assert_eq!(
            sync::lock(&w.host.raised).clone(),
            vec![(opened[0].label.clone(), false)]
        );
    }

    #[test]
    fn one_agents_slow_show_does_not_hold_up_another_agents() {
        let w = gated_world();
        w.attach("a");
        w.attach("b");
        sync::lock(&w.source.inner.dry).insert("a".into(), vec![row("x")]);
        w.hold("b", vec![row("y")]);
        let release = w.source.gate("a");
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(async {
                let slow = w.spawn_show("a", true);
                // a's show waits in its dry run.
                w.source.entered.notified().await;
                // Hang guard only: a show of b held behind a's turn would never end.
                let other = tokio::time::timeout(
                    std::time::Duration::from_secs(10),
                    w.blocks.show("b", None, true),
                )
                .await
                .expect("b's show is not held up by a's")
                .unwrap();
                assert_eq!(other.shown, BlockedShown::Opened);
                assert!(!slow.is_finished(), "a's show still waits");
                release.send(()).unwrap();
                assert_eq!(slow.await.unwrap().unwrap().shown, BlockedShown::Opened);
            });
        assert_eq!(sync::lock(&w.host.opened).len(), 2);
    }
}

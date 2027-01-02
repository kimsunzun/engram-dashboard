//! The launch-block window's shell side: the reasons the shell keeps from each agent's last refused launch
//! made on the screen, the decision of the explicit show request `agentPresets.showBlocked` (bus) · `show_launch_blocked`
//! (the webview's human path), and what each block window shows. The window itself is a light window (`crate::light_window`): one
//! per agent, opened, brought forward and closed there.
//!
//! - **Who writes the reasons**: only the webview's activation carrier (`commands::agent::forward_daemon_command`) through
//!   [`LaunchBlockedReasons::observe`]. An LLM's or the CLI's launch (`agent.spawn` on the daemon bus, the shell bus
//!   `agent.spawnInto`) never passes through it, so it never writes or raises anything here — its refusal stays an error
//!   reply (failure-reporting rule b, ADR-0446).
//! - **Who clears them**: the same carrier, when a later screen launch of that agent starts or is refused for another reason;
//!   and the `shell` agent-list port when the daemon shows the agent running — a refusal of a launch sent before that is
//!   dropped, not kept ([`LaunchBlockedReasons::observe`]).
//! - **What they are for**: the person's request that follows the refusal at once shows what was just refused, without waiting for a second check
//!   ([`LaunchBlockedReasons::take`]). They go with it, and no other request sees them: what blocked a start then says nothing about one now.
//! - **Nothing opens by itself**: a refused launch only records; a window opens only on an explicit show request.
//! - **Reasons are codes + args** (PRD R49): the rows go to the window and to the caller as the daemon sent them — the
//!   shell reads none of their fields (ADR-0270 — it does not know the agent crate's row type).
// ADR-0446 · ADR-0348

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use engram_dashboard_base::sync;
use engram_dashboard_protocol::{AgentCommand, AgentEvent};
use serde_json::Value;

use crate::daemon_client::protocol_state::CommandFailure;
use crate::light_window::{Asker, LightShown, LightTurn, LightWindowKey, LightWindows, PortFuture};

/// The event a reused block window receives with its new [`BlockView`] (`LaunchBlockedPage.tsx` listens to it).
pub const EVT_BLOCK_VIEW: &str = "launch-blocked:updated";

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
/// launch is handed to the connection (`DaemonClient::send_command_marked` — not before a wait for the connection to open)
/// and handed back with the reply to [`LaunchBlockedReasons::observe`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchMark(u64);

/// Per agent, the block reasons of its last launch made on the screen. Written only by
/// `commands::agent::forward_daemon_command` (module head); cleared by it, by [`Self::forget_started`]
/// and by the request that takes them. The daemon keeps its own `last_refusal` for the roster summary.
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
    /// (the `shell` agent-list port calls it): a start by an LLM or the CLI also ends what the last screen launch met.
    pub fn forget_started<'a>(&self, started: impl IntoIterator<Item = &'a str>) {
        let mut state = sync::lock(&self.state);
        state.clears += 1;
        let clear = state.clears;
        for agent in started {
            state.held.remove(agent);
            state.started_at.insert(agent.to_owned(), clear);
        }
    }

    /// The reasons of `agent`'s refused launch, for the one request of the person that follows it.
    fn take(&self, agent: &str) -> Option<Vec<Value>> {
        sync::lock(&self.state).held.remove(agent)
    }

    #[cfg(test)]
    pub fn held(&self, agent: &str) -> Option<Vec<Value>> {
        sync::lock(&self.state).held.get(agent).cloned()
    }
}

// ── Ports ──────────────────────────────────────────────────────────────────────────────────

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
    /// The library presets attached — the default preset is not among them (it is that answer's `default_preset`).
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

/// Hands an open block window its new content ([`EVT_BLOCK_VIEW`]). Real one = `commands::launch_block::TauriBlockViewPush`.
pub trait BlockViewPush: Send + Sync {
    fn refresh(&self, label: &str, view: &BlockView);
}

// ── The show request ───────────────────────────────────────────────────────────────────────

/// What a block window shows — read by its page (`launch_blocked_view`) and pushed on reuse ([`EVT_BLOCK_VIEW`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct BlockView {
    /// Rises with every change of a view (taken under the views lock) — the page keeps the highest it has seen,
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
    /// Blocked, but the agent has no library preset attached (only the Default slot, or nothing): no window; the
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

/// One mapping of a show refusal to a bus code, for the invoke and the bus command (`crate::bus` builds its error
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

impl ShowBlockedRefusal {
    pub fn invalid(message: String) -> Self {
        Self {
            code: "INVALID_ARGUMENT".to_owned(),
            message,
            args: None,
        }
    }
}

/// The agent a webview asks about, spelled as the daemon spells ids.
pub fn asked_agent(agent_id: &str) -> Result<String, ShowBlockedRefusal> {
    uuid::Uuid::parse_str(agent_id.trim())
        .map(|agent| agent.to_string())
        .map_err(|_| {
            ShowBlockedRefusal::invalid(format!(
                "agent_id must be an agent id (a UUID), got {agent_id:?}"
            ))
        })
}

impl From<Shown> for ShowBlockedAnswer {
    fn from(shown: Shown) -> Self {
        Self {
            shown: shown.shown,
            reasons: shown.reasons,
        }
    }
}

#[derive(Default)]
struct Views {
    /// agent id → what its window shows. Stays after the window closed; the next show writes it anew.
    by_agent: HashMap<String, BlockView>,
    /// The last [`BlockView::revision`] handed out.
    revision: u64,
}

/// The show decision and what the block windows show — one per shell, shared by the bus table (`ShellPorts::launch_blocks`) and
/// the webview invokes.
pub struct LaunchBlocks {
    reasons: Arc<LaunchBlockedReasons>,
    source: Arc<dyn BlockedSource>,
    windows: Arc<LightWindows>,
    push: Arc<dyn BlockViewPush>,
    /// A leaf lock: no port is called and nothing is awaited under it.
    views: Mutex<Views>,
}

impl LaunchBlocks {
    pub fn new(
        reasons: Arc<LaunchBlockedReasons>,
        source: Arc<dyn BlockedSource>,
        windows: Arc<LightWindows>,
        push: Arc<dyn BlockViewPush>,
    ) -> Self {
        Self {
            reasons,
            source,
            windows,
            push,
            views: Mutex::default(),
        }
    }

    /// "Show the launch-block view of `agent` (an id) if it is blocked". The reasons: what a start would be refused with now (the daemon's dry
    /// run `agent.launchBlocks`). ★Only a person's request ([`Asker::focus`]) with no window open takes those of the launch refused just before it★: the
    /// agent tree, its one caller, asks at once after a refused launch. No reason →
    /// [`BlockedShown::NotBlocked`] (an open window's list is emptied); no library preset attached → [`BlockedShown::NoWindow`]
    /// (an open window is asked to close); else its block window opens, or the open one is reused with these reasons. Takes no reasons
    /// from its caller.
    ///
    /// The requests of one agent run one at a time, each whole — from reading whether its window is open to opening or reusing
    /// it ([`LightWindows::turn`]). Never on the main thread ([`LightTurn::show`]).
    // ADR-0497
    pub async fn show(&self, agent: &str, asker: &Asker) -> Result<Shown, ShowRefusal> {
        // ADR-0447: asked before any daemon read, so a refusal changes nothing.
        self.windows.require_ui().map_err(ShowRefusal::NoUi)?;
        let turn = self
            .windows
            .turn(LightWindowKey::LaunchBlocked(agent.to_owned()))
            .await;
        let just_refused = if asker.focus {
            self.reasons.take(agent)
        } else {
            None
        };
        let just_refused = just_refused.filter(|_| turn.label().is_none());
        let reasons = self.or_dry_run(agent, just_refused).await?;
        if reasons.is_empty() {
            self.refresh_open(&turn, agent, None, &reasons);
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
            turn.close();
            return Ok(Shown {
                shown: BlockedShown::NoWindow,
                reasons,
            });
        }
        // ADR-0447: the daemon reads took time — the UI may have gone meanwhile.
        self.windows.require_ui().map_err(ShowRefusal::NoUi)?;
        if !self.refresh_open(&turn, agent, Some(&attached.name), &reasons) {
            // Before the build: the page reads it as soon as it loads.
            self.write_view(agent, Some(&attached.name), &reasons);
        }
        match turn.show(&attached.name, asker).await {
            Ok(show) => Ok(Shown {
                shown: match show.shown {
                    LightShown::Opened => BlockedShown::Opened,
                    LightShown::Reused => BlockedShown::Reused,
                },
                reasons,
            }),
            Err(why) => Err(ShowRefusal::NotOpened(why)),
        }
    }

    /// The decision of [`Self::show`] for an app with one window, whose page shows the reasons in a dialog of its own: [`BlockedShown::Opened`]
    /// = there is something to show and the caller shows it. No window is asked for and the ledger stays as it is. Only a person's request comes here.
    // ADR-0551
    pub async fn show_in_page(&self, agent: &str) -> Result<Shown, ShowRefusal> {
        let reasons = self.or_dry_run(agent, self.reasons.take(agent)).await?;
        let shown = if reasons.is_empty() {
            BlockedShown::NotBlocked
        } else {
            let attached = self
                .source
                .attachments(agent)
                .await
                .map_err(ShowRefusal::Source)?;
            // PRD R61 · SD20, as in `show`.
            if attached.presets.is_empty() {
                BlockedShown::NoWindow
            } else {
                BlockedShown::Opened
            }
        };
        Ok(Shown { shown, reasons })
    }

    /// `just_refused`, or what a start would be refused with now.
    async fn or_dry_run(
        &self,
        agent: &str,
        just_refused: Option<Vec<Value>>,
    ) -> Result<Vec<Value>, ShowRefusal> {
        match just_refused {
            Some(reasons) => Ok(reasons),
            None => Ok(self
                .source
                .launch_blocks(agent)
                .await
                .map_err(ShowRefusal::Source)?
                .reasons),
        }
    }

    /// Gives `agent`'s open window `reasons` (and `agent_name` when given) — `false` when it has no window open.
    fn refresh_open(
        &self,
        turn: &LightTurn<'_>,
        agent: &str,
        agent_name: Option<&str>,
        reasons: &[Value],
    ) -> bool {
        let Some(label) = turn.label() else {
            return false;
        };
        let view = self.write_view(agent, agent_name, reasons);
        self.push.refresh(&label, &view);
        true
    }

    /// Writes what `agent`'s window shows, under a new revision; no `agent_name` keeps the one there.
    fn write_view(&self, agent: &str, agent_name: Option<&str>, reasons: &[Value]) -> BlockView {
        let mut guard = sync::lock(&self.views);
        let views = &mut *guard;
        views.revision += 1;
        let view = views
            .by_agent
            .entry(agent.to_owned())
            .or_insert_with(|| BlockView {
                revision: 0,
                agent_id: agent.to_owned(),
                agent_name: String::new(),
                reasons: Vec::new(),
            });
        view.revision = views.revision;
        view.reasons = reasons.to_vec();
        if let Some(name) = agent_name {
            view.agent_name = name.to_owned();
        }
        view.clone()
    }

    /// The content of block window `label` — `None` for a label that is not an open block window.
    pub fn view_of(&self, label: &str) -> Option<BlockView> {
        match self.windows.view_of(label)?.key {
            LightWindowKey::LaunchBlocked(agent) => {
                sync::lock(&self.views).by_agent.get(&agent).cloned()
            }
            LightWindowKey::AgentPresets(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::light_window::testing::FakeHost;
    use crate::light_window::{BlockAnchor, LightWindowHost, OpenLightWindow};
    use engram_dashboard_protocol::{AgentId, RequestId};
    use serde_json::json;
    use std::future::Future;
    use std::sync::atomic::Ordering;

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
            launch: None,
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
            unless_working: false,
            epoch: None,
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
    struct Pushed(Mutex<Vec<(String, BlockView)>>);

    impl BlockViewPush for Pushed {
        fn refresh(&self, label: &str, view: &BlockView) {
            sync::lock(&self.0).push((label.to_owned(), view.clone()));
        }
    }

    fn asked(focus: bool) -> Asker {
        Asker {
            focus,
            ..Asker::default()
        }
    }

    struct World {
        reasons: Arc<LaunchBlockedReasons>,
        source: Arc<Source>,
        host: Arc<FakeHost>,
        pushed: Arc<Pushed>,
        windows: Arc<LightWindows>,
        blocks: LaunchBlocks,
    }

    fn world() -> World {
        let reasons = Arc::new(LaunchBlockedReasons::default());
        let source = Arc::new(Source::default());
        let host = Arc::new(FakeHost::default());
        let pushed = Arc::new(Pushed::default());
        let windows = Arc::new(LightWindows::new(
            Arc::clone(&host) as Arc<dyn LightWindowHost>
        ));
        let blocks = LaunchBlocks::new(
            Arc::clone(&reasons),
            Arc::clone(&source) as Arc<dyn BlockedSource>,
            Arc::clone(&windows),
            Arc::clone(&pushed) as Arc<dyn BlockViewPush>,
        );
        World {
            reasons,
            source,
            host,
            pushed,
            windows,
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
        fn opened(&self) -> Vec<OpenLightWindow> {
            sync::lock(&self.host.opened).clone()
        }
    }

    fn run<T>(future: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(future)
    }

    // T-374 (4): what was refused then may be repaired by now.
    #[test]
    fn an_agents_request_answers_what_a_start_would_meet_now_whatever_was_refused_before() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("yaml-syntax")]);

        let shown = run(w.blocks.show("a", &asked(false))).unwrap();
        assert_eq!(shown.shown, BlockedShown::NotBlocked);
        assert!(shown.reasons.is_empty());
        assert!(w.opened().is_empty());

        sync::lock(&w.source.dry).insert("a".into(), vec![row("other")]);
        let shown = run(w.blocks.show("a", &asked(false))).unwrap();
        assert_eq!(shown.shown, BlockedShown::Opened);
        assert_eq!(shown.reasons, vec![row("other")]);
    }

    #[test]
    fn the_reasons_of_a_refused_launch_answer_one_request_of_the_person() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("yaml-syntax")]);
        run(w.blocks.show("a", &asked(true))).unwrap();
        w.windows.forget(&w.opened()[0].label);
        assert_eq!(
            run(w.blocks.show("a", &asked(true))).unwrap().shown,
            BlockedShown::NotBlocked
        );

        // With its window open they are not shown, and are not left for a later request either.
        sync::lock(&w.source.dry).insert("a".into(), vec![row("other")]);
        run(w.blocks.show("a", &asked(true))).unwrap();
        w.hold("a", vec![row("yaml-syntax")]);
        run(w.blocks.show("a", &asked(true))).unwrap();
        assert_eq!(w.reasons.held("a"), None);
    }

    #[test]
    fn a_persons_request_after_a_refused_launch_opens_the_window_with_its_reasons_without_a_dry_run(
    ) {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("yaml-syntax")]);
        sync::lock(&w.source.dry).insert("a".into(), vec![row("other")]);

        let shown = run(w.blocks.show("a", &asked(true))).unwrap();

        assert_eq!(shown.shown, BlockedShown::Opened);
        assert_eq!(shown.reasons, vec![row("yaml-syntax")]);
        assert_eq!(
            w.asked(),
            vec!["presets a"],
            "no dry run while reasons are held"
        );
        let opened = w.opened();
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].name, "name-of-a");
        assert!(opened[0].focus);
        assert_eq!(opened[0].key, LightWindowKey::LaunchBlocked("a".into()));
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

        let shown = run(w.blocks.show("a", &asked(false))).unwrap();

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

        let shown = run(w.blocks.show("a", &asked(true))).unwrap();

        assert_eq!(shown.shown, BlockedShown::NotBlocked);
        assert!(shown.reasons.is_empty());
        assert_eq!(w.asked(), vec!["launchBlocks a"]);
        assert!(w.opened().is_empty());
    }

    // ADR-0551: a phone's page shows them itself.
    #[test]
    fn asked_for_the_page_the_reasons_are_answered_and_no_window_is_touched() {
        let w = world();
        w.host.no_ui.store(true, Ordering::SeqCst);
        w.attach("a");
        w.hold("a", vec![row("yaml-syntax")]);
        sync::lock(&w.source.dry).insert("a".into(), vec![row("other")]);

        // The reasons of the refused launch, then what a start would meet now.
        for reason in ["yaml-syntax", "other"] {
            let shown = run(w.blocks.show_in_page("a")).unwrap();
            assert_eq!(shown.shown, BlockedShown::Opened);
            assert_eq!(shown.reasons, vec![row(reason)]);
        }
        assert!(w.opened().is_empty());

        w.attach("not-blocked");
        let shown = run(w.blocks.show_in_page("not-blocked")).unwrap();
        assert_eq!(shown.shown, BlockedShown::NotBlocked);

        w.hold("no-preset", vec![row("working-folder-missing")]);
        let shown = run(w.blocks.show_in_page("no-preset")).unwrap();
        assert_eq!(shown.shown, BlockedShown::NoWindow);
        assert_eq!(shown.reasons, vec![row("working-folder-missing")]);
    }

    // PRD R61 · SD20: an agent with no library preset (only the Default slot, or nothing) never gets the window.
    #[test]
    fn a_blocked_agent_with_no_library_preset_gets_its_reasons_but_no_window() {
        let w = world();
        w.hold("a", vec![row("working-folder-missing")]);

        let shown = run(w.blocks.show("a", &asked(true))).unwrap();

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
            run(w.blocks.show("a", &asked(true))),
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
            run(w.blocks.show("a", &asked(true))),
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
        run(w.blocks.show("a", &asked(true))).unwrap();
        let first_revision = w.blocks.view_of(&w.opened()[0].label).unwrap().revision;
        sync::lock(&w.source.dry).insert("a".into(), vec![row("two")]);

        let shown = run(w.blocks.show("a", &asked(false))).unwrap();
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
        let refreshed = sync::lock(&w.pushed.0).clone();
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
        run(w.blocks.show("a", &asked(true))).unwrap();
        let label = w.opened()[0].label.clone();

        let shown = run(w.blocks.show("a", &asked(true))).unwrap();

        assert_eq!(shown.shown, BlockedShown::NotBlocked);
        assert_eq!(
            w.blocks.view_of(&label).unwrap().reasons,
            Vec::<Value>::new()
        );
        let refreshed = sync::lock(&w.pushed.0).clone();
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
                run(w.blocks.show(agent, &asked(true))).unwrap().shown,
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
        sync::lock(&w.source.dry).insert("a".into(), vec![row("x")]);
        run(w.blocks.show("a", &asked(true))).unwrap();
        let first = w.opened()[0].label.clone();

        w.windows.forget(&first);

        assert_eq!(w.blocks.view_of(&first), None);
        assert_eq!(
            run(w.blocks.show("a", &asked(true))).unwrap().shown,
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
        sync::lock(&w.source.dry).insert("a".into(), vec![row("x")]);
        w.host.fail_open.store(true, Ordering::SeqCst);

        assert_eq!(
            run(w.blocks.show("a", &asked(true))),
            Err(ShowRefusal::NotOpened("build failed".into()))
        );

        w.host.fail_open.store(false, Ordering::SeqCst);
        assert_eq!(
            run(w.blocks.show("a", &asked(true))).unwrap().shown,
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
        let asker = Asker {
            window: Some("main".into()),
            anchor: Some(anchor),
            focus: true,
        };
        run(w.blocks.show("a", &asker)).unwrap();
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
        run(w.blocks.show("a", &asked(true))).unwrap();
        let label = w.opened()[0].label.clone();
        sync::lock(&w.source.presets).remove("a");
        sync::lock(&w.source.dry).insert("a".into(), vec![row("folder")]);

        let shown = run(w.blocks.show("a", &asked(true))).unwrap();

        assert_eq!(shown.shown, BlockedShown::NoWindow);
        assert_eq!(shown.reasons, vec![row("folder")]);
        let closing = w.windows.view_of(&label).unwrap().closing;
        assert!(closing.is_some(), "it closes when its page has settled");
        assert_eq!(
            sync::lock(&w.host.asked_close).clone(),
            vec![(label.clone(), closing.unwrap())]
        );
        assert!(sync::lock(&w.pushed.0).is_empty(), "closed, not emptied");

        w.windows.settle_close(&label, closing.unwrap().ask, true);
        assert_eq!(w.blocks.view_of(&label), None, "its entry left");
        assert_eq!(sync::lock(&w.host.destroyed).clone(), vec![label]);
    }

    // × · Esc or `Destroyed` after the show read the open window and before its raise: no `Reused` for a gone window.
    #[test]
    fn a_window_the_reuse_raise_finds_gone_is_replaced_by_a_fresh_one() {
        let w = world();
        w.attach("a");
        w.hold("a", vec![row("one")]);
        run(w.blocks.show("a", &asked(true))).unwrap();
        let first = w.opened()[0].label.clone();
        w.host.gone_on_raise.store(true, Ordering::SeqCst);
        sync::lock(&w.source.dry).insert("a".into(), vec![row("two")]);

        let shown = run(w.blocks.show("a", &asked(true))).unwrap();

        assert_eq!(shown.shown, BlockedShown::Opened);
        assert_eq!(shown.reasons, vec![row("two")]);
        let labels: Vec<String> = w
            .opened()
            .into_iter()
            .map(|request| request.label)
            .collect();
        assert_eq!(labels.len(), 2);
        let second = labels[1].clone();
        assert_eq!(labels[0], first);
        assert_ne!(second, first, "a label is never reused");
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
        host: Arc<FakeHost>,
        pushed: Arc<Pushed>,
        windows: Arc<LightWindows>,
        blocks: Arc<LaunchBlocks>,
    }

    fn gated_world() -> GatedWorld {
        let reasons = Arc::new(LaunchBlockedReasons::default());
        let source = Arc::new(GatedSource::default());
        let host = Arc::new(FakeHost::default());
        let pushed = Arc::new(Pushed::default());
        let windows = Arc::new(LightWindows::new(
            Arc::clone(&host) as Arc<dyn LightWindowHost>
        ));
        let blocks = Arc::new(LaunchBlocks::new(
            Arc::clone(&reasons),
            Arc::clone(&source) as Arc<dyn BlockedSource>,
            Arc::clone(&windows),
            Arc::clone(&pushed) as Arc<dyn BlockViewPush>,
        ));
        GatedWorld {
            reasons,
            source,
            host,
            pushed,
            windows,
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
            tokio::spawn(async move { blocks.show(agent, &asked(focus)).await })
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
            let turn = w
                .windows
                .turn_handle(&LightWindowKey::LaunchBlocked("a".into()));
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
        let refreshed = sync::lock(&w.pushed.0).clone();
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
                    w.blocks.show("b", &asked(true)),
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

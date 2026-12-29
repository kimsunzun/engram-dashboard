//! The ACP link against the fake ACP agent (`src/bin/fake_acp`): real processes, and a hand-driven clock for the handshake
//!   budget and the cancel timeline. Every real-time limit is a hang guard ([`GUARD`]); a rule that must wait for the test
//!   waits on a gate file the test creates. A "did not happen" assertion stands at a checkpoint: the link state read under its
//!   lock, or an event the pump can only have mapped after the step in question.
//! The fake is found with `locate_bin` (unit tests get no `CARGO_BIN_EXE_*`); `cargo test` builds it with the integration
//!   tests (`required-features = ["test-support"]`, turned on by the self-dev-dependency).
// ADR-0475

#[path = "../../tests/support/fake_acp.rs"]
mod fake;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_base::time::ManualClock;
use serde_json::{json, Value};

use self::fake::*;
use super::link::{
    adapter_reaped, open, terminal_teardown, AcpLaunch, AcpLink, ChatLaunch, LinkPorts,
    McpAttachWatch, McpHttp, Phase, State, INTERNAL_ERROR,
};
use super::map::{classify_turn, InputTokens, UsageCost, MAX_PROMPT_CALLS};
use super::schema::RequestPermissionRequest;
use super::session::ACP_HANDSHAKE_BUDGET;
use super::sweep::LaunchRoles;
use super::turn::{FirstTurnEvidence, RESTART_AFTER};
use super::worker::LinkGuest;
use super::MARKER;
use crate::backend::{HarnessCallError, InputEncoder};
use crate::inputs_pending::InputsPendingTable;
use crate::launch::{
    notice_text, Notice, ACP_INSTRUCTIONS_DEFERRED, ACP_NO_SYSTEM_PROMPT,
    ACP_RESUMED_WITHOUT_HISTORY,
};
use crate::manager::{AgentManager, StopCondition, StopOutcome};
use crate::output_core::{DoorSignal, OutputCore, QueuedWiring, TurnWiring};
use crate::persistence::FileProfileStore;
use crate::profile::ProfileRegistry;
use crate::queued_input::QueuedInputs;
use crate::session::AgentSession;
use crate::session_id::SessionId;
use crate::session_tracker::{SessionTracker, TrackerConfig};
use crate::transport::{AgentTransport, LinkResolution};
use crate::turn::TurnObservations;
use crate::types::{
    AgentId, AgentInfo, AgentStatus, BackendCaps, CommandSpec, DropCause, InputEvent, InputOrigin,
    ModelCaps, OutputEvent, OutputFrame, OutputPayload, OutputSink, QueuedInputEvent, SessionCaps,
    SinkError, SinkId, StatusSink, ToolOutcome, TurnInput, TurnOutcome, TOKEN_ENV,
};
use crate::usage::UsageObservation;

/// Hang guard for one awaited condition.
const GUARD: Duration = Duration::from_secs(20);

/// A folder of its own per test (script, record, gates), removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("engram-acp-link-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Default)]
struct Status {
    statuses: Mutex<Vec<AgentStatus>>,
    turn_ended: AtomicUsize,
}

impl StatusSink for Status {
    fn status_changed(&self, _id: AgentId, status: AgentStatus, _epoch: u32) {
        self.statuses.lock().unwrap().push(status);
    }
    fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    fn turn_ended(&self, _id: AgentId, _epoch: u32) {
        self.turn_ended.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Events(Mutex<Vec<OutputEvent>>);

impl OutputSink for Events {
    fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
        if let OutputPayload::Event(event) = frame.payload {
            self.0.lock().unwrap().push(event.clone());
        }
        Ok(())
    }
    fn sink_id(&self) -> SinkId {
        SinkId::nil()
    }
}

/// The attach port double: answers `bind`, and records every nonce it was asked about. `on_bind` runs before a `true`
///   answer — a test's way to make something happen between the binding check and the ready switch.
#[derive(Default)]
struct Attach {
    bind: AtomicBool,
    asked: Mutex<Vec<String>>,
    on_bind: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
}

impl McpAttachWatch for Attach {
    fn bound(&self, _agent: AgentId, _epoch: u32, attach: &str) -> bool {
        self.asked.lock().unwrap().push(attach.to_owned());
        let bound = self.bind.load(Ordering::SeqCst);
        if bound {
            if let Some(on_bind) = self.on_bind.lock().unwrap().as_ref() {
                on_bind();
            }
        }
        bound
    }
}

/// A test hook a port double runs.
type Hook = Box<dyn Fn() + Send + Sync>;

/// What the guest double answers to one permission request.
#[derive(Clone)]
enum Pick {
    /// This option id (in the request or not).
    Option(String),
    /// `None` — the host default.
    Default,
    /// `HarnessCallError::Unavailable`.
    Unavailable,
    /// The guest call panics.
    Panic,
}

/// The guest double: answers permission requests from a list of picks (then `Pick::Default`), holds every call while `held`
///   is set, and records what it was asked.
struct Guest {
    overrides: bool,
    picks: Mutex<VecDeque<Pick>>,
    held: AtomicBool,
    /// Calls that started.
    calls: AtomicUsize,
    /// Calls that returned.
    returned: AtomicUsize,
    /// The tool call id of each request asked, in order.
    asked: Mutex<Vec<String>>,
    usage: Mutex<Vec<Value>>,
}

impl Guest {
    fn overriding(picks: Vec<Pick>) -> Arc<Self> {
        Arc::new(Self {
            overrides: true,
            picks: Mutex::new(picks.into()),
            held: AtomicBool::new(false),
            calls: AtomicUsize::new(0),
            returned: AtomicUsize::new(0),
            asked: Mutex::new(Vec::new()),
            usage: Mutex::new(Vec::new()),
        })
    }

    fn held(self: Arc<Self>) -> Arc<Self> {
        self.held.store(true, Ordering::SeqCst);
        self
    }

    fn release(&self) {
        self.held.store(false, Ordering::SeqCst);
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl LinkGuest for Guest {
    fn overrides_permission(&self) -> bool {
        self.overrides
    }

    fn permission_answer(
        &self,
        request: &RequestPermissionRequest,
    ) -> Result<Option<String>, HarnessCallError> {
        self.asked
            .lock()
            .unwrap()
            .push(request.tool_call.tool_call_id.clone());
        self.calls.fetch_add(1, Ordering::SeqCst);
        assert!(
            wait_until(GUARD, || !self.held.load(Ordering::SeqCst)),
            "a held guest call was never released"
        );
        let pick = self
            .picks
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Pick::Default);
        self.returned.fetch_add(1, Ordering::SeqCst);
        match pick {
            Pick::Option(id) => Ok(Some(id)),
            Pick::Default => Ok(None),
            Pick::Unavailable => Err(HarnessCallError::Unavailable("busy".to_owned())),
            Pick::Panic => panic!("test fault in a guest call"),
        }
    }

    fn usage_from_meta(&self, meta: &Value) -> Result<Option<UsageObservation>, HarnessCallError> {
        self.usage.lock().unwrap().push(meta.clone());
        Ok(None)
    }
}

struct Harness {
    link: AcpLink,
    core: Arc<OutputCore>,
    id: AgentId,
    turns: Arc<TurnObservations>,
    status: Arc<Status>,
    events: Arc<Events>,
    links: Arc<Mutex<Vec<LinkResolution>>>,
    sids: Arc<Mutex<Vec<String>>>,
    /// (instructions reached, events seen when the sink was called).
    first_turns: Arc<Mutex<Vec<(bool, usize)>>>,
    attach: Arc<Attach>,
    /// Runs inside the session id sink, before the id is recorded.
    on_sid: Arc<Mutex<Option<Hook>>>,
    clock: Arc<ManualClock>,
    held_at_publication: bool,
    /// The turn table's last signal time right after the publication step.
    published_signal: Option<Instant>,
    dir: Scratch,
}

fn base_launch(dir: &Scratch) -> AcpLaunch {
    let program = locate_bin("engram-fake-acp").expect(
        "the fake ACP agent bin is not built — `cargo test -p engram-dashboard-agent` builds it with the integration tests",
    );
    AcpLaunch {
        chat: ChatLaunch {
            spec: CommandSpec {
                program: program.to_string_lossy().into_owned(),
                args: vec![dir.path("script.json").to_string_lossy().into_owned()],
                console_line: None,
                env: Vec::new(),
                cwd: dir.0.clone(),
                env_remove: Vec::new(),
            },
            session_meta: None,
            additional_dirs: Vec::new(),
            additional_dirs_meta: None,
            config_options: Vec::new(),
            system_prompt: None,
            mcp: None,
            roles: LaunchRoles::default(),
        },
        resume: None,
        instructions_changed: false,
        input_tokens: InputTokens::AsSent,
        first_turn_evidence: FirstTurnEvidence::Usage,
        usage_cost: UsageCost::Figure,
    }
}

fn mcp(bearer: &str) -> Option<McpHttp> {
    Some(McpHttp {
        url: "http://127.0.0.1:9/mcp".to_owned(),
        bearer: bearer.to_owned(),
    })
}

impl Harness {
    /// Spawns the fake on `script` (recording every incoming line), does the manager's publication step (the handshake hold)
    ///   and starts the link. `binds` = what the attach port answers at first.
    fn start(
        dir: Scratch,
        script: Script,
        binds: bool,
        configure: impl FnOnce(&mut AcpLaunch),
    ) -> Self {
        Self::start_with(dir, script, binds, configure, |_, _, _| {})
    }

    /// [`Self::start`] with `before_start` run between the publication step and `start` (the publication gap).
    fn start_with(
        dir: Scratch,
        script: Script,
        binds: bool,
        configure: impl FnOnce(&mut AcpLaunch),
        before_start: impl FnOnce(&AcpLink, &Arc<Attach>, &Arc<ManualClock>),
    ) -> Self {
        Self::start_full(dir, script, binds, configure, before_start, None)
    }

    /// [`Self::start`] for a harness with this guest.
    fn start_guest(
        dir: Scratch,
        script: Script,
        binds: bool,
        configure: impl FnOnce(&mut AcpLaunch),
        guest: Arc<Guest>,
    ) -> Self {
        Self::start_full(dir, script, binds, configure, |_, _, _| {}, Some(guest))
    }

    fn start_full(
        dir: Scratch,
        script: Script,
        binds: bool,
        configure: impl FnOnce(&mut AcpLaunch),
        before_start: impl FnOnce(&AcpLink, &Arc<Attach>, &Arc<ManualClock>),
        guest: Option<Arc<Guest>>,
    ) -> Self {
        let tables = (
            Arc::new(TurnObservations::new()),
            Arc::new(InputsPendingTable::new()),
        );
        let h = Self::publish(dir, script, binds, configure, guest, tables);
        before_start(&h.link, &h.attach, &h.clock);
        h.link.start(h.core.clone());
        h
    }

    /// Everything of [`Self::start`] before the link's `start`, over these fact tables — a manager's own, for a test that goes through it.
    fn publish(
        dir: Scratch,
        script: Script,
        binds: bool,
        configure: impl FnOnce(&mut AcpLaunch),
        guest: Option<Arc<Guest>>,
        (turns, pending): (Arc<TurnObservations>, Arc<InputsPendingTable>),
    ) -> Self {
        script
            .record(&dir.path("record.jsonl"))
            .write_to(&dir.path("script.json"));
        let mut launch = base_launch(&dir);
        configure(&mut launch);

        let links = Arc::new(Mutex::new(Vec::new()));
        let sids = Arc::new(Mutex::new(Vec::new()));
        let first_turns = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Events::default());
        let attach = Arc::new(Attach::default());
        attach.bind.store(binds, Ordering::SeqCst);
        let clock = Arc::new(ManualClock::new());
        let on_sid: Arc<Mutex<Option<Hook>>> = Arc::default();
        let ports = {
            let (links, sids, first_turns, seen, hook) = (
                links.clone(),
                sids.clone(),
                first_turns.clone(),
                events.clone(),
                on_sid.clone(),
            );
            LinkPorts {
                session_id: Some(Arc::new(move |id: &str| {
                    if let Some(hook) = hook.lock().unwrap().as_ref() {
                        hook();
                    }
                    sids.lock().unwrap().push(id.to_owned())
                })),
                first_turn: Some(Arc::new(move |reached| {
                    let at = seen.0.lock().unwrap().len();
                    first_turns.lock().unwrap().push((reached, at));
                })),
                link: Some(Arc::new(move |resolution| {
                    links.lock().unwrap().push(resolution)
                })),
                attach: attach.clone(),
                guest: guest.map(|g| g as Arc<dyn LinkGuest>),
                clock: clock.clone(),
            }
        };
        let (link, _pid) = open(launch, ports).expect("spawn the fake ACP agent");

        let id = AgentId::new_v4();
        turns.register(id, 1);
        pending.register(id, 1);
        let status = Arc::new(Status::default());
        let core = Arc::new(
            OutputCore::new(
                id,
                1,
                status.clone(),
                TurnWiring::new(turns.clone(), classify_turn),
            )
            .with_queued(QueuedWiring {
                registry: Arc::new(QueuedInputs::new()),
                pending,
            }),
        );
        core.subscribe(events.clone());
        // The manager's publication step (ADR-0475 decision 12): the handshake hold.
        core.observe_turn_signal(DoorSignal::Progress);
        let held_at_publication = turns.is_in_turn(id, 1);
        let published_signal = turns.get(id, 1).map(|o| o.last_signal);
        Self {
            link,
            core,
            id,
            turns,
            status,
            events,
            links,
            sids,
            first_turns,
            attach,
            on_sid,
            clock,
            held_at_publication,
            published_signal,
            dir,
        }
    }

    fn resolution(&self) -> LinkResolution {
        assert!(
            wait_until(GUARD, || !self.links.lock().unwrap().is_empty()),
            "no link outcome; diagnostics: {}",
            self.core.diagnostic_tail()
        );
        self.links.lock().unwrap()[0].clone()
    }

    fn ready(&self) -> Vec<Notice> {
        match self.resolution() {
            LinkResolution::Ready { notices } => notices,
            LinkResolution::Failed { reason } => panic!("the link failed: {reason}"),
        }
    }

    fn failed(&self) -> String {
        match self.resolution() {
            LinkResolution::Failed { reason } => reason,
            LinkResolution::Ready { .. } => panic!("the link became ready"),
        }
    }

    /// Ready, and the ready fold has applied.
    fn ready_and_idle(&self) -> Vec<Notice> {
        let notices = self.ready();
        assert!(wait_until(GUARD, || self.turn(|s| s.phase == Phase::Ready)));
        notices
    }

    fn in_turn(&self) -> bool {
        self.turns.is_in_turn(self.id, 1)
    }

    fn rings(&self) -> usize {
        self.status.turn_ended.load(Ordering::SeqCst)
    }

    fn events(&self) -> Vec<OutputEvent> {
        self.events.0.lock().unwrap().clone()
    }

    fn wait_events(&self, what: &str, done: impl Fn(&[OutputEvent]) -> bool) -> Vec<OutputEvent> {
        assert!(
            wait_until(GUARD, || done(&self.events())),
            "{what}: {:?}",
            self.events()
        );
        self.events()
    }

    fn turn<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        f(&sync::lock(&self.link.inner().state))
    }

    /// Every message the fake received, in order.
    fn record(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.path("record.jsonl")).unwrap_or_default();
        text.lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .map(|mut l| l["msg"].take())
            .collect()
    }

    fn sent(&self, method: &str) -> Vec<Value> {
        self.record()
            .into_iter()
            .filter(|m| m["method"] == method)
            .collect()
    }

    fn wait_sent(&self, method: &str, count: usize) -> Vec<Value> {
        assert!(
            wait_until(GUARD, || self.sent(method).len() >= count),
            "{method} x{count} not sent: {:?}",
            self.record()
        );
        self.sent(method)
    }

    fn prompts(&self) -> Vec<String> {
        self.sent("session/prompt")
            .iter()
            .map(|m| {
                m["params"]["prompt"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }

    fn input(&self, text: &str, origin: InputOrigin) -> String {
        let id = uuid::Uuid::new_v4().to_string();
        self.link
            .send_turn(TurnInput {
                id: id.clone(),
                body: text.as_bytes().to_vec(),
                origin,
            })
            .expect("the link takes the input");
        id
    }

    fn user(&self, text: &str) -> String {
        self.input(text, InputOrigin::User)
    }

    fn mail(&self, text: &str) -> String {
        self.input(text, InputOrigin::Mail)
    }

    fn open_gate(&self, gate: &PathBuf) {
        std::fs::write(gate, b"").unwrap();
    }

    /// The agent's terminal status, once the pump finished.
    fn terminal_status(&self) -> AgentStatus {
        let terminal = |s: &AgentStatus| {
            matches!(
                s,
                AgentStatus::Killed | AgentStatus::Exited { .. } | AgentStatus::Failed { .. }
            )
        };
        assert!(
            wait_until(GUARD, || self
                .status
                .statuses
                .lock()
                .unwrap()
                .iter()
                .any(terminal)),
            "no terminal status: {:?}",
            self.status.statuses.lock().unwrap()
        );
        self.status
            .statuses
            .lock()
            .unwrap()
            .iter()
            .find(|s| terminal(s))
            .cloned()
            .unwrap()
    }

    fn failed_status(&self) -> String {
        assert!(
            wait_until(GUARD, || self
                .status
                .statuses
                .lock()
                .unwrap()
                .iter()
                .any(|s| matches!(s, AgentStatus::Failed { .. }))),
            "no Failed status: {:?}",
            self.status.statuses.lock().unwrap()
        );
        self.status
            .statuses
            .lock()
            .unwrap()
            .iter()
            .find_map(|s| match s {
                AgentStatus::Failed { message } => Some(message.clone()),
                _ => None,
            })
            .unwrap()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.link.shutdown();
        self.core.join_pump(GUARD);
    }
}

fn turn_ends(events: &[OutputEvent]) -> Vec<TurnOutcome> {
    events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::TurnEnd { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .collect()
}

fn texts(events: &[OutputEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::TextDelta { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn position(events: &[OutputEvent], wanted: impl Fn(&OutputEvent) -> bool) -> usize {
    events
        .iter()
        .position(wanted)
        .unwrap_or_else(|| panic!("no such event: {events:?}"))
}

fn nth_turn_end(events: &[OutputEvent], n: usize) -> usize {
    events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, OutputEvent::TurnEnd { .. }))
        .nth(n)
        .map(|(i, _)| i)
        .unwrap_or_else(|| panic!("no turn end #{n}: {events:?}"))
}

/// One first-turn report, made by the turn of index `turn`: the sink was called after that turn's end, so no earlier turn
///   made it (an earlier report would have seen fewer events).
fn assert_committed_by_turn(h: &Harness, events: &[OutputEvent], turn: usize) {
    assert!(wait_until(GUARD, || !h
        .first_turns
        .lock()
        .unwrap()
        .is_empty()));
    let commits = h.first_turns.lock().unwrap().clone();
    assert_eq!(commits.len(), 1, "{commits:?}");
    assert!(
        commits[0].1 > nth_turn_end(events, turn),
        "committed by turn {turn}: {commits:?}, end at {}",
        nth_turn_end(events, turn)
    );
}

fn bubble_of(events: &[OutputEvent], uuid: &str) -> usize {
    position(events, |e| match e {
        OutputEvent::Structured { kind, json } if kind == "user" => {
            serde_json::from_str::<Value>(json).unwrap()["uuid"] == uuid
        }
        _ => false,
    })
}

fn structured_texts(events: &[OutputEvent], wanted: &str, field: &str) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::Structured { kind, json } if kind == wanted => {
                serde_json::from_str::<Value>(json).unwrap()[field]
                    .as_str()
                    .map(str::to_owned)
            }
            _ => None,
        })
        .collect()
}

fn list_events(events: &[OutputEvent], id: &str) -> Vec<QueuedInputEvent> {
    events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::QueuedInput(op) => Some(op.clone()),
            _ => None,
        })
        .filter(|op| match op {
            QueuedInputEvent::Queued { id: i, .. }
            | QueuedInputEvent::HandedOver { id: i, .. }
            | QueuedInputEvent::Delivered { id: i }
            | QueuedInputEvent::Dropped { id: i, .. } => i == id,
            _ => false,
        })
        .collect()
}

fn caps_load() -> Value {
    capabilities(true, false, true, true, true)
}

fn ok_turn() -> Vec<Value> {
    vec![respond(prompt_result("end_turn", Some((10, 5))))]
}

fn commands_update() -> Value {
    json!({ "sessionUpdate": "available_commands_update", "availableCommands": [] })
}

// ── Handshake ───────────────────────────────────────────────────────────────────────

#[test]
fn an_instant_handshake_leaves_the_agent_out_of_turn_after_ready() {
    let dir = Scratch::new();
    let cwd = dir.0.clone();
    let h = Harness::start(
        dir,
        Script::new().handshake(caps_load(), "sess-1"),
        true,
        |_| {},
    );
    assert!(
        h.held_at_publication,
        "the publication Progress holds the agent busy"
    );
    assert!(h.ready().is_empty());
    assert!(
        wait_until(GUARD, || !h.in_turn()),
        "the ready fold ends the hold"
    );
    assert!(
        wait_until(GUARD, || h.rings() == 1),
        "the ready fold rings the doorbell"
    );
    assert_eq!(*h.sids.lock().unwrap(), vec!["sess-1".to_owned()]);
    let init = &h.sent("initialize")[0]["params"];
    assert_eq!(init["protocolVersion"], 1);
    assert_eq!(init["clientCapabilities"]["terminal"], false);
    assert_eq!(init["clientCapabilities"]["fs"]["readTextFile"], false);
    let new = &h.sent("session/new")[0]["params"];
    assert_eq!(new["mcpServers"], json!([]));
    assert_eq!(new["cwd"], json!(cwd.to_string_lossy()));
}

#[test]
fn the_live_initialize_decides_the_prompt_and_the_directories() {
    let dir = Scratch::new();
    let extra = dir.path("extra");
    let h = Harness::start(
        dir,
        Script::new().handshake(capabilities(true, false, true, true, false), "s"),
        true,
        |l| {
            l.chat.system_prompt = Some("be brief".to_owned());
            l.chat.additional_dirs = vec![extra.clone()];
            l.chat.session_meta = Some(json!({ "vendor": { "opt": 1 } }));
            l.chat.additional_dirs_meta = Some(json!({ "vendor": { "dirs": ["x"] } }));
        },
    );
    assert!(h.ready().is_empty());
    let new = &h.sent("session/new")[0]["params"];
    assert_eq!(
        new["systemPrompt"],
        json!({ "mode": "append", "content": [{ "type": "text", "text": "be brief" }] })
    );
    assert_eq!(
        new["additionalDirectories"],
        json!([extra.to_string_lossy()])
    );
    assert_eq!(
        new["_meta"],
        json!({ "vendor": { "opt": 1 } }),
        "the meta route is only the fallback"
    );
}

#[test]
fn without_the_capabilities_the_prompt_becomes_a_notice_and_the_directories_ride_meta() {
    let dir = Scratch::new();
    let extra = dir.path("extra");
    let script = Script::new()
        .handshake(capabilities(true, false, false, false, false), "s")
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", Some((3, 1))))],
        );
    let h = Harness::start(dir, script, true, |l| {
        l.chat.system_prompt = Some("be brief".to_owned());
        l.chat.additional_dirs = vec![extra.clone()];
        l.chat.session_meta = Some(json!({ "vendor": { "opt": 1 } }));
        l.chat.additional_dirs_meta = Some(json!({ "vendor": { "dirs": ["x"] } }));
    });
    let notices = h.ready_and_idle();
    assert_eq!(
        notices.iter().map(|n| n.code.as_str()).collect::<Vec<_>>(),
        vec![ACP_NO_SYSTEM_PROMPT]
    );
    let new = &h.sent("session/new")[0]["params"];
    assert!(new.get("systemPrompt").is_none(), "{new}");
    assert!(new.get("additionalDirectories").is_none(), "{new}");
    assert_eq!(
        new["_meta"],
        json!({ "vendor": { "opt": 1, "dirs": ["x"] } })
    );

    h.user("hi");
    assert!(wait_until(GUARD, || !h
        .first_turns
        .lock()
        .unwrap()
        .is_empty()));
    assert!(
        !h.first_turns.lock().unwrap()[0].0,
        "instructions that were not sent did not reach the model"
    );
}

#[test]
fn directories_the_agent_cannot_take_fail_the_start() {
    let dir = Scratch::new();
    let extra = dir.path("extra");
    let h = Harness::start(
        dir,
        Script::new().handshake(capabilities(true, false, true, false, false), "s"),
        true,
        |l| l.chat.additional_dirs = vec![extra],
    );
    assert!(h.failed().contains("additional directories"));
    assert!(h.sent("session/new").is_empty());
}

#[test]
fn a_mail_launch_to_an_agent_without_mcp_over_http_fails_the_start() {
    let dir = Scratch::new();
    let h = Harness::start(
        dir,
        Script::new().handshake(capabilities(true, false, true, true, false), "s"),
        true,
        |l| l.chat.mcp = mcp("tok-1"),
    );
    assert!(h.failed().contains("no MCP over HTTP"), "{}", h.failed());
    assert!(h.sent("session/new").is_empty());
}

#[test]
fn a_cold_wake_reopens_by_the_live_capabilities_and_keeps_the_stored_id_on_failure() {
    let stored = || Some(SessionId::parse("stored-1").unwrap());
    for (load, resume, method) in [
        (true, false, "session/load"),
        (false, true, "session/resume"),
        (true, true, "session/load"),
    ] {
        let dir = Scratch::new();
        let reopen = if load {
            vec![
                update(user_chunk("earlier")),
                update(message_chunk(json!("answer"))),
                update(thought_chunk("hmm")),
                respond(Value::Null),
            ]
        } else {
            vec![respond(json!({}))]
        };
        let script = Script::new()
            .on(
                "initialize",
                vec![respond(initialize_result(capabilities(
                    load, resume, true, true, false,
                )))],
            )
            .on(method, reopen);
        let h = Harness::start(dir, script, true, |l| l.resume = stored());
        let notices = h.ready_and_idle();
        let other = if method == "session/load" {
            "session/resume"
        } else {
            "session/load"
        };
        assert_eq!(
            h.sent(method)[0]["params"]["sessionId"],
            "stored-1",
            "{method}"
        );
        assert!(h.sent(other).is_empty(), "{method}");
        assert!(h.sent("session/new").is_empty());
        assert_eq!(*h.sids.lock().unwrap(), vec!["stored-1".to_owned()]);
        let codes: Vec<&str> = notices.iter().map(|n| n.code.as_str()).collect();
        if load {
            assert!(codes.is_empty(), "{codes:?}");
            let events = h.events();
            assert_eq!(structured_texts(&events, "user", "text"), vec!["earlier"]);
            assert_eq!(texts(&events), vec!["answer"]);
            assert_eq!(
                structured_texts(&events, "thinking", "thinking"),
                vec!["hmm"],
                "the load response closes the thinking block the history left open"
            );
            assert_eq!(turn_ends(&events), vec![TurnOutcome::Completed]);
            assert!(
                matches!(events.last(), Some(OutputEvent::TurnEnd { .. })),
                "the turn end comes after the whole history: {events:?}"
            );
        } else {
            assert_eq!(codes, vec![ACP_RESUMED_WITHOUT_HISTORY]);
        }
    }

    let dir = Scratch::new();
    let script = Script::new().on(
        "initialize",
        vec![respond(initialize_result(capabilities(
            false, false, true, true, false,
        )))],
    );
    let h = Harness::start(dir, script, true, |l| l.resume = stored());
    assert!(h.failed().contains("neither load nor resume"));
    assert!(
        h.sids.lock().unwrap().is_empty(),
        "the stored id is not touched"
    );
    assert!(h.sent("session/new").is_empty(), "no fresh fallback");

    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on("session/load", vec![error(-32601, "Method not found")]);
    let h = Harness::start(dir, script, true, |l| l.resume = stored());
    let reason = h.failed();
    assert!(
        reason.contains("session/load failed: agent error -32601"),
        "{reason}"
    );
    assert!(h.sids.lock().unwrap().is_empty());
    assert!(h.sent("session/new").is_empty(), "no fresh fallback");
}

#[test]
fn a_startup_failure_report_before_ready_fails_the_start() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                update(mcp_startup_failed("engram")),
                respond(new_session_result("s")),
            ],
        );
    let h = Harness::start(dir, script, false, |l| l.chat.mcp = mcp("tok-1"));
    assert!(
        h.failed().starts_with("the mail channel did not attach"),
        "{}",
        h.failed()
    );
}

/// The text of every start the handshake budget ended: how far it got, the limit, and what to do.
fn late(what: &str) -> String {
    format!("{what}; the agent did not start within 30 s — start it again")
}

/// The refusal when `opened_by` answered and no binding carrying the nonce was seen by the budget's end.
fn never_bound(opened_by: &str) -> String {
    late(&format!(
        "the mail channel did not attach: {opened_by} answered, but no binding of our MCP server was seen"
    ))
}

#[test]
fn without_a_binding_that_carries_its_nonce_the_start_fails_at_the_budget() {
    let dir = Scratch::new();
    let h = Harness::start(dir, Script::new().handshake(caps_load(), "s"), false, |l| {
        l.chat.mcp = mcp("tok-1")
    });
    assert!(
        wait_until(GUARD, || !h.attach.asked.lock().unwrap().is_empty()),
        "the attach wait starts"
    );
    h.clock.advance(ACP_HANDSHAKE_BUDGET);
    assert_eq!(h.failed(), never_bound("session/new"));

    let entry = &h.sent("session/new")[0]["params"]["mcpServers"][0];
    assert_eq!(entry["type"], "http");
    assert_eq!(entry["name"], crate::types::MCP_SERVER_NAME);
    assert_eq!(entry["url"], "http://127.0.0.1:9/mcp");
    let names: Vec<&Value> = entry["headers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["name"])
        .collect();
    assert_eq!(names, vec!["Authorization", "X-Engram-Attach"]);
    let asked = h.attach.asked.lock().unwrap().clone();
    assert!(
        asked.iter().all(|a| *a == asked[0]),
        "one nonce per link generation"
    );
    assert!(uuid::Uuid::parse_str(&asked[0]).is_ok(), "{}", asked[0]);
}

#[test]
fn an_attach_wait_that_begins_past_the_budget_says_the_budget_ran_out_first() {
    let dir = Scratch::new();
    let h = Harness::start_with(
        dir,
        Script::new().handshake(caps_load(), "s"),
        true,
        |l| l.chat.mcp = mcp("tok-1"),
        |link, _, clock| {
            let clock = clock.clone();
            *sync::lock(&link.inner().seams.before_attach_wait) =
                Some(Box::new(move || clock.advance(ACP_HANDSHAKE_BUDGET)));
        },
    );
    assert_eq!(
        h.failed(),
        late("the mail channel did not attach: the time ran out before the attach wait began")
    );
}

#[test]
fn a_recorded_startup_failure_wins_over_a_budget_already_spent_at_the_attach_wait() {
    let dir = Scratch::new();
    let h = Harness::start_with(
        dir,
        Script::new().handshake(caps_load(), "s"),
        true,
        |l| l.chat.mcp = mcp("tok-1"),
        |link, _, clock| {
            let clock = clock.clone();
            let inner = Arc::downgrade(link.inner());
            *sync::lock(&link.inner().seams.before_attach_wait) = Some(Box::new(move || {
                if let Some(inner) = inner.upgrade() {
                    sync::lock(&inner.state).attach.failed = Some("startup failed".to_owned());
                }
                clock.advance(ACP_HANDSHAKE_BUDGET);
            }));
        },
    );
    assert_eq!(
        h.failed(),
        "the mail channel did not attach: startup failed"
    );
}

#[test]
fn a_binding_that_carries_the_nonce_makes_the_link_ready_and_each_link_draws_its_own() {
    let mut nonces = Vec::new();
    for _ in 0..2 {
        let dir = Scratch::new();
        let h = Harness::start(dir, Script::new().handshake(caps_load(), "s"), true, |l| {
            l.chat.mcp = mcp("tok-1")
        });
        h.ready_and_idle();
        nonces.push(h.attach.asked.lock().unwrap()[0].clone());
    }
    assert_ne!(nonces[0], nonces[1]);
}

#[test]
fn a_startup_failure_report_after_ready_ends_the_link() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", vec![update(mcp_startup_failed("engram"))]);
    let h = Harness::start(dir, script, true, |l| l.chat.mcp = mcp("tok-1"));
    h.ready_and_idle();
    h.user("go");
    let message = h.failed_status();
    assert!(
        message.starts_with("the mail channel did not attach"),
        "{message}"
    );
    assert!(h.turn(|s| s.closed));
}

#[test]
fn an_unusable_session_id_fails_the_start() {
    for id in [String::new(), "a".repeat(257)] {
        let dir = Scratch::new();
        let h = Harness::start(dir, Script::new().handshake(caps_load(), &id), true, |_| {});
        assert!(
            h.failed()
                .starts_with("the agent gave an unusable session id"),
            "{}",
            h.failed()
        );
        assert!(h.sids.lock().unwrap().is_empty());
    }
}

#[test]
fn an_agent_that_cannot_reopen_keeps_no_session_id() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(capabilities(false, false, true, true, false), "s")
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    assert!(
        h.sids.lock().unwrap().is_empty(),
        "the id is never offered to the latch"
    );
    h.user("hi");
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    h.user("again");
    h.wait_events("the second turn ends", |e| turn_ends(e).len() == 2);
    assert!(h.first_turns.lock().unwrap().is_empty());
}

#[test]
fn a_config_option_is_read_back() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/set_config_option",
        vec![respond(config_options_result(&[("mode", "full")]))],
    );
    let h = Harness::start(dir, script, true, |l| {
        l.chat.config_options = vec![("mode".to_owned(), "full".to_owned())]
    });
    h.ready_and_idle();
    assert_eq!(
        h.sent("session/set_config_option")[0]["params"],
        json!({ "sessionId": "s", "configId": "mode", "value": "full" })
    );
}

#[test]
fn a_config_option_the_agent_does_not_show_fails_the_start() {
    for (answer, expected) in [
        (
            respond(config_options_result(&[("mode", "other")])),
            "the agent reports another value",
        ),
        (
            respond(json!({ "configOptions": [] })),
            "the agent reports no value",
        ),
        (
            error(-32000, "unknown option"),
            "agent error -32000: unknown option",
        ),
    ] {
        let dir = Scratch::new();
        let script = Script::new()
            .handshake(caps_load(), "s")
            .on("session/set_config_option", vec![answer]);
        let h = Harness::start(dir, script, true, |l| {
            l.chat.config_options = vec![("mode".to_owned(), "full".to_owned())]
        });
        let reason = h.failed();
        assert!(reason.contains("config option mode"), "{reason}");
        assert!(reason.contains(expected), "{reason}");
    }
}

#[test]
fn a_silent_agent_fails_the_start_when_the_budget_ends() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .ignore_unmatched();
    let h = Harness::start(dir, script, true, |_| {});
    h.wait_sent("session/new", 1);
    h.clock.advance(ACP_HANDSHAKE_BUDGET);
    assert_eq!(h.failed(), late("session/new: no answer"));
}

// ── Queue, halt, mail hold ──────────────────────────────────────────────────────────

#[test]
fn inputs_wait_for_the_previous_turn_and_user_inputs_go_before_mail() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("one"))),
                wait_file(&gate),
                respond(prompt_result("end_turn", Some((1, 1)))),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let a = h.user("A");
    h.wait_sent("session/prompt", 1);
    h.mail("M");
    let b = h.user("B");
    assert_eq!(
        h.turn(|s| (s.turn.queued(), s.turn.prompt_in_flight())),
        (2, true),
        "both wait while the first prompt is in flight"
    );
    assert_eq!(h.prompts(), vec!["A"]);

    h.open_gate(&gate);
    h.wait_sent("session/prompt", 3);
    assert_eq!(
        h.prompts(),
        vec!["A", "B", "M"],
        "user inputs go before mail"
    );
    let events = h.wait_events("three turns", |e| turn_ends(e).len() == 3);
    assert!(
        nth_turn_end(&events, 0) < bubble_of(&events, &b),
        "B goes after A's turn ended"
    );
    assert!(
        bubble_of(&events, &a) < position(&events, |e| matches!(e, OutputEvent::TextDelta { .. }))
    );
    assert_eq!(
        list_events(&events, &b),
        vec![
            QueuedInputEvent::Queued {
                id: b.clone(),
                text: "B".to_owned()
            },
            QueuedInputEvent::HandedOver {
                id: b.clone(),
                sent: true
            },
            QueuedInputEvent::Delivered { id: b.clone() },
        ]
    );
    let delivered_b = position(
        &events,
        |e| matches!(e, OutputEvent::QueuedInput(QueuedInputEvent::Delivered { id }) if *id == b),
    );
    assert!(
        bubble_of(&events, &b) < delivered_b,
        "the bubble opens the turn before the list empties"
    );
}

#[test]
fn a_held_input_is_withdrawn_and_a_written_one_is_too_late() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![wait_file(&gate), respond(prompt_result("end_turn", None))],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let a = h.user("A");
    h.wait_sent("session/prompt", 1);
    let b = h.user("B");
    assert_eq!(h.link.withdraw(&b), crate::types::Withdraw::Withdrawn);
    assert_eq!(h.link.withdraw(&b), crate::types::Withdraw::NotHeld);
    assert_eq!(h.link.withdraw(&a), crate::types::Withdraw::TooLate);
    assert_eq!(
        list_events(&h.events(), &b),
        vec![
            QueuedInputEvent::Queued {
                id: b.clone(),
                text: "B".to_owned()
            },
            QueuedInputEvent::Dropped {
                id: b.clone(),
                cause: DropCause::Withdrawn
            },
        ]
    );
    h.open_gate(&gate);
    h.user("C");
    h.wait_events("C's turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(
        h.prompts(),
        vec!["A", "C"],
        "the withdrawn input never went out"
    );
}

#[test]
fn the_handshake_has_30_s_and_the_link_backstop_stays_3_s_above_it() {
    assert_eq!(ACP_HANDSHAKE_BUDGET, Duration::from_secs(30));
    assert_eq!(
        crate::manager::LINK_RESOLUTION_BACKSTOP,
        ACP_HANDSHAKE_BUDGET + Duration::from_secs(3)
    );
}

/// The clock never moves, so only the stop can end the handshake's wait.
#[test]
fn a_stop_during_the_handshake_ends_it_without_waiting_for_the_budget() {
    let dir = Scratch::new();
    let h = Harness::start(dir, Script::new().ignore_unmatched(), true, |_| {});
    h.wait_sent("initialize", 1);
    h.link.begin_retire();
    h.link.shutdown();
    assert!(matches!(h.terminal_status(), AgentStatus::Killed));
    assert!(
        wait_until(GUARD, || h
            .link
            .inner()
            .seams
            .hold_ended
            .load(Ordering::SeqCst)),
        "the hold thread still waits for the answer"
    );
    assert!(
        h.links.lock().unwrap().is_empty(),
        "a stop is not a failed start"
    );
}

#[test]
fn a_failed_turn_halts_the_queue_until_a_user_input() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth("session/prompt", 1, vec![error(-32000, "boom")])
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let a = h.user("A");
    let events = h.wait_events("the failed end", |e| {
        list_events(e, &a).contains(&QueuedInputEvent::Dropped {
            id: a.clone(),
            cause: DropCause::Rejected,
        })
    });
    assert_eq!(
        turn_ends(&events),
        vec![TurnOutcome::Failed { detail: None }]
    );
    assert!(events
        .iter()
        .any(|e| matches!(e, OutputEvent::Error(text) if text == "agent error -32000: boom")));

    h.mail("M");
    assert_eq!(
        h.turn(|s| (
            s.turn.is_halted(),
            s.turn.queued(),
            s.turn.prompt_in_flight()
        )),
        (true, 1, false),
        "mail waits while halted"
    );
    assert_eq!(h.prompts(), vec!["A"]);

    h.user("B");
    h.wait_sent("session/prompt", 3);
    assert_eq!(
        h.prompts(),
        vec!["A", "B", "M"],
        "a user input lifts the halt"
    );
}

#[test]
fn mail_sent_while_the_handshake_waits_is_held_until_ready() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, false, |l| l.chat.mcp = mcp("tok-1"));
    assert!(
        wait_until(GUARD, || !h.attach.asked.lock().unwrap().is_empty()),
        "the handshake waits for the attach evidence"
    );
    assert!(
        h.in_turn(),
        "the publication hold keeps the agent busy for mail"
    );
    assert!(h.link.in_handshake());
    h.mail("M");
    assert_eq!(
        h.turn(|s| (s.phase == Phase::Handshake, s.turn.queued())),
        (true, 1)
    );
    assert!(h.prompts().is_empty());

    h.attach.bind.store(true, Ordering::SeqCst);
    h.ready();
    h.wait_sent("session/prompt", 1);
    assert_eq!(h.prompts(), vec!["M"]);
}

// ── First-turn evidence ─────────────────────────────────────────────────────────────

#[test]
fn an_error_response_commits_nothing() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth("session/prompt", 1, vec![error(-32000, "no")])
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("one");
    h.wait_events("first end", |e| turn_ends(e).len() == 1);
    h.user("two");
    let events = h.wait_events("second end", |e| turn_ends(e).len() == 2);
    assert_committed_by_turn(&h, &events, 1);
}

#[test]
fn a_passive_update_before_a_rejection_commits_nothing_under_update_evidence() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![update(commands_update()), error(-32000, "no")],
        )
        .on(
            "session/prompt",
            vec![
                update(message_chunk(json!("working"))),
                respond(prompt_result("end_turn", None)),
            ],
        );
    let h = Harness::start(dir, script, true, |l| {
        l.first_turn_evidence = FirstTurnEvidence::Update
    });
    h.ready_and_idle();
    h.user("one");
    h.wait_events("first end", |e| turn_ends(e).len() == 1);
    h.user("two");
    let events = h.wait_events("second end", |e| turn_ends(e).len() == 2);
    let commits = h.first_turns.lock().unwrap().clone();
    assert_eq!(commits.len(), 1, "{commits:?}");
    assert!(
        commits[0].1 > nth_turn_end(&events, 0) && commits[0].1 <= nth_turn_end(&events, 1),
        "committed by the second turn's update, not the passive one: {commits:?}"
    );
}

#[test]
fn a_cancelled_turn_commits_only_when_its_usage_shows_tokens() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                wait_for("session/cancel", 1),
                respond_to("session/prompt", prompt_result("cancelled", Some((0, 0)))),
            ],
        )
        .on(
            "session/prompt",
            vec![
                wait_for("session/cancel", 2),
                respond_to("session/prompt", prompt_result("cancelled", Some((7, 0)))),
            ],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("one");
    h.wait_sent("session/prompt", 1);
    h.link.interrupt().unwrap();
    h.wait_events("first end", |e| turn_ends(e).len() == 1);
    assert!(
        wait_until(GUARD, || !h.turn(|s| s.turn.holding())),
        "the first hold closes"
    );
    h.user("two");
    h.wait_sent("session/prompt", 2);
    h.link.interrupt().unwrap();
    let events = h.wait_events("second end", |e| turn_ends(e).len() == 2);
    assert_eq!(
        turn_ends(&events),
        vec![TurnOutcome::Interrupted, TurnOutcome::Interrupted]
    );
    assert_committed_by_turn(&h, &events, 1);
}

#[test]
fn a_local_command_first_commits_nothing_then_a_real_prompt_does() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("Status: ok"))),
                respond(prompt_result("end_turn", None)),
                update(commands_update()),
            ],
        )
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", Some((4, 2))))],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("/status");
    h.wait_events("first end", |e| turn_ends(e).len() == 1);
    h.user("hello");
    let events = h.wait_events("second end", |e| turn_ends(e).len() == 2);
    assert_committed_by_turn(&h, &events, 1);
}

#[test]
fn a_usage_harness_whose_response_has_no_usage_commits_nothing() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("hi"))),
                respond(prompt_result("end_turn", None)),
            ],
        )
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", Some((1, 1))))],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("one");
    h.wait_events("first end", |e| turn_ends(e).len() == 1);
    h.user("two");
    let events = h.wait_events("second end", |e| turn_ends(e).len() == 2);
    assert_committed_by_turn(&h, &events, 1);
}

#[test]
fn an_update_harness_commits_at_the_first_update_of_a_prompt_without_a_slash() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("Status: ok"))),
                respond(prompt_result("end_turn", None)),
            ],
        )
        .on(
            "session/prompt",
            vec![
                update(message_chunk(json!("working"))),
                wait_file(&gate),
                respond(prompt_result("end_turn", None)),
            ],
        );
    let h = Harness::start(dir, script, true, |l| {
        l.first_turn_evidence = FirstTurnEvidence::Update
    });
    h.ready_and_idle();
    h.user("/status");
    h.wait_events("first end", |e| turn_ends(e).len() == 1);
    h.user("hello");
    assert!(
        wait_until(GUARD, || !h.first_turns.lock().unwrap().is_empty()),
        "the update commits before the response"
    );
    let events = h.events();
    let commits = h.first_turns.lock().unwrap().clone();
    assert_eq!(commits.len(), 1);
    assert!(
        commits[0].1 > nth_turn_end(&events, 0),
        "not by the local command: {commits:?}"
    );
    assert_eq!(
        turn_ends(&events).len(),
        1,
        "the second response has not come yet"
    );
    h.open_gate(&gate);
}

// ── Cancel ──────────────────────────────────────────────────────────────────────────

#[test]
fn a_cancel_answered_in_time_ends_the_turn_unobserved_until_the_hold_closes() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("partial"))),
                wait_for("session/cancel", 1),
                update(message_chunk(json!("after cancel"))),
                wait_file(&gate),
                respond_to("session/prompt", prompt_result("cancelled", Some((3, 1)))),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    assert!(wait_until(GUARD, || h.rings() == 1));
    h.user("A");
    h.wait_events("the turn runs", |e| {
        texts(e).contains(&"partial".to_owned())
    });
    h.link.interrupt().unwrap();
    let cancel = h.wait_sent("session/cancel", 1);
    assert_eq!(cancel[0]["params"], json!({ "sessionId": "s" }));
    let b = h.user("B");
    h.wait_events("a chunk during the hold", |e| {
        texts(e).contains(&"after cancel".to_owned())
    });
    assert!(h.in_turn());
    assert_eq!(h.turn(|s| s.turn.queued()), 1, "B waits for the hold");

    h.open_gate(&gate);
    h.wait_sent("session/prompt", 2);
    let events = h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(
        turn_ends(&events),
        vec![TurnOutcome::Interrupted, TurnOutcome::Completed]
    );
    assert!(events.iter().any(|e| matches!(
        e,
        OutputEvent::Usage {
            input_tokens: 3,
            output_tokens: 1,
            ..
        }
    )));
    assert!(nth_turn_end(&events, 0) < bubble_of(&events, &b));
    assert!(wait_until(GUARD, || h.rings() >= 3));
    assert_eq!(
        h.rings(),
        3,
        "ready fold + hold fold + B's end: the cancelled turn's own end is not observed"
    );
    assert!(!h.in_turn());
}

#[test]
fn five_seconds_without_a_response_end_the_cancelled_turn_for_the_ui_only() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                wait_for("session/cancel", 1),
                wait_file(&gate),
                update(message_chunk(json!("late chunk"))),
                respond_to("session/prompt", prompt_result("cancelled", Some((4, 2)))),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    assert!(wait_until(GUARD, || h.rings() == 1));
    h.user("A");
    h.wait_sent("session/prompt", 1);
    h.link.interrupt().unwrap();
    // The cancel line is queued in the same locked step that opens the hold, so its arrival shows the timer armed.
    h.wait_sent("session/cancel", 1);
    h.clock.advance(Duration::from_secs(5));
    let events = h.wait_events("the synthetic end", |e| {
        turn_ends(e) == vec![TurnOutcome::Interrupted]
    });
    assert!(h.in_turn(), "the turn table is not told");
    assert_eq!(h.rings(), 1);
    h.user("B");
    assert_eq!(h.turn(|s| s.turn.queued()), 1);
    let synthetic = nth_turn_end(&events, 0);

    h.open_gate(&gate);
    h.wait_sent("session/prompt", 2);
    let events = h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(
        turn_ends(&events),
        vec![TurnOutcome::Interrupted, TurnOutcome::Completed]
    );
    let usage = position(&events, |e| {
        matches!(
            e,
            OutputEvent::Usage {
                input_tokens: 4,
                ..
            }
        )
    });
    assert!(
        synthetic < usage,
        "the late response maps to usage only, after the synthetic end"
    );
    // Open policy (held): a chunk of the cancelled turn after the synthetic end is drawn, without turn observation.
    let late = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == "late chunk"),
    );
    assert!(synthetic < late);
    assert!(wait_until(GUARD, || h.rings() >= 3));
    assert_eq!(h.rings(), 3);
}

#[test]
fn a_second_cancel_is_ignored_and_a_cancel_without_a_prompt_does_nothing() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                wait_for("session/cancel", 1),
                wait_file(&gate),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.link.interrupt().unwrap();
    h.user("A");
    h.wait_sent("session/prompt", 1);
    h.link.interrupt().unwrap();
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.open_gate(&gate);
    h.user("B");
    h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
    let methods: Vec<Value> = h
        .record()
        .iter()
        .filter(|m| m["method"] == "session/prompt" || m["method"] == "session/cancel")
        .map(|m| m["method"].clone())
        .collect();
    assert_eq!(
        methods,
        vec![
            json!("session/prompt"),
            json!("session/cancel"),
            json!("session/prompt")
        ],
        "control lines go before later prompts, so a second cancel line would show here"
    );
}

// ── Agent requests ──────────────────────────────────────────────────────────────────

#[test]
fn permission_answers_the_link_rejects_are_fail_closed_and_their_tools_end_refused() {
    let long_id = format!("call-{}", "x".repeat(200));
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            update(tool_call("call-1", "Write file", "edit")),
            update(tool_call(&long_id, "Run", "execute")),
            request(
                "session/request_permission",
                permission_request(
                    echo("/params/sessionId"),
                    json!("call-1"),
                    &[("allow", "allow_once"), ("deny", "reject_once")],
                ),
            ),
            request(
                "session/request_permission",
                permission_request(
                    echo("/params/sessionId"),
                    json!(long_id),
                    &[("always", "reject_always")],
                ),
            ),
            wait_answers(2),
            update(tool_call_update("call-1", "failed")),
            update(tool_call_update(&long_id, "failed")),
            respond(prompt_result("end_turn", Some((1, 1)))),
        ],
    );
    // An id not in the request (unusable), then the default for a request with no allow option.
    let guest = Guest::overriding(vec![Pick::Option("bogus".to_owned()), Pick::Default]);
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    h.user("go");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let answers: Vec<Value> = h
        .record()
        .into_iter()
        .filter(|m| m.get("method").is_none() && m.get("result").is_some())
        .map(|m| m["result"].clone())
        .collect();
    assert_eq!(
        answers,
        vec![
            json!({ "outcome": { "outcome": "selected", "optionId": "deny" } }),
            json!({ "outcome": { "outcome": "selected", "optionId": "always" } }),
        ]
    );
    let refused: Vec<&OutputEvent> = events
        .iter()
        .filter(|e| {
            matches!(
                e,
                OutputEvent::ToolResult {
                    outcome: ToolOutcome::Refused,
                    ..
                }
            )
        })
        .collect();
    assert_eq!(
        refused.len(),
        2,
        "the long id is keyed by its bounded form: {events:?}"
    );
    assert_eq!(guest.asked(), vec!["call-1".to_owned(), long_id]);
}

/// ADR-0476 decision 5: each update's content is the tool's whole current text, carried as `ToolOutput`; a completed update
///   with no content carries none, and no `ToolResult` (ADR-0241).
#[test]
fn tool_content_reaches_the_ring_as_the_whole_current_output() {
    let dir = Scratch::new();
    let content = |id: &str, text: &str| {
        let mut update = tool_call_update(id, "in_progress");
        update["content"] =
            json!([{ "type": "content", "content": { "type": "text", "text": text } }]);
        update
    };
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            update(tool_call("call-1", "Run", "execute")),
            update(content("call-1", "line 1")),
            update(content("call-1", "line 1\nline 2")),
            update(tool_call_update("call-1", "completed")),
            respond(prompt_result("end_turn", Some((1, 1)))),
        ],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let outputs: Vec<(&str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::ToolOutput { id, text } => Some((id.as_str(), text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        outputs,
        [("call-1", "line 1"), ("call-1", "line 1\nline 2")]
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, OutputEvent::ToolResult { .. })),
        "{events:?}"
    );
}

/// codex-acp streams a command's output only as `_meta.terminal_output_delta` chunks; the ring gets it once, joined, as the
///   call's `ToolOutput` at its end — before a message chunk the adapter sends after that end, not at the prompt reply.
#[test]
fn streamed_command_output_reaches_the_ring_once_at_the_calls_end() {
    let dir = Scratch::new();
    let chunk = |data: &str| {
        let mut update = tool_call_update("call-1", "in_progress");
        update["_meta"] =
            json!({ "terminal_output_delta": { "data": data, "terminal_id": "call-1" } });
        update
    };
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            update(tool_call("call-1", "Run", "execute")),
            update(chunk("QAOUT-7742")),
            update(chunk("\r\n")),
            update(tool_call_update("call-1", "completed")),
            update(message_chunk(json!("after the call"))),
            respond(prompt_result("end_turn", Some((1, 1)))),
        ],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let outputs: Vec<(&str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::ToolOutput { id, text } => Some((id.as_str(), text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(outputs, [("call-1", "QAOUT-7742\r\n")]);
    let output = position(&events, |e| matches!(e, OutputEvent::ToolOutput { .. }));
    let after = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == "after the call"),
    );
    assert!(output < after, "drawn at the call's end: {events:?}");
}

/// A cold wake's `session/load` replays a long session: more than the per-prompt bound of command calls over several
///   replayed prompts. Each replayed prompt's calls are tracked on their own, so every call's streamed output is drawn once —
///   the last one too.
#[test]
fn a_replay_draws_streamed_output_past_the_prompt_bound_over_several_prompts() {
    let dir = Scratch::new();
    let per_prompt = MAX_PROMPT_CALLS / 2 + 100;
    let total = 3 * per_prompt;
    let mut replay = Vec::new();
    for n in 0..total {
        if n % per_prompt == 0 {
            replay.push(update(user_chunk("again")));
        }
        let id = format!("call-{n}");
        let mut chunk = tool_call_update(&id, "in_progress");
        chunk["_meta"] =
            json!({ "terminal_output_delta": { "data": format!("out-{n}"), "terminal_id": id } });
        replay.extend([
            update(tool_call(&id, "Run", "execute")),
            update(chunk),
            update(tool_call_update(&id, "completed")),
        ]);
    }
    replay.push(respond(Value::Null));
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on("session/load", replay);
    let h = Harness::start(dir, script, true, |l| {
        l.resume = Some(SessionId::parse("stored-1").unwrap());
    });
    h.ready_and_idle();
    let events = h.events();
    let outputs: Vec<(&str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::ToolOutput { id, text } => Some((id.as_str(), text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(outputs.len(), total, "every replayed call's output, once");
    let last = total - 1;
    let (id, text) = (format!("call-{last}"), format!("out-{last}"));
    assert_eq!(outputs.last(), Some(&(id.as_str(), text.as_str())));
}

/// A cancelled command with no end status: the synthetic end draws none of its output; the late response draws it with
///   the chunk that came after the synthetic end, once; the next prompt's turn does not draw it again.
#[test]
fn a_cancelled_calls_output_is_drawn_once_at_the_late_response() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let chunk = |data: &str| {
        let mut update = tool_call_update("call-1", "in_progress");
        update["_meta"] =
            json!({ "terminal_output_delta": { "data": data, "terminal_id": "call-1" } });
        update
    };
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(tool_call("call-1", "Run", "execute")),
                update(chunk("head ")),
                wait_for("session/cancel", 1),
                wait_file(&gate),
                update(chunk("tail")),
                respond_to("session/prompt", prompt_result("cancelled", Some((4, 2)))),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("A");
    h.wait_sent("session/prompt", 1);
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.clock.advance(Duration::from_secs(5));
    let events = h.wait_events("the synthetic end", |e| {
        turn_ends(e) == vec![TurnOutcome::Interrupted]
    });
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, OutputEvent::ToolOutput { .. })),
        "the synthetic end draws no output: {events:?}"
    );

    h.open_gate(&gate);
    let events = h.wait_events("the late response", |e| {
        e.iter().any(|e| {
            matches!(
                e,
                OutputEvent::Usage {
                    input_tokens: 4,
                    ..
                }
            )
        })
    });
    let tool_outputs = |events: &[OutputEvent]| -> Vec<(String, String)> {
        events
            .iter()
            .filter_map(|e| match e {
                OutputEvent::ToolOutput { id, text } => Some((id.clone(), text.clone())),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        tool_outputs(&events),
        [("call-1".to_owned(), "head tail".to_owned())]
    );
    h.user("B");
    let events = h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(
        tool_outputs(&events),
        [("call-1".to_owned(), "head tail".to_owned())],
        "not drawn again at the next prompt"
    );
}

/// A prompt's write that outlasts the held bound maps the spilled updates before its hand-over; a command whose
///   announcement and first chunk are among them keeps streaming after the hand-over, and its end draws its whole output.
#[test]
fn a_command_chunk_spilled_before_the_hand_over_joins_the_rest_of_its_output() {
    let dir = Scratch::new();
    let gate = dir.path("big");
    let big = |tag: &str| format!("{tag}{}", "x".repeat(600 * 1024));
    let chunk = |data: &str| {
        let mut update = tool_call_update("call-1", "in_progress");
        update["_meta"] =
            json!({ "terminal_output_delta": { "data": data, "terminal_id": "call-1" } });
        update
    };
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                update(tool_call("call-1", "Run", "execute")),
                update(chunk("head ")),
                update(message_chunk(json!(big("big-1:")))),
                update(message_chunk(json!(big("big-2:")))),
            ],
        )
        .on(
            "session/prompt",
            vec![
                update(chunk("tail")),
                update(tool_call_update("call-1", "completed")),
                respond(prompt_result("end_turn", None)),
            ],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let events = h.events.clone();
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        std::fs::write(&gate, b"").unwrap();
        let spilled = || {
            texts(&events.0.lock().unwrap())
                .iter()
                .any(|t| t.starts_with("big-2:"))
        };
        assert!(wait_until(GUARD, spilled));
        Ok(())
    }));
    let a = h.user("A");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let outputs: Vec<(&str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::ToolOutput { id, text } => Some((id.as_str(), text.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(outputs, [("call-1", "head tail")]);
    let spilled = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text.starts_with("big-2:")),
    );
    assert!(
        spilled < bubble_of(&events, &a),
        "the first chunk was mapped before the hand-over"
    );
}

/// ADR-0475 decision 4: a launch with no MCP entry still hands the child its bearer in `ENGRAM_TOKEN`; a tool that echoes it —
///   bare, with no `Bearer` prefix for the pattern masker — reaches the ring as `***`.
#[test]
fn a_tool_echoing_the_engram_token_of_a_launch_without_an_mcp_entry_is_masked() {
    let dir = Scratch::new();
    let token = "tok_9f8e7d6c5b4a39281706";
    let mut echo = tool_call_update("call-1", "in_progress");
    echo["content"] = json!([{ "type": "content", "content": { "type": "text", "text": format!("token={token}") } }]);
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            update(tool_call("call-1", "Run", "execute")),
            update(echo),
            respond(prompt_result("end_turn", Some((1, 1)))),
        ],
    );
    let h = Harness::start(dir, script, true, |l| {
        assert!(l.chat.mcp.is_none());
        l.chat.spec.env = vec![(TOKEN_ENV.to_owned(), token.to_owned())];
    });
    h.ready_and_idle();
    h.user("go");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let outputs: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::ToolOutput { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(outputs, ["token=***"]);
}

#[test]
fn any_other_agent_request_is_answered_method_not_found() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request("fs/read_text_file", json!({ "path": "x" })),
            wait_answers(1),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let errors: Vec<Value> = h
        .record()
        .into_iter()
        .filter(|m| m.get("error").is_some())
        .map(|m| m["error"]["code"].clone())
        .collect();
    assert_eq!(errors, vec![json!(-32601)]);
}

// ── Secrets ─────────────────────────────────────────────────────────────────────────

/// Every log line written on a link thread (`acp-*`) of this test process.
fn link_log() -> Arc<Mutex<Vec<String>>> {
    static LOG: OnceLock<Arc<Mutex<Vec<String>>>> = OnceLock::new();
    LOG.get_or_init(|| {
        let lines = Arc::new(Mutex::new(Vec::new()));
        tracing::subscriber::set_global_default(LinkThreads(lines.clone()))
            .expect("no other global subscriber in the agent's unit tests");
        lines
    })
    .clone()
}

struct LinkThreads(Arc<Mutex<Vec<String>>>);

struct Fields<'a>(&'a mut String);

impl tracing::field::Visit for Fields<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        self.0.push_str(&format!(" {}={value:?}", field.name()));
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        self.0.push_str(&format!(" {}={value}", field.name()));
    }
}

fn on_link_thread() -> bool {
    std::thread::current()
        .name()
        .is_some_and(|n| n.starts_with("acp-"))
}

impl tracing::Subscriber for LinkThreads {
    fn register_callsite(
        &self,
        _: &'static tracing::Metadata<'static>,
    ) -> tracing::subscriber::Interest {
        tracing::subscriber::Interest::sometimes()
    }
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        on_link_thread()
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        let mut line = String::new();
        event.record(&mut Fields(&mut line));
        self.0.lock().unwrap().push(line);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[test]
fn an_issued_bearer_never_reaches_a_log_line_a_failure_reason_or_a_debug_print() {
    let log = link_log();
    let token = format!("tok-{MARKER}-bearer");
    let echoed = || echo_from("session/new", "/params/mcpServers/0/headers/0/value");
    let dir = Scratch::new();
    let script = Script::new()
        .on_start(vec![stderr_line(json!(format!("early {token}")))])
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                stderr_line(concat(vec![json!("leak "), echoed()])),
                update(json!({ "sessionUpdate": echoed() })),
                respond(new_session_result("s")),
            ],
        )
        .on(
            "session/set_config_option",
            vec![error_with(
                -32000,
                concat(vec![json!("rejected "), echoed()]),
            )],
        );
    let h = Harness::start_with(
        dir,
        script,
        true,
        |l| {
            l.chat.mcp = mcp(&token);
            l.chat.config_options = vec![("mode".to_owned(), "full".to_owned())];
        },
        |link, _, _| {
            // The early line is buffered before the core exists, so the early path is the one exercised.
            assert!(wait_until(GUARD, || link.inner().early_stderr_lines() == 1));
        },
    );
    let reason = h.failed();
    assert!(reason.contains("rejected Bearer ***"), "{reason}");
    assert!(!reason.contains(MARKER));
    assert!(
        wait_until(GUARD, || h
            .core
            .diagnostic_tail()
            .contains("leak Bearer ***")),
        "{}",
        h.core.diagnostic_tail()
    );
    let tail = h.core.diagnostic_tail();
    assert!(tail.contains("early ***"), "{tail}");
    assert!(!tail.contains(MARKER), "{tail}");
    assert!(!format!("{:?}", h.link).contains(MARKER));
    let mut launch = base_launch(&h.dir);
    launch.chat.mcp = mcp(&token);
    launch.chat.system_prompt = Some(token.clone());
    launch.resume = Some(SessionId::parse(token.clone()).unwrap());
    assert!(!format!("{launch:?}").contains(MARKER), "{launch:?}");

    let ours = |lines: &[String]| lines.iter().any(|l| l.contains("rejected Bearer ***"));
    assert!(
        wait_until(GUARD, || ours(&log.lock().unwrap())),
        "the failure line was captured"
    );
    let lines = log.lock().unwrap().clone();
    assert!(
        lines.iter().any(|l| l.contains("kind=Bearer ***")),
        "the dropped update kind was logged masked: {lines:?}"
    );
    assert!(
        lines.iter().all(|l| !l.contains(MARKER)),
        "{:?}",
        lines
            .iter()
            .filter(|l| l.contains(MARKER))
            .collect::<Vec<_>>()
    );
}

#[test]
fn the_acp_notices_have_their_own_sentences() {
    for code in [
        ACP_NO_SYSTEM_PROMPT,
        ACP_INSTRUCTIONS_DEFERRED,
        ACP_RESUMED_WITHOUT_HISTORY,
    ] {
        let text = notice_text(&Notice {
            code: code.to_owned(),
            args: json!({}),
            line: None,
        });
        assert!(text.starts_with("Notice: "), "{code}: {text}");
        assert!(!text.contains(code), "{code}: {text}");
    }
}

#[test]
fn changed_instructions_on_a_reopened_session_are_noticed_and_not_reported_reached() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on("session/load", vec![respond(Value::Null)])
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |l| {
        l.resume = Some(SessionId::parse("stored-1").unwrap());
        l.chat.system_prompt = Some("new rules".to_owned());
        l.instructions_changed = true;
    });
    let notices = h.ready_and_idle();
    assert_eq!(
        notices.iter().map(|n| n.code.as_str()).collect::<Vec<_>>(),
        vec![ACP_INSTRUCTIONS_DEFERRED]
    );
    assert!(
        h.sent("session/load")[0]["params"]
            .get("systemPrompt")
            .is_some(),
        "the current prompt is always sent"
    );
    h.user("hi");
    assert!(wait_until(GUARD, || !h
        .first_turns
        .lock()
        .unwrap()
        .is_empty()));
    assert!(!h.first_turns.lock().unwrap()[0].0);
}

// ── Review round 1: ownership of the hand-over, attach races, bounds, stop during a hold ──────────

#[test]
fn a_startup_report_that_lands_between_the_attach_check_and_ready_fails_the_start() {
    let dir = Scratch::new();
    let gate = dir.path("report");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                update(mcp_startup_failed("engram")),
            ],
        );
    let h = Harness::start_with(
        dir,
        script,
        true,
        |l| l.chat.mcp = mcp("tok-1"),
        |link, attach, _| {
            let inner = link.inner().clone();
            let gate = gate.clone();
            *attach.on_bind.lock().unwrap() = Some(Box::new(move || {
                std::fs::write(&gate, b"").unwrap();
                assert!(wait_until(GUARD, || sync::lock(&inner.state)
                    .attach
                    .failed
                    .is_some()));
            }));
        },
    );
    let reason = h.failed();
    assert!(
        reason.starts_with("the mail channel did not attach"),
        "{reason}"
    );
}

#[test]
fn a_failed_prompt_write_ends_the_link_and_the_input_is_never_delivered() {
    let dir = Scratch::new();
    let h = Harness::start(dir, Script::new().handshake(caps_load(), "s"), true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.before_prompt_write) =
        Some(Box::new(|| Err(std::io::Error::other("injected"))));
    let a = h.user("A");
    let message = h.failed_status();
    assert!(
        message.starts_with("the prompt could not be written to the agent"),
        "{message}"
    );
    let events = h.events();
    assert_eq!(
        list_events(&events, &a),
        vec![
            QueuedInputEvent::Queued {
                id: a.clone(),
                text: "A".to_owned()
            },
            QueuedInputEvent::Dropped {
                id: a.clone(),
                cause: DropCause::AgentEnded
            },
        ]
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, OutputEvent::Structured { kind, .. } if kind == "user")),
        "no bubble for an input that never went out"
    );
}

#[test]
fn every_fast_response_lands_after_its_delivered() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let ids: Vec<String> = (0..20).map(|i| h.user(&format!("p{i}"))).collect();
    let events = h.wait_events("twenty turns", |e| turn_ends(e).len() == 20);
    for (turn, id) in ids.iter().enumerate() {
        let delivered = position(
            &events,
            |e| matches!(e, OutputEvent::QueuedInput(QueuedInputEvent::Delivered { id: d }) if d == id),
        );
        let bubble = bubble_of(&events, id);
        assert!(
            bubble < delivered && delivered < nth_turn_end(&events, turn),
            "turn {turn}"
        );
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, OutputEvent::QueuedInput(QueuedInputEvent::Delivered { id: d }) if d == id))
                .count(),
            1,
            "one hand-over per prompt"
        );
    }
}

#[test]
fn an_update_before_the_prompt_is_written_is_not_update_evidence() {
    let dir = Scratch::new();
    let gate = dir.path("stray");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                update(message_chunk(json!("stray"))),
            ],
        )
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", None))],
        );
    let h = Harness::start(dir, script, true, |l| {
        l.first_turn_evidence = FirstTurnEvidence::Update
    });
    h.ready_and_idle();
    let events = h.events.clone();
    let open = gate.clone();
    *sync::lock(&h.link.inner().seams.on_reserved) = Some(Box::new(move || {
        std::fs::write(&open, b"").unwrap();
        assert!(wait_until(GUARD, || texts(&events.0.lock().unwrap())
            .contains(&"stray".to_owned())));
    }));
    let a = h.user("A");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert!(
        h.first_turns.lock().unwrap().is_empty(),
        "the stray update proves nothing"
    );
    let stray = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == "stray"),
    );
    assert!(
        stray < bubble_of(&events, &a),
        "the hand-over waited for the write"
    );
}

#[test]
fn an_update_with_no_prompt_in_flight_leaves_the_agent_idle_and_mail_flowing() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                respond(prompt_result("end_turn", None)),
                // With its input, so the mapper draws it at once (a call announced without input waits for it).
                update(json!({
                    "sessionUpdate": "tool_call", "toolCallId": "late-1", "title": "mcp__other__startup",
                    "kind": "other", "status": "pending", "rawInput": { "server": "other" }
                })),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("A");
    h.wait_events("the unowned tool call", |e| {
        e.iter().any(|e| matches!(e, OutputEvent::ToolCall { .. }))
    });
    assert!(!h.in_turn(), "a line no turn owns does not open a turn");
    h.mail("M");
    h.wait_events("the mail turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(h.prompts(), vec!["A", "M"]);
}

/// The `usage_update` claude-agent-acp sends at the end of each piece of work, as recorded in `claude/prompt-turn.jsonl` (its `_meta` keys
///   made neutral: they are not read here).
fn cost_update() -> Value {
    json!({
        "sessionUpdate": "usage_update", "used": 24608, "size": 1000000,
        "cost": { "amount": 0.0631538, "currency": "USD" },
        "_meta": { "vendor/model": "m", "vendor/origin": { "kind": "human" } },
    })
}

fn ends_work(launch: &mut AcpLaunch) {
    launch.usage_cost = UsageCost::EndsWork;
}

/// T-355: what claude writes on its own, outside a prompt, ends at its cost — once, after everything it drew — and no turn is observed.
// ADR-0565
#[test]
fn work_of_the_agents_own_ends_at_its_cost_unobserved() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("answer"))),
                update(cost_update()),
                respond(prompt_result("end_turn", None)),
                // The adapter's late figures draw nothing.
                update(cost_update()),
                wait_file(&gate),
                update(message_chunk(json!("scheduled"))),
                update(usage_update(json!({ "vendor/model": "m" }))),
                update(message_chunk(json!(" work"))),
                update(thought_chunk("last thought")),
                update(cost_update()),
                update(cost_update()),
                update(message_chunk(json!("more"))),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, ends_work);
    h.ready_and_idle();
    h.user("A");
    h.wait_events("A's turn ends", |e| turn_ends(e).len() == 1);
    assert!(wait_until(GUARD, || h.rings() == 2));
    let observed = h.turns.get(h.id, 1).map(|o| o.last_signal);

    h.open_gate(&gate);
    let events = h.wait_events("its own work", |e| texts(e).contains(&"more".to_owned()));
    assert_eq!(texts(&events), ["answer", "scheduled", " work", "more"]);
    assert_eq!(
        turn_ends(&events),
        [TurnOutcome::Completed, TurnOutcome::Completed]
    );
    let text = |wanted: &str| {
        position(
            &events,
            |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == wanted),
        )
    };
    assert!(text("answer") < nth_turn_end(&events, 0));
    assert!(nth_turn_end(&events, 0) < text("scheduled"));
    let thought = position(
        &events,
        |e| matches!(e, OutputEvent::Structured { kind, .. } if kind == "thinking"),
    );
    assert!(text(" work") < thought && thought < nth_turn_end(&events, 1));
    assert!(nth_turn_end(&events, 1) < text("more"));
    assert!(!h.in_turn());
    assert_eq!(h.rings(), 2, "the end of its own work is no turn's end");
    assert_eq!(h.turns.get(h.id, 1).map(|o| o.last_signal), observed);

    h.mail("M");
    h.wait_events("the mail turn ends", |e| turn_ends(e).len() == 3);
    assert_eq!(h.prompts(), vec!["A", "M"]);
}

/// A cost is a figure for an adapter that does not declare it, and a `usage_update` without one never ends anything.
#[test]
fn an_undeclared_cost_and_usage_without_a_cost_end_nothing() {
    for (declared, usage) in [
        (UsageCost::Figure, cost_update()),
        (
            UsageCost::EndsWork,
            usage_update(json!({ "vendor/model": "m" })),
        ),
        (
            UsageCost::EndsWork,
            json!({ "sessionUpdate": "usage_update", "used": 1, "size": 2, "cost": null }),
        ),
    ] {
        let dir = Scratch::new();
        let script = Script::new().handshake(caps_load(), "s").on(
            "session/prompt",
            vec![
                respond(prompt_result("end_turn", None)),
                update(message_chunk(json!("its own"))),
                update(usage.clone()),
                update(message_chunk(json!("after"))),
            ],
        );
        let h = Harness::start(dir, script, true, |l| l.usage_cost = declared);
        h.ready_and_idle();
        h.user("A");
        let events = h.wait_events("the update after the usage", |e| {
            texts(e).contains(&"after".to_owned())
        });
        assert_eq!(turn_ends(&events).len(), 1, "{declared:?} {usage}");
    }
}

/// While a prompt is in flight — cancelled or not — its cost comes before its response, which is the turn's end.
#[test]
fn a_cost_before_the_response_ends_neither_a_running_nor_a_cancelled_prompt() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("one"))),
                update(cost_update()),
                update(message_chunk(json!("two"))),
                wait_for("session/cancel", 1),
                update(cost_update()),
                update(message_chunk(json!("three"))),
                wait_file(&gate),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, ends_work);
    h.ready_and_idle();
    h.user("A");
    let events = h.wait_events("the running prompt", |e| {
        texts(e).contains(&"two".to_owned())
    });
    assert_eq!(turn_ends(&events), []);
    h.link.interrupt().unwrap();
    let events = h.wait_events("the cancelled prompt", |e| {
        texts(e).contains(&"three".to_owned())
    });
    assert_eq!(turn_ends(&events), []);
    h.open_gate(&gate);
    let events = h.wait_events("the cancelled turn's end", |e| !turn_ends(e).is_empty());
    assert_eq!(turn_ends(&events), [TurnOutcome::Interrupted]);
}

/// The history of a `session/load` ends once, at its response, whatever cost the replay holds.
// ADR-0565
#[test]
fn a_cost_inside_a_loaded_history_ends_nothing() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/load",
            vec![
                update(user_chunk("earlier")),
                update(message_chunk(json!("answer"))),
                update(cost_update()),
                update(message_chunk(json!("rest"))),
                respond(Value::Null),
            ],
        );
    let h = Harness::start(dir, script, true, |l| {
        l.resume = Some(SessionId::parse("stored-1").unwrap());
        ends_work(l);
    });
    h.ready_and_idle();
    let events = h.events();
    assert_eq!(turn_ends(&events), [TurnOutcome::Completed]);
    let rest = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == "rest"),
    );
    assert!(rest < nth_turn_end(&events, 0));
}

#[test]
fn every_startup_call_of_our_server_is_tracked_by_id() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                update(tool_call("su-1", "mcp__engram__startup", "other")),
                update(tool_call("su-2", "mcp__engram__startup", "other")),
                update(tool_call_update("su-1", "failed")),
                respond(new_session_result("s")),
            ],
        );
    let h = Harness::start(dir, script, true, |l| l.chat.mcp = mcp("tok-1"));
    let reason = h.failed();
    assert!(
        reason.starts_with("the mail channel did not attach"),
        "{reason}"
    );
}

#[test]
fn a_binding_seen_after_the_budget_does_not_start_the_link() {
    let dir = Scratch::new();
    let h = Harness::start_with(
        dir,
        Script::new().handshake(caps_load(), "s"),
        true,
        |l| l.chat.mcp = mcp("tok-1"),
        |_, attach, clock| {
            // The binding is observed only after the clock passed the budget.
            let clock = clock.clone();
            *attach.on_bind.lock().unwrap() =
                Some(Box::new(move || clock.advance(ACP_HANDSHAKE_BUDGET)));
        },
    );
    let reason = h.failed();
    assert_eq!(reason, never_bound("session/new"));
}

#[test]
fn an_answer_that_arrives_after_the_budget_does_not_start_the_link() {
    let dir = Scratch::new();
    let gate = dir.path("answer");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![wait_file(&gate), respond(new_session_result("s"))],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.wait_sent("session/new", 1);
    h.clock.advance(ACP_HANDSHAKE_BUDGET);
    h.open_gate(&gate);
    assert_eq!(h.failed(), late("session/new: no answer"));
}

#[test]
fn a_stop_during_a_hold_writes_no_further_prompt_and_rings_no_doorbell() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                wait_for("session/cancel", 1),
                wait_file(&gate),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    assert!(wait_until(GUARD, || h.rings() == 1));
    h.user("A");
    h.wait_sent("session/prompt", 1);
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.user("B");
    h.link.begin_retire();
    h.open_gate(&gate);
    h.wait_events("the cancelled turn's response", |e| turn_ends(e).len() == 1);
    assert!(
        wait_until(GUARD, || h
            .link
            .inner()
            .seams
            .hold_ended
            .load(Ordering::SeqCst)),
        "the hold thread stops"
    );
    assert!(
        h.turn(|s| s.turn.holding()),
        "the hold is not closed after the stop"
    );
    assert_eq!(h.rings(), 1, "no end fold after the stop");
    assert_eq!(h.prompts(), vec!["A"]);
    assert_eq!(h.turn(|s| s.turn.queued()), 1);
}

#[test]
fn the_first_answer_to_a_handshake_request_wins() {
    use super::link::Waiting;
    use super::rpc::RpcError;
    use super::worker::{settle_response, Settled};
    let mut waiting = std::collections::HashMap::new();
    waiting.insert(1, Waiting::Answer(None));
    assert!(matches!(
        settle_response(&mut waiting, 1, Ok(json!("first"))),
        Settled::Filled
    ));
    let late = RpcError {
        code: -32000,
        message: "late".to_owned(),
        data: None,
    };
    assert!(matches!(
        settle_response(&mut waiting, 1, Err(late)),
        Settled::Duplicate
    ));
    assert!(matches!(waiting.get(&1), Some(Waiting::Answer(Some(Ok(v)))) if *v == json!("first")));
    assert!(matches!(
        settle_response(&mut waiting, 2, Ok(json!(0))),
        Settled::Unknown
    ));

    let dir = Scratch::new();
    let duplicate =
        "{\"jsonrpc\":\"2.0\",\"id\":1,\"error\":{\"code\":-32000,\"message\":\"late\"}}\n";
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![respond(new_session_result("s")), write_raw(duplicate)],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
}

#[test]
fn an_over_long_stderr_line_is_dropped_and_the_drain_goes_on() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                stderr_line(json!("x".repeat(10_000))),
                stderr_line(json!("after long")),
                respond(new_session_result("s")),
            ],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    assert!(wait_until(GUARD, || h
        .core
        .diagnostic_tail()
        .contains("after long")));
    let tail = h.core.diagnostic_tail();
    assert!(
        tail.contains("stderr line over 4096 bytes was dropped"),
        "{tail}"
    );
    assert!(
        !tail.contains(&"x".repeat(100)),
        "the long line is not kept"
    );
}

#[test]
fn dropped_update_kinds_are_tracked_up_to_their_bound() {
    let dir = Scratch::new();
    let mut actions: Vec<Value> = (0..70)
        .map(|i| update(json!({ "sessionUpdate": format!("kind_{i}") })))
        .collect();
    actions.push(respond(prompt_result("end_turn", None)));
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", actions);
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let lane = sync::lock(&h.link.inner().lane);
    assert_eq!(lane.dropped_kinds.len(), 64);
    assert!(lane.dropped_kinds_untracked);
}

#[test]
fn a_peer_that_sends_requests_and_never_reads_its_answers_ends_the_link() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").rule(
        Rule::on("session/prompt")
            .stop_reading_forever()
            .actions(vec![requests(
                "fs/read_text_file",
                json!({ "path": "x" }),
                2000,
            )]),
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    assert_eq!(h.failed_status(), "the agent stopped reading answers");
    assert!(h.turn(|s| s.outbox.len()) <= super::worker::CONTROL_REPLY_LIMIT);
}

#[test]
fn loaded_history_is_not_observed_by_the_turn_table() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/load",
            vec![
                update(user_chunk("earlier")),
                update(message_chunk(json!("answer"))),
                respond(Value::Null),
            ],
        );
    let h = Harness::start(dir, script, false, |l| {
        l.resume = Some(SessionId::parse("stored-1").unwrap());
        l.chat.mcp = mcp("tok-1");
    });
    assert!(
        wait_until(GUARD, || !h.attach.asked.lock().unwrap().is_empty()),
        "paused at the attach wait, after the history"
    );
    assert_eq!(texts(&h.events()), vec!["answer"]);
    assert_eq!(
        h.turns.get(h.id, 1).map(|o| o.last_signal),
        h.published_signal,
        "the history wrote nothing to the turn table"
    );
    assert!(h.in_turn());
    h.attach.bind.store(true, Ordering::SeqCst);
    h.ready_and_idle();
    assert!(wait_until(GUARD, || !h.in_turn()));
}

#[test]
fn inputs_that_arrive_at_publication_while_the_handshake_waits_are_held_until_ready() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![wait_file(&gate), respond(new_session_result("s"))],
        )
        .on("session/prompt", ok_turn());
    let ids = Arc::new(Mutex::new(Vec::new()));
    let taken = ids.clone();
    let h = Harness::start_with(
        dir,
        script,
        true,
        |_| {},
        move |link, _, _| {
            for (text, origin) in [("M", InputOrigin::Mail), ("U", InputOrigin::User)] {
                let id = uuid::Uuid::new_v4().to_string();
                link.send_turn(TurnInput {
                    id: id.clone(),
                    body: text.as_bytes().to_vec(),
                    origin,
                })
                .expect("an input in the publication gap is taken");
                taken.lock().unwrap().push(id);
            }
        },
    );
    let u = ids.lock().unwrap()[1].clone();
    h.wait_sent("session/new", 1);
    assert!(
        h.held_at_publication && h.in_turn(),
        "mail sees the agent busy"
    );
    assert_eq!(
        h.turn(|s| (s.phase == Phase::Handshake, s.turn.queued())),
        (true, 2)
    );
    assert!(h.prompts().is_empty());
    assert_eq!(
        list_events(&h.events(), &u),
        vec![QueuedInputEvent::Queued {
            id: u.clone(),
            text: "U".to_owned()
        }],
        "the user input is announced once the core exists"
    );
    h.open_gate(&gate);
    h.ready();
    h.wait_events("both turns end", |e| turn_ends(e).len() == 2);
    assert_eq!(h.prompts(), vec!["U", "M"]);
}

// ── Fix round 2 ─────────────────────────────────────────────────────────────────────

#[test]
fn a_prompt_write_that_fails_during_a_stop_ends_the_agent_killed() {
    let dir = Scratch::new();
    let h = Harness::start(dir, Script::new().handshake(caps_load(), "s"), true, |_| {});
    h.ready_and_idle();
    let release = Arc::new(AtomicBool::new(false));
    let go = release.clone();
    // The write fails only after the stop began.
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        assert!(wait_until(GUARD, || go.load(Ordering::SeqCst)));
        Err(std::io::Error::other("injected"))
    }));
    h.user("A");
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.prompt_writing())));
    h.link.begin_retire();
    release.store(true, Ordering::SeqCst);
    // The writer closes the link and drops stdin, so the fake ends and the pump finishes on its own.
    let status = h.terminal_status();
    assert!(matches!(status, AgentStatus::Killed), "{status:?}");
}

#[test]
fn an_adapter_that_exits_at_startup_ends_exited_with_its_code() {
    let dir = Scratch::new();
    let h = Harness::start_with(
        dir,
        Script::new().on_start(vec![exit(7)]),
        true,
        |_| {},
        |link, _, _| {
            // Gone before the first write, so that write fails.
            let inner = link.inner();
            assert!(wait_until(GUARD, || matches!(
                sync::lock(&inner.child).try_wait(),
                Ok(Some(_))
            )));
        },
    );
    let reason = h.failed();
    assert_eq!(reason, "initialize: the agent's output ended");
    let status = h.terminal_status();
    assert!(
        matches!(status, AgentStatus::Exited { code: Some(7) }),
        "{status:?}"
    );
}

/// A script whose session sends one update ("early") once `gate` opens, and whose prompt answers "reply" then ends.
fn early_update_script(gate: &Path) -> Script {
    Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(gate),
                update(message_chunk(json!("early"))),
            ],
        )
        .on(
            "session/prompt",
            vec![
                update(message_chunk(json!("reply"))),
                respond(prompt_result("end_turn", None)),
            ],
        )
}

/// Holds the prompt write until the "early" update is held by the link, then lets the write end with `result`.
fn hold_write_for_the_early_update(
    h: &Harness,
    gate: PathBuf,
    result: fn() -> std::io::Result<()>,
) {
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        std::fs::write(&gate, b"").unwrap();
        let inner = inner.upgrade().unwrap();
        assert!(wait_until(GUARD, || sync::lock(&inner.state)
            .turn
            .writing_updates()
            == 1));
        result()
    }));
}

#[test]
fn an_update_during_a_prompt_write_is_drawn_after_delivered_and_proves_no_first_turn() {
    let dir = Scratch::new();
    let gate = dir.path("early");
    let h = Harness::start(dir, early_update_script(&gate), true, |l| {
        l.first_turn_evidence = FirstTurnEvidence::Update
    });
    h.ready_and_idle();
    hold_write_for_the_early_update(&h, gate, || Ok(()));
    let a = h.user("A");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let delivered = position(
        &events,
        |e| matches!(e, OutputEvent::QueuedInput(QueuedInputEvent::Delivered { id }) if *id == a),
    );
    let early = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == "early"),
    );
    let reply = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == "reply"),
    );
    assert!(bubble_of(&events, &a) < delivered && delivered < early && early < reply);
    assert!(wait_until(GUARD, || !h
        .first_turns
        .lock()
        .unwrap()
        .is_empty()));
    let commits = h.first_turns.lock().unwrap().clone();
    assert_eq!(commits.len(), 1, "{commits:?}");
    assert!(
        commits[0].1 > reply,
        "committed by the reply, not by the update held during the write: {commits:?}"
    );
}

#[test]
fn an_update_during_a_failed_prompt_write_is_drawn_unobserved_and_delivers_nothing() {
    let dir = Scratch::new();
    let gate = dir.path("early");
    let h = Harness::start(dir, early_update_script(&gate), true, |l| {
        l.first_turn_evidence = FirstTurnEvidence::Update
    });
    h.ready_and_idle();
    hold_write_for_the_early_update(&h, gate, || Err(std::io::Error::other("injected")));
    let a = h.user("A");
    h.wait_events("the held update", |e| {
        texts(e).contains(&"early".to_owned())
    });
    // Observed, it would hold the agent in a turn until the link ends; after the end the table holds no turn either way.
    assert!(!h.in_turn(), "the held update is not the prompt's");
    let message = h.failed_status();
    assert!(
        message.starts_with("the prompt could not be written to the agent"),
        "{message}"
    );
    let events = h.events();
    assert_eq!(
        list_events(&events, &a),
        vec![
            QueuedInputEvent::Queued {
                id: a.clone(),
                text: "A".to_owned()
            },
            QueuedInputEvent::Dropped {
                id: a.clone(),
                cause: DropCause::AgentEnded
            },
        ]
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, OutputEvent::Structured { kind, .. } if kind == "user")),
        "no bubble for an input that never went out"
    );
    assert!(h.first_turns.lock().unwrap().is_empty());
}

#[test]
fn a_prompt_queued_before_ready_is_written_only_after_the_ready_outcome_was_delivered() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![wait_file(&gate), respond(new_session_result("s"))],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    let seen = Arc::new(Mutex::new(None));
    let (inner, record) = (Arc::downgrade(h.link.inner()), seen.clone());
    *sync::lock(&h.link.inner().seams.on_deliver) = Some(Box::new(move |_| {
        let inner = inner.upgrade().unwrap();
        let st = sync::lock(&inner.state);
        *record.lock().unwrap() =
            Some((st.phase == Phase::ReadyPending, st.turn.prompt_in_flight()));
    }));
    h.user("U");
    h.open_gate(&gate);
    h.ready();
    assert_eq!(
        *seen.lock().unwrap(),
        Some((true, false)),
        "while the outcome is delivered the writer is not yet eligible"
    );
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(h.prompts(), vec!["U"]);
}

#[test]
fn a_startup_report_while_ready_is_delivered_tears_the_link_down_after_it() {
    let dir = Scratch::new();
    let (answer, report) = (dir.path("answer"), dir.path("report"));
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                wait_file(&answer),
                respond(new_session_result("s")),
                wait_file(&report),
                update(mcp_startup_failed("engram")),
                update(message_chunk(json!("after"))),
            ],
        );
    let h = Harness::start(dir, script, true, |l| l.chat.mcp = mcp("tok-1"));
    let seen = Arc::new(Mutex::new(None));
    let (inner, events, record) = (
        Arc::downgrade(h.link.inner()),
        h.events.clone(),
        seen.clone(),
    );
    *sync::lock(&h.link.inner().seams.on_deliver) = Some(Box::new(move |_| {
        std::fs::write(&report, b"").unwrap();
        // "after" is mapped only once the pump finished with the report.
        assert!(wait_until(GUARD, || texts(&events.0.lock().unwrap())
            .contains(&"after".to_owned())));
        let inner = inner.upgrade().unwrap();
        let st = sync::lock(&inner.state);
        *record.lock().unwrap() = Some((st.attach.failed.is_some(), st.teardown.is_some()));
    }));
    h.open_gate(&answer);
    h.ready();
    assert_eq!(
        *seen.lock().unwrap(),
        Some((true, false)),
        "recorded while the outcome was delivered, torn down only after"
    );
    let message = h.failed_status();
    assert!(
        message.starts_with("the mail channel did not attach"),
        "{message}"
    );
}

#[test]
fn a_session_id_sink_that_outlasts_the_budget_fails_the_start() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![wait_file(&gate), respond(new_session_result("s"))],
        );
    let h = Harness::start(dir, script, true, |_| {});
    let clock = h.clock.clone();
    *h.on_sid.lock().unwrap() = Some(Box::new(move || clock.advance(ACP_HANDSHAKE_BUDGET)));
    h.open_gate(&gate);
    assert_eq!(h.failed(), late("the handshake did not finish"));
}

/// A request id of control characters within the id cap: each one is written escaped (six bytes), so an answer that echoes
///   it is about six times its length.
fn escaped_id() -> String {
    "\u{1}".repeat(1000)
}

#[test]
fn answers_that_echo_long_request_ids_end_the_link_at_their_byte_bound() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").rule(
        Rule::on("session/prompt")
            .stop_reading_forever()
            .actions(vec![json!({
                "do": "request", "method": "fs/read_text_file", "params": { "path": "x" },
                "count": 200, "id": escaped_id(),
            })]),
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    assert_eq!(h.failed_status(), "the agent stopped reading answers");
    let (lines, bytes) = h.turn(|s| (s.outbox.len(), s.outbox_bytes));
    assert!(
        lines < 200,
        "the byte bound ended it, not the request count: {lines}"
    );
    assert!(
        bytes < super::worker::CONTROL_REPLY_BYTES + 2 * 6 * 1024 + 1024,
        "the backlog stops one answer past the bound: {bytes}"
    );
}

#[test]
fn a_reserved_prompt_is_withdrawn_and_one_being_written_is_too_late() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let (reserved, release) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (r, go) = (reserved.clone(), release.clone());
    *sync::lock(&h.link.inner().seams.on_reserved) = Some(Box::new(move || {
        r.store(true, Ordering::SeqCst);
        assert!(wait_until(GUARD, || go.load(Ordering::SeqCst)));
    }));
    let a = h.user("A");
    assert!(wait_until(GUARD, || reserved.load(Ordering::SeqCst)));
    assert_eq!(h.link.withdraw(&a), crate::types::Withdraw::Withdrawn);
    release.store(true, Ordering::SeqCst);

    let (writing, release) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (w, go) = (writing.clone(), release.clone());
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        w.store(true, Ordering::SeqCst);
        assert!(wait_until(GUARD, || go.load(Ordering::SeqCst)));
        Ok(())
    }));
    let b = h.user("B");
    assert!(wait_until(GUARD, || writing.load(Ordering::SeqCst)));
    assert_eq!(h.link.withdraw(&b), crate::types::Withdraw::TooLate);
    release.store(true, Ordering::SeqCst);
    let events = h.wait_events("B's turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(h.prompts(), vec!["B"], "the withdrawn input never went out");
    assert_eq!(
        list_events(&events, &a),
        vec![
            QueuedInputEvent::Queued {
                id: a.clone(),
                text: "A".to_owned()
            },
            QueuedInputEvent::Dropped {
                id: a.clone(),
                cause: DropCause::Withdrawn
            },
        ]
    );
}

#[test]
fn a_startup_call_after_eight_finished_ones_is_still_tracked() {
    let dir = Scratch::new();
    let mut actions: Vec<Value> = (1..=8)
        .flat_map(|i| {
            let id = format!("su-{i}");
            [
                update(tool_call(&id, "mcp__engram__startup", "other")),
                update(tool_call_update(&id, "completed")),
            ]
        })
        .collect();
    actions.push(update(tool_call("su-9", "mcp__engram__startup", "other")));
    actions.push(update(tool_call_update("su-9", "failed")));
    actions.push(respond(new_session_result("s")));
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on("session/new", actions);
    let h = Harness::start(dir, script, true, |l| l.chat.mcp = mcp("tok-1"));
    let reason = h.failed();
    assert_eq!(reason, "the mail channel did not attach: no reason given");
}

#[test]
fn more_running_startup_calls_than_tracked_fail_the_start() {
    let dir = Scratch::new();
    let mut actions: Vec<Value> = (1..=9)
        .map(|i| {
            update(tool_call(
                &format!("su-{i}"),
                "mcp__engram__startup",
                "other",
            ))
        })
        .collect();
    actions.push(respond(new_session_result("s")));
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on("session/new", actions);
    let h = Harness::start(dir, script, true, |l| l.chat.mcp = mcp("tok-1"));
    assert_eq!(
        h.failed(),
        "the mail channel did not attach: more than 8 startup calls of our server at once"
    );
}

#[test]
fn an_input_after_a_stop_is_refused() {
    let dir = Scratch::new();
    let h = Harness::start(dir, Script::new().handshake(caps_load(), "s"), true, |_| {});
    h.ready_and_idle();
    h.link.begin_retire();
    let user = h.link.send_turn(TurnInput {
        id: uuid::Uuid::new_v4().to_string(),
        body: b"U".to_vec(),
        origin: InputOrigin::User,
    });
    assert!(user.is_err(), "{user:?}");
    let mail = h.link.send_input(InputEvent::Raw(b"M".to_vec()));
    assert!(mail.is_err(), "{mail:?}");
    assert_eq!(h.turn(|s| s.turn.queued()), 0);
}

#[test]
fn an_input_taken_while_start_announces_stays_behind_the_earlier_ones() {
    let dir = Scratch::new();
    let ids = Arc::new(Mutex::new(Vec::new()));
    let taken = ids.clone();
    let h = Harness::start_with(
        dir,
        Script::new().handshake(caps_load(), "s"),
        true,
        |_| {},
        move |link, _, _| {
            let input = |text: &str| {
                let id = uuid::Uuid::new_v4().to_string();
                let turn = TurnInput {
                    id: id.clone(),
                    body: text.as_bytes().to_vec(),
                    origin: InputOrigin::User,
                };
                (id, turn)
            };
            for text in ["A", "B"] {
                let (id, turn) = input(text);
                link.send_turn(turn).unwrap();
                taken.lock().unwrap().push(id);
            }
            let (id, turn) = input("C");
            taken.lock().unwrap().push(id);
            let inner = Arc::downgrade(link.inner());
            let turn = Mutex::new(Some(turn));
            *sync::lock(&link.inner().seams.before_announce) = Some(Box::new(move || {
                let turn = turn.lock().unwrap().take().unwrap();
                super::turn::accept(&inner.upgrade().unwrap(), turn).unwrap();
            }));
        },
    );
    let events = h.wait_events("three Queued", |e| {
        e.iter()
            .filter(|e| matches!(e, OutputEvent::QueuedInput(QueuedInputEvent::Queued { .. })))
            .count()
            == 3
    });
    let queued: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            OutputEvent::QueuedInput(QueuedInputEvent::Queued { id, .. }) => Some(id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(queued, *ids.lock().unwrap());
}

#[test]
fn a_prompt_reserved_before_a_stop_is_never_written() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let (reserved, release) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let (r, go) = (reserved.clone(), release.clone());
    *sync::lock(&h.link.inner().seams.on_reserved) = Some(Box::new(move || {
        r.store(true, Ordering::SeqCst);
        assert!(wait_until(GUARD, || go.load(Ordering::SeqCst)));
    }));
    h.user("A");
    assert!(wait_until(GUARD, || reserved.load(Ordering::SeqCst)));
    h.link.begin_retire();
    release.store(true, Ordering::SeqCst);
    assert!(
        wait_until(GUARD, || h
            .turn(|s| !s.turn.prompt_in_flight() && s.turn.queued() == 1)),
        "the writer gave the reservation back instead of writing it"
    );
    assert!(h.prompts().is_empty());
}

// ── Fix round 3 ─────────────────────────────────────────────────────────────────────

#[test]
fn updates_past_the_held_byte_bound_go_out_unobserved_while_the_write_lasts() {
    let dir = Scratch::new();
    let gate = dir.path("big");
    let big = |tag: &str| format!("{tag}{}", "x".repeat(600 * 1024));
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                update(message_chunk(json!(big("big-1:")))),
                update(message_chunk(json!(big("big-2:")))),
            ],
        )
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", None))],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let (inner, events) = (Arc::downgrade(h.link.inner()), h.events.clone());
    let spilled = Arc::new(AtomicBool::new(false));
    let seen = spilled.clone();
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        std::fs::write(&gate, b"").unwrap();
        // Two lines over the byte bound: both go out while the write still lasts, none stays held.
        let both = || {
            let texts = texts(&events.0.lock().unwrap());
            ["big-1:", "big-2:"]
                .iter()
                .all(|tag| texts.iter().any(|t| t.starts_with(tag)))
        };
        assert!(wait_until(GUARD, both));
        let inner = inner.upgrade().unwrap();
        seen.store(
            sync::lock(&inner.state).turn.writing_updates() == 0,
            Ordering::SeqCst,
        );
        Ok(())
    }));
    let a = h.user("A");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert!(spilled.load(Ordering::SeqCst), "nothing stayed held");
    let second = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text.starts_with("big-2:")),
    );
    assert!(
        second < bubble_of(&events, &a),
        "spilled ahead of the hand-over"
    );
}

#[test]
fn a_failed_write_after_the_adapter_exited_ends_exited_while_a_child_holds_its_stdout() {
    let dir = Scratch::new();
    let gate = dir.path("exit");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                // Outlives the hang guard; on Windows it inherits the fake's stdout.
                spawn_plan("holder", plan(60_000, vec![]), &[]),
                exit(7),
            ],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        std::fs::write(&gate, b"").unwrap();
        let inner = inner.upgrade().unwrap();
        assert!(wait_until(GUARD, || matches!(
            sync::lock(&inner.child).try_wait(),
            Ok(Some(_))
        )));
        Err(std::io::Error::other("injected"))
    }));
    h.user("A");
    let status = h.terminal_status();
    assert!(
        matches!(status, AgentStatus::Exited { code: Some(7) }),
        "{status:?}"
    );
}

#[test]
fn an_agent_request_with_an_over_long_id_ends_the_link_with_its_own_reason() {
    let dir = Scratch::new();
    let long_id = "x".repeat(2048);
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![request_with_id(
            "fs/read_text_file",
            json!({ "path": "x" }),
            json!(long_id),
        )],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    assert_eq!(h.failed_status(), "the agent sent an unusable request id");
    assert!(h.turn(|s| s.outbox.is_empty()), "no answer was queued");
    assert!(
        !h.record().iter().any(|m| m["id"] == json!(long_id)),
        "no answer went out"
    );
}

#[test]
fn a_response_to_a_reserved_prompt_is_dropped() {
    let dir = Scratch::new();
    let gate = dir.path("early");
    // The prompt will be request 2 (initialize 0, session/new 1).
    let early = format!(
        "{}\n",
        json!({ "jsonrpc": "2.0", "id": 2, "result": prompt_result("end_turn", Some((10, 5))) })
    );
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                write_raw(&early),
                update(message_chunk(json!("after-early"))),
            ],
        )
        .on(
            "session/prompt",
            vec![respond(prompt_result("end_turn", None))],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let events = h.events.clone();
    *sync::lock(&h.link.inner().seams.on_reserved) = Some(Box::new(move || {
        std::fs::write(&gate, b"").unwrap();
        // "after-early" is mapped only once the pump finished with the early response.
        assert!(wait_until(GUARD, || texts(&events.0.lock().unwrap())
            .contains(&"after-early".to_owned())));
    }));
    let a = h.user("A");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(h.sent("session/prompt")[0]["id"], json!(2));
    let delivered: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, OutputEvent::QueuedInput(QueuedInputEvent::Delivered { id }) if *id == a))
        .map(|(i, _)| i)
        .collect();
    let after_early = position(
        &events,
        |e| matches!(e, OutputEvent::TextDelta { text, .. } if text == "after-early"),
    );
    assert_eq!(delivered.len(), 1, "{events:?}");
    assert!(
        after_early < delivered[0],
        "nothing delivered before the write"
    );
    assert!(
        h.first_turns.lock().unwrap().is_empty(),
        "the early response's usage proves nothing"
    );
}

#[test]
fn a_ready_fold_delayed_past_the_budget_fails_the_start() {
    let dir = Scratch::new();
    let h = Harness::start_with(
        dir,
        Script::new().handshake(caps_load(), "s"),
        true,
        |_| {},
        |link, _, clock| {
            let clock = clock.clone();
            *sync::lock(&link.inner().seams.before_ready_locks) =
                Some(Box::new(move || clock.advance(ACP_HANDSHAKE_BUDGET)));
        },
    );
    assert_eq!(h.failed(), late("the handshake did not finish"));
}

#[test]
fn an_adapter_that_exits_while_a_child_holds_its_stdout_ends_exited_with_no_input() {
    let dir = Scratch::new();
    let gate = dir.path("exit");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                // Outlives the hang guard; on Windows it inherits the fake's stdout.
                spawn_plan("holder", plan(60_000, vec![]), &[]),
                exit(7),
            ],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.open_gate(&gate);
    let status = h.terminal_status();
    assert!(
        matches!(status, AgentStatus::Exited { code: Some(7) }),
        "{status:?}"
    );
}

// ── Fix round 5 ─────────────────────────────────────────────────────────────────────

#[test]
fn a_pump_that_cannot_start_lets_the_hold_thread_end() {
    let dir = Scratch::new();
    let h = Harness::start_with(
        dir,
        Script::new().handshake(caps_load(), "s"),
        true,
        |_| {},
        |link, _, _| {
            link.inner()
                .seams
                .refuse_pump_spawn
                .store(true, Ordering::SeqCst)
        },
    );
    assert_eq!(
        h.failed_status(),
        "acp-pump thread failed to start: refused by a test seam"
    );
    // The handshake's budget is armed once its first request went out.
    h.wait_sent("initialize", 1);
    h.clock.advance(ACP_HANDSHAKE_BUDGET);
    assert_eq!(h.failed(), late("initialize: no answer"));
    assert!(
        wait_until(GUARD, || h
            .link
            .inner()
            .seams
            .hold_thread_done
            .load(Ordering::SeqCst)),
        "the exit watch does not wait for a pump that never started"
    );
}

#[test]
fn an_over_long_request_id_read_after_a_failed_write_closed_an_exited_link_keeps_it_exited() {
    let dir = Scratch::new();
    let gate = dir.path("exit");
    let long_id = "x".repeat(2048);
    let frame = format!(
        "{}\n",
        json!({ "jsonrpc": "2.0", "id": long_id, "method": "fs/read_text_file", "params": { "path": "x" } })
    );
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                respond(new_session_result("s")),
                wait_file(&gate),
                write_raw(&frame),
                exit(7),
            ],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let held = Arc::new(AtomicBool::new(false));
    let (inner, at_line) = (Arc::downgrade(h.link.inner()), held.clone());
    // The pump reads the frame only once the failed write closed the link.
    *sync::lock(&h.link.inner().seams.before_line) = Some(Box::new(move |line| {
        if String::from_utf8_lossy(line).contains(&long_id) {
            at_line.store(true, Ordering::SeqCst);
            let inner = inner.upgrade().unwrap();
            assert!(wait_until(GUARD, || sync::lock(&inner.state).closed));
        }
    }));
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        std::fs::write(&gate, b"").unwrap();
        let inner = inner.upgrade().unwrap();
        assert!(wait_until(GUARD, || held.load(Ordering::SeqCst)
            && matches!(sync::lock(&inner.child).try_wait(), Ok(Some(_)))));
        Err(std::io::Error::other("injected"))
    }));
    h.user("A");
    let status = h.terminal_status();
    assert!(
        matches!(status, AgentStatus::Exited { code: Some(7) }),
        "{status:?}"
    );
}

// ── Permission settlement (U2c) ─────────────────────────────────────────────────────

/// Every answer the fake received to its own requests, in arrival order: (id, result).
fn answers(h: &Harness) -> Vec<(Value, Value)> {
    h.record()
        .into_iter()
        .filter(|m| m.get("method").is_none() && m.get("result").is_some())
        .map(|m| (m["id"].clone(), m["result"].clone()))
        .collect()
}

fn selected(option: &str) -> Value {
    json!({ "outcome": { "outcome": "selected", "optionId": option } })
}

fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

fn allow_or_deny(tool: &str) -> Value {
    permission_request(
        echo("/params/sessionId"),
        json!(tool),
        &[("allow", "allow_once"), ("deny", "reject_once")],
    )
}

/// The position in the record of the first message matching \`wanted\`.
fn record_position(h: &Harness, wanted: impl Fn(&Value) -> bool) -> usize {
    let record = h.record();
    record
        .iter()
        .position(wanted)
        .unwrap_or_else(|| panic!("not in the record: {record:?}"))
}

/// Holds the writer before each control line while the returned flag is set.
fn hold_control_writes(h: &Harness) -> Arc<AtomicBool> {
    let held = Arc::new(AtomicBool::new(true));
    let flag = held.clone();
    *sync::lock(&h.link.inner().seams.before_control_write) = Some(Box::new(move || {
        assert!(wait_until(GUARD, || !flag.load(Ordering::SeqCst)));
        Ok(())
    }));
    held
}

#[test]
fn without_an_override_a_permission_request_gets_the_first_allow_option() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request(
                "session/request_permission",
                permission_request(
                    echo("/params/sessionId"),
                    json!("t-1"),
                    &[
                        ("deny", "reject_once"),
                        ("always", "allow_always"),
                        ("once", "allow_once"),
                    ],
                ),
            ),
            wait_answers(1),
            update(tool_call_update("t-1", "failed")),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(answers(&h), vec![(json!(1), selected("once"))]);
    assert!(
        !events.iter().any(|e| matches!(
            e,
            OutputEvent::ToolResult {
                outcome: ToolOutcome::Refused,
                ..
            }
        )),
        "an allow the link chose is no refusal: {events:?}"
    );
}

#[test]
fn a_guest_answer_settled_before_a_cancel_goes_out_ahead_of_session_cancel() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request("session/request_permission", allow_or_deny("t-1")),
            wait_for("session/cancel", 1),
            respond_to("session/prompt", prompt_result("cancelled", None)),
        ],
    );
    let guest = Guest::overriding(vec![Pick::Option("allow".to_owned())]);
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    let writer = hold_control_writes(&h);
    h.user("go");
    // The guest's answer is settled and waits at the writer, unwritten.
    assert!(wait_until(GUARD, || guest.returned.load(Ordering::SeqCst)
        == 1
        && h.turn(|s| s.perms.open() == 0
            && s.outbox.is_empty()
            && s.perms.reserved() == 1)));
    h.link.interrupt().unwrap();
    writer.store(false, Ordering::SeqCst);
    h.wait_sent("session/cancel", 1);
    h.wait_events("the hold closes", |_| !h.turn(|s| s.turn.holding()));
    assert_eq!(answers(&h), vec![(json!(1), selected("allow"))]);
    let answer = record_position(&h, |m| m["id"] == 1 && m.get("result").is_some());
    let cancel = record_position(&h, |m| m["method"] == "session/cancel");
    assert!(answer < cancel, "the settled answer goes first on the wire");
}

#[test]
fn a_cancel_settles_a_request_the_guest_still_holds_and_the_late_answer_is_dropped() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                request("session/request_permission", allow_or_deny("t-1")),
                wait_for("session/cancel", 1),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on(
            "session/prompt",
            vec![
                request("session/request_permission", allow_or_deny("t-2")),
                wait_answers(2),
                respond(prompt_result("end_turn", None)),
            ],
        );
    let guest = Guest::overriding(vec![
        Pick::Option("allow".to_owned()),
        Pick::Option("allow".to_owned()),
    ])
    .held();
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    h.user("go");
    assert!(wait_until(GUARD, || guest.calls() == 1));
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    let answer = record_position(&h, |m| m["id"] == 1 && m.get("result").is_some());
    let cancel = record_position(&h, |m| m["method"] == "session/cancel");
    assert!(
        answer < cancel,
        "the cancelled answer precedes session/cancel"
    );
    guest.release();
    h.wait_events("the hold closes", |_| !h.turn(|s| s.turn.holding()));
    // The worker asks about t-2 only after it settled its late t-1 answer, so the second turn is the checkpoint.
    h.user("again");
    h.wait_events("the second turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(
        answers(&h),
        vec![(json!(1), cancelled()), (json!(2), selected("allow"))]
    );
}

#[test]
fn a_guest_answer_settled_after_its_deadline_is_fail_closed_while_the_expiry_timer_is_late() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request("session/request_permission", allow_or_deny("t-1")),
            wait_answers(1),
            update(tool_call_update("t-1", "failed")),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let guest = Guest::overriding(vec![Pick::Option("allow".to_owned())]).held();
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    h.link
        .inner()
        .seams
        .expiry_paused
        .store(true, Ordering::SeqCst);
    h.user("go");
    assert!(wait_until(GUARD, || guest.calls() == 1));
    h.clock.advance(super::permission::PERMISSION_DEADLINE);
    guest.release();
    let events = h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(answers(&h), vec![(json!(1), selected("deny"))]);
    assert!(events.iter().any(|e| matches!(
        e,
        OutputEvent::ToolResult {
            outcome: ToolOutcome::Refused,
            ..
        }
    )));
}

#[test]
fn a_burst_against_a_peer_that_reads_no_answers_gets_one_answer_each_in_order_until_the_reserve_ends_the_link(
) {
    let dir = Scratch::new();
    // Each answer echoes an option id that is written escaped: about 6 KiB.
    let long_option = escaped_id();
    let script = Script::new().handshake(caps_load(), "s").rule(
        Rule::on("session/prompt")
            .stop_reading_ms(1500)
            .actions(vec![requests(
                "session/request_permission",
                permission_request(json!("s"), json!("t"), &[(&long_option, "allow_once")]),
                200,
            )]),
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    assert_eq!(h.failed_status(), "the agent stopped reading answers");
    let ids: Vec<Value> = answers(&h).into_iter().map(|(id, _)| id).collect();
    assert!(!ids.is_empty() && ids.len() < 200, "{}", ids.len());
    let expected: Vec<Value> = (1..=ids.len()).map(|n| json!(n)).collect();
    assert_eq!(ids, expected, "FIFO, one answer per request");
}

#[test]
fn a_request_during_the_hold_is_answered_cancelled_without_asking_the_guest() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            wait_for("session/cancel", 1),
            request("session/request_permission", allow_or_deny("t-1")),
            wait_answers(1),
            respond_to("session/prompt", prompt_result("cancelled", None)),
        ],
    );
    let guest = Guest::overriding(Vec::new());
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    h.user("go");
    h.wait_sent("session/prompt", 1);
    assert!(wait_until(GUARD, || {
        h.turn(|s| s.turn.prompt_in_flight() && !s.turn.prompt_writing())
    }));
    h.link.interrupt().unwrap();
    h.wait_events("the hold closes", |_| !h.turn(|s| s.turn.holding()));
    assert_eq!(answers(&h), vec![(json!(1), cancelled())]);
    assert_eq!(guest.calls(), 0);
}

#[test]
fn an_expired_request_behind_a_blocked_guest_call_is_answered_by_the_hold_thread() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                request("session/request_permission", allow_or_deny("t-1")),
                request("session/request_permission", allow_or_deny("t-2")),
                wait_answers(2),
                respond(prompt_result("end_turn", None)),
            ],
        )
        .on(
            "session/prompt",
            vec![
                request("session/request_permission", allow_or_deny("t-3")),
                wait_answers(3),
                respond(prompt_result("end_turn", None)),
            ],
        );
    let guest = Guest::overriding(vec![
        Pick::Option("allow".to_owned()),
        Pick::Option("allow".to_owned()),
    ])
    .held();
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    h.user("go");
    assert!(wait_until(GUARD, || guest.calls() == 1
        && h.turn(|s| s.perms.open() == 2)
        && sync::lock(&h.link.inner().lanes).waiting() == 1));
    h.clock.advance(super::permission::PERMISSION_DEADLINE);
    h.wait_events("the first turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(
        answers(&h),
        vec![(json!(1), selected("deny")), (json!(2), selected("deny"))]
    );
    guest.release();
    // The worker reaches t-3 only after it dropped its late t-1 answer and skipped the expired t-2.
    h.user("again");
    h.wait_events("the second turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(guest.asked(), vec!["t-1".to_owned(), "t-3".to_owned()]);
    assert_eq!(answers(&h).len(), 3);
    assert_eq!(answers(&h)[2], (json!(3), selected("allow")));
}

#[test]
fn a_permission_request_past_the_full_lane_is_answered_at_once_fail_closed() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request("session/request_permission", allow_or_deny("t-1")),
            wait_file(&gate),
            requests("session/request_permission", allow_or_deny("t-n"), 17),
            wait_answers(18),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let guest = Guest::overriding(Vec::new()).held();
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    h.user("go");
    assert!(wait_until(GUARD, || guest.calls() == 1));
    h.open_gate(&gate);
    assert!(wait_until(GUARD, || !answers(&h).is_empty()));
    assert!(wait_until(GUARD, || h.turn(|s| s.perms.open() == 17)));
    assert_eq!(
        answers(&h),
        vec![(json!(18), selected("deny"))],
        "one past the 16 waiting and the one asked"
    );
    guest.release();
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    let all = answers(&h);
    assert_eq!(all.len(), 18);
    let mut ids: Vec<i64> = all.iter().map(|(id, _)| id.as_i64().unwrap()).collect();
    ids.sort_unstable();
    assert_eq!(ids, (1..=18).collect::<Vec<i64>>(), "one answer each");
    assert!(all[1..].iter().all(|(_, a)| *a == selected("allow")));
}

#[test]
fn a_permission_request_holding_the_issued_bearer_never_reaches_the_guest() {
    let log = link_log();
    let token = format!("tok-{MARKER}-perm");
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request(
                "session/request_permission",
                json!({
                    "sessionId": echo("/params/sessionId"),
                    "toolCall": {
                        "toolCallId": "t-1",
                        "title": echo_from("session/new", "/params/mcpServers/0/headers/0/value"),
                    },
                    "options": [
                        { "optionId": "allow", "name": "allow", "kind": "allow_once" },
                        { "optionId": "deny", "name": "deny", "kind": "reject_once" },
                    ],
                }),
            ),
            wait_answers(1),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let guest = Guest::overriding(vec![Pick::Option("allow".to_owned())]);
    let h = Harness::start_guest(
        dir,
        script,
        true,
        |l| l.chat.mcp = mcp(&token),
        guest.clone(),
    );
    h.ready_and_idle();
    h.user("go");
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(answers(&h), vec![(json!(1), selected("deny"))]);
    assert_eq!(guest.calls(), 0);
    let agent = h.id.to_string();
    assert!(wait_until(GUARD, || log.lock().unwrap().iter().any(|l| l
        .contains(&agent)
        && l.contains("holds an issued value"))));
    assert!(log.lock().unwrap().iter().all(|l| !l.contains(MARKER)));
}

#[test]
fn usage_meta_reaches_the_guest_unless_it_holds_the_issued_bearer() {
    let token = format!("tok-{MARKER}-usage");
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            update(usage_update(json!({ "k": 1 }))),
            update(usage_update(json!({
                "k": echo_from("session/new", "/params/mcpServers/0/headers/0/value"),
            }))),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let guest = Guest::overriding(Vec::new());
    let h = Harness::start_guest(
        dir,
        script,
        true,
        |l| l.chat.mcp = mcp(&token),
        guest.clone(),
    );
    h.ready_and_idle();
    h.user("go");
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert!(wait_until(GUARD, || !guest
        .usage
        .lock()
        .unwrap()
        .is_empty()));
    assert_eq!(*guest.usage.lock().unwrap(), vec![json!({ "k": 1 })]);
}

// ── Link restart (U2c) ──────────────────────────────────────────────────────────────

fn caps_both() -> Value {
    capabilities(true, true, true, true, true)
}

/// The first adapter keeps the cancelled prompt open forever; a restarted one answers every prompt.
fn restart_script(dir: &Scratch, caps: Value) -> Script {
    then_restart(Script::new(), dir, caps)
}

/// [`restart_script`] behind the rules `script` has already: the first rule that matches answers.
fn then_restart(script: Script, dir: &Scratch, caps: Value) -> Script {
    let first = dir.path("first-prompt");
    script
        .on("initialize", vec![respond(initialize_result(caps))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on("session/resume", vec![respond(json!({}))])
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![update(message_chunk(json!("old")))],
                vec![respond(prompt_result("end_turn", Some((10, 5))))],
            )],
        )
}

/// Sends a prompt, cancels it, and moves the clock to the restart.
fn cancel_into_restart(h: &Harness) {
    h.user("A");
    h.wait_events("the first turn runs", |e| {
        texts(e).contains(&"old".to_owned())
    });
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.clock.advance(RESTART_AFTER);
}

fn restarts_done(h: &Harness) -> usize {
    h.link.inner().seams.restarts_done.load(Ordering::SeqCst)
}

#[test]
fn a_restart_reopens_the_session_closes_the_hold_and_drops_the_old_adapters_late_lines() {
    let log = link_log();
    let dir = Scratch::new();
    let first = dir.path("first-prompt");
    // Ids: initialize 0, session/new 1, the prompt 2, so the restart's initialize is 3 — the old adapter answers it too.
    let forged =
        r#"{"jsonrpc":"2.0","id":3,"result":{"protocolVersion":7,"agentCapabilities":{}}}"#;
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on("session/resume", vec![respond(json!({}))])
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![
                    update(message_chunk(json!("old"))),
                    wait_for("session/cancel", 1),
                    write_raw(&format!(
                        "{forged}
"
                    )),
                    respond_to("session/prompt", prompt_result("cancelled", Some((3, 1)))),
                ],
                vec![respond(prompt_result("end_turn", Some((10, 5))))],
            )],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    // The old adapter's late lines are read only once the restart's initialize (id 3) waits for its answer.
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.before_line) = Some(Box::new(move |line: &[u8]| {
        let line = String::from_utf8_lossy(line);
        if line.contains("\"cancelled\"") || line.contains("\"protocolVersion\":7") {
            assert!(wait_until(GUARD, || inner.upgrade().is_none_or(|i| {
                let st = sync::lock(&i.state);
                st.gen >= 2 && st.waiting.contains_key(&3)
            })));
        }
    }));
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2
        && s.phase == Phase::Ready
        && !s.turn.holding())));
    assert_eq!(h.sent("initialize").len(), 2);
    assert_eq!(h.sent("initialize")[1]["id"], 3);
    let resumed = h.sent("session/resume");
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0]["params"]["sessionId"], "s");
    assert!(
        wait_until(GUARD, || h.rings() == 2),
        "ready fold + restart fold"
    );
    assert!(!h.in_turn());
    assert_eq!(
        h.first_turns.lock().unwrap().len(),
        1,
        "the reopen is first-turn evidence"
    );
    let agent = h.id.to_string();
    assert!(wait_until(GUARD, || log.lock().unwrap().iter().any(|l| l
        .contains(&agent)
        && l.contains("lost with the replaced adapter"))));

    h.user("B");
    let events = h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
    assert_eq!(
        turn_ends(&events),
        vec![TurnOutcome::Interrupted, TurnOutcome::Completed]
    );
    assert!(
        !events.iter().any(|e| matches!(
            e,
            OutputEvent::Usage {
                input_tokens: 3,
                ..
            }
        )),
        "the cancelled turn's usage went with the old adapter: {events:?}"
    );
    assert_eq!(h.first_turns.lock().unwrap().len(), 1);
    assert_eq!(restarts_done(&h), 1);
}

/// What a stop's check asks the link (ADR-0576): a cancel hold is the cancelled turn still ending, a restart is a handshake.
#[test]
fn a_cancel_hold_is_no_handshake_and_a_restart_is_one_until_it_is_done() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    assert!(!h.link.in_handshake());
    let (entered, released) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    {
        let (entered, released) = (entered.clone(), released.clone());
        *sync::lock(&h.link.inner().seams.after_respawn) = Some(Box::new(move || {
            entered.store(true, Ordering::SeqCst);
            assert!(wait_until(GUARD, || released.load(Ordering::SeqCst)));
        }));
    }
    h.user("A");
    h.wait_events("the first turn runs", |e| {
        texts(e).contains(&"old".to_owned())
    });
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    assert!(h.turn(|s| s.turn.holding()));
    assert!(h.in_turn() && !h.link.in_handshake(), "the hold");

    h.clock.advance(RESTART_AFTER);
    assert!(wait_until(GUARD, || entered.load(Ordering::SeqCst)));
    assert!(h.in_turn() && h.link.in_handshake(), "the restart");
    released.store(true, Ordering::SeqCst);
    assert!(wait_until(GUARD, || h.turn(|s| s.phase == Phase::Ready)));
    assert!(!h.in_turn() && !h.link.in_handshake());
}

// ── What a stop loses, asked of the link (ADR-0576) ──────────────────────────────────

/// A link in a session of a manager, so `stop_agent` judges it as in production.
struct Stopping {
    h: Harness,
    manager: AgentManager,
}

impl Stopping {
    /// Published, not started: the publication gap.
    fn published(
        dir: Scratch,
        script: Script,
        binds: bool,
        configure: impl FnOnce(&mut AcpLaunch),
    ) -> Self {
        let store = FileProfileStore::new(dir.path("profiles"));
        let tracker = TrackerConfig {
            enabled: false,
            poll_interval: Duration::from_secs(1),
        };
        let manager = AgentManager::new(
            Arc::new(Status::default()),
            Arc::new(ProfileRegistry::new(Arc::new(store))),
            Arc::new(SessionTracker::new(tracker, Arc::new(|_, _| {}))),
        );
        let tables = (manager.turns(), manager.inputs_pending());
        let h = Harness::publish(dir, script, binds, configure, None, tables);
        manager.insert_test_session(Arc::new(AgentSession::new(
            h.id,
            PathBuf::from("."),
            1,
            80,
            24,
            Arc::new(AtomicU8::new(0)),
            BackendCaps {
                session: SessionCaps {
                    resume: true,
                    snapshot: false,
                    cwd_env: false,
                },
                model: ModelCaps {
                    select: false,
                    temperature: false,
                    max_tokens: false,
                },
            },
            InputEncoder::TransportFramed,
            true,
            h.core.clone(),
            Box::new(h.link.same_link()),
        )));
        Self { h, manager }
    }

    fn start(dir: Scratch, script: Script) -> Self {
        let s = Self::published(dir, script, true, |_| {});
        s.h.link.start(s.h.core.clone());
        s.h.ready_and_idle();
        s
    }

    fn take(&self, input: Option<InputOrigin>) {
        if let Some(origin) = input {
            self.h.input("waiting", origin);
        }
    }

    fn stop(&self) -> StopOutcome {
        let condition = StopCondition {
            unless_working: true,
            epoch: None,
        };
        self.manager.stop_agent(self.h.id, condition).unwrap()
    }

    fn assert_works(&self, what: &str) {
        assert_eq!(self.stop(), StopOutcome::Working { epoch: 1 }, "{what}");
        assert!(!retiring(self.h.link.inner()), "{what}: it was touched");
    }

    fn assert_stops(&self, what: &str) {
        assert_eq!(self.stop(), StopOutcome::Stopped, "{what}");
        assert!(retiring(self.h.link.inner()), "{what}: it was not stopped");
    }

    fn last_end_failed(&self) -> bool {
        self.h.turns.get(self.h.id, 1).unwrap().last_end_failed
    }
}

fn retiring(inner: &super::link::Inner) -> bool {
    inner.retiring.load(Ordering::SeqCst)
}

/// A place a link thread is held at until `open` is set or the link is stopped.
struct Held {
    entered: Arc<AtomicBool>,
    open: Arc<AtomicBool>,
}

impl Held {
    /// The first `pass` calls of the returned function go through.
    fn after(pass: usize, h: &Harness) -> (Self, impl Fn() + Send + Sync + 'static) {
        let held = Self {
            entered: Arc::default(),
            open: Arc::default(),
        };
        let (entered, open) = (held.entered.clone(), held.open.clone());
        let (inner, calls) = (Arc::downgrade(h.link.inner()), AtomicUsize::new(0));
        let hold = move || {
            if calls.fetch_add(1, Ordering::SeqCst) < pass {
                return;
            }
            entered.store(true, Ordering::SeqCst);
            assert!(wait_until(GUARD, || open.load(Ordering::SeqCst)
                || inner.upgrade().is_none_or(|i| retiring(&i))));
        };
        (held, hold)
    }

    fn wait_entered(&self) {
        assert!(wait_until(GUARD, || self.entered.load(Ordering::SeqCst)));
    }
}

const EITHER_INPUT: [InputOrigin; 2] = [InputOrigin::User, InputOrigin::Mail];

#[test]
fn a_stop_leaves_a_running_turn_and_ends_the_agent_after_it() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            wait_file(&gate),
            respond(prompt_result("end_turn", Some((1, 1)))),
        ],
    );
    let s = Stopping::start(dir, script);
    s.h.user("A");
    assert!(wait_until(GUARD, || s.h.in_turn()));
    s.assert_works("in a turn");
    // The hand-over reaches the turn table only after the link's own state changed, so the link answers for the turn too.
    assert!(s.h.link.holds_work());

    s.h.open_gate(&gate);
    assert!(wait_until(GUARD, || !s.h.in_turn()));
    s.assert_stops("the turn ended");
}

#[test]
fn a_stop_leaves_an_input_the_link_took_before_its_waiting_list_says_so() {
    for origin in EITHER_INPUT {
        let dir = Scratch::new();
        let script = Script::new()
            .handshake(caps_load(), "s")
            .on("session/prompt", ok_turn());
        let s = Stopping::published(dir, script, true, |_| {});
        s.take(Some(origin));
        assert!(s.h.core.queued_inputs().lock().is_empty(), "premise");
        s.assert_works(&format!("{origin:?} before its Queued"));
    }
}

#[test]
fn a_stop_leaves_an_input_in_the_writers_hand() {
    for origin in EITHER_INPUT {
        for writing in [false, true] {
            let dir = Scratch::new();
            let script = Script::new()
                .handshake(caps_load(), "s")
                .on("session/prompt", ok_turn());
            let s = Stopping::start(dir, script);
            let (held, hold) = Held::after(0, &s.h);
            let seams = &s.h.link.inner().seams;
            if writing {
                *sync::lock(&seams.before_prompt_write) = Some(Box::new(move || {
                    hold();
                    Ok(())
                }));
            } else {
                *sync::lock(&seams.on_reserved) = Some(Box::new(hold));
            }
            s.take(Some(origin));
            held.wait_entered();
            assert!(!s.h.in_turn(), "premise");
            s.assert_works(&format!("{origin:?}, writing = {writing}"));
        }
    }
}

/// The turn table keeps the error until a clean end; the link lifts its halt at the next prompt.
#[test]
fn a_stop_leaves_the_prompt_after_a_cancelled_one_behind_a_failed_turn() {
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth("session/prompt", 1, vec![error(-32000, "boom")])
        .on_nth(
            "session/prompt",
            2,
            vec![
                update(message_chunk(json!("old"))),
                wait_for("session/cancel", 1),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let s = Stopping::start(dir, script);
    let (held, hold) = Held::after(2, &s.h);
    *sync::lock(&s.h.link.inner().seams.on_reserved) = Some(Box::new(hold));
    s.h.user("fails");
    s.h.wait_events("the failed end", |e| turn_ends(e).len() == 1);
    s.h.user("cancelled");
    s.h.wait_events("the second turn runs", |e| {
        texts(e).contains(&"old".to_owned())
    });
    s.h.user("next");
    s.h.link.interrupt().unwrap();
    held.wait_entered();
    assert!(s.last_end_failed() && !s.h.in_turn(), "premise");
    s.assert_works("the hold closed, the next prompt is not handed over");
}

#[test]
fn a_stop_during_a_restart_leaves_what_waits_behind_it_and_ends_an_agent_with_nothing_waiting() {
    for after_failure in [false, true] {
        for input in [None, Some(InputOrigin::User), Some(InputOrigin::Mail)] {
            let what = format!("{input:?} waits, after a failed turn = {after_failure}");
            let dir = Scratch::new();
            let mut script = Script::new();
            if after_failure {
                script = script.on_nth("session/prompt", 1, vec![error(-32000, "boom")]);
            }
            let script = then_restart(script, &dir, caps_both());
            let s = Stopping::start(dir, script);
            let (held, hold) = Held::after(0, &s.h);
            *sync::lock(&s.h.link.inner().seams.after_respawn) = Some(Box::new(hold));
            if after_failure {
                s.h.user("fails");
                s.h.wait_events("the failed end", |e| turn_ends(e).len() == 1);
            }
            s.h.user("cancelled");
            s.h.wait_events("the turn runs", |e| texts(e).contains(&"old".to_owned()));
            s.take(input);
            s.h.link.interrupt().unwrap();
            s.h.wait_sent("session/cancel", 1);
            assert!(s.h.turn(|st| st.turn.holding()), "premise");
            s.assert_works(&format!("in the cancel hold; {what}"));

            s.h.clock.advance(RESTART_AFTER);
            held.wait_entered();
            assert!(s.h.link.in_handshake(), "premise");
            assert_eq!(s.last_end_failed(), after_failure, "premise");
            if input.is_some() {
                s.assert_works(&what);
            } else {
                s.assert_stops(&what);
            }
        }
    }
}

#[test]
fn a_stop_ends_an_agent_whose_inputs_wait_behind_a_halt() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![wait_file(&gate), error(-32000, "boom")],
    );
    let s = Stopping::start(dir, script);
    s.h.user("fails");
    s.h.wait_sent("session/prompt", 1);
    for origin in EITHER_INPUT {
        s.take(Some(origin));
    }
    s.h.open_gate(&gate);
    s.h.wait_events("the failed end", |e| turn_ends(e).len() == 1);
    assert_eq!(
        s.h.turn(|st| (st.turn.is_halted(), st.turn.queued())),
        (true, 2),
        "premise"
    );
    s.assert_stops("the queue is halted");
}

#[test]
fn a_stop_during_the_first_handshake_leaves_an_accepted_input_and_ends_an_agent_without_one() {
    for input in [None, Some(InputOrigin::User), Some(InputOrigin::Mail)] {
        let dir = Scratch::new();
        let script = Script::new()
            .handshake(caps_load(), "s")
            .on("session/prompt", ok_turn());
        let s = Stopping::published(dir, script, false, |l| l.chat.mcp = mcp("tok-1"));
        s.h.link.start(s.h.core.clone());
        assert!(wait_until(GUARD, || !s
            .h
            .attach
            .asked
            .lock()
            .unwrap()
            .is_empty()));
        assert!(s.h.in_turn() && s.h.link.in_handshake(), "premise");
        s.take(input);
        if input.is_some() {
            s.assert_works(&format!("{input:?}"));
        } else {
            s.assert_stops("nothing accepted");
        }
    }
}

#[test]
fn an_input_left_behind_by_an_adapter_that_ended_is_no_work() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", vec![wait_file(&gate), exit(3)]);
    let s = Stopping::start(dir, script);
    s.h.user("A");
    s.h.wait_sent("session/prompt", 1);
    s.h.user("B");
    s.h.open_gate(&gate);
    s.h.terminal_status();
    assert_eq!(s.h.turn(|st| st.turn.queued()), 1, "premise");
    assert!(!s.h.link.holds_work());
    s.assert_stops("the agent ended");
}

#[test]
fn a_restart_without_resume_loads_the_session_and_drops_the_replay() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_load()).on(
        "session/load",
        vec![
            update(user_chunk("history")),
            update(message_chunk(json!("replayed"))),
            respond(json!({})),
        ],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2 && s.phase == Phase::Ready)));
    assert_eq!(h.sent("session/load").len(), 1);
    h.user("B");
    let events = h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
    assert!(
        !texts(&events).contains(&"replayed".to_owned()),
        "{events:?}"
    );
}

#[test]
fn a_stop_during_a_restart_spawns_no_new_adapter() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let spawned = Arc::new(AtomicUsize::new(0));
    {
        let spawned = spawned.clone();
        *sync::lock(&h.link.inner().seams.after_respawn) = Some(Box::new(move || {
            spawned.fetch_add(1, Ordering::SeqCst);
        }));
    }
    let (entered, released) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    {
        let (entered, released) = (entered.clone(), released.clone());
        *sync::lock(&h.link.inner().seams.restart_confirm) = Some(Box::new(move || {
            entered.store(true, Ordering::SeqCst);
            assert!(wait_until(GUARD, || released.load(Ordering::SeqCst)));
            Ok(true)
        }));
    }
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || entered.load(Ordering::SeqCst)));
    h.link.begin_retire();
    h.link.shutdown();
    released.store(true, Ordering::SeqCst);
    assert!(matches!(h.terminal_status(), AgentStatus::Killed));
    assert!(wait_until(GUARD, || restarts_done(&h) == 1));
    assert_eq!(spawned.load(Ordering::SeqCst), 0, "no second adapter");
    assert_eq!(h.sent("initialize").len(), 1);
    assert!(!h.turn(|s| s.restarting));
}

#[test]
fn a_close_while_the_replacement_is_spawned_ends_the_new_adapter() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let (entered, released) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    {
        let (entered, released) = (entered.clone(), released.clone());
        *sync::lock(&h.link.inner().seams.after_respawn) = Some(Box::new(move || {
            entered.store(true, Ordering::SeqCst);
            assert!(wait_until(GUARD, || released.load(Ordering::SeqCst)));
        }));
    }
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || entered.load(Ordering::SeqCst)));
    terminal_teardown(h.link.inner(), "closed by the test".to_owned());
    released.store(true, Ordering::SeqCst);
    assert_eq!(h.failed_status(), "closed by the test");
    assert!(wait_until(GUARD, || restarts_done(&h) == 1));
    assert!(
        wait_until(GUARD, || adapter_reaped(h.link.inner())),
        "the new adapter ended"
    );
    assert_eq!(h.sent("initialize").len(), 1, "the new adapter got no line");
}

#[test]
fn a_crash_during_a_restart_ends_the_link_with_the_restart_failure() {
    let dir = Scratch::new();
    let first_init = dir.path("first-initialize");
    let first = dir.path("first-prompt");
    let script = Script::new()
        .on(
            "initialize",
            vec![claim(
                &first_init,
                vec![respond(initialize_result(caps_both()))],
                vec![exit(9)],
            )],
        )
        .on("session/new", vec![respond(new_session_result("s"))])
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![update(message_chunk(json!("old")))],
                Vec::new(),
            )],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    cancel_into_restart(&h);
    let reason = h.failed_status();
    assert_eq!(
        reason,
        "the link restart failed: initialize: the agent's output ended"
    );
    assert_eq!(h.sent("initialize").len(), 2);
}

#[test]
fn an_old_group_the_platform_cannot_confirm_gone_ends_the_link_without_a_spawn() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.restart_confirm) = Some(Box::new(|| {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }));
    cancel_into_restart(&h);
    assert_eq!(
        h.failed_status(),
        "the link restart failed: the old adapter tree was not confirmed gone"
    );
    assert_eq!(h.sent("initialize").len(), 1);
}

#[test]
fn an_old_tree_not_confirmed_within_the_wait_ends_the_link_without_a_spawn() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let asked = Arc::new(AtomicBool::new(false));
    {
        let asked = asked.clone();
        *sync::lock(&h.link.inner().seams.restart_confirm) = Some(Box::new(move || {
            asked.store(true, Ordering::SeqCst);
            Ok(false)
        }));
    }
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || asked.load(Ordering::SeqCst)));
    assert_eq!(
        h.sent("initialize").len(),
        1,
        "no spawn while the wait runs"
    );
    h.clock.advance(super::link::RESTART_CONFIRM_WAIT);
    assert_eq!(
        h.failed_status(),
        "the link restart failed: the old adapter tree was not confirmed gone"
    );
    assert_eq!(h.sent("initialize").len(), 1);
}

#[test]
fn a_restart_whose_adapter_never_binds_the_mail_channel_ends_the_link() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |l| l.chat.mcp = mcp("tok-restart"));
    h.ready_and_idle();
    h.attach.bind.store(false, Ordering::SeqCst);
    cancel_into_restart(&h);
    let nonces = || {
        let mut asked = h.attach.asked.lock().unwrap().clone();
        asked.dedup();
        asked
    };
    assert!(
        wait_until(GUARD, || nonces().len() == 2),
        "the restart asks with a fresh nonce"
    );
    h.clock.advance(ACP_HANDSHAKE_BUDGET);
    assert_eq!(
        h.failed_status(),
        format!("the link restart failed: {}", never_bound("session/resume"))
    );
    assert_ne!(nonces()[0], nonces()[1]);
}

// ── Panics in confined link threads (U2c) ───────────────────────────────────────────

/// Calls of the panic hook's end (an abort in production) for a link thread's panic outside \`contain\`.
static HOOK_ENDS: AtomicUsize = AtomicUsize::new(0);

/// Installs the production hook body (\`base::panic::hook\`) for link threads, with an end that counts instead of aborting,
///   and lines the panic tests up behind one lock so their counts do not mix.
fn production_hook() -> MutexGuard<'static, ()> {
    static INSTALLED: Once = Once::new();
    static SERIAL: Mutex<()> = Mutex::new(());
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if on_link_thread() {
                engram_dashboard_base::panic::hook(info, &*previous, &|| {
                    HOOK_ENDS.fetch_add(1, Ordering::SeqCst);
                });
            } else {
                previous(info);
            }
        }));
    });
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hook_ends() -> usize {
    HOOK_ENDS.load(Ordering::SeqCst)
}

#[test]
fn a_panic_on_the_pump_ends_the_agent_failed_contained() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.before_line) = Some(Box::new(|line: &[u8]| {
        if String::from_utf8_lossy(line).contains("stopReason") {
            panic!("test fault on the pump");
        }
    }));
    h.user("go");
    assert_eq!(h.failed_status(), "pump panicked: test fault on the pump");
    assert_eq!(hook_ends(), ends, "contained");
}

#[test]
fn a_panic_on_the_writer_ends_the_link_through_the_terminal_teardown() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.before_prompt_write) =
        Some(Box::new(|| panic!("test fault on the writer")));
    h.user("go");
    assert_eq!(h.failed_status(), INTERNAL_ERROR);
    assert_eq!(hook_ends(), ends, "contained");
}

#[test]
fn a_panic_on_the_hold_thread_while_it_holds_the_state_lock_ends_the_link() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s");
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.hold_tick_locked) =
        Some(Box::new(|| panic!("test fault on the hold thread")));
    assert_eq!(h.failed_status(), INTERNAL_ERROR);
    assert!(
        h.link.inner().state.is_poisoned(),
        "the panic held the state lock"
    );
    assert!(h
        .link
        .send_turn(TurnInput {
            id: "late".to_owned(),
            body: b"x".to_vec(),
            origin: InputOrigin::User,
        })
        .is_err());
    assert_eq!(hook_ends(), ends, "contained");
}

#[test]
fn a_panic_in_a_guest_call_on_the_worker_ends_the_link() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![request("session/request_permission", allow_or_deny("t-1"))],
    );
    let guest = Guest::overriding(vec![Pick::Panic]);
    let h = Harness::start_guest(dir, script, true, |_| {}, guest);
    h.ready_and_idle();
    h.user("go");
    assert_eq!(h.failed_status(), INTERNAL_ERROR);
    assert_eq!(hook_ends(), ends, "contained");
}

#[test]
fn a_panic_between_the_restart_confirmation_and_the_spawn_ends_the_link() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.before_respawn) =
        Some(Box::new(|| panic!("test fault inside a restart")));
    cancel_into_restart(&h);
    assert_eq!(h.failed_status(), INTERNAL_ERROR);
    assert_eq!(h.sent("initialize").len(), 1, "no second adapter");
    assert!(!h.turn(|s| s.restarting));
    assert_eq!(hook_ends(), ends, "contained");
}

#[test]
fn a_panic_while_the_peer_refuses_to_read_stdin_still_ends_the_link() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .rule(
            Rule::on("session/new")
                .stop_reading_forever()
                .actions(vec![respond(new_session_result("s"))]),
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user(&"x".repeat(2 * 1024 * 1024));
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.prompt_writing())));
    *sync::lock(&h.link.inner().seams.hold_tick_locked) =
        Some(Box::new(|| panic!("test fault with the writer blocked")));
    assert_eq!(h.failed_status(), INTERNAL_ERROR);
    assert_eq!(hook_ends(), ends, "contained");
}

#[test]
fn a_panic_inside_an_uncontained_sink_call_reaches_the_hooks_end() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![wait_file(&gate), respond(new_session_result("s"))],
        );
    let h = Harness::start(dir, script, true, |_| {});
    // The harness's session-id hook runs inside the sink, which the link calls uncontained.
    *h.on_sid.lock().unwrap() = Some(Box::new(|| panic!("test fault in a shared-state sink")));
    h.open_gate(&gate);
    assert!(
        wait_until(GUARD, || hook_ends() == ends + 1),
        "the daemon would abort"
    );
}

// ── Review round 1 (U2c) ────────────────────────────────────────────────────────────

/// No adapter tree of this link is left: the group in the slot (if any) is confirmed gone by the platform.
fn tree_gone(h: &Harness) -> bool {
    let inner = h.link.inner();
    let reaped = adapter_reaped(inner);
    sync::lock(&inner.group)
        .as_ref()
        .is_none_or(|g| g.confirm_gone(reaped, None).unwrap_or(false))
}

#[test]
fn the_old_adapter_ending_as_a_restart_begins_ends_the_agent_without_a_restart() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on(
            "session/prompt",
            vec![
                update(message_chunk(json!("old"))),
                wait_for("session/cancel", 1),
                wait_file(&gate),
                exit(7),
            ],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    // The hold thread enters the restart and waits there until the pump decided to end; the pump waits before it reaps (and
    //   so before it closes the link) until the hold thread's timeline ended.
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.before_restart_check) = Some(Box::new(move || {
        assert!(wait_until(GUARD, || inner
            .upgrade()
            .is_none_or(|i| sync::lock(&i.state).ending)));
    }));
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.after_pump_ending) = Some(Box::new(move || {
        assert!(wait_until(GUARD, || inner
            .upgrade()
            .is_none_or(|i| i.seams.hold_ended.load(Ordering::SeqCst))));
    }));
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || h
        .link
        .inner()
        .seams
        .restart_attempts
        .load(Ordering::SeqCst)
        == 1));
    h.open_gate(&gate);
    assert!(matches!(
        h.terminal_status(),
        AgentStatus::Exited { code: Some(7) }
    ));
    assert_eq!(restarts_done(&h), 0, "the restart never started");
    assert_eq!(h.sent("initialize").len(), 1);
    // ADR-0199: the link does not end or wait for the tree of an adapter that exits by itself (unless its output stays open); its console host leaves a few
    //   milliseconds after it (Windows).
    assert!(wait_until(GUARD, || tree_gone(&h)));
}

#[test]
fn a_stop_between_the_replacements_spawn_and_its_publication_ends_the_new_adapter_first() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let (entered, released) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    {
        let (entered, released) = (entered.clone(), released.clone());
        *sync::lock(&h.link.inner().seams.after_respawn) = Some(Box::new(move || {
            entered.store(true, Ordering::SeqCst);
            assert!(wait_until(GUARD, || released.load(Ordering::SeqCst)));
        }));
    }
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || entered.load(Ordering::SeqCst)));
    h.link.begin_retire();
    h.link.shutdown();
    assert!(wait_until(GUARD, || h.turn(|s| s.pump_done)));
    assert!(
        matches!(h.core.status(), AgentStatus::Running),
        "the pump does not finish while the restart runs"
    );
    released.store(true, Ordering::SeqCst);
    assert!(matches!(h.terminal_status(), AgentStatus::Killed));
    // The agent's end comes only after the restart ended the adapter it spawned.
    assert!(
        adapter_reaped(h.link.inner()),
        "the new adapter ended before the agent did"
    );
    assert!(tree_gone(&h));
    assert_eq!(h.sent("initialize").len(), 1);
}

#[test]
fn a_pump_panic_during_a_restart_handshake_leaves_no_adapter() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.before_line) = Some(Box::new(|line: &[u8]| {
        if String::from_utf8_lossy(line).contains("protocolVersion") {
            panic!("test fault on the pump during a restart");
        }
    }));
    let released = Arc::new(AtomicBool::new(false));
    {
        let released = released.clone();
        *sync::lock(&h.link.inner().seams.before_end_held) = Some(Box::new(move || {
            assert!(wait_until(GUARD, || released.load(Ordering::SeqCst)));
        }));
    }
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || h.turn(|s| s.pump_done)));
    assert!(
        matches!(h.core.status(), AgentStatus::Running),
        "the pump does not finish while the failed restart still holds its adapter"
    );
    released.store(true, Ordering::SeqCst);
    let reason = h.failed_status();
    assert_eq!(
        reason,
        "pump panicked: test fault on the pump during a restart"
    );
    assert!(
        adapter_reaped(h.link.inner()),
        "the new adapter ended before the agent did"
    );
    assert!(tree_gone(&h));
    assert_eq!(h.sent("initialize").len(), 2);
    assert_eq!(hook_ends(), ends, "contained");
}

#[test]
fn a_pump_panic_ends_an_adapter_that_ignores_the_end_of_its_stdin() {
    let _hook = production_hook();
    let ends = hook_ends();
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").rule(
        Rule::on("session/prompt")
            .stop_reading_forever()
            .actions(ok_turn()),
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    *sync::lock(&h.link.inner().seams.before_line) = Some(Box::new(|line: &[u8]| {
        if String::from_utf8_lossy(line).contains("stopReason") {
            panic!("test fault on the pump");
        }
    }));
    h.user("go");
    assert_eq!(h.failed_status(), "pump panicked: test fault on the pump");
    assert!(
        adapter_reaped(h.link.inner()),
        "the adapter ended before the agent did"
    );
    assert!(tree_gone(&h));
    assert_eq!(hook_ends(), ends, "contained");
}

/// A restart script with the mail channel whose new adapter reports a failed startup of our server once \`gate\` opens.
fn restart_report_script(dir: &Scratch, gate: &Path) -> Script {
    let first = dir.path("first-prompt");
    Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on(
            "session/resume",
            vec![
                respond(json!({})),
                wait_file(gate),
                update(mcp_startup_failed("engram")),
            ],
        )
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![update(message_chunk(json!("old")))],
                Vec::new(),
            )],
        )
}

#[test]
fn a_startup_report_after_the_restarts_attach_wait_fails_the_restart() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = restart_report_script(&dir, &gate);
    let h = Harness::start(dir, script, true, |l| l.chat.mcp = mcp("tok-report"));
    h.ready_and_idle();
    let inner = Arc::downgrade(h.link.inner());
    let opened = gate.clone();
    *sync::lock(&h.link.inner().seams.before_restart_ready) = Some(Box::new(move || {
        std::fs::write(&opened, b"").unwrap();
        assert!(wait_until(GUARD, || inner
            .upgrade()
            .is_none_or(|i| sync::lock(&i.state).attach.failed.is_some())));
    }));
    cancel_into_restart(&h);
    assert_eq!(
        h.failed_status(),
        "the link restart failed: the mail channel did not attach: no reason given"
    );
    assert!(tree_gone(&h));
}

#[test]
fn a_restart_whose_ready_switch_comes_after_its_budget_fails() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = restart_report_script(&dir, &gate);
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let clock = h.clock.clone();
    *sync::lock(&h.link.inner().seams.before_restart_ready) =
        Some(Box::new(move || clock.advance(ACP_HANDSHAKE_BUDGET)));
    cancel_into_restart(&h);
    assert_eq!(
        h.failed_status(),
        late("the link restart failed: the handshake did not finish")
    );
}

#[test]
fn a_prompt_whose_write_the_restart_cut_ends_its_list_item_and_mail_flows_after() {
    let dir = Scratch::new();
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on("session/resume", vec![respond(json!({}))])
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    // The first prompt's write blocks until the restart retired its generation, then fails as the killed pipe does.
    let inner = Arc::downgrade(h.link.inner());
    let fired = Arc::new(AtomicBool::new(false));
    *sync::lock(&h.link.inner().seams.before_prompt_write) = Some(Box::new(move || {
        if fired.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        assert!(wait_until(GUARD, || inner
            .upgrade()
            .is_none_or(|i| sync::lock(&i.state).gen >= 2)));
        Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
    }));
    let a = h.user("A");
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.prompt_writing())));
    h.link.interrupt().unwrap();
    h.clock.advance(RESTART_AFTER);
    let events = h.wait_events("A's item ends", |e| {
        list_events(e, &a)
            .iter()
            .any(|op| matches!(op, QueuedInputEvent::Dropped { .. }))
    });
    assert_eq!(
        list_events(&events, &a),
        vec![
            QueuedInputEvent::Queued {
                id: a.clone(),
                text: "A".to_owned()
            },
            QueuedInputEvent::Dropped {
                id: a.clone(),
                cause: DropCause::Interrupted
            },
        ]
    );
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2 && s.phase == Phase::Ready)));
    h.mail("M");
    h.wait_events("the mail turn ends", |e| {
        turn_ends(e).contains(&TurnOutcome::Completed)
    });
    assert_eq!(
        h.prompts(),
        vec!["M".to_owned()],
        "A never reached an adapter"
    );
}

#[test]
fn a_late_guest_answer_cannot_settle_a_later_request_that_reuses_its_id() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request("session/request_permission", allow_or_deny("t-1")),
            wait_answers(1),
            request_with_id("session/request_permission", allow_or_deny("t-2"), json!(1)),
            wait_answers(2),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let guest = Guest::overriding(vec![
        Pick::Option("allow".to_owned()),
        Pick::Option("deny".to_owned()),
    ])
    .held();
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    h.user("go");
    assert!(wait_until(GUARD, || guest.calls() == 1));
    h.clock.advance(super::permission::PERMISSION_DEADLINE);
    // The expired first request is answered; the peer reuses its id, and that request waits behind the held call.
    assert!(wait_until(GUARD, || answers(&h).len() == 1
        && h.turn(|s| s.perms.open() == 1)
        && sync::lock(&h.link.inner().lanes).waiting() == 1));
    guest.release();
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(
        answers(&h),
        vec![(json!(1), selected("deny")), (json!(1), selected("deny"))],
        "the old allow did not settle the new request"
    );
    assert_eq!(guest.asked(), vec!["t-1".to_owned(), "t-2".to_owned()]);
}

#[test]
fn an_over_long_option_id_is_never_echoed() {
    let dir = Scratch::new();
    let long = "x".repeat(super::worker::MAX_REQUEST_ID_BYTES + 1);
    let script = Script::new().handshake(caps_load(), "s").on(
        "session/prompt",
        vec![
            request(
                "session/request_permission",
                permission_request(
                    echo("/params/sessionId"),
                    json!("t-1"),
                    &[(&long, "allow_once"), (&long, "reject_once")],
                ),
            ),
            wait_answers(1),
            respond(prompt_result("end_turn", None)),
        ],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    h.wait_events("the turn ends", |e| turn_ends(e).len() == 1);
    assert_eq!(answers(&h), vec![(json!(1), cancelled())]);
}

#[test]
fn open_permission_requests_are_charged_their_worst_answer_against_the_backlog_bound() {
    let dir = Scratch::new();
    let script = Script::new().handshake(caps_load(), "s").rule(
        Rule::on("session/prompt")
            .stop_reading_forever()
            .actions(vec![
                json!({
                    "do": "request", "method": "fs/read_text_file", "params": { "path": "x" },
                    "count": 150, "id": escaped_id(),
                }),
                requests(
                    "session/request_permission",
                    permission_request(json!("s"), json!("t"), &[(&escaped_id(), "reject_once")]),
                    30,
                ),
            ]),
    );
    let guest = Guest::overriding(Vec::new()).held();
    let h = Harness::start_guest(dir, script, true, |_| {}, guest.clone());
    h.ready_and_idle();
    // The writer writes nothing more, so the queue holds every answer exactly.
    let writer = hold_control_writes(&h);
    h.user("go");
    // Expiry would queue every open entry's answer at once.
    assert!(wait_until(GUARD, || guest.calls() == 1));
    h.clock.advance(super::permission::PERMISSION_DEADLINE);
    assert_eq!(h.failed_status(), "the agent stopped reading answers");
    let bytes = h.turn(|s| s.outbox_bytes + s.perms.pending_bytes());
    assert!(
        bytes <= super::worker::CONTROL_REPLY_BYTES,
        "the backlog with every open answer stays within the bound: {bytes}"
    );
    guest.release();
    writer.store(false, Ordering::SeqCst);
}

#[test]
fn a_failed_write_of_the_replacement_fails_the_restart() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.before_control_write) = Some(Box::new(move || {
        let replacement = inner
            .upgrade()
            .is_some_and(|i| sync::lock(&i.state).gen >= 2);
        if replacement {
            Err(std::io::Error::from(std::io::ErrorKind::BrokenPipe))
        } else {
            Ok(())
        }
    }));
    cancel_into_restart(&h);
    let reason = h.failed_status();
    assert!(
        reason.starts_with("a control line could not be written to the agent"),
        "{reason}"
    );
    assert!(tree_gone(&h));
}

#[test]
fn live_updates_after_a_restarts_load_answer_are_not_dropped_as_history() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_load()).on(
        "session/load",
        vec![
            update(message_chunk(json!("replayed"))),
            respond(json!({})),
            update(message_chunk(json!("live after load"))),
        ],
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    // The hold thread stays right after the load answer until the live update was drawn.
    let events = h.events.clone();
    *sync::lock(&h.link.inner().seams.after_reopen) = Some(Box::new(move || {
        assert!(wait_until(GUARD, || texts(&events.0.lock().unwrap())
            .contains(&"live after load".to_owned())));
    }));
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2 && s.phase == Phase::Ready)));
    let drawn = texts(&h.events());
    assert!(drawn.contains(&"live after load".to_owned()), "{drawn:?}");
    assert!(!drawn.contains(&"replayed".to_owned()), "{drawn:?}");
}

#[test]
fn an_over_long_request_id_from_the_retired_adapter_does_not_end_the_restart() {
    let dir = Scratch::new();
    let first = dir.path("first-prompt");
    let bad = format!(
        r#"{{"jsonrpc":"2.0","id":"{}","method":"fs/read_text_file","params":{{}}}}"#,
        "x".repeat(2048)
    );
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on("session/resume", vec![respond(json!({}))])
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![
                    update(message_chunk(json!("old"))),
                    wait_for("session/cancel", 1),
                    write_raw(&format!("{bad}\n")),
                ],
                ok_turn(),
            )],
        );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let inner = Arc::downgrade(h.link.inner());
    *sync::lock(&h.link.inner().seams.before_line) = Some(Box::new(move |line: &[u8]| {
        if String::from_utf8_lossy(line).contains("fs/read_text_file") {
            assert!(wait_until(GUARD, || inner
                .upgrade()
                .is_none_or(|i| sync::lock(&i.state).gen >= 2)));
        }
    }));
    cancel_into_restart(&h);
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2 && s.phase == Phase::Ready)));
    h.user("B");
    h.wait_events("B's turn ends", |e| {
        turn_ends(e).contains(&TurnOutcome::Completed)
    });
    assert!(!h.turn(|s| s.closed));
}

// ── Leftover sweep (U3) ─────────────────────────────────────────────────────────────

/// A plan child the fake starts that lives for a minute; `note` words go on its command line.
#[cfg(windows)]
fn long_child(tag: &str, note: &[&str]) -> Value {
    spawn_plan(tag, plan(60_000, Vec::new()), note)
}

/// The fake binary itself, started as a program child that sleeps a minute; a kill while it is being created fails the spawn,
///   which the fake reports and survives.
#[cfg(windows)]
fn long_program(tag: &str) -> Value {
    let program = locate_bin("engram-fake-acp").expect("the fake ACP agent bin");
    try_spawn_program(
        tag,
        &program,
        &["--child", r#"{"sleep_ms":60000,"children":[]}"#],
    )
}

/// The processes the fake reported starting (`fake-acp: pid <tag> <pid> <start>` on its stderr): tag → (pid, start time).
#[cfg(windows)]
fn spawned(h: &Harness) -> std::collections::HashMap<String, (u32, u64)> {
    h.core
        .diagnostic_tail()
        .lines()
        .filter_map(|line| {
            let mut words = line.split("fake-acp: pid ").nth(1)?.split_whitespace();
            let tag = words.next()?.to_owned();
            let pid = words.next()?.parse().ok()?;
            let start = words.next()?.parse().ok()?;
            Some((tag, (pid, start)))
        })
        .collect()
}

#[cfg(windows)]
fn wait_spawned(h: &Harness, tags: &[&str]) -> std::collections::HashMap<String, (u32, u64)> {
    assert!(
        wait_until(GUARD, || tags.iter().all(|t| spawned(h).contains_key(*t))),
        "{tags:?} not reported: {}",
        h.core.diagnostic_tail()
    );
    spawned(h)
}

#[cfg(windows)]
fn running((pid, start): (u32, u64)) -> bool {
    engram_dashboard_platform::process::presence(pid, start)
        == engram_dashboard_platform::process::Presence::Alive
}

#[cfg(windows)]
fn current_watch(h: &Harness) -> Arc<super::sweep::Watch> {
    sync::lock(&h.link.inner().sweep)
        .clone()
        .expect("the sweep runs on this platform")
}

/// Counts the sweep's kills of processes whose command line holds `word`, and spares them.
#[cfg(windows)]
fn spare(h: &Harness, word: &'static str) -> Arc<AtomicUsize> {
    let spared = Arc::new(AtomicUsize::new(0));
    let count = spared.clone();
    *sync::lock(&current_watch(h).spare) = Some(Box::new(move |facts| {
        let hit = facts.cmdline.contains(word);
        if hit {
            count.fetch_add(1, Ordering::SeqCst);
        }
        hit
    }));
    spared
}

/// The link clock's now.
#[cfg(windows)]
fn link_now(clock: &ManualClock) -> Instant {
    engram_dashboard_base::time::Clock::now(clock)
}

/// Moves the link clock forward by `step` every 10 ms of real time until dropped — a clock that runs on through the timeline
///   instead of stopping at one of its points.
#[cfg(windows)]
struct Ticker {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl Ticker {
    fn start(h: &Harness, step: Duration) -> Self {
        let clock = h.clock.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::spawn(move || {
            while !stopped.load(Ordering::SeqCst) {
                clock.advance(step);
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

#[cfg(windows)]
impl Drop for Ticker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A link-clock instant a seam records.
#[cfg(windows)]
type Stamp = Arc<Mutex<Option<Instant>>>;

/// When a restart's old group was confirmed gone, and whether the survivor still ran then.
#[cfg(windows)]
type Confirmed = Arc<Mutex<Option<(Instant, bool)>>>;

/// Records, on the link clock, when the next restart starts and when its old group was confirmed gone (with whether `survivor`
///   still ran then).
#[cfg(windows)]
fn watch_replacement(h: &Harness, survivor: (u32, u64)) -> (Stamp, Confirmed) {
    let started: Stamp = Arc::default();
    let confirmed: Confirmed = Arc::default();
    {
        let (clock, started) = (h.clock.clone(), started.clone());
        *sync::lock(&h.link.inner().seams.before_restart_check) = Some(Box::new(move || {
            started.lock().unwrap().get_or_insert(link_now(&clock));
        }));
    }
    {
        let (clock, confirmed) = (h.clock.clone(), confirmed.clone());
        *sync::lock(&h.link.inner().seams.before_respawn) = Some(Box::new(move || {
            *confirmed.lock().unwrap() = Some((link_now(&clock), running(survivor)));
        }));
    }
    (started, confirmed)
}

#[cfg(windows)]
#[test]
fn a_cancel_kills_the_turns_children_and_grandchildren_before_the_next_prompt() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                spawn_plan(
                    "tool",
                    plan(60_000, vec![plan_child("grand", plan(60_000, Vec::new()))]),
                    &[],
                ),
                update(message_chunk(json!("spawned"))),
                wait_for("session/cancel", 1),
                wait_file(&gate),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("A");
    h.wait_events("the turn spawned", |e| {
        texts(e).contains(&"spawned".to_owned())
    });
    let pids = wait_spawned(&h, &["tool", "grand"]);
    assert!(running(pids["tool"]) && running(pids["grand"]));
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.user("B");
    assert!(
        running(pids["tool"]) && running(pids["grand"]),
        "killed before the kill point"
    );
    h.open_gate(&gate);
    h.wait_sent("session/prompt", 2);
    assert!(
        !running(pids["tool"]) && !running(pids["grand"]),
        "the next prompt went with a turn-born process alive"
    );
    h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
}

#[cfg(windows)]
#[test]
fn the_exempt_cli_and_a_cli_child_born_mid_turn_survive_a_cancel_and_a_tool_child_does_not() {
    const CLI_WORD: &str = "engram-cli-u3";
    let program = locate_bin("engram-fake-acp").expect("the fake ACP agent bin");
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                long_child("cli", &[CLI_WORD]),
                respond(new_session_result("s")),
            ],
        )
        .on_nth(
            "session/prompt",
            1,
            vec![
                long_child("cli2", &[CLI_WORD]),
                long_child("tool", &[]),
                update(message_chunk(json!("spawned"))),
                wait_for("session/cancel", 1),
                wait_file(&gate),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |l| {
        l.chat.roles = LaunchRoles {
            adapter: true,
            cli: Some(super::sweep::CliMatch {
                image: program.to_string_lossy().into_owned(),
                args: vec![CLI_WORD.to_owned()],
                script: None,
                named_as: Vec::new(),
            }),
        };
    });
    h.ready_and_idle();
    h.user("A");
    h.wait_events("the turn spawned", |e| {
        texts(e).contains(&"spawned".to_owned())
    });
    let pids = wait_spawned(&h, &["cli", "cli2", "tool"]);
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.user("B");
    h.open_gate(&gate);
    h.wait_sent("session/prompt", 2);
    assert!(!running(pids["tool"]), "the tool child outlived the cancel");
    assert!(running(pids["cli"]), "the CLI alive at ready was swept");
    assert!(
        running(pids["cli2"]),
        "the adapter's CLI child born mid-turn was swept"
    );
}

#[cfg(windows)]
#[test]
fn a_birth_after_the_kill_point_is_killed_on_arrival() {
    let dir = Scratch::new();
    let (gate, release) = (dir.path("gate"), dir.path("release"));
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("running"))),
                wait_for("session/cancel", 1),
                wait_file(&gate),
                long_program("late"),
                wait_file(&release),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("A");
    h.wait_events("the turn runs", |e| {
        texts(e).contains(&"running".to_owned())
    });
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.clock.advance(super::turn::KILL_POINT_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.kill_point_passed())));
    h.open_gate(&gate);
    // Killed right as it joined the group: either its spawn failed under it, or it started and died.
    assert!(
        wait_until(GUARD, || h
            .core
            .diagnostic_tail()
            .contains("fake-acp: spawn failed late")
            || spawned(&h).contains_key("late")),
        "the late spawn never finished: {}",
        h.core.diagnostic_tail()
    );
    match spawned(&h).get("late") {
        Some(&late) => {
            // The clock stays at the kill point and the response has not come: only the kill on arrival can end it.
            assert!(
                wait_until(GUARD, || !running(late)),
                "a birth after the kill point lived on"
            );
            eprintln!("late: started, then killed on arrival");
        }
        None => eprintln!("late: its spawn failed under the kill on arrival"),
    }
    assert!(h.turn(|s| s.turn.holding()));
    h.open_gate(&release);
    h.user("B");
    h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
}

/// A first adapter whose prompt starts a process the sweep cannot end (`spared-u3`) and never answers; a restarted one starts
///   a tool child on its prompt and answers the cancel once `gate` opens.
#[cfg(windows)]
fn silent_with_a_survivor(dir: &Scratch, gate: &Path) -> Script {
    let first = dir.path("first-prompt");
    Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on("session/resume", vec![respond(json!({}))])
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![
                    long_child("survivor", &["spared-u3"]),
                    update(message_chunk(json!("old"))),
                ],
                vec![
                    long_child("tool2", &[]),
                    update(message_chunk(json!("spawned2"))),
                    wait_for("session/cancel", 1),
                    wait_file(gate),
                    respond_to("session/prompt", prompt_result("cancelled", None)),
                ],
            )],
        )
}

/// Sends a prompt, cancels it, and moves the clock through the kill point and the escalation's start to its kill wait.
#[cfg(windows)]
fn cancel_into_the_escalation(h: &Harness, spared: &AtomicUsize) {
    h.user("A");
    h.wait_events("the first turn runs", |e| {
        texts(e).contains(&"old".to_owned())
    });
    wait_spawned(h, &["survivor"]);
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.clock.advance(super::turn::KILL_POINT_AFTER);
    assert!(
        wait_until(GUARD, || spared.load(Ordering::SeqCst) == 1),
        "the kill point did not try"
    );
    h.clock
        .advance(super::turn::ESCALATE_AFTER - super::turn::KILL_POINT_AFTER);
    // The escalation's own kill: from here it waits for the survivor until 7 s.
    assert!(
        wait_until(GUARD, || spared.load(Ordering::SeqCst) == 2),
        "the escalation did not try"
    );
}

#[cfg(windows)]
#[test]
fn a_member_surviving_to_seven_seconds_while_the_prompt_stays_silent_replaces_the_tree() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = silent_with_a_survivor(&dir, &gate);
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let spared = spare(&h, "spared-u3");
    cancel_into_the_escalation(&h, &spared);
    let cancelled = link_now(&h.clock) - super::turn::ESCALATE_AFTER;
    let survivor = spawned(&h)["survivor"];
    let (started, confirmed) = watch_replacement(&h, survivor);
    assert_eq!(
        h.link.inner().seams.restart_attempts.load(Ordering::SeqCst),
        0,
        "replaced before 7 s"
    );
    // The clock runs on from 5 s; the replacement confirms the old group by the absolute deadline on it.
    let ticker = Ticker::start(&h, Duration::from_millis(20));
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2
        && s.phase == Phase::Ready
        && !s.turn.holding())));
    drop(ticker);
    assert_eq!(restarts_done(&h), 1);
    let started = started.lock().unwrap().expect("a replacement");
    assert!(
        started >= cancelled + super::turn::REPLACE_AFTER,
        "replaced before 7 s"
    );
    let (confirmed_at, survivor_ran) = confirmed.lock().unwrap().expect("a confirmed old group");
    assert!(
        confirmed_at < cancelled + super::turn::CLEANUP_DEADLINE,
        "the old group was confirmed gone only after cancel + 10 s"
    );
    assert!(
        !survivor_ran,
        "the next adapter was spawned while a descendant of the old one lived"
    );
    assert!(!running(survivor));

    // The next generation sweeps with its own watch.
    h.user("B");
    h.wait_events("the second turn spawned", |e| {
        texts(e).contains(&"spawned2".to_owned())
    });
    let tool2 = wait_spawned(&h, &["tool2"])["tool2"];
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 2);
    h.open_gate(&gate);
    assert!(wait_until(GUARD, || !h.turn(|s| s.turn.holding())));
    assert!(!running(tool2), "the restarted generation did not sweep");
}

#[cfg(windows)]
#[test]
fn a_replacement_the_platform_cannot_confirm_ends_the_link_without_a_spawn() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = silent_with_a_survivor(&dir, &gate);
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let spared = spare(&h, "spared-u3");
    *sync::lock(&h.link.inner().seams.restart_confirm) = Some(Box::new(|| {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }));
    cancel_into_the_escalation(&h, &spared);
    h.clock
        .advance(super::turn::REPLACE_AFTER - super::turn::ESCALATE_AFTER);
    assert_eq!(
        h.failed_status(),
        "the link restart failed: the old adapter tree was not confirmed gone"
    );
    assert_eq!(
        h.sent("initialize").len(),
        1,
        "a second adapter was spawned"
    );
}

/// A first adapter whose prompt starts a process the sweep cannot end (`spared-u3`) and answers the cancel once `gate` opens,
///   then — once `after` opens — starts `after` itself; a restarted one answers every prompt.
#[cfg(windows)]
fn answered_with_a_survivor(dir: &Scratch, gate: &Path, after: &Path) -> Script {
    let first = dir.path("first-prompt");
    Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on("session/resume", vec![respond(json!({}))])
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![
                    long_child("survivor", &["spared-u3"]),
                    update(message_chunk(json!("old"))),
                    wait_for("session/cancel", 1),
                    wait_file(gate),
                    respond_to("session/prompt", prompt_result("cancelled", None)),
                    wait_file(after),
                    long_child("after", &[]),
                ],
                ok_turn(),
            )],
        )
}

/// Sends a prompt that starts the survivor and cancels it; returns the cancel's instant on the link clock.
#[cfg(windows)]
fn cancel_with_a_survivor(h: &Harness) -> Instant {
    h.user("A");
    h.wait_events("the first turn runs", |e| {
        texts(e).contains(&"old".to_owned())
    });
    wait_spawned(h, &["survivor"]);
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    link_now(&h.clock)
}

#[cfg(windows)]
#[test]
fn a_survivor_of_the_barrier_after_an_early_response_replaces_the_tree_at_seven_seconds_with_one_turn_end(
) {
    let dir = Scratch::new();
    let (gate, after) = (dir.path("gate"), dir.path("after"));
    let script = answered_with_a_survivor(&dir, &gate, &after);
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let spared = spare(&h, "spared-u3");
    let cancelled = cancel_with_a_survivor(&h);
    let survivor = spawned(&h)["survivor"];
    h.clock.advance(Duration::from_secs(1));
    h.open_gate(&gate);
    // The response is the kill point (one try); the barrier tries again and waits for the survivor.
    assert!(
        wait_until(GUARD, || spared.load(Ordering::SeqCst) >= 2),
        "the barrier did not try"
    );
    h.wait_events("the response's own turn end", |e| turn_ends(e).len() == 1);
    let (started, confirmed) = watch_replacement(&h, survivor);
    let ticker = Ticker::start(&h, Duration::from_millis(20));
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2
        && s.phase == Phase::Ready
        && !s.turn.holding())));
    drop(ticker);
    let started = started.lock().unwrap().expect("a replacement");
    assert!(
        started >= cancelled + super::turn::REPLACE_AFTER,
        "the barrier replaced before 7 s"
    );
    let (confirmed_at, survivor_ran) = confirmed.lock().unwrap().expect("a confirmed old group");
    assert!(
        confirmed_at < cancelled + super::turn::CLEANUP_DEADLINE,
        "the old group was confirmed gone only after cancel + 10 s"
    );
    assert!(
        !survivor_ran,
        "the next adapter was spawned while the survivor lived"
    );
    assert_eq!(
        turn_ends(&h.events()).len(),
        1,
        "the replacement ended a turn the response had already ended"
    );
}

/// The response came and the cancel hold still stands (its barrier waits for the survivor): what the agent writes meanwhile gets no end.
#[cfg(windows)]
#[test]
fn a_cost_while_the_cancel_hold_outlasts_the_response_ends_nothing() {
    let dir = Scratch::new();
    let after = dir.path("after");
    let script = Script::new().handshake(caps_both(), "s").on(
        "session/prompt",
        vec![
            long_child("survivor", &["spared-u3"]),
            update(message_chunk(json!("old"))),
            wait_for("session/cancel", 1),
            respond_to("session/prompt", prompt_result("cancelled", None)),
            wait_file(&after),
            update(message_chunk(json!("late"))),
            update(cost_update()),
            update(message_chunk(json!("after the cost"))),
        ],
    );
    let h = Harness::start(dir, script, true, ends_work);
    h.ready_and_idle();
    let _spared = spare(&h, "spared-u3");
    cancel_with_a_survivor(&h);
    h.wait_events("the response's own turn end", |e| turn_ends(e).len() == 1);
    h.open_gate(&after);
    let events = h.wait_events("the update after the cost", |e| {
        texts(e).contains(&"after the cost".to_owned())
    });
    assert!(h.turn(|s| s.turn.holding()), "premise: the hold stands");
    assert_eq!(turn_ends(&events), [TurnOutcome::Interrupted]);
}

#[cfg(windows)]
#[test]
fn a_birth_under_an_exempt_parent_after_the_response_survives_the_kill_on_arrival() {
    let dir = Scratch::new();
    let (gate, after) = (dir.path("gate"), dir.path("after"));
    let script = answered_with_a_survivor(&dir, &gate, &after);
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let spared = spare(&h, "spared-u3");
    cancel_with_a_survivor(&h);
    h.open_gate(&gate);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.hold_answered())));
    // The barrier waits for the spared survivor (the clock stays put), so the record stays on and armed.
    assert!(
        wait_until(GUARD, || spared.load(Ordering::SeqCst) >= 2),
        "the barrier did not try"
    );
    h.open_gate(&after);
    let born = wait_spawned(&h, &["after"])["after"];
    assert_eq!(
        current_watch(&h).settle(),
        super::births::Fence::Quiet,
        "the listener did not settle"
    );
    assert!(
        running(born),
        "the exempt root's child born after the response was killed as turn-born"
    );
    assert!(h.turn(|s| s.turn.holding()));
}

/// A cancelled prompt that stays silent and, once `gate` opens, starts `late` (with `note` words — spared by the sweep's
///   kills when `spared`); the clock is moved through a clean kill point, escalation and 7 s check, the record is made full,
///   and the gate opens at 8 s, once the pass due then has ended. Returns the harness, the late child, the gate that releases the cancelled prompt's response, the
///   cancel's instant on the link clock and the spared kill count.
#[cfg(windows)]
fn a_birth_missed_at_eight_seconds(
    spared: bool,
) -> (Harness, (u32, u64), PathBuf, Instant, Arc<AtomicUsize>) {
    let dir = Scratch::new();
    let (gate, release) = (dir.path("gate"), dir.path("release"));
    let note: &[&str] = if spared { &["spared-u3"] } else { &[] };
    let script = Script::new()
        .handshake(caps_load(), "s")
        .on_nth(
            "session/prompt",
            1,
            vec![
                update(message_chunk(json!("running"))),
                wait_for("session/cancel", 1),
                wait_file(&gate),
                long_child("late", note),
                wait_file(&release),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let kills = spare(&h, "spared-u3");
    h.user("A");
    h.wait_events("the turn runs", |e| {
        texts(e).contains(&"running".to_owned())
    });
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    let cancelled = link_now(&h.clock);
    h.clock.advance(super::turn::KILL_POINT_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.kill_point_passed())));
    h.clock
        .advance(super::turn::ESCALATE_AFTER - super::turn::KILL_POINT_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.hold_escalated())));
    h.clock
        .advance(super::turn::REPLACE_AFTER - super::turn::ESCALATE_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.hold_checked())));
    // A full record from here: the birth at 8 s is neither recorded nor killed on arrival — only a pass finds it.
    current_watch(&h).fill_record();
    let idle = Arc::new(AtomicUsize::new(0));
    let count = idle.clone();
    *sync::lock(&h.link.inner().seams.hold_tick_locked) = Some(Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
    }));
    h.clock.advance(Duration::from_secs(1));
    let eight = link_now(&h.clock);
    // A pass that lists the late child while it starts kills it before the fake can report it. The hold thread ticks idle
    //   only between its steps, under the state lock, so an idle tick after the 8 s pass started comes after that pass.
    let mut ticks = 0;
    assert!(
        wait_until(GUARD, || h.turn(|s| {
            ticks = idle.load(Ordering::SeqCst);
            s.turn.hold_patrolled_at().is_some_and(|at| at >= eight)
        })),
        "no pass started at 8 s"
    );
    assert!(
        wait_until(GUARD, || idle.load(Ordering::SeqCst) > ticks),
        "the pass at 8 s did not end"
    );
    h.open_gate(&gate);
    let late = wait_spawned(&h, &["late"])["late"];
    (h, late, release, cancelled, kills)
}

#[cfg(windows)]
#[test]
fn a_birth_the_record_missed_after_a_clean_check_is_killed_by_a_pass_before_ten_seconds() {
    let (h, late, release, cancelled, _) = a_birth_missed_at_eight_seconds(false);
    h.clock.advance(Duration::from_secs(1));
    assert!(
        wait_until(GUARD, || !running(late)),
        "no pass before the cleanup deadline killed the late child"
    );
    assert!(link_now(&h.clock) < cancelled + super::turn::CLEANUP_DEADLINE);
    assert!(h.turn(|s| s.turn.holding() && !s.closed));
    h.clock.advance(Duration::from_secs(1));
    assert!(
        wait_until(GUARD, || h.turn(|s| s.turn.hold_confirmed())),
        "the decision at 10 s did not confirm the window"
    );
    h.open_gate(&release);
    h.user("B");
    h.wait_events("B's turn ends", |e| turn_ends(e).len() == 2);
    assert!(!h
        .status
        .statuses
        .lock()
        .unwrap()
        .iter()
        .any(|s| matches!(s, AgentStatus::Failed { .. })));
    assert_eq!(
        h.link.inner().seams.restart_attempts.load(Ordering::SeqCst),
        0
    );
}

#[cfg(windows)]
#[test]
fn a_birth_that_survives_to_ten_seconds_ends_the_session_at_ten_seconds() {
    let (h, late, _release, cancelled, kills) = a_birth_missed_at_eight_seconds(true);
    // A pass at 9 s at the latest tries it, then waits for it until cancel + 10 s.
    h.clock.advance(Duration::from_secs(1));
    assert!(
        wait_until(GUARD, || kills.load(Ordering::SeqCst) >= 1),
        "no pass tried the late child"
    );
    assert!(h.turn(|s| !s.closed), "ended before the cleanup deadline");
    h.clock.advance(Duration::from_secs(1));
    assert_eq!(
        h.failed_status(),
        "the cancelled turn's cleanup was not confirmed by its deadline: a turn-born member is still alive"
    );
    assert_eq!(
        link_now(&h.clock),
        cancelled + super::turn::CLEANUP_DEADLINE,
        "the link clock never passed cancel + 10 s"
    );
    assert!(
        wait_until(GUARD, || !running(late)),
        "the teardown left the late child"
    );
}

/// A first adapter that stays silent through the cancel's cleanup deadline, then — once `gate` opens — starts a process the
///   sweep cannot end and answers; a restarted one answers every prompt.
#[cfg(windows)]
fn late_with_a_survivor(dir: &Scratch, gate: &Path) -> Script {
    let first = dir.path("first-prompt");
    Script::new()
        .on("initialize", vec![respond(initialize_result(caps_both()))])
        .on("session/new", vec![respond(new_session_result("s"))])
        .on("session/resume", vec![respond(json!({}))])
        .on(
            "session/prompt",
            vec![claim(
                &first,
                vec![
                    update(message_chunk(json!("old"))),
                    wait_for("session/cancel", 1),
                    wait_file(gate),
                    long_child("late", &["spared-u3"]),
                    respond_to("session/prompt", prompt_result("cancelled", None)),
                ],
                ok_turn(),
            )],
        )
}

#[cfg(windows)]
#[test]
fn a_late_barriers_replacement_gets_its_own_confirmation_time() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = late_with_a_survivor(&dir, &gate);
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let kills = spare(&h, "spared-u3");
    h.user("A");
    h.wait_events("the first turn runs", |e| {
        texts(e).contains(&"old".to_owned())
    });
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.clock.advance(super::turn::KILL_POINT_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.kill_point_passed())));
    h.clock
        .advance(super::turn::ESCALATE_AFTER - super::turn::KILL_POINT_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.hold_escalated())));
    h.clock
        .advance(super::turn::REPLACE_AFTER - super::turn::ESCALATE_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.hold_checked())));
    h.clock
        .advance(super::turn::CLEANUP_DEADLINE - super::turn::REPLACE_AFTER);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.hold_confirmed())));
    // The response comes at 11 s, after a survivor the kill on arrival cannot end.
    h.clock.advance(Duration::from_secs(1));
    h.open_gate(&gate);
    assert!(wait_until(GUARD, || h.turn(|s| s.turn.hold_answered())));
    assert!(
        wait_until(GUARD, || kills.load(Ordering::SeqCst) >= 2),
        "the barrier did not try"
    );
    // The barrier's passes end at the response + 5 s; the replacement then confirms within its own 5 s (the clock stays put).
    h.clock.advance(super::turn::LATE_BARRIER);
    assert!(wait_until(GUARD, || h.turn(|s| s.gen == 2
        && s.phase == Phase::Ready
        && !s.turn.holding())));
    assert_eq!(restarts_done(&h), 1);
    assert!(!h
        .status
        .statuses
        .lock()
        .unwrap()
        .iter()
        .any(|s| matches!(s, AgentStatus::Failed { .. })));
}

/// A response that arrived just before cancel + 7 s keeps the 7 s bounds, however late its barrier starts (the window's close
///   decides, not the barrier's start).
#[test]
fn the_barrier_bounds_follow_when_the_response_arrived() {
    use super::turn::{barrier_bounds, CLEANUP_DEADLINE, REPLACE_AFTER};
    let at = Instant::now();
    let ms = Duration::from_millis;
    assert_eq!(
        barrier_bounds(at, at + REPLACE_AFTER - ms(1)),
        (at + REPLACE_AFTER, Some(at + CLEANUP_DEADLINE))
    );
    assert_eq!(
        barrier_bounds(at, at + REPLACE_AFTER),
        (at + CLEANUP_DEADLINE, Some(at + CLEANUP_DEADLINE))
    );
    // A late one: its passes from the arrival; a replacement gets its own deadline from its start.
    let late = at + CLEANUP_DEADLINE + ms(500);
    assert_eq!(
        barrier_bounds(at, late),
        (late + super::turn::LATE_BARRIER, None)
    );
}

/// A restart's confirmation that answers only after its absolute deadline does not authorize a respawn.
#[test]
fn a_confirmation_that_returns_past_the_deadline_does_not_count() {
    let dir = Scratch::new();
    let script = restart_script(&dir, caps_both());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    {
        let clock = h.clock.clone();
        *sync::lock(&h.link.inner().seams.restart_confirm) = Some(Box::new(move || {
            clock.advance(super::link::RESTART_CONFIRM_WAIT);
            Ok(true)
        }));
    }
    cancel_into_restart(&h);
    assert_eq!(
        h.failed_status(),
        "the link restart failed: the old adapter tree was not confirmed gone"
    );
    assert_eq!(
        h.sent("initialize").len(),
        1,
        "a second adapter was spawned"
    );
}

/// The adapter group's members with the facts that place them: (tag, parent tag, ms after the root).
#[cfg(windows)]
fn tree(h: &Harness, tags: &std::collections::HashMap<u32, String>) -> Vec<(String, String, i64)> {
    let group = sync::lock(&h.link.inner().group)
        .as_ref()
        .and_then(|g| g.downgrade())
        .expect("the group");
    let root = sync::lock(&h.link.inner().child).id();
    let mut members: Vec<(u32, engram_dashboard_platform::group::MemberFacts)> = group
        .member_pids()
        .expect("the member list")
        .into_iter()
        .filter_map(|pid| Some((pid, group.pin_member(pid, false).ok()??.facts().clone())))
        .collect();
    members.sort_by_key(|(_, f)| f.create);
    let root_create = members
        .iter()
        .find(|(pid, _)| *pid == root)
        .map_or(0, |(_, f)| f.create);
    let image = |pid: u32| {
        members
            .iter()
            .find(|(p, _)| *p == pid)
            .and_then(|(_, f)| f.image.rsplit('\\').next().map(str::to_owned))
            .unwrap_or_else(|| format!("pid {pid}"))
    };
    let name = |pid: u32| {
        if pid == root {
            "root".to_owned()
        } else {
            tags.get(&pid).cloned().unwrap_or_else(|| image(pid))
        }
    };
    members
        .iter()
        .map(|(pid, f)| {
            (
                name(*pid),
                name(f.ppid),
                (f.create as i64 - root_create as i64) / 10_000,
            )
        })
        .collect()
}

/// The console host Windows starts for a process created without a window — a member of the group, not one of the fake's.
#[cfg(windows)]
const CONSOLE_HOST: &str = "conhost.exe";

/// §19: when the fake's processes appear relative to ready, the first prompt and a cancel — the method the pinned adapters are
///   measured with in U5. Run with `--nocapture` to read the logged trees.
#[cfg(windows)]
#[test]
fn the_process_tree_at_ready_after_a_prompt_and_after_a_cancel_is_logged() {
    let dir = Scratch::new();
    let gate = dir.path("gate");
    let script = Script::new()
        .on("initialize", vec![respond(initialize_result(caps_load()))])
        .on(
            "session/new",
            vec![
                long_child("mcp", &["mcp-server"]),
                respond(new_session_result("s")),
            ],
        )
        .on_nth(
            "session/prompt",
            1,
            vec![
                long_child("tool1", &[]),
                respond(prompt_result("end_turn", Some((10, 5)))),
            ],
        )
        .on_nth(
            "session/prompt",
            2,
            vec![
                long_child("tool2", &[]),
                update(message_chunk(json!("spawned2"))),
                wait_for("session/cancel", 1),
                wait_file(&gate),
                respond_to("session/prompt", prompt_result("cancelled", None)),
            ],
        )
        .on("session/prompt", ok_turn());
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    let tags = || -> std::collections::HashMap<u32, String> {
        spawned(&h)
            .into_iter()
            .map(|(tag, (pid, _))| (pid, tag))
            .collect()
    };
    let at_ready = tree(&h, &tags());
    eprintln!("acp process tree at ready: {at_ready:?}");
    assert_eq!(
        at_ready
            .iter()
            .map(|m| m.0.as_str())
            .filter(|n| *n != CONSOLE_HOST)
            .collect::<Vec<_>>(),
        ["root", "mcp"]
    );

    h.user("A");
    h.wait_events("the first turn ends", |e| turn_ends(e).len() == 1);
    wait_spawned(&h, &["tool1"]);
    let after_prompt = tree(&h, &tags());
    eprintln!("acp process tree after the first prompt: {after_prompt:?}");
    assert_eq!(
        after_prompt
            .iter()
            .map(|m| m.0.as_str())
            .filter(|n| *n != CONSOLE_HOST)
            .collect::<Vec<_>>(),
        ["root", "mcp", "tool1"]
    );

    h.user("B");
    h.wait_events("the second turn spawned", |e| {
        texts(e).contains(&"spawned2".to_owned())
    });
    wait_spawned(&h, &["tool2"]);
    h.link.interrupt().unwrap();
    h.wait_sent("session/cancel", 1);
    h.open_gate(&gate);
    assert!(wait_until(GUARD, || !h.turn(|s| s.turn.holding())));
    let after_cancel = tree(&h, &tags());
    eprintln!("acp process tree after the cancel: {after_cancel:?}");
    assert_eq!(
        after_cancel
            .iter()
            .map(|m| m.0.as_str())
            .filter(|n| *n != CONSOLE_HOST)
            .collect::<Vec<_>>(),
        ["root", "mcp", "tool1"],
        "only the cancelled turn's child goes; an earlier turn's child is outside its window"
    );
}

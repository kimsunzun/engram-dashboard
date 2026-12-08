//! The ACP link against the fake ACP agent (`src/bin/fake_acp`): real processes, and a hand-driven clock for the handshake
//!   budget and the cancel timeline. Every real-time limit is a hang guard ([`GUARD`]); a rule that must wait for the test
//!   waits on a gate file the test creates. A "did not happen" assertion stands at a checkpoint: the link state read under its
//!   lock, or an event the pump can only have mapped after the step in question.
//! The fake is found with `locate_bin` (unit tests get no `CARGO_BIN_EXE_*`); `cargo test` builds it with the integration
//!   tests (`required-features = ["test-support"]`, turned on by the self-dev-dependency).
// ADR-0475

#[path = "../../tests/support/fake_acp.rs"]
mod fake;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use engram_dashboard_base::testing::wait_until;
use engram_dashboard_base::time::ManualClock;
use serde_json::{json, Value};

use self::fake::*;
use super::link::{
    open, AcpLaunch, AcpLink, ChatLaunch, LinkPorts, McpAttachWatch, McpHttp, Phase, State,
};
use super::map::{classify_turn, InputTokens};
use super::session::ACP_HANDSHAKE_BUDGET;
use super::turn::FirstTurnEvidence;
use super::MARKER;
use crate::inputs_pending::InputsPendingTable;
use crate::launch::{
    notice_text, Notice, ACP_INSTRUCTIONS_DEFERRED, ACP_NO_SYSTEM_PROMPT,
    ACP_RESUMED_WITHOUT_HISTORY,
};
use crate::output_core::{DoorSignal, OutputCore, QueuedWiring, TurnWiring};
use crate::queued_input::QueuedInputs;
use crate::session_id::SessionId;
use crate::transport::{AgentTransport, LinkResolution};
use crate::turn::TurnObservations;
use crate::types::{
    AgentId, AgentInfo, AgentStatus, CommandSpec, DropCause, InputEvent, InputOrigin, OutputEvent,
    OutputFrame, OutputPayload, OutputSink, QueuedInputEvent, SinkError, SinkId, StatusSink,
    ToolOutcome, TurnInput, TurnOutcome,
};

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
            },
            session_meta: None,
            additional_dirs: Vec::new(),
            additional_dirs_meta: None,
            config_options: Vec::new(),
            system_prompt: None,
            mcp: None,
        },
        resume: None,
        instructions_changed: false,
        input_tokens: InputTokens::AsSent,
        first_turn_evidence: FirstTurnEvidence::Usage,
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
                clock: clock.clone(),
            }
        };
        let (link, _pid) = open(launch, ports).expect("spawn the fake ACP agent");

        let id = AgentId::new_v4();
        let turns = Arc::new(TurnObservations::new());
        let pending = Arc::new(InputsPendingTable::new());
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
        before_start(&link, &attach, &clock);
        link.start(core.clone());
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
    assert_eq!(h.failed(), "the mail channel did not attach");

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
    assert_eq!(h.failed(), "session/new: no answer within 12 s");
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
fn the_link_gives_per_entry_acks_and_its_budget_stays_below_the_backstop() {
    assert!(ACP_HANDSHAKE_BUDGET < crate::manager::LINK_RESOLUTION_BACKSTOP);
    let dir = Scratch::new();
    let h = Harness::start(dir, Script::new().handshake(caps_load(), "s"), true, |_| {});
    assert_eq!(
        h.link.delivery_ack().state(),
        crate::types::DeliveryAckState::Available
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
fn a_permission_request_is_answered_fail_closed_and_its_tool_ends_refused() {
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
    let h = Harness::start(dir, script, true, |_| {});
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
                update(tool_call("late-1", "mcp__other__startup", "other")),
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
    assert_eq!(reason, "the mail channel did not attach");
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
    assert_eq!(h.failed(), "session/new: no answer within 12 s");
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
    assert_eq!(h.failed(), "the handshake did not finish within 12 s");
}

#[test]
fn answers_that_echo_long_option_ids_end_the_link_at_their_byte_bound() {
    let dir = Scratch::new();
    let long_option = "x".repeat(64 * 1024);
    let script = Script::new().handshake(caps_load(), "s").rule(
        Rule::on("session/prompt")
            .stop_reading_forever()
            .actions(vec![requests(
                "session/request_permission",
                permission_request(json!("s"), json!("t-1"), &[(&long_option, "reject_once")]),
                40,
            )]),
    );
    let h = Harness::start(dir, script, true, |_| {});
    h.ready_and_idle();
    h.user("go");
    assert_eq!(h.failed_status(), "the agent stopped reading answers");
    let (lines, bytes) = h.turn(|s| (s.outbox.len(), s.outbox_bytes));
    assert!(
        lines < 40,
        "the byte bound ended it, not the request count: {lines}"
    );
    assert!(
        bytes < super::worker::CONTROL_REPLY_BYTES + 2 * long_option.len() + 1024,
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
    assert_eq!(h.failed(), "the handshake did not finish within 12 s");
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
    assert_eq!(h.failed(), "initialize: no answer within 12 s");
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

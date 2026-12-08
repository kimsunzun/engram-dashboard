//! The ACP link — the [`AgentTransport`] of one ACP chat incarnation: it owns the adapter process and its group, the stdin
//!   writer, the waiting table, the turn state and the queued inputs under one state lock (ADR-0475 decision 2).
//!
//! [`open`] only spawns and starts the stderr drain; [`AgentTransport::start`] starts three threads, so the handshake runs
//!   after publication:
//! - `acp-pump` (`worker.rs`) reads the adapter's stdout and never waits on the writer or the hold thread — an agent request
//!   is answered through the writer's queue.
//! - `acp-writer` (`worker.rs`) is the only stdin writer: queued control lines first, then the next prompt the turn state
//!   releases. It drops stdin when the link closes.
//! - `acp-hold` (`session.rs`, `turn.rs`) runs the handshake, then the cancel hold, then watches the adapter's exit until the
//!   pump ends (`worker::watch_adapter_exit`, on every one of its waits), and is the turn-signal door's only caller
//!   in the link. The link outcome (`LinkResolution::Ready`) is delivered between the ready fold and the switch to `Ready`, so
//!   no prompt reaches the adapter before the manager saw the start succeed.
//!
//! Locks: lane → state, never the reverse (the turn-signal door is called holding both, so the door's own locks and the
//!   doorbell come after them); the child and the group come after the state lock (the hold thread's exit watch reads the
//!   adapter under it), and nothing takes the state lock while holding either; stdin is taken by the writer only (`shutdown`
//!   uses `try_lock`). Every lock and condvar
//!   mutex here is taken poison-tolerant (ADR-0475 decision 17). Emits run under the lane — an ADR-0006 exception the codex link's
//!   announcer takes too (`OutputSink::send` never blocks) — so a routing decision (observed or not) and its emit are one step
//!   against the door, and the list events of one input keep their order across threads.
//! Not built yet: permission settlement and link restart (S52.5 U2c), the leftover sweep (U3), the manager branch that opens a
//!   link (U4).
// ADR-0475

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::io::BufReader;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::process::{ChildStderr, ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use engram_dashboard_base::panic::{contain, uncontained};
use engram_dashboard_base::sync;
use engram_dashboard_base::time::Clock;
use engram_dashboard_platform::group::GroupOwner;
use serde_json::Value;

use super::map::{InputTokens, Mapper};
use super::redact::Secrets;
use super::rpc::RpcError;
use super::turn::{FirstTurnEvidence, TurnState};
use super::{session, turn, worker};
use crate::backend::{FirstTurnSink, SessionIdSink};
use crate::launch::escape_controls;
use crate::output_core::{OutputCore, DIAGNOSTIC_CAP_BYTES};
use crate::session_id::SessionId;
use crate::transport::spawn::{
    read_capped_line, skip_rest_of_line, spawn_piped, LineEnd, PipedChild, ReapingChild,
};
use crate::transport::{AgentTransport, LinkResolution, LinkSink};
use crate::types::{
    AgentId, CommandSpec, ControlCaps, DeliveryAck, InputCaps, InputEvent, InputOrigin, OutputCaps,
    OutputEvent, PtyError, TransportCaps, TurnInput, Withdraw,
};

/// How long the terminal teardown waits for the adapter to exit before it terminates the group.
const TEARDOWN_EXIT_WAIT: Duration = Duration::from_secs(2);

/// How long the terminal teardown waits for the platform to confirm the group empty after terminating it.
const TEARDOWN_CONFIRM_WAIT: Duration = Duration::from_secs(3);

/// The longest stderr line the drain keeps, in bytes.
const STDERR_LINE_MAX: usize = 4 * 1024;

/// The period of the teardown's process polls.
const TEARDOWN_POLL: Duration = Duration::from_millis(20);

/// The MCP endpoint of a chat launch — host-built from the control endpoint, never a guest field (ADR-0475 decision 3).
pub(crate) struct McpHttp {
    pub(crate) url: String,
    pub(crate) bearer: String,
}

/// The bearer prints as its length.
impl fmt::Debug for McpHttp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("McpHttp")
            .field("url_len", &self.url.len())
            .field("bearer_len", &self.bearer.len())
            .finish()
    }
}

/// What a harness hands the bridge for one chat launch. The harness side (`AgentHarness::chat_launch`) lands in U4.
pub(crate) struct ChatLaunch {
    pub(crate) spec: CommandSpec,
    pub(crate) session_meta: Option<Value>,
    pub(crate) additional_dirs: Vec<PathBuf>,
    /// Merged into `_meta` only when the live `initialize` does not advertise `additionalDirectories`.
    pub(crate) additional_dirs_meta: Option<Value>,
    pub(crate) config_options: Vec<(String, String)>,
    pub(crate) system_prompt: Option<String>,
    pub(crate) mcp: Option<McpHttp>,
}

/// Counts and lengths only: the session `_meta`, the prompt and the option values may hold user text.
impl fmt::Debug for ChatLaunch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChatLaunch")
            .field("additional_dirs", &self.additional_dirs.len())
            .field("config_options", &self.config_options.len())
            .field(
                "system_prompt_len",
                &self.system_prompt.as_ref().map(String::len),
            )
            .field("mcp", &self.mcp)
            .finish_non_exhaustive()
    }
}

/// One ACP incarnation's launch: the chat launch plus what the manager and the harness manifest decide.
pub(crate) struct AcpLaunch {
    pub(crate) chat: ChatLaunch,
    /// The stored session to reopen on a cold wake; `None` = a fresh session.
    pub(crate) resume: Option<SessionId>,
    /// The launch's instructions differ from the ones the stored session last applied.
    pub(crate) instructions_changed: bool,
    pub(crate) input_tokens: InputTokens,
    pub(crate) first_turn_evidence: FirstTurnEvidence,
}

impl fmt::Debug for AcpLaunch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcpLaunch")
            .field("chat", &self.chat)
            .field("resume", &self.resume)
            .field("instructions_changed", &self.instructions_changed)
            .field("input_tokens", &self.input_tokens)
            .field("first_turn_evidence", &self.first_turn_evidence)
            .finish()
    }
}

/// Whether the daemon control plane has bound a new MCP session carrying this link generation's attach nonce — the
///   positive half of the attach evidence (ADR-0475 decision 7). The daemon implements it in U4.
pub(crate) trait McpAttachWatch: Send + Sync {
    fn bound(&self, agent: AgentId, epoch: u32, attach: &str) -> bool;
}

/// What the link reports through or reads from outside.
pub(crate) struct LinkPorts {
    pub(crate) session_id: Option<SessionIdSink>,
    pub(crate) first_turn: Option<FirstTurnSink>,
    pub(crate) link: Option<LinkSink>,
    pub(crate) attach: Arc<dyn McpAttachWatch>,
    /// The hold thread's clock (handshake budget, cancel timeline); tests drive it by hand.
    pub(crate) clock: Arc<dyn Clock>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    /// Every event is emitted without turn observation; the turn table holds the publication `Progress`.
    Handshake,
    /// The ready fold applied and `LinkResolution::Ready` is being delivered: no prompt is written yet, and a startup failure
    ///   report is only recorded — the switch to `Ready` turns it into the terminal teardown.
    ReadyPending,
    Ready,
}

/// What a waiting request is.
pub(super) enum Waiting {
    /// A handshake request; the pump fills the answer and the hold thread takes it.
    Answer(Option<Result<Value, RpcError>>),
    /// The prompt in flight; the pump maps its response at once.
    Prompt,
}

/// MCP attach evidence (a): a failed `mcp__<server>__startup` tool call.
#[derive(Default)]
pub(super) struct AttachState {
    /// The handshake sent an MCP entry — only then is a startup report watched.
    pub(super) watching: bool,
    /// The ids of our server's running startup calls (bounded), whose later failure counts.
    pub(super) startup_ids: HashSet<String>,
    /// The masked report text, once one arrived.
    pub(super) failed: Option<String>,
}

pub(super) struct State {
    /// The link generation. Lines of an older generation are dropped (the restart of U2c raises it).
    pub(super) gen: u64,
    /// No new writes; the writer drops stdin, the hold thread's timeline ends, inputs are refused.
    pub(super) closed: bool,
    pub(super) phase: Phase,
    pub(super) next_id: i64,
    /// This generation's waiting table.
    pub(super) waiting: HashMap<i64, Waiting>,
    /// Control lines, written before any prompt in arrival order. Changed only through [`State::queue_line`] and
    ///   [`State::next_line`], which keep `outbox_bytes`.
    pub(super) outbox: VecDeque<Vec<u8>>,
    /// The bytes queued in `outbox`.
    pub(super) outbox_bytes: usize,
    /// The session being opened or open — updates of another session are dropped.
    pub(super) session: Option<SessionId>,
    pub(super) turn: TurnState,
    pub(super) attach: AttachState,
    /// The reason of a terminal teardown in progress; the pump finishes with it.
    pub(super) teardown: Option<String>,
    /// The pump left its read loop (EOF or a panic); the exit watch stops.
    pub(super) pump_done: bool,
    pub(super) exit_watch: ExitWatch,
}

/// The adapter's exit as the hold thread saw it, apart from its stdout ([`worker::watch_adapter_exit`]).
#[derive(Default)]
pub(super) struct ExitWatch {
    /// When the adapter was first seen exited — real time, as the reap grace is.
    pub(super) exited_at: Option<Instant>,
    /// The group was terminated because the pump had not ended within the grace (or a teardown had already taken it).
    pub(super) group_ended: bool,
    /// A failed terminate was logged; the watch retries on later ticks without logging again.
    pub(super) warned: bool,
}

impl State {
    pub(super) fn queue_line(&mut self, line: Vec<u8>) {
        self.outbox_bytes += line.len();
        self.outbox.push_back(line);
    }

    pub(super) fn next_line(&mut self) -> Option<Vec<u8>> {
        let line = self.outbox.pop_front()?;
        self.outbox_bytes -= line.len();
        Some(line)
    }
}

/// The emit lane — the mapper and the emit-time bookkeeping; held across a routing decision and its emit.
pub(super) struct Lane {
    pub(super) mapper: Mapper,
    /// `start` announced the inputs taken before it: from now on an input's `Queued` goes out when it is taken. Set and read
    ///   under the lane, so an input taken while `start` announces cannot get its `Queued` ahead of an earlier one.
    pub(super) started: bool,
    /// Update kinds already logged as dropped (each once; bounded).
    pub(super) dropped_kinds: HashSet<String>,
    /// Kinds past the bound were met and logged once.
    pub(super) dropped_kinds_untracked: bool,
    /// Logged once: a prompt response without readable `usage` under `"usage"` evidence.
    pub(super) usage_missing_logged: bool,
}

/// The stdout source the pump reads, tagged with its generation, and the teardown report the pump waits for.
pub(super) struct Source {
    pub(super) gen: u64,
    pub(super) stdout: Option<ChildStdout>,
    pub(super) teardown_done: bool,
}

pub(super) struct Inner {
    pub(super) state: Mutex<State>,
    /// Woken on every state change the writer, the hold thread or a handshake wait may be waiting on.
    pub(super) wake: Condvar,
    pub(super) lane: Mutex<Lane>,
    pub(super) secrets: Secrets,
    pub(super) clock: Arc<dyn Clock>,
    /// The user turned this incarnation off (`begin_retire` / `shutdown`): no link outcome is delivered, no input is taken, no
    ///   further prompt is written, the hold thread stops and the terminal teardown does nothing. Set while holding the state lock, so a step that checks it under that lock is
    ///   ordered with the stop.
    // ADR-0475 decision 14: a stop during the hold wins over everything.
    pub(super) retiring: AtomicBool,
    pub(super) core: OnceLock<Arc<OutputCore>>,
    pub(super) sid_sink: Option<SessionIdSink>,
    pub(super) first_turn_sink: Option<FirstTurnSink>,
    pub(super) attach: Arc<dyn McpAttachWatch>,
    pub(super) input_tokens: InputTokens,
    pub(super) evidence: FirstTurnEvidence,
    /// Taken by the hold thread when the handshake starts.
    pub(super) plan: Mutex<Option<session::Plan>>,
    /// Taken by the hold thread; delivered at most once.
    pub(super) link_sink: Mutex<Option<LinkSink>>,
    pub(super) source: Mutex<Source>,
    pub(super) source_cv: Condvar,
    pub(super) stdin: Mutex<Option<ChildStdin>>,
    pub(super) child: Mutex<ReapingChild>,
    /// The current adapter group; the terminal teardown takes it out.
    pub(super) group: Mutex<Option<GroupOwner>>,
    stderr: Arc<StderrTail>,
    #[cfg(test)]
    pub(super) seams: TestSeams,
}

#[cfg(test)]
pub(super) type PromptWriteSeam = Box<dyn Fn() -> std::io::Result<()> + Send + Sync>;

#[cfg(test)]
pub(super) type Seam = Box<dyn Fn() + Send + Sync>;

#[cfg(test)]
pub(super) type LineSeam = Box<dyn Fn(&[u8]) + Send + Sync>;

#[cfg(test)]
pub(super) type DeliverSeam = Box<dyn Fn(&LinkResolution) + Send + Sync>;

/// Test-only fault and observation points.
#[cfg(test)]
#[derive(Default)]
pub(super) struct TestSeams {
    /// Runs on the writer after it reserved a prompt and before the write starts.
    pub(super) on_reserved: Mutex<Option<Seam>>,
    /// Runs on the writer while the prompt is `Writing`, right before the line goes to the pipe; an `Err` stands for the
    ///   write's failure.
    pub(super) before_prompt_write: Mutex<Option<PromptWriteSeam>>,
    /// Runs right before a link outcome goes to the link sink, with no link lock held.
    pub(super) on_deliver: Mutex<Option<DeliverSeam>>,
    /// Runs on the hold thread after the handshake passed and before the ready locks are taken.
    pub(super) before_ready_locks: Mutex<Option<Seam>>,
    /// Runs in `start` after the core is set and before the early inputs are announced.
    pub(super) before_announce: Mutex<Option<Seam>>,
    /// The hold thread's timeline (the handshake, then the cancel hold) returned; its exit watch may go on.
    pub(super) hold_ended: AtomicBool,
    /// The hold thread returned, its exit watch included.
    pub(super) hold_thread_done: AtomicBool,
    /// `start` acts as if the pump thread could not be spawned.
    pub(super) refuse_pump_spawn: AtomicBool,
    /// Runs on the pump before each line is handled, with no link lock held.
    pub(super) before_line: Mutex<Option<LineSeam>>,
}

/// How an event batch reaches the core.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Observed,
    /// The batch door without turn observation — the handshake's history and a cancel hold's events (ADR-0475 decisions 6 and 14).
    Unobserved,
}

impl Inner {
    pub(super) fn core(&self) -> &Arc<OutputCore> {
        self.core
            .get()
            .expect("the link's threads start after start() set the core")
    }

    /// Emits under `uncontained`: an emit changes shared agent state (ADR-0475 decision 17).
    pub(super) fn emit(&self, events: Vec<OutputEvent>, route: Route) {
        if events.is_empty() {
            return;
        }
        let core = self.core();
        uncontained(|| match route {
            Route::Observed => {
                for event in events {
                    core.emit(event);
                }
            }
            Route::Unobserved => core.emit_batch_without_turn_observation(events),
        });
    }

    pub(super) fn deliver_link(&self, resolution: LinkResolution) {
        if self.retiring.load(Ordering::Acquire) {
            tracing::debug!(agent = %self.core().id(), "acp: link outcome not delivered; the agent is retiring");
            return;
        }
        if let Some(sink) = sync::lock(&self.link_sink).take() {
            #[cfg(test)]
            if let Some(seam) = sync::lock(&self.seams.on_deliver).as_ref() {
                seam(&resolution);
            }
            uncontained(|| sink(resolution));
        }
    }

    /// Agent text bound for a log line or a failure reason: exact issued values, then the pattern masker, then control
    ///   characters escaped.
    pub(super) fn masked(&self, text: &str) -> String {
        escape_controls(&self.secrets.mask(text))
    }
}

/// Spawns the adapter of `launch` and starts the stderr drain; nothing is written to it before
///   [`AgentTransport::start`] (ADR-0475 decision 6). Returns the adapter's pid.
pub(crate) fn open(
    launch: AcpLaunch,
    ports: LinkPorts,
) -> Result<(AcpLink, Option<u32>), PtyError> {
    let AcpLaunch {
        chat,
        resume,
        instructions_changed,
        input_tokens,
        first_turn_evidence,
    } = launch;
    let ChatLaunch {
        spec,
        session_meta,
        additional_dirs,
        additional_dirs_meta,
        config_options,
        system_prompt,
        mcp,
    } = chat;
    let secrets = Secrets::new(mcp.iter().map(|m| m.bearer.clone()));
    let PipedChild {
        child,
        stdin,
        stdout,
        stderr,
        group,
    } = spawn_piped(&spec, "acp adapter")?;
    let pid = child.id();
    let tail = Arc::new(StderrTail::default());
    if let Some(stderr) = stderr {
        drain_stderr(stderr, tail.clone(), secrets.clone());
    }
    let plan = session::Plan {
        cwd: spec.cwd.clone(),
        session_meta,
        additional_dirs,
        additional_dirs_meta,
        config_options,
        system_prompt,
        mcp,
        resume,
        instructions_changed,
    };
    let inner = Inner {
        state: Mutex::new(State {
            gen: 1,
            closed: false,
            phase: Phase::Handshake,
            next_id: 0,
            waiting: HashMap::new(),
            outbox: VecDeque::new(),
            outbox_bytes: 0,
            session: None,
            turn: TurnState::default(),
            attach: AttachState::default(),
            teardown: None,
            pump_done: false,
            exit_watch: ExitWatch::default(),
        }),
        wake: Condvar::new(),
        lane: Mutex::new(Lane {
            mapper: Mapper::with_secrets(secrets.clone()),
            started: false,
            dropped_kinds: HashSet::new(),
            dropped_kinds_untracked: false,
            usage_missing_logged: false,
        }),
        secrets,
        clock: ports.clock,
        retiring: AtomicBool::new(false),
        core: OnceLock::new(),
        sid_sink: ports.session_id,
        first_turn_sink: ports.first_turn,
        attach: ports.attach,
        input_tokens,
        evidence: first_turn_evidence,
        plan: Mutex::new(Some(plan)),
        link_sink: Mutex::new(ports.link),
        source: Mutex::new(Source {
            gen: 1,
            stdout,
            teardown_done: false,
        }),
        source_cv: Condvar::new(),
        stdin: Mutex::new(stdin),
        child: Mutex::new(child),
        group: Mutex::new(Some(group)),
        stderr: tail,
        #[cfg(test)]
        seams: TestSeams::default(),
    };
    let delivery_ack = Arc::new(DeliveryAck::new());
    delivery_ack.set_available();
    Ok((
        AcpLink {
            inner: Arc::new(inner),
            delivery_ack,
        },
        Some(pid),
    ))
}

pub(crate) struct AcpLink {
    inner: Arc<Inner>,
    /// Per-entry acks are always available on an ACP link: the prompt write is the hand-over (ADR-0475 decision 12).
    delivery_ack: Arc<DeliveryAck>,
}

impl AcpLink {
    /// The value `SpawnParts::delivery_ack` carries for this incarnation (the manager branch of U4).
    // ADR-0231
    pub(crate) fn delivery_ack(&self) -> Arc<DeliveryAck> {
        self.delivery_ack.clone()
    }
}

impl fmt::Debug for AcpLink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcpLink").finish_non_exhaustive()
    }
}

#[cfg(test)]
impl AcpLink {
    pub(super) fn inner(&self) -> &Arc<Inner> {
        &self.inner
    }
}

/// Starts a named link thread; a thread that cannot start closes the link with that reason.
fn spawn_link_thread(inner: &Arc<Inner>, name: &str, body: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(body)
    {
        let reason = format!("{name} thread failed to start: {e}");
        tracing::warn!(agent = %inner.core().id(), "acp: {reason}");
        inner.deliver_link(LinkResolution::Failed {
            reason: reason.clone(),
        });
        terminal_teardown(inner, reason);
    }
}

impl AgentTransport for AcpLink {
    /// A second call does nothing.
    fn start(&self, core: Arc<OutputCore>) {
        if self.inner.core.set(core.clone()).is_err() {
            return;
        }
        self.inner.stderr.attach(&core);
        #[cfg(test)]
        if let Some(seam) = sync::lock(&self.inner.seams.before_announce).as_ref() {
            seam();
        }
        turn::announce_early_inputs(&self.inner);

        let writer = self.inner.clone();
        spawn_link_thread(&self.inner, "acp-writer", move || {
            // ADR-0475 decision 17: a panic in the writer ends the link through the terminal teardown.
            if contain(AssertUnwindSafe(|| worker::write_loop(&writer))).is_err() {
                terminal_teardown(&writer, "internal error in the chat link".to_owned());
            }
        });

        let hold = self.inner.clone();
        spawn_link_thread(&self.inner, "acp-hold", move || {
            let body = || {
                if session::run(&hold) {
                    turn::hold_loop(&hold);
                }
            };
            if contain(AssertUnwindSafe(body)).is_err() {
                terminal_teardown(&hold, "internal error in the chat link".to_owned());
            }
            #[cfg(test)]
            hold.seams.hold_ended.store(true, Ordering::SeqCst);
            // Whatever ended the timeline, the adapter's exit is watched until the pump ends.
            if contain(AssertUnwindSafe(|| worker::watch_until_pump_ends(&hold))).is_err() {
                terminal_teardown(&hold, "internal error in the chat link".to_owned());
            }
            #[cfg(test)]
            hold.seams.hold_thread_done.store(true, Ordering::SeqCst);
        });

        let (done_tx, done_rx) = mpsc::channel();
        let pump = self.inner.clone();
        let pump_core = core.clone();
        let body = move || {
            let reason = worker::pump(&pump);
            pump_core.finish(reason);
            let _ = done_tx.send(());
        };
        #[cfg(test)]
        let refused = self.inner.seams.refuse_pump_spawn.load(Ordering::SeqCst);
        #[cfg(not(test))]
        let refused = false;
        let spawned = if refused {
            Err(std::io::Error::other("refused by a test seam"))
        } else {
            std::thread::Builder::new()
                .name("acp-pump".into())
                .spawn(body)
        };
        match spawned {
            Ok(handle) => core.attach_pump(handle, done_rx),
            Err(e) => {
                tracing::warn!(agent = %core.id(), "acp: acp-pump thread failed to start: {e}");
                // No pump will end, so the hold thread's exit watch must not wait for one.
                {
                    let mut st = sync::lock(&self.inner.state);
                    st.pump_done = true;
                    self.inner.wake.notify_all();
                }
                core.finish(crate::types::TerminalReason::Error(format!(
                    "acp-pump thread failed to start: {e}"
                )));
            }
        }
    }

    /// Mail: no list events, never lifts the halt.
    fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
        let InputEvent::Raw(body) = input;
        turn::accept(
            &self.inner,
            TurnInput {
                id: uuid::Uuid::new_v4().to_string(),
                body,
                origin: InputOrigin::Mail,
            },
        )
    }

    fn send_turn(&self, turn: TurnInput) -> Result<(), PtyError> {
        turn::accept(&self.inner, turn)
    }

    fn withdraw(&self, id: &str) -> Withdraw {
        turn::withdraw(&self.inner, id)
    }

    fn resize(&self, _cols: u16, _rows: u16) -> Result<(), PtyError> {
        Err(PtyError::Unsupported(
            "AcpLink::resize (a pipe has no terminal size)".into(),
        ))
    }

    /// The cancel of the prompt in flight (`session/cancel`); with none in flight, or during a hold, it does nothing.
    fn interrupt(&self) -> Result<(), PtyError> {
        turn::cancel(&self.inner)
    }

    /// Brief: takes the state lock only to order the stop with the hold thread's and the writer's checks.
    fn begin_retire(&self) {
        let _st = sync::lock(&self.inner.state);
        self.inner.retiring.store(true, Ordering::Release);
        self.inner.wake.notify_all();
    }

    /// Nothing is waited for here (`core.join_pump` waits). Kill before touching stdin: the writer can hold the stdin lock in a
    ///   blocked write.
    // ADR-0001
    fn shutdown(&self) {
        let inner = &self.inner;
        {
            let mut st = sync::lock(&inner.state);
            inner.retiring.store(true, Ordering::Release);
            st.closed = true;
            inner.wake.notify_all();
        }
        {
            let mut child = sync::lock(&inner.child);
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(group) = sync::lock(&inner.group).as_ref() {
            let _ = group.terminate(1);
        }
        if let Ok(mut stdin) = inner.stdin.try_lock() {
            stdin.take();
        }
    }

    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: false,
                message: true,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: false,
                structured: true,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: false,
                interrupt: true,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

/// The link's terminal teardown: closes the link (no new writes; the writer drops stdin), then on a thread of its own waits
///   for the adapter to exit, terminates the group and waits for the platform to confirm it empty; the pump finishes with
///   `reason` only after that report. The first call wins, and an earlier stop or close wins over it: while the agent retires
///   (`shutdown` ends the adapter and the pump finishes `Killed`) or once the link closed (the pump's end, a failed start, a
///   write that failed after the adapter exited) it does nothing, so the pump keeps its own outcome. `reason` is already masked.
/// U2c routes the panic recovery and the exhausted permission reserve here.
// ADR-0475 decision 17: the terminate is an exception to ADR-0199's "the path kills nothing".
pub(super) fn terminal_teardown(inner: &Arc<Inner>, reason: String) {
    {
        let mut st = sync::lock(&inner.state);
        if st.teardown.is_some() {
            return;
        }
        if inner.retiring.load(Ordering::Acquire) {
            drop(st);
            tracing::debug!(agent = ?inner.core.get().map(|c| c.id()), "acp: link teardown skipped; the agent is retiring: {reason}");
            return;
        }
        if st.closed {
            drop(st);
            tracing::debug!(agent = ?inner.core.get().map(|c| c.id()), "acp: link teardown skipped; the link already closed: {reason}");
            return;
        }
        st.teardown = Some(reason.clone());
        st.closed = true;
        inner.wake.notify_all();
    }
    tracing::warn!(agent = ?inner.core.get().map(|c| c.id()), "acp: link teardown: {reason}");
    let group = sync::lock(&inner.group).take();
    let helper = inner.clone();
    let spawned = std::thread::Builder::new()
        .name("acp-teardown".into())
        .spawn(move || {
            if !end_adapter(&helper, group) {
                tracing::warn!(agent = ?helper.core.get().map(|c| c.id()), "acp: adapter tree not confirmed gone");
            }
            report_teardown_done(&helper);
        });
    if let Err(e) = spawned {
        tracing::warn!("acp: acp-teardown thread failed to start: {e}");
        report_teardown_done(inner);
    }
}

fn report_teardown_done(inner: &Inner) {
    sync::lock(&inner.source).teardown_done = true;
    inner.source_cv.notify_all();
}

/// `true` = the platform confirmed the group empty. Outside Windows the group has no member count, so it is never confirmed
///   (U2c adds the POSIX confirmation).
fn end_adapter(inner: &Inner, group: Option<GroupOwner>) -> bool {
    let exit_by = Instant::now() + TEARDOWN_EXIT_WAIT;
    loop {
        let exited = matches!(sync::lock(&inner.child).try_wait(), Ok(Some(_)));
        if exited || Instant::now() >= exit_by {
            break;
        }
        std::thread::sleep(TEARDOWN_POLL);
    }
    // `shutdown` keeps the owner in its slot, so a missing one was taken by an earlier teardown.
    let Some(group) = group else {
        return false;
    };
    let _ = group.terminate(1);
    let confirm_by = Instant::now() + TEARDOWN_CONFIRM_WAIT;
    loop {
        match group.active_processes() {
            Ok(0) => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
        if Instant::now() >= confirm_by {
            return false;
        }
        std::thread::sleep(TEARDOWN_POLL);
    }
}

/// Waits for the teardown helper's report, when a teardown is in progress, and returns its reason.
pub(super) fn wait_teardown(inner: &Inner) -> Option<String> {
    let reason = sync::lock(&inner.state).teardown.clone()?;
    let mut source = sync::lock(&inner.source);
    while !source.teardown_done {
        source = sync::wait_timeout(&inner.source_cv, source, turn::HOLD_POLL).0;
    }
    Some(reason)
}

#[cfg(test)]
impl Inner {
    /// Stderr lines buffered because the core did not exist yet.
    pub(super) fn early_stderr_lines(&self) -> usize {
        sync::lock(&self.stderr.0).early.len()
    }
}

/// The stderr lines that arrive before the core exists, handed to it at `start`.
#[derive(Default)]
struct StderrTail(Mutex<TailState>);

#[derive(Default)]
struct TailState {
    core: Option<Arc<OutputCore>>,
    early: VecDeque<String>,
    early_bytes: usize,
}

impl StderrTail {
    fn push(&self, line: &str) {
        let mut tail = sync::lock(&self.0);
        if let Some(core) = &tail.core {
            core.push_diagnostic(line);
            return;
        }
        tail.early_bytes += line.len();
        tail.early.push_back(line.to_owned());
        // The core keeps only its last `DIAGNOSTIC_CAP_BYTES` anyway.
        while tail.early_bytes > DIAGNOSTIC_CAP_BYTES {
            match tail.early.pop_front() {
                Some(old) => tail.early_bytes -= old.len(),
                None => break,
            }
        }
    }

    fn attach(&self, core: &Arc<OutputCore>) {
        let mut tail = sync::lock(&self.0);
        for line in tail.early.drain(..) {
            core.push_diagnostic(&line);
        }
        tail.early_bytes = 0;
        tail.core = Some(core.clone());
    }
}

/// Drains the adapter's stderr to its end: each line masked (issued values first) into the diagnostic tail and the debug log.
///   Lines are read as bytes up to [`STDERR_LINE_MAX`], so a non-UTF-8 or newline-free stream neither stops the drain (a
///   stopped drain blocks the adapter on a full pipe) nor grows memory. A longer line is dropped whole, not cut: a cut could
///   keep part of an issued value, which the exact redaction would no longer find.
// ADR-0172
fn drain_stderr(stderr: ChildStderr, tail: Arc<StderrTail>, secrets: Secrets) {
    let spawned = std::thread::Builder::new()
        .name("acp-stderr".into())
        .spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match read_capped_line(&mut reader, STDERR_LINE_MAX, &mut buf) {
                    Ok(LineEnd::Eof) | Err(_) => break,
                    Ok(LineEnd::Complete) => {}
                    Ok(LineEnd::Cut) => {
                        if skip_rest_of_line(&mut reader).is_err() {
                            break;
                        }
                        let note =
                            format!("(a stderr line over {STDERR_LINE_MAX} bytes was dropped)");
                        tail.push(&note);
                        tracing::debug!(target: "agent_stderr", "{note}");
                        continue;
                    }
                }
                let line = String::from_utf8_lossy(&buf);
                let line = line.trim_end_matches(['\r', '\n']);
                if line.is_empty() {
                    continue;
                }
                let masked = escape_controls(&secrets.mask(line));
                tail.push(&masked);
                tracing::debug!(target: "agent_stderr", "{masked}");
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("acp: acp-stderr thread failed to start: {e}");
    }
}

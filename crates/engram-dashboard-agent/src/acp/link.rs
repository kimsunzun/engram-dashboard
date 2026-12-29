//! The ACP link — the [`AgentTransport`] of one ACP chat incarnation: it owns the adapter process and its group, the stdin
//!   writer, the waiting table, the turn state and the queued inputs under one state lock (ADR-0475 decision 2).
//!
//! [`open`] only spawns and starts the stderr drain; [`AgentTransport::start`] starts four threads, so the handshake runs
//!   after publication:
//! - `acp-pump` (`worker.rs`) reads the adapter's stdout and never waits on the writer or the hold thread — an agent request
//!   is answered through the writer's queue.
//! - `acp-writer` (`worker.rs`) is the only stdin writer: queued control lines first, then the next prompt the turn state
//!   releases. It drops stdin when the link closes.
//! - `acp-hold` (`session.rs`, `turn.rs`) runs the handshake, then the cancel hold and the link restart, then watches the
//!   adapter's exit until the pump ends; on every one of its waits it also expires permission requests (`turn::tick`). It is the
//!   turn-signal door's only caller in the link. The link outcome (`LinkResolution::Ready`) is delivered between the ready fold
//!   and the switch to `Ready`, so no prompt reaches the adapter before the manager saw the start succeed.
//! - `acp-worker` (`worker.rs`) makes the guest calls (`permission-answer`, `usage-from-meta`) off the pump: two lanes,
//!   permission first.
//!
//! Restart: one pump across generations. A restart raises `State.gen`, drops the old generation's waiting table, queued lines,
//!   permission table and refused set, confirms the old group gone through the platform, spawns the next adapter into the same
//!   slots and swaps the pump's source; lines and writes are tagged with their generation, so nothing of the old adapter
//!   reaches the new one. While `restarting` is set the pump does not take the old adapter's EOF for the session's end.
//! Panics: the writer, hold and worker bodies run inside `panic::contain` and end the link through [`terminal_teardown`]; calls
//!   in them that change agent shared state (emits, the door, the sinks, usage) run `uncontained`.
//!
//! Locks: lane → state, never the reverse (the turn-signal door is called holding both, so the door's own locks and the
//!   doorbell come after them); the child and the group come after the state lock (the hold thread's exit watch reads the
//!   adapter under it), and nothing takes the state lock while holding either; the worker lanes come after the state lock; the
//!   source lock is taken alone; the sweep slot lock is taken alone or, in `sweep::close_window`, under the state lock with the
//!   watch lock inside it (nothing holding the slot or the watch takes the state lock). Stdin is written by the writer only; `shutdown` and the terminal teardown take it with
//!   `try_lock`, and a restart publishes the next pipe only after the old group is confirmed gone, when a write into the old
//!   pipe has failed. Every lock and condvar
//!   mutex here is taken poison-tolerant (ADR-0475 decision 17). Emits run under the lane — an ADR-0006 exception
//!   (`OutputSink::send` never blocks) — so a routing decision (observed or not) and its emit are one step
//!   against the door, and the list events of one input keep their order across threads.
//! Leftover sweep (`sweep.rs`): the current group's watch sits in its own slot, replaced by a restart's step 5; the writer starts
//!   each prompt's record, the hold thread runs the kill point, the escalation, the 7 s check and the barrier, and a window it cannot
//!   prove clean is answered with the restart. The slot lock nests only as `close_window` takes it (above).
//! The manager opens a link for a launch whose harness reports `TransportShape::Acp` (`manager/acp_launch.rs`).
// ADR-0475

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;
use std::io::BufReader;
use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::process::{ChildStderr, ChildStdin, ChildStdout};
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use engram_dashboard_base::panic::{contain, uncontained};
use engram_dashboard_base::sync;
use engram_dashboard_base::time::Clock;
use engram_dashboard_platform::env::env_key_eq;
use engram_dashboard_platform::group::{GroupOwner, PinnedMember};
use serde_json::Value;

use super::map::{InputTokens, Mapper, UsageCost};
use super::permission;
use super::redact::Secrets;
use super::rpc::RpcError;
use super::sweep::{LaunchRoles, Watch};
use super::turn::{FirstTurnEvidence, TurnState};
use super::worker::{self, Lanes, LinkGuest};
use super::{session, sweep, turn};
use crate::backend::{FirstTurnSink, SessionIdSink};
use crate::launch::escape_controls;
use crate::output_core::{OutputCore, DIAGNOSTIC_CAP_BYTES};
use crate::session_id::SessionId;
use crate::transport::spawn::{
    read_capped_line, skip_rest_of_line, spawn_piped, LineEnd, PipedChild, ReapingChild,
};
use crate::transport::{AgentTransport, LinkResolution, LinkSink};
use crate::types::{
    AgentId, CommandSpec, ControlCaps, InputCaps, InputEvent, InputOrigin, OutputCaps, OutputEvent,
    PtyError, TransportCaps, TurnInput, Withdraw, TOKEN_ENV,
};

/// The failure reason of a contained panic in a link thread; the details are in the panic hook's log line.
// ADR-0475 decision 17
pub(super) const INTERNAL_ERROR: &str = "internal error in the chat link";

/// How long the terminal teardown waits for the adapter to exit before it terminates the group.
const TEARDOWN_EXIT_WAIT: Duration = Duration::from_secs(2);

/// How long the terminal teardown waits for the platform to confirm the group empty after terminating it.
const TEARDOWN_CONFIRM_WAIT: Duration = Duration::from_secs(3);

/// The longest stderr line the drain keeps, in bytes.
const STDERR_LINE_MAX: usize = 4 * 1024;

/// The period of the teardown's process polls.
const TEARDOWN_POLL: Duration = Duration::from_millis(20);

/// How long a restart waits for the platform to confirm the old group gone before it gives up on the restart.
// ADR-0475 decision 16
pub(super) const RESTART_CONFIRM_WAIT: Duration = Duration::from_secs(5);

/// The MCP endpoint of a chat launch — host-built from the control endpoint, never a guest field (ADR-0475 decision 3).
#[derive(Clone)]
pub struct McpHttp {
    pub url: String,
    pub bearer: String,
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

/// What a harness hands the bridge for one chat launch (`AgentHarness::chat_launch`).
pub struct ChatLaunch {
    pub spec: CommandSpec,
    pub session_meta: Option<Value>,
    pub additional_dirs: Vec<PathBuf>,
    /// Merged into `_meta` only when the live `initialize` does not advertise `additionalDirectories`.
    pub additional_dirs_meta: Option<Value>,
    pub config_options: Vec<(String, String)>,
    pub system_prompt: Option<String>,
    pub mcp: Option<McpHttp>,
    /// Who the launch's processes are, for the leftover sweep's exemption by role.
    pub roles: LaunchRoles,
}

/// What a harness declares about reading its ACP chat (`AgentHarness::chat_declarations`) — manifest `chat.input_tokens`,
///   `chat.first_turn_evidence` and `chat.usage_cost`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatDeclarations {
    pub input_tokens: InputTokens,
    pub first_turn_evidence: FirstTurnEvidence,
    pub usage_cost: UsageCost,
}

/// The manifest defaults: `"as-sent"`, `"usage"` and `"figure"`.
impl Default for ChatDeclarations {
    fn default() -> Self {
        Self {
            input_tokens: InputTokens::AsSent,
            first_turn_evidence: FirstTurnEvidence::Usage,
            usage_cost: UsageCost::Figure,
        }
    }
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
    pub(crate) usage_cost: UsageCost,
}

impl fmt::Debug for AcpLaunch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcpLaunch")
            .field("chat", &self.chat)
            .field("resume", &self.resume)
            .field("instructions_changed", &self.instructions_changed)
            .field("input_tokens", &self.input_tokens)
            .field("first_turn_evidence", &self.first_turn_evidence)
            .field("usage_cost", &self.usage_cost)
            .finish()
    }
}

/// Whether the daemon control plane has bound a new MCP session carrying this link generation's attach nonce — the
///   positive half of the attach evidence (ADR-0475 decision 7). The manager hands every link the one it was built with.
/// ★Must answer at once from memory — never block, never call back into the link★: the handshake and a restart call it on the
///   hold thread and check their deadline only after it returns, and the pump waits for a running restart before it finishes,
///   so a blocking implementation would keep a stopped agent from ever finishing.
pub trait McpAttachWatch: Send + Sync {
    fn bound(&self, agent: AgentId, epoch: u32, attach: &str) -> bool;
}

/// What the link reports through or reads from outside.
pub(crate) struct LinkPorts {
    pub(crate) session_id: Option<SessionIdSink>,
    pub(crate) first_turn: Option<FirstTurnSink>,
    pub(crate) link: Option<LinkSink>,
    pub(crate) attach: Arc<dyn McpAttachWatch>,
    /// The harness's live guest calls; `None` = a harness with no guest (every permission request gets the host default).
    pub(crate) guest: Option<Arc<dyn LinkGuest>>,
    /// The hold thread's clock (handshake budget, cancel timeline, permission deadlines); tests drive it by hand.
    pub(crate) clock: Arc<dyn Clock>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    /// Every event is emitted without turn observation; the turn table holds the publication `Progress` (a restart: the cancelled turn's).
    ///   ★Left only under the state lock that also covers the end fold of that hold★ (`turn::release_handshake_hold`, `turn::finish_restart`):
    ///   the stop check reads the phase, then the table (`AgentManager::is_working`).
    // ADR-0576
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
    /// The link generation. Lines of an older generation are dropped; a restart raises it.
    pub(super) gen: u64,
    /// A restart is replacing the adapter: the pump waits for the next generation's source instead of ending at an EOF, and the
    ///   exit watch rests. Cleared on every exit of the restart (`session::restart`).
    pub(super) restarting: bool,
    /// The newest generation whose stdout ended — a restart's handshake fails on its own adapter's end.
    pub(super) ended_gen: u64,
    /// The request id of a restart's `session/load` while it replays history: this generation's updates are dropped, not
    ///   emitted. The pump clears it when that request's answer arrives (`worker::on_response`), so what follows is live.
    pub(super) drop_replay: Option<i64>,
    /// The pump decided to end (set with `closed`, or at an EOF while no restart runs): a restart that has not started never
    ///   starts, and one that runs publishes nothing more.
    pub(super) ending: bool,
    /// No new writes; the writer drops stdin, the hold thread's timeline ends, inputs are refused.
    pub(super) closed: bool,
    pub(super) phase: Phase,
    pub(super) next_id: i64,
    /// This generation's waiting table.
    pub(super) waiting: HashMap<i64, Waiting>,
    /// Control lines of this generation, written before any prompt in arrival order. Changed only through
    ///   [`State::queue_line`], [`State::queue_reserved_line`], [`State::next_line`] and [`State::retire_generation`], which keep
    ///   `outbox_bytes`.
    pub(super) outbox: VecDeque<OutLine>,
    /// The bytes queued in `outbox`.
    pub(super) outbox_bytes: usize,
    /// The session being opened or open — updates of another session are dropped.
    pub(super) session: Option<SessionId>,
    pub(super) turn: TurnState,
    pub(super) attach: AttachState,
    /// This generation's permission settlement table and response reserve.
    pub(super) perms: permission::Table,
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

/// One queued control line, tagged with the generation it was written for.
pub(super) struct OutLine {
    pub(super) gen: u64,
    pub(super) bytes: Vec<u8>,
    /// A permission answer: its write completion gives a response reserve slot back.
    pub(super) reserved: bool,
}

impl State {
    pub(super) fn queue_line(&mut self, line: Vec<u8>) {
        self.push_line(line, false);
    }

    /// A permission answer — never refused; the response reserve bounds it (`permission.rs`).
    pub(super) fn queue_reserved_line(&mut self, line: Vec<u8>) {
        self.push_line(line, true);
    }

    fn push_line(&mut self, bytes: Vec<u8>, reserved: bool) {
        self.outbox_bytes += bytes.len();
        self.outbox.push_back(OutLine {
            gen: self.gen,
            bytes,
            reserved,
        });
    }

    pub(super) fn next_line(&mut self) -> Option<OutLine> {
        let line = self.outbox.pop_front()?;
        self.outbox_bytes -= line.bytes.len();
        Some(line)
    }

    /// The restart's first step: the next generation starts with no waiting request, queued line, permission entry, reserve,
    ///   refused id or attach state of the old one, and the adapter's exit is watched afresh.
    // ADR-0475 decision 16
    pub(super) fn retire_generation(&mut self) {
        self.gen += 1;
        self.waiting.clear();
        self.outbox.clear();
        self.outbox_bytes = 0;
        self.perms = permission::Table::default();
        self.turn.forget_refused();
        self.attach = AttachState::default();
        self.exit_watch = ExitWatch::default();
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

/// The current adapter's stdin, tagged with its generation: a line is written only into the pipe of the generation it was
///   queued for.
pub(super) struct StdinSlot {
    pub(super) gen: u64,
    pub(super) pipe: Option<ChildStdin>,
}

/// The stdout source the pump reads, tagged with its generation, and the teardown report the pump waits for.
pub(super) struct Source {
    pub(super) gen: u64,
    pub(super) stdout: Option<ChildStdout>,
    pub(super) teardown_done: bool,
}

pub(super) struct Inner {
    pub(super) state: Mutex<State>,
    /// The launch's command — a restart spawns it again.
    pub(super) spec: CommandSpec,
    /// Woken on every state change the writer, the hold thread or a handshake wait may be waiting on.
    pub(super) wake: Condvar,
    pub(super) lane: Mutex<Lane>,
    pub(super) secrets: Secrets,
    pub(super) clock: Arc<dyn Clock>,
    /// The user turned this incarnation off (`begin_retire` / `shutdown`): no link outcome is delivered, no input is taken, no
    ///   further prompt is written, the hold thread stops and the terminal teardown does nothing. Set while holding the state lock, so a step that checks it under that lock is
    ///   ordered with the stop.
    // ADR-0475 decision 14: a stop during the hold wins over everything.
    pub(super) retiring: Arc<AtomicBool>,
    pub(super) core: OnceLock<Arc<OutputCore>>,
    pub(super) sid_sink: Option<SessionIdSink>,
    pub(super) first_turn_sink: Option<FirstTurnSink>,
    pub(super) attach: Arc<dyn McpAttachWatch>,
    pub(super) input_tokens: InputTokens,
    pub(super) evidence: FirstTurnEvidence,
    pub(super) usage_cost: UsageCost,
    /// What every handshake sends — the first and each restart's.
    pub(super) plan: session::Plan,
    pub(super) guest: Option<Arc<dyn LinkGuest>>,
    /// The harness overrides the permission answer, so an "Unavailable" answer is fail-closed (ADR-0475 decision 19).
    pub(super) overrides_permission: bool,
    /// The worker's lanes (`worker.rs`); taken after the state lock when both are held.
    pub(super) lanes: Mutex<Lanes>,
    pub(super) lanes_cv: Condvar,
    /// Taken by the hold thread; delivered at most once.
    pub(super) link_sink: Mutex<Option<LinkSink>>,
    pub(super) source: Mutex<Source>,
    pub(super) source_cv: Condvar,
    pub(super) stdin: Mutex<StdinSlot>,
    /// The current generation's adapter; a restart replaces it.
    pub(super) child: Mutex<ReapingChild>,
    /// The current adapter group; the terminal teardown takes it out, a restart replaces it.
    pub(super) group: Mutex<Option<GroupOwner>>,
    /// The platform gives a weak group handle, so the leftover sweep runs (ADR-0475 decision 15).
    pub(super) sweep_on: bool,
    /// The current group's sweep watch; a restart takes it at step 2 and puts the next group's in at step 5.
    pub(super) sweep: Mutex<Option<Arc<Watch>>>,
    pub(super) roles: Arc<LaunchRoles>,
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

#[cfg(test)]
pub(super) type ConfirmSeam = Box<dyn Fn() -> std::io::Result<bool> + Send + Sync>;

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
    /// Runs on the writer right before a control line goes to the pipe, with no link lock held; an `Err` stands for the write's
    ///   failure.
    pub(super) before_control_write: Mutex<Option<PromptWriteSeam>>,
    /// Runs on the hold thread inside its cancel-hold wait, holding the state lock.
    pub(super) hold_tick_locked: Mutex<Option<Seam>>,
    /// The hold thread's permission expiry does nothing while set (a delayed expiry timer).
    pub(super) expiry_paused: AtomicBool,
    /// Answers a restart's platform confirmation instead of the group.
    pub(super) restart_confirm: Mutex<Option<ConfirmSeam>>,
    /// Runs on the hold thread between a restart's confirmation (step 2) and its spawn (step 4).
    pub(super) before_respawn: Mutex<Option<Seam>>,
    /// Runs on the hold thread right after a restart spawned the next adapter and made it the current child, before it publishes
    ///   the group.
    pub(super) after_respawn: Mutex<Option<Seam>>,
    /// The restarts this link finished, successful or not — counted after `restarting` was cleared.
    pub(super) restarts_done: AtomicUsize,
    /// The restarts this link entered, including one that found the link ending at step 1.
    pub(super) restart_attempts: AtomicUsize,
    /// Runs on the hold thread when it enters a restart, before the restart's first check.
    pub(super) before_restart_check: Mutex<Option<Seam>>,
    /// Runs on the pump after it decided to end and before it reaps the adapter, with no link lock held.
    pub(super) after_pump_ending: Mutex<Option<Seam>>,
    /// Runs on the hold thread before a restart that did not succeed ends the groups it holds or published.
    pub(super) before_end_held: Mutex<Option<Seam>>,
    /// Runs on the hold thread after a restart's handshake passed and before its ready locks are taken.
    pub(super) before_restart_ready: Mutex<Option<Seam>>,
    /// Runs on the hold thread right after a restart's reopen request was answered.
    pub(super) after_reopen: Mutex<Option<Seam>>,
    /// Runs on the hold thread right before the handshake's attach wait.
    pub(super) before_attach_wait: Mutex<Option<Seam>>,
}

/// How an event batch reaches the core.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Route {
    Observed,
    /// The batch door without turn observation — the handshake's history, a cancel hold's events, the synthetic end and updates no
    ///   written prompt owns (ADR-0475 decisions 6 and 14). Sent `Observed` instead, they hold mail back or release it early
    ///   (`OutputCore::emit_batch_without_turn_observation`).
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
        usage_cost,
    } = launch;
    let ChatLaunch {
        spec,
        session_meta,
        additional_dirs,
        additional_dirs_meta,
        config_options,
        system_prompt,
        mcp,
        roles,
    } = chat;
    // ADR-0475 decision 4: the child holds the bearer in the ENGRAM_TOKEN its spawn env carries whether or not the launch
    //   has an MCP entry, and a tool can echo it — every bearer the launch hands over is masked.
    let secrets = Secrets::new(
        mcp.iter().map(|m| m.bearer.clone()).chain(
            spec.env
                .iter()
                .filter(|(key, _)| env_key_eq(key, TOKEN_ENV))
                .map(|(_, value)| value.clone()),
        ),
    );
    let overrides_permission = ports
        .guest
        .as_ref()
        .is_some_and(|guest| guest.overrides_permission());
    let PipedChild {
        child,
        stdin,
        stdout,
        stderr,
        group,
    } = spawn_piped(&spec, "acp adapter")?;
    let pid = child.id();
    let retiring = Arc::new(AtomicBool::new(false));
    let roles = Arc::new(roles);
    let watch = Watch::open(group.downgrade(), pid, &retiring, Arc::clone(&roles));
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
            restarting: false,
            ended_gen: 0,
            drop_replay: None,
            ending: false,
            closed: false,
            phase: Phase::Handshake,
            next_id: 0,
            waiting: HashMap::new(),
            outbox: VecDeque::new(),
            outbox_bytes: 0,
            session: None,
            turn: TurnState::default(),
            attach: AttachState::default(),
            perms: permission::Table::default(),
            teardown: None,
            pump_done: false,
            exit_watch: ExitWatch::default(),
        }),
        spec,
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
        retiring,
        core: OnceLock::new(),
        sid_sink: ports.session_id,
        first_turn_sink: ports.first_turn,
        attach: ports.attach,
        input_tokens,
        evidence: first_turn_evidence,
        usage_cost,
        plan,
        guest: ports.guest,
        overrides_permission,
        lanes: Mutex::new(Lanes::default()),
        lanes_cv: Condvar::new(),
        link_sink: Mutex::new(ports.link),
        source: Mutex::new(Source {
            gen: 1,
            stdout,
            teardown_done: false,
        }),
        source_cv: Condvar::new(),
        stdin: Mutex::new(StdinSlot {
            gen: 1,
            pipe: stdin,
        }),
        child: Mutex::new(child),
        group: Mutex::new(Some(group)),
        sweep_on: watch.is_some(),
        sweep: Mutex::new(watch),
        roles,
        stderr: tail,
        #[cfg(test)]
        seams: TestSeams::default(),
    };
    Ok((
        AcpLink {
            inner: Arc::new(inner),
        },
        Some(pid),
    ))
}

pub(crate) struct AcpLink {
    inner: Arc<Inner>,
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

    /// This very link once more, for a session of the manager beside the handle a test keeps.
    pub(super) fn same_link(&self) -> AcpLink {
        AcpLink {
            inner: self.inner.clone(),
        }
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
                terminal_teardown(&writer, INTERNAL_ERROR.to_owned());
            }
        });

        let guest_worker = self.inner.clone();
        spawn_link_thread(&self.inner, "acp-worker", move || {
            // ADR-0475 decision 17: a panic in a guest call or its settlement ends the link through the terminal teardown.
            if contain(AssertUnwindSafe(|| worker::guest_loop(&guest_worker))).is_err() {
                terminal_teardown(&guest_worker, INTERNAL_ERROR.to_owned());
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
                terminal_teardown(&hold, INTERNAL_ERROR.to_owned());
            }
            #[cfg(test)]
            hold.seams.hold_ended.store(true, Ordering::SeqCst);
            // Whatever ended the timeline, the adapter's exit is watched until the pump ends.
            if contain(AssertUnwindSafe(|| worker::watch_until_pump_ends(&hold))).is_err() {
                terminal_teardown(&hold, INTERNAL_ERROR.to_owned());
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

    fn in_handshake(&self) -> bool {
        sync::lock(&self.inner.state).phase == Phase::Handshake
    }

    /// An ended or stopping link sends nothing more, so what it still holds is no work.
    fn holds_work(&self) -> bool {
        let st = sync::lock(&self.inner.state);
        !turn::stopped(&self.inner, &st) && st.turn.holds_work(st.phase == Phase::Handshake)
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
            stdin.pipe.take();
        }
    }

    fn capabilities(&self) -> TransportCaps {
        transport_caps()
    }
}

/// What every ACP link can do — also the preparing row's transport half before any link exists (manager `preparing.rs`).
pub(crate) fn transport_caps() -> TransportCaps {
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

/// The link's terminal teardown — the recovery of a contained panic and the end of a link whose peer stopped reading or failed
///   its restart: records `reason`, closes the link (no new writes, inputs refused, the pump's source wait and the hold thread
///   end), drops stdin when the writer is not blocked in a write (best effort — a blocked writer cannot be waited on), then on a
///   thread of its own, independent of the writer, waits for the adapter to exit, terminates whatever group is in the slot then
///   (a restart's new one included) and waits for the platform to confirm it gone; the pump finishes with `reason` only after
///   that report and after a running restart left, so the activation gate stays held while an adapter of this session may live.
///   The first call wins, and an earlier stop or close wins over it: while the agent retires (`shutdown` ends the adapter and the
///   pump finishes `Killed`) or once the link closed (the pump's end, a failed start, a write that failed after the adapter
///   exited) it does nothing, so the pump keeps its own outcome. `reason` is already masked.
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
    inner.source_cv.notify_all();
    inner.lanes_cv.notify_all();
    if let Ok(mut stdin) = inner.stdin.try_lock() {
        stdin.pipe.take();
    }
    tracing::warn!(agent = ?inner.core.get().map(|c| c.id()), "acp: link teardown: {reason}");
    let helper = inner.clone();
    let spawned = std::thread::Builder::new()
        .name("acp-teardown".into())
        .spawn(move || {
            // ADR-0475 decision 17: contained, and the report goes out whatever happened, so the pump's wait always ends.
            let _ = contain(AssertUnwindSafe(|| {
                if !end_adapter(&helper) {
                    tracing::warn!(agent = ?helper.core.get().map(|c| c.id()), "acp: adapter tree not confirmed gone");
                }
                wait_restart_left(&helper);
            }));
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

/// Waits while a restart still runs: it ends every adapter tree it holds or published before it leaves. Released on every
///   exit of the restart, an unwinding one included (`session::restart` clears `restarting` through a drop guard), and every
///   restart step is bounded.
// ADR-0475 decision 16
pub(super) fn wait_restart_left(inner: &Inner) {
    let mut st = sync::lock(&inner.state);
    while st.restarting {
        st = sync::wait_timeout(&inner.wake, st, TEARDOWN_POLL).0;
    }
}

/// After a pump panic, which no teardown follows: the group in the slot is terminated and confirmed gone here, so an adapter
///   that ignores stdin's end does not outlive the session.
// ADR-0475 decision 17: the terminate is an exception to ADR-0199's "the path kills nothing".
pub(super) fn end_group_now(inner: &Inner) {
    let group = sync::lock(&inner.group).take();
    if let Some(group) = group {
        let cli = sweep::current_cli(inner);
        let cli = cli.as_deref().and_then(|b| b.pin.member());
        let by = inner.clock.now() + TEARDOWN_CONFIRM_WAIT;
        if !terminate_and_confirm(inner, &group, by, None, cli) {
            tracing::warn!(agent = ?inner.core.get().map(|c| c.id()), "acp: adapter tree not confirmed gone after a pump panic");
        }
    }
}

/// `true` = the platform confirmed the group gone. Waits up to [`TEARDOWN_EXIT_WAIT`] for the adapter to exit, then takes the
///   group out of its slot, terminates it and waits up to [`TEARDOWN_CONFIRM_WAIT`] for the confirmation.
fn end_adapter(inner: &Inner) -> bool {
    let exit_by = Instant::now() + TEARDOWN_EXIT_WAIT;
    while !adapter_reaped(inner) && Instant::now() < exit_by {
        std::thread::sleep(TEARDOWN_POLL);
    }
    // `shutdown` keeps the owner in its slot; whoever else takes it — a restart, the pump after a panic — terminates and confirms
    //   it itself, so an empty slot leaves nothing to end here.
    let Some(group) = sync::lock(&inner.group).take() else {
        return true;
    };
    let cli = sweep::current_cli(inner);
    let by = inner.clock.now() + TEARDOWN_CONFIRM_WAIT;
    terminate_and_confirm(
        inner,
        &group,
        by,
        None,
        cli.as_deref().and_then(|b| b.pin.member()),
    )
}

/// Whether the current adapter process has exited (and is reaped).
pub(super) fn adapter_reaped(inner: &Inner) -> bool {
    matches!(sync::lock(&inner.child).try_wait(), Ok(Some(_)))
}

/// Terminates `group` and polls the platform confirmation (ADR-0475 decision 16) until `by` on the link's clock — an absolute
///   deadline, so the time the terminate takes does not extend it (the tree replacement passes the cancel's cleanup deadline). `cli` = the group's pinned CLI, where the platform has one (the POSIX
///   confirmation reads it). `seam` stands in for the confirmation in tests. A terminate that fails, or a confirmation the OS cannot
///   give, is not confirmed; nor is one that returns at or past `by`.
pub(super) fn terminate_and_confirm(
    inner: &Inner,
    group: &GroupOwner,
    by: Instant,
    #[cfg_attr(not(test), allow(unused_variables))] seam: Option<
        &dyn Fn() -> std::io::Result<bool>,
    >,
    cli: Option<&PinnedMember>,
) -> bool {
    // ADR-0475 decision 17: the terminate is an exception to ADR-0199's "the path kills nothing".
    if let Err(e) = group.terminate(1) {
        tracing::warn!(agent = ?inner.core.get().map(|c| c.id()), "acp: group terminate failed: {}", inner.masked(&e.to_string()));
        return false;
    }
    let _ = sync::lock(&inner.child).kill();
    loop {
        let reaped = adapter_reaped(inner);
        #[cfg(test)]
        let answer = match seam {
            Some(seam) => seam(),
            None => group.confirm_gone(reaped, cli),
        };
        #[cfg(not(test))]
        let answer = group.confirm_gone(reaped, cli);
        match answer {
            // A confirmation that finished past the deadline does not count (the deadline is absolute).
            Ok(true) if inner.clock.now() < by => return true,
            Ok(true) => {
                tracing::warn!(agent = ?inner.core.get().map(|c| c.id()), "acp: group confirmed gone only after the deadline");
                return false;
            }
            Ok(false) => {}
            Err(e) => {
                tracing::warn!(agent = ?inner.core.get().map(|c| c.id()), "acp: group confirmation failed: {}", inner.masked(&e.to_string()));
                return false;
            }
        }
        if inner.clock.now() >= by {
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

/// A restart's step 4: spawns the launch's command again and publishes the new adapter for generation `gen` — its child, group,
///   stdin, stderr drain and stdout source — unless the link closed, is ending or the agent retires meanwhile; then the new tree
///   is terminated and confirmed here and `Ok(false)` comes back. `published` is set in the section that publishes the group,
///   so the restart knows to end it if it fails later. `Err` = the spawn failed (its masked reason).
// ADR-0475 decision 16
pub(super) fn respawn(inner: &Arc<Inner>, gen: u64, published: &mut bool) -> Result<bool, String> {
    let PipedChild {
        child,
        stdin,
        stdout,
        stderr,
        group,
    } = spawn_piped(&inner.spec, "acp adapter").map_err(|e| inner.masked(&e.to_string()))?;
    // The old child is reaped by its drop; the old group was confirmed gone and taken out before this spawn.
    *sync::lock(&inner.child) = child;
    #[cfg(test)]
    if let Some(seam) = sync::lock(&inner.seams.after_respawn).as_ref() {
        seam();
    }
    if let Some(stderr) = stderr {
        drain_stderr(stderr, inner.stderr.clone(), inner.secrets.clone());
    }
    let publish = {
        let st = sync::lock(&inner.state);
        let live = !st.closed && !st.ending && !inner.retiring.load(Ordering::Acquire);
        if live {
            *sync::lock(&inner.group) = Some(group);
            *published = true;
            Ok(())
        } else {
            Err(group)
        }
    };
    match publish {
        Ok(()) => {
            {
                let mut slot = sync::lock(&inner.stdin);
                slot.gen = gen;
                slot.pipe = stdin;
            }
            {
                let mut source = sync::lock(&inner.source);
                source.gen = gen;
                source.stdout = stdout;
            }
            inner.source_cv.notify_all();
            inner.wake.notify_all();
            Ok(true)
        }
        Err(group) => {
            // ADR-0475 decision 16: a closure during the spawn never leaves a new adapter running.
            let by = inner.clock.now() + RESTART_CONFIRM_WAIT;
            if !terminate_and_confirm(inner, &group, by, None, None) {
                tracing::warn!(agent = %inner.core().id(), "acp: adapter tree spawned during a close not confirmed gone");
            }
            Ok(false)
        }
    }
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

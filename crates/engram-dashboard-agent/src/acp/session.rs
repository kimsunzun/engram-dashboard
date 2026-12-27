//! The ACP handshake, run on the hold thread right after `start`: `initialize` → `session/new` | `session/load` |
//!   `session/resume` → config options read back → MCP attach evidence → ready, all inside one budget (ADR-0475 decisions 5–8);
//!   and the link restart, which runs the same handshake against the next adapter (ADR-0475 decision 16).
//!
//! The live `initialize` answer decides every capability question; nothing is cached across launches. Until ready every
//!   event goes through the batch door without turn observation (`turn.rs` routes by the phase), so the publication `Progress`
//!   keeps the agent busy for mail until the ready fold.
//! A restart: `restarting` is marked and the generation raised; the old group is terminated and confirmed gone through the
//!   platform before anything is spawned; `closed`, the pump's `ending` and retiring are checked before the spawn and again
//!   before the new group is published; the handshake reopens the session resume-first (load with its replay dropped),
//!   re-applies the config options and waits for this generation's attach evidence; the hold then closes after the attach
//!   report and the budget are checked once more. A restart that cannot finish ends every group it holds or published, and the
//!   link through the terminal teardown.
// ADR-0475

use std::panic::AssertUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_base::panic::{contain, uncontained};
use engram_dashboard_base::sync;
use engram_dashboard_platform::group::GroupOwner;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use super::link::{
    respawn, terminal_teardown, terminate_and_confirm, AttachState, Inner, McpHttp, Phase, Route,
    Waiting, INTERNAL_ERROR, RESTART_CONFIRM_WAIT,
};
use super::rpc::{self, Id};
use super::schema::{
    method, ContentBlock, HttpHeader, Implementation, InitializeRequest, InitializeResponse,
    McpServer, NewSessionRequest, ReopenSessionRequest, ReopenSessionResponse, SessionUpdate,
    SetConfigOptionRequest, SetConfigOptionResponse, SystemPrompt, ToolCallContent, ToolCallStatus,
    PROTOCOL_VERSION,
};
use super::sweep::{self, Watch};
use super::turn::{self, NotReady, HOLD_POLL};
use crate::launch::{
    escape_controls, Notice, ACP_INSTRUCTIONS_DEFERRED, ACP_NO_SYSTEM_PROMPT,
    ACP_RESUMED_WITHOUT_HISTORY,
};
use crate::session_id::SessionId;
use crate::transport::LinkResolution;
use crate::types::MCP_SERVER_NAME;

/// The whole handshake, the process start and the attach wait included — 30 s, the default other ACP clients give it.
///   `manager::LINK_RESOLUTION_BACKSTOP` and through it every launch wait (`types::LAUNCH_REPLY_BOUND_SECS`) are derived from it;
///   the shell's restated launch bound follows by hand.
// ADR-0475 decision 6
// ADR-0559
pub(crate) const ACP_HANDSHAKE_BUDGET: Duration = Duration::from_secs(30);

/// The header that carries a link generation's attach nonce on the MCP entry — not a secret. The daemon reads it on the MCP
///   `initialize` request (`McpAttachWatch`).
// ADR-0475 decision 7
pub const ATTACH_HEADER: &str = "X-Engram-Attach";

/// The most characters of agent text a failure reason keeps (masked first, then cut).
const MAX_REASON_CHARS: usize = 1024;

/// What every handshake of the link sends, taken from the launch at `open`.
#[derive(Clone)]
pub(super) struct Plan {
    pub(super) cwd: PathBuf,
    pub(super) session_meta: Option<Value>,
    pub(super) additional_dirs: Vec<PathBuf>,
    pub(super) additional_dirs_meta: Option<Value>,
    pub(super) config_options: Vec<(String, String)>,
    pub(super) system_prompt: Option<String>,
    pub(super) mcp: Option<McpHttp>,
    pub(super) resume: Option<SessionId>,
    pub(super) instructions_changed: bool,
}

/// A failed step; `reason` is masked and is the start failure text.
struct Failure {
    step: &'static str,
    reason: String,
}

fn fail<T>(step: &'static str, reason: impl Into<String>) -> Result<T, Failure> {
    Err(Failure {
        step,
        reason: reason.into(),
    })
}

/// Which handshake runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// The incarnation's first: a cold wake reopens load-first, the outcome goes to the manager.
    Start,
    /// A link restart: the open session reopens resume-first; nothing goes to the manager or the session-id sink.
    Restart,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    New,
    Loaded,
    Resumed,
}

impl Opened {
    fn word(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Loaded => "load",
            Self::Resumed => "resume",
        }
    }

    /// The ACP method that opened the session.
    fn method(self) -> &'static str {
        match self {
            Self::New => method::SESSION_NEW,
            Self::Loaded => method::SESSION_LOAD,
            Self::Resumed => method::SESSION_RESUME,
        }
    }
}

/// When each handshake step finished, counted from the handshake's start — fields of the failed start's warn.
#[derive(Default)]
struct Steps {
    initialize: Option<Duration>,
    opened: Option<(&'static str, Duration)>,
    bound: Option<Duration>,
}

/// Runs the handshake and reports the link outcome. `true` = ready.
pub(super) fn run(inner: &Arc<Inner>) -> bool {
    let started = inner.clock.now();
    let deadline = started + ACP_HANDSHAKE_BUDGET;
    let agent = inner.core().id();
    let mut steps = Steps::default();
    match handshake(inner, inner.plan.clone(), deadline, Mode::Start, &mut steps) {
        Ok((opened, notices)) => {
            let ms = inner
                .clock
                .now()
                .saturating_duration_since(started)
                .as_millis() as u64;
            // ADR-0475 decision 15: what is alive when the link reports ready is the exempt set (a).
            sweep::exempt_at_ready(inner);
            #[cfg(test)]
            if let Some(seam) = sync::lock(&inner.seams.before_ready_locks).as_ref() {
                seam();
            }
            // A startup report the pump recorded after the attach wait passed fails the start here, under the same locks the
            //   pump records it under; from `ReadyPending` on it is recorded, and `finish_ready` tears the link down on it.
            match turn::release_handshake_hold(inner, deadline) {
                Ok(()) => {}
                Err(NotReady::Attach(text)) => {
                    fail_start(
                        inner,
                        &steps,
                        "mcp attach",
                        format!("the mail channel did not attach: {text}"),
                    );
                    return false;
                }
                Err(NotReady::OverBudget) => {
                    fail_start(inner, &steps, "ready", over_budget());
                    return false;
                }
            }
            tracing::info!(%agent, protocol_version = PROTOCOL_VERSION, opened = opened.word(), ms, "acp: link ready");
            // Delivered with no link lock held and before the writer may write a prompt.
            inner.deliver_link(LinkResolution::Ready { notices });
            turn::finish_ready(inner)
        }
        Err(Failure { step, reason }) => {
            fail_start(inner, &steps, step, reason);
            false
        }
    }
}

/// The budget's end fails the start even after the last answer — time spent in a sink counts too.
fn within_budget(inner: &Inner, deadline: Instant) -> Result<(), Failure> {
    if inner.clock.now() >= deadline {
        return fail("ready", over_budget());
    }
    Ok(())
}

pub(super) fn over_budget() -> String {
    late("the handshake did not finish")
}

/// The failure text of every start the budget ended: `what` = how far it got, then the limit and what to do.
fn late(what: &str) -> String {
    format!(
        "{what}; the agent did not start within {} s — start it again",
        ACP_HANDSHAKE_BUDGET.as_secs()
    )
}

/// Ends a start that did not reach ready: one warn with where the budget went (`steps`), then the link outcome.
fn fail_start(inner: &Inner, steps: &Steps, step: &'static str, reason: String) {
    let ms = |at: Option<Duration>| at.map(|d| d.as_millis() as u64);
    tracing::warn!(
        agent = %inner.core().id(),
        step,
        initialize_ms = ?ms(steps.initialize),
        open = steps.opened.map_or("-", |(method, _)| method),
        open_ms = ?ms(steps.opened.map(|(_, at)| at)),
        bound_ms = ?ms(steps.bound),
        "acp: handshake failed: {reason}"
    );
    inner.deliver_link(LinkResolution::Failed { reason });
    let mut st = sync::lock(&inner.state);
    st.closed = true;
    inner.wake.notify_all();
}

fn handshake(
    inner: &Inner,
    plan: Plan,
    deadline: Instant,
    mode: Mode,
    steps: &mut Steps,
) -> Result<(Opened, Vec<Notice>), Failure> {
    let started = inner.clock.now();
    let init: InitializeResponse = typed(
        method::INITIALIZE,
        request(
            inner,
            method::INITIALIZE,
            &InitializeRequest::new(client_info()),
            deadline,
        )?,
    )?;
    if init.protocol_version != PROTOCOL_VERSION {
        return fail(
            method::INITIALIZE,
            format!("the agent speaks ACP v{}", init.protocol_version),
        );
    }
    steps.initialize = Some(inner.clock.now().saturating_duration_since(started));
    let caps = init.agent_capabilities;
    let session_caps = &caps.session_capabilities;

    // ADR-0209: an agent on the mail plane must carry its channel.
    let (mcp_servers, attach) = match &plan.mcp {
        Some(mcp) => {
            if !caps.mcp_capabilities.http {
                return fail(
                    "mcp",
                    "the agent cannot attach the mail channel (no MCP over HTTP)",
                );
            }
            let attach = uuid::Uuid::new_v4().to_string();
            let entry = McpServer::Http {
                name: MCP_SERVER_NAME.to_owned(),
                url: mcp.url.clone(),
                headers: vec![
                    HttpHeader {
                        name: "Authorization".to_owned(),
                        value: format!("Bearer {}", mcp.bearer),
                    },
                    HttpHeader {
                        name: ATTACH_HEADER.to_owned(),
                        value: attach.clone(),
                    },
                ],
            };
            (vec![entry], Some(attach))
        }
        None => (Vec::new(), None),
    };
    sync::lock(&inner.state).attach.watching = attach.is_some();

    let mut notices = Vec::new();
    let has_instructions = plan.system_prompt.is_some();
    let system_prompt = match plan.system_prompt {
        Some(text) if session_caps.advertises_system_prompt() => Some(SystemPrompt::append(text)),
        Some(_) => {
            notices.push(notice(ACP_NO_SYSTEM_PROMPT));
            None
        }
        None => None,
    };
    let prompt_sent = system_prompt.is_some();

    let (additional_directories, meta) = if session_caps.advertises_additional_directories() {
        (plan.additional_dirs, plan.session_meta)
    } else {
        match plan.additional_dirs_meta {
            Some(extra) => (Vec::new(), Some(merge_meta(plan.session_meta, extra))),
            None if plan.additional_dirs.is_empty() => (Vec::new(), plan.session_meta),
            None => {
                return fail(
                    "session",
                    format!(
                        "the agent takes no additional directories ({} given)",
                        plan.additional_dirs.len()
                    ),
                )
            }
        }
    };

    // ADR-0475 decision 8: a cold wake prefers load (it carries the history) and falls back to resume; a restart prefers
    //   resume and falls back to load with the replay dropped.
    let can_reopen = caps.load_session || session_caps.advertises_resume();
    let reopen = match mode {
        Mode::Start => plan.resume,
        Mode::Restart => sync::lock(&inner.state).session.clone(),
    };
    let (session_id, opened) = match reopen {
        None => {
            let params = NewSessionRequest {
                cwd: plan.cwd,
                mcp_servers,
                system_prompt,
                additional_directories,
                meta,
            };
            let response: super::schema::NewSessionResponse = typed(
                method::SESSION_NEW,
                request(inner, method::SESSION_NEW, &params, deadline)?,
            )?;
            let id = SessionId::parse(response.session_id)
                .or_else(|e| fail(method::SESSION_NEW, e.to_string()))?;
            sync::lock(&inner.state).session = Some(id.clone());
            (id, Opened::New)
        }
        Some(stored) => {
            // ADR-0082: no fresh fallback — the stored session stays for the next wake.
            let resume = session_caps.advertises_resume();
            let load = caps.load_session && (mode == Mode::Start || !resume);
            let (method_name, opened) = if load {
                (method::SESSION_LOAD, Opened::Loaded)
            } else if resume {
                (method::SESSION_RESUME, Opened::Resumed)
            } else {
                return fail("session", "the agent can neither load nor resume a session");
            };
            sync::lock(&inner.state).session = Some(stored.clone());
            // ADR-0475 decision 8: a restart's load replays history the slot already shows; dropped until its answer.
            let drop_replay = mode == Mode::Restart && opened == Opened::Loaded;
            let params = ReopenSessionRequest {
                session_id: stored.as_str().to_owned(),
                cwd: plan.cwd,
                mcp_servers,
                system_prompt,
                additional_directories,
                meta,
            };
            if opened == Opened::Loaded && mode == Mode::Start {
                sync::lock(&inner.lane).mapper.begin_replay();
            }
            let answer = request_marked(inner, method_name, &params, deadline, drop_replay)?;
            let _: Option<ReopenSessionResponse> = typed(method_name, answer)?;
            if opened == Opened::Loaded && mode == Mode::Start {
                let mut lane = sync::lock(&inner.lane);
                let events = lane.mapper.finish_replay();
                inner.emit(events, Route::Unobserved);
            }
            #[cfg(test)]
            if mode == Mode::Restart {
                if let Some(seam) = sync::lock(&inner.seams.after_reopen).as_ref() {
                    seam();
                }
            }
            (stored, opened)
        }
    };
    steps.opened = Some((
        opened.method(),
        inner.clock.now().saturating_duration_since(started),
    ));
    if mode == Mode::Start {
        if opened == Opened::Resumed {
            notices.push(notice(ACP_RESUMED_WITHOUT_HISTORY));
        }
        let reopened_with_change = opened != Opened::New && plan.instructions_changed;
        if reopened_with_change && prompt_sent {
            notices.push(notice(ACP_INSTRUCTIONS_DEFERRED));
        }

        // ADR-0475 decision 13: an id the agent cannot reopen never reaches the latch, so the next wake is fresh by design.
        {
            let mut st = sync::lock(&inner.state);
            st.turn.first_turn.instructions_reached =
                !has_instructions || (prompt_sent && !reopened_with_change);
            st.turn.first_turn.offered = can_reopen;
        }
        if can_reopen {
            if let Some(sink) = &inner.sid_sink {
                uncontained(|| sink(session_id.as_str()));
            }
        } else {
            tracing::info!(agent = %inner.core().id(), "acp: session not kept: the agent cannot resume");
        }
    }
    within_budget(inner, deadline)?;

    for (id, value) in &plan.config_options {
        let params = SetConfigOptionRequest {
            session_id: session_id.as_str().to_owned(),
            config_id: id.clone(),
            value: value.clone(),
        };
        let shown = escape_controls(id);
        let response: SetConfigOptionResponse = typed(
            method::SESSION_SET_CONFIG_OPTION,
            request(inner, method::SESSION_SET_CONFIG_OPTION, &params, deadline).map_err(|f| {
                Failure {
                    step: f.step,
                    reason: format!("config option {shown}: {}", f.reason),
                }
            })?,
        )?;
        let current = response
            .config_options
            .iter()
            .find(|o| o.id == *id)
            .and_then(|o| o.current_value.as_ref());
        match current {
            Some(Value::String(now)) if now == value => {}
            None => {
                return fail(
                    method::SESSION_SET_CONFIG_OPTION,
                    format!("config option {shown} was not applied: the agent reports no value"),
                )
            }
            Some(_) => {
                return fail(
                    method::SESSION_SET_CONFIG_OPTION,
                    format!(
                        "config option {shown} was not applied: the agent reports another value"
                    ),
                )
            }
        }
    }

    if let Some(attach) = &attach {
        #[cfg(test)]
        if let Some(seam) = sync::lock(&inner.seams.before_attach_wait).as_ref() {
            seam();
        }
        wait_attach(inner, attach, deadline, opened.method())?;
        steps.bound = Some(inner.clock.now().saturating_duration_since(started));
    }
    Ok((opened, notices))
}

fn client_info() -> Implementation {
    Implementation {
        name: "engram-dashboard".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

fn notice(code: &str) -> Notice {
    Notice {
        code: code.to_owned(),
        args: Value::Object(Default::default()),
        line: None,
    }
}

/// `extra` merged into `base` key by key, objects recursively — a vendor key such as `claudeCode` keeps the session's own
///   fields next to the directories; a non-object value of `extra` wins.
fn merge_meta(base: Option<Value>, extra: Value) -> Value {
    fn merge(slot: &mut Value, extra: Value) {
        match (slot, extra) {
            (Value::Object(base), Value::Object(extra)) => {
                for (key, value) in extra {
                    match base.get_mut(&key) {
                        Some(inner) => merge(inner, value),
                        None => {
                            base.insert(key, value);
                        }
                    }
                }
            }
            (slot, extra) => *slot = extra,
        }
    }
    let mut merged = base.unwrap_or(Value::Null);
    merge(&mut merged, extra);
    merged
}

fn typed<T: DeserializeOwned>(step: &'static str, value: Value) -> Result<T, Failure> {
    serde_json::from_value(value).or_else(|_| fail(step, format!("{step}: unreadable answer")))
}

/// Sends one handshake request through the writer and waits for its answer, the link's close, an attach failure report or
///   the budget's end.
fn request<P: Serialize>(
    inner: &Inner,
    method_name: &'static str,
    params: &P,
    deadline: Instant,
) -> Result<Value, Failure> {
    request_marked(inner, method_name, params, deadline, false)
}

/// [`request`]; `drop_replay` = this generation's updates are dropped until the pump fills this request's answer.
fn request_marked<P: Serialize>(
    inner: &Inner,
    method_name: &'static str,
    params: &P,
    deadline: Instant,
    drop_replay: bool,
) -> Result<Value, Failure> {
    let mut st = sync::lock(&inner.state);
    if st.closed {
        return fail(
            method_name,
            format!("{method_name}: the agent's output ended"),
        );
    }
    let id = st.next_id;
    st.next_id += 1;
    let line = rpc::request_line(&Id::Number(id), method_name, params).or_else(|e| {
        fail(
            method_name,
            format!("{method_name}: serialization failed: {e}"),
        )
    })?;
    st.waiting.insert(id, Waiting::Answer(None));
    if drop_replay {
        st.drop_replay = Some(id);
    }
    st.queue_line(line);
    inner.wake.notify_all();
    loop {
        // The deadline first: an answer that arrived after it does not start the link late.
        if inner.clock.now() >= deadline {
            st.waiting.remove(&id);
            return fail(method_name, late(&format!("{method_name}: no answer")));
        }
        if let Some(Waiting::Answer(Some(_))) = st.waiting.get(&id) {
            let Some(Waiting::Answer(Some(answer))) = st.waiting.remove(&id) else {
                unreachable!("the answer was just seen under the same lock");
            };
            return answer.or_else(|e| {
                let text = clip(&inner.masked(&e.message));
                fail(
                    method_name,
                    format!("{method_name} failed: agent error {}: {text}", e.code),
                )
            });
        }
        if let Some(text) = &st.attach.failed {
            let reason = format!("the mail channel did not attach: {text}");
            st.waiting.remove(&id);
            return fail("mcp attach", reason);
        }
        if st.closed || st.ended_gen >= st.gen {
            return fail(
                method_name,
                format!("{method_name}: the agent's output ended"),
            );
        }
        turn::tick(inner, &mut st);
        st = sync::wait_timeout(&inner.wake, st, HOLD_POLL).0;
    }
}

/// MCP attach evidence (b): the control plane bound a new MCP session carrying `attach`; a failure report (a) ends the wait.
///   The port is asked with no link lock held. `opened_by` = the method whose answer came before this wait, named in the
///   refusal when no binding was seen by the deadline.
fn wait_attach(
    inner: &Inner,
    attach: &str,
    deadline: Instant,
    opened_by: &str,
) -> Result<(), Failure> {
    let core = inner.core();
    let (agent, epoch) = (core.id(), core.epoch());
    let too_late =
        || late("the mail channel did not attach: the time ran out before the attach wait began");
    let never_bound = || {
        late(&format!(
            "the mail channel did not attach: {opened_by} answered, but no binding of our MCP server was seen"
        ))
    };
    // A recorded failure report or the output's end wins over the deadline, even on the first pass.
    let mut asked = false;
    loop {
        {
            let st = sync::lock(&inner.state);
            if let Some(text) = &st.attach.failed {
                return fail(
                    "mcp attach",
                    format!("the mail channel did not attach: {text}"),
                );
            }
            if st.closed || st.ended_gen >= st.gen {
                return fail("mcp attach", "mcp attach: the agent's output ended");
            }
        }
        // The deadline before and after asking: a binding observed after it does not start the link late.
        if inner.clock.now() >= deadline {
            return fail("mcp attach", if asked { never_bound() } else { too_late() });
        }
        asked = true;
        if inner.attach.bound(agent, epoch, attach) {
            if inner.clock.now() >= deadline {
                return fail("mcp attach", never_bound());
            }
            return Ok(());
        }
        let mut st = sync::lock(&inner.state);
        turn::tick(inner, &mut st);
        let _ = sync::wait_timeout(&inner.wake, st, HOLD_POLL);
    }
}

/// What a running restart holds, so that a restart that does not succeed ends it before it leaves.
#[derive(Default)]
struct Held {
    /// The old group between its removal from the slot and its confirmation (step 2).
    old: Option<GroupOwner>,
    /// The old group's sweep watch — its pinned CLI goes to the confirmation.
    old_watch: Option<Arc<Watch>>,
    /// The new group was published into the slot (step 4).
    published: bool,
}

/// Clears `restarting` and a replay mark on every exit of a restart, an unwinding one included — the pump and the teardown
///   helper wait for it.
struct Restarting<'a>(&'a Inner);

impl Drop for Restarting<'_> {
    fn drop(&mut self) {
        let mut st = sync::lock(&self.0.state);
        st.restarting = false;
        st.drop_replay = None;
        self.0.wake.notify_all();
    }
}

/// The link restart on the hold thread — 35 s after a cancel without a response, or the tree replacement of the sweep (called
///   with the cancel's cleanup deadline). Step 2 confirms the old group gone by `confirm_by` on the link's clock, an absolute
///   deadline the terminate does not extend. Same transport, session, epoch
///   and sinks; the next generation gets a new adapter. It starts only while the link is open, not ending and not retiring. A
///   stop, a close or the pump's end at any step abandons it; any other failure, a panic in its steps included, ends the link
///   through the terminal teardown with the reason. A restart that does not succeed terminates and confirms every adapter group
///   it holds or published before it clears `restarting`, and the pump does not finish before that (`link::wait_restart_left`).
// ADR-0475 decision 16
pub(super) fn restart(inner: &Arc<Inner>, confirm_by: Instant) {
    let agent = inner.core().id();
    #[cfg(test)]
    {
        inner.seams.restart_attempts.fetch_add(1, Ordering::SeqCst);
        if let Some(seam) = sync::lock(&inner.seams.before_restart_check).as_ref() {
            seam();
        }
    }
    let gen = {
        let mut st = sync::lock(&inner.state);
        if st.closed || st.ending || inner.retiring.load(Ordering::Acquire) {
            return;
        }
        st.restarting = true;
        st.phase = Phase::Handshake;
        st.retire_generation();
        inner.wake.notify_all();
        st.gen
    };
    let restarting = Restarting(inner);
    tracing::warn!(%agent, gen, "acp: link restart");
    let mut held = Held::default();
    let outcome = contain(AssertUnwindSafe(|| {
        restart_steps(inner, gen, confirm_by, &mut held)
    }));
    match outcome {
        Ok(Ok(true)) => tracing::warn!(%agent, gen, "acp: link restart done"),
        Ok(Ok(false)) => {
            tracing::info!(%agent, gen, "acp: link restart abandoned; the link closed, is ending or the agent is stopping");
            end_held(inner, &mut held);
        }
        Ok(Err(reason)) => {
            tracing::warn!(%agent, gen, "acp: link restart failed: {reason}");
            terminal_teardown(inner, format!("the link restart failed: {reason}"));
            end_held(inner, &mut held);
        }
        // ADR-0475 decision 17: a panic between the steps ends the link like any contained panic in a link thread.
        Err(_) => {
            terminal_teardown(inner, INTERNAL_ERROR.to_owned());
            end_held(inner, &mut held);
        }
    }
    drop(restarting);
    #[cfg(test)]
    inner.seams.restarts_done.fetch_add(1, Ordering::SeqCst);
}

/// Terminates and confirms the groups a restart that did not succeed holds or published. One the platform does not confirm
///   goes back to the empty slot, where the terminal teardown or the owner's drop still ends it.
fn end_held(inner: &Inner, held: &mut Held) {
    #[cfg(test)]
    if let Some(seam) = sync::lock(&inner.seams.before_end_held).as_ref() {
        seam();
    }
    let old_cli = sweep::cli_of(held.old_watch.take().as_ref());
    let mut groups: Vec<(GroupOwner, Option<Arc<super::births::Birth>>)> =
        held.old.take().map(|g| (g, old_cli)).into_iter().collect();
    if std::mem::take(&mut held.published) {
        let new_cli = sweep::current_cli(inner);
        groups.extend(sync::lock(&inner.group).take().map(|g| (g, new_cli)));
    }
    for (group, cli) in groups {
        let cli = cli.as_deref().and_then(|b| b.pin.member());
        let by = inner.clock.now() + RESTART_CONFIRM_WAIT;
        if !terminate_and_confirm(inner, &group, by, None, cli) {
            tracing::warn!(agent = %inner.core().id(), "acp: adapter tree of an unfinished restart not confirmed gone");
            sync::lock(&inner.group).get_or_insert(group);
        }
    }
}

/// Steps 2–7 of a restart; `Ok(false)` = abandoned for a stop, a close or the pump's end, `Err` = the masked reason it failed.
fn restart_steps(
    inner: &Arc<Inner>,
    gen: u64,
    confirm_by: Instant,
    held: &mut Held,
) -> Result<bool, String> {
    // Step 2: no second adapter on this session before the platform confirms the old tree gone.
    held.old = sync::lock(&inner.group).take();
    held.old_watch = sync::lock(&inner.sweep).take();
    let Some(old) = held.old.as_ref() else {
        // A terminal teardown took the group and ends it.
        return Ok(false);
    };
    let old_cli = sweep::cli_of(held.old_watch.as_ref());
    #[cfg(test)]
    let seam = sync::lock(&inner.seams.restart_confirm);
    #[cfg(test)]
    let seam = seam
        .as_deref()
        .map(|f| f as &dyn Fn() -> std::io::Result<bool>);
    #[cfg(not(test))]
    let seam = None;
    if !terminate_and_confirm(
        inner,
        old,
        confirm_by,
        seam,
        old_cli.as_deref().and_then(|b| b.pin.member()),
    ) {
        return Err("the old adapter tree was not confirmed gone".to_owned());
    }
    held.old = None;
    held.old_watch = None;
    #[cfg(test)]
    if let Some(seam) = sync::lock(&inner.seams.before_respawn).as_ref() {
        seam();
    }
    // Step 3.
    {
        let st = sync::lock(&inner.state);
        if st.closed || st.ending || inner.retiring.load(Ordering::Acquire) {
            return Ok(false);
        }
    }
    // Step 4, with the second check inside.
    if !respawn(inner, gen, &mut held.published)? {
        return Ok(false);
    }
    // Step 5: the births watch of the new group; its exempt set is what is alive once the handshake passed (its ready).
    let root_pid = sync::lock(&inner.child).id();
    sweep::open_current(inner, root_pid);
    // Step 6.
    let deadline = inner.clock.now() + ACP_HANDSHAKE_BUDGET;
    handshake(
        inner,
        inner.plan.clone(),
        deadline,
        Mode::Restart,
        &mut Steps::default(),
    )
    .map_err(|f| f.reason)?;
    sweep::exempt_at_ready(inner);
    #[cfg(test)]
    if let Some(seam) = sync::lock(&inner.seams.before_restart_ready).as_ref() {
        seam();
    }
    // Step 7.
    turn::finish_restart(inner, deadline)
}

/// The most startup tool calls of our server tracked at once — an adapter makes one per attach, and a call leaves the set
///   when it ends.
const MAX_STARTUP_IDS: usize = 8;

/// MCP attach evidence (a): the masked text of a failed `mcp__<server>__startup` tool call — the report an adapter gives for
///   our server when it failed, was cancelled or was replaced by the CLI's own entry. Every running call titled so is tracked
///   by id until it completes or fails, so a later update without the title still counts; more running calls than
///   [`MAX_STARTUP_IDS`] cannot be told apart and count as a failure too. Watched only when the handshake sent our entry.
pub(super) fn attach_report(
    inner: &Inner,
    attach: &mut AttachState,
    update: &SessionUpdate,
) -> Option<String> {
    if !attach.watching {
        return None;
    }
    let title = format!("mcp__{MCP_SERVER_NAME}__startup");
    let (id, titled, status, content) = match update {
        SessionUpdate::ToolCall(call) => (
            &call.tool_call_id,
            call.title == title,
            call.status,
            call.content.as_slice(),
        ),
        SessionUpdate::ToolCallUpdate(change) => (
            &change.tool_call_id,
            change.title.as_deref() == Some(title.as_str()),
            change.status,
            change.content.as_deref().unwrap_or_default(),
        ),
        _ => return None,
    };
    if !titled && !attach.startup_ids.contains(id) {
        return None;
    }
    match status {
        Some(ToolCallStatus::Failed) => {
            attach.startup_ids.remove(id);
            Some(report_text(inner, content))
        }
        Some(ToolCallStatus::Completed) => {
            attach.startup_ids.remove(id);
            None
        }
        _ if attach.startup_ids.contains(id) => None,
        _ if attach.startup_ids.len() < MAX_STARTUP_IDS => {
            attach.startup_ids.insert(id.clone());
            None
        }
        _ => Some(format!(
            "more than {MAX_STARTUP_IDS} startup calls of our server at once"
        )),
    }
}

fn report_text(inner: &Inner, content: &[ToolCallContent]) -> String {
    let text: Vec<&str> = content
        .iter()
        .filter_map(|c| match c {
            ToolCallContent::Content {
                content: ContentBlock::Text { text },
            } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    if text.is_empty() {
        return "no reason given".to_owned();
    }
    clip(&inner.masked(&text.join(" ")))
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(MAX_REASON_CHARS) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text.to_owned(),
    }
}

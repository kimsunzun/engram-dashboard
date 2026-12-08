//! The ACP handshake, run on the hold thread right after `start`: `initialize` → `session/new` | `session/load` |
//!   `session/resume` → config options read back → MCP attach evidence → ready, all inside one budget (ADR-0475 decisions 5–8).
//!
//! The live `initialize` answer decides every capability question; nothing is cached across launches. Until ready every
//!   event goes through the batch door without turn observation (`turn.rs` routes by the phase), so the publication `Progress`
//!   keeps the agent busy for mail until the ready fold.
// ADR-0475

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_base::panic::uncontained;
use engram_dashboard_base::sync;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use super::link::{AttachState, Inner, McpHttp, Route, Waiting};
use super::rpc::{self, Id};
use super::schema::{
    method, ContentBlock, HttpHeader, Implementation, InitializeRequest, InitializeResponse,
    McpServer, NewSessionRequest, ReopenSessionRequest, ReopenSessionResponse, SessionUpdate,
    SetConfigOptionRequest, SetConfigOptionResponse, SystemPrompt, ToolCallContent, ToolCallStatus,
    PROTOCOL_VERSION,
};
use super::turn::{self, NotReady, HOLD_POLL};
use super::worker;
use crate::launch::{
    escape_controls, Notice, ACP_INSTRUCTIONS_DEFERRED, ACP_NO_SYSTEM_PROMPT,
    ACP_RESUMED_WITHOUT_HISTORY,
};
use crate::session_id::SessionId;
use crate::transport::LinkResolution;
use crate::types::MCP_SERVER_NAME;

/// The whole handshake, the attach wait included — below `LINK_RESOLUTION_BACKSTOP` (15 s), as the codex link keeps its 10 s.
// ADR-0475 decision 6
pub(crate) const ACP_HANDSHAKE_BUDGET: Duration = Duration::from_secs(12);

/// The header that carries a link generation's attach nonce on the MCP entry — not a secret.
// ADR-0475 decision 7
const ATTACH_HEADER: &str = "X-Engram-Attach";

/// The most characters of agent text a failure reason keeps (masked first, then cut).
const MAX_REASON_CHARS: usize = 1024;

/// What the handshake sends, taken from the launch at `open`.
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
}

/// Runs the handshake and reports the link outcome. `true` = ready.
pub(super) fn run(inner: &Arc<Inner>) -> bool {
    let Some(plan) = sync::lock(&inner.plan).take() else {
        return false;
    };
    let started = inner.clock.now();
    let deadline = started + ACP_HANDSHAKE_BUDGET;
    let agent = inner.core().id();
    match handshake(inner, plan, deadline) {
        Ok((opened, notices)) => {
            let ms = inner
                .clock
                .now()
                .saturating_duration_since(started)
                .as_millis() as u64;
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
                        "mcp attach",
                        format!("the mail channel did not attach: {text}"),
                    );
                    return false;
                }
                Err(NotReady::OverBudget) => {
                    fail_start(inner, "ready", over_budget());
                    return false;
                }
            }
            tracing::info!(%agent, protocol_version = PROTOCOL_VERSION, opened = opened.word(), ms, "acp: link ready");
            // Delivered with no link lock held and before the writer may write a prompt.
            inner.deliver_link(LinkResolution::Ready { notices });
            turn::finish_ready(inner)
        }
        Err(Failure { step, reason }) => {
            fail_start(inner, step, reason);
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

fn over_budget() -> String {
    format!(
        "the handshake did not finish within {} s",
        ACP_HANDSHAKE_BUDGET.as_secs()
    )
}

fn fail_start(inner: &Inner, step: &'static str, reason: String) {
    tracing::warn!(agent = %inner.core().id(), step, "acp: handshake failed: {reason}");
    inner.deliver_link(LinkResolution::Failed { reason });
    let mut st = sync::lock(&inner.state);
    st.closed = true;
    inner.wake.notify_all();
}

fn handshake(
    inner: &Inner,
    plan: Plan,
    deadline: Instant,
) -> Result<(Opened, Vec<Notice>), Failure> {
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

    // ADR-0475 decision 8: a cold wake prefers load (it carries the history) and falls back to resume.
    let can_reopen = caps.load_session || session_caps.advertises_resume();
    let (session_id, opened) = match plan.resume {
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
            let (method_name, opened) = if caps.load_session {
                (method::SESSION_LOAD, Opened::Loaded)
            } else if session_caps.advertises_resume() {
                (method::SESSION_RESUME, Opened::Resumed)
            } else {
                return fail("session", "the agent can neither load nor resume a session");
            };
            sync::lock(&inner.state).session = Some(stored.clone());
            let params = ReopenSessionRequest {
                session_id: stored.as_str().to_owned(),
                cwd: plan.cwd,
                mcp_servers,
                system_prompt,
                additional_directories,
                meta,
            };
            let _: Option<ReopenSessionResponse> =
                typed(method_name, request(inner, method_name, &params, deadline)?)?;
            if opened == Opened::Loaded {
                let mut lane = sync::lock(&inner.lane);
                let events = lane.mapper.finish_replay();
                inner.emit(events, Route::Unobserved);
            }
            (stored, opened)
        }
    };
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
        wait_attach(inner, attach, deadline)?;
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
    st.queue_line(line);
    inner.wake.notify_all();
    loop {
        // The deadline first: an answer that arrived after it does not start the link late.
        if inner.clock.now() >= deadline {
            st.waiting.remove(&id);
            return fail(
                method_name,
                format!(
                    "{method_name}: no answer within {} s",
                    ACP_HANDSHAKE_BUDGET.as_secs()
                ),
            );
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
        if st.closed {
            return fail(
                method_name,
                format!("{method_name}: the agent's output ended"),
            );
        }
        worker::watch_adapter_exit(inner, &mut st);
        st = sync::wait_timeout(&inner.wake, st, HOLD_POLL).0;
    }
}

/// MCP attach evidence (b): the control plane bound a new MCP session carrying `attach`; a failure report (a) ends the wait.
///   The port is asked with no link lock held.
fn wait_attach(inner: &Inner, attach: &str, deadline: Instant) -> Result<(), Failure> {
    let core = inner.core();
    let (agent, epoch) = (core.id(), core.epoch());
    loop {
        {
            let st = sync::lock(&inner.state);
            if let Some(text) = &st.attach.failed {
                return fail(
                    "mcp attach",
                    format!("the mail channel did not attach: {text}"),
                );
            }
            if st.closed {
                return fail("mcp attach", "mcp attach: the agent's output ended");
            }
        }
        // The deadline before and after asking: a binding observed after it does not start the link late.
        if inner.clock.now() >= deadline {
            return fail("mcp attach", "the mail channel did not attach");
        }
        if inner.attach.bound(agent, epoch, attach) {
            if inner.clock.now() >= deadline {
                return fail("mcp attach", "the mail channel did not attach");
            }
            return Ok(());
        }
        let mut st = sync::lock(&inner.state);
        worker::watch_adapter_exit(inner, &mut st);
        let _ = sync::wait_timeout(&inner.wake, st, HOLD_POLL);
    }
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

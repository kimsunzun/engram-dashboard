//! The link's stdout pump and stdin writer.
//!
//! The pump reads the current generation's stdout source and sorts each line: an agent request is answered through the
//!   writer's queue (it never writes or waits itself — a pump that waits stops reading, the peer's stdout fills and EOF never
//!   comes), a `session/update` is mapped and emitted, a response fills the waiting table. Every line carries the generation
//!   of the source it came from, and one from an older generation is dropped.
//! The writer is the only stdin writer: control lines first, in arrival order, then the next prompt the turn state releases.
//!   It never holds the lane across a write. A failed write ends the link through the terminal teardown while the link is
//!   live; after a stop, the pump's close or the adapter's exit it only closes the link, so the pump's own outcome stands.
// ADR-0475

use std::collections::HashMap;
use std::io::{Read, Write};
use std::panic::AssertUnwindSafe;
use std::process::ExitStatus;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_base::panic::{contain, Caught};
use engram_dashboard_base::sync;
use serde_json::Value;

use super::link::{terminal_teardown, wait_teardown, Inner, State, Waiting};
use super::rpc::{self, Id, Inbound, LineError, LineSplitter, Piece, RpcError};
use super::schema::{
    method, RequestPermissionRequest, RequestPermissionResponse, SessionNotification,
};
use super::turn::{self, After};
use super::MethodName;
use crate::types::TerminalReason;

const READ_BUF_BYTES: usize = 4096;

/// How long the adapter's exit is retried for after one of its pipes ended — the exit is often not visible at that moment.
const CHILD_REAP_GRACE: Duration = Duration::from_secs(2);

/// The JSON-RPC code of a request whose params do not read.
const INVALID_PARAMS: i64 = -32602;

// ── Pump ────────────────────────────────────────────────────────────────────────────

/// The pump body: reads until the source ends, then waits for a terminal teardown's report when one is in progress. Returns
///   the reason the core finishes with.
// ADR-0005: the pump alone calls `finish`, after this returns.
pub(super) fn pump(inner: &Arc<Inner>) -> TerminalReason {
    let normal = contain(AssertUnwindSafe(|| read_source(inner)));
    match (normal, wait_teardown(inner)) {
        (Err(caught), _) => panicked(caught),
        (Ok(_), Some(reason)) => TerminalReason::Error(reason),
        (Ok(reason), None) => reason,
    }
}

fn panicked(caught: Caught) -> TerminalReason {
    TerminalReason::Error(format!("pump panicked: {caught}"))
}

/// Closes the link however the pump ends — normal EOF or a panic in a line handler: a handshake wait would otherwise wait for
///   an answer that cannot come.
struct PumpExit<'a>(&'a Inner);

impl Drop for PumpExit<'_> {
    fn drop(&mut self) {
        let inner = self.0;
        let mut st = sync::lock(&inner.state);
        st.closed = true;
        st.pump_done = true;
        st.waiting.clear();
        inner.wake.notify_all();
    }
}

fn read_source(inner: &Arc<Inner>) -> TerminalReason {
    let _exit = PumpExit(inner.as_ref());
    // U2c: a link restart swaps in the next generation's source here instead of ending at the first EOF.
    let (gen, stdout) = {
        let mut source = sync::lock(&inner.source);
        (source.gen, source.stdout.take())
    };
    if let Some(mut stdout) = stdout {
        let mut buf = [0u8; READ_BUF_BYTES];
        let mut splitter = LineSplitter::new();
        loop {
            let n = match stdout.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            let mut lines: Vec<Vec<u8>> = Vec::new();
            splitter.feed(&buf[..n], |piece| match piece {
                Piece::Line(line) => lines.push(line.to_vec()),
                Piece::Overflow { bytes } => {
                    tracing::warn!(agent = %inner.core().id(), bytes, "acp: over-cap line dropped")
                }
            });
            for line in lines {
                on_line(inner, gen, &line);
            }
        }
    }
    let code = reap_status(inner).and_then(|status| status.code());
    if inner.retiring.load(Ordering::Acquire) {
        TerminalReason::Killed
    } else {
        TerminalReason::Exited { code }
    }
}

/// The adapter's exit status, retried for [`CHILD_REAP_GRACE`] — a pipe's end and the exit are not one moment.
fn reap_status(inner: &Inner) -> Option<ExitStatus> {
    let deadline = Instant::now() + CHILD_REAP_GRACE;
    loop {
        if let Ok(Some(status)) = sync::lock(&inner.child).try_wait() {
            return Some(status);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Watches the adapter's exit apart from its stdout, on the hold thread's waits, under the state lock: once the adapter has
///   exited and the pump has not ended within [`CHILD_REAP_GRACE`], the group is terminated — a descendant holding the
///   adapter's stdout open (on Windows it inherits the handle) would otherwise keep the pump from EOF. No teardown reason: the
///   pump finishes with its own outcome.
pub(super) fn watch_adapter_exit(inner: &Inner, st: &mut State) {
    if st.pump_done || st.exit_watch.group_ended {
        return;
    }
    let exited_at = match st.exit_watch.exited_at {
        Some(at) => at,
        None => {
            if !matches!(sync::lock(&inner.child).try_wait(), Ok(Some(_))) {
                return;
            }
            *st.exit_watch.exited_at.insert(Instant::now())
        }
    };
    if exited_at.elapsed() < CHILD_REAP_GRACE {
        return;
    }
    // ADR-0475 decision 17: the terminate is an exception to ADR-0199's "the path kills nothing".
    let terminated = match sync::lock(&inner.group).as_ref() {
        Some(group) => group.terminate(1),
        // A teardown took the group and ends it itself.
        None => Ok(()),
    };
    match terminated {
        Ok(()) => {
            st.exit_watch.group_ended = true;
            tracing::info!(agent = %inner.core().id(), "acp: adapter exited with its stdout still open; group terminated");
        }
        Err(e) if !st.exit_watch.warned => {
            st.exit_watch.warned = true;
            tracing::warn!(agent = %inner.core().id(), "acp: group terminate after the adapter's exit failed; retrying: {}", inner.masked(&e.to_string()));
        }
        Err(_) => {}
    }
}

/// The hold thread after its timeline: the exit watch until the pump ends.
pub(super) fn watch_until_pump_ends(inner: &Inner) {
    let mut st = sync::lock(&inner.state);
    while !st.pump_done {
        watch_adapter_exit(inner, &mut st);
        st = sync::wait_timeout(&inner.wake, st, turn::HOLD_POLL).0;
    }
}

fn on_line(inner: &Arc<Inner>, gen: u64, line: &[u8]) {
    #[cfg(test)]
    if let Some(seam) = sync::lock(&inner.seams.before_line).as_ref() {
        seam(line);
    }
    match rpc::parse_line(line) {
        None => {}
        Some(Ok(Inbound::Request { id, .. }))
        | Some(Err(LineError::MalformedRequest { id, .. }))
            if !usable_request_id(&id) =>
        {
            tracing::debug!(agent = %inner.core().id(), id = ?id, "acp: request with an over-long id; link ends");
            terminal_teardown(inner, UNUSABLE_REQUEST_ID.to_owned());
        }
        Some(Ok(Inbound::Request { id, method, params })) => {
            on_request(inner, gen, id, &method, params)
        }
        Some(Ok(Inbound::Notification { method, params })) => {
            if method == method::SESSION_UPDATE {
                on_update(inner, gen, params, line.len());
            } else {
                tracing::debug!(agent = %inner.core().id(), method = ?MethodName(&method), "acp: notification dropped");
            }
        }
        Some(Ok(Inbound::Response { id, outcome })) => on_response(inner, gen, id, outcome),
        Some(Err(LineError::MalformedRequest { id, why })) => {
            tracing::debug!(agent = %inner.core().id(), why, "acp: malformed request answered -32600");
            answer(
                inner,
                gen,
                rpc::error_line(&id, &RpcError::invalid_request()),
            );
        }
        Some(Err(LineError::MalformedResponse { id, why })) => {
            let error = RpcError {
                code: rpc::INVALID_REQUEST,
                message: format!("malformed response: {why}"),
                data: None,
            };
            on_response(inner, gen, id, Err(error));
        }
        Some(Err(e)) => {
            tracing::debug!(agent = %inner.core().id(), error = ?e, "acp: unreadable line dropped")
        }
    }
}

/// The most queued control lines (answers to agent requests among them). A peer that sends requests and never reads its
///   stdin reaches it, and the link ends instead of growing the queue. U2c's permission response reserve sits inside this
///   bound.
// ADR-0475 decision 18
pub(super) const CONTROL_REPLY_LIMIT: usize = 256;

/// The most bytes of queued control lines — an answer echoes the request's id, and a string id can fill most of a frame.
// ADR-0475 decision 18
pub(super) const CONTROL_REPLY_BYTES: usize = 1024 * 1024;

/// The reason the link ends when [`CONTROL_REPLY_LIMIT`] or [`CONTROL_REPLY_BYTES`] is reached.
const STOPPED_READING: &str = "the agent stopped reading answers";

/// The longest string id an agent request may carry — ACP ids are short, and every answer echoes the id.
const MAX_REQUEST_ID_BYTES: usize = 1024;

/// The reason the link ends on a request id over [`MAX_REQUEST_ID_BYTES`].
const UNUSABLE_REQUEST_ID: &str = "the agent sent an unusable request id";

fn usable_request_id(id: &Id) -> bool {
    !matches!(id, Id::Text(text) if text.len() > MAX_REQUEST_ID_BYTES)
}

/// Queues one control line under the state lock; `false` = the queue is at a bound and the caller tears the link down. The
///   byte bound measures the backlog already queued, so one long answer on an empty queue is taken.
fn push_reply(st: &mut State, line: Vec<u8>) -> bool {
    if st.outbox.len() >= CONTROL_REPLY_LIMIT || st.outbox_bytes >= CONTROL_REPLY_BYTES {
        return false;
    }
    st.queue_line(line);
    true
}

/// Queues an answer to an agent request of this generation.
fn answer(inner: &Arc<Inner>, gen: u64, line: Result<Vec<u8>, serde_json::Error>) {
    let line = match line {
        Ok(line) => line,
        Err(e) => {
            tracing::warn!(agent = %inner.core().id(), "acp: answer serialization failed: {e}");
            return;
        }
    };
    let queued = {
        let mut st = sync::lock(&inner.state);
        if st.gen != gen || st.closed {
            return;
        }
        let queued = push_reply(&mut st, line);
        inner.wake.notify_all();
        queued
    };
    if !queued {
        terminal_teardown(inner, STOPPED_READING.to_owned());
    }
}

/// Every agent → client request gets exactly one answer at once: a dropped request stalls the peer.
fn on_request(inner: &Arc<Inner>, gen: u64, id: Id, method_name: &str, params: Value) {
    if method_name != method::SESSION_REQUEST_PERMISSION {
        tracing::debug!(agent = %inner.core().id(), method = ?MethodName(method_name), "acp: request answered -32601");
        answer(
            inner,
            gen,
            rpc::error_line(&id, &RpcError::method_not_found()),
        );
        return;
    }
    // U2c: the permission settlement table (`acp/permission.rs`) takes the request here.
    let request: RequestPermissionRequest = match serde_json::from_value(params) {
        Ok(request) => request,
        Err(_) => {
            let error = RpcError {
                code: INVALID_PARAMS,
                message: "Invalid params".to_owned(),
                data: None,
            };
            answer(inner, gen, rpc::error_line(&id, &error));
            return;
        }
    };
    let (queued, no_reject_option) = {
        let mut st = sync::lock(&inner.state);
        if st.gen != gen || st.closed {
            return;
        }
        let (outcome, no_reject_option) =
            turn::answer_permission_fail_closed(&mut st.turn, &request);
        let queued = match rpc::response_line(&id, &RequestPermissionResponse { outcome }) {
            Ok(line) => push_reply(&mut st, line),
            Err(e) => {
                tracing::warn!(agent = %inner.core().id(), "acp: answer serialization failed: {e}");
                true
            }
        };
        inner.wake.notify_all();
        (queued, no_reject_option)
    };
    if no_reject_option {
        tracing::warn!(agent = %inner.core().id(), "acp: permission request without a reject option answered cancelled");
    }
    if !queued {
        terminal_teardown(inner, STOPPED_READING.to_owned());
    }
}

/// `bytes` = the raw line's length.
fn on_update(inner: &Arc<Inner>, gen: u64, params: Value, bytes: usize) {
    let note: SessionNotification = match serde_json::from_value(params) {
        Ok(note) => note,
        Err(_) => {
            tracing::debug!(agent = %inner.core().id(), "acp: unreadable session/update dropped");
            return;
        }
    };
    let afters = {
        let mut lane = sync::lock(&inner.lane);
        let mut st = sync::lock(&inner.state);
        if st.gen != gen || st.closed {
            return;
        }
        if st
            .session
            .as_ref()
            .is_some_and(|s| s.as_str() != note.session_id)
        {
            tracing::debug!(agent = %inner.core().id(), "acp: update of another session dropped");
            return;
        }
        let step = turn::on_update(inner, &mut st, &mut lane, note.update, bytes);
        drop(st);
        step.emit(inner)
    };
    inner.wake.notify_all();
    turn::run_afters(inner, afters);
}

/// Where one response goes in this generation's waiting table.
pub(super) enum Settled {
    /// A handshake answer, now waiting for the hold thread.
    Filled,
    /// A second response for a handshake request already answered — dropped; the first answer stands.
    Duplicate,
    /// The prompt's response — its entry is gone and the response goes to the turn state.
    Prompt(Result<Value, RpcError>),
    /// No request waits on this id.
    Unknown,
}

/// The first answer for an id wins.
pub(super) fn settle_response(
    waiting: &mut HashMap<i64, Waiting>,
    id: i64,
    outcome: Result<Value, RpcError>,
) -> Settled {
    match waiting.get_mut(&id) {
        None => Settled::Unknown,
        Some(Waiting::Answer(slot @ None)) => {
            *slot = Some(outcome);
            Settled::Filled
        }
        Some(Waiting::Answer(Some(_))) => Settled::Duplicate,
        Some(Waiting::Prompt) => {
            waiting.remove(&id);
            Settled::Prompt(outcome)
        }
    }
}

fn on_response(inner: &Arc<Inner>, gen: u64, id: Id, outcome: Result<Value, RpcError>) {
    let Id::Number(n) = id else {
        tracing::debug!(agent = %inner.core().id(), "acp: response to an id we never sent dropped");
        return;
    };
    let afters: Vec<After> = {
        let mut lane = sync::lock(&inner.lane);
        let mut st = sync::lock(&inner.state);
        if st.gen != gen {
            return;
        }
        if matches!(st.waiting.get(&n), Some(Waiting::Prompt))
            && !turn::prompt_answerable(&st.turn, n)
        {
            drop(st);
            drop(lane);
            tracing::debug!(agent = %inner.core().id(), id = n, "acp: response to a prompt line not written dropped");
            return;
        }
        match settle_response(&mut st.waiting, n, outcome) {
            Settled::Filled => Vec::new(),
            Settled::Duplicate => {
                drop(st);
                drop(lane);
                tracing::debug!(agent = %inner.core().id(), id = n, "acp: duplicate response dropped");
                return;
            }
            Settled::Unknown => {
                drop(st);
                drop(lane);
                tracing::debug!(agent = %inner.core().id(), id = n, "acp: response to no waiting request dropped");
                return;
            }
            Settled::Prompt(outcome) => {
                let step = turn::prompt_response(inner, &mut st, &mut lane, outcome);
                drop(st);
                step.emit(inner)
            }
        }
    };
    inner.wake.notify_all();
    turn::run_afters(inner, afters);
}

// ── Writer ──────────────────────────────────────────────────────────────────────────

enum Job {
    Line(Vec<u8>),
    Prompt,
}

/// Writes until the link closes, then drops stdin (the adapter sees EOF). The lane is never held across a write: a peer
///   blocked on a full stdout would otherwise stop the pump.
pub(super) fn write_loop(inner: &Arc<Inner>) {
    loop {
        let job = {
            let mut st = sync::lock(&inner.state);
            loop {
                if st.closed {
                    break None;
                }
                if let Some(line) = st.next_line() {
                    break Some(Job::Line(line));
                }
                if turn::prompt_ready(inner, &st) {
                    break Some(Job::Prompt);
                }
                st = sync::wait_timeout(&inner.wake, st, turn::HOLD_POLL).0;
            }
        };
        let failure = match job {
            None => break,
            Some(Job::Line(line)) => write_line(inner, &line)
                .err()
                .map(|e| format!("a control line could not be written to the agent: {e}")),
            Some(Job::Prompt) => {
                let Some((request, line)) = turn::take_prompt(inner) else {
                    continue;
                };
                #[cfg(test)]
                if let Some(seam) = sync::lock(&inner.seams.on_reserved).as_ref() {
                    seam();
                }
                if !turn::begin_write(inner, request) {
                    continue;
                }
                let written = write_prompt(inner, &line);
                turn::finish_write(inner, request, written.is_ok());
                match written {
                    Ok(()) => {
                        tracing::debug!(agent = %inner.core().id(), id = request, "acp: prompt written");
                        None
                    }
                    Err(e) => Some(format!("the prompt could not be written to the agent: {e}")),
                }
            }
        };
        if let Some(reason) = failure {
            write_failed(inner, reason);
            break;
        }
    }
    sync::lock(&inner.stdin).take();
}

/// A write failed: the terminal teardown while the link is live; otherwise — a stop, the pump's close or the adapter's exit
///   came first — only the close, so the pump finishes with its own outcome (`Killed`, `Exited`) instead of this reason. After
///   the adapter's exit the group is still terminated: a descendant can hold the adapter's stdout open (on Windows it inherits
///   the handle), and the pump reaches EOF only once it is gone.
fn write_failed(inner: &Arc<Inner>, reason: String) {
    let live = |st: &State| !st.closed && !inner.retiring.load(Ordering::Acquire);
    // A stop takes stdin away, so its failure needs no wait for the adapter's exit.
    let exited = live(&sync::lock(&inner.state)) && reap_status(inner).is_some();
    let tear_down = {
        let mut st = sync::lock(&inner.state);
        let tear_down = live(&st) && !exited;
        if !tear_down {
            st.closed = true;
            inner.wake.notify_all();
        }
        tear_down
    };
    if tear_down {
        terminal_teardown(inner, reason);
    } else {
        if exited {
            // ADR-0475 decision 17: the terminate is an exception to ADR-0199's "the path kills nothing".
            if let Some(group) = sync::lock(&inner.group).as_ref() {
                let _ = group.terminate(1);
            }
        }
        tracing::debug!(agent = %inner.core().id(), exited, "acp: write failed after the link ended: {reason}");
    }
}

fn write_prompt(inner: &Inner, line: &[u8]) -> std::io::Result<()> {
    #[cfg(test)]
    if let Some(seam) = sync::lock(&inner.seams.before_prompt_write).as_ref() {
        seam()?;
    }
    write_line(inner, line)
}

fn write_line(inner: &Inner, line: &[u8]) -> std::io::Result<()> {
    let mut stdin = sync::lock(&inner.stdin);
    let Some(pipe) = stdin.as_mut() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe,
            "stdin already closed",
        ));
    };
    pipe.write_all(line)?;
    pipe.flush()
}

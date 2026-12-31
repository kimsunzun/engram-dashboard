use engram_dashboard_agent::commands::{store_command_error, store_error_reason};
use engram_dashboard_agent::harness_lookup::{door_ids, unknown_id_text, HarnessLookup};
use engram_dashboard_agent::persistence::PROFILES_FILE;
use engram_dashboard_agent::profile::StoreError;
use engram_dashboard_agent::types::PtyError;
use engram_dashboard_protocol::{AgentEvent, RequestId};

use super::{Outbound, OutboundSink};
use crate::conn_port::ConnId;

/// The refusal of a spawn packet naming an id the registry does not accept now — the unknown-backend wording the shell's
/// `agent.spawnInto` used to give before forwarding (the daemon is the one authority now — ADR-0441), with "backend"
/// reworded to "harness" (ADR-0448). `tail` = what the door did not do (`Not spawned.` · `Not created.`).
// ADR-0441
// ADR-0448
pub(super) fn unknown_harness_text(
    harnesses: &dyn HarnessLookup,
    word: &str,
    tail: &str,
) -> String {
    let word = word.trim();
    format!(
        "unknown harness '{word}' ({}). {tail}",
        unknown_id_text(word, &door_ids(harnesses))
    )
}

/// The refusal of a create packet that names a plain program — what the door did not do is added behind it, as in [`unknown_harness_text`].
// ADR-0603
pub(super) const PROGRAM_REFUSED: &str =
    "a plain program is no agent — open PowerShell or Command Prompt as a terminal in a slot.";

/// The store did not accept this request's change → `Error` wording (`CODE: wording`). The code split (refusal = `CONFLICT`, write
/// failure = `INTERNAL`) and reason wording match the command bus (agent `store_command_error` · `store_error_reason`); the WS wording
/// carries no retry instruction, so "try again shortly" comes from that reason. `what` = what failed · `file` = the file that did not accept.
/// This is the one line recording the refusal on the request side (the store's log records the file side). Caller-sent values
/// (name · path) are not carried.
// ADR-0291 R17
fn store_error_text(
    conn_id: ConnId,
    verb: &'static str,
    file: &'static str,
    what: &str,
    error: &StoreError,
) -> String {
    tracing::warn!(
        conn = conn_id,
        verb,
        file,
        %error,
        "the store did not accept it; returning this request as an error (WS)"
    );
    store_command_error(
        error,
        format!("{what}: {}", store_error_reason(file, error)),
    )
    .to_string()
}

/// Failure of a profile-side request (the manager's `try_` version · activation) → `Error` wording. Only the profile file's save `Err`
/// goes through [`store_error_text`]; the rest is the `PtyError` Display as is.
// ADR-0291 R17
pub(super) fn profile_error_text(
    conn_id: ConnId,
    verb: &'static str,
    what: &str,
    e: PtyError,
) -> String {
    match e {
        PtyError::Store(error) => store_error_text(conn_id, verb, PROFILES_FILE, what, &error),
        other => other.to_string(),
    }
}

pub(super) fn reply(sink: &dyn OutboundSink, request_id: RequestId, result: Result<(), String>) {
    let ev = match result {
        Ok(()) => AgentEvent::Ack { request_id },
        Err(message) => error_event(Some(request_id), message),
    };
    let _ = sink.enqueue(Outbound::event(ev));
}

/// The `Error` that carries wording only — no launch-block reasons, no created agent.
pub(super) fn error_event(
    request_id: Option<engram_dashboard_protocol::RequestId>,
    message: String,
) -> AgentEvent {
    AgentEvent::Error {
        request_id,
        message,
        launch_blocked: None,
        created_agent_id: None,
    }
}

pub(super) fn send_error(
    sink: &dyn OutboundSink,
    request_id: Option<engram_dashboard_protocol::RequestId>,
    message: String,
) {
    let _ = sink.enqueue(Outbound::event(error_event(request_id, message)));
}

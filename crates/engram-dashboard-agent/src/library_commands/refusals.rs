//! The one mapping of a port refusal onto a command error ([`refusal_error`]), the codes it reads and the `stopped` row
//! of a reference fix. The refusal and its class = `port.rs`.
//!
//! - **A refusal applied nothing** — except `library-config-write-failed`, which leaves the mount change live and
//!   unsaved; repeating the same call saves it (ADR-0381 · ADR-0400 decision 14). **It maps onto a code that does not keep the request id**, except the `INTERNAL` cases:
//!   `profile-edit-unavailable`, a profile-store write failure (ADR-0379 decisions 3–5) and `folder-listing-unanswered`
//!   (ADR-0386 decision 16 — on a `Read` command, so no id is kept).
// ADR-0379
// ADR-0386

use engram_dashboard_command::{CommandError, ErrorCode, RetryMode};
use serde_json::{Map, Value};

use super::port::{PortClass, PortRefusal};
use crate::commands::{store_error_reason, store_refusal, RelinkStopRow};
use crate::launch::{escape_controls, put_reason, Reason};
use crate::persistence::PROFILES_FILE;

/// The code a relink `stopped` carries when the agents' rewrite met a profile-store error (`args` = `{why}` — which
/// file did not accept and why, the words a registry-writing command answers with). A store error has no reason code
/// of its own, and `stopped` carries the refusal itself (ADR-0384 decision 8).
// ADR-0386
pub const PROFILE_STORE_REFUSED: &str = "profile-store-refused";

/// The refusal codes a caller can clear and then repeat with the same request — an IO or write failure on a library
/// file, a mount folder or `library.json` (the share comes back, the lock or permission is released), and no usable
/// library (a mount command or an IO fix clears it; the daemon's `NoLibrary` is test and harness only): they answer
/// [`RetryMode::AfterCondition`], as an unreadable profile store does (`store_command_error`). Every other refusal
/// keeps its code's default — a retry cannot fix it until the caller changes the request (a stale root generation, a
/// taken name) or the daemon restarts (a read-only `library.json`). asset-library's tests pin its consts to this list.
// ADR-0381
// ADR-0386
pub const RETRY_AFTER_CONDITION: &[&str] = &[
    "library-unavailable",
    "library-write-failed",
    "library-read-failed",
    "library-root-unusable",
    "library-config-write-failed",
];

/// The tail of a [`RETRY_AFTER_CONDITION`] refusal's message — the CLI prints the message and not the error's `retry`,
/// so the directive reaches the LLM as these words.
// ADR-0386
const RETRY_AFTER_CONDITION_TAIL: &str = "clear the cause, then repeat the same call";

/// The one mapping of a port refusal onto a command error (ADR-0379 decision 3): `Unavailable` → `CONFLICT`, the
/// other classes onto their namesakes; `args` = `{code, args, line?}` of the reason — the keys of one `args.reasons`
/// row; the message names the command and the code. A [`RETRY_AFTER_CONDITION`] code answers `AfterCondition`, and its
/// message ends with [`RETRY_AFTER_CONDITION_TAIL`] — the CLI error body carries no `retry`. A store error answers as
/// every registry-writing command does, with no args.
// ADR-0379
// ADR-0381
// ADR-0386
pub(crate) fn refusal_error(command: &'static str, refusal: PortRefusal) -> CommandError {
    match refusal {
        PortRefusal::Refused { class, reason } => {
            let clearable = RETRY_AFTER_CONDITION.contains(&reason.code.as_str());
            coded_error(command, class, &reason, clearable)
        }
        PortRefusal::Store(error) => store_refusal(command, &error, |reason| {
            format!("{command}: {reason} — nothing was changed")
        }),
    }
}

/// A coded refusal as a command error — `args` = the reason's `{code, args, line?}`, the message one English line.
/// `clearable` = a retry of the same call can succeed once the cause clears: [`RetryMode::AfterCondition`] and the
/// words saying so. [`refusal_error`] decides it by code ([`RETRY_AFTER_CONDITION`]); a caller whose code is clearable
/// for some arguments only decides it itself (`agent.setWorkspace`).
// ADR-0386
pub(crate) fn coded_error(
    command: &str,
    class: PortClass,
    reason: &Reason,
    clearable: bool,
) -> CommandError {
    let code = match class {
        PortClass::Conflict | PortClass::Unavailable => ErrorCode::Conflict,
        PortClass::NotFound => ErrorCode::NotFound,
        PortClass::InvalidArgument => ErrorCode::InvalidArgument,
        PortClass::Internal => ErrorCode::Internal,
    };
    let mut args = Map::new();
    put_reason(&mut args, reason);
    let message = refusal_message(command, reason);
    let error = match clearable {
        true => CommandError::with_retry(
            code,
            format!("{message}; {RETRY_AFTER_CONDITION_TAIL}"),
            RetryMode::AfterCondition,
        ),
        false => CommandError::of(code, message),
    };
    error.with_args(args)
}

/// A `stopped` row of a reference fix (a relink's, or a mount rename's, move's or delete's): the refusal it met, carried
/// as a refusal would carry it — a store error as [`PROFILE_STORE_REFUSED`] —, its message naming `command`.
// ADR-0384
// ADR-0386
// ADR-0419
pub fn relink_stop_row(command: &str, path: Option<String>, refusal: PortRefusal) -> RelinkStopRow {
    let reason = match refusal {
        PortRefusal::Refused { reason, .. } => reason,
        PortRefusal::Store(error) => Reason {
            code: PROFILE_STORE_REFUSED.to_owned(),
            args: serde_json::json!({ "why": store_error_reason(PROFILES_FILE, &error) }),
            line: None,
        },
    };
    RelinkStopRow {
        path,
        message: refusal_message(command, &reason),
        code: reason.code,
        args: reason.args,
    }
}

/// `<command>: <code>` plus the reason's plain arguments and line — one readable English line; `args` carries them
/// as data.
pub(super) fn refusal_message(command: &str, reason: &Reason) -> String {
    let mut details: Vec<String> = reason
        .args
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| match value {
            Value::String(text) => Some(format!("{key}: {}", escape_controls(text))),
            Value::Number(number) => Some(format!("{key}: {number}")),
            Value::Bool(flag) => Some(format!("{key}: {flag}")),
            _ => None,
        })
        .collect();
    if let Some(line) = reason.line {
        details.push(format!("line: {line}"));
    }
    match details.is_empty() {
        true => format!("{command}: {}", reason.code),
        false => format!("{command}: {} — {}", reason.code, details.join(", ")),
    }
}

use engram_dashboard_command::{CommandError, ErrorCode, RetryMode};

use crate::persistence::PROFILES_FILE;
use crate::profile::{Refusal, StoreError};

/// A change with a caller that the store (profiles) did not accept → a caller error (code + retry instruction). The bus and WS (daemon `connection_core`) use this, and the shell settings (`settings.set` · `settings.reset`) follow the same split:
/// - A store refused at load (read-only for this whole run, any cause) = `CONFLICT` · `never` — clears only by fixing or replacing the file and restarting the daemon.
/// - A refusal by the re-decision right before writing — file written by a newer edition = `CONFLICT` · `never` (same while that file stays) · unreadable = `CONFLICT` · `after-condition` (usually a briefly held lock).
/// - Write failure = `INTERNAL`.
///
/// ★In all three the roster is unchanged★ — a change with a caller commits only if the save succeeds (the `try_` versions of registry · manager), so `CONFLICT` means what the daemon reads as 「a rejection with nothing applied」 (`command_delivery::retains_the_id`).
/// ★Today the retry instruction does not reach the caller★ — the socket bus exit lowers it to `never` (daemon `command_delivery::send_reply` · ADR-0159) and the control route's answer carries no such field, so 「again a little later」 is carried by the text
/// ([`store_error_reason`]) and the help.
// ADR-0291 R17
pub fn store_command_error(error: &StoreError, message: String) -> CommandError {
    match error {
        StoreError::Refused(Refusal::Unreadable) => {
            CommandError::with_retry(ErrorCode::Conflict, message, RetryMode::AfterCondition)
        }
        StoreError::ReadOnly(_) | StoreError::Refused(Refusal::Newer { .. }) => {
            CommandError::of(ErrorCode::Conflict, message)
        }
        StoreError::Io(_) => CommandError::internal(message),
    }
}

/// The reason carried in the caller text — which file (`file`) did not accept and why, and what the caller should do. ★English on purpose: the LLM reads it★ (the stores' own `Display` is for logs).
// ADR-0291 R17
pub fn store_error_reason(file: &str, error: &StoreError) -> String {
    let cause = store_error_cause(file, error);
    match error {
        StoreError::ReadOnly(Refusal::Newer { .. }) => format!(
            "{cause}; retrying will not help (use the newer build or replace the file, then restart the daemon)"
        ),
        StoreError::ReadOnly(Refusal::Unreadable) => format!(
            "{cause}; retrying will not help (fix or replace the file, then restart the daemon)"
        ),
        StoreError::Refused(Refusal::Newer { .. }) => {
            format!("{cause}; retrying will not help while that file is there")
        }
        StoreError::Refused(Refusal::Unreadable) => {
            format!("{cause}; this is usually a brief lock, so retry in a moment")
        }
        StoreError::Io(_) => cause,
    }
}

/// The same reason, cause only — which file (`file`) did not accept and why. For requests where an instruction does not fit (a launch failure after creating — the text's tail gives what to do).
// ADR-0291 R17
pub(super) fn store_error_cause(file: &str, error: &StoreError) -> String {
    match error {
        StoreError::ReadOnly(Refusal::Newer { found }) => format!(
            "{file} was written by a newer build (version {found}) and is read-only for this daemon run"
        ),
        StoreError::ReadOnly(Refusal::Unreadable) => format!(
            "{file} could not be read when the daemon started and is read-only for this run"
        ),
        StoreError::Refused(Refusal::Newer { found }) => format!(
            "{file} was written by a newer build (version {found}) and was not overwritten"
        ),
        StoreError::Refused(Refusal::Unreadable) => {
            format!("{file} could not be read just now and was not overwritten")
        }
        StoreError::Io(io) => format!("writing {file} failed: {io}"),
    }
}

/// Returns the caller error (`failure`) of a change the store did not accept as is, while recording it — ★the one line recording the refusal is here alone★ (where that request becomes an error on this surface). The store's log is the file-side fact (what blocked),
/// this line the request-side fact (which request). `action` = what it was trying to do. Caller-typed values (names · paths) are not logged.
// ADR-0291 R17
pub(crate) fn store_error(
    action: &'static str,
    error: &StoreError,
    failure: CommandError,
) -> CommandError {
    tracing::warn!(
        action,
        file = PROFILES_FILE,
        %error,
        "the store did not accept it, so this request is returned as an error (command bus)"
    );
    failure
}

/// The caller error of a change the profile store did not accept: `text` words it around the reason ([`store_error_reason`]),
/// [`store_command_error`] picks the code and [`store_error`] records it.
// ADR-0291 R17
pub(crate) fn store_refusal(
    action: &'static str,
    error: &StoreError,
    text: impl FnOnce(&str) -> String,
) -> CommandError {
    let message = text(&store_error_reason(PROFILES_FILE, error));
    store_error(action, error, store_command_error(error, message))
}

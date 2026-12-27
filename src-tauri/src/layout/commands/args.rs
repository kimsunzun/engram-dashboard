use engram_dashboard_command::CommandError;
use uuid::Uuid;

use super::refusals::not_applied;
use super::LayoutPorts;
use crate::layout::dock;
use crate::layout::spatial::SpatialToken;
use crate::layout::tree;
use crate::layout::window_arg::{self, WindowArgError};

// The query the id bounce text of the widened verbs and `agent.spawnInto` points to — it gives tab · area ids together. (TRD S28 §4 · §5 · §7)
pub(super) const LAYOUT_IDS: &str = "layout.get with ids";

/// The value of an `#[agent_ref]` field → an agent id. A non-UUID is a call that bypassed the daemon (which replaces names with ids before relaying, ADR-0308); the shell does not resolve names and bounces it (ADR-0132).
// ADR-0308
pub(super) fn agent_arg(field: &str, given: &str) -> Result<Uuid, CommandError> {
    Uuid::parse_str(given.trim()).map_err(|_| {
        CommandError::invalid_argument(format!(
            "{field} must be an agent id (a UUID) here, got {given:?} — give the agent's name or id; names are turned into ids by the daemon before a command reaches this app"
        ))
    })
}

pub(super) fn spatial_token(arg: &str, word: &str) -> Result<SpatialToken, CommandError> {
    SpatialToken::parse(word).ok_or_else(|| {
        CommandError::invalid_argument(format!(
            "{arg} must be one of top-left, top-right, bottom-left, bottom-right, left, right, up, down — got {word:?}"
        ))
    })
}

/// Checks only the shape of the window argument first (empty value · number = `INVALID_ARGUMENT`); resolving it in the model is [`window_label`] right before applying (a missing window = `CONFLICT`).
pub(super) fn optional_window_arg(
    field: &str,
    given: Option<&str>,
) -> Result<Option<String>, CommandError> {
    let Some(given) = optional_text(field, given)? else {
        return Ok(None);
    };
    window_arg::reject_number(given).map_err(window_arg_error)?;
    Ok(Some(given.to_string()))
}

// The range is the model contract (`tree::RATIO_MIN..=dock::SHARE_MAX`); the apply service refuses the same range (`InvalidShare`), this just bounces before taking the apply lock.
pub(super) fn share_arg(share: f64) -> Result<f64, CommandError> {
    if share.is_finite() && (tree::RATIO_MIN..=dock::SHARE_MAX).contains(&share) {
        return Ok(share);
    }
    Err(CommandError::invalid_argument(format!(
        "share is the attached side's part, from {} to {}, got {share}",
        tree::RATIO_MIN,
        dock::SHARE_MAX
    )))
}

// ── Texts · numbers · ids ────────────────────────────────────────────────────────────────

/// ★A whitespace-only value is bounced, not folded into absence★: an unset shell variable expanding to an empty argument (`--window "$UNSET"`) is realistic, and folding it into "not given" would let one typo touch another window (as `agent.*` does on the agent side).
pub(super) fn text<'a>(field: &str, given: &'a str) -> Result<&'a str, CommandError> {
    if given.trim().is_empty() {
        return Err(CommandError::invalid_argument(format!(
            "{field} needs a real value — an empty argument is usually an unset shell variable"
        )));
    }
    Ok(given)
}

/// Resolves the window argument to the label of a window in the current model: digits only = `INVALID_ARGUMENT`; a window not in the model (including a label of an earlier run) = `CONFLICT` (as an apply failure). The layout lock is held only while resolving; if the window closes after that, the apply service refuses with the same `CONFLICT`. (TRD S26-window-chrome §4-5)
pub(super) fn window_label(
    ports: &LayoutPorts,
    field: &str,
    given: &str,
) -> Result<String, CommandError> {
    let given = text(field, given)?;
    let mgr = ports
        .state
        .0
        .lock()
        .map_err(|e| not_applied(e.to_string()))?;
    window_arg::resolve(&mgr, given).map_err(window_arg_error)
}

pub(super) fn optional_window_label(
    ports: &LayoutPorts,
    field: &str,
    given: Option<&str>,
) -> Result<Option<String>, CommandError> {
    optional_text(field, given)?
        .map(|given| window_label(ports, field, given))
        .transpose()
}

pub(super) fn window_arg_error(error: WindowArgError) -> CommandError {
    let message = error.to_string();
    match error {
        WindowArgError::NumberGiven => CommandError::invalid_argument(message),
        WindowArgError::NotFound(_) => not_applied(message),
    }
}

pub(super) fn optional_text<'a>(
    field: &str,
    given: Option<&'a str>,
) -> Result<Option<&'a str>, CommandError> {
    match given {
        None => Ok(None),
        Some(value) if value.trim().is_empty() => Err(CommandError::invalid_argument(format!(
            "{field} must either carry a value or be left out entirely — an empty argument is usually an unset shell variable"
        ))),
        Some(value) => Ok(Some(value)),
    }
}

/// ★Malformed values are bounced before applying★: applying with an unparsed id would give "a missing id" and "a malformed id" the same answer, and the caller would suspect a deleted tab and dig through the list.
pub(super) fn uuid_arg(field: &str, given: &str) -> Result<Uuid, CommandError> {
    uuid_arg_from(field, given, "tab.list / layout.get with ids")
}

/// `source` = the command that returns that id; the bounce text guides the caller there.
pub(super) fn uuid_arg_from(field: &str, given: &str, source: &str) -> Result<Uuid, CommandError> {
    Uuid::parse_str(given.trim()).map_err(|_| {
        CommandError::invalid_argument(format!(
            "{field} must be a UUID (the id shown by {source}), got {given:?}"
        ))
    })
}

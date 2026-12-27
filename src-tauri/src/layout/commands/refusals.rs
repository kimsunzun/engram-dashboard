use engram_dashboard_command::{CommandError, ErrorCode};
use uuid::Uuid;

use super::pick::{Choice, ChoiceBy};
use crate::layout::apply::{self, TargetError};
use crate::layout::manager::LayoutError;
use crate::layout::target::{self, LocateError, Place};
use crate::layout::LayoutState;

/// The target could not be resolved → a bus error. Text = [`said_head`] + `: <reason>` + tail.
///
/// - The agent is in no area = NOT_FOUND + ` — candidates: <names that are up>` (`none` if none).
/// - The agent is in several places = CONFLICT + guidance to fix it with that line's id argument + candidates (at most 5), headed by that id argument name so the value can be copied as is: tab lines (`tab` · `after_tab` · `view_id`) one per tab `<arg>=<id> (window=<label>, tab_index=<n>)`; area lines (`slot_id` · `beside_slot`) one per area `<arg>=<id> (…)`.
/// - The word picks no area = NOT_FOUND + guidance on corner words · that line's agent argument (`beside` · `slot_of`); no window = CONFLICT (ADR-0302 decision 9).
/// - A tab · area given by id is missing = NOT_FOUND (only for id targets; vanishing after resolving is [`dock_error`]'s job).
// ADR-0307 (TRD S28 §5-2 · §5-3)
pub(super) fn locate_error(state: &LayoutState, said: &Choice, error: LocateError) -> CommandError {
    let head = format!("{}: {error}", said_head(state, said));
    let (code, message) = match &error {
        LocateError::AgentNotShown { .. } => (
            ErrorCode::NotFound,
            format!("{head}{}", candidates_tail(&error.candidates_as(said.id_arg))),
        ),
        LocateError::AgentAmbiguous { places, .. } => {
            let candidates = if said.names_a_tab() {
                tab_candidates(said.id_arg, places)
            } else {
                error.candidates_as(said.id_arg)
            };
            (
                ErrorCode::Conflict,
                format!(
                    "{head}; pass one of these as {}{}",
                    said.id_arg,
                    candidates_tail(&candidates)
                ),
            )
        }
        LocateError::NoSlotAt { .. } => (
            ErrorCode::NotFound,
            format!(
                "{head} — left/right/up/down are read from the focused slot; try a corner word (top-left, top-right, bottom-left, bottom-right){}",
                said.agent_arg.map(|agent| format!(" or {agent}")).unwrap_or_default()
            ),
        ),
        LocateError::WindowNotFound(_) => (ErrorCode::Conflict, head),
        LocateError::TabNotFound(_)
        | LocateError::SlotNotFound(_)
        | LocateError::SlotNotInTab { .. } => (ErrorCode::NotFound, head),
    };
    CommandError::of(code, message)
}

/// The received words head `<arg> '<received words>'`; for an agent field `<arg> '<display name>' (<id>)` instead of the id the daemon put in (name ledger, display only — ADR-0132), just the id if not in the ledger.
// ★Do not call while holding the lock★ — it takes the layout lock to read the name ledger (call only in the error mapping after the apply returned).
pub(super) fn said_head(state: &LayoutState, said: &Choice) -> String {
    match said.by {
        ChoiceBy::Agent(id) => match apply::agent_display_name(state, id) {
            Some(name) => format!("{} '{name}' ({id})", said.arg),
            None => format!("{} '{}'", said.arg, said.word),
        },
        ChoiceBy::Id(_) | ChoiceBy::At(_) => format!("{} '{}'", said.arg, said.word),
    }
}

// Per-tab ambiguous candidates, one line per tab (position of its first area), at most [`target::MAX_CANDIDATES`]. `key` = the argument name to pass that value to.
fn tab_candidates(key: &str, places: &[Place]) -> Vec<String> {
    let mut seen: Vec<Uuid> = Vec::new();
    places
        .iter()
        .filter(|place| {
            let first = !seen.contains(&place.view);
            seen.push(place.view);
            first
        })
        .take(target::MAX_CANDIDATES)
        .map(|place| {
            format!(
                "{key}={} (window={}, tab_index={})",
                place.view, place.window, place.tab_index
            )
        })
        .collect()
}

// A candidate tail in the daemon resolver's form — `none` if empty, so "no candidates" and "a text carrying no candidates" stay distinguishable.
fn candidates_tail(candidates: &[String]) -> String {
    if candidates.is_empty() {
        return " — candidates: none".to_string();
    }
    format!(" — candidates: {}", candidates.join(", "))
}

/// A refusal of a target-version area · tab write → a bus error.
///
/// - A tab · area given by id is missing = [`id_miss`]; a target chosen by agent · word that could not be resolved = [`locate_error`].
/// - Resolved but the apply was refused = CONFLICT + the service text (as in the id version — [`not_applied`]).
/// - A tab target for an area write = INTERNAL (area verbs build only area targets; the net for when that breaks).
// ADR-0307 (TRD S28 §5-3 · §7)
pub(super) fn target_error(state: &LayoutState, error: TargetError, said: &Choice) -> CommandError {
    match error {
        TargetError::Locate(error) if matches!(said.by, ChoiceBy::Id(_)) => id_miss(error),
        TargetError::Locate(error) => locate_error(state, said, error),
        TargetError::NotASlot => CommandError::internal(TargetError::NotASlot.to_string()),
        TargetError::Apply(detail) => not_applied(detail),
    }
}

/// A tab · area given by id is missing — the text and code the id version (manager write) always emitted (CONFLICT): a missing tab = `ViewNotFound`, an area not in that tab = `SlotNotFound`. The target version decides earlier with `locate`, so only the text is turned back into the manager's; if the pair diverges, the text comparison in `tests/layout_commands.rs` goes red.
fn id_miss(error: LocateError) -> CommandError {
    let detail = match error {
        LocateError::TabNotFound(view) => LayoutError::ViewNotFound(view).to_string(),
        LocateError::SlotNotFound(slot) | LocateError::SlotNotInTab { slot, .. } => {
            LayoutError::SlotNotFound(slot).to_string()
        }
        other => other.to_string(),
    };
    not_applied(detail)
}

/// Carries the apply service's failure text as is — the branch of verbs taking ids (see the header of `commands.rs`).
pub(super) fn not_applied(detail: String) -> CommandError {
    CommandError::of(ErrorCode::Conflict, detail)
}

use engram_dashboard_command::{CommandError, ErrorCode};
use uuid::Uuid;

use super::layout_rows::layout_of;
use super::pick::{Choice, ChoiceBy};
use super::refusals::{locate_error, said_head};
use super::{LayoutPorts, LayoutRow};
use crate::layout::apply::{self, DockOutcome, TargetDest, TargetDockError, TargetDockRequest};
use crate::layout::manager::{DockError, DockMove, FocusPolicy};
use crate::layout::target::Target;
use crate::layout::LayoutState;

// ── Outcome · refusal of target-version docking ──

/// The material to turn a target-version docking refusal into code · text: the words the command used to choose the tab to move, and `dest` = the words choosing the destination as a target (`after_tab` · `after_tab_of` · the attach area line; `None` for a window · new window).
pub(super) struct DockSaid {
    pub(super) command: &'static str,
    pub(super) subject: Choice,
    pub(super) dest: Option<Choice>,
}

impl DockSaid {
    fn gave_id(&self, id: Uuid) -> bool {
        std::iter::once(&self.subject)
            .chain(self.dest.as_ref())
            .any(|choice| matches!(choice.by, ChoiceBy::Id(given) if given == id))
    }
}

/// The answer fields the three docking commands carry together — all one snapshot of the lock that builds the outcome (`DockOutcome::rows` · `identity`).
pub(super) struct Moved {
    pub(super) changed: bool,
    pub(super) window: String,
    pub(super) window_id: String,
    pub(super) number: u32,
    pub(super) tab: String,
    pub(super) tab_index: Option<u32>,
    pub(super) layout: Vec<LayoutRow>,
}

// LLM commands do not change the window's active tab · visible tab · focus (`Keep`; the exception is the apply service's `dock` succession).
pub(super) fn dock_by_target(
    ports: &LayoutPorts,
    tab: Target,
    to: TargetDest,
    said: &DockSaid,
) -> Result<Moved, CommandError> {
    let outcome = apply::dock_target(
        &ports.state,
        ports.subs.as_ref(),
        ports.events.as_ref(),
        ports.windows.as_ref(),
        ports.labels.as_ref(),
        TargetDockRequest {
            tab,
            to,
            focus: FocusPolicy::Keep,
            mv: DockMove::default(),
        },
    )
    .map_err(|error| dock_target_error(&ports.state, error, said))?;
    moved(outcome)
}

pub(super) fn moved(outcome: DockOutcome) -> Result<Moved, CommandError> {
    // The target version finds the moved tab again in the lock that builds the outcome, and a vanished window was already refused with `Moved`; this branch is the net for when that contract breaks. (TRD S28 §4-4)
    let Some(identity) = outcome.identity else {
        return Err(CommandError::of(
            ErrorCode::Conflict,
            TargetDockError::Moved.to_string(),
        ));
    };
    // The outcome rows always carry `tab` (first tab of `views`, same lock); if absent that contract broke. The move already happened, so it still answers success with only that field omitted (an applied write must not read as a failure — ADR-0159).
    let tab_index = outcome
        .rows
        .iter()
        .find(|row| row.tab == outcome.tab)
        .map(|row| row.tab_index);
    if tab_index.is_none() {
        tracing::warn!(
            tab = %outcome.tab,
            "the docking outcome rows have no result tab — answering success without tab_index"
        );
    }
    Ok(Moved {
        changed: outcome.changed,
        window: identity.window,
        window_id: identity.window_id,
        number: identity.number,
        tab: outcome.tab.to_string(),
        tab_index,
        layout: layout_of(outcome.rows),
    })
}

/// A target-version docking refusal → a bus error.
///
/// - Target unresolved = [`locate_error`].
/// - `NotASlot` · `SelfTarget` · `InvalidShare` = INVALID_ARGUMENT (the arguments contradict themselves); the `SelfTarget` text tells each command the fix (`tab.dock` = take one area out first with `slot.popout`).
/// - A tab · area the caller **gave by id** is missing (`TabNotFound` · `SlotNotFound` · `SlotNotInTab`) = NOT_FOUND; if the id came from an agent · word, CONFLICT (it vanished after resolving — a race).
/// - `WindowNotFound` = CONFLICT (ADR-0302 decision 9, as in [`window_arg_error`]) · `Moved` and the rest = CONFLICT.
// ADR-0307 (TRD S28 §5-3)
fn dock_target_error(state: &LayoutState, error: TargetDockError, said: &DockSaid) -> CommandError {
    let message = error.to_string();
    match error {
        TargetDockError::Subject(e) => locate_error(state, &said.subject, e),
        TargetDockError::Dest(e) => {
            locate_error(state, said.dest.as_ref().unwrap_or(&said.subject), e)
        }
        TargetDockError::NotASlot => CommandError::invalid_argument(message),
        TargetDockError::Moved => CommandError::of(ErrorCode::Conflict, message),
        TargetDockError::Dock(e) => dock_error(state, e, said),
    }
}

fn dock_error(state: &LayoutState, error: DockError, said: &DockSaid) -> CommandError {
    let code = match &error {
        DockError::SelfTarget | DockError::InvalidShare(_) => ErrorCode::InvalidArgument,
        DockError::TabNotFound(id)
        | DockError::SlotNotFound(id)
        | DockError::SlotNotInTab { slot: id, .. }
            if said.gave_id(*id) =>
        {
            ErrorCode::NotFound
        }
        _ => ErrorCode::Conflict,
    };
    let message = match (&error, &said.dest) {
        (DockError::SelfTarget, Some(dest)) if said.command == "tab.dock" => format!(
            "{}: both are in one tab; tab.dock moves whole tabs — slot.popout that slot first, then tab.dock",
            said_head(state, dest)
        ),
        (DockError::SelfTarget, Some(dest)) => format!(
            "{}: that is the tab being moved — a tab cannot go right after itself",
            said_head(state, dest)
        ),
        _ => error.to_string(),
    };
    CommandError::of(code, message)
}

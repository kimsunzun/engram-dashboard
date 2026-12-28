use std::fmt::Display;

use uuid::Uuid;

use crate::layout::manager::{ViewId, ViewManager};
use crate::layout::rows::LayoutRow;
use crate::layout::target::{locate, LocateError, Located, Target};
use crate::layout::LayoutState;

// ── Area · tab writes — target edition ─────────────────────────────────────────

/// The rejection of target-edition area · tab writes — the model is unchanged. (TRD S28 §7)
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TargetError {
    #[error("{0}")]
    Locate(#[from] LocateError),
    /// A write that changes an area was given a target that points at a tab, not an area (`Tab` · `TabOf`).
    #[error("pointed at a tab, not an area — give a target that points at an area (NotASlot)")]
    NotASlot,
    /// The target was resolved but the application was refused or the lock was poisoned — the text is that of the same id edition as is.
    #[error("{0}")]
    Apply(String),
}

/// The outcome of a target-edition write: `at` = the resolved place · `out` = that write's answer · `rows` = the layout rows of the tab that write changed, taken in the very lock that wrote (one moment's picture, as [`DockOutcome::rows`](super::DockOutcome::rows)).
// ADR-0307 (TRD S28 §7)
#[derive(Debug, Clone, PartialEq)]
pub struct Wrote<T> {
    pub at: Located,
    pub out: T,
    pub rows: Vec<LayoutRow>,
}

pub(super) fn lock_for(
    state: &LayoutState,
) -> Result<std::sync::MutexGuard<'_, ViewManager>, TargetError> {
    state
        .0
        .lock()
        .map_err(|e| TargetError::Apply(e.to_string()))
}

pub(super) fn applied(e: impl Display) -> TargetError {
    TargetError::Apply(e.to_string())
}

// A target that points at an area — (the resolved place, that area).
pub(super) fn locate_slot(
    mgr: &ViewManager,
    target: &Target,
) -> Result<(Located, Uuid), TargetError> {
    let at = locate(mgr, target)?;
    let slot = at.slot.ok_or(TargetError::NotASlot)?;
    Ok((at, slot))
}

// What a one-body write picks for its target edition: (the tab, the area, the resolved place for the caller).
pub(super) fn pick_slot(
    mgr: &ViewManager,
    target: &Target,
) -> Result<(ViewId, Uuid, Located), TargetError> {
    let (at, slot) = locate_slot(mgr, target)?;
    Ok((at.view, slot, at))
}

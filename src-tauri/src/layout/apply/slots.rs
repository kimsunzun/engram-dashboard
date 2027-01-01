use engram_dashboard_protocol::TerminalId;
use uuid::Uuid;

use super::notices::{notify, owner_tabs};
use super::ports::{LayoutEvents, SubscriptionSync};
use super::target_write::{applied, lock_for, pick_slot, TargetError, Wrote};
use crate::layout::manager::{LayoutError, SlotFocusOutcome, ViewId, ViewManager};
use crate::layout::rows::{self, LayoutRow};
use crate::layout::target::Target;
use crate::layout::types::{SlotContent, SplitDir, SplitRatioApplied, SplitRatioOutcome};
use crate::layout::LayoutState;

// The one body of split · close · assign · content · usage, both editions. In one lock: `pick` (the tab, the area and what to return to the caller) → `act` → that tab's layout and that window's tab list → re-sync → that tab's layout rows (`with_rows`, target edition only); the notification is outside the lock.
fn slot_write<P, T>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    pick: impl FnOnce(&ViewManager) -> Result<(ViewId, Uuid, P), TargetError>,
    with_rows: bool,
    act: impl FnOnce(&mut ViewManager, ViewId, Uuid) -> Result<T, LayoutError>,
) -> Result<(P, T, Vec<LayoutRow>), TargetError> {
    let (written, layout, tabs) = {
        let mut mgr = lock_for(state)?;
        let (view, slot, picked) = pick(&mgr)?;
        let out = act(&mut mgr, view, slot).map_err(applied)?;
        let layout = mgr.snapshot(view).ok();
        let tabs = owner_tabs(&mgr, view);
        subs.resync(&mut mgr);
        let rows = tab_rows(&mgr, view, with_rows);
        ((picked, out, rows), layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(written)
}

// The ids go to the model as given, not through `locate`: an unknown one keeps the model's error text.
fn slot_write_by_id<T>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    act: impl FnOnce(&mut ViewManager, ViewId, Uuid) -> Result<T, LayoutError>,
) -> Result<T, String> {
    let pick = |_: &ViewManager| Ok((view_id, slot_id, ()));
    slot_write(state, subs, events, pick, false, act)
        .map(|((), out, _)| out)
        .map_err(|e| e.to_string())
}

fn slot_write_at<T>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    act: impl FnOnce(&mut ViewManager, ViewId, Uuid) -> Result<T, LayoutError>,
) -> Result<Wrote<T>, TargetError> {
    let pick = |mgr: &ViewManager| pick_slot(mgr, target);
    slot_write(state, subs, events, pick, true, act).map(|(at, out, rows)| Wrote { at, out, rows })
}

fn tab_rows(mgr: &ViewManager, view: ViewId, with_rows: bool) -> Vec<LayoutRow> {
    if with_rows {
        rows::rows_of_views(mgr, &[view])
    } else {
        Vec::new()
    }
}

pub fn split_slot(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    dir: SplitDir,
) -> Result<Uuid, String> {
    slot_write_by_id(state, subs, events, view_id, slot_id, |mgr, view, slot| {
        mgr.split_slot(view, slot, dir)
    })
}

/// The target edition of [`split_slot`] — `out` = the new area id.
pub fn split_slot_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    dir: SplitDir,
) -> Result<Wrote<Uuid>, TargetError> {
    slot_write_at(state, subs, events, target, |mgr, view, slot| {
        mgr.split_slot(view, slot, dir)
    })
}

pub fn close_slot(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<(), String> {
    slot_write_by_id(
        state,
        subs,
        events,
        view_id,
        slot_id,
        ViewManager::close_slot,
    )
}

/// The target edition of [`close_slot`] (rows = that tab's remaining areas).
pub fn close_slot_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
) -> Result<Wrote<()>, TargetError> {
    slot_write_at(state, subs, events, target, ViewManager::close_slot)
}

// ★Routing unchanged → no re-sync (so no `SubscriptionSync`)★: moving focus does not change which slot sees which agent (= output routing).
// The slot that already has the focus notifies nothing (as `set_split_ratio` for `Unchanged`).
// ★Do not drop the tab notification★ of a focus that moved: the visible name of an auto-named tab is decided by the focus slot, so moving focus changes the tab bar name and the OS window title. (TRD S26-window-chrome §4-2 · §2-4 ②)
// Showing one slot over the whole tab, and all of them again, is the same kind of write (ADR-0574): the tab bar shows whether one does.
// `pick` · `with_rows` as [`slot_write`]; `act` = the write.
// ADR-0066
fn move_focus<P>(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    pick: impl FnOnce(&ViewManager) -> Result<(ViewId, Uuid, P), TargetError>,
    with_rows: bool,
    act: impl FnOnce(&mut ViewManager, ViewId, Uuid) -> Result<SlotFocusOutcome, LayoutError>,
) -> Result<(P, Vec<LayoutRow>), TargetError> {
    let (picked, rows, (layout, tabs)) = {
        let mut mgr = lock_for(state)?;
        let (view, slot, picked) = pick(&mgr)?;
        let notice = match act(&mut mgr, view, slot).map_err(applied)? {
            SlotFocusOutcome::Applied => (mgr.snapshot(view).ok(), owner_tabs(&mgr, view)),
            SlotFocusOutcome::Unchanged => (None, None),
        };
        (picked, tab_rows(&mgr, view, with_rows), notice)
    };
    notify(events, layout, tabs);
    Ok((picked, rows))
}

fn move_focus_at(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    target: &Target,
    act: impl FnOnce(&mut ViewManager, ViewId, Uuid) -> Result<SlotFocusOutcome, LayoutError>,
) -> Result<Wrote<()>, TargetError> {
    move_focus(state, events, |mgr| pick_slot(mgr, target), true, act).map(|(at, rows)| Wrote {
        at,
        out: (),
        rows,
    })
}

pub fn focus_slot(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<(), String> {
    let pick = |_: &ViewManager| Ok((view_id, slot_id, ()));
    move_focus(state, events, pick, false, ViewManager::set_focused_slot)
        .map(drop)
        .map_err(|e| e.to_string())
}

/// The target edition of [`focus_slot`] (rows = that tab's areas with the focus on the target, also when it was there already and nothing is notified).
// ADR-0307
pub fn focus_slot_at(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    target: &Target,
) -> Result<Wrote<()>, TargetError> {
    move_focus_at(state, events, target, ViewManager::set_focused_slot)
}

/// Lets the target slot fill its tab, with the focus on it. Rows as [`focus_slot_at`].
// ADR-0574
pub fn expand_slot_at(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    target: &Target,
) -> Result<Wrote<()>, TargetError> {
    move_focus_at(state, events, target, ViewManager::expand_slot)
}

/// Shows every slot of the target's tab again, whichever of them the target is. Rows as [`focus_slot_at`].
// ADR-0574
pub fn collapse_slot_at(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    target: &Target,
) -> Result<Wrote<()>, TargetError> {
    move_focus_at(state, events, target, |mgr, view, _| mgr.collapse(view))
}

/// Shows every slot of tab `view_id` again.
// ADR-0574
pub fn collapse_slot(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    view_id: Uuid,
) -> Result<(), String> {
    let pick = |_: &ViewManager| Ok((view_id, Uuid::nil(), ()));
    move_focus(state, events, pick, false, |mgr, view, _| {
        mgr.collapse(view)
    })
    .map(drop)
    .map_err(|e| e.to_string())
}

/// The key and the slot menu: the slot fills its tab, or all slots show again when it does so already. Answers whether it fills the tab
/// now — `false` too for a slot that cannot (neither an agent's nor a terminal's nor empty, or the tab's only one), and nothing changed then. Decided
/// under the lock: the page's own picture is one notice behind.
// ADR-0574
pub fn toggle_slot_expand(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<bool, String> {
    let mut fills = false;
    let pick = |_: &ViewManager| Ok((view_id, slot_id, ()));
    move_focus(state, events, pick, false, |mgr, view, slot| {
        let outcome = match mgr.expand_slot(view, slot) {
            Ok(SlotFocusOutcome::Unchanged) => mgr.collapse(view)?,
            Ok(SlotFocusOutcome::Applied) => {
                fills = true;
                SlotFocusOutcome::Applied
            }
            Err(LayoutError::NotExpandable(_)) => SlotFocusOutcome::Unchanged,
            Err(e) => return Err(e),
        };
        Ok(outcome)
    })
    .map_err(|e| e.to_string())?;
    Ok(fills)
}

// Where a person's divider drag (Tauri `set_split_ratio`) and the LLM's `split.setRatio` land together.
// ★Layout notification only for `Applied`, no tab notification★: announcing an unchanged outcome (`Unchanged` · `TooSmall`) would send the screen a snapshot that did not change. Output routing is unchanged, so no re-sync either (as `focus_slot`).
// ★The returned version is that of the snapshot taken in the same critical section★: re-reading the global counter after releasing the lock could return another write's version, and the screen would wait for a version that is never notified.
// ADR-0227
pub fn set_split_ratio(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    split_id: Uuid,
    ratio: f64,
) -> Result<SplitRatioApplied, String> {
    let (applied, layout) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        let result = mgr
            .set_split_ratio(view_id, split_id, ratio)
            .map_err(|e| e.to_string())?;
        let layout = match result.outcome {
            SplitRatioOutcome::Applied => mgr.snapshot(view_id).ok(),
            SplitRatioOutcome::Unchanged | SplitRatioOutcome::TooSmall => None,
        };
        let version = layout.as_ref().map_or(mgr.version, |snap| snap.version);
        let applied = SplitRatioApplied {
            ratio: result.ratio,
            outcome: result.outcome,
            version,
        };
        (applied, layout)
    };
    notify(events, layout, None);
    Ok(applied)
}

pub fn assign_agent(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    agent_id: String,
) -> Result<(), String> {
    slot_write_by_id(state, subs, events, view_id, slot_id, |mgr, view, slot| {
        mgr.assign_agent(view, slot, agent_id)
    })
}

/// [`assign_agent`] for a slot the page looked at some time before (picked from its last picture, or asked about): refused, with nothing changed, when a
/// plain terminal took the slot meanwhile. `let_go` = the one that may go: it stood there at that look.
// ADR-0603
pub fn assign_agent_beside_terminals(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    agent_id: String,
    let_go: Option<TerminalId>,
) -> Result<(), String> {
    slot_write_by_id(state, subs, events, view_id, slot_id, |mgr, view, slot| {
        mgr.assign_agent_beside_terminals(view, slot, agent_id, let_go)
    })
}

/// The target edition of [`assign_agent`]. It does not check that the agent exists in the daemon (the caller's job). (TRD S28 §7)
pub fn assign_agent_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    agent_id: String,
) -> Result<Wrote<()>, TargetError> {
    slot_write_at(state, subs, events, target, |mgr, view, slot| {
        mgr.assign_agent(view, slot, agent_id)
    })
}

// ADR-0462: a settings slot is checked here (`SlotContent::check_write`), before the lock, for the Tauri write and the bus one alike.
fn content_write(
    content: SlotContent,
) -> Result<impl FnOnce(&mut ViewManager, ViewId, Uuid) -> Result<(), LayoutError>, String> {
    content.check_write()?;
    Ok(move |mgr: &mut ViewManager, view, slot| mgr.set_slot_content(view, slot, content))
}

pub fn set_slot_content(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    content: SlotContent,
) -> Result<(), String> {
    let write = content_write(content)?;
    slot_write_by_id(state, subs, events, view_id, slot_id, write)
}

/// The target edition of [`set_slot_content`].
pub fn set_slot_content_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    content: SlotContent,
) -> Result<Wrote<()>, TargetError> {
    let write = content_write(content).map_err(TargetError::Apply)?;
    slot_write_at(state, subs, events, target, write)
}

// ★Reading the current value and writing it happen in one lock★: merging with a value the caller read earlier would overwrite another toggle that came in between.
fn usage_write(
    show_claude: Option<bool>,
    show_codex: Option<bool>,
) -> impl FnOnce(&mut ViewManager, ViewId, Uuid) -> Result<(), LayoutError> {
    move |mgr, view, slot| {
        let (claude_now, codex_now) = match mgr.slot_content(view, slot)? {
            SlotContent::Usage {
                show_claude,
                show_codex,
            } => (show_claude, show_codex),
            _ => (true, true),
        };
        let content = SlotContent::Usage {
            show_claude: show_claude.unwrap_or(claude_now),
            show_codex: show_codex.unwrap_or(codex_now),
        };
        mgr.set_slot_content(view, slot, content)
    }
}

/// Makes a slot a usage view; a missing field (`None`) is the current value if the slot is already `Usage`, otherwise `true`.
pub fn set_usage_slot(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    show_claude: Option<bool>,
    show_codex: Option<bool>,
) -> Result<(), String> {
    let write = usage_write(show_claude, show_codex);
    slot_write_by_id(state, subs, events, view_id, slot_id, write)
}

/// The target edition of [`set_usage_slot`].
pub fn set_usage_slot_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    show_claude: Option<bool>,
    show_codex: Option<bool>,
) -> Result<Wrote<()>, TargetError> {
    let write = usage_write(show_claude, show_codex);
    slot_write_at(state, subs, events, target, write)
}

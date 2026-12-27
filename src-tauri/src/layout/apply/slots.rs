use uuid::Uuid;

use super::notices::{notify, owner_tabs};
use super::ports::{LayoutEvents, SubscriptionSync, WindowTabsPayload};
use super::target_write::{applied, locate_slot, lock_for, TargetError, Wrote};
use crate::layout::manager::{SlotFocusOutcome, ViewManager};
use crate::layout::rows;
use crate::layout::target::{Located, Target};
use crate::layout::types::{
    SlotContent, SplitDir, SplitRatioApplied, SplitRatioOutcome, ViewSnapshot,
};
use crate::layout::LayoutState;

pub fn split_slot(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    dir: SplitDir,
) -> Result<Uuid, String> {
    let (new_id, layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        let new_id = mgr
            .split_slot(view_id, slot_id, dir)
            .map_err(|e| e.to_string())?;
        let layout = mgr.snapshot(view_id).ok();
        let tabs = owner_tabs(&mgr, view_id);
        subs.resync(&mgr);
        (new_id, layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(new_id)
}

pub fn close_slot(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<(), String> {
    let (layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        mgr.close_slot(view_id, slot_id)
            .map_err(|e| e.to_string())?;
        let layout = mgr.snapshot(view_id).ok();
        let tabs = owner_tabs(&mgr, view_id);
        subs.resync(&mgr);
        (layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(())
}

// ★Routing unchanged → no re-sync (so no `SubscriptionSync`)★: moving focus does not change which slot sees which agent (= output routing).
// The slot that already has the focus notifies nothing (as `set_split_ratio` for `Unchanged`).
// ADR-0066
pub fn focus_slot(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
) -> Result<(), String> {
    let (layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        match mgr
            .set_focused_slot(view_id, slot_id)
            .map_err(|e| e.to_string())?
        {
            SlotFocusOutcome::Applied => focus_notice(&mgr, view_id),
            SlotFocusOutcome::Unchanged => (None, None),
        }
    };
    notify(events, layout, tabs);
    Ok(())
}

// What a focus that moved announces. ★Do not drop the tab notification★: the visible name of an auto-named tab is decided by the focus slot, so moving focus changes the tab bar name and the OS window title. (TRD S26-window-chrome §4-2 · §2-4 ②)
fn focus_notice(
    mgr: &ViewManager,
    view_id: Uuid,
) -> (Option<ViewSnapshot>, Option<WindowTabsPayload>) {
    (mgr.snapshot(view_id).ok(), owner_tabs(mgr, view_id))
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
    let (layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        mgr.assign_agent(view_id, slot_id, agent_id)
            .map_err(|e| e.to_string())?;
        let layout = mgr.snapshot(view_id).ok();
        let tabs = owner_tabs(&mgr, view_id);
        subs.resync(&mgr);
        (layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(())
}

// ADR-0462: the Tauri write of a settings slot is checked here (`SlotContent::check_write`), as the bus one in [`set_slot_content_at`].
pub fn set_slot_content(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    content: SlotContent,
) -> Result<(), String> {
    content.check_write()?;
    let (layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        mgr.set_slot_content(view_id, slot_id, content)
            .map_err(|e| e.to_string())?;
        let layout = mgr.snapshot(view_id).ok();
        let tabs = owner_tabs(&mgr, view_id);
        subs.resync(&mgr);
        (layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(())
}

/// Makes a slot a usage view; a missing field (`None`) is the current value if the slot is already `Usage`, otherwise `true`. ★Reading the current value and writing it happen in one lock★: merging with a value the caller read earlier would overwrite another toggle that came in between.
pub fn set_usage_slot(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    slot_id: Uuid,
    show_claude: Option<bool>,
    show_codex: Option<bool>,
) -> Result<(), String> {
    let (layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        let (claude_now, codex_now) = match mgr
            .slot_content(view_id, slot_id)
            .map_err(|e| e.to_string())?
        {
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
        mgr.set_slot_content(view_id, slot_id, content)
            .map_err(|e| e.to_string())?;
        let layout = mgr.snapshot(view_id).ok();
        let tabs = owner_tabs(&mgr, view_id);
        subs.resync(&mgr);
        (layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(())
}

// One area write of tab `at.view` inside the very lock that resolved one target: re-sync, that tab's layout, that window's tab list and that tab's layout rows are in the same lock; the notification is outside the lock (same order as the id edition).
fn slot_write_at<T>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    act: impl FnOnce(&mut ViewManager, &Located, Uuid) -> Result<T, TargetError>,
) -> Result<Wrote<T>, TargetError> {
    let (wrote, layout, tabs) = {
        let mut mgr = lock_for(state)?;
        let (at, slot) = locate_slot(&mgr, target)?;
        let out = act(&mut mgr, &at, slot)?;
        let layout = mgr.snapshot(at.view).ok();
        let tabs = owner_tabs(&mgr, at.view);
        subs.resync(&mgr);
        let rows = rows::rows_of_views(&mgr, &[at.view]);
        (Wrote { at, out, rows }, layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(wrote)
}

/// The target edition of [`focus_slot`] (rows = that tab's areas with the focus on the target, also when it was there already and nothing is notified).
// ADR-0066 · ADR-0307
pub fn focus_slot_at(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    target: &Target,
) -> Result<Wrote<()>, TargetError> {
    let (wrote, (layout, tabs)) = {
        let mut mgr = lock_for(state)?;
        let (at, slot) = locate_slot(&mgr, target)?;
        let notice = match mgr.set_focused_slot(at.view, slot).map_err(applied)? {
            SlotFocusOutcome::Applied => focus_notice(&mgr, at.view),
            SlotFocusOutcome::Unchanged => (None, None),
        };
        let rows = rows::rows_of_views(&mgr, &[at.view]);
        (Wrote { at, out: (), rows }, notice)
    };
    notify(events, layout, tabs);
    Ok(wrote)
}

/// The target edition of [`close_slot`] (rows = that tab's remaining areas).
pub fn close_slot_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
) -> Result<Wrote<()>, TargetError> {
    slot_write_at(state, subs, events, target, |mgr, at, slot| {
        mgr.close_slot(at.view, slot).map_err(applied)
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
    slot_write_at(state, subs, events, target, |mgr, at, slot| {
        mgr.split_slot(at.view, slot, dir).map_err(applied)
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
    slot_write_at(state, subs, events, target, |mgr, at, slot| {
        mgr.assign_agent(at.view, slot, agent_id).map_err(applied)
    })
}

/// The target edition of [`set_slot_content`] (the same write check).
pub fn set_slot_content_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    content: SlotContent,
) -> Result<Wrote<()>, TargetError> {
    content.check_write().map_err(TargetError::Apply)?;
    slot_write_at(state, subs, events, target, |mgr, at, slot| {
        mgr.set_slot_content(at.view, slot, content)
            .map_err(applied)
    })
}

/// The target edition of [`set_usage_slot`]; reading the current value of a missing field and writing share one lock.
pub fn set_usage_slot_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    target: &Target,
    show_claude: Option<bool>,
    show_codex: Option<bool>,
) -> Result<Wrote<()>, TargetError> {
    slot_write_at(state, subs, events, target, |mgr, at, slot| {
        let (claude_now, codex_now) = match mgr.slot_content(at.view, slot).map_err(applied)? {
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
        mgr.set_slot_content(at.view, slot, content)
            .map_err(applied)
    })
}

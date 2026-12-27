use uuid::Uuid;

use super::notices::{announce, notify, owner_tabs, tabs_payload};
use super::ports::{LayoutEvents, SubscriptionSync, WindowHost, WindowTabsPayload};
use super::target_write::{applied, lock_for, TargetError, Wrote};
use crate::layout::manager::{CloseTabOutcome, ViewId, ViewManager, WindowLabel};
use crate::layout::rows;
use crate::layout::target::{locate, Located, Target};
use crate::layout::types::ViewSnapshot;
use crate::layout::LayoutState;
use crate::ui_text::Lang;

// ── Writes ─────────────────────────────────────────────────────────────────────

pub fn create_tab(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    window: &str,
    name: Option<String>,
) -> Result<Uuid, String> {
    let (id, layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        let id = mgr.create_tab(window, name).map_err(|e| e.to_string())?;
        let layout = mgr.snapshot(id).ok();
        let tabs = tabs_payload(&mgr, window);
        subs.resync(&mgr);
        (id, layout, tabs)
    }; // ← lock dropped
    notify(events, layout, tabs);
    Ok(id)
}

// keep-alive keeps the exposed set unchanged (only the active mark changes), but by contract it is re-synced.
pub fn switch_tab(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    window: &str,
    view: Uuid,
) -> Result<(), String> {
    let (layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        mgr.switch_tab(window, view).map_err(|e| e.to_string())?;
        let layout = mgr.snapshot(view).ok();
        let tabs = tabs_payload(&mgr, window);
        subs.resync(&mgr);
        (layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(())
}

/// [`switch_tab`] only when that window's active tab is `expect`: `true` if it switched (notification and re-sync as `switch_tab`); if the active tab differs, `false` and nothing in the model, subscriptions or notifications is touched. Errors (window not found · a `view` that is not that window's tab) are as `switch_tab`.
///
/// A web → shell command only for restoring the original selection after a tab drag, so the restore does not overwrite a tab the user or LLM chose before it arrived. Not in the LLM bus table (the LLM uses `tab.switch`). (TRD S21-slot-docking §4-6; TRD §3-6)
pub fn switch_tab_if(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    window: &str,
    view: Uuid,
    expect: Uuid,
) -> Result<bool, String> {
    let (layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        if !mgr
            .switch_tab_if(window, view, expect)
            .map_err(|e| e.to_string())?
        {
            drop(mgr);
            tracing::debug!(
                window,
                view = %view,
                expect = %expect,
                "switch_tab_if: the active tab is not expect; not switching"
            );
            return Ok(false);
        }
        let layout = mgr.snapshot(view).ok();
        let tabs = tabs_payload(&mgr, window);
        subs.resync(&mgr);
        (layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(true)
}

// ★Closing the OS window when the last tab's close makes the window vanish is single-sourced here (§5-2)★: `close_tab` already erased the `windows` entry. The later Destroyed event cleans the registry/Channel remains; no separate `view:closed` is fired to the frontend (avoids double firing).
pub fn close_tab(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    window: &str,
    view: Uuid,
) -> Result<(), String> {
    let (outcome, layout, tabs) = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        let outcome = mgr.close_tab(window, view).map_err(|e| e.to_string())?;
        let (layout, tabs) = match outcome {
            CloseTabOutcome::Stayed => {
                let active = mgr.list_tabs(window).ok().map(|s| s.active);
                let layout = active.and_then(|a| mgr.snapshot(a).ok());
                (layout, tabs_payload(&mgr, window))
            }
            CloseTabOutcome::WindowClosed => (None, None),
        };
        subs.resync(&mgr);
        (outcome, layout, tabs)
    };

    match outcome {
        CloseTabOutcome::Stayed => notify(events, layout, tabs),
        CloseTabOutcome::WindowClosed => host.close(window),
    }
    Ok(())
}

// ★Tab notification only★: the name lives only in `ViewMeta.name` (the tab payload), not in `ViewSnapshot`, so no layout snapshot is fired; rename changes neither output routing nor the layout tree, so no re-sync.
// ADR-0057
pub fn rename_tab(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    view_id: Uuid,
    name: String,
) -> Result<(), String> {
    let tabs = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        mgr.rename_tab(view_id, name).map_err(|e| e.to_string())?;
        owner_tabs(&mgr, view_id)
    };
    announce(events, None::<&ViewSnapshot>, tabs.as_ref());
    Ok(())
}

/// Overwrites the daemon agent list names `names` (agent id, display name) into the name ledger and notifies, at a new version, only the windows whose auto-named tab's visible name actually changed. If no tab changed, the version stays and nothing is emitted. The name is used as the daemon made it (uniquifying · canonicalizing are the daemon's).
// ★Tab notification only★ (the name is only in the tab payload, as `rename_tab`; routing and tree unchanged).
// ADR-0301 — tab name · OS title (TRD S26-window-chrome §2-4 ② · §4-3)
pub fn agent_names_updated(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    names: &[(String, String)],
) -> Result<(), String> {
    announce_renamed_windows(state, events, |mgr| mgr.update_agent_names(names))
}

/// Hands out the number of one `agent.list` ask ([`ViewManager::ask_agent_roster`]) — the daemon connection takes it when it sends the ask.
/// `new_link` = the first ask of a new daemon link: the live set is forgotten first ([`ViewManager::forget_live_agents`]), under the same lock.
pub fn ask_agent_roster(state: &LayoutState, new_link: bool) -> Result<u64, String> {
    let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
    if new_link {
        mgr.forget_live_agents();
    }
    Ok(mgr.ask_agent_roster())
}

/// Applies the `agent.list` answer to ask `ask` to the name ledger ([`ViewManager::update_roster_names`]) and announces the windows whose automatic tab name changed (same shape as [`agent_names_updated`]).
pub fn agent_roster_answered(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    ask: u64,
    names: &[(String, String)],
) -> Result<(), String> {
    announce_renamed_windows(state, events, |mgr| mgr.update_roster_names(ask, names))
}

/// Makes automatic tab names (and so OS window titles) in `lang` and announces, at a new version, only the windows where an automatic tab's visible name actually changed (same shape as [`agent_names_updated`]). Nothing changed (same language, or only named tabs) = no bump, no notification. Not [`sync_titles`]: that does not bump, so the web and the OS title would drop the payload as not newer.
// ★Tab notifications only★, like `agent_names_updated`.
// ADR-0373
pub fn language_changed(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    lang: Lang,
) -> Result<(), String> {
    announce_renamed_windows(state, events, |mgr| mgr.set_language(lang))
}

// Under the layout lock `rename` changes what automatic tab names are made of and returns the windows whose name changed (the manager already bumped their version); their tab lists are announced after the lock is dropped.
fn announce_renamed_windows(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    rename: impl FnOnce(&mut ViewManager) -> Vec<WindowLabel>,
) -> Result<(), String> {
    let tabs: Vec<WindowTabsPayload> = {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        rename(&mut mgr)
            .iter()
            .filter_map(|label| tabs_payload(&mgr, label))
            .collect()
    }; // ← the lock is dropped here
    announce(events, None::<&ViewSnapshot>, &tabs);
    Ok(())
}

/// The target edition of [`switch_tab`]: makes the tab holding `target` the visible tab of its window. If `window` is given it must be a tab of that window (otherwise the same error as [`switch_tab`]). Returns the resolved place.
pub fn switch_tab_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    window: Option<&str>,
    target: &Target,
) -> Result<Located, TargetError> {
    let (at, layout, tabs) = {
        let mut mgr = lock_for(state)?;
        let at = locate(&mgr, target)?;
        let window = window.unwrap_or(&at.window).to_string();
        mgr.switch_tab(&window, at.view).map_err(applied)?;
        let layout = mgr.snapshot(at.view).ok();
        let tabs = tabs_payload(&mgr, &window);
        subs.resync(&mgr);
        (at, layout, tabs)
    };
    notify(events, layout, tabs);
    Ok(at)
}

/// The target edition of [`close_tab`]; `window` as [`switch_tab_at`]. `out` = the tab now visible in that window (`None` if the window closed along with it) · `rows` = that tab's layout rows (empty if the window closed).
pub fn close_tab_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    window: Option<&str>,
    target: &Target,
) -> Result<Wrote<Option<ViewId>>, TargetError> {
    let (at, window, outcome, shown, layout, tabs, rows) = {
        let mut mgr = lock_for(state)?;
        let at = locate(&mgr, target)?;
        let window = window.unwrap_or(&at.window).to_string();
        let outcome = mgr.close_tab(&window, at.view).map_err(applied)?;
        let (shown, layout, tabs) = match outcome {
            CloseTabOutcome::Stayed => {
                let shown = mgr.list_tabs(&window).ok().map(|s| s.active);
                let layout = shown.and_then(|a| mgr.snapshot(a).ok());
                (shown, layout, tabs_payload(&mgr, &window))
            }
            CloseTabOutcome::WindowClosed => (None, None, None),
        };
        subs.resync(&mgr);
        let rows = shown
            .map(|view| rows::rows_of_views(&mgr, &[view]))
            .unwrap_or_default();
        (at, window, outcome, shown, layout, tabs, rows)
    };
    match outcome {
        CloseTabOutcome::Stayed => notify(events, layout, tabs),
        CloseTabOutcome::WindowClosed => host.close(&window),
    }
    Ok(Wrote {
        at,
        out: shown,
        rows,
    })
}

/// The target edition of [`rename_tab`]. Returns the resolved place.
pub fn rename_tab_at(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    target: &Target,
    name: String,
) -> Result<Located, TargetError> {
    let (at, tabs) = {
        let mut mgr = lock_for(state)?;
        let at = locate(&mgr, target)?;
        mgr.rename_tab(at.view, name).map_err(applied)?;
        let tabs = owner_tabs(&mgr, at.view);
        (at, tabs)
    };
    announce(events, None::<&ViewSnapshot>, tabs.as_ref());
    Ok(at)
}

// ── Boot title ────────────────────────────────────────────────────────────────

/// Notifies once, at the current version, the tab list of every window of the model — the part that first applies the OS window title after the boot has built all windows
/// (TRD S26-window-chrome §4-4 ③). It does not change the model so it does not raise the version — a window the web already pulled has the same version, so that notification
/// is discarded (version guard).
pub fn sync_titles(state: &LayoutState, events: &dyn LayoutEvents) -> Result<(), String> {
    let tabs: Vec<WindowTabsPayload> = {
        let mgr = state.0.lock().map_err(|e| e.to_string())?;
        mgr.list_windows()
            .iter()
            .filter_map(|label| tabs_payload(&mgr, label))
            .collect()
    };
    announce(events, None::<&ViewSnapshot>, &tabs);
    Ok(())
}

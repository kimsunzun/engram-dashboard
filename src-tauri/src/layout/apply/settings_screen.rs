use std::fmt::Display;

use uuid::Uuid;

use super::notices::{notify, tabs_payload};
use super::ports::{LabelSource, LayoutEvents, SubscriptionSync, WindowHost, WindowTabsPayload};
use super::windows::{
    new_window_label, settle_new_window, withdraw_new_window, FirstZoom, NewWindow,
};
use crate::layout::manager::{ViewId, ViewManager, WindowLabel, MAIN_WINDOW_LABEL};
use crate::layout::rows::{self, LayoutRow};
use crate::layout::target;
use crate::layout::tree;
use crate::layout::types::{SettingsTabId, SlotContent, ViewSnapshot};
use crate::layout::window_ctl::{WindowAction, WindowControl};
use crate::layout::LayoutState;

/// What [`open_settings`] showed — `window` = the identity of the window holding the settings slot (as a new window's answer),
/// `view` · `slot` = its tab and slot, `reused` = an existing settings slot was shown, `pending` = that reused slot's window was
/// waiting for its first paint, so the raise did nothing (the first-paint gate shows it soon — `window_ctl::Applied::pending`; always
/// false for a new window), `rows` = that tab's layout rows taken under the lock that wrote it.
// ADR-0462
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsOpened {
    pub window: NewWindow,
    pub view: ViewId,
    pub slot: Uuid,
    pub reused: bool,
    pub pending: bool,
    pub rows: Vec<LayoutRow>,
}

/// Why [`open_settings`] did not answer [`SettingsOpened`]. `UnknownTab` and a refusal before any change (no UI, the window
/// could not be built) change nothing.
// ADR-0462
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OpenSettingsError {
    /// Not an openable tab — the text lists the ones there are.
    #[error("{0}")]
    UnknownTab(String),
    #[error("{0}")]
    NotApplied(String),
    /// The settings tab is written and shown, but its window could not be brought forward — the change stands, so this is not
    /// a refusal; the text names the window.
    #[error("{0}")]
    NotRaised(String),
}

/// Opens the settings screen on `tab` — the one path of the ⚙ button and the bus `settings.open`.
/// - An unknown tab is refused first, then a missing UI (ADR-0447) — both before either path below, so nothing is written, no tab
///   is activated and no window is opened.
/// - ★One settings slot★: the first one found (window number order, so main first → tab order → tree preorder) is reused — its tab
///   set (`None` keeps the one it shows), its layout tab made the visible one, its window brought forward (`WindowAction::Raise`,
///   which never takes the foreground from another app). Only when there is none does a new pop-out open with one tab holding one
///   settings slot (`None` = [`SettingsTabId::DEFAULT`]); a host that opens no window gets that tab in main instead.
/// - If another call made a settings slot while this one was building its window, the insert lock finds it: that slot is shown
///   and this call's new window goes back (`withdraw_new_window`) — two calls of this function never open two settings slots.
// ADR-0462 · ADR-0447 · ADR-0558
pub fn open_settings(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    control: &dyn WindowControl,
    tab: Option<&str>,
) -> Result<SettingsOpened, OpenSettingsError> {
    let tab = tab
        .map(SettingsTabId::parse)
        .transpose()
        .map_err(OpenSettingsError::UnknownTab)?;
    host.require_ui().map_err(OpenSettingsError::NotApplied)?;
    let can_open = host.can_open();
    let in_a_window = {
        let mut mgr = settings_lock(state)?;
        match settings_slot(&mgr) {
            Some(place) => Some(show_settings(&mut mgr, subs, place, tab)?),
            None if can_open => None,
            None => {
                let view = mgr
                    .create_tab(MAIN_WINDOW_LABEL, None)
                    .map_err(settings_not_applied)?;
                Some(fill_settings(&mut mgr, subs, MAIN_WINDOW_LABEL, view, tab)?)
            }
        }
    };
    if let Some(shown) = in_a_window {
        notify(events, shown.layout, shown.tabs);
        return bring_settings_forward(control, shown.opened);
    }
    open_settings_popout(state, subs, events, host, labels, control, tab)
}

// A settings slot shown under the lock and the notices to send once it is released.
struct ShownSettings {
    opened: SettingsOpened,
    layout: Option<ViewSnapshot>,
    tabs: Option<WindowTabsPayload>,
}

fn settings_not_applied(e: impl Display) -> OpenSettingsError {
    OpenSettingsError::NotApplied(e.to_string())
}

fn settings_lock(
    state: &LayoutState,
) -> Result<std::sync::MutexGuard<'_, ViewManager>, OpenSettingsError> {
    state
        .0
        .lock()
        .map_err(|e| OpenSettingsError::NotApplied(e.to_string()))
}

// The first settings slot — window number order (main = 1), then tab order, then tree preorder.
fn settings_slot(mgr: &ViewManager) -> Option<(WindowLabel, ViewId, Uuid)> {
    target::windows_in_order(mgr)
        .into_iter()
        .find_map(|(label, window)| {
            target::tabs_of(mgr, window).find_map(|(_, view)| {
                tree::slot_ids(&view.layout)
                    .into_iter()
                    .find(|slot| {
                        matches!(
                            tree::find_slot(&view.layout, *slot),
                            Some(SlotContent::Settings { .. })
                        )
                    })
                    .map(|slot| (label.clone(), view.id, slot))
            })
        })
}

// Under the lock: sets the slot's tab (if one was asked and it differs) and makes its tab the window's visible one, with every slot of it shown.
fn show_settings(
    mgr: &mut ViewManager,
    subs: &dyn SubscriptionSync,
    (label, view, slot): (WindowLabel, ViewId, Uuid),
    tab: Option<SettingsTabId>,
) -> Result<ShownSettings, OpenSettingsError> {
    let not_applied = settings_not_applied;
    if let Some(tab) = tab {
        let content = SlotContent::Settings {
            tab: tab.id().to_string(),
        };
        if mgr.slot_content(view, slot).map_err(not_applied)? != content {
            mgr.set_slot_content(view, slot, content)
                .map_err(not_applied)?;
        }
    }
    if mgr.list_tabs(&label).map_err(not_applied)?.active != view {
        mgr.switch_tab(&label, view).map_err(not_applied)?;
    }
    // ADR-0574: a settings slot never fills its tab, and when it already shows what was asked no write above ends another slot's expansion.
    mgr.collapse(view).map_err(not_applied)?;
    subs.resync(mgr);
    let window = NewWindow::in_model(mgr, &label)
        .ok_or_else(|| OpenSettingsError::NotApplied(format!("window not found: {label}")))?;
    Ok(ShownSettings {
        opened: SettingsOpened {
            window,
            view,
            slot,
            reused: true,
            pending: false,
            rows: rows::rows_of_views(mgr, &[view]),
        },
        layout: mgr.snapshot(view).ok(),
        tabs: tabs_payload(mgr, &label),
    })
}

// Under the lock: puts the settings slot into `view`, the new and empty tab of window `label`.
fn fill_settings(
    mgr: &mut ViewManager,
    subs: &dyn SubscriptionSync,
    label: &str,
    view: ViewId,
    tab: Option<SettingsTabId>,
) -> Result<ShownSettings, OpenSettingsError> {
    let not_applied = settings_not_applied;
    let slot = tree::first_slot_id(&mgr.snapshot(view).map_err(not_applied)?.layout);
    let content = SlotContent::Settings {
        tab: tab.unwrap_or(SettingsTabId::DEFAULT).id().to_string(),
    };
    mgr.set_slot_content(view, slot, content)
        .map_err(not_applied)?;
    subs.resync(mgr);
    let window = NewWindow::in_model(mgr, label)
        .ok_or_else(|| OpenSettingsError::NotApplied(format!("window not found: {label}")))?;
    Ok(ShownSettings {
        opened: SettingsOpened {
            window,
            view,
            slot,
            reused: false,
            pending: false,
            rows: rows::rows_of_views(mgr, &[view]),
        },
        layout: mgr.snapshot(view).ok(),
        tabs: tabs_payload(mgr, label),
    })
}

fn bring_settings_forward(
    control: &dyn WindowControl,
    opened: SettingsOpened,
) -> Result<SettingsOpened, OpenSettingsError> {
    match control.apply(&opened.window.window, WindowAction::Raise) {
        Ok(applied) => Ok(SettingsOpened {
            pending: applied.pending,
            ..opened
        }),
        Err(e) => Err(OpenSettingsError::NotRaised(format!(
            "the settings tab is shown in window {}, but that window could not be brought forward: {e}",
            opened.window.number
        ))),
    }
}

// The new pop-out path of [`open_settings`] — the same order as `create_window` (open the OS window, then insert under the lock;
// a refused insert gives the window back).
fn open_settings_popout(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    control: &dyn WindowControl,
    tab: Option<SettingsTabId>,
) -> Result<SettingsOpened, OpenSettingsError> {
    let zoom = FirstZoom::default_of(&*settings_lock(state)?);
    let (label, claim) = new_window_label(host, labels).map_err(OpenSettingsError::NotApplied)?;
    host.open(&label, zoom.level)
        .map_err(OpenSettingsError::NotApplied)?;
    let inserted = settings_lock(state).and_then(|mut mgr| {
        if let Some(place) = settings_slot(&mgr) {
            return show_settings(&mut mgr, subs, place, tab).map(|shown| (shown, None));
        }
        let view = mgr.create_window(&label).map_err(settings_not_applied)?;
        let rezoom = zoom.enter(&mut mgr, &label);
        fill_settings(&mut mgr, subs, &label, view, tab).map(|shown| (shown, Some(rezoom)))
    });
    // `None` = another call's settings slot is shown and the new window is not needed.
    match inserted {
        Err(e) => {
            withdraw_new_window(host, &label, claim.as_ref());
            tracing::warn!(label = %label, "open_settings: could not put the opened window into the model; reaping it — {e}");
            Err(e)
        }
        Ok((shown, None)) => {
            withdraw_new_window(host, &label, claim.as_ref());
            notify(events, shown.layout, shown.tabs);
            bring_settings_forward(control, shown.opened)
        }
        Ok((shown, Some(rezoom))) => {
            notify(events, shown.layout, shown.tabs);
            settle_new_window(host, &label, claim.as_ref(), rezoom);
            tracing::info!(label = %label, "settings slot opened in a new window (open_settings)");
            Ok(shown.opened)
        }
    }
}

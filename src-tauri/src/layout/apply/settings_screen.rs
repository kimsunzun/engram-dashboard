use std::fmt::Display;
use std::sync::Mutex;

use engram_dashboard_base::sync;
use uuid::Uuid;

use super::notices::{notify, tabs_payload};
use super::ports::{LabelSource, LayoutEvents, SubscriptionSync, WindowHost, WindowTabsPayload};
use super::windows::{
    new_window_label, settle_new_window, withdraw_new_window, FirstZoom, NewWindow,
};
use crate::layout::manager::{ViewId, ViewManager, WindowBounds, WindowLabel, MAIN_WINDOW_LABEL};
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
/// - Two calls at once: the second waits for the first's window and shows that. If another command made a settings slot while
///   this one was building its window, the insert lock finds it: that slot is shown and the new window goes back
///   (`withdraw_new_window`).
/// - `from` = the window that asked (`None` = main; the caller takes it from the webview that called, never from the page's
///   arguments): a new settings window opens over it ([`WindowHost::place_over`]). A reused one comes forward where it is; only a
///   settings window whose place is on no monitor any more is placed as a new one ([`place_if_stranded`]).
// ADR-0462 · ADR-0447 · ADR-0558 · ADR-0587
#[allow(clippy::too_many_arguments)]
pub fn open_settings(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    control: &dyn WindowControl,
    from: Option<&str>,
    tab: Option<&str>,
) -> Result<SettingsOpened, OpenSettingsError> {
    let over = from.unwrap_or(MAIN_WINDOW_LABEL);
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
        place_if_stranded(state, host, control, over, &shown.opened.window.window);
        return bring_settings_forward(control, shown.opened);
    }
    open_settings_popout(state, subs, events, host, labels, control, over, tab)
}

// What opening over window `over` takes from the model: its normal place, and the size a new settings window gets.
fn asked_over(mgr: &ViewManager, over: &str) -> (Option<WindowBounds>, (f64, f64)) {
    let normal = mgr.window_attrs(over).ok().and_then(|attrs| attrs.bounds);
    (normal, mgr.new_settings_window_size())
}

// Places settings window `label` as a new one if its place is on no monitor any more. Never one that is maximized, in full screen or minimized: its place in the model is the one from before, and it can well be in sight.
// ADR-0587
fn place_if_stranded(
    state: &LayoutState,
    host: &dyn WindowHost,
    control: &dyn WindowControl,
    over: &str,
    label: &str,
) {
    let asked = {
        let mgr = sync::lock(&state.0);
        let place = mgr
            .window_attrs(label)
            .ok()
            .filter(|attrs| !attrs.maximized && mgr.is_settings_window(label))
            .and_then(|attrs| attrs.bounds);
        place.map(|place| (place, asked_over(&mgr, over)))
    };
    let Some((place, (normal, size))) = asked else {
        return;
    };
    let at_normal_size = control
        .state(label)
        .is_some_and(|os| !os.minimized && !os.maximized && !os.fullscreen);
    if !at_normal_size || host.on_a_monitor(place) {
        return;
    }
    let Some(at) = host.place_over(Some(over), normal, size) else {
        return;
    };
    if let Err(failed) = host.move_window(label, &at) {
        tracing::warn!(label, step = ?failed.step, error = %failed.error, "open_settings: the settings window is on no monitor and could not be moved back");
    }
    host.record_placement(label);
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
#[allow(clippy::too_many_arguments)]
fn open_settings_popout(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    control: &dyn WindowControl,
    over: &str,
    tab: Option<SettingsTabId>,
) -> Result<SettingsOpened, OpenSettingsError> {
    // One at a time, from the look for a settings slot to the insert of a new one: a second press would build and place a window only to give it back. Not the layout lock, and never taken on the main thread — the window build waits for that one (both callers run on the blocking pool).
    static OPENING: Mutex<()> = Mutex::new(());
    let _one_at_a_time = sync::lock(&OPENING);
    let mut shown_meanwhile = None;
    let ((normal, size), zoom) = {
        let mut mgr = settings_lock(state)?;
        if let Some(place) = settings_slot(&mgr) {
            shown_meanwhile = Some(show_settings(&mut mgr, subs, place, tab)?);
        }
        (asked_over(&mgr, over), FirstZoom::default_of(&mgr))
    };
    if let Some(shown) = shown_meanwhile {
        notify(events, shown.layout, shown.tabs);
        return bring_settings_forward(control, shown.opened);
    }
    let (label, claim) = new_window_label(host, labels).map_err(OpenSettingsError::NotApplied)?;
    // ADR-0587: the size does not grow with the default zoom; where the page's minimum does not fit it, the first report of that widens the window (`crate::pc::chrome`).
    let opened = match host.place_over(Some(over), normal, size) {
        Some(at) => host.open_at(&label, &at, true, zoom.level),
        None => host.open(&label, zoom.level),
    };
    opened.map_err(OpenSettingsError::NotApplied)?;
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

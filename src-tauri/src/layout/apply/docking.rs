use std::fmt::Display;

use engram_dashboard_base::sync;
use uuid::Uuid;

use super::notices::{announce, tabs_payload};
use super::ports::{
    LabelSource, LayoutEvents, SubscriptionSync, WindowHost, WindowPlace, WindowTabsPayload,
};
use super::windows::{new_window_label, settle_new_window, withdraw_new_window, NewWindow};
use crate::layout::dock::{DockAnchor, DockSide};
use crate::layout::manager::{
    DockError, DockMove, DockTo, Docked, FocusPolicy, NewWindowPlan, ViewId, ViewManager,
    WindowLabel,
};
use crate::layout::rows::{self, LayoutRow};
use crate::layout::target::{locate, seam_share, LocateError, Target};
use crate::layout::tree;
use crate::layout::types::ViewSnapshot;
use crate::layout::LayoutState;

// ── Docking ─────────────────────────────────────────────────────────────────────

/// A request to move one tab, received by [`dock_tab`]. For `focus` · `mv` see [`ViewManager::dock`].
#[derive(Debug, Clone, PartialEq)]
pub struct DockRequest {
    pub view: ViewId,
    pub to: DockDest,
    pub focus: FocusPolicy,
    pub mv: DockMove,
}

/// Where to move. `Seam` · `TabBar` are the same as the same-named [`DockTo`] variants.
#[derive(Debug, Clone, PartialEq)]
pub enum DockDest {
    Seam {
        target: ViewId,
        anchor: DockAnchor,
        side: DockSide,
        share: f64,
    },
    TabBar {
        window: WindowLabel,
        index: Option<usize>,
        after: Option<ViewId>,
    },
    /// A window holding only that tab; the label is chosen by the apply service. If the source is a pop-out with a single tab, that window is moved to `at` without a new window (reuse). If `at.size` is absent, the new window takes the source pop-out's normal size (the popout default size if the source is main); reuse keeps that window's size.
    NewWindow { at: WindowPlace },
}

/// The outcome of [`dock_tab`] · [`dock_target`].
#[derive(Debug, Clone, PartialEq)]
pub struct DockOutcome {
    /// Whether the model changed; false when dropping on the tab bar of the same window at the same place, and for reuse (only the window moves). (TRD S28 §4-4)
    pub changed: bool,
    /// The resulting tab: `Seam` = the surviving target tab (the moved tab went into it and was erased), otherwise the moved tab.
    pub tab: ViewId,
    /// Tabs whose layout changed or that became newly visible: `tab` first, then the tabs newly visible in the source window (including an empty tab newly set up in main). Just `tab` if nothing changed.
    pub views: Vec<ViewId>,
    pub window: WindowLabel,
    /// The slot ids of the moved tab (tree preorder); unchanged by the move.
    pub slot_ids: Vec<Uuid>,
    /// The source pop-out that became empty and was erased from the model with its OS window closed; `None` on the reuse path.
    pub emptied: Option<WindowLabel>,
    pub main_refilled: Option<ViewId>,
    /// The source window was moved without a new window: the model is unchanged (`version` unchanged, no notification).
    pub reused: bool,
    /// The new window was opened as a prewarmed window handed over by the window port ([`WindowHost::claim_spare`]); always false if `reused`.
    // ADR-0299
    pub prewarmed: bool,
    /// The identity of `window` (as [`NewWindow`]), taken in the lock that makes the outcome: always `Some` for a new window · `Seam` · `TabBar`; for reuse `None` if that window closed while being moved. The outcome is a success even if `None` (everything to move was already moved). (TRD S26-window-chrome §3-2; TRD S28 §4-4)
    pub identity: Option<NewWindow>,
    /// The layout rows of `views`, taken in the **same lock** as `window` · `tab` · `identity` so a command answer is a single moment's picture. Only the target edition ([`dock_target`]) fills it; the id edition ([`dock_tab`]) leaves it empty (the mouse path does not read rows).
    // ADR-0307 (TRD S28)
    pub rows: Vec<LayoutRow>,
}

/// Moves tab `req.view` to `req.to`. On `Err` the model is unchanged, no notification is sent, and a new window opened in between is reaped. The canonical decision · application rules: [`ViewManager::dock`] · [`ViewManager::plan_new_window`].
///
/// - `Seam` · `TabBar`: change in one lock, notify outside the lock, then close the window of the emptied-and-erased source pop-out.
/// - `NewWindow` (new window): open the window first outside the lock, then redo the same decision and attach.
/// - `NewWindow` (reuse): move the source window outside the lock (no model change); it neither re-decides nor reverts.
///
/// ★Do not call `NewWindow` from the main thread or inside a synchronous command★: the new window build deadlocks (same reason `commands::layout::move_slot_to_window` is async). `Seam` · `TabBar` open no window and can be called from any thread (an emptied source window is only closed). (TRD S21-slot-docking §3-2 ④; TRD S21-slot-docking §3-2 ④ · §3-3)
pub fn dock_tab(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    req: DockRequest,
) -> Result<DockOutcome, DockError> {
    let DockRequest {
        view,
        to,
        focus,
        mv,
    } = req;
    let ask = DockAsk {
        focus,
        mv,
        rows: false,
    };
    let (mode, result) = match to {
        DockDest::Seam {
            target,
            anchor,
            side,
            share,
        } => (
            "seam",
            dock_in_place(state, subs, events, host, &ask, |_| {
                Ok::<_, DockError>((
                    view,
                    DockTo::Seam {
                        target,
                        anchor,
                        side,
                        share,
                    },
                ))
            }),
        ),
        DockDest::TabBar {
            window,
            index,
            after,
        } => (
            "tab_bar",
            dock_in_place(state, subs, events, host, &ask, |_| {
                Ok((
                    view,
                    DockTo::TabBar {
                        window,
                        index,
                        after,
                    },
                ))
            }),
        ),
        DockDest::NewWindow { at } => (
            "new_window",
            dock_into_window(
                state,
                subs,
                events,
                host,
                labels,
                &ask,
                at,
                |_| Ok(view),
                |_, _, _| Ok(()),
            ),
        ),
    };
    log_dock(mode, &view, &result);
    result.map(|(out, _)| out)
}

fn log_dock<E: Display>(
    mode: &str,
    subject: &dyn std::fmt::Debug,
    result: &Result<(DockOutcome, DockNotes), E>,
) {
    match result {
        Ok((out, notes)) => tracing::info!(
            view = %notes.view,
            mode = if out.reused { "reuse" } else { mode },
            window = %out.window,
            emptied = out.emptied.as_deref(),
            reused = out.reused,
            main_refilled = out.main_refilled.is_some(),
            changed = notes.unchanged.then_some(false),
            "docking applied"
        ),
        Err(e) => {
            tracing::debug!(view = ?subject, mode, reason = %e, "docking refused — model unchanged")
        }
    }
}

struct DockAsk {
    focus: FocusPolicy,
    mv: DockMove,
    // Whether to put layout rows in the outcome (`DockOutcome::rows`); target edition only.
    rows: bool,
}

impl DockAsk {
    // The layout rows of the outcome, called inside the very lock that makes the outcome; if `views` is empty (nothing changed), the rows of the single `shown`.
    fn rows(&self, mgr: &ViewManager, views: &[ViewId], shown: ViewId) -> Vec<LayoutRow> {
        if !self.rows {
            return Vec::new();
        }
        if views.is_empty() {
            return rows::rows_of_views(mgr, &[shown]);
        }
        rows::rows_of_views(mgr, views)
    }
}

// The end-log part: what is not put in the outcome (`DockOutcome`).
struct DockNotes {
    view: ViewId,
    // Dropping on the tab bar of the same window at the same place — the model is unchanged.
    unchanged: bool,
}

// What is used to pick what to announce from the picture just before `ViewManager::dock`, taken inside the same lock.
struct BeforeDock {
    version: u64,
    source_active: Option<ViewId>,
}

impl BeforeDock {
    fn take(mgr: &ViewManager, view: ViewId) -> Self {
        BeforeDock {
            version: mgr.version,
            source_active: mgr
                .owner_of(view)
                .and_then(|label| mgr.windows.get(label))
                .map(|w| w.active),
        }
    }
}

// The notification a successful `dock` will emit, copied inside the lock. Empty = no change (dropping on the tab bar of the same window at the same place). `views` = the tabs of `layouts`, in that order (it becomes the outcome's `views`).
#[derive(Default)]
struct DockNews {
    views: Vec<ViewId>,
    layouts: Vec<ViewSnapshot>,
    tabs: Vec<WindowTabsPayload>,
}

impl DockNews {
    // `shown` = the tab to be visible at the target: the target tab for `Seam`, otherwise the moved tab.
    // ★If the active tab of the remaining source window changed, that tab's layout is carried too★: the frontend would otherwise get that tab id only in the tab list, with no layout (as `close_tab` carries the remaining window's active layout); this includes the empty tab set up because main's last tab left.
    // ★The tab list is not carried for an emptied-and-erased source★: a webview that receives a 0-tab notification closes its own window.
    fn collect(mgr: &ViewManager, before: &BeforeDock, docked: &Docked, shown: ViewId) -> Self {
        if mgr.version == before.version {
            return DockNews::default();
        }
        let mut views = vec![shown];
        let mut windows = vec![docked.window.as_str()];
        if docked.source_window != docked.window && docked.emptied.is_none() {
            windows.push(&docked.source_window);
            let active = mgr.windows.get(&docked.source_window).map(|w| w.active);
            if let Some(active) = active.filter(|a| Some(*a) != before.source_active && *a != shown)
            {
                views.push(active);
            }
        }
        DockNews {
            layouts: views.iter().filter_map(|v| mgr.snapshot(*v).ok()).collect(),
            views,
            tabs: windows
                .into_iter()
                .filter_map(|label| tabs_payload(mgr, label))
                .collect(),
        }
    }
}

// The outside-the-lock part of a docking that changed the model: notification → closing the OS window of the emptied-and-erased source pop-out (the model erased it first, as `close_tab`). Returns the outcome. `shown` = the resulting tab (`DockNews::collect`).
// ADR-0057
fn finish_docked(
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    docked: Docked,
    news: DockNews,
    identity: Option<NewWindow>,
    shown: ViewId,
    rows: Vec<LayoutRow>,
) -> DockOutcome {
    announce(events, &news.layouts, &news.tabs);
    if let Some(emptied) = &docked.emptied {
        host.close(emptied);
    }
    let changed = !news.views.is_empty();
    DockOutcome {
        changed,
        tab: shown,
        views: if changed { news.views } else { vec![shown] },
        window: docked.window,
        slot_ids: docked.slot_ids,
        emptied: docked.emptied,
        main_refilled: docked.main_refilled,
        reused: false,
        prewarmed: false,
        identity,
        rows,
    }
}

// `Seam` · `TabBar`: target picking · decision · change · snapshot · re-sync are one lock. `pick` picks (the tab to move, the place to move to) inside that lock; the target edition resolves the target there. (TRD S28 §5-2)
fn dock_in_place<E: From<DockError>>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    ask: &DockAsk,
    pick: impl FnOnce(&ViewManager) -> Result<(ViewId, DockTo), E>,
) -> Result<(DockOutcome, DockNotes), E> {
    let (docked, news, identity, view, shown, rows) = {
        let mut mgr = sync::lock(&state.0);
        let (view, to) = pick(&mgr)?;
        let shown = match &to {
            DockTo::Seam { target, .. } => *target,
            _ => view,
        };
        let before = BeforeDock::take(&mgr, view);
        let docked = mgr.dock(view, to, ask.focus, ask.mv.clone())?;
        let news = DockNews::collect(&mgr, &before, &docked, shown);
        if mgr.version != before.version {
            subs.resync(&mgr);
        }
        let identity = NewWindow::in_model(&mgr, &docked.window);
        let rows = ask.rows(&mgr, &news.views, shown);
        (docked, news, identity, view, shown, rows)
    };
    let out = finish_docked(events, host, docked, news, identity, shown, rows);
    let unchanged = !out.changed;
    Ok((out, DockNotes { view, unchanged }))
}

// `NewWindow` phase A (lock): picks the tab to move (`pick`) and whether a new window is needed. `recheck` runs in the phase C lock: whether that tab is still the tab to move; if not, the opened window is reaped with that error (target edition). The third argument = the window that tab should be in (`None` for a new window, where it is removed from the current window when attached; for reuse the reused window; if the tab left it or it closed, the outcome cannot name that window). (TRD S28 §4-3)
fn dock_into_window<E: From<DockError> + Display>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    ask: &DockAsk,
    at: WindowPlace,
    pick: impl FnOnce(&ViewManager) -> Result<ViewId, E>,
    recheck: impl FnOnce(&ViewManager, ViewId, Option<&str>) -> Result<(), E>,
) -> Result<(DockOutcome, DockNotes), E> {
    let (view, plan, zoom_level) = {
        let mgr = sync::lock(&state.0);
        let view = pick(&mgr)?;
        (view, mgr.plan_new_window(view)?, mgr.zoom_level_of(view))
    };
    match plan {
        NewWindowPlan::Reuse { label } => {
            reuse_source_window(state, host, ask, view, label, &at, recheck)
        }
        NewWindowPlan::Create { size } => {
            let place = WindowPlace {
                pos: at.pos,
                size: at.size.or(size),
            };
            let out = open_new_window(
                state, subs, events, host, labels, ask, view, &place, zoom_level, recheck,
            )?;
            Ok((
                out,
                DockNotes {
                    view,
                    unchanged: false,
                },
            ))
        }
    }
}

// New window: phase B (outside the lock) opens the window → phase C (lock) redoes the same decision and attaches. If phase C refuses (the window closed in between and a tombstone stands, or the source tab vanished), the opened window is reaped; the source window was never touched.
// ★A prewarmed window is asked about regardless of `focus`★: even with `Keep` the handed-over window is used, and whether it is activated is written into that handover by `open_at`.
// `zoom_level` = that of the source window when the plan was made (ADR-0578), for the OS window and the model alike.
// ★`recheck` comes before `dock` inside the attaching lock★: if it fails there, only the opened window is reaped, as when `dock` refused.
// ADR-0299 (TRD S21-slot-docking §3-9 I4)
fn open_new_window<E: From<DockError> + Display>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    ask: &DockAsk,
    view: ViewId,
    place: &WindowPlace,
    zoom_level: i8,
    recheck: impl FnOnce(&ViewManager, ViewId, Option<&str>) -> Result<(), E>,
) -> Result<DockOutcome, E> {
    let (label, claim) = new_window_label(host, labels).map_err(DockError::WindowOpen)?;
    let activate = ask.focus == FocusPolicy::Reveal;
    if let Err(e) = host.open_at(&label, place, activate, zoom_level) {
        tracing::warn!(label = %label, "could not open the docking new window — model unchanged: {e}");
        return Err(DockError::WindowOpen(e).into());
    }

    let committed = {
        let mut mgr = sync::lock(&state.0);
        recheck(&mgr, view, None).and_then(|()| {
            let before = BeforeDock::take(&mgr, view);
            mgr.dock(
                view,
                DockTo::NewWindow {
                    label: label.clone(),
                },
                ask.focus,
                ask.mv.clone(),
            )
            .map(|docked| {
                // The window went into the model just above, in this lock.
                let _ = mgr.set_window_zoom(&label, zoom_level);
                let news = DockNews::collect(&mgr, &before, &docked, view);
                let identity = NewWindow::in_model(&mgr, &label);
                subs.resync(&mgr);
                let rows = ask.rows(&mgr, &news.views, view);
                (docked, news, identity, rows)
            })
            .map_err(E::from)
        })
    };
    let (docked, news, identity, rows) = match committed {
        Ok(done) => done,
        Err(e) => {
            withdraw_new_window(host, &label, claim.as_ref());
            tracing::warn!(label = %label, reason = %e, "docking new window — the decision changed before attaching; reaping the opened window");
            return Err(e);
        }
    };
    let out = DockOutcome {
        prewarmed: claim.is_some(),
        ..finish_docked(events, host, docked, news, identity, view, rows)
    };
    settle_new_window(host, &label, claim.as_ref());
    Ok(out)
}

// Reuse: B′ (outside the lock) moves the source window → inside the lock read only what goes in the outcome (model change 0).
//   ★It neither re-decides nor reverts★: if the drop stands, the window stays where it was put. If another path changed the source while moving (added a tab · slot, closed a tab), the model is as that write left it: with tabs grown, the whole window was moved; a closed tab's close reaps the window too.
// `recheck` runs in that reading lock: whether the target is still that tab of window `label`; if not, only the outcome is that error (target edition; the moved window is not reverted, and the target edition is called with the place emptied so nothing was moved). The id edition always passes (if that window closed: `Ok` + `identity: None`). (TRD S21-slot-docking §3-3 · §3-5)
fn reuse_source_window<E: From<DockError>>(
    state: &LayoutState,
    host: &dyn WindowHost,
    ask: &DockAsk,
    view: ViewId,
    label: WindowLabel,
    at: &WindowPlace,
    recheck: impl FnOnce(&ViewManager, ViewId, Option<&str>) -> Result<(), E>,
) -> Result<(DockOutcome, DockNotes), E> {
    if let Err(failed) = host.move_window(&label, at) {
        tracing::warn!(
            label = %label,
            step = ?failed.step,
            "reuse docking — could not move the source window (not reverted): {}",
            failed.error
        );
        return Err(DockError::WindowOpen(format!(
            "moving the window {:?} failed — {}",
            failed.step, failed.error
        ))
        .into());
    }

    let (slot_ids, identity, still, rows) = {
        let mgr = sync::lock(&state.0);
        let slot_ids = mgr
            .views
            .get(&view)
            .map(|v| tree::slot_ids(&v.layout))
            .unwrap_or_default();
        let still = recheck(&mgr, view, Some(&label));
        // The rows of an outcome that will be refused are not taken.
        let rows = if still.is_ok() {
            ask.rows(&mgr, &[view], view)
        } else {
            Vec::new()
        };
        (slot_ids, NewWindow::in_model(&mgr, &label), still, rows)
    };

    // A window that closed in between and is not in the model has no entry to record.
    if identity.is_some() {
        host.record_placement(&label);
    }
    still?;
    Ok((
        DockOutcome {
            changed: false,
            tab: view,
            views: vec![view],
            window: label,
            slot_ids,
            emptied: None,
            main_refilled: None,
            reused: true,
            prewarmed: false,
            identity,
            rows,
        },
        DockNotes {
            view,
            unchanged: false,
        },
    ))
}

// ── Docking — target edition ──────────────────────────────────────────

/// An LLM request to move one tab, received by [`dock_target`]. `tab` = the tab to move (if the target does not pick a tab, the tab holding that target); `focus` · `mv` as [`DockRequest`]. (TRD S28 §4 · §5-2)
#[derive(Debug, Clone, PartialEq)]
pub struct TargetDockRequest {
    pub tab: Target,
    pub to: TargetDest,
    pub focus: FocusPolicy,
    pub mv: DockMove,
}

/// The place to move, stated as a target; each variant matches the same-named [`DockDest`] variant.
#[derive(Debug, Clone, PartialEq)]
pub enum TargetDest {
    /// The `side` side of the area `beside` points at; if `whole`, the outer edge of the whole tab holding that area (`DockAnchor::Outer`; then `beside` may point at a tab). `share` = the attaching side's share, `None` = [`seam_share`].
    Seam {
        beside: Target,
        whole: bool,
        side: DockSide,
        share: Option<f64>,
    },
    TabBar(TabBarSpot),
    NewWindow {
        at: WindowPlace,
    },
}

/// A place in the tab row.
#[derive(Debug, Clone, PartialEq)]
pub enum TabBarSpot {
    /// Place `index` of window `window` (label; `None` = the current window of the tab to move); `index` as [`DockTo::TabBar`].
    At {
        window: Option<WindowLabel>,
        index: Option<usize>,
    },
    /// Right after the tab holding this target (counted in that tab's window, in the list without the source); `SelfTarget` if that tab is the tab to move.
    After(Target),
}

/// The rejection of [`dock_target`] — the model is unchanged. The text is that of the contained error as is.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TargetDockError {
    /// The tab to move (`tab`) could not be resolved.
    #[error("{0}")]
    Subject(LocateError),
    /// The place to move to (`Seam.beside` · `TabBarSpot::After`) could not be resolved.
    #[error("{0}")]
    Dest(LocateError),
    /// `beside` of a non-`whole` `Seam` pointed at a tab, not an area.
    #[error(
        "pointed at a tab, not at the area to attach to — give a target that points at an area, or attach to the whole tab (NotASlot)"
    )]
    NotASlot,
    /// While opening a new window (or moving the window for reuse) between two locks, the target to move became a different tab or vanished. The opened window was reaped and the model is unchanged; a reuse window already moved is not reverted (the place was emptied, so nothing was moved). (TRD S28 §4-3)
    #[error(
        "the tab to move changed while the new window was opening — nothing was moved (Moved)"
    )]
    Moved,
    #[error("{0}")]
    Dock(#[from] DockError),
}

/// The target edition of [`dock_tab`]: resolves the target (the tab to move · the area to attach to · the tab to insert after) inside the very lock that changes it. Thread · notification · reaping rules as [`dock_tab`] (★do not call `NewWindow` from the main thread or inside a synchronous command★).
///
/// - `NewWindow` takes the lock twice; in the second lock (the attaching lock for a new window, the outcome-reading lock for reuse) the target to move is resolved again, and a different tab than at first, or none, is `Moved` (the opened window is reaped for a new window).
/// - If `Seam`'s `share` is absent, [`seam_share`] is computed inside the same lock.
/// - [`DockOutcome::rows`] is taken in the lock that makes the outcome, so window · tab · identity · rows are one moment's picture.
// ADR-0307
pub fn dock_target(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    req: TargetDockRequest,
) -> Result<DockOutcome, TargetDockError> {
    let TargetDockRequest { tab, to, focus, mv } = req;
    let ask = DockAsk {
        focus,
        mv,
        rows: true,
    };
    let subject = |mgr: &ViewManager| locate(mgr, &tab).map_err(TargetDockError::Subject);
    let (mode, result) = match to {
        TargetDest::Seam {
            beside,
            whole,
            side,
            share,
        } => (
            "seam",
            dock_in_place(state, subs, events, host, &ask, |mgr| {
                let source = subject(mgr)?;
                let place = locate(mgr, &beside).map_err(TargetDockError::Dest)?;
                let anchor = if whole {
                    DockAnchor::Outer
                } else {
                    DockAnchor::Slot(place.slot.ok_or(TargetDockError::NotASlot)?)
                };
                let share =
                    share.unwrap_or_else(|| seam_share(mgr, source.view, place.view, anchor, side));
                Ok((
                    source.view,
                    DockTo::Seam {
                        target: place.view,
                        anchor,
                        side,
                        share,
                    },
                ))
            }),
        ),
        TargetDest::TabBar(spot) => (
            "tab_bar",
            dock_in_place(state, subs, events, host, &ask, |mgr| {
                let source = subject(mgr)?;
                let to = match spot {
                    TabBarSpot::At { window, index } => DockTo::TabBar {
                        window: window.unwrap_or(source.window),
                        index,
                        after: None,
                    },
                    TabBarSpot::After(anchor) => {
                        let anchor = locate(mgr, &anchor).map_err(TargetDockError::Dest)?;
                        DockTo::TabBar {
                            window: anchor.window,
                            index: None,
                            after: Some(anchor.view),
                        }
                    }
                };
                Ok((source.view, to))
            }),
        ),
        TargetDest::NewWindow { at } => (
            "new_window",
            dock_into_window(
                state,
                subs,
                events,
                host,
                labels,
                &ask,
                at,
                |mgr| subject(mgr).map(|source| source.view),
                |mgr, view, window| match subject(mgr) {
                    Ok(now) if now.view == view && window.is_none_or(|w| now.window == w) => Ok(()),
                    _ => Err(TargetDockError::Moved),
                },
            ),
        ),
    };
    log_dock(mode, &tab, &result);
    result.map(|(out, _)| out)
}

use std::fmt::Display;

use super::notices::{announce, notify, tabs_payload};
use super::ports::{
    LabelSource, LayoutEvents, SpareClaim, SubscriptionSync, WindowHost, WindowPlace,
    WindowTabsPayload, ONE_WINDOW,
};
use crate::layout::manager::{ViewId, ViewManager, WindowLabel};
use crate::layout::types::ViewSnapshot;
use crate::layout::LayoutState;

// ── The handover part of the four new-window places ─────────────
//
// The four places that open a window with a new label (`create_window` · `move_slot_to_window` · docking new window · `open_window_with`) take the label here before they change the model, so a host that opens no window refuses them with nothing changed (ADR-0558). They ask the window port for a prewarm window first, and if one was handed over carry that claim ticket to the end, either confirm (`committed`) or take back (`release_spare`) exactly once. If the window's open is `Err`, neither is called (the window port already reaped it — `SpareClaim` docs).
// ADR-0299

// The new window's label: the handed-over prewarm window's if any, otherwise a new one from the issuer (TRD S21-slot-docking §3-9). `Err` = this host opens no window.
pub(super) fn new_window_label(
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
) -> Result<(WindowLabel, Option<SpareClaim>), String> {
    // ADR-0558
    if !host.can_open() {
        return Err(ONE_WINDOW.to_owned());
    }
    Ok(match host.claim_spare() {
        Some(claim) => (claim.label.clone(), Some(claim)),
        None => (labels.next_label(), None),
    })
}

// The opened window could not be put into the model: a handed-over prewarm window is taken back and a newly built window is closed. ★Do not reap the handed-over window with `close`★: it always closes, discarding a sound prewarm window and forcing a rebuild (take back only with the claim ticket). (TRD §3-9 I27)
pub(super) fn withdraw_new_window(host: &dyn WindowHost, label: &str, claim: Option<&SpareClaim>) {
    match claim {
        Some(claim) => host.release_spare(claim),
        None => host.close(label),
    }
}

/// The zoom a new window is opened with. A window is opened before it is in the model, and the default zoom can change in between: one that was opened at the default then enters the model at the new default ([`Self::enter`]), as it would have moved had it been there already.
// ADR-0589
#[derive(Clone, Copy)]
pub(super) struct FirstZoom {
    pub(super) level: i8,
    at_default: bool,
}

impl FirstZoom {
    pub(super) fn default_of(mgr: &ViewManager) -> Self {
        Self {
            level: mgr.default_zoom(),
            at_default: true,
        }
    }

    // ADR-0578: a window made from a tab or slot of another starts with that window's zoom.
    pub(super) fn of_window_with(mgr: &ViewManager, view: ViewId) -> Self {
        Self::of_level(mgr, mgr.zoom_level_of(view))
    }

    pub(super) fn of_level(mgr: &ViewManager, level: i8) -> Self {
        Self {
            level,
            at_default: level == mgr.default_zoom(),
        }
    }

    // Called in the lock that put the window into the model (which gave it the default). `true` = its entry has another level than it was opened with ([`settle_new_window`]).
    pub(super) fn enter(self, mgr: &mut ViewManager, label: &str) -> bool {
        if self.at_default {
            return mgr.default_zoom() != self.level;
        }
        // The window went into the model just before.
        let _ = mgr.set_window_zoom(label, self.level);
        false
    }
}

// The new window entry entered the model and was notified: if it is a handed-over window, confirm it, then record the first position (the first `window:frame` comes after the confirm). `rezoom` = the answer of [`FirstZoom::enter`]. (TRD §3-8)
pub(super) fn settle_new_window(
    host: &dyn WindowHost,
    label: &str,
    claim: Option<&SpareClaim>,
    rezoom: bool,
) {
    if let Some(claim) = claim {
        host.committed(claim);
    }
    if rezoom {
        host.apply_zoom(label);
    }
    host.record_placement(label);
}

/// How the window of [`open_window_with`] opens.
pub(super) struct FirstOpen<P> {
    /// Asked once the label is there; `None` = as any other pop-out, activated.
    pub(super) place: P,
    pub(super) activate: bool,
    pub(super) zoom: FirstZoom,
}

/// What a write under the layout lock did, and the notices to send once that lock is released.
pub(super) struct Written<T> {
    pub(super) answer: T,
    pub(super) layout: Option<ViewSnapshot>,
    pub(super) tabs: Option<WindowTabsPayload>,
}

/// How [`open_window_with`] ended.
pub(super) enum Opened<T> {
    New(T),
    /// What was wanted appeared elsewhere during the build; the new window went back.
    Elsewhere(T),
}

/// Opens a pop-out for one screen in its only tab: the label (a claimed prewarmed window's hold stands from there on, so a hide of all windows finds it and
/// cancels it), then the place, then the OS window, then the model under one lock. In that lock `find` looks again for a place that
/// appeared during the build — with one, the new window goes back — and else `fill` writes into `(window, its new empty tab)`. `Err` = no window is left. The
/// caller lets one such call run at a time and has looked itself before. `what` = the caller's name in the log.
// ADR-0587 · ADR-0594
#[allow(clippy::too_many_arguments)]
pub(super) fn open_window_with<T, E: From<String> + Display>(
    state: &LayoutState,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    what: &'static str,
    open: FirstOpen<impl FnOnce() -> Option<WindowPlace>>,
    find: impl FnOnce(&mut ViewManager) -> Result<Option<Written<T>>, E>,
    fill: impl FnOnce(&mut ViewManager, &str, ViewId) -> Result<Written<T>, E>,
) -> Result<Opened<T>, E> {
    let FirstOpen {
        place,
        activate,
        zoom,
    } = open;
    let (label, claim) = new_window_label(host, labels)?;
    match place() {
        Some(at) => host.open_at(&label, &at, activate, zoom.level),
        None => host.open(&label, zoom.level),
    }?;
    let inserted = state
        .0
        .lock()
        .map_err(|e| E::from(e.to_string()))
        .and_then(|mut mgr| {
            if let Some(elsewhere) = find(&mut mgr)? {
                return Ok((elsewhere, None));
            }
            let view = mgr
                .create_window(&label)
                .map_err(|e| E::from(e.to_string()))?;
            let rezoom = zoom.enter(&mut mgr, &label);
            Ok((fill(&mut mgr, &label, view)?, Some(rezoom)))
        });
    match inserted {
        Err(e) => {
            withdraw_new_window(host, &label, claim.as_ref());
            tracing::warn!(label = %label, "{what}: could not put the opened window into the model; reaping it — {e}");
            Err(e)
        }
        Ok((written, None)) => {
            withdraw_new_window(host, &label, claim.as_ref());
            notify(events, written.layout, written.tabs);
            Ok(Opened::Elsewhere(written.answer))
        }
        Ok((written, Some(rezoom))) => {
            notify(events, written.layout, written.tabs);
            settle_new_window(host, &label, claim.as_ref(), rezoom);
            tracing::info!(label = %label, "opened in a new window ({what})");
            Ok(Opened::New(written.answer))
        }
    }
}

/// One newly opened window (or a window that received a tab) — the answer of invoke `create_window`, and the bus `window.create` · `slot.popout` and the docking
/// outcome carry the same three (TRD S26-window-chrome §3-2 · §5-3).
///
/// - `window` = label — valid only within that run.
/// - `window_id` = persisted id (main = `main` · popout = UUID) — the same window across restarts, and the value to pass as the window argument.
/// - `number` = the visible window number (main = 1 · popouts ≥ 2) — closed windows' numbers are reused, so it is not used to point at a window
///   (given as a window argument, it is refused).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct NewWindow {
    pub window: String,
    pub window_id: String,
    pub number: u32,
}

impl NewWindow {
    // The identity fields of the tab list payload, from what was captured inside the lock that inserted it.
    pub(super) fn of(tabs: &WindowTabsPayload) -> Self {
        NewWindow {
            window: tabs.label.clone(),
            window_id: tabs.window_id.clone(),
            number: tabs.number,
        }
    }

    // The identity of window `label` read directly from the window entry, without capturing the tab list payload; `None` if not in the model.
    pub(super) fn in_model(mgr: &ViewManager, label: &str) -> Option<Self> {
        mgr.windows.get(label).map(|w| NewWindow {
            window: label.to_string(),
            window_id: w.window_id.clone(),
            number: w.number,
        })
    }
}

// Builds the answer from the tab list captured inside the lock that inserted the window (or gave it the tab). It was inserted inside that lock so the list always exists; if not, only the answer is emitted as a failure (insertion and notice already happened).
pub(super) fn window_answer(
    label: &str,
    tabs: Option<&WindowTabsPayload>,
) -> Result<NewWindow, String> {
    tabs.map(NewWindow::of).ok_or_else(|| {
        tracing::warn!(
            label,
            "new window answer — the inserted window has no tab list"
        );
        format!(
            "window not found: {label} — could not read that window's tab list after inserting it"
        )
    })
}

// An empty new window (1 empty tab) + an OS window. On success: the new window's label · persisted id · number.
//
// ★Window count cap proximity log (ADR-0056 · §4-2)★: approaching the visible slot cap (≤16) is only logged, not a hard block (an exceeding layout = frontend onContextLoss → DOM graceful degrade + ADR-0056 review trigger).
//
// ★Notifies the tab list of the inserted new window★: the web pulls and draws on mount (§3-3), but the OS window title is applied only through this notice (TRD S26-window-chrome §2-4 ② · §4-4). Confirm · first position record follow the notice (same order as the other new-window places).
//
// ★Inserts into the model after opening the OS window★ (same order as `move_slot_to_window` · docking new window — TRD S21-slot-docking §3-9 「order per position」). If the window closes between opening and inserting (close request · `Destroyed`), that cleanup tombstones the label, the insert is rejected as `WindowClosed`, and the opened window is reaped (no-op if already closed).
// ADR-0299 (TRD S26-window-chrome §5-3)
pub fn create_window(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
) -> Result<NewWindow, String> {
    let zoom = FirstZoom::default_of(&*state.0.lock().map_err(|e| e.to_string())?);
    let (label, claim) = new_window_label(host, labels)?;
    host.open(&label, zoom.level)?;

    let inserted = state
        .0
        .lock()
        .map_err(|e| e.to_string())
        .and_then(|mut mgr| {
            mgr.create_window(&label).map_err(|e| e.to_string())?;
            let rezoom = zoom.enter(&mut mgr, &label);
            subs.resync(&mgr);
            Ok((mgr.windows.len(), tabs_payload(&mgr, &label), rezoom))
        });
    let (n_windows, tabs, rezoom) = match inserted {
        Ok(inserted) => inserted,
        Err(e) => {
            withdraw_new_window(host, &label, claim.as_ref());
            tracing::warn!(label = %label, "create_window: could not put the opened window into the model; reaping it — {e}");
            return Err(e);
        }
    };
    if n_windows >= 3 {
        tracing::info!(
            windows = n_windows,
            "create_window: window count grew — watch the visible slot cap (<=16, ADR-0056)"
        );
    }
    announce(events, None::<&ViewSnapshot>, tabs.as_ref());
    settle_new_window(host, &label, claim.as_ref(), rezoom);

    tracing::info!(label = %label, "empty new window created (create_window)");
    window_answer(&label, tabs.as_ref())
}

// No main-window refusal guard here: the model (`ViewManager`) is the SSOT, so its Err is passed on as a string.
pub fn close_window(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    host: &dyn WindowHost,
    window: &str,
) -> Result<(), String> {
    {
        let mut mgr = state.0.lock().map_err(|e| e.to_string())?;
        close_window_in_model(&mut mgr, subs, window)?;
    }
    host.close(window);
    Ok(())
}

/// The model part of [`close_window`]: called by the party holding the layout lock; its OS window is reaped after the lock is released ([`WindowHost::close`]).
pub(crate) fn close_window_in_model(
    mgr: &mut ViewManager,
    subs: &dyn SubscriptionSync,
    window: &str,
) -> Result<(), String> {
    mgr.close_window(window).map_err(|e| e.to_string())?;
    subs.resync(mgr);
    Ok(())
}

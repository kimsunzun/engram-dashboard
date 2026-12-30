use uuid::Uuid;

use super::notices::{announce, owner_tabs, tabs_payload};
use super::ports::{LabelSource, LayoutEvents, SubscriptionSync, WindowHost};
use super::target_write::{applied, lock_for, pick_slot, TargetError, Wrote};
use super::windows::{
    new_window_label, settle_new_window, window_answer, withdraw_new_window, FirstZoom,
};
use crate::layout::manager::{ViewId, ViewManager};
use crate::layout::rows::{self, LayoutRow};
use crate::layout::target::Target;
use crate::layout::tree;
use crate::layout::types::SlotContent;
use crate::layout::LayoutState;

/// Outcome of a slot detach (pop-out): the label of the window the content landed in + the View id of the **new tab** carrying it + that window's persistent id · number (the window's own, new or existing — as [`NewWindow`](super::NewWindow)).
///
/// The field names are the wire contract: the frontend (`viewStore.moveSlotToWindow`) reads `{window, tab, window_id, number}`. (TRD S26-window-chrome §3-2)
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct SlotMove {
    pub window: String,
    pub tab: Uuid,
    pub window_id: String,
    pub number: u32,
}

// ★MOVE a slot to a new tab of another window (not a mirror)★: moves the **content (SlotContent)** of the original slot to the new tab and removes the original slot from the original View. The agent process is untouched; only the display surface moves.
// `to_window` unspecified → a new window (label = the handed-over prewarmed window's, otherwise a new one from the issuer); specified → a new tab of that existing window.
//
// ★ADR-0064 all slot content★: agent_list/usage and empty slots (ADR-0228) move too. Non-agent content has no backend output subscription, so re-sync is naturally a no-op. The only rejections are a nonexistent view/slot, returned as the `LayoutError` reason.
//
// ## ★2-phase rollback + no orphan for an existing-window target (G4)★
// While the lock is released the target window may be destroyed/closed concurrently, so **tab insertion is deferred to phase C**, and the target window is re-checked there (absent → rollback). The source detach is closed in the 2nd lock with a still-ours guard.
// ADR-0057
// ADR-0064
// ADR-0228
pub fn move_slot_to_window(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    view_id: Uuid,
    slot_id: Uuid,
    to_window: Option<String>,
) -> Result<SlotMove, String> {
    move_slot(
        state,
        subs,
        events,
        host,
        labels,
        |_| Ok((view_id, slot_id, ())),
        to_window,
        false,
    )
    .map(|(moved, (), _)| moved)
    .map_err(|e| e.to_string())
}

/// The target edition of [`move_slot_to_window`]: resolves the area to move inside phase A (the lock that takes the content). Outcome = the resolved place · the move outcome (`out`) · the layout rows of the original tab and the new tab (taken in phase C's inserting lock; only the new tab's if the original tab vanished in between). Rejection texts as the id edition (`TargetError::Apply`).
// ADR-0307
pub fn move_slot_to_window_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    target: &Target,
    to_window: Option<String>,
) -> Result<Wrote<SlotMove>, TargetError> {
    move_slot(
        state,
        subs,
        events,
        host,
        labels,
        |mgr| pick_slot(mgr, target),
        to_window,
        true,
    )
    .map(|(out, at, rows)| Wrote { at, out, rows })
}

// `pick` = inside the phase A lock, picks the (tab, area) to move and what to return to the caller. `with_rows` = whether the phase C lock takes the layout rows of the original and new tab (target edition only).
fn move_slot<T>(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn WindowHost,
    labels: &dyn LabelSource,
    pick: impl FnOnce(&ViewManager) -> Result<(ViewId, Uuid, T), TargetError>,
    to_window: Option<String>,
    with_rows: bool,
) -> Result<(SlotMove, T, Vec<LayoutRow>), TargetError> {
    // ADR-0447: asked before the label issue and phase A — with no UI, a move into an existing pop-out would answer "target window not found" and a new-window move would detach the content only to roll it back.
    host.require_ui().map_err(TargetError::Apply)?;
    let is_new_window = to_window.is_none();
    let (target_label, claim) = match to_window {
        Some(label) => (label, None),
        None => new_window_label(host, labels).map_err(TargetError::Apply)?,
    };

    // ── phase A (lock): source content → temporary View (not yet in any window's tabs — prevents an orphan) ──────────
    // ★SlotContent is carried out of the lock★ (MOVE atomicity): while the window build releases the lock, the original slot may be reassigned; in the 2nd lock, compare this value with the re-queried one and close the original "only if it is still the content that was moved" (never delete wrong content).
    //
    // ★Why an owner-less tmp_view is safe in `views` during phase B (unlocked)★: it is in `views` but in neither `view_owner` nor `windows[*].tabs` ("every View has one owner" is temporarily violated). Safe because ① only this op holds the view id ② it is in no window's tabs, so the routing walk (window → tabs) misses it ③ the source content keeps showing since the source slot is alive ④ the end point is always phase C attach (owner granted) or rollback (`drop_detached_view`). ⚠️ Code added later that walks all views and assumes an owner must account for this temporary owner-less View (assuming an owner = panic during this op).
    let detached = lock_for(state).and_then(|mut mgr| {
        let (view_id, slot_id, picked) = pick(&mgr)?;
        let detached = mgr
            .prepare_detached_view(view_id, slot_id)
            .map_err(applied)?;
        subs.resync(&mgr);
        Ok((
            view_id,
            slot_id,
            picked,
            detached,
            FirstZoom::of_window_with(&mgr, view_id),
        ))
    });
    let (view_id, slot_id, picked, (tmp_view, src_content), zoom) = match detached {
        Ok(detached) => detached,
        Err(e) => {
            // No window opened yet; only the handed-over prewarmed window is returned.
            if let Some(claim) = &claim {
                host.release_spare(claim);
            }
            return Err(e);
        }
    };

    // ── phase B (unlocked): a new-window target builds the webview; an existing-window target only confirms existence ─────────────────
    if is_new_window {
        if let Err(e) = host.open(&target_label, zoom.level) {
            rollback_detached(state, subs, tmp_view);
            return Err(TargetError::Apply(e));
        }
    } else if !host.is_open(&target_label) {
        rollback_detached(state, subs, tmp_view);
        return Err(TargetError::Apply(format!(
            "target window not found: {target_label}"
        )));
    }

    // ── phase C (lock): insert the temporary View as a tab of the target window (★re-verify an existing window★) + close the source slot ───────────
    let (src_tabs, tgt_tabs, src_layout, rows, rezoom) = {
        // If the lock is poisoned the temporary View cannot be reaped (as `rollback_detached`), but the opened window is; on `Err` no floating new window remains (window port contract).
        let mut mgr = match lock_for(state) {
            Ok(mgr) => mgr,
            Err(e) => {
                tracing::warn!(
                    window = %target_label,
                    view = %tmp_view,
                    new_window = is_new_window,
                    "slot MOVE: lock poisoned — skipping the temporary View rollback · reaping if it is a new window"
                );
                if is_new_window {
                    withdraw_new_window(host, &target_label, claim.as_ref());
                }
                return Err(e);
            }
        };

        // ADR-0428: a library slot moves its number — the source must still show it and no other live slot may, checked under
        //   this lock before the attach; otherwise the copy goes back (and a window opened for it) and nothing moved. The MOVE→COPY
        //   degradation below would leave two holders.
        if let SlotContent::Library { number } = src_content {
            let source_holds = matches!(
                mgr.slot_content(view_id, slot_id),
                Ok(ref c) if *c == src_content
            );
            let elsewhere = mgr.library_holder(number, Some(slot_id));
            if !source_holds || elsewhere.is_some() {
                mgr.drop_detached_view(tmp_view);
                subs.resync(&mgr);
                drop(mgr);
                if is_new_window {
                    withdraw_new_window(host, &target_label, claim.as_ref());
                }
                tracing::warn!(view = %view_id, slot = %slot_id, number, "slot MOVE: library number changed hands during window creation — rolled back");
                return Err(TargetError::Apply(format!(
                    "Library {number} changed while the window was being made (the slot was replaced or the number opened elsewhere) — nothing moved; look with layout.get and retry"
                )));
            }
        }
        let inserted = if is_new_window {
            mgr.attach_view_as_new_window(&target_label, tmp_view)
        } else {
            mgr.insert_tab_into(&target_label, tmp_view)
        };
        if let Err(e) = inserted {
            // ★Two rollback branches★: for an existing-window target, `insert_tab_into` fails if the target vanished from the model during phase B. For a new-window target the label is monotonic so it cannot collide, but if that window closed during phase B and a tombstone stands (`ViewManager::mark_closed`), `attach_view_as_new_window` fails with `WindowClosed`; then the just-opened window is reaped (no-op if already closed; returned if it is a handed-over prewarmed window).
            mgr.drop_detached_view(tmp_view);
            subs.resync(&mgr);
            drop(mgr);
            if is_new_window {
                withdraw_new_window(host, &target_label, claim.as_ref());
            }
            return Err(TargetError::Apply(format!(
                "tab insertion failed (rollback): {e}"
            )));
        }
        let rezoom = is_new_window && zoom.enter(&mut mgr, &target_label);

        // ★MOVE→COPY degradation is an intended best-effort★ (never for a library slot — its number was revalidated above, ADR-0428): if the source slot is reassigned during phase B (unlocked), still_ours=false and the close is skipped. "Not deleting reassigned wrong content" has top priority, at the price of the original content remaining in both the target tab and the source slot; harmless because the model allows two Views with the same content (progress independent — ADR-0046), so no strict rollback. The same comparison applies when what moved is an empty area: if it was filled in between it mismatches and the filled content survives (ADR-0228).
        // ★load-bearing★: if the source View itself vanished in the gap (tab/window closed), `slot_content` gives `Err`, the comparison fails and the close is skipped; this prevents a malfunction/panic from closing an already-vanished source (do not modify).
        let still_ours = matches!(
            mgr.slot_content(view_id, slot_id),
            Ok(ref c) if *c == src_content
        );
        if still_ours {
            if let Ok(moved) = mgr.snapshot(tmp_view) {
                mgr.carry_graph(slot_id, tree::first_slot_id(&moved.layout));
            }
            let _ = mgr.close_slot(view_id, slot_id);
        } else {
            tracing::warn!(
                view = %view_id, slot = %slot_id,
                "the original slot was reassigned/removed during window creation — skipping MOVE's close (the target tab stays)"
            );
        }

        let src_tabs = owner_tabs(&mgr, view_id);
        let tgt_tabs = tabs_payload(&mgr, &target_label);
        let src_layout = mgr.snapshot(view_id).ok();
        subs.resync(&mgr);
        let rows = if with_rows {
            rows::rows_of_views(&mgr, &[view_id, tmp_view])
        } else {
            Vec::new()
        };
        (src_tabs, tgt_tabs, src_layout, rows, rezoom)
    };

    announce(
        events,
        src_layout.as_ref(),
        [src_tabs.as_ref(), tgt_tabs.as_ref()].into_iter().flatten(),
    );
    // Confirmation · the first place record come after the notification: the window fact (`window:frame`) that record emits must follow the new window's tab notification (same order as docking new window).
    // ADR-0299 (TRD S21-slot-docking §3-9)
    if is_new_window {
        settle_new_window(host, &target_label, claim.as_ref(), rezoom);
    }

    tracing::info!(window = %target_label, view = %tmp_view, "slot MOVE done (detach)");
    let target = window_answer(&target_label, tgt_tabs.as_ref()).map_err(TargetError::Apply)?;
    Ok((
        SlotMove {
            window: target.window,
            tab: tmp_view,
            window_id: target.window_id,
            number: target.number,
        },
        picked,
        rows,
    ))
}

// Rollback of the phase A temporary View (before window insertion, so no tabs update is needed). The source slot is kept, so the user does not lose it. If the lock cannot be taken (poison) the rollback is abandoned: a panic here would take the process down over an op that already failed.
fn rollback_detached(state: &LayoutState, subs: &dyn SubscriptionSync, tmp_view: Uuid) {
    let Ok(mut mgr) = state.0.lock() else {
        tracing::warn!("rollback_detached: lock poisoned — skipping rollback");
        return;
    };
    mgr.drop_detached_view(tmp_view);
    subs.resync(&mgr);
}

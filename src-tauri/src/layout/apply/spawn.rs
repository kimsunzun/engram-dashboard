use engram_dashboard_protocol::AgentOutputFormat;
use uuid::Uuid;

use super::notices::{notify, tabs_payload};
use super::ports::{
    AgentSpawner, LayoutEvents, SpawnChoice, SpawnRefusal, SpawnedAgent, SubscriptionSync,
};
use super::target_write::{applied, locate_slot, lock_for, TargetError, Wrote};
use crate::layout::manager::{ViewId, ViewManager, WindowLabel, MAIN_WINDOW_LABEL};
use crate::layout::rows;
use crate::layout::spatial::SpatialToken;
use crate::layout::target::{Located, Target};
use crate::layout::LayoutState;

// ★spawn_into (D-7)★: spawn + tab creation (if needed) + slot assignment in one go. On success, the started agent with its launch notices.
//
// ## ★ordering (ADR-0006 concurrency contract — CRITICAL)★
// Spawn is a daemon round trip (async), so it finishes first **without holding the ViewManager lock**. Only afterwards is the lock taken and (tab/slot resolution + occupancy check + assignment + re-sync) run as one critical section; notifications go out after the lock is dropped.
//
// ## ★Slot policy (G9 — no guessing)★
// - `tab=None`: first create a new tab (an empty root slot) and assign there. A `slot=Some` with it is ★rejected before the spawn★ (the new tab does not have that slot, so an orphan tab would arise).
//
// ## ★Failure visibility (§5 — spawn-first)★
// Even if the later placement fails (occupied slot · invalid view/window · lock acquisition failure), **the agent is not killed** (no hard rollback): it is alive in the daemon and can be re-attached by listing. Every early-return after the spawn embeds the living agent id with `alive_err`, so no agent is invisible.
//
// ## harness — the daemon decides, the shell forwards
// The id goes to the daemon as typed: it folds it and refuses an id it does not accept now with the unknown-harness wording
//   ("unknown harness '…' (…). Not spawned.") before anything starts — the one authority, so no list here can go stale
//   (ADR-0441; the shell's own typo net was removed). An unspecified harness is refused by the daemon too, with the text
//   naming the field to fill.
//
// ## ★Every refusal of the spawn is the daemon's — the shell checks nothing about the harness★
// The daemon's `SpawnByCwd` handler refuses before anything starts (an unknown id, a missing one, a mode the harness does not launch in — ADR-0279 · ADR-0441 · ADR-0448); that rejection returns through the `?` of 1) the spawn step, never reaches 2) placement, and the layout does not change. The daemon's text goes without a prefix.
// ★Do not add a harness check here★: it would make the shell depend on the agent crate again (ADR-0270 decision 1 · CI gate `shell gate 1`).

pub async fn spawn_into(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    spawner: &dyn AgentSpawner,
    window: &str,
    tab: Option<Uuid>,
    slot: Option<Uuid>,
    harness: Option<String>,
    cwd: String,
) -> Result<SpawnedAgent, SpawnRefusal> {
    spawn_into_placed(
        state,
        subs,
        events,
        spawner,
        Some(window),
        tab,
        slot,
        harness,
        None,
        cwd,
    )
    .await
    .map(|placed| placed.out)
}

/// The outcome form of [`spawn_into`] — the started agent (`out`, with its launch notices), where it was placed and
/// that tab's layout rows (taken under the lock that placed it · TRD S28 §7). `window` = the window to place in — `None`
/// = the tab's window when `tab` is given, else main. The refusal texts are those of `spawn_into`.
// ADR-0307 · ADR-0348
pub async fn spawn_into_placed(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    spawner: &dyn AgentSpawner,
    window: Option<&str>,
    tab: Option<Uuid>,
    slot: Option<Uuid>,
    harness: Option<String>,
    mode: Option<AgentOutputFormat>,
    cwd: String,
) -> Result<Wrote<SpawnedAgent>, SpawnRefusal> {
    // ── 0) Pre-spawn validation (before the agent exists, so alive_err is unnecessary) ──────────────
    let choice = SpawnChoice::of(harness, mode);
    if tab.is_none() && slot.is_some() {
        return Err(
            "cannot specify a particular slot for a tab that will be newly created — omit slot or specify tab. Not spawned."
                .to_string()
                .into(),
        );
    }
    // If a tab is given, place it in that tab's window, and do not bring it up if that window is not the tab's owner (learning that afterwards would leave an agent with nowhere to be placed). The same decision in the placement lock below covers the tab moving during the spawn.
    let window = {
        let mgr = state.0.lock().map_err(|e| e.to_string())?;
        window_for(&mgr, window, tab).map_err(|e| format!("{e}. Not spawned."))?
    };
    let window = window.as_str();

    spawn_then_place(state, subs, events, spawner, window, choice, cwd, |mgr| {
        free_slot_in(mgr, window, tab, slot)
    })
    .await
}

// The free slot to put it into, in the lock that puts it there: `slot` or the first free one of `tab`, which must be a tab of `window`; without `tab`, that of a new one. For a terminal too (`super::terminals`).
pub(super) fn free_slot_in(
    mgr: &mut ViewManager,
    window: &str,
    tab: Option<ViewId>,
    slot: Option<Uuid>,
) -> Result<(ViewId, Uuid), String> {
    let view_id = match tab {
        Some(v) => {
            if mgr.owner_of(v).map(|l| l.as_str()) != Some(window) {
                return Err(format!("view {v} is not a tab of window {window}"));
            }
            v
        }
        // tab=None → a new tab (one empty root). The caller refused a slot without a tab before, so resolve always succeeds on that empty root; create_tab is the only failure point (window absent). (FIX 3)
        None => mgr.create_tab(window, None).map_err(|e| e.to_string())?,
    };
    let target_slot = mgr
        .resolve_spawn_slot(view_id, slot)
        .map_err(|e| e.to_string())?;
    Ok((view_id, target_slot))
}

// The window to put it into: the owner window of `tab` if given (a given `window` must be that window), otherwise `window`, otherwise main. For a terminal too (`super::terminals`).
pub(super) fn window_for(
    mgr: &ViewManager,
    window: Option<&str>,
    tab: Option<ViewId>,
) -> Result<WindowLabel, String> {
    let Some(view) = tab else {
        return Ok(window.unwrap_or(MAIN_WINDOW_LABEL).to_string());
    };
    let owner = mgr
        .owner_of(view)
        .ok_or_else(|| format!("view {view} not found"))?;
    match window {
        Some(window) if window != owner.as_str() => Err(format!(
            "view {view} is not a tab of window {window} (that tab is in window {owner})"
        )),
        _ => Ok(owner.clone()),
    }
}

/// The rejection of [`spawn_into_at`].
// ADR-0307
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SpawnAtError {
    /// Before the spawn: the word picked no area in that window's visible tab (including window not found) or the area cannot host it (occupied). Nothing was brought up.
    #[error("{0}. Not spawned.")]
    Unplaced(TargetError),
    /// Otherwise the text has the same form as [`spawn_into`] (a pre-spawn rejection is "Not spawned", a post-spawn placement failure carries the living agent's id).
    #[error("{0}")]
    Failed(SpawnRefusal),
}

/// The spatial-word form of [`spawn_into`] — starts the agent in the slot `at` picks in window `window`'s shown tab.
/// That slot must be empty (`resolve_spawn_slot`'s occupancy check). Outcome = the started agent (`out`), the resolved
/// place and that tab's layout rows (taken under the lock that placed it).
///
/// The word is resolved twice: in the pre-spawn lock (cannot pick or occupied → ends without spawning) and again in the placement lock (the first lock after the spawn). If the layout changed during the spawn and it now cannot pick, is occupied, or ★picks a different area than the one confirmed★ (a relative word follows focus), it is not placed in another area. The spawn already happened, so the text is the same as the placement failure of [`spawn_into`] (the living agent's id).
// ADR-0307 (TRD S28 §5-2)
pub async fn spawn_into_at(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    spawner: &dyn AgentSpawner,
    window: &str,
    at: SpatialToken,
    harness: Option<String>,
    mode: Option<AgentOutputFormat>,
    cwd: String,
) -> Result<Wrote<SpawnedAgent>, SpawnAtError> {
    let choice = SpawnChoice::of(harness, mode);
    let target = Target::At {
        token: at,
        window: Some(window.to_string()),
    };
    let checked = {
        let mgr = lock_for(state).map_err(SpawnAtError::Unplaced)?;
        spawn_slot_at(&mgr, &target).map_err(SpawnAtError::Unplaced)?
    };
    spawn_then_place(state, subs, events, spawner, window, choice, cwd, |mgr| {
        same_slot_at(mgr, &target, checked)
    })
    .await
    .map_err(SpawnAtError::Failed)
}

// Whether the area that target `target` picks is an empty area that can host a spawn — (tab, area). Rejection texts for occupied · nonexistent areas are `resolve_spawn_slot`'s as is (`TargetError::Apply`).
pub(super) fn spawn_slot_at(
    mgr: &ViewManager,
    target: &Target,
) -> Result<(ViewId, Uuid), TargetError> {
    let (at, slot) = locate_slot(mgr, target)?;
    let slot = mgr
        .resolve_spawn_slot(at.view, Some(slot))
        .map_err(applied)?;
    Ok((at.view, slot))
}

// The area `target` picks now, which must still be the one `checked` before the round trip — a relative word follows the focus. For a terminal too (`super::terminals`).
pub(super) fn same_slot_at(
    mgr: &ViewManager,
    target: &Target,
    checked: (ViewId, Uuid),
) -> Result<(ViewId, Uuid), String> {
    let now = spawn_slot_at(mgr, target).map_err(|e| e.to_string())?;
    if now != checked {
        let word = match target {
            Target::At { token, .. } => token.as_str(),
            _ => "the target",
        };
        return Err(format!(
            "'{word}' picks a different area while spawning — {} instead of the confirmed area {}",
            checked.1, now.1
        ));
    }
    Ok(now)
}

// Spawn (async with no lock held — a daemon round trip), then place (one critical section under the lock). `place`
//   picks (tab, empty slot) under that lock. A placement failure names the live agent id (spawn-first — failure
//   visibility above) and keeps the spawn's notices (M11). Outcome = the started agent · where it was placed · that tab's layout
//   rows (same lock).
// ADR-0348
async fn spawn_then_place(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    spawner: &dyn AgentSpawner,
    window: &str,
    choice: Option<SpawnChoice>,
    cwd: String,
    place: impl FnOnce(&mut ViewManager) -> Result<(ViewId, Uuid), String>,
) -> Result<Wrote<SpawnedAgent>, SpawnRefusal> {
    // ── 1) Spawn (async, no lock — daemon round trip) ──────────────────────────────────────────
    let spawned = spawner.spawn_by_cwd(cwd, choice).await?;
    let agent_id = spawned.id.clone();

    // ── 2) Placement (one critical section under the lock) ────────────────────────────────────────────────────────
    let alive_err = |detail: String| {
        SpawnRefusal {
        message: format!(
            "placement failed ({detail}) — agent {agent_id} is alive (do not start it again; attach it with layout.setSlotContent <slot> --content Agent --assign {agent_id} · it is in agent.list)"
        ),
        launch_blocked: None,
        created_agent_id: None,
        live_agent_id: Some(agent_id.clone()),
        notices: spawned.notices.clone(),
    }
    };
    let (view_id, target_slot, layout, tabs, rows) = {
        // A lock acquisition failure (mutex poison) also keeps the living agent id. (FIX 4)
        let mut mgr = state
            .0
            .lock()
            .map_err(|e| alive_err(format!("failed to acquire the layout lock: {e}")))?;

        let (view_id, target_slot) = place(&mut mgr).map_err(alive_err)?;

        // The occupancy check was already done above; assign is reached only after an empty slot is confirmed.
        mgr.assign_agent(view_id, target_slot, agent_id.clone())
            .map_err(|e| alive_err(e.to_string()))?;

        let layout = mgr.snapshot(view_id).ok();
        let tabs = tabs_payload(&mgr, window);
        subs.resync(&mut mgr);
        let rows = rows::rows_of_views(&mgr, &[view_id]);
        (view_id, target_slot, layout, tabs, rows)
    };
    notify(events, layout, tabs);

    tracing::info!(agent = %agent_id, window = %window, view = %view_id, "spawn_into done (spawn + placement)");
    Ok(Wrote {
        at: Located {
            window: window.to_string(),
            view: view_id,
            slot: Some(target_slot),
        },
        out: spawned,
        rows,
    })
}

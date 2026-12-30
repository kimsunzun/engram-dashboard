use std::fmt::Display;

use uuid::Uuid;

use super::notices::{notify, owner_tabs, tabs_payload};
use super::ports::{LayoutEvents, SubscriptionSync, WindowHost, WindowTabsPayload};
use super::target_write::{applied, locate_slot, lock_for, TargetError};
use super::windows::NewWindow;
use crate::layout::find_focus::{Candidate, Identity, Wanted};
use crate::layout::library_view::{self, ViewNews, ViewRefused, ViewStateEvents};
use crate::layout::manager::{ViewId, ViewManager, MAIN_WINDOW_LABEL};
use crate::layout::reference_graph::{self as graph_viewers, GraphShowRequest, GraphShown};
use crate::layout::rows::{self, LayoutRow};
use crate::layout::target::{self, Target};
use crate::layout::tree;
use crate::layout::types::{SlotContent, ViewSnapshot};
use crate::layout::window_ctl::{WindowAction, WindowControl};
use crate::layout::LayoutState;

/// Why [`show_in_graph_slot`] sent nothing — the text is the line the LLM reads either way.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum OpenGraphError {
    /// Main's visible tab has no empty area. No automatic split or overwrite: the caller clears or splits an area, or puts
    /// the viewer into an occupied one — the text names that command. The Tauri adapter answers it as `CONFLICT` with
    /// [`NO_EMPTY_SLOT_REASON`].
    // ADR-0503 d7 · ADR-0059
    #[error("{0}")]
    NoEmptySlot(String),
    /// Past the deadline, a poisoned lock or a write the model refused.
    #[error("{0}")]
    Refused(String),
}

/// The `reason` of the `CONFLICT` an [`OpenGraphError::NoEmptySlot`] becomes — the screen words it from this value
/// (`graphFailureText` in `src/commands/referenceGraphCommands.ts` matches the same string).
// ADR-0503 d7 · ADR-0059
pub const NO_EMPTY_SLOT_REASON: &str = "no-empty-slot";

/// Hands `request` to a graph slot — where there is no graph window to open (a phone): the graph slot there is
/// ([`ViewManager::chosen_graph_slot`]), else a new one in an empty slot of main's active tab, the slot `resolve_spawn_slot` picks with no slot
/// given. The caller tells the viewer. Refused, with nothing changed, once `deadline` has passed (the bridge's instant for that request id;
/// `None` = a call from inside the window) or when that tab has no empty slot ([`OpenGraphError::NoEmptySlot`]). Chosen and stored under one
/// lock, so two concurrent first calls never open two viewers.
// ADR-0427 · ADR-0591
pub fn show_in_graph_slot(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    request: GraphShowRequest,
    deadline: Option<std::time::Instant>,
) -> Result<GraphShown, OpenGraphError> {
    let refused = |e: &dyn Display| OpenGraphError::Refused(e.to_string());
    let (shown, notices) = {
        let mut mgr = state.0.lock().map_err(|e| refused(&e))?;
        graph_viewers::within(deadline, std::time::Instant::now()).map_err(|e| refused(&e))?;
        let (slot, notices) = match mgr.chosen_graph_slot() {
            Some((_, slot)) => (slot, None),
            None => {
                let view = mgr
                    .list_tabs(MAIN_WINDOW_LABEL)
                    .map_err(|e| refused(&e))?
                    .active;
                let slot = mgr.resolve_spawn_slot(view, None).map_err(|e| match e {
                    crate::layout::manager::SpawnSlotError::NoEmptySlot => OpenGraphError::NoEmptySlot(format!(
                        "{e} — or put the viewer into an occupied area with layout.setSlotContent <area> --content ReferenceGraph"
                    )),
                    other => refused(&other),
                })?;
                mgr.set_slot_content(view, slot, SlotContent::ReferenceGraph)
                    .map_err(|e| refused(&e))?;
                let notices = (mgr.snapshot(view).ok(), owner_tabs(&mgr, view));
                subs.resync(&mgr);
                (slot, Some(notices))
            }
        };
        let window = mgr
            .queue_graph_request(slot, request)
            .map_err(|e| refused(&e))?;
        let shown = GraphShown {
            window,
            slot: Some(slot),
            opened: notices.is_some(),
        };
        (shown, notices)
    };
    if let Some((layout, tabs)) = notices {
        notify(events, layout, tabs);
    }
    Ok(shown)
}

// ── Unique slots (ADR-0428) and find-and-focus (ADR-0493) ─────────────────────────────

/// A slot `slot.openUnique` · `slot.focusLast` · `libraryView.open` · `libraryView.reveal` · `agentPresets.open` showed:
/// `reused` = an open slot was shown and no content written · `pending` = its window was waiting for its first paint, so the
/// raise did nothing (`window_ctl::Applied::pending`) · `rows` = that tab's layout rows taken under the lock that showed it.
#[derive(Debug, Clone, PartialEq)]
pub struct SlotShown {
    pub window: NewWindow,
    pub view: ViewId,
    pub slot: Uuid,
    pub reused: bool,
    pub pending: bool,
    pub rows: Vec<LayoutRow>,
}

/// Why a slot was not shown. `NotRaised` = the slot is written and shown but its window could not be brought forward — the
/// change stands, so it is no refusal (as `OpenSettingsError::NotRaised`).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ShowSlotError {
    #[error(transparent)]
    Target(#[from] TargetError),
    /// The view-state part refused (`libraryView.reveal`) — nothing changed.
    #[error(transparent)]
    View(ViewRefused),
    #[error("{0}")]
    NotRaised(String),
}

impl From<ViewRefused> for ShowSlotError {
    fn from(e: ViewRefused) -> Self {
        ShowSlotError::View(e)
    }
}

// Under the lock, before notices: what one showing step changed.
struct Revealed {
    shown: SlotShown,
    layout: Option<ViewSnapshot>,
    tabs: Option<WindowTabsPayload>,
    news: ViewNews,
}

/// Where a slot opened with no target goes: the first empty area of main's visible tab (`resolve_spawn_slot`, as
/// `show_in_graph_slot`).
fn default_place(mgr: &ViewManager, what: &str) -> Result<(ViewId, Uuid), TargetError> {
    let view = mgr.list_tabs(MAIN_WINDOW_LABEL).map_err(applied)?.active;
    let slot = mgr.resolve_spawn_slot(view, None).map_err(|e| {
        TargetError::Apply(format!(
            "{e} — main's visible tab has no empty area for {what}; give view_id · slot_id or at to put it in an area"
        ))
    })?;
    Ok((view, slot))
}

/// The target's area, else [`default_place`].
fn place_for(
    mgr: &ViewManager,
    target: Option<&Target>,
    what: &str,
) -> Result<(ViewId, Uuid), TargetError> {
    match target {
        Some(target) => locate_slot(mgr, target).map(|(at, slot)| (at.view, slot)),
        None => default_place(mgr, what),
    }
}

/// Under the lock: makes the slot's tab its window's visible one, puts the focus on it (as `slot.focus`) and records it in the
/// find-and-focus record at `now_ms` — a slot the shell shows counts as focused.
fn reveal_slot(
    mgr: &mut ViewManager,
    subs: &dyn SubscriptionSync,
    view: ViewId,
    slot: Uuid,
    reused: bool,
    now_ms: u64,
) -> Result<Revealed, TargetError> {
    let label = mgr
        .owner_of(view)
        .cloned()
        .ok_or_else(|| TargetError::Apply(format!("tab {view} is in no window")))?;
    if mgr.list_tabs(&label).map_err(applied)?.active != view {
        mgr.switch_tab(&label, view).map_err(applied)?;
    }
    mgr.set_focused_slot(view, slot).map_err(applied)?;
    mgr.touch_slot(slot, now_ms);
    subs.resync(mgr);
    let window = NewWindow::in_model(mgr, &label)
        .ok_or_else(|| TargetError::Apply(format!("window not found: {label}")))?;
    let news = ViewNews {
        selection: mgr.selection_news(),
        ..ViewNews::default()
    };
    Ok(Revealed {
        shown: SlotShown {
            window,
            view,
            slot,
            reused,
            pending: false,
            rows: rows::rows_of_views(mgr, &[view]),
        },
        layout: mgr.snapshot(view).ok(),
        tabs: tabs_payload(mgr, &label),
        news,
    })
}

/// After the lock: notices, then the window brought forward (never stealing the foreground from another app).
fn finish_reveal(
    events: &dyn LayoutEvents,
    view_events: &dyn ViewStateEvents,
    control: &dyn WindowControl,
    revealed: Revealed,
) -> Result<SlotShown, ShowSlotError> {
    notify(events, revealed.layout, revealed.tabs);
    library_view::tell(view_events, &revealed.news);
    let shown = revealed.shown;
    match control.apply(&shown.window.window, WindowAction::Raise) {
        Ok(applied) => Ok(SlotShown {
            pending: applied.pending,
            ..shown
        }),
        Err(e) => Err(ShowSlotError::NotRaised(format!(
            "slot {} is shown in window {}, but that window could not be brought forward: {e}",
            shown.slot, shown.window.number
        ))),
    }
}

/// The live slot showing the same content as `content` — the same kind, and for a library the same number, for an agent or
/// agent preset slot the same agent; the first in window-number order → tab row → tree preorder.
fn same_content_slot(mgr: &ViewManager, content: &SlotContent) -> Option<(ViewId, Uuid)> {
    let same = |held: &SlotContent| match (content, held) {
        (SlotContent::Agent { agent_id: a }, SlotContent::Agent { agent_id: b }) => a == b,
        _ => match (Identity::of(content), Identity::of(held)) {
            (Some(want), Some(have)) => want == have,
            (None, None) => std::mem::discriminant(content) == std::mem::discriminant(held),
            _ => false,
        },
    };
    target::windows_in_order(mgr)
        .into_iter()
        .find_map(|(_, window)| {
            target::tabs_of(mgr, window).find_map(|(_, view)| {
                tree::slot_ids(&view.layout)
                    .into_iter()
                    .find(|slot| {
                        mgr.unknown_content(view.id, *slot).is_none()
                            && tree::find_slot(&view.layout, *slot).is_some_and(|held| same(held))
                    })
                    .map(|slot| (view.id, slot))
            })
        })
}

/// `slot.openUnique` (and `libraryView.open`): if a live slot already shows `content` (any window), that slot is shown —
/// its tab made visible, focus on it, its window brought forward; otherwise `content` is written into `target` (none = the
/// first empty area of main's visible tab) and shown. `Empty` has no identity and is the caller's refusal. The check and the
/// write share one lock, so two calls never open two. With no UI it is refused before anything changes (ADR-0447 — a show
/// command needs a window), as are the other show commands below.
// ADR-0428 · ADR-0447
#[allow(clippy::too_many_arguments)]
pub fn open_unique(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_events: &dyn ViewStateEvents,
    host: &dyn WindowHost,
    control: &dyn WindowControl,
    content: SlotContent,
    target: Option<&Target>,
    now_ms: u64,
) -> Result<SlotShown, ShowSlotError> {
    content.check_write().map_err(TargetError::Apply)?;
    host.require_ui().map_err(TargetError::Apply)?;
    let revealed = {
        let mut mgr = lock_for(state)?;
        match same_content_slot(&mgr, &content) {
            Some((view, slot)) => reveal_slot(&mut mgr, subs, view, slot, true, now_ms)?,
            None => {
                let (view, slot) = place_for(&mgr, target, "that slot")?;
                mgr.set_slot_content(view, slot, content).map_err(applied)?;
                reveal_slot(&mut mgr, subs, view, slot, false, now_ms)?
            }
        }
    };
    finish_reveal(events, view_events, control, revealed)
}

/// `agentPresets.open` with an area: one more agent preset slot for `agent_id` (even when one is open) in `target`, shown and focused.
/// None = the first empty area of main's visible tab — a phone's "Presets…", which has no window for it (ADR-0591).
// ADR-0428
#[allow(clippy::too_many_arguments)]
pub fn open_agent_presets(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_events: &dyn ViewStateEvents,
    host: &dyn WindowHost,
    control: &dyn WindowControl,
    agent_id: String,
    target: Option<&Target>,
    now_ms: u64,
) -> Result<SlotShown, ShowSlotError> {
    host.require_ui().map_err(TargetError::Apply)?;
    let revealed = {
        let mut mgr = lock_for(state)?;
        let (view, slot) = place_for(&mgr, target, "the preset slot")?;
        mgr.set_slot_content(view, slot, SlotContent::AgentPresets { agent_id })
            .map_err(applied)?;
        reveal_slot(&mut mgr, subs, view, slot, false, now_ms)?
    };
    finish_reveal(events, view_events, control, revealed)
}

/// `slot.focusLast`: the shared find-and-focus choice among the live slots matching `wanted` (`exclude` left out) — the most
/// recently focused or touched, else the first in window order — shown and focused; `Ok(None)` when none matches (the
/// caller's own fallback follows — PRD R59 ②). `exact` = only that slot may be the choice (`None` when it is gone or holds
/// other content) — the caller already knows the slot it means and wants no recency pick.
// ADR-0493 · ADR-0503 d8
#[allow(clippy::too_many_arguments)]
pub fn focus_last(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_events: &dyn ViewStateEvents,
    host: &dyn WindowHost,
    control: &dyn WindowControl,
    wanted: &Wanted,
    exclude: Option<Uuid>,
    exact: Option<Uuid>,
    now_ms: u64,
) -> Result<Option<SlotShown>, ShowSlotError> {
    host.require_ui().map_err(TargetError::Apply)?;
    let revealed = {
        let mut mgr = lock_for(state)?;
        let found = match exact {
            None => mgr.choose_slot(wanted, exclude),
            Some(slot) => mgr
                .candidates(wanted, exclude)
                .into_iter()
                .find(|c| c.slot == slot),
        };
        match found {
            None => return Ok(None),
            Some(found) => reveal_slot(&mut mgr, subs, found.view, found.slot, true, now_ms)?,
        }
    };
    finish_reveal(events, view_events, control, revealed).map(Some)
}

/// `libraryView.reveal`: goes to `path` in library `number` — the folders above it opened, its folder shown (a recorded change
/// of place), the item selected — and shows that library slot. No number = the find-and-focus choice among the open library
/// slots, else the first closed number. A closed number opens in the first empty area of main's visible tab. `preset` = `path` is
/// a preset its editor shows: the choice prefers an area whose editor is not locked, and the state part may unlock the chosen one
/// (`library_reveal_state`) — all under one lock, so a refused reveal changes nothing (ADR-0524).
// ADR-0428
#[allow(clippy::too_many_arguments)]
pub fn reveal_in_library(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    view_events: &dyn ViewStateEvents,
    host: &dyn WindowHost,
    control: &dyn WindowControl,
    number: Option<u8>,
    path: &str,
    preset: bool,
    now_ms: u64,
) -> Result<(u8, SlotShown), ShowSlotError> {
    host.require_ui().map_err(TargetError::Apply)?;
    let (number, revealed) = {
        let mut mgr = lock_for(state)?;
        let number = match number {
            Some(n) => n,
            None => {
                let wanted = Wanted {
                    prefer_unlocked: preset,
                    ..Wanted::kind(crate::layout::find_focus::FocusKind::Library)
                };
                match mgr.choose_slot(&wanted, None) {
                    Some(Candidate {
                        identity: Identity::Library(n),
                        ..
                    }) => n,
                    _ => mgr.closed_library_number().ok_or_else(|| {
                        TargetError::Apply("no library number is free".to_string())
                    })?,
                }
            }
        };
        let open = mgr.library_slot(number);
        let (view, slot, reused) = match open {
            Some(slot) => {
                let (_, view) = mgr
                    .slot_place(slot)
                    .ok_or_else(|| TargetError::Apply(format!("slot {slot} is in no window")))?;
                (view, slot, true)
            }
            None => {
                let (view, slot) = default_place(&mgr, &format!("Library {number}"))?;
                (view, slot, false)
            }
        };
        let state_news = mgr.library_reveal_state(number, path, preset)?;
        if !reused {
            mgr.set_slot_content(view, slot, SlotContent::Library { number })
                .map_err(applied)?;
        }
        let mut revealed = reveal_slot(&mut mgr, subs, view, slot, reused, now_ms)?;
        // The state notice is taken again after the slot is open, so the window that now shows the number hears it.
        revealed.news.view = state_news.view.map(|_| mgr.library_view_notice(number));
        if revealed.news.selection.is_none() {
            revealed.news.selection = state_news.selection.or_else(|| mgr.selection_news());
        }
        (number, revealed)
    };
    finish_reveal(events, view_events, control, revealed).map(|shown| (number, shown))
}

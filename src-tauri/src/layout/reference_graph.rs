//! The shell's memory for `referenceGraph.show` and a person's "Show in reference graph", which each drive one Reference Graph viewer: which
//! viewer instance is mounted in each Reference Graph slot, one pending request per slot and the view its viewer reported last. Which viewer was touched last is the
//! shared find-and-focus record (`super::find_focus`) — this module only checks a touch before handing it there.
//!
//! ## Rules (invariants)
//! - **Memory only, never persisted.** The fields live in [`ViewManager`] beside `agent_names` / `closing` and are left
//!   out of every save; an app restart starts empty, a webview reload leaves them as they are.
//! - **Entries exist only for slots that hold a Reference Graph.** A registration and a request are refused for any
//!   other slot, and every model change ([`ViewManager::bump_version`]) drops the entries of slots that stopped holding
//!   one or closed — the find-and-focus entry with them, so a new graph in the same slot inherits nothing, even a late
//!   touch (its old instance is no longer registered). That bounds every map by the number of Reference Graph slots.
//! - **What a viewer shows outlives its mount.** A tab moved to another window or into a slot mounts its viewer anew: registering answers the
//!   view reported last, and a taken request stays pending until a report names it as applied, so one still waiting for the graph's data goes
//!   on to the next viewer. A slot moved into a window of its own has a new id: [`ViewManager::carry_graph`]. A report counts as a touch does,
//!   only from the registered instance in the slot's window, and clears only the request it names. The shell does not read the view.
//! - **Of one daemon.** All of it goes when the link stands for another one ([`ViewManager::forget_graph_viewers`], ADR-0554).
//! - **Under the layout lock only.** Every read and write goes through the `LayoutState` mutex; the event that tells a
//!   viewer to take its request is emitted by the caller after the lock is released.
//! - **The latest touch wins by when it happened** (epoch ms the viewer stamped), not by arrival, so a delayed wheel
//!   report cannot overwrite a later click; a touch from an instance that is not the slot's registered one is ignored.
//!   An equal time goes to the later arrival, and the record keeps one graph entry, so when the graph touched last closes the
//!   choice falls back to window order (`super::find_focus` rules).
//! - **Deadline.** The change a bus call makes takes the bridge's monotonic deadline for that request id and is refused once it has passed.
//!   A call made inside the window has no bridge seat and passes `None`.
// ADR-0427 · ADR-0594

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use super::find_focus::{FocusKind, Wanted};
use super::manager::{ViewManager, WindowLabel};
use super::target::{tabs_of, windows_in_order};
use super::tree;
use super::types::SlotContent;

/// What the viewer does with the node `referenceGraph.show` resolved: `select` = the click state, `focus` = the
/// double-click (focus chain) state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum GraphShowMode {
    Select,
    Focus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GraphShowTarget {
    /// A node id of `library.referenceGraph` (its `focus`).
    pub node: String,
    pub mode: GraphShowMode,
}

/// One request for a viewer, held until a viewer has applied it. The shell does not read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GraphShowRequest {
    pub target: Option<GraphShowTarget>,
    /// The search text to put in the viewer's search box.
    pub search: Option<String>,
    /// Fit the visible graph to the view after the rest is applied.
    pub fit: bool,
}

/// A request a viewer takes, with the number its report names once the request is applied ([`ViewManager::report_graph_view`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct HeldGraphRequest {
    /// Higher for every later request of this app run.
    #[ts(type = "number")]
    pub id: u64,
    pub request: GraphShowRequest,
}

/// The longest view text a viewer may report, in bytes. It holds two node ids, the search text and the toolbar's toggles; the search text
/// has no limit of its own.
pub const GRAPH_VIEW_MAX_BYTES: usize = 64 * 1024;

/// Where a request went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct GraphShown {
    /// The label of the window the viewer is in.
    pub window: String,
    pub slot: Uuid,
    /// A viewer was opened for this request.
    pub opened: bool,
}

/// The state (module header). Kept in [`ViewManager`]; reached through its methods below.
#[derive(Debug, Default)]
pub struct GraphViewers {
    /// Slot → the instance id of the viewer mounted there now.
    registered: HashMap<Uuid, String>,
    pending: HashMap<Uuid, Pending>,
    /// Slot → what its viewer showed at its last report, as that viewer wrote it.
    views: HashMap<Uuid, String>,
    /// The number of the newest request.
    last_request: u64,
}

#[derive(Debug)]
struct Pending {
    held: HeldGraphRequest,
    /// The instance that took it: it is not given to that one again.
    taken_by: Option<String>,
}

impl GraphViewers {
    fn is_empty(&self) -> bool {
        self.registered.is_empty() && self.pending.is_empty() && self.views.is_empty()
    }

    fn retain(&mut self, holders: &HashSet<Uuid>) {
        self.registered.retain(|slot, _| holders.contains(slot));
        self.pending.retain(|slot, _| holders.contains(slot));
        self.views.retain(|slot, _| holders.contains(slot));
    }
}

/// Why a viewer call was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphViewerError {
    #[error("slot {0} does not hold a Reference Graph in the calling window (it changed, closed or moved) — call again")]
    NotAGraph(Uuid),
    #[error("past this call's deadline (or it is no longer waited for) — nothing was changed")]
    PastDeadline,
    #[error("the view of the Reference Graph in slot {slot} is {bytes} bytes, more than {GRAPH_VIEW_MAX_BYTES} — the one reported before it stays")]
    ViewTooLarge { slot: Uuid, bytes: usize },
}

/// `Err` once `deadline` has passed at `now`; `None` = no deadline (a call from inside the window).
pub(crate) fn within(deadline: Option<Instant>, now: Instant) -> Result<(), GraphViewerError> {
    match deadline {
        Some(at) if now >= at => Err(GraphViewerError::PastDeadline),
        _ => Ok(()),
    }
}

impl ViewManager {
    /// The window whose tab holds `slot`, when that slot holds a Reference Graph.
    pub fn graph_slot_window(&self, slot: Uuid) -> Option<WindowLabel> {
        windows_in_order(self).into_iter().find_map(|(label, w)| {
            tabs_of(self, w)
                .any(|(_, v)| {
                    tree::find_slot(&v.layout, slot) == Some(&SlotContent::ReferenceGraph)
                })
                .then(|| label.clone())
        })
    }

    /// The slot's window when it is `caller` — a viewer's call from a window the slot's tab has left (a tab moved
    /// while the call was in flight) must not act on the viewer that window no longer holds.
    fn graph_slot_in(&self, slot: Uuid, caller: &str) -> Option<WindowLabel> {
        self.graph_slot_window(slot).filter(|w| w == caller)
    }

    /// Records `instance` as the viewer mounted in `slot` now (a reload's new instance replaces the old one; the
    /// last-touched value and a pending request stay) and answers the view reported last for that slot, for it to start from. Refused unless the slot holds a Reference Graph in window
    /// `caller`: a late register from the window the tab left would overwrite the new window's viewer.
    pub fn register_graph_viewer(
        &mut self,
        slot: Uuid,
        instance: String,
        caller: &str,
    ) -> Result<Option<String>, GraphViewerError> {
        self.graph_slot_in(slot, caller)
            .ok_or(GraphViewerError::NotAGraph(slot))?;
        self.graph_viewers.registered.insert(slot, instance);
        Ok(self.graph_viewers.views.get(&slot).cloned())
    }

    /// Forgets `instance` for `slot` — only when it is still the registered one (a newer mount is not undone by
    /// the old one's unmount) and the call comes from the slot's window. The last-touched value, a pending request and the
    /// reported view stay: the slot still holds the graph (a tab moved to another window unmounts here and mounts there).
    pub fn unregister_graph_viewer(&mut self, slot: Uuid, instance: &str, caller: &str) {
        if self.is_mounted(slot, instance, caller) {
            self.graph_viewers.registered.remove(&slot);
        }
    }

    fn is_mounted(&self, slot: Uuid, instance: &str, caller: &str) -> bool {
        self.graph_slot_in(slot, caller).is_some()
            && self.graph_viewers.registered.get(&slot).map(String::as_str) == Some(instance)
    }

    /// A pointer-down or wheel inside the viewer: recorded as the Reference Graph touched last (the shared find-and-focus
    /// record) when `instance` is the slot's registered viewer, the call comes from the slot's window, and `at_ms` is not
    /// earlier than the touch held now. Answers whether it was kept.
    pub fn touch_graph_viewer(
        &mut self,
        slot: Uuid,
        instance: &str,
        at_ms: u64,
        caller: &str,
    ) -> bool {
        if !self.is_mounted(slot, instance, caller) {
            return false;
        }
        self.touch_slot(slot, at_ms)
    }

    /// The Reference Graph slot touched last; every model change drops a slot's touch when it stops holding a Reference Graph.
    #[cfg(test)]
    fn last_touched_graph(&self) -> Option<Uuid> {
        self.last_touched(FocusKind::ReferenceGraph)
    }

    /// Holds `request` for the viewer of `slot` (a newer one replaces it) and answers the slot's window — the
    /// caller tells that window's viewer after releasing the lock.
    pub fn queue_graph_request(
        &mut self,
        slot: Uuid,
        request: GraphShowRequest,
    ) -> Result<WindowLabel, GraphViewerError> {
        let window = self
            .graph_slot_window(slot)
            .ok_or(GraphViewerError::NotAGraph(slot))?;
        self.graph_viewers.last_request += 1;
        let held = HeldGraphRequest {
            id: self.graph_viewers.last_request,
            request,
        };
        self.graph_viewers.pending.insert(
            slot,
            Pending {
                held,
                taken_by: None,
            },
        );
        Ok(window)
    }

    /// Hands the pending request of `slot` to its registered viewer, once per instance — only to a call from the slot's
    /// window (an outstanding take from the window a tab just left must not drain the new window's request). It stays pending until
    /// [`Self::report_graph_view`] names it, so a viewer that goes before it applied the request leaves it to the next one.
    pub fn take_graph_request(
        &mut self,
        slot: Uuid,
        instance: &str,
        caller: &str,
    ) -> Option<HeldGraphRequest> {
        if !self.is_mounted(slot, instance, caller) {
            return None;
        }
        let pending = self.graph_viewers.pending.get_mut(&slot)?;
        if pending.taken_by.as_deref() == Some(instance) {
            return None;
        }
        pending.taken_by = Some(instance.to_owned());
        Some(pending.held.clone())
    }

    /// Keeps `view` as what `slot` shows and drops the pending request when it is `applied`, the newest one the viewer is done with; a newer one stays.
    /// Ignored unless `instance` is the slot's registered viewer and the call comes from the slot's window. A view longer than
    /// [`GRAPH_VIEW_MAX_BYTES`] is refused and the one before it stays; `applied` counts all the same.
    pub fn report_graph_view(
        &mut self,
        slot: Uuid,
        instance: &str,
        view: String,
        applied: Option<u64>,
        caller: &str,
    ) -> Result<(), GraphViewerError> {
        if !self.is_mounted(slot, instance, caller) {
            return Ok(());
        }
        let viewers = &mut self.graph_viewers;
        if viewers.pending.get(&slot).map(|p| p.held.id) == applied {
            viewers.pending.remove(&slot);
        }
        if view.len() > GRAPH_VIEW_MAX_BYTES {
            return Err(GraphViewerError::ViewTooLarge {
                slot,
                bytes: view.len(),
            });
        }
        viewers.views.insert(slot, view);
        Ok(())
    }

    /// Hands the view, the pending request and the last touch of slot `from` to slot `to`, which holds the graph of `from` from now on.
    pub(super) fn carry_graph(&mut self, from: Uuid, to: Uuid) {
        let viewers = &mut self.graph_viewers;
        if let Some(view) = viewers.views.remove(&from) {
            viewers.views.insert(to, view);
        }
        if let Some(pending) = viewers.pending.remove(&from) {
            viewers.pending.insert(to, pending);
        }
        self.carry_graph_touch(from, to);
    }

    /// Forgets every view, request and registration: the link stands for another daemon, whose graph has nothing of this one's. A viewer still mounted
    /// is a viewer of the old daemon, so its late report counts for nothing; the page mounts a new one.
    // ADR-0554
    pub(crate) fn forget_graph_viewers(&mut self) {
        self.graph_viewers.retain(&HashSet::new());
    }

    /// The slot a request goes to: the shared find-and-focus choice — the slot touched last while it holds
    /// a Reference Graph, else the first Reference Graph slot in window-number order → tab row → tree preorder; `None` when no window
    /// holds one.
    pub fn chosen_graph_slot(&self) -> Option<(WindowLabel, Uuid)> {
        self.choose_slot(&Wanted::kind(FocusKind::ReferenceGraph), None)
            .map(|c| (c.window, c.slot))
    }

    /// Drops the entries of slots that no longer hold a Reference Graph — called on every model change.
    pub(super) fn prune_graph_viewers(&mut self) {
        if self.graph_viewers.is_empty() {
            return;
        }
        let holders: HashSet<Uuid> = self
            .views
            .values()
            .flat_map(|v| {
                tree::slot_ids(&v.layout).into_iter().filter(|slot| {
                    tree::find_slot(&v.layout, *slot) == Some(&SlotContent::ReferenceGraph)
                })
            })
            .collect();
        self.graph_viewers.retain(&holders);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::layout::manager::MAIN_WINDOW_LABEL;
    use crate::layout::types::SplitDir;

    const MAIN: &str = MAIN_WINDOW_LABEL;

    struct Fixture {
        mgr: ViewManager,
        view: Uuid,
        a: Uuid,
        b: Uuid,
    }

    /// Main's tab split in two, both halves Reference Graphs.
    fn two_graphs() -> Fixture {
        let mut mgr = ViewManager::new();
        let view = mgr.list_tabs(MAIN_WINDOW_LABEL).unwrap().active;
        let a = tree::first_slot_id(&mgr.views[&view].layout);
        let b = mgr.split_slot(view, a, SplitDir::LeftRight).unwrap();
        for slot in [a, b] {
            mgr.set_slot_content(view, slot, SlotContent::ReferenceGraph)
                .unwrap();
        }
        Fixture { mgr, view, a, b }
    }

    /// The request the registered viewer `instance` takes, without its number.
    fn take(
        mgr: &mut ViewManager,
        slot: Uuid,
        instance: &str,
        window: &str,
    ) -> Option<GraphShowRequest> {
        mgr.take_graph_request(slot, instance, window)
            .map(|held| held.request)
    }

    fn report(
        mgr: &mut ViewManager,
        slot: Uuid,
        instance: &str,
        view: &str,
        applied: Option<u64>,
        window: &str,
    ) {
        mgr.report_graph_view(slot, instance, view.into(), applied, window)
            .unwrap();
    }

    fn request(node: &str) -> GraphShowRequest {
        GraphShowRequest {
            target: Some(GraphShowTarget {
                node: node.to_owned(),
                mode: GraphShowMode::Select,
            }),
            search: None,
            fit: false,
        }
    }

    #[test]
    fn a_registration_is_refused_for_a_slot_without_a_graph() {
        let mut f = two_graphs();
        f.mgr
            .set_slot_content(f.view, f.b, SlotContent::Empty)
            .unwrap();
        assert_eq!(
            f.mgr.register_graph_viewer(f.b, "x".into(), MAIN),
            Err(GraphViewerError::NotAGraph(f.b))
        );
        assert_eq!(
            f.mgr
                .register_graph_viewer(Uuid::new_v4(), "x".into(), MAIN)
                .is_err(),
            true
        );
        assert!(f.mgr.register_graph_viewer(f.a, "x".into(), MAIN).is_ok());
    }

    #[test]
    fn a_touch_from_an_instance_that_is_not_registered_is_ignored() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        assert!(!f.mgr.touch_graph_viewer(f.a, "stranger", 10, MAIN));
        assert!(
            !f.mgr.touch_graph_viewer(f.b, "a1", 10, MAIN),
            "b has no viewer"
        );
        assert_eq!(f.mgr.last_touched_graph(), None);
        assert!(f.mgr.touch_graph_viewer(f.a, "a1", 10, MAIN));
        assert_eq!(f.mgr.last_touched_graph(), Some(f.a));
    }

    #[test]
    fn a_late_touch_from_a_closed_viewer_is_ignored() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
        f.mgr.touch_graph_viewer(f.b, "b1", 5, MAIN);
        // a1 unmounts and a2 mounts in the same slot (a webview reload); a1's last touch arrives afterwards.
        f.mgr.unregister_graph_viewer(f.a, "a1", MAIN);
        f.mgr.register_graph_viewer(f.a, "a2".into(), MAIN).unwrap();
        assert!(!f.mgr.touch_graph_viewer(f.a, "a1", 50, MAIN));
        assert_eq!(f.mgr.last_touched_graph(), Some(f.b));
        // The old instance's unmount does not undo the new registration.
        f.mgr.unregister_graph_viewer(f.a, "a1", MAIN);
        assert!(f.mgr.touch_graph_viewer(f.a, "a2", 60, MAIN));
    }

    #[test]
    fn the_touch_that_happened_last_wins_not_the_one_that_arrived_last() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
        // A click on b at 200; the trailing wheel report of a (happened at 150) arrives after it.
        assert!(f.mgr.touch_graph_viewer(f.b, "b1", 200, MAIN));
        assert!(!f.mgr.touch_graph_viewer(f.a, "a1", 150, MAIN));
        assert_eq!(f.mgr.last_touched_graph(), Some(f.b));
    }

    #[test]
    fn a_then_b_then_a_ends_on_a_whatever_order_the_reports_arrive_in() {
        // Wheel only within one second: a's leading report (0), b's leading report (300), a's trailing report (600)
        // — the trailing one arrives a second after a's burst began, after b's.
        for order in [[0usize, 1, 2], [1, 0, 2], [0, 2, 1], [2, 1, 0]] {
            let mut f = two_graphs();
            f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
            f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
            let touches = [(f.a, "a1", 0u64), (f.b, "b1", 300), (f.a, "a1", 600)];
            for i in order {
                let (slot, instance, at) = touches[i];
                f.mgr.touch_graph_viewer(slot, instance, at, MAIN);
            }
            assert_eq!(f.mgr.last_touched_graph(), Some(f.a), "{order:?}");
        }
    }

    #[test]
    fn last_touched_survives_a_reload_and_a_tab_moved_to_another_window() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        f.mgr.touch_graph_viewer(f.a, "a1", 10, MAIN);
        // A reload: the new instance registers, the old one never unregisters.
        f.mgr.register_graph_viewer(f.a, "a2".into(), MAIN).unwrap();
        assert_eq!(f.mgr.last_touched_graph(), Some(f.a));
        // The tab moves to a new window: same slot ids (ADR-0035 dock_tab), the model changes (version bump).
        let docked = f
            .mgr
            .dock(
                f.view,
                crate::layout::manager::DockTo::NewWindow {
                    label: "popup-1".into(),
                },
                crate::layout::manager::FocusPolicy::Keep,
                crate::layout::manager::DockMove::default(),
            )
            .unwrap();
        assert_eq!(docked.window, "popup-1");
        assert_eq!(f.mgr.last_touched_graph(), Some(f.a));
        assert_eq!(f.mgr.graph_slot_window(f.a).as_deref(), Some("popup-1"));
    }

    fn dock_to(mgr: &mut ViewManager, view: Uuid, to: crate::layout::manager::DockTo) {
        mgr.dock(
            view,
            to,
            crate::layout::manager::FocusPolicy::Keep,
            crate::layout::manager::DockMove::default(),
        )
        .unwrap();
    }

    fn new_window(label: &str) -> crate::layout::manager::DockTo {
        crate::layout::manager::DockTo::NewWindow {
            label: label.into(),
        }
    }

    #[test]
    fn a_take_from_the_window_the_tab_left_does_not_drain_the_new_windows_request() {
        let mut f = two_graphs();
        f.mgr
            .register_graph_viewer(f.a, "old".into(), MAIN)
            .unwrap();
        dock_to(&mut f.mgr, f.view, new_window("popup-1"));
        f.mgr.queue_graph_request(f.a, request("n")).unwrap();
        // main's viewer is still registered (its unregister is in flight); its outstanding take arrives first.
        assert_eq!(take(&mut f.mgr, f.a, "old", MAIN), None);
        assert!(
            !f.mgr.touch_graph_viewer(f.a, "old", 5, MAIN),
            "a touch from main too"
        );
        f.mgr
            .register_graph_viewer(f.a, "new".into(), "popup-1")
            .unwrap();
        assert_eq!(take(&mut f.mgr, f.a, "new", "popup-1"), Some(request("n")));
    }

    #[test]
    fn a_late_register_from_the_window_the_tab_left_does_not_overwrite_the_viewer_there_now() {
        let mut f = two_graphs();
        // main → popup-1 → main again (two tab.dock); popup-1's register arrives after main's new viewer registered.
        dock_to(&mut f.mgr, f.view, new_window("popup-1"));
        dock_to(
            &mut f.mgr,
            f.view,
            crate::layout::manager::DockTo::TabBar {
                window: MAIN.into(),
                index: None,
                after: None,
            },
        );
        assert_eq!(f.mgr.graph_slot_window(f.a).as_deref(), Some(MAIN));
        f.mgr
            .register_graph_viewer(f.a, "main-2".into(), MAIN)
            .unwrap();
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "popup".into(), "popup-1"),
            Err(GraphViewerError::NotAGraph(f.a))
        );
        // popup-1's unregister of its own instance does not touch main's either.
        f.mgr.unregister_graph_viewer(f.a, "main-2", "popup-1");
        f.mgr.queue_graph_request(f.a, request("n")).unwrap();
        assert_eq!(take(&mut f.mgr, f.a, "main-2", MAIN), Some(request("n")));
    }

    #[test]
    fn the_chosen_slot_is_the_last_touched_graph_else_the_first_in_order() {
        let mut f = two_graphs();
        assert_eq!(f.mgr.chosen_graph_slot(), Some((MAIN.to_string(), f.a)));
        f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
        f.mgr.touch_graph_viewer(f.b, "b1", 1, MAIN);
        assert_eq!(f.mgr.chosen_graph_slot(), Some((MAIN.to_string(), f.b)));
        for slot in [f.a, f.b] {
            f.mgr
                .set_slot_content(f.view, slot, SlotContent::Empty)
                .unwrap();
        }
        assert_eq!(f.mgr.chosen_graph_slot(), None);
    }

    #[test]
    fn everything_of_a_slot_is_dropped_when_its_graph_leaves_and_a_new_graph_inherits_nothing() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        f.mgr.touch_graph_viewer(f.a, "a1", 10, MAIN);
        f.mgr.queue_graph_request(f.a, request("n")).unwrap();
        f.mgr
            .set_slot_content(f.view, f.a, SlotContent::Empty)
            .unwrap();
        assert_eq!(f.mgr.last_touched_graph(), None);
        f.mgr
            .set_slot_content(f.view, f.a, SlotContent::ReferenceGraph)
            .unwrap();
        assert_eq!(f.mgr.last_touched_graph(), None);
        // The old instance is no longer registered — its late touch is ignored, and the old request is gone.
        assert!(!f.mgr.touch_graph_viewer(f.a, "a1", 20, MAIN));
        f.mgr.register_graph_viewer(f.a, "a2".into(), MAIN).unwrap();
        assert_eq!(take(&mut f.mgr, f.a, "a2", MAIN), None);
    }

    // The showChannel.test.ts contract: an equal happened-at time goes to the later arrival, whatever the window order.
    #[test]
    fn an_equal_time_goes_to_the_later_arrival() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
        assert!(f.mgr.touch_graph_viewer(f.a, "a1", 100, MAIN));
        assert!(f.mgr.touch_graph_viewer(f.b, "b1", 100, MAIN));
        assert_eq!(f.mgr.chosen_graph_slot(), Some((MAIN.to_string(), f.b)));
        assert!(f.mgr.touch_graph_viewer(f.a, "a1", 100, MAIN));
        assert_eq!(f.mgr.chosen_graph_slot(), Some((MAIN.to_string(), f.a)));
    }

    // When the graph touched last closes, the choice is the first graph in window order — not the graph touched before it.
    #[test]
    fn when_the_last_touched_graph_closes_the_choice_falls_back_to_window_order() {
        let mut f = two_graphs();
        let c = f.mgr.split_slot(f.view, f.b, SplitDir::TopBottom).unwrap();
        f.mgr
            .set_slot_content(f.view, c, SlotContent::ReferenceGraph)
            .unwrap();
        f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
        f.mgr.register_graph_viewer(c, "c1".into(), MAIN).unwrap();
        f.mgr.touch_graph_viewer(f.b, "b1", 10, MAIN);
        f.mgr.touch_graph_viewer(c, "c1", 20, MAIN);
        assert_eq!(f.mgr.chosen_graph_slot(), Some((MAIN.to_string(), c)));
        f.mgr.close_slot(f.view, c).unwrap();
        assert_eq!(f.mgr.last_touched_graph(), None);
        assert_eq!(f.mgr.chosen_graph_slot(), Some((MAIN.to_string(), f.a)));
    }

    #[test]
    fn closing_the_slot_drops_its_entries() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
        f.mgr.touch_graph_viewer(f.b, "b1", 10, MAIN);
        f.mgr.close_slot(f.view, f.b).unwrap();
        assert_eq!(f.mgr.last_touched_graph(), None);
        assert!(f.mgr.graph_viewers.is_empty());
    }

    #[test]
    fn one_pending_request_per_slot_the_newer_replaces_it_and_only_the_registered_viewer_takes_it()
    {
        let mut f = two_graphs();
        let window = f.mgr.queue_graph_request(f.a, request("old")).unwrap();
        assert_eq!(window, MAIN_WINDOW_LABEL);
        f.mgr.queue_graph_request(f.a, request("new")).unwrap();
        // Still mounting: nobody registered yet, so nobody takes it.
        assert_eq!(take(&mut f.mgr, f.a, "a1", MAIN), None);
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        assert_eq!(take(&mut f.mgr, f.b, "a1", MAIN), None, "another slot");
        assert_eq!(take(&mut f.mgr, f.a, "a1", MAIN), Some(request("new")));
        assert_eq!(take(&mut f.mgr, f.a, "a1", MAIN), None, "taken once");
    }

    #[test]
    fn a_new_viewer_gets_the_view_reported_last_after_a_move_to_another_window_and_into_a_slot() {
        let mut f = two_graphs();
        let other = f.mgr.create_tab(MAIN_WINDOW_LABEL, None).unwrap();
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN),
            Ok(None)
        );
        report(&mut f.mgr, f.a, "a1", "first", None, MAIN);
        report(&mut f.mgr, f.a, "a1", "second", None, MAIN);

        dock_to(&mut f.mgr, f.view, new_window("popup-1"));
        // The page the tab left goes last or first: either way the view stays.
        f.mgr.unregister_graph_viewer(f.a, "a1", MAIN);
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "a2".into(), "popup-1"),
            Ok(Some("second".into()))
        );
        report(&mut f.mgr, f.a, "a2", "third", None, "popup-1");

        let target = tree::first_slot_id(&f.mgr.views[&other].layout);
        dock_to(
            &mut f.mgr,
            f.view,
            crate::layout::manager::DockTo::Seam {
                target: other,
                anchor: crate::layout::dock::DockAnchor::Slot(target),
                side: crate::layout::dock::DockSide::Left,
                share: crate::layout::dock::DOCK_NEW_SHARE,
            },
        );
        assert_eq!(f.mgr.graph_slot_window(f.a).as_deref(), Some(MAIN));
        f.mgr.unregister_graph_viewer(f.a, "a2", "popup-1");
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "a3".into(), MAIN),
            Ok(Some("third".into()))
        );
        assert_eq!(
            f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN),
            Ok(None),
            "each slot its own"
        );
    }

    #[test]
    fn a_request_taken_but_not_applied_goes_on_to_the_next_viewer_and_an_applied_one_does_not() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        f.mgr.queue_graph_request(f.a, request("n")).unwrap();
        assert_eq!(take(&mut f.mgr, f.a, "a1", MAIN), Some(request("n")));
        // Its data is still loading: what it reports names no request.
        report(&mut f.mgr, f.a, "a1", "loading", None, MAIN);

        dock_to(&mut f.mgr, f.view, new_window("popup-1"));
        f.mgr
            .register_graph_viewer(f.a, "a2".into(), "popup-1")
            .unwrap();
        let held = f.mgr.take_graph_request(f.a, "a2", "popup-1").unwrap();
        assert_eq!(held.request, request("n"));
        report(&mut f.mgr, f.a, "a2", "done", Some(held.id), "popup-1");

        f.mgr
            .register_graph_viewer(f.a, "a3".into(), "popup-1")
            .unwrap();
        assert_eq!(take(&mut f.mgr, f.a, "a3", "popup-1"), None);
    }

    #[test]
    fn a_late_report_does_not_clear_a_newer_request() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        f.mgr.queue_graph_request(f.a, request("old")).unwrap();
        let old = f.mgr.take_graph_request(f.a, "a1", MAIN).unwrap();
        // The same request again is a newer one too.
        f.mgr.queue_graph_request(f.a, request("old")).unwrap();
        report(&mut f.mgr, f.a, "a1", "old shown", Some(old.id), MAIN);
        let new = f.mgr.take_graph_request(f.a, "a1", MAIN).unwrap();
        assert!(new.id > old.id);
        report(&mut f.mgr, f.a, "a1", "old shown", Some(old.id), MAIN);
        f.mgr.register_graph_viewer(f.a, "a2".into(), MAIN).unwrap();
        assert_eq!(f.mgr.take_graph_request(f.a, "a2", MAIN), Some(new));
    }

    #[test]
    fn a_report_from_an_old_instance_or_the_wrong_window_is_ignored() {
        let mut f = two_graphs();
        f.mgr
            .register_graph_viewer(f.a, "old".into(), MAIN)
            .unwrap();
        report(&mut f.mgr, f.a, "old", "kept", None, MAIN);
        f.mgr.queue_graph_request(f.a, request("n")).unwrap();
        let held = f.mgr.take_graph_request(f.a, "old", MAIN).unwrap();

        // The tab left main while the old viewer is still registered there.
        dock_to(&mut f.mgr, f.view, new_window("popup-1"));
        report(&mut f.mgr, f.a, "old", "late", Some(held.id), MAIN);
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "new".into(), "popup-1"),
            Ok(Some("kept".into()))
        );
        report(&mut f.mgr, f.a, "old", "late", Some(held.id), "popup-1");
        report(&mut f.mgr, f.a, "new", "late", Some(held.id), MAIN);
        assert_eq!(
            f.mgr.take_graph_request(f.a, "new", "popup-1"),
            Some(held),
            "nor did they clear the request"
        );
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "newer".into(), "popup-1"),
            Ok(Some("kept".into()))
        );
    }

    #[test]
    fn a_view_over_the_cap_is_refused_the_one_before_stays_and_the_applied_request_still_goes() {
        let mut f = two_graphs();
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        let full = "x".repeat(GRAPH_VIEW_MAX_BYTES);
        report(&mut f.mgr, f.a, "a1", &full, None, MAIN);
        f.mgr.queue_graph_request(f.a, request("n")).unwrap();
        let held = f.mgr.take_graph_request(f.a, "a1", MAIN).unwrap();
        let over = "x".repeat(GRAPH_VIEW_MAX_BYTES + 1);
        assert_eq!(
            f.mgr
                .report_graph_view(f.a, "a1", over.clone(), Some(held.id), MAIN),
            Err(GraphViewerError::ViewTooLarge {
                slot: f.a,
                bytes: over.len()
            })
        );
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "a2".into(), MAIN),
            Ok(Some(full))
        );
        assert_eq!(f.mgr.take_graph_request(f.a, "a2", MAIN), None);
    }

    #[test]
    fn a_closed_graph_and_another_daemon_leave_no_view_behind() {
        let mut f = two_graphs();
        for (slot, instance) in [(f.a, "a1"), (f.b, "b1")] {
            f.mgr
                .register_graph_viewer(slot, instance.into(), MAIN)
                .unwrap();
            report(&mut f.mgr, slot, instance, "shown", None, MAIN);
        }
        for content in [SlotContent::Empty, SlotContent::ReferenceGraph] {
            f.mgr.set_slot_content(f.view, f.a, content).unwrap();
        }
        assert_eq!(
            f.mgr.register_graph_viewer(f.a, "a2".into(), MAIN),
            Ok(None)
        );

        f.mgr.queue_graph_request(f.b, request("n")).unwrap();
        f.mgr.forget_graph_viewers();
        report(&mut f.mgr, f.b, "b1", "late", None, MAIN);
        assert_eq!(
            f.mgr.register_graph_viewer(f.b, "b2".into(), MAIN),
            Ok(None)
        );
        assert_eq!(f.mgr.take_graph_request(f.b, "b2", MAIN), None);

        report(&mut f.mgr, f.b, "b2", "shown", None, MAIN);
        for slot in [f.a, f.b] {
            f.mgr
                .set_slot_content(f.view, slot, SlotContent::Empty)
                .unwrap();
        }
        assert!(f.mgr.graph_viewers.is_empty());
    }

    #[test]
    fn a_deadline_holds_from_its_instant_on() {
        let now = Instant::now();
        assert_eq!(within(Some(now), now), Err(GraphViewerError::PastDeadline));
        assert_eq!(within(Some(now + Duration::from_secs(1)), now), Ok(()));
        assert_eq!(within(None, now), Ok(()));
    }

    #[test]
    fn a_request_for_a_slot_without_a_graph_is_refused() {
        let mut f = two_graphs();
        f.mgr
            .set_slot_content(f.view, f.a, SlotContent::Empty)
            .unwrap();
        assert_eq!(
            f.mgr.queue_graph_request(f.a, request("n")),
            Err(GraphViewerError::NotAGraph(f.a))
        );
    }
}

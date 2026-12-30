//! The shell's memory for `referenceGraph.show` and a person's "Show in reference graph", which each drive one Reference Graph viewer: which
//! viewer instance is mounted in each graph slot and in the graph window, and one pending request per viewer. Which **slot** was touched last is
//! the shared find-and-focus record (`super::find_focus`) — this module only checks a touch before handing it there; the window's last touch is
//! kept here and compared with it.
//!
//! ## Rules (invariants)
//! - **A viewer id** names a viewer: a slot's is its slot id, the graph window's is one made here for that window.
//! - **Memory only, never persisted.** The fields live in [`ViewManager`] beside `agent_names` / `closing` and are left
//!   out of every save; an app restart starts empty, a webview reload leaves them as they are.
//! - **Entries exist only for slots that hold a Reference Graph, and for the graph window.** A registration and a request are refused for any
//!   other slot, and every model change ([`ViewManager::bump_version`]) drops the entries of slots that stopped holding
//!   one or closed — the find-and-focus entry with them, so a new graph in the same slot inherits nothing, even a late
//!   touch (its old instance is no longer registered). That bounds every map by the number of viewers.
//! - **The graph window is not in the layout model** (`crate::reference_graph_window`): it has one entry — id, label, last touch — which goes in
//!   before the window is built and which no model change touches. It leaves by its label, so a late `Destroyed` of an earlier window
//!   takes nothing from a new one. An entry whose window the light-window ledger no longer holds counts as not open.
//! - **Under the layout lock only.** Every read and write goes through the `LayoutState` mutex; the event that tells a
//!   viewer to take its request is emitted by the caller after the lock is released.
//! - **The latest touch wins by when it happened** (epoch ms the viewer stamped), not by arrival, so a delayed wheel
//!   report cannot overwrite a later click; a touch from an instance that is not the viewer's registered one is ignored.
//!   An equal time goes to the later arrival. The find-and-focus record keeps one graph slot, so when the slot touched last closes the
//!   choice among the slots falls back to window order (`super::find_focus` rules).
//! - **Deadline.** The change a bus call makes takes the bridge's monotonic deadline for that request id and is refused once it has passed.
//!   A call made inside the window has no bridge seat and passes `None`.
// ADR-0427 · ADR-0591

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use uuid::Uuid;

use super::find_focus::{Candidate, FocusKind, Wanted};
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

/// One request for a viewer, held until that viewer takes it. The shell does not read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct GraphShowRequest {
    pub target: Option<GraphShowTarget>,
    /// The search text to put in the viewer's search box.
    pub search: Option<String>,
    /// Fit the visible graph to the view after the rest is applied.
    pub fit: bool,
}

/// Where a request went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct GraphShown {
    /// The label of the window the viewer is in.
    pub window: String,
    /// `None` = the graph window.
    pub slot: Option<Uuid>,
    /// A viewer was opened for this request.
    pub opened: bool,
}

/// The viewer a request goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphViewer {
    Slot {
        window: WindowLabel,
        slot: Uuid,
    },
    /// The graph window, open or not.
    Window,
}

/// The graph window's entry.
#[derive(Debug)]
struct GraphWindow {
    viewer: Uuid,
    label: String,
    /// (time, arrival) of its last touch — compared with `Candidate::rank`.
    touched: Option<(u64, u64)>,
}

/// The state (module header). Kept in [`ViewManager`]; reached through its methods below.
#[derive(Debug, Default)]
pub struct GraphViewers {
    /// Viewer → the instance id of the viewer mounted there now.
    registered: HashMap<Uuid, String>,
    pending: HashMap<Uuid, GraphShowRequest>,
    window: Option<GraphWindow>,
}

impl GraphViewers {
    fn is_empty(&self) -> bool {
        self.registered.is_empty() && self.pending.is_empty()
    }

    /// Keeps only the entries of slots in `holders` and those of the graph window.
    fn retain(&mut self, holders: &HashSet<Uuid>) {
        let window = self.window.as_ref().map(|w| w.viewer);
        let stays = |viewer: &Uuid| holders.contains(viewer) || Some(*viewer) == window;
        self.registered.retain(|viewer, _| stays(viewer));
        self.pending.retain(|viewer, _| stays(viewer));
    }

    fn drop_window(&mut self) {
        if let Some(gone) = self.window.take() {
            self.registered.remove(&gone.viewer);
            self.pending.remove(&gone.viewer);
        }
    }
}

/// Why a viewer call was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GraphViewerError {
    #[error("{0} is no Reference Graph viewer of the calling window (its slot changed, closed or moved) — call again")]
    NotAGraph(Uuid),
    #[error("past this call's deadline (or it is no longer waited for) — nothing was changed")]
    PastDeadline,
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

    /// The window viewer `viewer` is in.
    fn graph_viewer_window(&self, viewer: Uuid) -> Option<WindowLabel> {
        match &self.graph_viewers.window {
            Some(window) if window.viewer == viewer => Some(window.label.clone()),
            _ => self.graph_slot_window(viewer),
        }
    }

    /// The viewer's window when it is `caller` — a viewer's call from a window the slot's tab has left (a tab moved
    /// while the call was in flight) must not act on the viewer that window no longer holds.
    fn graph_viewer_in(&self, viewer: Uuid, caller: &str) -> Option<WindowLabel> {
        self.graph_viewer_window(viewer).filter(|w| w == caller)
    }

    /// Records `instance` as the viewer mounted as `viewer` now (a reload's new instance replaces the old one; the
    /// last-touched value and a pending request stay). Refused unless `viewer` is the graph window `caller` or a slot holding a Reference
    /// Graph in window `caller`: a late register from the window the tab left would overwrite the new window's viewer.
    pub fn register_graph_viewer(
        &mut self,
        viewer: Uuid,
        instance: String,
        caller: &str,
    ) -> Result<(), GraphViewerError> {
        self.graph_viewer_in(viewer, caller)
            .ok_or(GraphViewerError::NotAGraph(viewer))?;
        self.graph_viewers.registered.insert(viewer, instance);
        Ok(())
    }

    /// Forgets `instance` for `viewer` — only when it is still the registered one (a newer mount is not undone by
    /// the old one's unmount) and the call comes from the viewer's window. The last-touched value and a pending request
    /// stay: the slot still holds the graph (a tab moved to another window unmounts here and mounts there).
    pub fn unregister_graph_viewer(&mut self, viewer: Uuid, instance: &str, caller: &str) {
        if self.is_mounted(viewer, instance, caller) {
            self.graph_viewers.registered.remove(&viewer);
        }
    }

    fn is_mounted(&self, viewer: Uuid, instance: &str, caller: &str) -> bool {
        self.graph_viewer_in(viewer, caller).is_some()
            && self
                .graph_viewers
                .registered
                .get(&viewer)
                .map(String::as_str)
                == Some(instance)
    }

    /// A pointer-down or wheel inside the viewer: recorded as the Reference Graph touched last when `instance` is the registered viewer, the
    /// call comes from the viewer's window, and `at_ms` is not earlier than the touch held now — for a slot in the find-and-focus record, for
    /// the graph window here. Answers whether it was kept.
    pub fn touch_graph_viewer(
        &mut self,
        viewer: Uuid,
        instance: &str,
        at_ms: u64,
        caller: &str,
    ) -> bool {
        if !self.is_mounted(viewer, instance, caller) {
            return false;
        }
        if self.graph_window_viewer(caller) == Some(viewer) {
            self.touch_graph_window(at_ms)
        } else {
            self.touch_slot(viewer, at_ms)
        }
    }

    /// The Reference Graph slot touched last; every model change drops a slot's touch when it stops holding a Reference Graph.
    #[cfg(test)]
    fn last_touched_graph(&self) -> Option<Uuid> {
        self.last_touched(FocusKind::ReferenceGraph)
    }

    /// Holds `request` for `viewer` (a newer one replaces it) and answers that viewer's window — the
    /// caller tells that window's viewer after releasing the lock.
    pub fn queue_graph_request(
        &mut self,
        viewer: Uuid,
        request: GraphShowRequest,
    ) -> Result<WindowLabel, GraphViewerError> {
        let window = self
            .graph_viewer_window(viewer)
            .ok_or(GraphViewerError::NotAGraph(viewer))?;
        self.graph_viewers.pending.insert(viewer, request);
        Ok(window)
    }

    /// Hands the pending request of `viewer` to its registered instance, once — only to a call from the
    /// viewer's window (an outstanding take from the window a tab just left must not drain the new window's request).
    pub fn take_graph_request(
        &mut self,
        viewer: Uuid,
        instance: &str,
        caller: &str,
    ) -> Option<GraphShowRequest> {
        if !self.is_mounted(viewer, instance, caller) {
            return None;
        }
        self.graph_viewers.pending.remove(&viewer)
    }

    /// The slot a request goes to where only slots count: the shared find-and-focus choice — the slot touched last while it holds
    /// a Reference Graph, else the first Reference Graph slot in window-number order → tab row → tree preorder; `None` when no window
    /// holds one.
    pub fn chosen_graph_slot(&self) -> Option<(WindowLabel, Uuid)> {
        self.graph_slot_choice().map(|c| (c.window, c.slot))
    }

    fn graph_slot_choice(&self) -> Option<Candidate> {
        self.choose_slot(&Wanted::kind(FocusKind::ReferenceGraph), None)
    }

    /// The viewer an LLM's `referenceGraph.show` drives: the one touched last, slot or window, else the first graph slot
    /// ([`Self::chosen_graph_slot`]), else the graph window. `open` = the label of the graph window the light-window ledger holds.
    pub fn choose_graph_viewer(&self, open: Option<&str>) -> GraphViewer {
        let window = self
            .graph_viewers
            .window
            .as_ref()
            .filter(|w| open == Some(w.label.as_str()))
            .and_then(|w| w.touched);
        match self.graph_slot_choice() {
            Some(slot) if slot.rank() >= window => GraphViewer::Slot {
                window: slot.window,
                slot: slot.slot,
            },
            _ => GraphViewer::Window,
        }
    }

    // ── The graph window ──

    /// Enters a graph window about to be built, with the request its page takes once it registers, and answers its viewer id. The entry of
    /// an earlier window goes.
    pub fn enter_graph_window(&mut self, label: &str, request: GraphShowRequest) -> Uuid {
        self.graph_viewers.drop_window();
        let viewer = Uuid::new_v4();
        self.graph_viewers.window = Some(GraphWindow {
            viewer,
            label: label.to_owned(),
            touched: None,
        });
        self.graph_viewers.pending.insert(viewer, request);
        viewer
    }

    /// The viewer id of graph window `label`; `None` = that window is not the one entered.
    pub fn graph_window_viewer(&self, label: &str) -> Option<Uuid> {
        self.graph_viewers
            .window
            .as_ref()
            .filter(|w| w.label == label)
            .map(|w| w.viewer)
    }

    /// Counts the graph window as touched at `at_ms` unless a later touch of it is held. Answers whether it was kept.
    pub fn touch_graph_window(&mut self, at_ms: u64) -> bool {
        let arrival = self.next_arrival();
        let Some(window) = &mut self.graph_viewers.window else {
            return false;
        };
        let kept = window.touched.is_none_or(|(held, _)| held <= at_ms);
        if kept {
            window.touched = Some((at_ms, arrival));
        }
        kept
    }

    /// Drops the entry of graph window `label` with its request: the window is gone or could not be built.
    pub fn forget_graph_window(&mut self, label: &str) {
        if self.graph_window_viewer(label).is_some() {
            self.graph_viewers.drop_window();
        }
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
        assert_eq!(f.mgr.take_graph_request(f.a, "old", MAIN), None);
        assert!(
            !f.mgr.touch_graph_viewer(f.a, "old", 5, MAIN),
            "a touch from main too"
        );
        f.mgr
            .register_graph_viewer(f.a, "new".into(), "popup-1")
            .unwrap();
        assert_eq!(
            f.mgr.take_graph_request(f.a, "new", "popup-1"),
            Some(request("n"))
        );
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
        assert_eq!(
            f.mgr.take_graph_request(f.a, "main-2", MAIN),
            Some(request("n"))
        );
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
        assert_eq!(f.mgr.take_graph_request(f.a, "a2", MAIN), None);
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
        assert_eq!(f.mgr.take_graph_request(f.a, "a1", MAIN), None);
        f.mgr.register_graph_viewer(f.a, "a1".into(), MAIN).unwrap();
        assert_eq!(
            f.mgr.take_graph_request(f.b, "a1", MAIN),
            None,
            "another slot"
        );
        assert_eq!(
            f.mgr.take_graph_request(f.a, "a1", MAIN),
            Some(request("new"))
        );
        assert_eq!(
            f.mgr.take_graph_request(f.a, "a1", MAIN),
            None,
            "taken once"
        );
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

    // ── The graph window (ADR-0591) ──

    const WINDOW: &str = "light-00000001-1";

    #[test]
    fn a_page_that_registers_before_its_window_is_built_takes_the_request_once() {
        let mut f = two_graphs();
        let viewer = f.mgr.enter_graph_window(WINDOW, request("n"));
        assert_eq!(f.mgr.graph_window_viewer(WINDOW), Some(viewer));
        assert_eq!(
            f.mgr.register_graph_viewer(viewer, "w".into(), MAIN),
            Err(GraphViewerError::NotAGraph(viewer)),
            "another window is not that viewer"
        );
        f.mgr
            .register_graph_viewer(viewer, "w".into(), WINDOW)
            .unwrap();
        assert_eq!(f.mgr.take_graph_request(viewer, "w", MAIN), None);
        assert_eq!(
            f.mgr.take_graph_request(viewer, "w", WINDOW),
            Some(request("n"))
        );
        assert_eq!(f.mgr.take_graph_request(viewer, "w", WINDOW), None);
    }

    #[test]
    fn a_layout_change_leaves_the_graph_window_alone() {
        let mut f = two_graphs();
        let viewer = f.mgr.enter_graph_window(WINDOW, request("n"));
        f.mgr
            .register_graph_viewer(viewer, "w".into(), WINDOW)
            .unwrap();
        f.mgr.close_slot(f.view, f.b).unwrap();
        assert_eq!(
            f.mgr.take_graph_request(viewer, "w", WINDOW),
            Some(request("n"))
        );
        assert!(f.mgr.touch_graph_viewer(viewer, "w", 5, WINDOW));
    }

    #[test]
    fn the_viewer_touched_last_is_chosen_whether_slot_or_window() {
        let mut f = two_graphs();
        let slot = |slot| GraphViewer::Slot {
            window: MAIN.to_string(),
            slot,
        };
        let viewer = f.mgr.enter_graph_window(WINDOW, request("n"));
        f.mgr
            .register_graph_viewer(viewer, "w".into(), WINDOW)
            .unwrap();
        f.mgr.register_graph_viewer(f.b, "b1".into(), MAIN).unwrap();
        assert_eq!(
            f.mgr.choose_graph_viewer(Some(WINDOW)),
            slot(f.a),
            "none touched"
        );
        assert!(f.mgr.touch_graph_viewer(viewer, "w", 10, WINDOW));
        assert_eq!(f.mgr.choose_graph_viewer(Some(WINDOW)), GraphViewer::Window);
        f.mgr.touch_graph_viewer(f.b, "b1", 20, MAIN);
        assert_eq!(f.mgr.choose_graph_viewer(Some(WINDOW)), slot(f.b));
        // A trailing wheel report that happened before b's click changes nothing.
        f.mgr.touch_graph_viewer(viewer, "w", 15, WINDOW);
        assert_eq!(f.mgr.choose_graph_viewer(Some(WINDOW)), slot(f.b));
        // An equal time goes to the later arrival.
        f.mgr.touch_graph_viewer(viewer, "w", 20, WINDOW);
        assert_eq!(f.mgr.choose_graph_viewer(Some(WINDOW)), GraphViewer::Window);
        assert!(
            !f.mgr.touch_graph_viewer(viewer, "w", 19, WINDOW),
            "earlier than the one held"
        );
        // The ledger holds no window, or another one: this entry's window is gone.
        assert_eq!(f.mgr.choose_graph_viewer(None), slot(f.b));
        assert_eq!(
            f.mgr.choose_graph_viewer(Some("light-00000001-2")),
            slot(f.b)
        );
    }

    #[test]
    fn without_a_graph_slot_the_window_is_chosen() {
        let mgr = ViewManager::new();
        assert_eq!(mgr.choose_graph_viewer(None), GraphViewer::Window);
    }

    #[test]
    fn a_window_leaves_by_its_label_so_a_late_destroyed_takes_nothing_from_a_new_one() {
        let mut f = two_graphs();
        let old = f.mgr.enter_graph_window(WINDOW, request("old"));
        let new = f.mgr.enter_graph_window("light-00000001-2", request("new"));
        assert_ne!(old, new);
        assert_eq!(
            f.mgr.register_graph_viewer(old, "w".into(), WINDOW),
            Err(GraphViewerError::NotAGraph(old))
        );
        f.mgr.forget_graph_window(WINDOW);
        f.mgr
            .register_graph_viewer(new, "w".into(), "light-00000001-2")
            .unwrap();
        assert_eq!(
            f.mgr.take_graph_request(new, "w", "light-00000001-2"),
            Some(request("new"))
        );
        f.mgr.forget_graph_window("light-00000001-2");
        assert_eq!(f.mgr.graph_window_viewer("light-00000001-2"), None);
        assert!(
            f.mgr.graph_viewers.is_empty(),
            "its request and instance too"
        );
    }
}

//! Find-and-focus — the shared "slot of this kind focused or touched last" record (PRD R59 ②): one recency entry per live slot,
//! one candidate-selection core. The Reference Graph's touches (`reference_graph.rs`), the focus reports of Library and Agent
//! Presets slots and the bus `slot.focusLast` all read and write this one record.
//!
//! ## Rules (invariants)
//! - **Memory only, never persisted**, like the graph viewers' registrations; an app restart starts empty.
//! - **An entry is bound to the slot's content identity** (kind + key — the library number, the agent id; the graph has no key):
//!   every model change (`ViewManager::bump_version`) drops the entries of slots that closed or whose identity changed, so
//!   agent B in the slot that showed agent A inherits nothing.
//! - **A report is checked before it is recorded**: it must come from the slot's own window, carry the slot's live content
//!   generation (`ViewSnapshot::slot_generations`) — a report sent for content a write has replaced since is dropped — and not
//!   be earlier than the time held for that slot (the latest touch wins by when it happened, not by arrival; an equal time goes
//!   to the later arrival).
//! - **The Reference Graph keeps one entry for its kind** — a graph touch replaces the other graph slots' entries and is refused
//!   when another graph slot holds a later time, so when the graph touched last closes the choice falls back to window order,
//!   never to the graph touched before it (ADR-0493).
//! - **Content generations** are kept for every slot of every view (`ViewManager::content_generations`) and pruned on every model
//!   change by the slots that still exist — a slot that moves between views (seam docking, a tab moved whole) keeps its generation.
//! - **Choosing** filters the live slots by kind, key and an excluded slot and takes the most recent; when none of them was ever
//!   touched, the first in window-number order → tab row → tree preorder. A caller may prefer an unlocked library slot (ADR-0524):
//!   the first unlocked one in that order, else the first. Slots in no window (the pop-out's temporary view) are
//!   never candidates.
//! - **Writers:** `report_focus` (the webview's `slot_focus_report`), `ViewManager::touch_graph_viewer` (the graph's pointer-down
//!   and wheel) and `apply::reveal_slot` — a slot the shell shows counts as focused: `slot.openUnique`, `slot.focusLast`,
//!   `libraryView.open`, `libraryView.reveal` and `agentPresets.open`.
//! - Under the layout lock only, like every `ViewManager` method.
// ADR-0493 · ADR-0427

use std::collections::{HashMap, HashSet};

use uuid::Uuid;

use super::manager::{ViewId, ViewManager, WindowLabel};
use super::target::{tabs_of, windows_in_order};
use super::tree;
use super::types::SlotContent;

/// The slot kinds find-and-focus knows — the kinds with a consumer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FocusKind {
    Library,
    AgentPresets,
    ReferenceGraph,
}

/// A slot's content identity as find-and-focus sees it — kind + key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identity {
    Library(u8),
    AgentPresets(String),
    ReferenceGraph,
}

impl Identity {
    /// `None` for content find-and-focus does not track.
    pub fn of(content: &SlotContent) -> Option<Self> {
        match content {
            SlotContent::Library { number } => Some(Identity::Library(*number)),
            SlotContent::AgentPresets { agent_id } => {
                Some(Identity::AgentPresets(agent_id.clone()))
            }
            SlotContent::ReferenceGraph => Some(Identity::ReferenceGraph),
            SlotContent::Empty
            | SlotContent::Agent { .. }
            | SlotContent::AgentList
            | SlotContent::Usage { .. }
            | SlotContent::Settings { .. } => None,
        }
    }

    pub fn kind(&self) -> FocusKind {
        match self {
            Identity::Library(_) => FocusKind::Library,
            Identity::AgentPresets(_) => FocusKind::AgentPresets,
            Identity::ReferenceGraph => FocusKind::ReferenceGraph,
        }
    }
}

/// What a caller looks for: a kind, optionally narrowed to one library number or one agent. `prefer_unlocked` = the choice takes
/// a library slot whose editor is not locked before any locked one (it narrows nothing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub kind: FocusKind,
    pub library: Option<u8>,
    pub agent: Option<String>,
    // ADR-0524
    pub prefer_unlocked: bool,
}

impl Wanted {
    pub fn kind(kind: FocusKind) -> Self {
        Wanted {
            kind,
            library: None,
            agent: None,
            prefer_unlocked: false,
        }
    }

    fn matches(&self, identity: &Identity) -> bool {
        identity.kind() == self.kind
            && match identity {
                Identity::Library(number) => self.library.is_none_or(|want| want == *number),
                Identity::AgentPresets(agent) => {
                    self.agent.as_deref().is_none_or(|want| want == agent)
                }
                Identity::ReferenceGraph => true,
            }
    }
}

/// One live slot that matched, with the time it was last focused or touched (`None` = never in this run).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub window: WindowLabel,
    pub view: ViewId,
    pub slot: Uuid,
    pub identity: Identity,
    pub touched_at: Option<u64>,
    // (time, arrival) of the touch — the order key; `None` = never touched.
    rank: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Touched {
    identity: Identity,
    at_ms: u64,
    /// Arrival number — breaks a tie of `at_ms` toward the later arrival.
    arrival: u64,
}

/// The record (module header). Kept in [`ViewManager`]; reached through its methods below.
#[derive(Debug, Default)]
pub struct Recency {
    touched: HashMap<Uuid, Touched>,
    arrivals: u64,
}

/// Why a focus report was not recorded — none is an error for the reporter (a late report is normal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportDropped {
    /// The slot is not in the reporting window now (closed, or its tab moved while the report was in flight).
    NotInWindow,
    /// The slot holds content that does not report (only Library and Agent Presets slots do).
    NotReported,
    /// The generation is not the slot's live one — its content was rewritten after the report was sent.
    StaleGeneration,
    /// Earlier than the time held for that slot.
    Earlier,
}

impl ViewManager {
    /// The live slots matching `wanted`, `exclude` left out, in window-number order → tab row → tree preorder.
    pub fn candidates(&self, wanted: &Wanted, exclude: Option<Uuid>) -> Vec<Candidate> {
        let mut found = Vec::new();
        for (label, window) in windows_in_order(self) {
            for (_, view) in tabs_of(self, window) {
                for slot in tree::slot_ids(&view.layout) {
                    if Some(slot) == exclude {
                        continue;
                    }
                    let Some(identity) = tree::find_slot(&view.layout, slot).and_then(Identity::of)
                    else {
                        continue;
                    };
                    if !wanted.matches(&identity) {
                        continue;
                    }
                    let rank = self
                        .recency
                        .touched
                        .get(&slot)
                        .filter(|t| t.identity == identity)
                        .map(|t| (t.at_ms, t.arrival));
                    found.push(Candidate {
                        window: label.clone(),
                        view: view.id,
                        slot,
                        identity,
                        touched_at: rank.map(|(at_ms, _)| at_ms),
                        rank,
                    });
                }
            }
        }
        found
    }

    /// The candidates most recent first (an equal time: the later arrival first); the never-touched ones after them in window
    /// order (the sort is stable).
    pub fn recency_order(&self, wanted: &Wanted, exclude: Option<Uuid>) -> Vec<Candidate> {
        let mut found = self.candidates(wanted, exclude);
        found.sort_by(|a, b| b.rank.cmp(&a.rank));
        found
    }

    /// The shared choice: the most recently focused or touched match, else the first match in window order, else `None`. With
    /// `prefer_unlocked`, the first library slot in that order whose editor is not locked, else the first one.
    pub fn choose_slot(&self, wanted: &Wanted, exclude: Option<Uuid>) -> Option<Candidate> {
        let mut order = self.recency_order(wanted, exclude);
        // ADR-0524: the "N unsaved" list shows a preset where the editor follows the selection.
        let unlocked = order.iter().position(|c| match c.identity {
            Identity::Library(number) => !self.library_locked(number),
            Identity::AgentPresets(_) | Identity::ReferenceGraph => true,
        });
        match (wanted.prefer_unlocked, unlocked) {
            (true, Some(at)) => Some(order.swap_remove(at)),
            _ => order.into_iter().next(),
        }
    }

    /// The slot of `kind` touched last, if one was touched since it got its content.
    #[cfg(test)]
    pub(super) fn last_touched(&self, kind: FocusKind) -> Option<Uuid> {
        self.recency_order(&Wanted::kind(kind), None)
            .into_iter()
            .next()
            .filter(|c| c.touched_at.is_some())
            .map(|c| c.slot)
    }

    /// The content generation of `slot` — `0` until a write in this run.
    pub fn content_generation(&self, slot: Uuid) -> u64 {
        self.content_generations.get(&slot).copied().unwrap_or(0)
    }

    /// Records a touch of the live slot `slot` at `at_ms` under its current identity — unless the slot holds no tracked
    /// content or the time is earlier than the one held for it (for a Reference Graph: than the one held for any graph slot,
    /// whose entries it then replaces — module rules). Answers whether it was recorded. The caller has checked who sent it.
    pub(super) fn touch_slot(&mut self, slot: Uuid, at_ms: u64) -> bool {
        let Some(identity) = self.live_identity(slot) else {
            return false;
        };
        let sole = identity.kind() == FocusKind::ReferenceGraph;
        let earlier = self.recency.touched.iter().any(|(held_slot, held)| {
            let same = if sole {
                held.identity.kind() == FocusKind::ReferenceGraph
            } else {
                *held_slot == slot && held.identity == identity
            };
            same && held.at_ms > at_ms
        });
        if earlier {
            return false;
        }
        if sole {
            self.recency
                .touched
                .retain(|_, held| held.identity.kind() != FocusKind::ReferenceGraph);
        }
        self.recency.arrivals += 1;
        let arrival = self.recency.arrivals;
        self.recency.touched.insert(
            slot,
            Touched {
                identity,
                at_ms,
                arrival,
            },
        );
        true
    }

    /// A focus report from a Library or Agent Presets slot's window (module rules). `caller` = the reporting window's label.
    pub fn report_focus(
        &mut self,
        slot: Uuid,
        generation: u64,
        at_ms: u64,
        caller: &str,
    ) -> Result<(), ReportDropped> {
        if self.slot_window(slot).as_deref() != Some(caller) {
            return Err(ReportDropped::NotInWindow);
        }
        match self.live_identity(slot) {
            Some(Identity::Library(_) | Identity::AgentPresets(_)) => {}
            Some(Identity::ReferenceGraph) | None => return Err(ReportDropped::NotReported),
        }
        if generation != self.content_generation(slot) {
            return Err(ReportDropped::StaleGeneration);
        }
        if self.touch_slot(slot, at_ms) {
            Ok(())
        } else {
            Err(ReportDropped::Earlier)
        }
    }

    /// The window whose tab holds `slot` now.
    pub fn slot_window(&self, slot: Uuid) -> Option<WindowLabel> {
        self.slot_place(slot).map(|(window, _)| window)
    }

    /// (window, tab) of a live slot.
    pub fn slot_place(&self, slot: Uuid) -> Option<(WindowLabel, ViewId)> {
        windows_in_order(self).into_iter().find_map(|(label, w)| {
            tabs_of(self, w)
                .find(|(_, v)| tree::contains_slot(&v.layout, slot))
                .map(|(_, v)| (label.clone(), v.id))
        })
    }

    fn live_identity(&self, slot: Uuid) -> Option<Identity> {
        let (_, view) = self.slot_place(slot)?;
        tree::find_slot(&self.views.get(&view)?.layout, slot).and_then(Identity::of)
    }

    /// Drops the entries of slots that closed or whose identity changed — called on every model change.
    pub(super) fn prune_recency(&mut self) {
        if self.recency.touched.is_empty() {
            return;
        }
        let live: HashMap<Uuid, Identity> = self
            .views
            .values()
            .filter(|v| self.view_owner.contains_key(&v.id))
            .flat_map(|v| {
                tree::slot_ids(&v.layout).into_iter().filter_map(|slot| {
                    tree::find_slot(&v.layout, slot)
                        .and_then(Identity::of)
                        .map(|identity| (slot, identity))
                })
            })
            .collect();
        self.recency
            .touched
            .retain(|slot, t| live.get(slot) == Some(&t.identity));
    }

    /// Hands the touch of the Reference Graph in slot `from`, its time and arrival kept, to slot `to`, which holds that graph from now on.
    pub(super) fn carry_graph_touch(&mut self, from: Uuid, to: Uuid) {
        let touched = &mut self.recency.touched;
        if touched
            .get(&from)
            .is_some_and(|held| held.identity == Identity::ReferenceGraph)
        {
            if let Some(held) = touched.remove(&from) {
                touched.insert(to, held);
            }
        }
    }

    /// Drops the content generations of slots no view holds — called on every model change. Every view counts, the pop-out's
    /// temporary view included, so a slot that moved between views keeps its generation (module rules).
    pub(super) fn prune_generations(&mut self) {
        let held: HashSet<Uuid> = self
            .views
            .values()
            .flat_map(|v| tree::slot_ids(&v.layout))
            .collect();
        self.content_generations
            .retain(|slot, _| held.contains(slot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::manager::MAIN_WINDOW_LABEL;
    use crate::layout::types::SplitDir;

    const MAIN: &str = MAIN_WINDOW_LABEL;

    struct Fixture {
        mgr: ViewManager,
        view: Uuid,
        a: Uuid,
        b: Uuid,
        c: Uuid,
    }

    /// Main's tab split in three: a = Library 1, b = Library 2, c = agent A's presets.
    fn three() -> Fixture {
        let mut mgr = ViewManager::new();
        let view = mgr.list_tabs(MAIN).unwrap().active;
        let a = tree::first_slot_id(&mgr.views[&view].layout);
        let b = mgr.split_slot(view, a, SplitDir::LeftRight).unwrap();
        let c = mgr.split_slot(view, b, SplitDir::TopBottom).unwrap();
        mgr.set_slot_content(view, a, SlotContent::Library { number: 1 })
            .unwrap();
        mgr.set_slot_content(view, b, SlotContent::Library { number: 2 })
            .unwrap();
        mgr.set_slot_content(
            view,
            c,
            SlotContent::AgentPresets {
                agent_id: "A".into(),
            },
        )
        .unwrap();
        Fixture { mgr, view, a, b, c }
    }

    fn report(mgr: &mut ViewManager, slot: Uuid, at: u64) -> Result<(), ReportDropped> {
        let generation = mgr.content_generation(slot);
        mgr.report_focus(slot, generation, at, MAIN)
    }

    fn library(number: Option<u8>) -> Wanted {
        Wanted {
            library: number,
            ..Wanted::kind(FocusKind::Library)
        }
    }

    #[test]
    fn untouched_slots_fall_back_to_window_order() {
        let f = three();
        assert_eq!(f.mgr.choose_slot(&library(None), None).unwrap().slot, f.a);
        assert_eq!(f.mgr.last_touched(FocusKind::Library), None);
    }

    #[test]
    fn the_most_recent_report_wins_and_the_order_lists_the_rest() {
        let mut f = three();
        report(&mut f.mgr, f.a, 10).unwrap();
        report(&mut f.mgr, f.b, 20).unwrap();
        let order: Vec<Uuid> = f
            .mgr
            .recency_order(&library(None), None)
            .into_iter()
            .map(|c| c.slot)
            .collect();
        assert_eq!(order, vec![f.b, f.a]);
        assert_eq!(f.mgr.last_touched(FocusKind::Library), Some(f.b));
    }

    // PRD R24: the editor inside Library 2 takes the first library slot that is not its own.
    #[test]
    fn exclude_leaves_the_callers_own_slot_out() {
        let mut f = three();
        report(&mut f.mgr, f.a, 10).unwrap();
        report(&mut f.mgr, f.b, 20).unwrap();
        assert_eq!(
            f.mgr.choose_slot(&library(None), Some(f.b)).unwrap().slot,
            f.a
        );
        assert_eq!(f.mgr.choose_slot(&library(Some(2)), Some(f.b)), None);
    }

    #[test]
    fn a_key_narrows_the_choice() {
        let mut f = three();
        report(&mut f.mgr, f.b, 20).unwrap();
        assert_eq!(
            f.mgr.choose_slot(&library(Some(1)), None).unwrap().slot,
            f.a
        );
        let presets = Wanted {
            agent: Some("A".into()),
            ..Wanted::kind(FocusKind::AgentPresets)
        };
        assert_eq!(f.mgr.choose_slot(&presets, None).unwrap().slot, f.c);
        let other = Wanted {
            agent: Some("B".into()),
            ..presets
        };
        assert_eq!(f.mgr.choose_slot(&other, None), None);
    }

    // ADR-0524: the "N unsaved" list prefers a library slot whose editor is not locked; with every one locked, or with no
    //   preference, the usual choice.
    #[test]
    fn a_preference_for_an_unlocked_library_slot_passes_over_locked_ones() {
        let mut f = three();
        report(&mut f.mgr, f.a, 10).unwrap();
        report(&mut f.mgr, f.b, 20).unwrap();
        let lock = |mgr: &mut ViewManager, number: u8| {
            mgr.library_select(number, &["m/p.yaml".into()], &["preset".into()])
                .unwrap();
            mgr.library_set_lock(number, true, None).unwrap();
        };
        let unlocked = Wanted {
            prefer_unlocked: true,
            ..library(None)
        };
        assert_eq!(f.mgr.choose_slot(&unlocked, None).unwrap().slot, f.b);
        lock(&mut f.mgr, 2);
        assert_eq!(f.mgr.choose_slot(&unlocked, None).unwrap().slot, f.a);
        assert_eq!(
            f.mgr.choose_slot(&library(None), None).unwrap().slot,
            f.b,
            "no preference: the most recent"
        );
        lock(&mut f.mgr, 1);
        assert_eq!(
            f.mgr.choose_slot(&unlocked, None).unwrap().slot,
            f.b,
            "every one locked: the most recent"
        );
    }

    #[test]
    fn a_report_is_dropped_for_another_window_a_stale_generation_or_an_earlier_time() {
        let mut f = three();
        let generation = f.mgr.content_generation(f.a);
        assert_eq!(
            f.mgr.report_focus(f.a, generation, 10, "popup-1"),
            Err(ReportDropped::NotInWindow)
        );
        assert_eq!(
            f.mgr.report_focus(f.a, generation + 1, 10, MAIN),
            Err(ReportDropped::StaleGeneration)
        );
        report(&mut f.mgr, f.a, 50).unwrap();
        assert_eq!(report(&mut f.mgr, f.a, 40), Err(ReportDropped::Earlier));
        assert_eq!(
            f.mgr.choose_slot(&library(None), None).unwrap().touched_at,
            Some(50)
        );
    }

    // A report in flight for agent A must not become agent B's first entry once the slot shows agent B.
    #[test]
    fn a_report_for_replaced_content_is_dropped_and_the_old_entry_is_pruned() {
        let mut f = three();
        let old_generation = f.mgr.content_generation(f.c);
        report(&mut f.mgr, f.c, 10).unwrap();
        f.mgr
            .set_slot_content(
                f.view,
                f.c,
                SlotContent::AgentPresets {
                    agent_id: "B".into(),
                },
            )
            .unwrap();
        let presets = Wanted::kind(FocusKind::AgentPresets);
        assert_eq!(
            f.mgr.choose_slot(&presets, None).unwrap().touched_at,
            None,
            "the entry for agent A went with the content"
        );
        assert_eq!(
            f.mgr.report_focus(f.c, old_generation, 20, MAIN),
            Err(ReportDropped::StaleGeneration)
        );
        assert_eq!(f.mgr.last_touched(FocusKind::AgentPresets), None);
    }

    #[test]
    fn rewriting_the_same_content_raises_the_generation_but_keeps_the_entry() {
        let mut f = three();
        report(&mut f.mgr, f.a, 10).unwrap();
        let before = f.mgr.content_generation(f.a);
        f.mgr
            .set_slot_content(f.view, f.a, SlotContent::Library { number: 1 })
            .unwrap();
        assert!(f.mgr.content_generation(f.a) > before);
        assert_eq!(f.mgr.last_touched(FocusKind::Library), Some(f.a));
    }

    // Seam docking moves a tab's slots into another tab and removes the source tab — the moved slots keep their generations, so
    // the webview's report for them still counts and a stale one is still dropped.
    #[test]
    fn a_seam_docked_slot_keeps_its_generation() {
        let mut f = three();
        let other = f.mgr.create_tab(MAIN, None).unwrap();
        let moved = tree::first_slot_id(&f.mgr.views[&other].layout);
        f.mgr
            .set_slot_content(other, moved, SlotContent::Library { number: 3 })
            .unwrap();
        let generation = f.mgr.content_generation(moved);
        assert!(generation > 0);
        f.mgr
            .dock(
                other,
                crate::layout::manager::DockTo::Seam {
                    target: f.view,
                    anchor: crate::layout::dock::DockAnchor::Outer,
                    side: crate::layout::dock::DockSide::Left,
                    share: crate::layout::dock::DOCK_NEW_SHARE,
                },
                crate::layout::manager::FocusPolicy::Keep,
                crate::layout::manager::DockMove::default(),
            )
            .unwrap();
        assert!(tree::contains_slot(&f.mgr.views[&f.view].layout, moved));
        assert_eq!(f.mgr.content_generation(moved), generation);
        assert_eq!(
            f.mgr.report_focus(moved, 0, 10, MAIN),
            Err(ReportDropped::StaleGeneration)
        );
        assert_eq!(f.mgr.report_focus(moved, generation, 10, MAIN), Ok(()));
        // The slots that stayed keep theirs too.
        assert!(f.mgr.content_generation(f.a) > 0);
    }

    // An equal time goes to the later arrival, as for the graph's touches.
    #[test]
    fn an_equal_time_goes_to_the_later_report() {
        let mut f = three();
        report(&mut f.mgr, f.b, 10).unwrap();
        report(&mut f.mgr, f.a, 10).unwrap();
        assert_eq!(f.mgr.last_touched(FocusKind::Library), Some(f.a));
        report(&mut f.mgr, f.b, 10).unwrap();
        assert_eq!(f.mgr.last_touched(FocusKind::Library), Some(f.b));
    }

    #[test]
    fn closing_a_slot_drops_its_entry_and_a_graph_slot_does_not_report() {
        let mut f = three();
        report(&mut f.mgr, f.b, 10).unwrap();
        f.mgr.close_slot(f.view, f.b).unwrap();
        assert_eq!(f.mgr.last_touched(FocusKind::Library), None);
        f.mgr
            .set_slot_content(f.view, f.a, SlotContent::ReferenceGraph)
            .unwrap();
        assert_eq!(report(&mut f.mgr, f.a, 20), Err(ReportDropped::NotReported));
    }
}

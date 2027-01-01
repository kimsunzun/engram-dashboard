//! Which plain terminals the screen shows, and which it has closed.
//!
//! A terminal ends by word, never by absence: nothing here reads a missing id as an end, and the daemon is told of a close
//! (`crate::terminals`). A close = an id that some view showed before a layout write and none shows after it. One function makes that
//! comparison ([`ViewManager::note_closed_terminals`]), over every view the model holds and not over the windows or the router:
//! - a slot on its way into a new window stands in a view that no window owns yet;
//! - Close windows empties the router, and a start into the tray never fills it.
//!
//! A window that is simply not there is no close either: a pop-out that could not be opened, or went without a close request, takes its slots along
//! and its terminals run on (`ViewManager::drop_window_gone`, the one way such a window leaves the model).
//!
//! What is no write to the views is no close: hiding to the tray, Close windows, quitting, a crash, and a default screen shown because the
//! saved one was not read (a new model starts with what it shows itself).
//! The notes are saved with the screen until the daemon has accepted each one, so a close outlives a lost link and a restart of the app.
// ADR-0603

use std::collections::{BTreeMap, BTreeSet};

use engram_dashboard_protocol::TerminalId;
use uuid::Uuid;

use super::manager::{ViewId, ViewManager, MAIN_WINDOW_LABEL};
use super::tree;
use super::types::LayoutNode;

#[derive(Debug, Default)]
pub(super) struct TerminalNotes {
    /// What the views showed at the last comparison, or when the model was made.
    shown: BTreeSet<TerminalId>,
    /// The closed ones the daemon has not accepted yet. The number tells a note from an earlier one of the same id.
    closed: BTreeMap<TerminalId, u64>,
    last: u64,
}

impl TerminalNotes {
    pub(super) fn of(shown: BTreeSet<TerminalId>) -> Self {
        Self {
            shown,
            ..Self::default()
        }
    }
}

/// One noted close, as it was when it was sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseNote {
    pub id: TerminalId,
    number: u64,
}

/// What a person is about to close: one slot (also when it is emptied or filled with something else), a tab or a window.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, ts_rs::TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum CloseScope {
    Slot {
        #[ts(type = "string")]
        view_id: Uuid,
        #[ts(type = "string")]
        slot_id: Uuid,
        /// The Library number it is to show. One that some slot has already is shown there instead, and nothing leaves this one.
        #[serde(default)]
        #[ts(optional)]
        library: Option<u8>,
    },
    Tab {
        #[ts(type = "string")]
        view_id: Uuid,
    },
    /// `window` = its label.
    Window { window: String },
}

fn each_terminal(node: &LayoutNode, see: &mut impl FnMut(Uuid, TerminalId)) {
    match node {
        LayoutNode::Slot { id, content } => {
            if let Some(terminal) = content.terminal_id() {
                see(*id, terminal);
            }
        }
        LayoutNode::Split { a, b, .. } => {
            each_terminal(a, see);
            each_terminal(b, see);
        }
    }
}

impl ViewManager {
    /// Every terminal some view shows, in a window or not.
    pub fn shown_terminals(&self) -> BTreeSet<TerminalId> {
        let mut shown = BTreeSet::new();
        for view in self.views.values() {
            each_terminal(&view.layout, &mut |_, id| {
                shown.insert(id);
            });
        }
        shown
    }

    /// Compares what the views show now with what they showed at the last call: an id that is in none of them any more is noted as closed, and
    /// one that is in a view is no closed one, whenever it was noted. Whether closes are noted.
    ///
    /// ★Called at the end of every write that changes a slot's content, a tab or a window, in its lock★ — by `SubscriptionSync::resync` and by
    /// `output_router::cleanup_window_core`. In the middle of one, a slot that moves is in no view.
    pub fn note_closed_terminals(&mut self) -> bool {
        let now = self.shown_terminals();
        let gone: Vec<TerminalId> = self.terminals.shown.difference(&now).copied().collect();
        let noted = self.terminals.closed.len();
        self.terminals.closed.retain(|id, _| !now.contains(id));
        if self.terminals.closed.len() != noted {
            self.attrs_changed();
        }
        self.terminals.shown = now;
        self.note_closed(gone);
        !self.terminals.closed.is_empty()
    }

    /// Slots went without anybody closing them: the next comparison starts from what is left, and their terminals run on.
    pub(super) fn leave_terminals_running(&mut self) {
        self.terminals.shown = self.shown_terminals();
    }

    /// Notes these as closed, but for the ones a view shows.
    pub fn close_terminals(&mut self, ids: impl IntoIterator<Item = TerminalId>) {
        let shown = self.shown_terminals();
        self.note_closed(ids.into_iter().filter(|id| !shown.contains(id)));
    }

    fn note_closed(&mut self, ids: impl IntoIterator<Item = TerminalId>) {
        for id in ids {
            if !self.terminals.closed.contains_key(&id) {
                self.terminals.last += 1;
                self.terminals.closed.insert(id, self.terminals.last);
                self.attrs_changed();
            }
        }
    }

    /// The closed ones the daemon has not accepted yet.
    pub fn closed_terminals(&self) -> Vec<TerminalId> {
        self.terminals.closed.keys().copied().collect()
    }

    /// The note of `id`, looked up right before it is sent: `None` when it is not noted any more or a view shows the terminal.
    pub fn close_note(&self, id: TerminalId) -> Option<CloseNote> {
        let number = *self.terminals.closed.get(&id)?;
        (!self.shown_terminals().contains(&id)).then_some(CloseNote { id, number })
    }

    /// The daemon accepted `note`. One made since for the same terminal, shown again and closed again meanwhile, stays.
    pub fn close_accepted(&mut self, note: CloseNote) {
        if self.terminals.closed.get(&note.id) == Some(&note.number) {
            self.terminals.closed.remove(&note.id);
            self.attrs_changed();
        }
    }

    /// Takes in the notes of a saved screen — for a model just made from it.
    pub(crate) fn restore_closed_terminals(&mut self, ids: Vec<TerminalId>) {
        self.close_terminals(ids);
    }

    /// Empties every slot whose terminal is `gone` and answers the views it changed. Those terminals are ended already, so they are no close.
    pub(crate) fn empty_terminal_slots(
        &mut self,
        gone: impl Fn(TerminalId) -> bool,
    ) -> Vec<ViewId> {
        let mut found: Vec<(ViewId, Uuid, TerminalId)> = Vec::new();
        for view in self.views.values() {
            each_terminal(&view.layout, &mut |slot, id| {
                if gone(id) {
                    found.push((view.id, slot, id));
                }
            });
        }
        let mut changed: Vec<ViewId> = Vec::new();
        for (view, slot, id) in found {
            match self.empty_ended_slot(view, slot) {
                Ok(()) => {
                    self.terminals.shown.remove(&id);
                    if !changed.contains(&view) {
                        changed.push(view);
                    }
                }
                Err(e) => {
                    tracing::warn!(%view, %slot, terminal = %id, "a slot whose terminal is gone was not emptied: {e}")
                }
            }
        }
        changed.sort();
        changed
    }

    /// The terminals no slot would show any more if `scope` went, in id order. Main never goes: closing it hides the windows.
    pub fn terminals_leaving(&self, scope: &CloseScope) -> Result<Vec<TerminalId>, String> {
        let views: Vec<ViewId> = match scope {
            CloseScope::Slot { view_id, .. } | CloseScope::Tab { view_id } => vec![*view_id],
            CloseScope::Window { window } if window == MAIN_WINDOW_LABEL => Vec::new(),
            CloseScope::Window { window } => self
                .windows
                .get(window)
                .map(|w| w.tabs.clone())
                .ok_or_else(|| format!("window not found: {window}"))?,
        };
        if let Some(missing) = views.iter().find(|view| !self.views.contains_key(view)) {
            return Err(format!("view not found: {missing}"));
        }
        if let CloseScope::Slot {
            view_id,
            slot_id,
            library,
        } = scope
        {
            if !tree::contains_slot(&self.views[view_id].layout, *slot_id) {
                return Err(format!("slot not found: {slot_id}"));
            }
            // As `apply::open_unique` decides it.
            if library.is_some_and(|number| self.library_slot(number).is_some()) {
                return Ok(Vec::new());
            }
        }
        let (mut inside, mut outside) = (BTreeSet::new(), BTreeSet::new());
        for view in self.views.values() {
            each_terminal(&view.layout, &mut |slot, id| {
                let goes = views.contains(&view.id)
                    && !matches!(scope, CloseScope::Slot { slot_id, .. } if *slot_id != slot);
                if goes { &mut inside } else { &mut outside }.insert(id);
            });
        }
        Ok(inside.difference(&outside).copied().collect())
    }

    /// Joins the notes of a restored screen to this one's (`adopt_restored`). What a view shows is taken out by the comparison that follows.
    pub(super) fn join_closed_terminals(&mut self, restored: TerminalNotes) {
        self.note_closed(restored.closed.into_keys());
    }
}

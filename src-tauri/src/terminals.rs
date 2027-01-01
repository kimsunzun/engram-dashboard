//! The daemon's plain terminals (PowerShell, Command Prompt opened in a slot) as this shell last heard them, and what it has under way with single ones.
//! Pure: no layout, no Tauri, no wire.
//! - The daemon owns the terminals. The shell owns which slot shows which (`layout::terminals` notes a close) and never tells the daemon a set of what
//!   it shows, so a shell that is silent, starts with an empty screen or cannot read its state ends nothing.
//! - The daemon link writes the lists in (`daemon_client::connection`); opening, emptying slots and telling of closes are `layout::apply`'s, over its
//!   `TerminalHost` port, whose Tauri side is `commands::terminals`.
//! - A phone runs the same code. It cannot open one; its closes go the same way, and the daemon ends nothing the PC's app shows.
// ADR-0603

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

use engram_dashboard_base::sync;
use engram_dashboard_protocol::{TerminalId, TerminalInfo};
use tokio::sync::Notify;

/// The newest list, as a page reads it: the payload of `terminal-list-updated` and the answer of `terminal_list_cached`. ★The field names are
/// the contract with the webview★. `socket_epoch` = marker of the connection it came on (ADR-0195): `rev` starts anew with each one, so a page
/// compares the pair.
// No ts binding: a row is a protocol type, which the shell's `bindings/` cannot point at (as `commands::usage`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct TerminalListView {
    pub socket_epoch: u64,
    pub rev: u64,
    pub terminals: Vec<TerminalInfo>,
}

/// A terminal is being closed: the daemon was told and has not answered yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeingClosed;

/// The daemon's terminals as this shell last heard them, and what this shell has under way with single ones.
///
/// The lock is a leaf: it is taken under the layout lock (which slots to empty, which closes to send), and nothing is called while it is held.
#[derive(Debug, Default)]
pub struct Terminals {
    state: Mutex<State>,
    changed: Notify,
}

#[derive(Debug, Default)]
struct State {
    list: Option<TerminalListView>,
    /// Opens (and shows) under way, from before the daemon is asked until the slot holds the id.
    opening: BTreeMap<TerminalId, usize>,
    /// Closes sent and not answered.
    closing: BTreeSet<TerminalId>,
    /// Terminals the daemon answered an open with, and the list that has them first: (connection, revision). Dropped once such a list is here.
    opened: BTreeMap<TerminalId, (u64, u64)>,
}

/// An open under way ([`Terminals::opening`]); it ends when this is dropped.
#[derive(Debug)]
pub struct Opening<'a> {
    terminals: &'a Terminals,
    id: TerminalId,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        {
            let mut state = self.terminals.lock();
            if let Some(count) = state.opening.get_mut(&self.id) {
                *count -= 1;
                if *count == 0 {
                    state.opening.remove(&self.id);
                }
            }
        }
        self.terminals.wake();
    }
}

impl Terminals {
    fn lock(&self) -> MutexGuard<'_, State> {
        sync::lock(&self.state)
    }

    /// Something may have to be done: a slot to empty, a close to send (`layout::apply::follow_terminals`). Never blocks.
    pub fn wake(&self) {
        self.changed.notify_one();
    }

    pub(crate) async fn woken(&self) {
        self.changed.notified().await;
    }

    /// Takes in a list of connection `link`. `None` = it is older than the one held and was ignored; the same revision comes again with another
    /// size (a phone's) and as the answer to a question.
    pub fn listed(
        &self,
        link: u64,
        rev: u64,
        terminals: &[TerminalInfo],
    ) -> Option<TerminalListView> {
        let view = {
            let mut state = self.lock();
            let newest = state
                .list
                .as_ref()
                .map(|held| (held.socket_epoch, held.rev));
            if newest.is_some_and(|newest| (link, rev) < newest) {
                return None;
            }
            state.opened.retain(|_, first| *first > (link, rev));
            let view = TerminalListView {
                socket_epoch: link,
                rev,
                terminals: terminals.to_vec(),
            };
            state.list = Some(view.clone());
            view
        };
        self.wake();
        Some(view)
    }

    /// The newest list; `None` = none came yet, or the daemon is another one now.
    pub fn current(&self) -> Option<TerminalListView> {
        self.lock().list.clone()
    }

    pub fn row(&self, id: TerminalId) -> Option<TerminalInfo> {
        let state = self.lock();
        let list = state.list.as_ref()?;
        list.terminals.iter().find(|row| row.id == id).cloned()
    }

    /// The daemon is another one from now on: nothing of the old one's list says anything about it.
    // ADR-0554
    pub fn forget(&self) {
        let mut state = self.lock();
        state.list = None;
        state.opened.clear();
    }

    /// Marks an open of `id` as under way; until the answer is dropped its slot is not emptied and no close of it is sent.
    pub fn opening(&self, id: TerminalId) -> Result<Opening<'_>, BeingClosed> {
        let mut state = self.lock();
        if state.closing.contains(&id) {
            return Err(BeingClosed);
        }
        *state.opening.entry(id).or_default() += 1;
        Ok(Opening {
            terminals: self,
            id,
        })
    }

    /// The daemon answered an open of `id` on connection `link`; the lists from `rev` on have it.
    pub fn opened(&self, id: TerminalId, link: u64, rev: u64) {
        let mut state = self.lock();
        let held = state
            .list
            .as_ref()
            .map(|held| (held.socket_epoch, held.rev));
        if held.is_none_or(|held| held < (link, rev)) {
            state.opened.insert(id, (link, rev));
        }
    }

    /// Whether the daemon has no such terminal any more: a list is here, it lacks the id, and the id is not one of an open whose list is still to
    /// come. ★With no list nothing is gone★.
    pub fn is_gone(&self, id: TerminalId) -> bool {
        let state = self.lock();
        let Some(list) = &state.list else {
            return false;
        };
        !state.opening.contains_key(&id)
            && !state.opened.contains_key(&id)
            && !list.terminals.iter().any(|row| row.id == id)
    }

    /// Marks a close of `id` as sent. `false` = not to be sent now: an open of it is under way, or a close was sent already.
    pub(crate) fn begin_close(&self, id: TerminalId) -> bool {
        let mut state = self.lock();
        !state.opening.contains_key(&id) && state.closing.insert(id)
    }

    pub(crate) fn end_close(&self, id: TerminalId) {
        self.lock().closing.remove(&id);
    }
}

// The rest of its behaviour is measured with the slots and the closes it decides on (`tests/layout_apply.rs`, "plain terminals").
#[cfg(test)]
mod tests {
    use super::*;

    /// A phone moved to another PC: the old one's list says nothing about the new one's terminals, and its high revision blocks none of the new lists.
    // ADR-0554
    #[test]
    fn another_daemon_starts_with_no_list() {
        let terminals = Terminals::default();
        let id = TerminalId::from_u128(1);
        terminals.listed(7, 90, &[]).expect("the first");
        assert!(terminals.is_gone(id));

        terminals.forget();

        assert_eq!(terminals.current(), None);
        assert!(!terminals.is_gone(id), "no list, no word");
        assert!(terminals.listed(1, 1, &[]).is_some());
    }

    #[test]
    fn an_open_and_a_close_of_one_terminal_keep_each_other_out() {
        let terminals = Terminals::default();
        let id = TerminalId::from_u128(1);
        let (first, second) = (
            terminals.opening(id).unwrap(),
            terminals.opening(id).unwrap(),
        );
        drop(first);
        assert!(!terminals.begin_close(id), "one is still under way");
        drop(second);
        assert!(terminals.begin_close(id));
        assert!(!terminals.begin_close(id), "sent once");
        assert_eq!(terminals.opening(id).err(), Some(BeingClosed));
        terminals.end_close(id);
        assert!(terminals.opening(id).is_ok());
    }
}

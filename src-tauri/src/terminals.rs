//! The daemon's plain terminals (PowerShell, Command Prompt opened in a slot) as this shell last heard them, and what it has under way with single ones.
//! Pure: no layout, no Tauri, no wire.
//! - The daemon owns the terminals. The shell owns which slot shows which (`layout::terminals` notes a close). The PC's tells the daemon each one it shows,
//!   once on every connection; every shell tells each one it closed. Only a close can end one: a shell that is silent, starts with an empty screen or cannot read its state
//!   ends nothing.
//! - The daemon link writes the lists in (`daemon_client::connection`); opening, emptying slots and telling of closes are `layout::apply`'s, over its
//!   `TerminalHost` port, whose Tauri side is `commands::terminals`.
//! - A phone runs the same code. It cannot open one and never says what it shows, which its subscriptions tell; its closes go the same way, and the daemon
//!   ends nothing the PC's app shows.
// ADR-0603

use std::collections::BTreeMap;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    Shown,
    Closed,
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
    /// The word about a terminal the daemon was sent and has not answered. One at a time, so the last one sent is the last one it takes.
    telling: BTreeMap<TerminalId, Word>,
    /// The terminals the daemon knows this app to show, as told on that connection: a word of an earlier one may not have come through.
    told_shown: BTreeMap<TerminalId, u64>,
    /// Terminals the daemon answered an open with, and the list that has them first: (connection, revision). Dropped once such a list is here.
    opened: BTreeMap<TerminalId, (u64, u64)>,
}

impl State {
    fn list_lacks(&self, id: TerminalId) -> bool {
        let list = self.list.as_ref();
        list.is_some_and(|list| !list.terminals.iter().any(|row| row.id == id))
    }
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
            let State {
                opened, told_shown, ..
            } = &mut *state;
            told_shown.retain(|id, on| {
                *on == link
                    && (opened.contains_key(id) || terminals.iter().any(|row| row.id == *id))
            });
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

    /// Whether the newest list has no such terminal; `false` with no list.
    pub(crate) fn list_lacks(&self, id: TerminalId) -> bool {
        self.lock().list_lacks(id)
    }

    /// The daemon is another one from now on: nothing of the old one's list says anything about it.
    // ADR-0554
    pub fn forget(&self) {
        let mut state = self.lock();
        state.list = None;
        state.opened.clear();
        state.told_shown.clear();
    }

    /// Marks an open of `id` as under way; until the answer is dropped its slot is not emptied and no word about it is sent.
    pub fn opening(&self, id: TerminalId) -> Result<Opening<'_>, BeingClosed> {
        let mut state = self.lock();
        if state.telling.get(&id) == Some(&Word::Closed) {
            return Err(BeingClosed);
        }
        *state.opening.entry(id).or_default() += 1;
        Ok(Opening {
            terminals: self,
            id,
        })
    }

    /// The daemon answered an open or a show of `id` on connection `link`: it counts as shown, and the lists from `rev` on have it.
    pub fn opened(&self, id: TerminalId, link: u64, rev: u64) {
        let mut state = self.lock();
        state.told_shown.insert(id, link);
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
        state.list_lacks(id) && !state.opening.contains_key(&id) && !state.opened.contains_key(&id)
    }

    /// Marks a close of `id` as sent. `false` = not now: an open of it is under way, or another word about it is.
    pub(crate) fn begin_close(&self, id: TerminalId) -> bool {
        let mut state = self.lock();
        if state.opening.contains_key(&id) || state.telling.contains_key(&id) {
            return false;
        }
        // From here on the daemon may take it as not shown, whatever the answer says.
        state.told_shown.remove(&id);
        state.telling.insert(id, Word::Closed);
        true
    }

    /// Marks "the app shows `id`" as sent on connection `link`. `false` = not now, as [`Self::begin_close`], or not at all: that connection was told, or
    /// its list lacks the terminal.
    pub(crate) fn begin_show(&self, id: TerminalId, link: u64) -> bool {
        let mut state = self.lock();
        let listed = state.list.as_ref().is_some_and(|list| {
            list.socket_epoch == link && list.terminals.iter().any(|row| row.id == id)
        });
        let due = listed
            && state.told_shown.get(&id) != Some(&link)
            && !state.opening.contains_key(&id)
            && !state.telling.contains_key(&id);
        if due {
            state.telling.insert(id, Word::Shown);
        }
        due
    }

    /// The word sent about `id` is through. `shown_on` = the connection that took "the app shows it".
    pub(crate) fn end_word(&self, id: TerminalId, shown_on: Option<u64>) {
        let mut state = self.lock();
        state.telling.remove(&id);
        if let Some(link) = shown_on {
            state.told_shown.insert(id, link);
        }
    }
}

// The rest of its behaviour is measured with the slots and the closes it decides on (`tests/layout_apply.rs`, "plain terminals").
#[cfg(test)]
mod tests {
    use futures_util::FutureExt;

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
        terminals.end_word(id, None);
        assert!(terminals.opening(id).is_ok());
    }

    /// Once per connection, only for what its list has, one word at a time, and again after a close.
    #[test]
    fn that_a_terminal_is_shown_is_told_once_on_each_connection_and_after_a_close() {
        let terminals = Terminals::default();
        let id = TerminalId::from_u128(1);
        assert!(!terminals.begin_show(id, 1), "no list");
        terminals.listed(1, 1, &[]);
        assert!(!terminals.begin_show(id, 1), "the list lacks it");
        terminals.listed(1, 2, &[row(id)]);
        assert!(!terminals.begin_show(id, 2), "the list of another one");

        assert!(terminals.begin_show(id, 1));
        assert!(!terminals.begin_show(id, 1) && !terminals.begin_close(id));
        assert!(terminals.opening(id).is_ok(), "no close");
        terminals.end_word(id, None);
        assert!(terminals.begin_show(id, 1), "the one before was not taken");
        terminals.end_word(id, Some(1));
        assert!(!terminals.begin_show(id, 1));

        assert!(terminals.begin_close(id));
        terminals.end_word(id, None);
        assert!(terminals.begin_show(id, 1), "a close came in between");
        terminals.end_word(id, Some(1));
        terminals.listed(2, 1, &[row(id)]);
        assert!(terminals.begin_show(id, 2));
    }

    #[test]
    fn a_list_and_the_end_of_an_open_wake_the_loop() {
        let terminals = Terminals::default();
        let woken = || terminals.woken().now_or_never().is_some();
        let id = TerminalId::from_u128(1);
        terminals.listed(1, 1, &[]);
        assert!(woken());
        let opening = terminals.opening(id).unwrap();
        assert!(!woken());
        drop(opening);
        assert!(woken());
        assert!(!woken(), "once");
    }

    fn row(id: TerminalId) -> TerminalInfo {
        TerminalInfo {
            id,
            shell: engram_dashboard_protocol::ShellKind::Cmd,
            cwd: "C:/".into(),
            cols: 80,
            rows: 24,
            opened_at: 0,
            state: engram_dashboard_protocol::TerminalState::Stored,
        }
    }
}

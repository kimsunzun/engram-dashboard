use std::time::Duration;

use engram_dashboard_protocol::TerminalId;
use futures_util::stream::{FuturesUnordered, StreamExt};
use tokio::sync::watch;
use tokio::time::Instant;

use super::ports::{LayoutEvents, SubscriptionSync, TerminalHost};
use super::terminals::empty_gone_terminals;
use crate::layout::terminals::CloseNote;
use crate::layout::LayoutState;
use crate::terminals::Terminals;

/// How long a word the daemon refused (its lane was full), or left without an answer on a link that is still up, waits before it goes out again.
pub const TELL_AGAIN_AFTER: Duration = Duration::from_secs(1);

/// What the daemon is told of one terminal.
enum Word {
    /// Some view shows it. `link` = the connection it goes out on.
    Shown {
        id: TerminalId,
        link: u64,
    },
    Closed(CloseNote),
}

impl Word {
    fn id(&self) -> TerminalId {
        match self {
            Word::Shown { id, .. } => *id,
            Word::Closed(note) => note.id,
        }
    }
}

/// Follows the terminals for the life of the app: empties the slots of the ones that are gone ([`Terminals::is_gone`]), and tells the daemon
/// - of every noted close, until it has accepted it — at once, after a reconnect (`opened` changes with the opened connection), and again after a
///   refusal;
/// - of every terminal a view shows, once on each connection and again after a close of it: a screen that came back (a restore, an older saved one
///   at the start) can show one the daemon took as closed. A lost one ends nothing.
///
/// Ends when `opened` does.
///
/// ★A word is looked up right before it is sent★ and not where it was noted, and there is one at a time for each terminal: a write can show it again
/// while its close is on the way, and the last word has to be what the views say. Those of different terminals go out side by side, since the
/// answer to a close comes after the end, which can take seconds.
// ADR-0603
pub async fn follow_terminals(
    state: &LayoutState,
    subs: &dyn SubscriptionSync,
    events: &dyn LayoutEvents,
    host: &dyn TerminalHost,
    mut opened: watch::Receiver<()>,
) {
    let terminals = host.terminals();
    let mut sent = FuturesUnordered::new();
    // Set while a word was refused or not answered: when to go through them again.
    let mut again: Option<Instant> = None;
    loop {
        if let Err(e) = empty_gone_terminals(state, subs, events, |id| terminals.is_gone(id)) {
            tracing::warn!("slots of ended terminals not emptied: {e}");
        }
        match host.link() {
            // The next opened connection starts anew.
            None => again = None,
            Some(link) if again.is_none_or(|at| at <= Instant::now()) => {
                again = None;
                for word in due(state, terminals, link) {
                    sent.push(async move {
                        let answer = match &word {
                            Word::Shown { id, .. } => {
                                host.show(*id).await.map(drop).map_err(|e| e.to_string())
                            }
                            Word::Closed(note) => host.close(note.id).await,
                        };
                        (word, answer)
                    });
                }
            }
            Some(_) => {}
        }
        tokio::select! {
            () = terminals.woken() => {}
            changed = opened.changed() => {
                if changed.is_err() {
                    return;
                }
                again = None;
            }
            Some((word, answer)) = sent.next(), if !sent.is_empty() => {
                let shown_on = match &word {
                    Word::Shown { link, .. } if answer.is_ok() => Some(*link),
                    _ => None,
                };
                terminals.end_word(word.id(), shown_on);
                match (answer, &word) {
                    (Ok(()), Word::Closed(note)) => accepted(state, *note),
                    (Ok(()), Word::Shown { .. }) => {}
                    (Err(e), _) => {
                        let closed = matches!(word, Word::Closed(_));
                        tracing::warn!(terminal = %word.id(), closed, "word on a terminal not accepted, looked at again: {e}");
                        again = Some(Instant::now() + TELL_AGAIN_AFTER);
                    }
                }
            }
            () = tokio::time::sleep_until(again.unwrap_or_else(Instant::now)), if again.is_some() => {}
        }
    }
}

/// The words to send now on connection `link`, marked as sent.
fn due(layout: &LayoutState, terminals: &Terminals, link: u64) -> Vec<Word> {
    let Ok(mgr) = layout.0.lock() else {
        tracing::error!("the layout lock is poisoned, the daemon is told of no terminal");
        return Vec::new();
    };
    let closed = mgr.closed_terminals().into_iter();
    let closed = closed
        .filter_map(|id| mgr.close_note(id))
        .filter(|note| terminals.begin_close(note.id))
        .map(Word::Closed);
    let shown = mgr.shown_terminals().into_iter();
    let shown = shown
        .filter(|id| terminals.begin_show(*id, link))
        .map(|id| Word::Shown { id, link });
    closed.chain(shown).collect()
}

fn accepted(layout: &LayoutState, note: CloseNote) {
    match layout.0.lock() {
        Ok(mut mgr) => mgr.close_accepted(note),
        Err(_) => {
            tracing::error!(terminal = %note.id, "the layout lock is poisoned, an accepted close stays noted")
        }
    }
}

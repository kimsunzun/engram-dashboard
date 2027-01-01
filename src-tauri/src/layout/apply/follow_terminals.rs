use std::time::Duration;

use futures_util::stream::{FuturesUnordered, StreamExt};
use tokio::sync::watch;
use tokio::time::Instant;

use super::ports::{LayoutEvents, SubscriptionSync, TerminalHost};
use super::terminals::empty_gone_terminals;
use crate::layout::terminals::CloseNote;
use crate::layout::LayoutState;
use crate::terminals::Terminals;

/// How long a close the daemon refused (its lane was full), or left without an answer on a link that is still up, waits before it goes out again.
pub const CLOSE_AGAIN_AFTER: Duration = Duration::from_secs(1);

/// Follows the terminals for the life of the app: empties the slots of the ones that are gone ([`Terminals::is_gone`]), and sends every noted close
/// until the daemon has accepted it — at once, after a reconnect (`opened` changes with the opened connection), and again after a refusal. Ends
/// when `opened` does.
///
/// ★A close is looked up right before it is sent★ and not where it was noted: a write in between can have shown the terminal again.
/// Several go out side by side, since the answer comes after the end, which can take seconds.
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
    // Set while a close was refused or not answered: when to go through the notes again.
    let mut again: Option<Instant> = None;
    loop {
        if let Err(e) = empty_gone_terminals(state, subs, events, |id| terminals.is_gone(id)) {
            tracing::warn!("slots of ended terminals not emptied: {e}");
        }
        if !host.linked() {
            // The next opened connection starts anew.
            again = None;
        } else if again.is_none_or(|at| at <= Instant::now()) {
            again = None;
            for note in due(state, terminals) {
                sent.push(async move { (note, host.close(note.id).await) });
            }
        }
        tokio::select! {
            () = terminals.woken() => {}
            changed = opened.changed() => {
                if changed.is_err() {
                    return;
                }
                again = None;
            }
            Some((note, answer)) = sent.next(), if !sent.is_empty() => {
                terminals.end_close(note.id);
                match answer {
                    Ok(()) => accepted(state, note),
                    Err(e) => {
                        tracing::warn!(terminal = %note.id, "CloseTerminal not accepted, sent again: {e}");
                        again = Some(Instant::now() + CLOSE_AGAIN_AFTER);
                    }
                }
            }
            () = tokio::time::sleep_until(again.unwrap_or_else(Instant::now)), if again.is_some() => {}
        }
    }
}

/// The closes to send now, marked as sent.
fn due(layout: &LayoutState, terminals: &Terminals) -> Vec<CloseNote> {
    let Ok(mgr) = layout.0.lock() else {
        tracing::error!("the layout lock is poisoned, closed terminals are not told to the daemon");
        return Vec::new();
    };
    mgr.closed_terminals()
        .into_iter()
        .filter_map(|id| mgr.close_note(id))
        .filter(|note| terminals.begin_close(note.id))
        .collect()
}

fn accepted(layout: &LayoutState, note: CloseNote) {
    match layout.0.lock() {
        Ok(mut mgr) => mgr.close_accepted(note),
        Err(_) => {
            tracing::error!(terminal = %note.id, "the layout lock is poisoned, an accepted close stays noted")
        }
    }
}

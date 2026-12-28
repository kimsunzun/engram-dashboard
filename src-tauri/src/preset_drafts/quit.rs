//! Holding the quit until every dirty draft is on disk or answered for — the module head's "Quit".

use std::time::{Duration, Instant};

use engram_dashboard_base::sync;

use super::drafts::{bump, Drafts};
use super::entry::key_for;
use super::types::{HeldDraft, QuitHeld};
use super::PresetDrafts;

/// The quit's final writes run at most this often for drafts that changed while they wrote.
const QUIT_WRITE_ROUNDS: usize = 3;
/// How long the quit waits, unasked, for saves in flight to settle — the daemon link's request timeout (`daemon_client`
/// `REQUEST_TIMEOUT`).
pub(super) const QUIT_SAVE_WAIT: Duration = Duration::from_secs(30);

/// What [`PresetDrafts::hold_quit`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuitStep {
    /// Every dirty draft is on disk and no save is out; the store is closed — the quit goes on.
    Go,
    /// Only saves in flight keep the quit: this hold waits for them unasked ([`PresetDrafts::wait_out_saves`]).
    Waiting(u64),
    /// The person is asked about these drafts (`drafts:quit-held` went out).
    Held(QuitHeld),
}

struct Hold {
    held: QuitHeld,
    /// The person is asked; `false` = only saves in flight keep it, waited for unasked.
    asked: bool,
    since: Instant,
}

#[derive(Default)]
pub(super) struct QuitState {
    hold: Option<Hold>,
    /// The hold that ended (answered, or its saves settled or overdue) — its quit is posted and runs again unless [Cancel] names
    /// it first.
    resuming: Option<u64>,
    /// The wait for saves in flight ran out: the next run of the quit asks about drafts still saving at once.
    saves_overdue: bool,
    /// The final writes passed: the store takes no more changes.
    pub(super) closing: bool,
}

impl PresetDrafts {
    /// The quit's final write, before the daemon is stopped: every pending draft is written, again (at most [`QUIT_WRITE_ROUNDS`])
    /// while a draft changed during the writes. It never waits — it runs on the main thread.
    /// - [`QuitStep::Go`]: every dirty draft is on disk and no save is out — decided under the store lock together with closing
    ///   the store, so no change lands between the check and the exit.
    /// - [`QuitStep::Waiting`]: only saves in flight keep it. The hold is not asked about: it ends when they settle (the quit then
    ///   runs again — a save changes the baseline when it answers, so its draft is judged after it), or [`Self::wait_out_saves`]
    ///   finds them still out at [`QUIT_SAVE_WAIT`] and the quit runs again and asks.
    /// - [`QuitStep::Held`]: a dirty draft could not be written (or the wait ran out) — the main window asks about each listed
    ///   draft (`drafts:quit-held`, also read by [`Self::quit_held`]); a draft still saving is listed with `saving`.
    // ADR-0338 decision 10: back up, else ask (the VS Code rule) — quitting never asks while the writes succeed.
    pub fn hold_quit(&self) -> QuitStep {
        let mut rounds = 0;
        let (held, asked) = loop {
            rounds += 1;
            self.checkpoint(true);
            let mut s = sync::lock(&self.state);
            let drafts: Vec<HeldDraft> = s
                .entries
                .iter()
                .filter(|(_, entry)| entry.saving || !entry.durable())
                .map(|(key, entry)| HeldDraft {
                    daemon_id: key.0.clone(),
                    path: entry.path.clone(),
                    saving: entry.saving,
                })
                .collect();
            if drafts.is_empty() {
                s.quit = QuitState {
                    closing: true,
                    ..QuitState::default()
                };
                return QuitStep::Go;
            }
            // Another round helps only a draft that changed while it was written — not a failed write or a save in flight.
            let failed = s
                .entries
                .values()
                .any(|entry| !entry.durable() && entry.disk.failed);
            if !failed && drafts.iter().any(|draft| !draft.saving) && rounds < QUIT_WRITE_ROUNDS {
                continue;
            }
            // Judged and held under one lock: a save settling after this ends the hold through `answered_quit`.
            let asked = std::mem::take(&mut s.quit.saves_overdue)
                || drafts.iter().any(|draft| !draft.saving);
            let held = QuitHeld {
                hold: bump(&mut s.last_hold),
                drafts,
            };
            s.quit.hold = Some(Hold {
                held: held.clone(),
                asked,
                since: self.now(),
            });
            s.quit.resuming = None;
            break (held, asked);
        };
        // A wait of an earlier hold ends.
        self.quit_changed.notify_waiters();
        if asked {
            self.events.quit_held(&held);
            QuitStep::Held(held)
        } else {
            QuitStep::Waiting(held.hold)
        }
    }

    /// The wait of unasked hold `hold` for its saves — off the main thread. It ends with the hold (its saves settled, [Cancel], or
    /// a newer hold); still in force [`QUIT_SAVE_WAIT`] after the hold was made, the hold ends and its quit runs again, asking about
    /// the drafts still saving.
    pub async fn wait_out_saves(&self, hold: u64) {
        loop {
            let changed = self.quit_changed.notified();
            tokio::pin!(changed);
            // Registered before the look below, so an end between the look and the wait is not missed.
            changed.as_mut().enable();
            let left = {
                let mut s = sync::lock(&self.state);
                let Some(since) = s
                    .quit
                    .hold
                    .as_ref()
                    .filter(|held| held.held.hold == hold && !held.asked)
                    .map(|held| held.since)
                else {
                    return;
                };
                let left = (since + QUIT_SAVE_WAIT).saturating_duration_since(self.now());
                if left.is_zero() {
                    s.quit.hold = None;
                    s.quit.resuming = Some(hold);
                    s.quit.saves_overdue = true;
                    break;
                }
                left
            };
            tokio::select! {
                _ = tokio::time::sleep(left) => {}
                _ = &mut changed => {}
            }
        }
        tracing::info!(
            hold,
            "draft saves still out at the quit's wait limit; the quit asks"
        );
        self.events.quit_unblocked(hold);
    }

    /// The quit hold the person is asked about, if any — the main window reads it when it mounts after the event.
    pub fn quit_held(&self) -> Option<QuitHeld> {
        sync::lock(&self.state)
            .quit
            .hold
            .as_ref()
            .filter(|held| held.asked)
            .map(|held| held.held.clone())
    }

    /// The posted quit of hold `hold` may go on: `true` once, and only when [Cancel] did not name it first.
    pub fn take_resume(&self, hold: u64) -> bool {
        let mut s = sync::lock(&self.state);
        if s.quit.resuming == Some(hold) {
            s.quit.resuming = None;
            return true;
        }
        false
    }

    /// [Cancel] for hold `hold`: `true` = that hold (its wait included) or its posted quit ended here; a stale or repeated one
    /// changes nothing.
    pub fn cancel_quit(&self, hold: u64) -> bool {
        let cancelled = {
            let mut s = sync::lock(&self.state);
            let cancelled = if s
                .quit
                .hold
                .as_ref()
                .is_some_and(|held| held.held.hold == hold)
            {
                s.quit.hold = None;
                true
            } else if s.quit.resuming == Some(hold) {
                s.quit.resuming = None;
                true
            } else {
                false
            };
            if cancelled {
                s.quit.saves_overdue = false;
            }
            cancelled
        };
        if cancelled {
            self.quit_changed.notify_waiters();
        }
        cancelled
    }
}

/// The hold in force is answered: it ends and its quit is posted — once. An asked hold needs every held draft clean or gone and
/// none saving; an unasked one (only saves were out) needs its saves settled — the quit then judges the drafts again.
// ADR-0451: no page resumes a quit — the person's answers ([Save] · [Don't save]) and the saves settling end the hold through
//   the store itself.
pub(super) fn answered_quit(s: &mut Drafts) -> Option<u64> {
    let hold = s.quit.hold.as_ref()?;
    let answered = hold.held.drafts.iter().all(|draft| {
        s.entries
            .get(&key_for(&draft.daemon_id, &draft.path))
            .is_none_or(|entry| !entry.saving && (!hold.asked || !entry.dirty()))
    });
    if !answered {
        return None;
    }
    let hold = hold.held.hold;
    s.quit.hold = None;
    s.quit.resuming = Some(hold);
    Some(hold)
}

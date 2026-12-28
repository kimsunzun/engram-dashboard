//! The daemon operation in flight, for display (the tray's daemon item — ADR-0444): the start tokens (`start`) and the stopper's
//!   supervisor (`shutdown`) write it, the tray reads it. Display only (ADR-0352 decision 2): it refuses no start or stop and makes
//!   nothing wait.
//! - `Starting` = at least one start token lives; `Stopping` = a stop flight runs, whatever its origin. Both at once → `Stopping`.
//! - The same watch value carries the end of the last stop flight: a sequence number that grows by one per end, the outcome and the
//!   daemon the flight stopped (ADR-0444). A reader that wakes after two ends sees only the latest — the gap in the sequence says so.
//! - It also carries the daemon the last successful start search found, published while that start still shows `Starting`
//!   ([`DaemonOps::found`]).
// ADR-0444

use std::sync::{Arc, Mutex};
use std::time::Instant;

use engram_dashboard_base::sync;
use engram_dashboard_platform::process::ProcessIdentity;
use tokio::sync::watch;

use super::shutdown::StopOutcome;

/// The daemon operation in flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DaemonOp {
    Idle,
    Starting,
    Stopping,
}

/// How one stop flight ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopEnd {
    /// 1 for the first flight end of this process, then one more per end.
    pub seq: u64,
    pub outcome: StopOutcome,
    /// The daemon the flight aimed at, as `daemon.json` named it at flight start — `None` when the flight resolved none.
    pub stopped: Option<ProcessIdentity>,
    /// When the end was published — the tray orders it against its probes and finds by this, like [`StartFound::at`].
    pub at: Instant,
}

/// A start search that found its daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartFound {
    /// 1 for the first found daemon of this process, then one more per find.
    pub seq: u64,
    /// The daemon as its record named it — pid and start time.
    pub daemon: ProcessIdentity,
    /// When the find was published — the tray orders it against its probes' reads by this (`tray::actions` `Liveness`).
    pub at: Instant,
}

/// One value of the [`LocalDaemon::daemon_op`](super::local::LocalDaemon::daemon_op) watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpState {
    pub op: DaemonOp,
    /// The last stop flight's end; `None` until one ended.
    pub last_stop: Option<StopEnd>,
    /// The last daemon a start search found; `None` until one did.
    pub last_found: Option<StartFound>,
}

/// The writer side: the counts behind [`OpState::op`], the last stop end and the last found daemon.
pub(crate) struct DaemonOps {
    counts: Mutex<Counts>,
    tx: watch::Sender<OpState>,
}

#[derive(Default)]
struct Counts {
    starts: usize,
    stops: usize,
    ends: u64,
    last_stop: Option<StopEnd>,
    finds: u64,
    last_found: Option<StartFound>,
}

impl Counts {
    fn state(&self) -> OpState {
        let op = if self.stops > 0 {
            DaemonOp::Stopping
        } else if self.starts > 0 {
            DaemonOp::Starting
        } else {
            DaemonOp::Idle
        };
        OpState {
            op,
            last_stop: self.last_stop,
            last_found: self.last_found,
        }
    }
}

impl DaemonOps {
    pub(crate) fn new() -> Self {
        Self {
            counts: Mutex::new(Counts::default()),
            tx: watch::channel(OpState {
                op: DaemonOp::Idle,
                last_stop: None,
                last_found: None,
            })
            .0,
        }
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<OpState> {
        self.tx.subscribe()
    }

    /// One start token more (`by` = 1) or less (-1).
    pub(crate) fn shift_starts(&self, by: isize) {
        self.change(|counts| counts.starts = counts.starts.saturating_add_signed(by));
    }

    /// A start search found `daemon` — call it while that start's token still lives.
    // ADR-0444: published before the token ends, so no watch value shows the start over (`Idle`) without the daemon it found — a
    //   tray render that reads `Idle` sees the find too and shows the daemon alive (`tray::core::shown_alive`); published after, the
    //   item would show an enabled 「Start」 until a probe.
    pub(crate) fn found(&self, daemon: ProcessIdentity) {
        self.change(|counts| {
            counts.finds += 1;
            counts.last_found = Some(StartFound {
                seq: counts.finds,
                daemon,
                at: Instant::now(),
            });
        });
    }

    /// A stop flight begins — `Stopping` shows until the returned guard ends it ([`Stopping::end`]) or is dropped.
    pub(crate) fn stopping(self: &Arc<Self>) -> Stopping {
        self.change(|counts| counts.stops += 1);
        Stopping {
            ops: self.clone(),
            ended: false,
        }
    }

    // The watch is written under the counts' lock, so two changes at once cannot publish out of order.
    fn change(&self, step: impl FnOnce(&mut Counts)) {
        let mut counts = sync::lock(&self.counts);
        step(&mut counts);
        let state = counts.state();
        self.tx
            .send_if_modified(|shown| std::mem::replace(shown, state) != state);
    }
}

/// The `Stopping` share of one flight. Dropped without [`Self::end`] (its supervisor dropped — the runtime shutting down), it
///   clears its share with no end recorded, so a flight that never ends cannot leave the item on `Stopping`.
pub(crate) struct Stopping {
    ops: Arc<DaemonOps>,
    ended: bool,
}

impl Stopping {
    /// The flight ended with `outcome` against `stopped`: its share of `Stopping` goes and its end is published, in one step.
    pub(crate) fn end(mut self, outcome: StopOutcome, stopped: Option<ProcessIdentity>) {
        self.ended = true;
        self.ops.change(|counts| {
            counts.stops = counts.stops.saturating_sub(1);
            counts.ends += 1;
            counts.last_stop = Some(StopEnd {
                seq: counts.ends,
                outcome,
                stopped,
                at: Instant::now(),
            });
        });
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        if !self.ended {
            self.ops
                .change(|counts| counts.stops = counts.stops.saturating_sub(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAEMON: ProcessIdentity = ProcessIdentity {
        pid: 7,
        start_time: 70,
    };

    #[test]
    fn stopping_wins_over_starting_and_each_lasts_while_its_share_lives() {
        let ops = Arc::new(DaemonOps::new());
        let op = ops.subscribe();
        ops.shift_starts(1);
        assert_eq!(op.borrow().op, DaemonOp::Starting);
        let stopping = ops.stopping();
        assert_eq!(op.borrow().op, DaemonOp::Stopping, "a start racing a stop");
        stopping.end(StopOutcome::Closed, Some(DAEMON));
        assert_eq!(op.borrow().op, DaemonOp::Starting);
        ops.shift_starts(-1);
        assert_eq!(op.borrow().op, DaemonOp::Idle);
    }

    #[test]
    fn each_flight_end_carries_the_next_sequence_its_outcome_and_the_stopped_daemon() {
        let ops = Arc::new(DaemonOps::new());
        let op = ops.subscribe();
        assert_eq!(op.borrow().last_stop, None);
        let end = |op: &watch::Receiver<OpState>| {
            op.borrow()
                .last_stop
                .map(|end| (end.seq, end.outcome, end.stopped))
        };
        let before = Instant::now();
        ops.stopping().end(StopOutcome::Killed, Some(DAEMON));
        assert_eq!(end(&op), Some((1, StopOutcome::Killed, Some(DAEMON))));
        let at = op.borrow().last_stop.map(|end| end.at).unwrap();
        assert!(
            before <= at && at <= Instant::now(),
            "stamped when published"
        );
        ops.stopping().end(StopOutcome::NoTarget, None);
        assert_eq!(end(&op), Some((2, StopOutcome::NoTarget, None)));
    }

    // Two overlapping flights (a new one starting before the old one's end) keep `Stopping` until both ended.
    #[test]
    fn stopping_lasts_until_every_flight_ended() {
        let ops = Arc::new(DaemonOps::new());
        let op = ops.subscribe();
        let old = ops.stopping();
        let new = ops.stopping();
        old.end(StopOutcome::Closed, Some(DAEMON));
        assert_eq!(op.borrow().op, DaemonOp::Stopping);
        new.end(StopOutcome::NoTarget, None);
        assert_eq!(op.borrow().op, DaemonOp::Idle);
    }

    #[test]
    fn a_dropped_flight_clears_stopping_without_an_end() {
        let ops = Arc::new(DaemonOps::new());
        let op = ops.subscribe();
        drop(ops.stopping());
        assert_eq!(
            *op.borrow(),
            OpState {
                op: DaemonOp::Idle,
                last_stop: None,
                last_found: None,
            }
        );
    }

    // ADR-0444: the found daemon is in the watch while `Starting` still shows, and stays after the start ended.
    #[test]
    fn a_found_daemon_shows_while_its_start_runs_and_each_find_takes_the_next_sequence() {
        let ops = Arc::new(DaemonOps::new());
        let op = ops.subscribe();
        ops.shift_starts(1);
        ops.found(DAEMON);
        let shown = *op.borrow();
        assert_eq!((shown.op, shown.last_stop), (DaemonOp::Starting, None));
        assert_eq!(
            shown.last_found.map(|found| (found.seq, found.daemon)),
            Some((1, DAEMON))
        );
        ops.shift_starts(-1);
        assert_eq!(op.borrow().op, DaemonOp::Idle);
        assert_eq!(op.borrow().last_found.map(|found| found.seq), Some(1));
        ops.found(DAEMON);
        assert_eq!(op.borrow().last_found.map(|found| found.seq), Some(2));
    }
}

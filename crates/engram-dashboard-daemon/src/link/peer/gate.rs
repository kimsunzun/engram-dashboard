//! Refused knocks — PCs that tried to link without being on the trusted list. The accept gate records each refusal here: the list is
//!   state for `peer.list` and the app (rows a human adds or ignores), and the refusal log is throttled.
//!
//! ★One time-window budget for every refusal line, not one per PC★ (ADR-0310 D9 per-kind batches, ADR-0346 d5 repeated identical failures):
//!   the first refusal in a [`LOG_WINDOW`] is logged, the rest of that window are counted and folded into the next line with how many
//!   PCs they came from. A stranger rotating keys, or many strangers, therefore gives at most one line per window — the network cannot
//!   drive the log. Memory is bounded too: at most [`MAX_KNOCKS`] PCs are kept in the list (the one heard from least recently goes
//!   first), at most [`MAX_FOLDED_PCS`] distinct PCs are counted per window and at most [`MAX_IGNORED`] PCs are ignored.
//! ★The change signal is not on the log budget★ (ADR-0506): what the network drives — a refusal that records a row, a batch of
//!   same-network events — asks [`NetRing`], which rings at most once per [`NET_RING_MIN`] and folds the rest into one trailing ring.
//! ★Ignored PCs★ ([`Knocks::ignore`], ADR-0506): kept until the daemon restarts (memory only). Their refusals are still logged by the
//!   budget but record no row and ask no ring; only a `peer.ignore` call adds to the set, never the network, and adding the PC drops it.

// ADR-0390, ADR-0506

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant, SystemTime};

use super::id::PeerId;

/// Refusals within this after a logged one are folded into the next line.
pub(crate) const LOG_WINDOW: Duration = Duration::from_secs(60);
/// PCs remembered in the list.
pub(crate) const MAX_KNOCKS: usize = 32;
/// Distinct PCs counted per window — past it the count stops growing, so the logged number is a lower bound.
pub(crate) const MAX_FOLDED_PCS: usize = 1024;
/// PCs ignored per daemon run.
pub(crate) const MAX_IGNORED: usize = 256;
/// The network rings the change signal at most this often ([`NetRing`]).
pub(crate) const NET_RING_MIN: Duration = Duration::from_secs(2);

/// One refused PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Knock {
    pub(crate) id: PeerId,
    /// Refusals this run.
    pub(crate) count: u64,
    pub(crate) first_at: SystemTime,
    pub(crate) last_at: SystemTime,
    /// The last refusal on the runtime's clock — the list's order and its eviction.
    pub(crate) last: Instant,
}

/// What one refusal did ([`Knocks::knock`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) line: LogLine,
    /// A row was added or refreshed — false for an ignored or a listed PC.
    pub(crate) recorded: bool,
}

/// Whether one refusal is logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogLine {
    /// Log now; `folded` = refusals of the previous window not logged, from `pcs` distinct PCs.
    Now { folded: u64, pcs: usize },
    /// Counted for the next line.
    Fold,
}

/// Why [`Knocks::ignore`] changed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotIgnored {
    /// No row has that ID.
    NoRow,
    /// The PC is on the trusted list (a row left by a refusal that raced its add).
    Listed,
    /// [`MAX_IGNORED`] PCs are ignored already.
    Full,
}

#[derive(Debug, Clone)]
struct Window {
    start: Instant,
    folded: u64,
    pcs: HashSet<PeerId>,
}

#[derive(Debug, Default, Clone)]
pub(crate) struct Knocks {
    by_id: HashMap<PeerId, Knock>,
    window: Option<Window>,
    ignored: HashSet<PeerId>,
}

impl Knocks {
    /// Records a refusal of `id` — logged by the one budget; a row unless that PC is ignored or `listed` (on the trusted list, read
    ///   by the caller under this list's lock).
    pub(crate) fn knock(
        &mut self,
        id: PeerId,
        now: Instant,
        wall: SystemTime,
        listed: bool,
    ) -> Refusal {
        // ADR-0506 decision 4: an ignored PC's refusal is still logged, but it records no row (and so asks no ring).
        let recorded = !listed && !self.ignored.contains(&id);
        if recorded {
            self.remember(id, now, wall);
        }
        let line = match &mut self.window {
            Some(window) if now.saturating_duration_since(window.start) < LOG_WINDOW => {
                window.folded += 1;
                if window.pcs.len() < MAX_FOLDED_PCS {
                    window.pcs.insert(id);
                }
                LogLine::Fold
            }
            _ => {
                let (folded, pcs) = self
                    .window
                    .take()
                    .map_or((0, 0), |w| (w.folded, w.pcs.len()));
                self.window = Some(Window {
                    start: now,
                    folded: 0,
                    pcs: HashSet::new(),
                });
                LogLine::Now { folded, pcs }
            }
        };
        Refusal { line, recorded }
    }

    fn remember(&mut self, id: PeerId, now: Instant, wall: SystemTime) {
        if let Some(knock) = self.by_id.get_mut(&id) {
            knock.count += 1;
            knock.last_at = wall;
            knock.last = now;
            return;
        }
        if self.by_id.len() >= MAX_KNOCKS {
            let oldest = self
                .by_id
                .iter()
                .min_by_key(|(_, k)| k.last)
                .map(|(id, _)| *id);
            if let Some(oldest) = oldest {
                self.by_id.remove(&oldest);
            }
        }
        self.by_id.insert(
            id,
            Knock {
                id,
                count: 1,
                first_at: wall,
                last_at: wall,
                last: now,
            },
        );
    }

    /// The remembered PCs, most recent first.
    pub(crate) fn list(&self) -> Vec<Knock> {
        let mut knocks: Vec<Knock> = self.by_id.values().cloned().collect();
        knocks.sort_by(|a, b| b.last.cmp(&a.last));
        knocks
    }

    /// Ignores the PC of a row until the daemon restarts: its row goes and its later refusals record none. Nothing changes when no row
    ///   has that ID, the PC is `listed` (read by the caller under this list's lock) or the set is full.
    pub(crate) fn ignore(&mut self, id: &PeerId, listed: bool) -> Result<(), NotIgnored> {
        if !self.by_id.contains_key(id) {
            return Err(NotIgnored::NoRow);
        }
        if listed {
            return Err(NotIgnored::Listed);
        }
        // ADR-0506 decision 4: no eviction at capacity — an evicted ID would come back before the restart [Ignore] promises.
        if self.ignored.len() >= MAX_IGNORED {
            return Err(NotIgnored::Full);
        }
        self.by_id.remove(id);
        self.ignored.insert(*id);
        Ok(())
    }

    /// Forgets a PC — it was added to the list: its row goes and an ignore of it ends.
    pub(crate) fn forget(&mut self, id: &PeerId) {
        self.by_id.remove(id);
        self.ignored.remove(id);
    }

    /// Ends an ignore of `id` — a row it has stays.
    pub(crate) fn end_ignore(&mut self, id: &PeerId) {
        self.ignored.remove(id);
    }

    /// The PCs ignored this run.
    pub(crate) fn ignored(&self) -> Vec<PeerId> {
        self.ignored.iter().copied().collect()
    }
}

/// What [`NetRing::ask`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ring {
    /// Ring the change signal now.
    Now,
    /// The trailing ring is armed for [`NetRing::due`] — its owner must schedule it.
    Armed,
    /// The trailing ring was armed already — it covers this ask.
    Pending,
}

/// The change-signal limiter for what the network drives (module head). Pure — time comes in as an argument.
#[derive(Debug, Default)]
pub(crate) struct NetRing {
    last: Option<Instant>,
    trailing: Option<Instant>,
}

impl NetRing {
    /// A change the network made: ring now if the last ring was at least [`NET_RING_MIN`] ago, else one trailing ring at that mark
    ///   (armed once, however many ask).
    // ADR-0506 decision 1: an ask is rung within NET_RING_MIN — at once or by the one trailing ring, which never moves later — while
    //   the actor is free: a reconcile (the endpoint brought up or down) or another await in the actor loop delays the trailing ring
    //   (as it delayed the old trailing tick).
    pub(crate) fn ask(&mut self, now: Instant) -> Ring {
        if self.trailing.is_some() {
            return Ring::Pending;
        }
        match self.last {
            Some(last) if now.saturating_duration_since(last) < NET_RING_MIN => {
                self.trailing = Some(last + NET_RING_MIN);
                Ring::Armed
            }
            _ => {
                self.last = Some(now);
                Ring::Now
            }
        }
    }

    /// When the armed trailing ring is due.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.trailing
    }

    /// Whether the trailing ring is due at `now` — then it is taken and counts as the last ring.
    pub(crate) fn take_due(&mut self, now: Instant) -> bool {
        match self.trailing {
            Some(at) if now >= at => {
                self.trailing = None;
                self.last = Some(now);
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u8) -> PeerId {
        PeerId::from_bytes([n; 32])
    }

    fn logged(refusal: Refusal) -> bool {
        matches!(refusal.line, LogLine::Now { .. })
    }

    #[test]
    fn the_first_refusal_logs_and_the_rest_of_the_window_fold_into_the_next_line() {
        let mut knocks = Knocks::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        assert_eq!(
            knocks.knock(id(1), t, wall, false).line,
            LogLine::Now { folded: 0, pcs: 0 }
        );
        assert_eq!(
            knocks
                .knock(id(1), t + Duration::from_secs(1), wall, false)
                .line,
            LogLine::Fold
        );
        assert_eq!(
            knocks
                .knock(id(2), t + Duration::from_secs(30), wall, false)
                .line,
            LogLine::Fold,
            "another PC shares the window"
        );
        assert_eq!(
            knocks.knock(id(1), t + LOG_WINDOW, wall, false).line,
            LogLine::Now { folded: 2, pcs: 2 }
        );
        let list = knocks.list();
        assert_eq!(
            list.iter().map(|k| (k.id, k.count)).collect::<Vec<_>>(),
            [(id(1), 3), (id(2), 1)]
        );
    }

    #[test]
    fn a_hundred_distinct_keys_in_one_window_give_one_line() {
        let mut knocks = Knocks::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        let lines = (0..100u8)
            .filter(|n| {
                logged(knocks.knock(
                    id(*n),
                    t + Duration::from_millis(u64::from(*n)),
                    wall,
                    false,
                ))
            })
            .count();
        assert_eq!(lines, 1);
        assert_eq!(
            knocks.knock(id(200), t + LOG_WINDOW, wall, false).line,
            LogLine::Now {
                folded: 99,
                pcs: 99
            }
        );
        assert_eq!(knocks.list().len(), MAX_KNOCKS, "the list stays bounded");
    }

    #[test]
    fn at_most_max_knocks_are_kept_and_the_least_recent_goes_first() {
        let mut knocks = Knocks::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        for n in 0..MAX_KNOCKS as u8 {
            knocks.knock(id(n), t + Duration::from_secs(u64::from(n)), wall, false);
        }
        // PC 0 knocks again — now PC 1 is the least recent.
        knocks.knock(id(0), t + Duration::from_secs(100), wall, false);
        knocks.knock(id(200), t + Duration::from_secs(101), wall, false);
        let list = knocks.list();
        assert_eq!(list.len(), MAX_KNOCKS);
        assert!(list.iter().any(|k| k.id == id(0)));
        assert!(!list.iter().any(|k| k.id == id(1)));
        knocks.forget(&id(200));
        assert!(!knocks.list().iter().any(|k| k.id == id(200)));
    }

    /// ADR-0506 decision 1: a row for every refused PC at any time — each refusal records or refreshes one, whatever the log budget does.
    #[test]
    fn every_refusal_records_a_row_whether_it_is_logged_or_folded() {
        let mut knocks = Knocks::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        let first = knocks.knock(id(1), t, wall, false);
        assert!(logged(first) && first.recorded);
        let folded = knocks.knock(id(2), t + Duration::from_secs(1), wall, false);
        assert_eq!(
            folded,
            Refusal {
                line: LogLine::Fold,
                recorded: true
            }
        );
        let again = knocks.knock(id(2), t + Duration::from_secs(2), wall, false);
        assert!(again.recorded, "a refreshed row is a change too");
        assert_eq!(
            knocks
                .list()
                .iter()
                .map(|k| (k.id, k.count))
                .collect::<Vec<_>>(),
            [(id(2), 2), (id(1), 1)]
        );
    }

    /// ADR-0506 decision 4: an ignored PC's row goes, its later refusals record none (still logged by the budget), and adding it ends
    ///   the ignore.
    #[test]
    fn an_ignored_pc_records_no_row_until_it_is_added() {
        let mut knocks = Knocks::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        knocks.knock(id(1), t, wall, false);
        knocks.knock(id(2), t, wall, false);
        assert_eq!(knocks.ignore(&id(1), false), Ok(()));
        assert!(knocks.list().iter().all(|k| k.id != id(1)), "its row went");
        let later = knocks.knock(id(1), t + LOG_WINDOW, wall, false);
        assert_eq!(
            later,
            Refusal {
                line: LogLine::Now { folded: 1, pcs: 1 },
                recorded: false
            },
            "logged (with the PC 2 refusal folded before it), no row"
        );
        assert!(knocks.list().iter().all(|k| k.id != id(1)));
        assert_eq!(
            knocks.ignore(&id(1), false),
            Err(NotIgnored::NoRow),
            "no row to ignore"
        );
        knocks.forget(&id(1));
        assert!(
            knocks.knock(id(1), t + LOG_WINDOW, wall, false).recorded,
            "added (then removed): rows again"
        );
    }

    /// A listed PC's refusal records no row, and a row left for a listed PC is not ignored (the caller reads the list under the lock).
    #[test]
    fn a_listed_pc_records_no_row_and_is_not_ignored() {
        let mut knocks = Knocks::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        assert!(!knocks.knock(id(1), t, wall, true).recorded);
        assert!(knocks.list().is_empty());
        assert_eq!(
            knocks.ignore(&id(1), true),
            Err(NotIgnored::NoRow),
            "no row first"
        );
        knocks.knock(id(1), t, wall, false);
        assert_eq!(knocks.ignore(&id(1), true), Err(NotIgnored::Listed));
        assert_eq!(knocks.list().len(), 1, "its row stays");
        assert!(knocks.ignored().is_empty());
    }

    /// ADR-0506 decision 4: the 256th ignore is taken, the 257th refused with nothing changed — no eviction.
    #[test]
    fn at_most_max_ignored_pcs_are_ignored_and_the_next_changes_nothing() {
        let mut knocks = Knocks::default();
        let t = Instant::now();
        let wall = SystemTime::now();
        let pcs: Vec<PeerId> = (0..=MAX_IGNORED as u32)
            .map(|n| {
                let mut bytes = [0u8; 32];
                bytes[..4].copy_from_slice(&n.to_le_bytes());
                PeerId::from_bytes(bytes)
            })
            .collect();
        for pc in &pcs[..MAX_IGNORED] {
            knocks.knock(*pc, t, wall, false);
            assert_eq!(knocks.ignore(pc, false), Ok(()));
        }
        let last = pcs[MAX_IGNORED];
        knocks.knock(last, t, wall, false);
        assert_eq!(knocks.ignore(&last, false), Err(NotIgnored::Full));
        assert!(knocks.list().iter().any(|k| k.id == last), "its row stays");
        let ignored: HashSet<PeerId> = knocks.ignored().into_iter().collect();
        assert_eq!(
            ignored,
            pcs[..MAX_IGNORED].iter().copied().collect::<HashSet<_>>(),
            "all 256 still ignored — none evicted"
        );
        assert!(
            !knocks.knock(pcs[0], t, wall, false).recorded,
            "the first one is still ignored"
        );
    }

    #[test]
    fn the_first_ask_rings_at_once() {
        let mut ring = NetRing::default();
        let t = Instant::now();
        assert_eq!(ring.ask(t), Ring::Now);
        assert_eq!(ring.due(), None);
        assert_eq!(
            ring.ask(t + NET_RING_MIN),
            Ring::Now,
            "a gap of NET_RING_MIN rings at once again"
        );
    }

    /// ADR-0506 decision 1: asks within NET_RING_MIN of a ring arm one trailing ring at that mark — never more, never later.
    #[test]
    fn asks_within_the_gap_arm_one_trailing_ring_at_its_end() {
        let mut ring = NetRing::default();
        let t = Instant::now();
        assert_eq!(ring.ask(t), Ring::Now);
        assert_eq!(ring.ask(t + Duration::from_millis(10)), Ring::Armed);
        for ms in [500, 1_000, 1_999] {
            assert_eq!(ring.ask(t + Duration::from_millis(ms)), Ring::Pending);
        }
        assert_eq!(ring.due(), Some(t + NET_RING_MIN));
        assert!(!ring.take_due(t + NET_RING_MIN - Duration::from_millis(1)));
        assert!(ring.take_due(t + NET_RING_MIN));
        assert!(!ring.take_due(t + NET_RING_MIN), "once");
        assert_eq!(ring.due(), None);
        // The trailing ring counts as the last one.
        assert_eq!(
            ring.ask(t + NET_RING_MIN + Duration::from_millis(1)),
            Ring::Armed
        );
        assert_eq!(ring.due(), Some(t + NET_RING_MIN * 2));
    }
}

//! When the runtime store tells its listener (ADR-0469): the coalescing rule and the settle push, as a state machine the
//! `runtime-notify` thread drives with the store's clock.
//!
//! - A change of an entry's state kind (and an adapter dropped from the snapshot) is due at once.
//! - A `Downloading` update of an entry already downloading is due at most once per [`PROGRESS_EVERY`] for that entry; a
//!   held one falls due when that span ends, so the last count is not dropped when the next one never comes.
//! - [`SETTLE_AFTER`] after an entry reaches a terminal state the snapshot is due once more, changed or not: a receiver
//!   whose queue was full when the terminal state went out gets it again. Each pending settle push keeps its own time,
//!   in order, so a later terminal state never postpones an earlier one's. An entry has at most one pending: its next
//!   terminal state replaces it (the state it was owed for is no longer in the snapshot), so the queue never holds more
//!   than the snapshot's entries.
//!
//! A push sends the whole latest snapshot, so one push covers everything due — and holds no state an entry passed through
//! between two pushes. Nothing current is lost: the latest snapshot holds each entry's current state (its terminal state
//! once reached, its latest count while downloading), and a held count is pushed when its span ends.
// ADR-0469

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::snapshot::{EntryState, RuntimeKey};

/// The least time between two pushes of one entry's download count.
pub const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// How long after a terminal state the snapshot is pushed once more.
pub const SETTLE_AFTER: Duration = Duration::from_secs(1);

/// One entry of the snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) enum Entry {
    Node,
    Adapter(RuntimeKey),
}

#[derive(Debug, Default)]
pub(crate) struct Coalescer {
    /// When each downloading entry's count was last pushed.
    pushed_progress: HashMap<Entry, Instant>,
    /// When the earliest held count falls due.
    held_until: Option<Instant>,
    due_now: bool,
    /// The pending settle pushes, earliest first: the entry and when its push falls due.
    settle: VecDeque<(Entry, Instant)>,
}

impl Coalescer {
    /// `entry` went from `old` to `new` at `now`.
    pub(crate) fn changed(
        &mut self,
        entry: Entry,
        old: &EntryState,
        new: &EntryState,
        now: Instant,
    ) {
        let downloading = |state: &EntryState| matches!(state, EntryState::Downloading { .. });
        if downloading(old) && downloading(new) {
            match self.pushed_progress.get(&entry) {
                Some(&at) if now < at + PROGRESS_EVERY => {
                    let due = at + PROGRESS_EVERY;
                    self.held_until = Some(self.held_until.map_or(due, |held| held.min(due)));
                }
                _ => self.due_now = true,
            }
            return;
        }
        self.due_now = true;
        if !downloading(new) {
            self.pushed_progress.remove(&entry);
        }
        if is_terminal(new) {
            // ADR-0469: a later terminal state never postpones a pending settle push; it gets its own after it. Callers
            //   read the clock before the store's lock, so `now` can come out of order: inserted by deadline.
            self.settle.retain(|(pending, _)| *pending != entry);
            let due = now + SETTLE_AFTER;
            let at = self.settle.partition_point(|(_, pending)| *pending <= due);
            self.settle.insert(at, (entry, due));
        }
    }

    /// An adapter left the snapshot.
    pub(crate) fn dropped(&mut self, entry: &Entry) {
        self.pushed_progress.remove(entry);
        self.settle.retain(|(pending, _)| pending != entry);
        self.due_now = true;
    }

    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.due_now
            || self.held_until.is_some_and(|at| at <= now)
            || self.settle.front().is_some_and(|(_, at)| *at <= now)
    }

    /// A push went out at `now`; `downloading` = the entries it showed downloading.
    pub(crate) fn pushed(&mut self, now: Instant, downloading: impl IntoIterator<Item = Entry>) {
        self.due_now = false;
        self.held_until = None;
        while self.settle.front().is_some_and(|(_, at)| *at <= now) {
            self.settle.pop_front();
        }
        for entry in downloading {
            self.pushed_progress.insert(entry, now);
        }
    }

    /// When the next held count or settle push falls due, if any.
    pub(crate) fn next_due(&self) -> Option<Instant> {
        match (self.held_until, self.settle.front().map(|(_, at)| *at)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }
}

/// Ready, Override, Failed and Unavailable: the entry stays so until a later `ensure` or start.
fn is_terminal(state: &EntryState) -> bool {
    matches!(
        state,
        EntryState::Ready { .. }
            | EntryState::Override { .. }
            | EntryState::Failed { .. }
            | EntryState::Unavailable { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn downloading(bytes: u64) -> EntryState {
        EntryState::Downloading { bytes, total: None }
    }

    /// Pushes at each `now` at which a push is due, the way the notify thread does, and counts them.
    struct Driver {
        coalescer: Coalescer,
        pushes: Vec<Instant>,
    }

    impl Driver {
        fn new() -> Driver {
            Driver {
                coalescer: Coalescer::default(),
                pushes: Vec::new(),
            }
        }

        fn tick(&mut self, now: Instant, downloading: &[Entry]) {
            if self.coalescer.is_due(now) {
                self.coalescer.pushed(now, downloading.iter().cloned());
                self.pushes.push(now);
            }
        }
    }

    #[test]
    fn a_download_count_is_pushed_at_most_once_per_250_ms_and_the_last_one_is_not_dropped() {
        let start = Instant::now();
        let mut d = Driver::new();
        d.coalescer
            .changed(Entry::Node, &EntryState::Queued, &downloading(0), start);
        d.tick(start, &[Entry::Node]);
        assert_eq!(d.pushes.len(), 1, "the first Downloading is a state change");
        let mut last = 0;
        for ms in (10..=1000).step_by(10) {
            let now = start + Duration::from_millis(ms);
            d.coalescer
                .changed(Entry::Node, &downloading(last), &downloading(ms), now);
            last = ms;
            d.tick(now, &[Entry::Node]);
        }
        let pushes = d.pushes.clone();
        for pair in pushes.windows(2) {
            assert!(pair[1] - pair[0] >= PROGRESS_EVERY, "{pushes:?}");
        }
        // 0, 250, 500, 750, 1000 ms.
        assert_eq!(pushes.len(), 5, "{pushes:?}");
        // One more count right after the last push: held, and due when its span ends — no later update needed.
        let now = start + Duration::from_millis(1010);
        d.coalescer
            .changed(Entry::Node, &downloading(last), &downloading(1010), now);
        assert!(!d.coalescer.is_due(now));
        assert_eq!(
            d.coalescer.next_due(),
            Some(start + Duration::from_millis(1250))
        );
        assert!(d.coalescer.is_due(start + Duration::from_millis(1250)));
    }

    #[test]
    fn every_state_change_is_due_at_once_even_inside_a_held_span() {
        let start = Instant::now();
        let mut d = Driver::new();
        let a = Entry::Adapter(RuntimeKey::new("p", "a").unwrap());
        d.coalescer
            .changed(a.clone(), &EntryState::Queued, &downloading(0), start);
        d.tick(start, std::slice::from_ref(&a));
        let soon = start + Duration::from_millis(10);
        d.coalescer
            .changed(a.clone(), &downloading(0), &downloading(5), soon);
        assert!(!d.coalescer.is_due(soon), "held");
        d.coalescer
            .changed(a.clone(), &downloading(5), &EntryState::Installing, soon);
        assert!(d.coalescer.is_due(soon), "a new state kind is not held");
        d.tick(soon, &[]);
        // Downloading again later is a state change again, not a count inside the old span.
        let later = soon + Duration::from_millis(1);
        d.coalescer
            .changed(a, &EntryState::Installing, &downloading(0), later);
        assert!(d.coalescer.is_due(later));
    }

    #[test]
    fn a_terminal_state_is_pushed_again_once_a_second_later() {
        let start = Instant::now();
        let mut d = Driver::new();
        let ready = EntryState::Ready {
            path: PathBuf::from("x"),
        };
        d.coalescer
            .changed(Entry::Node, &EntryState::Unpacking, &ready, start);
        d.tick(start, &[]);
        assert_eq!(d.pushes.len(), 1);
        assert_eq!(d.coalescer.next_due(), Some(start + SETTLE_AFTER));
        let before = start + SETTLE_AFTER - Duration::from_millis(1);
        d.tick(before, &[]);
        assert_eq!(d.pushes.len(), 1, "not before the second");
        d.tick(start + SETTLE_AFTER, &[]);
        assert_eq!(d.pushes.len(), 2, "the settle push");
        assert_eq!(d.coalescer.next_due(), None);
        d.tick(start + SETTLE_AFTER * 5, &[]);
        assert_eq!(d.pushes.len(), 2, "once");
    }

    #[test]
    fn a_later_terminal_state_does_not_postpone_the_pending_settle_push_and_gets_its_own() {
        let start = Instant::now();
        let mut d = Driver::new();
        let ready = EntryState::Ready {
            path: PathBuf::from("x"),
        };
        let a = Entry::Adapter(RuntimeKey::new("p", "a").unwrap());
        d.coalescer
            .changed(Entry::Node, &EntryState::Unpacking, &ready, start);
        d.tick(start, &[]);
        let later = start + Duration::from_millis(600);
        let failed = EntryState::Failed {
            reason: "r".into(),
            url: None,
        };
        d.coalescer
            .changed(a, &EntryState::Installing, &failed, later);
        d.tick(later, &[]);
        assert_eq!(
            d.coalescer.next_due(),
            Some(start + SETTLE_AFTER),
            "not postponed"
        );
        d.tick(start + SETTLE_AFTER, &[]);
        assert_eq!(d.pushes.len(), 3, "the first settle push");
        assert_eq!(
            d.coalescer.next_due(),
            Some(later + SETTLE_AFTER),
            "the later terminal state's own"
        );
        d.tick(later + SETTLE_AFTER, &[]);
        assert_eq!(d.pushes.len(), 4);
        assert_eq!(d.coalescer.next_due(), None);
    }

    #[test]
    fn three_staggered_terminal_states_each_get_their_own_settle_push_a_second_later() {
        let start = Instant::now();
        let mut d = Driver::new();
        let failed = EntryState::Failed {
            reason: "r".into(),
            url: None,
        };
        let at = |ms: u64| start + Duration::from_millis(ms);
        for (ms, adapter) in [(0, "a"), (300, "b"), (600, "c")] {
            let entry = Entry::Adapter(RuntimeKey::new("p", adapter).unwrap());
            d.coalescer
                .changed(entry, &EntryState::Installing, &failed, at(ms));
            d.tick(at(ms), &[]);
        }
        assert_eq!(d.pushes, [at(0), at(300), at(600)], "each at once");
        for due in [1000, 1300, 1600] {
            assert_eq!(d.coalescer.next_due(), Some(at(due)), "not moved later");
            d.tick(at(due) - Duration::from_millis(1), &[]);
            d.tick(at(due), &[]);
        }
        assert_eq!(
            d.pushes,
            [at(0), at(300), at(600), at(1000), at(1300), at(1600)]
        );
        assert_eq!(d.coalescer.next_due(), None);
    }

    #[test]
    fn a_terminal_state_reported_out_of_clock_order_keeps_the_settle_queue_in_deadline_order() {
        let start = Instant::now();
        let mut c = Coalescer::default();
        let failed = EntryState::Failed {
            reason: "r".into(),
            url: None,
        };
        let at = |ms: u64| start + Duration::from_millis(ms);
        let entry = |adapter: &str| Entry::Adapter(RuntimeKey::new("p", adapter).unwrap());
        for (ms, adapter) in [(600, "c"), (0, "a"), (300, "b")] {
            c.changed(entry(adapter), &EntryState::Installing, &failed, at(ms));
        }
        c.pushed(at(600), []);
        for due in [1000, 1300, 1600] {
            assert_eq!(c.next_due(), Some(at(due)));
            assert!(!c.is_due(at(due) - Duration::from_millis(1)));
            c.pushed(at(due), []);
        }
        assert_eq!(c.next_due(), None);
    }

    #[test]
    fn an_entrys_next_terminal_state_replaces_its_own_pending_settle_push_only() {
        let start = Instant::now();
        let mut c = Coalescer::default();
        let failed = EntryState::Failed {
            reason: "r".into(),
            url: None,
        };
        let a = Entry::Adapter(RuntimeKey::new("p", "a").unwrap());
        let b = Entry::Adapter(RuntimeKey::new("p", "b").unwrap());
        let at = |ms: u64| start + Duration::from_millis(ms);
        c.changed(a.clone(), &EntryState::Installing, &failed, at(0));
        c.changed(b, &EntryState::Installing, &failed, at(100));
        c.changed(a.clone(), &failed, &EntryState::Queued, at(200));
        c.changed(a, &EntryState::Installing, &failed, at(300));
        c.pushed(at(300), []);
        assert_eq!(c.settle.len(), 2, "one per entry");
        assert_eq!(c.next_due(), Some(at(1100)), "b's own, not moved");
        c.pushed(at(1100), []);
        assert_eq!(c.next_due(), Some(at(1300)), "a's latest");
    }

    #[test]
    fn a_non_terminal_change_arms_no_settle_push_and_a_dropped_adapter_is_due_at_once() {
        let start = Instant::now();
        let mut c = Coalescer::default();
        c.changed(
            Entry::Node,
            &EntryState::Queued,
            &EntryState::Unpacking,
            start,
        );
        c.pushed(start, []);
        assert_eq!(c.next_due(), None);
        c.dropped(&Entry::Adapter(RuntimeKey::new("p", "a").unwrap()));
        assert!(c.is_due(start));
    }
}

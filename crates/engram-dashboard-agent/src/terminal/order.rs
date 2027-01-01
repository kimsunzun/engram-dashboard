//! The calls for one terminal run one after the other, in the order they arrived — also when each runs on a thread of its own.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};

use engram_dashboard_base::sync;

use super::TerminalId;

/// Who stands in line for which terminal. Its lock is a leaf held for one map operation.
#[derive(Default)]
pub(super) struct Order {
    lines: Mutex<Lines>,
    moved: Condvar,
}

#[derive(Default)]
struct Lines {
    next: u64,
    /// An empty line is removed, so ids that are never used again leave nothing.
    by_id: HashMap<TerminalId, VecDeque<u64>>,
    /// The tickets somebody is blocked with, or was.
    #[cfg(any(test, feature = "test-harness"))]
    waited: Vec<u64>,
}

impl Order {
    /// Stands at the end of the line of `id` from now on. Never waits.
    pub(super) fn stand(self: &Arc<Self>, id: TerminalId) -> InLine {
        let mut lines = sync::lock(&self.lines);
        let ticket = lines.next;
        lines.next += 1;
        lines.by_id.entry(id).or_default().push_back(ticket);
        InLine {
            order: Arc::clone(self),
            id,
            ticket,
        }
    }
}

#[cfg(any(test, feature = "test-harness"))]
impl Order {
    /// Whether somebody who stands in the line of `id` is blocked in [`InLine::wait`].
    pub(super) fn somebody_waits(&self, id: TerminalId) -> bool {
        let lines = sync::lock(&self.lines);
        let line = lines.by_id.get(&id);
        line.is_some_and(|line| line.iter().any(|ticket| lines.waited.contains(ticket)))
    }
}

/// One place in the line of a terminal, left when it drops — on every way out, also by a caller that never came to its call.
pub(super) struct InLine {
    order: Arc<Order>,
    id: TerminalId,
    ticket: u64,
}

impl InLine {
    pub(super) fn id(&self) -> TerminalId {
        self.id
    }

    /// Blocks until everybody who stood here before has left.
    pub(super) fn wait(&self) {
        let mut lines = sync::lock(&self.order.lines);
        while lines.by_id.get(&self.id).and_then(VecDeque::front) != Some(&self.ticket) {
            #[cfg(any(test, feature = "test-harness"))]
            lines.waited.push(self.ticket);
            lines = self
                .order
                .moved
                .wait(lines)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }
}

impl Drop for InLine {
    fn drop(&mut self) {
        {
            let mut lines = sync::lock(&self.order.lines);
            if let Some(line) = lines.by_id.get_mut(&self.id) {
                line.retain(|ticket| *ticket != self.ticket);
                if line.is_empty() {
                    lines.by_id.remove(&self.id);
                }
            }
        }
        self.order.moved.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;
    use uuid::Uuid;

    const GUARD: Duration = Duration::from_secs(20);

    #[test]
    fn places_are_served_in_the_order_they_were_taken_whoever_waits_first() {
        let order = Arc::new(Order::default());
        let id = TerminalId(Uuid::new_v4());
        let places: Vec<InLine> = (0..3).map(|_| order.stand(id)).collect();
        let (served, seen) = mpsc::channel();
        let threads: Vec<_> = places
            .into_iter()
            .enumerate()
            .rev()
            .map(|(n, place)| {
                let served = served.clone();
                std::thread::spawn(move || {
                    place.wait();
                    served.send(n).unwrap();
                })
            })
            .collect();
        let order_seen: Vec<usize> = (0..3).map(|_| seen.recv_timeout(GUARD).unwrap()).collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(order_seen, [0, 1, 2]);
        assert!(sync::lock(&order.lines).by_id.is_empty());
    }

    #[test]
    fn another_terminal_does_not_wait_and_a_place_given_up_holds_nobody() {
        let order = Arc::new(Order::default());
        let (one, two) = (TerminalId(Uuid::new_v4()), TerminalId(Uuid::new_v4()));
        let first = order.stand(one);
        let given_up = order.stand(one);
        let third = order.stand(one);
        order.stand(two).wait();
        first.wait();
        drop(given_up);
        drop(first);
        third.wait();
    }
}

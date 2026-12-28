//! The gate a terminal's reader thread stands at before each read — a viewer that has fallen behind holds it, so the pipe fills
//!   and the program waits in its own write instead of the app link filling up.
//!
//! One gate per incarnation, made by its `OutputCore`:
//! - A viewer's sink reports through the [`BacklogReporter`] it got when it was subscribed; it decides itself what "behind" means.
//! - The terminal's pump (`transport/pty.rs` `run_pump`) is the only waiter. Chat links have the gate and never wait at it.
//! - A viewer that gives way holds it only while no other kind is subscribed — a slow phone never slows the PC's own view down.
//! - The core removes a subscription that ended, and the terminal opens the gate for good at a stop and, where its close needs a
//!   reader, at the child's own end. A subscription that is gone holds nothing, so an agent nobody receives never waits.
//!
//! ★The lock is a leaf★: no other lock is taken and nothing is called while it is held, so a report may come from anywhere — under
//!   the subscribers lock, inside a `Drop`. The whole condition the waiter looks at lives under it; looking at the subscribers list
//!   from here would invert that order.
// ADR-0562
// ADR-0563
// ADR-0006

#[cfg(test)]
use std::sync::OnceLock;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use engram_dashboard_base::sync;

use crate::types::SinkId;

/// Runs each time the waiter is about to sleep, with the gate's lock held.
#[cfg(test)]
pub(crate) type SleepHook = Box<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub(crate) struct PauseGate {
    state: Mutex<GateState>,
    changed: Condvar,
    #[cfg(test)]
    before_sleep: OnceLock<SleepHook>,
}

#[derive(Default)]
struct GateState {
    subscriptions: Vec<Subscription>,
    next_id: u64,
    open_for_good: bool,
}

/// ★The last step is kept while the subscription is free too★ — a report travels without a lock, so a "behind" overtaken by the
///   "free" after it would otherwise stick.
struct Subscription {
    id: u64,
    sink: SinkId,
    /// Holds only while every other subscription gives way too (`OutputSink::gives_way`).
    gives_way: bool,
    last_step: Option<u64>,
    behind: bool,
}

impl GateState {
    fn holds(&self) -> bool {
        let all_give_way = self.subscriptions.iter().all(|s| s.gives_way);
        !self.open_for_good
            && self
                .subscriptions
                .iter()
                .any(|s| s.behind && (all_give_way || !s.gives_way))
    }
}

impl PauseGate {
    /// Adds a subscription, free until its reporter says otherwise.
    pub(crate) fn register(self: &Arc<Self>, sink: SinkId, gives_way: bool) -> BacklogReporter {
        let subscription = self.change(|state| {
            let id = state.next_id;
            state.next_id += 1;
            state.subscriptions.push(Subscription {
                id,
                sink,
                gives_way,
                last_step: None,
                behind: false,
            });
            id
        });
        BacklogReporter {
            gate: self.clone(),
            subscription,
        }
    }

    /// Takes the subscriptions of `sinks` out — what their reporters still say is ignored from here on.
    pub(crate) fn remove(&self, sinks: &[SinkId]) {
        self.change(|state| state.subscriptions.retain(|s| !sinks.contains(&s.sink)));
    }

    /// Releases the waiter and never holds it again, whatever the viewers report.
    pub(crate) fn open_for_good(&self) {
        self.change(|state| state.open_for_good = true);
    }

    /// Waits while any subscription is behind. Only the terminal's reader thread calls this, holding no lock.
    pub(crate) fn wait_until_free(&self) {
        let mut state = sync::lock(&self.state);
        while state.holds() {
            #[cfg(test)]
            if let Some(hook) = self.before_sleep.get() {
                hook();
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn change<R>(&self, change: impl FnOnce(&mut GateState) -> R) -> R {
        let result = change(&mut sync::lock(&self.state));
        self.changed.notify_all();
        result
    }

    #[cfg(test)]
    pub(crate) fn holds(&self) -> bool {
        sync::lock(&self.state).holds()
    }

    #[cfg(test)]
    pub(crate) fn on_sleep(&self, hook: SleepHook) {
        assert!(
            self.before_sleep.set(hook).is_ok(),
            "one sleep hook per gate"
        );
    }
}

/// One subscription's line to its agent's gate — the sink gets it through `OutputSink::attach_backlog` and says with it whether it
///   is behind. Clones speak for the same subscription.
///
/// It holds the gate alone, never the core, the session or the sink, so a sink (or an item in its queue) may keep it for as long as
///   it likes. ★Release your own lock before reporting★ — the steps put crossing reports in order, not a lock around them.
// ADR-0562
#[derive(Clone)]
pub struct BacklogReporter {
    gate: Arc<PauseGate>,
    subscription: u64,
}

impl BacklogReporter {
    /// Says that this subscription is now `behind` (its agent's terminal is not read further) or free again.
    ///
    /// `step` numbers the sink's transitions and grows with each. A step not above the last one seen is ignored, and so is every
    ///   report after the subscription ended. Takes the gate's leaf lock for a moment, never waits for anything else and never
    ///   panics — callable from any thread, also inside a `Drop` or under the subscribers lock.
    pub fn report(&self, step: u64, behind: bool) {
        self.gate.change(|state| {
            let known = state
                .subscriptions
                .iter_mut()
                .find(|s| s.id == self.subscription);
            if let Some(subscription) = known {
                if subscription.last_step.is_none_or(|last| step > last) {
                    subscription.last_step = Some(step);
                    subscription.behind = behind;
                }
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn gate(&self) -> &Arc<PauseGate> {
        &self.gate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    use std::time::Duration;

    /// Hang guard — every wait below ends by a signal.
    const GUARD: Duration = Duration::from_secs(10);

    /// A thread standing at the gate. `asleep` gets one message each time it finds the gate held, `passed` one when it gets through.
    struct Waiter {
        asleep: Receiver<()>,
        passed: Receiver<()>,
    }

    impl Waiter {
        fn start(gate: &Arc<PauseGate>) -> Self {
            let (asleep_tx, asleep) = channel();
            gate.on_sleep(Box::new(move || {
                let _ = asleep_tx.send(());
            }));
            Self {
                asleep,
                passed: pass(gate),
            }
        }

        /// ★Each wake that finds the gate still held is one more message★, so this shows the last change did not let it through.
        fn is_held(&self) {
            self.asleep
                .recv_timeout(GUARD)
                .expect("the waiter did not go to sleep");
            assert!(self.passed.try_recv().is_err(), "the waiter got through");
        }

        fn gets_through(&self) {
            self.passed
                .recv_timeout(GUARD)
                .expect("the waiter is still held");
        }
    }

    fn pass(gate: &Arc<PauseGate>) -> Receiver<()> {
        let (tx, rx) = channel();
        let gate = gate.clone();
        std::thread::spawn(move || {
            gate.wait_until_free();
            let _ = tx.send(());
        });
        rx
    }

    fn gate() -> Arc<PauseGate> {
        Arc::new(PauseGate::default())
    }

    #[test]
    fn without_a_subscription_that_is_behind_nobody_waits() {
        let gate = gate();
        pass(&gate).recv_timeout(GUARD).expect("no subscription");
        let _silent = gate.register(SinkId::new_v4(), false);
        pass(&gate).recv_timeout(GUARD).expect("nothing reported");
    }

    #[test]
    fn a_subscription_that_is_behind_holds_the_waiter_until_it_is_free() {
        let gate = gate();
        let viewer = gate.register(SinkId::new_v4(), false);
        viewer.report(1, true);
        let waiter = Waiter::start(&gate);
        waiter.is_held();
        viewer.report(2, false);
        waiter.gets_through();
    }

    #[test]
    fn any_one_of_several_subscriptions_holds_the_waiter() {
        let gate = gate();
        let slow = gate.register(SinkId::new_v4(), false);
        let slower = gate.register(SinkId::new_v4(), false);
        slow.report(1, true);
        slower.report(1, true);
        let waiter = Waiter::start(&gate);
        waiter.is_held();
        slow.report(2, false);
        waiter.is_held();
        slower.report(2, false);
        waiter.gets_through();
    }

    /// A viewer that gives way holds a terminal it is alone with (or shares with its like), and lets go the moment another kind is there.
    #[test]
    fn a_subscription_that_gives_way_holds_the_waiter_only_among_its_like() {
        let gate = gate();
        let phone = gate.register(SinkId::new_v4(), true);
        let _other_phone = gate.register(SinkId::new_v4(), true);
        phone.report(1, true);
        let waiter = Waiter::start(&gate);
        waiter.is_held();
        let app_sink = SinkId::new_v4();
        let app = gate.register(app_sink, false);
        waiter.gets_through();
        app.report(1, true);
        assert!(gate.holds(), "the other kind holds as ever");
        app.report(2, false);
        assert!(!gate.holds());
        gate.remove(&[app_sink]);
        assert!(gate.holds(), "alone again and still behind");
    }

    /// The lock is held from the check to the sleep, so a report made in between is not lost: it waits for the lock and then wakes
    ///   the sleeper.
    #[test]
    fn a_report_cannot_fall_between_the_check_and_the_sleep() {
        let gate = gate();
        let viewer = gate.register(SinkId::new_v4(), false);
        viewer.report(1, true);
        let (locked_tx, locked) = channel();
        let seen = Arc::downgrade(&gate);
        gate.on_sleep(Box::new(move || {
            let gate = seen.upgrade().expect("the waiter holds it");
            let _ = locked_tx.send(gate.state.try_lock().is_err());
            let viewer = viewer.clone();
            std::thread::spawn(move || viewer.report(2, false));
        }));
        pass(&gate)
            .recv_timeout(GUARD)
            .expect("the report between the check and the sleep was lost");
        assert_eq!(
            locked.recv_timeout(GUARD),
            Ok(true),
            "the lock is free between the check and the sleep"
        );
    }

    #[test]
    fn an_older_step_that_arrives_late_is_ignored_either_way() {
        let gate = gate();
        let viewer = gate.register(SinkId::new_v4(), false);
        viewer.report(2, false);
        viewer.report(1, true);
        assert!(!gate.holds(), "a late \"behind\" stuck");
        viewer.report(5, true);
        viewer.report(4, false);
        assert!(gate.holds(), "a late \"free\" let the reader on");
        viewer.report(5, false);
        assert!(gate.holds(), "a step already seen was taken");
    }

    #[test]
    fn removing_the_subscription_that_is_behind_lets_the_waiter_through_and_mutes_its_reporter() {
        let gate = gate();
        let sink = SinkId::new_v4();
        let viewer = gate.register(sink, false);
        viewer.report(1, true);
        let waiter = Waiter::start(&gate);
        waiter.is_held();
        gate.remove(&[sink]);
        waiter.gets_through();
        viewer.report(2, true);
        assert!(!gate.holds(), "a removed subscription still holds the gate");
    }

    /// The same sink subscribed anew is another subscription: what the old one still says does not reach it.
    #[test]
    fn a_subscription_made_while_paused_is_not_touched_by_the_one_before_it() {
        let gate = gate();
        let sink = SinkId::new_v4();
        let old = gate.register(sink, false);
        old.report(1, true);
        let waiter = Waiter::start(&gate);
        waiter.is_held();
        let other = gate.register(SinkId::new_v4(), false);
        waiter.is_held();
        gate.remove(&[sink]);
        waiter.gets_through();
        let new = gate.register(sink, false);
        old.report(9, true);
        assert!(!gate.holds(), "the old reporter spoke for the new one");
        new.report(1, true);
        assert!(gate.holds());
        old.report(10, false);
        assert!(gate.holds(), "the old reporter freed the new one");
        new.report(2, false);
        other.report(1, false);
        assert!(!gate.holds());
    }

    #[test]
    fn a_gate_opened_for_good_lets_the_waiter_through_and_stays_open() {
        let gate = gate();
        let viewer = gate.register(SinkId::new_v4(), false);
        viewer.report(1, true);
        let waiter = Waiter::start(&gate);
        waiter.is_held();
        gate.open_for_good();
        waiter.gets_through();
        viewer.report(2, true);
        gate.register(SinkId::new_v4(), false).report(1, true);
        pass(&gate)
            .recv_timeout(GUARD)
            .expect("the gate closed again");
    }

    #[test]
    fn a_poisoned_gate_still_takes_reports() {
        let gate = gate();
        let viewer = gate.register(SinkId::new_v4(), false);
        viewer.report(1, true);
        let poisoned = gate.clone();
        let _ = std::thread::spawn(move || {
            let _held = poisoned.state.lock().unwrap();
            panic!("test - poison the gate");
        })
        .join();
        assert!(gate.state.is_poisoned(), "premise");
        viewer.report(2, false);
        pass(&gate).recv_timeout(GUARD).expect("still held");
    }
}

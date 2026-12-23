//! The stop signal one runtime-store job shares with whoever may end it (ADR-0469). Work checks it between reads and
//! between archive chunks; a backoff wait wakes on it at once.
// ADR-0469

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync::{lock, wait_timeout};

/// Clones share one signal. Once set it stays set.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<(Mutex<State>, Condvar)>);

#[derive(Debug, Default)]
struct State {
    cancelled: bool,
    /// Threads inside [`Cancel::wait`] — lets a test cancel only once a wait has begun. Test builds only.
    #[cfg(any(test, feature = "test-support"))]
    waiters: usize,
}

impl Cancel {
    pub fn new() -> Cancel {
        Cancel::default()
    }

    /// Sets the signal and wakes every [`Cancel::wait`].
    pub fn cancel(&self) {
        let (state, wake) = &*self.0;
        lock(state).cancelled = true;
        wake.notify_all();
    }

    pub fn is_cancelled(&self) -> bool {
        lock(&self.0 .0).cancelled
    }

    /// Waits until `timeout` passes or the signal is set; true when it was set.
    pub fn wait(&self, timeout: Duration) -> bool {
        let (state, wake) = &*self.0;
        let deadline = Instant::now() + timeout;
        let mut guard = lock(state);
        #[cfg(any(test, feature = "test-support"))]
        {
            guard.waiters += 1;
        }
        while !guard.cancelled {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            guard = wait_timeout(wake, guard, left).0;
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            guard.waiters -= 1;
        }
        guard.cancelled
    }

    /// How many threads are inside [`Cancel::wait`] now.
    #[cfg(any(test, feature = "test-support"))]
    pub fn waiters(&self) -> usize {
        lock(&self.0 .0).waiters
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The waiter's timeout is long and the bound short: without the wake-up it would return only at its timeout. Real time
    //   only as that bound.
    #[test]
    fn cancel_wakes_a_wait_on_another_thread() {
        let cancel = Cancel::new();
        let waiter = {
            let cancel = cancel.clone();
            std::thread::spawn(move || {
                let started = Instant::now();
                (cancel.wait(Duration::from_secs(60)), started.elapsed())
            })
        };
        assert!(
            engram_dashboard_base::testing::wait_until(Duration::from_secs(30), || cancel
                .waiters()
                == 1),
            "the wait began"
        );
        cancel.cancel();
        let (cancelled, took) = waiter.join().expect("waiter thread");
        assert!(cancelled);
        assert!(
            took < Duration::from_secs(30),
            "woken, not timed out: {took:?}"
        );
        assert_eq!(cancel.waiters(), 0);
    }

    #[test]
    fn a_wait_after_cancel_returns_at_once_and_an_unset_wait_times_out() {
        let unset = Cancel::new();
        assert!(!unset.wait(Duration::from_millis(1)));
        assert!(!unset.is_cancelled());
        let set = Cancel::new();
        set.cancel();
        assert!(set.wait(Duration::from_secs(3600)));
    }
}

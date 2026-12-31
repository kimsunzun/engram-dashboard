//! The size notice (ADR-0555): after a terminal's size changed, the agent list and the list of the plain terminals go out again to the phone
//!   connections, because a phone draws a terminal at the size its list gives. The PC app is not sent them: it sets the size itself.
//!
//! Gathered: the first change arms one send, [`GATHER`] later; changes until then ride in it. The lists are read when they are sent, so the last
//!   size is always in them.
//!
//! ★Lists reach a phone in the order they were built★: building them and queueing them is one turn, the first lists of a phone included
//!   ([`PhoneSizeNotice::greet`]) — else a list with an old size could arrive after the one that announced the new size, and stay. (Of the
//!   terminal list a phone keeps the newest by its revision, because changes of it are sent from elsewhere too.)
//!
//! Locks: the turn, then the leaf mutex over the state. The turn is held while the lists are built (it waits for the profile lock), so
//!   ★[`PhoneSizeNotice::size_changed`] does not take it★: it runs in the PC app's resize.
// ADR-0555

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use engram_dashboard_base::sync::lock;
use engram_dashboard_transport::Clock;

use crate::conn_port::{ConnId, Frame, FrameSink};
use crate::phone::admission::{Admission, Mark};

/// Dragging a window edge sends many sizes a second. Unverified value: too short shows as many full replays on the phone, too long as a
///   terminal that follows late.
pub(crate) const GATHER: Duration = Duration::from_millis(250);

/// The lists that carry sizes, one encoded frame each; one that could not be encoded is left out (logged there).
type ListFrames = Box<dyn Fn() -> Vec<String> + Send + Sync>;

pub struct PhoneSizeNotice {
    clock: Arc<dyn Clock>,
    lists: ListFrames,
    turn: Mutex<()>,
    state: Mutex<State>,
}

#[derive(Clone)]
struct Phone {
    frames: Arc<dyn FrameSink>,
    mark: Mark,
}

impl Phone {
    /// The mark is read here, after the lists were built: that can take a while, and a phone that was cut meanwhile gets nothing further. A cut from here
    ///   on is the frame outlet's to see (the frame port's rule).
    // ADR-0552
    fn send(&self, lists: Vec<String>) {
        if self.mark.get().is_some() {
            return;
        }
        for list in lists {
            // A saturated queue closes that connection (the frame port's rule); it gets the lists again when it reconnects.
            if self.frames.try_send(Frame::Text(list)).is_err() {
                tracing::debug!(
                    "a list was not queued — that phone's connection is saturated or closing"
                );
                return;
            }
        }
    }
}

#[derive(Default)]
struct State {
    phones: HashMap<ConnId, Phone>,
    /// A send is due — further changes ride in it.
    armed: bool,
}

impl PhoneSizeNotice {
    pub(crate) fn new(clock: Arc<dyn Clock>, lists: ListFrames) -> Arc<Self> {
        Arc::new(Self {
            clock,
            lists,
            turn: Mutex::default(),
            state: Mutex::default(),
        })
    }

    /// A phone connection is up: sends its first lists, and the size changes from here on.
    pub(crate) fn greet(&self, conn: ConnId, frames: Arc<dyn FrameSink>, admission: &Admission) {
        let phone = Phone {
            frames,
            mark: admission.mark_only(),
        };
        let _turn = lock(&self.turn);
        // Before the lists are built: a size that changes in between is then either in them or announced after them.
        lock(&self.state).phones.insert(conn, phone.clone());
        phone.send((self.lists)());
    }

    /// The connection ended. Any connection may be named. A notice that is being sent may hold the frame outlet a moment longer, for one
    ///   `try_send` that is refused.
    pub(crate) fn detach(&self, conn: ConnId) {
        let released = lock(&self.state).phones.remove(&conn);
        drop(released);
    }

    /// A terminal's size changed. Call it inside the tokio runtime when a phone may be attached; it does not block.
    pub(crate) fn size_changed(self: &Arc<Self>) {
        {
            let mut state = lock(&self.state);
            if state.phones.is_empty() || state.armed {
                return;
            }
            state.armed = true;
        }
        let due = self.clock.sleep(GATHER);
        let this = Arc::clone(self);
        tokio::spawn(async move {
            due.await;
            this.send();
        });
    }

    fn send(&self) {
        let _turn = lock(&self.turn);
        {
            let mut state = lock(&self.state);
            // Before the lists are read: a change after this arms the next send, which waits for this turn.
            state.armed = false;
            if state.phones.is_empty() {
                return;
            }
        }
        let lists = (self.lists)();
        let phones: Vec<Phone> = lock(&self.state).phones.values().cloned().collect();
        for phone in phones {
            phone.send(lists.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::OnceLock;

    use engram_dashboard_transport::testing::{settle, settle_until, ManualClock};

    use crate::link::peer::id::PeerId;
    use crate::phone::admission::{AdmissionBook, PhoneCut};
    use crate::test_doubles::{frame_channel, FakeFrameSink, FrameRx};

    struct Rig {
        clock: ManualClock,
        notice: Arc<PhoneSizeNotice>,
        /// How often the list was built — each build answers its own number.
        built: Arc<AtomicUsize>,
    }

    fn rig() -> Rig {
        let clock = ManualClock::new();
        let built = Arc::new(AtomicUsize::new(0));
        let count = built.clone();
        let notice = PhoneSizeNotice::new(
            clock.handle(),
            Box::new(move || vec![format!("list-{}", count.fetch_add(1, Ordering::SeqCst) + 1)]),
        );
        Rig {
            clock,
            notice,
            built,
        }
    }

    fn admission() -> (AdmissionBook, Admission) {
        let book = AdmissionBook::new();
        let admission = book.admit(PeerId::from_bytes([7; 32]));
        (book, admission)
    }

    /// A phone connection, its first list read.
    fn phone(rig: &Rig, conn: ConnId) -> FrameRx {
        let (tx, mut rx) = frame_channel(8);
        rig.notice
            .greet(conn, Arc::new(FakeFrameSink::new(tx)), &admission().1);
        assert!(next(&mut rx).is_some(), "the first list");
        rig.built.store(0, Ordering::SeqCst);
        rx
    }

    fn next(inbox: &mut FrameRx) -> Option<String> {
        match inbox.try_recv() {
            Ok(Frame::Text(text)) => Some(text),
            Ok(other) => panic!("expected text: {other:?}"),
            Err(_) => None,
        }
    }

    #[tokio::test]
    async fn many_changes_in_the_window_go_out_as_one_list_and_a_later_one_as_another() {
        let rig = rig();
        let mut one = phone(&rig, 1);
        let mut two = phone(&rig, 2);

        for _ in 0..20 {
            rig.notice.size_changed();
        }
        assert!(rig.clock.sleeper_due_in(GATHER), "one send is armed");
        rig.clock.advance(GATHER - Duration::from_millis(1));
        settle().await;
        assert_eq!(rig.built.load(Ordering::SeqCst), 0, "not before the window");

        rig.clock.advance(Duration::from_millis(1));
        settle_until("the first list is sent", || {
            rig.built.load(Ordering::SeqCst) == 1
        })
        .await;
        assert_eq!(next(&mut one).as_deref(), Some("list-1"));
        assert_eq!(next(&mut two).as_deref(), Some("list-1"));
        assert_eq!(next(&mut one), None, "twenty changes, one list");

        rig.notice.size_changed();
        assert!(rig.clock.sleeper_due_in(GATHER));
        rig.clock.advance(GATHER);
        settle_until("the second list is sent", || {
            rig.built.load(Ordering::SeqCst) == 2
        })
        .await;
        assert_eq!(next(&mut one).as_deref(), Some("list-2"));
    }

    #[tokio::test]
    async fn without_a_phone_nothing_is_armed_and_a_phone_that_left_gets_nothing() {
        let rig = rig();
        rig.notice.size_changed();
        assert_eq!(rig.clock.sleepers(), 0, "no phone, no timer");

        let mut gone = phone(&rig, 1);
        rig.notice.size_changed();
        assert!(rig.clock.sleeper_due_in(GATHER));
        rig.notice.detach(1);
        rig.clock.advance(GATHER);
        settle().await;
        assert_eq!(rig.built.load(Ordering::SeqCst), 0);
        assert_eq!(next(&mut gone), None);
        assert!(gone.is_closed(), "the outlet was released at the detach");
    }

    /// Held at the moment a list is built and at the moment it is queued = no other list can be built or queued in between.
    #[tokio::test]
    async fn every_list_is_built_and_queued_in_one_turn() {
        type Notice = Arc<OnceLock<Arc<PhoneSizeNotice>>>;
        fn in_turn(notice: &Notice) -> bool {
            notice
                .get()
                .is_some_and(|notice| notice.turn.try_lock().is_err())
        }
        struct TurnSink(Notice, Arc<Mutex<Vec<bool>>>);
        impl FrameSink for TurnSink {
            fn try_send(&self, _: Frame) -> Result<(), crate::conn_port::FrameError> {
                self.1.lock().unwrap().push(in_turn(&self.0));
                Ok(())
            }
            fn try_send_counted(
                &self,
                _: Vec<u8>,
                _: Box<dyn Send>,
            ) -> Result<(), crate::conn_port::FrameError> {
                unreachable!("a list is text")
            }
            fn send(
                &self,
                frame: Frame,
            ) -> futures_util::future::BoxFuture<'_, Result<(), crate::conn_port::FrameError>>
            {
                Box::pin(async move { self.try_send(frame) })
            }
        }

        let (cell, seen) = (Notice::default(), Arc::new(Mutex::new(Vec::new())));
        let clock = ManualClock::new();
        let notice = PhoneSizeNotice::new(clock.handle(), {
            let (cell, seen) = (cell.clone(), seen.clone());
            Box::new(move || {
                seen.lock().unwrap().push(in_turn(&cell));
                vec!["list".to_string()]
            })
        });
        let _ = cell.set(notice.clone());

        notice.greet(
            1,
            Arc::new(TurnSink(cell.clone(), seen.clone())),
            &admission().1,
        );
        assert_eq!(*seen.lock().unwrap(), [true, true], "the first list");
        notice.send();
        assert_eq!(*seen.lock().unwrap(), [true; 4], "a notice");
    }

    /// A size that changes while a phone's first list is built is announced after that list.
    #[tokio::test]
    async fn a_change_during_the_first_list_is_announced_after_it() {
        let clock = ManualClock::new();
        let cell: Arc<OnceLock<Arc<PhoneSizeNotice>>> = Arc::default();
        let notice = PhoneSizeNotice::new(clock.handle(), {
            let cell = cell.clone();
            let built = AtomicUsize::new(0);
            Box::new(move || {
                let number = built.fetch_add(1, Ordering::SeqCst) + 1;
                if number == 1 {
                    cell.get().expect("set").size_changed();
                }
                vec![format!("list-{number}")]
            })
        });
        let _ = cell.set(notice.clone());
        let (tx, mut inbox) = frame_channel(8);

        notice.greet(1, Arc::new(FakeFrameSink::new(tx)), &admission().1);

        assert_eq!(next(&mut inbox).as_deref(), Some("list-1"));
        assert!(clock.sleeper_due_in(GATHER), "the change armed a notice");
        clock.advance(GATHER);
        settle_until("the notice is sent", || {
            next(&mut inbox).as_deref() == Some("list-2")
        })
        .await;
    }

    /// The phone is cut while its list is built: neither the first list nor a notice goes out any more.
    #[tokio::test]
    async fn a_phone_cut_while_a_list_is_built_does_not_get_it() {
        for cut_at in [1, 2] {
            let (book, admission) = admission();
            let notice = PhoneSizeNotice::new(ManualClock::new().handle(), {
                let built = AtomicUsize::new(0);
                Box::new(move || {
                    if built.fetch_add(1, Ordering::SeqCst) + 1 == cut_at {
                        book.cut_all(PhoneCut::NotAdded);
                    }
                    vec!["list".to_string()]
                })
            });
            let (tx, mut inbox) = frame_channel(8);
            notice.greet(1, Arc::new(FakeFrameSink::new(tx)), &admission);
            notice.send();
            let mut lists = 0;
            while next(&mut inbox).is_some() {
                lists += 1;
            }
            assert_eq!(lists, cut_at - 1);
        }
    }
}

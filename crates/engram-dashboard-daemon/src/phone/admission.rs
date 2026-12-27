//! The admission of one accepted phone link: the phone's ID, a number that is never used twice, and the mark that takes the link's rights
//!   away. It goes with the connection's origin ([`crate::conn_port::ConnOrigin`]) into the frame handler and the command runner
//!   ([`crate::command_delivery::Caller::Phone`]), so no entrance takes a phone for the person at the PC.
//!
//! ★No body starts after the mark; one that has started finishes★. The mark is read before each queued frame (`link::server`), at the
//!   top of the frame handler (`ConnectionCore::dispatch`, which the lane, the bypass lane and the detached tasks all pass), in every
//!   body that waited for a blocking-pool thread, and in the command runner right before the body
//!   (`control::commands::call_daemon_command`). A new place that starts work for a connection reads it too.
//!
//! What was handed on by a body that ran is not taken back: an agent the phone started goes on running, and so does ★a launch that still
//!   prepares★ (its chat adapter is not installed yet — the agent crate's `manager/preparing.rs`), whose process starts later although the
//!   phone is gone. Both are in the agent list and can be stopped there.
//!
//! ★An admission stays in the book until its last queued, detached or waiting body has ended, also when the link is long gone★ — a phone
//!   that sends a full queue and hangs up is still stopped. That is by ownership: whatever may still start work holds an [`Admission`], and
//!   the book keeps weak references only. So work started for a phone must carry the admission (or the session that holds it), never the
//!   phone's ID alone.
//!
//! Marking comes first: [`AdmissionBook::cut`] returns with the mark set, so its caller marks before it writes a file. The link closes on
//!   the mark by itself (`link::server`).
//!
//! Lock: one leaf mutex over the entries; marks are set and references released outside it.
// ADR-0552

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, Weak};

use engram_dashboard_base::sync::lock;
use tokio::sync::watch;

use crate::link::peer::id::PeerId;

/// Why a phone's link is refused or cut.
// The first two are given by the phone list and its switch (S75 L3).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhoneCut {
    /// Not on the list of phones, or removed from it.
    NotAdded,
    /// Phone access is switched off.
    AccessOff,
    /// The endpoint goes down or restarts, or the daemon stops: the phone may dial again.
    GoingAway,
}

/// One accepted phone link's admission. A clone is the same admission; two are equal only when they are the same one.
#[derive(Clone)]
pub struct Admission(Arc<Entry>);

struct Entry {
    phone: PeerId,
    number: u64,
    /// `Some` = the mark, with the first reason given.
    mark: watch::Sender<Option<PhoneCut>>,
    book: Weak<Mutex<Entries>>,
}

impl Admission {
    pub(crate) fn phone(&self) -> &PeerId {
        &self.0.phone
    }

    /// The mark. `None` = the phone may start work.
    pub(crate) fn mark(&self) -> Option<PhoneCut> {
        *self.0.mark.borrow()
    }

    /// The mark for one that starts no work and so must not keep the admission in the book.
    pub(crate) fn mark_only(&self) -> watch::Receiver<Option<PhoneCut>> {
        self.0.mark.subscribe()
    }

    /// Resolves once the mark is set — at once when it already is.
    pub(crate) async fn until_cut(&self) -> PhoneCut {
        let mut mark = self.0.mark.subscribe();
        let seen = mark.wait_for(Option::is_some).await;
        // The sender is this admission's, so it outlives the wait.
        seen.ok()
            .and_then(|why| *why)
            .unwrap_or(PhoneCut::GoingAway)
    }

    fn cut(&self, why: PhoneCut) -> bool {
        self.0.mark.send_if_modified(|mark| {
            let first = mark.is_none();
            if first {
                *mark = Some(why);
            }
            first
        })
    }
}

impl PartialEq for Admission {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Admission {}

impl fmt::Debug for Admission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Admission")
            .field("phone", &self.0.phone)
            .field("number", &self.0.number)
            .field("mark", &self.mark())
            .finish()
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        if let Some(book) = self.book.upgrade() {
            lock(&book).open.remove(&self.number);
        }
    }
}

#[derive(Default)]
struct Entries {
    /// By number. Weak: an entry lives exactly as long as something that may still start work (module head).
    open: BTreeMap<u64, Weak<Entry>>,
    last_number: u64,
    /// The daemon is stopping — an admission made from now on is born marked.
    closed: bool,
}

/// Every admission that may still start work. One per daemon; a clone is the same book.
#[derive(Clone, Default)]
pub struct AdmissionBook(Arc<Mutex<Entries>>);

// The makers of admissions and the cuts of one phone come with the phone list (S75 L3).
#[allow(dead_code)]
impl AdmissionBook {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Admits one link of `phone` — after the list said yes. Adding the same phone again gives a new number: a link admitted before a cut
    ///   stays cut.
    pub(crate) fn admit(&self, phone: PeerId) -> Admission {
        let mut entries = lock(&self.0);
        entries.last_number += 1;
        let number = entries.last_number;
        let entry = Arc::new(Entry {
            phone,
            number,
            mark: watch::Sender::new(entries.closed.then_some(PhoneCut::GoingAway)),
            book: Arc::downgrade(&self.0),
        });
        entries.open.insert(number, Arc::downgrade(&entry));
        Admission(entry)
    }

    /// Marks every admission of `phone`, those whose link is gone included. Returns how many were not marked before.
    pub(crate) fn cut(&self, phone: &PeerId, why: PhoneCut) -> usize {
        self.mark(why, |entry| entry.phone == *phone)
    }

    /// Marks every admission.
    pub(crate) fn cut_all(&self, why: PhoneCut) -> usize {
        self.mark(why, |_| true)
    }

    /// The daemon stops: every admission is marked, and one made later is born marked.
    pub(crate) fn close(&self) -> usize {
        lock(&self.0).closed = true;
        self.cut_all(PhoneCut::GoingAway)
    }

    fn mark(&self, why: PhoneCut, which: impl Fn(&Entry) -> bool) -> usize {
        // Collected first: releasing the last reference to an entry takes this lock again (`Entry::drop`).
        let held: Vec<Admission> = lock(&self.0)
            .open
            .values()
            .filter_map(Weak::upgrade)
            .map(Admission)
            .collect();
        let marked = held
            .iter()
            .filter(|admission| which(&admission.0) && admission.cut(why))
            .count();
        if marked > 0 {
            tracing::info!(?why, admissions = marked, "phone admissions cut");
        }
        marked
    }

    /// How many admissions of `phone` may still start work.
    #[cfg(test)]
    pub(crate) fn open_of(&self, phone: &PeerId) -> usize {
        let held: Vec<Arc<Entry>> = lock(&self.0)
            .open
            .values()
            .filter_map(Weak::upgrade)
            .collect();
        held.iter().filter(|entry| entry.phone == *phone).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phone(byte: u8) -> PeerId {
        PeerId::from_bytes([byte; 32])
    }

    #[test]
    fn a_cut_marks_every_admission_of_that_phone_and_no_other() {
        let book = AdmissionBook::new();
        let (first, second, other) = (
            book.admit(phone(1)),
            book.admit(phone(1)),
            book.admit(phone(2)),
        );
        assert_eq!(first.mark(), None);

        assert_eq!(book.cut(&phone(1), PhoneCut::NotAdded), 2);

        assert_eq!(first.mark(), Some(PhoneCut::NotAdded));
        assert_eq!(second.mark(), Some(PhoneCut::NotAdded));
        assert_eq!(other.mark(), None, "another phone keeps its rights");
        assert_eq!(book.cut_all(PhoneCut::AccessOff), 1);
        assert_eq!(other.mark(), Some(PhoneCut::AccessOff));
        assert_eq!(
            first.mark(),
            Some(PhoneCut::NotAdded),
            "the first reason stays"
        );
    }

    /// The link is gone, a body still waits: the phone can still be stopped. Once nothing can start work any more the entry goes.
    #[test]
    fn an_admission_stays_in_the_book_as_long_as_anything_holds_it() {
        let book = AdmissionBook::new();
        let link = book.admit(phone(1));
        let waiting_body = link.clone();
        drop(link);
        assert_eq!(book.open_of(&phone(1)), 1);

        assert_eq!(book.cut(&phone(1), PhoneCut::NotAdded), 1);
        assert_eq!(waiting_body.mark(), Some(PhoneCut::NotAdded));

        drop(waiting_body);
        assert_eq!(book.open_of(&phone(1)), 0);
        assert!(lock(&book.0).open.is_empty(), "no entry is left behind");
    }

    #[test]
    fn adding_the_phone_again_gives_a_new_admission_and_leaves_the_old_one_cut() {
        let book = AdmissionBook::new();
        let old = book.admit(phone(1));
        book.cut(&phone(1), PhoneCut::NotAdded);

        let new = book.admit(phone(1));

        assert_ne!(old, new);
        assert_ne!(old.0.number, new.0.number);
        assert_eq!(new.mark(), None);
        assert_eq!(old.mark(), Some(PhoneCut::NotAdded));
    }

    #[test]
    fn an_admission_made_after_the_book_closed_is_born_cut() {
        let book = AdmissionBook::new();
        let before = book.admit(phone(1));
        assert_eq!(book.close(), 1);
        assert_eq!(before.mark(), Some(PhoneCut::GoingAway));
        assert_eq!(book.admit(phone(1)).mark(), Some(PhoneCut::GoingAway));
    }

    #[tokio::test]
    async fn a_waiter_wakes_on_the_mark_and_a_late_one_at_once() {
        let book = AdmissionBook::new();
        let admission = book.admit(phone(1));
        let waiting = {
            let admission = admission.clone();
            tokio::spawn(async move { admission.until_cut().await })
        };
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());

        book.cut(&phone(1), PhoneCut::AccessOff);

        assert_eq!(waiting.await.unwrap(), PhoneCut::AccessOff);
        assert_eq!(admission.until_cut().await, PhoneCut::AccessOff);
    }
}

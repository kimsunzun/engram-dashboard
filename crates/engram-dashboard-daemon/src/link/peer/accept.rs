//! The accept-new window — "Allow new PCs": for [`ACCEPT_WINDOW`] after a human opens it, PCs not on the trusted list that try to
//!   connect become incoming cards a human can add (`approvals` derives them from the knocks and this window); outside it they are only
//!   refused and recorded as knocks ([`super::gate`]). Memory only.
//!
//! What is held ([`AcceptWindow`], pure — time comes in as an argument): whether the endpoint is up (an opening needs it), the open
//!   window — a generation per opening, opened-at, closes-at, and the PCs listed when it opened. ★It closes★ at its deadline (the
//!   runtime's actor timer), on "Stop allowing" (`peer.acceptNew --open false`), at the first link-up with a PC that was not listed when it
//!   opened (the first pairing), and when the endpoint goes down (the switch off, every method off, a restart, shutdown — the actor's
//!   teardown). Opening while it is open changes nothing.
//!
//! ★Who takes what★ ([`Accept`]): the window's lock is taken alone and briefly — no other lock is held while it is taken and none is
//!   taken under it but the clock's read (an approved card goes `Approvals` (released after the consume) → window (released before the add) → store →
//!   knocks; `PeerLink::accept_new` reads the listed PCs before it takes the window). The accept gate never takes it: it reads
//!   [`Accept::open_generation`], an atomic the window publishes under its lock.
//!
//! ★An approved card is checked here, then added outside★ ([`Accept::admit`]): the window must still be open with the card's generation
//!   and the deadline itself not passed at the time read under the lock (the actor may handle the deadline late). That check under the lock is the order point: a close
//!   that took the lock first refuses the answer (nothing added); a close after it lets that one add finish.

// ADR-0466

use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use engram_dashboard_base::sync::lock;

use super::id::PeerId;
use super::store::PeerError;
use super::trusted::check_name;

/// How long an opened window stays open.
pub(crate) const ACCEPT_WINDOW: Duration = Duration::from_secs(5 * 60);

/// The refusal of an approved card whose window closed (or changed) before the answer was applied — nothing was added.
pub(crate) const WINDOW_CLOSED: &str = "the window for new PCs that this request belongs to has closed — nothing was added; open it again (\"Allow new PCs\", peer.acceptNew --open true) and wait for that PC to try again, or add it by its ID (peer.add)";

/// The open window as the peer state shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AcceptOpen {
    /// Drawn per opening, from 1 — a card belongs to one opening.
    pub(crate) generation: u64,
    pub(crate) opened_at: Instant,
    pub(crate) closes_at: Instant,
    /// Left until `closes_at` when this view was read (zero once it passed — the actor closes it).
    pub(crate) closes_in: Duration,
}

#[derive(Debug)]
struct Opening {
    generation: u64,
    opened_at: Instant,
    closes_at: Instant,
    /// The PCs listed when it opened — a link-up with any other PC is a pairing made while it was open.
    listed: HashSet<PeerId>,
}

/// Why an opening was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NotUp;

/// The window's state (module head). Pure.
#[derive(Debug, Default)]
pub(crate) struct AcceptWindow {
    generations: u64,
    endpoint_up: bool,
    open: Option<Opening>,
}

impl AcceptWindow {
    /// Opens the window for [`ACCEPT_WINDOW`] from `now` — refused while the endpoint is not up (no countdown on a link nobody can
    ///   reach); an open window stays as it is. `listed` = the PCs on the trusted list now.
    pub(crate) fn open(
        &mut self,
        now: Instant,
        listed: impl FnOnce() -> HashSet<PeerId>,
    ) -> Result<AcceptOpen, NotUp> {
        if !self.endpoint_up {
            return Err(NotUp);
        }
        if self.open.is_none() {
            self.generations += 1;
            self.open = Some(Opening {
                generation: self.generations,
                opened_at: now,
                closes_at: now + ACCEPT_WINDOW,
                listed: listed(),
            });
        }
        Ok(self.view(now).expect("opened above"))
    }

    /// Closes it ("Stop allowing"). Returns whether it was open.
    pub(crate) fn close(&mut self) -> bool {
        self.open.take().is_some()
    }

    /// The endpoint came up or went down; going down closes the window. Returns whether it closed.
    pub(crate) fn set_endpoint_up(&mut self, up: bool) -> bool {
        self.endpoint_up = up;
        !up && self.close()
    }

    /// When the open window's deadline is due.
    pub(crate) fn due(&self) -> Option<Instant> {
        self.open.as_ref().map(|open| open.closes_at)
    }

    /// Closes it if its deadline passed at `now`. Returns whether it closed.
    pub(crate) fn close_if_due(&mut self, now: Instant) -> bool {
        if self.due().is_some_and(|at| at <= now) {
            return self.close();
        }
        false
    }

    /// A link with `node` came up: the first one with a PC not listed when the window opened closes it. Returns whether it closed.
    pub(crate) fn linked(&mut self, node: &PeerId) -> bool {
        if self
            .open
            .as_ref()
            .is_some_and(|open| !open.listed.contains(node))
        {
            return self.close();
        }
        false
    }

    /// Whether a card of `generation` may still be added at `now` — that opening is still open and its deadline has not passed.
    pub(crate) fn admits(&self, generation: u64, now: Instant) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.generation == generation && now < open.closes_at)
    }

    pub(crate) fn view(&self, now: Instant) -> Option<AcceptOpen> {
        self.open.as_ref().map(|open| AcceptOpen {
            generation: open.generation,
            opened_at: open.opened_at,
            closes_at: open.closes_at,
            closes_in: open.closes_at.saturating_duration_since(now),
        })
    }

    /// The open generation, 0 = closed — what [`Accept`] publishes for the gate.
    fn published(&self) -> u64 {
        self.open.as_ref().map_or(0, |open| open.generation)
    }
}

/// The window shared by the runtime, the trust operations and the gate (module head).
#[derive(Debug, Default)]
pub(crate) struct Accept {
    window: Mutex<AcceptWindow>,
    /// The open generation, 0 = closed — written under the window's lock, read by the gate without it.
    open: AtomicU64,
}

impl Accept {
    /// Runs `step` under the window's lock and publishes the result for the gate.
    pub(crate) fn with<T>(&self, step: impl FnOnce(&mut AcceptWindow) -> T) -> T {
        let mut window = lock(&self.window);
        let out = step(&mut window);
        self.open.store(window.published(), Ordering::Release);
        out
    }

    /// The open window's generation, `None` while closed — no lock (the accept gate's read).
    pub(crate) fn open_generation(&self) -> Option<u64> {
        Some(self.open.load(Ordering::Acquire)).filter(|generation| *generation != 0)
    }

    /// Adds an approved card's PC with `add` — only while the window of `generation` admits it at the time `now` reads
    ///   ([`AcceptWindow::admits`]); `add` runs after the lock is released (it saves the list). `Conflict` ([`WINDOW_CLOSED`])
    ///   otherwise, nothing added.
    // ADR-0466 decision 6: `now` is read under the lock — a time read before it could predate a deadline passed while it waited.
    pub(crate) fn admit<T>(
        &self,
        generation: u64,
        now: impl FnOnce() -> Instant,
        add: impl FnOnce() -> Result<T, PeerError>,
    ) -> Result<T, PeerError> {
        let admitted = {
            let window = lock(&self.window);
            window.admits(generation, now())
        };
        if !admitted {
            return Err(PeerError::Conflict(WINDOW_CLOSED.to_string()));
        }
        add()
    }
}

/// The name an approved card's PC is added under: `shown` if it is a valid PC name not in `taken` (any case), else the ID end, else the ID
///   end with `-2`, `-3`… — never a refusal for a name. A card shows the result for the names taken when it is admitted (approvals);
///   ★the add chooses again under the store lock in the same step as the insertion★ (`taken` = the list the insertion goes into), so a
///   concurrent add cannot take the chosen name in between.
pub(crate) fn incoming_name<S: AsRef<str>>(taken: &[S], shown: &str, id: &PeerId) -> String {
    let taken = |name: &str| {
        taken
            .iter()
            .any(|other| other.as_ref().to_lowercase() == name.to_lowercase())
    };
    if check_name(shown).is_ok() && !taken(shown) {
        return shown.to_string();
    }
    let end = id.end();
    let mut name = end.clone();
    let mut n = 1u32;
    while taken(&name) {
        n += 1;
        name = format!("{end}-{n}");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::peer::testing::pc;

    fn listed(ids: &[u8]) -> impl FnOnce() -> HashSet<PeerId> + '_ {
        move || ids.iter().map(|b| pc(*b)).collect()
    }

    fn up() -> AcceptWindow {
        let mut window = AcceptWindow::default();
        window.set_endpoint_up(true);
        window
    }

    #[test]
    fn it_opens_only_while_the_endpoint_is_up() {
        let t = Instant::now();
        let mut window = AcceptWindow::default();
        assert_eq!(window.open(t, listed(&[])), Err(NotUp));
        assert_eq!(window.view(t), None);
        window.set_endpoint_up(true);
        let open = window.open(t, listed(&[])).unwrap();
        assert_eq!(open.generation, 1);
        assert_eq!(open.closes_at, t + ACCEPT_WINDOW);
        assert_eq!(open.closes_in, ACCEPT_WINDOW);
    }

    #[test]
    fn opening_an_open_window_keeps_its_generation_and_deadline() {
        let t = Instant::now();
        let mut window = up();
        let first = window.open(t, listed(&[])).unwrap();
        let again = window
            .open(t + Duration::from_secs(60), listed(&[]))
            .unwrap();
        assert_eq!(again.generation, first.generation);
        assert_eq!(again.closes_at, first.closes_at);
        assert_eq!(again.closes_in, ACCEPT_WINDOW - Duration::from_secs(60));
    }

    #[test]
    fn it_closes_at_its_deadline_and_not_before() {
        let t = Instant::now();
        let mut window = up();
        window.open(t, listed(&[])).unwrap();
        assert_eq!(window.due(), Some(t + ACCEPT_WINDOW));
        assert!(!window.close_if_due(t + ACCEPT_WINDOW - Duration::from_millis(1)));
        assert!(window.view(t).is_some());
        assert!(window.close_if_due(t + ACCEPT_WINDOW));
        assert_eq!(window.view(t + ACCEPT_WINDOW), None);
        assert_eq!(window.due(), None, "no timer once closed");
    }

    #[test]
    fn it_closes_early_on_stop() {
        let t = Instant::now();
        let mut window = up();
        window.open(t, listed(&[])).unwrap();
        assert!(window.close());
        assert!(!window.close(), "already closed");
        assert_eq!(window.view(t), None);
    }

    #[test]
    fn it_closes_when_the_endpoint_goes_down_and_cannot_open_again_until_it_is_up() {
        let t = Instant::now();
        let mut window = up();
        window.open(t, listed(&[])).unwrap();
        assert!(window.set_endpoint_up(false));
        assert_eq!(window.view(t), None);
        assert_eq!(window.open(t, listed(&[])), Err(NotUp));
        window.set_endpoint_up(true);
        assert_eq!(
            window.open(t, listed(&[])).unwrap().generation,
            2,
            "a new opening, a new generation"
        );
    }

    #[test]
    fn it_closes_at_the_first_link_up_with_a_pc_not_listed_when_it_opened() {
        let t = Instant::now();
        let mut window = up();
        window.open(t, listed(&[1])).unwrap();
        assert!(!window.linked(&pc(1)), "a PC listed before it opened");
        assert!(window.view(t).is_some());
        assert!(window.linked(&pc(2)), "a PC paired while it was open");
        assert_eq!(window.view(t), None);
    }

    #[test]
    fn a_card_is_admitted_only_in_its_own_opening_before_the_deadline() {
        let t = Instant::now();
        let mut window = up();
        let first = window.open(t, listed(&[])).unwrap().generation;
        assert!(window.admits(first, t));
        assert!(window.admits(first, t + ACCEPT_WINDOW - Duration::from_millis(1)));
        assert!(
            !window.admits(first, t + ACCEPT_WINDOW),
            "the deadline itself counts, though the actor has not closed it yet"
        );
        assert!(window.view(t + ACCEPT_WINDOW).is_some(), "still open");
        window.close();
        assert!(!window.admits(first, t));
        let second = window.open(t, listed(&[])).unwrap().generation;
        assert!(!window.admits(first, t), "a card of an earlier opening");
        assert!(window.admits(second, t));
    }

    /// A lock regression would hang, not fail — each such step runs on its own thread and is waited for this long at most.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// Runs `step` on its own thread; `None` if it did not finish within [`PATIENCE`] (the thread is then left behind).
    fn bounded<T: Send + 'static>(step: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(step());
        });
        rx.recv_timeout(PATIENCE).ok()
    }

    #[test]
    fn the_gate_reads_the_open_generation_without_the_lock() {
        let accept = std::sync::Arc::new(Accept::default());
        let t = Instant::now();
        assert_eq!(accept.open_generation(), None);
        accept.with(|w| w.set_endpoint_up(true));
        let generation = accept.with(|w| w.open(t, HashSet::new)).unwrap().generation;
        // The read completes while a writer holds the window's lock.
        let held = lock(&accept.window);
        let reader = accept.clone();
        assert_eq!(
            bounded(move || reader.open_generation()),
            Some(Some(generation)),
            "the read did not wait for the lock"
        );
        drop(held);
        accept.with(AcceptWindow::close);
        assert_eq!(accept.open_generation(), None);
    }

    #[test]
    fn admit_adds_only_while_the_window_admits_and_runs_the_add_outside_the_lock() {
        let accept = std::sync::Arc::new(Accept::default());
        let t = Instant::now();
        accept.with(|w| w.set_endpoint_up(true));
        let generation = accept.with(|w| w.open(t, HashSet::new)).unwrap().generation;
        // The add takes the window's lock itself — it would deadlock if `admit` still held it.
        let adder = accept.clone();
        let added = bounded(move || {
            adder.admit(generation, || t, || Ok(adder.with(|w| w.view(t)).is_some()))
        });
        assert_eq!(added, Some(Ok(true)), "the add ran outside the lock");
        let late = accept.admit(generation, || t + ACCEPT_WINDOW, || Ok(()));
        assert_eq!(late, Err(PeerError::Conflict(WINDOW_CLOSED.to_string())));
        accept.with(AcceptWindow::close);
        let mut ran = false;
        let closed = accept.admit(
            generation,
            || t,
            || {
                ran = true;
                Ok(())
            },
        );
        assert!(closed.is_err());
        assert!(!ran, "nothing added once it closed");
    }

    /// The time an approved card is judged by is read under the window's lock — so a deadline that passed while the answer waited for
    ///   the lock counts, though the actor has not closed the window yet.
    #[test]
    fn admit_reads_the_time_under_the_window_lock_and_refuses_past_the_deadline() {
        let accept = Accept::default();
        let t = Instant::now();
        accept.with(|w| w.set_endpoint_up(true));
        let generation = accept.with(|w| w.open(t, HashSet::new)).unwrap().generation;
        let mut ran = false;
        let late = accept.admit(
            generation,
            || {
                assert!(
                    accept.window.try_lock().is_err(),
                    "the time is read while the window's lock is held"
                );
                t + ACCEPT_WINDOW
            },
            || {
                ran = true;
                Ok(())
            },
        );
        assert_eq!(late, Err(PeerError::Conflict(WINDOW_CLOSED.to_string())));
        assert!(!ran, "nothing added");
        assert!(
            accept.with(|w| w.view(t)).is_some(),
            "the window is still open"
        );
    }

    #[test]
    fn the_shown_name_is_used_unless_invalid_or_taken_then_the_id_end_then_numbered() {
        let id = pc(0x3C);
        let end = id.end();
        let none: [&str; 0] = [];
        assert_eq!(incoming_name(&none, "laptop", &id), "laptop");
        assert_eq!(
            incoming_name(&none, "my laptop", &id),
            end,
            "a space breaks the name rule"
        );
        assert_eq!(incoming_name(&none, "", &id), end);
        assert_eq!(
            incoming_name(&["LAPTOP"], "laptop", &id),
            end,
            "a clash in any case"
        );
        assert_eq!(
            incoming_name(&["laptop", end.as_str()], "laptop", &id),
            format!("{end}-2")
        );
        let three = ["laptop".to_string(), end.to_uppercase(), format!("{end}-2")];
        assert_eq!(incoming_name(&three, "laptop", &id), format!("{end}-3"));
    }
}

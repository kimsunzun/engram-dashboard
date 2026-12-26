//! The birth record of one process group and its listener thread — the only reader of the group's join-notification port.
//!   Its user is the ACP sweep (`sweep.rs`).
//!
//! - [`Recorder`]: numbered records; one is on between [`Recorder::start`] and [`Recorder::stop`], and a joined member is pinned
//!   and put in only while one is on; [`BIRTH_MAX`] bounds one record.
//! - [`BirthWatch`]: port → listener thread → attach, once per group.
//!
//! Behaviour added by the move (ADR-0475 decision 15):
//! - A **fence** ([`Recorder::fence`]) instead of a drain by any other reader: the requester posts it and wakes a read in
//!   progress ([`Births::wake`]); the listener reads with [`FENCE_WAIT`] while it is pending and answers `Quiet` once a read that
//!   started after the post times out (the port was empty), or `NotQuiet` after [`FENCE_EVENTS`] events or [`FENCE_CAP`].
//! - An optional hook ([`OnRecorded`]) runs on the listener after each birth went in (the ACP kill on arrival).
//! - Each listener round runs inside `panic::contain` (ADR-0475 decision 17); a caught panic latches the port as a failed take does.
//!
//! ★The record lock and the fence lock are leaves★ — while held: fields, `Vec`, `Arc` clone and take-out only, plus a monotonic
//!   clock read under the fence lock; no other OS call, handle close (the last drop of an `Arc<Birth>`), logging or other lock. Never
//!   held together. A poisoned lock is used as it is.
// ADR-0262
// ADR-0475

use std::fmt;
use std::io;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use engram_dashboard_base::panic::contain;
use engram_dashboard_base::sync;
use engram_dashboard_base::time::{Clock, SystemClock};

use crate::transport::process_group::{
    Births, Pinned, PortEvent, ProcessFacts, ProcessGroup, RetiringSignal, GROUP_GONE,
};
use crate::types::AgentId;

/// Cap on births put into one record — those over it are not put in.
// ADR-0475 decision 15
pub(crate) const BIRTH_MAX: usize = 512;

/// How long the listener thread waits for one notification — at each interval it checks whether the group is gone or retiring.
const LISTEN_WAIT: Duration = Duration::from_millis(500);

/// The listener's read while a fence is pending.
// ADR-0475 decision 15
const FENCE_WAIT: Duration = Duration::from_millis(50);

/// A fence still pending after this many events is answered `NotQuiet`.
// ADR-0475 decision 15
const FENCE_EVENTS: u32 = 64;

/// A fence still pending this long after its post is answered `NotQuiet`.
// ADR-0475 decision 15
const FENCE_CAP: Duration = Duration::from_millis(200);

/// The FILETIME scale (100 ns) from 1601-01-01 to 1970-01-01.
const UNIX_EPOCH_FILETIME: u64 = 116_444_736_000_000_000;

/// One process pinned when its join notification arrived while the record was on — its number is not reused while held, and its
///   facts remain after it exits. Dropping the last `Arc` closes the handle — drop it outside the record lock.
///
/// - `seq` = order notifications were taken out in this group (not creation order).
/// - `facts` = facts read when `pin` held it.
pub(crate) struct Birth {
    pub pid: u32,
    pub seq: u64,
    pub facts: ProcessFacts,
    pub pin: Box<dyn Pinned>,
    pub killable: bool,
}

/// Runs on the listener thread after a birth went into record `rec` with sequence `seq`, with no lock of this module held.
pub(crate) type OnRecorded = Arc<dyn Fn(u64, u64) + Send + Sync>;

/// What a fence found — [`Recorder::fence`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fence {
    /// A port read that started after the post timed out: every notification queued before the post was taken out.
    Quiet,
    /// The cap came first: the record may lag behind the group.
    NotQuiet,
    /// No listener reads the port (it failed, ended, or never started): nothing more is recorded.
    NoListener,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listening {
    NotYet,
    On,
    Ended,
}

struct Posted {
    ticket: u64,
    at: Instant,
    events: u32,
}

struct Desk {
    listening: Listening,
    next_ticket: u64,
    posted: Option<Posted>,
    answered: Option<(u64, Fence)>,
}

/// The birth record of one group, shared by whoever turns records on and off, the listener thread and the readers.
///
/// - Records are told apart by number: [`Self::start`] turns on a new number; only whoever holds it turns it off ([`Self::stop`]) and
///   copies it ([`Self::copy`]). The active number (`0` = off) is read lock-free through [`Self::active`].
/// - [`Self::port_failed`] = the join-notification port failed for real — once raised it stays for the group.
// ADR-0262
pub(crate) struct Recorder {
    /// Write only inside the lock — the 「is it the same record」 decision and the insert or take-out form one section.
    active: AtomicU64,
    port_failed: AtomicBool,
    inner: Mutex<RecInner>,
    desk: Mutex<Desk>,
    desk_cv: Condvar,
    /// The port the listener reads, held weakly so the listener stays the one that lets it go.
    port: OnceLock<Weak<dyn Births>>,
    /// The fence cap's clock.
    clock: Arc<dyn Clock>,
    /// A test's lower cap in place of [`BIRTH_MAX`] (a full record).
    #[cfg(test)]
    cap: std::sync::atomic::AtomicUsize,
}

pub(crate) struct RecInner {
    next_rec: u64,
    next_seq: u64,
    births: Vec<Arc<Birth>>,
    full: bool,
}

pub(crate) struct Caught {
    pub(crate) pid: u32,
    pub(crate) facts: ProcessFacts,
    pub(crate) pin: Box<dyn Pinned>,
    pub(crate) killable: bool,
}

pub(crate) enum Admit {
    Recorded {
        seq: u64,
    },
    /// The record to receive it was turned off or replaced by another record.
    Stale(Caught),
    /// The same (number, creation) is already there — a nested Job's re-report or the re-notification on attach.
    Known(Caught),
    /// The cap was reached — `first` = this is the first overflow in this record.
    Full {
        caught: Caught,
        first: bool,
    },
}

impl Recorder {
    pub(crate) fn new() -> Self {
        Self::with_clock(Arc::new(SystemClock))
    }

    pub(crate) fn with_clock(clock: Arc<dyn Clock>) -> Self {
        Self {
            active: AtomicU64::new(0),
            port_failed: AtomicBool::new(false),
            inner: Mutex::new(RecInner {
                next_rec: 0,
                next_seq: 0,
                births: Vec::new(),
                full: false,
            }),
            desk: Mutex::new(Desk {
                listening: Listening::NotYet,
                next_ticket: 0,
                posted: None,
                answered: None,
            }),
            desk_cv: Condvar::new(),
            port: OnceLock::new(),
            clock,
            #[cfg(test)]
            cap: std::sync::atomic::AtomicUsize::new(BIRTH_MAX),
        }
    }

    fn lock(&self) -> MutexGuard<'_, RecInner> {
        sync::lock(&self.inner)
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        sync::lock(&self.desk)
    }

    /// Turn on a new record and give its number (not `0`) — lower the overflow flag, and take out and return what was left in the
    ///   previous record (the receiver drops it).
    pub(crate) fn start(&self) -> (u64, Vec<Arc<Birth>>) {
        let mut inner = self.lock();
        let r = match inner.next_rec.wrapping_add(1) {
            0 => 1,
            r => r,
        };
        inner.next_rec = r;
        inner.full = false;
        self.active.store(r, Ordering::Release);
        (r, std::mem::take(&mut inner.births))
    }

    /// Turn off only when `r` is on, and take out and return that record (the receiver drops it). Otherwise change nothing and
    ///   return an empty one.
    pub(crate) fn stop(&self, r: u64) -> Vec<Arc<Birth>> {
        if r == 0 {
            return Vec::new();
        }
        let mut inner = self.lock();
        if self.active.load(Ordering::Acquire) != r {
            return Vec::new();
        }
        self.active.store(0, Ordering::Release);
        std::mem::take(&mut inner.births)
    }

    pub(crate) fn active(&self) -> u64 {
        self.active.load(Ordering::Acquire)
    }

    pub(crate) fn copy(&self, r: u64) -> Vec<Arc<Birth>> {
        if r == 0 {
            return Vec::new();
        }
        let inner = self.lock();
        if self.active.load(Ordering::Acquire) != r {
            return Vec::new();
        }
        inner.births.clone()
    }

    pub(crate) fn port_failed(&self) -> bool {
        self.port_failed.load(Ordering::Acquire)
    }

    pub(crate) fn fail_port(&self) {
        self.port_failed.store(true, Ordering::Release);
    }

    /// Put into record `r` — only while `r` is still on, (number, creation) is new, and within the cap.
    pub(crate) fn admit(&self, r: u64, caught: Caught) -> Admit {
        let mut inner = self.lock();
        if r == 0 || self.active.load(Ordering::Acquire) != r {
            return Admit::Stale(caught);
        }
        if inner
            .births
            .iter()
            .any(|b| b.pid == caught.pid && b.facts.create == caught.facts.create)
        {
            return Admit::Known(caught);
        }
        if inner.births.len() >= self.cap() {
            let first = !inner.full;
            inner.full = true;
            return Admit::Full { caught, first };
        }
        let seq = inner.next_seq;
        inner.next_seq = seq.wrapping_add(1);
        let Caught {
            pid,
            facts,
            pin,
            killable,
        } = caught;
        inner.births.push(Arc::new(Birth {
            pid,
            seq,
            facts,
            pin,
            killable,
        }));
        Admit::Recorded { seq }
    }

    /// Asks the listener for a fence and waits for its answer: every notification queued before the call has been taken out
    ///   (`Quiet`), or the cap came first (`NotQuiet`). One fence is pending at a time; a second caller waits for the first.
    ///   Bounded by the listener: a read in progress is woken, the cap ends a busy port, and a listener that ends answers
    ///   `NoListener`. Call it only after [`BirthWatch::ensure_with`] returned — before that nobody would answer.
    // ADR-0475 decision 15
    pub(crate) fn fence(&self) -> Fence {
        let ticket = {
            let mut desk = self.desk();
            loop {
                if desk.listening == Listening::Ended {
                    return Fence::NoListener;
                }
                if desk.posted.is_none() {
                    break;
                }
                desk = sync::wait_timeout(&self.desk_cv, desk, FENCE_WAIT).0;
            }
            let ticket = desk.next_ticket;
            desk.next_ticket = ticket.wrapping_add(1);
            desk.posted = Some(Posted {
                ticket,
                at: self.clock.now(),
                events: 0,
            });
            ticket
        };
        self.wake_port();
        let mut desk = self.desk();
        loop {
            if let Some((answered, fence)) = desk.answered {
                if answered == ticket {
                    return fence;
                }
            }
            if desk.listening == Listening::Ended {
                return Fence::NoListener;
            }
            desk = sync::wait_timeout(&self.desk_cv, desk, FENCE_WAIT).0;
        }
    }

    fn cap(&self) -> usize {
        #[cfg(test)]
        {
            self.cap.load(Ordering::Acquire)
        }
        #[cfg(not(test))]
        {
            BIRTH_MAX
        }
    }

    fn wake_port(&self) {
        let Some(port) = self.port.get().and_then(Weak::upgrade) else {
            return;
        };
        if let Err(e) = port.wake() {
            // The read in progress then ends at its own wait.
            tracing::debug!("could not wake the join notification read for a fence: {e}");
        }
    }

    /// The fence posted before a read, if any — the read waits [`FENCE_WAIT`] then.
    fn fence_before_read(&self) -> Option<u64> {
        self.desk().posted.as_ref().map(|p| p.ticket)
    }

    /// After a read: a timeout of a read that began after the post answers `Quiet`; the cap answers `NotQuiet`.
    fn fence_after_read(&self, before: Option<u64>, event: PortEvent) {
        let mut desk = self.desk();
        let now = self.clock.now();
        let Some(posted) = desk.posted.as_mut() else {
            return;
        };
        let answer = match event {
            PortEvent::Timeout if before == Some(posted.ticket) => Some(Fence::Quiet),
            PortEvent::Timeout => None,
            PortEvent::Joined(_) | PortEvent::Other => {
                posted.events += 1;
                (posted.events >= FENCE_EVENTS).then_some(Fence::NotQuiet)
            }
        };
        let answer = answer.or_else(|| {
            (now.saturating_duration_since(posted.at) >= FENCE_CAP).then_some(Fence::NotQuiet)
        });
        if let Some(fence) = answer {
            let ticket = posted.ticket;
            desk.posted = None;
            desk.answered = Some((ticket, fence));
            self.desk_cv.notify_all();
        }
    }

    fn begin_listening(&self) {
        let mut desk = self.desk();
        if desk.listening == Listening::NotYet {
            desk.listening = Listening::On;
        }
    }

    /// No listener reads the port from now on — a pending fence and every later one answer `NoListener`.
    fn end_listening(&self) {
        let mut desk = self.desk();
        desk.listening = Listening::Ended;
        desk.posted = None;
        self.desk_cv.notify_all();
    }
}

#[cfg(test)]
impl Recorder {
    /// In the last record turned on, there was a birth that could not be put in because the cap was reached.
    pub(crate) fn full(&self) -> bool {
        self.lock().full
    }

    pub(crate) fn len(&self) -> usize {
        self.lock().births.len()
    }

    /// The record lock itself — the birth tests check whether it is held during a call, and poison it.
    pub(crate) fn record_lock(&self) -> &Mutex<RecInner> {
        &self.inner
    }

    /// From now on a record holds at most `cap` births.
    pub(crate) fn cap_at(&self, cap: usize) {
        self.cap.store(cap, Ordering::Release);
    }
}

/// Log attribution — carries the agent id if the spawn has a control channel, and always the root PID (ADR-0217 — a spawn without
///   a control channel has no id, so it is linked by the root).
#[derive(Debug, Clone, Copy)]
pub(crate) struct LogTag {
    agent: Option<AgentId>,
    pub(crate) root_pid: u32,
}

impl LogTag {
    pub(crate) fn new(agent: Option<AgentId>, root_pid: u32) -> Self {
        Self { agent, root_pid }
    }

    pub(crate) fn agent(&self) -> Option<tracing::field::DisplayValue<AgentId>> {
        self.agent.map(tracing::field::display)
    }
}

/// What the listener thread, the port acquisition and the readers ask the group — the real thing = [`ProcessGroup`]. Tests swap in
///   a fake.
pub(crate) trait Group: Send + Sync + 'static {
    fn pin(&self, pid: u32, kill: bool) -> io::Result<Option<Box<dyn Pinned>>>;
    fn watch_births(&self, start: impl FnOnce(Arc<dyn Births>) -> io::Result<()>)
        -> io::Result<()>;
    fn unwatch_births(&self) -> io::Result<()>;
    fn is_gone(&self) -> bool;
    fn retiring(&self) -> RetiringSignal;
}

// A path call picks the inherent method first — it does not come back to this trait method.
impl Group for ProcessGroup {
    fn pin(&self, pid: u32, kill: bool) -> io::Result<Option<Box<dyn Pinned>>> {
        ProcessGroup::pin(self, pid, kill)
    }

    fn watch_births(
        &self,
        start: impl FnOnce(Arc<dyn Births>) -> io::Result<()>,
    ) -> io::Result<()> {
        ProcessGroup::watch_births(self, start)
    }

    fn unwatch_births(&self) -> io::Result<()> {
        ProcessGroup::unwatch_births(self)
    }

    fn is_gone(&self) -> bool {
        ProcessGroup::is_gone(self)
    }

    fn retiring(&self) -> RetiringSignal {
        ProcessGroup::retiring(self)
    }
}

/// Acquire one group's join-notification port — only the first caller creates the port, starts the listener thread and attaches
///   the group; later callers read that result (a second `watch_births` never reaches the group; not reliant on the OS refusing).
// ADR-0262
pub(crate) struct BirthWatch {
    acquired: OnceLock<Result<(), ()>>,
}

impl BirthWatch {
    pub(crate) fn new() -> Self {
        Self {
            acquired: OnceLock::new(),
        }
    }

    /// Can births be recorded — `Ok` = listener thread running and group attached. `Err` = port unusable: acquisition failed, group
    ///   already gone, or the listener thread latched a failure ([`Recorder::port_failed`]).
    ///
    /// Still `Ok` after the listener ended because the group vanished or retired — a record turned on later receives no births. The
    ///   first call holds the Job strongly during attach but does not block. `on_recorded` is the listener's hook (first call only).
    pub(crate) fn ensure_with<G: Group>(
        &self,
        group: &Arc<G>,
        recorder: &Arc<Recorder>,
        tag: &LogTag,
        spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>,
        on_recorded: Option<OnRecorded>,
    ) -> Result<(), ()> {
        let acquired = *self
            .acquired
            .get_or_init(|| acquire(group, recorder, *tag, spawn, on_recorded));
        if recorder.port_failed() {
            return Err(());
        }
        acquired
    }
}

#[derive(Clone, Copy)]
enum Stage {
    BeforeStart,
    StartFailed,
    Started,
}

/// Port → start the listener thread → (only when the start is `Ok`) attach — so a draining thread already runs when notifications
///   can start to pile up. Only a real OS failure is latched; a group already gone or an OS without groups fails only that call.
fn acquire<G: Group>(
    group: &Arc<G>,
    recorder: &Arc<Recorder>,
    tag: LogTag,
    spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>,
    on_recorded: Option<OnRecorded>,
) -> Result<(), ()> {
    let (attached_tx, attached_rx) = mpsc::sync_channel(1);
    let mut stage = Stage::BeforeStart;
    let watched = group.watch_births(|port| {
        let _ = recorder.port.set(Arc::downgrade(&port));
        let listener = Listener {
            port,
            attached: attached_rx,
            group: Arc::clone(group),
            recorder: Arc::clone(recorder),
            tag,
            on_recorded,
        };
        let spawned = spawn(Box::new(move || listen(listener)));
        stage = match spawned {
            Ok(()) => Stage::Started,
            Err(_) => Stage::StartFailed,
        };
        spawned
    });
    // If there is no running thread (failure before start, start failed), there is no receiver so the send fails — there is just
    //   nobody to tell.
    let _ = attached_tx.send(watched.is_ok());
    let Err(e) = watched else {
        return Ok(());
    };
    if !matches!(stage, Stage::Started) {
        // No listener thread runs; a started one ends on the `false` above and says so itself.
        recorder.end_listening();
    }
    match stage {
        Stage::BeforeStart if matches!(e.kind(), GROUP_GONE | io::ErrorKind::Unsupported) => {
            tracing::debug!(
                agent = tag.agent(),
                root_pid = tag.root_pid,
                "no group, so the join notification port was not created: {e}"
            );
            return Err(());
        }
        Stage::BeforeStart => tracing::warn!(
            agent = tag.agent(),
            root_pid = tag.root_pid,
            "could not create the join notification port — births in this group are not recorded: {e}"
        ),
        Stage::StartFailed => tracing::warn!(
            agent = tag.agent(),
            root_pid = tag.root_pid,
            "could not start the thread listening for join notifications, so the port was not attached — births in this group are not recorded: {e}"
        ),
        Stage::Started => tracing::warn!(
            agent = tag.agent(),
            root_pid = tag.root_pid,
            "could not attach the group to the join notification port — the listening thread ends and births in this group are not recorded: {e}"
        ),
    }
    recorder.fail_port();
    Err(())
}

/// What the listener thread holds. It holds the group only through a neutral handle — the Job is upgraded only while the handle is
///   being called.
pub(crate) struct Listener<G> {
    pub(crate) port: Arc<dyn Births>,
    pub(crate) attached: Receiver<bool>,
    pub(crate) group: Arc<G>,
    pub(crate) recorder: Arc<Recorder>,
    pub(crate) tag: LogTag,
    pub(crate) on_recorded: Option<OnRecorded>,
}

#[derive(Clone, Copy)]
enum End {
    Gone,
    Retiring,
}

enum Failure {
    Take(io::Error),
    Panic(String),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Failure::Take(e) => write!(f, "take {e}"),
            Failure::Panic(message) => write!(f, "panic {message}"),
        }
    }
}

/// Answers `NoListener` to fences however the listener leaves.
struct Leaving<'a>(&'a Recorder);

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        self.0.end_listening();
    }
}

/// Listener thread body — runs for the group's lifetime; join notifications arriving while the record is on are held and put in
///   right away, the rest dropped; fences are answered between reads.
///
/// - Start: first receive the opener's 「did it attach」; `false` → nothing to detach, end. A gone sender (opener panicked after
///   attaching) → run as usual.
/// - End: at each notification or timeout, group gone or retiring → turn off the record that was on and end (retiring: detach first).
/// - Failure: take-out error or a panic in a round → latch the port, turn off the record, detach → detached: end; not: keep taking
///   out and discarding until the end above (an undrained attached port grows the kernel queue); if taking out fails too, end.
///
/// Each round runs inside `panic::contain`, so a panic there latches the port instead of ending the daemon; the body still avoids
///   panicking (no unwrap or indexing; poison tolerated).
// ADR-0262
// ADR-0292
// ADR-0475 decision 17
pub(crate) fn listen<G: Group>(l: Listener<G>) {
    let _leaving = Leaving(&l.recorder);
    if let Ok(false) = l.attached.recv() {
        return;
    }
    l.recorder.begin_listening();
    let attached_at = Instant::now();
    let retiring = l.group.retiring();
    let mut draining = false;
    loop {
        let round = contain(AssertUnwindSafe(|| {
            l.round(&retiring, draining, attached_at)
        }));
        let failure = match round {
            Ok(Ok(None)) => continue,
            Ok(Ok(Some(end))) => {
                l.finish(end);
                return;
            }
            Ok(Err(e)) => Failure::Take(e),
            Err(caught) => Failure::Panic(caught.message().to_owned()),
        };
        if draining {
            tracing::debug!(
                agent = l.tag.agent(),
                root_pid = l.tag.root_pid,
                "failed to drain the join notification port that could not be detached, ending the listening: {failure}"
            );
            return;
        }
        if l.fail(failure) {
            return;
        }
        draining = true;
    }
}

impl<G: Group> Listener<G> {
    /// Take out one notification, answer a pending fence, and give the reason when it is time to end. Unless merely draining,
    ///   record the join. ★Do not take out while holding an upgraded Job★ — it is upgraded only when called through the handle.
    fn round(
        &self,
        retiring: &RetiringSignal,
        draining: bool,
        attached_at: Instant,
    ) -> io::Result<Option<End>> {
        let fence = self.recorder.fence_before_read();
        let wait = if fence.is_some() {
            FENCE_WAIT
        } else {
            LISTEN_WAIT
        };
        let event = self.port.next(wait)?;
        self.recorder.fence_after_read(fence, event);
        if self.group.is_gone() {
            return Ok(Some(End::Gone));
        }
        if retiring.is_set() {
            return Ok(Some(End::Retiring));
        }
        if let (PortEvent::Joined(pid), false) = (event, draining) {
            self.record(pid, attached_at);
        }
        Ok(None)
    }

    /// If the record is on, hold it right away (outside the lock) — the notification's number must be opened and held for it to be
    ///   both alive and not reused. Then put it in only if it is the same record, and drop what could not be put in after the record
    ///   lock is released. A birth that went in is handed to the hook.
    fn record(&self, pid: u32, attached_at: Instant) {
        let r = self.recorder.active();
        if r == 0 {
            return;
        }
        let Some((pin, killable)) = self.pin(pid) else {
            return;
        };
        let facts = pin.facts().clone();
        let born_ago_us = born_ago_us(facts.create);
        let caught = Caught {
            pid,
            facts,
            pin,
            killable,
        };
        match self.recorder.admit(r, caught) {
            Admit::Recorded { seq } => {
                tracing::debug!(
                    agent = self.tag.agent(),
                    root_pid = self.tag.root_pid,
                    pid,
                    seq,
                    killable,
                    born_ago_us,
                    since_attach_ms = millis(attached_at.elapsed()),
                    "held a joined process and put it in the birth record"
                );
                if let Some(hook) = &self.on_recorded {
                    hook(r, seq);
                }
            }
            Admit::Full { caught, first } => {
                drop(caught);
                if first {
                    tracing::debug!(
                        agent = self.tag.agent(),
                        root_pid = self.tag.root_pid,
                        limit = BIRTH_MAX,
                        "the birth record reached its cap, no more are added"
                    );
                }
            }
            Admit::Stale(caught) | Admit::Known(caught) => drop(caught),
        }
    }

    /// Also hold kill access — if refused, hold once more with query access only and use it only as a link (`false`).
    fn pin(&self, pid: u32) -> Option<(Box<dyn Pinned>, bool)> {
        let refused = match self.group.pin(pid, true) {
            Ok(found) => return found.map(|pin| (pin, true)),
            Err(e) => e,
        };
        match self.group.pin(pid, false) {
            Ok(Some(pin)) => {
                tracing::debug!(
                    agent = self.tag.agent(),
                    root_pid = self.tag.root_pid,
                    pid,
                    "kill access was refused, so it is held only as a link: {refused}"
                );
                Some((pin, false))
            }
            Ok(None) => None,
            Err(e) => {
                tracing::debug!(
                    agent = self.tag.agent(),
                    root_pid = self.tag.root_pid,
                    pid,
                    "could not hold a joined process: {e}"
                );
                None
            }
        }
    }

    /// Normal end — turn off the record that was on. A retiring group is still attached, so detach before releasing the port (the
    ///   rule of `Births`).
    fn finish(&self, end: End) {
        drop(self.recorder.stop(self.recorder.active()));
        let reason = match end {
            End::Gone => "gone",
            End::Retiring => {
                // The group is closing soon, so a detach failure is only logged.
                if let Err(e) = self.group.unwatch_births() {
                    tracing::debug!(
                        agent = self.tag.agent(),
                        root_pid = self.tag.root_pid,
                        "could not detach the join notification port from the retreating group: {e}"
                    );
                }
                "retiring"
            }
        };
        tracing::debug!(
            agent = self.tag.agent(),
            root_pid = self.tag.root_pid,
            reason,
            "ending the join notification listening"
        );
    }

    /// Failure mode — latch the port, stop answering fences, turn off the record that was on, and detach. True = detached (a group
    ///   already gone also counts as detached).
    fn fail(&self, failure: Failure) -> bool {
        self.recorder.fail_port();
        self.recorder.end_listening();
        drop(self.recorder.stop(self.recorder.active()));
        let (detached, port) = match self.group.unwatch_births() {
            Ok(()) => (true, "detached".to_owned()),
            Err(e) if e.kind() == GROUP_GONE => (true, "the group is already gone".to_owned()),
            Err(e) => (false, format!("could not detach, only draining ({e})")),
        };
        match failure {
            Failure::Take(e) => tracing::warn!(
                agent = self.tag.agent(),
                root_pid = self.tag.root_pid,
                detached,
                "could not take a join notification, so the birth record stopped — births in this group are no longer recorded · port: {port}: {e}"
            ),
            Failure::Panic(message) => tracing::error!(
                agent = self.tag.agent(),
                root_pid = self.tag.root_pid,
                detached,
                "the join notification listening panicked, so the birth record stopped — births in this group are no longer recorded · port: {port}: {message}"
            ),
        }
        detached
    }
}

/// Now on the creation-time scale of [`ProcessFacts::create`] (FILETIME, 100 ns since 1601) — `None` if the clock is before 1970.
pub(crate) fn now_filetime() -> Option<u64> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_nanos() / 100)
        .ok()?
        .checked_add(UNIX_EPOCH_FILETIME)
}

/// Time from creation until now (µs) — used only for the 「join → open」 delay field in the log. If creation could not be read or the
///   clock is before it, `None`.
fn born_ago_us(create: u64) -> Option<u64> {
    if create == 0 {
        return None;
    }
    now_filetime()?.checked_sub(create).map(|ticks| ticks / 10)
}

pub(crate) fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::{HashMap, VecDeque};
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Receiver, Sender};
    use std::thread;

    use engram_dashboard_base::time::ManualClock;

    use crate::transport::process_group::MemberKill;

    /// Hang guard for one awaited condition.
    const PATIENCE: Duration = Duration::from_secs(10);

    /// What the port answers to one read.
    #[derive(Clone, Copy)]
    enum Reply {
        Event(PortEvent),
        /// Advance the recorder's manual clock by this much, then answer `Other`.
        OtherAfter(Duration),
    }

    /// A port the test answers read by read: each read reports its wait on `reads` and takes the next reply from `replies`
    ///   (`Timeout` once none comes within the guard). `wakes` counts `wake` calls; a wake feeds nothing unless `wake_feeds`.
    struct Port {
        replies: Mutex<Receiver<Reply>>,
        reads: Sender<Duration>,
        wakes: AtomicUsize,
        wake_feeds: Option<Sender<Reply>>,
        clock: Option<Arc<ManualClock>>,
    }

    impl Births for Port {
        fn next(&self, wait: Duration) -> io::Result<PortEvent> {
            let _ = self.reads.send(wait);
            let reply = sync::lock(&self.replies).recv_timeout(PATIENCE);
            Ok(match reply {
                Ok(Reply::Event(event)) => event,
                Ok(Reply::OtherAfter(d)) => {
                    if let Some(clock) = &self.clock {
                        clock.advance(d);
                    }
                    PortEvent::Other
                }
                Err(_) => PortEvent::Timeout,
            })
        }

        fn wake(&self) -> io::Result<()> {
            self.wakes.fetch_add(1, Ordering::SeqCst);
            if let Some(feed) = &self.wake_feeds {
                let _ = feed.send(Reply::Event(PortEvent::Other));
            }
            Ok(())
        }
    }

    struct Pin(ProcessFacts);

    impl Pinned for Pin {
        fn exited(&self) -> io::Result<bool> {
            Ok(false)
        }
        fn facts(&self) -> &ProcessFacts {
            &self.0
        }
        fn terminate_raw(&self, _: u32) -> io::Result<()> {
            Ok(())
        }
        fn classify(&self, _: io::Result<()>) -> io::Result<MemberKill> {
            Ok(MemberKill::Terminated)
        }
    }

    /// A group that hands `port` to the listener once and pins the pids in `ours`.
    struct FakeGroup {
        job: Mutex<Option<Arc<()>>>,
        port: Mutex<Option<Arc<Port>>>,
        ours: HashMap<u32, ProcessFacts>,
        retiring: Arc<AtomicBool>,
    }

    impl Group for FakeGroup {
        fn pin(&self, pid: u32, _kill: bool) -> io::Result<Option<Box<dyn Pinned>>> {
            Ok(self
                .ours
                .get(&pid)
                .map(|facts| Box::new(Pin(facts.clone())) as Box<dyn Pinned>))
        }
        fn watch_births(
            &self,
            start: impl FnOnce(Arc<dyn Births>) -> io::Result<()>,
        ) -> io::Result<()> {
            let port = sync::lock(&self.port).take().expect("one port");
            start(port)
        }
        fn unwatch_births(&self) -> io::Result<()> {
            Ok(())
        }
        fn is_gone(&self) -> bool {
            sync::lock(&self.job).is_none()
        }
        fn retiring(&self) -> RetiringSignal {
            RetiringSignal::of(&self.retiring)
        }
    }

    struct Rig {
        group: Arc<FakeGroup>,
        recorder: Arc<Recorder>,
        replies: Sender<Reply>,
        reads: Receiver<Duration>,
        port: Arc<Port>,
        clock: Arc<ManualClock>,
        recorded: Arc<Mutex<VecDeque<(u64, u64)>>>,
    }

    impl Rig {
        fn new(wake_feeds: bool, ours: &[u32]) -> Self {
            let (replies, fed) = mpsc::channel();
            let (reads_tx, reads) = mpsc::channel();
            let clock = Arc::new(ManualClock::new());
            let port = Arc::new(Port {
                replies: Mutex::new(fed),
                reads: reads_tx,
                wakes: AtomicUsize::new(0),
                wake_feeds: wake_feeds.then(|| replies.clone()),
                clock: Some(Arc::clone(&clock)),
            });
            let facts = ProcessFacts {
                ppid: 1,
                create: 100,
                image: "tool.exe".to_owned(),
                cmdline: "tool".to_owned(),
            };
            let group = Arc::new(FakeGroup {
                job: Mutex::new(Some(Arc::new(()))),
                port: Mutex::new(Some(Arc::clone(&port))),
                ours: ours.iter().map(|&pid| (pid, facts.clone())).collect(),
                retiring: Arc::default(),
            });
            Self {
                group,
                recorder: Arc::new(Recorder::with_clock(clock.clone())),
                replies,
                reads,
                port,
                clock,
                recorded: Arc::default(),
            }
        }

        fn listen(&self) {
            let recorded = Arc::clone(&self.recorded);
            let hook: OnRecorded =
                Arc::new(move |rec, seq| sync::lock(&recorded).push_back((rec, seq)));
            let watch = BirthWatch::new();
            let acquired = watch.ensure_with(
                &self.group,
                &self.recorder,
                &LogTag::new(None, 1),
                |body| thread::Builder::new().spawn(body).map(drop),
                Some(hook),
            );
            assert_eq!(acquired, Ok(()));
            self.next_read();
        }

        /// The wait of the listener's next read, once it entered it.
        fn next_read(&self) -> Duration {
            self.reads
                .recv_timeout(PATIENCE)
                .expect("the listener did not read")
        }

        fn reply(&self, reply: Reply) {
            self.replies.send(reply).expect("reply");
        }

        /// Fences on another thread; its answer arrives on the receiver.
        fn fence_async(&self) -> Receiver<Fence> {
            let (tx, rx) = mpsc::channel();
            let recorder = Arc::clone(&self.recorder);
            thread::spawn(move || {
                let _ = tx.send(recorder.fence());
            });
            rx
        }

        /// Until the fence is posted.
        fn posted(&self) {
            let deadline = Instant::now() + PATIENCE;
            while self.recorder.fence_before_read().is_none() {
                assert!(Instant::now() < deadline, "the fence was never posted");
                thread::yield_now();
            }
        }

        fn end(&self) {
            sync::lock(&self.group.job).take();
            let _ = self.replies.send(Reply::Event(PortEvent::Timeout));
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            self.end();
        }
    }

    #[test]
    fn a_fence_is_quiet_only_after_a_read_that_began_after_its_post_times_out() {
        let rig = Rig::new(false, &[]);
        rig.listen();
        let answer = rig.fence_async();
        rig.posted();
        assert!(
            engram_dashboard_base::testing::wait_until(PATIENCE, || rig
                .port
                .wakes
                .load(Ordering::SeqCst)
                == 1),
            "the read in progress was never woken"
        );
        // The read in progress began before the post: its timeout proves nothing.
        rig.reply(Reply::Event(PortEvent::Timeout));
        assert_eq!(
            rig.next_read(),
            FENCE_WAIT,
            "a pending fence reads with the short wait"
        );
        assert!(
            answer.try_recv().is_err(),
            "answered by a read that began before the post"
        );
        rig.reply(Reply::Event(PortEvent::Timeout));
        assert_eq!(answer.recv_timeout(PATIENCE), Ok(Fence::Quiet));
        assert_eq!(
            rig.next_read(),
            LISTEN_WAIT,
            "back to the long wait once answered"
        );
    }

    #[test]
    fn a_woken_read_lets_the_fence_answer_without_waiting_out_the_long_read() {
        let rig = Rig::new(true, &[]);
        rig.listen();
        let answer = rig.fence_async();
        // The wake fed an `Other` to the read in progress; the next read is the fence's.
        assert_eq!(rig.next_read(), FENCE_WAIT);
        rig.reply(Reply::Event(PortEvent::Timeout));
        assert_eq!(answer.recv_timeout(PATIENCE), Ok(Fence::Quiet));
    }

    #[test]
    fn a_fence_under_a_constant_spawn_stream_is_not_quiet_after_its_event_cap() {
        let rig = Rig::new(false, &[]);
        rig.listen();
        let answer = rig.fence_async();
        rig.posted();
        let mut events = 0;
        // Each `next_read` returns once the listener finished the read before it, its fence step included.
        while rig.recorder.fence_before_read().is_some() {
            assert!(events < FENCE_EVENTS, "still pending after {events} events");
            rig.reply(Reply::Event(PortEvent::Joined(9)));
            events += 1;
            rig.next_read();
        }
        assert_eq!(answer.recv_timeout(PATIENCE), Ok(Fence::NotQuiet));
        assert_eq!(
            events, FENCE_EVENTS,
            "answered after exactly the cap of events"
        );
    }

    #[test]
    fn a_fence_is_not_quiet_at_its_time_cap() {
        let rig = Rig::new(false, &[]);
        rig.listen();
        let answer = rig.fence_async();
        rig.posted();
        let step = Duration::from_millis(10);
        let mut reads = 0u32;
        while rig.recorder.fence_before_read().is_some() {
            assert!(reads < FENCE_EVENTS, "the time cap never answered");
            rig.reply(Reply::OtherAfter(step));
            reads += 1;
            rig.next_read();
        }
        assert_eq!(answer.recv_timeout(PATIENCE), Ok(Fence::NotQuiet));
        assert_eq!(
            step * reads,
            FENCE_CAP,
            "answered when the cap's time passed, not before"
        );
    }

    #[test]
    fn a_fence_without_a_listener_answers_at_once() {
        // No listener ever started.
        let rig = Rig::new(false, &[]);
        let watch = BirthWatch::new();
        let started = watch.ensure_with(
            &rig.group,
            &rig.recorder,
            &LogTag::new(None, 1),
            |body| {
                drop(body);
                Err(io::Error::other("imitated start failure"))
            },
            None,
        );
        assert_eq!(started, Err(()));
        assert_eq!(rig.recorder.fence(), Fence::NoListener);

        // A listener that ended, with a fence pending.
        let rig = Rig::new(false, &[]);
        rig.listen();
        let answer = rig.fence_async();
        rig.posted();
        rig.end();
        assert_eq!(answer.recv_timeout(PATIENCE), Ok(Fence::NoListener));
        assert_eq!(rig.recorder.fence(), Fence::NoListener);
    }

    #[test]
    fn a_birth_that_goes_in_is_handed_to_the_hook_and_one_while_off_is_not() {
        let rig = Rig::new(false, &[10, 11]);
        rig.listen();
        rig.reply(Reply::Event(PortEvent::Joined(10)));
        rig.next_read();
        assert!(
            sync::lock(&rig.recorded).is_empty(),
            "handed over while no record was on"
        );

        let (r, _) = rig.recorder.start();
        rig.reply(Reply::Event(PortEvent::Joined(11)));
        rig.next_read();
        let births = rig.recorder.copy(r);
        assert_eq!(births.len(), 1);
        assert_eq!(
            sync::lock(&rig.recorded)
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            [(r, births[0].seq)]
        );
    }

    #[test]
    fn now_on_the_creation_time_scale_is_after_1970() {
        let now = now_filetime().expect("a clock after 1970");
        assert!(now > UNIX_EPOCH_FILETIME);
    }
}

#[cfg(test)]
mod birth_tests {
    //! The birth record and its listener thread against a fake group and port.

    use super::*;

    use std::collections::HashMap;
    use std::panic;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::Sender;
    use std::sync::{PoisonError, TryLockError};
    use std::thread::{self, JoinHandle};

    use tracing::Level;

    use crate::log_capture::{Capture, Line};
    use crate::transport::process_group::MemberKill;

    /// How long the test waits for the listener thread — over that, it is hung.
    const PATIENCE: Duration = Duration::from_secs(10);
    const ROOT: u32 = 7;

    // ── Fakes ──────────────────────────────────────────────────────────────────────────

    /// Counts whether the record lock was held when a pinned item dropped or the group was asked (the tests do not overlap other
    ///   threads, so a held lock was held by the calling thread).
    struct Probe {
        recorder: Weak<Recorder>,
        drops: AtomicUsize,
        held_drops: AtomicUsize,
        held_calls: AtomicUsize,
    }

    impl Probe {
        fn new(recorder: &Arc<Recorder>) -> Arc<Self> {
            Arc::new(Self {
                recorder: Arc::downgrade(recorder),
                drops: AtomicUsize::new(0),
                held_drops: AtomicUsize::new(0),
                held_calls: AtomicUsize::new(0),
            })
        }

        fn held(&self) -> bool {
            self.recorder.upgrade().is_some_and(|recorder| {
                matches!(
                    recorder.record_lock().try_lock(),
                    Err(TryLockError::WouldBlock)
                )
            })
        }

        fn drops(&self) -> usize {
            self.drops.load(Ordering::SeqCst)
        }

        fn held_drops(&self) -> usize {
            self.held_drops.load(Ordering::SeqCst)
        }

        fn held_calls(&self) -> usize {
            self.held_calls.load(Ordering::SeqCst)
        }
    }

    /// A pinned process that never exits and cannot be killed — on drop it records whether the record lock was held.
    struct FakePin {
        facts: ProcessFacts,
        probe: Arc<Probe>,
    }

    impl FakePin {
        fn new(facts: ProcessFacts, probe: &Arc<Probe>) -> Self {
            Self {
                facts,
                probe: Arc::clone(probe),
            }
        }
    }

    impl Pinned for FakePin {
        fn exited(&self) -> io::Result<bool> {
            Ok(false)
        }

        fn facts(&self) -> &ProcessFacts {
            &self.facts
        }

        fn terminate_raw(&self, _: u32) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        }

        fn classify(&self, raw: io::Result<()>) -> io::Result<MemberKill> {
            raw.map(|()| MemberKill::Terminated)
        }
    }

    impl Drop for FakePin {
        fn drop(&mut self) {
            self.probe.drops.fetch_add(1, Ordering::SeqCst);
            if self.probe.held() {
                self.probe.held_drops.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    fn facts(ppid: u32, create: u64) -> ProcessFacts {
        ProcessFacts {
            ppid,
            create,
            image: r"C:\Program Files\Git\usr\bin\bash.exe".to_owned(),
            cmdline: "bash x.sh".to_owned(),
        }
    }

    fn caught(pid: u32, create: u64, probe: &Arc<Probe>) -> Caught {
        Caught {
            pid,
            facts: facts(1, create),
            pin: Box::new(FakePin::new(facts(1, create), probe)),
            killable: true,
        }
    }

    fn recorded(recorder: &Recorder, r: u64, c: Caught) -> u64 {
        match recorder.admit(r, c) {
            Admit::Recorded { seq } => seq,
            _ => panic!("a birth that should have gone in did not"),
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Call {
        Port,
        Spawn,
        Attach,
        Unwatch,
        Pin(u32, bool),
        PortDrop,
    }

    type Calls = Arc<Mutex<Vec<Call>>>;

    fn push(calls: &Calls, call: Call) {
        calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }

    enum Feed {
        Event(PortEvent),
        Fail,
    }

    /// A port the test feeds notifications to one at a time — each time it enters take-out, it tells the test the Job's strong count at
    ///   that moment.
    struct FakePort {
        feed: Mutex<mpsc::Receiver<Feed>>,
        waiting: Sender<usize>,
        job: Weak<()>,
        calls: Calls,
    }

    impl Births for FakePort {
        fn next(&self, _: Duration) -> io::Result<PortEvent> {
            let _ = self.waiting.send(self.job.strong_count());
            let fed = self
                .feed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .recv_timeout(PATIENCE);
            match fed {
                Ok(Feed::Event(event)) => Ok(event),
                Ok(Feed::Fail) => Err(io::Error::other("imitated take failure")),
                // There is no one to feed — it loops on timeouts like the real one (resting a little so it does not spin).
                Err(_) => {
                    thread::sleep(Duration::from_millis(10));
                    Ok(PortEvent::Timeout)
                }
            }
        }
    }

    impl Drop for FakePort {
        fn drop(&mut self) {
            push(&self.calls, Call::PortDrop);
        }
    }

    #[derive(Clone)]
    enum Answer {
        Ours(ProcessFacts),
        Denied,
        Panic,
    }

    /// Like the real handle, it holds the Job weakly and upgrades it only while called. Records the call order.
    struct FakeGroup {
        job: Weak<()>,
        retiring: Arc<AtomicBool>,
        port: Mutex<Option<Arc<FakePort>>>,
        answers: Mutex<HashMap<(u32, bool), Answer>>,
        refuse_watch: Mutex<Option<io::ErrorKind>>,
        attach_fails: AtomicBool,
        unwatch_fails: AtomicBool,
        probe: Arc<Probe>,
        calls: Calls,
    }

    impl Group for FakeGroup {
        fn pin(&self, pid: u32, kill: bool) -> io::Result<Option<Box<dyn Pinned>>> {
            let Some(_job) = self.job.upgrade() else {
                return Ok(None);
            };
            if self.probe.held() {
                self.probe.held_calls.fetch_add(1, Ordering::SeqCst);
            }
            push(&self.calls, Call::Pin(pid, kill));
            let answer = self.answers.lock().unwrap().get(&(pid, kill)).cloned();
            match answer {
                None => Ok(None),
                Some(Answer::Ours(facts)) => Ok(Some(Box::new(FakePin::new(facts, &self.probe)))),
                Some(Answer::Denied) => Err(io::Error::from(io::ErrorKind::PermissionDenied)),
                Some(Answer::Panic) => panic!("imitated hold panic"),
            }
        }

        fn watch_births(
            &self,
            start: impl FnOnce(Arc<dyn Births>) -> io::Result<()>,
        ) -> io::Result<()> {
            let refused = *self.refuse_watch.lock().unwrap();
            if let Some(kind) = refused {
                return Err(io::Error::new(kind, "imitated missing group"));
            }
            let port = self
                .port
                .lock()
                .unwrap()
                .take()
                .expect("the port is created only once");
            push(&self.calls, Call::Port);
            let shared: Arc<dyn Births> = Arc::clone(&port) as Arc<dyn Births>;
            start(shared)?;
            push(&self.calls, Call::Attach);
            let attached = if self.attach_fails.load(Ordering::SeqCst) {
                Err(io::Error::other("imitated attach failure"))
            } else {
                Ok(())
            };
            drop(port);
            attached
        }

        fn unwatch_births(&self) -> io::Result<()> {
            push(&self.calls, Call::Unwatch);
            if self.job.strong_count() == 0 {
                Err(io::Error::new(GROUP_GONE, "imitated missing group"))
            } else if self.unwatch_fails.load(Ordering::SeqCst) {
                Err(io::Error::other("imitated detach failure"))
            } else {
                Ok(())
            }
        }

        fn is_gone(&self) -> bool {
            self.job.strong_count() == 0
        }

        fn retiring(&self) -> RetiringSignal {
            RetiringSignal::of(&self.retiring)
        }
    }

    // ── Pass ────────────────────────────────────────────────────────────────────────────

    /// A set of fake group · port · record · port acquisition. The listener thread runs one round per notification the test feeds, and the
    ///   test reads the state after seeing that
    /// thread enter the next take-out — the two never run overlapped.
    struct Rig {
        job: Option<Arc<()>>,
        group: Arc<FakeGroup>,
        recorder: Arc<Recorder>,
        probe: Arc<Probe>,
        port: Weak<FakePort>,
        watch: BirthWatch,
        feed: Sender<Feed>,
        waits: mpsc::Receiver<usize>,
        thread: Arc<Mutex<Option<JoinHandle<()>>>>,
        done_tx: Sender<()>,
        done: mpsc::Receiver<()>,
        lines: Arc<Mutex<Vec<Line>>>,
    }

    impl Rig {
        fn new() -> Self {
            let job = Arc::new(());
            let recorder = Arc::new(Recorder::new());
            let probe = Probe::new(&recorder);
            let calls = Calls::default();
            let (feed, fed) = mpsc::channel();
            let (waiting, waits) = mpsc::channel();
            let port = Arc::new(FakePort {
                feed: Mutex::new(fed),
                waiting,
                job: Arc::downgrade(&job),
                calls: Arc::clone(&calls),
            });
            let group = Arc::new(FakeGroup {
                job: Arc::downgrade(&job),
                retiring: Arc::default(),
                port: Mutex::new(Some(Arc::clone(&port))),
                answers: Mutex::default(),
                refuse_watch: Mutex::default(),
                attach_fails: AtomicBool::new(false),
                unwatch_fails: AtomicBool::new(false),
                probe: Arc::clone(&probe),
                calls,
            });
            let (done_tx, done) = mpsc::channel();
            Self {
                job: Some(job),
                group,
                recorder,
                probe,
                port: Arc::downgrade(&port),
                watch: BirthWatch::new(),
                feed,
                waits,
                thread: Arc::default(),
                done_tx,
                done,
                lines: Arc::default(),
            }
        }

        /// Start the listener thread as the test's thread — collect that thread's logs, and signal when the body ends.
        fn spawner(&self) -> impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()> {
            let calls = Arc::clone(&self.group.calls);
            let lines = Arc::clone(&self.lines);
            let slot = Arc::clone(&self.thread);
            let done = self.done_tx.clone();
            move |body| {
                push(&calls, Call::Spawn);
                let handle = thread::Builder::new().spawn(move || {
                    tracing::subscriber::with_default(Capture(lines), body);
                    let _ = done.send(());
                })?;
                *slot.lock().unwrap() = Some(handle);
                Ok(())
            }
        }

        fn failing_spawner(&self) -> impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()> {
            let calls = Arc::clone(&self.group.calls);
            move |body| {
                push(&calls, Call::Spawn);
                drop(body);
                Err(io::Error::other("imitated start failure"))
            }
        }

        fn ensure(
            &self,
            spawn: impl FnOnce(Box<dyn FnOnce() + Send>) -> io::Result<()>,
        ) -> Result<(), ()> {
            tracing::subscriber::with_default(Capture(Arc::clone(&self.lines)), || {
                self.watch.ensure_with(
                    &self.group,
                    &self.recorder,
                    &LogTag::new(None, ROOT),
                    spawn,
                    None,
                )
            })
        }

        /// Until it has acquired and the listener thread enters its first take-out.
        fn listening(&self) {
            assert_eq!(self.ensure(self.spawner()), Ok(()));
            self.wait_next();
        }

        /// Until the listener thread enters take-out — the handling of the previous notification is all done. Then give the Job's strong count.
        fn wait_next(&self) -> usize {
            self.waits
                .recv_timeout(PATIENCE)
                .expect("the listening thread did not come back to take")
        }

        fn feed(&self, event: PortEvent) -> usize {
            self.feed.send(Feed::Event(event)).expect("feed");
            self.wait_next()
        }

        /// Feed one take-out error, and wait for the thread to enter the next take-out without ending.
        fn fail_take(&self) {
            self.feed.send(Feed::Fail).expect("feed");
            self.wait_next();
        }

        fn feed_last(&self, feed: Feed) {
            self.feed.send(feed).expect("feed");
            self.ended();
        }

        fn ended(&self) {
            self.done
                .recv_timeout(PATIENCE)
                .expect("the listening thread did not end");
            let handle = self.thread.lock().unwrap().take();
            if let Some(handle) = handle {
                handle
                    .join()
                    .expect("the listening thread died with a panic");
            }
        }

        fn answer(&self, pid: u32, kill: bool, answer: Answer) {
            self.group
                .answers
                .lock()
                .unwrap()
                .insert((pid, kill), answer);
        }

        fn calls(&self) -> Vec<Call> {
            self.group.calls.lock().unwrap().clone()
        }

        fn pins(&self) -> Vec<Call> {
            self.calls()
                .into_iter()
                .filter(|call| matches!(call, Call::Pin(..)))
                .collect()
        }

        /// The path releases the Job — the group disappears.
        fn vanish(&mut self) {
            self.job = None;
        }

        fn retire(&self) {
            self.group.retiring.store(true, Ordering::Release);
        }

        fn count(&self, level: Level) -> usize {
            self.lines
                .lock()
                .unwrap()
                .iter()
                .filter(|(l, _)| *l == level)
                .count()
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            // If a listener thread is still running, make it end — remove the group and run one round.
            self.job = None;
            let _ = self.feed.send(Feed::Event(PortEvent::Timeout));
        }
    }

    // ── Birth record ─────────────────────────────────────────────────────────────────────

    #[test]
    fn a_record_takes_each_pid_create_pair_once_in_seq_order() {
        let recorder = Arc::new(Recorder::new());
        let probe = Probe::new(&recorder);
        assert_eq!(recorder.active(), 0);
        let (r, left) = recorder.start();
        assert_ne!(r, 0);
        assert!(left.is_empty());
        assert_eq!(recorder.active(), r);

        let first = recorded(&recorder, r, caught(10, 100, &probe));
        let second = recorded(&recorder, r, caught(10, 200, &probe));
        assert!(first < second);
        match recorder.admit(r, caught(10, 100, &probe)) {
            Admit::Known(again) => drop(again),
            _ => panic!("the same (pid, creation) went in twice"),
        }
        assert_eq!(probe.drops(), 1);

        let births = recorder.copy(r);
        let got: Vec<_> = births
            .iter()
            .map(|b| (b.pid, b.facts.create, b.seq))
            .collect();
        assert_eq!(got, [(10, 100, first), (10, 200, second)]);
        assert_eq!(
            (births[0].pid, births[0].seq, births[0].killable),
            (10, first, true)
        );
        assert_eq!(recorder.len(), 2);
        drop(births);
        assert_eq!(probe.held_drops(), 0);
    }

    /// Those over the cap are not put in and `full` is raised (only the first overflow is `first`). A new record lowers `full` and hands
    ///   back the remaining record,
    /// and when the receiver drops it — outside the lock — the handles close.
    #[test]
    fn a_full_record_refuses_past_the_cap_and_a_new_record_clears_it() {
        let recorder = Arc::new(Recorder::new());
        let probe = Probe::new(&recorder);
        let (r, _) = recorder.start();
        for pid in 0..BIRTH_MAX as u32 {
            recorded(&recorder, r, caught(pid, 1, &probe));
        }
        assert!(!recorder.full());
        for (pid, expect_first) in [(9_999, true), (9_998, false)] {
            match recorder.admit(r, caught(pid, 1, &probe)) {
                Admit::Full { caught, first } => {
                    assert_eq!(first, expect_first);
                    drop(caught);
                }
                _ => panic!("went in past the cap"),
            }
        }
        assert!(recorder.full());
        assert_eq!(recorder.len(), BIRTH_MAX);

        let (next, left) = recorder.start();
        assert_ne!(next, r);
        assert!(!recorder.full());
        assert_eq!(recorder.len(), 0);
        assert_eq!(left.len(), BIRTH_MAX);
        let before = probe.drops();
        drop(left);
        assert_eq!(probe.drops() - before, BIRTH_MAX);
        assert_eq!(probe.held_drops(), 0);
    }

    #[test]
    fn only_the_running_record_is_copied_stopped_or_admitted() {
        let recorder = Arc::new(Recorder::new());
        let probe = Probe::new(&recorder);
        let (old, _) = recorder.start();
        recorded(&recorder, old, caught(1, 1, &probe));
        let (r, left) = recorder.start();
        assert_eq!(left.len(), 1);
        drop(left);

        assert!(recorder.copy(old).is_empty());
        assert!(recorder.stop(old).is_empty());
        assert_eq!(recorder.active(), r);
        match recorder.admit(old, caught(2, 1, &probe)) {
            Admit::Stale(late) => drop(late),
            _ => panic!("went into a record that was off"),
        }
        recorded(&recorder, r, caught(3, 1, &probe));
        assert_eq!(recorder.copy(r).len(), 1);
        assert!(recorder.copy(0).is_empty());
        assert!(recorder.stop(0).is_empty());

        let stopped = recorder.stop(r);
        assert_eq!(stopped.len(), 1);
        assert_eq!(recorder.active(), 0);
        assert!(recorder.copy(r).is_empty());
        match recorder.admit(r, caught(4, 1, &probe)) {
            Admit::Stale(late) => drop(late),
            _ => panic!("went into a record that was turned off"),
        }
        drop(stopped);
        assert_eq!(probe.held_drops(), 0);
    }

    #[test]
    fn a_poisoned_record_lock_still_records() {
        let recorder = Arc::new(Recorder::new());
        let probe = Probe::new(&recorder);
        let poisoned = panic::catch_unwind(AssertUnwindSafe(|| {
            let _held = recorder.record_lock().lock();
            panic!("imitated poison");
        }));
        assert!(poisoned.is_err());
        assert!(recorder.record_lock().is_poisoned());

        let (r, _) = recorder.start();
        recorded(&recorder, r, caught(1, 1, &probe));
        assert_eq!(recorder.copy(r).len(), 1);
        assert_eq!(recorder.len(), 1);
        assert!(!recorder.full());
        assert_eq!(recorder.stop(r).len(), 1);
        assert_eq!(recorder.active(), 0);
    }

    // ── Listener thread ──────────────────────────────────────────────────────────────────

    /// Only joins while the record is on are held right away with kill access and put in — while it is off, it does not even hold; those
    ///   outside the group · exited ·
    /// other notifications are dropped. Holding is outside the record lock, and on entering take-out the Job is not held strongly.
    #[test]
    fn the_listener_pins_joined_members_with_the_kill_right_only_while_recording() {
        let rig = Rig::new();
        rig.answer(10, true, Answer::Ours(facts(5, 100)));
        rig.listening();

        assert_eq!(rig.feed(PortEvent::Joined(10)), 1);
        assert!(rig.pins().is_empty(), "held while off");

        let (r, _) = rig.recorder.start();
        for event in [
            PortEvent::Joined(10),
            PortEvent::Joined(11),
            PortEvent::Other,
            PortEvent::Timeout,
        ] {
            assert_eq!(
                rig.feed(event),
                1,
                "held the Job strongly when entering take"
            );
        }
        assert_eq!(rig.pins(), [Call::Pin(10, true), Call::Pin(11, true)]);
        let births = rig.recorder.copy(r);
        assert_eq!(births.len(), 1);
        let birth = &births[0];
        assert_eq!(
            (birth.pid, birth.killable, &birth.facts),
            (10, true, &facts(5, 100))
        );
        assert_eq!(rig.probe.held_calls(), 0);
        assert_eq!(rig.probe.held_drops(), 0);
    }

    /// If kill access is refused, hold again with query access only and put it in without the kill right — the sweep keeps it as a chain
    ///   link only. If even that cannot be held, drop it.
    #[test]
    fn a_member_refused_the_kill_right_is_recorded_without_it() {
        let rig = Rig::new();
        rig.answer(20, true, Answer::Denied);
        rig.answer(20, false, Answer::Ours(facts(5, 100)));
        rig.answer(21, true, Answer::Denied);
        rig.answer(21, false, Answer::Denied);
        rig.answer(22, true, Answer::Denied);
        rig.listening();
        let (r, _) = rig.recorder.start();
        for pid in [20, 21, 22] {
            rig.feed(PortEvent::Joined(pid));
        }

        assert_eq!(
            rig.pins(),
            [
                Call::Pin(20, true),
                Call::Pin(20, false),
                Call::Pin(21, true),
                Call::Pin(21, false),
                Call::Pin(22, true),
                Call::Pin(22, false),
            ]
        );
        let births = rig.recorder.copy(r);
        assert_eq!(births.len(), 1);
        assert_eq!((births[0].pid, births[0].killable), (20, false));
    }

    #[test]
    fn the_listener_releases_the_record_and_ends_once_the_group_is_gone() {
        let mut rig = Rig::new();
        rig.answer(10, true, Answer::Ours(facts(5, 100)));
        rig.listening();
        rig.recorder.start();
        rig.feed(PortEvent::Joined(10));
        assert_eq!(rig.recorder.len(), 1);

        rig.vanish();
        rig.feed_last(Feed::Event(PortEvent::Timeout));
        assert_eq!(rig.recorder.active(), 0);
        assert_eq!(rig.recorder.len(), 0);
        assert_eq!(rig.probe.drops(), 1);
        assert_eq!(rig.probe.held_drops(), 0);
        assert!(!rig.calls().contains(&Call::Unwatch));
        assert!(
            rig.port.upgrade().is_none(),
            "the ended thread is holding the port"
        );
        assert!(!rig.recorder.port_failed());
        assert_eq!(rig.ensure(rig.spawner()), Ok(()));
        assert_eq!(rig.count(Level::WARN) + rig.count(Level::ERROR), 0);
    }

    #[test]
    fn a_retiring_group_is_detached_before_the_port_is_let_go() {
        let rig = Rig::new();
        rig.answer(10, true, Answer::Ours(facts(5, 100)));
        rig.listening();
        rig.recorder.start();
        rig.feed(PortEvent::Joined(10));

        rig.retire();
        rig.feed_last(Feed::Event(PortEvent::Timeout));
        assert_eq!(rig.recorder.active(), 0);
        assert_eq!(rig.probe.drops(), 1);
        assert!(rig.calls().ends_with(&[Call::Unwatch, Call::PortDrop]));
        assert!(!rig.recorder.port_failed());
    }

    #[test]
    fn a_failed_take_latches_the_port_stops_the_record_and_detaches() {
        let rig = Rig::new();
        rig.answer(10, true, Answer::Ours(facts(5, 100)));
        rig.listening();
        rig.recorder.start();
        rig.feed(PortEvent::Joined(10));

        rig.feed_last(Feed::Fail);
        assert!(rig.recorder.port_failed());
        assert_eq!(rig.recorder.active(), 0);
        assert_eq!(rig.probe.drops(), 1);
        assert_eq!(rig.probe.held_drops(), 0);
        assert!(rig.calls().ends_with(&[Call::Unwatch, Call::PortDrop]));
        assert_eq!(rig.count(Level::WARN), 1);
        assert_eq!(rig.count(Level::ERROR), 0);

        assert_eq!(rig.ensure(rig.spawner()), Err(()));
        let ports = rig.calls().iter().filter(|c| **c == Call::Port).count();
        assert_eq!(ports, 1, "created the port twice");
    }

    /// If even detaching fails in the failure mode, it does not end and only takes out and discards (it does not put into a record turned
    ///   on later either) — it ends when the group
    /// disappears.
    #[test]
    fn a_failed_detach_drains_without_recording_until_the_group_is_gone() {
        let mut rig = Rig::new();
        rig.group.unwatch_fails.store(true, Ordering::SeqCst);
        rig.answer(10, true, Answer::Ours(facts(5, 100)));
        rig.listening();
        rig.recorder.start();

        rig.fail_take();
        assert!(rig.recorder.port_failed());
        assert_eq!(rig.recorder.active(), 0);

        let (r, _) = rig.recorder.start();
        rig.feed(PortEvent::Joined(10));
        assert!(rig.pins().is_empty(), "held while only draining");
        assert_eq!(rig.recorder.len(), 0);
        assert_eq!(rig.recorder.active(), r);

        rig.vanish();
        rig.feed_last(Feed::Event(PortEvent::Timeout));
        assert_eq!(rig.recorder.active(), 0);
        let unwatches = rig.calls().iter().filter(|c| **c == Call::Unwatch).count();
        assert_eq!(unwatches, 1);
        assert!(rig.port.upgrade().is_none());
        assert_eq!(rig.count(Level::WARN), 1);
    }

    #[test]
    fn a_panicking_round_latches_the_port_like_a_failed_take() {
        let rig = Rig::new();
        rig.answer(10, true, Answer::Panic);
        rig.listening();
        rig.recorder.start();

        rig.feed_last(Feed::Event(PortEvent::Joined(10)));
        assert!(rig.recorder.port_failed());
        assert_eq!(rig.recorder.active(), 0);
        assert!(rig.calls().ends_with(&[Call::Unwatch, Call::PortDrop]));
        assert_eq!(rig.count(Level::ERROR), 1);
        assert_eq!(rig.count(Level::WARN), 0);
    }

    #[test]
    fn a_lost_attached_sender_keeps_the_listener_running() {
        let mut rig = Rig::new();
        rig.answer(10, true, Answer::Ours(facts(5, 100)));
        let port = rig.group.port.lock().unwrap().take().expect("port");
        let (attached_tx, attached) = mpsc::sync_channel::<bool>(1);
        drop(attached_tx);
        let listener = Listener {
            port,
            attached,
            group: Arc::clone(&rig.group),
            recorder: Arc::clone(&rig.recorder),
            tag: LogTag::new(None, ROOT),
            on_recorded: None,
        };
        (rig.spawner())(Box::new(move || listen(listener))).expect("start");
        rig.wait_next();

        let (r, _) = rig.recorder.start();
        rig.feed(PortEvent::Joined(10));
        assert_eq!(rig.recorder.copy(r).len(), 1);

        rig.vanish();
        rig.feed_last(Feed::Event(PortEvent::Timeout));
        assert_eq!(rig.recorder.active(), 0);
    }

    // ── Port acquisition ─────────────────────────────────────────────────────────────────

    #[test]
    fn the_port_comes_first_then_the_listener_then_the_attach() {
        let rig = Rig::new();
        assert_eq!(rig.ensure(rig.spawner()), Ok(()));
        rig.wait_next();
        assert_eq!(rig.calls(), [Call::Port, Call::Spawn, Call::Attach]);

        assert_eq!(rig.ensure(rig.spawner()), Ok(()));
        assert_eq!(rig.calls(), [Call::Port, Call::Spawn, Call::Attach]);
        assert!(!rig.recorder.port_failed());
        assert_eq!(rig.count(Level::WARN), 0);
    }

    #[test]
    fn a_listener_that_fails_to_start_is_never_attached_and_latches() {
        let rig = Rig::new();
        assert_eq!(rig.ensure(rig.failing_spawner()), Err(()));
        assert_eq!(rig.calls(), [Call::Port, Call::Spawn, Call::PortDrop]);
        assert!(rig.recorder.port_failed());
        assert_eq!(rig.count(Level::WARN), 1);

        assert_eq!(rig.ensure(rig.spawner()), Err(()));
        assert_eq!(rig.calls(), [Call::Port, Call::Spawn, Call::PortDrop]);
    }

    #[test]
    fn a_failed_attach_latches_and_the_listener_ends_without_detaching() {
        let rig = Rig::new();
        rig.group.attach_fails.store(true, Ordering::SeqCst);
        assert_eq!(rig.ensure(rig.spawner()), Err(()));
        rig.ended();

        assert!(
            rig.waits.try_recv().is_err(),
            "took from a port that was not attached"
        );
        assert_eq!(
            rig.calls(),
            [Call::Port, Call::Spawn, Call::Attach, Call::PortDrop]
        );
        assert!(rig.recorder.port_failed());
        assert_eq!(rig.count(Level::WARN), 1);
    }

    #[test]
    fn a_missing_group_fails_the_episode_without_latching() {
        for kind in [GROUP_GONE, io::ErrorKind::Unsupported] {
            let rig = Rig::new();
            *rig.group.refuse_watch.lock().unwrap() = Some(kind);
            assert_eq!(rig.ensure(rig.spawner()), Err(()), "{kind:?}");
            assert!(rig.calls().is_empty(), "{kind:?}: {:?}", rig.calls());
            assert!(!rig.recorder.port_failed(), "{kind:?}");
            assert_eq!(rig.count(Level::WARN), 0, "{kind:?}");
        }
    }

    // ── Real processes (Windows) ───────────────────────────────────────────────────────────

    #[cfg(windows)]
    #[test]
    fn a_birth_in_the_job_is_recorded_with_its_facts_through_the_real_port() {
        use crate::transport::process_group::tests::new_group;
        use engram_dashboard_platform::testing::{open_gate, spawn_gated_cmd, wait_until};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let (job, group) = new_group();
        let group = Arc::new(group);
        let mut x = spawn_gated_cmd("ping -n 30 127.0.0.1", CREATE_NO_WINDOW);
        job.adopt(x.id()).expect("adopt into Job");
        let recorder = Arc::new(Recorder::new());
        let watch = BirthWatch::new();
        assert_eq!(
            watch.ensure_with(
                &group,
                &recorder,
                &LogTag::new(None, x.id()),
                |body| thread::Builder::new()
                    .name("test-births".into())
                    .spawn(body)
                    .map(drop),
                None,
            ),
            Ok(())
        );
        let (r, _) = recorder.start();
        open_gate(&mut x);

        let ping = wait_until("recorded ping", || {
            recorder
                .copy(r)
                .into_iter()
                .find(|b| b.facts.image.to_ascii_lowercase().ends_with("\\ping.exe"))
        });
        assert_eq!(ping.facts.ppid, x.id(), "parent: {:?}", ping.facts);
        assert_ne!(ping.facts.create, 0);
        assert!(
            ping.facts.cmdline.contains("ping"),
            "command line: {:?}",
            ping.facts
        );
        assert!(ping.killable);
        assert!(!ping.pin.exited().expect("exited?"));
        drop(ping);
        drop(recorder.stop(r));

        job.terminate(1).expect("end the Job");
        let _ = x.wait();
        // Turn the record on **before** releasing the Job — the listener thread turns off only the record that was on when it saw the
        //   group disappear. If it is turned on after releasing,
        // a thread that woke in between may end without a record on, and nobody is left to turn off a record turned on later.
        let (after, _) = recorder.start();
        drop(job);
        wait_until(
            "a record the listening thread turned off because the group disappeared",
            || (recorder.active() != after).then_some(()),
        );
        assert_eq!(recorder.active(), 0);
        assert!(!recorder.port_failed());
    }
}

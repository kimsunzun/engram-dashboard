//! The one stop path — [`DaemonClient::stop_daemon_blocking`] (TRD S21 trd-3-2-u5 §3-3). Tray 「Stop daemon」 and app exit run it; the band has no stop button (ADR-0356), and no agent path does (ADR-0451 — the bus has no daemon stop). The wire half is `link::stop`.
//! - One flight per client (R2): a stop while one runs joins it and gets its outcome; the first caller's plan rules. A [`StopPlan::Exit`] joiner waits only its own bound.
//! - One absolute clock (R13): every deadline is measured from flight start (the instant the starting caller asked — the blocking wrapper takes it before its spawn) on the client's one clock, the `daemon.json` read and its retries included. [`StopPlan::User`] = 10 s graceful + 3 s margin, [`StopPlan::Exit`] = 3 s + 1 s.
//! - Order (R1): target resolved once (the kill uses this identity, never a re-read) → the stop client → "gone" polled → the identity-checked kill (at once when nothing was sent, at the graceful deadline when it was; never without a start time; `Exit` on Windows only — ADR-0445) → the attach-only re-add fired, not awaited (not for `Exit`).
//! - A stop dial refused for the listener's OS account (ADR-0395 — another account's, or one whose account could not be read) ends the flight there: nothing sent, nothing killed (`no_target` · `account_refused`). The record that named it can be another account's forgery, and its pid is not ours to end.
//! - An `Exit` joiner of a running `User` flight kills that flight's identity at its own graceful bound (Windows, same checks), so Quit ends within its 4 s.
//! - The supervisor owns the flight's `Stopping` (`super::op` — ADR-0444): set when the flight starts, whatever its origin, and ended on every end — outcome, expiry, task failure — with the end's outcome and the identity resolved at flight start; dropped with the supervisor (runtime shutdown) it clears with no end.
//! - The shell's link is left alone (user decision 2026-11-10): it stays open through the flight so the daemon's own shutdown broadcasts (agents exiting, the emptied agent list) reach the frontend; when the daemon exits the link sees a normal disconnect and reconnects as always, its first failed reconnect showing band ①. Do not close it at flight start — those broadcasts would be lost and the agent tree keep showing running agents. Accepted: a redial during the flight may reach the exiting daemon, and an attach or tray 「Start daemon」 during the flight is not held back (a failed redial just shows ①).
//! - The re-add is for a link parked by a terminal refusal (band ② — a version refusal never redials): without it ② would stay after the old daemon is gone. With a live link it does nothing; with no daemon it fails and the link keeps retrying in the background (U4 — no "intended stop" latch).
//! - Expiry (R19): a timer outside the flight task aborts it at the flight deadline. Every side effect (dial · `StopDaemon` · kill) checks that deadline first, a still-running `daemon.json` read is discarded, and the supervisor fires the re-add. Joiners and the blocking wrapper get `Timeout`, never a dropped sender.
//! - Outcome (R1 step 6): gone without a kill → `Closed`; gone after a kill (whatever the kill call returned) → `Killed`; alive or unknown at the end → `Timeout`; nothing to stop → `NoTarget`. An unreadable process ("unknown") is never reported as gone.
//! - A stop sets no band (user decision 2026-11-09): only routing does, from the link's own answers.
// ADR-0021 · ADR-0026 · ADR-0343 · ADR-0344

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use engram_dashboard_platform::process::{Presence, ProcessIdentity};
use engram_dashboard_transport::ws::WsDialer;
use engram_dashboard_transport::{with_deadline, Clock, Dialer};
use tokio::runtime::Handle;
use tokio::sync::watch;

use super::connection::LinkControl;
use super::link::account::{AccountCheckedDialer, AccountRefusalRecord, Accounts, OsAccounts};
use super::link::stop::{
    resolve_stop_target, send_stop, DaemonFileReader, RecordReader, Resolved, StopDial, StopSend,
    StopTarget,
};
use super::op::{DaemonOps, Stopping};
use super::{DaemonClient, CLIENT_THREAD_NAME, DAEMON_MESSAGE_MAX_BYTES};
use crate::discovery::{PidLiveness, RealLiveness};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopPlan {
    /// The person asked (tray 「Stop daemon」): 10 s graceful, then the identity-checked kill.
    User,
    /// The app exits (ADR-0026): 3 s, then on Windows the identity-checked kill (ADR-0445); unix never kills. The app exits whatever the outcome.
    Exit,
}

impl StopPlan {
    // ADR-0343 d3 · TRD S21 trd-3-2-u5 D7: 10 s graceful like `docker stop` / supervisord `stopwaitsecs`.
    fn grace(self) -> Duration {
        match self {
            StopPlan::User => Duration::from_secs(10),
            StopPlan::Exit => Duration::from_secs(3),
        }
    }

    fn margin(self) -> Duration {
        match self {
            StopPlan::User => Duration::from_secs(3),
            StopPlan::Exit => Duration::from_secs(1),
        }
    }

    pub fn flight_bound(self) -> Duration {
        self.grace() + self.margin()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOrigin {
    Tray,
    AppExit,
}

/// How a stop ended: `Closed` — the daemon exited after the stop request · `Killed` — it
/// was killed after an identity check (the request could not be sent, or it did not exit in time) · `Timeout` — it may still run (no identity, never
/// killed, or the flight deadline passed; see the reason) · `NoTarget` — there was no daemon this app may stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    Closed,
    Killed,
    Timeout,
    NoTarget,
}

/// Why a stop ended `no_target` or `timeout` — logged with the flight's end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    NoRecord,
    RecordUnreadable,
    RecordBroken,
    RecordBusy,
    DeadPid,
    NewerDaemon,
    /// `timeout`: the daemon did not stop and its record has no start time, so it is not killed (TRD R1).
    NoIdentity,
    /// `timeout`: the daemon was not seen gone (still running or unreadable) and was not (or could not be) ended: app exit on unix never kills, or it outlived the kill.
    StillRunning,
    FlightExpired,
    StopFailed,
    /// `no_target`: the recorded daemon's listener runs under another OS account, or its account could not be verified — nothing was sent
    /// and nothing killed (ADR-0395).
    AccountRefused,
}

/// How one flight ended — `reason` is `None` where the outcome says it all (`closed` · `killed`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StopResult {
    pub outcome: StopOutcome,
    pub reason: Option<StopReason>,
}

impl StopResult {
    fn closed() -> Self {
        Self {
            outcome: StopOutcome::Closed,
            reason: None,
        }
    }

    fn timeout(reason: StopReason) -> Self {
        Self {
            outcome: StopOutcome::Timeout,
            reason: Some(reason),
        }
    }
}

/// ADR-0012
pub trait TargetProcess: Send + Sync {
    fn presence(&self, pid: u32, start_time: u64) -> Presence;
    fn terminate_if_same(&self, pid: u32, start_time: u64) -> std::io::Result<bool>;
}

pub struct OsProcess;

impl TargetProcess for OsProcess {
    fn presence(&self, pid: u32, start_time: u64) -> Presence {
        engram_dashboard_platform::process::presence(pid, start_time)
    }

    fn terminate_if_same(&self, pid: u32, start_time: u64) -> std::io::Result<bool> {
        engram_dashboard_platform::process::terminate_if_same(pid, start_time)
    }
}

/// Everything a stop flight touches outside memory. No clock: a client's flight runs on the client's one clock, its link's (`Stopper`).
#[derive(Clone)]
pub struct StopPorts {
    pub reader: Arc<dyn RecordReader>,
    pub liveness: Arc<dyn PidLiveness + Send + Sync>,
    pub process: Arc<dyn TargetProcess>,
    pub dialer: Arc<dyn Dialer>,
    /// Where `dialer` records a refusal of the listener's OS account (`account::AccountCheckedDialer`) — read after a dial that sent
    ///   nothing, so such a dial ends the flight without a kill (ADR-0395). A dialer that checks no account never writes it.
    pub account_refusals: Arc<AccountRefusalRecord>,
}

impl StopPorts {
    /// The local daemon of `data_dir`. The dial checks the listener's OS account before the stop handshake sends the token (ADR-0395).
    pub fn local(data_dir: &Path) -> Self {
        Self::local_with(data_dir, Arc::new(OsAccounts))
    }

    /// [`Self::local`] with the account seam given — the tests name another account for a real listener.
    fn local_with(data_dir: &Path, accounts: Arc<dyn Accounts>) -> Self {
        let account_refusals = Arc::new(AccountRefusalRecord::default());
        Self {
            reader: Arc::new(DaemonFileReader::new(data_dir)),
            liveness: Arc::new(RealLiveness),
            process: Arc::new(OsProcess),
            dialer: Arc::new(AccountCheckedDialer::new(
                Arc::new(WsDialer::new(DAEMON_MESSAGE_MAX_BYTES)),
                accounts,
                account_refusals.clone(),
            )),
            account_refusals,
        }
    }
}

const BUSY_READS: u32 = 5;
const BUSY_GAP: Duration = Duration::from_millis(100);
const DIAL_RESERVE: Duration = Duration::from_millis(500);
const GONE_POLL: Duration = Duration::from_millis(100);

// ADR-0445 decision 4 step 3: `Exit` kills a daemon that did not stop only where a kill provably ends its agents too — elsewhere
//   it keeps "Exit never kills" until a real-process test pins it. The OS fact lives in the platform crate (ADR-0266).
const EXIT_KILLS: bool = engram_dashboard_platform::group::OWNER_KILL_ENDS_MEMBERS;

/// One stop flight without single-flight bookkeeping: steps 2–6 of R1 against `ports`, every deadline measured from `started` (the flight's start on `clock`). `resolved` gets the target's identity as soon as it is resolved (the flight's end and an `Exit` joiner's kill read it). The caller owns the re-add and expiry (`Stopper::stop`, behind [`DaemonClient::stop_daemon_blocking`]); a real-daemon test drives this directly (`tests/stop_smoke.rs`).
pub async fn stop_flight(
    ports: &StopPorts,
    clock: &Arc<dyn Clock>,
    plan: StopPlan,
    started: Instant,
    resolved: &OnceLock<ProcessIdentity>,
) -> StopResult {
    let graceful = started + plan.grace();
    let deadline = graceful + plan.margin();
    let target = match resolve(ports, clock.as_ref(), deadline).await {
        Ok(target) => target,
        Err(why) => {
            return StopResult {
                outcome: StopOutcome::NoTarget,
                reason: Some(why),
            }
        }
    };
    // A refusal left by an earlier flight's dial must not end this one.
    let _ = ports.account_refusals.take();
    let identity = ProcessIdentity {
        pid: target.pid,
        start_time: target.start_time,
    };
    let _ = resolved.set(identity);
    let presence = match dial(ports, clock, &target, graceful, deadline).await {
        // Finish as soon as it is gone; the kill waits for the graceful deadline.
        StopSend::Sent { .. } => wait_gone(ports, clock.as_ref(), identity, graceful).await,
        StopSend::NothingSent => {
            // ADR-0395: the listener is not this account's (or unverifiable) — not ours to stop, and never killed.
            if let Some(refusal) = ports.account_refusals.take() {
                tracing::warn!(
                    pid = target.pid,
                    ?refusal,
                    "stop: the daemon's listener is not this account's — nothing sent, nothing killed"
                );
                return StopResult {
                    outcome: StopOutcome::NoTarget,
                    reason: Some(StopReason::AccountRefused),
                };
            }
            // Nothing graceful is in progress — no reason to wait.
            ports.process.presence(target.pid, target.start_time)
        }
    };
    if presence == Presence::Gone {
        tracing::info!(pid = target.pid, "the daemon stopped");
        return StopResult::closed();
    }
    if plan == StopPlan::Exit && !EXIT_KILLS {
        tracing::info!(
            pid = target.pid,
            ?presence,
            "app exit: the daemon is still up — not killing"
        );
        return StopResult::timeout(StopReason::StillRunning);
    }
    kill(ports, clock.as_ref(), identity, deadline).await
}

async fn resolve(
    ports: &StopPorts,
    clock: &dyn Clock,
    deadline: Instant,
) -> Result<StopTarget, StopReason> {
    for read in 1..=BUSY_READS {
        let (reader, liveness) = (ports.reader.clone(), ports.liveness.clone());
        let resolved = tokio::task::spawn_blocking(move || {
            resolve_stop_target(reader.as_ref(), liveness.as_ref())
        })
        .await;
        match resolved {
            Ok(Resolved::Target(target)) => return Ok(target),
            Ok(Resolved::NoTarget(reason, why)) => {
                tracing::info!(%why, ?reason, "no daemon to stop");
                return Err(reason);
            }
            Ok(Resolved::Busy) => {}
            Err(e) => {
                tracing::warn!(error = %e, "reading the daemon record failed — no daemon to stop");
                return Err(StopReason::RecordUnreadable);
            }
        }
        if read == BUSY_READS || clock.now() + BUSY_GAP >= deadline {
            break;
        }
        clock.sleep(BUSY_GAP).await;
    }
    tracing::warn!("the daemon record stayed held by another process — no daemon to stop");
    Err(StopReason::RecordBusy)
}

/// The stop client's one dial, bounded by the graceful time left minus [`DIAL_RESERVE`] (R13). No time left = nothing sent — the graceful deadline precedes the flight deadline, so this is also the dial's flight-deadline gate.
async fn dial(
    ports: &StopPorts,
    clock: &Arc<dyn Clock>,
    target: &StopTarget,
    graceful: Instant,
    deadline: Instant,
) -> StopSend {
    let dial_bound = graceful
        .saturating_duration_since(clock.now())
        .saturating_sub(DIAL_RESERVE);
    if dial_bound.is_zero() {
        tracing::warn!(
            pid = target.pid,
            "no time left to dial the daemon — nothing sent"
        );
        return StopSend::NothingSent;
    }
    send_stop(
        ports.dialer.clone(),
        clock.clone(),
        target,
        StopDial {
            dial_bound,
            read_until: graceful,
            notify_before: deadline,
        },
    )
    .await
}

async fn wait_gone(
    ports: &StopPorts,
    clock: &dyn Clock,
    target: ProcessIdentity,
    until: Instant,
) -> Presence {
    loop {
        let presence = ports.process.presence(target.pid, target.start_time);
        let left = until.saturating_duration_since(clock.now());
        if presence == Presence::Gone || left.is_zero() {
            return presence;
        }
        clock.sleep(left.min(GONE_POLL)).await;
    }
}

async fn kill(
    ports: &StopPorts,
    clock: &dyn Clock,
    target: ProcessIdentity,
    deadline: Instant,
) -> StopResult {
    if target.start_time == 0 {
        tracing::warn!(
            pid = target.pid,
            reason = "no_identity",
            "the daemon did not stop and its record has no start time — not killing"
        );
        return StopResult::timeout(StopReason::NoIdentity);
    }
    if clock.now() >= deadline {
        tracing::warn!(pid = target.pid, "the flight deadline passed — not killing");
        return StopResult::timeout(StopReason::FlightExpired);
    }
    match ports
        .process
        .terminate_if_same(target.pid, target.start_time)
    {
        Ok(true) => tracing::warn!(pid = target.pid, "the daemon did not stop — terminated it"),
        Ok(false) => tracing::info!(
            pid = target.pid,
            "the daemon was no longer that process at the kill"
        ),
        Err(e) => tracing::warn!(pid = target.pid, error = %e, "terminating the daemon failed"),
    }
    match wait_gone(ports, clock, target, deadline).await {
        Presence::Gone => StopResult {
            outcome: StopOutcome::Killed,
            reason: None,
        },
        presence => {
            tracing::warn!(
                pid = target.pid,
                ?presence,
                "the daemon is still up after the kill"
            );
            StopResult::timeout(StopReason::StillRunning)
        }
    }
}

#[cfg(test)]
#[derive(Default)]
pub(crate) struct TestHook(Mutex<Option<Box<dyn FnOnce() + Send>>>);

#[cfg(test)]
impl TestHook {
    pub(crate) fn arm(&self, step: impl FnOnce() + Send + 'static) {
        *sync::lock(&self.0) = Some(Box::new(step));
    }

    fn fire(&self) {
        // Run outside the lock.
        let step = sync::lock(&self.0).take();
        if let Some(step) = step {
            step();
        }
    }
}

pub(crate) struct Stopper {
    rt: Handle,
    ports: StopPorts,
    link: LinkControl,
    clock: Arc<dyn Clock>,
    flight: Mutex<Option<Flight>>,
    next_flight: AtomicU64,
    /// Shared with the start side — the supervisor writes `Stopping` and each flight's end.
    ops: Arc<DaemonOps>,
    #[cfg(test)]
    pub(crate) blocking_start_taken: TestHook,
}

struct Flight {
    id: u64,
    outcome: watch::Receiver<Option<StopResult>>,
    /// The flight's target as resolved at its start — what an `Exit` joiner kills.
    target: Arc<OnceLock<ProcessIdentity>>,
}

impl Stopper {
    pub(crate) fn new(
        rt: Handle,
        ports: StopPorts,
        link: LinkControl,
        clock: Arc<dyn Clock>,
        ops: Arc<DaemonOps>,
    ) -> Arc<Self> {
        Arc::new(Self {
            rt,
            ports,
            link,
            clock,
            flight: Mutex::new(None),
            next_flight: AtomicU64::new(0),
            ops,
            #[cfg(test)]
            blocking_start_taken: TestHook::default(),
        })
    }

    pub(crate) fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    /// Joins the flight in progress or starts one, then waits for its end (an `Exit` joiner at most its own bound). `started` = when the caller asked, on [`Self::clock`]: a flight this call starts measures its deadlines from it, and an `Exit` joiner its own bound. With no flight to join and its bound already over, it starts nothing and returns `Timeout`.
    pub(crate) async fn stop(
        self: &Arc<Self>,
        plan: StopPlan,
        origin: StopOrigin,
        started: Instant,
    ) -> StopResult {
        let (mut outcome, joined) = self.join_or_start(plan, origin, started);
        let gave_up = || StopResult::timeout(StopReason::FlightExpired);
        let wait = async move {
            loop {
                if let Some(done) = *outcome.borrow_and_update() {
                    return done;
                }
                if outcome.changed().await.is_err() {
                    return gave_up();
                }
            }
        };
        match joined {
            Some(target) if plan == StopPlan::Exit => {
                self.join_on_exit(started, target, wait).await
            }
            _ => wait.await,
        }
    }

    /// An `Exit` joiner's wait: the joined flight's end until its own graceful bound, then on Windows the identity-checked kill of
    ///   the joined flight's target (none resolved yet → no kill) and the wait for it to be gone until its own flight bound.
    // ADR-0445 decision 4 step 3: the kill comes at the graceful bound so it lands inside Quit's 4 s.
    async fn join_on_exit(
        &self,
        started: Instant,
        target: Arc<OnceLock<ProcessIdentity>>,
        wait: impl std::future::Future<Output = StopResult>,
    ) -> StopResult {
        let plan = StopPlan::Exit;
        let clock = self.clock().as_ref();
        let graceful = started + plan.grace();
        let deadline = started + plan.flight_bound();
        let mut wait = std::pin::pin!(wait);
        if EXIT_KILLS {
            let left = graceful.saturating_duration_since(clock.now());
            if let Ok(done) = with_deadline(clock, left, wait.as_mut()).await {
                return done;
            }
            match target.get() {
                Some(&identity) => {
                    tracing::info!(
                        pid = identity.pid,
                        "app exit: the joined daemon stop is still running — ending the daemon"
                    );
                    return kill(&self.ports, clock, identity, deadline).await;
                }
                None => tracing::info!(
                    "app exit: the joined daemon stop has resolved no daemon — not killing"
                ),
            }
        }
        let left = deadline.saturating_duration_since(clock.now());
        with_deadline(clock, left, wait).await.unwrap_or_else(|_| {
            tracing::info!("app exit: stopped waiting for the daemon stop in flight");
            StopResult::timeout(StopReason::FlightExpired)
        })
    }

    /// The outcome watch of the flight this call joined or started, and the joined flight's target (`None` = started, or nothing
    ///   started — past its bound).
    fn join_or_start(
        self: &Arc<Self>,
        plan: StopPlan,
        origin: StopOrigin,
        started: Instant,
    ) -> (
        watch::Receiver<Option<StopResult>>,
        Option<Arc<OnceLock<ProcessIdentity>>>,
    ) {
        let mut slot = sync::lock(&self.flight);
        if let Some(flight) = slot.as_ref() {
            tracing::info!(
                ?origin,
                ?plan,
                flight = flight.id,
                "a daemon stop is in flight — joining it"
            );
            return (flight.outcome.clone(), Some(flight.target.clone()));
        }
        let deadline = started + plan.flight_bound();
        if self.clock().now() >= deadline {
            // The caller's task ran only after its whole bound (a stalled runtime) — its wait is over, so nothing starts, not even the re-add.
            tracing::warn!(
                ?origin,
                ?plan,
                "the daemon stop request is past its flight deadline — not stopping"
            );
            let end = StopResult::timeout(StopReason::FlightExpired);
            return (watch::channel(Some(end)).1, None);
        }
        let id = self.next_flight.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = watch::channel(None);
        let target = Arc::new(OnceLock::new());
        *slot = Some(Flight {
            id,
            outcome: rx.clone(),
            target: target.clone(),
        });
        // ADR-0444: under the flight lock, so `Stopping` shows before any caller can see this flight to join.
        let stopping = self.ops.stopping();
        drop(slot);
        tracing::info!(?origin, ?plan, flight = id, "stopping the daemon");
        let me = self.clone();
        self.rt.spawn(async move {
            me.supervise(id, plan, started, deadline, target, stopping, tx)
                .await
        });
        (rx, None)
    }

    #[allow(clippy::too_many_arguments)]
    async fn supervise(
        self: Arc<Self>,
        id: u64,
        plan: StopPlan,
        started: Instant,
        deadline: Instant,
        target: Arc<OnceLock<ProcessIdentity>>,
        stopping: Stopping,
        outcome: watch::Sender<Option<StopResult>>,
    ) {
        let (ports, clock, resolved) = (self.ports.clone(), self.clock().clone(), target.clone());
        let mut flight = self
            .rt
            .spawn(async move { stop_flight(&ports, &clock, plan, started, &resolved).await });
        let expiry = self
            .clock()
            .sleep(deadline.saturating_duration_since(self.clock().now()));
        let done = tokio::select! {
            biased;
            joined = &mut flight => joined.unwrap_or_else(|e| {
                tracing::warn!(flight = id, error = %e, "the daemon stop task failed");
                StopResult::timeout(StopReason::StopFailed)
            }),
            () = expiry => {
                flight.abort();
                tracing::warn!(flight = id, "the daemon stop passed its flight deadline — abandoned");
                StopResult::timeout(StopReason::FlightExpired)
            }
        };
        if plan != StopPlan::Exit {
            self.link.reattach();
        }
        {
            let mut slot = sync::lock(&self.flight);
            if slot.as_ref().is_some_and(|flight| flight.id == id) {
                *slot = None;
            }
        }
        tracing::info!(flight = id, ?plan, outcome = ?done.outcome, reason = ?done.reason, "daemon stop finished");
        stopping.end(done.outcome, target.get().copied());
        let _ = outcome.send(Some(done));
    }
}

impl DaemonClient {
    /// The stop for its callers, all off the async runtimes (tray worker · tray Quit on the main thread): runs the flight on the client's runtime and waits until the plan's flight deadline (R5); the re-add is fired, never awaited. The flight start is taken here before the spawn and the wait ends at the deadline measured from it — a slow spawn eats the flight's time, never extends the wait. Never call it on a client runtime thread: the flight runs there and a blocked worker could stall the flight it waits for.
    pub fn stop_daemon_blocking(&self, plan: StopPlan, origin: StopOrigin) -> StopOutcome {
        debug_assert_ne!(
            std::thread::current().name(),
            Some(CLIENT_THREAD_NAME),
            "stop_daemon_blocking on the daemon client's own runtime"
        );
        let (tx, rx) = std::sync::mpsc::channel();
        let stopper = self.stopper.clone();
        let started = stopper.clock().now();
        let deadline = started + plan.flight_bound();
        #[cfg(test)]
        stopper.blocking_start_taken.fire();
        self.rt.spawn(async move {
            let _ = tx.send(stopper.stop(plan, origin, started).await.outcome);
        });
        let left = deadline.saturating_duration_since(self.stopper.clock().now());
        rx.recv_timeout(left).unwrap_or_else(|e| {
            tracing::warn!(?plan, error = %e, "stopped waiting for the daemon stop");
            StopOutcome::Timeout
        })
    }

    pub fn ensure_in_background(self: &Arc<Self>) {
        let client = self.clone();
        self.rt.spawn(async move {
            if let Err(e) = client.ensure().await {
                tracing::info!(error = %e, "attaching to the daemon did not succeed — the link retries in the background");
            }
        });
    }
}

#[cfg(test)]
pub(crate) fn inert_ports(dialer: Arc<dyn Dialer>) -> StopPorts {
    use super::link::stop::RecordRead;

    struct NoRecord;
    impl RecordReader for NoRecord {
        fn read(&self) -> RecordRead {
            RecordRead::Absent
        }
        fn read_token(&self) -> Option<engram_dashboard_protocol::Secret> {
            None
        }
    }
    struct NeverDead;
    impl PidLiveness for NeverDead {
        fn is_dead(&self, _pid: u32, _start_time: u64) -> bool {
            false
        }
    }
    struct NoProcess;
    impl TargetProcess for NoProcess {
        fn presence(&self, _pid: u32, _start_time: u64) -> Presence {
            Presence::Unknown
        }
        fn terminate_if_same(&self, _pid: u32, _start_time: u64) -> std::io::Result<bool> {
            Err(std::io::ErrorKind::Unsupported.into())
        }
    }
    StopPorts {
        reader: Arc::new(NoRecord),
        liveness: Arc::new(NeverDead),
        process: Arc::new(NoProcess),
        dialer,
        account_refusals: Arc::default(),
    }
}

#[cfg(test)]
mod tests;

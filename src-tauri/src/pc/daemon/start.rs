//! The one daemon start (ADR-0442) and its launch admission (ADR-0445).
//! - Every start goes through [`LocalDaemon::start`]: the launch start at app start (origin `Launch`), the tray item (`Tray`) and an
//!   explicit request — invoke `daemon_start`, which the band 「Reconnect」, the LLM `connection.reconnect` and cdp
//!   `__ENGRAM_DAEMON__.start()` call (`Request`). No other path spawns: the link and every window path only attach.
//! - A start needs a [`StartToken`] (no ensure without one). A caller on a non-async thread (setup, the tray menu handler) takes it on
//!   that thread, so [`super::op::DaemonOp::Starting`] shows before its worker runs; it ends when the ensure returns — the attach after it is
//!   not "starting" — and a search that found its daemon publishes it to the op watch before then (`DaemonOps::found`). Display only:
//!   the op refuses nothing and makes nothing wait.
//! - Starts run one at a time process-wide: the ensure (find the daemon, else spawn it and wait for its record) is held under one
//!   async lock and runs on the client runtime's blocking pool, never on the main thread. A second start waits, then finds the
//!   daemon the first published and attaches. The blocking search owns that lock and a share of the token, so a start whose caller
//!   stops waiting (its future dropped) still holds both until its search returns — no second start spawns beside it.
//! - Every search first checks [`LaunchAdmission`] — once Quit closed it, no search runs (each launch-start attempt included). The
//!   platform launch call passes it too: refused once closed, counted while in flight, and the spawned identity kept until
//!   `daemon.json` names it (read when the search ends), the link connects to it (the daemon its dial resolved —
//!   `connection::Ports::attached`, settled before that connection shows `Connected`), or the process is gone. Quit closes it, waits
//!   for the calls in flight and ends a spawned daemon `daemon.json` does not name ([`LocalDaemon::end_unpublished_for_quit`]).
//! - The failure cause of a start goes to the routing actor (the only `ConnectionStatus` writer) as steps sent under the
//!   serialization: "start began" clears the previous cause, "start failed" sets this one. A start refused before its search writes
//!   neither; one the launch call refused (Quit closed the admission during its search) writes no cause. Every search also answers
//!   the volume band (ADR-0399 — a refusal before a spawn for the data folder's drive), ordered by the start-attempt place it took
//!   before its search. A drive refusal writes no cause: its band is the signal, and its English text kept as the cause would come
//!   back under a later plain ① (after a close drops the band, say).
// ADR-0442 · ADR-0445

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use engram_dashboard_base::sync;
use engram_dashboard_platform::process::{Presence, ProcessIdentity};
use engram_dashboard_protocol::DaemonInfo;
use engram_dashboard_transport::Clock;
use tokio::runtime::Handle;
use tokio::sync::watch;

use super::link_stop::{DaemonFileReader, RecordRead, RecordReader};
use super::local::LocalDaemon;
use super::op::{DaemonOps, OpState};
use super::shutdown::{OsProcess, TargetProcess};
use crate::daemon_client::connection::{AttachedSink, StartSteps};
use crate::daemon_client::CLIENT_THREAD_NAME;
use crate::pc::discovery::{DiscoveryError, LaunchGate};

/// Who asked for a start (logged; the flow is the same for all).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOrigin {
    /// The app process's start at launch (setting `daemon.startOnLaunch` on).
    Launch,
    /// The tray daemon item.
    Tray,
    /// An explicit request — invoke `daemon_start`.
    Request,
}

/// The right to run one start ([`LocalDaemon::start`]) — while one lives, [`super::op::DaemonOp::Starting`] shows. Taken with
///   [`LocalDaemon::start_token`]; dropping it ends its part of `Starting`.
pub struct StartToken {
    ops: Arc<DaemonOps>,
}

impl StartToken {
    fn new(ops: &Arc<DaemonOps>) -> Self {
        ops.shift_starts(1);
        Self { ops: ops.clone() }
    }

    /// One more token of the same start — the blocking search holds it, so `Starting` lasts until that search returns even when
    ///   the start's caller stopped waiting.
    fn share(&self) -> StartToken {
        Self::new(&self.ops)
    }
}

impl Drop for StartToken {
    fn drop(&mut self) {
        self.ops.shift_starts(-1);
    }
}

/// The search of one start: find the daemon, else launch it through `launch` and wait for its record (`discovery::ensure_daemon`).
pub trait DaemonEnsure: Send + Sync {
    fn ensure(
        &self,
        launch: &dyn LaunchGate,
        timeout: Duration,
        console: bool,
    ) -> Result<DaemonInfo, DiscoveryError>;
}

/// The local daemon of one data folder — the production search.
pub struct LocalEnsure {
    data_dir: PathBuf,
}

impl DaemonEnsure for LocalEnsure {
    fn ensure(
        &self,
        launch: &dyn LaunchGate,
        timeout: Duration,
        console: bool,
    ) -> Result<DaemonInfo, DiscoveryError> {
        let exe = crate::pc::discovery::locate_daemon_exe()?;
        crate::pc::discovery::ensure_daemon(&self.data_dir, &exe, timeout, console, launch)
    }
}

/// Everything a start touches outside memory: the search, the endpoint record and the process table (for the spawned identities).
#[derive(Clone)]
pub struct StartPorts {
    pub ensure: Arc<dyn DaemonEnsure>,
    pub reader: Arc<dyn RecordReader>,
    pub process: Arc<dyn TargetProcess>,
}

impl StartPorts {
    pub fn local(data_dir: &std::path::Path) -> Self {
        Self {
            ensure: Arc::new(LocalEnsure {
                data_dir: data_dir.to_path_buf(),
            }),
            reader: Arc::new(DaemonFileReader::new(data_dir)),
            process: Arc::new(OsProcess),
        }
    }
}

/// How long a start waits for a new daemon's record (the ensure's own bound) unless the request says otherwise.
pub const START_TIMEOUT: Duration = Duration::from_secs(5);

/// How a start launches a daemon when none runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpawnOptions {
    /// Launch with a console window (debug logs visible).
    pub console: bool,
    /// The wait for the new daemon's record.
    pub timeout: Duration,
}

impl Default for SpawnOptions {
    fn default() -> Self {
        Self {
            console: false,
            timeout: START_TIMEOUT,
        }
    }
}

/// A launch call still pending this long logs a warning (no cutoff — ADR-0445): a WMI `Create` normally returns within a second,
///   and this is twice the ensure's own bound, so a launch that slow is broken, not slow.
const HUNG_LAUNCH_WARN: Duration = Duration::from_secs(10);

/// The gaps between the launch start's attempts — 4 attempts, like the window boot start it replaces (`retryAsync` defaults).
pub(crate) const LAUNCH_RETRY_GAPS: [Duration; 3] = [
    Duration::from_millis(150),
    Duration::from_millis(300),
    Duration::from_millis(600),
];

/// How `daemon.json` stands for one spawned, not-yet-published identity — the reading Quit's kill decision rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordVerdict {
    /// The record names it (pid and start time, or its pid with start time 0 — a daemon that could not read its own): published.
    NamesIt,
    /// No file, an empty or unparseable one, or a record naming another daemon: not published.
    DoesNotName,
    /// The file could not be read (a real I/O error — a sharing violation included, which only a third party causes): unknown.
    Unreadable,
}

/// One `daemon.json` read against one spawned identity ([`RecordVerdict`]).
pub fn classify_record(read: &RecordRead, identity: ProcessIdentity) -> RecordVerdict {
    match read {
        RecordRead::Bytes(bytes) => match DaemonInfo::parse(bytes) {
            Ok(info) if names(recorded(&info), identity) => RecordVerdict::NamesIt,
            _ => RecordVerdict::DoesNotName,
        },
        RecordRead::Absent => RecordVerdict::DoesNotName,
        RecordRead::Busy | RecordRead::Failed(_) => RecordVerdict::Unreadable,
    }
}

/// Whether a record naming `record` names `identity`: the same pid, and the same start time or none recorded (0).
fn names(record: ProcessIdentity, identity: ProcessIdentity) -> bool {
    record.pid == identity.pid
        && (record.start_time == identity.start_time || record.start_time == 0)
}

fn recorded(info: &DaemonInfo) -> ProcessIdentity {
    ProcessIdentity {
        pid: info.pid,
        start_time: info.start_time,
    }
}

/// The admission of every platform launch call (ADR-0445). One leaf lock — no launch call, log or other lock under it.
pub struct LaunchAdmission {
    state: Mutex<Admission>,
    /// Signalled when a launch call ends.
    ended: Condvar,
    rt: Handle,
    clock: Arc<dyn Clock>,
}

#[derive(Default)]
struct Admission {
    closed: bool,
    in_flight: usize,
    unpublished: Vec<ProcessIdentity>,
    /// The daemons the link attached to while a launch call was in flight — a call that returns after its daemon already attached
    ///   does not record it as not published. Cleared when no call is in flight.
    attached_in_flight: Vec<ProcessIdentity>,
}

/// Ends one admitted launch call on every path: records what it answered and counts down, then wakes a waiting Quit.
struct InFlight<'a> {
    admission: &'a LaunchAdmission,
    spawned: Option<ProcessIdentity>,
    pending: Arc<AtomicBool>,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.pending.store(false, Ordering::SeqCst);
        {
            let mut state = sync::lock(&self.admission.state);
            if let Some(identity) = self.spawned {
                let attached = state
                    .attached_in_flight
                    .iter()
                    .any(|daemon| names(*daemon, identity));
                if !attached {
                    state.unpublished.push(identity);
                }
            }
            state.in_flight -= 1;
            if state.in_flight == 0 {
                state.attached_in_flight.clear();
            }
        }
        self.admission.ended.notify_all();
    }
}

impl LaunchAdmission {
    pub fn new(rt: Handle, clock: Arc<dyn Clock>) -> Self {
        Self {
            state: Mutex::new(Admission::default()),
            ended: Condvar::new(),
            rt,
            clock,
        }
    }

    /// Closes the admission: no launch call starts from now on. Returns the number of calls still in flight.
    pub fn close(&self) -> usize {
        let mut state = sync::lock(&self.state);
        state.closed = true;
        state.in_flight
    }

    /// Waits until no launch call is in flight — no cutoff (ADR-0445). Meant for after [`Self::close`].
    pub fn wait_launches_ended(&self) {
        let mut state = sync::lock(&self.state);
        while state.in_flight > 0 {
            state = self
                .ended
                .wait(state)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
    }

    /// The spawned identities not known to be published yet.
    pub fn unpublished(&self) -> Vec<ProcessIdentity> {
        sync::lock(&self.state).unpublished.clone()
    }

    fn is_closed(&self) -> bool {
        sync::lock(&self.state).closed
    }

    /// Quit's half before its `Exit` stop (ADR-0445 decision 4 steps 1–2): closes the admission, waits for the launch calls in
    ///   flight (no cutoff — one log line first), then reads `daemon.json` once and ends every spawned, not-published daemon still
    ///   up that the record does not name — identity-checked, so a pid now owned by another process is left alone. A record that
    ///   names it leaves it to the stop; an unreadable record (a real I/O error) kills nothing. A real-daemon test drives this
    ///   directly (`tests/stop_smoke.rs`).
    pub fn end_unpublished(&self, reader: &dyn RecordReader, process: &dyn TargetProcess) {
        let in_flight = self.close();
        if in_flight > 0 {
            tracing::info!(in_flight, "quit: waiting for daemon launch calls in flight");
            self.wait_launches_ended();
        }
        let spawned: Vec<ProcessIdentity> = self
            .unpublished()
            .into_iter()
            .filter(|identity| {
                process.presence(identity.pid, identity.start_time) != Presence::Gone
            })
            .collect();
        if spawned.is_empty() {
            return;
        }
        let read = reader.read();
        for identity in spawned {
            match classify_record(&read, identity) {
                RecordVerdict::NamesIt => {
                    tracing::info!(
                        pid = identity.pid,
                        "quit: spawned daemon published — left to the stop"
                    )
                }
                RecordVerdict::Unreadable => tracing::warn!(
                    pid = identity.pid,
                    "quit: daemon.json unreadable — not ending the spawned, unpublished daemon"
                ),
                RecordVerdict::DoesNotName => {
                    match process.terminate_if_same(identity.pid, identity.start_time) {
                        Ok(true) => tracing::warn!(
                            pid = identity.pid,
                            "quit: ended the spawned daemon that had not published"
                        ),
                        Ok(false) => tracing::info!(
                            pid = identity.pid,
                            "quit: the spawned daemon was no longer that process"
                        ),
                        Err(e) => tracing::warn!(
                            pid = identity.pid,
                            error = %e,
                            "quit: ending the spawned, unpublished daemon failed"
                        ),
                    }
                }
            }
        }
    }

    /// The link connected to `daemon` (as the record its dial read named it): every spawned identity it names is published — also
    ///   one a launch call still in flight returns later, so either order settles.
    fn attached(&self, daemon: ProcessIdentity) {
        let settled = {
            let mut state = sync::lock(&self.state);
            let before = state.unpublished.len();
            state
                .unpublished
                .retain(|identity| !names(daemon, *identity));
            if state.in_flight > 0 {
                state.attached_in_flight.push(daemon);
            }
            before - state.unpublished.len()
        };
        if settled > 0 {
            tracing::debug!(pid = daemon.pid, "start: spawned daemon attached");
        }
    }

    /// Drops every not-published identity that `read` names or whose process is gone.
    fn settle(&self, read: &RecordRead, process: &dyn TargetProcess) {
        let candidates = self.unpublished();
        let done: Vec<ProcessIdentity> = candidates
            .into_iter()
            .filter(|identity| {
                classify_record(read, *identity) == RecordVerdict::NamesIt
                    || process.presence(identity.pid, identity.start_time) == Presence::Gone
            })
            .collect();
        if done.is_empty() {
            return;
        }
        sync::lock(&self.state)
            .unpublished
            .retain(|identity| !done.contains(identity));
        for identity in done {
            tracing::debug!(
                pid = identity.pid,
                "start: spawned daemon published or gone"
            );
        }
    }

    // Built here, not inside the task: a sleep made at its first poll would start late (a manual clock's advance could pass it).
    fn warn_if_hung(&self, pending: Arc<AtomicBool>) {
        let sleep = {
            let _rt = self.rt.enter();
            self.clock.sleep(HUNG_LAUNCH_WARN)
        };
        self.rt.spawn(async move {
            sleep.await;
            if pending.load(Ordering::SeqCst) {
                tracing::warn!(
                    after_secs = HUNG_LAUNCH_WARN.as_secs(),
                    "start: daemon launch call still pending"
                );
            }
        });
    }
}

impl AttachedSink for LaunchAdmission {
    fn attached(&self, daemon: ProcessIdentity) {
        LaunchAdmission::attached(self, daemon);
    }
}

impl LaunchGate for LaunchAdmission {
    fn launch(
        &self,
        launch: &mut dyn FnMut() -> Result<Option<ProcessIdentity>, DiscoveryError>,
    ) -> Result<Option<ProcessIdentity>, DiscoveryError> {
        let refused = {
            let mut state = sync::lock(&self.state);
            if !state.closed {
                state.in_flight += 1;
            }
            state.closed
        };
        if refused {
            tracing::info!("start: launch refused — the app is quitting");
            return Err(DiscoveryError::LaunchClosed);
        }
        let pending = Arc::new(AtomicBool::new(true));
        let mut call = InFlight {
            admission: self,
            spawned: None,
            pending: pending.clone(),
        };
        self.warn_if_hung(pending);
        let answer = launch();
        match &answer {
            Ok(Some(identity)) => {
                tracing::info!(pid = identity.pid, "start: daemon launched");
                call.spawned = Some(*identity);
            }
            Ok(None) => tracing::warn!("start: daemon launched without an identity"),
            Err(_) => {}
        }
        answer
    }
}

/// The start side of one client: the serialization, the token count and the admission.
pub(crate) struct Starter {
    ports: StartPorts,
    /// Shared with the blocking search that holds it ([`LocalDaemon::start`]).
    serial: Arc<tokio::sync::Mutex<()>>,
    ops: Arc<DaemonOps>,
    admission: Arc<LaunchAdmission>,
}

impl Starter {
    /// `admission` is also the link's [`AttachedSink`] (`connection::Ports::attached`) — a daemon a connection reached settles the
    ///   spawned identities it names. `ops` is shared with the stopper.
    pub(crate) fn new(
        ports: StartPorts,
        ops: Arc<DaemonOps>,
        admission: Arc<LaunchAdmission>,
    ) -> Self {
        Self {
            ports,
            serial: Arc::new(tokio::sync::Mutex::new(())),
            ops,
            admission,
        }
    }
}

/// A start whose ensure never finds a daemon — harness-only, like the other inert ports.
#[cfg(test)]
pub(crate) fn inert_ports() -> StartPorts {
    struct NoDaemon;
    impl DaemonEnsure for NoDaemon {
        fn ensure(
            &self,
            _launch: &dyn LaunchGate,
            _timeout: Duration,
            _console: bool,
        ) -> Result<DaemonInfo, DiscoveryError> {
            Err(DiscoveryError::ExeNotFound(
                "this test client never starts a daemon".to_owned(),
            ))
        }
    }
    struct NoRecord;
    impl RecordReader for NoRecord {
        fn read(&self) -> RecordRead {
            RecordRead::Absent
        }

        fn read_token(&self) -> Option<engram_dashboard_protocol::Secret> {
            None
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
    StartPorts {
        ensure: Arc::new(NoDaemon),
        reader: Arc::new(NoRecord),
        process: Arc::new(NoProcess),
    }
}

impl LocalDaemon {
    /// A start token — take it on the thread that dispatches the start, so [`super::op::DaemonOp::Starting`] shows before the worker runs.
    pub fn start_token(&self) -> StartToken {
        StartToken::new(&self.starter.ops)
    }

    /// The daemon operation in flight and the last stop flight's end, for display (ADR-0444 — `super::op`).
    pub fn daemon_op(&self) -> watch::Receiver<OpState> {
        self.starter.ops.subscribe()
    }

    /// Quit's half before its `Exit` stop: [`LaunchAdmission::end_unpublished`] on this daemon's record and process table. Blocks
    ///   while a launch call is in flight — call it off the async runtimes (`quit_app`, on the main thread).
    // ADR-0445
    pub fn end_unpublished_for_quit(&self) {
        self.starter.admission.end_unpublished(
            self.starter.ports.reader.as_ref(),
            self.starter.ports.process.as_ref(),
        );
    }

    /// The launch admission — Quit closes it and reads the spawned identities (ADR-0445).
    pub fn launch_admission(&self) -> &LaunchAdmission {
        &self.starter.admission
    }

    /// The one start: the search under the process-wide serialization (spawning through the launch admission if no daemon runs),
    ///   then, when it found a daemon, the attach to it — answered once the attach answered. `token` and the serialization end with
    ///   the search, also when the caller stops waiting (the search runs on in the blocking pool). A failure is logged and its cause
    ///   reaches the windows through the connection status.
    pub async fn start(
        &self,
        token: StartToken,
        origin: StartOrigin,
        options: SpawnOptions,
    ) -> Result<DaemonInfo, DiscoveryError> {
        let closes = self.client.link.close_epoch();
        let found = self.search(&token, origin, options).await;
        drop(token);
        let info = found?;
        self.attach_found(closes, &info).await;
        Ok(info)
    }

    /// [`Self::start`] for a caller off the async runtimes (the tray worker). Never on a client runtime thread: the start runs there.
    pub fn start_blocking(
        &self,
        token: StartToken,
        origin: StartOrigin,
    ) -> Result<DaemonInfo, DiscoveryError> {
        debug_assert_ne!(
            std::thread::current().name(),
            Some(CLIENT_THREAD_NAME),
            "start_blocking on the daemon client's own runtime"
        );
        self.rt
            .block_on(self.start(token, origin, SpawnOptions::default()))
    }

    /// The launch start (origin `Launch`) for a caller off the async runtimes (setup's worker) — waits until it answered. Never on a
    ///   client runtime thread. Contract: [`Self::launch_start`].
    pub fn launch_start_blocking(&self, token: StartToken) {
        debug_assert_ne!(
            std::thread::current().name(),
            Some(CLIENT_THREAD_NAME),
            "launch_start_blocking on the daemon client's own runtime"
        );
        self.rt.block_on(self.launch_start(token));
    }

    /// The launch start: up to 4 attempts [`LAUNCH_RETRY_GAPS`] apart, each a full search through the admission — none once the
    ///   admission closed (each search checks it first); `token` is held through all of them. A daemon found → attached; every attempt
    ///   failed → the link attaches in the background (it keeps retrying). Either way the boot band hold ends once it answered — after
    ///   the failure's cause.
    pub(crate) async fn launch_start(&self, token: StartToken) {
        let closes = self.client.link.close_epoch();
        let mut gaps = LAUNCH_RETRY_GAPS.iter();
        let found = loop {
            match self
                .search(&token, StartOrigin::Launch, SpawnOptions::default())
                .await
            {
                Ok(info) => break Ok(info),
                Err(DiscoveryError::LaunchClosed) => break Err(DiscoveryError::LaunchClosed),
                Err(e) => match gaps.next() {
                    Some(gap) => self.client.link.clock().sleep(*gap).await,
                    None => {
                        tracing::warn!("start: launch start failed — attaching in the background");
                        break Err(e);
                    }
                },
            }
        };
        drop(token);
        match found {
            Ok(info) => self.attach_found(closes, &info).await,
            // The app is quitting — nothing to attach for.
            Err(DiscoveryError::LaunchClosed) => {}
            Err(_) => self.client.ensure_in_background(),
        }
        self.client
            .link
            .end_boot_start_hold("the launch start answered");
    }

    /// Setting `daemon.startOnLaunch` off: no launch start — the boot band hold ends now and the link attaches to a daemon left running.
    pub fn attach_at_launch(&self) {
        self.client
            .link
            .end_boot_start_hold("start on launch is off");
        self.client.ensure_in_background();
    }

    /// The search of one start, serialized process-wide, with its cause steps to the routing actor. Refused without a search once
    ///   the admission closed.
    async fn search(
        &self,
        token: &StartToken,
        origin: StartOrigin,
        options: SpawnOptions,
    ) -> Result<DaemonInfo, DiscoveryError> {
        let serial = self.starter.serial.clone().lock_owned().await;
        // ADR-0445: before every search, so one that fails before the launch call (no daemon exe, an unwritable data folder) is not
        //   run again once Quit closed the admission.
        if self.starter.admission.is_closed() {
            tracing::info!(?origin, "start: refused — the app is quitting");
            return Err(DiscoveryError::LaunchClosed);
        }
        tracing::info!(?origin, "start: searching for the daemon");
        let steps = self.client.link.start_steps();
        // ADR-0399: the start's place in the start-attempt order — a later start or a close wins over this one's volume answer.
        let attempt = self.client.link.begin_start_attempt();
        steps.began();
        let ports = self.starter.ports.clone();
        let admission = self.starter.admission.clone();
        let ops = self.starter.ops.clone();
        // The blocking search owns the serialization and a share of the token: a start whose caller stopped waiting must not let
        //   the next start in (a second spawn) or end `Starting` while its search still runs.
        let held = token.share();
        let searched = self
            .rt
            .spawn_blocking(move || {
                let _serial = serial;
                let _held = held;
                let found =
                    ports
                        .ensure
                        .ensure(admission.as_ref(), options.timeout, options.console);
                admission.settle(&ports.reader.read(), ports.process.as_ref());
                // ADR-0399: every search answers the volume band — a refusal before a spawn shows it, any other answer clears it.
                steps.volume(
                    attempt,
                    found
                        .as_ref()
                        .err()
                        .and_then(DiscoveryError::volume_refusal),
                );
                report(origin, &found, &steps);
                // ADR-0444: while `_held` still lives — the found daemon must reach the watch before this start can show `Idle`.
                if let Ok(info) = &found {
                    ops.found(recorded(info));
                }
                found
            })
            .await;
        searched.unwrap_or_else(|e| {
            let failed = Err(DiscoveryError::Io(format!(
                "the daemon search task failed: {e}"
            )));
            report(origin, &failed, &self.client.link.start_steps());
            failed
        })
    }

    async fn attach_found(&self, closes: u64, info: &DaemonInfo) {
        if let Err(e) = self.client.link.attach_found(closes, info.clone()).await {
            tracing::info!(error = %e, "start: attach did not succeed — the link retries in the background");
        }
    }
}

/// Logs a search's answer and sends a failure's cause to routing — a refusal by the closed admission sends none.
fn report(origin: StartOrigin, searched: &Result<DaemonInfo, DiscoveryError>, steps: &StartSteps) {
    match searched {
        Ok(info) => tracing::info!(?origin, pid = info.pid, "start: daemon found"),
        Err(DiscoveryError::LaunchClosed) => {}
        Err(e) => {
            // ADR-0134 decision 4: the cause carries the remedy; it has no token (`DiscoveryError` holds none).
            tracing::warn!(?origin, "start: failed: {e}");
            // ADR-0399: the volume band shows a drive refusal in the UI language; its English text is no band ① cause.
            if e.volume_refusal().is_none() {
                steps.failed(e.to_string());
            }
        }
    }
}

#[cfg(test)]
mod tests;

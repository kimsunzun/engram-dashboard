//! The real query spawner — implements [`ProbeSpawner`] with an OS process (ADR-0249).
//!
//! ★This module does not know the OS★: spawning as a tree root · tree kill · the 「program missing」 decision for a failed shell are done by
//!   the OS layer ([`prepare_tree_root`] · [`TreeRoot`] · [`MissingProgramCheck`]); here its answer is moved into the query's error · exit info.
//!
//! Three threads back one child — no one joins them, so a drop takes no longer than [`KILL_WAIT`]:
//!   - stdin writer: ends when stdin is closed · the child value is dropped (sending end gone) · a write fails. Blocked on an OS write,
//!   the tree kill breaks the pipe and frees it.
//!   - stdout line reader: ends at EOF (every holder of the write end ended) or at the first delivery after the receiving side has gone.
//!     ★If a process that escaped the tree kill holds stdout, this thread stays until it ends★.
//!   - stderr drain: ends at EOF. Discards the content and keeps only the last few masked lines (only the line count goes to logs).
// ADR-0230

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use engram_dashboard_base::logging::mask_secrets;
use engram_dashboard_base::sync;
use engram_dashboard_platform::env::child_env;
use engram_dashboard_platform::shell::{
    console_line_fits, launch_command, lookup_depends_on_cwd, process_command, resolve_program,
    LaunchCommand, ResolvedProgram,
};
use engram_dashboard_platform::spawn::{
    prepare_tree_root, LateMember, MissingProgramCheck, MissingProgramVerdict, TargetLookup,
    TreeRoot,
};

use super::{ExitInfo, ProbeChild, ProbeCommand, ProbeError, ProbeSpawner};
use crate::transport::spawn::{read_capped_line, skip_rest_of_line, LineEnd};

/// Upper bound on waiting after kill for the child (on Windows, everything in the Job) to end — the share that waits for file locks to be
/// released before the scratch folder is deleted (Windows cannot delete open files · a working folder).
pub const KILL_WAIT: Duration = Duration::from_secs(2);

const WAIT_POLL: Duration = Duration::from_millis(20);

/// Bound of one line of stdout. A query response is a few KB and even the longest line (the initialization notice) is far smaller than this.
const STDOUT_LINE_MAX: usize = 1024 * 1024;
/// Bound of stdout lines not yet read — when full the reader stops and the child blocks on the pipe (memory bound).
const STDOUT_QUEUE: usize = 16;

const STDERR_READ_MAX: usize = 4096;
const STDERR_TAIL_LINES: usize = 8;
const STDERR_TAIL_CHARS: usize = 240;

#[derive(Debug, Clone, Copy, Default)]
pub struct OsProbeSpawner;

impl ProbeSpawner for OsProbeSpawner {
    fn spawn(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        Ok(Box::new(OsProbeChild::spawn(cmd, deadline)?))
    }

    fn spawn_resolved(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        Ok(Box::new(OsProbeChild::spawn_resolved(cmd, deadline)?))
    }
}

fn line_text(mut raw: Vec<u8>) -> String {
    if raw.last() == Some(&b'\n') {
        raw.pop();
        if raw.last() == Some(&b'\r') {
            raw.pop();
        }
    }
    String::from_utf8(raw).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Shape one stderr line for the tail — ★masking comes before truncating★ (truncated first, a token straddling the boundary is cut below
///   the pattern length and slips through).
///
/// A line cut at the read bound is used only up to before the last whitespace — a masked token shape has no whitespace, so a token piece
/// straddling that boundary cannot slip through. With no whitespace, the line is dropped whole.
fn tail_line(raw: &[u8], cut_at_read: bool) -> String {
    let raw = if cut_at_read {
        match raw.iter().rposition(|b| b.is_ascii_whitespace()) {
            Some(i) => &raw[..i],
            None => &[][..],
        }
    } else {
        raw
    };
    let text = String::from_utf8_lossy(raw);
    let masked = mask_secrets(text.trim_end_matches(['\r', '\n']));
    masked.chars().take(STDERR_TAIL_CHARS).collect()
}

#[derive(Default)]
struct StderrTail {
    lines: VecDeque<String>,
    total_lines: u64,
    /// The reader hit the end of the pipe (or a read error) — no more lines come.
    ended: bool,
}

// ── Thread bodies ─────────────────────────────────────────────────────────────

fn pump_stdin(mut stdin: ChildStdin, lines: Receiver<Vec<u8>>, acks: Sender<io::Result<()>>) {
    for bytes in lines {
        let result = stdin.write_all(&bytes).and_then(|()| stdin.flush());
        let failed = result.is_err();
        if acks.send(result).is_err() || failed {
            return;
        }
    }
}

/// A line that hit the bound without a newline (over the bound · exactly filling it) sends `Io` the moment it hits; the rest of that line
/// is read and discarded before the next line.
fn pump_stdout(stdout: impl Read, lines: SyncSender<Result<String, ProbeError>>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut raw = Vec::new();
        let (item, cut) = match read_capped_line(&mut reader, STDOUT_LINE_MAX, &mut raw) {
            Ok(LineEnd::Eof) => return,
            Ok(LineEnd::Complete) => (Ok(line_text(raw)), false),
            Ok(LineEnd::Cut) => (
                Err(ProbeError::Io(format!(
                    "one stdout line reached the cap of {STDOUT_LINE_MAX} bytes without a newline"
                ))),
                true,
            ),
            Err(e) => {
                let _ = lines.send(Err(ProbeError::Io(format!("stdout read failed: {e}"))));
                return;
            }
        };
        if lines.send(item).is_err() {
            return;
        }
        if cut {
            if let Err(e) = skip_rest_of_line(&mut reader) {
                let _ = lines.send(Err(ProbeError::Io(format!("stdout read failed: {e}"))));
                return;
            }
        }
    }
}

/// Reads stderr to its end, then marks the tail ended ([`ProbeChild::stderr_lines`] waits for that).
fn drain_stderr(stderr: ChildStderr, tail: Arc<Mutex<StderrTail>>) {
    read_stderr(stderr, &tail);
    sync::lock(&tail).ended = true;
}

fn read_stderr(stderr: ChildStderr, tail: &Mutex<StderrTail>) {
    let mut reader = BufReader::new(stderr);
    loop {
        let mut raw = Vec::new();
        let end = match read_capped_line(&mut reader, STDERR_READ_MAX, &mut raw) {
            Ok(LineEnd::Eof) | Err(_) => return,
            Ok(end) => end,
        };
        if end == LineEnd::Cut && skip_rest_of_line(&mut reader).is_err() {
            return;
        }
        let line = tail_line(&raw, end == LineEnd::Cut);
        let mut kept = sync::lock(tail);
        kept.total_lines += 1;
        if line.is_empty() {
            continue;
        }
        if kept.lines.len() == STDERR_TAIL_LINES {
            kept.lines.pop_front();
        }
        kept.lines.push_back(line);
    }
}

fn start_thread(name: &str, body: impl FnOnce() + Send + 'static) -> Result<(), ProbeError> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(body)
        .map(drop)
        .map_err(|e| ProbeError::Spawn(format!("could not start the {name} thread: {e}")))
}

fn remaining(deadline: Instant) -> Option<Duration> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|left| !left.is_zero())
}

// ── Child ─────────────────────────────────────────────────────────────────────

struct OsProbeChild {
    child: Child,
    tree: TreeRoot,
    not_installed: MissingProgramCheck,
    /// `None` = stdin has closed (write failure · writer ended · [`ProbeChild::close_stdin`]).
    stdin_tx: Option<Sender<Vec<u8>>>,
    write_acks: Receiver<io::Result<()>>,
    stdout_rx: Receiver<Result<String, ProbeError>>,
    stdout_eof: bool,
    stderr_tail: Arc<Mutex<StderrTail>>,
    exit: Option<ExitInfo>,
    cut: bool,
}

impl OsProbeChild {
    /// Starts `cmd.program` as given ([`ProbeSpawner::spawn`]).
    fn spawn(cmd: &ProbeCommand, deadline: Instant) -> Result<Self, ProbeError> {
        Self::start(cmd, deadline, |cmd| {
            Ok(LaunchCommand::Direct {
                program: cmd.program.clone(),
                args: cmd.args.clone(),
            })
        })
    }

    /// Starts `cmd.program` resolved on the child's `PATH` (within the deadline — [`lookup_within`]) and as
    ///   `launch_command` says, a console line only when it fits `cmd.exe`'s limit ([`ProbeSpawner::spawn_resolved`]).
    // ADR-0439
    fn spawn_resolved(cmd: &ProbeCommand, deadline: Instant) -> Result<Self, ProbeError> {
        Self::spawn_resolved_with(cmd, deadline, resolve_program)
    }

    /// [`Self::spawn_resolved`] with the lookup itself given — platform `resolve_program`; a test stalls it.
    fn spawn_resolved_with(
        cmd: &ProbeCommand,
        deadline: Instant,
        resolve: Resolver,
    ) -> Result<Self, ProbeError> {
        Self::start(cmd, deadline, |cmd| {
            let (program, env_set, env_remove, cwd) = (
                cmd.program.clone(),
                cmd.env_set.clone(),
                cmd.env_remove.clone(),
                cmd.cwd.clone(),
            );
            let resolved = lookup_within(LookupKey::of(cmd), deadline, move || {
                resolve(&program, &env_set, &env_remove, &cwd)
            })?
            .map_err(|why| {
                tracing::debug!(program = %cmd.program, "usage query: program not found: {why}");
                ProbeError::NotInstalled
            })?;
            let launch = launch_command(&resolved, cmd.args.clone()).map_err(ProbeError::Spawn)?;
            console_line_fits(&launch).map_err(ProbeError::Spawn)?;
            Ok(launch)
        })
    }

    /// `launch` = how to start `cmd`, asked once the deadline and the working folder have been checked.
    fn start(
        cmd: &ProbeCommand,
        deadline: Instant,
        launch: impl FnOnce(&ProbeCommand) -> Result<LaunchCommand, ProbeError>,
    ) -> Result<Self, ProbeError> {
        if remaining(deadline).is_none() {
            return Err(ProbeError::Timeout);
        }
        // A working folder that does not exist falls to `NotFound` on POSIX and is mistaken for 「not installed」 — tell them apart first.
        if !cmd.cwd.is_dir() {
            return Err(ProbeError::Spawn(
                "the working folder is missing".to_owned(),
            ));
        }
        let launch = launch(cmd)?;
        // Building the launch may have used the deadline up (a lookup answering just before it): past it, nothing starts.
        if remaining(deadline).is_none() {
            return Err(ProbeError::Timeout);
        }
        // A console line is `cmd.exe` with no args here: its target was resolved before the start, so only `cmd.exe`'s own
        //   not-found exit is judged then.
        let (program, args): (&str, &[String]) = match &launch {
            LaunchCommand::Direct { program, args } => (program, args),
            LaunchCommand::ConsoleLine { program, .. } => (program, &[]),
        };
        let not_installed =
            MissingProgramCheck::new(program, args, &cmd.env_set, &cmd.env_remove, &cmd.cwd);
        let mut command = process_command(&launch).map_err(|e| ProbeError::Spawn(e.to_string()))?;
        command
            .current_dir(&cmd.cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for key in &cmd.env_remove {
            command.env_remove(key);
        }
        for (key, value) in &cmd.env_set {
            command.env(key, value);
        }
        prepare_tree_root(&mut command);

        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                tracing::debug!(program = %cmd.program, "usage query: program not found");
                return Err(ProbeError::NotInstalled);
            }
            Err(e) => {
                tracing::debug!(program = %cmd.program, "usage query process failed to start: {e}");
                return Err(ProbeError::Spawn(e.to_string()));
            }
        };
        let pid = child.id();
        let tree = match TreeRoot::attach(&child) {
            Ok(tree) => tree,
            Err(e) => {
                let _ = child.kill();
                if !reap_within(&mut child, KILL_WAIT) {
                    tracing::warn!(
                        pid,
                        "usage query: a child that could not be bound to the tree did not exit even after kill"
                    );
                }
                return Err(ProbeError::Spawn(format!(
                    "could not bind to the process tree: {e}"
                )));
            }
        };

        let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (stdin_tx, stdin_rx) = mpsc::channel();
        let (ack_tx, write_acks) = mpsc::channel();
        let (stdout_tx, stdout_rx) = mpsc::sync_channel(STDOUT_QUEUE);
        let stderr_tail = Arc::new(Mutex::new(StderrTail::default()));
        // If anything fails from here on, the drop of this value cuts the tree.
        let this = Self {
            child,
            tree,
            not_installed,
            stdin_tx: Some(stdin_tx),
            write_acks,
            stdout_rx,
            stdout_eof: false,
            stderr_tail: stderr_tail.clone(),
            exit: None,
            cut: false,
        };
        let (Some(stdin), Some(stdout), Some(stderr)) = pipes else {
            return Err(ProbeError::Spawn(
                "did not receive the child's pipes".to_owned(),
            ));
        };
        start_thread("usage-probe-stdin", move || {
            pump_stdin(stdin, stdin_rx, ack_tx)
        })?;
        start_thread("usage-probe-stdout", move || pump_stdout(stdout, stdout_tx))?;
        start_thread("usage-probe-stderr", move || {
            drain_stderr(stderr, stderr_tail)
        })?;
        if let Err(e) = this.tree.start(&this.child) {
            tracing::debug!(
                pid,
                "usage query: could not wake the process launched suspended — cutting it off: {e}"
            );
            return Err(ProbeError::Spawn(
                "could not wake the process launched suspended".to_owned(),
            ));
        }
        tracing::debug!(program = %cmd.program, args = cmd.args.len(), pid, "usage query process started");
        Ok(this)
    }

    fn kill_tree(&mut self) {
        if let Err(e) = self.tree.kill(&mut self.child) {
            tracing::debug!(
                pid = self.child.id(),
                "usage query: group kill failed — cutting off only the child: {e}"
            );
        }
        // Read right after each kill — the next kill replaces it.
        let late = self.tree.late_member();
        if late != LateMember::NotSeen {
            tracing::debug!(
                pid = self.child.id(),
                ?late,
                "usage query: tree kill TreeRoot::late_member"
            );
        }
    }

    fn cut_at_deadline(&mut self, during: &'static str) -> ProbeError {
        if !self.cut {
            self.cut = true;
            self.kill_tree();
            tracing::debug!(
                pid = self.child.id(),
                during,
                "usage query: cut off the process tree past the deadline"
            );
        }
        ProbeError::Timeout
    }

    fn tree_gone(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_))) && self.tree.members_gone()
    }

    fn wait_status(&mut self, deadline: Instant) -> Result<Option<i32>, ProbeError> {
        if remaining(deadline).is_none() {
            return Err(self.cut_at_deadline("wait"));
        }
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Ok(status.code()),
                Ok(None) => {}
                Err(e) => {
                    return Err(ProbeError::Io(format!(
                        "could not read the exit status: {e}"
                    )))
                }
            }
            let Some(left) = remaining(deadline) else {
                return Err(self.cut_at_deadline("wait"));
            };
            thread::sleep(left.min(WAIT_POLL));
        }
    }

    fn wait_tree_gone(&mut self, budget: Duration) -> bool {
        let until = Instant::now() + budget;
        loop {
            if self.tree_gone() {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            thread::sleep(WAIT_POLL);
        }
    }

    #[cfg(all(test, windows))]
    fn pid(&self) -> u32 {
        self.child.id()
    }

    #[cfg(test)]
    fn has_exited(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }
}

/// How a program is looked up (platform `resolve_program`'s signature).
type Resolver = fn(&str, &[(String, String)], &[String], &Path) -> Result<ResolvedProgram, String>;

/// A lookup's answer: the program, or why it was not found.
type Lookup = Result<ResolvedProgram, String>;

/// Every input a program lookup depends on: the name, the child's `PATH` and `PATHEXT` as it will see them (platform
///   `env::child_env`), and the working folder — only when the answer depends on it (platform `lookup_depends_on_cwd`: a
///   relative program path or a relative `PATH` entry). A probe's working folder is a fresh scratch folder per query, so
///   with it in every key no two queries would ever share a lookup.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LookupKey {
    program: String,
    path: Option<OsString>,
    pathext: Option<OsString>,
    cwd: Option<PathBuf>,
}

impl LookupKey {
    fn of(cmd: &ProbeCommand) -> Self {
        let env = |name| child_env(&cmd.env_set, &cmd.env_remove, name);
        Self {
            program: cmd.program.clone(),
            path: env("PATH"),
            pathext: env("PATHEXT"),
            cwd: lookup_depends_on_cwd(&cmd.program, &cmd.env_set, &cmd.env_remove)
                .then(|| cmd.cwd.clone()),
        }
    }

    /// The same lookup but for the working folder.
    fn same_but_cwd(&self, other: &Self) -> bool {
        (&self.program, &self.path, &self.pathext) == (&other.program, &other.path, &other.pathext)
    }
}

/// One lookup in flight — every query of the same key waits on it.
#[derive(Default)]
struct Pending {
    state: Mutex<PendingState>,
    done: Condvar,
}

#[derive(Default)]
enum PendingState {
    #[default]
    Running,
    Answered(Lookup),
    /// The lookup thread ended without an answer (a panicking lookup).
    Ended,
}

/// The lookups still running ([`lookup_within`]), one held past its deadline included.
static LOOKUPS_IN_FLIGHT: Mutex<BTreeMap<LookupKey, Arc<Pending>>> = Mutex::new(BTreeMap::new());

/// Ends a lookup when its thread ends, a panicking lookup included: takes the key out of [`LOOKUPS_IN_FLIGHT`] and wakes
///   every waiter.
struct InFlight {
    key: LookupKey,
    pending: Arc<Pending>,
}

impl Drop for InFlight {
    fn drop(&mut self) {
        {
            let mut lookups = sync::lock(&LOOKUPS_IN_FLIGHT);
            if lookups
                .get(&self.key)
                .is_some_and(|pending| Arc::ptr_eq(pending, &self.pending))
            {
                lookups.remove(&self.key);
            }
        }
        let mut state = sync::lock(&self.pending.state);
        if matches!(*state, PendingState::Running) {
            *state = PendingState::Ended;
        }
        drop(state);
        self.pending.done.notify_all();
    }
}

/// Runs a program lookup on a thread of its own and waits for its answer until `deadline`: a `PATH` entry that does not
///   answer (one unresponsive remote entry held a lookup 21 s, measured — platform `spawn::MissingProgramCheck`) must not
///   hold the query past it. Past the deadline → `Err(Timeout)`, and a late answer is dropped, so nothing starts.
/// - A query whose [`LookupKey`] matches a lookup still running joins it: it waits for that answer, up to its own
///   deadline, and starts none. A key leaves out the per-query working folder unless the answer depends on it, so real
///   queries of one program on one `PATH` share a key — a stuck lookup holds one thread, never one per query.
/// - A key that does hold the working folder never shares one, so while a lookup of the same program, `PATH` and
///   `PATHEXT` runs in another folder, the query starts none and answers `Timeout` at once — still one thread per stuck
///   program and `PATH`.
/// - A stuck lookup blocks no query of another program, `PATH` or `PATHEXT`.
// ADR-0439
fn lookup_within(
    key: LookupKey,
    deadline: Instant,
    lookup: impl FnOnce() -> Lookup + Send + 'static,
) -> Result<Lookup, ProbeError> {
    let program = key.program.clone();
    let (pending, first) = {
        let mut lookups = sync::lock(&LOOKUPS_IN_FLIGHT);
        match lookups.get(&key) {
            Some(pending) => (Arc::clone(pending), false),
            None if key.cwd.is_some()
                && lookups.keys().any(|running| running.same_but_cwd(&key)) =>
            {
                tracing::debug!(
                    program,
                    "usage query: a lookup of the program on this PATH is still running in another folder"
                );
                return Err(ProbeError::Timeout);
            }
            None => {
                let pending = Arc::new(Pending::default());
                lookups.insert(key.clone(), Arc::clone(&pending));
                (pending, true)
            }
        }
    };
    if first {
        let in_flight = InFlight {
            key,
            pending: Arc::clone(&pending),
        };
        thread::Builder::new()
            .name("usage-probe-lookup".to_owned())
            .spawn(move || {
                let answer = lookup();
                *sync::lock(&in_flight.pending.state) = PendingState::Answered(answer);
                drop(in_flight);
            })
            .map_err(|e| ProbeError::Spawn(format!("could not start the lookup thread: {e}")))?;
    } else {
        tracing::debug!(
            program,
            "usage query: joins the lookup of the program already running"
        );
    }
    await_answer(&pending, deadline, &program)
}

/// Waits for `pending`'s answer until `deadline`. The deadline is checked first on every wake, so an answer published
///   after it is a `Timeout` too — never a "not installed" or a start failure the query no longer has time for.
fn await_answer(pending: &Pending, deadline: Instant, program: &str) -> Result<Lookup, ProbeError> {
    let mut state = sync::lock(&pending.state);
    loop {
        let Some(left) = remaining(deadline) else {
            tracing::debug!(
                program,
                "usage query: the program lookup outlived the deadline"
            );
            return Err(ProbeError::Timeout);
        };
        match &*state {
            PendingState::Answered(found) => return Ok(found.clone()),
            PendingState::Ended => {
                return Err(ProbeError::Spawn(
                    "the program lookup ended without an answer".to_owned(),
                ))
            }
            PendingState::Running => {}
        }
        state = pending
            .done
            .wait_timeout(state, left)
            .unwrap_or_else(PoisonError::into_inner)
            .0;
    }
}

fn reap_within(child: &mut Child, budget: Duration) -> bool {
    let until = Instant::now() + budget;
    loop {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(WAIT_POLL);
    }
}

/// Whether we warned that a decision was left as 「unknown」 because it was blocked by a running search — the warning is once per process
///   and after that it is debug.
static STUCK_LOOKUP_WARNED: AtomicBool = AtomicBool::new(false);

fn judged_not_installed(check: &MissingProgramCheck, code: Option<i32>, deadline: Instant) -> bool {
    let verdict = check.judge(code, deadline);
    if let MissingProgramVerdict::Looked(found) = &verdict {
        match found {
            TargetLookup::Busy => {
                // Usually an earlier query's search was left blocked past its deadline — abnormal but a safe fallback (「unknown」).
                if STUCK_LOOKUP_WARNED.swap(true, Ordering::Relaxed) {
                    tracing::debug!(
                        "usage query: an earlier lookup for the same target has not finished yet, so not looking it up again"
                    );
                } else {
                    tracing::warn!(
                        "usage query: an earlier not-installed lookup for the same target has not finished yet, so the decision is left as unknown — a blocked file system lookup may remain (this warning is once per process)"
                    );
                }
            }
            TargetLookup::NoThread(e) => {
                tracing::debug!("usage query: could not start the target lookup thread: {e}");
            }
            TargetLookup::Found | TargetLookup::Missing | TargetLookup::Unknown => {}
        }
        tracing::debug!(
            ?found,
            "usage query: looked up the target of the failed shell"
        );
    }
    verdict.is_missing()
}

impl ProbeChild for OsProbeChild {
    fn write_line(&mut self, line: &str, deadline: Instant) -> Result<(), ProbeError> {
        if self.cut {
            return Err(ProbeError::Timeout);
        }
        let Some(left) = remaining(deadline) else {
            return Err(self.cut_at_deadline("write"));
        };
        let Some(tx) = self.stdin_tx.as_ref() else {
            return Err(ProbeError::Io("stdin was closed".to_owned()));
        };
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        if tx.send(bytes).is_err() {
            self.stdin_tx = None;
            return Err(ProbeError::Io("the stdin writer ended".to_owned()));
        }
        match self.write_acks.recv_timeout(left) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(e)) => {
                self.stdin_tx = None;
                Err(ProbeError::Io(format!("stdin write failed: {e}")))
            }
            Err(RecvTimeoutError::Timeout) => Err(self.cut_at_deadline("write")),
            Err(RecvTimeoutError::Disconnected) => {
                self.stdin_tx = None;
                Err(ProbeError::Io("the stdin writer ended".to_owned()))
            }
        }
    }

    fn read_line(&mut self, deadline: Instant) -> Result<Option<String>, ProbeError> {
        if self.cut {
            return Err(ProbeError::Timeout);
        }
        if self.stdout_eof {
            return Ok(None);
        }
        let Some(left) = remaining(deadline) else {
            return Err(self.cut_at_deadline("read"));
        };
        match self.stdout_rx.recv_timeout(left) {
            Ok(Ok(line)) => Ok(Some(line)),
            Ok(Err(e)) => Err(e),
            Err(RecvTimeoutError::Timeout) => Err(self.cut_at_deadline("read")),
            Err(RecvTimeoutError::Disconnected) => {
                self.stdout_eof = true;
                Ok(None)
            }
        }
    }

    fn wait_exit(&mut self, deadline: Instant) -> Result<ExitInfo, ProbeError> {
        if self.cut {
            return Err(ProbeError::Timeout);
        }
        if let Some(exit) = self.exit {
            return Ok(exit);
        }
        let code = self.wait_status(deadline)?;
        let exit = ExitInfo::new(
            code,
            judged_not_installed(&self.not_installed, code, deadline),
        );
        self.exit = Some(exit);
        Ok(exit)
    }

    fn wait_exit_code(&mut self, deadline: Instant) -> Result<Option<i32>, ProbeError> {
        if self.cut {
            return Err(ProbeError::Timeout);
        }
        if let Some(exit) = self.exit {
            return Ok(exit.code());
        }
        self.wait_status(deadline)
    }

    fn close_stdin(&mut self) {
        self.stdin_tx = None;
    }

    fn stderr_tail(&self) -> Vec<String> {
        sync::lock(&self.stderr_tail)
            .lines
            .iter()
            .cloned()
            .collect()
    }

    fn stderr_lines(&mut self, until: Instant) -> u64 {
        // The stderr reader runs apart from the exit wait: once the child has exited, it gets until `until` to read the
        //   pipe to its end; past it (a grandchild holding stderr open), or for a child still running, the count is what
        //   was read.
        let exited = matches!(self.child.try_wait(), Ok(Some(_)));
        loop {
            let tail = sync::lock(&self.stderr_tail);
            if tail.ended || !exited {
                return tail.total_lines;
            }
            drop(tail);
            let Some(left) = remaining(until) else {
                return sync::lock(&self.stderr_tail).total_lines;
            };
            thread::sleep(left.min(WAIT_POLL));
        }
    }
}

/// Tree kill + bounded wait for exit. Sends kill even to a child that exited normally — the child may have left a grandchild.
impl Drop for OsProbeChild {
    fn drop(&mut self) {
        self.kill_tree();
        self.stdin_tx = None;
        let pid = self.child.id();
        if !self.wait_tree_gone(KILL_WAIT) {
            tracing::warn!(
                pid,
                wait_ms = KILL_WAIT.as_millis() as u64,
                coverage_complete = self.tree.coverage_complete(),
                "usage query process tree: exit could not be confirmed within the wait cap after kill — the scratch folder may remain"
            );
        }
        let stderr_lines = sync::lock(&self.stderr_tail).total_lines;
        tracing::debug!(pid, stderr_lines, "usage query process cleaned up");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::testing::TempRoot;
    use crate::usage::{
        run_probe_script, ProbeEnv, ProbeScript, ScratchDir, ScriptOutput, ScriptStep,
    };
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use uuid::Uuid;

    const FAR: Duration = Duration::from_secs(20);

    fn far() -> Instant {
        Instant::now() + FAR
    }

    /// A command that runs one shell line — on Windows `cmd.exe /v:on /c` (delayed expansion `!VAR!`), on POSIX `sh -c`.
    fn shell(windows: &str, posix: &str, cwd: &Path) -> ProbeCommand {
        #[cfg(windows)]
        let (program, args) = {
            let _ = posix;
            (
                "cmd.exe",
                vec!["/v:on".to_owned(), "/c".to_owned(), windows.to_owned()],
            )
        };
        #[cfg(unix)]
        let (program, args) = {
            let _ = windows;
            ("sh", vec!["-c".to_owned(), posix.to_owned()])
        };
        ProbeCommand {
            program: program.to_owned(),
            args,
            cwd: cwd.to_path_buf(),
            env_set: Vec::new(),
            env_remove: Vec::new(),
        }
    }

    fn waits_for_stdin(cwd: &Path) -> ProbeCommand {
        shell("set /p L=", "read l", cwd)
    }

    /// A child that does not read stdin and lives for a while (on Windows it places a grandchild `ping`).
    fn ignores_stdin(cwd: &Path) -> ProbeCommand {
        shell("ping -n 30 127.0.0.1 > NUL", "sleep 30", cwd)
    }

    fn eventually(what: &str, mut check: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(5);
        while !check() {
            assert!(
                Instant::now() < until,
                "did not happen within 5 seconds: {what}"
            );
            thread::sleep(WAIT_POLL);
        }
    }

    fn read_to_eof(child: &mut OsProbeChild) -> Vec<String> {
        let mut lines = Vec::new();
        while let Some(line) = child.read_line(far()).expect("read") {
            lines.push(line);
        }
        lines
    }

    // ── Pure helpers ──

    #[test]
    fn capped_reader_splits_lines_cuts_long_ones_and_keeps_the_stream_in_step() {
        let mut reader =
            BufReader::with_capacity(4, Cursor::new(b"ab\r\nabcdefgh\nwxyz\nlast".to_vec()));
        let mut read = |cap| {
            let mut out = Vec::new();
            let end = read_capped_line(&mut reader, cap, &mut out).expect("read");
            if end == LineEnd::Cut {
                skip_rest_of_line(&mut reader).expect("discard the rest");
            }
            (end, out)
        };
        assert_eq!(read(8), (LineEnd::Complete, b"ab\r\n".to_vec()));
        assert_eq!(read(4), (LineEnd::Cut, b"abcd".to_vec()));
        // A line exactly at the bound including the newline is not truncated — the bound counts the newline byte.
        assert_eq!(read(5), (LineEnd::Complete, b"wxyz\n".to_vec()));
        assert_eq!(read(8), (LineEnd::Complete, b"last".to_vec()));
        assert_eq!(read(8), (LineEnd::Eof, Vec::new()));
    }

    /// A read end that blocks until `release` disappears after all the data is given — the stdout of a child that stopped without a newline.
    struct StallingReader {
        data: Cursor<Vec<u8>>,
        release: Receiver<()>,
    }

    impl Read for StallingReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            match self.data.read(buf)? {
                0 => {
                    let _ = self.release.recv();
                    Ok(0)
                }
                n => Ok(n),
            }
        }
    }

    /// ★The moment it hits the bound it is `Io`★ — it does not wait for a newline (= the deadline if none comes). A line that fills the
    ///   bound exactly without a newline and stops is the same.
    #[test]
    fn an_over_long_line_is_reported_before_its_newline_arrives() {
        for len in [STDOUT_LINE_MAX + 1, STDOUT_LINE_MAX] {
            let (release_tx, release) = mpsc::channel();
            let reader = StallingReader {
                data: Cursor::new(vec![b'x'; len]),
                release,
            };
            let (tx, rx) = mpsc::sync_channel(STDOUT_QUEUE);
            let pump = thread::spawn(move || pump_stdout(reader, tx));

            let first = rx.recv_timeout(Duration::from_secs(5));
            assert!(
                matches!(first, Ok(Err(ProbeError::Io(_)))),
                "{len} bytes: Io must come before the newline: {first:?}"
            );
            drop(release_tx);
            pump.join().expect("reader thread");
            assert!(
                rx.recv().is_err(),
                "{len} bytes: nothing more comes after EOF"
            );
        }
    }

    #[test]
    fn line_text_strips_one_line_ending_and_survives_bad_utf8() {
        assert_eq!(line_text(b"x\r\n".to_vec()), "x");
        assert_eq!(line_text(b"x".to_vec()), "x");
        assert_eq!(line_text(vec![b'a', 0xff, b'\n']), "a\u{fffd}");
    }

    #[test]
    fn tail_line_masks_before_it_trims() {
        let token = format!("sk-{}", "a".repeat(30));
        assert_eq!(
            tail_line(format!("key {token}\r\n").as_bytes(), false),
            "key ***"
        );
        // The read bound cut right through the middle of a token — the cut piece cannot be masked, so use only up to before the last whitespace.
        let cut = format!("key {}", &token[..12]);
        assert_eq!(tail_line(cut.as_bytes(), true), "key");
        assert_eq!(tail_line(token.as_bytes(), true), "");
        let long = "x".repeat(STDERR_TAIL_CHARS * 2);
        assert_eq!(
            tail_line(long.as_bytes(), false).chars().count(),
            STDERR_TAIL_CHARS
        );
    }

    #[test]
    fn a_cut_after_the_exit_turns_wait_exit_into_a_timeout() {
        let root = TempRoot::new("probe-cut-after-exit");
        let mut child =
            OsProbeChild::spawn(&shell("exit 3", "exit 3", root.path()), far()).expect("start");
        read_to_eof(&mut child);
        assert_eq!(child.wait_exit(far()).map(|e| e.code()), Ok(Some(3)));
        assert_eq!(
            child.write_line("late", Instant::now()),
            Err(ProbeError::Timeout)
        );
        assert_eq!(child.wait_exit(far()), Err(ProbeError::Timeout));
    }

    #[test]
    fn a_spawn_past_the_deadline_creates_no_process() {
        let root = TempRoot::new("probe-spawn-late");
        let marker = root.path().join("ran");
        let cmd = shell("echo x> ran", "echo x > ran", root.path());
        assert!(matches!(
            OsProbeChild::spawn(&cmd, Instant::now()),
            Err(ProbeError::Timeout)
        ));
        thread::sleep(Duration::from_millis(300));
        assert!(!marker.exists(), "the child ran after the deadline passed");
    }

    // ── Real child ──

    #[test]
    fn a_line_round_trips_through_a_real_child() {
        let root = TempRoot::new("probe-roundtrip");
        let cmd = shell(
            "set /p L=& echo got:!L!",
            r#"read l; echo "got:$l""#,
            root.path(),
        );
        let mut child = OsProbeChild::spawn(&cmd, far()).expect("start");

        child.write_line("hello", far()).expect("write");
        assert_eq!(read_to_eof(&mut child), vec!["got:hello".to_owned()]);
        let exit = child.wait_exit(far()).expect("exit");
        assert_eq!(exit.code(), Some(0));
        assert!(!exit.looks_not_installed());
    }

    #[test]
    fn a_read_past_the_deadline_times_out_and_cuts_the_child() {
        let root = TempRoot::new("probe-read-deadline");
        let mut child = OsProbeChild::spawn(&waits_for_stdin(root.path()), far()).expect("start");

        let started = Instant::now();
        let result = child.read_line(Instant::now() + Duration::from_millis(300));
        assert_eq!(result, Err(ProbeError::Timeout));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "hung past the deadline"
        );
        eventually("child exit after the deadline kill", || child.has_exited());

        assert_eq!(child.write_line("x", far()), Err(ProbeError::Timeout));
        assert_eq!(child.read_line(far()), Err(ProbeError::Timeout));
        assert_eq!(child.wait_exit(far()), Err(ProbeError::Timeout));
    }

    #[test]
    fn an_already_passed_deadline_cuts_without_waiting() {
        let root = TempRoot::new("probe-past-deadline");
        let mut child = OsProbeChild::spawn(&waits_for_stdin(root.path()), far()).expect("start");
        assert_eq!(
            child.write_line("x", Instant::now()),
            Err(ProbeError::Timeout)
        );
        eventually("child exit after the deadline kill", || child.has_exited());
    }

    #[test]
    fn a_child_that_never_reads_stdin_blocks_the_write_until_the_deadline() {
        let root = TempRoot::new("probe-write-blocks");
        let mut child = OsProbeChild::spawn(&ignores_stdin(root.path()), far()).expect("start");
        let huge = "x".repeat(1024 * 1024);

        let started = Instant::now();
        let result = child.write_line(&huge, Instant::now() + Duration::from_millis(500));
        assert_eq!(result, Err(ProbeError::Timeout));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "hung past the deadline"
        );
        eventually("child exit after the deadline kill", || child.has_exited());
    }

    /// The child's share of the test below — respawns this test binary and runs only this item. If the marker env is absent, it does nothing.
    const LINGER_ENV: &str = "ENGRAM_USAGE_PROBE_TEST_LINGER";
    const LINGER_TEST: &str = "usage::process::tests::helper_closes_stdout_and_lingers";

    #[test]
    #[ignore = "test child process role — launched by a_child_that_closes_stdout_but_lives_is_cut_at_the_deadline"]
    fn helper_closes_stdout_and_lingers() {
        if std::env::var_os(LINGER_ENV).is_none() {
            return;
        }
        close_own_stdout();
        thread::sleep(Duration::from_secs(60));
    }

    #[cfg(windows)]
    fn close_own_stdout() {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        let raw = std::io::stdout().as_raw_handle();
        // SAFETY: closes the stdout handle of this test child process once — after closing, nothing is written to stdout.
        drop(unsafe { OwnedHandle::from_raw_handle(raw) });
    }

    #[cfg(unix)]
    fn close_own_stdout() {
        use std::os::unix::io::{FromRawFd, OwnedFd};
        // SAFETY: closes fd 1 of this test child process once — after closing, nothing is written to stdout.
        drop(unsafe { OwnedFd::from_raw_fd(1) });
    }

    #[test]
    fn a_child_that_closes_stdout_but_lives_is_cut_at_the_deadline() {
        let root = TempRoot::new("probe-stdout-closed");
        let exe = std::env::current_exe().expect("test binary path");
        let cmd = ProbeCommand {
            program: exe.to_string_lossy().into_owned(),
            args: [
                "--ignored",
                "--exact",
                LINGER_TEST,
                "--nocapture",
                "--test-threads=1",
            ]
            .map(str::to_owned)
            .to_vec(),
            cwd: root.path().to_path_buf(),
            env_set: vec![(LINGER_ENV.to_owned(), "1".to_owned())],
            env_remove: Vec::new(),
        };
        let mut child = OsProbeChild::spawn(&cmd, far()).expect("start");

        read_to_eof(&mut child);
        let started = Instant::now();
        let result = child.wait_exit(Instant::now() + Duration::from_millis(500));
        assert_eq!(
            result,
            Err(ProbeError::Timeout),
            "the child that closed stdout already exited"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "hung past the deadline"
        );
        eventually("child exit after the deadline kill", || child.has_exited());
    }

    /// ★The whole tree ends★ — down to the shell's children (grandchild `ping` · console host). It is spawned suspended, put into the
    ///   tree, then woken, so even a grandchild spawned right away does not leave the tree. Drop waits for the exits only up to
    ///   [`KILL_WAIT`], so the test waits on the pinned processes themselves; the limit here is a hang guard, shorter than the
    ///   grandchild's own life (~29 s), so a tree nobody killed fails it.
    #[cfg(windows)]
    #[test]
    fn drop_kills_the_whole_tree() {
        use engram_dashboard_base::testing::wait_until;
        use engram_dashboard_platform::process::{process_creation_time, subtree, ProcessIdentity};
        use engram_dashboard_platform::testing::{is_ping, HeldProcess};

        let root = TempRoot::new("probe-tree");
        let child = OsProbeChild::spawn(&ignores_stdin(root.path()), far()).expect("start");
        let pid = child.pid();
        // Not `child_pids`: a stale ppid lists processes older than a reused root PID as its children (T-145 — boot-time
        //   csrss/winlogon, outside the Job). `subtree` keeps only descendants born after their parent — the wait and the
        //   snapshot read the same walk, so an older orphan `ping` cannot end the wait early.
        let start = process_creation_time(pid).expect("the root's start time");
        let root_id = ProcessIdentity {
            pid,
            start_time: start,
        };
        eventually("grandchild ping came up", || {
            subtree(pid, start)
                .iter()
                .any(|d| d.pid != pid && is_ping(d.pid))
        });
        let descendants = subtree(pid, start);
        assert!(
            descendants.iter().any(|d| d.pid != pid && is_ping(d.pid)),
            "the grandchild ping is in the subtree: {descendants:?}"
        );
        // Pinned by handle, so "exited" is about that very process (T-145, T-115). The root is our live child, so it must pin; a
        //   descendant already gone is skipped, and one that cannot be pinned for any other reason fails the test (`unless_gone`).
        let held_root = HeldProcess::pin(root_id)
            .unless_gone()
            .expect("the direct child is alive before drop");
        let held: Vec<HeldProcess> = descendants
            .iter()
            .filter(|d| **d != root_id)
            .filter_map(|d| HeldProcess::pin(*d).unless_gone())
            .collect();
        assert!(
            held.iter().any(|h| is_ping(h.pid())),
            "the grandchild ping was pinned: {descendants:?}"
        );

        drop(child);
        let alive = || -> Vec<u32> {
            std::iter::once(&held_root)
                .chain(&held)
                .filter(|h| !h.exited())
                .map(HeldProcess::pid)
                .collect()
        };
        assert!(
            wait_until(Duration::from_secs(10), || alive().is_empty()),
            "alive after drop: {:?} (root {pid})",
            alive()
        );
    }

    /// The environment variable that turns [`slow_exit_parent`] and [`slow_exit_helper`] on — the path of the file the helper writes
    ///   its pid to once its memory is touched.
    #[cfg(windows)]
    const SLOW_EXIT_READY: &str = "ENGRAM_USAGE_PROBE_TEST_SLOW_EXIT_READY";

    /// The root of the test below (this test binary re-executed) — a no-op unless [`SLOW_EXIT_READY`] is set. It launches
    ///   [`slow_exit_helper`] as its own child, so the helper is a grandchild without a shell in between: `cmd /c` would split a test
    ///   binary path that contains spaces. The helper shares this root's stderr and runs `--nocapture`, so its panic reaches it.
    #[cfg(windows)]
    #[test]
    #[ignore = "test child process role — launched by drop_waits_for_a_slow_exiting_grandchild"]
    fn slow_exit_parent() {
        if std::env::var_os(SLOW_EXIT_READY).is_none() {
            return;
        }
        let exe = std::env::current_exe().expect("test binary path");
        let _helper = std::process::Command::new(exe)
            .args([
                "--ignored",
                "--exact",
                "usage::process::tests::slow_exit_helper",
                "--test-threads=1",
                "--nocapture",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("launch the slow-exiting helper");
        thread::sleep(Duration::from_secs(60));
    }

    /// The slow-to-exit grandchild of the test below, launched by [`slow_exit_parent`] — a no-op unless [`SLOW_EXIT_READY`] is set. It
    ///   touches 1 GiB, so tearing down its address space after the kill takes tens of ms (measured, S54 diagnosis): after the root
    ///   has exited and the group's count reads 0.
    #[cfg(windows)]
    #[test]
    #[ignore = "test child process role — launched by drop_waits_for_a_slow_exiting_grandchild"]
    fn slow_exit_helper() {
        let Some(ready) = std::env::var_os(SLOW_EXIT_READY) else {
            return;
        };
        let memory = vec![1u8; 1 << 30];
        std::hint::black_box(&memory);
        let ready = std::path::PathBuf::from(ready);
        let staged = ready.with_extension("tmp");
        std::fs::write(&staged, std::process::id().to_string()).expect("write the ready file");
        std::fs::rename(&staged, &ready).expect("publish the ready file");
        thread::sleep(Duration::from_secs(60));
    }

    /// ADR-0454: drop returns only after a slow-to-exit grandchild has exited, not when the root has and the group's count reads 0.
    ///   Margin: the helper exits ~0.1 s after the kill (measured), well within [`KILL_WAIT`] (2 s) — past it drop would return
    ///   with the warning and this test would fail. The pass direction is deterministic; the count-only check failed this with high
    ///   probability, not with certainty. The root and the helper run `--nocapture` into the probe's stderr, so a failed launch shows
    ///   its cause in the ready timeout's message (the probe's stderr tail).
    #[cfg(windows)]
    #[test]
    fn drop_waits_for_a_slow_exiting_grandchild() {
        use engram_dashboard_platform::process::{process_creation_time, ProcessIdentity};
        use engram_dashboard_platform::testing::HeldProcess;

        let root = TempRoot::new("probe-slow-exit");
        let ready = root.path().join("ready");
        let exe = std::env::current_exe().expect("test binary path");
        let cmd = ProbeCommand {
            program: exe.to_string_lossy().into_owned(),
            args: [
                "--ignored",
                "--exact",
                "usage::process::tests::slow_exit_parent",
                "--test-threads=1",
                "--nocapture",
            ]
            .map(str::to_owned)
            .to_vec(),
            cwd: root.path().to_path_buf(),
            env_set: vec![(
                SLOW_EXIT_READY.to_owned(),
                ready.to_string_lossy().into_owned(),
            )],
            env_remove: Vec::new(),
        };
        let child = OsProbeChild::spawn(&cmd, far()).expect("start");
        let until = Instant::now() + Duration::from_secs(10);
        let helper: u32 = loop {
            let pid = std::fs::read_to_string(&ready)
                .ok()
                .and_then(|text| text.trim().parse().ok());
            if let Some(pid) = pid {
                break pid;
            }
            assert!(
                Instant::now() < until,
                "no ready file from the helper within 10 s — the root's stderr tail: {:?}",
                child.stderr_tail()
            );
            thread::sleep(Duration::from_millis(20));
        };
        let start = process_creation_time(helper).expect("the helper's start time");
        let held = HeldProcess::pin(ProcessIdentity {
            pid: helper,
            start_time: start,
        })
        .unless_gone()
        .expect("the helper is alive before drop");

        drop(child);
        assert!(
            held.exited(),
            "the slow-exiting grandchild is alive after drop returned"
        );
    }

    #[test]
    fn a_missing_program_is_not_installed() {
        let root = TempRoot::new("probe-missing");
        let cmd = ProbeCommand {
            program: format!("engram-no-such-program-{}", Uuid::new_v4().simple()),
            args: Vec::new(),
            cwd: root.path().to_path_buf(),
            env_set: Vec::new(),
            env_remove: Vec::new(),
        };
        assert!(matches!(
            OsProbeChild::spawn(&cmd, far()),
            Err(ProbeError::NotInstalled)
        ));
    }

    #[cfg(windows)]
    fn cmd_c(target: &str, cwd: &Path) -> ProbeCommand {
        ProbeCommand {
            program: "cmd.exe".to_owned(),
            args: vec!["/c".to_owned(), target.to_owned(), "--flag".to_owned()],
            cwd: cwd.to_path_buf(),
            env_set: Vec::new(),
            env_remove: Vec::new(),
        }
    }

    /// `cmd.exe /c <missing name>` does start — the exit status after the failure carries 「missing」 (the exit code is 1 on this PC, so the
    ///   code alone cannot tell).
    #[cfg(windows)]
    #[test]
    fn cmd_with_a_missing_target_spawns_and_its_exit_says_not_installed() {
        let root = TempRoot::new("probe-missing-cmd");
        let missing = format!("engram-no-such-program-{}", Uuid::new_v4().simple());
        let mut child = OsProbeChild::spawn(&cmd_c(&missing, root.path()), far()).expect("start");
        assert_eq!(read_to_eof(&mut child), Vec::<String>::new());
        let exit = child.wait_exit(far()).expect("exit");
        assert_ne!(exit.code(), Some(0));
        assert!(exit.looks_not_installed(), "{exit:?}");
    }

    /// A wait for exit without a decision neither makes a decision nor keeps an exit without a decision — the later `wait_exit` decides.
    #[cfg(windows)]
    #[test]
    fn the_unjudged_wait_leaves_the_judgment_to_wait_exit() {
        let root = TempRoot::new("probe-unjudged-wait");
        let target = format!("engram-probe-gone-{}", Uuid::new_v4().simple());
        let shim = root.path().join(format!("{target}.cmd"));
        std::fs::write(&shim, "@exit 1").expect("shim");
        let mut child = OsProbeChild::spawn(&cmd_c(&target, root.path()), far()).expect("start");
        read_to_eof(&mut child);
        assert_eq!(child.wait_exit_code(far()).expect("exit"), Some(1));
        // The target disappears in the meantime — if the wait for exit had decided and kept it, it would harden to 「exists」 and the later
        //   decision would be false.
        std::fs::remove_file(&shim).expect("remove the target");
        assert!(child.wait_exit(far()).expect("exit").looks_not_installed());
    }

    /// Even if a target that exists fails by itself, that is not 「missing」 — the decision stands only after the target has been looked for.
    #[cfg(windows)]
    #[test]
    fn a_present_cmd_target_that_fails_is_not_mistaken_for_not_installed() {
        let root = TempRoot::new("probe-present-cmd");
        let bin = root.path().join("bin");
        std::fs::create_dir(&bin).expect("bin");
        std::fs::write(bin.join("engram-probe-fail.cmd"), "@exit 5").expect("shim");
        let mut cmd = cmd_c("engram-probe-fail", root.path());
        cmd.env_set = vec![("PATH".to_owned(), bin.to_string_lossy().into_owned())];
        let mut child = OsProbeChild::spawn(&cmd, far()).expect("start");
        assert_eq!(read_to_eof(&mut child), Vec::<String>::new());
        let exit = child.wait_exit(far()).expect("exit");
        assert_eq!(exit.code(), Some(5));
        assert!(!exit.looks_not_installed());
    }

    #[test]
    fn an_ordinary_exit_code_is_not_mistaken_for_not_installed() {
        let root = TempRoot::new("probe-exit-code");
        let mut child =
            OsProbeChild::spawn(&shell("exit 3", "exit 3", root.path()), far()).expect("start");
        assert_eq!(read_to_eof(&mut child), Vec::<String>::new());
        let exit = child.wait_exit(far()).expect("exit");
        assert_eq!(exit.code(), Some(3));
        assert!(!exit.looks_not_installed());
        assert!(matches!(
            child.write_line("late", far()),
            Err(ProbeError::Io(_))
        ));
    }

    #[test]
    fn a_missing_cwd_is_a_spawn_error_not_not_installed() {
        let root = TempRoot::new("probe-missing-cwd");
        let cmd = shell("exit 0", "exit 0", &root.path().join("absent"));
        assert!(matches!(
            OsProbeChild::spawn(&cmd, far()),
            Err(ProbeError::Spawn(_))
        ));
    }

    #[test]
    fn env_set_and_env_remove_reach_the_child() {
        let root = TempRoot::new("probe-env");
        #[cfg(windows)]
        let inherited = "WINDIR";
        #[cfg(unix)]
        let inherited = "HOME";
        let mut cmd = shell(
            "echo [!ENGRAM_PROBE_SET!][!ENGRAM_PROBE_BOTH!]& if defined WINDIR (echo removed:no) else (echo removed:yes)",
            r#"echo "[$ENGRAM_PROBE_SET][$ENGRAM_PROBE_BOTH]"; if [ -n "${HOME+x}" ]; then echo removed:no; else echo removed:yes; fi"#,
            root.path(),
        );
        cmd.env_set = vec![
            ("ENGRAM_PROBE_SET".to_owned(), "one".to_owned()),
            ("ENGRAM_PROBE_BOTH".to_owned(), "kept".to_owned()),
        ];
        cmd.env_remove = vec![inherited.to_owned(), "ENGRAM_PROBE_BOTH".to_owned()];
        let mut child = OsProbeChild::spawn(&cmd, far()).expect("start");

        assert_eq!(
            read_to_eof(&mut child),
            vec!["[one][kept]".to_owned(), "removed:yes".to_owned()]
        );
    }

    #[test]
    fn stderr_tail_keeps_the_last_lines_masked() {
        let root = TempRoot::new("probe-stderr");
        let token = format!("sk-{}", "b".repeat(30));
        let cmd = shell(
            &format!("(for /l %i in (1,1,12) do @echo line%i 1>&2)& echo key {token} 1>&2"),
            &format!(
                r#"for i in 1 2 3 4 5 6 7 8 9 10 11 12; do echo "line$i" >&2; done; echo "key {token}" >&2"#
            ),
            root.path(),
        );
        let mut child = OsProbeChild::spawn(&cmd, far()).expect("start");
        read_to_eof(&mut child);
        child.wait_exit(far()).expect("exit");
        assert_eq!(
            child.stderr_lines(far()),
            13,
            "an exited child's count waits for the reader to finish"
        );

        eventually("last stderr line", || {
            child
                .stderr_tail()
                .last()
                .is_some_and(|line| line.starts_with("key"))
        });
        let tail: Vec<String> = child
            .stderr_tail()
            .iter()
            .map(|line| line.trim_end().to_owned())
            .collect();
        assert_eq!(tail.len(), STDERR_TAIL_LINES);
        assert_eq!(tail.first().map(String::as_str), Some("line6"));
        assert_eq!(tail.last().map(String::as_str), Some("key ***"));
    }

    /// Windows cannot delete a folder the child holds as its working folder — dropping the child first lets it be deleted.
    #[test]
    fn a_scratch_dir_used_as_cwd_is_deleted_after_the_child_is_dropped() {
        let root = TempRoot::new("probe-scratch-cwd");
        let scratch = ScratchDir::create(root.path()).expect("scratch folder");
        let path = scratch.path().to_path_buf();
        let child = OsProbeChild::spawn(&waits_for_stdin(&path), far()).expect("start");

        drop(child);
        drop(scratch);
        assert!(
            !path.exists(),
            "the scratch folder remained after the child was cut off"
        );
    }

    // ── run_probe_script over the real spawner ──

    fn probe_script(
        program: &str,
        args: Vec<String>,
        env_set: Vec<(String, String)>,
    ) -> ProbeScript {
        ProbeScript {
            program: program.to_owned(),
            args,
            env_set,
            env_remove: Vec::new(),
            env_remove_prefixes: Vec::new(),
            env_keep: Vec::new(),
            files: Vec::new(),
            steps: Vec::new(),
            grace: Duration::from_secs(2),
        }
    }

    fn run_script(script: &ProbeScript, root: &Path) -> Result<ScriptOutput, ProbeError> {
        run_probe_script(
            script,
            &ProbeEnv {
                spawner: &OsProbeSpawner,
                deadline: far(),
                scratch_root: root,
            },
        )
    }

    /// A program reachable only as a script in its own `bin` folder under `root` — a Windows `.cmd` shim (as npm installs
    ///   claude and codex), elsewhere an executable `sh` script. Started, it leaves `bin/started.txt` and prints
    ///   `shim-ran <first argument>`. Answers its name and the folder for the child's `PATH`.
    fn script_shim(root: &Path) -> (String, PathBuf) {
        let bin = root.join("bin");
        std::fs::create_dir(&bin).expect("bin");
        let name = format!("engram-probe-tool-{}", Uuid::new_v4().simple());
        #[cfg(windows)]
        std::fs::write(
            bin.join(format!("{name}.cmd")),
            "@echo started> \"%~dp0started.txt\"\r\n@echo shim-ran %1\r\n",
        )
        .expect("shim");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let script = bin.join(&name);
            std::fs::write(
                &script,
                "#!/bin/sh\necho started > \"${0%/*}/started.txt\"\necho \"shim-ran $1\"\n",
            )
            .expect("script");
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
                .expect("executable");
        }
        (name, bin)
    }

    /// A probe of the [`script_shim`] with `arg`, waiting for its line.
    fn shim_probe(name: &str, bin: &Path, arg: String) -> ProbeScript {
        let mut script = probe_script(
            name,
            vec![arg],
            vec![("PATH".to_owned(), bin.to_string_lossy().into_owned())],
        );
        script.steps = vec![ScriptStep::WaitFor {
            text: "shim-ran".to_owned(),
            timeout: FAR,
        }];
        script
    }

    /// A probe program found on the child's `PATH` only as a script — a Windows `.cmd` shim, as npm installs claude and
    ///   codex — starts and gets its argument (ADR-0439). Elsewhere the script is an executable file and starts directly.
    #[test]
    fn a_probe_program_reachable_only_as_a_script_shim_starts() {
        let root = TempRoot::new("probe-shim");
        let (name, bin) = script_shim(root.path());
        let script = shim_probe(&name, &bin, "probe-arg".to_owned());
        let out = run_script(&script, root.path()).expect("the shim started");
        assert_eq!(out.stdout_lines, ["shim-ran probe-arg"]);
        assert_eq!(out.exit.map(|exit| exit.code()), Some(Some(0)));
    }

    /// A shim whose console line would pass `cmd.exe`'s 8191-unit limit is refused before anything starts (Windows); a
    ///   directly started script has no such line and starts.
    #[test]
    fn a_shim_probe_whose_console_line_is_too_long_starts_nothing() {
        let root = TempRoot::new("probe-shim-long");
        let (name, bin) = script_shim(root.path());
        let got = run_script(&shim_probe(&name, &bin, "x".repeat(8_000)), root.path());
        if cfg!(windows) {
            assert!(
                matches!(&got, Err(ProbeError::Spawn(why)) if why.contains("8191")),
                "{got:?}"
            );
            assert!(!bin.join("started.txt").exists(), "the shim started");
        } else {
            got.expect("a direct script has no console line");
            assert!(bin.join("started.txt").exists());
        }
    }

    /// A guest argument the console-line rule refuses (an unquoted `&`, which `cmd.exe` would run as a second command)
    ///   starts nothing (Windows); a directly started script gets it unchanged.
    #[test]
    fn a_shim_probe_argument_the_console_line_refuses_starts_nothing() {
        let root = TempRoot::new("probe-shim-refused");
        let (name, bin) = script_shim(root.path());
        let got = run_script(&shim_probe(&name, &bin, "a&b".to_owned()), root.path());
        if cfg!(windows) {
            assert!(
                matches!(&got, Err(ProbeError::Spawn(why)) if why.contains("a&b")),
                "{got:?}"
            );
            assert!(!bin.join("started.txt").exists(), "the shim started");
        } else {
            assert_eq!(got.expect("started").stdout_lines, ["shim-ran a&b"]);
        }
    }

    fn key(program: &str, path: &str) -> LookupKey {
        LookupKey {
            program: program.to_owned(),
            path: Some(path.into()),
            pathext: None,
            cwd: None,
        }
    }

    /// The key of a real probe command: `program` on a `PATH` of `entries`, run in the scratch folder `cwd`.
    fn probe_key(program: &str, entries: &[&Path], cwd: &str) -> LookupKey {
        LookupKey::of(&ProbeCommand {
            program: program.to_owned(),
            args: Vec::new(),
            cwd: PathBuf::from(cwd),
            env_set: vec![(
                "PATH".to_owned(),
                std::env::join_paths(entries)
                    .expect("a PATH")
                    .to_string_lossy()
                    .into_owned(),
            )],
            env_remove: Vec::new(),
        })
    }

    fn found(path: &str) -> Lookup {
        Ok(ResolvedProgram {
            path: PathBuf::from(path),
            shim: false,
        })
    }

    /// A lookup that does not answer gives the query up at its deadline (ADR-0439); while it stays stuck, a second query of
    ///   the same key waits for it up to its own deadline and starts no lookup, a query with another `PATH` gets its own
    ///   answer, and once the stuck lookup ends the key is free again.
    #[test]
    fn a_stalled_lookup_gives_up_at_the_deadline_and_blocks_no_other_path() {
        let name = format!("engram-stalled-{}", Uuid::new_v4().simple());
        let (release, stalled) = mpsc::channel::<()>();
        let started = Instant::now();
        let got = lookup_within(
            key(&name, "a"),
            started + Duration::from_millis(200),
            move || {
                let _ = stalled.recv_timeout(FAR);
                found("late")
            },
        );
        let took = started.elapsed();
        assert_eq!(got, Err(ProbeError::Timeout));
        assert!(
            took >= Duration::from_millis(200) && took < Duration::from_secs(2),
            "{took:?}"
        );
        let ran = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&ran);
        let again = Instant::now();
        let joined = lookup_within(
            key(&name, "a"),
            again + Duration::from_millis(200),
            move || {
                seen.store(true, Ordering::SeqCst);
                found("second")
            },
        );
        assert_eq!(joined, Err(ProbeError::Timeout));
        assert!(
            again.elapsed() >= Duration::from_millis(200),
            "the joined query did not wait"
        );
        assert!(!ran.load(Ordering::SeqCst), "a second lookup started");
        assert_eq!(
            lookup_within(key(&name, "b"), far(), || found("other")),
            Ok(found("other"))
        );
        release.send(()).expect("release the stalled lookup");
        eventually("the stalled lookup ended", || {
            !sync::lock(&LOOKUPS_IN_FLIGHT).contains_key(&key(&name, "a"))
        });
        assert_eq!(
            lookup_within(key(&name, "a"), far(), || found("fresh")),
            Ok(found("fresh"))
        );
    }

    /// Two queries of one program on one absolute-entry `PATH`, each in its own scratch folder as real probes run, have one
    ///   key and both get the one lookup's answer.
    #[test]
    fn concurrent_queries_in_different_scratch_folders_share_one_lookup() {
        let name = format!("engram-shared-{}", Uuid::new_v4().simple());
        let bin = std::env::temp_dir();
        let key_in = |scratch: &str| probe_key(&name, &[&bin], scratch);
        assert_eq!(key_in("scratch-1"), key_in("scratch-2"));
        let runs = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (release, held) = mpsc::channel::<()>();
        let query = |scratch: &str, held: Option<Receiver<()>>| {
            let runs = Arc::clone(&runs);
            let key = key_in(scratch);
            thread::spawn(move || {
                lookup_within(key, far(), move || {
                    runs.fetch_add(1, Ordering::SeqCst);
                    if let Some(held) = held {
                        let _ = held.recv_timeout(FAR);
                    }
                    found("one")
                })
            })
        };
        // The map, the lookup thread and each waiting query hold the pending lookup.
        let holders = || {
            sync::lock(&LOOKUPS_IN_FLIGHT)
                .get(&key_in("any"))
                .map_or(0, Arc::strong_count)
        };
        let first = query("scratch-1", Some(held));
        eventually("the first query waits", || holders() == 3);
        let second = query("scratch-2", None);
        eventually("the second query waits on the same lookup", || {
            holders() == 4
        });
        release.send(()).expect("release the lookup");
        assert_eq!(first.join().expect("first"), Ok(found("one")));
        assert_eq!(second.join().expect("second"), Ok(found("one")));
        assert_eq!(runs.load(Ordering::SeqCst), 1, "one lookup ran");
    }

    /// A lookup that depends on its folder (a relative `PATH` entry) keys the folder; while one is stuck, a query of the
    ///   same program and `PATH` in another folder starts none and answers `Timeout` at once — one thread per stuck
    ///   program and `PATH`, not per query.
    #[test]
    fn a_folder_dependent_lookup_holds_one_thread_per_program_and_path() {
        let name = format!("engram-relative-{}", Uuid::new_v4().simple());
        let bin = std::env::temp_dir();
        let entries: [&Path; 2] = [&bin, Path::new("rel")];
        let one = probe_key(&name, &entries, "scratch-1");
        let two = probe_key(&name, &entries, "scratch-2");
        assert_ne!(one, two, "the folder is part of a folder-dependent key");
        let (release, stalled) = mpsc::channel::<()>();
        let got = lookup_within(
            one.clone(),
            Instant::now() + Duration::from_millis(100),
            move || {
                let _ = stalled.recv_timeout(FAR);
                found("late")
            },
        );
        assert_eq!(got, Err(ProbeError::Timeout));
        let ran = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&ran);
        let started = Instant::now();
        let other = lookup_within(two, far(), move || {
            seen.store(true, Ordering::SeqCst);
            found("second")
        });
        assert_eq!(other, Err(ProbeError::Timeout));
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "it waited instead of answering at once"
        );
        assert!(!ran.load(Ordering::SeqCst), "a second lookup started");
        release.send(()).expect("release the stalled lookup");
        eventually("the stalled lookup ended", || {
            !sync::lock(&LOOKUPS_IN_FLIGHT).contains_key(&one)
        });
    }

    /// An answer that is there only once the query's deadline has passed is a `Timeout` — not the answer, nor a start
    ///   failure — while one in time is the answer.
    #[test]
    fn an_answer_after_the_deadline_is_a_timeout() {
        let answered = |lookup: Lookup| Pending {
            state: Mutex::new(PendingState::Answered(lookup)),
            done: Condvar::new(),
        };
        let passed = Instant::now();
        thread::sleep(Duration::from_millis(5));
        let missing: Lookup = Err("not found".to_owned());
        assert_eq!(
            await_answer(&answered(missing.clone()), passed, "p"),
            Err(ProbeError::Timeout)
        );
        let ended = Pending {
            state: Mutex::new(PendingState::Ended),
            done: Condvar::new(),
        };
        assert_eq!(await_answer(&ended, passed, "p"), Err(ProbeError::Timeout));
        assert_eq!(
            await_answer(&answered(missing.clone()), far(), "p"),
            Ok(missing)
        );
    }

    fn stalled_resolve(
        program: &str,
        env_set: &[(String, String)],
        env_remove: &[String],
        cwd: &Path,
    ) -> Result<ResolvedProgram, String> {
        thread::sleep(Duration::from_secs(3));
        resolve_program(program, env_set, env_remove, cwd)
    }

    /// A resolved spawn whose lookup stalls answers `Timeout` at its deadline, not when the lookup returns.
    #[test]
    fn a_resolved_spawn_whose_lookup_stalls_answers_at_its_deadline() {
        let root = TempRoot::new("probe-stalled-resolve");
        let cmd = shell("echo x> started.txt", "echo x > started.txt", root.path());
        let started = Instant::now();
        let got = OsProbeChild::spawn_resolved_with(
            &cmd,
            started + Duration::from_millis(300),
            stalled_resolve,
        );
        let took = started.elapsed();
        assert!(matches!(got, Err(ProbeError::Timeout)));
        assert!(took < Duration::from_millis(1_500), "{took:?}");
    }

    /// A launch that is ready only after the deadline (its lookup answered late) starts nothing.
    #[test]
    fn a_launch_ready_only_after_the_deadline_starts_nothing() {
        let root = TempRoot::new("probe-late-launch");
        let cmd = shell("echo x> started.txt", "echo x > started.txt", root.path());
        let got = OsProbeChild::start(&cmd, Instant::now() + Duration::from_millis(150), |cmd| {
            thread::sleep(Duration::from_millis(300));
            Ok(LaunchCommand::Direct {
                program: cmd.program.clone(),
                args: cmd.args.clone(),
            })
        });
        assert!(matches!(got, Err(ProbeError::Timeout)));
        thread::sleep(Duration::from_millis(300));
        assert!(!root.path().join("started.txt").exists(), "it started");
    }

    /// A program that resolves to a binary starts as itself with its args.
    #[test]
    fn a_probe_program_that_resolves_to_a_binary_starts_directly() {
        let root = TempRoot::new("probe-direct");
        let cmd = shell("echo direct", "echo direct", root.path());
        let out = run_script(
            &probe_script(&cmd.program, cmd.args, Vec::new()),
            root.path(),
        )
        .expect("started");
        assert_eq!(out.stdout_lines, ["direct"]);
        assert_eq!(out.exit.map(|exit| exit.code()), Some(Some(0)));
    }

    /// A probe program not on the child's `PATH` is not installed — found before anything starts.
    #[test]
    fn a_probe_program_missing_from_the_path_is_not_installed() {
        let root = TempRoot::new("probe-unresolved");
        let script = probe_script(
            &format!("engram-no-such-program-{}", Uuid::new_v4().simple()),
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(
            run_script(&script, root.path()),
            Err(ProbeError::NotInstalled)
        );
    }

    #[test]
    fn the_spawner_hands_out_a_working_child() {
        let root = TempRoot::new("probe-spawner");
        let cmd = shell("echo ready", "echo ready", root.path());
        let mut child = OsProbeSpawner.spawn(&cmd, far()).expect("start");
        assert_eq!(child.read_line(far()), Ok(Some("ready".to_owned())));
        assert_eq!(child.read_line(far()), Ok(None));
    }
}

//! Query test double — a fake [`ProbeSpawner`] driven by script, and a test temp root. Used by vendor-querier unit tests to measure
//! conversation · deadline · kill without a real CLI.
//!
//! ```ignore
//! let root = TempRoot::new("vendor-probe");
//! let spawner = ScriptedSpawner::new(
//!     ChildScript::new()
//!         .line(r#"{"type":"system"}"#)
//!         // Builds the response by looking at the line the prober wrote (which carries the request id).
//!         .reply(|written| response_for(&written[0])),
//! );
//! let env = ProbeEnv {
//!     spawner: &spawner,
//!     deadline: Instant::now() + Duration::from_secs(5),
//!     scratch_root: root.path(),
//! };
//! let obs = PROBE.query(&env).expect("query");
//! assert!(!spawner.commands()[0].args.iter().any(|a| a == "--forbidden"));
//! assert!(spawner.stdin_closed() && spawner.child_dropped());
//! ```
//!
//! Script semantics — the same rules as the real [`super::OsProbeSpawner`]:
//!   - An action past its deadline is immediately `Timeout` and recorded as a 「deadline kill」; once cut, everything is `Timeout`.
//!   - 「hang」 (`hang_after_lines` · `block_writes` · `never_exit`) **really sleeps until the deadline**, so hang tests supply a short deadline.
//!     ★A deadline farther than [`FAKE_HANG_MAX`] panics★ — the querier made its own far deadline instead of passing `env.deadline`.
//!   - A write is accepted and recorded unless hang or failure (`fail_writes`) (inspect with [`ScriptedSpawner::written`]); after
//!     `close_stdin` it is `Io`. The script continues after stdin closes — 「ends when closed」 is the default (immediate EOF · exit), 「does
//!     not end when closed」 is a hang.
//!   - A `spawn` past its deadline skips the script and is `Timeout` (the command is recorded).
//!   - One child — a second `spawn` panics.

use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::{ExitInfo, ProbeChild, ProbeCommand, ProbeError, ProbeSpawner};

/// The longest time a fake child can sleep as a 「hang」.
pub(crate) const FAKE_HANG_MAX: Duration = Duration::from_secs(5);

pub(crate) struct TempRoot {
    path: PathBuf,
}

impl TempRoot {
    pub(crate) fn new(label: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("engram-usage-{label}-{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&path).expect("test scratch root");
        Self { path }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

type ReplyFn = Box<dyn FnOnce(&[String]) -> String + Send>;

enum Out {
    Line(String),
    Reply(ReplyFn),
}

enum StdoutEnd {
    Eof,
    Hang,
}

enum Exit {
    Now(ExitInfo),
    Never,
}

/// The script of one fake child. Default = accepts writes · no lines · stdout EOF right away · exit code 0.
pub(crate) struct ChildScript {
    stdout: VecDeque<Out>,
    stdout_end: StdoutEnd,
    block_writes: bool,
    fail_writes: bool,
    exit: Exit,
    stderr_tail: Vec<String>,
    /// `None` = [`ProbeChild::stderr_lines`] counts the tail.
    stderr_written: Option<u64>,
    /// A descendant holds stderr open: [`ProbeChild::stderr_lines`] waits out its bound.
    stderr_held: bool,
}

impl Default for ChildScript {
    fn default() -> Self {
        Self::new()
    }
}

impl ChildScript {
    pub(crate) fn new() -> Self {
        Self {
            stdout: VecDeque::new(),
            stdout_end: StdoutEnd::Eof,
            block_writes: false,
            fail_writes: false,
            exit: Exit::Now(ExitInfo::new(Some(0), false)),
            stderr_tail: Vec::new(),
            stderr_written: None,
            stderr_held: false,
        }
    }

    pub(crate) fn line(mut self, line: impl Into<String>) -> Self {
        self.stdout.push_back(Out::Line(line.into()));
        self
    }

    /// A line made at the moment it is read — it receives all the lines the querier has written by then (when the request id has to be
    ///   echoed back).
    pub(crate) fn reply(mut self, make: impl FnOnce(&[String]) -> String + Send + 'static) -> Self {
        self.stdout.push_back(Out::Reply(Box::new(make)));
        self
    }

    /// After giving all lines, instead of EOF gives nothing until the deadline (a child that is alive and silent).
    pub(crate) fn hang_after_lines(mut self) -> Self {
        self.stdout_end = StdoutEnd::Hang;
        self
    }

    /// A child that does not read stdin — every `write_line` blocks until the deadline.
    pub(crate) fn block_writes(mut self) -> Self {
        self.block_writes = true;
        self
    }

    /// A child whose stdin is already closed (a shell that has already ended, etc.) — every `write_line` is immediately `Io`.
    pub(crate) fn fail_writes(mut self) -> Self {
        self.fail_writes = true;
        self
    }

    pub(crate) fn exit_code(mut self, code: i32) -> Self {
        self.exit = Exit::Now(ExitInfo::new(Some(code), false));
        self
    }

    /// As if the wrapping shell ended with 「no such command」 ([`ExitInfo::looks_not_installed`]).
    pub(crate) fn exit_not_installed(mut self) -> Self {
        self.exit = Exit::Now(ExitInfo::new(Some(9009), true));
        self
    }

    /// `wait_exit` does not return until the deadline (a child that stays alive after stdout is closed).
    pub(crate) fn never_exit(mut self) -> Self {
        self.exit = Exit::Never;
        self
    }

    pub(crate) fn stderr_tail(mut self, lines: &[&str]) -> Self {
        self.stderr_tail = lines.iter().map(|line| (*line).to_owned()).collect();
        self
    }

    /// stderr stays open past the exit (a descendant holds it): counting it waits until the bound it is given.
    pub(crate) fn stderr_held(mut self) -> Self {
        self.stderr_held = true;
        self
    }

    /// How many stderr lines the child reports it wrote — more than its tail keeps.
    pub(crate) fn stderr_written(mut self, lines: u64) -> Self {
        self.stderr_written = Some(lines);
        self
    }
}

#[derive(Default)]
struct Record {
    commands: Vec<ProbeCommand>,
    /// A spawn came through [`ProbeSpawner::spawn_resolved`].
    resolved: bool,
    written: Vec<String>,
    stdin_closed: bool,
    cut_at_deadline: bool,
    exit_judged: bool,
    dropped: bool,
    /// The bound `stderr_lines` was called with.
    stderr_until: Option<Instant>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct ScriptedSpawner {
    script: Mutex<Option<Result<ChildScript, ProbeError>>>,
    record: Arc<Mutex<Record>>,
}

impl ScriptedSpawner {
    pub(crate) fn new(script: ChildScript) -> Self {
        Self::with(Ok(script))
    }

    /// `spawn` fails with this error (the command is recorded).
    pub(crate) fn failing(err: ProbeError) -> Self {
        Self::with(Err(err))
    }

    fn with(script: Result<ChildScript, ProbeError>) -> Self {
        Self {
            script: Mutex::new(Some(script)),
            record: Arc::new(Mutex::new(Record::default())),
        }
    }

    pub(crate) fn commands(&self) -> Vec<ProbeCommand> {
        lock(&self.record).commands.clone()
    }

    /// Whether the querier asked for the program resolved as a launch's ([`ProbeSpawner::spawn_resolved`]).
    pub(crate) fn spawned_resolved(&self) -> bool {
        lock(&self.record).resolved
    }

    pub(crate) fn written(&self) -> Vec<String> {
        lock(&self.record).written.clone()
    }

    pub(crate) fn stdin_closed(&self) -> bool {
        lock(&self.record).stdin_closed
    }

    /// Which action hit the deadline and caused the tree kill.
    pub(crate) fn cut_at_deadline(&self) -> bool {
        lock(&self.record).cut_at_deadline
    }

    /// Whether the querier called the wait for exit that carries the 「program missing」 decision (`wait_exit`) — `wait_exit_code` is not counted.
    pub(crate) fn exit_judged(&self) -> bool {
        lock(&self.record).exit_judged
    }

    pub(crate) fn child_dropped(&self) -> bool {
        lock(&self.record).dropped
    }

    /// The bound the querier gave [`ProbeChild::stderr_lines`], if it asked.
    pub(crate) fn stderr_waited_until(&self) -> Option<Instant> {
        lock(&self.record).stderr_until
    }
}

impl ProbeSpawner for ScriptedSpawner {
    fn spawn(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        lock(&self.record).commands.push(cmd.clone());
        if Instant::now() >= deadline {
            return Err(ProbeError::Timeout);
        }
        let script = lock(&self.script)
            .take()
            .expect("fake spawner: the script has one child — spawn was called twice in one query");
        let script = script?;
        Ok(Box::new(ScriptedChild {
            script,
            record: self.record.clone(),
            cut: false,
        }))
    }

    /// Records the request and spawns as [`ProbeSpawner::spawn`] — the script stands in for the resolved program.
    fn spawn_resolved(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        lock(&self.record).resolved = true;
        self.spawn(cmd, deadline)
    }
}

struct ScriptedChild {
    script: ChildScript,
    record: Arc<Mutex<Record>>,
    cut: bool,
}

impl ScriptedChild {
    fn gate(&mut self, deadline: Instant) -> Option<ProbeError> {
        if self.cut {
            return Some(ProbeError::Timeout);
        }
        if Instant::now() >= deadline {
            return Some(self.cut());
        }
        None
    }

    fn cut(&mut self) -> ProbeError {
        self.cut = true;
        lock(&self.record).cut_at_deadline = true;
        ProbeError::Timeout
    }

    fn exit_after(&mut self, deadline: Instant) -> Result<ExitInfo, ProbeError> {
        if let Some(err) = self.gate(deadline) {
            return Err(err);
        }
        match self.script.exit {
            Exit::Now(exit) => Ok(exit),
            Exit::Never => Err(self.hang(deadline)),
        }
    }

    fn hang(&mut self, deadline: Instant) -> ProbeError {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(
            left <= FAKE_HANG_MAX,
            "fake child: should sleep through the block until the deadline (after {left:?}) but it is too far — the prober does not seem to pass env.deadline"
        );
        thread::sleep(left);
        self.cut()
    }
}

impl ProbeChild for ScriptedChild {
    fn write_line(&mut self, line: &str, deadline: Instant) -> Result<(), ProbeError> {
        if let Some(err) = self.gate(deadline) {
            return Err(err);
        }
        if lock(&self.record).stdin_closed {
            return Err(ProbeError::Io("stdin was closed".to_owned()));
        }
        if self.script.fail_writes {
            return Err(ProbeError::Io("stdin write failed".to_owned()));
        }
        if self.script.block_writes {
            return Err(self.hang(deadline));
        }
        lock(&self.record).written.push(line.to_owned());
        Ok(())
    }

    fn close_stdin(&mut self) {
        lock(&self.record).stdin_closed = true;
    }

    fn read_line(&mut self, deadline: Instant) -> Result<Option<String>, ProbeError> {
        if let Some(err) = self.gate(deadline) {
            return Err(err);
        }
        match self.script.stdout.pop_front() {
            Some(Out::Line(line)) => Ok(Some(line)),
            Some(Out::Reply(make)) => {
                let written = lock(&self.record).written.clone();
                Ok(Some(make(&written)))
            }
            None => match self.script.stdout_end {
                StdoutEnd::Eof => Ok(None),
                StdoutEnd::Hang => Err(self.hang(deadline)),
            },
        }
    }

    fn wait_exit(&mut self, deadline: Instant) -> Result<ExitInfo, ProbeError> {
        lock(&self.record).exit_judged = true;
        self.exit_after(deadline)
    }

    fn wait_exit_code(&mut self, deadline: Instant) -> Result<Option<i32>, ProbeError> {
        self.exit_after(deadline).map(|exit| exit.code())
    }

    fn stderr_tail(&self) -> Vec<String> {
        self.script.stderr_tail.clone()
    }

    fn stderr_lines(&mut self, until: Instant) -> u64 {
        lock(&self.record).stderr_until = Some(until);
        if self.script.stderr_held {
            thread::sleep(until.saturating_duration_since(Instant::now()));
        }
        self.script
            .stderr_written
            .unwrap_or(self.script.stderr_tail.len() as u64)
    }
}

impl Drop for ScriptedChild {
    fn drop(&mut self) {
        lock(&self.record).dropped = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHORT: Duration = Duration::from_millis(50);

    fn command() -> ProbeCommand {
        ProbeCommand {
            program: "prog".into(),
            args: vec!["--a".into()],
            cwd: PathBuf::from("."),
            env_set: vec![("K".into(), "v".into())],
            env_remove: vec!["GONE".into()],
        }
    }

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    #[test]
    fn a_scripted_conversation_records_what_the_probe_did() {
        let spawner = ScriptedSpawner::new(
            ChildScript::new()
                .line("hello")
                .reply(|written| format!("echo:{}", written.join("|")))
                .exit_code(3)
                .stderr_tail(&["warn"]),
        );
        let mut child = spawner.spawn(&command(), far()).expect("start");
        assert_eq!(child.read_line(far()), Ok(Some("hello".into())));
        child.write_line("req-1", far()).expect("write");
        assert_eq!(child.read_line(far()), Ok(Some("echo:req-1".into())));
        assert_eq!(child.read_line(far()), Ok(None));
        assert_eq!(child.read_line(far()), Ok(None));
        let exit = child.wait_exit(far()).expect("exit");
        assert_eq!(exit.code(), Some(3));
        assert!(!exit.looks_not_installed());
        assert_eq!(child.stderr_tail(), vec!["warn".to_owned()]);
        assert!(!spawner.child_dropped());

        drop(child);
        assert_eq!(spawner.commands(), vec![command()]);
        assert_eq!(spawner.written(), vec!["req-1".to_owned()]);
        assert!(!spawner.cut_at_deadline());
        assert!(spawner.child_dropped());
    }

    #[test]
    fn a_silent_child_is_cut_at_the_deadline_and_stays_cut() {
        let spawner = ScriptedSpawner::new(ChildScript::new().hang_after_lines());
        let mut child = spawner.spawn(&command(), far()).expect("start");
        let started = Instant::now();
        assert_eq!(
            child.read_line(Instant::now() + SHORT),
            Err(ProbeError::Timeout)
        );
        assert!(started.elapsed() >= SHORT, "returned before the deadline");
        assert!(spawner.cut_at_deadline());
        assert_eq!(child.write_line("x", far()), Err(ProbeError::Timeout));
        assert_eq!(child.wait_exit(far()), Err(ProbeError::Timeout));
    }

    #[test]
    fn blocked_writes_and_a_child_that_never_exits_hit_the_deadline() {
        let spawner = ScriptedSpawner::new(ChildScript::new().block_writes());
        let mut child = spawner.spawn(&command(), far()).expect("start");
        assert_eq!(
            child.write_line("x", Instant::now() + SHORT),
            Err(ProbeError::Timeout)
        );
        assert!(spawner.written().is_empty());
        assert!(spawner.cut_at_deadline());

        let spawner = ScriptedSpawner::new(ChildScript::new().never_exit());
        let mut child = spawner.spawn(&command(), far()).expect("start");
        assert_eq!(child.read_line(far()), Ok(None));
        assert_eq!(
            child.wait_exit(Instant::now() + SHORT),
            Err(ProbeError::Timeout)
        );
        assert!(spawner.cut_at_deadline());
    }

    #[test]
    fn a_passed_deadline_cuts_at_once() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("never read"));
        let mut child = spawner.spawn(&command(), far()).expect("start");
        assert_eq!(child.read_line(Instant::now()), Err(ProbeError::Timeout));
        assert!(spawner.cut_at_deadline());
    }

    #[test]
    fn not_installed_and_spawn_failures_are_scriptable() {
        let spawner = ScriptedSpawner::new(ChildScript::new().exit_not_installed());
        let mut child = spawner.spawn(&command(), far()).expect("start");
        assert!(child.wait_exit(far()).expect("exit").looks_not_installed());

        let spawner = ScriptedSpawner::failing(ProbeError::NotInstalled);
        assert!(matches!(
            spawner.spawn(&command(), far()),
            Err(ProbeError::NotInstalled)
        ));
        assert_eq!(
            spawner.commands().len(),
            1,
            "the command of a failed spawn is also recorded"
        );
    }

    #[test]
    fn a_spawn_past_the_deadline_times_out_without_using_the_script() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("hello"));
        assert!(matches!(
            spawner.spawn(&command(), Instant::now()),
            Err(ProbeError::Timeout)
        ));
        assert_eq!(spawner.commands().len(), 1);
        assert!(
            !spawner.cut_at_deadline(),
            "no child was launched, so nothing was cut off either"
        );
        let mut child = spawner
            .spawn(&command(), far())
            .expect("the script is unchanged");
        assert_eq!(child.read_line(far()), Ok(Some("hello".into())));
    }

    #[test]
    fn closing_stdin_is_recorded_and_refuses_later_writes() {
        let spawner = ScriptedSpawner::new(ChildScript::new());
        let mut child = spawner.spawn(&command(), far()).expect("start");
        child.write_line("before", far()).expect("write");
        child.close_stdin();
        assert!(spawner.stdin_closed());
        assert!(matches!(
            child.write_line("after", far()),
            Err(ProbeError::Io(_))
        ));
        assert_eq!(spawner.written(), vec!["before".to_owned()]);
    }

    #[test]
    fn failing_writes_and_the_judging_wait_are_scriptable() {
        let spawner = ScriptedSpawner::new(ChildScript::new().fail_writes().exit_code(4));
        let mut child = spawner.spawn(&command(), far()).expect("start");
        assert!(matches!(
            child.write_line("x", far()),
            Err(ProbeError::Io(_))
        ));
        assert!(spawner.written().is_empty());
        assert_eq!(child.wait_exit_code(far()), Ok(Some(4)));
        assert!(
            !spawner.exit_judged(),
            "a wait without a decision is not counted"
        );
        child.wait_exit(far()).expect("exit");
        assert!(spawner.exit_judged());
    }

    #[test]
    #[should_panic(expected = "too far")]
    fn a_far_deadline_on_a_hang_panics_instead_of_stalling_the_test() {
        let spawner = ScriptedSpawner::new(ChildScript::new().hang_after_lines());
        let mut child = spawner.spawn(&command(), far()).expect("start");
        let _ = child.read_line(far());
    }
}

//! The vendor-neutral seam of active query (probe) — the querier ([`UsageProbe`]) and the child handle ([`ProbeSpawner`]·[`ProbeChild`]).
//!
//! ★Vendor knowledge (command · args · env · conversation shape · cooldown · deadline) is not here★ — each vendor's `usage_probe.rs`
//!   implements [`UsageProbe`]. This module fixes only 「line-by-line talk with one short-lived child within one deadline」.
//!   Real spawner: [`super::OsProbeSpawner`]; test double: `usage::testing`.
// ADR-0004

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{ScratchDir, UsageDetail, UsageObservation, UsageVendorKey};

/// The query policy of one vendor — the values are decided by each vendor backend (the receiving side has no vendor policy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsagePolicy {
    pub cooldown: Duration,
    /// Deadline of one whole query (start · write · read · wait for exit). The receiving side makes [`ProbeEnv::deadline`] from this.
    pub timeout: Duration,
}

/// Classification of a query failure — the receiving side folds it into a visible state; the querier wraps it in [`ProbeFailure`].
///
/// ★String fields go to logs — only sentences we wrote and OS error messages★: no credentials · tokens · env values, and no upstream
///   text (error messages · account identifiers · stderr). Upstream text lives only in [`UsageDetail::upstream`] ([`super::UpstreamText`]).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProbeError {
    #[error("not installed")]
    NotInstalled,
    #[error("unauthenticated")]
    Unauthenticated,
    /// Upstream refused the query as over the limit. `retry_after` = the wait upstream told us (unknown if absent).
    #[error("rate limited")]
    RateLimited { retry_after: Option<Duration> },
    /// This installation · mode has no query feature.
    #[error("unsupported")]
    Unsupported,
    /// The deadline was exceeded — wherever it was exceeded, whether start · write · read · wait for exit, this is the one.
    #[error("timed out")]
    Timeout,
    /// Could not spawn the child (the case where the program is missing is [`ProbeError::NotInstalled`]).
    #[error("spawn failed: {0}")]
    Spawn(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("parse error: {0}")]
    Parse(String),
    /// Upstream gave an error that fits none of the classifications above.
    #[error("upstream error: {0}")]
    Upstream(String),
}

impl ProbeError {
    /// Classification word — [`UsageDetail::kind`] for neutral failures. ★Goes over the wire, shown untranslated★ — a respelling changes
    ///   the visible word.
    pub const fn kind_word(&self) -> &'static str {
        match self {
            Self::NotInstalled => "not_installed",
            Self::Unauthenticated => "unauthenticated",
            Self::RateLimited { .. } => "rate_limited",
            Self::Unsupported => "unsupported",
            Self::Timeout => "timeout",
            Self::Spawn(_) => "spawn",
            Self::Io(_) => "io",
            Self::Parse(_) => "parse",
            Self::Upstream(_) => "upstream",
        }
    }
}

/// The failure of one query — the classification ([`ProbeError`]) and its grounds ([`UsageDetail`]).
///
/// - `detail: None` = classification alone — the receiving side fills [`ProbeError::kind_word`] (a `?` failure at the seam, via
///   `From<ProbeError>`).
/// - ★`Display` = classification phrase + `detail.kind` only — upstream text is not printed★; `Debug` prints its character count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeFailure {
    pub error: ProbeError,
    pub detail: Option<UsageDetail>,
}

impl ProbeFailure {
    pub fn with_detail(error: ProbeError, detail: UsageDetail) -> Self {
        Self {
            error,
            detail: Some(detail),
        }
    }
}

impl From<ProbeError> for ProbeFailure {
    fn from(error: ProbeError) -> Self {
        Self {
            error,
            detail: None,
        }
    }
}

impl fmt::Display for ProbeFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{} [{}]", self.error, detail.kind),
            None => write!(f, "{}", self.error),
        }
    }
}

/// The active querier of one vendor. The singleton lives in each vendor backend.
pub trait UsageProbe: Send + Sync {
    /// The vendor key (canonical spelling) of the entry this querier fills.
    fn key(&self) -> UsageVendorKey;

    fn policy(&self) -> UsagePolicy;

    /// One query. ★blocking★ — the caller calls it on a dedicated thread.
    ///
    /// - The result's `source` is [`super::UsageSource::Active`], and `vendor` is [`UsageProbe::key`].
    /// - ★Call [`ProbeEnv::require_time_left`] first and pass `env.deadline` unchanged to startup and every child action★ — then this returns
    ///   within `deadline + KILL_WAIT` ([`super::KILL_WAIT`]) + the scratch-folder delete retry (~0.2 s). Do not make a longer deadline.
    ///   A plugin harness's prober adds one guest call after the run (its `usage-parse`, at most the harness call cap); its
    ///   run's stderr wait ([`STDERR_DRAIN_WAIT`]) is capped by the deadline, so it adds nothing. The daemon's registry
    ///   prober finds its harness's prober within the same deadline before it runs it.
    /// - Once the answer is received, end the child with [`finish_after_answer`].
    /// - Do not panic on external data — a query is outside the containment mark, so a panic means daemon exit (ADR-0292).
    fn query(&self, env: &ProbeEnv<'_>) -> Result<UsageObservation, ProbeFailure>;
}

/// A `'static` prober (the native table's, a test's) where an owned one is taken.
impl<P: UsageProbe + ?Sized> UsageProbe for &'static P {
    fn key(&self) -> UsageVendorKey {
        (**self).key()
    }

    fn policy(&self) -> UsagePolicy {
        (**self).policy()
    }

    fn query(&self, env: &ProbeEnv<'_>) -> Result<UsageObservation, ProbeFailure> {
        (**self).query(env)
    }
}

pub struct ProbeEnv<'a> {
    pub spawner: &'a dyn ProbeSpawner,
    /// The deadline of one whole query — the querier passes it unchanged to startup and to each action of the child.
    pub deadline: Instant,
    /// The parent folder in which a scratch folder is made per query ([`super::ScratchDir::create`]). A dedicated folder owned by the
    ///   receiving side.
    pub scratch_root: &'a Path,
}

impl ProbeEnv<'_> {
    /// If the deadline has already passed, [`ProbeError::Timeout`] — call it **before** the querier makes the scratch folder.
    pub fn require_time_left(&self) -> Result<(), ProbeError> {
        if Instant::now() >= self.deadline {
            return Err(ProbeError::Timeout);
        }
        Ok(())
    }
}

/// Startup spec of one child. Kept apart from `CommandSpec` because a query must strip the inherited env ([`ProbeCommand::env_remove`]).
#[derive(Clone, PartialEq, Eq)]
pub struct ProbeCommand {
    pub program: String,
    pub args: Vec<String>,
    /// The child's working folder — must be an existing folder (otherwise [`ProbeError::Spawn`]).
    pub cwd: PathBuf,
    /// Env to add. ★Applied after [`ProbeCommand::env_remove`]★ — if both lists have the same key, it stays.
    pub env_set: Vec<(String, String)>,
    /// Keys to remove from the inherited env (exact names — not patterns). Case sensitivity follows the OS rules.
    pub env_remove: Vec<String>,
}

/// ★Does not print env values★ — only keys are shown. Values may carry credentials.
impl fmt::Debug for ProbeCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set_keys: Vec<&str> = self.env_set.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("ProbeCommand")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .field("env_set_keys", &set_keys)
            .field("env_remove", &self.env_remove)
            .finish()
    }
}

/// The handle that spawns children — the real one = [`super::OsProbeSpawner`].
pub trait ProbeSpawner: Send + Sync {
    /// Spawns one child with three pipes open.
    ///
    /// - Deadline already passed → do not spawn, [`ProbeError::Timeout`].
    /// - Startup failing as 「no such program」 → [`ProbeError::NotInstalled`] (POSIX etc.). ★A shell-wrapped command (Windows `cmd.exe /c
    ///   <prog>`) starts successfully★ — a missing target arrives as the exit status ([`ExitInfo::looks_not_installed`]); no lookup before
    ///   spawning.
    fn spawn(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError>;

    /// Spawns `cmd` as a launch starts a plain program (the agent harness WIT `probe-spec`: the host resolves and starts
    ///   it as for `launch-spec`): `cmd.program` is looked up on the `PATH` of the child's environment, never in `cmd.cwd`
    ///   itself (platform `resolve_program`), and started as platform `launch_command` says — a Windows script shim (an npm
    ///   `.cmd`) through `cmd.exe`'s console line. Nothing starts when the program is not found there
    ///   ([`ProbeError::NotInstalled`]), when the lookup has not answered by `deadline` ([`ProbeError::Timeout`] at the
    ///   deadline — a stalled `PATH` entry never holds the query past it), or when the console line breaks `cmd.exe`'s
    ///   rules or its line limit ([`ProbeError::Spawn`]); otherwise as [`ProbeSpawner::spawn`].
    /// No default: a spawner that started the bare name would miss a shim.
    // ADR-0439
    fn spawn_resolved(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError>;
}

/// One child that is up.
///
/// ★All three actions share the deadline★: past it, the child is cut **tree and all** and it is [`ProbeError::Timeout`]; every later
///   action is `Timeout`.
/// ★drop = tree kill + bounded wait ([`super::KILL_WAIT`])★ — the querier ends the child with [`finish_after_answer`] (that end is the drop).
///   Declare the scratch folder **before** the child so the drop order (child → folder) is 「delete after killing」.
pub trait ProbeChild: Send {
    /// Appends `\n` to the end of `line` and writes it to stdin. stdin stays open until [`ProbeChild::close_stdin`] or drop.
    fn write_line(&mut self, line: &str, deadline: Instant) -> Result<(), ProbeError>;

    /// Closes stdin (the child sees EOF). If already closed, does nothing. A later `write_line` is `Err(Io)`.
    fn close_stdin(&mut self);

    /// One line of stdout (trailing `\n` · `\r\n` stripped). `None` = stdout EOF (stays `None`). Non-UTF-8 bytes become the replacement
    /// character. A line that hit the bound without a newline is `Err(Io)`; the stream continues with the next line.
    fn read_line(&mut self, deadline: Instant) -> Result<Option<String>, ProbeError>;

    /// Waits for the directly spawned process to end; a child still alive after stdout closes is cut at the deadline.
    /// ★Call it after seeing stdout EOF★ — with unread output the child may block on output until the deadline.
    /// Also runs the 「program missing」 decision ([`ExitInfo::looks_not_installed`]) under the same deadline — after the answer use
    /// [`ProbeChild::wait_exit_code`], which makes no decision.
    fn wait_exit(&mut self, deadline: Instant) -> Result<ExitInfo, ProbeError>;

    /// Same as [`ProbeChild::wait_exit`] without the 「program missing」 decision (`None` = ended without a code); the decision may run a
    /// file-system search, so the wait after the answer ([`finish_after_answer`]) uses this.
    fn wait_exit_code(&mut self, deadline: Instant) -> Result<Option<i32>, ProbeError>;

    /// The last few stderr lines — token shapes masked, each line truncated. The spawner does not log this.
    ///
    /// ★Only token shapes are masked★ — account identifiers · paths may remain. Whether to log it is the querier's call; it never goes into
    ///   [`ProbeError`] strings. Right after the child ended, the last line may not have arrived yet.
    fn stderr_tail(&self) -> Vec<String>;

    /// How many stderr lines the child wrote and were read — the tail's lines and the ones it dropped. For a child that
    ///   has exited it waits (until `until` at most) for the stderr reader to reach the pipe's end; past `until`, or for a
    ///   child still running, the count is what was read so far (a lower bound when stderr stays open, e.g. held by a
    ///   grandchild). The default counts the tail only (a lower bound) — a test double that keeps no count.
    fn stderr_lines(&mut self, until: Instant) -> u64 {
        let _ = until;
        self.stderr_tail().len() as u64
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitInfo {
    code: Option<i32>,
    not_installed: bool,
}

impl ExitInfo {
    /// `not_installed` = whether the spawner decided this exit means 「the program it tried to spawn is missing」 (the OS rules are the
    ///   spawner's share).
    pub const fn new(code: Option<i32>, not_installed: bool) -> Self {
        Self {
            code,
            not_installed,
        }
    }

    /// `None` = ended without a code (POSIX signal etc.).
    pub const fn code(&self) -> Option<i32> {
        self.code
    }

    /// Whether the wrapping shell ended with 「no such command」 — true after stdout EOF with no response → [`ProbeError::NotInstalled`].
    /// ★False does not mean installed★ — the decision may not have finished within the deadline, or an earlier one on the same target may
    ///   still run.
    pub const fn looks_not_installed(&self) -> bool {
        self.not_installed
    }
}

/// Ends the child after the answer — closes stdin, drains stdout, waits up to [`FINISH_GRACE`] (not past the deadline) for it to end by itself,
/// then drops it (tree kill). Hitting the deadline here is not a query failure — the answer is already received.
///
/// Why not kill right away: killing right after the answer was measured to leave locks · temp files in the CLI's config folder
/// (vendor and record: the calling querier's comment).
pub fn finish_after_answer(mut child: Box<dyn ProbeChild>, deadline: Instant) {
    let grace = deadline.min(Instant::now() + FINISH_GRACE);
    child.close_stdin();
    if drain_stdout(&mut *child, grace, |_| {}).is_err() {
        tracing::debug!(
            "usage query: after receiving the answer the child did not close stdout within the grace period, cutting it off"
        );
        return;
    }
    if child.wait_exit_code(grace).is_err() {
        tracing::debug!("usage query: after receiving the answer the child did not exit within the grace period, cutting it off");
    }
}

/// Reads stdout to its end, handing each line (`Ok`) or bounded-line error (`Err`, the stream goes on with the next line)
/// to `each`. `Err` = stopped before the end ([`ProbeError::Timeout`] at `until`, or what else the child answered).
fn drain_stdout(
    child: &mut dyn ProbeChild,
    until: Instant,
    mut each: impl FnMut(Result<String, String>),
) -> Result<(), ProbeError> {
    loop {
        match child.read_line(until) {
            Ok(Some(line)) => each(Ok(line)),
            Err(ProbeError::Io(e)) => each(Err(e)),
            Ok(None) => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

/// The grace bound of [`finish_after_answer`] — covers the CLI's self-exit after stdin EOF (measured max ~1.1 s, while it writes its
/// config file). If exceeded, the whole tree is cut. Vendor and record: the calling querier's comment.
pub(crate) const FINISH_GRACE: Duration = Duration::from_secs(2);

// ── Probe script (a probe described as data) ─────────────────────────────────────────────

/// The longest [`ProbeScript::grace`] a run honours.
pub const MAX_SCRIPT_GRACE: Duration = Duration::from_secs(5);

/// The most steps a probe described as data may have — a plugin's converter refuses a longer spec (the WIT `probe-spec.steps`
///   doc states the same 32). Bounds the run's work and
///   its matched lines (only the final answer passes [`MAX_SCRIPT_STDOUT_BYTES`]).
pub const MAX_SCRIPT_STEPS: usize = 32;

/// How long a run waits, once the child has exited, for the stderr reader to reach the pipe's end before it counts the lines
///   ([`ProbeChild::stderr_lines`]). Its own short bound, not the grace or the deadline: a grandchild holding stderr open
///   must not delay a finished run (a fast "not installed" included); the count is then a lower bound. Capped by the
///   run's own end (the grace, else the deadline), so it never lengthens a query.
pub const STDERR_DRAIN_WAIT: Duration = Duration::from_millis(500);

/// The most stdout a run keeps for parsing: each line's bytes plus [`KEPT_LINE_COST`]. A line that would take the kept
///   lines past it is read but not kept, and [`ScriptOutput::read_error`] says so — the output goes into a plugin guest
///   whose memory is bounded. Only the line the last `WaitFor` matched (the answer) is kept whatever the budget — one line,
///   bounded by the spawner; lines earlier `WaitFor` steps matched count against the budget like any other.
pub const MAX_SCRIPT_STDOUT_BYTES: usize = 4 * 1024 * 1024;

/// What one kept line costs beyond its bytes in [`MAX_SCRIPT_STDOUT_BYTES`] — an upper bound of its share of the record
///   (length and pointer), so a flood of empty lines is bounded too.
const KEPT_LINE_COST: usize = 16;

/// A probe described as data — what a harness plugin's `usage-probe-spec` returns, run by [`run_probe_script`] over a
///   [`ProbeSpawner`]. The agent harness WIT record `probe-spec` is canonical for each field and for when a run stops.
///
/// ★The program is a plain program and args — never a console line★: [`run_probe_script`] hands it to
///   [`ProbeSpawner::spawn_resolved`], which resolves it and wraps a Windows script shim itself; a usage probe has its own
///   command type ([`ProbeCommand`]).
// ADR-0439
#[derive(Clone, PartialEq, Eq)]
pub struct ProbeScript {
    pub program: String,
    pub args: Vec<String>,
    /// Set after the removals below, so a removed name that is set again stays.
    pub env_set: Vec<(String, String)>,
    /// Whole names removed from the inherited env, compared ASCII case-insensitively ([`removed_names`]).
    pub env_remove: Vec<String>,
    /// Every inherited name starting with one of these (ASCII case-insensitive) is removed.
    pub env_remove_prefixes: Vec<String>,
    /// Names never removed, whatever `env_remove` and `env_remove_prefixes` match (ASCII case-insensitive); `env_set` still
    ///   applies after.
    pub env_keep: Vec<String>,
    /// Placed in the run's scratch folder, which is also the child's working folder.
    pub files: Vec<ScriptFile>,
    pub steps: Vec<ScriptStep>,
    /// The time an answered child gets to end by itself, capped at [`MAX_SCRIPT_GRACE`].
    pub grace: Duration,
}

/// ★Does not print env values★ — only names, as [`ProbeCommand`]'s `Debug`.
impl fmt::Debug for ProbeScript {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let set_keys: Vec<&str> = self.env_set.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("ProbeScript")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env_set_keys", &set_keys)
            .field("env_remove", &self.env_remove)
            .field("env_remove_prefixes", &self.env_remove_prefixes)
            .field("env_keep", &self.env_keep)
            .field(
                "files",
                &self.files.iter().map(|f| &f.path).collect::<Vec<_>>(),
            )
            .field("steps", &self.steps)
            .field("grace", &self.grace)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptFile {
    /// Relative to the scratch folder, plain names only.
    pub path: String,
    pub contents: String,
}

/// One step of the talk with the child, run in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptStep {
    /// Writes the line and a newline to stdin.
    WriteLine(String),
    /// Reads stdout until a line contains `text`, for at most `timeout` (never past the run's deadline). Running out of its
    ///   own time ends the child too — every [`ProbeChild`] action cuts the child at the deadline it is given.
    WaitFor {
        text: String,
        timeout: Duration,
    },
    CloseStdin,
}

/// What one [`run_probe_script`] saw — the WIT record `probe-output` without the conversions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptOutput {
    pub stdout_lines: Vec<String>,
    /// `None` = the child had not exited when the run stopped waiting.
    pub exit: Option<ExitInfo>,
    pub timed_out_step: Option<usize>,
    pub eof_step: Option<usize>,
    pub write_error: Option<String>,
    pub read_error: Option<String>,
    /// How many stderr lines the process wrote that were read before the run stopped waiting ([`ProbeChild::stderr_lines`]).
    pub stderr_lines: u64,
}

/// Runs `script` within `env.deadline`: the scratch folder and its files, the start, the steps, then the end of the child.
///
/// - The program starts as a launch would start it ([`ProbeSpawner::spawn_resolved`]).
/// - `Err` = no output to parse: the start failed ([`ProbeError::NotInstalled`] · [`ProbeError::Spawn`] as the spawner
///   answered, a scratch file that could not be placed), or the deadline came before the answer ([`ProbeError::Timeout`]).
/// - Answered = the last `WaitFor` step matched. Then stdin is closed, stdout read to its end and the exit awaited within
///   the grace (never past the deadline); running out of either is not a failure (`exit` `None`) — the
///   [`finish_after_answer`] rule with the script's grace.
/// - Not answered (the steps ended early, or there is no `WaitFor` step): stdin is closed, stdout read to its end and the
///   exit awaited up to the deadline, so an exit meaning "not installed" is still seen.
/// - At most [`MAX_SCRIPT_STDOUT_BYTES`] of stdout is kept, plus the final answer line.
/// - stderr lines are counted after waiting at most [`STDERR_DRAIN_WAIT`] for the reader, and never past the grace (answered)
///   or the deadline.
/// - The child is dropped (tree kill) before the scratch folder, as [`ProbeChild`] asks.
// ADR-0439
pub fn run_probe_script(
    script: &ProbeScript,
    env: &ProbeEnv<'_>,
) -> Result<ScriptOutput, ProbeError> {
    env.require_time_left()?;
    let scratch = ScratchDir::create(env.scratch_root)?;
    for file in &script.files {
        place_script_file(scratch.path(), file)?;
    }
    let cmd = ProbeCommand {
        program: script.program.clone(),
        args: script.args.clone(),
        cwd: scratch.path().to_path_buf(),
        env_set: script.env_set.clone(),
        env_remove: removed_names(script, std::env::vars_os()),
    };
    // ADR-0439: resolved as a launch's program — `spawn` would start the bare name, which misses a Windows `.cmd` shim.
    let mut child = env.spawner.spawn_resolved(&cmd, env.deadline)?;
    let mut out = Kept::default();
    let answered = run_steps(&mut *child, &script.steps, env.deadline, &mut out)?;
    child.close_stdin();
    let grace = env
        .deadline
        .min(Instant::now() + script.grace.min(MAX_SCRIPT_GRACE));
    if answered {
        if drain_stdout(&mut *child, grace, |line| out.line(line)).is_ok() {
            out.out.exit = child
                .wait_exit_code(grace)
                .ok()
                .map(|code| ExitInfo::new(code, false));
        }
    } else {
        let past_deadline = || Instant::now() >= env.deadline;
        match drain_stdout(&mut *child, env.deadline, |line| out.line(line)) {
            Ok(()) => match child.wait_exit(env.deadline) {
                Ok(exit) => out.out.exit = Some(exit),
                Err(ProbeError::Timeout) if past_deadline() => return Err(ProbeError::Timeout),
                Err(_) => {}
            },
            Err(ProbeError::Timeout) if past_deadline() => return Err(ProbeError::Timeout),
            // A step that ran out of its own time already cut the child: it answers `Timeout` before the deadline.
            Err(_) => {}
        }
    }
    // Never past the run's own end: the grace once answered, else the deadline.
    let run_end = if answered { grace } else { env.deadline };
    out.out.stderr_lines = child.stderr_lines(run_end.min(Instant::now() + STDERR_DRAIN_WAIT));
    drop(child);
    drop(scratch);
    Ok(out.out)
}

/// The output being collected, and how much of [`MAX_SCRIPT_STDOUT_BYTES`] its lines use.
#[derive(Default)]
struct Kept {
    out: ScriptOutput,
    bytes: usize,
}

impl Kept {
    /// The line the last `WaitFor` matched: kept past the budget too, and counted in it.
    fn answer(&mut self, line: String) {
        self.bytes += line.len() + KEPT_LINE_COST;
        self.out.stdout_lines.push(line);
    }

    /// Keeps a stdout line while the budget lasts; a bounded-line error (`Err`) is the first read error.
    fn line(&mut self, line: Result<String, String>) {
        match line {
            Ok(line) => {
                let cost = line.len() + KEPT_LINE_COST;
                if self.bytes + cost <= MAX_SCRIPT_STDOUT_BYTES {
                    self.bytes += cost;
                    self.out.stdout_lines.push(line);
                } else {
                    self.out.read_error.get_or_insert_with(|| {
                        format!("stdout past {MAX_SCRIPT_STDOUT_BYTES} bytes was read but not kept")
                    });
                }
            }
            Err(e) => {
                self.out.read_error.get_or_insert(e);
            }
        }
    }
}

/// Runs the steps; `Ok(true)` = answered (the last `WaitFor` matched). `Err(Timeout)` = the deadline came before the answer.
fn run_steps(
    child: &mut dyn ProbeChild,
    steps: &[ScriptStep],
    deadline: Instant,
    kept: &mut Kept,
) -> Result<bool, ProbeError> {
    let last_wait = steps
        .iter()
        .rposition(|step| matches!(step, ScriptStep::WaitFor { .. }));
    let mut answered = false;
    for (index, step) in steps.iter().enumerate() {
        match step {
            ScriptStep::WriteLine(line) => match child.write_line(line, deadline) {
                Ok(()) => {}
                // Past the deadline after the answer is not a failure: the answer is already read.
                Err(ProbeError::Timeout) if answered => return Ok(true),
                Err(ProbeError::Timeout) => return Err(ProbeError::Timeout),
                Err(e) => {
                    kept.out.write_error = Some(error_text(e));
                    return Ok(answered);
                }
            },
            ScriptStep::CloseStdin => child.close_stdin(),
            ScriptStep::WaitFor { text, timeout } => {
                let until = deadline.min(Instant::now() + *timeout);
                loop {
                    match child.read_line(until) {
                        Ok(Some(line)) => {
                            let hit = line.contains(text.as_str());
                            if hit && Some(index) == last_wait {
                                kept.answer(line);
                            } else {
                                kept.line(Ok(line));
                            }
                            if hit {
                                answered = Some(index) == last_wait;
                                break;
                            }
                        }
                        Ok(None) => {
                            kept.out.eof_step = Some(index);
                            return Ok(false);
                        }
                        Err(ProbeError::Io(e)) => kept.line(Err(e)),
                        Err(ProbeError::Timeout) if Instant::now() < deadline => {
                            kept.out.timed_out_step = Some(index);
                            return Ok(false);
                        }
                        Err(e) => return Err(e),
                    }
                }
            }
        }
    }
    Ok(answered)
}

/// The OS text of a failed write — [`ProbeError::Io`] carries it as is.
fn error_text(error: ProbeError) -> String {
    match error {
        ProbeError::Io(text) => text,
        other => other.to_string(),
    }
}

fn place_script_file(scratch: &Path, file: &ScriptFile) -> Result<(), ProbeError> {
    let relative = Path::new(&file.path);
    if !crate::mechanisms::plain_relative_path(&file.path) {
        return Err(ProbeError::Spawn(format!(
            "probe file {:?} is not a plain path inside the scratch folder",
            file.path
        )));
    }
    let path = scratch.join(relative);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| ProbeError::Io(e.to_string()))?;
    }
    std::fs::write(&path, &file.contents).map_err(|e| ProbeError::Io(e.to_string()))
}

/// The names [`ProbeCommand::env_remove`] gets: each name of `env_remove`, then every inherited name an `env_remove` entry or
///   an `env_remove_prefixes` entry matches — compared ASCII case-insensitively on every OS, as the WIT `probe-spec` states
///   for `env-remove` and `env-keep` ("compared ASCII case-insensitively (on every OS)") — less every name an `env_keep`
///   entry matches the same way. Each inherited spelling is listed as spelled (exact duplicates once): the spawner removes
///   exact names, and on Unix `FOO` and `Foo` are two variables. `env_set` still applies after (the spawner's rule). An
///   inherited name that is not Unicode cannot be named and stays.
fn removed_names(
    script: &ProbeScript,
    inherited: impl Iterator<Item = (OsString, OsString)>,
) -> Vec<String> {
    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
    let mut names: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
    };
    for name in &script.env_remove {
        add(name);
    }
    for (name, _) in inherited {
        let Some(name) = name.to_str() else {
            continue;
        };
        let exact = script.env_remove.iter().any(|removed| same(removed, name));
        let prefixed = script.env_remove_prefixes.iter().any(|prefix| {
            name.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        });
        if exact || prefixed {
            add(name);
        }
    }
    names.retain(|name| !script.env_keep.iter().any(|kept| same(kept, name)));
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::testing::{ChildScript, ScriptedSpawner, TempRoot};

    fn command() -> ProbeCommand {
        ProbeCommand {
            program: "prog".into(),
            args: Vec::new(),
            cwd: PathBuf::from("."),
            env_set: Vec::new(),
            env_remove: Vec::new(),
        }
    }

    fn far() -> Instant {
        Instant::now() + Duration::from_secs(4)
    }

    #[test]
    fn finish_closes_stdin_drains_stdout_and_waits_for_the_exit() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("late line").exit_code(0));
        let child = spawner.spawn(&command(), far()).expect("start");
        let started = Instant::now();
        finish_after_answer(child, far());
        assert!(
            started.elapsed() < FINISH_GRACE,
            "waited for a child that exited on its own"
        );
        assert!(spawner.stdin_closed());
        assert!(!spawner.cut_at_deadline());
        assert!(spawner.child_dropped());
    }

    /// ★After the answer is received, do not call the 「program missing」 decision★ — even for a non-zero exit (the decision is where a
    ///   search would run).
    #[test]
    fn finish_never_asks_for_the_not_installed_judgment() {
        let spawner = ScriptedSpawner::new(ChildScript::new().exit_code(1));
        let child = spawner.spawn(&command(), far()).expect("start");
        finish_after_answer(child, far());
        assert!(!spawner.exit_judged());
        assert!(!spawner.cut_at_deadline());
        assert!(spawner.child_dropped());
    }

    /// A child that does not end even after stdin is closed is cut after the grace period — it is not dragged to the deadline.
    #[test]
    fn finish_cuts_a_child_that_ignores_stdin_close_after_the_grace() {
        for script in [
            ChildScript::new().hang_after_lines(),
            ChildScript::new().never_exit(),
        ] {
            let spawner = ScriptedSpawner::new(script);
            let child = spawner.spawn(&command(), far()).expect("start");
            let started = Instant::now();
            finish_after_answer(child, far());
            let took = started.elapsed();
            assert!(
                took >= FINISH_GRACE,
                "cut off before the grace period: {took:?}"
            );
            assert!(
                took < FINISH_GRACE * 4,
                "waited past the grace period: {took:?}"
            );
            assert!(spawner.stdin_closed());
            assert!(spawner.cut_at_deadline());
            assert!(spawner.child_dropped());
        }
    }

    #[test]
    fn the_grace_never_outlasts_the_deadline() {
        let spawner = ScriptedSpawner::new(ChildScript::new().hang_after_lines());
        let child = spawner.spawn(&command(), far()).expect("start");
        let started = Instant::now();
        finish_after_answer(child, Instant::now() + Duration::from_millis(100));
        assert!(started.elapsed() < FINISH_GRACE, "waited past the deadline");
        assert!(spawner.cut_at_deadline());
    }

    #[test]
    fn require_time_left_refuses_a_passed_deadline() {
        let spawner = ScriptedSpawner::new(ChildScript::new());
        let env = |deadline| ProbeEnv {
            spawner: &spawner,
            deadline,
            scratch_root: Path::new("."),
        };
        assert_eq!(
            env(Instant::now()).require_time_left(),
            Err(ProbeError::Timeout)
        );
        assert_eq!(env(far()).require_time_left(), Ok(()));
    }

    #[test]
    fn kind_words_are_the_wire_words() {
        let cases = [
            (ProbeError::NotInstalled, "not_installed"),
            (ProbeError::Unauthenticated, "unauthenticated"),
            (
                ProbeError::RateLimited {
                    retry_after: Some(Duration::from_secs(1)),
                },
                "rate_limited",
            ),
            (ProbeError::Unsupported, "unsupported"),
            (ProbeError::Timeout, "timeout"),
            (ProbeError::Spawn("x".into()), "spawn"),
            (ProbeError::Io("x".into()), "io"),
            (ProbeError::Parse("x".into()), "parse"),
            (ProbeError::Upstream("x".into()), "upstream"),
        ];
        for (error, word) in cases {
            assert_eq!(error.kind_word(), word, "{error:?}");
        }
    }

    #[test]
    fn a_bare_probe_error_becomes_a_failure_without_detail() {
        let failure = ProbeFailure::from(ProbeError::Timeout);
        assert_eq!(failure.error, ProbeError::Timeout);
        assert_eq!(failure.detail, None);
        assert_eq!(failure.to_string(), "timed out");
    }

    #[test]
    fn display_and_debug_carry_the_kind_but_never_the_upstream_text() {
        let failure = ProbeFailure::with_detail(
            ProbeError::Upstream("our sentence".into()),
            UsageDetail {
                kind: "vendor_class",
                code: Some(-32600),
                upstream: Some(crate::usage::UpstreamText::new(
                    "someone@example.com org-1234",
                )),
            },
        );
        let shown = failure.to_string();
        assert_eq!(shown, "upstream error: our sentence [vendor_class]");
        let all = format!("{failure} {failure:?} {failure:#?}");
        assert!(
            !all.contains("example.com") && !all.contains("org-1234"),
            "{all}"
        );
    }

    #[test]
    fn debug_shows_env_keys_but_never_values() {
        let cmd = ProbeCommand {
            program: "prog".into(),
            args: vec!["--flag".into()],
            cwd: PathBuf::from("."),
            env_set: vec![("SOME_TOKEN".into(), "value-that-must-not-leak".into())],
            env_remove: vec!["GONE".into()],
        };
        let shown = format!("{cmd:?}");
        assert!(shown.contains("SOME_TOKEN"), "{shown}");
        assert!(!shown.contains("value-that-must-not-leak"), "{shown}");
    }

    // ── run_probe_script ──────────────────────────────────────────────────────────────

    fn script(steps: Vec<ScriptStep>) -> ProbeScript {
        ProbeScript {
            program: "prog".into(),
            args: vec!["--probe".into()],
            env_set: vec![("SET_ME".into(), "v".into())],
            env_remove: vec!["GONE".into()],
            env_remove_prefixes: Vec::new(),
            env_keep: Vec::new(),
            files: Vec::new(),
            steps,
            grace: Duration::from_millis(500),
        }
    }

    fn wait_for(text: &str, timeout_ms: u64) -> ScriptStep {
        ScriptStep::WaitFor {
            text: text.into(),
            timeout: Duration::from_millis(timeout_ms),
        }
    }

    fn run(
        spawner: &dyn ProbeSpawner,
        script: &ProbeScript,
        deadline: Instant,
    ) -> Result<ScriptOutput, ProbeError> {
        let root = TempRoot::new("probe-script");
        run_probe_script(
            script,
            &ProbeEnv {
                spawner,
                deadline,
                scratch_root: root.path(),
            },
        )
    }

    /// Reads the placed file at spawn time — the scratch folder is gone once the run returns.
    struct SeesFile {
        inner: ScriptedSpawner,
        relative: &'static str,
        seen: std::sync::Mutex<Option<std::io::Result<String>>>,
    }

    impl ProbeSpawner for SeesFile {
        fn spawn(
            &self,
            cmd: &ProbeCommand,
            deadline: Instant,
        ) -> Result<Box<dyn ProbeChild>, ProbeError> {
            *self.seen.lock().unwrap() = Some(std::fs::read_to_string(cmd.cwd.join(self.relative)));
            self.inner.spawn(cmd, deadline)
        }

        fn spawn_resolved(
            &self,
            cmd: &ProbeCommand,
            deadline: Instant,
        ) -> Result<Box<dyn ProbeChild>, ProbeError> {
            *self.seen.lock().unwrap() = Some(std::fs::read_to_string(cmd.cwd.join(self.relative)));
            self.inner.spawn_resolved(cmd, deadline)
        }
    }

    #[test]
    fn an_answered_script_keeps_every_line_and_the_exit_and_places_its_files_in_the_working_folder()
    {
        let spawner = SeesFile {
            inner: ScriptedSpawner::new(
                ChildScript::new()
                    .line("noise")
                    .reply(|written| format!("{{\"id\":1,\"for\":\"{}\"}}", written[0]))
                    .line("after the answer")
                    .exit_code(0),
            ),
            relative: "cfg/settings.json",
            seen: std::sync::Mutex::new(None),
        };
        let mut s = script(vec![
            ScriptStep::WriteLine("req".into()),
            wait_for("\"id\":1", 1_000),
        ]);
        s.files = vec![ScriptFile {
            path: "cfg/settings.json".into(),
            contents: "{}".into(),
        }];
        let out = run(&spawner, &s, far()).expect("answered");
        assert_eq!(
            out.stdout_lines,
            ["noise", "{\"id\":1,\"for\":\"req\"}", "after the answer"]
        );
        assert_eq!(out.exit, Some(ExitInfo::new(Some(0), false)));
        assert_eq!(out.timed_out_step, None);
        assert_eq!(out.eof_step, None);
        assert_eq!(spawner.inner.written(), ["req"]);
        assert!(spawner.inner.stdin_closed() && spawner.inner.child_dropped());
        assert!(
            !spawner.inner.exit_judged(),
            "an answered run asks for no not-installed judgment"
        );
        assert_eq!(spawner.seen.lock().unwrap().take().unwrap().unwrap(), "{}");
        let cmd = &spawner.inner.commands()[0];
        assert_eq!(
            (cmd.program.as_str(), cmd.args.as_slice()),
            ("prog", ["--probe".to_owned()].as_slice())
        );
        assert_eq!(cmd.env_set, [("SET_ME".to_owned(), "v".to_owned())]);
        assert!(
            !cmd.cwd.exists(),
            "the scratch folder is removed after the run"
        );
    }

    #[test]
    fn removal_takes_the_exact_names_then_every_inherited_spelling_a_name_or_prefix_matches() {
        let mut s = script(Vec::new());
        s.env_remove = vec!["GONE".into(), "CLAUDECODE".into()];
        s.env_remove_prefixes = vec!["claude".into()];
        let inherited = [
            "claudecode",
            "Claude_Config",
            "CLAUDE_CONFIG",
            "PATH",
            "XCLAUDE",
            "gone",
            "GONE",
        ]
        .into_iter()
        .map(|n| (OsString::from(n), OsString::from("v")));
        assert_eq!(
            removed_names(&s, inherited),
            [
                "GONE",
                "CLAUDECODE",
                "claudecode",
                "Claude_Config",
                "CLAUDE_CONFIG",
                "gone"
            ],
            "each inherited spelling is removed (two variables on Unix), an exact duplicate once"
        );
    }

    #[test]
    fn a_kept_name_stays_whatever_the_removals_match() {
        let mut s = script(Vec::new());
        s.env_remove = vec!["KEEP_EXACT".into(), "GONE".into()];
        s.env_remove_prefixes = vec!["keep_".into()];
        s.env_keep = vec!["keep_exact".into(), "Keep_Prefixed".into()];
        let inherited = ["KEEP_PREFIXED", "KEEP_OTHER"]
            .into_iter()
            .map(|n| (OsString::from(n), OsString::from("v")));
        assert_eq!(removed_names(&s, inherited), ["GONE", "KEEP_OTHER"]);
    }

    #[test]
    fn the_deadline_before_the_answer_is_a_timeout() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("starting").hang_after_lines());
        let s = script(vec![wait_for("never", 10_000)]);
        let got = run(&spawner, &s, Instant::now() + Duration::from_millis(200));
        assert_eq!(got, Err(ProbeError::Timeout));
        assert!(spawner.cut_at_deadline() && spawner.child_dropped());
    }

    #[test]
    fn a_wait_that_runs_out_of_its_own_time_ends_the_steps_and_is_parsed_without_an_exit() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("half").hang_after_lines());
        let s = script(vec![
            wait_for("never", 100),
            ScriptStep::WriteLine("not sent".into()),
        ]);
        let started = Instant::now();
        let out = run(&spawner, &s, Instant::now() + Duration::from_secs(3)).expect("parsed");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "waited for the run's deadline"
        );
        assert_eq!(out.timed_out_step, Some(0));
        assert_eq!(out.stdout_lines, ["half"]);
        assert_eq!(out.exit, None);
        assert!(
            spawner.written().is_empty(),
            "the steps ended at the timed-out wait"
        );
    }

    #[test]
    fn stdout_ending_before_the_answer_names_the_step_and_still_judges_the_exit() {
        let spawner = ScriptedSpawner::new(ChildScript::new().exit_not_installed());
        let s = script(vec![
            ScriptStep::WriteLine("q".into()),
            wait_for("x", 1_000),
        ]);
        let out = run(&spawner, &s, far()).expect("parsed");
        assert_eq!(out.eof_step, Some(1));
        assert!(out.exit.expect("exit seen").looks_not_installed());
        assert!(spawner.exit_judged());
    }

    #[test]
    fn a_failed_write_ends_the_steps_with_its_text() {
        let spawner = ScriptedSpawner::new(ChildScript::new().fail_writes().exit_code(3));
        let s = script(vec![
            ScriptStep::WriteLine("q".into()),
            wait_for("x", 1_000),
        ]);
        let out = run(&spawner, &s, far()).expect("parsed");
        assert!(out.write_error.is_some());
        assert_eq!(
            out.eof_step, None,
            "the wait after the failed write never ran"
        );
        assert_eq!(out.exit.map(|e| e.code()), Some(Some(3)));
    }

    #[test]
    fn a_script_without_a_wait_reads_to_the_end_and_waits_for_the_exit() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("a").line("b").exit_code(0));
        let s = script(vec![
            ScriptStep::WriteLine("q".into()),
            ScriptStep::CloseStdin,
        ]);
        let out = run(&spawner, &s, far()).expect("parsed");
        assert_eq!(out.stdout_lines, ["a", "b"]);
        assert_eq!(out.exit, Some(ExitInfo::new(Some(0), false)));
    }

    #[test]
    fn a_blocked_write_after_the_answer_is_not_a_timeout() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("ok").block_writes());
        let s = script(vec![
            wait_for("ok", 1_000),
            ScriptStep::WriteLine("bye".into()),
        ]);
        let out = run(&spawner, &s, Instant::now() + Duration::from_millis(300)).expect("answered");
        assert_eq!(out.stdout_lines, ["ok"]);
        assert_eq!(out.exit, None);
    }

    #[test]
    fn an_answered_child_that_never_exits_is_cut_after_the_grace() {
        let spawner = ScriptedSpawner::new(ChildScript::new().line("ok").never_exit());
        let mut s = script(vec![wait_for("ok", 1_000)]);
        s.grace = Duration::from_millis(200);
        let started = Instant::now();
        let out = run(&spawner, &s, Instant::now() + Duration::from_secs(4)).expect("answered");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "waited past the grace"
        );
        assert_eq!(out.exit, None);
        assert!(spawner.cut_at_deadline());
    }

    #[test]
    fn a_file_path_outside_the_scratch_folder_or_naming_a_device_starts_nothing() {
        for path in ["../x", "", "/abs", "con", "cfg/nul.json", "a:b", "dot."] {
            let spawner = ScriptedSpawner::new(ChildScript::new());
            let mut s = script(Vec::new());
            s.files = vec![ScriptFile {
                path: path.into(),
                contents: String::new(),
            }];
            assert!(
                matches!(run(&spawner, &s, far()), Err(ProbeError::Spawn(_))),
                "{path:?}"
            );
            assert!(spawner.commands().is_empty(), "{path:?}");
        }
    }

    #[test]
    fn stdout_past_the_kept_budget_is_matched_but_not_kept_and_named() {
        let big = "x".repeat(1024 * 1024);
        let mut child = ChildScript::new();
        for _ in 0..5 {
            child = child.line(big.clone());
        }
        let spawner = ScriptedSpawner::new(child.line("the answer").exit_code(0));
        let s = script(vec![wait_for("the answer", 5_000)]);
        let out = run(&spawner, &s, far()).expect("answered");
        assert_eq!(
            out.stdout_lines.len(),
            4,
            "three 1 MiB lines fit in 4 MiB, then the short answer"
        );
        assert_eq!(
            out.stdout_lines.last().map(String::as_str),
            Some("the answer")
        );
        let kept: usize = out
            .stdout_lines
            .iter()
            .map(|l| l.len() + KEPT_LINE_COST)
            .sum();
        assert!(kept <= MAX_SCRIPT_STDOUT_BYTES);
        assert!(
            out.read_error
                .as_deref()
                .is_some_and(|e| e.contains("not kept")),
            "{:?}",
            out.read_error
        );
        assert_eq!(
            out.timed_out_step, None,
            "the line past the budget still answered"
        );
    }

    #[test]
    fn a_long_answer_past_the_budget_is_still_kept() {
        let big = "x".repeat(1024 * 1024);
        let mut child = ChildScript::new();
        for _ in 0..3 {
            child = child.line(big.clone());
        }
        let answer = format!("the answer {}", "a".repeat(1024 * 1024 - 20));
        let spawner = ScriptedSpawner::new(child.line(answer.clone()).line("after").exit_code(0));
        let s = script(vec![wait_for("the answer", 5_000)]);
        let out = run(&spawner, &s, far()).expect("answered");
        assert_eq!(
            out.stdout_lines.len(),
            4,
            "the answer is kept, the line after it is not"
        );
        assert_eq!(out.stdout_lines.last(), Some(&answer));
        assert!(out.read_error.is_some());
    }

    #[test]
    fn a_line_an_earlier_wait_matched_counts_against_the_budget() {
        let big = "x".repeat(1024 * 1024);
        let mut child = ChildScript::new();
        for _ in 0..3 {
            child = child.line(big.clone());
        }
        let early = format!("first {}", "f".repeat(1024 * 1024 - 20));
        let spawner = ScriptedSpawner::new(child.line(early).line("the answer").exit_code(0));
        let s = script(vec![
            wait_for("first", 5_000),
            wait_for("the answer", 5_000),
        ]);
        let out = run(&spawner, &s, far()).expect("answered");
        assert_eq!(
            out.stdout_lines.len(),
            4,
            "the early match is past the budget, the answer is kept"
        );
        assert_eq!(
            out.stdout_lines.last().map(String::as_str),
            Some("the answer")
        );
        assert!(out.stdout_lines.iter().all(|l| !l.starts_with("first")));
    }

    #[test]
    fn stderr_is_counted_after_its_own_short_wait_on_both_paths() {
        for (label, steps, grace) in [
            (
                "answered",
                vec![wait_for("ok", 1_000)],
                Duration::from_secs(4),
            ),
            ("not answered", Vec::new(), Duration::from_secs(4)),
        ] {
            let spawner = ScriptedSpawner::new(ChildScript::new().line("ok").exit_code(0));
            let mut s = script(steps);
            s.grace = grace;
            let before = Instant::now();
            run(&spawner, &s, Instant::now() + Duration::from_secs(30)).expect(label);
            let after = Instant::now();
            let until = spawner.stderr_waited_until().expect("counted");
            assert!(
                until >= before + STDERR_DRAIN_WAIT && until <= after + STDERR_DRAIN_WAIT,
                "{label}: the wait is its own bound, not the grace or the deadline"
            );
        }
    }

    #[test]
    fn a_held_stderr_near_the_deadline_returns_by_the_deadline() {
        let spawner = ScriptedSpawner::new(ChildScript::new().stderr_held().exit_code(0));
        let deadline = Instant::now() + Duration::from_millis(200);
        run(&spawner, &script(Vec::new()), deadline).expect("parsed");
        let returned = Instant::now();
        let until = spawner.stderr_waited_until().expect("counted");
        assert!(until <= deadline, "the stderr wait ran past the deadline");
        assert!(
            returned < deadline + Duration::from_millis(100),
            "the run outlived its deadline"
        );
    }

    #[test]
    fn the_output_counts_every_stderr_line_the_child_wrote() {
        let spawner = ScriptedSpawner::new(
            ChildScript::new()
                .stderr_tail(&["last"])
                .stderr_written(40)
                .exit_code(0),
        );
        let out = run(&spawner, &script(Vec::new()), far()).expect("parsed");
        assert_eq!(out.stderr_lines, 40);
    }

    /// The run asks the spawner for its program resolved as a launch's, not started as given (ADR-0439).
    #[test]
    fn the_run_starts_its_program_as_a_launch_would() {
        let spawner = ScriptedSpawner::new(ChildScript::new().exit_code(0));
        run(&spawner, &script(Vec::new()), far()).expect("parsed");
        assert!(spawner.spawned_resolved());
    }

    #[test]
    fn a_start_failure_passes_through() {
        let spawner = ScriptedSpawner::failing(ProbeError::NotInstalled);
        assert_eq!(
            run(&spawner, &script(Vec::new()), far()),
            Err(ProbeError::NotInstalled)
        );
    }

    #[test]
    fn debug_of_a_script_shows_env_names_but_never_values() {
        let mut s = script(Vec::new());
        s.env_set = vec![("SOME_TOKEN".into(), "value-that-must-not-leak".into())];
        let shown = format!("{s:?}");
        assert!(
            shown.contains("SOME_TOKEN") && !shown.contains("value-that-must-not-leak"),
            "{shown}"
        );
    }
}

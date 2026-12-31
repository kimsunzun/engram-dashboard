//! PtyTransport — the AgentTransport implementation shared by console programs (a plain terminal's shell, and claude · codex in terminal mode). Zero
//!   tauri imports, zero unsafe.

use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_base::panic::{contain, Caught};
use engram_dashboard_base::sync;
use engram_dashboard_platform::env::env_key_eq;
use engram_dashboard_platform::group::GroupOwner;
use engram_dashboard_platform::pty::{
    env_entry_passable, spawn_console_line, ConsoleChild, PseudoConsole, CLOSE_NEEDS_DRAIN,
};
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};

use crate::launch::escape_controls;
use crate::mechanisms::working_report::{InputReadyRule, ReportWatch, WorkingRule};
use crate::output_core::OutputCore;
use crate::output_pause::PauseGate;
use crate::transport::input_queue::{self, InputQueue};
use crate::transport::spare_windows::{Family, EXIT_BUDGET};
use crate::transport::spawn::{new_group_with, ChildGuard, Reap};
use crate::transport::AgentTransport;
use crate::types::{
    AgentId, CommandSpec, ControlCaps, InputCaps, InputEvent, OutputCaps, OutputEvent, PtyError,
    TerminalReason, TransportCaps,
};

#[cfg(test)]
type CloseHook = Box<dyn Fn() + Send>;

/// Whom of its process group a path ends with it — by [`PtyTransport::shutdown`] and when its child exits by itself. A process that owns the
///   group and dies takes all of it along either way.
// ADR-0604
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EndOfGroup {
    /// Everybody — an agent.
    #[default]
    All,
    /// Everybody but window programs and what they started — a plain terminal. As `All` on an OS without a list of the members.
    SpareWindowPrograms,
}

/// `child` is shared by the pump (try_wait) and shutdown (kill+wait) as Arc<Mutex>; the shutdown flag is an Arc too — shutdown sets
///   (Release), the pump's termination part reads (Acquire).
pub struct PtyTransport {
    /// `master` can be taken by both the watcher (natural-exit detection) and shutdown (kill), so it is Arc-shared; both `take()`, so it
    ///   is idempotent — the first closes the ConPTY, the later sees None.
    master: Arc<Mutex<Option<Master>>>,
    /// ★The writer thread **owns** it — taken in `start()` and moved; `None` afterwards★.
    ///
    /// ★Owned, not `Arc<Mutex<…>>`★: `portable_pty`'s writer **can be taken only once** (trait doc; unix `bail!`, Windows ConPTY
    ///   `Option::take()`) and is `Send` but not `Sync`, so it belongs to **one thread**, the writer. A console-line spawn stores
    ///   its input pipe `File` here the same way.
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    input: Arc<InputQueue>,
    child: Arc<Mutex<PtyChild>>,
    shutdown: Arc<AtomicBool>,
    /// The pump drops what it reads from now on — ★says nothing of why the program ended★: `shutdown()` sets it with `shutdown`, and
    ///   [`UnreadEnd`] sets it alone, once it has announced the end. The same flag as `shutdown` for a path that ends its whole group.
    // ADR-0604
    drain: Arc<AtomicBool>,
    /// Set (Release) once the master is destroyed after a `shutdown()`, or by the thread that closes it beside ([`close_beside`]); the pump
    ///   loads it (Acquire) to know when it may stop draining — only
    ///   where [`CLOSE_NEEDS_DRAIN`] holds (rule = [`run_pump`]).
    master_closed: Arc<AtomicBool>,
    /// The gate the pump waits at while a viewer is behind — `None` until `start()` stores it, before the pump exists. A `shutdown()`
    ///   that finds `None` has nothing to open: the pump sees `shutdown` before its first wait.
    // ADR-0562
    pause_gate: Mutex<Option<Arc<PauseGate>>>,
    /// `Some` until `start()` hands it to the pump, or `shutdown()` finds it still here — the pump never started — and drains it
    ///   ([`drain_unread`]).
    reader: Mutex<Option<Box<dyn Read + Send>>>,
    /// ★Has this path ever **accepted** input — the latch of 「the child has not yet printed any user · model content」★.
    ///
    /// ★Only tests read it today — do not delete★: the fact can be known only by the path (the only place seeing both input and output
    ///   sides) and cannot be rebuilt; its only production consumer, the pre-input observation window, was withdrawn by ADR-0217.
    /// ★Raise it the moment the queue **accepts**, not when the OS write finishes★ (the write time is unknown; raising late would count
    ///   bytes read in between as 「before input」).
    /// ★**Do not raise** it for rejected input★ — bytes sent back (queue closed or over the cap; the cap is reachable —
    ///   `tests/transport_smoke.rs`) never reach the PTY, so the premise stays.
    /// ★Write `Release`★, read with `Acquire`, so 「input was accepted」 orders against the observer instead of leaning on an accidental barrier.
    input_seen: Arc<AtomicBool>,
    /// How the output says whether the program works; `None` = nothing reads it.
    // ADR-0579
    working_rule: Option<WorkingRule>,
    /// How the output says that the program takes input; `None` = nothing reads it.
    // ADR-0590
    input_ready_rule: Option<InputReadyRule>,
    /// What the output last said by `working_rule`; `false` again before the pump announces the end. Only the pump writes it.
    working: Arc<AtomicBool>,
    /// `Some` = the group's window programs live on ([`EndOfGroup::SpareWindowPrograms`]).
    // ADR-0604
    family: Option<Arc<Family>>,
    /// How to announce the end while the console still closes — `Some` from `start()` on for a path that spares window programs.
    // ADR-0604
    unread_end: Mutex<Option<UnreadEnd>>,
    /// Runs under the master lock, right before the watcher closes the terminal of a child that ended by itself.
    #[cfg(test)]
    on_natural_close: Arc<Mutex<Option<CloseHook>>>,
    /// The owner of the process group this path launched. ★Keep it the last field★ — fields drop in declaration order, which fixes the
    ///   moment the group closes (the OS ends the remaining members) when the path is dropped. Moving it earlier is
    /// unmeasured and no test guards this arrangement.
    group: GroupOwner,
}

impl PtyTransport {
    /// **The pump is not launched yet** (in start). Also returns child_pid (for the caller's process tracking).
    pub fn open(
        spec: &CommandSpec,
        cols: u16,
        rows: u16,
    ) -> Result<(PtyTransport, Option<u32>), PtyError> {
        let (mut master, child) = spawn_into_pty(spec, cols, rows)?;
        let guard = ChildGuard::new(child);
        // ★The first step that can fail after launch = putting into the group; declare the guard before the group★ — a later failure drops
        //   locals in reverse order (group → guard). Reason = the `new_group_with` doc.
        let child_pid = guard.pid();
        let group = new_group_with(child_pid).inspect_err(|_| master.drain_before_close())?;

        // ★Secure the reader/writer first, before loading the master★.
        let (reader, writer) = master.take_ends()?;

        let shutdown = Arc::new(AtomicBool::new(false));
        let transport = PtyTransport {
            master: Arc::new(Mutex::new(Some(master))),
            writer: Mutex::new(Some(writer)),
            input: Arc::new(InputQueue::new()),
            child: Arc::new(Mutex::new(guard.into_inner())),
            drain: Arc::clone(&shutdown),
            shutdown,
            master_closed: Arc::new(AtomicBool::new(false)),
            pause_gate: Mutex::new(None),
            reader: Mutex::new(Some(reader)),
            input_seen: Arc::new(AtomicBool::new(false)),
            working_rule: None,
            input_ready_rule: None,
            working: Arc::new(AtomicBool::new(false)),
            family: None,
            unread_end: Mutex::new(None),
            #[cfg(test)]
            on_natural_close: Arc::default(),
            group,
        };

        Ok((transport, child_pid))
    }

    /// Lets the pump read by `rule` whether the program works ([`AgentTransport::holds_work`]) — before `start()`.
    // ADR-0579
    pub fn with_working_rule(mut self, rule: Option<WorkingRule>) -> Self {
        self.working_rule = rule;
        self
    }

    /// Lets the pump read by `rule` that the program takes input ([`OutputCore::input_ready`]) — before `start()`.
    /// ★The same value decides `SpawnParts::starts_unready`★: a launch that starts unready without this rule waits for the agent's first tool
    ///   call, and a rule without it ends nothing.
    // ADR-0590
    pub fn with_input_ready_rule(mut self, rule: Option<InputReadyRule>) -> Self {
        self.input_ready_rule = rule;
        self
    }

    /// Default = [`EndOfGroup::All`] — right after [`Self::open`]: who starts whom is noted from here on.
    // ADR-0604
    pub fn with_end_of_group(mut self, end: EndOfGroup) -> Self {
        if end == EndOfGroup::SpareWindowPrograms {
            self.family = Family::of(&self.group).map(Arc::new);
        }
        if self.family.is_some() {
            self.drain = Arc::default();
        }
        self
    }
}

/// How long the end of a path that spares window programs waits for the last output. The pump ends the path when it has read the console to
///   its end; that end does not come while a spared program is still attached, or while another process holds the write end of the console's
///   pipe. Usually 5 to 35 ms (measured, Windows 26200).
// ADR-0604
const LAST_OUTPUT_WAIT: Duration = Duration::from_millis(500);

/// A close that took longer is told in the log; nothing can stop it. The bound an agent's kill has (`Session::kill`, ADR-0001).
// ADR-0604
const CLOSE_BOUND: Duration = Duration::from_secs(5);

/// The end of a path whose pump may not come to one ([`LAST_OUTPUT_WAIT`]).
// ADR-0604
#[derive(Clone)]
struct UnreadEnd {
    core: Arc<OutputCore>,
    shutdown: Arc<AtomicBool>,
    drain: Arc<AtomicBool>,
    input: Arc<InputQueue>,
    /// The pump's own completion signal ([`OutputCore::join_pump`]).
    done: mpsc::Sender<()>,
}

impl UnreadEnd {
    /// Gives the pump `wait` to announce the end and announces it itself otherwise. The pump then goes on reading — the close needs that —
    ///   and drops what it reads.
    fn announce(&self, code: Option<i32>, wait: Duration) {
        let deadline = Instant::now() + wait;
        while self.core.status().is_live() {
            if Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            tracing::warn!(agent = %self.core.id(), "PTY output has no end yet; ending without it");
            let killed = self.shutdown.load(Ordering::Acquire);
            self.core.finish(if killed {
                TerminalReason::Killed
            } else {
                TerminalReason::Exited { code }
            });
            // ★Only after the end above★: a pump that reads this flag calls the end a kill, and its word must come too late.
            self.drain.store(true, Ordering::Release);
            self.input.close("the program ended");
            let _ = self.done.send(());
        }
    }
}

/// Ends the group's console programs; logs who may be left.
// ADR-0604
fn end_sparing(family: &Family, agent: Option<AgentId>) {
    let started = Instant::now();
    let Some(swept) = family.end(EXIT_BUDGET) else {
        return;
    };
    let agent = agent.map(tracing::field::display);
    let took_ms = started.elapsed().as_millis() as u64;
    let (rounds, ended, spared) = (swept.rounds, swept.ended, swept.spared);
    let whole = swept.ended_whole;
    match &swept.incomplete {
        None => tracing::debug!(agent, rounds, ended, spared, took_ms, "PTY group ended"),
        Some(why) => {
            tracing::warn!(
                agent,
                rounds,
                ended,
                spared,
                whole,
                took_ms,
                "PTY group ended in part: {why}"
            );
        }
    }
}

/// Closes `master` on a thread of its own and publishes it in `master_closed` then: a spared program can still be attached to the console,
///   and nobody may wait for a close that hangs. ★The pump keeps reading until then★ ([`run_pump`]).
// ADR-0604
fn close_beside(master: Option<Master>, master_closed: Arc<AtomicBool>, agent: Option<AgentId>) {
    let Some(master) = master else {
        return;
    };
    let published = master_closed.clone();
    let spawned = std::thread::Builder::new()
        .name("engram-pty-close".into())
        .spawn(move || {
            let started = Instant::now();
            drop(master);
            published.store(true, Ordering::Release);
            let took = started.elapsed();
            if took > CLOSE_BOUND {
                tracing::warn!(
                    agent = agent.map(tracing::field::display),
                    took_ms = took.as_millis() as u64,
                    "PTY console closed late"
                );
            }
        });
    if let Err(e) = spawned {
        // The thread's closure is gone, and with it the console: it closed on this thread.
        master_closed.store(true, Ordering::Release);
        tracing::warn!(
            agent = agent.map(tracing::field::display),
            "PTY close thread did not start: {e}"
        );
    }
}

/// Opens the pseudo-terminal and starts `spec` in it — an argv spec through portable-pty, a console line
///   ([`CommandSpec::console_line`]) through the platform's console: portable-pty quotes every argument itself and has no way
///   to pass a line as is.
/// A working folder that is not there is refused here, before either branch: portable-pty would start in the home folder
///   instead. ★A second way to open a terminal needs the same refusal★.
/// ★Nothing that can fail runs after a start in either branch★ — `open` arms the spawn guard on the returned child at once
///   (measured in the source: `transport/spawn.rs` `the_guard_is_armed_and_the_child_adopted_first_after_spawn`).
fn spawn_into_pty(
    spec: &CommandSpec,
    cols: u16,
    rows: u16,
) -> Result<(Master, PtyChild), PtyError> {
    require_working_folder(&spec.cwd)?;
    let cmd = build_pty_command(spec);
    match &spec.console_line {
        None => spawn_argv(cmd, cols, rows),
        Some(line) => spawn_line(spec, line, &cmd, cols, rows),
    }
}

/// Refuses a working folder that is not a folder now, whatever the reason — an unreachable share or a refused access too:
///   portable-pty takes the same answer as "use the home folder". A folder that goes between this look and the start
///   can still reach that.
// ADR-0583
fn require_working_folder(cwd: &Path) -> Result<(), PtyError> {
    let why = match std::fs::metadata(cwd) {
        Ok(found) if found.is_dir() => return Ok(()),
        Ok(_) => "not a folder".to_owned(),
        Err(e) => e.to_string(),
    };
    Err(PtyError::SpawnFailed(format!(
        "the working folder {} cannot be used: {why}",
        escape_controls(&cwd.to_string_lossy())
    )))
}

fn spawn_argv(cmd: CommandBuilder, cols: u16, rows: u16) -> Result<(Master, PtyChild), PtyError> {
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| PtyError::SpawnFailed(format!("openpty: {e}")))?;
    let child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| PtyError::SpawnFailed(format!("spawn: {e}")))?;
    // The slave is unneeded after spawn — dropping it prevents an FD leak (and is needed for a normal ConPTY EOF).
    drop(pair.slave);
    let child = PtyChild::Portable { child, ended: None };
    Ok((Master::Portable(pair.master), child))
}

/// The child gets the environment the argv form would give it — `cmd`'s whole block: this process's environment, on
///   Windows the registry's system and user `Environment` (portable-pty adds those), the terminal declaration and the
///   profile. `iter_full_env_as_str` leaves out entries that are not UTF-8, and [`passable_env`] those no environment block
///   can carry.
// ADR-0439
fn spawn_line(
    spec: &CommandSpec,
    line: &str,
    cmd: &CommandBuilder,
    cols: u16,
    rows: u16,
) -> Result<(Master, PtyChild), PtyError> {
    let env = passable_env(cmd.iter_full_env_as_str());
    let spawned = spawn_console_line(&spec.program, line, &env, &spec.cwd, cols, rows)
        .map_err(|e| PtyError::SpawnFailed(format!("spawn: {e}")))?;
    let master = Master::Console {
        ends: Some((spawned.output, spawned.input)),
        console: spawned.console,
    };
    Ok((master, PtyChild::Console(spawned.child)))
}

/// `entries` without the ones a child's environment block cannot carry (platform `pty::env_entry_passable`), each dropped
///   with a warning naming it, never its value — portable-pty copies registry values as they are, so one bad entry would
///   otherwise fail every console-line launch.
fn passable_env<'a>(entries: impl Iterator<Item = (&'a str, &'a str)>) -> Vec<(String, String)> {
    entries
        .filter(|(name, value)| {
            let passable = env_entry_passable(name, value);
            if !passable {
                tracing::warn!(name = ?logged_name(name), "console line env entry dropped: not passable");
            }
            passable
        })
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// The part of a refused entry's name that is safe to log — up to a `=` after its first character or a NUL, whichever
///   comes first: a registry value name such as `KEY=<secret>` would otherwise put the secret into the log.
fn logged_name(name: &str) -> &str {
    let cut = name
        .char_indices()
        .find(|&(at, c)| c == '\0' || (c == '=' && at > 0))
        .map_or(name.len(), |(at, _)| at);
    &name[..cut]
}

/// The pseudo-terminal a path runs in. Dropping it closes it — on Windows `ClosePseudoConsole`, which waits while output is
///   unread ([`CLOSE_NEEDS_DRAIN`]).
enum Master {
    Portable(Box<dyn MasterPty + Send>),
    /// ★`ends` is declared before `console`★ (fields drop in declaration order): if the ends were never taken (a failure
    ///   before `open` took them), the output end closes first, so the console's close cannot wait on output nobody reads.
    Console {
        ends: Option<(std::fs::File, std::fs::File)>,
        console: PseudoConsole,
    },
    /// `real` behind a drop that waits, for the test of a close that hangs.
    #[cfg(all(test, windows))]
    Stuck {
        _gate: a_console_that_does_not_close::Gate,
        real: Box<Master>,
    },
}

impl Master {
    /// The reader of the child's output and the writer of its input — once; a second call is an error.
    fn take_ends(&mut self) -> Result<(Box<dyn Read + Send>, Box<dyn Write + Send>), PtyError> {
        match self {
            Master::Portable(master) => {
                let reader = master
                    .try_clone_reader()
                    .map_err(|e| PtyError::SpawnFailed(format!("clone_reader: {e}")))?;
                let writer = master
                    .take_writer()
                    .map_err(|e| PtyError::SpawnFailed(format!("take_writer: {e}")))?;
                Ok((reader, writer))
            }
            Master::Console { ends, .. } => {
                let (output, input) = ends
                    .take()
                    .ok_or_else(|| PtyError::SpawnFailed("the console ends were taken".into()))?;
                Ok((Box::new(output), Box::new(input)))
            }
            #[cfg(all(test, windows))]
            Master::Stuck { real, .. } => real.take_ends(),
        }
    }

    /// For a way out before the ends were taken: the master is about to close with the child's output unread ([`drain_unread`]).
    fn drain_before_close(&mut self) {
        if let Ok((reader, _)) = self.take_ends() {
            drain_unread(reader);
        }
    }

    fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        match self {
            Master::Portable(master) => master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_width: 0,
                    pixel_height: 0,
                })
                .map_err(|e| e.to_string()),
            Master::Console { console, .. } => {
                console.resize(cols, rows).map_err(|e| e.to_string())
            }
            #[cfg(all(test, windows))]
            Master::Stuck { real, .. } => real.resize(cols, rows),
        }
    }
}

/// The child a path started into its pseudo-terminal; exit statuses are the exit codes.
pub(crate) enum PtyChild {
    /// `ended` = the first exit code read, and the one every later look answers. ★Windows answers the code while the process is
    ///   still being torn down★, and what the watcher does on it can end the process anew with another code, which the pump would
    ///   report as the agent's: the group sweep with 1, the close's console event with `0xC000013A` (measured before the sweep
    ///   existed: about 1 in 20 under load). The console form waits for the process itself and cannot see the code early.
    Portable {
        child: Box<dyn Child + Send + Sync>,
        ended: Option<u32>,
    },
    Console(ConsoleChild),
}

impl PtyChild {
    fn try_wait(&mut self) -> io::Result<Option<u32>> {
        match self {
            PtyChild::Portable { child, ended } => {
                if ended.is_none() {
                    *ended = child.try_wait()?.map(|status| status.exit_code());
                }
                Ok(*ended)
            }
            PtyChild::Console(child) => child.try_wait(),
        }
    }

    fn wait(&mut self) -> io::Result<u32> {
        match self {
            PtyChild::Portable { child, .. } => child.wait().map(|status| status.exit_code()),
            PtyChild::Console(child) => child.wait(),
        }
    }

    fn kill(&mut self) -> io::Result<()> {
        match self {
            PtyChild::Portable { child, .. } => child.kill(),
            PtyChild::Console(child) => child.kill(),
        }
    }
}

/// Both forms hold the process handle until dropped (the [`Reap`] requirement): portable-pty's child holds it, and so does
///   [`ConsoleChild`].
impl Reap for PtyChild {
    fn pid(&self) -> Option<u32> {
        match self {
            PtyChild::Portable { child, .. } => Reap::pid(child),
            PtyChild::Console(child) => Some(child.pid()),
        }
    }

    /// The portable form: the doc of the `Box<dyn portable_pty::Child>` implementation. The console form is `Ok` also when the
    ///   child had already ended, and `Err` when `TerminateProcess` refused a child that has not finished ending.
    fn kill_direct(&mut self) -> io::Result<()> {
        match self {
            PtyChild::Portable { child, .. } => child.kill_direct(),
            PtyChild::Console(child) => child.kill(),
        }
    }

    fn try_reap(&mut self) -> io::Result<bool> {
        Ok(self.try_wait()?.is_some())
    }
}

/// Split out of open() so the terminal-declaration env default injection (load-bearing) is unit-testable without a real spawn.
fn build_pty_command(spec: &CommandSpec) -> CommandBuilder {
    let mut cmd = CommandBuilder::new(&spec.program);
    for a in &spec.args {
        cmd.arg(a);
    }
    cmd.cwd(&spec.cwd);
    // ADR-0475 decision 3: `CommandBuilder::new` copied the daemon's environment and the registry hives; the removals
    //   apply to that inherited block and keep out a default below, while a key the spec sets itself still goes out.
    for k in &spec.env_remove {
        cmd.env_remove(k);
    }
    // ADR-0184: the PTY transport declares a terminal identity to the child (the four rejected alternatives = that ADR).
    // The daemon is launched through WMI (WmiPrvSE.exe parent), so the inherited environment is the **service environment** with no TERM ·
    //   COLORTERM. portable-pty passes the whole inherited environment (+ HKLM/HKCU `Environment` hives on Windows)
    //   but **does not synthesize TERM** (only unix's SHELL). Without it the codex TUI loses the header box's lower border and the prompt
    //   background block (measured 2026-09-08: just these two variables match Windows Terminal). This layer hands out the
    //   PTY, so it asserts "what terminal we are" for every backend.
    // ★Inherited values are overridden★ — the child draws onto our xterm.js widget, not whatever launched the daemon; only the profile
    //   (spec.env) wins over the default.
    // Follows ADR-0049's env default discipline — ★explicit-skip★: a key the profile already gives is not injected (deterministic, not
    //   merge-order last-wins). ★Case-insensitive★: Windows env names are; on unix a lowercase `term` would not override `TERM`
    //   and **both** would go out in the child block — `eq_ignore_ascii_case` blocks that.
    // A key the spec removes gets no default either — the default would undo the removal. A removal names a variable by the
    //   OS rule (`env_key_eq`): on unix removing `term` leaves `TERM`, so its default still goes out.
    for (key, value) in [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")] {
        if !spec.env.iter().any(|(k, _)| k.eq_ignore_ascii_case(key))
            && !spec.env_remove.iter().any(|k| env_key_eq(k, key))
        {
            cmd.env(key, value);
        }
    }
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    cmd
}

/// Reads the output of a path no pump reads to its end on a thread of its own, so that closing its master returns
///   ([`CLOSE_NEEDS_DRAIN`]) — call it before the close. ★Dropping the reader instead is not enough★: portable-pty's master keeps a
///   read handle of its own until its console has closed, so the pipe stays open and full.
fn drain_unread(mut reader: Box<dyn Read + Send>) {
    if !CLOSE_NEEDS_DRAIN {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("engram-pty-drain".into())
        .spawn(move || {
            let _ = io::copy(&mut reader, &mut io::sink());
        });
    if let Err(e) = spawned {
        tracing::warn!("PTY drain thread did not start; closing the terminal may block: {e}");
    }
}

/// Closes the input queue **whichever way the pump ends** and reaps the writer thread.
///
/// ★A `Drop` on purpose★ — normal EOF and a pump-body panic (absorbed by `contain`) both pass here; ★if missed, **a writer thread
///   remains forever for every naturally exited agent**★ (`shutdown()` is not called from the reaper path, so nothing else
///   wakes it, and it holds the queue and the PTY writer handle).
struct WriterStop(Arc<InputQueue>);

impl Drop for WriterStop {
    fn drop(&mut self) {
        self.0.close("the PTY stream ended — nowhere left to send");
    }
}

/// B-2. Split out of the pump closure so the (panic→Failed) mapping is unit-testable without a real PTY child.
fn resolve_pump_reason(result: Result<TerminalReason, Caught>) -> TerminalReason {
    match result {
        Ok(reason) => reason,
        Err(caught) => TerminalReason::Error(format!("pump panicked: {caught}")),
    }
}

/// The pump body: reads until the stream ends or the stop rule fires, then names the reason.
///
/// - `wait_until_free` runs before each read until `shutdown` is set. ★It is the only place a slow viewer holds this thread★: the
///   program is slowed by nobody reading its terminal, never by `emit` waiting (ADR-0562). Whoever sets `shutdown` also releases a
///   wait already begun ([`PtyTransport::shutdown`]).
/// - Bytes read before `shutdown` is set go to `emit`; after it, discarded. EOF or a read error ends the loop.
/// - Once `shutdown` is set: `close_needs_drain` false → the first read that returns ends the loop; true → keep reading and discarding
///   until the first read that returns after `master_closed` is set — `ClosePseudoConsole` waits until
///   its output has been read, so an earlier stop can block the close (and the kill) forever (T-79).
/// - The reason is `Killed` when `shutdown` is set at the end, otherwise `Exited` with `exit_code()` (called either way).
// ADR-0001
// ADR-0562
fn run_pump(
    mut reader: impl Read,
    shutdown: &AtomicBool,
    master_closed: &AtomicBool,
    close_needs_drain: bool,
    mut wait_until_free: impl FnMut(),
    mut emit: impl FnMut(&[u8]),
    exit_code: impl FnOnce() -> Option<i32>,
) -> TerminalReason {
    let mut buf = [0u8; 4096];
    loop {
        if !shutdown.load(Ordering::Acquire) {
            wait_until_free();
        }
        let n = match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        if shutdown.load(Ordering::Relaxed) {
            if !close_needs_drain || master_closed.load(Ordering::Acquire) {
                break;
            }
            continue;
        }
        emit(&buf[..n]);
    }

    let code = exit_code();
    if shutdown.load(Ordering::Acquire) {
        TerminalReason::Killed
    } else {
        TerminalReason::Exited { code }
    }
}

/// What the pump does with the bytes of each read: `watch` looks at them, `core` is told once that the program takes input, then it gets
///   the same bytes.
// ADR-0579
// ADR-0590
fn deliver_to(mut watch: Option<ReportWatch>, core: Arc<OutputCore>) -> impl FnMut(&[u8]) {
    move |bytes| {
        if watch.as_mut().is_some_and(|watch| watch.look(bytes)) {
            core.input_ready();
        }
        core.emit(OutputEvent::TerminalBytes(bytes.to_vec()));
    }
}

impl AgentTransport for PtyTransport {
    fn start(&self, core: Arc<OutputCore>) {
        let taken = self.reader.lock().expect("reader poisoned").take();
        let Some(reader) = taken else {
            // A kill came before this start and took the reader, so no pump will end the agent — without this end the reaper never
            //   takes the session off the roster. The kill is over by now: it holds the reader's lock to its last step.
            if self.shutdown.load(Ordering::Acquire) {
                core.finish(TerminalReason::Killed);
            }
            return;
        };

        // ── Input writer thread ──
        // ★Nobody joins it★ — `core` holds only one pump handle, and waiting inside `shutdown()` violates ADR-0001's 2-verb contract. It
        //   ends by itself when the queue closes (`WriterStop`'s `Drop` and `shutdown()`); a hanging `write_all` is released as an
        //   error by kill+master drop. ★So it **cannot delay the kill causality**★.
        // ★Launched in `start()`, not `open()`★ — `open()` makes the path, `start()` starts it; input before `start()` waits in the queue
        //   and flows out here (ADR-0190 discipline 1).
        if let Some(mut writer) = self.writer.lock().expect("writer poisoned").take() {
            let queue = self.input.clone();
            // ★The id must be passed in to attribute the writer's warnings★ — `core` cannot be held inside (only queue and writer move to
            //   the thread); same `agent = %core.id()` field as the spawn failure branch below.
            let writer_agent = core.id();
            let spawn_result = std::thread::Builder::new()
                .name("engram-pty-writer".into())
                .spawn(move || {
                    input_queue::drain(&queue, "PTY", writer_agent, |bytes| {
                        writer.write_all(bytes)?;
                        writer.flush()
                    });
                });
            if let Err(e) = spawn_result {
                // ★Not silent★: with no writer `send_input` would keep returning `Ok` while bytes never go out — a silent loss. Close the
                //   queue and **reject honestly from then**.
                let reason = format!("failed to start the PTY input writer thread: {e}");
                tracing::warn!(agent = %core.id(), "{reason}");
                self.input.close(&reason);
            }
        }

        let (done_tx, done_rx) = mpsc::channel();
        let sparing = self.family.clone().map(|family| {
            let end = UnreadEnd {
                core: core.clone(),
                shutdown: self.shutdown.clone(),
                drain: self.drain.clone(),
                input: self.input.clone(),
                done: done_tx.clone(),
            };
            *sync::lock(&self.unread_end) = Some(end.clone());
            (family, end, self.master_closed.clone())
        });
        let pump_core = core.clone();
        let child = self.child.clone();
        let drain = self.drain.clone();
        let master_closed = self.master_closed.clone();
        let pause_gate = core.pause_gate().clone();
        *sync::lock(&self.pause_gate) = Some(pause_gate.clone());
        let writer_stop = WriterStop(self.input.clone());
        let watch = ReportWatch::new(
            self.working_rule.clone(),
            self.input_ready_rule.clone(),
            self.working.clone(),
        );
        let deliver = deliver_to(watch, core.clone());
        let working = self.working.clone();

        // ── Natural-exit detection watcher (console only — kept inside PtyTransport) ──
        // Problem: on Windows ConPTY, while the master is alive a child that exits by itself (cmd /c exit) gives the reader no EOF, so the
        //   pump's blocking read never wakes → core.finish is not called → no reaper signal. (Kill path: shutdown drops the master → EOF.)
        // Fix: poll for child termination and **drop the master**, taking the existing EOF→pump break→finish→reaper path.
        //
        // ★The shutdown flag is not touched★, here or by [`UnreadEnd`] — set, the pump reports Killed; a natural exit must be exactly Exited{code} for status · logs
        //   (ADR-0083: reaper disposition is KeepAsIs only for shutdown, KeepDisableAutoRestore otherwise; the exit code is still
        //   needed for diagnostics). The watcher frees the pump, ends the group's rest and drops the master; the pump produces the reason
        //   from try_wait's exit code.
        //
        // ★Deadlock/double-wait safety★: one try_wait never blocks (portable-pty's WinChild clones its process handle and releases its
        //   inner Mutex at once; the console child's is a zero-timeout wait), so the watcher holds our child Mutex **only briefly** and
        //   sleeps — no deadlock against shutdown's child.lock()+kill+wait. Windows has no zombie reaping, and watcher and pump
        //   may both ask because [`PtyChild`] answers every look with the first code it read.
        let watcher_child = self.child.clone();
        let watcher_master = self.master.clone();
        let watcher_shutdown = self.shutdown.clone();
        let watcher_gate = pause_gate.clone();
        let watcher_agent = core.id();
        let leftovers = self.group.after_leader_exit();
        #[cfg(test)]
        let on_natural_close = self.on_natural_close.clone();
        let watcher = std::thread::Builder::new()
            .name("engram-pty-watcher".into())
            .spawn(move || loop {
                if watcher_shutdown.load(Ordering::Relaxed) {
                    return;
                }
                let exited = sync::lock(&watcher_child).try_wait().ok().flatten();
                if let (Some(code), Some((family, unread_end, closed))) = (exited, &sparing) {
                    // The gate, the group and the master in the order of the branch below, and for its reasons. The close leaves the lock:
                    //   nobody waits for one that hangs, and only the closing thread publishes `master_closed`.
                    // ADR-0604
                    watcher_gate.open_for_good();
                    end_sparing(family, Some(watcher_agent));
                    let master = watcher_master.lock().expect("master poisoned").take();
                    close_beside(master, closed.clone(), Some(watcher_agent));
                    unread_end.announce(Some(code as i32), LAST_OUTPUT_WAIT);
                    return;
                }
                if exited.is_some() {
                    // ADR-0562: before the master lock — the close below waits for a reader, and a pump paused by a slow viewer would
                    //   leave it holding that lock for as long as the pause lasts, with `resize` and a kill waiting behind it. What the
                    //   console still holds is read out past the marks. Elsewhere the close waits for nobody and the pause stays: a
                    //   descendant outside the group may go on writing.
                    //
                    // ADR-0434: there the rest of the group ends before the close too — a descendant that keeps writing can keep the
                    //   close from returning although the pump reads (measured, paused before or not). The members would end with the
                    //   Job moments later anyway. ★Only after `try_wait` above has read and kept the exit code★: a leader still being
                    //   torn down is a member too. It reaches Job members only: a descendant started before the child was adopted is outside
                    //   (the `transport/spawn.rs` header, T-53) and can still keep the close from returning.
                    if CLOSE_NEEDS_DRAIN {
                        watcher_gate.open_for_good();
                        if let Err(e) = leftovers.end_rest() {
                            tracing::warn!(agent = %watcher_agent, "PTY group sweep failed; closing the terminal may block: {e}");
                        }
                    }
                    // ADR-0001: the master drops while its lock is held. `shutdown()` takes this lock before publishing `master_closed`,
                    //   so the pump keeps draining until this close returns — dropping the master after the guard would break that.
                    {
                        let mut master = watcher_master.lock().expect("master poisoned");
                        #[cfg(test)]
                        if let Some(hook) = on_natural_close.lock().unwrap().as_ref() {
                            hook();
                        }
                        drop(master.take());
                    }
                    // ADR-0430: unix — a same-group descendant that ignores the hang-up keeps the slave open, so the pump would never
                    //   see EOF and the group owner would never drop; end what is left of the group. The hang-up came
                    //   from the leader's exit, not from the close above: the pump's reader still holds the master open.
                    if !CLOSE_NEEDS_DRAIN {
                        if let Err(e) = leftovers.end_rest() {
                            tracing::warn!(agent = %watcher_agent, "PTY group sweep failed; the session may not end: {e}");
                        }
                    }
                    return;
                }
                // ADR-0604: this thread also hears who joins the group, so it comes round at once then.
                let pause = Duration::from_millis(50);
                match &sparing {
                    Some((family, ..)) => family.listen(pause),
                    None => std::thread::sleep(pause),
                }
            })
            .expect("spawn pty watcher thread");
        drop(watcher);

        let handle = std::thread::spawn(move || {
            // ★When the pump ends the writer ends too — this guard makes that one body (the `WriterStop` doc)★; outside `contain` so drop
            //   passes in both normal and panic branches.
            let _writer_stop = writer_stop;
            // ── B-2: wrap the pump body with contain ──
            // A pump-thread panic (emit/read/try_wait) would silence that agent's output permanently with no detection or state transition
            //   (a §5 violation). Catch the body with contain; on panic make it a Failed transition via core.finish(Error), visible to user/LLM.
            //
            // UnwindSafe: the closure's captures (reader, child, drain, master_closed, pause_gate, and deliver with the core and this
            //   agent's report watch) are unused after a panic except the core, whose finish runs outside the mark, and the thread ends
            //   right after — no logical invariant breaks; `AssertUnwindSafe` says so (the `dyn Read` reader is not `UnwindSafe`).
            // ★The capture list is **specific to this agent** — the premise of the poison scope argument below★: **resources shared by
            //   several agents** (a global registry) must not go through this closure, or this thread's panic becomes another agent's re-panic.
            //   ★Fix the list **together** when captures change★.
            // ★Mutex poison scope★: only the child lock in the reason production below is poison-tolerant (`sync::lock`) — it is this
            //   agent's own. A panic inside the core's emit (holding replay/subscribers locks) poisons core Mutexes that are not
            //   poison-tolerant → the next
            //   `.expect("...poisoned")` re-panics; the finish outside the marker takes replay first, so usually the hook ends the daemon
            //   there. No real panic source exists on the emit path now (the output sink's send returns Err). The core lock stays fail-fast
            //   on purpose — poison signals possible data inconsistency, so ending beats `into_inner` and writing on.
            // ADR-0292
            let normal_reason = contain(std::panic::AssertUnwindSafe(|| {
                run_pump(
                    reader,
                    &drain,
                    &master_closed,
                    CLOSE_NEEDS_DRAIN,
                    || pause_gate.wait_until_free(),
                    deliver,
                    // On the kill path `shutdown`'s kill + wait may already have reaped the child, so this can be `None` — harmless
                    //   (reason `Killed`, code unused).
                    || match sync::lock(&child).try_wait() {
                        Ok(Some(code)) => Some(code as i32),
                        _ => None,
                    },
                )
            }));

            // ★Finalize once★: the pump calls finish only here, outside the closure — normal and panic branches converge into one reason
            //   (normal → the closure's; panic → Error), and overlapping calls pass exactly once via OutputCore.finalized.swap(AcqRel)
            //   (ADR-0005).
            let reason = resolve_pump_reason(normal_reason);

            // ADR-0579: before `finish`, on every way here — a program that has ended does not work, whatever it said last, and whoever sees
            //   the end published must see that too.
            working.store(false, Ordering::Relaxed);

            // ADR-0292: ★do not move finish into the closure above★ — a panic in a finish inside the marker is contained, and a re-called
            //   finish is blocked by the finalize gate, leaving a `Running` with no terminal transition (ADR-0005).
            pump_core.finish(reason);

            // G-1: completion signal for core.join_pump's recv_timeout; ignored if the receiver vanished (detached after timeout). ★Always
            //   sent on the panic path too★ (contain absorbed it) — join_pump does not stall past 5 s.
            let _ = done_tx.send(());
        });

        core.attach_pump(handle, done_rx);
    }

    /// Puts into the queue and returns **immediately** — the OS write is the writer thread's job. ★Contract · cap · 「failure after
    ///   acceptance」: the [`crate::transport::input_queue`] module header★ (not repeated).
    fn send_input(&self, input: InputEvent) -> Result<(), PtyError> {
        let InputEvent::Raw(bytes) = input;
        // ★Only accepted input raises the latch — rejected input does not raise it★ (source of record = the `input_seen` field doc).
        let accepted = self.input.push(bytes);
        if accepted.is_ok() {
            self.input_seen.store(true, Ordering::Release);
        }
        accepted
    }

    /// What the program says of itself, by the rule of [`PtyTransport::with_working_rule`]; `false` without a rule, before a report and
    ///   once the end is announced.
    // ADR-0579
    fn holds_work(&self) -> bool {
        self.working.load(Ordering::Relaxed)
    }

    fn flush_input(&self, timeout: Duration) -> Result<(), PtyError> {
        self.input.wait_drained(timeout)
    }

    /// ★On Windows it can wait while the pump is paused★: the console reads no resize while its output is stuck, and after 683 of them
    ///   the next one blocked until the viewer caught up or a stop came (measured). So never call it on an async worker. Accepted —
    ///   the terminal view sends a size only once it has stood for 50 ms, so that many inside one pause take over 34 s.
    // ADR-0562
    fn resize(&self, cols: u16, rows: u16) -> Result<(), PtyError> {
        if let Some(master) = self.master.lock().expect("master poisoned").as_ref() {
            master
                .resize(cols, rows)
                .map_err(|e| PtyError::SpawnFailed(format!("resize: {e}")))?;
        }
        Ok(())
    }

    /// ★Terminal mode does not receive the interrupt command — the terminal receives keys directly★.
    ///
    /// ★Do not substitute Ctrl-C (0x03)★: the path does not know whether a turn is running, and the claude · codex TUI can **exit** on a
    ///   second Ctrl-C when idle (likely — codex source read, claude unmeasured, ADR-0245), so the bus `agent.interrupt`
    ///   could break 「≠ kill — the process lives」 and kill the agent. A person types Esc · Ctrl-C in the terminal slot; those flow as
    ///   ordinary input (`send_input`). The rejection becomes CONFLICT on the bus.
    // ADR-0245
    fn interrupt(&self) -> Result<(), PtyError> {
        Err(PtyError::Unsupported(
            "PtyTransport::interrupt (terminal mode does not accept the interrupt command — the terminal takes keys directly)"
                .into(),
        ))
    }

    /// Resource closing stages 1~5 are in **absolute order**: child, group, terminal.
    // ADR-0001
    fn shutdown(&self) {
        // 1. shutdown signal — so the pump transitions to Killed at termination — then the pause gate, ★before anything below that can
        //   wait★: a paused pump reads nothing, and the kill's waits and the close in 5 need it to go on reading (ADR-0562). Only two
        //   locks held for a moment are taken here.
        self.shutdown.store(true, Ordering::Release);
        self.drain.store(true, Ordering::Release);
        let gate = sync::lock(&self.pause_gate).clone();
        if let Some(gate) = gate {
            gate.open_for_good();
        }

        // 1a. A reader still here = `start()` has not run: no pump drains the close in 5, so a thread of this kill does. The lock is
        //   held to the end — a `start()` that lands meanwhile waits and then ends the agent.
        let mut unstarted = self.reader.lock().expect("reader poisoned");
        if let Some(reader) = unstarted.take() {
            drain_unread(reader);
        }

        // 1b. Close the input queue — the writer sees it and ends. ★Only the queue's lock is taken, so it cannot hang★ (a blocking-write
        //   writer has released it — `InputQueue::close` doc). ★Cost: input not yet out is lost★ — the child dies on the next line anyway.
        self.input.close("the agent was terminated");

        // 2~3. wait is a reap (zombie prevention). The second call is Err since it already died — ignored (idempotent).
        {
            let mut child = self.child.lock().expect("child poisoned");
            // ★No kill once it is reaped★ — portable-pty's unix kill signals the raw pid without looking at the cached status, and
            //   after the watcher reaped the child that number may already be someone else's (ADR-0434).
            if !matches!(child.try_wait(), Ok(Some(_))) {
                let _ = child.kill();
            }
            let _ = child.wait();
        }

        // ADR-0604: 4 and 5 for a path that spares window programs — the same order, but the close runs beside, publishes itself, and
        //   nobody waits for it. Without a pump the thread of 1a reads for it.
        if let Some(family) = &self.family {
            let unread_end = sync::lock(&self.unread_end).clone();
            let agent = unread_end.as_ref().map(|end| end.core.id());
            end_sparing(family, agent);
            let master = self.master.lock().expect("master poisoned").take();
            close_beside(master, self.master_closed.clone(), agent);
            // Not under the reader's lock: `start` waits for it, and announces the end itself then.
            drop(unstarted);
            if let Some(end) = unread_end {
                end.announce(None, LAST_OUTPUT_WAIT);
            }
            return;
        }

        // 4. Terminate the whole group → down to grandchild processes → release the ConPTY slave handle. Unix: the session leader's
        //   process group (ADR-0430).
        let _ = self.group.terminate(1);

        // 5. master.take() → drop → ClosePseudoConsole → reader EOF — the core of the kill causality. Where `CLOSE_NEEDS_DRAIN` holds, the
        //   close returns only because a running pump (a paused one was released in 1) keeps draining until 5b (`run_pump`), or the
        //   thread of 1a does; after a contained pump panic nobody does and it can still block (S34 TRD §3B residual). If the watcher took the master first, this lock waits for its close (it drops under the lock).
        let _ = self.master.lock().expect("master poisoned").take();
        // 5b. Only after the statement above has completed — publishing earlier lets the pump stop while
        //     `ClosePseudoConsole` still waits for its output to be read (T-79).
        self.master_closed.store(true, Ordering::Release);
    }

    fn capabilities(&self) -> TransportCaps {
        TransportCaps {
            input: InputCaps {
                raw: true,
                message: false,
                attachment: false,
            },
            output: OutputCaps {
                terminal_bytes: true,
                structured: false,
                markdown: false,
                tool_events: false,
                usage: false,
            },
            control: ControlCaps {
                resize: true,
                // ADR-0245: the terminal receives interrupt directly — see [`Self::interrupt`].
                interrupt: false,
                cancel: false,
                graceful_shutdown: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{AgentId, AgentInfo, AgentStatus, StatusSink};
    use std::cell::Cell;
    use std::sync::Mutex;

    pub(super) struct CapturingStatusSink {
        statuses: Mutex<Vec<AgentStatus>>,
    }
    impl CapturingStatusSink {
        pub(super) fn new() -> Arc<Self> {
            Arc::new(Self {
                statuses: Mutex::new(Vec::new()),
            })
        }
        pub(super) fn statuses(&self) -> Vec<AgentStatus> {
            self.statuses.lock().unwrap().clone()
        }
    }
    impl StatusSink for CapturingStatusSink {
        fn status_changed(&self, _id: AgentId, status: AgentStatus, _epoch: u32) {
            self.statuses.lock().unwrap().push(status);
        }
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    /// Removes the folder [`shim_spec`] made when dropped.
    pub(super) struct ShimDir(std::path::PathBuf);

    impl Drop for ShimDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A console-line spec ([`CommandSpec::console_line`]) that runs `script` as `probe.cmd` with `args`, in a fresh folder whose
    ///   name holds a space — written, not started.
    pub(super) fn shim_spec(script: &str, args: &[&str]) -> (CommandSpec, ShimDir) {
        use engram_dashboard_platform::shell::{launch_command, ResolvedProgram};
        let root = std::env::temp_dir().join(format!("engram-pty-shim-{}", uuid::Uuid::new_v4()));
        let dir = root.join("shim dir");
        std::fs::create_dir_all(&dir).expect("shim folder");
        let program = dir.join("probe.cmd");
        std::fs::write(&program, script).expect("shim file");
        let resolved = ResolvedProgram {
            path: program,
            shim: true,
        };
        let launch = launch_command(&resolved, args.iter().map(|a| a.to_string()).collect())
            .expect("the shim rule accepts the args");
        (
            CommandSpec::from_launch(launch, Vec::new(), dir),
            ShimDir(root),
        )
    }

    #[test]
    fn an_env_entry_no_block_can_carry_is_dropped_and_the_rest_kept() {
        let entries = [
            ("PATH", "C:\\bin"),
            ("", "default value"),
            ("A=B", "x"),
            ("NUL", "x\0y"),
            ("TERM", "xterm-256color"),
        ];
        assert_eq!(
            passable_env(entries.into_iter()),
            vec![
                ("PATH".to_string(), "C:\\bin".to_string()),
                ("TERM".to_string(), "xterm-256color".to_string()),
            ]
        );
    }

    #[test]
    fn a_dropped_entry_is_logged_without_what_follows_a_late_equals_or_a_nul() {
        for (name, logged) in [
            ("KEY=secret", "KEY"),
            ("KEY\0secret", "KEY"),
            ("=C:", "=C:"),
            ("=C:=x", "=C:"),
            ("PLAIN", "PLAIN"),
            ("", ""),
        ] {
            assert_eq!(logged_name(name), logged, "{name:?}");
        }
    }

    #[test]
    fn a_launch_becomes_a_spec_of_the_same_form() {
        use engram_dashboard_platform::shell::LaunchCommand;
        let cwd = std::path::PathBuf::from(".");
        let line = CommandSpec::from_launch(
            LaunchCommand::ConsoleLine {
                program: "cmd.exe".into(),
                line: "/d /s /c \"x\"".into(),
            },
            vec![("K".into(), "V".into())],
            cwd.clone(),
        );
        assert_eq!(line.program, "cmd.exe");
        assert!(line.args.is_empty());
        assert_eq!(line.console_line.as_deref(), Some("/d /s /c \"x\""));
        assert_eq!(line.env, vec![("K".to_string(), "V".to_string())]);
        let direct = CommandSpec::from_launch(
            LaunchCommand::Direct {
                program: "tool.exe".into(),
                args: vec!["a b".into()],
            },
            Vec::new(),
            cwd,
        );
        assert_eq!(direct.args, vec!["a b".to_string()]);
        assert_eq!(direct.console_line, None);
        let (shim, _dir) = shim_spec("", &["a b"]);
        assert!(shim.args.is_empty());
        assert!(
            shim.console_line
                .as_deref()
                .is_some_and(|line| line.ends_with(r#"probe.cmd" "a b"""#)),
            "{shim:?}"
        );
    }

    // ── Terminal declaration env (TERM/COLORTERM) ──

    fn spec_with_env(env: Vec<(String, String)>) -> CommandSpec {
        CommandSpec {
            program: "cmd.exe".to_string(),
            args: Vec::new(),
            env,
            cwd: std::path::PathBuf::from("."),
            console_line: None,
            env_remove: Vec::new(),
        }
    }

    /// Both forms refuse by themselves, naming the folder, before a terminal is opened — portable-pty would start the argv form
    ///   in the home folder. The program does not exist, so nothing starts where the refusal is missing either.
    // ADR-0583
    #[test]
    fn a_folder_that_is_not_there_is_refused_by_the_link_itself() {
        let folder = std::env::temp_dir().join(format!("engram-pty-cwd-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&folder).expect("the sample folder");
        let taken = folder.join("taken");
        std::fs::write(&taken, "a file").expect("the sample file");
        for cwd in [folder.join("gone"), taken] {
            for console_line in [None, Some("/d /c exit".to_string())] {
                let spec = CommandSpec {
                    program: "engram-no-such-program.exe".to_string(),
                    cwd: cwd.clone(),
                    console_line,
                    ..spec_with_env(Vec::new())
                };
                let refused = PtyTransport::open(&spec, 80, 24)
                    .err()
                    .expect("nothing may start");
                let PtyError::SpawnFailed(text) = &refused else {
                    panic!("{refused:?}");
                };
                assert!(
                    text.starts_with(&format!(
                        "the working folder {} cannot be used: ",
                        cwd.display()
                    )),
                    "{:?}: {text}",
                    spec.console_line
                );
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// ★Do not assert with `get_env`★ — it also queries the base env (`std::env::vars_os()` + Windows registry hives), so a dev shell with
    ///   TERM · COLORTERM passes **even with the injection deleted** (measured). `iter_extra_env_as_str` returns only what the
    /// caller put in. Value sentinels likewise must not be ones the environment can produce (`dumb`).
    fn extra_env(cmd: &CommandBuilder) -> Vec<(String, String)> {
        let mut entries: Vec<(String, String)> = cmd
            .iter_extra_env_as_str()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        entries.sort();
        entries
    }

    const SENTINEL_TERM: &str = "engram-sentinel-term";

    #[test]
    fn pty_command_declares_terminal_env_by_default() {
        let cmd = build_pty_command(&spec_with_env(Vec::new()));
        assert_eq!(
            extra_env(&cmd),
            vec![
                ("COLORTERM".to_string(), "truecolor".to_string()),
                ("TERM".to_string(), "xterm-256color".to_string()),
            ]
        );
    }

    #[test]
    fn profile_env_overrides_terminal_default() {
        let cmd = build_pty_command(&spec_with_env(vec![(
            "TERM".to_string(),
            SENTINEL_TERM.to_string(),
        )]));
        assert_eq!(
            extra_env(&cmd),
            vec![
                ("COLORTERM".to_string(), "truecolor".to_string()),
                ("TERM".to_string(), SENTINEL_TERM.to_string()),
            ],
            "profile keys get no default injected (exactly 1) · keys the profile did not give keep the default"
        );
    }

    /// ADR-0049 case-insensitive discipline. ★On Windows, reverting `eq_ignore_ascii_case` to `==` stays green (measured 2026-09-08)★ —
    ///   `CommandBuilder`'s map folds keys to lowercase there. The divergence is on unix, where both entries go out and make 3 —
    /// this is the net for that side. (Deleting the injection is caught too: the COLORTERM entry disappears.)
    #[test]
    fn lowercase_profile_key_suppresses_terminal_default() {
        let cmd = build_pty_command(&spec_with_env(vec![(
            "term".to_string(),
            SENTINEL_TERM.to_string(),
        )]));
        assert_eq!(
            extra_env(&cmd),
            vec![
                ("COLORTERM".to_string(), "truecolor".to_string()),
                ("term".to_string(), SENTINEL_TERM.to_string()),
            ]
        );
    }

    /// ★A removed terminal key gets no default, unless the spec sets it★ — the TERM default would otherwise undo the removal;
    ///   the other default stays. `get_env` is right here: the removal also took any inherited TERM out of the block.
    // ADR-0475 decision 3
    #[test]
    fn a_removed_terminal_key_gets_no_default_unless_the_spec_sets_it() {
        let mut removed = spec_with_env(Vec::new());
        removed.env_remove = vec!["TERM".to_owned()];
        let cmd = build_pty_command(&removed);
        assert_eq!(
            cmd.get_env("TERM"),
            None,
            "the TERM default undid the removal"
        );
        assert_eq!(
            cmd.get_env("COLORTERM").and_then(|v| v.to_str()),
            Some("truecolor")
        );

        // The removal's key is compared by the OS rule: on Windows `term` names TERM (no default); elsewhere it names another
        //   variable and the TERM default stays — that side is `env_key_eq`'s own unit test (platform `env.rs`).
        let mut lower = spec_with_env(Vec::new());
        lower.env_remove = vec!["term".to_owned()];
        let cmd = build_pty_command(&lower);
        let expected = (!env_key_eq("term", "TERM")).then_some("xterm-256color");
        assert_eq!(cmd.get_env("TERM").and_then(|v| v.to_str()), expected);

        let mut set = spec_with_env(vec![("TERM".to_owned(), SENTINEL_TERM.to_owned())]);
        set.env_remove = vec!["TERM".to_owned()];
        let cmd = build_pty_command(&set);
        assert_eq!(
            cmd.get_env("TERM").and_then(|v| v.to_str()),
            Some(SENTINEL_TERM)
        );
    }

    /// ★A removal reaches the inherited block, and a key the spec sets is kept★ — the builder copied this process's environment
    ///   (the daemon's), so a variable of it is in the child's block until the spec removes it; one the spec both removes and sets
    ///   goes out with the spec's value. `get_env` reads the whole block here on purpose: the inherited copy is what is removed.
    // ADR-0475 decision 3
    #[test]
    fn a_removed_variable_leaves_the_pty_block_unless_the_spec_sets_it() {
        let tag = uuid::Uuid::new_v4().simple().to_string().to_uppercase();
        let inherited = format!("ENGRAM_TEST_INHERITED_{tag}");
        let kept = format!("ENGRAM_TEST_KEPT_{tag}");
        std::env::set_var(&inherited, "from-daemon");
        std::env::set_var(&kept, "from-daemon");
        let plain = build_pty_command(&spec_with_env(Vec::new()));
        let mut spec = spec_with_env(vec![(kept.clone(), "from-spec".to_owned())]);
        spec.env_remove = vec![inherited.clone(), kept.clone()];
        let removed = build_pty_command(&spec);
        std::env::remove_var(&inherited);
        std::env::remove_var(&kept);

        assert!(
            plain.get_env(&inherited).is_some(),
            "the premise: the builder carries this process's environment"
        );
        assert_eq!(
            removed.get_env(&inherited),
            None,
            "the removed variable stayed in the block"
        );
        assert_eq!(
            removed.get_env(&kept).and_then(|v| v.to_str()),
            Some("from-spec"),
            "the key the spec sets did not go out with its value"
        );
    }

    // ── B-2: whether the panic contain result is mapped to an Error reason ──
    #[test]
    fn resolve_pump_reason_panic_becomes_error() {
        let result = contain(std::panic::AssertUnwindSafe(|| -> TerminalReason {
            panic!("boom in pump");
        }));
        let reason = resolve_pump_reason(result);
        match reason {
            TerminalReason::Error(msg) => {
                assert!(msg.starts_with("pump panicked:"), "Error prefix: {msg}");
                assert!(
                    msg.contains("boom in pump"),
                    "original panic message preserved: {msg}"
                );
            }
            other => panic!("a panic must map to Error: {other:?}"),
        }
    }

    // ── B-2: the normal-exit reason is passed through as is ──
    #[test]
    fn resolve_pump_reason_normal_passthrough() {
        let ok = contain(std::panic::AssertUnwindSafe(|| -> TerminalReason {
            TerminalReason::Exited { code: Some(0) }
        }));
        assert!(matches!(
            resolve_pump_reason(ok),
            TerminalReason::Exited { code: Some(0) }
        ));
        let killed = contain(std::panic::AssertUnwindSafe(|| -> TerminalReason {
            TerminalReason::Killed
        }));
        assert!(matches!(
            resolve_pump_reason(killed),
            TerminalReason::Killed
        ));
    }

    // ── B-2: panic reason → core.finish → Failed transition (exactly once) ──
    #[test]
    fn panic_reason_finishes_core_as_failed_once() {
        let status_sink = CapturingStatusSink::new();
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            status_sink.clone() as Arc<dyn StatusSink>,
            crate::output_core::TurnWiring::detached(),
        ));

        let panicked = contain(std::panic::AssertUnwindSafe(|| -> TerminalReason {
            panic!("simulated pump panic")
        }));
        let reason = resolve_pump_reason(panicked);
        core.finish(reason);
        // (race simulation) even if a normal EOF finish comes late, it is ignored by finalize once.
        core.finish(TerminalReason::Exited { code: Some(0) });

        let statuses = status_sink.statuses();
        assert_eq!(statuses.len(), 1, "finalize once — only 1 status change");
        match &statuses[0] {
            AgentStatus::Failed { message } => {
                assert!(
                    message.contains("pump panicked"),
                    "Failed message: {message}"
                );
            }
            other => panic!("a panic must transition to Failed: {other:?}"),
        }
        assert!(matches!(core.status(), AgentStatus::Failed { .. }));
    }

    // ── B-2: one agent's pump panic does not propagate to other agents (isolation) ──
    #[test]
    fn pump_panic_does_not_affect_other_agent() {
        let sink_a = CapturingStatusSink::new();
        let sink_b = CapturingStatusSink::new();
        let core_a = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            sink_a.clone() as Arc<dyn StatusSink>,
            crate::output_core::TurnWiring::detached(),
        ));
        let core_b = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            sink_b.clone() as Arc<dyn StatusSink>,
            crate::output_core::TurnWiring::detached(),
        ));

        let panicked = contain(std::panic::AssertUnwindSafe(|| -> TerminalReason {
            panic!("A panic")
        }));
        core_a.finish(resolve_pump_reason(panicked));

        core_b.emit(OutputEvent::TerminalBytes(b"alive".to_vec()));
        core_b.finish(TerminalReason::Exited { code: Some(0) });

        assert!(
            matches!(core_a.status(), AgentStatus::Failed { .. }),
            "A is Failed"
        );
        assert!(
            matches!(core_b.status(), AgentStatus::Exited { code: Some(0) }),
            "B exits normally, unaffected"
        );
        assert_eq!(sink_b.statuses().len(), 1, "B has 1 status change (normal)");
    }

    // ── PtyChild ──

    /// A child whose exit code changes after it was first read, as Windows lets it.
    #[cfg(windows)]
    #[test]
    fn the_first_exit_code_read_is_the_one_kept() {
        use portable_pty::{ChildKiller, ExitStatus};

        #[derive(Debug)]
        struct ChangesItsCode(Vec<Option<u32>>);
        impl ChildKiller for ChangesItsCode {
            fn kill(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
                unreachable!("not asked for here")
            }
        }
        impl Child for ChangesItsCode {
            fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
                Ok(self.0.remove(0).map(ExitStatus::with_exit_code))
            }
            fn wait(&mut self) -> io::Result<ExitStatus> {
                unreachable!("not asked for here")
            }
            fn process_id(&self) -> Option<u32> {
                None
            }
            fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
                None
            }
        }

        let mut child = PtyChild::Portable {
            child: Box::new(ChangesItsCode(vec![None, Some(7), Some(0xC000_013A)])),
            ended: None,
        };
        let seen: Vec<Option<u32>> = (0..3).map(|_| child.try_wait().unwrap()).collect();
        assert_eq!(seen, [None, Some(7), Some(7)]);
    }

    // ── run_pump: the stop rules, driven by a scripted reader ──

    /// One scripted `read` result. The `*Then*` steps raise a flag first, as a kill landing while that
    /// read is in flight would.
    enum Step {
        Bytes(&'static [u8]),
        ShutdownThenBytes(&'static [u8]),
        MasterClosedThenBytes(&'static [u8]),
        Eof,
        Fail,
    }

    /// Plays `steps` in order. A read past the end panics at once — so a loop that should have stopped
    /// fails right there instead of hanging.
    struct ScriptedReader<'a> {
        steps: std::collections::VecDeque<Step>,
        reads: &'a Cell<usize>,
        shutdown: &'a AtomicBool,
        master_closed: &'a AtomicBool,
    }

    impl Read for ScriptedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reads.set(self.reads.get() + 1);
            let step = self.steps.pop_front().unwrap_or_else(|| {
                panic!(
                    "read #{} is past the end of the script — the pump kept reading",
                    self.reads.get()
                )
            });
            let bytes = match step {
                Step::Bytes(b) => b,
                Step::ShutdownThenBytes(b) => {
                    self.shutdown.store(true, Ordering::Release);
                    b
                }
                Step::MasterClosedThenBytes(b) => {
                    self.master_closed.store(true, Ordering::Release);
                    b
                }
                Step::Eof => return Ok(0),
                Step::Fail => return Err(std::io::Error::other("scripted read error")),
            };
            buf[..bytes.len()].copy_from_slice(bytes);
            Ok(bytes.len())
        }
    }

    struct PumpRun {
        reason: TerminalReason,
        emitted: Vec<Vec<u8>>,
        reads: usize,
        /// How many reads had been made at each wait.
        waits: Vec<usize>,
    }

    fn pump_script(close_needs_drain: bool, steps: Vec<Step>) -> PumpRun {
        let shutdown = AtomicBool::new(false);
        let master_closed = AtomicBool::new(false);
        let reads = Cell::new(0);
        let mut reader = ScriptedReader {
            steps: steps.into(),
            reads: &reads,
            shutdown: &shutdown,
            master_closed: &master_closed,
        };
        let mut emitted = Vec::new();
        let mut waits = Vec::new();
        let reason = run_pump(
            &mut reader,
            &shutdown,
            &master_closed,
            close_needs_drain,
            || waits.push(reads.get()),
            |bytes| emitted.push(bytes.to_vec()),
            || Some(3),
        );
        PumpRun {
            reason,
            emitted,
            reads: reads.get(),
            waits,
        }
    }

    #[test]
    fn bytes_read_after_shutdown_are_not_emitted() {
        for drain in [false, true] {
            let run = pump_script(
                drain,
                vec![
                    Step::Bytes(b"before"),
                    Step::ShutdownThenBytes(b"after"),
                    Step::Bytes(b"later"),
                    Step::MasterClosedThenBytes(b"last"),
                ],
            );
            assert_eq!(
                run.emitted,
                vec![b"before".to_vec()],
                "drain = {drain}: only bytes read before shutdown may reach viewers"
            );
        }
    }

    #[test]
    fn with_drain_the_pump_keeps_reading_until_the_master_is_closed() {
        let run = pump_script(
            true,
            vec![
                Step::ShutdownThenBytes(b"a"),
                Step::Bytes(b"b"),
                Step::Bytes(b"c"),
                Step::Eof,
            ],
        );
        assert_eq!(
            run.reads, 4,
            "the pump stopped draining before the master was closed"
        );
        assert!(run.emitted.is_empty());
        assert!(matches!(run.reason, TerminalReason::Killed));
    }

    #[test]
    fn with_drain_the_first_read_after_the_master_closed_ends_the_loop_without_eof() {
        let run = pump_script(
            true,
            vec![
                Step::ShutdownThenBytes(b"a"),
                Step::Bytes(b"b"),
                Step::MasterClosedThenBytes(b"c"),
            ],
        );
        assert_eq!(run.reads, 3);
        assert!(run.emitted.is_empty());
        assert!(matches!(run.reason, TerminalReason::Killed));
    }

    #[test]
    fn without_drain_the_first_read_after_shutdown_ends_the_loop() {
        let run = pump_script(
            false,
            vec![Step::Bytes(b"a"), Step::ShutdownThenBytes(b"b")],
        );
        assert_eq!(run.reads, 2);
        assert_eq!(run.emitted, vec![b"a".to_vec()]);
        assert!(matches!(run.reason, TerminalReason::Killed));
    }

    // ADR-0562
    #[test]
    fn the_pump_waits_before_every_read_and_never_again_after_shutdown() {
        let run = pump_script(
            true,
            vec![
                Step::Bytes(b"a"),
                Step::Bytes(b"b"),
                Step::ShutdownThenBytes(b"c"),
                Step::Bytes(b"d"),
                Step::MasterClosedThenBytes(b"e"),
            ],
        );
        assert_eq!(run.reads, 5);
        assert_eq!(run.waits, [0, 1, 2]);

        let run = pump_script(
            false,
            vec![
                Step::Bytes(b"a"),
                Step::Bytes(b"b"),
                Step::ShutdownThenBytes(b"c"),
            ],
        );
        assert_eq!(run.reads, 3);
        assert_eq!(run.waits, [0, 1, 2]);
    }

    #[test]
    fn eof_or_a_read_error_ends_the_loop() {
        for (drain, end) in [(false, Step::Eof), (true, Step::Eof), (true, Step::Fail)] {
            let run = pump_script(drain, vec![Step::Bytes(b"a"), end]);
            assert_eq!(run.reads, 2);
            assert_eq!(run.emitted, vec![b"a".to_vec()]);
        }
    }

    #[test]
    fn the_reason_is_killed_after_shutdown_and_exited_with_the_code_otherwise() {
        let exited = pump_script(true, vec![Step::Bytes(b"a"), Step::Eof]);
        assert!(matches!(
            exited.reason,
            TerminalReason::Exited { code: Some(3) }
        ));
        let killed = pump_script(true, vec![Step::ShutdownThenBytes(b"a"), Step::Eof]);
        assert!(matches!(killed.reason, TerminalReason::Killed));
    }
}

/// The wiring of the [`PtyTransport::input_seen`] latch — ★launches a real child process★ (`cmd.exe`, so `#[cfg(windows)]` and a separate
///   module from the process-free `mod tests` above). Why these two remain without a production consumer: that field's doc.
// ADR-0217
#[cfg(all(test, windows))]
mod input_seen_latch {
    use super::*;
    use crate::transport::input_queue::INPUT_QUEUE_MAX_BYTES;

    fn echo(text: &str) -> CommandSpec {
        CommandSpec {
            program: "cmd.exe".into(),
            args: vec!["/c".into(), "echo".into(), text.into()],
            env: vec![],
            cwd: std::path::PathBuf::from("."),
            console_line: None,
            env_remove: Vec::new(),
        }
    }

    /// ★The first accepted input raises the latch★ — without it the path can no longer say 「the child has not yet printed any user · model
    ///   content」.
    #[test]
    fn the_first_accepted_input_raises_the_latch() {
        let (transport, _pid) = PtyTransport::open(&echo("x"), 80, 24).expect("open");
        assert!(
            !transport.input_seen.load(Ordering::Acquire),
            "the latch is already raised before any input"
        );
        transport
            .send_input(InputEvent::Raw(vec![b'x']))
            .expect("within the queue cap");
        assert!(
            transport.input_seen.load(Ordering::Acquire),
            "input came in but the latch was not raised"
        );
        transport.shutdown();
    }

    /// ★The interrupt command is rejected and nothing is written to the PTY★ — if 0x03 entered the queue again it could kill an idle TUI.
    // ADR-0245
    #[test]
    fn interrupt_is_refused_and_writes_nothing() {
        let (transport, _pid) = PtyTransport::open(&echo("x"), 80, 24).expect("open");
        // ★Measure before `start()`★ — with no writer, what is in the queue is not removed so 「did not write」 is deterministic.
        assert!(
            matches!(transport.interrupt(), Err(PtyError::Unsupported(_))),
            "interrupt in terminal mode must be `Unsupported`"
        );
        assert_eq!(
            transport.input.queued_bytes(),
            0,
            "the refused interrupt left bytes in the input queue"
        );
        assert!(
            !transport.input_seen.load(Ordering::Acquire),
            "the refused interrupt raised the input latch"
        );
        assert!(
            !transport.capabilities().control.interrupt,
            "a link that refuses interrupt reports the interrupt capability"
        );
        transport.shutdown();
    }

    /// ★Rejected input does not raise the latch★ — not a single character reached the PTY so the premise stays.
    #[test]
    fn a_rejected_input_leaves_the_latch_down() {
        let (transport, _pid) = PtyTransport::open(&echo("x"), 80, 24).expect("open");
        // ★Measure before `start()`★ — with no writer, the queue is not drained so the cap decision is deterministic (the same discipline
        //   as the sibling suite
        //   `tests/transport_smoke.rs`).
        transport
            .send_input(InputEvent::Raw(vec![b'z'; INPUT_QUEUE_MAX_BYTES + 1]))
            .expect_err("exceeding the cap must be refused");
        assert!(
            !transport.input_seen.load(Ordering::Acquire),
            "the refused input raised the latch"
        );
        transport.shutdown();
        // Rejection after the queue is closed is the same.
        transport
            .send_input(InputEvent::Raw(b"late".to_vec()))
            .expect_err("a closed queue must refuse");
        assert!(
            !transport.input_seen.load(Ordering::Acquire),
            "the closed queue's refusal raised the latch"
        );
    }
}

/// ★Pins by measurement that `shutdown()` **releases a hanging ConPTY write**★.
///
/// ★Why it mattered★: `portable-pty 0.8.1`'s `take_writer()` does `Option::take` on `Inner.writable` (win/conpty.rs), so **master drop
///   does not close that write handle** — it belongs to the writer thread, which nobody joins and has no deadline; if
///   `shutdown()` could not release a hanging write, **one thread and one ConPTY handle would leak per dead agent.** Whether
///   `ClosePseudoConsole` closes the conhost-side read end is OS-private, so it could only be measured.
/// ★Measured (2026-09-18, 4/4)★: **it releases** — a write hanging with 2 MiB is released with `ERROR_BROKEN_PIPE` (os error 109) 14–17 ms
///   after `shutdown()` and the writer ends. The leak is closed; no backstop (deadline · forced handle close).
///   ★This is the regression net★ — if it breaks, reopen the backstop discussion.
///
/// ★Separate module★: production `start()` builds the write closure itself, so instrumentation cannot be inserted from outside; we take
///   `writer` out **first**, wrap it in an instrumented closure, launch the writer ourselves, then call `start()` — `writer` is
///   already `None`, so only the writer spawn is skipped and watcher · pump are as production; the measured causality (kill → Job
///   terminate → master drop) is the same.
#[cfg(all(test, windows))]
mod conpty_wedge {
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::transport::input_queue::INPUT_QUEUE_MAX_BYTES;
    use crate::types::{AgentId, AgentInfo, AgentStatus, StatusSink};
    use std::sync::atomic::AtomicBool;
    use std::time::Instant;

    struct NoopStatusSink;
    impl StatusSink for NoopStatusSink {
        fn status_changed(&self, _id: AgentId, _s: AgentStatus, _e: u32) {}
        fn agent_list_updated(&self, _a: Vec<AgentInfo>) {}
    }

    #[test]
    fn shutdown_unwedges_a_blocked_conpty_write() {
        // ping does not read console input — if the ConPTY input buffer fills, our side's write hangs.
        let spec = CommandSpec {
            program: "cmd.exe".into(),
            args: vec![
                "/c".into(),
                "ping".into(),
                "-n".into(),
                "60".into(),
                "127.0.0.1".into(),
            ],
            env: vec![],
            cwd: std::path::PathBuf::from("."),
            console_line: None,
            env_remove: Vec::new(),
        };
        shutdown_unwedges_a_blocked_write(&spec);
    }

    /// The same for the console-line form — its input is the platform console's pipe, not portable-pty's.
    #[test]
    fn shutdown_unwedges_a_blocked_write_of_a_console_line() {
        let (spec, _dir) = super::tests::shim_spec("@ping -n 60 127.0.0.1\r\n", &[]);
        shutdown_unwedges_a_blocked_write(&spec);
    }

    fn shutdown_unwedges_a_blocked_write(spec: &CommandSpec) {
        let (transport, _pid) = PtyTransport::open(spec, 80, 24).expect("open");

        // ★Take it out **before** the production code does★ — this makes the instrumentation possible; start()'s writer spawn is skipped
        //   (module doc above).
        let mut writer = transport
            .writer
            .lock()
            .expect("writer poisoned")
            .take()
            .expect("right after open there is a writer");

        let in_write = Arc::new(AtomicBool::new(false));
        let drain_done = Arc::new(AtomicBool::new(false));
        let outcome: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        let queue = transport.input.clone();
        let w_flag = in_write.clone();
        let w_done = drain_done.clone();
        let w_out = outcome.clone();
        std::thread::Builder::new()
            .name("engram-pty-writer-instrumented".into())
            .spawn(move || {
                input_queue::drain(&queue, "PTY", AgentId::nil(), |bytes| {
                    w_flag.store(true, Ordering::Release);
                    let r = writer.write_all(bytes).and_then(|()| writer.flush());
                    w_flag.store(false, Ordering::Release);
                    w_out.lock().unwrap().push(match &r {
                        Ok(()) => format!("write ok ({} bytes)", bytes.len()),
                        Err(e) => format!("write err: {e}"),
                    });
                    r
                });
                w_done.store(true, Ordering::Release);
            })
            .expect("spawn the instrumented writer");

        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            Arc::new(NoopStatusSink) as Arc<dyn StatusSink>,
            TurnWiring::detached(),
        ));
        transport.start(core.clone());

        transport
            .send_input(InputEvent::Raw(vec![b'x'; INPUT_QUEUE_MAX_BYTES]))
            .expect("within the cap");

        // ① Did it really hang — this must be true for the decision below not to be vacuous.
        let enter_deadline = Instant::now() + Duration::from_secs(5);
        while !in_write.load(Ordering::Acquire) {
            assert!(
                Instant::now() < enter_deadline,
                "the writer did not even enter write within 5s — the experiment does not hold"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_secs(1));
        assert!(
            in_write.load(Ordering::Acquire) && !drain_done.load(Ordering::Acquire),
            "★vacuous pass★ — {INPUT_QUEUE_MAX_BYTES} bytes went out without hanging. At this size no wedge is created, so the decision below measures nothing. Record: {:?}",
            outcome.lock().unwrap()
        );

        // ② Does shutdown release it — measured 14–17ms.
        let t0 = Instant::now();
        transport.shutdown();
        let deadline = t0 + Duration::from_secs(5);
        while !drain_done.load(Ordering::Acquire) {
            assert!(
                Instant::now() < deadline,
                "★shutdown did not release the hung write within 5s★ — every dead agent leaks a writer thread and a ConPTY write handle (in_write={}). Reopen the backstop discussion. Record: {:?}",
                in_write.load(Ordering::Acquire),
                outcome.lock().unwrap()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        core.join_pump(Duration::from_secs(5));
    }
}

/// The end of a contained pump panic — ★launches a real child process★ (separate from the process-free `mod tests`). Runs production
///   `start()`'s pump closure as is: the body runs inside the marker and `finish` outside it.
// ADR-0292
#[cfg(all(test, windows))]
mod contained_pump {
    use super::*;
    use crate::transport::pump_marks::{self, Marks};

    #[test]
    fn a_contained_pump_panic_fails_the_agent_and_finish_runs_unmarked() {
        let spec = CommandSpec {
            program: "cmd.exe".into(),
            args: vec!["/c".into(), "echo".into(), "x".into()],
            env: vec![],
            cwd: std::path::PathBuf::from("."),
            console_line: None,
            env_remove: Vec::new(),
        };
        let (transport, _pid) = PtyTransport::open(&spec, 80, 24).expect("open");
        let marks = Arc::new(Marks::default());
        let core = pump_marks::core(&marks);
        transport.start(core.clone());
        core.join_pump(Duration::from_secs(10));

        pump_marks::assert_contained_body_and_unmarked_finish(&marks);
        transport.shutdown();
    }
}

/// Killing mid-burst must not hang in `ClosePseudoConsole` — launches real child processes (the process-free `mod tests` stays process-free).
///
/// The producer is a grandchild with an unbounded loop, so output still flows when the kill lands. A pump that stops reading at shutdown
///   failed this in 5 of 5 runs (T-79).
// ADR-0001
#[cfg(all(test, windows))]
mod kill_mid_burst {
    use super::tests::CapturingStatusSink;
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::types::{AgentStatus, StatusSink};
    use engram_dashboard_base::testing::wait_until;
    use std::time::Instant;

    pub(super) const MARKER: &str = "engram-spew-line";

    pub(super) struct BurstFile(pub(super) std::path::PathBuf);

    impl BurstFile {
        /// A PowerShell loop writing about 2.4 MB of marker lines per call, forever. One huge write is the T-79 fixture shape (a single
        ///   1.5 MB `stdout.write`): conhost still holds most of it at group terminate, so the close has output to wait on. Line-sized producers
        /// (`for /L` with `echo` or `type`) never blocked the close on the unfixed pump (0 of 5 each).
        pub(super) fn create() -> Self {
            let path =
                std::env::temp_dir().join(format!("engram-s34-burst-{}.ps1", uuid::Uuid::new_v4()));
            let script = format!(
                "$line = '{MARKER} ' + ('x' * 60) + \"`r`n\"\r\n\
                 $bytes = [Text.Encoding]::ASCII.GetBytes($line * 30000)\r\n\
                 $out = [Console]::OpenStandardOutput()\r\n\
                 while ($true) {{ $out.Write($bytes, 0, $bytes.Length) }}\r\n"
            );
            std::fs::write(&path, script).expect("write the burst file");
            Self(path)
        }
    }

    impl Drop for BurstFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    pub(super) fn grandchild_spew(burst: &BurstFile) -> CommandSpec {
        let mut args: Vec<String> = [
            "/d",
            "/c",
            "powershell.exe",
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        args.push(burst.0.to_string_lossy().into_owned());
        CommandSpec {
            program: "cmd.exe".into(),
            args,
            env: vec![],
            cwd: std::path::PathBuf::from("."),
            console_line: None,
            env_remove: Vec::new(),
        }
    }

    #[test]
    fn a_kill_mid_burst_returns_promptly_and_ends_killed() {
        let burst = BurstFile::create();
        kill_mid_burst_returns_promptly_and_ends_killed(&grandchild_spew(&burst));
    }

    /// The same for the console-line form — the platform console's close obeys the same drain rule.
    #[test]
    fn a_kill_mid_burst_of_a_console_line_returns_promptly_and_ends_killed() {
        let burst = BurstFile::create();
        let (spec, _dir) = super::tests::shim_spec(
            "@powershell.exe -NoProfile -ExecutionPolicy Bypass -File %1\r\n",
            &[&burst.0.to_string_lossy()],
        );
        kill_mid_burst_returns_promptly_and_ends_killed(&spec);
    }

    fn kill_mid_burst_returns_promptly_and_ends_killed(spec: &CommandSpec) {
        let (transport, _pid) = PtyTransport::open(spec, 80, 24).expect("open");
        let statuses = CapturingStatusSink::new();
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            statuses.clone() as Arc<dyn StatusSink>,
            TurnWiring::detached(),
        ));
        transport.start(core.clone());

        assert!(
            wait_until(Duration::from_secs(10), || {
                String::from_utf8_lossy(&core.terminal_tail(256)).contains(MARKER)
            }),
            "the spew never reached the pump within 10 s — the experiment does not stand"
        );
        std::thread::sleep(Duration::from_millis(300));

        // The kill runs on its own thread so a regression fails on the watchdog instead of hanging the
        // suite. Same two verbs as `Session::kill`.
        let (done_tx, done_rx) = mpsc::channel();
        let kill_core = core.clone();
        std::thread::spawn(move || {
            let t0 = Instant::now();
            transport.shutdown();
            kill_core.join_pump(Duration::from_secs(5));
            let _ = done_tx.send(t0.elapsed());
        });
        let elapsed = done_rx.recv_timeout(Duration::from_secs(15)).expect(
            "the kill did not return within 15 s — `ClosePseudoConsole` is waiting on undrained output",
        );

        assert!(
            elapsed < Duration::from_secs(2),
            "the kill took {elapsed:?} — it must end well under the 5 s pump join"
        );
        assert!(
            statuses
                .statuses()
                .iter()
                .any(|s| matches!(s, AgentStatus::Killed)),
            "the agent must end `Killed`: {:?}",
            statuses.statuses()
        );
    }
}

/// A viewer that falls behind pauses the program itself, and every way out of the pause works — ★launches real child processes★.
///
/// The child is this test binary again in one of the roles of [`child_role`], started without a shell in between, so what it writes,
///   when it exits and with which code are the test's own. A role that has to end while the terminal is full does so without
///   touching the console.
// ADR-0562
#[cfg(test)]
pub(crate) mod paused_by_a_viewer {
    use super::tests::CapturingStatusSink;
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::output_pause::BacklogReporter;
    use crate::types::{
        AgentStatus, OutputFrame, OutputPayload, OutputSink, SinkError, SinkId, StatusSink,
    };
    use engram_dashboard_base::testing::wait_until;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc::Receiver;

    /// Hang guard, never a pass criterion — every wait below ends by a signal or a polled condition. Far above what a loaded PC needs:
    ///   most of a paused kill is the drain of what the console holds (0.4-0.7 s for one write of 2.4 MB, measured).
    pub(crate) const GUARD: Duration = Duration::from_secs(60);

    const ROLE: &str = "ENGRAM_PTY_PAUSE_TEST_ROLE";
    const FOLDER: &str = "ENGRAM_PTY_PAUSE_TEST_FOLDER";
    const CHILD_ROLE: &str = "transport::pty::paused_by_a_viewer::child_role";
    const EXIT_CODE: i32 = 7;
    const COLS: u16 = 120;
    const ROWS: u16 = 30;
    const LAST_WORDS: &str = "engram-last-words";

    // ── The child ──

    /// A no-op unless [`ROLE`] is set. Each role leaves `<role>.pid` in the folder before anything else.
    #[test]
    #[ignore = "test child process role - launched by the tests of this module"]
    fn child_role() {
        let (Ok(role), Some(folder)) = (std::env::var(ROLE), std::env::var_os(FOLDER)) else {
            return;
        };
        let folder = PathBuf::from(folder);
        let staged = folder.join(format!("{role}.tmp"));
        std::fs::write(&staged, std::process::id().to_string()).expect("write the pid");
        std::fs::rename(&staged, folder.join(format!("{role}.pid"))).expect("publish the pid");
        match role.as_str() {
            "spew" => spew(&folder),
            "spew_until_go" => {
                let to = folder.clone();
                std::thread::spawn(move || spew(&to));
                wait_for_go(&folder);
            }
            "last_words" => {
                println!("engram-first-words");
                wait_for_go(&folder);
                println!("{LAST_WORDS}");
            }
            "leader_of_spew" => {
                Command::new(std::env::current_exe().expect("test binary path"))
                    .args(role_args())
                    .env(ROLE, "spew")
                    .spawn()
                    .expect("launch the descendant");
                wait_for_go(&folder);
            }
            other => panic!("no such role: {other}"),
        }
        std::process::exit(EXIT_CODE);
    }

    /// Numbered lines without end; `ticks` grows by one byte after each write that came back.
    fn spew(folder: &Path) {
        let mut ticks = std::fs::File::create(folder.join("ticks")).expect("the ticks file");
        let mut out = io::stdout().lock();
        let mut next = 0u32;
        loop {
            let mut lines = String::new();
            for n in next..next + 100 {
                lines.push_str(&format!("line {n:08};\r\n"));
            }
            next += 100;
            if out
                .write_all(lines.as_bytes())
                .and_then(|()| out.flush())
                .is_err()
            {
                return;
            }
            ticks.write_all(b".").expect("tick");
        }
    }

    fn wait_for_go(folder: &Path) {
        let go = folder.join("go");
        assert!(wait_until(3 * GUARD, || go.exists()));
    }

    fn role_args() -> Vec<String> {
        [
            "--ignored",
            "--exact",
            CHILD_ROLE,
            "--test-threads=1",
            "--nocapture",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// One child's folder, removed when dropped.
    pub(crate) struct Stage(PathBuf);

    impl Drop for Stage {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl Stage {
        pub(crate) fn new() -> Self {
            let folder =
                std::env::temp_dir().join(format!("engram-pause-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&folder).expect("test folder");
            Self(folder)
        }

        /// The child in `role` — the program, its arguments and its environment.
        pub(crate) fn child(&self, role: &str) -> CommandSpec {
            CommandSpec {
                program: std::env::current_exe()
                    .expect("test binary path")
                    .to_string_lossy()
                    .into_owned(),
                args: role_args(),
                env: vec![
                    (ROLE.into(), role.into()),
                    (FOLDER.into(), self.0.to_string_lossy().into_owned()),
                ],
                cwd: self.0.clone(),
                console_line: None,
                env_remove: Vec::new(),
            }
        }

        fn go(&self) {
            std::fs::write(self.0.join("go"), "").expect("the go file");
        }

        fn ticks(&self) -> u64 {
            std::fs::metadata(self.0.join("ticks")).map_or(0, |m| m.len())
        }

        /// The ticks once they have not moved for half a second. ★A child that is still being read never gets here★, so this is what
        ///   shows that it stands still.
        fn ticks_at_a_standstill(&self) -> u64 {
            let (mut last, mut same) = (self.ticks(), 0);
            let still = wait_until(GUARD, || {
                let now = self.ticks();
                same = if now == last { same + 1 } else { 0 };
                last = now;
                same >= 25
            });
            assert!(still, "the child went on writing: {last} ticks");
            last
        }
    }

    // ── The viewer ──

    /// Takes everything and says it is behind once it has `behind_at` bytes, until [`Self::catch_up`].
    pub(crate) struct Viewer {
        id: SinkId,
        behind_at: usize,
        paused: Mutex<Option<mpsc::Sender<()>>>,
        reporter: Mutex<Option<BacklogReporter>>,
        taken: Mutex<Taken>,
    }

    #[derive(Default)]
    struct Taken {
        bytes: Vec<u8>,
        seqs: Vec<u64>,
        was_behind: bool,
    }

    impl Viewer {
        /// The receiver gets a message each time the pump goes to sleep at the gate.
        pub(crate) fn new(behind_at: usize) -> (Arc<Self>, Receiver<()>) {
            let (paused_tx, paused) = mpsc::channel();
            let viewer = Arc::new(Self {
                id: SinkId::new_v4(),
                behind_at,
                paused: Mutex::new(Some(paused_tx)),
                reporter: Mutex::new(None),
                taken: Mutex::default(),
            });
            (viewer, paused)
        }

        fn report(&self, step: u64, behind: bool) {
            let reporter = self.reporter.lock().unwrap().clone();
            reporter.expect("subscribed").report(step, behind);
        }

        fn catch_up(&self) {
            self.report(2, false);
        }
    }

    impl OutputSink for Viewer {
        fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
            let OutputPayload::Bytes(bytes) = frame.payload else {
                panic!("a terminal sends bytes")
            };
            let falls_behind = {
                let mut taken = self.taken.lock().unwrap();
                taken.bytes.extend_from_slice(bytes);
                taken.seqs.push(frame.seq);
                let falls = !taken.was_behind && taken.bytes.len() >= self.behind_at;
                taken.was_behind |= falls;
                falls
            };
            if falls_behind {
                self.report(1, true);
            }
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.id
        }
        fn attach_backlog(&self, reporter: BacklogReporter) {
            let paused = self.paused.lock().unwrap().take();
            let paused = paused.expect("one subscription per viewer");
            reporter.gate().on_sleep(Box::new(move || {
                let _ = paused.send(());
            }));
            *self.reporter.lock().unwrap() = Some(reporter);
        }
    }

    // ── The agent ──

    struct Agent {
        transport: Arc<PtyTransport>,
        core: Arc<OutputCore>,
        viewer: Arc<Viewer>,
        pid: u32,
    }

    impl Agent {
        /// Starts `spec` and returns once its pump sleeps at the gate.
        fn paused(spec: &CommandSpec, behind_at: usize) -> Self {
            let (viewer, paused) = Viewer::new(behind_at);
            let agent = Self::start(spec, viewer);
            paused
                .recv_timeout(GUARD)
                .expect("the pump never stopped for the viewer that is behind");
            agent
        }

        fn start(spec: &CommandSpec, viewer: Arc<Viewer>) -> Self {
            let (transport, pid) = PtyTransport::open(spec, COLS, ROWS).expect("open");
            let core = Arc::new(OutputCore::new(
                uuid::Uuid::new_v4(),
                0,
                CapturingStatusSink::new() as Arc<dyn StatusSink>,
                TurnWiring::detached(),
            ));
            core.subscribe(viewer.clone());
            transport.start(core.clone());
            Self {
                transport: Arc::new(transport),
                core,
                viewer,
                pid: pid.expect("the child's pid"),
            }
        }

        /// The two verbs of `Session::kill` on a thread of their own, so a hang fails on the caller's guard.
        fn kill(&self) -> Receiver<()> {
            let (done_tx, done) = mpsc::channel();
            let (transport, core) = (self.transport.clone(), self.core.clone());
            std::thread::spawn(move || {
                transport.shutdown();
                core.join_pump(GUARD);
                let _ = done_tx.send(());
            });
            done
        }

        /// The kill has returned and the pump has ended it.
        fn ends_killed(&self, killed: Receiver<()>) {
            killed.recv_timeout(GUARD).expect("the kill hangs");
            assert!(
                matches!(self.core.status(), AgentStatus::Killed),
                "{:?}",
                self.core.status()
            );
        }

        /// ★The stop itself lets the paused pump go, before anything that can wait★: the kill is held at its first lock, with the child
        ///   alive and the viewer still behind, so nothing that comes later could have opened the gate.
        fn is_killed_while_paused(&self) {
            let held = self.transport.reader.lock().unwrap();
            assert!(self.core.pause_gate().holds(), "premise: paused");
            let killed = self.kill();
            assert!(
                wait_until(GUARD, || !self.core.pause_gate().holds()),
                "the stop waits for something before it lets the pump go"
            );
            drop(held);
            self.ends_killed(killed);
        }

        fn ends_with_its_own_code(&self) {
            assert!(
                wait_until(GUARD, || !self.core.status().is_live()),
                "the agent did not end after its child did"
            );
            assert!(
                matches!(
                    self.core.status(),
                    AgentStatus::Exited {
                        code: Some(EXIT_CODE)
                    }
                ),
                "{:?} after {:?}",
                self.core.status(),
                String::from_utf8_lossy(&self.core.terminal_tail(256))
            );
        }
    }

    #[cfg(windows)]
    pub(crate) mod on_windows {
        use super::super::kill_mid_burst::{grandchild_spew, BurstFile};
        use super::super::tests::shim_spec;
        use super::*;
        use engram_dashboard_platform::process::{process_creation_time, subtree, ProcessIdentity};
        use engram_dashboard_platform::testing::HeldProcess;

        impl Stage {
            /// The running child in `role`, held so that its end can be asked about later.
            pub(crate) fn pin(&self, role: &str) -> HeldProcess {
                let pid = std::fs::read_to_string(self.0.join(format!("{role}.pid")))
                    .expect("the child published its pid")
                    .parse()
                    .expect("a pid");
                HeldProcess::pin(ProcessIdentity {
                    pid,
                    start_time: process_creation_time(pid).expect("the child is alive"),
                })
                .unless_gone()
                .expect("the child is alive")
            }
        }

        impl Viewer {
            fn taken(&self) -> usize {
                self.taken.lock().unwrap().bytes.len()
            }

            /// ★No byte lost, order kept★: the frames are numbered without a gap, and so are the lines the child wrote. Answers how many
            ///   whole lines there are.
            fn assert_nothing_is_missing(&self) -> usize {
                let lines = self.lines();
                for (at, line) in lines.iter().enumerate() {
                    assert_eq!(*line, at, "line {at} of {}", lines.len());
                }
                lines.len()
            }

            /// The same for a terminal that was resized: each resize makes the console paint its screen again, so lines already seen come
            ///   once more - but none is ever skipped.
            fn assert_no_line_is_skipped(&self) {
                let mut next = 0;
                for line in self.lines() {
                    assert!(line <= next, "line {line} came where {next} is due");
                    next = next.max(line + 1);
                }
            }

            /// The numbers of the whole lines taken, in order; no frame is missing.
            fn lines(&self) -> Vec<usize> {
                let taken = self.taken.lock().unwrap();
                let expected: Vec<u64> = (0..taken.seqs.len() as u64).collect();
                assert_eq!(taken.seqs, expected, "a frame is missing or out of order");
                String::from_utf8_lossy(&taken.bytes)
                    .split("line ")
                    .skip(1)
                    .filter_map(|rest| rest.split_once(';'))
                    .map(|(number, _)| number.parse().expect("a line number"))
                    .collect()
            }
        }

        impl Agent {
            /// Holds the watcher's close of the terminal, which has the master lock then: the first end says when it is there, the
            ///   second lets it on.
            fn hold_the_close(&self) -> (Receiver<()>, mpsc::Sender<()>) {
                let (closing_tx, closing) = mpsc::channel();
                let (let_on_tx, let_on) = mpsc::channel();
                *self.transport.on_natural_close.lock().unwrap() = Some(Box::new(move || {
                    let _ = closing_tx.send(());
                    // Longer than any wait of the test meanwhile, which a close that lets itself on would otherwise satisfy.
                    let _ = let_on.recv_timeout(3 * GUARD);
                }));
                (closing, let_on_tx)
            }

            /// Lets the child end, with one resize of the terminal still open before that and one asked for while the watcher closes
            ///   it: the second has to wait for the close, so it answers only if the close returns.
            fn ends_while_a_resize_waits_for_the_close(&self, stage: &Stage) {
                assert!(
                    self.transport.master.lock().unwrap().is_some(),
                    "premise: the terminal is open"
                );
                self.transport
                    .resize(COLS, ROWS)
                    .expect("resize the open terminal");
                let (closing, let_on) = self.hold_the_close();
                stage.go();
                closing
                    .recv_timeout(GUARD)
                    .expect("the watcher never closed the terminal");
                let (asking_tx, asking) = mpsc::channel();
                let (resized_tx, resized) = mpsc::channel();
                let transport = self.transport.clone();
                std::thread::spawn(move || {
                    let _ = asking_tx.send(());
                    let _ = resized_tx.send(transport.resize(COLS, ROWS).is_ok());
                });
                asking
                    .recv_timeout(GUARD)
                    .expect("the resize was asked for");
                assert!(
                    resized.try_recv().is_err(),
                    "premise: the terminal is still being closed"
                );
                let_on.send(()).expect("the close is held");
                assert_eq!(resized.recv_timeout(GUARD), Ok(true), "the resize hangs");
                self.ends_with_its_own_code();
            }
        }

        pub(crate) fn assert_all_end(held: &[HeldProcess]) {
            let alive = || -> Vec<u32> {
                let alive = held.iter().filter(|p| !p.exited());
                alive.map(HeldProcess::pid).collect()
            };
            assert!(
                wait_until(GUARD, || alive().is_empty()),
                "still running: {:?}",
                alive()
            );
        }

        #[test]
        fn the_program_stands_still_while_its_viewer_is_behind_and_goes_on_without_loss() {
            let stage = Stage::new();
            let agent = Agent::paused(&stage.child("spew"), 64 * 1024);

            let taken = agent.viewer.taken();
            let ticks = stage.ticks_at_a_standstill();
            assert_eq!(agent.viewer.taken(), taken, "the pump read on while paused");

            agent.viewer.catch_up();
            assert!(
                wait_until(GUARD, || stage.ticks() > ticks + 100
                    && agent.viewer.taken() > taken + 512 * 1024),
                "the program did not go on: {} ticks (was {ticks}), {} bytes (was {taken})",
                stage.ticks(),
                agent.viewer.taken()
            );
            agent.ends_killed(agent.kill());
            assert!(agent.viewer.assert_nothing_is_missing() > 10_000);
        }

        #[test]
        fn a_kill_while_paused_returns_and_leaves_no_process() {
            let burst = BurstFile::create();
            a_kill_while_paused_leaves_no_process(&grandchild_spew(&burst));
        }

        /// The same for the console-line form.
        #[test]
        fn a_kill_while_paused_of_a_console_line_returns_and_leaves_no_process() {
            let burst = BurstFile::create();
            let (spec, _dir) = shim_spec(
                "@powershell.exe -NoProfile -ExecutionPolicy Bypass -File %1\r\n",
                &[&burst.0.to_string_lossy()],
            );
            a_kill_while_paused_leaves_no_process(&spec);
        }

        fn a_kill_while_paused_leaves_no_process(spec: &CommandSpec) {
            let agent = Agent::paused(spec, 64 * 1024);
            let start = process_creation_time(agent.pid).expect("the child is alive");
            let held: Vec<HeldProcess> = subtree(agent.pid, start)
                .into_iter()
                .filter_map(|p| HeldProcess::pin(p).unless_gone())
                .collect();
            assert!(held.len() >= 2, "the child and its descendant: {held:?}");
            agent.is_killed_while_paused();
            assert_all_end(&held);
        }

        /// The viewer never catches up: the last output and the exit code arrive past it.
        #[test]
        fn a_child_that_ends_while_paused_keeps_its_last_output_and_exit_code() {
            let stage = Stage::new();
            let agent = Agent::paused(&stage.child("last_words"), 1);
            stage.go();
            agent.ends_with_its_own_code();
            let bytes = agent.viewer.taken.lock().unwrap().bytes.clone();
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains(LAST_WORDS), "{text:?}");
            agent.transport.shutdown();
        }

        /// The terminal is full when the child ends, so its close waits for a reader. `resize` takes the lock the watcher closes the
        ///   terminal under, so it hangs if the pump is still paused then.
        #[test]
        fn a_child_that_ends_while_paused_with_a_full_terminal_blocks_neither_resize_nor_its_end() {
            let stage = Stage::new();
            let agent = Agent::paused(&stage.child("spew_until_go"), 64 * 1024);
            stage.ticks_at_a_standstill();

            agent.ends_while_a_resize_waits_for_the_close(&stage);
            agent.viewer.assert_no_line_is_skipped();
            agent.transport.shutdown();
        }

        // ADR-0434
        #[test]
        fn a_child_that_ends_while_paused_with_a_descendant_writing_ends_with_its_code() {
            ends_with_a_descendant_writing(true);
        }

        /// The same without any pause: the close has to return on its own account.
        // ADR-0434
        #[test]
        fn a_child_that_ends_with_a_descendant_writing_and_no_viewer_behind_ends_with_its_code() {
            ends_with_a_descendant_writing(false);
        }

        /// Both child forms: portable-pty can answer the exit code before the child is gone, the console's cannot.
        fn ends_with_a_descendant_writing(behind: bool) {
            for as_line in [false, true] {
                let stage = Stage::new();
                let mut spec = stage.child("leader_of_spew");
                if as_line {
                    spec.console_line = Some(std::mem::take(&mut spec.args).join(" "));
                }
                let agent = if behind {
                    let agent = Agent::paused(&spec, 64 * 1024);
                    stage.ticks_at_a_standstill();
                    agent
                } else {
                    let agent = Agent::start(&spec, Viewer::new(usize::MAX).0);
                    assert!(
                        wait_until(GUARD, || agent.viewer.taken() > 64 * 1024),
                        "the descendant never wrote"
                    );
                    agent
                };
                let descendant = stage.pin("spew");

                agent.ends_while_a_resize_waits_for_the_close(&stage);
                // ★Before the shutdown below★, which would end the group itself.
                assert_all_end(&[descendant]);
                agent.viewer.assert_no_line_is_skipped();
                agent.transport.shutdown();
            }
        }

        /// The watcher's close is held while it has the master lock, so a kill that has begun cannot get past that lock before it is let
        ///   on. The rest of the group is gone before that close — here nothing else could have ended it.
        #[test]
        fn a_kill_that_overlaps_the_watchers_close_after_a_pause_returns() {
            let stage = Stage::new();
            let agent = Agent::paused(&stage.child("leader_of_spew"), 64 * 1024);
            let descendant = stage.pin("spew");
            stage.ticks_at_a_standstill();
            let (closing, let_on) = agent.hold_the_close();

            stage.go();
            closing
                .recv_timeout(GUARD)
                .expect("the watcher never closed the terminal");
            assert!(
                !agent.core.pause_gate().holds(),
                "the watcher closes the terminal while the pump is still paused"
            );
            assert_all_end(&[descendant]);
            let killed = agent.kill();
            assert!(
                wait_until(GUARD, || agent.transport.shutdown.load(Ordering::Acquire)),
                "premise: the kill has begun"
            );
            let_on.send(()).expect("the close is held");
            agent.ends_killed(killed);
            agent.viewer.assert_nothing_is_missing();
        }
    }

    /// Closing the terminal waits for nobody here, so the child's own end leaves the pause standing. Run by the cross-platform probe
    ///   only.
    #[cfg(unix)]
    mod on_unix {
        use super::*;
        use engram_dashboard_platform::process::pid_alive;

        #[test]
        fn a_kill_while_paused_returns_and_ends_the_program() {
            let stage = Stage::new();
            let agent = Agent::paused(&stage.child("spew"), 1);
            stage.ticks_at_a_standstill();
            agent.is_killed_while_paused();
            assert!(!pid_alive(agent.pid), "the kill reaps the child");
        }

        #[test]
        fn a_child_that_ends_while_paused_is_finished_only_once_its_viewer_is_free() {
            let stage = Stage::new();
            let agent = Agent::paused(&stage.child("last_words"), 1);
            stage.go();
            assert!(
                wait_until(GUARD, || agent.transport.master.lock().unwrap().is_none()),
                "the watcher never closed the terminal"
            );
            assert!(agent.core.pause_gate().holds(), "the end opened the gate");
            assert!(agent.core.status().is_live());

            agent.viewer.catch_up();
            agent.ends_with_its_own_code();
            let bytes = agent.viewer.taken.lock().unwrap().bytes.clone();
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains(LAST_WORDS), "{text:?}");
            agent.transport.shutdown();
        }
    }
}

/// A kill of a path whose pump never started — a launch withheld from publication, or a stop that lands between the publication and
///   the start. Launches real child processes.
#[cfg(all(test, windows))]
mod kill_before_start {
    use super::kill_mid_burst::{grandchild_spew, BurstFile, MARKER};
    use super::tests::CapturingStatusSink;
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::types::{AgentStatus, StatusSink};
    use std::time::Instant;

    /// Opens `spec` and reads, through the path's own unstarted reader, until the burst shows: one write of about 2.4 MB, so the
    ///   console then holds far more output than the pipe takes and nobody reads on.
    fn open_with_unread_burst(spec: &CommandSpec) -> PtyTransport {
        let (transport, _pid) = PtyTransport::open(spec, 80, 24).expect("open");
        let mut reader = transport.reader.lock().unwrap().take().expect("unstarted");
        let (seen_tx, seen) = mpsc::channel();
        std::thread::spawn(move || {
            let mut text = Vec::new();
            let mut buf = [0u8; 512];
            while !String::from_utf8_lossy(&text).contains(MARKER) {
                match reader.read(&mut buf) {
                    Ok(n) if n > 0 => text.extend_from_slice(&buf[..n]),
                    _ => return,
                }
            }
            let _ = seen_tx.send(reader);
        });
        let reader = seen
            .recv_timeout(Duration::from_secs(20))
            .expect("the burst never reached the terminal — the experiment does not stand");
        *transport.reader.lock().unwrap() = Some(reader);
        transport
    }

    /// The kill runs on its own thread, so a close that hangs fails on the limit instead of hanging the suite. A start that comes
    ///   after it still ends the agent — the session is on the roster then, and only that end lets the reaper take it off.
    fn a_kill_returns_and_a_later_start_ends_killed(spec: &CommandSpec) {
        let transport = Arc::new(open_with_unread_burst(spec));
        let (done_tx, done) = mpsc::channel();
        {
            let transport = transport.clone();
            std::thread::spawn(move || {
                let t0 = Instant::now();
                transport.shutdown();
                let _ = done_tx.send(t0.elapsed());
            });
        }
        done.recv_timeout(Duration::from_secs(15)).expect(
            "the kill did not return within 15 s — `ClosePseudoConsole` is waiting on output nobody reads",
        );

        let statuses = CapturingStatusSink::new();
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            statuses.clone() as Arc<dyn StatusSink>,
            TurnWiring::detached(),
        ));
        transport.start(core.clone());
        core.join_pump(Duration::from_secs(5));
        assert!(
            matches!(core.status(), AgentStatus::Killed),
            "{:?}",
            core.status()
        );
    }

    #[test]
    fn a_kill_before_the_start_returns_with_the_output_unread() {
        let burst = BurstFile::create();
        a_kill_returns_and_a_later_start_ends_killed(&grandchild_spew(&burst));
    }

    #[test]
    fn a_kill_before_the_start_of_a_console_line_returns_with_the_output_unread() {
        let burst = BurstFile::create();
        let (spec, _dir) = super::tests::shim_spec(
            "@powershell.exe -NoProfile -ExecutionPolicy Bypass -File %1\r\n",
            &[&burst.0.to_string_lossy()],
        );
        a_kill_returns_and_a_later_start_ends_killed(&spec);
    }
}

/// The console-line form ([`CommandSpec::console_line`]) through the whole path — ★launches a real child process★ (a `.cmd` shim,
///   so Windows only): the child's real command line, output, input, natural exit and its code.
#[cfg(all(test, windows))]
mod console_line {
    use super::tests::{shim_spec, CapturingStatusSink};
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::types::{AgentStatus, StatusSink};
    use engram_dashboard_base::testing::wait_until;

    #[test]
    fn a_console_line_spec_starts_with_its_line_takes_input_and_exits_by_itself() {
        let (spec, _dir) = shim_spec(
            "@echo engram-console-line %1\r\n@set /p _=\r\n@exit /b 3\r\n",
            &["marker"],
        );
        let line = spec.console_line.clone().expect("a console-line spec");
        let (transport, pid) = PtyTransport::open(&spec, 80, 24).expect("open");
        let pid = pid.expect("the child's pid");
        let member = transport
            .group
            .downgrade()
            .expect("Windows has a group")
            .pin_member(pid, false)
            .expect("pin")
            .expect("the child is in the group and waits for input");
        let cmdline = member.facts().cmdline.clone();
        drop(member);
        assert!(
            cmdline.ends_with(&format!(" {line}")),
            "the child's command line is not the program and the line as given: {cmdline}"
        );

        let statuses = CapturingStatusSink::new();
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            statuses.clone() as Arc<dyn StatusSink>,
            TurnWiring::detached(),
        ));
        transport.start(core.clone());
        assert!(
            wait_until(Duration::from_secs(10), || {
                String::from_utf8_lossy(&core.terminal_tail(4096))
                    .contains("engram-console-line marker")
            }),
            "the shim's output never reached the pump"
        );
        transport
            .send_input(InputEvent::Raw(b"go\r\n".to_vec()))
            .expect("within the queue cap");
        assert!(
            wait_until(Duration::from_secs(10), || !core.status().is_live()),
            "the child did not end after its input — the input or the natural-exit watcher did not work"
        );
        core.join_pump(Duration::from_secs(5));
        assert!(
            matches!(core.status(), AgentStatus::Exited { code: Some(3) }),
            "{:?}",
            core.status()
        );
        transport.shutdown();
    }
}

/// The working flag — what the pump reads by a rule, what it leaves alone, and the end. All but one test ★launch a real child process★.
// ADR-0579
#[cfg(test)]
mod working_flag {
    use super::tests::CapturingStatusSink;
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::transport::step_child::{StepChild, NEXT};
    use crate::types::{
        AgentId, AgentInfo, AgentStatus, OutputFrame, OutputPayload, OutputSink, SinkError, SinkId,
        StatusSink,
    };
    use engram_dashboard_base::testing::wait_until;

    /// Hang guard, never a pass criterion.
    const GUARD: Duration = Duration::from_secs(60);

    fn sign_rule() -> WorkingRule {
        WorkingRule::title_sign(vec![('\u{25D0}', '\u{25D3}')]).expect("an ordered range")
    }

    fn core() -> Arc<OutputCore> {
        Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            CapturingStatusSink::new() as Arc<dyn StatusSink>,
            TurnWiring::detached(),
        ))
    }

    struct Bytes(Mutex<Vec<u8>>, SinkId);

    impl OutputSink for Bytes {
        fn send(&self, frame: OutputFrame<'_>) -> Result<(), SinkError> {
            if let OutputPayload::Bytes(bytes) = frame.payload {
                self.0.lock().unwrap().extend_from_slice(bytes);
            }
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.1
        }
    }

    #[test]
    fn a_viewer_gets_every_byte_unchanged_whatever_the_rule_reads() {
        let title = "\x1b]0;\u{25D0} Task\x07".as_bytes();
        let output = [
            title,
            b"text\r\n\xff\x00\x1b[31m\x1b]7501;state=working\x1b\\",
            b"\x1b]0;",
            &[b'x'; 5000],
            b"\x07\x1b]0;broken\x1b[0m",
            title,
            b"\x1b]0;unended",
        ]
        .concat();
        let ready = InputReadyRule::title_sign(vec![('\u{25D0}', '\u{25D3}')]).expect("a range");
        for (rule, ready) in [
            (None, None),
            (Some(WorkingRule::osc7501()), None),
            (Some(sign_rule()), Some(ready.clone())),
            (None, Some(ready)),
        ] {
            for size in [1, 7, 4096] {
                let working = Arc::new(AtomicBool::new(false));
                let watch = ReportWatch::new(rule.clone(), ready.clone(), working.clone());
                let core = core();
                let viewer = Arc::new(Bytes(Mutex::default(), SinkId::new_v4()));
                core.subscribe(viewer.clone());
                let mut deliver = deliver_to(watch, core);
                for read in output.chunks(size) {
                    deliver(read);
                }
                assert!(
                    *viewer.0.lock().unwrap() == output,
                    "{rule:?}, reads of {size}"
                );
                assert_eq!(
                    working.load(Ordering::Relaxed),
                    rule.is_some(),
                    "premise: {rule:?} read the output"
                );
            }
        }
    }

    fn started(child: &StepChild, rule: Option<WorkingRule>) -> (PtyTransport, Arc<OutputCore>) {
        let (transport, _pid) = PtyTransport::open(&child.spec(), 80, 24).expect("open");
        let transport = transport.with_working_rule(rule);
        assert!(!transport.holds_work(), "a terminal that has said nothing");
        let core = core();
        transport.start(core.clone());
        (transport, core)
    }

    #[test]
    fn a_real_terminal_works_while_its_program_says_so() {
        let cases: [(WorkingRule, [&str; 4]); 2] = [
            (
                WorkingRule::osc7501(),
                [
                    "\x1b]7501;state=working:app=x\x1b\\",
                    "\x1b]7501;state=done:app=x\x1b\\",
                    "\x1b]7501;state=blocked:app=x:kind=question\x07",
                    "\x1b]7501;state=idle:app=x\x07",
                ],
            ),
            (
                sign_rule(),
                [
                    "\x1b]0;\u{25D0} Task\x07",
                    "\x1b]0;\u{2733} Task\x07",
                    "\x1b]2;\u{25D1} Task\x1b\\",
                    "\x1b]2;Task\x1b\\",
                ],
            ),
        ];
        for (rule, steps) in cases {
            let child = StepChild::new(&steps.map(str::as_bytes));
            let (transport, core) = started(&child, Some(rule));
            for (n, step) in steps.iter().enumerate() {
                if n > 0 {
                    transport
                        .send_input(InputEvent::Raw(NEXT.to_vec()))
                        .expect("within the queue cap");
                }
                assert!(
                    wait_until(GUARD, || transport.holds_work() == (n % 2 == 0)),
                    "step {n}, {step:?}: {}",
                    core.terminal_tail(4096).escape_ascii()
                );
            }
            transport.shutdown();
            core.join_pump(GUARD);
        }
    }

    /// Notes the flag at the moment the end is announced.
    struct AtEnd {
        working: Arc<AtomicBool>,
        seen: Mutex<Vec<(AgentStatus, bool)>>,
    }

    impl StatusSink for AtEnd {
        fn status_changed(&self, _id: AgentId, status: AgentStatus, _epoch: u32) {
            if !status.is_live() {
                let working = self.working.load(Ordering::Relaxed);
                self.seen.lock().unwrap().push((status, working));
            }
        }
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    /// A viewer that panics at the first bytes it gets while the flag stands.
    struct PanicWhileWorking(Arc<AtomicBool>, SinkId);

    impl OutputSink for PanicWhileWorking {
        fn send(&self, _frame: OutputFrame<'_>) -> Result<(), SinkError> {
            assert!(!self.0.load(Ordering::Relaxed), "the test's own panic");
            Ok(())
        }
        fn sink_id(&self) -> SinkId {
            self.1
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum End {
        ByItself,
        Killed,
        PumpPanic,
    }

    #[test]
    fn the_flag_is_down_when_the_end_is_announced_however_the_pump_ends() {
        for end in [End::ByItself, End::Killed, End::PumpPanic] {
            let child = StepChild::new(&[b"\x1b]7501;state=working\x07"]);
            let (transport, _pid) = PtyTransport::open(&child.spec(), 80, 24).expect("open");
            let transport = transport.with_working_rule(Some(WorkingRule::osc7501()));
            let at_end = Arc::new(AtEnd {
                working: transport.working.clone(),
                seen: Mutex::default(),
            });
            let core = Arc::new(OutputCore::new(
                uuid::Uuid::new_v4(),
                0,
                at_end.clone() as Arc<dyn StatusSink>,
                TurnWiring::detached(),
            ));
            if end == End::PumpPanic {
                let viewer = PanicWhileWorking(transport.working.clone(), SinkId::new_v4());
                core.subscribe(Arc::new(viewer));
            }
            transport.start(core.clone());
            if end != End::PumpPanic {
                assert!(wait_until(GUARD, || transport.holds_work()), "{end:?}");
            }
            match end {
                End::ByItself => transport
                    .send_input(InputEvent::Raw(NEXT.to_vec()))
                    .expect("within the queue cap"),
                End::Killed => transport.shutdown(),
                End::PumpPanic => {}
            }
            assert!(
                wait_until(GUARD, || !at_end.seen.lock().unwrap().is_empty()),
                "{end:?}: no end was announced"
            );
            transport.shutdown();
            core.join_pump(GUARD);
            let seen = at_end.seen.lock().unwrap();
            let as_meant = |status: &AgentStatus| match end {
                End::ByItself => matches!(status, AgentStatus::Exited { .. }),
                End::Killed => matches!(status, AgentStatus::Killed),
                End::PumpPanic => matches!(status, AgentStatus::Failed { .. }),
            };
            assert!(
                matches!(seen.as_slice(), [(status, false)] if as_meant(status)),
                "{end:?}: {seen:?}"
            );
        }
    }

    /// Counts the doorbell of the start.
    #[derive(Default)]
    struct Ready(Mutex<Vec<(AgentId, u32)>>);

    impl StatusSink for Ready {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
        fn input_ready(&self, id: AgentId, epoch: u32) {
            self.0.lock().unwrap().push((id, epoch));
        }
    }

    // ADR-0590
    #[test]
    fn a_real_terminal_starts_until_its_first_title_with_the_sign() {
        let ready = "\x1b]0;\u{2733} Task\x07";
        let steps = [
            "\x1b]0;tool\x07said-0",
            &format!("{ready}said-1"),
            &format!("{ready}said-2"),
        ];
        let child = StepChild::new(&steps.map(str::as_bytes));
        let (transport, _pid) = PtyTransport::open(&child.spec(), 80, 24).expect("open");
        let rule = InputReadyRule::title_sign(vec![('\u{2733}', '\u{2733}')]).expect("a range");
        let transport = transport.with_input_ready_rule(Some(rule));
        let turns = Arc::new(crate::turn::TurnObservations::new());
        let bell = Arc::new(Ready::default());
        let id = uuid::Uuid::new_v4();
        turns.register(id, 6);
        turns.begin_starting(id, 6);
        let core = Arc::new(OutputCore::new(
            id,
            6,
            bell.clone(),
            TurnWiring::new(turns.clone(), |_| None),
        ));
        transport.start(core.clone());
        // The pump asks the watch before the ring gets the bytes, so the marker in the ring means that the title before it was judged.
        let said = |marker: &str| {
            assert!(
                wait_until(GUARD, || {
                    String::from_utf8_lossy(&core.terminal_tail(4096)).contains(marker)
                }),
                "{marker} never reached the pump"
            );
        };
        let starting = || turns.get(id, 6).expect("registered").starting;
        let next = || {
            transport
                .send_input(InputEvent::Raw(NEXT.to_vec()))
                .expect("within the queue cap")
        };
        said("said-0");
        assert!(starting(), "a title without the sign");
        assert!(bell.0.lock().unwrap().is_empty());
        next();
        said("said-1");
        assert!(!starting());
        next();
        said("said-2");
        assert_eq!(*bell.0.lock().unwrap(), [(id, 6)], "only the first counts");
        transport.shutdown();
        core.join_pump(GUARD);
    }

    #[test]
    fn a_real_terminal_without_a_rule_never_works() {
        const SAID: &str = "engram-said-it";
        let step = format!("\x1b]7501;state=working\x07\x1b]0;\u{25D0} Task\x07{SAID}");
        let child = StepChild::new(&[step.as_bytes()]);
        let (transport, core) = started(&child, None);
        assert!(
            wait_until(GUARD, || {
                String::from_utf8_lossy(&core.terminal_tail(4096)).contains(SAID)
            }),
            "the step never reached the pump"
        );
        assert!(!transport.holds_work());
        transport.shutdown();
        core.join_pump(GUARD);
    }
}

/// A PTY agent that exits on its own while a same-group descendant ignores the hang-up and keeps the terminal open — the session
///   must still finish and the descendant must end (ADR-0430). Unix only: the fixture is `sh`, and the case is the unix process
///   group (on Windows the group ends before the close — `paused_by_a_viewer`).
#[cfg(all(test, unix))]
mod natural_exit_with_a_lingering_descendant {
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::types::{AgentId, AgentInfo, AgentStatus, StatusSink};
    use engram_dashboard_platform::process::pid_alive;
    use engram_dashboard_platform::testing::wait_until;

    struct NoopStatusSink;
    impl StatusSink for NoopStatusSink {
        fn status_changed(&self, _id: AgentId, _s: AgentStatus, _e: u32) {}
        fn agent_list_updated(&self, _a: Vec<AgentInfo>) {}
    }

    #[test]
    fn the_session_finishes_and_a_hangup_ignoring_descendant_ends() {
        let dir = std::env::temp_dir().join(format!(
            "engram-agent-pty-hup-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir(&dir).expect("test folder");
        // The descendant ignores SIGHUP before it announces itself; the agent exits only after that, so the hang-up its exit sends
        //   always finds the descendant ignoring it.
        let script = "sh -c 'trap \"\" HUP; echo $$ > pid.tmp && mv pid.tmp pid; exec sleep 30' & \
                      while [ ! -f pid ]; do sleep 0.05; done; exit 0";
        let spec = CommandSpec {
            program: "sh".into(),
            args: vec!["-c".into(), script.into()],
            env: vec![],
            cwd: dir.clone(),
            console_line: None,
            env_remove: Vec::new(),
        };
        let (transport, _pid) = PtyTransport::open(&spec, 80, 24).expect("open");
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            Arc::new(NoopStatusSink) as Arc<dyn StatusSink>,
            TurnWiring::detached(),
        ));
        transport.start(core.clone());

        let descendant: u32 = wait_until("the descendant's pid file", || {
            std::fs::read_to_string(dir.join("pid"))
                .ok()?
                .trim()
                .parse()
                .ok()
        });
        wait_until("the session to finish", || {
            (!core.status().is_live()).then_some(())
        });
        core.join_pump(Duration::from_secs(10));
        wait_until("the descendant to end", || {
            (!pid_alive(descendant)).then_some(())
        });

        drop(transport);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `env_remove` on a real PTY child — ★launches a real child process★ (separate from the process-free `mod tests`, whose builder
///   test reads only the environment block). The child writes whether one variable is defined into a file in its working
///   folder — never a value or its whole environment (which holds this process's credentials), and not to the screen, where
///   the console title can repeat the command line.
// ADR-0475 decision 3
#[cfg(test)]
mod env_remove_child {
    use std::time::Duration;

    use engram_dashboard_base::testing::wait_until;

    use super::*;
    use crate::output_core::TurnWiring;
    use crate::types::{AgentId, AgentInfo, AgentStatus, StatusSink};

    /// Hang guard for the child's answer.
    const GUARD: Duration = Duration::from_secs(20);
    const ANSWER: &str = "answer.txt";

    struct NoopStatus;

    impl StatusSink for NoopStatus {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {}
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    /// Whether `key` is defined in a PTY child started with `env` and `env_remove`.
    fn defined_in_pty_child(
        key: &str,
        env: Vec<(String, String)>,
        env_remove: Vec<String>,
    ) -> bool {
        let dir =
            std::env::temp_dir().join(format!("engram-pty-env-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let (program, args): (&str, Vec<String>) = if cfg!(windows) {
            let words =
                format!("/d /c if defined {key} (echo yes>{ANSWER}) else (echo no>{ANSWER})");
            ("cmd.exe", words.split(' ').map(str::to_owned).collect())
        } else {
            let script = format!(
                "if [ -n \"${{{key}+x}}\" ]; then echo yes > {ANSWER}; else echo no > {ANSWER}; fi"
            );
            ("sh", vec!["-c".to_owned(), script])
        };
        let spec = CommandSpec {
            program: program.into(),
            args,
            env,
            cwd: dir.clone(),
            console_line: None,
            env_remove,
        };
        let (transport, _pid) = PtyTransport::open(&spec, 80, 24).expect("open");
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            Arc::new(NoopStatus) as Arc<dyn StatusSink>,
            TurnWiring::detached(),
        ));
        transport.start(core.clone());
        let read = || {
            std::fs::read_to_string(dir.join(ANSWER))
                .ok()
                .map(|text| text.trim().to_owned())
                .filter(|text| text == "yes" || text == "no")
        };
        assert!(
            wait_until(GUARD, || read().is_some()),
            "the PTY child never said whether {key} is defined"
        );
        let defined = read().as_deref() == Some("yes");
        transport.shutdown();
        core.join_pump(Duration::from_secs(5));
        let _ = std::fs::remove_dir_all(&dir);
        defined
    }

    /// ★A removed inherited variable is absent in the PTY child, and a key the spec both removes and sets is present★ — with the
    ///   premise that the same variable reaches a child that does not remove it.
    #[test]
    fn a_removed_variable_is_absent_in_the_pty_child_unless_the_spec_sets_it() {
        let tag = uuid::Uuid::new_v4().simple().to_string().to_uppercase();
        let inherited = format!("ENGRAM_TEST_INHERITED_{tag}");
        let kept = format!("ENGRAM_TEST_KEPT_{tag}");
        std::env::set_var(&inherited, "from-daemon");
        std::env::set_var(&kept, "from-daemon");
        let premise = defined_in_pty_child(&inherited, Vec::new(), Vec::new());
        let removed = defined_in_pty_child(&inherited, Vec::new(), vec![inherited.clone()]);
        let set = defined_in_pty_child(
            &kept,
            vec![(kept.clone(), "from-spec".to_owned())],
            vec![kept.clone()],
        );
        std::env::remove_var(&inherited);
        std::env::remove_var(&kept);

        assert!(
            premise,
            "the premise: {inherited} reaches a PTY child that does not remove it"
        );
        assert!(
            !removed,
            "the removed variable {inherited} reached the PTY child"
        );
        assert!(
            set,
            "the key the spec sets ({kept}) did not reach the PTY child"
        );
    }
}

/// The end of a path that spares window programs, without a console: what is announced when the pump does not come to its end. What the
///   real end spares = `tests/terminal.rs`.
#[cfg(test)]
mod unread_end {
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::types::{AgentInfo, AgentStatus, StatusSink};

    /// Notes at each announced status whether the pump was told to drain already.
    #[derive(Default)]
    struct Drained {
        drain: Arc<AtomicBool>,
        at_status: Mutex<Vec<bool>>,
    }

    impl StatusSink for Drained {
        fn status_changed(&self, _id: AgentId, _status: AgentStatus, _epoch: u32) {
            let drain = self.drain.load(Ordering::Acquire);
            self.at_status.lock().unwrap().push(drain);
        }
        fn agent_list_updated(&self, _agents: Vec<AgentInfo>) {}
    }

    struct Rig {
        end: UnreadEnd,
        through: mpsc::Receiver<()>,
        seen: Arc<Drained>,
    }

    fn unread(shutdown: bool) -> Rig {
        let (done, through) = mpsc::channel();
        let seen = Arc::new(Drained::default());
        let core = Arc::new(OutputCore::new(
            uuid::Uuid::new_v4(),
            0,
            seen.clone(),
            TurnWiring::detached(),
        ));
        let end = UnreadEnd {
            core,
            shutdown: Arc::new(AtomicBool::new(shutdown)),
            drain: seen.drain.clone(),
            input: Arc::new(InputQueue::new()),
            done,
        };
        Rig { end, through, seen }
    }

    #[test]
    fn a_pump_that_does_not_end_is_not_waited_for_and_goes_on_draining() {
        let Rig { end, through, .. } = unread(false);
        assert!(end.input.push(b"typed".to_vec()).is_ok());
        end.announce(Some(4), Duration::ZERO);
        assert!(matches!(
            end.core.status(),
            AgentStatus::Exited { code: Some(4) }
        ));
        assert!(through.try_recv().is_ok(), "a kill waits for this");
        assert!(end.drain.load(Ordering::Acquire), "it drops what it reads");
        assert!(!end.shutdown.load(Ordering::Acquire), "nobody killed it");
        assert!(
            end.input.push(b"typed".to_vec()).is_err(),
            "nobody reads it"
        );

        let Rig { end, .. } = unread(true);
        end.announce(None, Duration::ZERO);
        assert!(matches!(end.core.status(), AgentStatus::Killed));
    }

    /// The pump reads the drain flag and calls the end a kill. Its word must come after the exit code's.
    #[test]
    fn the_exit_code_stands_before_the_pump_is_told_to_drain() {
        let Rig { end, seen, .. } = unread(false);
        let closed = Arc::new(AtomicBool::new(false));
        let pump = std::thread::spawn({
            let (core, drain, closed) = (end.core.clone(), end.drain.clone(), closed.clone());
            move || {
                let endless = io::repeat(b'x');
                let reason = run_pump(endless, &drain, &closed, true, || {}, |_| {}, || None);
                core.finish(reason.clone());
                reason
            }
        });
        end.announce(Some(0), Duration::ZERO);
        closed.store(true, Ordering::Release);
        let word = pump.join().unwrap();
        assert!(matches!(word, TerminalReason::Killed), "the premise");
        assert!(matches!(
            end.core.status(),
            AgentStatus::Exited { code: Some(0) }
        ));
        assert_eq!(*seen.at_status.lock().unwrap(), [false]);
    }

    #[test]
    fn the_end_the_pump_announced_stands() {
        let Rig { end, through, .. } = unread(false);
        end.core.finish(TerminalReason::Exited { code: Some(1) });
        end.announce(Some(2), Duration::ZERO);
        assert!(matches!(
            end.core.status(),
            AgentStatus::Exited { code: Some(1) }
        ));
        assert!(through.try_recv().is_err());
        assert!(!end.drain.load(Ordering::Acquire));
    }
}

/// A real terminal whose console does not close. Windows only: elsewhere no path spares window programs.
#[cfg(all(test, windows))]
mod a_console_that_does_not_close {
    use super::tests::CapturingStatusSink;
    use super::*;
    use crate::output_core::TurnWiring;
    use crate::types::AgentStatus;
    use engram_dashboard_base::testing::wait_until;

    /// Hang guard, never a pass criterion.
    const GUARD: Duration = Duration::from_secs(20);

    /// Its drop says that it began and waits until it is let.
    pub(super) struct Gate {
        begun: mpsc::Sender<()>,
        let_on: mpsc::Receiver<()>,
    }

    impl Drop for Gate {
        fn drop(&mut self) {
            let _ = self.begun.send(());
            let _ = self.let_on.recv_timeout(3 * GUARD);
        }
    }

    /// The end comes from a kill, or from the shell itself. Either way it is announced, a kill returns, and nothing more is typed, all while
    ///   the close still hangs.
    // ADR-0604
    #[test]
    fn nobody_waits_for_it() {
        for by_kill in [true, false] {
            let spec = CommandSpec {
                program: "cmd.exe".into(),
                args: Vec::new(),
                env: Vec::new(),
                cwd: std::env::temp_dir(),
                console_line: None,
                env_remove: Vec::new(),
            };
            let (transport, _pid) = PtyTransport::open(&spec, 80, 24).expect("open");
            let transport = transport.with_end_of_group(EndOfGroup::SpareWindowPrograms);
            let (begun_tx, begun) = mpsc::channel();
            let (let_go, let_on) = mpsc::channel();
            {
                let mut master = transport.master.lock().unwrap();
                let real = master.take().expect("just opened");
                *master = Some(Master::Stuck {
                    _gate: Gate {
                        begun: begun_tx,
                        let_on,
                    },
                    real: Box::new(real),
                });
            }
            let core = Arc::new(OutputCore::new(
                uuid::Uuid::new_v4(),
                0,
                CapturingStatusSink::new(),
                TurnWiring::detached(),
            ));
            transport.start(core.clone());
            let typed = |line: &str| transport.send_input(InputEvent::Raw(line.into()));
            if by_kill {
                transport.shutdown();
            } else {
                typed("exit 7\r").expect("typed");
            }
            let ended = wait_until(GUARD, || !core.status().is_live());
            core.join_pump(3 * GUARD);
            begun.recv_timeout(GUARD).expect("the close began");
            let (closed, status) = (
                transport.master_closed.load(Ordering::Acquire),
                core.status(),
            );
            let after = typed("dir\r");
            // Whatever is wrong, the console closes before the test fails.
            let_go.send(()).unwrap();
            assert!(ended && !closed, "by_kill {by_kill}: ended {ended}");
            match status {
                AgentStatus::Killed => assert!(by_kill),
                AgentStatus::Exited { code: Some(7) } => assert!(!by_kill),
                other => panic!("by_kill {by_kill}: {other:?}"),
            }
            assert!(after.is_err(), "by_kill {by_kill}: typed into nowhere");
            assert!(wait_until(GUARD, || {
                transport.master_closed.load(Ordering::Acquire)
            }));
        }
    }
}

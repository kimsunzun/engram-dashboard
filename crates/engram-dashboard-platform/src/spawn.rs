//! OS settings when launching child processes — launching without a window · launching a child a [`crate::group::GroupOwner`] adopts ·
//!   launching as a tree root and the handle that cuts that tree at once · deciding "program not found" for a failed shell · launching
//!   outside this process's Job (Windows WMI) or session (unix `setsid`).
// ADR-0230, ADR-0266

use std::io;
use std::path::Path;
use std::process::{Child, Command};
#[cfg(windows)]
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

#[cfg(any(windows, test))]
use crate::group::ProcessCounts;

#[cfg(windows)]
mod cmd_lookup;
mod wmi;

/// Launches without a console window — Windows = `CREATE_NO_WINDOW`, other OSes = no-op (a windowless process such as the daemon launching
///   a console app otherwise opens a new console window). ★Decides the creation flags wholesale★ —
/// std's `creation_flags` replaces: flags given before are erased, and flags given again after erase this. For a tree root call
///   [`prepare_tree_root`] instead (it also launches without a window).
pub fn hide_console_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::CREATE_NO_WINDOW;
        cmd.creation_flags(CREATE_NO_WINDOW.0);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Prepares a child that a [`crate::group::GroupOwner`] adopts right after it is spawned — unix: the child leads a new process group
///   of its own, so everything it launches is born inside the group the owner records (a unix owner adopts only a group leader);
///   Windows: nothing (a Job takes any process). Leaves the creation flags alone, so [`hide_console_window`] can be called too.
// ADR-0430
pub fn prepare_group_member(cmd: &mut Command) {
    #[cfg(windows)]
    {
        let _ = cmd;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
}

/// Lets go of a spawned child the caller is done with. Unix: an exited child is reaped now; a running one is handed to a waiter
///   thread that reaps it once it ends — std's `Child` never waits on drop, so it would stay a zombie of this process. The caller
///   ends it (or drops the group owner that does) around this call. Windows: the child is only dropped — its handle closes and
///   there is nothing to reap. `Err` (unix only) = whether it exited could not be asked, or the waiter thread could not start; the
///   child then stays unreaped. No log here (the caller words it — lib.rs rule 4).
// ADR-0434
pub fn release_child(child: Child) -> io::Result<()> {
    #[cfg(windows)]
    {
        drop(child);
        Ok(())
    }
    #[cfg(unix)]
    {
        let mut child = child;
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        std::thread::Builder::new()
            .name("engram-child-reaper".to_owned())
            .spawn(move || {
                let _ = child.wait();
            })
            .map(drop)
    }
}

/// Prepares the child to launch as the root of a [`TreeRoot`] — Windows = no console window + suspended (wake with [`TreeRoot::start`]
///   after putting it in the group), POSIX = a new process group whose id is the child pid.
/// ★Why suspended on Windows★: a group (Job) is inherited only by processes created **after** they are inside it; launched awake, a
///   grandchild launched before being put in escapes the tree kill.
/// ★On Windows it decides the creation flags wholesale★ — as [`hide_console_window`] (do not call both).
pub fn prepare_tree_root(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
        cmd.creation_flags(CREATE_NO_WINDOW.0 | CREATE_SUSPENDED.0);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
}

/// A handle that cuts the child and all descendants at once — prepare with [`prepare_tree_root`], launch, [`Self::attach`] to the child,
///   wake with [`Self::start`]. Windows = its own group this handle owns (a Job — dropping it makes the
/// OS end the remaining members) · POSIX = the child's process group (dropping ends nothing). ★The POSIX branch has never been compiled★
///   (admission rule 3) — to kill the group with std alone and no new dependency it launches the POSIX `kill` utility.
// ADR-0275
pub struct TreeRoot {
    #[cfg(windows)]
    group: crate::group::GroupOwner,
    /// What the kills learned. [`Self::kill`] holds it from its first count read through the read after the ending, and
    ///   [`Self::members_gone`] takes it too — a check never sees a kill's zero count without that kill's pins.
    // ADR-0454
    #[cfg(windows)]
    kills: Mutex<KillState<crate::group::PinnedMember>>,
    #[cfg(unix)]
    pgid: u32,
}

/// The answer of [`TreeRoot::late_member`] — from the group's total process count, read before the last kill's member listing and
///   after its ending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LateMember {
    /// The total did not grow, or no kill yet.
    NotSeen,
    /// The total grew — the newcomer was either listed and pinned, or born after the listing (ended by the group, not pinned).
    Possible,
    /// A count read failed — not known; the kill itself is not affected.
    Unknown,
}

impl TreeRoot {
    /// Ties the launched child as the root of the tree. Windows `Err` = an OS failure creating the group or putting it in — then the child
    ///   stays suspended, so the caller cuts it.
    pub fn attach(child: &Child) -> io::Result<Self> {
        #[cfg(windows)]
        {
            let group = crate::group::GroupOwner::new()?;
            group.adopt(child.id())?;
            Ok(Self {
                group,
                kills: Mutex::new(KillState::new()),
            })
        }
        #[cfg(unix)]
        {
            Ok(Self { pgid: child.id() })
        }
    }

    /// Wakes the child launched suspended — call **after** [`Self::attach`]. POSIX = nothing to wake (`Ok`). ★On Windows `Err` if not even
    ///   one suspended thread was woken★ — if [`prepare_tree_root`] was skipped (launched unsuspended),
    /// the gap before putting it in shows up as a startup failure instead of silently reviving.
    pub fn start(&self, child: &Child) -> io::Result<()> {
        #[cfg(windows)]
        {
            crate::group::resume_suspended_process(child.id())
        }
        #[cfg(unix)]
        {
            let _ = child;
            Ok(())
        }
    }

    /// Cuts the whole tree and the child — only starts the ending and returns; check with the child's exit and [`Self::members_gone`]. The
    ///   child kill's result is discarded (also called on an already-ended child). `Err` = the tree kill
    /// (ending the Windows group · launching POSIX `kill`) failed — the child was cut then too.
    /// Windows: before ending the group it lists the members once and pins each with a wait handle, kept until this handle drops
    ///   (a later kill adds its own). A listing or pin error does not stop the ending; it leaves [`Self::coverage_complete`] false
    ///   for good. A process born after the listing is ended by the group but not pinned — [`Self::late_member`] says whether that
    ///   may have happened. Logs nothing; the caller reads those two.
    /// ★Known gap on POSIX★: called after the
    ///   child was reaped (wait), while any member remains the number is not reused, but if none remain and the
    /// number passed to a new group meanwhile it hits someone else's group (microsecond window).
    // ADR-0454: exit is proven by the pinned handles, never by the group's count.
    pub fn kill(&self, child: &mut Child) -> io::Result<()> {
        #[cfg(windows)]
        let tree = kill_group(&self.group, &mut self.lock_kills(), 1);
        #[cfg(unix)]
        let tree = {
            use std::process::Stdio;
            // A negative pid = that process group. Without `--`, `-<id>` is read as a signal name.
            let group = format!("-{}", self.pgid);
            Command::new("kill")
                .args(["-s", "KILL", "--", &group])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(drop)
        };
        let _ = child.kill();
        tree
    }

    /// Ends what is left of the tree after its root exited and was reaped (`wait` / `try_wait` answered). Windows = terminates the
    ///   group, so a descendant that outlived the root ends too. POSIX = nothing: once the root is reaped its pid — the group id —
    ///   may already name someone else's new group, so no group signal is sent. ★Known limit on POSIX★: a descendant that outlives
    ///   a reaped root is not ended here; ending the tree while the root is still unreaped is [`Self::kill`]'s job. Check with
    ///   [`Self::members_gone`].
    // ADR-0266
    pub fn end_after_exit(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            self.group.end_members_unpinned(1)
        }
        #[cfg(unix)]
        {
            Ok(())
        }
    }

    /// Have all descendants of the tree ended. Windows = coverage is complete, every handle [`Self::kill`] pinned reports exited (a
    ///   failed wait query counts as not exited), and the group's count is 0 (a failed count read counts as 0; before any kill the
    ///   count alone decides). The count reaches 0 before the members exit, so it never proves exit by itself. POSIX = always true
    ///   (std cannot count group members — trusts only the child's exit).
    // ADR-0454: exit = the pinned handles, never the count.
    pub fn members_gone(&self) -> bool {
        #[cfg(windows)]
        {
            group_exited(&self.group, &self.lock_kills())
        }
        #[cfg(unix)]
        {
            true
        }
    }

    /// Did every kill so far list the group and pin each listed member. Once a listing or pin fails it stays false (after the ending
    ///   the listing is empty, so it cannot recover) and [`Self::members_gone`] stays false. POSIX = always true.
    pub fn coverage_complete(&self) -> bool {
        #[cfg(windows)]
        {
            self.lock_kills().coverage_complete
        }
        #[cfg(unix)]
        {
            true
        }
    }

    /// Whether a process may have joined between the last [`Self::kill`]'s listing and its ending — such a process is ended by the
    ///   group but [`Self::members_gone`] does not wait for it. Read it right after the kill; the next kill replaces it. POSIX =
    ///   always [`LateMember::NotSeen`].
    pub fn late_member(&self) -> LateMember {
        #[cfg(windows)]
        {
            self.lock_kills().late
        }
        #[cfg(unix)]
        {
            LateMember::NotSeen
        }
    }

    /// The kill state — a panic while it was held left nothing half-written that matters (pins are only added), so a poisoned lock
    ///   is used as is.
    #[cfg(windows)]
    fn lock_kills(&self) -> MutexGuard<'_, KillState<crate::group::PinnedMember>> {
        self.kills.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The group operations a tree kill and its exit check need — [`crate::group::GroupOwner`] in production (for [`TreeRoot`] and for
///   the owner's own [`crate::group::GroupOwner::terminate`]), a scripted fake in the tests (ADR-0266 decision 5).
#[cfg(any(windows, test))]
pub(crate) trait TreeGroup {
    type Pin: MemberPin;
    fn list_members(&self) -> io::Result<Vec<u32>>;
    /// `Ok(None)` = gone, or not a member.
    fn pin(&self, pid: u32) -> io::Result<Option<Self::Pin>>;
    fn end_members(&self, exit_code: u32) -> io::Result<()>;
    fn counts(&self) -> io::Result<ProcessCounts>;
}

/// A member pinned by [`TreeGroup::pin`].
#[cfg(any(windows, test))]
pub(crate) trait MemberPin {
    /// Has it exited now — does not wait.
    fn exited(&self) -> io::Result<bool>;
}

#[cfg(windows)]
impl TreeGroup for crate::group::GroupOwner {
    type Pin = crate::group::PinnedMember;

    fn list_members(&self) -> io::Result<Vec<u32>> {
        weak_handle(self)?.member_pids()
    }

    /// Query and wait rights only — the group's ending does the killing.
    fn pin(&self, pid: u32) -> io::Result<Option<Self::Pin>> {
        weak_handle(self)?.pin_member(pid, false)
    }

    /// The ending alone — the caller's [`kill_group`] did the listing and pinning.
    fn end_members(&self, exit_code: u32) -> io::Result<()> {
        self.end_members_unpinned(exit_code)
    }

    fn counts(&self) -> io::Result<ProcessCounts> {
        self.process_counts()
    }
}

#[cfg(windows)]
impl MemberPin for crate::group::PinnedMember {
    fn exited(&self) -> io::Result<bool> {
        crate::group::PinnedMember::exited(self)
    }
}

/// The group's weak handle — Windows always hands one out; `Unsupported` otherwise, which a kill counts as a listing failure.
#[cfg(windows)]
fn weak_handle(group: &crate::group::GroupOwner) -> io::Result<crate::group::GroupRef> {
    group
        .downgrade()
        .ok_or_else(|| io::Error::from(io::ErrorKind::Unsupported))
}

/// What the kills of one [`TreeRoot`] (or one [`crate::group::GroupOwner`]) learned — pins live until that handle drops and later
///   kills add to them.
#[cfg(any(windows, test))]
pub(crate) struct KillState<Pin> {
    pins: Vec<Pin>,
    /// False once a listing or pin failed — for good on a [`TreeRoot`]; the owner's check can make it true again
    ///   ([`confirm_exit`]).
    coverage_complete: bool,
    /// The last kill's answer.
    late: LateMember,
}

#[cfg(any(windows, test))]
impl<Pin> KillState<Pin> {
    /// How many members the kills pinned.
    #[cfg(test)]
    pub(crate) fn pinned(&self) -> usize {
        self.pins.len()
    }

    pub(crate) fn new() -> Self {
        Self {
            pins: Vec::new(),
            coverage_complete: true,
            late: LateMember::NotSeen,
        }
    }
}

/// [`TreeRoot::kill`]'s group sequence: one listing, a pin per listed member, then the ending — which runs whatever the listing and
///   pinning answered. One pass keeps the kill bounded; a re-listing loop would only shrink the late-birth window. The counts read
///   before the listing and after the ending give [`KillState::late`]. Returns the ending's result.
// ADR-0454
#[cfg(any(windows, test))]
pub(crate) fn kill_group<G: TreeGroup>(
    group: &G,
    state: &mut KillState<G::Pin>,
    exit_code: u32,
) -> io::Result<()> {
    let before = group.counts();
    let (pins, complete) = pin_listed(group);
    state.pins.extend(pins);
    if !complete {
        state.coverage_complete = false;
    }
    let ended = group.end_members(exit_code);
    state.late = match (before, group.counts()) {
        (Ok(before), Ok(after)) if after.total > before.total => LateMember::Possible,
        (Ok(_), Ok(_)) => LateMember::NotSeen,
        _ => LateMember::Unknown,
    };
    ended
}

/// One listing of `group` and a pin per listed member — the pins taken, and whether the listing answered and every pin did.
#[cfg(any(windows, test))]
fn pin_listed<G: TreeGroup>(group: &G) -> (Vec<G::Pin>, bool) {
    let mut pins = Vec::new();
    let mut complete = true;
    match group.list_members() {
        Ok(pids) => {
            for pid in pids {
                match group.pin(pid) {
                    Ok(Some(pin)) => pins.push(pin),
                    Ok(None) => {}
                    Err(_) => complete = false,
                }
            }
        }
        Err(_) => complete = false,
    }
    (pins, complete)
}

/// [`TreeRoot::members_gone`]'s group check — gathers the inputs of [`exit_proven`].
#[cfg(any(windows, test))]
fn group_exited<G: TreeGroup>(group: &G, state: &KillState<G::Pin>) -> bool {
    exit_proven(
        state.coverage_complete,
        state.pins.iter().map(MemberPin::exited),
        group.counts().map(|counts| counts.active),
    )
}

/// [`crate::group::GroupOwner::confirm_gone`]'s answer from the same check ([`group_exited`]). After a kill that could not list
///   or pin every member, each check lists and pins again, and coverage is complete once a listing answers with every listed
///   member pinned — its pins join the earlier ones; a check that falls short keeps none and answers `false` (not proven
///   yet, so the caller's bounded wait goes on). A member an earlier kill missed is then either listed and pinned, or no
///   longer assigned to the group: a listing answers only when it holds every assigned member (`member_pids`), and a member
///   whose termination began leaves the list before it leaves the assigned count (measured, S54 TRD
///   `trd-job-member-list.md`). That it stays assigned until it has exited is unverified — if not, a member the terminate
///   ended could be missed here and the group confirmed gone before it exits. Only the owner recovers this way; a
///   [`TreeRoot`]'s incomplete coverage stays.
// ADR-0454
#[cfg(any(windows, test))]
pub(crate) fn confirm_exit<G: TreeGroup>(group: &G, state: &mut KillState<G::Pin>) -> bool {
    if !state.coverage_complete {
        let (pins, complete) = pin_listed(group);
        if complete {
            state.pins.extend(pins);
            state.coverage_complete = true;
        }
    }
    group_exited(group, state)
}

/// The tree has exited only when coverage is complete, every pin reports exited (a failed query = not exited) and the active
///   count is 0 (a failed count read = 0 — the pins decide).
// ADR-0454
#[cfg(any(windows, test))]
fn exit_proven(
    coverage_complete: bool,
    pins_exited: impl IntoIterator<Item = io::Result<bool>>,
    active: io::Result<u32>,
) -> bool {
    coverage_complete
        && pins_exited
            .into_iter()
            .all(|exited| matches!(exited, Ok(true)))
        && active.map_or(true, |n| n == 0)
}

/// The "program we tried to launch is missing" decision — what it needs from the command is captured at launch, and on a non-zero exit
///   [`Self::judge`] decides.
/// ★On Windows the exit code alone cannot tell★: `cmd.exe /c <missing name>` exits differently per build (measured Windows 11 26200 =
///   **1**, the inner errorlevel 9009; 9009 is the widely known value), and 1 is
/// indistinguishable from the target's own failure. So for a failure other than 9009 it looks up the target of `cmd.exe /c <target> …` by
///   cmd's rules (working folder → `PATH`, extension = `PATHEXT`), and only when absent is it "missing"; if the
/// target cannot be singled out, only 9009 remains. ★This decision does not look the target up before launching — do not revive★: one
///   unresponsive remote `PATH` entry held startup past the deadline (measured 21 s), and if cmd's AutoRun changes `PATH` a pre-launch
/// decision is always wrong (the post-failure decision sees the same env, so on an AutoRun-changed `PATH` it can be wrong, but only when
///   the target really failed). A lookup before launching is only for a program that must be resolved to be started at all — a
///   plugin's usage probe, whose program the host resolves as for a launch (agent `usage::process` `spawn_resolved`): there the
///   lookup runs on its own thread and the query gives up at its deadline, and the shim runs under `cmd.exe /d` (no AutoRun).
///   POSIX has nothing to decide (startup fails with `NotFound`) —
/// always [`MissingProgramVerdict::NotJudged`] outside Windows.
pub struct MissingProgramCheck {
    #[cfg(windows)]
    through_cmd: bool,
    #[cfg(windows)]
    lookup: Option<cmd_lookup::CmdLookup>,
    /// In production = one lookup list per process. Tests put in their own so parallel tests do not block each other's lookups.
    #[cfg(windows)]
    gate: &'static cmd_lookup::LookupGate,
}

/// The exit code when `cmd.exe` ends with "is not an internal or external command".
#[cfg(windows)]
const CMD_NOT_FOUND_EXIT: i32 = 9009;

impl MissingProgramCheck {
    /// The launched command as is — `env_set` is applied later than `env_remove` (a key in both stays). `cwd` = the child's working folder.
    pub fn new(
        program: &str,
        args: &[String],
        env_set: &[(String, String)],
        env_remove: &[String],
        cwd: &Path,
    ) -> Self {
        #[cfg(windows)]
        {
            Self::with_gate(
                program,
                args,
                env_set,
                env_remove,
                cwd,
                &cmd_lookup::LOOKUPS_IN_FLIGHT,
            )
        }
        #[cfg(not(windows))]
        {
            let _ = (program, args, env_set, env_remove, cwd);
            Self {}
        }
    }

    #[cfg(windows)]
    fn with_gate(
        program: &str,
        args: &[String],
        env_set: &[(String, String)],
        env_remove: &[String],
        cwd: &Path,
        gate: &'static cmd_lookup::LookupGate,
    ) -> Self {
        Self {
            through_cmd: cmd_lookup::is_cmd_shell(program),
            lookup: cmd_lookup::CmdLookup::from_command(program, args, env_set, env_remove, cwd),
            gate,
        }
    }

    /// Was the child that ended with `code` a "missing" one. The target lookup waits only until `deadline` (unknown if not finished);
    ///   success (`Some(0)`) makes no decision.
    pub fn judge(&self, code: Option<i32>, deadline: Instant) -> MissingProgramVerdict {
        #[cfg(windows)]
        {
            if !self.through_cmd || code == Some(0) {
                return MissingProgramVerdict::NotJudged;
            }
            if code == Some(CMD_NOT_FOUND_EXIT) {
                return MissingProgramVerdict::NotFoundExitCode;
            }
            match &self.lookup {
                Some(lookup) => {
                    MissingProgramVerdict::Looked(lookup.run_within(deadline, self.gate))
                }
                None => MissingProgramVerdict::NotJudged,
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (code, deadline);
            MissingProgramVerdict::NotJudged
        }
    }
}

/// The answer of [`MissingProgramCheck::judge`]. "Missing" is [`Self::is_missing`]; the rest is material for the caller to log (this crate
///   does not log).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MissingProgramVerdict {
    /// Nothing to decide — did not go through a shell, succeeded, or the shell's target cannot be singled out as a one-word program name.
    NotJudged,
    /// The shell ended with the "missing command" exit code — "missing".
    NotFoundExitCode,
    /// The failed shell's target was looked up.
    Looked(TargetLookup),
}

impl MissingProgramVerdict {
    /// Is it "missing" — false if unknown.
    pub fn is_missing(&self) -> bool {
        matches!(
            self,
            Self::NotFoundExitCode | Self::Looked(TargetLookup::Missing)
        )
    }
}

/// The result of looking up the failed shell's target. ★The unknown branches (`Unknown`, `Busy`, `NoThread`) are not folded into "missing"★.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetLookup {
    Found,
    Missing,
    /// Unknown — could not finish looking within the deadline, or the target given as a path is remote.
    Unknown,
    /// Unknown — an earlier lookup for the same target is still running (or the lookup list is poisoned by an earlier panic), so no new
    ///   lookup was done. Usually the earlier lookup went past the deadline and is stuck in a blocked
    /// file-system query; a lookup per target runs once at a time process-wide, so stuck lookups do not pile up.
    Busy,
    /// Unknown — the lookup thread could not be launched (the message of that OS error).
    NoThread(String),
}

/// Failure of [`spawn_outside_job`].
#[derive(Debug)]
pub enum DetachedSpawnError {
    /// `Win32_Process.Create` did not launch it — `rv` = its `ReturnValue` (non-zero, e.g. 9 = path not found, 21 = invalid argument);
    ///   `u32::MAX` if the answer object or value could not be obtained. Windows only.
    Refused { rv: u32 },
    /// Any other failure — Windows: COM initialization and WMI call failures are kind `Other` (message holds the HRESULT); unix: the
    ///   spawn's own error (not found, not executable, `setsid` refused …) or the waiter thread that could not be created.
    Io(io::Error),
}

/// Launches `exe` so that it outlives this process and its session, without waiting for it. `Ok` = it launched, with the new
///   process's identity, or `None` when that could not be established — a `None` is never a kill target (ADR-0445).
///
/// Unix: spawns `exe` directly, with no arguments, stdin/stdout/stderr on the null device, the working folder set to `exe`'s folder
///   (so it does not pin ours; `exe` must therefore be absolute — a relative path with a folder part would resolve against the new
///   folder), the environment inherited, and `setsid` before exec — it leaves this process's session and process
///   group. `console` has no meaning there and is ignored. Descriptors it would inherit (3 and up) are marked close-on-exec, not closed
///   (closing would also close std's exec-error pipe and turn a failed exec into a false success): Linux `close_range`; elsewhere, or
///   where `close_range` is missing, a loop up to the descriptor limit read before the spawn, capped — a descriptor above that bound
///   can reach the child (accepted, ADR-0430). A waiter thread, created before the spawn, reaps the child when it exits, so it does not
///   stay a zombie under this process; if the thread cannot be created nothing is spawned. The identity is the child's pid and
///   start time, read before the child goes to the waiter — an unreaped child's pid cannot be reused.
///
/// Windows = WMI `Win32_Process.Create`, outside the Job this process is in. The launched process's parent is the WMI
///   provider (WmiPrvSE), not this process, so it does not inherit this process's Job (including
///   `KILL_ON_JOB_CLOSE`; measured, spike #1).
/// - Command line = `exe` wrapped in quotes — no arguments, and environment variables cannot be passed this way. `exe` must be an absolute
///   path (a relative path gives `Refused { rv: 9 }`).
/// - `console` = true launches with a new console window (`CREATE_NEW_CONSOLE`); false passes no creation flags. ★False is not a no-window
///   guarantee★ — a console-subsystem exe gets a console window anyway and a windows-subsystem exe does not
///   (measured 2026-06-19); a windowless launch works only through the exe's subsystem.
/// - On the calling thread COM is initialized as a multithreaded apartment and released before returning; if the thread was already
///   initialized in another apartment mode it calls into that apartment and does not release.
/// - Identity = `Create`'s `ProcessId` out-parameter, accepted only if that pid's image is `exe` and it was created no later than the
///   instant `Create` returned ([`crate::process::launched_identity`]) — a child that already ended and whose pid another program
///   took fails one of the two. No `ProcessId` in the answer → `None`.
// ADR-0021, ADR-0271, ADR-0430, ADR-0445
pub fn spawn_outside_job(
    exe: &Path,
    console: bool,
) -> Result<Option<crate::process::ProcessIdentity>, DetachedSpawnError> {
    #[cfg(windows)]
    {
        // ★Do not pass `CREATE_NO_WINDOW` (0x0800_0000)★ — WMI rejects it with `rv` 21 (Invalid Parameter) (measured 2026-06-17,
        //   `real_wmi_spawn_flag_matrix` in the shell's `discovery` tests); it is a direct-CreateProcess flag outside WMI Create's
        //   allowed set. `CREATE_NEW_CONSOLE` is accepted.
        const CREATE_NEW_CONSOLE: i32 = 0x0000_0010;
        let create_flags = console.then_some(CREATE_NEW_CONSOLE);
        launched(wmi::create(exe, create_flags)?, exe)
    }
    #[cfg(unix)]
    {
        let _ = console;
        spawn_detached(exe)
    }
}

/// What one WMI `Create` answer means for [`spawn_outside_job`] — the rules are in its doc.
#[cfg(windows)]
fn launched(
    created: wmi::Created,
    exe: &Path,
) -> Result<Option<crate::process::ProcessIdentity>, DetachedSpawnError> {
    match created.rv {
        0 => Ok(created
            .pid
            .and_then(|pid| crate::process::launched_identity(pid, exe, created.returned_at))),
        rv => Err(DetachedSpawnError::Refused { rv }),
    }
}

/// The unix body of [`spawn_outside_job`] — the rules are in its doc.
// ADR-0430
#[cfg(unix)]
fn spawn_detached(
    exe: &Path,
) -> Result<Option<crate::process::ProcessIdentity>, DetachedSpawnError> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let mut cmd = Command::new(exe);
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(folder) = exe.parent().filter(|folder| !folder.as_os_str().is_empty()) {
        cmd.current_dir(folder);
    }
    let bound = inherited_descriptor_bound();
    // SAFETY: the closure runs in the forked child before exec and calls only async-signal-safe functions (`signal`, `setsid`,
    //   `syscall`, `fcntl`); it allocates nothing — `last_os_error` only reads errno.
    unsafe {
        cmd.pre_exec(move || {
            // The shell may ignore SIGCHLD; an ignored disposition survives exec and would make the daemon's own waits fail.
            libc::signal(libc::SIGCHLD, libc::SIG_DFL);
            if libc::setsid() == -1 {
                return Err(io::Error::last_os_error());
            }
            mark_inherited_close_on_exec(bound);
            Ok(())
        });
    }
    let (hand_over, take) = std::sync::mpsc::channel::<Child>();
    std::thread::Builder::new()
        .name("detached-launch-reaper".to_owned())
        .spawn(move || {
            if let Ok(mut child) = take.recv() {
                let _ = child.wait();
            }
        })
        .map_err(DetachedSpawnError::Io)?;
    // A failed spawn drops `hand_over`, and the thread ends on the closed channel.
    let child = cmd.spawn().map_err(DetachedSpawnError::Io)?;
    // ADR-0445: read while we still own the unreaped child — once the waiter reaps it, its pid can pass to another process.
    let pid = child.id();
    let identity = crate::process::process_creation_time(pid)
        .map(|start_time| crate::process::ProcessIdentity { pid, start_time });
    // The thread waits on `take` until it receives, so the channel is open.
    let _ = hand_over.send(child);
    Ok(identity)
}

/// The upper bound of the descriptor loop in [`spawn_detached`]'s child — read here because `getrlimit` is not async-signal-safe.
///   The soft `RLIMIT_NOFILE`, capped at [`DESCRIPTOR_LOOP_CAP`] (also used when it is infinite or unreadable).
#[cfg(unix)]
fn inherited_descriptor_bound() -> libc::c_int {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limit` is a writable `rlimit` that outlives the call.
    let soft = if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } == 0 {
        limit.rlim_cur
    } else {
        libc::RLIM_INFINITY
    };
    if soft == libc::RLIM_INFINITY {
        DESCRIPTOR_LOOP_CAP
    } else {
        libc::c_int::try_from(soft)
            .map_or(DESCRIPTOR_LOOP_CAP, |soft| soft.min(DESCRIPTOR_LOOP_CAP))
    }
}

/// The most descriptors the close-on-exec loop visits — about 65 thousand `fcntl` calls stay in the low milliseconds, while
///   limits of a million (containers) or infinity would stall the launch. Above it a descriptor can reach the child (ADR-0430).
#[cfg(unix)]
const DESCRIPTOR_LOOP_CAP: libc::c_int = 65_536;

/// In the forked child: every descriptor from 3 on becomes close-on-exec. Async-signal-safe only.
#[cfg(unix)]
fn mark_inherited_close_on_exec(bound: libc::c_int) {
    #[cfg(target_os = "linux")]
    {
        // SAFETY: `close_range(first, last, flags)` reads three integers; `CLOSE_RANGE_CLOEXEC` closes nothing.
        let marked = unsafe {
            libc::syscall(
                libc::SYS_close_range,
                3u32,
                u32::MAX,
                libc::CLOSE_RANGE_CLOEXEC,
            )
        };
        // Kernels before 5.11 answer `ENOSYS` or `EINVAL` — the loop below covers them.
        if marked == 0 {
            return;
        }
    }
    for fd in 3..bound {
        // SAFETY: `fcntl(F_SETFD)` on a descriptor number only sets its flag; a closed number answers `EBADF`, which is harmless.
        unsafe {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
    }
}

/// The raw call of [`spawn_outside_job`] — returns `ReturnValue` as is without raising an error. `create_flags` = `None` passes no startup
///   info, `Some` passes `Win32_ProcessStartup.CreateFlags`; measuring which flags WMI rejects is the
/// diagnostic tests' job. `Err(Refused)` = a needed WMI object was empty and it stopped before launching (`rv` = `u32::MAX`).
#[cfg(any(test, feature = "test-support"))]
pub fn wmi_create_raw(exe: &Path, create_flags: Option<i32>) -> Result<u32, DetachedSpawnError> {
    wmi::create(exe, create_flags).map(|created| created.rv)
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    use std::io::{Read, Write};
    #[cfg(windows)]
    use std::process::Stdio;
    #[cfg(windows)]
    use std::time::Duration;

    use super::*;

    #[cfg(windows)]
    fn far() -> Instant {
        Instant::now() + Duration::from_secs(20)
    }

    /// A fresh folder for one test under the temp folder.
    #[cfg(unix)]
    fn scratch_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "engram-platform-spawn-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir(&dir).expect("test folder");
        dir
    }

    /// A `#!/bin/sh` script at `dir/name` with `body`, mode `mode`.
    #[cfg(unix)]
    fn script(dir: &Path, name: &str, body: &str, mode: u32) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write the script");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("mode");
        path
    }

    // ADR-0445: a `Create` answer without `ProcessId` launched a daemon with no identity — never a kill target; a refusal stays one.
    #[cfg(windows)]
    #[test]
    fn a_create_answer_without_a_process_id_launches_with_no_identity() {
        let exe = std::env::current_exe().expect("this test");
        let answer = |rv, pid| wmi::Created {
            rv,
            pid,
            returned_at: u64::MAX,
        };
        assert!(matches!(launched(answer(0, None), &exe), Ok(None)));
        assert!(matches!(
            launched(answer(9, None), &exe),
            Err(DetachedSpawnError::Refused { rv: 9 })
        ));
    }

    /// ADR-0430: the detached child starts in its own folder, leads a new session (so it leaves ours), and is reaped by the waiter
    ///   once it ends — its number does not stay behind as a zombie of this process.
    #[cfg(unix)]
    #[test]
    fn a_detached_child_leads_a_new_session_and_is_reaped_when_it_ends() {
        let dir = scratch_dir("detached");
        // A relative name: the child's working folder must be the script's folder.
        let exe = script(
            &dir,
            "detached.sh",
            "echo $$ > pid.tmp && mv pid.tmp pid\nexec sleep 30",
            0o755,
        );
        crate::testing::wait_until("the script to launch", || {
            match spawn_outside_job(&exe, false) {
                Ok(_) => Some(()),
                // `ETXTBSY`: another test thread forked while the script's write descriptor was open here, and that child holds it until
                //   its own exec — a known race of executing a file just written in a multithreaded process.
                Err(DetachedSpawnError::Io(e)) if e.raw_os_error() == Some(libc::ETXTBSY) => None,
                Err(e) => panic!("launch: {e:?}"),
            }
        });
        let pid: u32 = crate::testing::wait_until("the child's pid file", || {
            std::fs::read_to_string(dir.join("pid"))
                .ok()?
                .trim()
                .parse()
                .ok()
        });
        // The identity is read at once; cleanup goes only through it, so a number reused after the child died is never signalled.
        let start = crate::process::process_creation_time(pid);
        let target = pid as libc::pid_t;
        // SAFETY: `getsid` / `getpgid` only read a positive pid; `getsid(0)` reads our own session.
        let (session, group, ours) =
            unsafe { (libc::getsid(target), libc::getpgid(target), libc::getsid(0)) };
        let ended = start.map(|start| crate::process::terminate_if_same(pid, start));
        assert!(
            matches!(ended, Some(Ok(true))),
            "the detached child was not running as itself: {ended:?}"
        );
        assert_eq!(session, target, "it does not lead a session of its own");
        assert_eq!(group, target, "it does not lead its process group");
        assert_ne!(ours, target);
        // Reaped by the waiter: `kill(pid, 0)` answers ESRCH only once nobody holds the number — a zombie would still answer.
        crate::testing::wait_until("the waiter to reap the killed child", || {
            // SAFETY: signal 0 sends nothing.
            let gone = unsafe { libc::kill(target, 0) } == -1
                && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
            gone.then_some(())
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The environment variables that turn [`detached_launch_helper`] on in a re-executed test binary.
    #[cfg(unix)]
    const HELPER_EXE: &str = "ENGRAM_TEST_DETACHED_LAUNCH_EXE";
    #[cfg(unix)]
    const HELPER_PIPE: &str = "ENGRAM_TEST_DETACHED_LAUNCH_PIPE";

    /// The launcher half of the two tests below, run in a child process (this test binary re-executed) so the launcher can end
    ///   while the launched child lives on — a no-op unless [`HELPER_EXE`] names the exe to launch. With [`HELPER_PIPE`] set it
    ///   first opens a pipe **without** close-on-exec, launches, closes its own write end and expects end-of-file on the read end:
    ///   the launched child must not have inherited the write end.
    #[cfg(unix)]
    #[test]
    #[ignore = "launcher half of the detached-launch tests — they run it in a child process"]
    fn detached_launch_helper() {
        use std::os::fd::{FromRawFd, OwnedFd};
        let Some(exe) = std::env::var_os(HELPER_EXE) else {
            return;
        };
        let pipe = std::env::var_os(HELPER_PIPE).map(|_| {
            let mut fds = [0 as libc::c_int; 2];
            // SAFETY: `fds` holds two descriptors for `pipe` to fill; no flags, so neither end is close-on-exec.
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0, "pipe");
            // SAFETY: both descriptors were just opened and nothing else owns them.
            unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
        });
        crate::testing::wait_until("the launch", || {
            match spawn_outside_job(Path::new(&exe), false) {
                Ok(_) => Some(()),
                // The exe was just written by the outer test — see the same arm in the session test above.
                Err(DetachedSpawnError::Io(e)) if e.raw_os_error() == Some(libc::ETXTBSY) => None,
                Err(e) => panic!("launch: {e:?}"),
            }
        });
        let Some((read_end, write_end)) = pipe else {
            return;
        };
        drop(write_end);
        let (tell, heard) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::Read;
            let mut byte = [0u8; 1];
            let _ = tell.send(std::fs::File::from(read_end).read(&mut byte));
        });
        match heard.recv_timeout(std::time::Duration::from_secs(10)) {
            Ok(Ok(0)) => {}
            other => panic!(
                "the pipe's write end stayed open — the launched child inherited it: {other:?}"
            ),
        }
    }

    /// Runs [`detached_launch_helper`] in a re-executed copy of this test binary; `true` = it passed.
    #[cfg(unix)]
    fn run_launcher(exe: &Path, pipe: bool) -> bool {
        let mut launcher = Command::new(std::env::current_exe().expect("this test binary"));
        launcher
            .args([
                "spawn::tests::detached_launch_helper",
                "--exact",
                "--ignored",
                "--test-threads=1",
            ])
            .env(HELPER_EXE, exe)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        if pipe {
            launcher.env(HELPER_PIPE, "1");
        } else {
            launcher.env_remove(HELPER_PIPE);
        }
        launcher.status().expect("run the launcher").success()
    }

    /// A script that writes its pid to `pid` beside itself (its working folder) and then sleeps.
    #[cfg(unix)]
    fn pid_writing_sleeper(dir: &Path) -> std::path::PathBuf {
        script(
            dir,
            "sleeper.sh",
            "echo $$ > pid.tmp && mv pid.tmp pid\nexec sleep 30",
            0o755,
        )
    }

    /// The launched child's pid and, read right after it, its start time — `None` when it could not be read.
    #[cfg(unix)]
    fn read_identity(dir: &Path) -> (u32, Option<u64>) {
        let pid = crate::testing::wait_until("the child's pid file", || {
            std::fs::read_to_string(dir.join("pid"))
                .ok()?
                .trim()
                .parse()
                .ok()
        });
        (pid, crate::process::process_creation_time(pid))
    }

    /// Ends the launched child only through its identity and waits (bounded) until it is gone — a zombie counts as gone. Without a
    ///   start time nothing is signalled: the number may be someone else's, and the child's `sleep` ends on its own.
    #[cfg(unix)]
    fn end_launched(pid: u32, start: Option<u64>) {
        use crate::process::{presence, terminate_if_same, Presence};
        let Some(start) = start else {
            return;
        };
        if matches!(terminate_if_same(pid, start), Ok(true)) {
            crate::testing::wait_until("the launched child to end", || {
                (presence(pid, start) == Presence::Gone).then_some(())
            });
        }
    }

    /// ADR-0445: the launch returns the child's own pid and start time.
    #[cfg(unix)]
    #[test]
    fn a_detached_launch_returns_the_childs_pid_and_start_time() {
        let dir = scratch_dir("identity");
        let exe = pid_writing_sleeper(&dir);
        let launched = crate::testing::wait_until("the launch", || {
            match spawn_outside_job(&exe, false) {
                Ok(identity) => Some(identity),
                // The exe was just written — see the same arm in the session test above.
                Err(DetachedSpawnError::Io(e)) if e.raw_os_error() == Some(libc::ETXTBSY) => None,
                Err(e) => panic!("launch: {e:?}"),
            }
        });
        let (pid, start) = read_identity(&dir);
        end_launched(pid, start);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(start.is_some(), "the child's start time could not be read");
        assert_eq!(
            launched,
            start.map(|start_time| crate::process::ProcessIdentity { pid, start_time })
        );
    }

    /// ADR-0430 (R2): the launched daemon outlives the process that launched it.
    #[cfg(unix)]
    #[test]
    fn a_detached_child_outlives_the_process_that_launched_it() {
        use crate::process::{presence, Presence};
        let dir = scratch_dir("outlives");
        let exe = pid_writing_sleeper(&dir);
        let launched = run_launcher(&exe, false);
        let (pid, start) = read_identity(&dir);
        let after = start.map(|start| presence(pid, start));
        end_launched(pid, start);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(launched, "the launcher failed");
        assert_eq!(
            after,
            Some(Presence::Alive),
            "the launched child did not outlive its launcher"
        );
    }

    /// ADR-0430: descriptors this process left open without close-on-exec do not reach the launched child.
    #[cfg(unix)]
    #[test]
    fn a_detached_child_does_not_inherit_a_descriptor_left_without_close_on_exec() {
        let dir = scratch_dir("cloexec");
        let exe = pid_writing_sleeper(&dir);
        let passed = run_launcher(&exe, true);
        let (pid, start) = read_identity(&dir);
        end_launched(pid, start);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            passed,
            "the launcher saw the pipe stay open (or failed to launch)"
        );
    }

    /// A file that cannot be executed is a launch failure, not a silent success — the exec error still reaches the parent.
    #[cfg(unix)]
    #[test]
    fn a_detached_launch_of_a_non_executable_file_fails() {
        let dir = scratch_dir("not-executable");
        let exe = script(&dir, "plain.sh", "exit 0", 0o644);
        let launched = spawn_outside_job(&exe, false);
        let _ = std::fs::remove_dir_all(&dir);
        match launched {
            Err(DetachedSpawnError::Io(e)) => {
                assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e:?}")
            }
            other => panic!("a non-executable file launched: {other:?}"),
        }
    }

    /// ADR-0430: a child prepared for a group leads a process group of its own (what a unix group owner adopts).
    #[cfg(unix)]
    #[test]
    fn a_child_prepared_for_a_group_leads_its_own_process_group() {
        let mut cmd = Command::new("sleep");
        cmd.arg("30");
        prepare_group_member(&mut cmd);
        let mut child = cmd.spawn().expect("spawn sleep");
        // SAFETY: `getpgid` only reads the pid of a child we hold unreaped.
        let group = unsafe { libc::getpgid(child.id() as libc::pid_t) };
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(group, child.id() as libc::pid_t);
    }

    /// Only two "missing" cases — neither the unknown branches (`Unknown`, `Busy`, `NoThread`) nor "nothing to decide" fold into "missing".
    #[test]
    fn only_a_not_found_exit_or_a_missing_target_is_missing() {
        use MissingProgramVerdict::{Looked, NotFoundExitCode, NotJudged};
        assert!(NotFoundExitCode.is_missing());
        assert!(Looked(TargetLookup::Missing).is_missing());
        for verdict in [
            NotJudged,
            Looked(TargetLookup::Found),
            Looked(TargetLookup::Unknown),
            Looked(TargetLookup::Busy),
            Looked(TargetLookup::NoThread("no thread".to_owned())),
        ] {
            assert!(!verdict.is_missing(), "{verdict:?}");
        }
    }

    /// 9009 is "missing" at once; any other failure looks up the target first; success, not-cmd and past-deadline are never "missing".
    #[cfg(windows)]
    #[test]
    fn the_judgment_reads_9009_and_looks_only_after_a_failure() {
        let cwd = std::env::temp_dir();
        let missing = format!("engram-no-such-program-{}", uuid::Uuid::new_v4().simple());
        let check = |target: &str, program: &str| {
            let args = ["/c", target, "--flag"].map(str::to_owned);
            MissingProgramCheck::with_gate(
                program,
                &args,
                &[],
                &[],
                &cwd,
                cmd_lookup::LookupGate::own(),
            )
        };
        let absent = check(&missing, "cmd.exe");
        assert!(absent.judge(Some(9009), far()).is_missing());
        assert!(
            absent.judge(Some(1), far()).is_missing(),
            "missing target + failure"
        );
        assert!(!absent.judge(Some(0), far()).is_missing(), "success");
        assert!(
            !absent.judge(Some(1), Instant::now()).is_missing(),
            "past the deadline it is unknown — not 「missing」"
        );
        let present = check("ping", r"C:\Windows\System32\CMD.EXE");
        assert!(present.judge(Some(9009), far()).is_missing());
        assert!(
            !present.judge(Some(1), far()).is_missing(),
            "a failure of an existing target is the target's own failure"
        );
        let direct = check(&missing, "other.exe");
        assert!(!direct.judge(Some(9009), far()).is_missing(), "not cmd");
        assert!(!direct.judge(Some(1), far()).is_missing());
    }

    /// A child launched suspended comes through awake — it talks, and no suspended thread is left (waking again = failure).
    #[cfg(windows)]
    #[test]
    fn the_suspended_spawn_hands_over_a_running_child() {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/v:on", "/c", "set /p L=& echo got:!L!"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        prepare_tree_root(&mut cmd);
        let mut child = cmd.spawn().expect("launch");
        let tree = TreeRoot::attach(&child).expect("put into the group");
        tree.start(&child).expect("wake");
        assert!(
            crate::group::resume_suspended_process(child.id()).is_err(),
            "a suspended thread remains even after waking"
        );

        let mut stdin = child.stdin.take().expect("stdin pipe");
        stdin.write_all(b"hello\n").expect("write");
        drop(stdin);
        let mut out = String::new();
        child
            .stdout
            .take()
            .expect("stdout pipe")
            .read_to_string(&mut out)
            .expect("read");
        assert_eq!(out.lines().collect::<Vec<_>>(), ["got:hello"]);
        let _ = child.wait();
    }

    /// A descendant that outlives its exited and reaped root is still a member, and ending the rest of the tree ends it.
    #[cfg(windows)]
    #[test]
    fn ending_the_rest_after_the_root_exited_ends_a_surviving_descendant() {
        use crate::testing::wait_until;

        let mut cmd = Command::new("cmd.exe");
        // `start /b` leaves `ping` running in the background (in the group) and lets cmd exit at once.
        cmd.args(["/c", "start", "/b", "ping", "-n", "120", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        prepare_tree_root(&mut cmd);
        let mut child = cmd.spawn().expect("launch");
        let tree = match TreeRoot::attach(&child) {
            Ok(tree) => tree,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("put into the group: {e}");
            }
        };
        tree.start(&child).expect("wake");
        wait_until("the root exits on its own", || {
            child.try_wait().expect("exit status")
        });
        assert!(!tree.members_gone(), "ping outlived its root");
        tree.end_after_exit().expect("end the rest");
        wait_until("the group empties", || tree.members_gone().then_some(()));
    }

    /// ★The whole tree is inside the group★ — cmd and its child `ping` are members; launched suspended, put in, then woken, so a
    ///   grandchild launched right away is not left out. Before cutting it is not "all ended" and only after cutting does the
    ///   group empty and `ping` end — an unreadable or undercounted member count would make "all ended" stand early and the caller stop
    ///   waiting early.
    #[cfg(windows)]
    #[test]
    fn the_tree_holds_every_member_until_it_is_killed() {
        use crate::testing::{is_ping, wait_until};

        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/v:on", "/c", "ping -n 120 127.0.0.1 > NUL"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        prepare_tree_root(&mut cmd);
        let mut child = cmd.spawn().expect("launch");
        let tree = match TreeRoot::attach(&child) {
            Ok(tree) => tree,
            Err(e) => {
                // Reaps the child left suspended outside the group and fails.
                let _ = child.kill();
                let _ = child.wait();
                panic!("put into the group: {e}");
            }
        };
        tree.start(&child).expect("wake");

        let members = tree.group.downgrade().expect("the group's weak handle");
        // See the ending by the pinned handle — by number, someone else's process that took over the number would read as "alive".
        let ping = wait_until("ping inside the group", || {
            let pid = members
                .member_pids()
                .ok()?
                .into_iter()
                .find(|&pid| is_ping(pid))?;
            members.pin_member(pid, false).ok()?
        });
        assert_eq!(ping.facts().ppid, child.id(), "not a ping cmd launched");
        assert!(
            members.member_pids().expect("list").contains(&child.id()),
            "cmd is outside the group"
        );
        assert!(
            !ping.exited().expect("check ping is alive"),
            "ping already ended before kill"
        );
        assert!(tree.group.active_processes().expect("member count") >= 2);
        assert!(
            !tree.members_gone(),
            "said everything ended while members are alive"
        );

        tree.kill(&mut child).expect("tree kill");
        wait_until("the group empties", || {
            matches!(tree.group.active_processes(), Ok(0)).then_some(())
        });
        assert!(
            ping.wait_exit(Duration::from_secs(10))
                .expect("wait for ping"),
            "that ping is alive even after the tree kill"
        );
        let _ = child.wait();
        // Every pinned member (cmd's console host too) must exit first, so "all ended" stands a little after ping's exit (ADR-0454).
        wait_until("members_gone after the kill", || {
            tree.members_gone().then_some(())
        });
    }

    /// ★Asking to wake a process that was never suspended fails★ — if launch-suspended is lost, startup shows up as a failure.
    /// Launch `ping` directly without a shell — through a shell only the shell is cut and the grandchild remains (this test has no group).
    #[cfg(windows)]
    #[test]
    fn resuming_a_process_that_was_never_suspended_fails() {
        let mut cmd = Command::new("ping.exe");
        cmd.args(["-n", "30", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console_window(&mut cmd);
        let mut running = cmd.spawn().expect("launch");
        let result = crate::group::resume_suspended_process(running.id());
        let _ = running.kill();
        let _ = running.wait();
        assert!(
            result.is_err(),
            "said it woke a process that was not suspended"
        );
    }

    /// A scripted group for the kill sequence — fixed answers, a record of the calls in order, and pins whose exit the test flips.
    struct ScriptedGroup {
        /// `None` = the listing fails.
        listing: std::cell::RefCell<Option<Vec<u32>>>,
        /// PIDs whose pin fails.
        pin_errors: Vec<u32>,
        /// Count reads in order; `None` = that read fails. The last one repeats.
        counts: std::cell::RefCell<std::collections::VecDeque<Option<ProcessCounts>>>,
        end_fails: bool,
        calls: std::cell::RefCell<Vec<String>>,
        /// Each pin's exit answer, shared with the pins handed out — `None` = the query fails.
        exits: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<u32, Option<bool>>>>,
    }

    struct ScriptedPin {
        pid: u32,
        exits: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<u32, Option<bool>>>>,
    }

    impl MemberPin for ScriptedPin {
        fn exited(&self) -> io::Result<bool> {
            self.exits.borrow()[&self.pid].ok_or_else(|| io::Error::other("scripted wait failure"))
        }
    }

    fn counts(active: u32, total: u32) -> Option<ProcessCounts> {
        Some(ProcessCounts { active, total })
    }

    impl ScriptedGroup {
        /// Lists `pids` (all alive), counts read `counts` in turn, everything else succeeds.
        fn new(pids: &[u32], reads: &[Option<ProcessCounts>]) -> Self {
            Self {
                listing: std::cell::RefCell::new(Some(pids.to_vec())),
                pin_errors: Vec::new(),
                counts: std::cell::RefCell::new(reads.iter().copied().collect()),
                end_fails: false,
                calls: std::cell::RefCell::new(Vec::new()),
                exits: std::rc::Rc::new(std::cell::RefCell::new(
                    pids.iter().map(|&pid| (pid, Some(false))).collect(),
                )),
            }
        }

        fn set_exit(&self, pid: u32, exited: Option<bool>) {
            self.exits.borrow_mut().insert(pid, exited);
        }

        fn set_counts(&self, reads: &[Option<ProcessCounts>]) {
            *self.counts.borrow_mut() = reads.iter().copied().collect();
        }

        fn took_calls(&self) -> Vec<String> {
            std::mem::take(&mut *self.calls.borrow_mut())
        }
    }

    impl TreeGroup for ScriptedGroup {
        type Pin = ScriptedPin;

        fn list_members(&self) -> io::Result<Vec<u32>> {
            self.calls.borrow_mut().push("list".to_owned());
            self.listing
                .borrow()
                .clone()
                .ok_or_else(|| io::Error::other("scripted listing failure"))
        }

        fn pin(&self, pid: u32) -> io::Result<Option<ScriptedPin>> {
            self.calls.borrow_mut().push(format!("pin {pid}"));
            if self.pin_errors.contains(&pid) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            Ok(Some(ScriptedPin {
                pid,
                exits: std::rc::Rc::clone(&self.exits),
            }))
        }

        fn end_members(&self, exit_code: u32) -> io::Result<()> {
            self.calls.borrow_mut().push(format!("end {exit_code}"));
            if self.end_fails {
                Err(io::Error::other("scripted ending failure"))
            } else {
                Ok(())
            }
        }

        fn counts(&self) -> io::Result<ProcessCounts> {
            self.calls.borrow_mut().push("counts".to_owned());
            let mut reads = self.counts.borrow_mut();
            let read = if reads.len() > 1 {
                reads.pop_front()
            } else {
                reads.front().copied()
            };
            read.flatten()
                .ok_or_else(|| io::Error::other("scripted count failure"))
        }
    }

    /// ADR-0454: exit stands only on complete coverage, every pin exited and a zero count; a failed count read leaves it to the pins.
    #[test]
    fn exit_is_proven_only_by_complete_coverage_exited_pins_and_a_zero_count() {
        fn failed<T>() -> io::Result<T> {
            Err(io::Error::other("failed"))
        }
        assert!(
            !exit_proven(false, [Ok(true)], Ok(0)),
            "incomplete coverage"
        );
        assert!(
            !exit_proven(true, [Ok(true), Ok(false)], Ok(0)),
            "a pin not exited"
        );
        assert!(
            !exit_proven(true, [Ok(true), failed()], Ok(0)),
            "a pin whose query failed"
        );
        assert!(!exit_proven(true, [Ok(true)], Ok(1)), "a count above 0");
        assert!(
            exit_proven(true, [Ok(true), Ok(true)], Ok(0)),
            "all exited, count 0"
        );
        assert!(exit_proven(true, [], Ok(0)), "no pins, count 0");
        assert!(!exit_proven(true, [], Ok(2)), "no pins, count above 0");
        assert!(
            exit_proven(true, [Ok(true)], failed()),
            "count failed, all exited"
        );
        assert!(
            !exit_proven(false, [Ok(true)], failed()),
            "count failed, incomplete coverage"
        );
    }

    /// The sequence is count → list → pin each → end → count, and a pinned member keeps the tree "not gone" past a zero count.
    #[test]
    fn a_kill_pins_every_listed_member_before_ending_the_group() {
        let group = ScriptedGroup::new(&[7, 8], &[counts(2, 2), counts(0, 2)]);
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("the ending");
        assert_eq!(
            group.took_calls(),
            ["counts", "list", "pin 7", "pin 8", "end 1", "counts"]
        );
        assert!(state.coverage_complete);
        assert_eq!(state.late, LateMember::NotSeen);
        assert!(
            !group_exited(&group, &state),
            "gone on a zero count while pins are alive"
        );
        group.set_exit(7, Some(true));
        assert!(!group_exited(&group, &state), "gone with one pin alive");
        group.set_exit(8, Some(true));
        assert!(group_exited(&group, &state));
    }

    /// ADR-0454: the owner's confirmation passes the ending's exit code on, waits for the pins past a zero count, and does not
    ///   confirm while a member cannot be pinned.
    #[test]
    fn the_owner_confirmation_stands_on_the_pins_and_waits_while_a_member_cannot_be_pinned() {
        let group = ScriptedGroup::new(&[7], &[counts(1, 1), counts(0, 1)]);
        let mut state = KillState::new();
        kill_group(&group, &mut state, 9).expect("the ending");
        assert!(group.took_calls().contains(&"end 9".to_owned()));
        assert!(
            !confirm_exit(&group, &mut state),
            "confirmed on a zero count while the pin is alive"
        );
        group.set_exit(7, Some(true));
        assert!(confirm_exit(&group, &mut state));

        let mut unpinned = ScriptedGroup::new(&[7], &[counts(1, 1), counts(0, 1)]);
        unpinned.pin_errors = vec![7];
        let mut state = KillState::new();
        kill_group(&unpinned, &mut state, 1).expect("the ending");
        unpinned.set_exit(7, Some(true));
        assert!(
            !confirm_exit(&unpinned, &mut state),
            "confirmed with a member never pinned"
        );
        assert!(!state.coverage_complete);
    }

    /// ADR-0454: after a kill whose listing failed, the owner's check lists and pins again — a listing that still fails, or a
    ///   pin that fails, keeps nothing and confirms nothing; one that pins every member makes coverage complete, and exit then
    ///   stands on those pins.
    #[test]
    fn the_owner_check_restores_coverage_once_a_listing_pins_every_member() {
        let mut group = ScriptedGroup::new(&[5, 6], &[counts(2, 2), counts(0, 2)]);
        *group.listing.borrow_mut() = None;
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("the ending");
        assert!(!state.coverage_complete);
        assert!(!confirm_exit(&group, &mut state), "the listing still fails");
        assert_eq!(state.pinned(), 0);

        *group.listing.borrow_mut() = Some(vec![5, 6]);
        group.pin_errors = vec![6];
        assert!(!confirm_exit(&group, &mut state), "a member is not pinned");
        assert_eq!(state.pinned(), 0, "a check that fell short kept its pins");
        assert!(!state.coverage_complete);

        group.pin_errors = Vec::new();
        assert!(
            !confirm_exit(&group, &mut state),
            "confirmed while the members are alive"
        );
        assert!(
            state.coverage_complete,
            "a complete listing did not restore coverage"
        );
        assert_eq!(state.pinned(), 2);
        group.set_exit(5, Some(true));
        assert!(
            !confirm_exit(&group, &mut state),
            "confirmed with one member alive"
        );
        group.set_exit(6, Some(true));
        assert!(confirm_exit(&group, &mut state));
    }

    /// ADR-0454 (D2a): a failed listing still ends the group, and exit then stays unproven.
    #[test]
    fn a_failed_listing_still_ends_the_group_and_leaves_exit_unproven() {
        let group = ScriptedGroup::new(&[], &[counts(1, 1), counts(0, 1)]);
        *group.listing.borrow_mut() = None;
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("the ending");
        assert_eq!(group.took_calls(), ["counts", "list", "end 1", "counts"]);
        assert!(!state.coverage_complete);
        assert!(
            !group_exited(&group, &state),
            "gone without knowing the members"
        );
    }

    /// ADR-0454 (D2a): a failed pin still ends the group (the other members are pinned), and exit then stays unproven.
    #[test]
    fn a_failed_pin_still_ends_the_group_and_leaves_exit_unproven() {
        let mut group = ScriptedGroup::new(&[7, 8], &[counts(2, 2), counts(0, 2)]);
        group.pin_errors = vec![7];
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("the ending");
        assert_eq!(
            group.took_calls(),
            ["counts", "list", "pin 7", "pin 8", "end 1", "counts"]
        );
        assert!(!state.coverage_complete);
        assert_eq!(
            state.pins.iter().map(|pin| pin.pid).collect::<Vec<_>>(),
            [8]
        );
        group.set_exit(8, Some(true));
        assert!(
            !group_exited(&group, &state),
            "gone with a known member unpinned"
        );
    }

    /// Pins outlive a later kill whose listing is empty — exit waits for the first kill's member and stands once it exits.
    #[test]
    fn a_later_kill_keeps_the_earlier_pins() {
        let group = ScriptedGroup::new(&[5], &[counts(1, 1), counts(0, 1)]);
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("first ending");
        *group.listing.borrow_mut() = Some(Vec::new());
        group.set_counts(&[counts(0, 1), counts(0, 1)]);
        kill_group(&group, &mut state, 1).expect("second ending");
        assert!(state.coverage_complete);
        assert!(
            !group_exited(&group, &state),
            "the second kill dropped the first one's pin"
        );
        group.set_exit(5, Some(true));
        assert!(group_exited(&group, &state));
    }

    /// ADR-0454 (D2a): incomplete coverage is sticky — a later kill that lists and pins fine does not make exit provable again.
    #[test]
    fn incomplete_coverage_stays_after_a_later_complete_kill() {
        let group = ScriptedGroup::new(&[5], &[counts(1, 1), counts(1, 1)]);
        *group.listing.borrow_mut() = None;
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("first ending");
        assert!(!state.coverage_complete);
        *group.listing.borrow_mut() = Some(vec![5]);
        group.set_counts(&[counts(1, 1), counts(0, 1)]);
        kill_group(&group, &mut state, 1).expect("second ending");
        assert_eq!(
            state.pins.iter().map(|pin| pin.pid).collect::<Vec<_>>(),
            [5],
            "the second kill did not pin its listed member"
        );
        assert!(
            !state.coverage_complete,
            "the second kill restored coverage"
        );
        group.set_exit(5, Some(true));
        assert!(
            !group_exited(&group, &state),
            "gone after a kill whose members were not known"
        );
    }

    /// A failed count read in the check leaves exit to the pins; a pin whose wait query fails counts as alive.
    #[test]
    fn a_failed_count_read_leaves_exit_to_the_pins() {
        let group = ScriptedGroup::new(&[5], &[counts(1, 1), counts(0, 1)]);
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("the ending");
        group.set_counts(&[None]);
        assert!(!group_exited(&group, &state), "gone with the pin alive");
        group.set_exit(5, None);
        assert!(
            !group_exited(&group, &state),
            "gone with the pin's query failing"
        );
        group.set_exit(5, Some(true));
        assert!(group_exited(&group, &state));
    }

    /// ADR-0454 (D4): total growth across the kill reports a possible late member and does not hold exit back.
    #[test]
    fn total_growth_across_a_kill_reports_a_possible_late_member() {
        let group = ScriptedGroup::new(&[5], &[counts(1, 1), counts(0, 2)]);
        let mut state = KillState::new();
        kill_group(&group, &mut state, 1).expect("the ending");
        assert_eq!(state.late, LateMember::Possible);
        assert!(state.coverage_complete);
        group.set_exit(5, Some(true));
        assert!(group_exited(&group, &state), "growth alone held exit back");
    }

    /// ADR-0454 (D4): a failed accounting read reports `Unknown` and changes neither the kill's result nor the coverage.
    #[test]
    fn a_failed_accounting_read_reports_an_unknown_late_member() {
        let group = ScriptedGroup::new(&[5], &[None, counts(0, 1)]);
        let mut state = KillState::new();
        assert!(kill_group(&group, &mut state, 1).is_ok());
        assert_eq!(state.late, LateMember::Unknown);
        assert!(state.coverage_complete);

        let mut failing = ScriptedGroup::new(&[5], &[counts(1, 1), None]);
        failing.end_fails = true;
        let mut state = KillState::new();
        assert!(
            kill_group(&failing, &mut state, 1).is_err(),
            "the ending's error was lost"
        );
        assert_eq!(state.late, LateMember::Unknown);
        assert!(state.coverage_complete);
    }

    /// The environment variable that turns [`slow_exit_parent`] and [`slow_exit_helper`] on — the path of the file the helper writes
    ///   its pid to once its memory is touched.
    #[cfg(windows)]
    const SLOW_EXIT_READY: &str = "ENGRAM_TEST_SLOW_EXIT_READY";

    /// The root of the test below (this test binary re-executed) — a no-op unless [`SLOW_EXIT_READY`] is set. It launches
    ///   [`slow_exit_helper`] as its own child, so the helper is a grandchild without a shell in between: `cmd /c` would split a test
    ///   binary path that contains spaces. The helper shares this root's stderr and runs `--nocapture`, so its panic reaches it.
    #[cfg(windows)]
    #[test]
    #[ignore = "root of members_gone_waits_for_a_slow_exiting_member — it runs this in a child process"]
    fn slow_exit_parent() {
        if std::env::var_os(SLOW_EXIT_READY).is_none() {
            return;
        }
        let exe = std::env::current_exe().expect("this test binary");
        let _helper = Command::new(exe)
            .args([
                "spawn::tests::slow_exit_helper",
                "--exact",
                "--ignored",
                "--test-threads=1",
                "--nocapture",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .expect("launch the slow-exiting helper");
        std::thread::sleep(Duration::from_secs(60));
    }

    /// The slow-to-exit member of the test below, launched by [`slow_exit_parent`] — a no-op unless [`SLOW_EXIT_READY`] is set.
    ///   It touches 1 GiB, so tearing down its address space after the kill takes tens of ms (measured,
    ///   S54 diagnosis) — long after the group's count reads 0.
    #[cfg(windows)]
    #[test]
    #[ignore = "slow-exiting member of members_gone_waits_for_a_slow_exiting_member — it runs this in a child process"]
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
        std::thread::sleep(Duration::from_secs(60));
    }

    /// Removes the folder it names when dropped — on a panic too.
    #[cfg(windows)]
    struct RemoveOnDrop(std::path::PathBuf);

    #[cfg(windows)]
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// ADR-0454: `members_gone` turns true only after a slow-to-exit member's own handle has signalled. The pass direction is
    ///   deterministic; the count-only check failed this with high probability (10/10 measured), not with certainty. The root and
    ///   the helper write to this test's stderr (`--nocapture`), so a failed launch shows its cause beside the ready timeout.
    #[cfg(windows)]
    #[test]
    fn members_gone_waits_for_a_slow_exiting_member() {
        use crate::testing::wait_until;

        let path = std::env::temp_dir().join(format!(
            "engram-platform-slow-exit-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir(&path).expect("test folder");
        // Armed only once this test made the folder, and declared before the tree and the child, so it is dropped after them.
        let dir = RemoveOnDrop(path);
        let ready = dir.0.join("ready");
        let mut cmd = Command::new(std::env::current_exe().expect("this test binary"));
        cmd.args([
            "spawn::tests::slow_exit_parent",
            "--exact",
            "--ignored",
            "--test-threads=1",
            "--nocapture",
        ])
        .env(SLOW_EXIT_READY, &ready)
        .stdin(Stdio::null())
        .stdout(Stdio::null());
        prepare_tree_root(&mut cmd);
        let mut child = cmd.spawn().expect("launch");
        let tree = match TreeRoot::attach(&child) {
            Ok(tree) => tree,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("put into the group: {e}");
            }
        };
        tree.start(&child).expect("wake");
        let helper: u32 = wait_until("the helper's ready file", || {
            std::fs::read_to_string(&ready).ok()?.trim().parse().ok()
        });
        let held = tree
            .group
            .downgrade()
            .expect("the group's weak handle")
            .pin_member(helper, false)
            .expect("pin the helper")
            .expect("the helper is a live member");

        tree.kill(&mut child).expect("tree kill");
        // Polled without sleeping, so the window between the count reaching 0 and the helper's exit is not stepped over.
        let until = Instant::now() + Duration::from_secs(10);
        while !tree.members_gone() {
            assert!(Instant::now() < until, "the tree did not end within 10 s");
            std::thread::yield_now();
        }
        let exited = held.exited().expect("wait query on the helper");
        let _ = child.wait();
        drop(tree);
        assert!(exited, "members_gone said true while the helper was alive");
    }
}

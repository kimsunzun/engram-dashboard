//! The OS layer for processes tied into one group — the strong owner [`GroupOwner`], the weak handle [`GroupRef`], and the concrete types
//!   the handle hands out (pinned member [`PinnedMember`], join-notification port
//! [`BirthPort`], value [`MemberFacts`], [`PortOutcome`], [`MemberOutcome`]). On Windows it is a Job Object (the private `windows` part;
//!   this module moves that type into its own public types); on unix [`GroupOwner`] is the child's own process group (ADR-0430) and
//!   the weak handle, member pins and birth watching are placeholders that answer like a group whose owner is gone.
//!
//! It does not know what to end (ADR-0266 decision 3) — choosing or backing off belongs to the caller's adapter; here it only asks the OS
//!   whether a number is a group member, pins it, reads facts through that handle and ends it.
//! The exit code when ending is supplied by the caller (ADR-0275 decision 12). No trait objects in the public API — a test fake is the
//!   caller's small trait implemented on this concrete type (ADR-0266 decision 5).
//!
//! ★No logging, and no lock in the calls a caller makes holding its own★ — [`PinnedMember::terminate_raw`], [`PinnedMember::classify`]
//!   and [`GroupRef::is_gone`] are called by the caller holding a lock, and the OS calls in that lock are bundled into a single
//! terminate (ADR-0262 decision 8). The one lock here is the Windows owner's kill state, a leaf taken only inside
//!   [`GroupOwner::terminate`], [`GroupOwner::confirm_gone`] and [`LeaderExitSweep::end_rest`] (ADR-0454). Do not let this crate's `tracing` allowance (ADR-0266
//!   decision 9) spread into this module.
// ADR-0262, ADR-0266, ADR-0275

use std::io;
#[cfg(unix)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(unix)]
use std::sync::OnceLock;
#[cfg(windows)]
use std::sync::{Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub(crate) use self::windows::resume_suspended_process;
// `process::launched_identity` reads a launched pid's image and creation time through one handle (ADR-0445).
#[cfg(all(windows, any(test, feature = "test-support")))]
pub(crate) use self::windows::signaled_within;
#[cfg(windows)]
pub(crate) use self::windows::{creation_time, image_path};

/// The `Err` kind [`GroupRef::watch_births`] and [`GroupRef::unwatch_births`] return when the owner is already gone and there is no group
///   — not an OS failure, so kept separate; OS failures in creating, attaching or
/// detaching the port are `Other` (but a `start` that returns this kind cannot be told apart).
pub const GROUP_GONE: io::ErrorKind = io::ErrorKind::NotConnected;

/// Whether killing the process that owns groups also ends their members.
///
/// `true` on Windows: the owner's exit — graceful or killed — closes each Job handle and `KILL_ON_JOB_CLOSE` ends the members (pinned
/// by the daemon's ignored real-process test `ignored_daemon_kill_cleans_pty_child`). `false` elsewhere: a unix group is signalled by
/// its owner's drop, which a killed process never runs — what happens to the members then is not verified, so a caller does not count
/// on it.
// ADR-0266 · ADR-0445
pub const OWNER_KILL_ENDS_MEMBERS: bool = cfg!(windows);

/// The strong owner of a group — while alive the group exists. Dropping it on Windows closes the Job handle and the OS ends the remaining
///   members (`KILL_ON_JOB_CLOSE`), unless [`GroupRef::outlive_owner`] let them go — if a [`GroupRef`] or a [`LeaderExitSweep`] is mid-call the handle closes when that call ends.
/// ★Not `Clone`★ — the type enforces only "one strong owner per group"; who that owner is (launch path, tree handle) is kept by the
///   arrangement (ADR-0275 decision 11). Outward it hands out only weak handles ([`Self::downgrade`], [`Self::after_leader_exit`]).
/// Unix = the process group the first adopted child leads; it records that group's id and the leader's start time, nothing more
///   (fail-closed). [`Self::terminate`] and a drop that comes before any `terminate` send `SIGKILL` to that group, but only while it
///   provably is still ours (the [`Self::terminate`] doc). Descendants that leave the group themselves (`setsid`, `setpgid`, job-control
///   background jobs of an interactive shell) are not reached — a Job would hold them. `active_processes` and `process_counts` are
///   `Unsupported` and `downgrade` `None` there.
// ADR-0266, ADR-0275, ADR-0430
pub struct GroupOwner {
    #[cfg(windows)]
    job: Arc<windows::JobObjectHandle>,
    /// What [`Self::terminate`] and the sweeps ([`LeaderExitSweep::end_rest`]) listed and pinned before each ending —
    ///   [`Self::confirm_gone`] proves exit by these pins.
    // ADR-0454
    #[cfg(windows)]
    kills: Arc<Mutex<crate::spawn::KillState<PinnedMember>>>,
    #[cfg(unix)]
    leader: OnceLock<Leader>,
    /// Set once the group has been ended — by `terminate`, the drop or a successful [`LeaderExitSweep::end_rest`]; shared with the
    ///   sweeps so whichever comes later sends nothing (a late one must not signal a group number that may have been reused).
    #[cfg(unix)]
    ended: Arc<AtomicBool>,
}

/// The group a unix [`GroupOwner`] recorded at its first adoption — the leader's pid, which is the group's id, and its start time
///   (scale of [`crate::process::process_creation_time`]).
#[cfg(unix)]
#[derive(Debug, Clone, Copy)]
struct Leader {
    pgid: libc::pid_t,
    start: u64,
}

impl GroupOwner {
    /// Windows = creates an anonymous Job with `KILL_ON_JOB_CLOSE`. `Err` = an OS failure in creating or configuring it.
    pub fn new() -> io::Result<Self> {
        #[cfg(windows)]
        {
            Ok(Self {
                job: Arc::new(windows::JobObjectHandle::new()?),
                kills: Arc::new(Mutex::new(crate::spawn::KillState::new())),
            })
        }
        #[cfg(unix)]
        {
            Ok(Self {
                leader: OnceLock::new(),
                ended: Arc::new(AtomicBool::new(false)),
            })
        }
    }

    /// Puts the process with that number into the group. ★Putting it in after launching leaves children launched before as outside the
    ///   group★ — close it by launching suspended, putting in, then waking ([`crate::spawn::prepare_tree_root`], [`crate::spawn::TreeRoot`]).
    /// Unix: a child cannot change group once it has exec'd, so nothing is moved — the first `adopt` is `Ok` only if `pid` leads its own
    ///   process group (launch it with [`crate::spawn::prepare_group_member`], or through a pseudo-terminal, which makes it a session
    ///   leader) and its start time reads; later ones only if `pid` is in that group. ★Pass a pid you hold unreaped★ (a std `Child`
    ///   not yet waited) — a reaped number may already be someone else's, and this cannot check it. `Err` records nothing.
    // ADR-0430
    pub fn adopt(&self, pid: u32) -> io::Result<()> {
        #[cfg(windows)]
        {
            self.job.assign(pid)
        }
        #[cfg(unix)]
        {
            adopt_leader(&self.leader, pid)
        }
    }

    /// Ends all members with `exit_code` — it only starts the ending and returns. A member has ended only once a wait on a handle
    ///   pinned to it says so ([`PinnedMember::exited`]); the group's count reaches 0 before the members exit (ADR-0454).
    /// Windows: first lists the members once and pins each (kept until the owner drops; a later call adds its own) for
    ///   [`Self::confirm_gone`]; the ending runs whatever the listing and pinning answered, and `Err` is the ending's.
    /// Unix: `SIGKILL` to the recorded group (signals carry no exit code; `exit_code` is unused); nothing recorded, or the group
    ///   already ended (an earlier `terminate` or a successful [`LeaderExitSweep::end_rest`]) = `Ok` without any system call. It never signals group 1 or this process's own group, and checks the leader's number first: nobody holds it
    ///   (the usual case after the caller reaped the leader) → signal, since a number in use as a live group's id is never handed to
    ///   a new process, so a group with that id is still ours; a holder (a zombie too) with another start time → nothing to end (the
    ///   group emptied and the number was reused); a holder whose start time cannot be read → `Err`, not signalled (ADR-0257); the
    ///   leader itself → signal. `ESRCH` from the signal (the group emptied meanwhile) is `Ok`. Accepted gaps: the window between this
    ///   check and the signal, and a number reused by a new group whose creator also exited already (needs pid wraparound within it).
    // ADR-0001, ADR-0430
    pub fn terminate(&self, exit_code: u32) -> io::Result<()> {
        #[cfg(windows)]
        {
            crate::spawn::kill_group(self, &mut self.lock_kills(), exit_code)
        }
        #[cfg(unix)]
        {
            let _ = exit_code;
            if self.ended.swap(true, Ordering::AcqRel) {
                return Ok(());
            }
            kill_recorded(self.leader.get())
        }
    }

    /// Number of processes in the group that have not yet ended — a hint, not proof that they have exited (ADR-0454). Outside
    ///   Windows = `Unsupported` (no member count there — ADR-0430).
    pub fn active_processes(&self) -> io::Result<u32> {
        self.process_counts().map(|counts| counts.active)
    }

    /// The group's process counts from one OS query — hints, not proof that members have exited (ADR-0454). Outside Windows =
    ///   `Unsupported` (ADR-0430).
    pub(crate) fn process_counts(&self) -> io::Result<ProcessCounts> {
        #[cfg(windows)]
        {
            let counts = self.job.process_counts()?;
            Ok(ProcessCounts {
                active: counts.active,
                total: counts.total,
            })
        }
        #[cfg(not(windows))]
        {
            Err(no_group_here())
        }
    }

    /// What ends the rest of the group once its leader has exited (unix: and been reaped) — handed to whoever watches that exit (the
    ///   pseudo-terminal path's watcher). Take it after [`Self::adopt`]; it does not hold the group (unix: only what adoption
    ///   recorded, Windows: weak handles).
    // ADR-0434
    pub fn after_leader_exit(&self) -> LeaderExitSweep {
        LeaderExitSweep {
            #[cfg(windows)]
            job: Arc::downgrade(&self.job),
            #[cfg(windows)]
            kills: Arc::downgrade(&self.kills),
            #[cfg(unix)]
            leader: self.leader.get().copied(),
            #[cfg(unix)]
            ended: Arc::clone(&self.ended),
        }
    }

    /// Whether the group is confirmed gone after a [`Self::terminate`] that returned `Ok` — what a caller waits for before it
    ///   starts a successor on the same work. Windows: every member [`Self::terminate`] pinned has exited and the Job's count is 0
    ///   (the Job holds every descendant, so `root_reaped` and `cli` are not read; before any ending the count alone decides);
    ///   after a terminate that could not list or pin every member, `false` until a listing here pins every member again
    ///   (`crate::spawn::confirm_exit`). Unix: the group was ended, the
    ///   caller reaped the leader (`root_reaped`) and the pinned CLI, when one is given, has exited; a descendant that left the group
    ///   is not seen (ADR-0430). `Err` = the OS could not answer, which the caller reads as not confirmed.
    // ADR-0430
    // ADR-0454: exit is proven by the pinned handles, never by the count alone.
    pub fn confirm_gone(&self, root_reaped: bool, cli: Option<&PinnedMember>) -> io::Result<bool> {
        #[cfg(windows)]
        {
            let _ = (root_reaped, cli);
            Ok(crate::spawn::confirm_exit(self, &mut self.lock_kills()))
        }
        #[cfg(unix)]
        {
            if !self.ended.load(Ordering::Acquire) || !root_reaped {
                return Ok(false);
            }
            match cli {
                Some(cli) => cli.exited(),
                None => Ok(true),
            }
        }
    }

    /// Ends all members with `exit_code` without listing or pinning them — for a caller that pins on its own ([`crate::spawn::TreeRoot`]).
    // ADR-0454
    #[cfg(windows)]
    pub(crate) fn end_members_unpinned(&self, exit_code: u32) -> io::Result<()> {
        self.job.terminate(exit_code)
    }

    /// The kill state — pins are only added, so a lock a panic poisoned is used as is.
    #[cfg(windows)]
    fn lock_kills(&self) -> MutexGuard<'_, crate::spawn::KillState<PinnedMember>> {
        self.kills.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A weak handle that does not hold the group. `None` = this OS hands out no weak handle (outside Windows — a placeholder there,
    ///   ADR-0430).
    pub fn downgrade(&self) -> Option<GroupRef> {
        #[cfg(windows)]
        {
            Some(GroupRef {
                job: Arc::downgrade(&self.job),
            })
        }
        #[cfg(not(windows))]
        {
            None
        }
    }
}

/// Like a Job closing on Windows: a group whose owner goes without [`GroupOwner::terminate`] is ended — an agent that exits on
///   its own, a launch that fails after adoption. Same guard as `terminate`; a failure has nowhere to go (no logging in this module).
// ADR-0430
#[cfg(unix)]
impl Drop for GroupOwner {
    fn drop(&mut self) {
        if !self.ended.swap(true, Ordering::AcqRel) {
            let _ = kill_recorded(self.leader.get());
        }
    }
}

/// The answer of [`GroupOwner::process_counts`]. `active` = members not yet counted as ended — it reaches 0 before they exit
///   (ADR-0454); `total` = every process ever put in the group, ended ones included, so growth between two reads means a process
///   joined in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProcessCounts {
    pub active: u32,
    pub total: u32,
}

/// Ends the members left in a group after its leader exited ([`GroupOwner::after_leader_exit`]) — unix: and was reaped; Windows: once
///   its exit code was read, it may still be being torn down.
/// Unix: the same guarded `killpg` as [`GroupOwner::terminate`] on the group recorded at adoption — a member that ignores the
///   terminal hang-up (or never gets it) and keeps the pseudo-terminal open would otherwise keep its reader from EOF, so the path never
///   finalizes and the owner that would end it is never dropped. Windows: [`GroupOwner::terminate`]'s ending — a member that keeps
///   writing to the pseudo console can keep its close from returning, so the path never finalizes there either. The Job would end
///   the same members when its owner drops; a process that never joined the Job is reached by neither.
// ADR-0434
#[derive(Debug, Clone)]
pub struct LeaderExitSweep {
    #[cfg(windows)]
    job: Weak<windows::JobObjectHandle>,
    #[cfg(windows)]
    kills: Weak<Mutex<crate::spawn::KillState<PinnedMember>>>,
    #[cfg(unix)]
    leader: Option<Leader>,
    #[cfg(unix)]
    ended: Arc<AtomicBool>,
}

impl LeaderExitSweep {
    /// Unix: `Ok` when nothing was recorded, the group is gone or was signalled, or its owner already ended it (terminated or
    ///   dropped — then nothing is sent); `Err` as [`GroupOwner::terminate`], and the owner stays armed. A successful call disarms
    ///   the owner's later `terminate` and drop; one that races the owner's own end may signal alongside it.
    /// Windows: ends every member with exit code 1, the leader too if it is still being torn down — ★read and keep its exit code
    ///   first★. `Ok` when the owner is gone (the Job ended its members then); it holds the Job only for this call. ★It pins the
    ///   members into the owner's kill state like `terminate`★: ended members leave the list and the count before they exit, so
    ///   after an unpinned ending the owner's next `terminate` would find nobody to pin and [`GroupOwner::confirm_gone`] would
    ///   call the group gone too early.
    // ADR-0430
    // ADR-0454
    pub fn end_rest(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            let (Some(job), Some(kills)) = (self.job.upgrade(), self.kills.upgrade()) else {
                return Ok(());
            };
            GroupOwner { job, kills }.terminate(1)
        }
        #[cfg(unix)]
        {
            if self.ended.load(Ordering::Acquire) {
                return Ok(());
            }
            // Marked only after a successful kill — an owner ending the group at the same instant kills too (a second guarded kill
            //   is harmless), and a failed sweep leaves the owner armed.
            kill_recorded(self.leader.as_ref())?;
            self.ended.store(true, Ordering::Release);
            Ok(())
        }
    }
}

/// [`GroupOwner::adopt`] on unix.
// ADR-0430
#[cfg(unix)]
fn adopt_leader(leader: &OnceLock<Leader>, pid: u32) -> io::Result<()> {
    use crate::process::{not_one_process, probe, signal_target, UnixProbe};
    let target = signal_target(pid).ok_or_else(|| not_one_process(pid))?;
    // SAFETY: `getpgid` only reads a positive pid.
    let pgid = unsafe { libc::getpgid(target) };
    let lookup = (pgid == -1).then(io::Error::last_os_error);
    if let Some(recorded) = leader.get() {
        return if lookup.is_none() && pgid == recorded.pgid {
            Ok(())
        } else {
            Err(outside_group(pid, recorded.pgid, lookup))
        };
    }
    let start = match (lookup.as_ref().and_then(io::Error::raw_os_error), probe(pid)) {
        (None, UnixProbe::Running(start) | UnixProbe::Zombie(start)) if pgid == target => start,
        // macOS answers `ESRCH` for an unreaped zombie; its record (zombies included) still names it — and a child of ours led its
        //   group from exec on, as no later change is possible.
        (Some(libc::ESRCH), UnixProbe::Zombie(start)) => start,
        (_, found) => {
            return Err(io::Error::other(format!(
                "PID {pid} does not lead a process group of its own (group {pgid}, {found:?}, {lookup:?})"
            )))
        }
    };
    let mine = Leader {
        pgid: target,
        start,
    };
    match leader.set(mine) {
        Ok(()) => Ok(()),
        Err(_) if leader.get().is_some_and(|recorded| recorded.pgid == target) => Ok(()),
        Err(_) => Err(outside_group(pid, target, None)),
    }
}

#[cfg(unix)]
fn outside_group(pid: u32, pgid: libc::pid_t, lookup: Option<io::Error>) -> io::Error {
    match lookup {
        Some(e) => io::Error::new(e.kind(), format!("PID {pid}: read its process group: {e}")),
        None => io::Error::other(format!("PID {pid} is not in process group {pgid}")),
    }
}

/// The guarded `killpg` of [`GroupOwner::terminate`] and its drop — the rules are in the `terminate` doc.
// ADR-0430
#[cfg(unix)]
fn kill_recorded(leader: Option<&Leader>) -> io::Result<()> {
    use crate::process::{probe, UnixProbe};
    let Some(leader) = leader else {
        return Ok(());
    };
    // SAFETY: `getpgrp` takes nothing and cannot fail.
    if leader.pgid <= 1 || leader.pgid == unsafe { libc::getpgrp() } {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("process group {} is not one to end", leader.pgid),
        ));
    }
    match probe(leader.pgid as u32) {
        UnixProbe::Gone => {}
        UnixProbe::Running(start) | UnixProbe::Zombie(start) if start == leader.start => {}
        UnixProbe::Running(_) | UnixProbe::Zombie(_) => return Ok(()),
        UnixProbe::Unknown => {
            return Err(io::Error::other(format!(
                "read the start time of process group leader {}",
                leader.pgid
            )))
        }
    }
    // SAFETY: a group id above 1 that is not our own; `killpg` only reads its arguments.
    if unsafe { libc::killpg(leader.pgid, libc::SIGKILL) } == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(libc::ESRCH) {
        Ok(())
    } else {
        Err(e)
    }
}

/// The weak handle of a group — member list, pinning one member (facts, ending), join-notification port, "is it gone". ★Holds the group
///   weakly★ — strongly would leave the Job handle unclosed after the owner is gone, delaying
/// `KILL_ON_JOB_CLOSE`. It upgrades only for each call ([`Self::is_gone`] does not even upgrade); the longest window is while
///   [`Self::watch_births`] calls `start` (so `start` must not block). If the owner is gone: empty list, nothing pinnable,
/// port [`GROUP_GONE`]. Pinned members and ports it hands out do not hold the group. Outside Windows it answers like a handle whose owner
///   is gone — only the port's `Err` kind is `Unsupported`.
// ADR-0266, ADR-0275
pub struct GroupRef {
    #[cfg(windows)]
    job: Weak<windows::JobObjectHandle>,
}

impl GroupRef {
    /// A handle that never had an owner — the same shape on every OS.
    #[cfg(any(test, feature = "test-support"))]
    pub fn gone() -> Self {
        Self {
            #[cfg(windows)]
            job: Weak::new(),
        }
    }

    /// The complete list of member PIDs (root and nested groups' members included; order meaningless). Owner gone → `Ok(empty)`; list not
    ///   complete within the retry limit → `Err` (a missing member is not read as "outside the group").
    /// ★A member that has just ended may linger briefly★ — it may leave the list later than the ending (the pinned-handle wait returning;
    ///   CI measurement 2026-10-01); judge liveness by the pinned handle ([`PinnedMember::exited`]), not the list.
    /// While a member's termination is in progress the list can be briefly incomplete (`Err`), even after that member's handle signals
    ///   exit — callers fail closed on it.
    pub fn member_pids(&self) -> io::Result<Vec<u32>> {
        #[cfg(windows)]
        {
            match self.job.upgrade() {
                Some(job) => job.member_pids(),
                None => Ok(Vec::new()),
            }
        }
        #[cfg(not(windows))]
        {
            Ok(Vec::new())
        }
    }

    /// Pins the process with that number **only when it is a member of this group** and reads the facts once; liveness is not checked.
    ///   `kill` = also opens the terminate right. `Ok(None)` = no such process, outside this group (including one
    /// only in an outer Job wrapping this group), owner gone, or no member pins on this OS (outside Windows). `Err` = open failure
    ///   other than absence (access denied …) or membership query failure.
    pub fn pin_member(&self, pid: u32, kill: bool) -> io::Result<Option<PinnedMember>> {
        #[cfg(windows)]
        {
            let Some(job) = self.job.upgrade() else {
                return Ok(None);
            };
            Ok(job.pin_member(pid, kill)?.map(|os| PinnedMember {
                facts: facts_from(os.facts()),
                os,
            }))
        }
        #[cfg(not(windows))]
        {
            let _ = (pid, kill);
            Ok(None)
        }
    }

    /// Lets the members that are left live on when the owner goes ([`GroupOwner`] ends them otherwise) — for good. `Ok` when the owner is
    ///   already gone; `Unsupported` on an OS without a weak handle.
    // ADR-0604
    pub fn outlive_owner(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            match self.job.upgrade() {
                Some(job) => job.outlive_close(),
                None => Ok(()),
            }
        }
        #[cfg(not(windows))]
        {
            Err(no_group_here())
        }
    }

    /// Creates the join-notification port, passes it to `start`, and attaches the group **only when `start` is `Ok`** — by the time
    ///   notifications can pile up the taking side holds the port. `start`'s `Err` is returned as is (nothing attached).
    /// ★While `start` runs it holds the group strongly (upgraded `Arc`)★ — if the owner goes away meanwhile the Job handle does not close
    ///   and `KILL_ON_JOB_CLOSE` is delayed as long as `start` blocks, so `start` only spawns the notification-taking
    /// thread and does not block. Members already inside are announced again as `Joined` on attaching; notifications for a member changing
    ///   state during attaching may be missed (MS Learn). ★Call once per group★ (a second call is not
    /// blocked here). `Err` kinds: [`GROUP_GONE`] = owner gone (`start` not called) · `Unsupported` = no join notifications on this OS
    ///   (`start` not called) · anything else = `start`'s error or an OS failure creating the port/attaching.
    pub fn watch_births(
        &self,
        start: impl FnOnce(Arc<BirthPort>) -> io::Result<()>,
    ) -> io::Result<()> {
        #[cfg(windows)]
        {
            let Some(job) = self.job.upgrade() else {
                return Err(group_gone());
            };
            job.watch_births(|os| start(Arc::new(BirthPort { os })))
        }
        #[cfg(not(windows))]
        {
            drop(start);
            Err(no_group_here())
        }
    }

    /// Detaches the group's port connection — members born after detaching are not announced. `Err` kinds as [`Self::watch_births`].
    pub fn unwatch_births(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            let Some(job) = self.job.upgrade() else {
                return Err(group_gone());
            };
            job.unwatch_births()
        }
        #[cfg(not(windows))]
        {
            Err(no_group_here())
        }
    }

    /// Is the owner gone so there is no group — looks without upgrading (no side effects, does not delay closing the Job handle). Once
    ///   true it stays true; always true on an OS without a group.
    pub fn is_gone(&self) -> bool {
        #[cfg(windows)]
        {
            self.job.strong_count() == 0
        }
        #[cfg(not(windows))]
        {
            true
        }
    }
}

/// Facts read **once** through the pinned handle — they belong to that process object, not the number. Unreadable fields: `ppid` and
///   `create` = 0, strings empty. `ppid` = the parent number recorded at creation (no guarantee it is still
/// the same parent); `create` = creation time (FILETIME, 100 ns) — meaningful only for comparing creation order; `image` = full executable
///   path (Win32 form); `cmdline` = the command line as is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberFacts {
    pub ppid: u32,
    pub create: u64,
    pub image: String,
    pub cmdline: String,
}

/// The answer of [`BirthPort::next`]. `Joined(pid)` = a member newly joined — only a number, so by the time it is taken out it may have
///   ended and been reused; pin it right away for the identity to stand. `Other` = any other notification
/// (ending etc.) or a packet not of this port. `Timeout` = nothing arrived while waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortOutcome {
    Joined(u32),
    Other,
    Timeout,
}

/// The answer of [`PinnedMember::classify`]. `Gone` = it ended by itself after being pinned and before the terminate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberOutcome {
    Terminated,
    Gone,
}

/// One process confirmed as a member of this group and pinned — while held that number is not reused and the facts remain after it ends;
///   it does not hold the group; drop closes the handle; only [`GroupRef::pin_member`] creates it.
/// Terminating is two methods so the caller makes **one** OS call inside a lock: [`Self::terminate_raw`] = one terminate call ·
///   [`Self::classify`] = sorting the raw result.
#[derive(Debug)]
pub struct PinnedMember {
    #[cfg(windows)]
    os: windows::PinnedMember,
    // It is never created outside Windows — the method bodies say so with an empty match.
    #[cfg(not(windows))]
    os: std::convert::Infallible,
    facts: MemberFacts,
}

impl PinnedMember {
    /// Has it ended now — does not wait. `Err` = failure of the wait query itself.
    pub fn exited(&self) -> io::Result<bool> {
        #[cfg(windows)]
        {
            self.os.exited()
        }
        #[cfg(not(windows))]
        {
            match self.os {}
        }
    }

    /// Waits up to `limit` for it to end — `true` if it ended. `Err` = failure of the wait query itself.
    pub fn wait_exit(&self, limit: Duration) -> io::Result<bool> {
        #[cfg(windows)]
        {
            self.os.wait_exit(limit)
        }
        #[cfg(not(windows))]
        {
            let _ = limit;
            match self.os {}
        }
    }

    pub fn facts(&self) -> &MemberFacts {
        &self.facts
    }

    /// Makes **only one** terminate call with `exit_code` on that pinned handle; does not wait for the end. Returns the raw result;
    ///   sorting is [`Self::classify`]. A pinned-without-terminate-right (`kill = false`) member is always `Err`;
    /// failure is also an error that does not use the heap.
    // ADR-0262
    pub fn terminate_raw(&self, exit_code: u32) -> io::Result<()> {
        #[cfg(windows)]
        {
            self.os.terminate_raw(exit_code)
        }
        #[cfg(not(windows))]
        {
            let _ = exit_code;
            match self.os {}
        }
    }

    /// Sorts the raw result of [`Self::terminate_raw`] — on failure, if it ended by itself meanwhile it is `Gone`. The handle is not
    ///   closed (drop closes it).
    // ADR-0262
    pub fn classify(&self, raw: io::Result<()>) -> io::Result<MemberOutcome> {
        #[cfg(windows)]
        {
            Ok(match self.os.classify(raw)? {
                windows::MemberOutcome::Terminated => MemberOutcome::Terminated,
                windows::MemberOutcome::Gone => MemberOutcome::Gone,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = raw;
            match self.os {}
        }
    }
}

/// The group's join-notification port — [`GroupRef::watch_births`] passes it to `start`; threads share it through `Arc` and the last drop
///   closes the handle; it does not hold the group. Notifications are only notices and delivery is not
/// guaranteed (MS Learn) — a missed join cannot be known here. ★Do not let go of the last one while the group is attached — detach first
///   ([`GroupRef::unwatch_births`])★: the attached group holds the port as its own kernel reference, so the port
/// survives a handle close and notifications pile up unread (not in MS Learn, not measured — detaching first loses nothing even if wrong).
#[derive(Debug)]
pub struct BirthPort {
    // The inner `Arc` is shared with the share the part's `watch_births` holds until it finishes attaching — a handle closed before that
    //   could be reused and someone else's handle attached.
    #[cfg(windows)]
    os: Arc<windows::BirthPort>,
    #[cfg(not(windows))]
    os: std::convert::Infallible,
}

impl BirthPort {
    /// Waits up to `wait` for one notification and takes it out. `Err` = failure of taking it out itself (port closed etc.).
    pub fn next(&self, wait: Duration) -> io::Result<PortOutcome> {
        #[cfg(windows)]
        {
            Ok(match self.os.next(wait)? {
                windows::PortOutcome::Joined(pid) => PortOutcome::Joined(pid),
                windows::PortOutcome::Other => PortOutcome::Other,
                windows::PortOutcome::Timeout => PortOutcome::Timeout,
            })
        }
        #[cfg(not(windows))]
        {
            let _ = wait;
            match self.os {}
        }
    }

    /// Makes a [`Self::next`] in progress, or the next one, return at once with `Other` — a packet that is not a Job notification.
    ///   For a reader that must notice a request without waiting out its read. `Err` = the OS refused the packet.
    pub fn wake(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            self.os.wake()
        }
        #[cfg(not(windows))]
        {
            match self.os {}
        }
    }
}

#[cfg(windows)]
fn facts_from(os: &windows::MemberFacts) -> MemberFacts {
    MemberFacts {
        ppid: os.ppid,
        create: os.create,
        image: os.image.clone(),
        cmdline: os.cmdline.clone(),
    }
}

#[cfg(windows)]
fn group_gone() -> io::Error {
    io::Error::new(GROUP_GONE, "the group's owner is already gone")
}

#[cfg(not(windows))]
fn no_group_here() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "this OS has no group member queries or join notifications",
    )
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{GroupRef, GROUP_GONE};

    /// Windows reads the Job's count before any terminate, so an empty Job is confirmed at once; unix needs the group ended and the
    ///   leader reaped.
    #[test]
    fn an_empty_group_is_confirmed_gone_by_its_own_rule() {
        let owner = super::GroupOwner::new().expect("group");
        if cfg!(windows) {
            assert!(owner.confirm_gone(false, None).expect("confirm"));
        } else {
            assert!(!owner
                .confirm_gone(true, None)
                .expect("confirm before terminate"));
            owner.terminate(1).expect("terminate");
            assert!(!owner
                .confirm_gone(false, None)
                .expect("confirm before the reap"));
            assert!(owner.confirm_gone(true, None).expect("confirm"));
        }
    }

    /// The answer given by a handle with no owner — no members, nothing pinnable, no port (`start` not called); only the kind differs per OS.
    #[test]
    fn a_group_without_a_live_job_lists_nothing_and_owns_nobody() {
        let group = GroupRef::gone();
        assert!(group.is_gone());
        assert_eq!(group.member_pids().expect("list"), Vec::<u32>::new());
        for kill in [false, true] {
            assert!(group
                .pin_member(std::process::id(), kill)
                .expect("pin")
                .is_none());
        }

        let refused = if cfg!(windows) {
            GROUP_GONE
        } else {
            io::ErrorKind::Unsupported
        };
        let mut started = false;
        let watched = group.watch_births(|_| {
            started = true;
            Ok(())
        });
        assert_eq!(
            watched
                .expect_err("attached although there is no group")
                .kind(),
            refused
        );
        assert!(!started, "launched the taker although there is no group");
        assert_eq!(
            group
                .unwatch_births()
                .expect_err("detached although there is no group")
                .kind(),
            refused
        );
    }

    // ── real processes (unix, ADR-0430) ──

    /// `sh -c <script>` leading a process group of its own, stdin piped (a gate for `read _`), stdout piped.
    #[cfg(unix)]
    fn spawn_group_leader(script: &str) -> std::process::Child {
        let mut cmd = std::process::Command::new("sh");
        cmd.args(["-c", script])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        crate::spawn::prepare_group_member(&mut cmd);
        cmd.spawn().expect("spawn sh")
    }

    /// The first line the child prints, as a pid — the script prints `$!` of the background `sleep`.
    #[cfg(unix)]
    fn printed_pid(child: &mut std::process::Child) -> u32 {
        use std::io::BufRead;
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.as_mut().expect("stdout pipe"))
            .read_line(&mut line)
            .expect("read the printed pid");
        line.trim().parse().expect("a pid line")
    }

    #[cfg(unix)]
    fn wait_gone(what: &str, pid: u32, start: u64) {
        use crate::process::{presence, Presence};
        crate::testing::wait_until(what, || {
            (presence(pid, start) == Presence::Gone).then_some(())
        });
    }

    #[cfg(unix)]
    #[test]
    fn terminate_kills_the_leader_and_a_grandchild_in_its_group() {
        use crate::process::process_creation_time;
        use std::os::unix::process::ExitStatusExt;
        let owner = super::GroupOwner::new().expect("group");
        let mut leader = spawn_group_leader("sleep 30 & echo $!; wait");
        owner.adopt(leader.id()).expect("adopt the leader");
        let grandchild = printed_pid(&mut leader);
        let grandchild_start = process_creation_time(grandchild).expect("grandchild start time");
        owner
            .adopt(grandchild)
            .expect("a member of the recorded group is accepted");

        owner.terminate(1).expect("terminate");
        let status = leader.wait().expect("reap the leader");
        assert_eq!(status.signal(), Some(libc::SIGKILL), "{status:?}");
        wait_gone("the grandchild to end", grandchild, grandchild_start);
    }

    /// The production order — the transport reaps its child first, then terminates the group: the leader's number is free by then,
    ///   and the grandchild left in the group still ends.
    #[cfg(unix)]
    #[test]
    fn terminate_after_the_leader_was_reaped_still_kills_a_grandchild() {
        use crate::process::{pid_alive, process_creation_time};
        let owner = super::GroupOwner::new().expect("group");
        let mut leader = spawn_group_leader("sleep 30 & echo $!; read _");
        owner.adopt(leader.id()).expect("adopt the leader");
        let grandchild = printed_pid(&mut leader);
        let grandchild_start = process_creation_time(grandchild).expect("grandchild start time");

        crate::testing::open_gate(&mut leader);
        assert!(leader.wait().expect("reap the leader").success());
        assert!(
            pid_alive(grandchild),
            "premise: the grandchild outlives its parent"
        );

        owner.terminate(1).expect("terminate");
        wait_gone("the grandchild to end", grandchild, grandchild_start);
    }

    /// Like a Job closing: an owner dropped without `terminate` ends its group — the leader and a grandchild in it.
    #[cfg(unix)]
    #[test]
    fn dropping_an_owner_that_never_terminated_ends_its_group() {
        use crate::process::process_creation_time;
        use std::os::unix::process::ExitStatusExt;
        let owner = super::GroupOwner::new().expect("group");
        let mut leader = spawn_group_leader("sleep 30 & echo $!; read _");
        owner.adopt(leader.id()).expect("adopt the leader");
        let grandchild = printed_pid(&mut leader);
        let grandchild_start = process_creation_time(grandchild).expect("grandchild start time");
        drop(owner);
        let status = leader.wait().expect("reap the leader");
        assert_eq!(status.signal(), Some(libc::SIGKILL), "{status:?}");
        wait_gone("the grandchild to end", grandchild, grandchild_start);
    }

    /// The guard of the group kill: a holder of the leader's number born at another time means the number was reused — nothing
    ///   is signalled and the holder lives.
    #[cfg(unix)]
    #[test]
    fn a_recorded_leader_whose_number_has_another_start_time_is_not_signalled() {
        use crate::process::process_creation_time;
        let mut holder = spawn_group_leader("read _");
        let pgid = holder.id() as libc::pid_t;
        let start = process_creation_time(holder.id()).expect("start time");
        let stale = super::Leader {
            pgid,
            start: start.wrapping_add(1),
        };
        let outcome = super::kill_recorded(Some(&stale));
        crate::testing::open_gate(&mut holder);
        let status = holder.wait().expect("reap the holder");
        outcome.expect("a reused number is nothing to end");
        // A signal is delivered asynchronously — only the exit status shows for certain whether one came.
        assert!(
            status.success(),
            "the holder of a reused number was signalled: {status:?}"
        );
    }

    /// The owner and its sweeps share one "ended" mark: a sweep that comes after the group was already ended sends nothing — the
    ///   group's number may belong to someone else by then.
    #[cfg(unix)]
    #[test]
    fn a_sweep_after_the_group_was_ended_signals_nobody() {
        use crate::process::process_creation_time;
        let mut holder = spawn_group_leader("read _");
        let leader = super::Leader {
            pgid: holder.id() as libc::pid_t,
            start: process_creation_time(holder.id()).expect("start time"),
        };
        let late = super::LeaderExitSweep {
            leader: Some(leader),
            ended: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
        };
        let outcome = late.end_rest();
        crate::testing::open_gate(&mut holder);
        let status = holder.wait().expect("reap the holder");
        outcome.expect("an ended group is nothing to end");
        assert!(
            status.success(),
            "a sweep after the end signalled the group: {status:?}"
        );
    }

    /// The other direction: once a sweep has ended the group (the shared mark is set), the owner's `terminate` and drop send
    ///   nothing — the group's number may already belong to someone else.
    #[cfg(unix)]
    #[test]
    fn an_owner_whose_group_a_sweep_ended_signals_nobody() {
        let owner = super::GroupOwner::new().expect("group");
        let mut holder = spawn_group_leader("read _");
        owner.adopt(holder.id()).expect("adopt the leader");
        // What a successful `end_rest` leaves behind, without its kill — so a signal from the owner would show.
        owner
            .ended
            .store(true, std::sync::atomic::Ordering::Release);
        let terminated = owner.terminate(1);
        drop(owner);
        crate::testing::open_gate(&mut holder);
        let status = holder.wait().expect("reap the holder");
        terminated.expect("an ended group is nothing to end");
        assert!(
            status.success(),
            "the owner signalled a group a sweep had ended: {status:?}"
        );
    }

    /// The guard never signals our own process group (nor group 1).
    #[cfg(unix)]
    #[test]
    fn our_own_process_group_and_group_one_are_refused() {
        // SAFETY: `getpgrp` takes nothing and cannot fail.
        let ours = unsafe { libc::getpgrp() };
        for pgid in [ours, 1] {
            let refused = super::kill_recorded(Some(&super::Leader { pgid, start: 1 }))
                .expect_err("must be refused");
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{pgid}");
        }
    }

    /// Fail-closed: a child in someone else's group (here ours — no group of its own) is not adopted, nothing is recorded, and
    ///   neither `terminate` nor the drop signals anybody.
    #[cfg(unix)]
    #[test]
    fn a_non_leader_is_not_adopted_and_an_empty_owner_signals_nobody() {
        let owner = super::GroupOwner::new().expect("group");
        let mut stranger = std::process::Command::new("sleep")
            .arg("30")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn sleep");
        assert!(
            owner.adopt(stranger.id()).is_err(),
            "adopted a child that leads no group"
        );
        assert!(owner.adopt(0).is_err(), "PID 0 names no process");

        owner.terminate(1).expect("nothing recorded is Ok");
        drop(owner);
        let alive = stranger.try_wait().expect("status").is_none();
        let _ = stranger.kill();
        let _ = stranger.wait();
        assert!(alive, "an owner with nothing recorded signalled someone");
    }

    /// Once a group is recorded, a process of another group is refused.
    #[cfg(unix)]
    #[test]
    fn a_process_of_another_group_is_refused_after_the_first_adoption() {
        let owner = super::GroupOwner::new().expect("group");
        let mut ours = spawn_group_leader("read _");
        let mut other = spawn_group_leader("read _");
        owner.adopt(ours.id()).expect("adopt the leader");
        let refused = owner.adopt(other.id());
        for child in [&mut ours, &mut other] {
            crate::testing::open_gate(child);
            let _ = child.wait();
        }
        assert!(refused.is_err(), "adopted a second group's leader");
    }

    // ── real processes (Windows) — each test launches only a few, one after another: do not launch them in a burst (local parallel limit `--test-threads=4` — `.claude/skill-bindings/qa.md` 「모듈별 명령」) ── // hangul-ok

    #[cfg(windows)]
    use std::io::Write;
    #[cfg(windows)]
    use std::process::{Child, ChildStdin, Command, Stdio};
    #[cfg(windows)]
    use std::time::{Duration, Instant};

    #[cfg(windows)]
    use ::windows::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};

    #[cfg(windows)]
    use super::{GroupOwner, MemberOutcome, PinnedMember, PortOutcome};
    #[cfg(windows)]
    use crate::testing::{is_ping, open_gate, spawn_gated_cmd, wait_until};

    /// The terminate exit code chosen by the test — only needs to differ from terminating the whole group (1).
    #[cfg(windows)]
    const EXIT_CODE: u32 = 0x7E57;

    #[cfg(windows)]
    fn new_group() -> (GroupOwner, GroupRef) {
        let owner = GroupOwner::new().expect("create group");
        let group = owner
            .downgrade()
            .expect("the Windows owner hands out a weak handle");
        (owner, group)
    }

    /// Like [`open_gate`] but returns stdin without closing it — if `line` reads stdin again (`set /p`), it waits there as long as the
    ///   returned end is held.
    #[cfg(windows)]
    fn open_gate_keeping_stdin(child: &mut Child) -> ChildStdin {
        let mut stdin = child.stdin.take().expect("stdin pipe");
        stdin.write_all(b"go\r\n").expect("open the gate");
        stdin
    }

    /// A single `ping` that runs without a console — it does not drag in a console host.
    #[cfg(windows)]
    fn spawn_lone_ping() -> Child {
        use std::os::windows::process::CommandExt;
        Command::new("ping.exe")
            .args(["-n", "30", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS.0)
            .spawn()
            .expect("launch ping.exe")
    }

    #[cfg(windows)]
    fn pin_ours(group: &GroupRef, pid: u32, kill: bool) -> PinnedMember {
        group
            .pin_member(pid, kill)
            .expect("pin")
            .unwrap_or_else(|| panic!("PID {pid} is not a member of our group"))
    }

    /// Has the pinned member's parent ended — the recorded parent number cannot be pinned in our group, the pinned parent has ended, or a
    ///   process born later than the member holds that number. ★Assumes the parent was born in our group★ —
    /// a live parent outside the group also reads as "ended". If it cannot be pinned (access denied etc.), it does not count as ended.
    #[cfg(windows)]
    fn parent_is_dead(group: &GroupRef, member: &PinnedMember) -> bool {
        let child = member.facts();
        assert!(
            child.ppid != 0 && child.create != 0,
            "could not read the parent number or creation time: {child:?}"
        );
        match group.pin_member(child.ppid, false) {
            Ok(None) => true,
            Ok(Some(parent)) => {
                parent.exited().expect("has it ended") || parent.facts().create > child.create
            }
            Err(_) => false,
        }
    }

    /// A handle that watches one process — waits for it to end and reads the exit code. While it is held that process object remains.
    #[cfg(windows)]
    struct Watch(::windows::Win32::Foundation::HANDLE);

    #[cfg(windows)]
    impl Watch {
        fn open(pid: u32) -> Self {
            use ::windows::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            };
            // SAFETY: opens only the query and wait rights.
            let handle = unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
            }
            .expect("handle to watch");
            Self(handle)
        }

        fn exit_code_within(&self, limit: Duration) -> Option<u32> {
            use ::windows::Win32::Foundation::WAIT_OBJECT_0;
            use ::windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
            // SAFETY: valid handle · finite wait.
            if unsafe { WaitForSingleObject(self.0, limit.as_millis() as u32) } != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0u32;
            // SAFETY: valid handle plus stack output.
            unsafe { GetExitCodeProcess(self.0, &mut code) }.ok()?;
            Some(code)
        }
    }

    #[cfg(windows)]
    impl Drop for Watch {
        fn drop(&mut self) {
            // SAFETY: closes the handle that open opened, exactly once.
            unsafe {
                let _ = ::windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }

    /// The handle does not hold the group — once the owner is let go it reads as gone from then on.
    #[cfg(windows)]
    #[test]
    fn a_group_is_gone_once_its_job_is_dropped() {
        let (job, group) = new_group();
        assert!(!group.is_gone());
        drop(job);
        assert!(group.is_gone());
        assert!(group
            .pin_member(std::process::id(), false)
            .expect("pin")
            .is_none());
    }

    /// ② Pin the child ping of cmd in the group with the terminate right and end it — wait for the ending on the pinned handle; the exit
    ///   code shows who ended it. Still held after ending, so that number is not reused during the list check.
    #[cfg(windows)]
    #[test]
    fn a_pinned_member_is_terminated_with_the_given_code() {
        let (job, group) = new_group();
        let mut root = spawn_gated_cmd("ping -n 30 127.0.0.1", CREATE_NO_WINDOW.0);
        job.adopt(root.id()).expect("join the group");
        open_gate(&mut root);

        let ping = wait_until("ping inside the group", || {
            group
                .member_pids()
                .ok()?
                .into_iter()
                .find(|&pid| is_ping(pid))
        });
        let watch = Watch::open(ping);
        let member = pin_ours(&group, ping, true);
        assert!(!member.exited().expect("has it ended"));

        let raw = member.terminate_raw(EXIT_CODE);
        assert_eq!(
            member.classify(raw).expect("end"),
            MemberOutcome::Terminated
        );
        assert!(
            member
                .wait_exit(Duration::from_secs(5))
                .expect("wait for exit"),
            "did not end within 5 seconds"
        );
        assert!(member.exited().expect("has it ended"));
        assert_eq!(watch.exit_code_within(Duration::ZERO), Some(EXIT_CODE));
        drop(watch);
        wait_until("ping gone from the list", || {
            (!group.member_pids().ok()?.contains(&ping)).then_some(())
        });
        drop(member);
        let _ = root.wait();
    }

    /// ADR-0454: a terminate pins the member before it ends the group, and the owner confirms the group gone only once that
    ///   member has exited.
    #[cfg(windows)]
    #[test]
    fn a_terminate_pins_its_members_and_confirms_only_their_exit() {
        let (owner, _group) = new_group();
        let mut ping = spawn_lone_ping();
        owner.adopt(ping.id()).expect("join the group");
        owner.terminate(EXIT_CODE).expect("end the group");
        assert_eq!(
            owner.lock_kills().pinned(),
            1,
            "the member was not pinned before the ending"
        );
        wait_until("the group confirmed gone", || {
            owner
                .confirm_gone(false, None)
                .expect("every member was pinned")
                .then_some(())
        });
        assert!(
            ping.try_wait().expect("status").is_some(),
            "confirmed gone while the member had not exited"
        );
    }

    /// ADR-0454: a sweep leaves its pins with the owner, so neither a check nor a stop that comes after it reads the group as gone
    ///   before the member has exited — the later `terminate` alone finds an empty list and pins nobody.
    #[cfg(windows)]
    #[test]
    fn a_sweep_pins_for_its_owner_whose_confirmation_waits_for_the_exit() {
        for stop_after in [false, true] {
            let (owner, _group) = new_group();
            let mut ping = spawn_lone_ping();
            owner.adopt(ping.id()).expect("join the group");
            owner.after_leader_exit().end_rest().expect("sweep");
            assert_eq!(
                owner.lock_kills().pinned(),
                1,
                "the member was not pinned before the ending"
            );
            if stop_after {
                owner.terminate(EXIT_CODE).expect("end the swept group");
            }
            wait_until("the group confirmed gone", || {
                owner
                    .confirm_gone(false, None)
                    .expect("every member was pinned")
                    .then_some(())
            });
            assert!(
                ping.try_wait().expect("status").is_some(),
                "confirmed gone while the member had not exited (stop after the sweep: {stop_after})"
            );
        }
    }

    /// A sweep that outlives its owner does not keep the Job: the members end with the owner, and the sweep has nothing to do.
    #[cfg(windows)]
    #[test]
    fn a_sweep_does_not_hold_the_group_and_is_ok_once_the_owner_is_gone() {
        let (owner, group) = new_group();
        let mut ping = spawn_lone_ping();
        owner.adopt(ping.id()).expect("join the group");
        let sweep = owner.after_leader_exit();
        drop(owner);
        assert!(group.is_gone(), "the sweep holds the Job");
        wait_until("the member to end with its Job", || {
            ping.try_wait().expect("status")
        });
        sweep.end_rest().expect("nothing left to end");
    }

    /// ③ A live process of another group is not pinned (regression net for the incident in survey §4).
    #[cfg(windows)]
    #[test]
    fn a_process_in_another_job_is_not_ours() {
        let (_ours, group) = new_group();
        let other = GroupOwner::new().expect("someone else's group");
        let mut stranger = spawn_lone_ping();
        other
            .adopt(stranger.id())
            .expect("join someone else's group");

        for kill in [false, true] {
            assert!(
                group
                    .pin_member(stranger.id(), kill)
                    .expect("pin")
                    .is_none(),
                "pinned a member of someone else's group (termination right {kill})"
            );
        }
        assert!(
            stranger.try_wait().expect("status").is_none(),
            "someone else died"
        );

        let _ = stranger.kill();
        let _ = stranger.wait();
    }

    /// ③ Nested variant — even if our group is nested under a parent Job P, a process only in P is someone else's. Passing NULL as the Job
    ///   argument ("is it in any Job at all") makes this go red here.
    #[cfg(windows)]
    #[test]
    fn a_process_only_in_the_enclosing_job_is_not_ours() {
        let parent = GroupOwner::new().expect("parent group");
        let (ours, group) = new_group();
        let mut member = spawn_lone_ping();
        parent.adopt(member.id()).expect("join the parent group");
        ours.adopt(member.id())
            .expect("join our group — nested under the parent");
        let mut stranger = spawn_lone_ping();
        parent
            .adopt(stranger.id())
            .expect("join only the parent group");

        assert!(
            group.pin_member(member.id(), true).expect("pin").is_some(),
            "nesting did not happen — could not pin our member"
        );
        assert!(
            group
                .pin_member(stranger.id(), true)
                .expect("pin")
                .is_none(),
            "pinned someone else that is only in the parent group"
        );
        assert!(
            stranger.try_wait().expect("status").is_none(),
            "someone else died"
        );

        for child in [&mut member, &mut stranger] {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// ⑦ A port obtained through the handle — `start`'s error returns as is (not attached), and attaching from the received port
    ///   re-announces the members already inside as `Joined`; attach/detach OS behavior itself is measured by ⑦ in the `windows` part.
    #[cfg(windows)]
    #[test]
    fn a_port_through_the_group_reports_the_members_already_in() {
        let (job, group) = new_group();
        let mut ping = spawn_lone_ping();
        job.adopt(ping.id()).expect("join the group");

        let refused = group.watch_births(|_| Err(io::Error::other("mimicked launch failure")));
        assert_eq!(
            refused
                .expect_err("start's failure must come through as is")
                .to_string(),
            "mimicked launch failure"
        );

        let mut held = None;
        group
            .watch_births(|port| {
                held = Some(port);
                Ok(())
            })
            .expect("attach");
        let port = held.expect("start received the port");
        let deadline = Instant::now() + Duration::from_secs(10);
        while port.next(Duration::from_millis(100)).expect("take out")
            != PortOutcome::Joined(ping.id())
        {
            assert!(
                Instant::now() < deadline,
                "did not see ping's echoed notification within 10 seconds"
            );
        }
        group.unwatch_births().expect("detach");

        let _ = ping.kill();
        let _ = ping.wait();
    }

    /// A wake makes a waiting read return at once with `Other` — a packet that is not a Job notification.
    #[cfg(windows)]
    #[test]
    fn a_wake_ends_a_waiting_read_with_other() {
        let (_job, group) = new_group();
        let mut held = None;
        group
            .watch_births(|port| {
                held = Some(port);
                Ok(())
            })
            .expect("attach");
        let port = held.expect("start received the port");
        let reader = {
            let port = std::sync::Arc::clone(&port);
            std::thread::spawn(move || port.next(Duration::from_secs(30)))
        };
        port.wake().expect("wake");
        let read = reader.join().expect("the reader").expect("take out");
        assert_eq!(read, PortOutcome::Other, "the read was not woken");
        group.unwatch_births().expect("detach");
    }

    /// ① A parent that has ended but whose handle holds it (zombie) — it drops out of the group list and the list becomes complete (a
    ///   zombie left only in the member count would keep the list incomplete forever and cleanup would never run once).
    /// From the pinned child's view that parent has ended — read as alive, leftovers are missed.
    #[cfg(windows)]
    #[test]
    fn a_dead_parent_held_open_is_off_the_list_and_reads_dead() {
        let (job, group) = new_group();
        // The file receiving C's (ping) output — P is ended only after C writes its first line (a C still starting dies when P ends, exit
        //   code 0xC000010A, and the list comes up empty: 11/60 under parallel load, C's age at ending 1–4 ms; measured).
        // The first line is written only by a ping that has started running its own code.
        let ready =
            std::env::temp_dir().join(format!("t40-dead-parent-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&ready);
        // P launches the ping and lives waiting on stdin at the second `set /p` — it ends at the single kill below. Without it `cmd /c`
        //   ends right after `start /b` and P is dead before the probe (measured 5/5).
        let mut parent = spawn_gated_cmd(
            &format!(
                "start \"\" /b ping -n 30 127.0.0.1 >\"{}\" & set /p _=",
                ready.display()
            ),
            0,
        );
        let parent_pid = parent.id();
        job.adopt(parent_pid).expect("join the group");
        let gate = open_gate_keeping_stdin(&mut parent);
        let (child_pid, child) = wait_until("the ping P launched", || {
            group
                .member_pids()
                .ok()?
                .into_iter()
                .filter(|&pid| is_ping(pid))
                .find_map(|pid| {
                    let member = group.pin_member(pid, false).ok()??;
                    (member.facts().ppid == parent_pid).then_some((pid, member))
                })
        });
        wait_until("ping's first line", || {
            (std::fs::metadata(&ready).ok()?.len() > 0).then_some(())
        });
        assert!(
            parent.try_wait().expect("status").is_none(),
            "P ended before the probe"
        );
        assert!(
            !parent_is_dead(&group, &child),
            "live P reads as ended — the assertions below mean nothing"
        );
        let _ = parent.kill();
        let _ = parent.wait();
        drop(gate);
        // `parent` is still held — that handle pins P's process object.

        // Right after the wait returns, P may still be in the list, and while its termination is in progress the list may be briefly
        //   incomplete (`member_pids` docs) — both read as "not yet". The bounded wait fails only if P never leaves a complete list; the
        //   message then names which of the two the last answer was.
        let mut last = String::new();
        let waited = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_until(
                "P gone from a complete list (ended but held by a handle)",
                || match group.member_pids() {
                    Ok(members) if members.contains(&parent_pid) => {
                        last = format!("P still in a complete list {members:?}");
                        None
                    }
                    Ok(members) => Some(members),
                    Err(e) => {
                        last = format!("the list is not complete — {e}");
                        None
                    }
                },
            )
        }));
        let members = waited.unwrap_or_else(|_| {
            panic!(
                "P never left a complete list (ended but held by a handle) — last answer: {last}"
            )
        });
        assert!(
            members.contains(&child_pid),
            "live C is not in the list: {members:?}"
        );
        assert!(
            parent_is_dead(&group, &child),
            "C's parent does not read as ended"
        );
        drop(parent);
        job.terminate(1).expect("end the group");
        let _ = child.wait_exit(Duration::from_secs(5));
        let _ = std::fs::remove_file(&ready);
    }

    /// ⑤ Whether an MSYS fork child whose parent has ended stays a member of our group, reads as parent-ended, and ends. ★Measures group
    ///   inheritance only — it does not reproduce the hang★. `bash` on `PATH` may be WSL, so the path is hard-coded.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs Git Bash (C:\\Program Files\\Git\\usr\\bin\\bash.exe)"]
    fn an_orphaned_msys_fork_child_stays_in_our_job_and_ends() {
        use std::os::windows::process::CommandExt;
        const BASH: &str = r"C:\Program Files\Git\usr\bin\bash.exe";
        assert!(
            std::path::Path::new(BASH).exists(),
            "{BASH} is missing — the bash on PATH is not used instead"
        );
        let (job, group) = new_group();
        // `sleep` by absolute path — `usr\bin\bash.exe` started without the Git launcher (`Git\bin\bash.exe`) has no `/usr/bin` in `PATH`,
        //   so a bare `sleep` ends 127 (measured).
        let mut bash = Command::new(BASH)
            .args(["-c", "read _; (/usr/bin/sleep 30 &)"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .expect("launch bash");
        job.adopt(bash.id()).expect("join the group");
        open_gate(&mut bash);
        let status = bash.wait().expect("bash exit");
        assert!(
            status.success(),
            "bash ended with {status:?} — the script did not run"
        );
        drop(bash);

        let orphans = wait_until("MSYS processes whose parent ended", || {
            let found: Vec<(u32, PinnedMember)> = group
                .member_pids()
                .ok()?
                .into_iter()
                .filter_map(|pid| Some((pid, group.pin_member(pid, true).ok()??)))
                .filter(|(_, m)| {
                    m.facts()
                        .image
                        .to_ascii_lowercase()
                        .contains("\\usr\\bin\\")
                })
                .filter(|(_, m)| parent_is_dead(&group, m))
                .collect();
            (!found.is_empty()).then_some(found)
        });
        for (pid, orphan) in orphans {
            let watch = Watch::open(pid);
            let raw = orphan.terminate_raw(EXIT_CODE);
            assert_eq!(
                orphan.classify(raw).expect("end"),
                MemberOutcome::Terminated
            );
            assert_eq!(
                watch.exit_code_within(Duration::from_secs(5)),
                Some(EXIT_CODE)
            );
            assert!(orphan.exited().expect("has it ended"));
        }
    }

    /// ★The first round is the premise★: without the call the same member ends with its owner. A member that lives on runs its line and gives
    ///   its own exit code.
    #[test]
    fn a_member_lives_on_only_after_the_group_was_let_go() {
        const OWN_CODE: i32 = 7;
        for let_go in [false, true] {
            let owner = GroupOwner::new().expect("create group");
            let group = owner.downgrade().expect("a weak handle");
            let mut member = spawn_gated_cmd("exit 7", CREATE_NO_WINDOW.0);
            owner.adopt(member.id()).expect("join the group");
            if let_go {
                group.outlive_owner().expect("let go");
            }
            drop(owner);
            open_gate(&mut member);
            let code = member.wait().expect("exit").code();
            assert_eq!(code == Some(OWN_CODE), let_go, "let go {let_go}: {code:?}");
            assert!(group.outlive_owner().is_ok(), "an owner that is gone");
        }
    }
}

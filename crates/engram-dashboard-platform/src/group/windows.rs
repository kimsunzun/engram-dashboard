//! Windows Job Object wrapper + a tool that wakes a process launched suspended ([`resume_suspended_process`]) — the Windows branch of the
//!   outer module (`group`).
//!
//! It ties child processes into a Job so that on explicit kill (TerminateJobObject) or host crash (KILL_ON_JOB_CLOSE) grandchildren are
//!   cleaned up too. The per-member parts (list, pinning and facts, ending) and the Job
//! join-notification port are here as well — it does not know what to end; it only checks that the number given by the chooser is a member
//!   of this Job and pins it (ADR-0262). The exit code when ending is supplied by the caller
//! (ADR-0275 decision 12).
//!
//! ★A Job is inherited only by processes created **after** they are inside it★ — children an already-running process launched before
//!   [`JobObjectHandle::assign`] stay outside the Job and escape a tree kill. The tree root (agent usage
//! query) is launched suspended (`CREATE_SUSPENDED`) via `spawn::prepare_tree_root` and `spawn::TreeRoot` puts it in then wakes it,
//!   closing the gap. ★The agent paths (`transport::pty`, the ACP link's piped spawn) put the
//! process in after launching, so they still carry that gap★.
//!
//! The call order and flags match what the Phase 0 spike verified on Windows (agent `examples/spike.rs`). ★Only the `windows` crate and
//!   std are used★ — result, fact and notification types are kept here and the outer layer
//! moves them into its own public types (ADR-0262 「Implementation: what was chosen」). Only the tests borrow `process` and `testing` from
//!   the same crate.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use windows::core::{HRESULT, PWSTR};
use windows::Wdk::System::Threading::{
    NtQueryInformationProcess, ProcessBasicInformation, ProcessCommandLineInformation,
};
use windows::Win32::Foundation::{
    CloseHandle, BOOL, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA, FILETIME, HANDLE,
    INVALID_HANDLE_VALUE, UNICODE_STRING, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
    JobObjectAssociateCompletionPortInformation, JobObjectBasicAccountingInformation,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_ASSOCIATE_COMPLETION_PORT,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_BASIC_PROCESS_ID_LIST,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{
    GetProcessIdOfThread, GetProcessTimes, OpenProcess, OpenThread, QueryFullProcessImageNameW,
    ResumeThread, TerminateProcess, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    THREAD_QUERY_LIMITED_INFORMATION, THREAD_SUSPEND_RESUME,
};
use windows::Win32::System::IO::{
    CreateIoCompletionPort, GetQueuedCompletionStatus, PostQueuedCompletionStatus, OVERLAPPED,
};

/// Number of slots for the first list query in production. It grows if too small.
const MEMBER_LIST_INITIAL: usize = 64;
/// List re-ask limit — if members keep growing while asking and a complete list cannot be obtained, it stops here (closed failure).
const MEMBER_LIST_ATTEMPTS: usize = 4;

/// The Job notification number carried in the byte-count field of a completion port packet — a member newly joined; kept here so as not to
///   turn on `Win32_System_SystemServices` for one constant.
const JOB_OBJECT_MSG_NEW_PROCESS: u32 = 6;
/// The key given when attaching the Job to the port — only packets that come with this key are read as Job notifications.
const BIRTH_PORT_KEY: usize = 1;
/// The key of a wake packet ([`BirthPort::wake`]) — not [`BIRTH_PORT_KEY`], so it is read as `Other`.
const WAKE_KEY: usize = 0;
/// Executable path buffer (UTF-16 slots) — the maximum length of a Win32 path.
const IMAGE_PATH_CHARS: usize = 32_768;
/// Command-line buffer — fits the longest command line (32,767 chars) after the `UNICODE_STRING` header; if too small the command line is
///   an empty field.
const COMMAND_LINE_BYTES: usize = core::mem::size_of::<UNICODE_STRING>() + 65_536;

/// Result layout of `NtQueryInformationProcess(ProcessBasicInformation)` — kept here so as not to turn on `Win32_System_Kernel`.
/// Pointer fields are received as `usize` of the same size and alignment.
#[allow(non_camel_case_types)]
#[repr(C)]
#[derive(Default)]
struct PROCESS_BASIC_INFORMATION {
    _exit_status: i32,
    _peb_base_address: usize,
    _affinity_mask: usize,
    _base_priority: i32,
    _unique_process_id: usize,
    inherited_from_unique_process_id: usize,
}

/// Facts read once through the handle pinned by [`JobObjectHandle::pin_member`]; field meanings and unread values match the outer public
///   facts type (own shape here so as not to call the outer layer).
#[derive(Debug, Clone, Default)]
pub(crate) struct MemberFacts {
    pub ppid: u32,
    pub create: u64,
    pub image: String,
    pub cmdline: String,
}

/// The answer of [`BirthPort::next`] — the meaning is the same as the outer public notification type (the reason to keep it separate is
///   the same as for [`MemberFacts`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PortOutcome {
    Joined(u32),
    Other,
    Timeout,
}

/// A process confirmed as a member of our Job and pinned — while held that PID is not reused (the open handle pins the process object);
///   can be held after it ends. drop = CloseHandle.
#[derive(Debug)]
pub(crate) struct PinnedMember {
    handle: HANDLE,
    facts: MemberFacts,
}

// SAFETY: a process handle may be used from any thread. The methods only do OS queries and terminate on the handle, and closing is the
//   single drop
//   that this value solely owns.
unsafe impl Send for PinnedMember {}
unsafe impl Sync for PinnedMember {}

/// The Job join-notification port — [`JobObjectHandle::watch_births`] creates it; threads share it through `Arc` and the last drop closes
///   the handle. Notifications are only notices and delivery is not guaranteed (MS Learn) — a
/// missed join cannot be known here. ★Do not let go of the last `Arc` while the Job is attached — detach first
///   ([`JobObjectHandle::unwatch_births`])★: the attached Job holds the port as its own kernel reference, so the port
/// survives a handle close and notifications pile up unread (not in MS Learn, not measured — detaching first loses nothing even if wrong).
#[derive(Debug)]
pub(crate) struct BirthPort {
    handle: HANDLE,
}

// SAFETY: a completion port handle is a kernel object that several threads may take from at the same time. Closing is the single drop of
//   the last `Arc`.
unsafe impl Send for BirthPort {}
unsafe impl Sync for BirthPort {}

/// The answer of [`JobObjectHandle::process_counts`] — the meaning is the same as the outer public counts type (kept separate for the
///   same reason as [`MemberFacts`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProcessCounts {
    pub active: u32,
    pub total: u32,
}

/// The answer of [`PinnedMember::classify`]. `Gone` = it ended by itself after being pinned and before the terminate.
// ADR-0262
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MemberOutcome {
    Terminated,
    Gone,
}

pub(crate) struct JobObjectHandle {
    handle: HANDLE,
}

// SAFETY: HANDLE is a raw pointer wrapper, so it is not automatically Send/Sync.
// We alone manage ownership of the Job handle through create, terminate and CloseHandle,
// and there is no concurrent mutation (after creation assign/terminate are called read-only), so moving and sharing across threads is allowed.
unsafe impl Send for JobObjectHandle {}
unsafe impl Sync for JobObjectHandle {}

impl JobObjectHandle {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: CreateJobObjectW — all arguments are None (an anonymous Job with no security attributes and no name).
        let handle = unsafe { CreateJobObjectW(None, None) }.map_err(win_err)?;

        // Dropping it on a failure closes the handle.
        let job = Self { handle };
        job.set_limits(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)?;
        Ok(job)
    }

    /// Takes `KILL_ON_JOB_CLOSE` off, the only limit the Job has: members left when the last handle closes live on.
    // ADR-0604
    pub(crate) fn outlive_close(&self) -> io::Result<()> {
        self.set_limits(JOB_OBJECT_LIMIT::default())
    }

    fn set_limits(&self, limits: JOB_OBJECT_LIMIT) -> io::Result<()> {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = limits;
        // SAFETY: a valid Job handle, the pointer to the info struct on the stack and its exact size. The class and the struct type match
        //   (Extended).
        unsafe {
            SetInformationJobObject(
                self.handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const core::ffi::c_void,
                core::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .map_err(win_err)
    }

    /// ★Putting it in after launching leaves children launched before as outside the Job★ (the gap of the three agent paths) — closed by
    ///   launching suspended via `spawn::prepare_tree_root`, with `spawn::TreeRoot` putting it in then waking it with
    ///   [`resume_suspended_process`].
    pub(crate) fn assign(&self, process_id: u32) -> io::Result<()> {
        // SAFETY: OpenProcess — opens only the minimum rights that AssignProcessToJobObject requires
        // (SET_QUOTA|TERMINATE).
        let process =
            unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, process_id) }
                .map_err(win_err)?;

        // SAFETY: AssignProcessToJobObject — a valid Job handle and the process handle just opened.
        let result = unsafe { AssignProcessToJobObject(self.handle, process) };

        // Job membership persists regardless of the process handle, so it is safe to close it here.
        // SAFETY: closes the valid handle returned by OpenProcess, exactly once.
        unsafe {
            let _ = CloseHandle(process);
        }

        result.map_err(win_err)
    }

    pub(crate) fn terminate(&self, exit_code: u32) -> io::Result<()> {
        // SAFETY: TerminateJobObject — a valid Job handle. Forcibly ends all processes in the Job
        // with the given exit code.
        unsafe { TerminateJobObject(self.handle, exit_code) }.map_err(win_err)
    }

    /// The Job's process counts from one accounting query — a hint, not proof of exit: `ActiveProcesses` reads 0 about 0.2 ms after
    ///   `TerminateJobObject`, while members exit up to ~80 ms later (measured Windows 11 26200).
    // ADR-0454
    pub(crate) fn process_counts(&self) -> io::Result<ProcessCounts> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: QueryInformationJobObject — passes a valid Job handle, a stack struct pointer matching the class (BasicAccounting)
        // and the exact size. The returned length is not taken (None).
        unsafe {
            QueryInformationJobObject(
                self.handle,
                JobObjectBasicAccountingInformation,
                &mut info as *mut _ as *mut core::ffi::c_void,
                core::mem::size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                None,
            )
        }
        .map_err(win_err)?;
        Ok(ProcessCounts {
            active: info.ActiveProcesses,
            total: info.TotalProcesses,
        })
    }

    /// All PIDs of processes now in this Job (nested Jobs' members included; order meaningless). ★`Ok` only when complete★ — a list count
    ///   not equal to the Job's member count within the re-ask limit is `Err`; a missing member would read as "not ours".
    /// While a member's termination is in progress the list can be briefly incomplete (`Err`) — the kernel drops it from the list before
    ///   the member count, and the gap can outlast the member's handle signaling exit; callers fail closed on it.
    // ADR-0262
    pub(crate) fn member_pids(&self) -> io::Result<Vec<u32>> {
        self.member_pids_with_capacity(MEMBER_LIST_INITIAL)
    }

    /// Same rule as [`Self::member_pids`], injecting only the first slot count — tests measure the grow and re-ask path with few processes.
    pub(crate) fn member_pids_with_capacity(&self, initial: usize) -> io::Result<Vec<u32>> {
        const HEAD_WORDS: usize =
            core::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
                / core::mem::size_of::<usize>();
        const _: () = assert!(
            core::mem::offset_of!(JOBOBJECT_BASIC_PROCESS_ID_LIST, ProcessIdList)
                % core::mem::size_of::<usize>()
                == 0
        );

        let mut capacity = initial.max(1);
        let mut last = (0u32, 0u32, capacity, false);
        for _ in 0..MEMBER_LIST_ATTEMPTS {
            // Taken as usize slots to keep the struct alignment — a ULONG_PTR entry follows the two u32 header fields.
            let mut buf = vec![0usize; HEAD_WORDS + capacity];
            let bytes = u32::try_from(core::mem::size_of_val(buf.as_slice())).map_err(|_| {
                io::Error::other(format!(
                    "the Job member list buffer is too large ({capacity} entries)"
                ))
            })?;
            // SAFETY: a valid Job handle + a writable `bytes`-byte buffer (usize-aligned, header + at least 1 entry slot).
            let asked = unsafe {
                QueryInformationJobObject(
                    self.handle,
                    JobObjectBasicProcessIdList,
                    buf.as_mut_ptr().cast(),
                    bytes,
                    None,
                )
            };
            let replied_whole = match asked {
                Ok(()) => true,
                Err(e) if e.code() == HRESULT::from_win32(ERROR_MORE_DATA.0) => false,
                Err(e) => return Err(win_err(e)),
            };
            let head = buf.as_ptr().cast::<JOBOBJECT_BASIC_PROCESS_ID_LIST>();
            // SAFETY: buf is at least one struct in size and usize-aligned. Fields are read by value, without references.
            let (assigned, listed) = unsafe {
                (
                    core::ptr::addr_of!((*head).NumberOfAssignedProcesses).read(),
                    core::ptr::addr_of!((*head).NumberOfProcessIdsInList).read(),
                )
            };
            last = (assigned, listed, capacity, !replied_whole);
            if replied_whole && listed == assigned {
                let entries = buf
                    .get(HEAD_WORDS..HEAD_WORDS + listed as usize)
                    .ok_or_else(|| {
                        io::Error::other(format!(
                            "the Job member list says {listed} but the buffer has {capacity} entries"
                        ))
                    })?;
                return entries
                    .iter()
                    .map(|&pid| {
                        u32::try_from(pid).map_err(|_| {
                            io::Error::other(format!("Job member PID {pid:#x} exceeds u32"))
                        })
                    })
                    .collect();
            }
            let wanted = (assigned as usize).saturating_mul(2).saturating_add(16);
            // Even for an answer that did not fill the header (member count 0), the slots must grow for re-asking to mean anything.
            capacity = if wanted > capacity {
                wanted
            } else {
                capacity.saturating_mul(2)
            };
        }
        let (assigned, listed, asked, more_data) = last;
        Err(io::Error::other(format!(
            "the Job member list did not become complete within {MEMBER_LIST_ATTEMPTS} attempts — last answer: members {assigned} · \
              listed {listed} · asked entries {asked} · truncated answer {more_data}"
        )))
    }

    /// Opens the process with that number, pins it **only when it is a member of this Job**, and reads the facts once; liveness is not
    ///   checked ([`PinnedMember::exited`]). `kill` = also opens the terminate right (a pinned-with-`false`
    /// member makes [`PinnedMember::terminate_raw`] always fail). `Ok(None)` = no such process or outside this Job. `Err` = open failure
    ///   other than absence (access denied …) or membership query failure.
    pub(crate) fn pin_member(&self, pid: u32, kill: bool) -> io::Result<Option<PinnedMember>> {
        let mut access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        if kill {
            access |= PROCESS_TERMINATE;
        }
        // SAFETY: opens only the query, wait (and terminate) rights.
        let handle = match unsafe { OpenProcess(access, false, pid) } {
            Ok(h) => h,
            Err(e) if e.code() == HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) => {
                return Ok(None)
            }
            Err(e) => return Err(win_err(e)),
        };
        let mut member = PinnedMember {
            handle,
            facts: MemberFacts::default(),
        };

        let mut in_job = BOOL::default();
        // SAFETY: two valid handles + stack output. ★The Job argument is always our handle★ — if it were NULL it would turn into 「is it in
        //   any Job at all」 and see someone else's Job member as ours.
        unsafe { IsProcessInJob(member.handle, self.handle, &mut in_job) }.map_err(win_err)?;
        if !in_job.as_bool() {
            return Ok(None);
        }
        member.facts = read_facts(member.handle);
        Ok(Some(member))
    }

    /// Creates the join-notification port, passes it to `start`, and attaches this Job to it **only when `start` is `Ok`** — by the time
    ///   notifications can pile up, the taking side already holds the port. `start`'s `Err` is returned
    /// as is (nothing attached). Members already inside are announced again as `Joined` on attaching; notifications for a member changing
    ///   state during attaching may be missed (MS Learn). ★Call once per Job★ (a second call is not blocked here).
    pub(crate) fn watch_births(
        &self,
        start: impl FnOnce(Arc<BirthPort>) -> io::Result<()>,
    ) -> io::Result<()> {
        // SAFETY: creates only a new port, without a file (INVALID_HANDLE_VALUE · no existing port · concurrency 1).
        let handle =
            unsafe { CreateIoCompletionPort(INVALID_HANDLE_VALUE, HANDLE::default(), 0, 1) }
                .map_err(win_err)?;
        let port = Arc::new(BirthPort { handle });
        start(Arc::clone(&port))?;
        let attached = self.associate_port(port.handle);
        // Let go after attaching ends — if `start` let go first and the handle closed, the value could be reused and someone else's handle
        //   attached.
        drop(port);
        attached
    }

    /// Detaches this Job's port connection (NULL in the port slot — the detach MS Learn describes). Members born after detaching are not
    ///   announced.
    pub(crate) fn unwatch_births(&self) -> io::Result<()> {
        self.associate_port(HANDLE::default())
    }

    fn associate_port(&self, port: HANDLE) -> io::Result<()> {
        let info = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
            CompletionKey: core::ptr::without_provenance_mut(BIRTH_PORT_KEY),
            CompletionPort: port,
        };
        // SAFETY: a valid Job handle + a stack struct pointer and its exact size. The class and the struct type match.
        unsafe {
            SetInformationJobObject(
                self.handle,
                JobObjectAssociateCompletionPortInformation,
                &info as *const _ as *const core::ffi::c_void,
                core::mem::size_of::<JOBOBJECT_ASSOCIATE_COMPLETION_PORT>() as u32,
            )
        }
        .map_err(win_err)
    }
}

impl PinnedMember {
    /// Has it ended now — it does not wait. `Err` = failure of the wait query itself.
    pub(crate) fn exited(&self) -> io::Result<bool> {
        signaled_within(self.handle, 0)
    }

    /// Waits up to `limit` for it to end — `true` if it ended. `Err` = failure of the wait query itself.
    pub(crate) fn wait_exit(&self, limit: Duration) -> io::Result<bool> {
        signaled_within(self.handle, finite_millis(limit))
    }

    pub(crate) fn facts(&self) -> &MemberFacts {
        &self.facts
    }

    /// Makes **only one `TerminateProcess` call**, with `exit_code`, on that pinned handle; asynchronous (does not wait for the end).
    ///   Returns the raw result; sorting is [`Self::classify`] (narrow enough to call inside a lock).
    /// A pinned `kill = false` member is always `Err`.
    pub(crate) fn terminate_raw(&self, exit_code: u32) -> io::Result<()> {
        terminate_handle(self.handle, exit_code)
    }

    /// Sorts the raw result of [`Self::terminate_raw`]; on failure, if it ended by itself meanwhile it is `Gone`. The handle is not closed
    ///   (drop closes it).
    pub(crate) fn classify(&self, raw: io::Result<()>) -> io::Result<MemberOutcome> {
        classify_terminate(self.handle, raw)
    }
}

impl BirthPort {
    /// Waits up to `wait` for one notification and takes it out. `Err` = failure of taking it out itself (port closed etc.).
    pub(crate) fn next(&self, wait: Duration) -> io::Result<PortOutcome> {
        let mut message = 0u32;
        let mut key = 0usize;
        let mut overlapped: *mut OVERLAPPED = core::ptr::null_mut();
        // SAFETY: a valid port handle + three stack outputs · finite wait.
        let dequeued = unsafe {
            GetQueuedCompletionStatus(
                self.handle,
                &mut message,
                &mut key,
                &mut overlapped,
                finite_millis(wait),
            )
        };
        match dequeued {
            Ok(()) if key == BIRTH_PORT_KEY && message == JOB_OBJECT_MSG_NEW_PROCESS => {
                // A Job notification carries a PID, not a pointer, in the OVERLAPPED field — it is not dereferenced.
                let pid = overlapped as usize;
                u32::try_from(pid).map(PortOutcome::Joined).map_err(|_| {
                    io::Error::other(format!(
                        "the PID {pid:#x} of a Job join notification exceeds u32"
                    ))
                })
            }
            Ok(()) => Ok(PortOutcome::Other),
            Err(e) if e.code() == HRESULT::from_win32(WAIT_TIMEOUT.0) => Ok(PortOutcome::Timeout),
            Err(e) => Err(win_err(e)),
        }
    }

    /// Posts one packet under [`WAKE_KEY`], so a [`Self::next`] in progress (or the next one) returns `Other` at once.
    pub(crate) fn wake(&self) -> io::Result<()> {
        // SAFETY: a valid port handle; the packet carries no OVERLAPPED, and nothing reads one under this key.
        unsafe { PostQueuedCompletionStatus(self.handle, 0, WAKE_KEY, None) }.map_err(win_err)
    }
}

impl Drop for PinnedMember {
    fn drop(&mut self) {
        // SAFETY: closes the valid handle that pin_member opened, exactly once.
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

impl Drop for BirthPort {
    fn drop(&mut self) {
        // SAFETY: the last `Arc` closes the valid port handle that watch_births created, exactly once.
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// One `TerminateProcess` call. ★Even failure is built without heap use★ — it runs inside a lock, so no `win_err` (`io::Error::other`
///   allocates a box); windows 0.58 `ok()` only reads `GetLastError`, so the last error is still there.
// ADR-0262
fn terminate_handle(handle: HANDLE, exit_code: u32) -> io::Result<()> {
    // SAFETY: a valid process handle held by the caller — if there is no terminate right the OS refuses.
    unsafe { TerminateProcess(handle, exit_code) }.map_err(|_| io::Error::last_os_error())
}

/// Sorting the raw terminate result — even on failure, if it ended by itself in the meantime it is `Gone`.
// ADR-0262
fn classify_terminate(handle: HANDLE, raw: io::Result<()>) -> io::Result<MemberOutcome> {
    match raw {
        Ok(()) => Ok(MemberOutcome::Terminated),
        // SAFETY: a valid handle held by the caller · a query that does not wait.
        Err(_) if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 => {
            Ok(MemberOutcome::Gone)
        }
        Err(e) => Err(e),
    }
}

/// Wait in ms — `u32::MAX` is INFINITE, so it is clamped below that.
fn finite_millis(wait: Duration) -> u32 {
    u32::try_from(wait.as_millis())
        .unwrap_or(u32::MAX)
        .min(u32::MAX - 1)
}

/// Did the handle get signaled within `millis` (= has it ended). Liveness is not measured by the exit code (STILL_ACTIVE = 259) — a
///   process that ended with 259 would look alive.
pub(crate) fn signaled_within(handle: HANDLE, millis: u32) -> io::Result<bool> {
    // SAFETY: a valid handle held by the caller · finite wait.
    match unsafe { WaitForSingleObject(handle, millis) } {
        WAIT_OBJECT_0 => Ok(true),
        WAIT_TIMEOUT => Ok(false),
        WAIT_FAILED => Err(io::Error::last_os_error()),
        other => Err(io::Error::other(format!(
            "the process wait returned an unexpected value {:#x}",
            other.0
        ))),
    }
}

fn read_facts(handle: HANDLE) -> MemberFacts {
    MemberFacts {
        ppid: parent_pid(handle).unwrap_or(0),
        create: creation_time(handle).unwrap_or(0),
        image: image_path(handle).unwrap_or_default(),
        cmdline: command_line(handle).unwrap_or_default(),
    }
}

fn parent_pid(handle: HANDLE) -> Option<u32> {
    let mut info = PROCESS_BASIC_INFORMATION::default();
    let size = core::mem::size_of::<PROCESS_BASIC_INFORMATION>() as u32;
    let mut written = 0u32;
    // SAFETY: a valid handle + a stack struct set up per that class's layout and its exact size + stack output.
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            ProcessBasicInformation,
            (&mut info as *mut PROCESS_BASIC_INFORMATION).cast(),
            size,
            &mut written,
        )
    };
    // The layout is trusted only if the returned size also matches.
    if status.is_err() || written != size {
        return None;
    }
    u32::try_from(info.inherited_from_unique_process_id).ok()
}

pub(crate) fn creation_time(handle: HANDLE) -> Option<u64> {
    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: a valid handle + four FILETIME output pointers on the stack.
    unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some(((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64))
}

pub(crate) fn image_path(handle: HANDLE) -> Option<String> {
    let mut buf = vec![0u16; IMAGE_PATH_CHARS];
    let mut len = IMAGE_PATH_CHARS as u32;
    // SAFETY: a valid handle + a writable buffer whose length is given + stack in/out length.
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    buf.get(..len as usize).map(String::from_utf16_lossy)
}

/// That it can be read with the `QUERY_LIMITED` right is a measurement, not documentation (TRD t40 §8 ㉒ⓘ) — if refused it becomes an empty
///   field.
fn command_line(handle: HANDLE) -> Option<String> {
    const HEAD: usize = core::mem::size_of::<UNICODE_STRING>();
    // Taken as u64 slots to match the alignment of the pointer fields in the header.
    let mut buf = vec![0u64; COMMAND_LINE_BYTES.div_ceil(8)];
    let bytes = buf.len() * 8;
    let mut written = 0u32;
    // SAFETY: a valid handle + a writable `bytes`-byte buffer (8-aligned) + stack output.
    let status = unsafe {
        NtQueryInformationProcess(
            handle,
            ProcessCommandLineInformation,
            buf.as_mut_ptr().cast(),
            u32::try_from(bytes).ok()?,
            &mut written,
        )
    };
    if status.is_err() {
        return None;
    }
    // SAFETY: the buffer is at least the header size and 8-aligned. `UNICODE_STRING` is Copy, so it is read by value.
    let head = unsafe { buf.as_ptr().cast::<UNICODE_STRING>().read() };
    let units = usize::from(head.Length) / 2;
    if units == 0 {
        return Some(String::new());
    }
    // The kernel fills the characters after the header inside our buffer and Buffer points at that spot — that address is not trusted as
    //   is; it is
    //   converted to an offset inside our buffer, the range is checked, and then it is read from our buffer.
    let offset = (head.Buffer.0 as usize).checked_sub(buf.as_ptr() as usize)?;
    if offset < HEAD || !offset.is_multiple_of(2) || offset.checked_add(units * 2)? > bytes {
        return None;
    }
    // SAFETY: [offset, offset + units * 2) is a range inside the buffer checked above and is 2-aligned (the buffer is 8-aligned).
    let text = unsafe {
        core::slice::from_raw_parts(buf.as_ptr().cast::<u8>().add(offset).cast::<u16>(), units)
    };
    Some(String::from_utf16_lossy(text))
}

impl Drop for JobObjectHandle {
    fn drop(&mut self) {
        // When the handle closes, thanks to KILL_ON_JOB_CLOSE the OS also cleans up remaining processes.
        // SAFETY: closes the valid Job handle created in new() exactly once on Drop.
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

/// Wakes the suspended thread of process `process_id`, launched with `CREATE_SUSPENDED` (a just-launched process has one first thread).
///   std's `Child` does not hand out the first thread handle (closed right after startup), so
/// the thread is looked up in a thread snapshot; threads that vanished after the snapshot and someone else's thread that took their number
///   are skipped (not woken).
/// ★An error if not even one suspended thread was woken★ — calling it on a non-suspended process fails, so if the launching side loses
///   launch-suspended (the child runs before being put in the Job), startup fails instead of silently
/// reviving the gap. If the process's own thread cannot be woken (`ResumeThread` failed), that is the error.
pub fn resume_suspended_process(process_id: u32) -> io::Result<()> {
    // SAFETY: a thread snapshot is system-wide, so the process argument is ignored (0).
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) }.map_err(win_err)?;
    let mut entry = THREADENTRY32 {
        dwSize: core::mem::size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut resumed = 0usize;
    let mut seen = 0usize;
    let mut failure = None;
    // SAFETY: a valid snapshot handle + a stack entry with dwSize filled in.
    let mut more = unsafe { Thread32First(snapshot, &mut entry) }.is_ok();
    while more {
        if entry.th32OwnerProcessID == process_id {
            seen += 1;
            match resume_own_thread(entry.th32ThreadID, process_id) {
                Ok(Resumed::WasSuspended) => resumed += 1,
                Ok(Resumed::NotSuspended | Resumed::NotOurs) => {}
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        // SAFETY: the same valid snapshot handle + entry.
        more = unsafe { Thread32Next(snapshot, &mut entry) }.is_ok();
    }
    // SAFETY: closes the snapshot handle exactly once.
    unsafe {
        let _ = CloseHandle(snapshot);
    }
    match (failure, resumed) {
        (Some(e), _) => Err(e),
        (None, 0) => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("that process has no suspended thread (threads seen in the snapshot: {seen})"),
        )),
        (None, _) => Ok(()),
    }
}

enum Resumed {
    /// Lowered the suspend count of the suspended thread by one.
    WasSuspended,
    /// It was a thread that was already running — `ResumeThread` changed nothing.
    NotSuspended,
    /// It vanished after the snapshot or its number passed to someone else's process — it was not touched.
    NotOurs,
}

fn resume_own_thread(thread_id: u32, process_id: u32) -> io::Result<Resumed> {
    // SAFETY: OpenThread — opens only the rights that ResumeThread and GetProcessIdOfThread require.
    let opened = unsafe {
        OpenThread(
            THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
            false,
            thread_id,
        )
    };
    // A thread that does not open = it ended after the snapshot (other causes fall in here too — if nothing was woken, the caller fails).
    let Ok(thread) = opened else {
        return Ok(Resumed::NotOurs);
    };
    // SAFETY: the valid thread handle just opened. On failure it is 0 — 0 is the number of the System Idle process, so it cannot be the
    //   number of the
    // child we launched, and so the comparison below sorts it as 「someone else's」.
    let owner = unsafe { GetProcessIdOfThread(thread) };
    let result = if owner != process_id {
        Ok(Resumed::NotOurs)
    } else {
        // SAFETY: the same valid handle. Return value = the suspend count before the call, failure = `u32::MAX` (the documented `(DWORD)-1`).
        match unsafe { ResumeThread(thread) } {
            // The last error is read before CloseHandle overwrites it.
            u32::MAX => Err(io::Error::last_os_error()),
            0 => Ok(Resumed::NotSuspended),
            _ => Ok(Resumed::WasSuspended),
        }
    };
    // SAFETY: closes the valid handle that OpenThread returned, exactly once.
    unsafe {
        let _ = CloseHandle(thread);
    }
    result
}

/// Passing an HRESULT to from_raw_os_error wraps it as 0x8007xxxx and garbles the message, so io::Error::other preserves the original
///   error (message included).
fn win_err(e: windows::core::Error) -> io::Error {
    io::Error::other(e)
}

// Real-process tests — at most four per test (console host included): do not launch them in a burst (local parallel limit `--test-threads=4` — `.claude/skill-bindings/qa.md` 「모듈별 명령」). // hangul-ok
#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    use windows::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};

    use crate::process::{process_start, ProcessStart};
    use crate::testing::{is_ping, open_gate, spawn_gated_cmd, wait_until};

    use super::*;

    /// The terminate exit code chosen by the test — it only needs to differ from terminating the whole Job (1).
    const EXIT_CODE: u32 = 0x7E57;

    /// Takes notifications out until one that matches `want` arrives (10 s) — earlier notifications are discarded.
    fn next_matching(
        port: &BirthPort,
        what: &str,
        mut want: impl FnMut(PortOutcome) -> bool,
    ) -> PortOutcome {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let event = port
                .next(Duration::from_millis(100))
                .expect("take from the port");
            if want(event) {
                return event;
            }
            assert!(
                Instant::now() < deadline,
                "did not see {what} within 10 seconds"
            );
        }
    }

    /// Drains the piled-up notifications until `Timeout` occurs.
    fn drain(port: &BirthPort) {
        for _ in 0..100 {
            if port
                .next(Duration::from_millis(300))
                .expect("take from the port")
                == PortOutcome::Timeout
            {
                return;
            }
        }
        panic!("the notifications do not stop");
    }

    /// ⑥ Facts read through the pinned handle — parent = this test process that launched it, creation later than this test process,
    ///   executable, command line (query right only). A query-only pinned member cannot be ended.
    #[test]
    fn a_pinned_member_carries_its_facts_and_ends_only_with_the_kill_right() {
        let job = JobObjectHandle::new().expect("create Job");
        assert!(
            job.pin_member(std::process::id(), false)
                .expect("pin")
                .is_none(),
            "pinned this test process outside the Job"
        );
        assert!(
            job.pin_member(0, false).expect("pin").is_none(),
            "pinned a nonexistent number"
        );

        let mut x = spawn_gated_cmd("rem t40-facts", CREATE_NO_WINDOW.0);
        job.assign(x.id()).expect("join the Job");

        let watcher = job
            .pin_member(x.id(), false)
            .expect("pin")
            .expect("our member");
        let facts = watcher.facts();
        assert_eq!(facts.ppid, std::process::id(), "parent: {facts:?}");
        let ProcessStart::Known(me) = process_start(std::process::id()) else {
            panic!("could not read this test process's creation time");
        };
        assert!(
            facts.create >= me,
            "created earlier than the parent: {facts:?}"
        );
        assert!(
            facts.image.to_ascii_lowercase().ends_with("\\cmd.exe"),
            "executable: {facts:?}"
        );
        assert!(
            facts.cmdline.contains("set /p _= & rem t40-facts"),
            "command line: {facts:?}"
        );
        assert!(!watcher.exited().expect("has it ended"));

        let refused = watcher.terminate_raw(EXIT_CODE);
        assert!(refused.is_err(), "ended it without the termination right");
        assert!(
            watcher.classify(refused).is_err(),
            "the refusal of a live process was read as Gone"
        );
        assert!(
            x.try_wait().expect("status").is_none(),
            "the query handle killed it"
        );

        let killer = job
            .pin_member(x.id(), true)
            .expect("pin")
            .expect("our member");
        let raw = killer.terminate_raw(EXIT_CODE);
        assert_eq!(
            killer.classify(raw).expect("end"),
            MemberOutcome::Terminated
        );
        assert!(
            watcher
                .wait_exit(Duration::from_secs(5))
                .expect("wait for exit"),
            "did not end within 5 seconds"
        );
        assert!(watcher.exited().expect("has it ended"));
        let status = x.wait().expect("exit");
        assert_eq!(status.code(), Some(EXIT_CODE as i32));
    }

    /// ⑦-a If `start` fails the Job is not attached to the port — neither the original member's re-announcement nor anything born in the
    ///   Job afterwards arrives (attached, both would already be piled up — ⑦-b).
    #[test]
    fn a_failed_start_leaves_the_job_unwatched() {
        let job = JobObjectHandle::new().expect("create Job");
        let mut x = spawn_gated_cmd("ping -n 30 127.0.0.1", CREATE_NO_WINDOW.0);
        job.assign(x.id()).expect("join the Job");

        let mut held = None;
        let refused = job.watch_births(|port| {
            held = Some(port);
            Err(io::Error::other("mimicked launch failure"))
        });
        assert_eq!(
            refused
                .expect_err("start's failure must come through as is")
                .to_string(),
            "mimicked launch failure"
        );
        let port = held.expect("start received the port");

        open_gate(&mut x);
        wait_until("ping inside the Job", || {
            job.member_pids()
                .ok()?
                .into_iter()
                .find(|&pid| is_ping(pid))
        });
        let event = port.next(Duration::from_millis(500)).expect("take out");
        assert_eq!(
            event,
            PortOutcome::Timeout,
            "a notification came to a port that is not attached"
        );

        job.terminate(1).expect("end the Job");
        let _ = x.wait();
    }

    /// ⑦-b An attached port — on attaching the X already inside is announced again, the ping X launched is `Joined`, when that ping ends
    ///   `Other`; members born after detaching are not announced.
    #[test]
    fn a_watched_job_reports_births_until_unwatched() {
        let job = JobObjectHandle::new().expect("create Job");
        // There are two gates — the first ping on the first line, the second ping on the second line. The second gate is opened after detaching.
        let mut x = spawn_gated_cmd(
            "ping -n 30 127.0.0.1 & set /p _= & ping -n 30 127.0.0.1",
            CREATE_NO_WINDOW.0,
        );
        let root = x.id();
        job.assign(root).expect("join the Job");
        let mut gate = x.stdin.take().expect("stdin pipe");

        let mut held = None;
        job.watch_births(|port| {
            held = Some(port);
            Ok(())
        })
        .expect("attach");
        let port = held.expect("start received the port");
        next_matching(&port, "X's echoed notification", |e| {
            e == PortOutcome::Joined(root)
        });

        gate.write_all(b"go\r\n").expect("first gate");
        let PortOutcome::Joined(first) = next_matching(
            &port,
            "the ping X launched",
            |e| matches!(e, PortOutcome::Joined(pid) if is_ping(pid)),
        ) else {
            unreachable!("picks only Joined")
        };
        // Hold it to the end — so the second ping cannot reuse this number.
        let ping = job
            .pin_member(first, true)
            .expect("pin")
            .expect("our member");
        assert_eq!(ping.facts().ppid, root, "ping's parent: {:?}", ping.facts());
        // Drain before ending — the `Other` below then comes from after the ending, and the only member left is the waiting X, so only the
        //   ping's ending can produce it.
        drain(&port);
        let raw = ping.terminate_raw(EXIT_CODE);
        assert_eq!(ping.classify(raw).expect("end"), MemberOutcome::Terminated);
        next_matching(&port, "ping's exit", |e| e == PortOutcome::Other);
        // Do not ask `exited()` right away — the ending notification may stand before the process object's signal (not measured).
        assert!(
            ping.wait_exit(Duration::from_secs(5))
                .expect("wait for exit"),
            "`Other` came but the pinned ping did not end"
        );

        job.unwatch_births().expect("detach");
        drain(&port);

        gate.write_all(b"go\r\n").expect("second gate");
        let second = wait_until("the ping born after detaching", || {
            job.member_pids()
                .ok()?
                .into_iter()
                .find(|&pid| pid != first && is_ping(pid))
        });
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            let event = port.next(Duration::from_millis(100)).expect("take out");
            assert!(
                !matches!(event, PortOutcome::Joined(_)),
                "{second}, born after detaching, was reported: {event:?}"
            );
        }

        job.terminate(1).expect("end the Job");
        drop(gate);
        let _ = x.wait();
    }

    /// ① Even asking with a single first slot, growing and re-asking returns everything.
    #[test]
    fn a_one_slot_first_ask_still_lists_every_member() {
        let job = JobObjectHandle::new().expect("create Job");
        let mut root = spawn_gated_cmd("ping -n 30 127.0.0.1", CREATE_NO_WINDOW.0);
        job.assign(root.id()).expect("join the Job");
        open_gate(&mut root);

        let mut full = wait_until("cmd and ping", || {
            let pids = job.member_pids().ok()?;
            pids.iter().any(|&pid| is_ping(pid)).then_some(pids)
        });
        let mut grown = job
            .member_pids_with_capacity(1)
            .expect("grow and ask again");
        full.sort_unstable();
        grown.sort_unstable();
        assert!(
            grown.len() >= 2,
            "there must be two or more members to go through growing: {grown:?}"
        );
        assert!(grown.contains(&root.id()), "the root is missing: {grown:?}");
        assert_eq!(grown, full);

        let _ = root.kill();
        let _ = root.wait();
    }

    /// ⑧ The three shapes of an MSYS command line — the hook-copy decision relies on them (TRD t40 §3-0): a script the shell exec'd has
    ///   its own command line · its subshell (fork) has the parent's executable and command line · a `sleep` the
    /// script exec'd differs. The shell execs one command after the gate (`read _`) — handed over without a fork like the hook's `-c "bash
    ///   x.sh"` so everything is born inside the Job. Launched without a console (shell, script, subshell, `sleep`: four).
    #[test]
    #[ignore = "needs Git Bash (C:\\Program Files\\Git\\usr\\bin\\bash.exe)"]
    fn msys_births_carry_exec_fork_and_foreign_command_lines() {
        use std::os::windows::process::CommandExt;
        const BASH: &str = r"C:\Program Files\Git\usr\bin\bash.exe";
        assert!(
            std::path::Path::new(BASH).exists(),
            "{BASH} is missing — the bash on PATH is not used instead"
        );
        let script = std::env::temp_dir().join(format!("t40-facts-{}.sh", std::process::id()));
        // A non-interactive shell redirects a background command's stdin to /dev/null — the subshell lives to the end only if it receives
        //   the pipe as fd 3 and waits on it.
        std::fs::write(
            &script,
            "exec 3<&0\n( read _ <&3 ) &\nexec /usr/bin/sleep 30\n",
        )
        .expect("write the script");
        let script_arg = script.to_string_lossy().replace('\\', "/");
        let script_name = script
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .into_owned();

        let job = JobObjectHandle::new().expect("create Job");
        // Call `/usr/bin` by absolute path — `usr\bin\bash.exe`, started without the Git launcher, has no `/usr/bin` in `PATH`
        // (measured).
        let mut shell = Command::new(BASH)
            .args(["-c", &format!("read _; exec /usr/bin/bash {script_arg}")])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS.0)
            .spawn()
            .expect("launch bash");
        let root = shell.id();
        job.assign(root).expect("join the Job");
        // The subshell's `read _` waits on this pipe — hold it to the end.
        let mut gate = shell.stdin.take().expect("stdin pipe");
        let shell_pin = job
            .pin_member(root, false)
            .expect("pin")
            .expect("our member");

        let mut held = None;
        job.watch_births(|port| {
            held = Some(port);
            Ok(())
        })
        .expect("attach");
        let port = held.expect("start received the port");
        gate.write_all(b"go\n").expect("gate");

        // Pin as soon as it is born — open the short-lived fork before it ends.
        let mut births: Vec<(u32, PinnedMember)> = Vec::new();
        let find = |births: &[(u32, PinnedMember)]| {
            let runs =
                |m: &PinnedMember, exe: &str| m.facts().image.to_ascii_lowercase().ends_with(exe);
            let (script_pid, script) = births
                .iter()
                .find(|(_, m)| m.facts().ppid == root && runs(m, "\\bash.exe"))?;
            let (_, fork) = births
                .iter()
                .find(|(_, m)| m.facts().ppid == *script_pid && runs(m, "\\bash.exe"))?;
            let (_, sleep) = births
                .iter()
                .find(|(_, m)| m.facts().ppid == *script_pid && runs(m, "\\sleep.exe"))?;
            Some((
                script.facts().clone(),
                fork.facts().clone(),
                sleep.facts().clone(),
            ))
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        let (script_facts, fork_facts, sleep_facts) = loop {
            if let Some(found) = find(&births) {
                break found;
            }
            assert!(
                Instant::now() < deadline,
                "did not see all of the script · subshell · sleep within 10 seconds: {:#?}",
                births
                    .iter()
                    .map(|(pid, m)| (pid, m.facts()))
                    .collect::<Vec<_>>()
            );
            if let PortOutcome::Joined(pid) =
                port.next(Duration::from_millis(100)).expect("take out")
            {
                if pid != root {
                    if let Some(member) = job.pin_member(pid, false).expect("pin") {
                        births.push((pid, member));
                    }
                }
            }
        };
        let shell_facts = shell_pin.facts().clone();

        assert!(
            shell_facts.cmdline.contains("exec /usr/bin/bash"),
            "shell: {shell_facts:?}"
        );
        assert!(
            script_facts.cmdline.contains(&script_name)
                && script_facts.cmdline != shell_facts.cmdline,
            "the exec'd script does not have its own command line: {script_facts:?} / {shell_facts:?}"
        );
        assert_eq!(
            fork_facts.image, script_facts.image,
            "subshell: {fork_facts:?}"
        );
        assert_eq!(
            fork_facts.cmdline, script_facts.cmdline,
            "the subshell is not a copy of the script's command line"
        );
        assert!(
            sleep_facts.cmdline.contains("sleep") && sleep_facts.cmdline != script_facts.cmdline,
            "sleep has the script's command line: {sleep_facts:?}"
        );

        // Detach before letting go of the port (the BirthPort rule).
        job.unwatch_births().expect("detach");
        job.terminate(1).expect("end the Job");
        drop(gate);
        let _ = shell.wait();
        let _ = std::fs::remove_file(&script);
    }
}

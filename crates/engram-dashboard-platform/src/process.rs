//! PID liveness · process start time (creation time) query and its three outcomes (known, gone, unreadable) · one process table (pid,
//!   ppid) · child PID enumeration · identities of live processes under one root
//! ([`subtree`]) · whether one identity is still running ([`presence`]) and ending it only if
//!   it is ([`terminate_if_same`]).
//!
//! "Is that PID still that process" is decided in several crates (`daemon` portfile stale decision and its own start time in daemon.json,
//!   the shell's `discovery`, `agent`'s codex child identity); all look here instead of keeping a copy
//! — callers: `rg "engram_dashboard_platform::process" crates src-tauri`. ★Do not move it back into the agent runtime★ — consumers outside
//!   agent would depend on the whole runtime (the state ADR-0175 §Context measured).
//!
//! ★Why creation time too★: the OS reuses PIDs; if the daemon dies and another process gets its PID, "PID alive" alone is a false-live. So
//!   the decision is "PID alive AND its current creation time == the recorded value", which
//! tells PID reuse apart directly.
//!
//! Unix (ADR-0430): existence is `kill(pid, 0)` (`ESRCH` = gone, `EPERM` = exists); the start time is Linux `/proc/<pid>/stat`
//!   (folded with the boot id) or macOS `proc_pidinfo`, read only after `kill` said the pid exists. A zombie (exited, not yet
//!   reaped) reads gone for liveness ([`pid_alive`], [`presence`], [`terminate_if_same`]) but [`process_start`] still reads its
//!   start time — as Windows reads an exited process whose object someone holds. The process table and [`child_pids`] are
//!   placeholders there.

// ADR-0266

/// The result of asking one PID's start time — "could not read" is not lumped into one branch.
/// - `Known` = the creation time of the process with that PID (scale of [`process_creation_time`]). ★Even if it ended, while someone holds
///   the handle (the process object remains) it is `Known`★ — not "alive".
/// - `Gone` = no process object with that number now (Windows: only when the open failure is 87; unix: `kill(pid, 0)` answers `ESRCH`,
///   or the PID is above `i32::MAX`, which no unix process can have).
/// - `Unknown` = existence unknown — could not open (rights or other reason) or the time query failed; PID 0 lands here too, and on
///   unix a hidden or missing `/proc` entry (Linux `hidepid`) or a refused `proc_pidinfo` (macOS `EPERM`).
// ADR-0257
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessStart {
    Known(u64),
    Gone,
    Unknown,
}

/// `Gone` stands only on a certain absence signal — the same single open-failure decision as `pid_alive` (only 87 is absence).
// ADR-0257
#[cfg(windows)]
pub fn process_start(pid: u32) -> ProcessStart {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    // The System Idle Process is alive but `OpenProcess` fails with 87 like absence — opening it would read as `Gone`.
    if pid == 0 {
        return ProcessStart::Unknown;
    }
    // SAFETY: open the PID handle with minimum rights.
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => h,
        Err(e) if alive_from_open_error(win32_from_hresult(e.code().0)) => {
            return ProcessStart::Unknown
        }
        Err(_) => return ProcessStart::Gone,
    };

    let created = creation_time_of(handle);
    // SAFETY: close the valid handle once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    match created {
        Some(created) => ProcessStart::Known(created),
        None => ProcessStart::Unknown,
    }
}

/// The creation time (the scale of [`process_creation_time`]) of the process behind an open handle; `None` = it could not be read.
#[cfg(windows)]
pub(crate) fn creation_time_of(handle: windows::Win32::Foundation::HANDLE) -> Option<u64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;

    let mut creation = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: a handle the caller keeps open + four FILETIME output pointers on the stack.
    unsafe { GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some(((creation.dwHighDateTime as u64) << 32) | (creation.dwLowDateTime as u64))
}

/// One `u64` per process, invariant for that process, different for a reused PID, ordered by creation within one OS (callers compare
///   order: the shell's `daemon_client::link::route::can_stop`, [`subtree`]). Windows = the high/low 32 bits of GetProcessTimes
///   lpCreationTime (FILETIME — 100 ns intervals since 1601-01-01 UTC) joined. Linux = a hash of `/proc/sys/kernel/random/boot_id` in the high 24 bits and the start
///   tick since boot (`/proc/<pid>/stat` field 22) in the low 40, so a record from another boot never matches and one boot keeps
///   creation order; never 0. macOS = `proc_pidinfo` start seconds × 10⁶ + microseconds (wall clock, like Windows). Values from
///   different OSes are never compared.
// ADR-0430
pub fn process_creation_time(pid: u32) -> Option<u64> {
    match process_start(pid) {
        ProcessStart::Known(start) => Some(start),
        ProcessStart::Gone | ProcessStart::Unknown => None,
    }
}

/// The value the daemon records in daemon.json.
pub fn current_process_start_time() -> Option<u64> {
    process_creation_time(std::process::id())
}

/// The current time from the precise system clock (`GetSystemTimePreciseAsFileTime`), on the scale of [`process_creation_time`] —
///   the "`Create` returned" instant of [`launched_identity`]. A coarse clock could read a tick before our own child's creation time.
// ADR-0445
#[cfg(windows)]
pub(crate) fn precise_now() -> u64 {
    use windows::Win32::System::SystemInformation::GetSystemTimePreciseAsFileTime;
    // SAFETY: takes no arguments and returns a FILETIME by value.
    let now = unsafe { GetSystemTimePreciseAsFileTime() };
    (u64::from(now.dwHighDateTime) << 32) | u64::from(now.dwLowDateTime)
}

/// The identity of the process a launch just created, from the pid the launch reported: `Some` only if, through one handle, that pid's
///   image is `exe` ([`same_image`]) and its creation time is not later than `not_after` (the instant the launch call returned, read
///   with [`precise_now`]). A pid that cannot be opened (the child already ended), whose image or creation time cannot be read, or
///   that another program took after our child ended (another image, or created after `not_after`) → `None`. Known limit: a
///   process of the same exe that took the pid before `not_after` passes (ADR-0445 residual (a)).
// ADR-0445
#[cfg(windows)]
pub fn launched_identity(
    pid: u32,
    exe: &std::path::Path,
    not_after: u64,
) -> Option<ProcessIdentity> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

    if pid == 0 {
        return None;
    }
    // SAFETY: opens only the query right.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let created = crate::group::creation_time(handle);
    let image = crate::group::image_path(handle);
    // SAFETY: closes the handle just opened, once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    let (created, image) = (created?, image?);
    let accepted = accept_launched(
        same_image(std::path::Path::new(&image), exe),
        created,
        not_after,
    );
    accepted.then_some(ProcessIdentity {
        pid,
        start_time: created,
    })
}

/// The rule of [`launched_identity`] without the OS: our own image, created no later than the launch call returned (equal passes —
///   one clock tick can hold both).
#[cfg_attr(not(windows), allow(dead_code))]
fn accept_launched(same_image: bool, created: u64, not_after: u64) -> bool {
    same_image && created <= not_after
}

/// Do two paths name the same file — by file identity (volume + file id, so case, 8.3 names and junctions all agree), or, when
///   either identity cannot be read, by the canonical paths compared without case. An identity that differs is final.
#[cfg_attr(not(windows), allow(dead_code))]
fn same_image(image: &std::path::Path, exe: &std::path::Path) -> bool {
    match (
        crate::fs::file_identity(image),
        crate::fs::file_identity(exe),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => match (std::fs::canonicalize(image), std::fs::canonicalize(exe)) {
            (Ok(a), Ok(b)) => {
                a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
            }
            _ => false,
        },
    }
}

/// A windows-rs `OpenProcess` failure is a `windows::core::Error` whose `.code().0` is an `HRESULT_FROM_WIN32` HRESULT
///   (INVALID_PARAMETER=0x80070057, ACCESS_DENIED=0x80070005); the low 16 bits of a FACILITY_WIN32 (0x7)
/// HRESULT are the win32 code, recovered with `hr & 0xFFFF` (a non-win32 facility gives a meaningless value, but OpenProcess failures are
///   win32 in practice and the caller's classification absorbs it into the conservative default).
#[cfg(windows)]
pub(crate) fn win32_from_hresult(hr: i32) -> u32 {
    (hr as u32) & 0xFFFF
}

/// ★Why branch per code (false-live bug)★: every OpenProcess failure used to count as live (`Err(_) => true`), so "no such process"
///   (ERROR_INVALID_PARAMETER) read as alive → the app tried to attach to a dead daemon and stuck on
/// 'reconnecting'. Tell absence from lack of rights:
///   - ERROR_INVALID_PARAMETER(87) = no process with that PID → dead(false).
///   - ERROR_ACCESS_DENIED(5) = exists but we lack the right to open → live(true).
///   - any other failure = cause unknown → conservatively live(true) (judging a live daemon dead would throw it away).
/// ★Absence is narrowed to 87 alone (intentional asymmetry)★: MS does not guarantee a dead PID's OpenProcess failure is always 87 (a
///   just-terminated zombie or permission boundary may give ERROR_NOT_FOUND(1168) etc.); guessing more
/// dead codes risks a false-dead. Unlisted absence codes stay false-live — a partial reproduction of the old bug, no new false-dead, and
///   the creation-time comparison in `pid_alive_with_start_time` is a second defense, so no permanent
/// deadlock. Add codes only after measurement (no guesswork — spec poisoning).
#[cfg(windows)]
pub(crate) fn alive_from_open_error(win32_code: u32) -> bool {
    // Literals identical to the windows crate's ERROR_INVALID_PARAMETER.0 / ERROR_ACCESS_DENIED.0.
    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_INVALID_PARAMETER: u32 = 87;
    match win32_code {
        ERROR_INVALID_PARAMETER => false,
        ERROR_ACCESS_DENIED => true,
        _ => true,
    }
}

/// The sibling that ignores creation time — only the conservative fallback when start_time is unknown (0).
#[cfg(windows)]
pub fn pid_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    if pid == 0 {
        return false;
    }
    // SAFETY: open the PID handle with minimum rights.
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => h,
        Err(e) => return alive_from_open_error(win32_from_hresult(e.code().0)),
    };
    const STILL_ACTIVE: u32 = 259;
    let mut code: u32 = 0;
    // SAFETY: the valid handle just opened + an output pointer on the stack.
    let ok = unsafe { GetExitCodeProcess(handle, &mut code) }.is_ok();
    // SAFETY: close the valid handle once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !ok {
        return true; // Query failed → conservatively alive.
    }
    code == STILL_ACTIVE
}

/// Whether one process identity is still running — the three answers of [`presence`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Running: the creation time matches (or none was given) and the exit code is still `STILL_ACTIVE` (unix: not a zombie).
    Alive,
    /// Not that running process any more: open failed with 87 (unix: `kill` answered `ESRCH`, or a PID above `i32::MAX`), the creation time differs from a nonzero
    ///   `start_time` (number reused), or the process exited though someone holds its object (unix: a zombie).
    Gone,
    /// Cannot tell — any other open failure (access denied …) or a failed query (unix: the start time or state could not be read).
    ///   ★Never read it as gone★. PID 0 lands here too.
    Unknown,
}

/// Is `pid` still the running process born at `start_time` (scale of [`process_creation_time`]) — Windows: decided on **one handle**:
///   open, creation time, exit code; unix: `kill(pid, 0)`, then the state and start time from one read of the process record.
///   `start_time == 0` (unknown) skips the creation-time comparison,
/// so only 87 or the exit code can say gone. ★An exited process whose object someone holds is gone here★ — [`process_start`] still reads
///   its creation time (`Known`). Known residue: a process that exited with code 259
/// (`STILL_ACTIVE`) reads as running — the OS gives no other signal on this handle.
// TRD S21 trd-3-2-u5 R4
#[cfg(windows)]
pub fn presence(pid: u32, start_time: u64) -> Presence {
    use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    const STILL_ACTIVE: u32 = 259;

    fn decide(handle: HANDLE, start_time: u64) -> Presence {
        if start_time != 0 {
            let mut created = FILETIME::default();
            let mut exited = FILETIME::default();
            let mut kernel = FILETIME::default();
            let mut user = FILETIME::default();
            // SAFETY: a valid handle opened by the caller + four outputs on the stack.
            if unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }
                .is_err()
            {
                return Presence::Unknown;
            }
            let created =
                (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
            if created != start_time {
                return Presence::Gone;
            }
        }
        let mut code = 0u32;
        // SAFETY: the same handle + an output on the stack.
        if unsafe { GetExitCodeProcess(handle, &mut code) }.is_err() {
            return Presence::Unknown;
        }
        if code == STILL_ACTIVE {
            Presence::Alive
        } else {
            Presence::Gone
        }
    }

    // The System Idle Process fails to open with 87 like an absent one (same guard as `process_start`).
    if pid == 0 {
        return Presence::Unknown;
    }
    // SAFETY: open the PID handle with minimum rights.
    let handle = match unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        Ok(h) => h,
        Err(e) if alive_from_open_error(win32_from_hresult(e.code().0)) => {
            return Presence::Unknown
        }
        Err(_) => return Presence::Gone,
    };
    let answer = decide(handle, start_time);
    // SAFETY: close the valid handle once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    answer
}

/// PID liveness decision (including the start-time comparison). true = alive (the very process we are looking for). Rules (M2 PID-reuse
///   defense) on [`presence`]: pid==0 → dead (the idle process cannot be our daemon);
/// [`Presence::Alive`] → live; [`Presence::Gone`] → dead (an exited process whose object is held is dead); [`Presence::Unknown`] → live
///   only when expected_start==0 (unknown; old daemon.json compatibility —
/// the creation time cannot be compared, so **decide conservatively**, do not label an old file stale), dead with a nonzero expected_start.
pub fn pid_alive_with_start_time(pid: u32, expected_start: u64) -> bool {
    if pid == 0 {
        return false;
    }
    match presence(pid, expected_start) {
        Presence::Alive => true,
        Presence::Gone => false,
        Presence::Unknown => expected_start == 0,
    }
}

/// ★Why it is needed★: the AgentInfo/WS protocol does not expose the PTY child's PID (hands/brain separation), but the real-process
///   isolation test (kill the daemon .exe → the PTY child dies with it) must confirm by PID that the
/// launched child died; the only way to learn it from outside is enumerating the OS process tree. best-effort: an empty Vec on
///   snapshot/walk failure. ★The ppid is not checked against the parent's identity★: Windows keeps a dead parent's PID as the
///   child's ppid, so when that PID is reused, the new process "has" those older children (seen: boot-time csrss/winlogon under a test's
///   cmd.exe). [`subtree`] rejects a child born before its parent (an equal timestamp passes; best-effort) — use it when older processes must
///   not count.
pub fn child_pids(parent: u32) -> Vec<u32> {
    if parent == 0 {
        return Vec::new();
    }
    process_parent_table()
        .unwrap_or_default()
        .into_iter()
        .filter(|&(_, ppid)| ppid == parent)
        .map(|(pid, _)| pid)
        .collect()
}

/// `(pid, ppid)` of all processes currently running — [`process_table`] without the names.
// ADR-0257
pub fn process_parent_table() -> Option<Vec<(u32, u32)>> {
    Some(
        process_table()?
            .into_iter()
            .map(|row| (row.pid, row.ppid))
            .collect(),
    )
}

/// One line of [`process_table`]. `name` = the file name of its program (`ping.exe`), no folder.
struct ProcessRow {
    pid: u32,
    ppid: u32,
    name: String,
}

/// The names of the programs `parent` runs now, its console host left out; empty when `parent` itself is gone. `None` = not known (the
///   process table did not read, or this OS has none) — not "nothing runs".
/// A process born before `parent` is not its child (the ppid caveat of [`child_pids`]); one whose start time cannot be read counts,
///   because the caller asks whether something runs.
// ADR-0603
pub fn programs_run_by(parent: ProcessIdentity) -> Option<Vec<String>> {
    let table = process_table()?;
    if process_creation_time(parent.pid) != Some(parent.start_time) {
        return Some(Vec::new());
    }
    Some(
        table
            .into_iter()
            .filter(|row| row.ppid == parent.pid && !is_console_host(&row.name))
            .filter(|row| {
                process_creation_time(row.pid).is_none_or(|born| born >= parent.start_time)
            })
            .map(|row| row.name)
            .collect(),
    )
}

/// Whether `program` (a file name or a path) is the console host: the process Windows starts beside a program that gets a console of its
///   own. It is linked as a window program, runs nothing of its own and ends with the last program on its console.
// ADR-0604
pub fn is_console_host(program: &str) -> bool {
    let name = program.rsplit(['\\', '/']).next().unwrap_or(program);
    ["conhost.exe", "OpenConsole.exe"]
        .iter()
        .any(|host| name.eq_ignore_ascii_case(host))
}

/// All processes currently running — **one** Toolhelp snapshot. `None` = the list could not be read to the end (snapshot creation, first
///   entry, a walk error that is not "end"). ★It never returns a truncated list★ — a missing line would read as "that process does not
///   exist". The ppid caveat is as [`child_pids`].
// ADR-0257
#[cfg(windows)]
fn process_table() -> Option<Vec<ProcessRow>> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    // SAFETY: create a snapshot of all processes.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;

    let mut entry = PROCESSENTRY32W {
        dwSize: core::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut read_all = || {
        // SAFETY: a valid snapshot handle + an entry with dwSize filled in.
        unsafe { Process32FirstW(snapshot, &mut entry) }.ok()?;
        let mut rows = Vec::new();
        loop {
            let name = &entry.szExeFile;
            let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
            rows.push(ProcessRow {
                pid: entry.th32ProcessID,
                ppid: entry.th32ParentProcessID,
                name: String::from_utf16_lossy(&name[..len]),
            });
            // SAFETY: the same valid handle + entry.
            match unsafe { Process32NextW(snapshot, &mut entry) } {
                Ok(()) => {}
                Err(e) if list_ended(e.code().0) => return Some(rows),
                Err(_) => return None,
            }
        }
    };
    let table = read_all();
    // SAFETY: close the valid handle that CreateToolhelp32Snapshot returned, exactly once.
    unsafe {
        let _ = CloseHandle(snapshot);
    }
    table
}

/// Is a single failure of `Process32NextW` the end of the list. windows-rs wraps it as `HRESULT_FROM_WIN32(GetLastError())` and the end is
///   the single `ERROR_NO_MORE_FILES`(18) — anything else means the list was cut off midway.
#[cfg(any(windows, test))]
fn list_ended(hr: i32) -> bool {
    const HRESULT_FROM_ERROR_NO_MORE_FILES: i32 = 0x8007_0012_u32 as i32;
    hr == HRESULT_FROM_ERROR_NO_MORE_FILES
}

// ── identity list under a root ──────────────────────────────────────────────────────────

/// The identity of one process — one process under a root as returned by [`subtree`]. ★The two fields are compared **together**★ — the OS
///   reuses PIDs, so a PID-only match takes someone else's process for that one
/// (ADR-0218 decision 2); this type has no helper taking out only `pid`. [`crate::file_holders::Holder`] has the same shape but means "a
///   process that has a file open" — do not merge them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Process start time — the same scale as the value [`process_creation_time`] returns.
    pub start_time: u64,
}

/// The identities of `root` and all **live** descendants under it.
/// - ★If `root`'s start time differs from `root_start_time`, the result is an **empty list**★ — that PID is no longer the process the
///   caller knows (died or reused); walking without confirming the root would return someone else's tree.
/// - **Descendants' start times are read now** (no value known beforehand), so the identity returned is always "the process holding that
///   PID at this moment"; a PID reused between enumeration and comparison differs in start time and is filtered.
/// - ★**An entry born before its parent is not a descendant — discard it**★ (the only **semantic** rule). The ppid in [`child_pids`] stays
///   after the parent dies, so if the parent dies and that PID is reused by the root or a descendant,
///   the orphan is enumerated as a child of the reused PID; it was born **before** the process now holding the PID, so this comparison
///   filters it. The root itself dying and the number passing on again is stopped by the first item.
///   ★The same time (`==`) passes★ — a parent and child within one FILETIME tick can really exist; only one **born earlier** is blocked.
/// - ★**Three cases this rule cannot filter — not "closed"**★ (the caller decides whether to accept them): 1. **PID reuse between
///   enumeration and start-time read** (separate syscalls, no atomic fix; microsecond window)
///   2. **the same tick (`==`)** 3. **explicit parent assignment** — `PROC_THREAD_ATTRIBUTE_PARENT_PROCESS` lets someone else's process be
///   born **after** the root yet carry the root's PID as ppid.
/// - An entry whose start time cannot be read is **left out and not descended into** — with half the identity missing the comparison
///   collapses to PID alone and the order rule has no basis, so the branch would be unverified.
/// - `root_start_time == 0` (unknown) → empty list (same reason). **best-effort**: on enumeration failure it returns less and raises no
///   error — a short list does not confirm "nothing under it".
/// - ★No depth limit — **an identity already seen is not descended into again**★: a dead parent's PID stays as its children's ppid (and
///   can be reused), so cycle-looking shapes appear, and without a visited mark it would never finish. ★The mark's key is the **identity**, not the PID★ —
///   keyed by PID, a reused PID would be skipped as "already seen" and a **different** process with that number would go unseen.
pub fn subtree(root: u32, root_start_time: u64) -> Vec<ProcessIdentity> {
    if root == 0 || root_start_time == 0 {
        return Vec::new();
    }
    if process_creation_time(root) != Some(root_start_time) {
        return Vec::new();
    }

    walk(
        ProcessIdentity {
            pid: root,
            start_time: root_start_time,
        },
        &|pid| {
            child_pids(pid)
                .into_iter()
                .filter_map(|child| {
                    process_creation_time(child).map(|start_time| ProcessIdentity {
                        pid: child,
                        start_time,
                    })
                })
                .collect()
        },
    )
}

/// **Only the rules** of [`subtree`] — the OS is behind `children` (ADR-0012); the reasons for the two rules (discard one born before its
///   parent, do not descend again into a seen **identity**) are in the [`subtree`] doc.
/// `children` gives entries **with unreadable identities already filtered out** — an entry without an identity has no order criterion, so
///   that filtering is outside this rule.
fn walk(
    root: ProcessIdentity,
    children: &dyn Fn(u32) -> Vec<ProcessIdentity>,
) -> Vec<ProcessIdentity> {
    let mut out = vec![root];
    let mut visited = vec![root];
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for child in children(parent.pid) {
            if child.start_time < parent.start_time {
                continue;
            }
            if visited.contains(&child) {
                continue;
            }
            visited.push(child);
            frontier.push(child);
            out.push(child);
        }
    }
    out
}

/// Ends that PID if it is still the very process born at `start_time` (start time on the scale of [`process_creation_time`]) and still
///   running. Start-time check, liveness check and ending go through the **same handle** — while it is
/// held the PID cannot pass to someone else, so a wrong process cannot be killed after checking. Descendants are not touched. `Ok(true)` =
///   ending handed off (no wait) · `Ok(false)` = not that process (absent, start time differs,
/// already ended) · `Err` = could not open, read or end (access denied, ending by itself between check and ending) — not killed.
/// Unix = `SIGKILL`; a zombie is "already ended" (`Ok(false)`); PID 0 and PIDs above `i32::MAX` are `Err` before any system call.
///   Linux pins the process with `pidfd_open` before the start-time check and signals through that descriptor, so a PID reused after
///   the check is never hit; where `pidfd_open` is unavailable or blocked (`ENOSYS`, `EPERM` — kernel < 5.3, seccomp), and on macOS,
///   the start time is re-checked right before `kill` and a PID reused in between can be hit (ADR-0430 amends ADR-0343 decision 3).
// ADR-0343, ADR-0430
#[cfg(windows)]
pub fn terminate_if_same(pid: u32, start_time: u64) -> std::io::Result<bool> {
    use windows::core::HRESULT;
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, FILETIME, HANDLE};
    use windows::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, TerminateProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };
    const STILL_ACTIVE: u32 = 259;

    fn decide(handle: HANDLE, start_time: u64) -> windows::core::Result<bool> {
        let mut created = FILETIME::default();
        let mut exited = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: a valid handle opened by the caller + four outputs on the stack.
        unsafe { GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) }?;
        let created = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        if created != start_time {
            return Ok(false);
        }
        let mut code = 0u32;
        // SAFETY: the same handle + stack output.
        unsafe { GetExitCodeProcess(handle, &mut code) }?;
        if code != STILL_ACTIVE {
            return Ok(false);
        }
        // SAFETY: the same handle — it was opened with the terminate right.
        unsafe { TerminateProcess(handle, 1) }?;
        Ok(true)
    }

    let access = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE;
    // SAFETY: opens only the query and terminate rights.
    let handle = match unsafe { OpenProcess(access, false, pid) } {
        Ok(h) => h,
        Err(e) if e.code() == HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) => return Ok(false),
        Err(e) => return Err(std::io::Error::other(format!("open PID {pid}: {e}"))),
    };
    let outcome = decide(handle, start_time)
        .map_err(|e| std::io::Error::other(format!("check · end PID {pid}: {e}")));
    // SAFETY: closes the handle opened above, once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    outcome
}

// ── unix ─────────────────────────────────────────────────────────────────────────

/// Placeholder: the process table is not read on unix (ADR-0430 leaves it for a later part), so [`child_pids`] is empty there and
///   [`programs_run_by`] does not know.
#[cfg(not(windows))]
fn process_table() -> Option<Vec<ProcessRow>> {
    None
}

#[cfg(unix)]
pub fn process_start(pid: u32) -> ProcessStart {
    match probe(pid) {
        UnixProbe::Running(start) | UnixProbe::Zombie(start) => ProcessStart::Known(start),
        UnixProbe::Gone => ProcessStart::Gone,
        UnixProbe::Unknown => ProcessStart::Unknown,
    }
}

/// The sibling that ignores the start time. A pid that exists but whose record cannot be read is alive (conservative, as Windows
///   answers for a process it cannot open); PID 0 and PIDs above `i32::MAX` are not.
#[cfg(unix)]
pub fn pid_alive(pid: u32) -> bool {
    match probe(pid) {
        UnixProbe::Running(_) => true,
        UnixProbe::Zombie(_) | UnixProbe::Gone => false,
        UnixProbe::Unknown => signal_target(pid).is_some(),
    }
}

// ADR-0430: the zombie rule comes before the start-time match.
#[cfg(unix)]
pub fn presence(pid: u32, start_time: u64) -> Presence {
    match probe(pid) {
        UnixProbe::Running(start) if start_time == 0 || start == start_time => Presence::Alive,
        UnixProbe::Running(_) | UnixProbe::Zombie(_) | UnixProbe::Gone => Presence::Gone,
        UnixProbe::Unknown => Presence::Unknown,
    }
}

#[cfg(unix)]
pub fn terminate_if_same(pid: u32, start_time: u64) -> std::io::Result<bool> {
    let Some(target) = signal_target(pid) else {
        return Err(not_one_process(pid));
    };
    #[cfg(target_os = "linux")]
    if let Some(answer) = terminate_through_pidfd(target, start_time) {
        return answer;
    }
    // ADR-0430: the check-then-kill window ADR-0343 decision 3 otherwise forbids — macOS has no pidfd.
    if !same_running(target, start_time)? {
        return Ok(false);
    }
    // SAFETY: `target` is a positive pid (one process, never a group); `kill` only reads its arguments.
    signal_answer(unsafe { libc::kill(target, libc::SIGKILL) })
}

/// Linux: pins the process with a pidfd before the check, then signals through it — if the pid passed to another process after
///   the pidfd opened, the descriptor still names the first one and the signal finds it gone (`ESRCH`), so nobody else is hit.
///   `None` = no pidfd here (`ENOSYS`, `EPERM`): the caller falls back to check-then-kill.
// ADR-0343, ADR-0430
#[cfg(target_os = "linux")]
fn terminate_through_pidfd(target: libc::pid_t, start_time: u64) -> Option<std::io::Result<bool>> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // SAFETY: `pidfd_open(pid, flags)` reads two integers and returns a new descriptor or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, target, 0) };
    if fd < 0 {
        let e = std::io::Error::last_os_error();
        return match e.raw_os_error() {
            Some(libc::ENOSYS | libc::EPERM) => None,
            Some(libc::ESRCH | libc::EINVAL) => Some(Ok(false)),
            _ => Some(Err(e)),
        };
    }
    // SAFETY: `fd` is the descriptor just opened; nothing else owns it, and `OwnedFd` closes it on every path.
    let pidfd = unsafe { OwnedFd::from_raw_fd(fd as std::os::fd::RawFd) };
    Some(same_running(target, start_time).and_then(|same| {
        if !same {
            return Ok(false);
        }
        // SAFETY: an open pidfd, a signal number, no `siginfo`, no flags.
        signal_answer(unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                pidfd.as_raw_fd(),
                libc::SIGKILL,
                std::ptr::null_mut::<libc::siginfo_t>(),
                0u32,
            )
        } as libc::c_int)
    }))
}

/// Is `pid` still the running process born at `start_time` — a zombie or a gone pid is not; an unreadable one is `Err`.
#[cfg(unix)]
fn same_running(pid: libc::pid_t, start_time: u64) -> std::io::Result<bool> {
    match probe(pid as u32) {
        UnixProbe::Running(start) => Ok(start == start_time),
        UnixProbe::Zombie(_) | UnixProbe::Gone => Ok(false),
        UnixProbe::Unknown => Err(std::io::Error::other(format!(
            "read the start time of PID {pid}"
        ))),
    }
}

/// A signal call's return: sent = `Ok(true)`, `ESRCH` (ended meanwhile) = `Ok(false)`, anything else = `Err`.
#[cfg(unix)]
fn signal_answer(returned: libc::c_int) -> std::io::Result<bool> {
    if returned == 0 {
        return Ok(true);
    }
    let e = std::io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ESRCH) => Ok(false),
        _ => Err(e),
    }
}

/// The error for a PID that does not name one process to signal (0, or above `i32::MAX` — negative as a `pid_t`).
#[cfg(unix)]
pub(crate) fn not_one_process(pid: u32) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("PID {pid} does not name one process"),
    )
}

/// `pid` as a positive `pid_t` — `None` for 0 and numbers above `i32::MAX`: `kill(0, …)` reaches our own process group and a
///   negative number a whole group.
// ADR-0430
#[cfg(unix)]
pub(crate) fn signal_target(pid: u32) -> Option<libc::pid_t> {
    libc::pid_t::try_from(pid).ok().filter(|&target| target > 0)
}

/// What one look at a pid says on unix, before the zombie and start-time rules of the public answers.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnixProbe {
    /// A process that has not exited holds the pid; its start time.
    Running(u64),
    /// An exited process its parent has not reaped yet holds the pid; its start time.
    Zombie(u64),
    /// No process holds the pid — or it is above `i32::MAX`, which no process can have.
    Gone,
    /// Existence or the record could not be read — or the pid is 0.
    Unknown,
}

/// `kill(pid, 0)` decides existence first; only then is the record read (ADR-0257: gone only on a certain absence).
// ADR-0257, ADR-0430
#[cfg(unix)]
pub(crate) fn probe(pid: u32) -> UnixProbe {
    let Some(target) = signal_target(pid) else {
        // A pid above `i32::MAX` cannot exist (`pid_t` is 32-bit signed) — a certain absence; PID 0 stays unknown, as on Windows.
        return if pid == 0 {
            UnixProbe::Unknown
        } else {
            UnixProbe::Gone
        };
    };
    match exists(target) {
        Some(true) => read_record(target),
        Some(false) => UnixProbe::Gone,
        None => UnixProbe::Unknown,
    }
}

/// `kill(pid, 0)`: `Some(true)` = exists (allowed, or `EPERM` — someone else's), `Some(false)` = `ESRCH`, `None` = any other failure.
#[cfg(unix)]
fn exists(target: libc::pid_t) -> Option<bool> {
    // SAFETY: signal 0 sends nothing — it only checks the pid; `target` is positive.
    if unsafe { libc::kill(target, 0) } == 0 {
        return Some(true);
    }
    match std::io::Error::last_os_error().raw_os_error() {
        Some(libc::EPERM) => Some(true),
        Some(libc::ESRCH) => Some(false),
        _ => None,
    }
}

/// Linux: one read of `/proc/<pid>/stat` — its state letter and start tick, folded with the boot id.
#[cfg(target_os = "linux")]
fn read_record(target: libc::pid_t) -> UnixProbe {
    use std::io::Read;
    let mut stat = Vec::new();
    let read = std::fs::File::open(format!("/proc/{target}/stat"))
        .and_then(|mut file| file.read_to_end(&mut stat));
    if let Err(e) = read {
        return match e.raw_os_error() {
            // A read of an open record fails like this when the process died meanwhile.
            Some(libc::ESRCH) => UnixProbe::Gone,
            // `kill` said it exists, so a missing entry is a death in between — or `hidepid` / no `/proc` (ADR-0257: ask again).
            Some(libc::ENOENT) if exists(target) == Some(false) => UnixProbe::Gone,
            _ => UnixProbe::Unknown,
        };
    }
    let Some((state, ticks)) = parse_stat(&stat) else {
        return UnixProbe::Unknown;
    };
    let Ok(boot_id) = std::fs::read("/proc/sys/kernel/random/boot_id") else {
        return UnixProbe::Unknown;
    };
    let start = fold_start(boot_hash(&boot_id), ticks);
    // `Z` = zombie; `X` = dead, only ever seen in the instant before the entry goes.
    if matches!(state, b'Z' | b'X') {
        UnixProbe::Zombie(start)
    } else {
        UnixProbe::Running(start)
    }
}

/// macOS: one `proc_pidinfo(PROC_PIDTBSDINFO)` with zombies included (argument 1 — without it a zombie answers `ESRCH`).
#[cfg(target_os = "macos")]
fn read_record(target: libc::pid_t) -> UnixProbe {
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: `proc_bsdinfo` is plain integers and arrays — all-zero is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a writable buffer of exactly `size` bytes that outlives the call.
    let written = unsafe {
        libc::proc_pidinfo(
            target,
            libc::PROC_PIDTBSDINFO,
            1,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    if written <= 0 {
        return match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) => UnixProbe::Gone,
            _ => UnixProbe::Unknown,
        };
    }
    if written != size {
        return UnixProbe::Unknown;
    }
    let start = info
        .pbi_start_tvsec
        .saturating_mul(1_000_000)
        .saturating_add(info.pbi_start_tvusec);
    if start == 0 {
        return UnixProbe::Unknown;
    }
    if info.pbi_status == libc::SZOMB {
        UnixProbe::Zombie(start)
    } else {
        UnixProbe::Running(start)
    }
}

/// Other unix systems: no record reader — existence alone is known.
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn read_record(_target: libc::pid_t) -> UnixProbe {
    UnixProbe::Unknown
}

/// The state letter (field 3) and start tick since boot (field 22) of a `/proc/<pid>/stat` line. Field 2, the command name in
///   parentheses, may hold spaces and `)`, so fields are counted after the **last** `)`.
#[cfg(any(target_os = "linux", test))]
fn parse_stat(stat: &[u8]) -> Option<(u8, u64)> {
    let close = stat.iter().rposition(|&byte| byte == b')')?;
    let rest = std::str::from_utf8(&stat[close + 1..]).ok()?;
    let mut fields = rest.split_ascii_whitespace();
    let state = fields.next()?.bytes().next()?;
    // Fields 4..=21 are skipped — 18 of them.
    let ticks = fields.nth(18)?.parse().ok()?;
    Some((state, ticks))
}

/// Bits of the Linux start value that hold the start tick — about 348 years at 100 Hz.
#[cfg(any(target_os = "linux", test))]
const TICK_BITS: u32 = 40;

/// The Linux start value: the boot hash above the tick, so values of one boot keep creation order and a value from another boot
///   differs (a 24-bit hash collision with the same pid and tick can still match — accepted, ADR-0430).
#[cfg(any(target_os = "linux", test))]
fn fold_start(boot_hash: u32, ticks: u64) -> u64 {
    (u64::from(boot_hash) << TICK_BITS) | (ticks & ((1 << TICK_BITS) - 1))
}

/// A 24-bit hash of the boot id text, never 0 (so a start value is never 0, which callers read as unknown). FNV-1a, written out
///   here because the value is stored in `daemon.json` and compared by another build — std's hasher may change between releases.
#[cfg(any(target_os = "linux", test))]
fn boot_hash(boot_id: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &byte in boot_id.trim_ascii() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    ((hash >> 24) ^ (hash & 0x00FF_FFFF)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pid_zero_is_not_alive() {
        assert!(!pid_alive(0));
        assert!(!pid_alive_with_start_time(0, 0));
        assert!(!pid_alive_with_start_time(0, 12345));
        assert_eq!(process_creation_time(0), None);
    }

    #[test]
    fn current_process_is_alive_with_matching_start_time() {
        let pid = std::process::id();
        let start = current_process_start_time().expect("own creation time can be queried");
        assert!(start != 0, "creation time must not be 0");
        assert!(pid_alive_with_start_time(pid, start), "self is live");
        assert!(pid_alive(pid), "self is live by PID alone too");
    }

    #[test]
    fn current_pid_with_wrong_start_time_is_dead() {
        let pid = std::process::id();
        let real = current_process_start_time().unwrap();
        let wrong = real.wrapping_add(1);
        assert!(
            !pid_alive_with_start_time(pid, wrong),
            "dead on creation time mismatch (PID reuse defense)"
        );
    }

    #[cfg(windows)]
    #[test]
    fn child_pids_parent_zero_is_empty() {
        assert!(child_pids(0).is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn child_pids_finds_spawned_child() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 3 127.0.0.1 > NUL"]) // A briefly living child
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("cmd.exe spawn");
        let child_pid = child.id();
        let me = std::process::id();

        // There may be a slight delay before ppid is reflected, so poll briefly.
        let mut found = false;
        for _ in 0..50 {
            if child_pids(me).contains(&child_pid) {
                found = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            found,
            "the spawned child PID ({child_pid}) must appear in child_pids({me})"
        );
    }

    // ── process table · three outcomes of start time (ADR-0257) ──────────────────────────────────────

    #[test]
    fn only_no_more_files_ends_the_list() {
        assert!(list_ended(0x8007_0012_u32 as i32));
        assert!(
            !list_ended(0x8007_0005_u32 as i32),
            "ACCESS_DENIED = truncated"
        );
        assert!(
            !list_ended(0x8007_0018_u32 as i32),
            "BAD_LENGTH = truncated"
        );
        assert!(
            !list_ended(0),
            "a failure with an empty GetLastError = truncated"
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_end_code_is_the_shape_windows_rs_gives() {
        use windows::core::HRESULT;
        use windows::Win32::Foundation::ERROR_NO_MORE_FILES;
        assert!(list_ended(HRESULT::from_win32(ERROR_NO_MORE_FILES.0).0));
    }

    #[test]
    fn pid_zero_start_is_unknown_not_gone() {
        assert_eq!(process_start(0), ProcessStart::Unknown);
    }

    #[cfg(windows)]
    #[test]
    fn the_table_lists_a_spawned_child_with_its_parent() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping -n 3 127.0.0.1 > NUL"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("cmd.exe spawn");
        let row = (child.id(), std::process::id());

        let mut found = false;
        for _ in 0..50 {
            let table = process_parent_table().expect("one snapshot");
            if table.contains(&row) {
                found = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(
            found,
            "the launched child's row {row:?} is not in the table"
        );
    }

    #[cfg(windows)]
    #[test]
    fn an_exited_pid_starts_as_gone() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "exit"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("cmd.exe spawn");
        let pid = child.id();
        // Our handle pins the process object, so it can be read even after it has ended.
        let ProcessStart::Known(start) = process_start(pid) else {
            panic!("could not read the held child's start time");
        };
        let _ = child.wait();
        drop(child);

        // Other handles (console host etc.) may be released late, so wait until the old identity disappears.
        let mut now = process_start(pid);
        for _ in 0..100 {
            if now != ProcessStart::Known(start) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            now = process_start(pid);
        }
        match now {
            ProcessStart::Gone => {}
            // The number has already passed to someone else — the old identity has disappeared all the same (PID reuse cannot be prevented).
            ProcessStart::Known(other) if other != start => {}
            other => panic!("ended PID {pid} read as {other:?}"),
        }
    }

    /// TRD S21 trd-3-2-u5 R4: a process that exited while we still hold its object is not alive — its creation time still reads, so a
    ///   creation-time check alone called it live.
    #[cfg(windows)]
    #[test]
    fn an_exited_process_whose_object_is_held_is_gone() {
        let mut child = crate::testing::spawn_gated_cmd("rem", 0);
        let pid = child.id();
        let start = process_creation_time(pid).expect("start time");
        assert_eq!(presence(pid, start), Presence::Alive);
        assert_eq!(presence(pid, 0), Presence::Alive);
        assert!(pid_alive_with_start_time(pid, start));

        crate::testing::open_gate(&mut child);
        let _ = child.wait();
        // `child` still holds the handle, so the process object (and its creation time) stays readable.
        assert_eq!(process_start(pid), ProcessStart::Known(start));

        assert_eq!(presence(pid, start), Presence::Gone);
        assert_eq!(
            presence(pid, 0),
            Presence::Gone,
            "the exit code decides without a start time"
        );
        assert!(!pid_alive_with_start_time(pid, start));
        assert!(!pid_alive_with_start_time(pid, 0));
        drop(child);
    }

    #[test]
    fn presence_of_a_reused_number_is_gone_and_pid_zero_is_unknown() {
        let me = std::process::id();
        let start = current_process_start_time().unwrap();
        assert_eq!(presence(me, start), Presence::Alive);
        assert_eq!(
            presence(me, start.wrapping_add(1)),
            Presence::Gone,
            "a nonzero start time that differs = another process on that number"
        );
        assert_eq!(
            presence(0, start),
            Presence::Unknown,
            "PID 0 is never read as gone"
        );
    }

    /// A different start time does not kill; only the same identity kills — after the ending even the same identity is "not that process".
    #[cfg(windows)]
    #[test]
    fn terminate_if_same_ends_only_the_matching_identity() {
        let mut child = crate::testing::spawn_gated_cmd("rem", 0);
        let pid = child.id();
        let start = process_creation_time(pid).expect("start time");

        let other = terminate_if_same(pid, start + 1);
        let alive_after_other = pid_alive(pid);
        let same = terminate_if_same(pid, start);
        let _ = child.kill();
        let _ = child.wait();
        let after_exit = terminate_if_same(pid, start);

        assert!(matches!(other, Ok(false)), "{other:?}");
        assert!(
            alive_after_other,
            "killed it with an identity whose start time differs"
        );
        assert!(matches!(same, Ok(true)), "{same:?}");
        assert!(matches!(after_exit, Ok(false)), "{after_exit:?}");
    }

    #[test]
    fn unknown_start_time_falls_back_to_pid_liveness() {
        let pid = std::process::id();
        assert!(
            pid_alive_with_start_time(pid, 0),
            "if unknown, conservatively decided by PID liveness"
        );
    }

    // ── OpenProcess error code → liveness decision (pure, independent of real processes) ────────────────────

    #[cfg(windows)]
    #[test]
    fn alive_from_open_error_classifies_codes() {
        assert!(!alive_from_open_error(87), "absent → dead");
        assert!(
            alive_from_open_error(5),
            "insufficient permission but exists → live"
        );
        assert!(alive_from_open_error(0), "unknown → conservatively live");
        assert!(alive_from_open_error(1234), "unknown → conservatively live");
    }

    #[cfg(windows)]
    #[test]
    fn win32_from_hresult_extracts_low_word() {
        assert_eq!(win32_from_hresult(0x8007_0057u32 as i32), 87); // INVALID_PARAMETER
        assert_eq!(win32_from_hresult(0x8007_0005u32 as i32), 5); // ACCESS_DENIED
    }

    // ── unix identity · liveness (ADR-0430) ─────────────────────────────────────────────────

    /// A `sh` that waits for one line on stdin before it exits — the test reads its identity first, then lets it go with
    ///   [`crate::testing::open_gate`].
    #[cfg(unix)]
    fn spawn_gated_sh() -> std::process::Child {
        std::process::Command::new("sh")
            .args(["-c", "read _"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn sh")
    }

    #[cfg(unix)]
    #[test]
    fn own_start_time_is_nonzero_stable_and_not_after_a_later_child() {
        let first = current_process_start_time().expect("own start time");
        let second = current_process_start_time().expect("own start time again");
        assert_ne!(first, 0);
        assert_eq!(first, second, "one process has one start time");

        let mut child = spawn_gated_sh();
        let child_start = process_creation_time(child.id());
        crate::testing::open_gate(&mut child);
        let _ = child.wait();
        let child_start = child_start.expect("the child's start time");
        assert!(
            first <= child_start,
            "a child started later reads earlier: {first} > {child_start}"
        );
    }

    /// A child that exited but is not reaped (a zombie) still reads its start time — like a held exited process on Windows — but is
    ///   not alive; once reaped its number is gone.
    #[cfg(unix)]
    #[test]
    fn a_zombie_reads_gone_and_a_reaped_child_is_dead() {
        let mut child = spawn_gated_sh();
        let pid = child.id();
        let start = process_creation_time(pid).expect("the live child's start time");
        assert_eq!(presence(pid, start), Presence::Alive);
        assert!(pid_alive(pid));

        crate::testing::open_gate(&mut child);
        // Not reaped: `try_wait`/`wait` would reap it — only this module's reads look at it until it is a zombie.
        crate::testing::wait_until("the child to exit unreaped", || {
            (presence(pid, start) == Presence::Gone).then_some(())
        });
        assert_eq!(
            process_start(pid),
            ProcessStart::Known(start),
            "a zombie still holds its number and start time"
        );
        assert_eq!(
            presence(pid, 0),
            Presence::Gone,
            "the zombie rule needs no start time"
        );
        assert!(!pid_alive(pid));
        assert!(!pid_alive_with_start_time(pid, start));
        assert!(!pid_alive_with_start_time(pid, 0));
        assert!(matches!(terminate_if_same(pid, start), Ok(false)));

        child.wait().expect("reap");
        let now = process_start(pid);
        assert!(
            now == ProcessStart::Gone
                || matches!(now, ProcessStart::Known(other) if other != start),
            "a reaped child's identity is gone: {now:?}"
        );
        assert!(!pid_alive_with_start_time(pid, start));
    }

    #[cfg(unix)]
    #[test]
    fn terminate_if_same_ends_only_the_matching_identity_on_unix() {
        use std::os::unix::process::ExitStatusExt;
        let mut child = spawn_gated_sh();
        let pid = child.id();
        let start = process_creation_time(pid).expect("start time");

        let other = terminate_if_same(pid, start + 1);
        let alive_after_other = pid_alive(pid);
        let same = terminate_if_same(pid, start);
        let status = child.wait().expect("reap");
        let after_exit = terminate_if_same(pid, start);

        assert!(matches!(other, Ok(false)), "{other:?}");
        assert!(
            alive_after_other,
            "killed it with a start time that differs"
        );
        assert!(matches!(same, Ok(true)), "{same:?}");
        assert_eq!(status.signal(), Some(libc::SIGKILL), "{status:?}");
        assert!(matches!(after_exit, Ok(false)), "{after_exit:?}");
    }

    /// ADR-0430: `kill(0, …)` would reach our own group and a PID above `i32::MAX` turns negative — a group; neither is signalled.
    ///   PID 0 stays unknown; a PID above `i32::MAX` names no process, so a record carrying one is gone (ADR-0257: certain absence) —
    ///   read as unknown, a corrupt `daemon.json` would pass as a live daemon.
    #[cfg(unix)]
    #[test]
    fn a_pid_that_names_no_single_process_is_refused_and_a_huge_one_is_gone() {
        for pid in [0, u32::MAX, i32::MAX as u32 + 1] {
            assert_eq!(
                terminate_if_same(pid, 1).expect_err("refused").kind(),
                std::io::ErrorKind::InvalidInput,
                "{pid}"
            );
            assert!(!pid_alive(pid), "{pid}");
        }
        assert_eq!(presence(0, 1), Presence::Unknown);
        assert_eq!(process_start(0), ProcessStart::Unknown);
        for pid in [u32::MAX, i32::MAX as u32 + 1] {
            assert_eq!(presence(pid, 1), Presence::Gone, "{pid}");
            assert_eq!(presence(pid, 0), Presence::Gone, "{pid}");
            assert!(!pid_alive_with_start_time(pid, 0), "{pid}");
            assert_eq!(process_start(pid), ProcessStart::Gone, "{pid}");
        }
    }

    // ── Linux start value (pure; runs everywhere) ──

    /// The command name may hold spaces and `)` — fields are counted after the last `)`.
    #[test]
    fn the_stat_line_is_read_after_the_last_parenthesis() {
        let line = b"4242 (a) b (c) Z 1 4242 4242 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 1 0 987654 1000 10 18446744073709551615\n";
        assert_eq!(parse_stat(line), Some((b'Z', 987_654)));
        assert_eq!(parse_stat(b"4242 (sh) R 1 2 3"), None, "too short");
        assert_eq!(parse_stat(b"no parenthesis"), None);
    }

    #[test]
    fn a_start_value_keeps_order_within_a_boot_and_differs_across_boots() {
        let boot = boot_hash(b"6c1a2b3c-4d5e-4f60-8172-839405a6b7c8\n");
        let other = boot_hash(b"00000000-0000-4000-8000-000000000000");
        assert!(fold_start(boot, 100) < fold_start(boot, 101));
        assert_ne!(fold_start(boot, 100), fold_start(other, 100));
        assert_ne!(fold_start(1, 0), 0, "never 0 — 0 means unknown");
        assert_eq!(fold_start(boot, 7) >> TICK_BITS, u64::from(boot));
    }

    /// The hash is stored in `daemon.json` and compared by another build — pinned so a change of hasher shows up here.
    #[test]
    fn the_boot_hash_is_pinned_fnv1a_folded_to_24_bits() {
        assert_eq!(
            boot_hash(b"6c1a2b3c-4d5e-4f60-8172-839405a6b7c8\n"),
            0x5e_fce6
        );
        assert_eq!(boot_hash(b""), 0x1c_9d44);
        assert!(boot_hash(b"x") < 1 << 24);
    }

    // ── identity list under a root (subtree) ─────────────────────────────────────────────────

    const ROOT: ProcessIdentity = ProcessIdentity {
        pid: 4242,
        start_time: 1_000,
    };

    fn id(pid: u32, start_time: u64) -> ProcessIdentity {
        ProcessIdentity { pid, start_time }
    }

    /// Parent PID → the identities under it. If not in the table, no children.
    fn table(rows: &[(u32, Vec<ProcessIdentity>)]) -> impl Fn(u32) -> Vec<ProcessIdentity> + '_ {
        move |pid| {
            rows.iter()
                .find(|(parent, _)| *parent == pid)
                .map(|(_, kids)| kids.clone())
                .unwrap_or_default()
        }
    }

    // ── order rule (G1) ────────────────────────────────────────────────────────────

    /// ★Protects "someone else's orphan does not enter the tree riding a reused PID"★: that orphan was up **before** the parent now
    ///   holding the PID, so its earlier start time is the only distinguishing mark.
    #[test]
    fn a_child_that_predates_its_parent_is_not_ours() {
        let stranger = id(777, ROOT.start_time - 1);
        let got = walk(ROOT, &table(&[(ROOT.pid, vec![stranger])]));
        assert_eq!(
            got,
            vec![ROOT],
            "an item born before its parent came in: {got:?}"
        );
    }

    /// Even what hangs under that other process does not come in — the branch is cut off whole.
    #[test]
    fn nothing_under_a_predating_child_gets_in_either() {
        let stranger = id(777, ROOT.start_time - 1);
        let grandchild = id(778, ROOT.start_time + 5);
        let got = walk(
            ROOT,
            &table(&[(ROOT.pid, vec![stranger]), (stranger.pid, vec![grandchild])]),
        );
        assert_eq!(
            got,
            vec![ROOT],
            "something below a cut branch came in: {got:?}"
        );
    }

    /// A child that came up on the same tick is normal — what is blocked is only one born **earlier**.
    #[test]
    fn a_child_born_on_the_same_tick_is_ours() {
        let twin = id(4816, ROOT.start_time);
        let got = walk(ROOT, &table(&[(ROOT.pid, vec![twin])]));
        assert_eq!(got, vec![ROOT, twin]);
    }

    #[test]
    fn the_walk_reaches_grandchildren() {
        let child = id(4816, ROOT.start_time + 1);
        let grandchild = id(19_468, ROOT.start_time + 2);
        let got = walk(
            ROOT,
            &table(&[(ROOT.pid, vec![child]), (child.pid, vec![grandchild])]),
        );
        assert_eq!(got, vec![ROOT, child, grandchild]);
    }

    // ── visited mark (G2) ────────────────────────────────────────────────────────────

    /// ★Keyed by PID, a reused number is skipped as "already seen" and a **different** process vanishes entirely★.
    #[test]
    fn a_recycled_pid_is_a_different_process_not_a_repeat() {
        let first = id(4816, ROOT.start_time + 1);
        let recycled = id(4816, ROOT.start_time + 9);
        let got = walk(
            ROOT,
            &table(&[(ROOT.pid, vec![first]), (first.pid, vec![recycled])]),
        );
        assert!(
            got.contains(&recycled),
            "another process with the same number was swallowed by the mark: {got:?}"
        );
    }

    /// It finishes even if a stale ppid looks like a cycle — the same identity is not descended into twice.
    #[test]
    fn a_cycle_shaped_table_terminates() {
        let a = id(10, ROOT.start_time + 1);
        let b = id(11, ROOT.start_time + 1);
        let got = walk(
            ROOT,
            &table(&[(ROOT.pid, vec![a]), (a.pid, vec![b]), (b.pid, vec![a, b])]),
        );
        assert_eq!(got.len(), 3, "{got:?}");
    }

    #[test]
    fn an_unknown_root_has_no_subtree() {
        assert!(subtree(0, 1).is_empty());
        assert!(
            subtree(std::process::id(), 0).is_empty(),
            "if the start time is unknown, what remains is a PID-only match"
        );
    }

    #[test]
    fn a_wrong_start_time_disowns_the_root() {
        let me = std::process::id();
        let start = process_creation_time(me).expect("own creation time can be queried");
        assert!(
            subtree(me, start.wrapping_add(1)).is_empty(),
            "took a PID with a mismatched start time as that root"
        );
    }

    /// Measures with a real tree (`cmd.exe` → `ping`) that **descendants enter the list**, not just the root — a grandchild not caught is
    ///   no better than comparing the root alone.
    #[cfg(windows)]
    #[test]
    fn the_subtree_reaches_past_the_root() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "ping", "-n", "4", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("launch cmd.exe");
        let root = child.id();
        let start = process_creation_time(root).expect("child creation time can be queried");

        // Wait briefly for the grandchild (`ping`) to come up — cmd comes up first and launches it afterward.
        let mut found = Vec::new();
        for _ in 0..40 {
            found = subtree(root, start);
            if found.len() > 1 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        let _ = child.kill();
        let _ = child.wait();

        assert!(
            found.iter().any(|p| p.pid == root),
            "the root itself is not in the list: {found:?}"
        );
        assert!(
            found.len() > 1,
            "not a single descendant was caught — as if it returned only the root PID: {found:?}"
        );
        assert!(
            found.iter().all(|p| p.start_time != 0),
            "an item with half of its identity empty is mixed in: {found:?}"
        );
    }

    // ── launch identity (ADR-0445) ──────────────────────────────────────────────────────────

    #[test]
    fn a_launch_is_ours_only_with_our_image_and_created_no_later_than_the_return() {
        assert!(
            accept_launched(true, 5, 5),
            "created on the very tick the call returned"
        );
        assert!(accept_launched(true, 4, 5));
        assert!(
            !accept_launched(true, 6, 5),
            "created after the call returned — a reused pid"
        );
        assert!(
            !accept_launched(false, 4, 5),
            "another image — a reused pid"
        );
    }

    /// A folder of its own under the temp folder, removed on drop.
    struct Folder(std::path::PathBuf);

    impl Folder {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "U3-engram-platform-{tag}-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir(&dir).expect("test folder");
            Self(dir)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = crate::fs::unlink_dir(&self.0.join("link"));
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_same_image_is_recognised_through_another_spelling_and_another_file_is_not() {
        let folder = Folder::new("image");
        let real = folder.0.join("inner");
        std::fs::create_dir(&real).expect("inner folder");
        let exe = real.join("Daemon.exe");
        let other = real.join("other.exe");
        std::fs::write(&exe, b"d").expect("exe");
        std::fs::write(&other, b"o").expect("other");

        assert!(same_image(&exe, &exe));
        assert!(
            same_image(&real.join(".").join("Daemon.exe"), &exe),
            "a `.` segment"
        );
        if cfg!(windows) {
            assert!(same_image(&real.join("DAEMON.EXE"), &exe), "another case");
        }
        let link = folder.0.join("link");
        crate::fs::link_dir(&real, &link).expect("link to the folder");
        assert!(same_image(&link.join("Daemon.exe"), &exe), "through a link");

        assert!(!same_image(&other, &exe));
        assert!(
            !same_image(&real.join("missing.exe"), &exe),
            "a path that names nothing"
        );
    }

    #[cfg(windows)]
    fn command_processor() -> std::path::PathBuf {
        std::path::PathBuf::from(std::env::var_os("ComSpec").expect("ComSpec names cmd.exe"))
    }

    // ADR-0445: the identity of a live child of that exe, and nothing for another exe or a creation after the given instant.
    #[cfg(windows)]
    #[test]
    fn a_launched_identity_names_a_live_child_of_that_exe_only() {
        let mut child = crate::testing::spawn_gated_cmd("exit 0", 0);
        let pid = child.id();
        let now = precise_now();
        let created = process_creation_time(pid).expect("the child's creation time");
        let cmd = command_processor();

        let ours = launched_identity(pid, &cmd, now);
        let upper = launched_identity(
            pid,
            std::path::Path::new(&cmd.to_string_lossy().to_uppercase()),
            now,
        );
        let other_exe = launched_identity(pid, &std::env::current_exe().expect("this test"), now);
        let too_late = launched_identity(pid, &cmd, created - 1);

        crate::testing::open_gate(&mut child);
        let _ = child.wait();
        drop(child);
        let gone = launched_identity(pid, &cmd, now);

        let expected = Some(ProcessIdentity {
            pid,
            start_time: created,
        });
        assert_eq!(ours, expected);
        assert_eq!(upper, expected, "the exe spelled in another case");
        assert_eq!(other_exe, None, "another exe — a reused pid");
        assert_eq!(
            too_late, None,
            "created after the given instant — a reused pid"
        );
        assert_eq!(gone, None, "a child that already ended");
    }

    // The production rule needs only `created <= after` for our own child. The kernel may stamp the creation time from the coarse
    //   clock (not verified), which reads up to one default tick (15.625 ms) behind a precise read taken just before the spawn — the
    //   lower bound allows that tick and still catches a clock on another scale.
    #[cfg(windows)]
    #[test]
    fn the_precise_clock_is_on_the_creation_time_scale() {
        const ONE_TICK: u64 = 156_250; // 15.625 ms in 100 ns units
        let before = precise_now();
        let mut child = crate::testing::spawn_gated_cmd("exit 0", 0);
        let created = process_creation_time(child.id()).expect("the child's creation time");
        let after = precise_now();
        crate::testing::open_gate(&mut child);
        let _ = child.wait();
        assert!(created <= after, "{created} <= {after}");
        assert!(
            before.saturating_sub(ONE_TICK) <= created,
            "{before} - one tick <= {created}"
        );
    }

    /// The child runs without a window, so it has a console host of its own beside the program it starts.
    #[cfg(windows)]
    #[test]
    fn the_programs_of_a_process_are_named_without_its_console_host() {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut child = crate::testing::spawn_gated_cmd("ping -n 30 127.0.0.1", CREATE_NO_WINDOW);
        let parent = ProcessIdentity {
            pid: child.id(),
            start_time: process_creation_time(child.id()).expect("the child's creation time"),
        };
        crate::testing::wait_until("the console host", || {
            process_table()?
                .iter()
                .any(|row| row.ppid == parent.pid && is_console_host(&row.name))
                .then_some(())
        });
        assert_eq!(programs_run_by(parent), Some(Vec::new()));
        let another = ProcessIdentity {
            start_time: parent.start_time + 1,
            ..parent
        };

        crate::testing::open_gate(&mut child);
        let names = crate::testing::wait_until("ping", || {
            programs_run_by(parent).filter(|names| !names.is_empty())
        });
        let of_another = programs_run_by(another);
        for ping in child_pids(parent.pid) {
            if crate::testing::is_ping(ping) {
                let _ = terminate_if_same(ping, process_creation_time(ping).unwrap_or(0));
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names[0].eq_ignore_ascii_case("ping.exe"), "{names:?}");
        assert_eq!(of_another, Some(Vec::new()), "a reused pid");
    }

    #[test]
    fn a_console_host_is_told_by_its_file_name() {
        for host in [
            r"C:\Windows\System32\conhost.exe",
            "CONHOST.EXE",
            "x/OpenConsole.exe",
        ] {
            assert!(is_console_host(host), "{host}");
        }
        for other in ["", "myconhost.exe", r"C:\conhost.exe\ping.exe"] {
            assert!(!is_console_host(other), "{other}");
        }
    }
}

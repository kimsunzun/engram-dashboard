//! Test helpers — the real-process ones and a path that is not Unicode ([`non_utf8_path`]) — shared by this crate's tests and the calling crates' tests that turn on the `test-support` feature as a dev
//!   dependency (TRD 1-3 §3-8 — `docs/process/S21-crate-boundaries/trd-1-3-platform-crate.md`). They exchange only
//! OS-level values (`Child`, PID, start time, probe). No helper builds a group handle — the calling crate's tests use that crate's adapter
//!   type; the group itself is built with [`crate::group::GroupOwner`].
// ADR-0275

use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::Child;
use std::time::{Duration, Instant};

/// `cmd.exe /d /c <line>` — but it does not start `line` until it receives one line on stdin, so if it is put in the group meanwhile
///   everything `line` launches is born inside the group. [`open_gate`] gives that line. `flags` = the creation flags as is.
/// Panics if launching fails.
#[cfg(windows)]
pub fn spawn_gated_cmd(line: &str, flags: u32) -> Child {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    Command::new("cmd.exe")
        .raw_arg(format!("/d /c set /p _= & {line}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(flags)
        .spawn()
        .expect("launch cmd.exe")
}

/// Opens the gate of [`spawn_gated_cmd`] — writes one line to stdin and closes that end. It panics if stdin has already been taken.
pub fn open_gate(child: &mut Child) {
    let mut stdin = child.stdin.take().expect("stdin pipe");
    let _ = stdin.write_all(b"go\r\n");
}

/// Asks every 20 ms until `probe` gives `Some` — panics with `what` in the message if none within 10 seconds. Different from base's
///   `testing::wait_until` (deadline · condition → `bool`) — this crate does not depend on base, so they are not merged (ADR-0266, ADR-0268).
pub fn wait_until<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "did not see {what} within 10 seconds"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `text` followed by one unit that is not Unicode — Windows: a lone UTF-16 surrogate (`0xD800`); elsewhere: the byte
///   `0xFF` — so a caller's tests can reach the branch for a path that is not UTF-8 without an OS branch of their own.
// ADR-0420
pub fn non_utf8_path(text: &str) -> PathBuf {
    #[cfg(windows)]
    let raw = {
        use std::os::windows::ffi::OsStringExt;
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        wide.push(0xD800);
        OsString::from_wide(&wide)
    };
    #[cfg(unix)]
    let raw = {
        use std::os::unix::ffi::OsStringExt;
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0xFF);
        OsString::from_vec(bytes)
    };
    PathBuf::from(raw)
}

/// Attaches this process, which has no console, to the console of the program that started it. `false` = it did not (there is none, or this
///   OS has no such call). Its standard streams stay as they are: open `CONOUT$` to write.
// ADR-0604
pub fn attach_to_parent_console() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
        // SAFETY: a call with one value argument.
        unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_ok()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Is the executable of that number `ping.exe`. `false` if it cannot be opened.
#[cfg(windows)]
pub fn is_ping(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: opens only the query right.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let image = crate::group::image_path(handle);
    // SAFETY: closes the handle just opened, once.
    unsafe {
        let _ = CloseHandle(handle);
    }
    image.is_some_and(|p| p.to_ascii_lowercase().ends_with("\\ping.exe"))
}

/// One captured process pinned by an open handle (`QUERY_LIMITED_INFORMATION | SYNCHRONIZE`) — for survivor checks in kill tests.
///   While the handle is held the process object stays and its PID cannot be reused, so [`Self::exited`] answers about that very
///   process: no start-time re-read, no PID-reuse race, no "unreadable" branch (a stale ppid makes a reused PID "own" older unrelated
///   processes — T-145, T-115).
/// Off Windows [`Self::pin`] always answers [`Pin::Failed`], so no value exists there; callers need no OS branch.
#[derive(Debug)]
pub struct HeldProcess {
    id: crate::process::ProcessIdentity,
    #[cfg(windows)]
    handle: windows::Win32::Foundation::HANDLE,
    #[cfg(not(windows))]
    never: std::convert::Infallible,
}

impl HeldProcess {
    /// Opens `id.pid` and keeps it only if the creation time read through that same handle equals `id.start_time` — see [`Pin`]
    ///   for the three answers. Open failures are sorted as [`crate::process::pid_alive`] sorts them (only 87 is absence).
    /// ★A process that already exited but whose object still exists (someone holds a handle) is pinned★ and [`Self::exited`] answers
    ///   `true` — the identity check is the same, and an exited process is exactly what a survivor check must not count.
    #[cfg(windows)]
    pub fn pin(id: crate::process::ProcessIdentity) -> Pin {
        use crate::process::{alive_from_open_error, win32_from_hresult};
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        };
        // The System Idle Process fails to open with 87 like an absent one (same guard as `process::process_start`).
        if id.pid == 0 {
            return Pin::Failed("PID 0 cannot be pinned".to_owned());
        }
        // SAFETY: opens only the query and wait rights.
        let handle = match unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                false,
                id.pid,
            )
        } {
            Ok(h) => h,
            Err(e) if alive_from_open_error(win32_from_hresult(e.code().0)) => {
                return Pin::Failed(format!("open PID {}: {e}", id.pid))
            }
            Err(_) => return Pin::Gone,
        };
        // Drop closes the handle on every path that does not keep it.
        let held = Self { id, handle };
        match crate::group::creation_time(held.handle) {
            Some(created) if created == id.start_time => Pin::Held(held),
            Some(_) => Pin::Gone,
            None => Pin::Failed(format!(
                "read the creation time of PID {} through its handle",
                id.pid
            )),
        }
    }

    #[cfg(not(windows))]
    pub fn pin(_id: crate::process::ProcessIdentity) -> Pin {
        Pin::Failed("pinning a process is implemented only on Windows".to_owned())
    }

    pub fn pid(&self) -> u32 {
        self.id.pid
    }

    pub fn identity(&self) -> crate::process::ProcessIdentity {
        self.id
    }

    /// Has the pinned process ended — does not wait. Signaled handle, not the exit code (a process that exited with 259 would read as
    ///   running). ★A failed wait query panics★ rather than answering: `true` would let a survivor pass, and `false` would report a
    ///   survivor whose cause is the query, not the process.
    #[cfg(windows)]
    pub fn exited(&self) -> bool {
        crate::group::signaled_within(self.handle, 0)
            .unwrap_or_else(|e| panic!("wait query on pinned PID {} failed: {e}", self.id.pid))
    }

    #[cfg(not(windows))]
    pub fn exited(&self) -> bool {
        match self.never {}
    }
}

/// The answer of [`HeldProcess::pin`].
#[derive(Debug)]
pub enum Pin {
    Held(HeldProcess),
    /// That process is not there: no process has the PID (open failed with 87), or the PID belongs to one with another creation time.
    Gone,
    /// Cannot tell — the open was refused or failed for another reason, or the creation time could not be read. Carries what failed.
    Failed(String),
}

impl Pin {
    /// For a process the test knows to be its own (e.g. found by [`crate::process::subtree`] — born after its parent and readable):
    ///   held → `Some`, gone → `None`, ★failed → panic★ — fail closed, as a process of the tree that cannot be pinned would go
    ///   unchecked.
    pub fn unless_gone(self) -> Option<HeldProcess> {
        match self {
            Pin::Held(held) => Some(held),
            Pin::Gone => None,
            Pin::Failed(why) => panic!("could not pin a process of the tree: {why}"),
        }
    }
}

#[cfg(windows)]
impl Drop for HeldProcess {
    fn drop(&mut self) {
        // SAFETY: closes the handle that pin opened, exactly once.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// Whether files carry an executable bit on this OS — the bit [`crate::fs::is_executable`] reads and a tar's mode keeps.
// ADR-0516
pub const HAS_EXECUTABLE_BIT: bool = cfg!(unix);

/// Sets the file's mode to `0o755`. `Unsupported` where files carry no executable bit ([`HAS_EXECUTABLE_BIT`]).
#[cfg(unix)]
pub fn make_executable(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}
#[cfg(not(unix))]
pub fn make_executable(_path: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// Makes a symbolic link to a file at `link` whose target text is `target` as written (relative or absolute). Windows needs
/// the privilege or developer mode; without it the OS refuses (raw 1314).
#[cfg(unix)]
pub fn symlink_file(target: &str, link: &std::path::Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}
#[cfg(windows)]
pub fn symlink_file(target: &str, link: &std::path::Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_utf8_path_keeps_the_text_and_is_not_utf8() {
        let path = non_utf8_path("/lib/x");
        assert_eq!(path.to_str(), None);
        assert!(path.to_string_lossy().starts_with("/lib/x"));
    }
}

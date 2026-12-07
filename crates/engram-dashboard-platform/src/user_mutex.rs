//! A mutex shared by every process of the signed-in user in one sign-in session — named in the session's own namespace
//! (`Local\`) and keyed by the user's SID. A user in another session cannot create or hold it; a name in the global namespace
//! could be created first by any local user and then never taken. The caller names it (no naming policy here). Other
//! systems: `Unsupported`.

// ADR-0455

use std::io;
use std::time::Duration;

/// A held [`lock`] — released when dropped. Not `Send`: a Windows mutex is released by the thread that took it.
#[derive(Debug)]
pub struct UserMutexGuard {
    #[cfg(windows)]
    handle: std::os::windows::io::OwnedHandle,
    _same_thread: std::marker::PhantomData<*const ()>,
}

/// Takes the user's mutex `name` (`Local\<name>-<user SID>`), waiting at most `wait`. A mutex its last holder left
///   without releasing (that process ended) is taken as well. Waiting past `wait` = `TimedOut`; a mutex of that name this
///   user may not open (another user's object in this session) = `PermissionDenied` — callers treat both as "not taken". The
///   same thread may take it again while it holds it (a Windows mutex counts its holds).
#[cfg(windows)]
pub fn lock(name: &str, wait: Duration) -> io::Result<UserMutexGuard> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};

    let full = crate::fs::wide_nul(&format!(r"Local\{name}-{}", user_sid()?));
    // SAFETY: `full` is NUL-terminated and outlives the call; the returned handle is owned by `OwnedHandle` right after.
    let raw = unsafe { CreateMutexW(None, false, PCWSTR(full.as_ptr())) }
        .map_err(crate::fs::win32_io_error)?;
    // SAFETY: `raw` is a handle this call just opened and nothing else closes it.
    let handle = unsafe { OwnedHandle::from_raw_handle(raw.0) };
    // `INFINITE` (`u32::MAX`) would wait forever — the longest finite wait is one below it.
    let millis = u32::try_from(wait.as_millis())
        .unwrap_or(u32::MAX)
        .min(u32::MAX - 1);
    // SAFETY: `handle` is a live mutex handle for the whole call.
    match unsafe { WaitForSingleObject(HANDLE(handle.as_raw_handle()), millis) } {
        WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(UserMutexGuard {
            handle,
            _same_thread: std::marker::PhantomData,
        }),
        WAIT_TIMEOUT => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            format!("user mutex {name} still held after {millis} ms"),
        )),
        _ => Err(io::Error::last_os_error()),
    }
}
#[cfg(not(windows))]
pub fn lock(_name: &str, _wait: Duration) -> io::Result<UserMutexGuard> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(windows)]
impl Drop for UserMutexGuard {
    fn drop(&mut self) {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        // SAFETY: this thread holds the mutex (the guard is not `Send`); the handle stays open until `OwnedHandle` drops after.
        if let Err(e) = unsafe {
            windows::Win32::System::Threading::ReleaseMutex(HANDLE(self.handle.as_raw_handle()))
        } {
            // Rule 4 of the crate header: a `Drop` has nowhere to return the failure.
            tracing::warn!("ReleaseMutex failed: {e}");
        }
    }
}

/// The current process user's SID as text (`S-1-5-21-…`).
#[cfg(windows)]
fn user_sid() -> io::Result<String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{LocalFree, HANDLE, HLOCAL};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    let mut raw = HANDLE::default();
    // SAFETY: the pseudo handle of this process needs no closing; `raw` receives a token handle owned right after.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) }
        .map_err(crate::fs::win32_io_error)?;
    // SAFETY: `raw` was just opened and nothing else closes it.
    let token = unsafe { OwnedHandle::from_raw_handle(raw.0) };
    let token = HANDLE(token.as_raw_handle());
    let mut len = 0u32;
    // SAFETY: a size query — no buffer; the call writes the needed size into `len`. Its "buffer too small" error is expected.
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut len) };
    // `u64` cells keep `TOKEN_USER` (pointers inside) aligned.
    let mut cells = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `cells` holds at least `len` bytes and outlives the call, which writes at most that.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(cells.as_mut_ptr().cast()),
            len,
            &mut len,
        )
    }
    .map_err(crate::fs::win32_io_error)?;
    // SAFETY: the call filled `cells` with a `TOKEN_USER` followed by the SID it points to; `cells` is aligned for it.
    let sid = unsafe { (*cells.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut text = PWSTR::null();
    // SAFETY: `sid` points into `cells`, alive for the call; `text` receives a `LocalAlloc` string freed below.
    unsafe { ConvertSidToStringSidW(sid, &mut text) }.map_err(crate::fs::win32_io_error)?;
    // SAFETY: `text` is the NUL-terminated string the call returned; it is read once, then freed once.
    let sid = unsafe { text.to_string() };
    unsafe {
        let _ = LocalFree(HLOCAL(text.0.cast()));
    }
    sid.map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    // ADR-0455: a second holder waits and times out while the first holds; it takes the mutex once the first releases it.
    #[cfg(windows)]
    #[test]
    fn a_second_holder_times_out_until_the_first_releases() {
        let name = format!("engram-platform-test-{}", uuid::Uuid::new_v4());
        let held = lock(&name, Duration::ZERO).expect("first hold");
        let other = name.clone();
        let blocked = std::thread::spawn(move || {
            lock(&other, Duration::from_millis(100))
                .map(drop)
                .unwrap_err()
                .kind()
        })
        .join()
        .unwrap();
        assert_eq!(blocked, io::ErrorKind::TimedOut);
        drop(held);
        let other = name.clone();
        std::thread::spawn(move || lock(&other, Duration::from_millis(100)).map(drop))
            .join()
            .unwrap()
            .expect("free after release");
    }

    #[cfg(windows)]
    #[test]
    fn the_user_sid_is_a_sid_string() {
        let sid = user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
    }

    #[cfg(not(windows))]
    #[test]
    fn there_is_no_user_mutex_outside_windows() {
        assert_eq!(
            lock("x", Duration::ZERO).map(drop).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
}

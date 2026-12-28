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

    let full = crate::fs::wide_nul(&format!(
        r"Local\{name}-{}",
        crate::account::current_account_id()?
    ));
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

    #[cfg(not(windows))]
    #[test]
    fn there_is_no_user_mutex_outside_windows() {
        assert_eq!(
            lock("x", Duration::ZERO).map(drop).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
    }
}

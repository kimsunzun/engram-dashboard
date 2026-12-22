//! Test seam (`test-support`): read errors the OS cannot produce on demand, injected into the plugin scan's file-system
//! steps. Without the feature every step passes. The hook belongs to the thread that sets it: the scan and the runtime lock
//! reads run on the thread that calls them.

use std::io;
use std::path::Path;

/// A file-system step of the scan a test can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanStep {
    /// Reading the next entry of a plugins folder; the path is that folder.
    ListEntry,
    /// The metadata call on a candidate's `plugin.toml`; the path is that file.
    StatManifest,
    /// Opening a plugin file (the manifest, a lock, a lockfile, the module, an icon); the path is the plugin folder joined
    /// with the file's relative path.
    ReadFile,
    /// A follow-up probe of whether something is at a path ([`crate::manifest::probe_absent`]); the path is the one probed.
    Probe,
}

#[cfg(feature = "test-support")]
type Hook = Box<dyn Fn(ScanStep, &Path) -> bool>;

#[cfg(feature = "test-support")]
thread_local! {
    static HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
}

/// `Err` when a test hook fails this step.
pub(crate) fn check(step: ScanStep, path: &Path) -> io::Result<()> {
    #[cfg(feature = "test-support")]
    if HOOK.with_borrow(|hook| hook.as_ref().is_some_and(|fails| fails(step, path))) {
        return Err(io::Error::other(format!("injected {step:?} fault")));
    }
    #[cfg(not(feature = "test-support"))]
    let _ = (step, path);
    Ok(())
}

/// Fails every step `fails` answers `true` for, on this thread, until the guard drops.
#[cfg(feature = "test-support")]
pub fn fail_scan_steps(fails: impl Fn(ScanStep, &Path) -> bool + 'static) -> ScanFaultGuard {
    HOOK.with_borrow_mut(|hook| *hook = Some(Box::new(fails)));
    ScanFaultGuard(std::marker::PhantomData)
}

/// Clears the hook [`fail_scan_steps`] set when dropped. Not `Send`: it must drop on the thread whose hook it clears.
#[cfg(feature = "test-support")]
#[must_use]
pub struct ScanFaultGuard(std::marker::PhantomData<*const ()>);

#[cfg(feature = "test-support")]
impl Drop for ScanFaultGuard {
    fn drop(&mut self) {
        HOOK.with_borrow_mut(|hook| *hook = None);
    }
}

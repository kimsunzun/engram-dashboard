//! The native approval dialog — one question; deny, the default, an optional yes and an optional third choice the caller names, such
//!   as "start fresh" — shown with [`ask_approval`], closable from another thread through a [`DialogCloser`]. ★Nothing the user presses
//!   acts in the first [`HOLD_MS`]★, Deny, Esc and the close box included, nor does a press begun in it and held past it (it shows
//!   topmost without the focus, so a click or a key meant for what is beneath must not answer it); the hold runs once, and [`DialogCloser::dismiss`] is not held. All text comes from the
//!   caller; this module only shows it.
//!
//! Windows = a Task Dialog (`TaskDialogIndirect`). ★It is loaded at run time from comctl32 v6 under an activation context★ — the
//!   function exists only in comctl32 v6, which a process gets only through a manifest; the daemon and the test executables carry none, and
//!   a static import would stop every such executable before `main` with 0xC0000139 (the shell's `src-tauri/build.rs` records that
//!   failure). Chosen over a crate (`rfd`): `rfd` imports the function statically (same failure), always makes the first button the
//!   default, and has neither topmost nor a way to close the dialog from outside.
//!
//! Windows only for now: outside Windows [`ask_approval`] is `Unsupported` without trying (no OS code); the behaviour defined for other
//!   OSes (a native dialog where a display exists, [`ApprovalAnswer::NoDesktop`] otherwise) is built with T-174 / T-175.

// ADR-0266, ADR-0394, ADR-0547, ADR-0549

use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

#[cfg(windows)]
use windows::core::{HRESULT, PCWSTR};
#[cfg(windows)]
use windows::Win32::Foundation::{HWND, LPARAM, S_FALSE, S_OK, WPARAM};
#[cfg(windows)]
use windows::Win32::UI::Controls::{
    TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TASKDIALOG_NOTIFICATIONS, TDF_ALLOW_DIALOG_CANCELLATION,
    TDF_CALLBACK_TIMER, TDF_NO_SET_FOREGROUND, TDM_ENABLE_BUTTON, TDN_BUTTON_CLICKED, TDN_CREATED,
    TDN_DESTROYED, TDN_TIMER,
};
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SendMessageW, SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    WM_CLOSE,
};

#[cfg(windows)]
use crate::win::to_wide;

/// The text of one question. Shown as given: no hyperlinks are enabled, so markup such as `<a href=…>` stays literal text. In the
///   button labels `&` marks the access key (the Win32 button rule) — write `&&` for a literal `&`.
#[derive(Debug, Clone, Copy)]
pub struct ApprovalQuestion<'a> {
    /// The window caption.
    pub title: &'a str,
    /// The main instruction — the bold line at the top.
    pub heading: &'a str,
    /// The text under it.
    pub body: &'a str,
    /// The yes button; `None` = the dialog offers no yes.
    pub approve: Option<&'a str>,
    pub deny: &'a str,
    /// The third button; `None` = the dialog has two.
    pub third: Option<&'a str>,
}

/// How a question ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalAnswer {
    Approve,
    Deny,
    /// The third button — its meaning is the caller's.
    Third,
    /// The user closed the window without choosing (Esc, the close box, Alt+F4). What that means is the caller's decision.
    Closed,
    /// [`DialogCloser::dismiss`] was called before the dialog opened or while it was open. A dismissal that lands before the answer is
    ///   read wins over a click; one that lands just after cannot recall it, so a click racing `dismiss` can still come back as a choice
    ///   — ★the caller's own atomic consume of the request is what keeps a stale answer from applying★.
    Dismissed,
    /// This process has no desktop to show a window on (Windows: session 0, or a window station that is not interactive); nothing was
    ///   shown.
    NoDesktop,
}

/// Closes one open dialog from another thread. One closer per question: once dismissed it stays dismissed, and a dialog started with a
///   dismissed closer is not shown.
#[derive(Debug, Clone, Default)]
pub struct DialogCloser {
    inner: Arc<Mutex<CloserState>>,
}

#[derive(Debug, Default)]
struct CloserState {
    /// The open dialog's window (`HWND` as an integer); 0 while none is open.
    window: isize,
    dismissed: bool,
    /// The hold is over ([`HOLD_MS`], and nothing held down since): the buttons are enabled and a press counts.
    armed: bool,
    /// The deny button's label as the dialog shows it, null-terminated — how the button is found to give it the focus.
    #[cfg(windows)]
    deny: Vec<u16>,
}

impl DialogCloser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Ends the question with [`ApprovalAnswer::Dismissed`]: closes the dialog if it is open, keeps it from opening if it is not yet.
    ///   `Err` = the close message could not be posted, so a dialog may stay open (the caller marks it stale); the question still ends
    ///   `Dismissed` once the dialog does end.
    pub fn dismiss(&self) -> io::Result<()> {
        let mut state = self.state();
        state.dismissed = true;
        #[cfg(windows)]
        if state.window != 0 {
            return post_close(state.window);
        }
        Ok(())
    }

    fn is_dismissed(&self) -> bool {
        self.state().dismissed
    }

    fn state(&self) -> MutexGuard<'_, CloserState> {
        // The state is plain fields written in one step each; a panic elsewhere cannot leave it half-written.
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Shows `question` and blocks until it ends — run it off any async runtime, one at a time. Topmost without taking the focus where the OS
///   allows it: the window is raised without activation, and the foreground lock keeps a background process from taking the focus (the
///   same lock can also leave it behind the window in use). `Err` = it could not be shown (a NUL inside a text is `InvalidInput`; loading
///   comctl32 v6 or the dialog itself failed). Outside Windows = `Unsupported` (module head).
#[cfg(windows)]
pub fn ask_approval(
    question: &ApprovalQuestion<'_>,
    closer: &DialogCloser,
) -> io::Result<ApprovalAnswer> {
    let prepared = Prepared::new(question)?;
    ask_with(closer, has_desktop, || show(&prepared, closer))
}
#[cfg(not(windows))]
pub fn ask_approval(
    _question: &ApprovalQuestion<'_>,
    _closer: &DialogCloser,
) -> io::Result<ApprovalAnswer> {
    Err(io::ErrorKind::Unsupported.into())
}

const APPROVE_ID: i32 = 100;
const DENY_ID: i32 = 101;
const THIRD_ID: i32 = 102;
/// No press answers the dialog this long after it appears (module head) — the in-app popup's hold. It lasts longer while a key or mouse
///   button that could answer is down ([`answering_input_held`]).
// ADR-0547 decision 7
#[cfg_attr(not(windows), allow(dead_code))]
const HOLD_MS: usize = 1000;
/// What the dialog returns when it is cancelled — Esc, the close box, Alt+F4, or the close message [`DialogCloser::dismiss`] sends
///   (Win32 `IDCANCEL`).
const CANCEL_ID: i32 = 2;

/// The order of [`ask_approval`] with the desktop check and the showing passed in — the seam the tests drive without a window.
#[cfg_attr(not(windows), allow(dead_code))]
fn ask_with(
    closer: &DialogCloser,
    has_desktop: impl FnOnce() -> io::Result<bool>,
    show: impl FnOnce() -> io::Result<i32>,
) -> io::Result<ApprovalAnswer> {
    if !has_desktop()? {
        return Ok(ApprovalAnswer::NoDesktop);
    }
    if closer.is_dismissed() {
        return Ok(ApprovalAnswer::Dismissed);
    }
    let button = show()?;
    answer_of(button, closer.is_dismissed())
}

#[cfg_attr(not(windows), allow(dead_code))]
fn answer_of(button: i32, dismissed: bool) -> io::Result<ApprovalAnswer> {
    if dismissed {
        return Ok(ApprovalAnswer::Dismissed);
    }
    match button {
        APPROVE_ID => Ok(ApprovalAnswer::Approve),
        DENY_ID => Ok(ApprovalAnswer::Deny),
        THIRD_ID => Ok(ApprovalAnswer::Third),
        CANCEL_ID => Ok(ApprovalAnswer::Closed),
        other => Err(io::Error::other(format!(
            "the approval dialog returned an unknown button id {other}"
        ))),
    }
}

/// The question's texts as null-terminated wide strings, kept alive while the dialog runs.
#[cfg(windows)]
struct Prepared {
    title: Vec<u16>,
    heading: Vec<u16>,
    body: Vec<u16>,
    labels: Vec<(i32, Vec<u16>)>,
}

#[cfg(windows)]
impl Prepared {
    fn new(q: &ApprovalQuestion<'_>) -> io::Result<Self> {
        let w = |s: &str| to_wide(s.as_ref());
        let mut labels = Vec::new();
        for (id, label) in [
            (APPROVE_ID, q.approve),
            (DENY_ID, Some(q.deny)),
            (THIRD_ID, q.third),
        ] {
            if let Some(label) = label {
                labels.push((id, w(label)?));
            }
        }
        Ok(Self {
            title: w(q.title)?,
            heading: w(q.heading)?,
            body: w(q.body)?,
            labels,
        })
    }

    fn buttons(&self) -> Vec<TASKDIALOG_BUTTON> {
        self.labels
            .iter()
            .map(|(id, label)| TASKDIALOG_BUTTON {
                nButtonID: *id,
                pszButtonText: PCWSTR(label.as_ptr()),
            })
            .collect()
    }

    /// The dialog's configuration. No hyperlink flag (texts stay literal); cancellation allowed, so the user can close it and
    ///   [`DialogCloser`] can end it with a close message; the dialog does not ask to be brought to the foreground; `state` reaches
    ///   [`callback`] as its reference data.
    fn config(
        &self,
        buttons: &[TASKDIALOG_BUTTON],
        state: *const Mutex<CloserState>,
    ) -> TASKDIALOGCONFIG {
        TASKDIALOGCONFIG {
            cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
            dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_NO_SET_FOREGROUND | TDF_CALLBACK_TIMER,
            pszWindowTitle: PCWSTR(self.title.as_ptr()),
            pszMainInstruction: PCWSTR(self.heading.as_ptr()),
            pszContent: PCWSTR(self.body.as_ptr()),
            cButtons: buttons.len() as u32,
            pButtons: buttons.as_ptr(),
            nDefaultButton: DENY_ID,
            pfCallback: Some(callback),
            lpCallbackData: state as isize,
            ..Default::default()
        }
    }
}

/// Session 0 never has a user's desktop (services; possibly a daemon started outside the user's session), and a window station without
///   `WSF_VISIBLE` is not interactive.
#[cfg(windows)]
fn has_desktop() -> io::Result<bool> {
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows::Win32::System::StationsAndDesktops::{
        GetProcessWindowStation, GetUserObjectInformationW, UOI_FLAGS, USEROBJECTFLAGS,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::WSF_VISIBLE;

    use crate::win::io_error;

    let mut session: u32 = 0;
    // SAFETY: this process's id and an output u32 on the stack.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }.map_err(io_error)?;
    if session == 0 {
        return Ok(false);
    }
    // SAFETY: the returned window station handle is the process's own and must not be closed; the flags struct is on the stack with its
    //   size passed.
    let flags = unsafe {
        let station = GetProcessWindowStation().map_err(io_error)?;
        let mut flags = USEROBJECTFLAGS::default();
        GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(station.0),
            UOI_FLAGS,
            Some(std::ptr::addr_of_mut!(flags).cast()),
            std::mem::size_of::<USEROBJECTFLAGS>() as u32,
            None,
        )
        .map_err(io_error)?;
        flags
    };
    Ok(flags.dwFlags & WSF_VISIBLE as u32 != 0)
}

#[cfg(windows)]
fn show(prepared: &Prepared, closer: &DialogCloser) -> io::Result<i32> {
    let buttons = prepared.buttons();
    let config = prepared.config(&buttons, Arc::as_ptr(&closer.inner));
    let task_dialog = comctl6::TaskDialogIndirect::load()?;
    closer.state().deny = prepared
        .labels
        .iter()
        .find(|(id, _)| *id == DENY_ID)
        .map(|(_, label)| label.clone())
        .unwrap_or_default();
    let mut button: i32 = 0;
    // SAFETY: `config` and everything it points at (`prepared`, `buttons`, the closer state behind its `Arc`) outlive the blocking call.
    let outcome = unsafe { task_dialog.call(&config, &mut button) };
    // The window is gone once the call returns, whether or not TDN_DESTROYED arrived — a later `dismiss` must not post to its handle.
    closer.state().window = 0;
    outcome.map(|()| button)
}

/// Raises `window` topmost without activating it.
#[cfg(windows)]
fn raise_topmost(window: HWND) -> windows::core::Result<()> {
    // SAFETY: value arguments only; a handle that is not a live window makes the call fail, nothing is dereferenced.
    unsafe {
        SetWindowPos(
            window,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
    }
}

/// Holds the dialog for [`HOLD_MS`] (the buttons are disabled until the dialog's timer enables them, and a press or a close that comes
///   anyway is refused), raises the window topmost without activating it once it exists, and records it for [`DialogCloser::dismiss`]
///   — closing it at once if the dismissal came first. ★It runs on the dialog's thread inside the OS's message loop★, so it neither panics nor returns errors; a
///   failed raise or close is only logged (header rule 4: no way to return it).
#[cfg(windows)]
unsafe extern "system" fn callback(
    window: HWND,
    notification: TASKDIALOG_NOTIFICATIONS,
    wparam: WPARAM,
    _lparam: LPARAM,
    data: isize,
) -> HRESULT {
    // SAFETY: `data` is the `Arc`'s pointer `show` passed, alive for the whole dialog.
    let state = unsafe { &*(data as *const Mutex<CloserState>) };
    let lock = || {
        state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    };
    if notification == TDN_CREATED {
        enable_buttons(window, false);
        // Outside the lock: a window call can wait on other windows, and `dismiss` must not wait behind it.
        if let Err(e) = raise_topmost(window) {
            tracing::warn!(error = %e, "could not raise the approval dialog topmost");
        }
        let failed_close = {
            let mut state = lock();
            state.window = window.0 as isize;
            if state.dismissed {
                post_close(state.window).err()
            } else {
                None
            }
        };
        if let Some(e) = failed_close {
            tracing::warn!(error = %e, "could not close the dismissed approval dialog");
        }
    } else if notification == TDN_TIMER {
        // `wparam` = milliseconds since the dialog was created (or the timer last reset — never here).
        let held = !lock().armed;
        if held && wparam.0 >= HOLD_MS && !answering_input_held() {
            let deny = {
                let mut state = lock();
                state.armed = true;
                state.deny.clone()
            };
            enable_buttons(window, true);
            focus_button(window, &deny);
        }
    } else if notification == TDN_BUTTON_CLICKED {
        // Esc, the close box, Alt+F4 and the program's own close message all arrive here as the cancel button; only the last is let
        //   through while the hold runs. `S_FALSE` keeps the dialog open.
        let state = lock();
        if !state.armed && !state.dismissed {
            return S_FALSE;
        }
    } else if notification == TDN_DESTROYED {
        lock().window = 0;
    }
    S_OK
}

/// Whether a key or mouse button that could answer the dialog is down now, wherever its press began: Esc, Enter, Space, F4 and Alt (Alt+F4,
///   an access key), the primary mouse button. A held key repeats, so without this an Esc begun during the hold would
///   close the dialog as soon as it ends.
#[cfg(windows)]
fn answering_input_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_F4, VK_MENU, VK_RETURN, VK_SPACE,
    };
    #[cfg(test)]
    if let Some(held) = tests::INPUT_HELD.get() {
        return held;
    }
    crate::input::escape_down()
        || crate::input::primary_button_down()
        || [VK_RETURN, VK_SPACE, VK_F4, VK_MENU]
            .iter()
            // SAFETY: a value argument only. The high bit = down now.
            .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

/// Puts the dialog's keyboard focus on the button labelled `label`. ★Needed after the hold★: with every button disabled when the dialog
///   opened, nothing in it has the focus, and Windows then sends its keys as system keys. Focus inside this thread's own window only —
///   it does not bring the dialog to the foreground.
#[cfg(windows)]
fn focus_button(window: HWND, label: &[u16]) {
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
    use windows::Win32::UI::WindowsAndMessaging::{EnumChildWindows, GetWindowTextW};

    struct Search<'a> {
        label: &'a [u16],
        found: Option<HWND>,
    }
    unsafe extern "system" fn look(child: HWND, search: LPARAM) -> BOOL {
        // SAFETY: the `Search` below, alive for the enumeration.
        let search = unsafe { &mut *(search.0 as *mut Search<'_>) };
        let mut text = vec![0u16; search.label.len() + 1];
        // SAFETY: a live child window of this thread and a buffer of its passed length.
        let len = unsafe { GetWindowTextW(child, &mut text) } as usize;
        if len > 0 && search.label.strip_suffix(&[0]) == Some(&text[..len]) {
            search.found = Some(child);
        }
        BOOL::from(search.found.is_none())
    }
    let mut search = Search { label, found: None };
    // SAFETY: the dialog's own live window (called from its callback); `search` outlives the call. The result only says whether the
    //   enumeration ran to the end.
    let _ = unsafe {
        EnumChildWindows(
            window,
            Some(look),
            LPARAM(std::ptr::addr_of_mut!(search) as isize),
        )
    };
    let focused = match search.found {
        // SAFETY: a live window of this thread.
        Some(button) => unsafe { SetFocus(button) }.is_ok(),
        None => false,
    };
    if !focused {
        tracing::debug!("the approval dialog's deny button did not get the keyboard focus");
    }
}

/// Enables or disables every button (an id the dialog does not have is ignored by it).
#[cfg(windows)]
fn enable_buttons(window: HWND, enable: bool) {
    for id in [APPROVE_ID, DENY_ID, THIRD_ID] {
        // SAFETY: the dialog's own live window (called from its callback); the message is the Task Dialog's own.
        unsafe {
            SendMessageW(
                window,
                TDM_ENABLE_BUTTON.0 as u32,
                WPARAM(id as usize),
                LPARAM(isize::from(enable)),
            )
        };
    }
}

/// Asks the dialog to close — the close message cancels it like Alt+F4. Called with the closer's lock held, so the window cannot be
///   destroyed and its handle reused in between (the dialog's thread clears it under the same lock).
#[cfg(windows)]
fn post_close(window: isize) -> io::Result<()> {
    // SAFETY: posting to a window handle is safe even if it became invalid; the lock (caller) keeps it current.
    unsafe { PostMessageW(HWND(window as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0)) }
        .map_err(crate::win::io_error)
}

/// `TaskDialogIndirect` from comctl32 v6, found at run time (module head: why not a static import).
#[cfg(windows)]
mod comctl6 {
    use std::io;

    use windows::core::{s, w, HRESULT, PCWSTR};
    use windows::Win32::Foundation::{FreeLibrary, BOOL, HANDLE, HMODULE};
    use windows::Win32::System::ApplicationInstallationAndServicing::{
        ActivateActCtx, CreateActCtxW, DeactivateActCtx, ReleaseActCtx, ACTCTXW,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::UI::Controls::TASKDIALOGCONFIG;

    use crate::win::{io_error, to_wide};

    /// Binds the process to comctl32 v6 the way an executable manifest would (the form .NET WinForms writes for the same purpose).
    const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

    type TaskDialogIndirectFn = unsafe extern "system" fn(
        *const TASKDIALOGCONFIG,
        *mut i32,
        *mut i32,
        *mut BOOL,
    ) -> HRESULT;

    /// The loaded function with everything that keeps it valid. Drop order = field order: the library is freed, then the context
    ///   deactivated (same thread — the type is not `Send`), then released.
    pub(super) struct TaskDialogIndirect {
        function: TaskDialogIndirectFn,
        _library: Library,
        _activation: Activation,
        _context: Context,
    }

    impl TaskDialogIndirect {
        pub(super) fn load() -> io::Result<Self> {
            let context = Context::create()?;
            let activation = Activation::enter(&context)?;
            // SAFETY: a constant null-terminated name, resolved under the activation context entered above → the v6 side-by-side copy.
            let library = Library(unsafe { LoadLibraryW(w!("comctl32.dll")) }.map_err(io_error)?);
            // SAFETY: a constant null-terminated name in the module just loaded.
            let found = unsafe { GetProcAddress(library.0, s!("TaskDialogIndirect")) }.ok_or_else(
                || {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        "comctl32 has no TaskDialogIndirect — version 6 was not loaded",
                    )
                },
            )?;
            // SAFETY: the documented signature of TaskDialogIndirect.
            let function = unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, TaskDialogIndirectFn>(
                    found,
                )
            };
            Ok(Self {
                function,
                _library: library,
                _activation: activation,
                _context: context,
            })
        }

        /// # Safety
        /// `config` and everything it points at stay valid for the whole call.
        pub(super) unsafe fn call(
            &self,
            config: &TASKDIALOGCONFIG,
            button: &mut i32,
        ) -> io::Result<()> {
            // SAFETY: the caller's contract; the radio-button and verification outputs are not asked for.
            unsafe { (self.function)(config, button, std::ptr::null_mut(), std::ptr::null_mut()) }
                .ok()
                .map_err(io_error)
        }
    }

    struct Context(HANDLE);

    impl Context {
        /// `CreateActCtxW` reads a manifest from a file, so it is written to a fresh temp file and deleted once the context exists.
        fn create() -> io::Result<Self> {
            let file = TempManifest::write()?;
            let source = to_wide(file.0.as_os_str())?;
            let request = ACTCTXW {
                cbSize: std::mem::size_of::<ACTCTXW>() as u32,
                lpSource: PCWSTR(source.as_ptr()),
                ..Default::default()
            };
            // SAFETY: `request` and the path it points at outlive the call.
            let handle = unsafe { CreateActCtxW(&request) }.map_err(io_error)?;
            Ok(Self(handle))
        }
    }

    impl Drop for Context {
        fn drop(&mut self) {
            // SAFETY: the context created in `create`, released exactly once.
            unsafe { ReleaseActCtx(self.0) };
        }
    }

    struct Activation(usize);

    impl Activation {
        fn enter(context: &Context) -> io::Result<Self> {
            let mut cookie = 0usize;
            // SAFETY: a live context; the cookie is on the stack.
            unsafe { ActivateActCtx(context.0, &mut cookie) }.map_err(io_error)?;
            Ok(Self(cookie))
        }
    }

    impl Drop for Activation {
        fn drop(&mut self) {
            // SAFETY: the cookie `enter` got on this thread, deactivated once.
            if let Err(e) = unsafe { DeactivateActCtx(0, self.0) } {
                tracing::warn!(error = %e, "could not deactivate the comctl32 v6 activation context");
            }
        }
    }

    struct Library(HMODULE);

    impl Drop for Library {
        fn drop(&mut self) {
            // SAFETY: the module `load` loaded, freed once.
            if let Err(e) = unsafe { FreeLibrary(self.0) } {
                tracing::warn!(error = %e, "could not free comctl32");
            }
        }
    }

    struct TempManifest(std::path::PathBuf);

    impl TempManifest {
        /// Written owner-only: the temp folder can be shared, and a manifest another account could rewrite before `CreateActCtxW` reads
        ///   it would choose which DLLs this process loads.
        fn write() -> io::Result<Self> {
            use std::io::Write;
            let path = std::env::temp_dir().join(format!(
                "engram-comctl6-{}-{}.manifest",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            ));
            let mut file = crate::owner_only::create_owner_only(&path)?;
            let manifest = Self(path);
            file.write_all(MANIFEST.as_bytes())?;
            Ok(manifest)
        }
    }

    impl Drop for TempManifest {
        fn drop(&mut self) {
            if let Err(e) = std::fs::remove_file(&self.0) {
                tracing::warn!(path = %self.0.display(), error = %e, "could not delete the temporary comctl32 manifest");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    thread_local! {
        /// What [`answering_input_held`] answers on this thread; `None` = the real keys and buttons.
        pub(super) static INPUT_HELD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
        /// The enable / disable messages the stand-in window got: button id, enabled.
        static ENABLED: std::cell::RefCell<Vec<(i32, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    #[test]
    fn each_button_maps_to_its_answer_and_cancel_is_closed() {
        assert_eq!(
            answer_of(APPROVE_ID, false).unwrap(),
            ApprovalAnswer::Approve
        );
        assert_eq!(answer_of(DENY_ID, false).unwrap(), ApprovalAnswer::Deny);
        assert_eq!(answer_of(THIRD_ID, false).unwrap(), ApprovalAnswer::Third);
        assert_eq!(answer_of(CANCEL_ID, false).unwrap(), ApprovalAnswer::Closed);
        assert!(
            answer_of(7, false).is_err(),
            "an unknown id is an error, not a choice"
        );
    }

    #[test]
    fn a_dismissal_wins_over_any_button() {
        for button in [APPROVE_ID, DENY_ID, THIRD_ID, CANCEL_ID, 7] {
            assert_eq!(
                answer_of(button, true).unwrap(),
                ApprovalAnswer::Dismissed,
                "{button}"
            );
        }
    }

    #[test]
    fn no_desktop_answers_without_showing() {
        let closer = DialogCloser::new();
        let answer = ask_with(&closer, || Ok(false), || panic!("must not show"));
        assert_eq!(answer.unwrap(), ApprovalAnswer::NoDesktop);
    }

    #[test]
    fn a_failed_desktop_check_is_an_error_without_showing() {
        let closer = DialogCloser::new();
        let answer = ask_with(
            &closer,
            || Err(io::Error::other("x")),
            || panic!("must not show"),
        );
        assert!(answer.is_err());
    }

    #[test]
    fn a_closer_dismissed_before_showing_keeps_the_dialog_from_opening() {
        let closer = DialogCloser::new();
        closer.dismiss().expect("nothing open, nothing to post");
        let answer = ask_with(&closer, || Ok(true), || panic!("must not show"));
        assert_eq!(answer.unwrap(), ApprovalAnswer::Dismissed);
    }

    #[test]
    fn a_dismissal_while_open_turns_the_click_into_dismissed() {
        let closer = DialogCloser::new();
        let during = closer.clone();
        let answer = ask_with(
            &closer,
            || Ok(true),
            || {
                during
                    .dismiss()
                    .expect("no window recorded, nothing to post");
                Ok(APPROVE_ID)
            },
        );
        assert_eq!(answer.unwrap(), ApprovalAnswer::Dismissed);
    }

    #[test]
    fn with_a_desktop_the_shown_choice_is_the_answer() {
        let closer = DialogCloser::new();
        let answer = ask_with(&closer, || Ok(true), || Ok(THIRD_ID));
        assert_eq!(answer.unwrap(), ApprovalAnswer::Third);
    }

    #[cfg(windows)]
    fn question() -> ApprovalQuestion<'static> {
        ApprovalQuestion {
            title: "Engram",
            heading: "Allow agent \"a1b2\" to add a PC?",
            body: "Agent \"a1b2\" asks to trust PC \"<a href=\"x\">lab</a>\".",
            approve: Some("Allow"),
            deny: "Deny",
            third: Some("Start && fresh"),
        }
    }

    #[cfg(windows)]
    fn wide_at(p: PCWSTR) -> String {
        // SAFETY: points into a live `Prepared`.
        unsafe { p.to_string() }.expect("UTF-16")
    }

    #[cfg(windows)]
    #[test]
    fn the_config_carries_the_texts_three_buttons_in_order_and_deny_as_default() {
        use windows::Win32::UI::Controls::{TDF_ENABLE_HYPERLINKS, TDF_USE_COMMAND_LINKS};

        let q = question();
        let prepared = Prepared::new(&q).expect("prepare");
        let buttons = prepared.buttons();
        let state = Mutex::new(CloserState::default());
        let config = prepared.config(&buttons, &state);

        // The struct is packed, so fields are copied out before use.
        let (title, heading, body) = (
            config.pszWindowTitle,
            config.pszMainInstruction,
            config.pszContent,
        );
        assert_eq!(wide_at(title), q.title);
        assert_eq!(wide_at(heading), q.heading);
        assert_eq!(wide_at(body), q.body);

        let (count, default, common) = (
            config.cButtons,
            config.nDefaultButton,
            config.dwCommonButtons,
        );
        assert_eq!(count, 3);
        assert_eq!(default, DENY_ID, "deny is the default button");
        assert_eq!(common.0, 0, "no stock buttons besides the three");
        let shown: Vec<(i32, String)> = buttons
            .iter()
            .map(|b| {
                let (id, text) = (b.nButtonID, b.pszButtonText);
                (id, wide_at(text))
            })
            .collect();
        assert_eq!(
            shown,
            vec![
                (APPROVE_ID, q.approve.unwrap().to_string()),
                (DENY_ID, q.deny.to_string()),
                (THIRD_ID, q.third.unwrap().to_string()),
            ]
        );
        let pointer = config.pButtons;
        assert_eq!(pointer, buttons.as_ptr());

        let flags = config.dwFlags;
        assert_eq!(
            flags & TDF_NO_SET_FOREGROUND,
            TDF_NO_SET_FOREGROUND,
            "the dialog does not ask for the foreground"
        );
        assert_eq!(
            flags & TDF_ENABLE_HYPERLINKS,
            Default::default(),
            "markup stays literal"
        );
        assert_eq!(flags & TDF_USE_COMMAND_LINKS, Default::default());
        assert_eq!(
            flags & TDF_ALLOW_DIALOG_CANCELLATION,
            TDF_ALLOW_DIALOG_CANCELLATION
        );
        let (callback, data) = (config.pfCallback, config.lpCallbackData);
        assert!(callback.is_some());
        assert_eq!(data, &state as *const _ as isize);
    }

    #[cfg(windows)]
    #[test]
    fn only_the_answers_a_question_offers_have_buttons() {
        let prepared = Prepared::new(&ApprovalQuestion {
            third: None,
            ..question()
        })
        .expect("prepare");
        let ids: Vec<i32> = prepared.buttons().iter().map(|b| b.nButtonID).collect();
        assert_eq!(ids, [APPROVE_ID, DENY_ID]);
        let prepared = Prepared::new(&ApprovalQuestion {
            approve: None,
            third: None,
            ..question()
        })
        .expect("prepare");
        let ids: Vec<i32> = prepared.buttons().iter().map(|b| b.nButtonID).collect();
        assert_eq!(ids, [DENY_ID], "no yes offered");
    }

    /// Every press — a button, or Esc / the close box / Alt+F4 as the cancel button — is refused until [`HOLD_MS`] is over, counts from
    ///   then on, and is never held again.
    #[cfg(windows)]
    #[test]
    fn no_press_answers_in_the_first_second_and_every_press_does_after_it() {
        INPUT_HELD.set(Some(false));
        let stand_in = crate::test_window::TestWindow::new(true);
        let closer = DialogCloser::new();
        let press = |id: i32| notified(stand_in.hwnd(), TDN_BUTTON_CLICKED, id as usize, &closer);
        notify(stand_in.hwnd(), TDN_CREATED, &closer);
        let all = [APPROVE_ID, DENY_ID, THIRD_ID, CANCEL_ID];
        for id in all {
            assert_eq!(press(id), S_FALSE, "{id} at once");
        }
        assert_eq!(
            notified(stand_in.hwnd(), TDN_TIMER, HOLD_MS - 1, &closer),
            S_OK
        );
        for id in all {
            assert_eq!(press(id), S_FALSE, "{id} just before the hold ends");
        }
        assert_eq!(notified(stand_in.hwnd(), TDN_TIMER, HOLD_MS, &closer), S_OK);
        for id in all {
            assert_eq!(press(id), S_OK, "{id} after the hold");
        }
        assert_eq!(notified(stand_in.hwnd(), TDN_TIMER, 0, &closer), S_OK);
        assert_eq!(press(DENY_ID), S_OK, "held once only");
    }

    /// A press begun during the hold and still down when the second is over answers nothing until it was let go: the dialog stays held.
    #[cfg(windows)]
    #[test]
    fn a_press_held_past_the_first_second_keeps_the_dialog_held_until_it_is_released() {
        let stand_in = crate::test_window::TestWindow::new(true);
        let closer = DialogCloser::new();
        let press = |id: i32| notified(stand_in.hwnd(), TDN_BUTTON_CLICKED, id as usize, &closer);
        let tick = |ms: usize| {
            assert_eq!(notified(stand_in.hwnd(), TDN_TIMER, ms, &closer), S_OK);
        };
        notify(stand_in.hwnd(), TDN_CREATED, &closer);
        INPUT_HELD.set(Some(true));
        for ms in [HOLD_MS, HOLD_MS * 3] {
            tick(ms);
            for id in [APPROVE_ID, DENY_ID, THIRD_ID, CANCEL_ID] {
                assert_eq!(press(id), S_FALSE, "{id} while a key is down at {ms} ms");
            }
        }
        INPUT_HELD.set(Some(false));
        tick(HOLD_MS * 3 + 200);
        assert_eq!(press(CANCEL_ID), S_OK, "released, then pressed");
        INPUT_HELD.set(Some(true));
        tick(HOLD_MS * 4);
        assert_eq!(press(CANCEL_ID), S_OK, "never held again");
    }

    /// Every button is greyed when the dialog appears and all of them are enabled once, when the hold ends.
    #[cfg(windows)]
    #[test]
    fn every_button_is_disabled_at_first_and_enabled_when_the_hold_ends() {
        use windows::Win32::Foundation::LRESULT;
        use windows::Win32::UI::WindowsAndMessaging::{
            DefWindowProcW, SetWindowLongPtrW, GWLP_WNDPROC,
        };
        unsafe extern "system" fn record(
            window: HWND,
            message: u32,
            wparam: WPARAM,
            lparam: LPARAM,
        ) -> LRESULT {
            if message == TDM_ENABLE_BUTTON.0 as u32 {
                ENABLED.with_borrow_mut(|seen| seen.push((wparam.0 as i32, lparam.0 != 0)));
                return LRESULT(0);
            }
            // SAFETY: the message as it came.
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        INPUT_HELD.set(Some(false));
        let stand_in = crate::test_window::TestWindow::new(true);
        // SAFETY: this thread's own window and a window procedure of the right signature.
        unsafe { SetWindowLongPtrW(stand_in.hwnd(), GWLP_WNDPROC, record as *const () as isize) };
        let closer = DialogCloser::new();
        let seen = || ENABLED.take();
        let all = |on: bool| [(APPROVE_ID, on), (DENY_ID, on), (THIRD_ID, on)];
        notify(stand_in.hwnd(), TDN_CREATED, &closer);
        assert_eq!(seen(), all(false), "greyed when it appears");
        notified(stand_in.hwnd(), TDN_TIMER, HOLD_MS - 1, &closer).unwrap();
        assert_eq!(seen(), [], "not before the hold ends");
        notified(stand_in.hwnd(), TDN_TIMER, HOLD_MS, &closer).unwrap();
        assert_eq!(seen(), all(true), "enabled when it ends");
        notified(stand_in.hwnd(), TDN_TIMER, HOLD_MS * 2, &closer).unwrap();
        assert_eq!(seen(), [], "once");
    }

    /// The program's own close is not held: once dismissed, the cancel its close message makes goes through.
    #[cfg(windows)]
    #[test]
    fn a_dismissal_closes_a_dialog_still_held() {
        let stand_in = crate::test_window::TestWindow::new(true);
        let closer = DialogCloser::new();
        notify(stand_in.hwnd(), TDN_CREATED, &closer);
        closer.dismiss().expect("close posted");
        assert!(took_close(stand_in.hwnd()));
        assert_eq!(
            notified(
                stand_in.hwnd(),
                TDN_BUTTON_CLICKED,
                CANCEL_ID as usize,
                &closer
            ),
            S_OK
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_nul_inside_a_text_is_refused_before_anything_is_shown() {
        let q = ApprovalQuestion {
            body: "a\0b",
            ..question()
        };
        let e = ask_approval(&q, &DialogCloser::new()).expect_err("refused");
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }

    /// Pops the WM_CLOSE posted to `window`, if any (posted messages go to the queue of the thread that made the window — this test's).
    #[cfg(windows)]
    fn took_close(window: HWND) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{PeekMessageW, MSG, PM_REMOVE};
        let mut msg = MSG::default();
        // SAFETY: a live window of this thread and a message struct on the stack.
        unsafe { PeekMessageW(&mut msg, window, WM_CLOSE, WM_CLOSE, PM_REMOVE) }.as_bool()
    }

    #[cfg(windows)]
    fn is_topmost(window: HWND) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TOPMOST,
        };
        // SAFETY: a live window of this thread.
        let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
        style & WS_EX_TOPMOST.0 != 0
    }

    /// Delivers one dialog notification to [`callback`] as the dialog would, with `closer`'s state as the reference data.
    #[cfg(windows)]
    fn notified(
        window: HWND,
        notification: TASKDIALOG_NOTIFICATIONS,
        wparam: usize,
        closer: &DialogCloser,
    ) -> HRESULT {
        let data = Arc::as_ptr(&closer.inner) as isize;
        // SAFETY: `data` points at the closer's state, alive for the call.
        unsafe { callback(window, notification, WPARAM(wparam), LPARAM(0), data) }
    }

    #[cfg(windows)]
    fn notify(window: HWND, notification: TASKDIALOG_NOTIFICATIONS, closer: &DialogCloser) {
        assert_eq!(notified(window, notification, 0, closer), S_OK);
    }

    /// The callback driven on a stand-in window: a dismissal that came before the window existed closes it as soon as it is created,
    ///   and the window is raised topmost.
    #[cfg(windows)]
    #[test]
    fn a_dismissal_before_creation_closes_the_window_once_it_exists() {
        // T-202: MS `SetWindowPos` — bringing a window to the top needs `SetForegroundWindow` permission. Measured (Windows 11): without it a
        //   topmost raise is ignored with success returned, only for a window created while no other window existed — so the stand-in comes second.
        let _first = crate::test_window::TestWindow::new(true);
        let stand_in = crate::test_window::TestWindow::new(true);
        let closer = DialogCloser::new();
        closer.dismiss().expect("nothing open yet");
        notify(stand_in.hwnd(), TDN_CREATED, &closer);
        assert!(took_close(stand_in.hwnd()), "WM_CLOSE posted at creation");
        if !is_topmost(stand_in.hwnd()) {
            // ADR-0038: no retry — the callback only logs a failed raise, so one more raise puts the Windows error in the panic (T-202).
            let second = match raise_topmost(stand_in.hwnd()) {
                Ok(()) => "second raise succeeded".to_owned(),
                Err(e) => format!(
                    "second raise failed: HRESULT {:#010x} {}",
                    e.code().0,
                    e.message()
                ),
            };
            panic!("raised topmost: not topmost after TDN_CREATED; {second}");
        }
    }

    /// After creation `dismiss` posts the close itself; after destruction it posts nothing (the handle may be reused).
    #[cfg(windows)]
    #[test]
    fn dismiss_closes_a_created_window_and_leaves_a_destroyed_one_alone() {
        let stand_in = crate::test_window::TestWindow::new(true);
        let closer = DialogCloser::new();
        notify(stand_in.hwnd(), TDN_CREATED, &closer);
        assert!(!took_close(stand_in.hwnd()), "not dismissed, not closed");
        closer.dismiss().expect("close posted");
        assert!(took_close(stand_in.hwnd()), "dismiss posts WM_CLOSE");

        let later = DialogCloser::new();
        notify(stand_in.hwnd(), TDN_CREATED, &later);
        notify(stand_in.hwnd(), TDN_DESTROYED, &later);
        later.dismiss().expect("nothing to post");
        assert!(!took_close(stand_in.hwnd()), "no post after destruction");
    }

    /// Loads comctl32 v6 at run time without showing anything — the part a missing manifest would break.
    #[cfg(windows)]
    #[test]
    fn task_dialog_loads_from_comctl32_v6_in_a_manifestless_executable() {
        comctl6::TaskDialogIndirect::load()
            .expect("TaskDialogIndirect found under the activation context");
    }

    // ── Manual checks — each shows a real dialog on this desktop. Run one by name with `--ignored --exact`. ──

    /// Shows one question and prints the answer — click any choice, or close it.
    #[cfg(windows)]
    #[test]
    #[ignore = "shows a real dialog and waits for a human"]
    fn manual_shows_one_approval_dialog() {
        let q = ApprovalQuestion {
            body: "An agent asks: trust PC \"lab\" (ID abcd-efgh-ijkl). Literal: <a href=\"x\">link</a> & ampersand.",
            ..question()
        };
        let answer = ask_approval(&q, &DialogCloser::new()).expect("shown");
        eprintln!("answer = {answer:?}");
    }

    /// The keyboard on a real dialog, by keys posted to that window only: Esc and a close during the hold do nothing; when it ends the
    ///   deny button has the focus, so Enter denies, Tab moves on and Esc closes.
    #[cfg(windows)]
    #[test]
    #[ignore = "shows three real dialogs for about a second each"]
    fn manual_the_keyboard_works_after_the_hold_and_not_during_it() {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            VIRTUAL_KEY, VK_ESCAPE, VK_RETURN, VK_TAB,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetGUIThreadInfo, GetWindowTextW, GetWindowThreadProcessId, GUITHREADINFO, WM_KEYDOWN,
            WM_KEYUP,
        };

        fn focus_of(window: isize) -> (HWND, String) {
            let mut info = GUITHREADINFO {
                cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            let mut text = [0u16; 64];
            // SAFETY: the open dialog's window and out-buffers on the stack.
            let len = unsafe {
                let thread = GetWindowThreadProcessId(HWND(window as *mut _), None);
                GetGUIThreadInfo(thread, &mut info).expect("thread info");
                GetWindowTextW(info.hwndFocus, &mut text) as usize
            };
            (info.hwndFocus, String::from_utf16_lossy(&text[..len]))
        }
        fn key(to: HWND, key: VIRTUAL_KEY) {
            for (message, lparam) in [(WM_KEYDOWN, 1), (WM_KEYUP, 0xC000_0001)] {
                // SAFETY: a posted message to the dialog's own window.
                unsafe { PostMessageW(to, message, WPARAM(usize::from(key.0)), LPARAM(lparam)) }
                    .expect("posted");
            }
        }
        fn until(what: &str, ready: impl Fn() -> bool) {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while !ready() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }

        for (keys, wanted) in [
            (vec![VK_RETURN], ApprovalAnswer::Deny),
            (vec![VK_TAB, VK_RETURN], ApprovalAnswer::Third),
            (vec![VK_ESCAPE], ApprovalAnswer::Closed),
        ] {
            let closer = DialogCloser::new();
            let remote = closer.clone();
            let typist = std::thread::spawn(move || {
                until("the dialog opened", || remote.state().window != 0);
                let window = remote.state().window;
                key(HWND(window as *mut _), VK_ESCAPE);
                post_close(window).expect("close posted");
                until("the hold ended", || remote.state().armed);
                until("the deny button has the focus", || {
                    focus_of(window).1 == "Deny"
                });
                for vk in keys {
                    let (focus, name) = focus_of(window);
                    eprintln!("{vk:?} on {name:?}");
                    key(focus, vk);
                    if vk == VK_TAB {
                        until("Tab moved the focus", || {
                            let (now, _) = focus_of(window);
                            now != focus && !now.0.is_null()
                        });
                    }
                }
            });
            let answer = ask_approval(&question(), &closer).expect("shown");
            typist.join().expect("typist");
            assert_eq!(answer, wanted);
        }
    }

    /// Opens a dialog and dismisses it from another thread after a second — it must close by itself with `Dismissed`.
    #[cfg(windows)]
    #[test]
    #[ignore = "shows a real dialog for about a second"]
    fn manual_an_open_dialog_closes_when_dismissed() {
        let closer = DialogCloser::new();
        let remote = closer.clone();
        let dismisser = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(1));
            remote.dismiss().expect("close posted");
        });
        let answer = ask_approval(&question(), &closer).expect("shown");
        dismisser.join().expect("dismisser thread");
        assert_eq!(answer, ApprovalAnswer::Dismissed);
    }
}

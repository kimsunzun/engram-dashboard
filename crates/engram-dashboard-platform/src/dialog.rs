//! A confirmation with an opt-out check ("Don't ask again") — Windows = `TaskDialogIndirect` with a verification check, no owner
//! window, brought to the foreground when it opens. Other systems: every call answers `Unsupported` (the caller keeps its own
//! box there). The texts and what the answer means are the caller's.

// ADR-0456

use std::io;

/// The texts of [`confirm_with_opt_out`] — `heading` is the large first line, `body` the text under it, `check` the label of the
///   opt-out check.
pub struct ConfirmTexts<'a> {
    pub title: &'a str,
    pub heading: &'a str,
    pub body: &'a str,
    pub confirm: &'a str,
    pub cancel: &'a str,
    pub check: &'a str,
}

/// How the person closed it: `confirmed` = the confirm button (the cancel button, Esc and the close box are not); `checked` = the
///   check was on when it closed, whichever way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfirmAnswer {
    pub confirmed: bool,
    pub checked: bool,
}

/// Shows the confirmation and waits for the answer on the calling thread (the dialog runs its own message loop there — call it on a
///   thread that may block). The cancel button is the default — Enter does not confirm (ADR-0470). `Unsupported` = this process has no task dialog (no comctl32 v6
///   loaded) or another system; any other `Err` = the dialog did not open.
#[cfg(windows)]
pub fn confirm_with_opt_out(texts: &ConfirmTexts) -> io::Result<ConfirmAnswer> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::BOOL;
    use windows::Win32::UI::Controls::{
        TASKDIALOGCONFIG, TASKDIALOG_BUTTON, TDF_ALLOW_DIALOG_CANCELLATION,
    };
    use windows::Win32::UI::WindowsAndMessaging::{IDCANCEL, IDOK};

    let task_dialog = find_task_dialog().ok_or(io::ErrorKind::Unsupported)?;
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (title, heading, body) = (wide(texts.title), wide(texts.heading), wide(texts.body));
    let (confirm, cancel, check) = (wide(texts.confirm), wide(texts.cancel), wide(texts.check));
    // IDCANCEL is also what Esc and the close box answer (`TDF_ALLOW_DIALOG_CANCELLATION`), so all three read as "not confirmed".
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: IDOK.0,
            pszButtonText: PCWSTR(confirm.as_ptr()),
        },
        TASKDIALOG_BUTTON {
            nButtonID: IDCANCEL.0,
            pszButtonText: PCWSTR(cancel.as_ptr()),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: std::mem::size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION,
        pszWindowTitle: PCWSTR(title.as_ptr()),
        pszMainInstruction: PCWSTR(heading.as_ptr()),
        pszContent: PCWSTR(body.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        // ADR-0470: cancel is the default — confirming here stops the daemon and its agents, with no undo.
        nDefaultButton: IDCANCEL.0,
        pszVerificationText: PCWSTR(check.as_ptr()),
        pfCallback: Some(bring_to_front),
        ..Default::default()
    };
    let mut button = 0i32;
    let mut checked = BOOL(0);
    // SAFETY: every pointer in `config` points into the locals above, which outlive the call; `button` and `checked` are valid
    //   out places and the radio-button out place may be null (commctrl.h).
    unsafe { task_dialog(&config, &mut button, std::ptr::null_mut(), &mut checked) }
        .ok()
        .map_err(|e| io::Error::other(e.message()))?;
    Ok(ConfirmAnswer {
        confirmed: button == IDOK.0,
        checked: checked.as_bool(),
    })
}

#[cfg(not(windows))]
pub fn confirm_with_opt_out(_texts: &ConfirmTexts) -> io::Result<ConfirmAnswer> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(windows)]
type TaskDialogIndirectFn = unsafe extern "system" fn(
    *const windows::Win32::UI::Controls::TASKDIALOGCONFIG,
    *mut i32,
    *mut i32,
    *mut windows::Win32::Foundation::BOOL,
) -> windows::core::HRESULT;

// ADR-0456: looked up, never imported — exes linking this crate without the comctl32 v6 manifest (daemon, agent hosts, test exes)
//   would die at load with 0xC0000139 on a static import of this v6-only entry. Only a comctl32 the process already loaded is
//   searched (the shell's v6, which its dialog stack imports and so never unloads); none is loaded here.
#[cfg(windows)]
fn find_task_dialog() -> Option<TaskDialogIndirectFn> {
    use windows::core::{s, w};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

    // SAFETY: both calls take nul-terminated literals and keep no pointer.
    let module = unsafe { GetModuleHandleW(w!("comctl32.dll")) }.ok()?;
    let entry = unsafe { GetProcAddress(module, s!("TaskDialogIndirect")) }?;
    // SAFETY: the export `TaskDialogIndirect` has exactly this signature (commctrl.h).
    Some(unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, TaskDialogIndirectFn>(entry)
    })
}

// With no owner window the dialog can open behind the window that had the focus; raising it once it exists puts it in front. A
//   refused raise (Windows' foreground rules) leaves it where Windows put it — there is nothing else to do.
#[cfg(windows)]
unsafe extern "system" fn bring_to_front(
    hwnd: windows::Win32::Foundation::HWND,
    msg: windows::Win32::UI::Controls::TASKDIALOG_NOTIFICATIONS,
    _wparam: windows::Win32::Foundation::WPARAM,
    _lparam: windows::Win32::Foundation::LPARAM,
    _data: isize,
) -> windows::core::HRESULT {
    if msg == windows::Win32::UI::Controls::TDN_CREATED {
        // SAFETY: `hwnd` is the dialog window this notification is for, alive for the length of the callback.
        let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd);
    }
    windows::Win32::Foundation::S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    // The test exe carries no comctl32 v6 manifest, so it binds System32's v5.82, which has no task dialog: the lookup finds
    //   nothing and the call answers `Unsupported` without showing anything. That this exe starts at all is the proof that the
    //   entry is not imported statically.
    #[cfg(windows)]
    #[test]
    fn without_the_common_controls_v6_manifest_the_confirmation_is_unsupported() {
        assert!(
            find_task_dialog().is_none(),
            "this test exe found TaskDialogIndirect — it would show a real dialog"
        );
        let texts = ConfirmTexts {
            title: "t",
            heading: "h",
            body: "b",
            confirm: "c",
            cancel: "x",
            check: "k",
        };
        let err = confirm_with_opt_out(&texts).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported, "{err}");
    }
}

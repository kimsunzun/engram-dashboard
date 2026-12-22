//! The Windows branch of [`super`] — a ConPTY pseudo console and one child started into it by `CreateProcessW` from a
//! command line given as is.
//!
//! Handle ownership and close order:
//! - Two anonymous pipes. The console gets the read end of the input pipe and the write end of the output pipe;
//!   `CreatePseudoConsole` duplicates both, so our copies close as soon as it has returned (on every path — they are
//!   `OwnedHandle`s). We keep the input pipe's write end and the output pipe's read end, handed out as `File`s.
//! - The console handle belongs to [`Console`]; its drop calls `ClosePseudoConsole`, which ends the console's clients
//!   and does not return while the console holds output nobody reads ([`super::CLOSE_NEEDS_DRAIN`]).
//! - The child's thread handle closes right after `CreateProcessW`; its process handle belongs to [`Child`] until drop.
//! - The attribute list that hands the console to `CreateProcessW` lives only for that call.
//!
//! The console flags, the invalid standard handles and the absence of handle inheritance are what portable-pty 0.8.1
//!   does for the argv form (`win/psuedocon.rs`), so a console line runs in the same kind of console.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;

use windows::core::{PCWSTR, PWSTR};

use super::env_entry_passable;
use crate::fs::win32_io_error;
use crate::shell::{argv_quoted, resolve_program};
use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Console::{
    ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
    InitializeProcThreadAttributeList, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, INFINITE,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
    STARTF_USESTDHANDLES, STARTUPINFOEXW,
};

/// Undocumented `CreatePseudoConsole` flags, passed as portable-pty 0.8.1 passes them.
const PSEUDOCONSOLE_RESIZE_QUIRK: u32 = 0x2;
const PSEUDOCONSOLE_WIN32_INPUT_MODE: u32 = 0x4;

pub(super) struct Console(HPCON);

impl Console {
    pub(super) fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        let size = coord(cols, rows)?;
        // SAFETY: the console handle this value owns, open until drop.
        unsafe { ResizePseudoConsole(self.0, size) }.map_err(win32_io_error)?;
        Ok(())
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: closes the console handle this value owns, exactly once.
        unsafe { ClosePseudoConsole(self.0) };
    }
}

pub(super) struct Child {
    process: OwnedHandle,
    pid: u32,
}

impl Child {
    pub(super) fn pid(&self) -> u32 {
        self.pid
    }

    fn handle(&self) -> HANDLE {
        HANDLE(self.process.as_raw_handle())
    }

    pub(super) fn try_wait(&mut self) -> io::Result<Option<u32>> {
        // The process object is signalled once it has ended — an exit code of 259 (`STILL_ACTIVE`) is not mistaken for
        //   a running child.
        // SAFETY: the process handle this value owns.
        match unsafe { WaitForSingleObject(self.handle(), 0) } {
            WAIT_OBJECT_0 => self.exit_code().map(Some),
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub(super) fn wait(&mut self) -> io::Result<u32> {
        // SAFETY: the process handle this value owns.
        match unsafe { WaitForSingleObject(self.handle(), INFINITE) } {
            WAIT_OBJECT_0 => self.exit_code(),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub(super) fn kill(&mut self) -> io::Result<()> {
        // SAFETY: the process handle this value owns.
        match unsafe { TerminateProcess(self.handle(), 1) } {
            Ok(()) => Ok(()),
            // `TerminateProcess` refuses a process that has already ended (access denied).
            //   A child in the middle of exiting can be refused too, before it is signalled — that comes back as `Err`.
            Err(_) if self.try_wait()?.is_some() => Ok(()),
            Err(e) => Err(win32_io_error(e)),
        }
    }

    fn exit_code(&self) -> io::Result<u32> {
        let mut code = 0u32;
        // SAFETY: the process handle this value owns + a stack output.
        unsafe { GetExitCodeProcess(self.handle(), &mut code) }.map_err(win32_io_error)?;
        Ok(code)
    }
}

pub(super) fn spawn(
    program: &str,
    line: &str,
    env: &[(String, String)],
    cwd: &Path,
    cols: u16,
    rows: u16,
) -> io::Result<(Console, Child, File, File)> {
    // Looked up in `env` alone, the block the child gets: naming `PATH` and `PATHEXT` as removed makes an entry `env` lacks
    //   read as unset instead of this process's value (`resolve_program` reads no other variable). An entry `env` holds wins.
    let resolved = resolve_program(
        program,
        env,
        &["PATH".to_owned(), "PATHEXT".to_owned()],
        cwd,
    )
    .map_err(|reason| io::Error::new(io::ErrorKind::NotFound, reason))?;
    let Some(path) = resolved.path.to_str() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the program path {:?} is not valid UTF-8", resolved.path),
        ));
    };
    let command_line = format!("{} {line}", argv_quoted(path));

    let size = coord(cols, rows)?;
    let application = wide_nul(resolved.path.as_os_str())?;
    let mut command_line = wide_nul(OsStr::new(&command_line))?;
    let cwd = wide_nul(std::path::absolute(cwd)?.as_os_str())?;
    let env = environment_block(env)?;

    let (input_read, input_write) = pipe()?;
    let (output_read, output_write) = pipe()?;
    // SAFETY: two open pipe ends; the console duplicates them, so ours may close after the call.
    let console = Console(
        unsafe {
            CreatePseudoConsole(
                size,
                HANDLE(input_read.as_raw_handle()),
                HANDLE(output_write.as_raw_handle()),
                PSEUDOCONSOLE_RESIZE_QUIRK | PSEUDOCONSOLE_WIN32_INPUT_MODE,
            )
        }
        .map_err(win32_io_error)?,
    );
    drop(input_read);
    drop(output_write);

    let child = match start_in(&console, &application, &mut command_line, &env, &cwd) {
        Ok(child) => child,
        Err(e) => {
            // Our ends close before the console, so its close cannot wait on output nobody reads (as `ConsoleSpawn`'s
            //   field order does on the success path).
            drop(output_read);
            drop(input_write);
            drop(console);
            return Err(e);
        }
    };
    Ok((
        console,
        child,
        File::from(output_read),
        File::from(input_write),
    ))
}

/// Starts the child with `console` as its console. All slices are NUL-terminated wide strings; `env` is a whole
///   environment block.
fn start_in(
    console: &Console,
    application: &[u16],
    command_line: &mut [u16],
    env: &[u16],
    cwd: &[u16],
) -> io::Result<Child> {
    let mut size = 0usize;
    // SAFETY: asks only for the size — a null list is how the call is documented to answer it (it reports
    //   `ERROR_INSUFFICIENT_BUFFER`, which is the expected outcome here).
    let _ = unsafe {
        InitializeProcThreadAttributeList(
            LPPROC_THREAD_ATTRIBUTE_LIST(std::ptr::null_mut()),
            1,
            0,
            &mut size,
        )
    };
    // u64 slots: the list holds pointers, so its buffer is 8-aligned. Declared before the guard below, so it outlives it.
    let mut buffer = vec![0u64; size.div_ceil(8)];
    let list = LPPROC_THREAD_ATTRIBUTE_LIST(buffer.as_mut_ptr().cast());
    // SAFETY: a writable buffer of at least `size` bytes.
    unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) }.map_err(win32_io_error)?;
    let list = AttributeList(list);
    // SAFETY: the pseudo console attribute takes the console handle itself as its value (Microsoft's ConPTY sample);
    //   the console outlives the `CreateProcessW` call below.
    unsafe {
        UpdateProcThreadAttribute(
            list.0,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            Some(console.0 .0 as *const std::ffi::c_void),
            std::mem::size_of::<HPCON>(),
            None,
            None,
        )
    }
    .map_err(win32_io_error)?;

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    // Invalid standard handles, so the child cannot pick up this process's redirected ones instead of the console's.
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    startup.lpAttributeList = list.0;
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: NUL-terminated wide strings, a writable command line buffer, a double-NUL-terminated wide environment block,
    //   a startup struct whose `cb` names the extended size, and a stack output.
    unsafe {
        CreateProcessW(
            PCWSTR(application.as_ptr()),
            PWSTR(command_line.as_mut_ptr()),
            None,
            None,
            false,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            Some(env.as_ptr().cast()),
            PCWSTR(cwd.as_ptr()),
            &startup.StartupInfo,
            &mut info,
        )
    }
    .map_err(win32_io_error)?;
    // SAFETY: `CreateProcessW` succeeded, so both handles are open and ours to close.
    let (process, _thread) = unsafe {
        (
            OwnedHandle::from_raw_handle(info.hProcess.0),
            OwnedHandle::from_raw_handle(info.hThread.0),
        )
    };
    Ok(Child {
        process,
        pid: info.dwProcessId,
    })
}

/// Deletes an initialized attribute list on drop.
struct AttributeList(LPPROC_THREAD_ATTRIBUTE_LIST);

impl Drop for AttributeList {
    fn drop(&mut self) {
        // SAFETY: a list `InitializeProcThreadAttributeList` initialized, whose buffer is still alive (declared first).
        unsafe { DeleteProcThreadAttributeList(self.0) };
    }
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: two stack outputs; no security attributes, so neither end is inheritable.
    unsafe { CreatePipe(&mut read, &mut write, None, 0) }.map_err(win32_io_error)?;
    // SAFETY: `CreatePipe` succeeded, so both handles are open and ours to close.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read.0),
            OwnedHandle::from_raw_handle(write.0),
        )
    })
}

fn coord(cols: u16, rows: u16) -> io::Result<COORD> {
    let too_big = |_| io::Error::new(io::ErrorKind::InvalidInput, "the console size is too big");
    Ok(COORD {
        X: i16::try_from(cols).map_err(too_big)?,
        Y: i16::try_from(rows).map_err(too_big)?,
    })
}

fn wide_nul(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = text.encode_wide().collect();
    if wide.contains(&0) {
        return Err(nul_inside(text));
    }
    wide.push(0);
    Ok(wide)
}

/// `NAME=value` entries, each NUL-terminated, sorted by name ignoring case as `CreateProcessW` wants
///   (Microsoft: "Changing Environment Variables"), and one more NUL. An entry that fails [`env_entry_passable`] fails the
///   whole block (the value is not named in the error).
fn environment_block(env: &[(String, String)]) -> io::Result<Vec<u16>> {
    let mut entries: Vec<&(String, String)> = env.iter().collect();
    entries.sort_by_cached_key(|(name, _)| sort_key(name));
    let mut block = Vec::new();
    for (name, value) in entries {
        if !env_entry_passable(name, value) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("the environment entry {name:?} cannot be passed"),
            ));
        }
        block.extend(name.encode_utf16());
        block.push(u16::from(b'='));
        block.extend(value.encode_utf16());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

/// A name uppercased one character at a time (a character whose uppercase is not one character stays as is — `ß` does not
///   become `SS`), as UTF-16 units: Windows compares names by uppercasing each unit, not by full Unicode case mapping.
fn sort_key(name: &str) -> Vec<u16> {
    name.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect::<String>()
        .encode_utf16()
        .collect()
}

fn nul_inside(what: &OsStr) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{what:?} holds a NUL character"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(block: &[u16]) -> String {
        String::from_utf16(block).unwrap()
    }

    #[test]
    fn the_environment_block_is_sorted_by_name_ignoring_case_and_ends_with_two_nuls() {
        let env = vec![
            ("b".to_owned(), "2".to_owned()),
            ("A".to_owned(), "1".to_owned()),
            ("=C:".to_owned(), "C:\\x".to_owned()),
            ("Path".to_owned(), "p".to_owned()),
        ];
        assert_eq!(
            decode(&environment_block(&env).unwrap()),
            "=C:=C:\\x\0A=1\0b=2\0Path=p\0\0"
        );
        // `ß` keeps its place after `S` (one-to-one uppercase); full case mapping would tie `STRAßE` with `STRASSE` and keep
        //   the input order. `é` sorts as `É`, after `F`.
        let env = vec![
            ("stra\u{df}e".to_owned(), "1".to_owned()),
            ("STRASSE".to_owned(), "2".to_owned()),
            ("\u{e9}t\u{e9}".to_owned(), "3".to_owned()),
            ("F".to_owned(), "4".to_owned()),
        ];
        assert_eq!(
            decode(&environment_block(&env).unwrap()),
            "F=4\0STRASSE=2\0stra\u{df}e=1\0\u{e9}t\u{e9}=3\0\0"
        );
        assert_eq!(decode(&environment_block(&[]).unwrap()), "\0\0");
    }

    #[test]
    fn the_environment_block_refuses_a_nul_or_a_bad_name() {
        for (name, value) in [("A\0B", "x"), ("A", "x\0y"), ("", "x"), ("A=B", "x")] {
            let env = vec![(name.to_owned(), value.to_owned())];
            assert_eq!(
                environment_block(&env).unwrap_err().kind(),
                io::ErrorKind::InvalidInput,
                "{name:?}"
            );
        }
    }
}

//! Reading through a handle whose final path was checked — the file import rule of agent harness plugins: open, take the
//! final path from the opened handle (links, junctions, `..` and short names resolved by the OS), let the caller judge that
//! path, then read or list through the same handle, so a junction swapped in after the check is never followed. A file
//! import opens only local files ([`open_final_local`]).
// ADR-0439

use std::ffi::OsString;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

/// What a directory entry is, as the listing saw it — a link is not followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    /// A symbolic link or a junction (any name-surrogate reparse point on Windows).
    Link,
    Other,
}

/// Opens `path` for reading — a file or a folder, following links on the way — and answers the handle with its final
/// path as the OS reports it for that handle (Windows `GetFinalPathNameByHandleW`, normalized, `\\?\` form; Linux
/// `/proc/self/fd`; macOS `F_GETPATH`). Two final paths of this function compare with [`super::is_within`]. Never waits
/// on a FIFO: on Unix it opens with `O_NONBLOCK` (which changes nothing for a regular file or a folder), so the caller can
/// refuse what the handle's metadata says is no regular file before anything is read.
#[cfg(windows)]
pub fn open_final(path: &Path) -> io::Result<(File, PathBuf)> {
    use std::os::windows::fs::OpenOptionsExt;
    // Needed to open a folder; harmless for a file.
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let final_path = final_path_of(&file)?;
    Ok((file, final_path))
}

#[cfg(windows)]
fn final_path_of(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, GETFINALPATHNAMEBYHANDLE_FLAGS,
        VOLUME_NAME_DOS,
    };
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: `file` is an open handle for this call and the buffer is passed with its length.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                HANDLE(file.as_raw_handle()),
                &mut buf,
                // Both flags are 0 — normalized name, drive-letter form.
                GETFINALPATHNAMEBYHANDLE_FLAGS(FILE_NAME_NORMALIZED.0 | VOLUME_NAME_DOS.0),
            )
        } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        // A length below the buffer is the written length; otherwise it is the size needed, terminator included.
        if len < buf.len() {
            buf.truncate(len);
            return Ok(PathBuf::from(OsString::from_wide(&buf)));
        }
        buf.resize(len + 1, 0);
    }
}

#[cfg(unix)]
pub fn open_final(path: &Path) -> io::Result<(File, PathBuf)> {
    use std::os::unix::fs::OpenOptionsExt;
    // Without O_NONBLOCK, opening a FIFO for reading waits until a writer opens it.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)?;
    let final_path = final_path_of(&file)?;
    Ok((file, final_path))
}

/// [`open_final`] for a path a plugin passes to a file import: only a local file, checked on the path as given and again
/// on the final path of the handle.
/// - Windows: a drive path of a local drive only (`C:\…`, `\\?\C:\…`). Refused before anything is opened, so no SMB
///   connection is made: a UNC path (`\\server\share`, `\\?\UNC\…`), a device namespace (`\\.\…`,
///   `\\?\GLOBALROOT\…`), a mapped network drive — connected or remembered ([`super::share_root`]) — and a name Win32
///   reads as a device (`NUL`, `CON.txt`, `COM1` — [`super::is_reserved_device_name`]). A loopback admin share
///   (`\\localhost\C$\…`) so cannot reach a folder by another spelling. A final path that is no drive path is refused too.
/// - Unix: a path under `/proc`, `/sys` or `/dev` is refused, and so is a device node; on Linux also a file on a kernel
///   pseudo file system wherever it is mounted (`fstatfs` — procfs, sysfs, cgroup …). `/proc/self/environ` holds this
///   process's environment.
///
/// A refusal is `ErrorKind::PermissionDenied`.
pub fn open_final_local(path: &Path) -> io::Result<(File, PathBuf)> {
    let refused = |why: String| io::Error::new(io::ErrorKind::PermissionDenied, why);
    if !is_local_place(path) {
        return Err(refused(format!(
            "{} is not a local file path",
            path.display()
        )));
    }
    if let Some(why) = refused_before_open(path) {
        return Err(refused(format!("{} {why}", path.display())));
    }
    let (file, final_path) = open_final(path)?;
    if !is_local_place(&final_path) {
        return Err(refused(format!(
            "{} resolves to {}, which is not a local file path",
            path.display(),
            final_path.display()
        )));
    }
    if pseudo_file(&file)? {
        return Err(refused(format!(
            "{} is a device or on a kernel pseudo file system, not a local file",
            path.display()
        )));
    }
    Ok((file, final_path))
}

/// Why a drive path is refused before it is opened — `None` = it may be opened.
// Known residual: a link or junction inside a local path that points at a share is followed by the open, so that share
//   is contacted before the final-path check refuses it.
#[cfg(windows)]
fn refused_before_open(path: &Path) -> Option<&'static str> {
    if super::share_root(path).is_some() {
        return Some("is on a network drive, not a local file path");
    }
    let device = path.components().any(|component| {
        matches!(component, std::path::Component::Normal(name)
            if name.to_str().is_some_and(super::is_reserved_device_name))
    });
    device.then_some("names a Windows device (CON, NUL, COM1 …), not a file")
}

#[cfg(unix)]
fn refused_before_open(_path: &Path) -> Option<&'static str> {
    None
}

#[cfg(windows)]
fn pseudo_file(_file: &File) -> io::Result<bool> {
    Ok(false)
}

/// Whether an opened handle is a device node or (Linux) a file of a kernel pseudo file system.
#[cfg(unix)]
fn pseudo_file(file: &File) -> io::Result<bool> {
    use std::os::unix::fs::FileTypeExt;
    let kind = file.metadata()?.file_type();
    if kind.is_char_device() || kind.is_block_device() {
        return Ok(true);
    }
    pseudo_file_system(file)
}

/// `fstatfs` `f_type` values (`linux/magic.h`) of file systems the kernel makes up — procfs mounted anywhere passes a
/// path rule. devtmpfs is not here: it reports tmpfs's value, which `/tmp` shares; its device nodes are refused above.
#[cfg(target_os = "linux")]
const PSEUDO_FILE_SYSTEMS: &[u64] = &[
    0x9fa0,      // proc
    0x6265_6572, // sysfs
    0x1cd1,      // devpts
    0x6462_6720, // debugfs
    0x7363_6673, // securityfs
    0x0027_e0eb, // cgroup
    0x6367_7270, // cgroup2
    0x7472_6163, // tracefs
    0xcafe_4a11, // bpf
    0x6265_6570, // configfs
    0xde5e_81e4, // efivarfs
    0x6165_676c, // pstore
    0x4249_4e4d, // binfmt_misc
    0xf97c_ff8c, // selinuxfs
    0x4341_5d53, // smackfs
    0x6e73_6673, // nsfs
    0x1980_0202, // mqueue
    0x6573_5543, // fusectl
];

#[cfg(target_os = "linux")]
fn pseudo_file_system(file: &File) -> io::Result<bool> {
    use std::os::unix::io::AsRawFd;
    // SAFETY: `statfs` is plain data; all-zero is a valid value for `fstatfs` to overwrite.
    let mut stat: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: an open descriptor and a pointer to a `statfs` that outlives the call.
    if unsafe { libc::fstatfs(file.as_raw_fd(), &mut stat) } == -1 {
        return Err(io::Error::last_os_error());
    }
    // `f_type` is a signed or unsigned word of 32 or 64 bits by target; the magic values are 32-bit.
    #[allow(clippy::unnecessary_cast)]
    let kind = (stat.f_type as u64) & 0xffff_ffff;
    Ok(PSEUDO_FILE_SYSTEMS.contains(&kind))
}

#[cfg(all(unix, not(target_os = "linux")))]
fn pseudo_file_system(_file: &File) -> io::Result<bool> {
    Ok(false)
}

#[cfg(windows)]
fn is_local_place(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    )
}

#[cfg(unix)]
fn is_local_place(path: &Path) -> bool {
    !["/proc", "/sys", "/dev"]
        .iter()
        .any(|root| path.starts_with(root))
}

#[cfg(target_os = "linux")]
fn final_path_of(file: &File) -> io::Result<PathBuf> {
    use std::os::unix::io::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(target_vendor = "apple")]
fn final_path_of(file: &File) -> io::Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes, NUL included, into the buffer.
    let rc = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buf.as_mut_ptr()) };
    if rc == -1 {
        return Err(io::Error::last_os_error());
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(&buf[..len])))
}

#[cfg(all(unix, not(target_os = "linux"), not(target_vendor = "apple")))]
fn final_path_of(_file: &File) -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "the final path of a handle is not available on this OS",
    ))
}

/// Lists the folder `dir` (opened by [`open_final`]) through its handle — names without `.` and `..`, in the order the
/// file system gives. More than `max` entries is an error (nothing is returned), so a caller never sees a cut list.
#[cfg(windows)]
pub fn list_dir(dir: &File, max: usize) -> io::Result<Vec<(OsString, EntryKind)>> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{ERROR_NO_MORE_FILES, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        FileFullDirectoryInfo, FileFullDirectoryRestartInfo, GetFileInformationByHandleEx,
        FILE_FULL_DIR_INFO,
    };
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const NAME_SURROGATE: u32 = 0x2000_0000;
    // u64 words keep the buffer 8-byte aligned, as the entries need.
    let mut buf = vec![0u64; 8 * 1024];
    let mut entries = Vec::new();
    let mut class = FileFullDirectoryRestartInfo;
    loop {
        // SAFETY: `dir` is an open folder handle and the buffer is passed with its byte size.
        let filled = unsafe {
            GetFileInformationByHandleEx(
                HANDLE(dir.as_raw_handle()),
                class,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
            )
        };
        if let Err(e) = filled {
            if e.code() == ERROR_NO_MORE_FILES.to_hresult() {
                return Ok(entries);
            }
            return Err(super::win32_io_error(e));
        }
        class = FileFullDirectoryInfo;
        let base = buf.as_ptr().cast::<u8>();
        let mut offset = 0usize;
        loop {
            // SAFETY: the OS wrote a chain of FILE_FULL_DIR_INFO records into the buffer; `offset` follows the chain's own
            //   `NextEntryOffset` values, and the name is `FileNameLength` bytes after the fixed part.
            let (next, attributes, reparse_tag, name) = unsafe {
                let info = base.add(offset).cast::<FILE_FULL_DIR_INFO>();
                let name_ptr = std::ptr::addr_of!((*info).FileName).cast::<u16>();
                let name_len = (*info).FileNameLength as usize / 2;
                let name = std::slice::from_raw_parts(name_ptr, name_len).to_vec();
                // For a reparse point, `EaSize` holds the reparse tag (FILE_FULL_DIR_INFO docs).
                (
                    (*info).NextEntryOffset,
                    (*info).FileAttributes,
                    (*info).EaSize,
                    name,
                )
            };
            let is_dot = name == [u16::from(b'.')] || name == [u16::from(b'.'), u16::from(b'.')];
            if !is_dot {
                if entries.len() == max {
                    return Err(io::Error::other(format!(
                        "the folder holds more than {max} entries"
                    )));
                }
                let kind = if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
                    && reparse_tag & NAME_SURROGATE != 0
                {
                    EntryKind::Link
                } else if attributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
                    EntryKind::Dir
                } else {
                    EntryKind::File
                };
                entries.push((OsString::from_wide(&name), kind));
            }
            if next == 0 {
                break;
            }
            offset += next as usize;
        }
    }
}

#[cfg(unix)]
pub fn list_dir(dir: &File, max: usize) -> io::Result<Vec<(OsString, EntryKind)>> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;
    // `fdopendir` takes the descriptor over, so it gets its own copy.
    // SAFETY: duplicating an open descriptor.
    let fd = unsafe { libc::dup(dir.as_raw_fd()) };
    if fd == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` is a fresh descriptor this function owns.
    let stream = unsafe { libc::fdopendir(fd) };
    if stream.is_null() {
        let e = io::Error::last_os_error();
        // SAFETY: `fdopendir` failed, so `fd` is still ours to close.
        unsafe { libc::close(fd) };
        return Err(e);
    }
    // The handle may have been read before; list from the start.
    // SAFETY: `stream` is the open directory stream above.
    unsafe { libc::rewinddir(stream) };
    let mut entries = Vec::new();
    let outcome = loop {
        // SAFETY: `stream` is open; `readdir` returns null at the end (or on an error, told apart by errno).
        let entry = unsafe {
            *errno_location() = 0;
            libc::readdir(stream)
        };
        if entry.is_null() {
            let errno = unsafe { *errno_location() };
            break if errno == 0 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(errno))
            };
        }
        // SAFETY: a non-null entry points at a dirent with a NUL-terminated name.
        let (name, d_type) = unsafe {
            (
                std::ffi::CStr::from_ptr((*entry).d_name.as_ptr())
                    .to_bytes()
                    .to_vec(),
                (*entry).d_type,
            )
        };
        if name == b"." || name == b".." {
            continue;
        }
        if entries.len() == max {
            break Err(io::Error::other(format!(
                "the folder holds more than {max} entries"
            )));
        }
        let kind = match d_type {
            libc::DT_REG => EntryKind::File,
            libc::DT_DIR => EntryKind::Dir,
            libc::DT_LNK => EntryKind::Link,
            _ => EntryKind::Other,
        };
        entries.push((std::ffi::OsStr::from_bytes(&name).to_owned(), kind));
    };
    // SAFETY: closes the stream (and its descriptor) exactly once.
    unsafe { libc::closedir(stream) };
    outcome.map(|()| entries)
}

#[cfg(target_os = "linux")]
unsafe fn errno_location() -> *mut libc::c_int {
    libc::__errno_location()
}

#[cfg(target_os = "android")]
unsafe fn errno_location() -> *mut libc::c_int {
    libc::__errno()
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
#[cfg(unix)]
unsafe fn errno_location() -> *mut libc::c_int {
    libc::__error()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("engram-opened-{tag}-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_folder_and_a_file_open_with_their_final_paths() {
        let dir = temp_dir("final");
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let (_, dir_final) = open_final(&dir).unwrap();
        let (_, file_final) = open_final(&dir.join("a.txt")).unwrap();
        assert!(
            super::super::is_within(&file_final, &dir_final),
            "{file_final:?} not under {dir_final:?}"
        );
        assert!(file_final.ends_with("a.txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_link_resolves_to_its_target_folder() {
        let dir = temp_dir("link");
        let target = dir.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("f.txt"), "x").unwrap();
        let link = dir.join("link");
        super::super::link_dir(&target, &link).unwrap();
        let (_, through_link) = open_final(&link.join("f.txt")).unwrap();
        let (_, target_final) = open_final(&target).unwrap();
        assert!(
            super::super::is_within(&through_link, &target_final),
            "{through_link:?}"
        );
        let (_, link_final) = open_final(&link).unwrap();
        assert!(super::super::same_path(&link_final, &target_final));
        super::super::unlink_dir(&link).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn open_final_local_opens_a_local_file() {
        let dir = temp_dir("local");
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let (_, plain) = open_final_local(&dir.join("a.txt")).unwrap();
        assert!(plain.ends_with("a.txt"));
        #[cfg(windows)]
        {
            let verbatim = PathBuf::from(format!(r"\\?\{}", dir.join("a.txt").display()));
            let (_, through_verbatim) = open_final_local(&verbatim).unwrap();
            assert!(super::super::same_path(&through_verbatim, &plain));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Each form is refused by the check on the path as given — the message of that check — so nothing was opened: an
    /// SMB path would otherwise fail with a network error, or (the loopback admin share) open and be refused only by its
    /// final path.
    #[cfg(windows)]
    #[test]
    fn open_final_local_refuses_unc_and_device_paths_before_opening() {
        let local = temp_dir("unc");
        std::fs::write(local.join("a.txt"), "x").unwrap();
        let drive_relative = local.join("a.txt").display().to_string();
        let admin_share = format!(
            r"\\localhost\{}$\{}",
            &drive_relative[..1],
            &drive_relative[3..]
        );
        for path in [
            r"\\engram-s522.invalid\share\a.txt".to_owned(),
            "//engram-s522.invalid/share/a.txt".to_owned(),
            r"\\?\UNC\engram-s522.invalid\share\a.txt".to_owned(),
            admin_share,
            r"\\.\NUL".to_owned(),
            r"\\.\C:\Windows\win.ini".to_owned(),
            r"\\?\GLOBALROOT\Device\Null".to_owned(),
        ] {
            let error = open_final_local(Path::new(&path)).unwrap_err();
            assert_eq!(
                error.kind(),
                io::ErrorKind::PermissionDenied,
                "{path}: {error}"
            );
            assert!(
                error.to_string().ends_with("is not a local file path"),
                "{path}: {error}"
            );
        }
        std::fs::remove_dir_all(&local).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn open_final_local_refuses_a_device_name_in_a_drive_path_before_opening() {
        let dir = temp_dir("device");
        for name in ["NUL", "con.txt", "COM1", "lpt1.log", r"AUX\a.txt"] {
            let path = dir.join(name);
            let error = open_final_local(&path).unwrap_err();
            assert_eq!(
                error.kind(),
                io::ErrorKind::PermissionDenied,
                "{name}: {error}"
            );
            assert!(
                error.to_string().contains("names a Windows device"),
                "{name}: {error}"
            );
        }
        std::fs::write(dir.join("CONSOLE.txt"), "x").unwrap();
        assert!(open_final_local(&dir.join("CONSOLE.txt")).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The final-path half of the rule: what `GetFinalPathNameByHandleW` answers for a network file is a `\\?\UNC\` path.
    /// (No test here makes a local path resolve to a share — that needs a mapped drive or a symbolic link to one.)
    #[cfg(windows)]
    #[test]
    fn only_a_drive_path_counts_as_local() {
        for (path, local) in [
            (r"C:\x\a.txt", true),
            (r"\\?\C:\x\a.txt", true),
            (r"\\?\UNC\server\share\a.txt", false),
            (r"\\server\share\a.txt", false),
            (
                r"\\?\Volume{00000000-0000-0000-0000-000000000000}\a.txt",
                false,
            ),
            (r"\\.\pipe\x", false),
            (r"\x\a.txt", false),
        ] {
            assert_eq!(is_local_place(Path::new(path)), local, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn open_final_local_refuses_proc_sys_and_dev_as_given_and_through_a_link() {
        for path in [
            "/proc/self/environ",
            "/sys/kernel",
            "/dev/null",
            "//proc/self/environ",
        ] {
            let error = open_final_local(Path::new(path)).unwrap_err();
            assert_eq!(
                error.kind(),
                io::ErrorKind::PermissionDenied,
                "{path}: {error}"
            );
            assert!(
                error.to_string().ends_with("is not a local file path"),
                "{path}: {error}"
            );
        }
        let dir = temp_dir("pseudo");
        let link = dir.join("null-link");
        std::os::unix::fs::symlink("/dev/null", &link).unwrap();
        let error = open_final_local(&link).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied, "{error}");
        assert!(error.to_string().contains("resolves to"), "{error}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A device node and a procfs file are refused by what the handle is, not by where it is: `pseudo_file` is asked
    /// directly on handles `open_final` opened, as a procfs mounted elsewhere (which needs root) would give.
    #[cfg(unix)]
    #[test]
    fn a_device_node_or_a_pseudo_file_system_file_is_no_local_file() {
        let (null, _) = open_final(Path::new("/dev/null")).unwrap();
        assert!(pseudo_file(&null).unwrap());
        let dir = temp_dir("plain");
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let (plain, _) = open_final(&dir.join("a.txt")).unwrap();
        assert!(!pseudo_file(&plain).unwrap());
        #[cfg(target_os = "linux")]
        {
            let (status, _) = open_final(Path::new("/proc/self/status")).unwrap();
            assert!(pseudo_file(&status).unwrap());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn open_final_does_not_wait_on_a_fifo() {
        let dir = temp_dir("fifo");
        let fifo = dir.join("pipe");
        let name = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        // SAFETY: a NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let (opener, opened) = std::sync::mpsc::channel();
        let path = fifo.clone();
        std::thread::spawn(move || {
            let _ = opener
                .send(open_final(&path).map(|(file, _)| file.metadata().map(|m| m.is_file())));
        });
        let answer = opened
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("opening a FIFO waited for a writer");
        assert!(matches!(answer, Ok(Ok(false))), "{answer:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn list_dir_reads_entries_through_the_handle_and_refuses_more_than_max() {
        let dir = temp_dir("list");
        std::fs::write(dir.join("f.txt"), "x").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        super::super::link_dir(&dir.join("sub"), &dir.join("lnk")).unwrap();
        let (handle, _) = open_final(&dir).unwrap();
        let mut entries = list_dir(&handle, 10).unwrap();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            entries,
            vec![
                (OsString::from("f.txt"), EntryKind::File),
                (OsString::from("lnk"), EntryKind::Link),
                (OsString::from("sub"), EntryKind::Dir),
            ]
        );
        // The same handle lists again from the start.
        assert_eq!(list_dir(&handle, 10).unwrap().len(), 3);
        assert!(list_dir(&handle, 2).is_err());
        super::super::unlink_dir(&dir.join("lnk")).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

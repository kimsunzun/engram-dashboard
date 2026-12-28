//! The OS rules for handling files — opening while denying others' writes (Windows share mode; unix an exclusive `flock`)
//! and classifying that failure · the verdict
//! and retry for a failure caused by someone holding the file briefly · folder sync · creating and walking directory
//! links (`link`) · path keys and path comparison (`path_key`) · folder-path normalization, the plain spelling of a
//! verbatim path and the Win32 reserved-device-name test (`normalize`) · file identity (`identity`) · the network share a path is on
//! (`share_root`) · the kind of a path's root (`root_kind`) · a rename that never replaces (`rename` — `rename_no_replace`) · making what is below a folder
//! removable without following links (`removable` — `make_removable` · `make_entry_removable` ·
//! `make_entries_removable`) · a folder's modified time (`times` —
//! `set_folder_modified`) · opening with the final path of the handle and listing a folder through it (`opened` —
//! `open_final` · `open_final_local` · `list_dir`) · whether a path is under another (`is_within`) · opening a file for reading without following its last name (`open_read_no_follow`) · a
//! path as forward-slash text (`forward_slash_text`). The Windows opens in this file use std only —
//! `OpenOptionsExt::share_mode` goes down as is to `CreateFileW`'s share mode, so the same kernel behaviour comes
//! without unsafe; the unix lock is one `flock` call through `libc` (ADR-0430).

// ADR-0266, ADR-0291

use std::fs::File;
use std::io;
use std::path::Path;
use std::time::Duration;

mod identity;
mod link;
mod normalize;
mod opened;
mod path_key;
mod removable;
mod rename;
mod times;

pub use identity::{file_identity, opened_identity, FileIdentity};
pub use link::{link_dir, unlink_dir};
pub use normalize::{is_reserved_device_name, normalize_folder, plain_path, NotAbsolute};
pub use opened::{list_dir, open_final, open_final_local, EntryKind};
pub use path_key::{is_within, path_key, same_path, PathKey};
pub use removable::{make_entries_removable, make_entry_removable, make_removable};
pub use rename::rename_no_replace;
pub use times::set_folder_modified;

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

/// Opens for read+write, creating the file if missing; existing content is not truncated. While this handle is open, other opens are
///   shared **read only** — an open requesting write or delete (rename included) fails with a sharing violation
/// ([`is_sharing_violation`]); conversely, if someone already has the file open with write access or blocking write sharing, this open
///   fails with a sharing violation. A read open where the other side shares writing (the default of `std::fs::read`)
/// opens alongside; a read open sharing only reading collides with this handle's write access (measured 2026-08-14 — ADR-0135). A
///   read-only-**attribute** file fails with access denied ([`is_access_denied`]), not a sharing violation.
/// Unix = no share modes: an exclusive `flock` on the opened descriptor, taken without waiting, is the exclusion. A second
///   lock attempt — another process, or another open of the same file in this process — fails with the raw `EWOULDBLOCK`
///   ([`is_sharing_violation`]); reads, writes, renames and deletes by others are not blocked (the lock is advisory). After locking,
///   the descriptor must still be the file at `path` (same device and inode); if the path was replaced or deleted in between, it
///   closes and tries again, then fails with an `Io` error. A new file is created `0600` and an existing one is set to `0600`
///   when its permission bits differ (the daemon's `daemon.json`; its token is in a file of its own — ADR-0395); on macOS an
///   extended ACL on it (inherited from the folder, say) is removed too, as macOS checks ACL entries before the mode bits. A
///   symbolic link at `path` (`O_NOFOLLOW` — `ELOOP`) and a file with other hard links are refused with an `Io` error before
///   anything is changed or written — callers write through the returned descriptor, which would rewrite and narrow someone else's
///   file. The file is never unlinked here, and the descriptor is close-on-exec (std default), so spawned children do not inherit the
///   lock.
#[cfg(windows)]
pub fn open_deny_write(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // `FILE_SHARE_READ` alone — adding `WRITE` or `DELETE` would let others' write opens and deletes succeed and what this function blocks
    //   would vanish.
    const FILE_SHARE_READ: u32 = 1;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
}
// ADR-0430: flock on the record file itself; never unlinked; owner-only.
#[cfg(unix)]
pub fn open_deny_write(path: &Path) -> io::Result<File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
    /// Tries after the first one when the path no longer names the locked file.
    const REPLACED_RETRIES: u32 = 3;
    const OWNER_ONLY: u32 = 0o600;
    for _ in 0..=REPLACED_RETRIES {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .mode(OWNER_ONLY)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        // SAFETY: `file` owns an open descriptor for the whole call; `flock` only reads its arguments.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // The path may have been replaced or deleted between the open and the lock — a lock on an orphaned inode excludes
        //   nobody who opens the path afterwards.
        let locked = file.metadata()?;
        match std::fs::symlink_metadata(path) {
            Ok(now) if now.dev() == locked.dev() && now.ino() == locked.ino() => {
                // ADR-0434: another name for the same file would be rewritten through this descriptor.
                if locked.nlink() != 1 {
                    return Err(io::Error::other(
                        "the lock file has other hard links — refusing to lock and rewrite it",
                    ));
                }
                if locked.permissions().mode() & 0o7777 != OWNER_ONLY {
                    file.set_permissions(std::fs::Permissions::from_mode(OWNER_ONLY))?;
                }
                // Linux needs nothing more: with a POSIX ACL the group bits of the mode are the ACL mask, so `0600` masks every named
                //   user and group entry to nothing, and the other entry is the other bits (acl(5)).
                #[cfg(target_os = "macos")]
                clear_extended_acl(&file)?;
                return Ok(file);
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(
        "the lock file was replaced or deleted while it was being locked",
    ))
}

/// macOS: replaces the file's extended ACL with an empty one — the mode bits alone then decide. Fails closed: an `Err` here fails
///   the lock open. When the update is refused as unsupported (`ENOTSUP`/`EOPNOTSUPP` — FAT, exFAT, some network volumes; the data
///   folder can sit on a USB drive) the file's extended ACL is read back: none there (or reading is unsupported too) is `Ok`; an ACL
///   with any entry is `Err` — that mount enforces an ACL it will not let us remove. `libc` does not declare the ACL calls; they
///   are in libSystem (`sys/acl.h`).
// ADR-0434
#[cfg(target_os = "macos")]
fn clear_extended_acl(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    /// `acl_type_t`'s `ACL_TYPE_EXTENDED` (`sys/acl.h`).
    const ACL_TYPE_EXTENDED: libc::c_int = 0x0000_0100;
    extern "C" {
        fn acl_init(count: libc::c_int) -> *mut libc::c_void;
        fn acl_set_fd_np(fd: libc::c_int, acl: *mut libc::c_void, kind: libc::c_int)
            -> libc::c_int;
        fn acl_free(obj: *mut libc::c_void) -> libc::c_int;
        fn acl_get_fd_np(fd: libc::c_int, kind: libc::c_int) -> *mut libc::c_void;
        fn acl_get_entry(
            acl: *mut libc::c_void,
            entry_id: libc::c_int,
            entry: *mut *mut libc::c_void,
        ) -> libc::c_int;
    }
    /// `acl_get_entry`'s `ACL_FIRST_ENTRY` (`sys/acl.h`).
    const ACL_FIRST_ENTRY: libc::c_int = 0;
    let unsupported =
        |e: &io::Error| matches!(e.raw_os_error(), Some(libc::ENOTSUP | libc::EOPNOTSUPP));
    // SAFETY: `acl_init` allocates an empty ACL or returns null with errno set.
    let empty = unsafe { acl_init(0) };
    if empty.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `file` owns an open descriptor and `empty` is a valid ACL for the whole call.
    let set = unsafe { acl_set_fd_np(file.as_raw_fd(), empty, ACL_TYPE_EXTENDED) };
    let outcome = if set == 0 {
        Ok(())
    } else {
        let e = io::Error::last_os_error();
        if unsupported(&e) {
            // ADR-0430: accept only when no ACL entry is there to be enforced.
            // SAFETY: `file` owns an open descriptor; the call returns a new ACL or null with errno set.
            let current = unsafe { acl_get_fd_np(file.as_raw_fd(), ACL_TYPE_EXTENDED) };
            if current.is_null() {
                let read = io::Error::last_os_error();
                if read.raw_os_error() == Some(libc::ENOENT) || unsupported(&read) {
                    Ok(())
                } else {
                    Err(read)
                }
            } else {
                let mut entry: *mut libc::c_void = std::ptr::null_mut();
                // SAFETY: `current` is the valid ACL just read and `entry` a writable slot for one entry handle.
                let has_entry = unsafe { acl_get_entry(current, ACL_FIRST_ENTRY, &mut entry) } == 0;
                // SAFETY: frees the ACL `acl_get_fd_np` returned, exactly once; `entry` points into it and is not used after.
                unsafe {
                    acl_free(current);
                }
                if has_entry {
                    Err(io::Error::other(format!(
                        "the lock file carries an extended ACL this volume will not let us remove: {e}"
                    )))
                } else {
                    Ok(())
                }
            }
        } else {
            Err(e)
        }
    };
    // SAFETY: frees the ACL `acl_init` returned, exactly once.
    unsafe {
        acl_free(empty);
    }
    outcome
}

/// Opens the file at `path` for reading without following its last name — the folders above it resolve as usual. The
/// caller checks what it opened on the handle (`File::metadata`, [`opened_identity`]) before it reads.
///
/// - Windows: opened first as itself (`FILE_FLAG_OPEN_REPARSE_POINT` with `FILE_FLAG_BACKUP_SEMANTICS`, so a folder
///   opens too). A link there (a name-surrogate reparse point, a junction included) is answered as so opened — the
///   handle's metadata says link. Any other reparse point (a cloud placeholder, a deduplicated file — data a file-system
///   filter supplies, which a handle opened as itself would read raw) is opened again by its path, followed (it is no
///   link), and that handle is answered only when it has the identity of the first; otherwise an error, nothing read.
///   (A `compact /exe` WOF file reads the same either way here: the filter hides its reparse point — measured
///   2026-11-24.)
/// - Other OSes: `O_NOFOLLOW` — a link there is refused (`ELOOP`); a folder opens.
// ADR-0365
#[cfg(windows)]
pub fn open_read_no_follow(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FileAttributeTagInfo, FILE_ATTRIBUTE_TAG_INFO};
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    let open = |flags: u32| {
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(flags)
            .open(path)
    };
    let itself = open(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)?;
    let tag: FILE_ATTRIBUTE_TAG_INFO = file_info(&itself, FileAttributeTagInfo)?;
    if !filtered_reparse_point(tag.FileAttributes, tag.ReparseTag) {
        return Ok(itself);
    }
    let followed = open(FILE_FLAG_BACKUP_SEMANTICS)?;
    match (opened_identity(&itself), opened_identity(&followed)) {
        (Ok(first), Ok(second)) if first == second => Ok(followed),
        _ => Err(io::Error::other(
            "a reparse point opened again is not provably the entry opened first",
        )),
    }
}

/// Whether attributes and a reparse tag (`FILE_ATTRIBUTE_TAG_INFO`) are of a reparse point that is no link — one a
/// file-system filter answers for, whose data a handle opened as itself may not show.
#[cfg(windows)]
fn filtered_reparse_point(attributes: u32, reparse_tag: u32) -> bool {
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const NAME_SURROGATE: u32 = 0x2000_0000;
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && reparse_tag & NAME_SURROGATE == 0
}
#[cfg(unix)]
pub fn open_read_no_follow(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

/// Was it blocked by the sharing restriction of a handle someone else holds (Windows `ERROR_SHARING_VIOLATION`; unix the raw
///   `EWOULDBLOCK`/`EAGAIN` of a lock another descriptor holds — [`open_deny_write`]); once that handle closes the same open can succeed.
/// std classifies the Windows code as `ErrorKind::Uncategorized`, so `kind()` cannot tell it (measured 2026-08-14).
// ADR-0430
pub fn is_sharing_violation(e: &io::Error) -> bool {
    #[cfg(windows)]
    {
        e.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
    }
    #[cfg(unix)]
    {
        matches!(e.raw_os_error(), Some(code) if code == libc::EWOULDBLOCK || code == libc::EAGAIN)
    }
}

/// Was access itself denied (Windows `ERROR_ACCESS_DENIED` — ACL denial, and opening a read-only-attribute file for writing). Unlike a
///   sharing violation it does not clear when another handle closes. Outside Windows = always false —
/// other OSes' `PermissionDenied` does not count.
pub fn is_access_denied(e: &io::Error) -> bool {
    cfg!(windows) && e.raw_os_error() == Some(ERROR_ACCESS_DENIED)
}

/// Is it a failure caused by someone briefly holding the file — antivirus/indexers make open, read and rename fail like this and the same
///   attempt can succeed after they let go; [`retry_busy`] uses this. Counts: `ErrorKind::PermissionDenied`
/// (all OSes; Windows `ERROR_ACCESS_DENIED` is this kind too) · Windows `ERROR_SHARING_VIOLATION`(32) · `ERROR_LOCK_VIOLATION`(33).
/// ★Unlike [`is_access_denied`], access denied counts as locked★ — never-clearing denials (read-only attribute, ACLs) are mixed in, so
///   those failures come back late, by [`retry_busy`]'s budget.
/// ★32 and 33 cannot be caught by kind★ — std maps only 5 to `PermissionDenied`, leaving those two unnamed, so the OS code is read. On
///   other OSes those numbers are different errors (Linux 32 = `EPIPE`).
// ADR-0291: the lock decision · retry are a single platform policy.
pub fn is_busy(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::PermissionDenied
        || (cfg!(windows)
            && matches!(
                e.raw_os_error(),
                Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
            ))
}

/// The budget of [`retry_busy`] — up to `retries` retries after the first attempt, waiting `pause` before each; worst-case extra wait =
///   `retries × pause`.
#[derive(Clone, Copy, Debug)]
pub struct Retry {
    pub retries: u32,
    pub pause: Duration,
}

/// Does `attempt` once and, if [`is_busy`], sleeps `retry.pause` and retries — at most `retry.retries + 1` attempts. Success and non-lock
///   errors return at once; no sleep after the last attempt; on budget exhaustion the last lock error
/// is returned as is. No logs (header rule 4).
pub fn retry_busy<T>(retry: Retry, attempt: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    retry_busy_with(retry, attempt, std::thread::sleep)
}

/// Same as [`retry_busy`] but calls `pause` instead of sleeping (passing `retry.pause` before each retry) — the seam letting a test count
///   retries without sleeping.
pub fn retry_busy_with<T>(
    retry: Retry,
    mut attempt: impl FnMut() -> io::Result<T>,
    mut pause: impl FnMut(Duration),
) -> io::Result<T> {
    let mut retries = 0;
    loop {
        match attempt() {
            Err(e) if is_busy(&e) && retries < retry.retries => {
                retries += 1;
                pause(retry.pause);
            }
            outcome => return outcome,
        }
    }
}

/// Persists one rename inside a folder to disk — called after an atomic write's rename. Outside Windows = opens the folder and `sync_all`
///   (missing folder = `NotFound`); Windows = nothing, `Ok` even if the folder is missing.
// ADR-0291
#[cfg(windows)]
pub fn sync_dir(_dir: &Path) -> io::Result<()> {
    // std `File::open` cannot open folders on Windows (`PermissionDenied` · raw 5 — measured 2026-10-10 · rustc 1.95).
    Ok(())
}
#[cfg(not(windows))]
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// The root of the network share `path` is on, or `None`. Windows: `\\server\share\` for a UNC path (`\\server\share\…`
/// or `\\?\UNC\server\share\…`); `X:\` for a drive letter whose drive type is remote (a mapped network drive), or that
/// has no volume behind it but a network connection Windows remembers for the letter (a mapped drive that is not
/// connected — it may answer another drive type than remote); `None` for a relative path (`Z:child` included), any
/// other drive letter (local, removable, absent) or another prefix. Other systems: `None`.
/// No stat of `path` — for a drive letter, only the drive-type query and, for a letter with no volume, the remembered
/// connection query (`WNetGetConnectionW`). Whether these two calls contact the server for a disconnected drive is not
/// confirmed (TRD R9); this function puts no time bound on them.
/// A caller stats the answer to tell an absent folder from a share that is not reachable (Windows answers
/// `NotFound` for both).
// ADR-0387
#[cfg(windows)]
pub fn share_root(path: &Path) -> Option<std::path::PathBuf> {
    share_root_with(path, |letter, root| {
        network_drive(drive_type(root), || remembered_connection(letter))
    })
}
#[cfg(not(windows))]
pub fn share_root(_path: &Path) -> Option<std::path::PathBuf> {
    None
}

/// What the root of a path is, read without a stat of the path — whether the path may be probed with no wait on the
/// network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    /// A drive letter with a local volume behind it (fixed, removable, CD-ROM, RAM disk).
    LocalPresent,
    /// A drive letter with no volume behind it and no network connection Windows remembers for it (an unplugged or
    /// unmounted volume).
    LocalAbsent,
    /// A UNC path, a network drive letter, or a letter with a remembered network connection (the rules of
    /// [`share_root`]).
    Network,
    /// A relative path (`X:child` included), another prefix (`\\.\`, `\\?\Volume{…}`), or a letter whose drive type
    /// Windows cannot tell. Other systems: always.
    Unknown,
}

/// The kind of `path`'s root. Windows: for a drive letter, the drive-type query and — only for a letter with no
/// volume or an unknown type — the remembered connection query, as [`share_root`] does (same unconfirmed wait for a
/// disconnected drive). Other systems: [`RootKind::Unknown`] (no caller there probes paths by root).
// ADR-0455
#[cfg(windows)]
pub fn root_kind(path: &Path) -> RootKind {
    root_kind_with(path, drive_type, remembered_connection)
}
#[cfg(not(windows))]
pub fn root_kind(_path: &Path) -> RootKind {
    RootKind::Unknown
}

/// [`root_kind`] with the drive-type and remembered-connection queries passed in, so the rules are tested without
/// such drives.
#[cfg(windows)]
fn root_kind_with(
    path: &Path,
    drive_type: impl FnOnce(&str) -> u32,
    remembered: impl FnOnce(u8) -> bool,
) -> RootKind {
    use std::path::{Component, Prefix};
    /// `GetDriveTypeW`'s local volume answers — removable, fixed, CD-ROM, RAM disk.
    const LOCAL_VOLUMES: [u32; 4] = [2, 3, 5, 6];
    if !path.is_absolute() {
        return RootKind::Unknown;
    }
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return RootKind::Unknown;
    };
    match prefix.kind() {
        Prefix::UNC(..) | Prefix::VerbatimUNC(..) => RootKind::Network,
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let kind = drive_type(&format!(r"{}:\", char::from(letter)));
            if network_drive(kind, || remembered(letter)) {
                RootKind::Network
            } else if LOCAL_VOLUMES.contains(&kind) {
                RootKind::LocalPresent
            } else if kind == DRIVE_NO_ROOT_DIR {
                RootKind::LocalAbsent
            } else {
                RootKind::Unknown
            }
        }
        _ => RootKind::Unknown,
    }
}

/// `path` as text with `/` as its separator: on Windows each `\` becomes `/` (`D:\Library\hooks` →
/// `D:/Library/hooks`, `\\srv\team$\x` → `//srv/team$/x`); other systems keep it as spelled. A path that is not
/// UTF-8 comes back lossy (`U+FFFD` for what cannot be read). No I/O.
// ADR-0420
pub fn forward_slash_text(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.into_owned()
    }
}

/// Whether a folder entry is hidden from a person: a name with a leading dot, or — Windows — the hidden attribute (of the entry itself, not of
/// what a link leads to; an attribute that cannot be read counts as not hidden).
pub fn is_hidden_entry(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_name()
        .as_encoded_bytes()
        .first()
        .is_some_and(|first| *first == b'.')
        || has_hidden_attribute(entry)
}
#[cfg(windows)]
fn has_hidden_attribute(entry: &std::fs::DirEntry) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;
    entry
        .metadata()
        .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0)
}
#[cfg(not(windows))]
fn has_hidden_attribute(_entry: &std::fs::DirEntry) -> bool {
    false
}

/// Whether a folder entry is a folder, or a link to one. Windows: a link carries its own kind, so what it leads to is not asked — a link to a
/// disconnected share must not hold the reader up — and a folder link that leads nowhere counts. Other systems: a link says nothing about its
/// target, so it is followed (which can wait) and one that leads nowhere does not count.
#[cfg(windows)]
pub fn leads_to_folder(entry: &std::fs::DirEntry) -> io::Result<bool> {
    use std::os::windows::fs::FileTypeExt;
    let kind = entry.file_type()?;
    Ok(kind.is_dir() || kind.is_symlink_dir())
}
#[cfg(not(windows))]
pub fn leads_to_folder(entry: &std::fs::DirEntry) -> io::Result<bool> {
    let kind = entry.file_type()?;
    Ok(if kind.is_symlink() {
        std::fs::metadata(entry.path()).is_ok_and(|to| to.is_dir())
    } else {
        kind.is_dir()
    })
}

/// The roots a path on this PC can start from — Windows: each drive letter with a volume behind it, and each network drive, connected or only
/// remembered (the rules and the unconfirmed wait of [`root_kind`]); other systems: `/`. No root is opened, so one listed may not answer.
#[cfg(windows)]
pub fn drive_roots() -> Vec<std::path::PathBuf> {
    ('A'..='Z')
        .map(|letter| std::path::PathBuf::from(format!(r"{letter}:\")))
        .filter(|root| matches!(root_kind(root), RootKind::LocalPresent | RootKind::Network))
        .collect()
}
#[cfg(not(windows))]
pub fn drive_roots() -> Vec<std::path::PathBuf> {
    vec!["/".into()]
}

/// Whether `meta` (a file's, not followed through a link) carries an executable bit: any of the unix `x` bits. Windows
/// has no such bit, so there it is always false.
// ADR-0516: the runtime bundle's tree digest and its tar entries record this bit.
#[cfg(unix)]
pub fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}
#[cfg(not(unix))]
pub fn is_executable(_meta: &std::fs::Metadata) -> bool {
    false
}

/// [`share_root`] with the drive-letter question (`network(letter, "X:\")` — whether that drive is a network drive)
/// passed in, so the path rules are tested without a mapped drive.
#[cfg(windows)]
fn share_root_with(
    path: &Path,
    network: impl FnOnce(u8, &str) -> bool,
) -> Option<std::path::PathBuf> {
    use std::path::{Component, Prefix};
    // A drive-relative path (`Z:child`) has a `Disk` prefix too — it names no folder of its own.
    if !path.is_absolute() {
        return None;
    }
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return None;
    };
    match prefix.kind() {
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            let mut root = std::ffi::OsString::from(r"\\");
            root.push(server);
            root.push(r"\");
            root.push(share);
            root.push(r"\");
            Some(root.into())
        }
        Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
            let root = format!(r"{}:\", char::from(letter));
            network(letter, &root).then(|| root.into())
        }
        _ => None,
    }
}

/// `GetDriveTypeW`'s answers this file reads — the constants sit in the `Win32_System_WindowsProgramming` binding
/// feature, which this crate does not turn on for three numbers.
#[cfg(windows)]
const DRIVE_UNKNOWN: u32 = 0;
#[cfg(windows)]
const DRIVE_NO_ROOT_DIR: u32 = 1;
#[cfg(windows)]
const DRIVE_REMOTE: u32 = 4;

/// Whether a drive letter of drive type `kind` is a network drive: remote, or — with no volume behind the letter
/// (unknown / no root) — a letter with a remembered network connection (`remembered`, asked only then). A letter with a
/// local volume is never a mapped one, so it is not asked.
#[cfg(windows)]
fn network_drive(kind: u32, remembered: impl FnOnce() -> bool) -> bool {
    match kind {
        DRIVE_REMOTE => true,
        DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => remembered(),
        _ => false,
    }
}

/// The drive type of drive root `root` (`X:\`).
#[cfg(windows)]
fn drive_type(root: &str) -> u32 {
    use windows::core::PCWSTR;
    let wide = wide_nul(root);
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; the call only reads it.
    unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(PCWSTR(wide.as_ptr())) }
}

/// Whether Windows holds a network connection for drive letter `letter` (`X:`), connected or remembered but not
/// connected (`ERROR_CONNECTION_UNAVAIL`). Any other answer — not redirected, no network provider, a failure — is no.
#[cfg(windows)]
fn remembered_connection(letter: u8) -> bool {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::{ERROR_CONNECTION_UNAVAIL, ERROR_MORE_DATA, NO_ERROR};
    let local = wide_nul(&format!("{}:", char::from(letter)));
    let mut remote = [0u16; 512];
    let mut len = remote.len() as u32;
    // SAFETY: `local` is NUL-terminated and `remote` holds `len` UTF-16 units; both outlive the call, which writes at
    //   most `len` units into `remote` and the needed size into `len`.
    let answer = unsafe {
        windows::Win32::NetworkManagement::WNet::WNetGetConnectionW(
            PCWSTR(local.as_ptr()),
            PWSTR(remote.as_mut_ptr()),
            &mut len,
        )
    };
    answer == NO_ERROR || answer == ERROR_CONNECTION_UNAVAIL || answer == ERROR_MORE_DATA
}

/// `text` as a NUL-terminated UTF-16 string.
#[cfg(windows)]
pub(crate) fn wide_nul(text: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// One `GetFileInformationByHandleEx` query of `file` — `class` is the info class whose struct is `T`.
#[cfg(windows)]
fn file_info<T: Default>(
    file: &File,
    class: windows::Win32::Storage::FileSystem::FILE_INFO_BY_HANDLE_CLASS,
) -> io::Result<T> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::GetFileInformationByHandleEx;
    let mut info = T::default();
    // SAFETY: `file` is a handle open for this call, and the buffer is a `T` of exactly the size passed — every caller
    //   passes the info class and its struct as a pair.
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            class,
            (&mut info as *mut T).cast(),
            std::mem::size_of::<T>() as u32,
        )
    }
    .map_err(win32_io_error)?;
    Ok(info)
}

/// One `SetFileInformationByHandle` call on `file` — `class` is the info class whose struct is `T`.
#[cfg(windows)]
fn set_file_info<T>(
    file: &File,
    class: windows::Win32::Storage::FileSystem::FILE_INFO_BY_HANDLE_CLASS,
    info: &T,
) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::SetFileInformationByHandle;
    // SAFETY: `file` is a handle open for this call, and `info` is a `T` of exactly the size passed — every caller
    //   passes the info class and its struct as a pair.
    unsafe {
        SetFileInformationByHandle(
            HANDLE(file.as_raw_handle()),
            class,
            (info as *const T).cast(),
            std::mem::size_of::<T>() as u32,
        )
    }
    .map_err(win32_io_error)
}

// A FACILITY_WIN32 HRESULT (`0x8007xxxx`) turns back into the original Win32 code in its low 16 bits — carrying the HRESULT as the
//   OS code would make `kind()` `Uncategorized`, unreadable to the classifiers above.
#[cfg(windows)]
pub(crate) fn win32_io_error(e: windows::core::Error) -> io::Error {
    let hresult = e.code().0 as u32;
    if hresult & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((hresult & 0xFFFF) as i32)
    } else {
        io::Error::other(e)
    }
}

/// A fresh folder for one test (`engram-platform-<tag>-<pid>-<uuid>`), removed with all it holds when dropped — also
/// when an assertion fails midway; best effort (a removal error is ignored). std `remove_dir_all` does not follow links.
#[cfg(test)]
struct Scratch(std::path::PathBuf);

#[cfg(test)]
impl Scratch {
    fn new(tag: &str) -> Self {
        Self::at(&std::env::temp_dir(), tag)
    }

    fn at(parent: &Path, tag: &str) -> Self {
        let dir = parent.join(format!(
            "engram-platform-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&dir).expect("test folder");
        Self(dir)
    }
}

#[cfg(test)]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ADR-0420
    #[test]
    fn forward_slash_text_turns_windows_separators_and_keeps_other_spellings() {
        let spelled = r"D:\Library\hooks\notify";
        let expected = if cfg!(windows) {
            "D:/Library/hooks/notify"
        } else {
            spelled
        };
        assert_eq!(forward_slash_text(Path::new(spelled)), expected);
        let share = r"\\srv\team$\x";
        let expected = if cfg!(windows) {
            "//srv/team$/x"
        } else {
            share
        };
        assert_eq!(forward_slash_text(Path::new(share)), expected);
        assert_eq!(forward_slash_text(Path::new("/srv/a b/x")), "/srv/a b/x");
    }

    #[test]
    fn a_leading_dot_hides_an_entry_and_so_does_the_windows_attribute() {
        let folder = Scratch::new("hidden");
        for name in [".dot", "plain", "marked"] {
            std::fs::create_dir(folder.0.join(name)).unwrap();
        }
        #[cfg(windows)]
        {
            use windows::core::PCWSTR;
            use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN};
            let wide: Vec<u16> = wide_nul(&folder.0.join("marked").to_string_lossy());
            // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; the call only reads it.
            unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_HIDDEN) }.unwrap();
        }
        let mut hidden: Vec<String> = std::fs::read_dir(&folder.0)
            .unwrap()
            .map(Result::unwrap)
            .filter(is_hidden_entry)
            .map(|entry| entry.file_name().into_string().unwrap())
            .collect();
        hidden.sort();
        let want: &[&str] = if cfg!(windows) {
            &[".dot", "marked"]
        } else {
            &[".dot"]
        };
        assert_eq!(hidden, want);
    }

    #[test]
    fn the_drive_roots_hold_the_drive_this_runs_from() {
        let roots = drive_roots();
        assert!(roots.iter().all(|root| root.parent().is_none()));
        let exe = std::env::current_exe().unwrap();
        let here = exe.ancestors().last().unwrap();
        assert!(
            roots.iter().any(|root| root == here),
            "{here:?} in {roots:?}"
        );
    }

    /// Windows does not follow the link: it still counts once its target is gone.
    #[test]
    fn a_link_to_a_folder_counts_as_one_and_a_file_does_not() {
        let scratch = Scratch::new("leads-to-folder");
        std::fs::create_dir(scratch.0.join("target")).unwrap();
        std::fs::write(scratch.0.join("file"), b"x").unwrap();
        link_dir(&scratch.0.join("target"), &scratch.0.join("link")).unwrap();
        let folders = || {
            let mut names: Vec<String> = std::fs::read_dir(&scratch.0)
                .unwrap()
                .map(Result::unwrap)
                .filter(|entry| leads_to_folder(entry).unwrap())
                .map(|entry| entry.file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(folders(), ["link", "target"]);

        std::fs::remove_dir(scratch.0.join("target")).unwrap();
        let want: &[&str] = if cfg!(windows) { &["link"] } else { &[] };
        assert_eq!(folders(), want);
        unlink_dir(&scratch.0.join("link")).unwrap();
    }

    // ADR-0516
    #[test]
    fn a_file_is_executable_only_with_a_unix_x_bit() {
        let scratch = Scratch::new("exec-bit");
        let file = scratch.0.join("tool");
        std::fs::write(&file, b"x").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(!is_executable(&std::fs::metadata(&file).unwrap()));
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o744)).unwrap();
            assert!(is_executable(&std::fs::metadata(&file).unwrap()));
        }
        #[cfg(not(unix))]
        assert!(!is_executable(&std::fs::metadata(&file).unwrap()));
    }

    // ADR-0365: a file opens and reads; a link at the name is never opened through — opened as itself (its metadata says
    //   link) or refused.
    #[test]
    fn a_no_follow_open_reads_a_file_and_never_opens_through_a_link() {
        let scratch = Scratch::new("no-follow");
        let file = scratch.0.join("a.md");
        std::fs::write(&file, b"alpha").unwrap();
        let mut read = String::new();
        std::io::Read::read_to_string(&mut open_read_no_follow(&file).unwrap(), &mut read).unwrap();
        assert_eq!(read, "alpha");

        let target = scratch.0.join("target");
        std::fs::create_dir(&target).unwrap();
        std::fs::write(target.join("inside.md"), b"i").unwrap();
        let link = scratch.0.join("link");
        link_dir(&target, &link).unwrap();
        let opened = open_read_no_follow(&link).map(|file| file.metadata().unwrap().file_type());
        unlink_dir(&link).unwrap();
        if let Ok(kind) = opened {
            assert!(
                kind.is_symlink(),
                "opened as itself, not as its target: {kind:?}"
            );
        }
        let folder = open_read_no_follow(&target).unwrap();
        assert!(folder.metadata().unwrap().is_dir(), "a folder opens as one");
    }

    // A reparse point that is no link (WOF `0x80000017`, a cloud placeholder `0x9000101A`, dedup `0x80000013`) is opened
    //   again followed; a name surrogate (a junction `0xA0000003`, a symbolic link `0xA000000C`) and a plain file never.
    #[cfg(windows)]
    #[test]
    fn only_a_reparse_point_that_is_no_link_is_opened_again() {
        const REPARSE: u32 = 0x400;
        for tag in [0x8000_0017, 0x9000_101A, 0x8000_0013] {
            assert!(filtered_reparse_point(REPARSE | 0x20, tag), "{tag:#x}");
        }
        for tag in [0xA000_0003, 0xA000_000C] {
            assert!(!filtered_reparse_point(REPARSE, tag), "{tag:#x}");
        }
        assert!(!filtered_reparse_point(0x20, 0), "a plain file");
    }

    // A file compressed by `compact /exe` (a WOF reparse point under its filter) reads the same bytes through the
    //   no-follow open as through a plain open. Skipped where `compact` is not there or does not compress.
    #[cfg(windows)]
    #[test]
    fn a_wof_compressed_file_reads_its_own_bytes_through_the_no_follow_open() {
        let scratch = Scratch::new("wof");
        let file = scratch.0.join("w.txt");
        let bytes: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(&file, &bytes).unwrap();
        let compressed = std::process::Command::new("compact")
            .args(["/c", "/exe:xpress4k"])
            .arg(&file)
            .output()
            .is_ok_and(|done| done.status.success());
        if !compressed {
            eprintln!("compact unavailable: skipped");
            return;
        }
        let mut read = Vec::new();
        std::io::Read::read_to_end(&mut open_read_no_follow(&file).unwrap(), &mut read).unwrap();
        assert_eq!(read, bytes);
    }

    #[test]
    fn windows_raw_codes_are_classified_only_on_windows() {
        let sharing = io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION);
        let denied = io::Error::from_raw_os_error(ERROR_ACCESS_DENIED);
        assert_eq!(is_sharing_violation(&sharing), cfg!(windows));
        assert_eq!(is_access_denied(&denied), cfg!(windows));
        assert!(!is_sharing_violation(&denied));
        assert!(!is_access_denied(&sharing));
        // An error of the same kind without a code is neither — it is told apart only by the raw code.
        assert!(!is_access_denied(&io::ErrorKind::PermissionDenied.into()));
        assert!(!is_sharing_violation(&io::ErrorKind::Other.into()));
    }

    fn fresh_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "engram-platform-fs-{}-{}.tmp",
            std::process::id(),
            uuid::Uuid::new_v4()
        ))
    }

    /// Locks `path` again after this process let go of it. Windows: one open. Unix: a lock the process no longer holds can stay
    ///   held for a moment by **another test's** child — a child forked by a concurrent test (`spawn::spawn_outside_job`'s
    ///   `pre_exec` path) holds a copy of every descriptor of this process until its exec, and `flock` belongs to the open file
    ///   description those copies share (inferred from a macOS probe failure on 2026-12-01, not measured). So a sharing violation
    ///   is retried until
    ///   [`crate::testing::wait_until`]'s bound; any other error fails at once. A lock still held past that bound fails too — a
    ///   test that checks inheritance keeps its child alive far longer than the bound.
    fn reacquire(path: &Path, what: &str) -> File {
        #[cfg(windows)]
        {
            open_deny_write(path).expect(what)
        }
        #[cfg(unix)]
        {
            crate::testing::wait_until(what, || match open_deny_write(path) {
                Ok(file) => Some(file),
                Err(e) if is_sharing_violation(&e) => None,
                Err(e) => panic!("{what}: {e:?}"),
            })
        }
    }

    #[test]
    fn it_creates_a_missing_file_and_keeps_existing_content() {
        let path = fresh_path();
        drop(open_deny_write(&path).expect("a missing file is created and opened"));
        assert!(path.exists());

        std::fs::write(&path, b"kept").expect("write the content first");
        drop(reacquire(&path, "opens an existing file"));
        assert_eq!(
            std::fs::read(&path).expect("read"),
            b"kept",
            "must not truncate"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[cfg(windows)]
    #[test]
    fn while_held_a_second_writer_is_refused_with_a_sharing_violation() {
        let path = fresh_path();
        let held = open_deny_write(&path).expect("first open");

        let e = open_deny_write(&path).expect_err("a second write open must be blocked");
        assert!(
            is_sharing_violation(&e),
            "must be a sharing violation: {e:?}"
        );
        assert!(
            !is_access_denied(&e),
            "must not read as access denied: {e:?}"
        );

        drop(held);
        drop(open_deny_write(&path).expect("opens again once released"));
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(windows)]
    #[test]
    fn while_held_a_permissive_reader_opens_but_delete_and_rename_are_refused() {
        let path = fresh_path();
        let held = open_deny_write(&path).expect("open");

        assert!(
            std::fs::read(&path).is_ok(),
            "the std default read must open"
        );
        let e = std::fs::remove_file(&path).expect_err("delete must be blocked");
        assert!(
            is_sharing_violation(&e),
            "delete refusal = sharing violation: {e:?}"
        );
        let moved = path.with_extension("moved");
        let e = std::fs::rename(&path, &moved).expect_err("rename must be blocked too");
        assert!(
            is_sharing_violation(&e),
            "rename refusal = sharing violation: {e:?}"
        );

        drop(held);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&moved);
    }

    #[cfg(windows)]
    #[test]
    fn a_read_only_attribute_is_access_denied_not_a_sharing_violation() {
        let path = fresh_path();
        std::fs::write(&path, b"").expect("create file");
        let mut perms = std::fs::metadata(&path).expect("metadata").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&path, perms.clone()).expect("read-only attribute");

        let e = open_deny_write(&path).expect_err("the read-only attribute blocks a write open");
        assert!(is_access_denied(&e), "must be access denied: {e:?}");
        assert!(
            !is_sharing_violation(&e),
            "must not read as a sharing violation: {e:?}"
        );

        perms.set_readonly(false);
        let _ = std::fs::set_permissions(&path, perms);
        let _ = std::fs::remove_file(&path);
    }

    // ADR-0430: flock is per open file description, so two opens in one process contend like two processes.
    #[cfg(unix)]
    #[test]
    fn while_locked_a_second_open_is_refused_as_a_sharing_violation() {
        let scratch = Scratch::new("flock");
        let path = scratch.0.join("daemon.json");
        let held = open_deny_write(&path).expect("first open");

        let e = open_deny_write(&path).expect_err("a second lock must be refused");
        assert!(
            is_sharing_violation(&e),
            "must read as a sharing violation: {e:?}"
        );
        assert!(
            !is_access_denied(&e),
            "must not read as access denied: {e:?}"
        );
        assert!(
            std::fs::read(&path).is_ok(),
            "a reader still opens the held file"
        );

        drop(held);
        drop(reacquire(&path, "opens again once released"));
    }

    // ADR-0430: the lock file is owner-only — created so, and narrowed when an existing file is
    //   wider or narrower.
    #[cfg(unix)]
    #[test]
    fn the_locked_file_is_owner_only_whatever_mode_it_had() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("flock-mode");
        let mode_of = |path: &Path| {
            std::fs::metadata(path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o7777
        };

        let created = scratch.0.join("new.json");
        drop(open_deny_write(&created).expect("create"));
        assert_eq!(mode_of(&created), 0o600, "a new file");

        for before in [0o644, 0o700] {
            let path = scratch.0.join(format!("existing-{before:o}.json"));
            std::fs::write(&path, b"kept").expect("write first");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(before))
                .expect("set the earlier mode");
            assert_eq!(mode_of(&path), before, "premise: the earlier mode is set");
            drop(open_deny_write(&path).expect("open an existing file"));
            assert_eq!(mode_of(&path), 0o600, "an existing {before:o} file");
            assert_eq!(
                std::fs::read(&path).expect("read"),
                b"kept",
                "not truncated"
            );
        }
    }

    // ADR-0430: callers write the record through the returned descriptor — a symbolic link at the path (dangling or not) is refused
    //   before anything is created, changed or written.
    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_at_the_lock_path_is_refused_and_its_target_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("flock-symlink");
        let target = scratch.0.join("other.txt");
        std::fs::write(&target, b"someone else's").expect("write the target");
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).expect("mode");
        let link = scratch.0.join("daemon.json");
        std::os::unix::fs::symlink(&target, &link).expect("symlink");

        let e = open_deny_write(&link).expect_err("a symbolic link must be refused");
        assert!(!is_sharing_violation(&e), "{e:?}");
        assert_eq!(std::fs::read(&target).expect("read"), b"someone else's");
        let mode = std::fs::metadata(&target)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(mode, 0o644, "the target's mode was changed");

        let missing = scratch.0.join("missing.txt");
        let dangling = scratch.0.join("dangling.json");
        std::os::unix::fs::symlink(&missing, &dangling).expect("symlink");
        open_deny_write(&dangling).expect_err("a dangling symbolic link must be refused");
        assert!(!missing.exists(), "the link's target was created");
    }

    // ADR-0430: a file with another name would be rewritten and narrowed for that other name too — refused, nothing changed.
    #[cfg(unix)]
    #[test]
    fn a_lock_file_with_another_hard_link_is_refused_and_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new("flock-hardlink");
        let other = scratch.0.join("other.txt");
        std::fs::write(&other, b"someone else's").expect("write the file");
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o644)).expect("mode");
        let path = scratch.0.join("daemon.json");
        std::fs::hard_link(&other, &path).expect("hard link");

        let e = open_deny_write(&path).expect_err("a hard-linked file must be refused");
        assert!(!is_sharing_violation(&e), "{e:?}");
        assert_eq!(std::fs::read(&other).expect("read"), b"someone else's");
        let mode = std::fs::metadata(&other)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o7777;
        assert_eq!(mode, 0o644, "the file's mode was changed");

        std::fs::remove_file(&other).expect("drop the other name");
        drop(reacquire(&path, "with one name left it locks"));
    }

    // ADR-0430: macOS checks ACL entries before the mode bits, so `0600` alone would leave an inherited "everyone allow read".
    #[cfg(target_os = "macos")]
    #[test]
    fn an_extended_acl_on_the_lock_file_is_removed() {
        let scratch = Scratch::new("flock-acl");
        let path = scratch.0.join("daemon.json");
        std::fs::write(&path, b"token").expect("write");
        let added = std::process::Command::new("chmod")
            .args(["+a", "everyone allow read"])
            .arg(&path)
            .status()
            .expect("run chmod");
        assert!(added.success(), "premise: chmod +a failed: {added:?}");
        let acl_entries = |path: &Path| {
            let listed = std::process::Command::new("ls")
                .arg("-le")
                .arg(path)
                .output()
                .expect("run ls -le");
            String::from_utf8_lossy(&listed.stdout)
                .lines()
                .skip(1)
                .filter(|line| {
                    let line = line.trim_start();
                    line.split_once(':').is_some_and(|(index, _)| {
                        !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())
                    })
                })
                .count()
        };
        assert!(acl_entries(&path) > 0, "premise: the ACL entry is listed");

        drop(open_deny_write(&path).expect("lock"));
        assert_eq!(acl_entries(&path), 0, "an extended ACL entry remains");
    }

    // ADR-0430: the descriptor is close-on-exec — a child spawned while the lock is held does not keep it after we let go. The
    //   child lives 30 s, far past `reacquire`'s bound, so a lock it really inherited fails the test; a moment's hold by another
    //   test's fork does not (`reacquire` doc).
    #[cfg(unix)]
    #[test]
    fn a_child_spawned_while_locked_does_not_inherit_the_lock() {
        use std::os::fd::AsRawFd;
        let scratch = Scratch::new("flock-inherit");
        let path = scratch.0.join("daemon.json");
        let held = open_deny_write(&path).expect("lock");
        // SAFETY: `held` owns an open descriptor; `F_GETFD` only reads its flags.
        let flags = unsafe { libc::fcntl(held.as_raw_fd(), libc::F_GETFD) };
        assert!(
            flags != -1 && flags & libc::FD_CLOEXEC != 0,
            "the lock descriptor is not close-on-exec: {flags:#x}"
        );
        let mut sleeper = std::process::Command::new("sleep")
            .arg("30")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn sleep");
        drop(held);

        let again = std::panic::catch_unwind(|| {
            reacquire(
                &path,
                "the lock is free once we let go, though the child still runs",
            )
        });
        let still_running = sleeper.try_wait().expect("child status").is_none();
        let _ = sleeper.kill();
        let _ = sleeper.wait();
        assert!(still_running, "premise: the child outlives the release");
        drop(again.unwrap_or_else(|panic| std::panic::resume_unwind(panic)));
    }

    // ── Lock decision · retry ──

    const RETRY: Retry = Retry {
        retries: 5,
        pause: Duration::from_millis(20),
    };

    fn denied() -> io::Error {
        io::Error::from(io::ErrorKind::PermissionDenied)
    }

    #[test]
    fn a_brief_denial_is_retried_until_it_clears() {
        let mut failures = 2;
        let mut pauses = Vec::new();
        let outcome = retry_busy_with(
            RETRY,
            || {
                if failures > 0 {
                    failures -= 1;
                    Err(denied())
                } else {
                    Ok(())
                }
            },
            |pause| pauses.push(pause),
        );
        outcome.unwrap();
        assert_eq!(
            pauses,
            vec![RETRY.pause; 2],
            "the budget's interval before each retry"
        );
    }

    #[test]
    fn a_lasting_denial_gives_up_after_the_bound() {
        let mut attempts = 0;
        let mut pauses = 0;
        let outcome = retry_busy_with(
            RETRY,
            || -> io::Result<()> {
                attempts += 1;
                Err(denied())
            },
            |_| pauses += 1,
        );
        assert_eq!(outcome.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!((attempts, pauses), (RETRY.retries + 1, RETRY.retries));
    }

    #[test]
    fn windows_sharing_and_lock_violations_are_retried_too() {
        for code in [ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION] {
            let mut failures = 2;
            let mut pauses = 0;
            let outcome = retry_busy_with(
                RETRY,
                || {
                    if failures > 0 {
                        failures -= 1;
                        Err(io::Error::from_raw_os_error(code))
                    } else {
                        Ok(())
                    }
                },
                |_| pauses += 1,
            );
            if cfg!(windows) {
                outcome.unwrap();
                assert_eq!(pauses, 2, "{code}");
            } else {
                assert_eq!(outcome.unwrap_err().raw_os_error(), Some(code));
                assert_eq!(pauses, 0, "{code}: not a lock on other OSes");
            }
        }
    }

    #[test]
    fn a_lasting_sharing_violation_gives_up_after_the_same_bound() {
        let mut attempts = 0;
        let outcome = retry_busy_with(
            RETRY,
            || -> io::Result<()> {
                attempts += 1;
                Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION))
            },
            |_| {},
        );
        assert_eq!(
            outcome.unwrap_err().raw_os_error(),
            Some(ERROR_SHARING_VIOLATION)
        );
        let expected = if cfg!(windows) { RETRY.retries + 1 } else { 1 };
        assert_eq!(attempts, expected);
    }

    #[test]
    fn other_errors_are_not_retried() {
        let mut attempts = 0;
        let outcome = retry_busy_with(
            RETRY,
            || -> io::Result<()> {
                attempts += 1;
                Err(io::Error::from(io::ErrorKind::NotFound))
            },
            |_| panic!("does not wait"),
        );
        assert_eq!(outcome.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(attempts, 1);
    }

    // ── Folder sync ──

    #[test]
    fn sync_dir_syncs_a_folder_and_a_missing_one_fails_only_off_windows() {
        let dir = std::env::temp_dir().join(format!(
            "engram-platform-fs-dir-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&dir).expect("create folder");
        sync_dir(&dir).expect("existing folder");
        std::fs::remove_dir(&dir).expect("clean up folder");

        let missing = sync_dir(&dir);
        if cfg!(windows) {
            missing.expect("Windows is a no-op, so even a missing folder is Ok");
        } else {
            assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
        }
    }

    // ── share root ──

    /// A UNC path (plain or verbatim) answers its `\\server\share\`; a local fixed drive, a drive letter with nothing
    /// behind it, a relative path (`X:child` included) and a device path answer `None` (ADR-0387). The drive letters
    /// are picked from this machine: a case with no such letter is skipped with a message.
    #[cfg(windows)]
    #[test]
    fn the_share_root_is_the_unc_volume_and_none_for_a_local_or_absent_drive() {
        use std::path::PathBuf;
        /// `GetDriveTypeW`'s answer for a local fixed disk.
        const DRIVE_FIXED: u32 = 3;
        for (path, root) in [
            (r"\\nohost\share\x\y", r"\\nohost\share\"),
            (r"\\nohost\share", r"\\nohost\share\"),
            (r"\\?\UNC\nohost\share\x", r"\\nohost\share\"),
        ] {
            assert_eq!(
                share_root(Path::new(path)),
                Some(PathBuf::from(root)),
                "{path}"
            );
        }
        assert_eq!(share_root(Path::new(r"rel\x")), None);
        assert_eq!(share_root(Path::new(r"\\.\D:\x")), None);
        let letters = || (b'A'..=b'Z').map(|letter| (letter, format!(r"{}:\", char::from(letter))));
        match letters().find(|(_, root)| drive_type(root) == DRIVE_FIXED) {
            Some((letter, root)) => {
                assert_eq!(share_root(&Path::new(&root).join("x")), None, "{root}");
                let relative = format!("{}:child", char::from(letter));
                assert_eq!(share_root(Path::new(&relative)), None, "{relative}");
            }
            None => eprintln!("skipped: no local fixed drive letter on this machine"),
        }
        match letters().find(|(letter, root)| {
            drive_type(root) == DRIVE_NO_ROOT_DIR && !remembered_connection(*letter)
        }) {
            Some((letter, root)) => {
                assert_eq!(share_root(&Path::new(&root).join("x")), None, "{root}");
                let relative = format!("{}:child", char::from(letter));
                assert_eq!(share_root(Path::new(&relative)), None, "{relative}");
            }
            None => eprintln!("skipped: every drive letter is in use on this machine"),
        }
    }

    /// On a network drive letter, an absolute path answers the drive root and a drive-relative one (`Z:child`, `Z:`)
    /// answers `None` before the drive is asked (ADR-0387).
    #[cfg(windows)]
    #[test]
    fn a_drive_relative_path_has_no_share_root_even_on_a_network_drive() {
        use std::path::PathBuf;
        let network = |letter: u8, root: &str| {
            assert_eq!((letter, root), (b'Z', r"Z:\"));
            true
        };
        assert_eq!(
            share_root_with(Path::new(r"Z:\lib\x"), network),
            Some(PathBuf::from(r"Z:\"))
        );
        assert_eq!(
            share_root_with(Path::new(r"\\?\Z:\lib"), network),
            Some(PathBuf::from(r"Z:\"))
        );
        let never = |_: u8, _: &str| -> bool { panic!("a relative path does not ask the drive") };
        for relative in ["Z:child", "Z:", r"Z:child\x"] {
            assert_eq!(
                share_root_with(Path::new(relative), never),
                None,
                "{relative}"
            );
        }
    }

    /// A remote drive type is a network drive; a letter with no volume is one only with a remembered connection; a
    /// letter with a local volume is not, and its connection is not asked (ADR-0387).
    #[cfg(windows)]
    #[test]
    fn a_letter_with_no_volume_is_a_network_drive_only_with_a_remembered_connection() {
        let never = || -> bool { panic!("a letter with a local volume is not asked") };
        assert!(network_drive(DRIVE_REMOTE, never));
        assert!(network_drive(DRIVE_NO_ROOT_DIR, || true));
        assert!(network_drive(DRIVE_UNKNOWN, || true));
        assert!(!network_drive(DRIVE_NO_ROOT_DIR, || false));
        assert!(!network_drive(DRIVE_UNKNOWN, || false));
        // Removable · fixed · CD-ROM · RAM disk.
        for kind in [2, 3, 5, 6] {
            assert!(!network_drive(kind, never), "{kind}");
        }
    }

    // ── root kind ──

    /// UNC and network letters are network; a letter with a local volume is present; a letter with no volume is absent
    ///   unless a connection is remembered for it; relative paths, device paths and unknown types are unknown (ADR-0455).
    #[cfg(windows)]
    #[test]
    fn the_root_kind_reads_the_drive_and_never_calls_a_unc_or_relative_path_local() {
        let never_type = |_: &str| -> u32 { panic!("this path does not ask the drive type") };
        let never_remembered = |_: u8| -> bool { panic!("this path does not ask the connection") };
        for unc in [r"\\nohost\share\x", r"\\?\UNC\nohost\share\x"] {
            assert_eq!(
                root_kind_with(Path::new(unc), never_type, never_remembered),
                RootKind::Network,
                "{unc}"
            );
        }
        for other in ["rel\\x", "Z:child", r"\\.\D:\x", r"\\?\Volume{0}\x"] {
            assert_eq!(
                root_kind_with(Path::new(other), never_type, never_remembered),
                RootKind::Unknown,
                "{other}"
            );
        }
        let kind = |drive: u32, remembered: bool| {
            root_kind_with(
                Path::new(r"Z:\app\x.exe"),
                |root| {
                    assert_eq!(root, r"Z:\");
                    drive
                },
                |letter| {
                    assert_eq!(letter, b'Z');
                    remembered
                },
            )
        };
        assert_eq!(kind(DRIVE_REMOTE, false), RootKind::Network);
        assert_eq!(kind(DRIVE_NO_ROOT_DIR, true), RootKind::Network);
        assert_eq!(kind(DRIVE_NO_ROOT_DIR, false), RootKind::LocalAbsent);
        assert_eq!(kind(DRIVE_UNKNOWN, true), RootKind::Network);
        assert_eq!(kind(DRIVE_UNKNOWN, false), RootKind::Unknown);
        for local in [2, 3, 5, 6] {
            assert_eq!(
                root_kind_with(Path::new(r"Z:\x"), |_| local, never_remembered),
                RootKind::LocalPresent,
                "{local}"
            );
        }
        assert_eq!(
            root_kind_with(Path::new(r"Z:\x"), |_| 7, never_remembered),
            RootKind::Unknown
        );
    }

    /// The real drive of this test's own exe is a present local volume (ADR-0455).
    #[cfg(windows)]
    #[test]
    fn the_running_exe_sits_on_a_present_root() {
        let exe = std::env::current_exe().expect("current exe");
        match share_root(&exe) {
            Some(_) => eprintln!("skipped: the test exe runs from a network share"),
            None => assert_eq!(root_kind(&exe), RootKind::LocalPresent, "{}", exe.display()),
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn there_is_no_share_root_outside_windows() {
        assert_eq!(share_root(Path::new("//server/share/x")), None);
        assert_eq!(share_root(Path::new("/mnt/x")), None);
    }

    // ── carrying windows failures over ──

    #[cfg(windows)]
    #[test]
    fn a_wrapped_win32_failure_keeps_its_code_and_kind() {
        use windows::core::{Error, HRESULT};
        let not_found = win32_io_error(Error::from(HRESULT(0x8007_0002_u32 as i32)));
        assert_eq!(not_found.raw_os_error(), Some(2));
        assert_eq!(not_found.kind(), io::ErrorKind::NotFound);
        let sharing = win32_io_error(Error::from(HRESULT(0x8007_0020_u32 as i32)));
        assert!(is_sharing_violation(&sharing));

        let foreign = win32_io_error(Error::from(HRESULT(0x8000_4005_u32 as i32))); // E_FAIL
        assert_eq!(
            foreign.raw_os_error(),
            None,
            "an HRESULT that is not Win32 is not carried as an OS code"
        );
    }
}

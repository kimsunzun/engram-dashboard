//! The built-in copy: the shipped originals (the distribution's `defaults\` folder) are copied into one editable copy
//! (the folder of the mount `built-in`), and a digest record kept in the daemon state folder says what Engram last put
//! at each path ([`sync`] — run by the daemon at every start, before the library service is made).
//!
//! - **One identity per shipped file**: its path inside the shipped folder, which is its path inside the mount and the
//!   key of its record entry (`presets/default.yaml`).
//! - **The record** ([`DIGEST_RECORD_FILE`]): per path, the lowercase-hex SHA-256 of the shipped bytes Engram last put
//!   there, or `null` = the user's file, never replaced on its own. Entries are kept for good: a recorded path missing
//!   from the copy is one the user deleted (the tombstone), and a path the current release no longer ships keeps its
//!   entry, so a later release that ships it again does not bring a deleted file back.
//! - **Never blocks** (ADR-0361 decision 2): no shipped folder, one that cannot be read, a file that cannot be read or
//!   written, or a record that cannot be read logs one line each and the sync goes on with what it can; the next start
//!   runs it again. Each file is written whole (an atomic write) and the record once, after the files — but for a reset
//!   (no copy folder), whose fresh record is saved before the first copy too, so a reset stopped part-way is still one
//!   at the next start.
//! - **The record's read**: corrupt content (malformed, a digest that is not 64 lowercase hex digits, past the cap) is
//!   copied aside and the sync runs as with none; a newer record is left in place — the sync runs as with none and
//!   saves nothing. A record whose read itself fails (a lock held past the data-file budget, a permission) skips the
//!   whole sync that start — no copy, no save — so its tombstones and digests survive a transient lock (ADR-0291 R16: a
//!   healthy file briefly locked is neither set aside nor overwritten). A record the read cap would refuse is not
//!   written.
//! - **The copy is a mount**: a copy file is read with the library's read cap ([`LIBRARY_READ_CAP`]), and nothing below
//!   the copy folder is followed — a path through a link is left as it is (ADR-0365).
//! - **Restore** ([`LibraryService::restore_default`] · [`LibraryService::restore_deleted_defaults`] — ADR-0515
//!   decision 4): a library write like any other (one `Change` hold, the catalog and `LibraryChanged` follow): the
//!   shipped folder is read again before the hold (std `fs`, as the sync reads it — which files are shipped is judged
//!   by that read, not by what the start read), the bytes written in the hold with the store's atomic write, and
//!   recorded after it as Engram's (the record's own leaf mutex serializes those writes). The file a `restoreDefault`
//!   replaces goes to the mount's `.trash` first unless it already holds the shipped bytes; a folder there is refused.
//!   Folders a restore makes above a file enter the catalog by a walk from the topmost one after the hold, as a trash
//!   restore's do.
//! - **What the screen reads** ([`default_state`] · [`deleted_defaults`]): the shipped digests are read at start
//!   (what [`sync`] answers — `None` when the shipped folder could not be read: not known, no state and no count) and
//!   replaced by a restore's read once the restore passed its hold (a file that read failed keeps its digest); a
//!   built-in item is compared by the digest its catalog item keeps — no file is read under the library lock. The
//!   missing count stats the copy outside every lock, by the meaning `restoreDeletedDefaults` copies by
//!   ([`AtCopy`]).
//! - **Known limits** (T-243 — rare, nothing of the user's lost, or caused only by the user's own concurrent action):
//!   - a sync stopped part-way is not repaired as one step — each file is whole and one equal to the shipped bytes is
//!     recorded at the next start (rule 1);
//!   - a corrupt record brings deleted shipped files back;
//!   - a user edit whose bytes equal a later release's shipped file is recorded as untouched (rule 1 cannot tell them
//!     apart);
//!   - a reset whose fresh record could not be saved, stopped before its final save, leaves the old record: the files
//!     not copied yet read as deleted at the next start;
//!   - an edit saved, a file created or a link made between a file's read and its write (rule 5's replacement, rule 3's
//!     copy) is overwritten or written through;
//!   - a `restoreDefault` stopped after the edited file went to `.trash` leaves the path missing until "Restore deleted
//!     defaults" (the edit is in `.trash`);
//!   - of a skill or hook folder only its marker and the members the catalog holds as items are compared
//!     ([`default_state`]) — no shipped file is such a member today;
//!   - a shipped file the start could not read has no digest until a restore reads it: no `default_state` and not
//!     counted as missing.
// ADR-0361
// ADR-0515
// ADR-0520

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_base::file::{
    self, check_cap, copy_aside, write_atomic, Claim, Loaded, Parsed, Spec, WritePolicy,
};
use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::{json, Map, Value};

use crate::catalog::{key, within, Catalog, Item, ItemKind};
use crate::create::NAME_EXISTS;
use crate::edit::{lib_path, LIBRARY_WRITE_FAILED};
use crate::gate::Hold;
use crate::launch::{sha256_hex, LIBRARY_READ_FAILED};
use crate::mounts::{is_builtin, virtual_path, Mount, MountPath, BUILTIN_MOUNT};
use crate::ops::{TrashAddress, Trashing};
use crate::path::LibPath;
use crate::store::{EntryKind, FsStore, LibraryStore, NameWalk, OS_HOOKS};
use crate::{
    refuse_unusable_now, LibraryRefusal, LibraryService, MountsNow, RefusalClass, LIBRARY_READ_CAP,
    PATH_THROUGH_LINK,
};

/// The digest record's file name, joined onto the daemon state folder (ADR-0264 decision 4: a file name one store uses
/// belongs to that store).
pub const DIGEST_RECORD_FILE: &str = "built-in-digests.json";

const SPEC: Spec = Spec {
    version_key: "schema_version",
    current: 1,
    cap: 1024 * 1024,
    shape,
};

/// The record's entries: path inside the mount → the digest Engram last put there, `None` = the user's file.
type Entries = BTreeMap<String, Option<String>>;

/// The shipped files' digests: path inside the shipped folder (= inside the mount) → the lowercase-hex SHA-256 of its
/// bytes.
pub type ShippedDigests = BTreeMap<String, String>;

/// The code of a `restoreDefault` whose path is no shipped file's (`args` = `{path}`) — nothing to restore it from.
// ADR-0515 decision 4
pub const NO_SHIPPED_ORIGINAL: &str = "no-shipped-original";

fn shape(_version: u64, doc: &Map<String, Value>) -> Result<(), String> {
    entries_of(doc).map(drop)
}

/// The entries of a record document; anything but an object of path → digest ([`is_digest`]) or `null` is corrupt.
fn entries_of(doc: &Map<String, Value>) -> Result<Entries, String> {
    let Some(Value::Object(files)) = doc.get("files") else {
        return Err("`files` is not an object".to_owned());
    };
    files
        .iter()
        .map(|(path, digest)| {
            MountPath::parse(path).map_err(|why| format!("entry {path:?}: {why}"))?;
            match digest {
                Value::Null => Ok((path.clone(), None)),
                Value::String(hex) if is_digest(hex) => Ok((path.clone(), Some(hex.clone()))),
                _ => Err(format!("entry {path:?} is neither a digest nor null")),
            }
        })
        .collect()
}

/// Whether `text` is a digest as [`sha256_hex`] writes it — 64 lowercase hex digits.
fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// One shipped file: its path inside the shipped folder (`/`-separated), its bytes and their digest.
struct Shipped {
    path: String,
    bytes: Vec<u8>,
    digest: String,
}

/// Brings the copy folder `copy` up to the shipped folder `shipped` (`None` = none could be found) by the record
/// under `state_dir` (module header). Per shipped file, the first rule that matches:
///
/// 1. the copy's bytes equal the shipped bytes → untouched; recorded with their digest;
/// 2. missing from the copy and recorded → stays deleted;
/// 3. missing and not recorded → copied in, then recorded;
/// 4. present and not recorded → kept as the user's (recorded `null`);
/// 5. present and its digest is the one recorded → replaced by the shipped bytes, then recorded;
/// 6. otherwise → kept (edited).
///
/// No copy folder at all is a first copy of every shipped file under a fresh record. Never fails. Answers the digests
/// of the shipped files it read — the service's [`LibraryValues::shipped_digests`]; `None` = no shipped folder, or
/// one that could not be listed: the shipped files are not known.
///
/// [`LibraryValues::shipped_digests`]: crate::LibraryValues::shipped_digests
// ADR-0515 decision 3
// ADR-0520 decision 5
pub fn sync(shipped: Option<&Path>, copy: &Path, state_dir: &Path) -> Option<ShippedDigests> {
    sync_until(shipped, copy, state_dir, &mut || true)
}

/// [`sync`], asking `go_on` after each shipped file: `false` stops it there, before the record is saved — the tests'
/// stand-in for a start stopped part-way.
fn sync_until(
    shipped: Option<&Path>,
    copy: &Path,
    state_dir: &Path,
    go_on: &mut dyn FnMut() -> bool,
) -> Option<ShippedDigests> {
    let Some(shipped) = shipped else {
        tracing::warn!("no shipped defaults folder; built-in copy not synced");
        return None;
    };
    let files = match shipped_files(shipped) {
        Ok(listing) => listing.files,
        Err(e) => {
            tracing::warn!(dir = ?shipped, "shipped defaults unreadable; built-in copy not synced: {e}");
            return None;
        }
    };
    let digests = digests_of(&files);
    let record = state_dir.join(DIGEST_RECORD_FILE);
    let fresh = match std::fs::symlink_metadata(copy) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        _ => false,
    };
    // ADR-0291 R14: the data-file lock budget, not the boot-load one — the boot loads before the connection record is
    //   published are budgeted at three files (agent `persistence::LOAD_HOOKS`).
    let loaded = file::load(&record, &SPEC, OS_HOOKS);
    let (mut entries, mut claim) = match (&loaded, fresh) {
        (Loaded::Parsed(Parsed::Usable { doc, .. }), false) => (
            entries_of(doc).expect("the shape check read these entries"),
            Claim::Adopted,
        ),
        (Loaded::Parsed(Parsed::Usable { .. }), true) => (Entries::new(), Claim::Adopted),
        (Loaded::Missing, _) => (Entries::new(), Claim::NotYet),
        (Loaded::Parsed(Parsed::Unusable(why)), _) => {
            tracing::warn!(path = ?record, "built-in digest record corrupt; syncing as with none: {why}");
            (Entries::new(), Claim::NotYet)
        }
        (Loaded::Parsed(Parsed::Newer { found }), _) => {
            tracing::warn!(path = ?record, found, "built-in digest record newer; syncing as with none");
            (Entries::new(), Claim::NotYet)
        }
        (Loaded::Failed(e), _) => {
            tracing::warn!(path = ?record, "built-in digest record unreadable; built-in copy not synced: {e}");
            return Some(digests);
        }
    };
    // A lost copy folder is a reset: its fresh record replaces the old one before the first copy, so the old tombstones
    //   neither keep this start from copying nor — should it stop part-way — turn the files not copied yet into deleted
    //   ones at the next start, which copies them as missing and not recorded (rule 3).
    if fresh && save(&record, &entries, claim) {
        claim = Claim::Adopted;
    }
    let before = entries.clone();
    for file in &files {
        sync_one(file, copy, &mut entries);
        if !go_on() {
            return Some(digests);
        }
    }
    if entries != before {
        save(&record, &entries, claim);
    }
    Some(digests)
}

fn digests_of(files: &[Shipped]) -> ShippedDigests {
    files
        .iter()
        .map(|file| (file.path.clone(), file.digest.clone()))
        .collect()
}

/// Applies the first matching rule of [`sync`] to `file`, updating its entry.
fn sync_one(file: &Shipped, copy: &Path, entries: &mut Entries) {
    let rel = MountPath::parse(&file.path).expect("shipped paths are checked when listed");
    let target = rel.to_path(copy);
    // ADR-0365: the copy is a mount — nothing below its folder is followed, so a linked folder cannot lead a read or a
    //   replacement out of it.
    match FsStore.first_link(copy, &rel) {
        Ok(None) => {}
        Ok(Some(link)) => {
            tracing::warn!(path = %file.path, link = %link.as_str(), "built-in copy file below a link; left as it is");
            return;
        }
        Err(e) => {
            tracing::warn!(path = ?target, "built-in copy file path unreadable; left as it is: {e}");
            return;
        }
    }
    let recorded = entries.get(&file.path).cloned();
    // `Some(None)` = present but longer than the read cap: no shipped file is (`shipped_files` reads them with the same
    //   cap), so it is neither the shipped bytes nor the ones last copied.
    let present = match FsStore.read(&target, LIBRARY_READ_CAP) {
        Ok(bytes) => Some(Some(sha256_hex(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::InvalidData => Some(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!(path = ?target, "built-in copy file unreadable; left as it is: {e}");
            return;
        }
    };
    let replace = match (present, recorded) {
        (Some(Some(digest)), _) if digest == file.digest => {
            entries.insert(file.path.clone(), Some(digest));
            return;
        }
        (None, Some(_)) => return,
        (None, None) => false,
        (Some(_), None) => {
            entries.insert(file.path.clone(), None);
            return;
        }
        (Some(Some(digest)), Some(Some(last))) if digest == last => true,
        (Some(_), Some(_)) => return,
    };
    let written = target
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| write_atomic(&target, &file.bytes, OS_HOOKS));
    match written {
        Ok(()) => {
            entries.insert(file.path.clone(), Some(file.digest.clone()));
            tracing::info!(path = %file.path, replaced = replace, "built-in copy file written");
        }
        Err(e) => {
            tracing::warn!(path = ?target, "built-in copy file write failed: {e}");
        }
    }
}

/// Writes the record by the base data-file rules: a corrupt or foreign file is copied aside first; a newer or
/// unreadable one is left alone, as is a record past the read cap (ADR-0291 R6: read cap = write cap). `true` = written.
fn save(record: &Path, entries: &Entries, claim: Claim) -> bool {
    let files: Map<String, Value> = entries
        .iter()
        .map(|(path, digest)| {
            (
                path.clone(),
                digest.clone().map_or(Value::Null, Value::String),
            )
        })
        .collect();
    let bytes =
        serde_json::to_vec_pretty(&json!({ "schema_version": SPEC.current, "files": files }))
            .expect("a JSON object serializes");
    if let Err(e) = check_cap(bytes.len(), &SPEC) {
        tracing::warn!(path = ?record, "built-in digest record not saved: {e}");
        return false;
    }
    match file::load(record, &SPEC, OS_HOOKS).write_policy(claim) {
        WritePolicy::Write => {}
        WritePolicy::CopyAsideFirst => match copy_aside(record, OS_HOOKS) {
            Ok(to) => tracing::warn!(to = ?to, "built-in digest record copied aside"),
            Err(e) => {
                tracing::warn!(path = ?record, "built-in digest record not saved; copy aside failed: {e}");
                return false;
            }
        },
        WritePolicy::Refuse(why) => {
            tracing::warn!(path = ?record, ?why, "built-in digest record not saved");
            return false;
        }
    }
    match write_atomic(record, &bytes, OS_HOOKS) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(path = ?record, "built-in digest record write failed: {e}");
            false
        }
    }
}

/// What [`shipped_files`] read below the shipped folder, in path order: the files it read, and the ones it could not read
/// (path, why) — still shipped files, whose identity a failed read does not take away.
struct ShippedListing {
    files: Vec<Shipped>,
    unreadable: Vec<(String, String)>,
}

impl ShippedListing {
    /// The shipped file at the mount path `rest` (by catalog key): `Some(Ok)` = read, `Some(Err(why))` = listed but not
    /// read, `None` = not shipped.
    fn find(&self, rest: &str) -> Option<Result<&Shipped, &str>> {
        let want = path_key(Path::new(rest));
        let is = |path: &str| path_key(Path::new(path)) == want;
        self.files
            .iter()
            .find(|file| is(&file.path))
            .map(Ok)
            .or_else(|| {
                self.unreadable
                    .iter()
                    .find(|(path, _)| is(path))
                    .map(|(_, why)| Err(why.as_str()))
            })
    }

    /// Every shipped path in path order, with its file or why it could not be read.
    fn each(&self) -> Vec<(&str, Result<&Shipped, &str>)> {
        let mut each: Vec<(&str, Result<&Shipped, &str>)> = self
            .files
            .iter()
            .map(|file| (file.path.as_str(), Ok(file)))
            .chain(
                self.unreadable
                    .iter()
                    .map(|(path, why)| (path.as_str(), Err(why.as_str()))),
            )
            .collect();
        each.sort_by(|a, b| a.0.cmp(b.0));
        each
    }
}

/// Every file below `dir`, by path inside it, in path order. A name the library cannot hold (not UTF-8, or refused by
/// the path rules) is logged and left out; a file that cannot be read with the library's read cap is logged and listed as
/// unreadable; a folder that cannot be listed fails the whole listing.
fn shipped_files(dir: &Path) -> io::Result<ShippedListing> {
    let mut listing = ShippedListing {
        files: Vec::new(),
        unreadable: Vec::new(),
    };
    let mut folders: Vec<(PathBuf, Vec<String>)> = vec![(dir.to_path_buf(), Vec::new())];
    while let Some((folder, names)) = folders.pop() {
        for entry in std::fs::read_dir(&folder)? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                tracing::warn!(path = ?entry.path(), "shipped defaults name not UTF-8; skipped");
                continue;
            };
            let mut path = names.clone();
            path.push(name);
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push((entry.path(), path));
                continue;
            }
            if !kind.is_file() {
                continue;
            }
            let path = path.join("/");
            if let Err(why) = MountPath::parse(&path) {
                tracing::warn!(path = %escape_controls(&path), "shipped defaults name refused; skipped: {why}");
                continue;
            }
            match FsStore.read(&entry.path(), LIBRARY_READ_CAP) {
                Ok(bytes) => {
                    let digest = sha256_hex(&bytes);
                    listing.files.push(Shipped {
                        path,
                        bytes,
                        digest,
                    });
                }
                Err(e) => {
                    tracing::warn!(path = ?entry.path(), "shipped defaults file unreadable: {e}");
                    listing.unreadable.push((path, e.to_string()));
                }
            }
        }
    }
    listing.files.sort_by(|a, b| a.path.cmp(&b.path));
    listing.unreadable.sort();
    Ok(listing)
}

/// What a built-in item is beside its shipped original ([`default_state`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultState {
    /// It differs from the shipped original — "Restore default" brings the original back.
    Edited,
    /// It holds the shipped original's bytes.
    Same,
}

impl DefaultState {
    /// The word the rows carry.
    pub fn word(self) -> &'static str {
        match self {
            DefaultState::Edited => "edited",
            DefaultState::Same => "same",
        }
    }
}

/// The path of `path` inside the built-in mount; `None` = not below the built-in's top.
fn in_copy(path: &LibPath) -> Option<&str> {
    let (mount, rest) = path.as_str().split_once('/')?;
    is_builtin(mount).then_some(rest)
}

/// The shipped path the mount path `rest` names (by catalog key) and its digest.
fn shipped_at<'s>(shipped: &'s ShippedDigests, rest: &str) -> Option<(&'s String, &'s String)> {
    let want = path_key(Path::new(rest));
    shipped
        .iter()
        .find(|(path, _)| path_key(Path::new(path.as_str())) == want)
}

/// The library path of the shipped path `path`.
fn copy_path(path: &str) -> LibPath {
    LibPath::parse(&format!("{BUILTIN_MOUNT}/{path}"))
        .expect("a shipped path is a path in the mount")
}

/// `item` beside its shipped original, by digests only: a file by its own; a skill or hook folder edited when its marker
/// or any shipped member the catalog holds as an item differs (module header: a member that is no item is not
/// compared). `None` = no shipped original — not in the built-in, nothing shipped at or below its path, or the shipped
/// files are not known (`shipped` `None`: the start could not read the shipped folder).
// ADR-0515
pub(crate) fn default_state(
    shipped: Option<&ShippedDigests>,
    catalog: &Catalog,
    item: &Item,
) -> Option<DefaultState> {
    let shipped = shipped?;
    let rest = in_copy(&item.path)?;
    let differs = match item.kind {
        ItemKind::Skill | ItemKind::Hook => {
            let mut members = shipped
                .iter()
                .map(|(path, digest)| (copy_path(path), digest))
                .filter(|(path, _)| key(path) != key(&item.path) && within(path, Some(&item.path)))
                .peekable();
            members.peek()?;
            members
                .filter_map(|(path, digest)| {
                    catalog.get(&key(&path)).map(|held| held.digest != *digest)
                })
                .fold(false, |any, differs| any || differs)
        }
        _ => *shipped_at(shipped, rest)?.1 != item.digest,
    };
    Some(match differs {
        true => DefaultState::Edited,
        false => DefaultState::Same,
    })
}

/// What is at the path `rest` of the copy folder `folder`, checked name by name without following — the one meaning of
/// "missing" that the status count ([`deleted_defaults`]) and [`LibraryService::restore_deleted_defaults`] share.
enum AtCopy {
    /// Nothing at the path, or a folder above it is missing — what the restore copies back.
    Missing,
    /// A file is there (edited or not, an asset or not).
    File,
    /// Something that is no file is there, or a file stands where a folder of the path goes (that name).
    Occupied(MountPath),
    /// A link at or above the path (that name).
    Link(MountPath),
    /// A name could not be read.
    Failed(io::Error),
}

fn at_copy(store: &dyn LibraryStore, folder: &Path, rest: &MountPath) -> AtCopy {
    match store.check_names(folder, rest) {
        Ok(NameWalk::Missing(_)) => AtCopy::Missing,
        Ok(NameWalk::Present(EntryKind::File)) => AtCopy::File,
        Ok(NameWalk::Present(EntryKind::Folder)) => AtCopy::Occupied(rest.clone()),
        Ok(NameWalk::Present(EntryKind::Link)) => AtCopy::Link(rest.clone()),
        Ok(NameWalk::Link(at)) => AtCopy::Link(at),
        Ok(NameWalk::NotAFolder(at)) => AtCopy::Occupied(at),
        Err(e) => AtCopy::Failed(e),
    }
}

/// How many shipped files are missing from the copy folder `folder` — nothing at their path or a folder above it
/// missing ([`AtCopy::Missing`]): exactly the ones [`LibraryService::restore_deleted_defaults`] copies back. A path held
/// by something else (a file that is no asset counts as there), behind a link, or whose names cannot be read is not
/// counted — the restore reports such a path in `skipped` instead of copying it. Stats on disk; run it holding no lock.
// ADR-0520 decision 3
pub(crate) fn deleted_defaults(
    store: &dyn LibraryStore,
    folder: &Path,
    shipped: &ShippedDigests,
) -> usize {
    shipped
        .keys()
        .filter(|path| {
            let rest = MountPath::parse(path).expect("a shipped path is a path in the mount");
            matches!(at_copy(store, folder, &rest), AtCopy::Missing)
        })
        .count()
}

/// The answer of [`LibraryService::restore_default`].
#[derive(Debug)]
pub struct RestoreDefaultAnswer {
    /// The path restored, spelled as shipped.
    pub path: String,
    /// Where the entry it replaced went; `None` = nothing was there, or it already held the shipped bytes.
    pub trashed: Option<TrashAddress>,
    /// The shipped bytes were written; `false` = the file already held them and nothing was done.
    pub restored: bool,
}

/// The answer of [`LibraryService::restore_deleted_defaults`].
#[derive(Debug)]
pub struct RestoreDeletedAnswer {
    /// The paths copied back, in path order.
    pub restored: Vec<String>,
    /// The shipped files not copied back although not there as a file — each with why, in path order.
    pub skipped: Vec<(String, Reason)>,
}

impl LibraryService {
    /// Copies the shipped original of `path` back over it (module header): `path` must name a shipped file in the
    /// mount `built-in` (else `NotFound` · [`NO_SHIPPED_ORIGINAL`]) — judged by the shipped folder as it reads now; the
    /// file there, when it does not hold the shipped bytes already, goes to the mount's `.trash` first, so the edit
    /// stays recoverable; then the shipped bytes are written and recorded as Engram's. Folders it made above the path
    /// enter the catalog by a walk after the hold, as a trash restore's do.
    ///
    /// Refusals, nothing trashed or written: no library path `InvalidArgument` · `item-path-invalid`; no shipped
    /// original `NotFound` · [`NO_SHIPPED_ORIGINAL`]; the shipped folder or file cannot be read, no first scan applied,
    /// or the built-in mount cannot be used `Unavailable` · `library-unavailable`; a stale root generation `Conflict` ·
    /// `root-generation-stale`; a link at or above the path `InvalidArgument` · `path-through-link`; a folder at the
    /// path `Conflict` · [`NAME_EXISTS`]; the entry there cannot be read `Unavailable` · `library-read-failed`; its trash
    /// step fails — that step's code (`trash-unusable` …). The write fails after the trash step `Unavailable` ·
    /// `library-write-failed` (`args.trashed` names where the replaced entry went, if it went).
    // ADR-0515 decision 4
    // ADR-0520 decision 3
    pub fn restore_default(
        &self,
        path: &str,
        root_generation: Option<u64>,
    ) -> Result<RestoreDefaultAnswer, LibraryRefusal> {
        let given = lib_path(path)?;
        let no_original = || {
            LibraryRefusal::new(
                RefusalClass::NotFound,
                NO_SHIPPED_ORIGINAL,
                json!({ "path": given.as_str() }),
            )
        };
        let rest = in_copy(&given).ok_or_else(no_original)?;
        // The shipped folder is read again, not looked up: a start that could not read it (or one of its files) must not
        //   turn a shipped file into one Engram does not ship.
        let listing = self.read_shipped_listing()?;
        let file = match listing.find(rest) {
            Some(Ok(file)) => file,
            Some(Err(why)) => {
                return Err(LibraryRefusal::unavailable(format!(
                    "the shipped original {rest} cannot be read: {why}"
                )))
            }
            None => return Err(no_original()),
        };
        let path = copy_path(&file.path);
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        // ADR-0400 decision 6: nothing is written into a mount that cannot be read.
        self.refuse_unusable_mount(&path)?;
        let (trashed, restored, walk) =
            self.change_held_at(root_generation, true, |catalog, mounts, hold| {
                let mut touched = Vec::new();
                let answer =
                    self.restore_default_in(&path, file, catalog, mounts, hold, &mut touched);
                (answer, touched)
            })??;
        self.publish_shipped(&listing);
        if trashed.is_some() {
            if let Some(folder) = self.values.builtin_dir.clone() {
                self.exclude_trash(folder);
            }
        }
        if restored {
            self.record_restored(&[(file.path.clone(), file.digest.clone())]);
        }
        if let Some(top) = &walk {
            self.walk_made(top);
        }
        tracing::info!(
            path = path.as_str(),
            restored,
            trashed = trashed.is_some(),
            "library default restored"
        );
        Ok(RestoreDefaultAnswer {
            path: path.as_str().to_owned(),
            trashed,
            restored,
        })
    }

    /// The body of [`LibraryService::restore_default`]'s hold: answers where the replaced entry went, whether the
    /// shipped bytes were written and the topmost folder made for them.
    fn restore_default_in(
        &self,
        path: &LibPath,
        file: &Shipped,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
    ) -> Result<(Option<TrashAddress>, bool, Option<LibPath>), LibraryRefusal> {
        refuse_unusable_now(mounts, path)?;
        let disk = self.admit(mounts, path)?;
        let Some((mount, Some(rest))) = mounts.locate(path) else {
            unreachable!("an admitted path of two names lies in a registered mount");
        };
        let read_failed = |e: io::Error| {
            LibraryRefusal::new(
                RefusalClass::Unavailable,
                LIBRARY_READ_FAILED,
                json!({ "path": path.as_str(), "why": e.to_string() }),
            )
        };
        let present = match self.store.stat(&disk) {
            Ok(EntryKind::File) => match self.store.read(&disk, LIBRARY_READ_CAP) {
                Ok(current) if sha256_hex(&current) == file.digest => {
                    return Ok((None, false, None))
                }
                Ok(_) => true,
                // Longer than the read cap: no shipped file is.
                Err(e) if e.kind() == io::ErrorKind::InvalidData => true,
                Err(e) => return Err(read_failed(e)),
            },
            // A single-file restore never takes a folder (and all below it) to the trash.
            Ok(EntryKind::Folder) => {
                return Err(LibraryRefusal::new(
                    RefusalClass::Conflict,
                    NAME_EXISTS,
                    json!({ "path": path.as_str(), "why": "a folder is at the path" }),
                ))
            }
            // Made after the admission's check.
            Ok(EntryKind::Link) => {
                return Err(LibraryRefusal::new(
                    RefusalClass::InvalidArgument,
                    PATH_THROUGH_LINK,
                    json!({ "path": path.as_str() }),
                ))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => false,
            Err(e) => return Err(read_failed(e)),
        };
        let mut trashed = None;
        if present {
            let mut trashing = Trashing::new(hold);
            let put = trashing.put(&*self.store, mount, &rest, &disk, path);
            trashing.finish(&*self.store);
            let (address, _) = put.map_err(|reason| LibraryRefusal::Refused {
                class: RefusalClass::Unavailable,
                reason,
            })?;
            touched.extend(catalog.remove_range(path, hold.seq()));
            trashed = Some(address);
        }
        let mut made = Vec::new();
        let written = self
            .make_copy_parents(mount, &rest, &mut made)
            .and_then(|()| self.store.write_atomic(&disk, &file.bytes));
        if let Err(e) = written {
            self.unmake_copy_parents(mount, &made);
            let trashed = trashed
                .as_ref()
                .map(|row| json!({ "mount": row.mount, "bundle": row.bundle, "path": row.path }));
            return Err(LibraryRefusal::new(
                RefusalClass::Unavailable,
                LIBRARY_WRITE_FAILED,
                json!({ "path": path.as_str(), "why": e.to_string(), "trashed": trashed }),
            ));
        }
        self.reread_into(catalog, mount, &rest, hold, touched);
        let walk = made.first().map(|top| virtual_path(&mount.name, Some(top)));
        Ok((trashed, true, walk))
    }

    /// Copies back every shipped file missing from the copy ([`deleted_defaults`]'s meaning) — deleted by the user (a
    /// tombstone) or never copied — and records each as Engram's (module header); a file there, edited or not, an asset
    /// or not, is left as it is. Answers the paths copied back and the shipped paths with no file there that were not
    /// copied back: something else at the path (or a file where a folder of it goes) `name-exists`, a link on the way
    /// `path-through-link`, a name or the shipped original that cannot be read `library-read-failed`, a failed write
    /// `library-write-failed`. Folders it made enter the catalog by a walk after the hold, as a trash restore's do.
    ///
    /// Refusals: no built-in mount, the shipped folder cannot be read, no first scan applied, or the built-in mount
    /// cannot be used `Unavailable` · `library-unavailable`; a stale root generation `Conflict` ·
    /// `root-generation-stale`.
    // ADR-0515 decision 4
    // ADR-0520 decisions 3 and 5
    pub fn restore_deleted_defaults(
        &self,
        root_generation: Option<u64>,
    ) -> Result<RestoreDeletedAnswer, LibraryRefusal> {
        if self.values.builtin_dir.is_none() {
            return Err(LibraryRefusal::unavailable(
                "there is no built-in mount".to_owned(),
            ));
        }
        let listing = self.read_shipped_listing()?;
        let top = LibPath::parse(BUILTIN_MOUNT).expect("the built-in's name is a library path");
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        // ADR-0400 decision 6: nothing is written into a mount that cannot be read.
        self.refuse_unusable_mount(&top)?;
        let (answer, walks) =
            self.change_held_at(root_generation, false, |catalog, mounts, hold| {
                let mut touched = Vec::new();
                let answer = refuse_unusable_now(mounts, &top).map(|()| {
                    self.restore_missing_in(&listing, catalog, mounts, hold, &mut touched)
                });
                (answer, touched)
            })??;
        self.publish_shipped(&listing);
        let digests: Vec<(String, String)> = listing
            .files
            .iter()
            .filter(|file| {
                answer
                    .restored
                    .iter()
                    .any(|path| *path == copy_path(&file.path).as_str())
            })
            .map(|file| (file.path.clone(), file.digest.clone()))
            .collect();
        self.record_restored(&digests);
        for top in &walks {
            self.walk_made(top);
        }
        tracing::info!(
            restored = answer.restored.len(),
            skipped = answer.skipped.len(),
            "library deleted defaults restored"
        );
        Ok(answer)
    }

    /// The body of [`LibraryService::restore_deleted_defaults`]'s hold; answers with it the topmost folder made for each
    /// file restored into a folder it made.
    fn restore_missing_in(
        &self,
        listing: &ShippedListing,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
    ) -> (RestoreDeletedAnswer, Vec<LibPath>) {
        let mut answer = RestoreDeletedAnswer {
            restored: Vec::new(),
            skipped: Vec::new(),
        };
        let mut walks = Vec::new();
        for (shipped, source) in listing.each() {
            let path = copy_path(shipped);
            let mut skip = |code: &str, args: Value| {
                answer.skipped.push((
                    path.as_str().to_owned(),
                    Reason {
                        code: code.to_owned(),
                        args,
                        line: None,
                    },
                ));
            };
            let disk = match self.admit(mounts, &path) {
                Ok(disk) => disk,
                Err(LibraryRefusal::Refused { reason, .. }) => {
                    skip(&reason.code, reason.args);
                    continue;
                }
                Err(LibraryRefusal::Store(e)) => {
                    unreachable!("a link admission answers no store error: {e}")
                }
            };
            let Some((mount, Some(rest))) = mounts.locate(&path) else {
                unreachable!("an admitted path of two names lies in a registered mount");
            };
            let named = |at: &MountPath| virtual_path(&mount.name, Some(at)).as_str().to_owned();
            match at_copy(&*self.store, &mount.folder, &rest) {
                AtCopy::Missing => {}
                AtCopy::File => continue,
                AtCopy::Occupied(at) => {
                    let why = match at == rest {
                        true => "something that is no file is at the path",
                        false => "a file is where a folder of the path goes",
                    };
                    skip(NAME_EXISTS, json!({ "path": named(&at), "why": why }));
                    continue;
                }
                AtCopy::Link(at) => {
                    skip(PATH_THROUGH_LINK, json!({ "path": named(&at) }));
                    continue;
                }
                AtCopy::Failed(e) => {
                    skip(
                        LIBRARY_READ_FAILED,
                        json!({ "path": path.as_str(), "why": e.to_string() }),
                    );
                    continue;
                }
            }
            let file = match source {
                Ok(file) => file,
                Err(why) => {
                    let why = format!("the shipped original cannot be read: {why}");
                    skip(
                        LIBRARY_READ_FAILED,
                        json!({ "path": path.as_str(), "why": why }),
                    );
                    continue;
                }
            };
            let mut made = Vec::new();
            let written = self
                .make_copy_parents(mount, &rest, &mut made)
                .and_then(|()| self.store.write_atomic(&disk, &file.bytes));
            match written {
                Ok(()) => {
                    self.reread_into(catalog, mount, &rest, hold, touched);
                    answer.restored.push(path.as_str().to_owned());
                    walks.extend(made.first().map(|top| virtual_path(&mount.name, Some(top))));
                }
                Err(e) => {
                    self.unmake_copy_parents(mount, &made);
                    skip(
                        LIBRARY_WRITE_FAILED,
                        json!({ "path": path.as_str(), "why": e.to_string() }),
                    );
                }
            }
        }
        (answer, walks)
    }

    /// The shipped folder read now; `Unavailable` · `library-unavailable` when none is known or it cannot be listed.
    fn read_shipped_listing(&self) -> Result<ShippedListing, LibraryRefusal> {
        let dir = self.values.shipped_dir.as_deref().ok_or_else(|| {
            LibraryRefusal::unavailable("no shipped defaults folder is known".to_owned())
        })?;
        shipped_files(dir).map_err(|e| {
            LibraryRefusal::unavailable(format!("the shipped defaults cannot be read: {e}"))
        })
    }

    /// Makes `listing` the shipped files the rows compare with — called once a restore passed its hold, so a refused call
    /// changes nothing. A file it could not read keeps the digest known before (its identity is not lost to one failed
    /// read).
    fn publish_shipped(&self, listing: &ShippedListing) {
        let mut shipped = lock(&self.shipped);
        let mut fresh = digests_of(&listing.files);
        if let Some(known) = shipped.as_ref() {
            for (path, _) in &listing.unreadable {
                if let Some(digest) = known.get(path) {
                    fresh.insert(path.clone(), digest.clone());
                }
            }
        }
        *shipped = Some(fresh);
    }

    /// Makes the missing folders above `rest` in `mount`, one name at a time (the link admission passed for the path),
    /// pushing each onto `made`, topmost first; a file where a folder goes is `NotADirectory`.
    fn make_copy_parents(
        &self,
        mount: &Mount,
        rest: &MountPath,
        made: &mut Vec<MountPath>,
    ) -> io::Result<()> {
        let names: Vec<&str> = rest.as_str().split('/').collect();
        for n in 1..names.len() {
            let at = MountPath::parse(&names[..n].join("/"))
                .expect("a leading part of a mount path is one");
            let folder = at.to_path(&mount.folder);
            match self.store.stat(&folder) {
                Ok(EntryKind::Folder) => {}
                Ok(_) => {
                    return Err(io::Error::new(
                        io::ErrorKind::NotADirectory,
                        format!("{} is not a folder", at.as_str()),
                    ))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    match self.store.create_dir(&folder) {
                        Ok(()) => made.push(at),
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(e) => return Err(e),
                    }
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Removes the folders `made` in `mount` again, deepest first, empty-only (a restore whose write failed, as a trash
    /// restore does); stops at the first that cannot go — the next scan lists it.
    fn unmake_copy_parents(&self, mount: &Mount, made: &[MountPath]) {
        for dir in made.iter().rev() {
            if let Err(e) = self.store.remove_dir(&dir.to_path(&mount.folder)) {
                tracing::warn!(
                    path = virtual_path(&mount.name, Some(dir)).as_str(),
                    "library restore: folder made for a failed write not removed: {e}"
                );
                break;
            }
        }
    }

    /// Walks the range from `top`, the topmost folder a restore made, so the catalog lists the folders it made — classified
    /// as a scan classifies them (ADR-0409 M3, as the trash restore walks).
    fn walk_made(&self, top: &LibPath) {
        let report = self.refresh(Some(top));
        if !report.errors.is_empty() {
            tracing::warn!(
                path = top.as_str(),
                errors = report.errors.len(),
                "library restore: the walk of a made folder reported errors"
            );
        }
    }

    /// Re-reads the restored file into the catalog; a failure is left to the next scan.
    fn reread_into(
        &self,
        catalog: &mut Catalog,
        mount: &Mount,
        rest: &MountPath,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
    ) {
        match self.reread_file(catalog, mount, rest, &|| hold.seq()) {
            Ok(keys) => touched.extend(keys),
            Err(e) => tracing::warn!(
                path = virtual_path(&mount.name, Some(rest)).as_str(),
                "library restore: file not re-read; the next scan does it: {e}"
            ),
        }
    }

    /// Records `restored` (shipped path, digest) as Engram's in the digest record, the record's leaf mutex held across
    /// its read and write. A record that cannot be read, or a newer one, is left as it is (logged): each restored file
    /// equals the shipped bytes, so the next start records it (rule 1).
    fn record_restored(&self, restored: &[(String, String)]) {
        if restored.is_empty() {
            return;
        }
        let _serial = lock(&self.record_write);
        let record = &self.digest_record;
        let (mut entries, claim) = match file::load(record, &SPEC, OS_HOOKS) {
            Loaded::Parsed(Parsed::Usable { doc, .. }) => (
                entries_of(&doc).expect("the shape check read these entries"),
                Claim::Adopted,
            ),
            Loaded::Missing => (Entries::new(), Claim::NotYet),
            Loaded::Parsed(Parsed::Unusable(why)) => {
                tracing::warn!(path = ?record, "built-in digest record corrupt; saved with the restored files only: {why}");
                (Entries::new(), Claim::NotYet)
            }
            Loaded::Parsed(Parsed::Newer { found }) => {
                tracing::warn!(path = ?record, found, "built-in digest record newer; restore not recorded");
                return;
            }
            Loaded::Failed(e) => {
                tracing::warn!(path = ?record, "built-in digest record unreadable; restore not recorded: {e}");
                return;
            }
        };
        for (path, digest) in restored {
            entries.insert(path.clone(), Some(digest.clone()));
        }
        save(record, &entries, claim);
    }
}

/// The built-in files the tests of other modules put in a built-in mount — the shape of the shipped ones.
#[cfg(test)]
pub(crate) mod fixtures {
    use std::fs;

    use tempfile::TempDir;

    use crate::mounts::MountPath;

    pub(crate) const DEFAULT_PRESET: &str = "kind: preset\nversion: 1\ndescription: the default\ninstructions:\n  - built-in/instructions/priming.md\nsettings:\n  - built-in/settings/default.yaml\n";
    pub(crate) const PRIMING: &str = "# Engram\n\nYou run inside Engram.\n";
    pub(crate) const DEFAULT_SETTINGS: &str =
        "kind: settings\nversion: 1\nclaude:\n  env:\n    DISABLE_AUTOUPDATER: \"1\"\n";

    /// Each file's path inside the built-in mount, with the files above.
    pub(crate) const FILES: [(&str, &str); 3] = [
        ("presets/default.yaml", DEFAULT_PRESET),
        ("instructions/priming.md", PRIMING),
        ("settings/default.yaml", DEFAULT_SETTINGS),
    ];

    /// A folder on disk holding `files` (path inside it, text).
    pub(crate) fn folder(files: &[(&str, &str)]) -> TempDir {
        let dir = TempDir::new().unwrap();
        for (rel, text) in files {
            let path = MountPath::parse(rel).unwrap().to_path(dir.path());
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        dir
    }

    /// A folder on disk holding the three [`FILES`].
    pub(crate) fn full() -> TempDir {
        folder(&FILES)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use engram_dashboard_agent::types::MCP_SERVER_NAME;
    use tempfile::TempDir;

    use super::*;
    use crate::backends::{AgentBackends, Backends};
    use crate::catalog::{yaml_item, ItemContent};
    use crate::path::{AssetRef, PresetItem, WellKnown};

    /// A shipped folder, a data folder (the copy is its `built-in`, not made) and a state folder, in one temp folder.
    struct Setup {
        _temp: TempDir,
        shipped: PathBuf,
        copy: PathBuf,
        state: PathBuf,
    }

    impl Setup {
        fn new(shipped: &[(&str, &str)]) -> Self {
            let temp = TempDir::new().unwrap();
            let setup = Setup {
                shipped: temp.path().join("defaults"),
                copy: temp.path().join("data").join("built-in"),
                state: temp.path().join("state"),
                _temp: temp,
            };
            fs::create_dir_all(&setup.state).unwrap();
            setup.ship(shipped);
            setup
        }

        /// Replaces the shipped folder with `files` — a new release.
        fn ship(&self, files: &[(&str, &str)]) {
            if self.shipped.exists() {
                fs::remove_dir_all(&self.shipped).unwrap();
            }
            fs::create_dir_all(&self.shipped).unwrap();
            for (rel, text) in files {
                write(&self.shipped, rel, text);
            }
        }

        fn sync(&self) {
            sync(Some(&self.shipped), &self.copy, &self.state);
        }

        fn copy_text(&self, rel: &str) -> Option<String> {
            fs::read_to_string(MountPath::parse(rel).unwrap().to_path(&self.copy)).ok()
        }

        fn edit(&self, rel: &str, text: &str) {
            write(&self.copy, rel, text);
        }

        fn delete(&self, rel: &str) {
            fs::remove_file(MountPath::parse(rel).unwrap().to_path(&self.copy)).unwrap();
        }

        fn record_path(&self) -> PathBuf {
            self.state.join(DIGEST_RECORD_FILE)
        }

        /// The record's entries, as written.
        fn record(&self) -> Entries {
            let text = fs::read_to_string(self.record_path()).unwrap();
            let Value::Object(doc) = serde_json::from_str(&text).unwrap() else {
                panic!("{text}")
            };
            entries_of(&doc).unwrap()
        }
    }

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = MountPath::parse(rel).unwrap().to_path(dir);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn digest(text: &str) -> Option<String> {
        Some(sha256_hex(text.as_bytes()))
    }

    const PRESET: (&str, &str) = ("presets/default.yaml", "kind: preset\nversion: 1\n");
    const PRIMING: (&str, &str) = ("instructions/priming.md", "# Engram\n");

    #[test]
    fn a_fresh_install_copies_the_untouched_distribution_and_records_each_digest() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some(PRESET.1));
        assert_eq!(setup.copy_text(PRIMING.0).as_deref(), Some(PRIMING.1));
        assert_eq!(
            setup.record(),
            Entries::from([
                (PRIMING.0.to_owned(), digest(PRIMING.1)),
                (PRESET.0.to_owned(), digest(PRESET.1)),
            ])
        );
    }

    #[test]
    fn rule_1_a_copy_equal_to_the_shipped_bytes_is_recorded_as_untouched_and_not_written_again() {
        let setup = Setup::new(&[PRESET]);
        setup.edit(PRESET.0, PRESET.1);
        let file = MountPath::parse(PRESET.0).unwrap().to_path(&setup.copy);
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(old)
            .unwrap();
        setup.sync();
        assert_eq!(
            setup.record(),
            Entries::from([(PRESET.0.to_owned(), digest(PRESET.1))])
        );
        assert_eq!(
            fs::metadata(&file).unwrap().modified().unwrap(),
            old,
            "identical bytes are not written again"
        );
        // Untouched, a new release replaces it (rule 5).
        setup.ship(&[(PRESET.0, "kind: preset\nversion: 1\ndescription: v2\n")]);
        setup.sync();
        assert_eq!(
            setup.copy_text(PRESET.0).as_deref(),
            Some("kind: preset\nversion: 1\ndescription: v2\n")
        );
    }

    #[test]
    fn rule_2_a_recorded_file_missing_from_the_copy_stays_deleted() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0), None);
        assert_eq!(
            setup.record()[PRIMING.0],
            digest(PRIMING.1),
            "the tombstone is kept"
        );
    }

    #[test]
    fn rule_3_a_missing_file_not_recorded_is_copied_in() {
        let setup = Setup::new(&[PRESET]);
        setup.sync();
        setup.ship(&[PRESET, PRIMING]);
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0).as_deref(), Some(PRIMING.1));
        assert_eq!(setup.record()[PRIMING.0], digest(PRIMING.1));
    }

    #[test]
    fn rule_4_a_present_file_not_recorded_is_kept_as_the_users() {
        let setup = Setup::new(&[PRESET]);
        setup.edit(PRESET.0, "mine\n");
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("mine\n"));
        assert_eq!(setup.record()[PRESET.0], None);
        // The user's file is never replaced on its own, by a later release either.
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("mine\n"));
        assert_eq!(setup.record()[PRESET.0], None);
    }

    #[test]
    fn rule_5_an_untouched_copy_is_replaced_by_the_new_shipped_bytes() {
        let setup = Setup::new(&[PRESET]);
        setup.sync();
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("v2\n"));
        assert_eq!(setup.record()[PRESET.0], digest("v2\n"));
    }

    #[test]
    fn rule_6_an_edited_copy_is_kept() {
        let setup = Setup::new(&[PRESET]);
        setup.sync();
        setup.edit(PRESET.0, "edited\n");
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("edited\n"));
        assert_eq!(
            setup.record()[PRESET.0],
            digest(PRESET.1),
            "the entry is left as it was"
        );
    }

    #[test]
    fn a_deleted_file_stays_deleted_through_a_release_without_it_and_one_with_it_again() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.ship(&[PRESET]);
        setup.sync();
        assert_eq!(
            setup.record()[PRIMING.0],
            digest(PRIMING.1),
            "an entry is kept for good"
        );
        setup.ship(&[PRESET, (PRIMING.0, "# Engram v2\n")]);
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0), None);
    }

    #[test]
    fn a_lost_copy_folder_is_a_first_copy_under_a_fresh_record() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.sync();
        fs::remove_dir_all(&setup.copy).unwrap();
        setup.sync();
        assert_eq!(setup.copy_text(PRIMING.0).as_deref(), Some(PRIMING.1));
        assert_eq!(
            setup.record(),
            Entries::from([
                (PRIMING.0.to_owned(), digest(PRIMING.1)),
                (PRESET.0.to_owned(), digest(PRESET.1)),
            ]),
            "the old entries are gone"
        );
    }

    #[test]
    fn a_record_that_cannot_be_read_is_copied_aside_and_the_sync_runs_as_with_none() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.edit(PRESET.0, "edited\n");
        fs::write(setup.record_path(), "{ not json").unwrap();
        setup.sync();
        assert_eq!(
            fs::read_to_string(setup.state.join(format!("{DIGEST_RECORD_FILE}.corrupt"))).unwrap(),
            "{ not json"
        );
        assert_eq!(
            setup.copy_text(PRIMING.0).as_deref(),
            Some(PRIMING.1),
            "brought back (T-243)"
        );
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some("edited\n"));
        assert_eq!(
            setup.record(),
            Entries::from([
                (PRIMING.0.to_owned(), digest(PRIMING.1)),
                (PRESET.0.to_owned(), None),
            ])
        );
    }

    /// The repo's `defaults\` folder, which `scripts/build-release.ps1` copies into the release.
    fn repo_defaults() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults")
    }

    /// The file of the well-known path `known` in the repo's `defaults\` — its path in the mount is its path there.
    fn repo_file(known: WellKnown) -> Vec<u8> {
        let rel = known
            .spelling()
            .strip_prefix("built-in/")
            .expect("a well-known path lies in the built-in mount");
        fs::read(MountPath::parse(rel).unwrap().to_path(&repo_defaults())).unwrap()
    }

    /// Each well-known path is a file of the repo's `defaults\` of the kind its role needs, and the shipped default
    /// preset lists the priming and the default settings by their paths in the mount — a fresh copy resolves every one.
    // ADR-0520 decision 2
    // TRD S25 step-17
    #[test]
    fn the_repo_defaults_hold_every_well_known_path_and_the_default_preset_lists_them_by_path() {
        for known in [WellKnown::DefaultPreset, WellKnown::DefaultSettings] {
            let Some((kind, _)) = yaml_item(&repo_file(known), &AgentBackends) else {
                panic!("{known:?} declares a kind")
            };
            assert_eq!(kind, known.kind(), "{known:?}");
        }
        let Some((_, ItemContent::Preset { doc, .. })) =
            yaml_item(&repo_file(WellKnown::DefaultPreset), &AgentBackends)
        else {
            panic!("the default preset reads")
        };
        assert!(doc.description.is_some());
        let targets = |items: &[PresetItem]| -> Vec<AssetRef> {
            items.iter().map(|item| item.target.clone()).collect()
        };
        assert_eq!(
            targets(&doc.instructions),
            [AssetRef::Library(WellKnown::Priming.path())]
        );
        assert_eq!(
            targets(&doc.settings),
            [AssetRef::Library(WellKnown::DefaultSettings.path())]
        );
        assert!(doc.presets.is_empty() && doc.skills.is_empty() && doc.folders.is_empty());
        assert!(doc.unmodeled.is_empty() && doc.line_problems.is_empty());

        let priming = String::from_utf8(repo_file(WellKnown::Priming)).unwrap();
        assert!(!priming.trim().is_empty());

        let Some((_, ItemContent::Settings { doc, verdict })) =
            yaml_item(&repo_file(WellKnown::DefaultSettings), &AgentBackends)
        else {
            panic!("the default settings read")
        };
        assert_eq!(doc.raw.len(), 1, "{:?}", doc.raw);
        assert_eq!(doc.raw[0].name, "claude");
        assert_eq!(
            doc.raw[0].value,
            json!({
                "env": { "DISABLE_AUTOUPDATER": "1" },
                "allowedMcpServers": [{ "serverName": MCP_SERVER_NAME }],
            })
        );
        assert!(verdict.problems.is_empty());
    }

    /// The release manifest (`$ExpectedBuiltins` in `scripts/build-release.ps1`) lists exactly the files of the repo's
    /// `defaults\` — the direction no other test sees: a shipped file added to the repo but not to the manifest would
    /// leave the release without it, and the copy then never gets it.
    // TRD S25 step-17
    #[test]
    fn the_release_manifest_lists_every_file_of_the_repo_defaults() {
        let script = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-release.ps1"),
        )
        .unwrap();
        let line = script
            .lines()
            .find(|line| line.trim_start().starts_with("$ExpectedBuiltins "))
            .expect("`$ExpectedBuiltins = @(...)` line");
        let mut manifest: Vec<&str> = line.split('\'').skip(1).step_by(2).collect();
        manifest.sort_unstable();
        let files = shipped_files(&repo_defaults()).unwrap().files;
        let repo: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
        assert_eq!(manifest, repo, "{line}");
    }

    /// The shipped priming, merged the way a launch merges it, passes the codex terminal command-line check (its
    /// characters and length) — on real launch materials a refusal there blocks every codex terminal launch. The default
    /// settings carry no codex field, so the priming is the line's only instructions and nothing else is added for a
    /// plain agent.
    // ADR-0353
    // ADR-0361
    #[test]
    fn the_shipped_priming_fits_the_codex_terminal_command_line() {
        use engram_dashboard_agent::backend::settings_check::CommandLine;
        use engram_dashboard_agent::profile::AgentOutputFormat;

        let priming = String::from_utf8(repo_file(WellKnown::Priming)).unwrap();
        let merged = crate::launch::merge_instructions(Some(&priming), &[]);
        let check = AgentBackends
            .for_word("codex")
            .expect("codex has a settings check");
        let line = CommandLine {
            mode: AgentOutputFormat::Terminal,
            cwd: Path::new(r"C:\Users\someone\work\project"),
            extra_args: &[],
            config_args: &[],
            config_origins: &[],
            hooks: &[],
            instructions: Some(&merged),
        };
        assert_eq!(check.command_line_fits(&line), Ok(vec![]));
        // ADR-0387: the count form of the launch note fits after the shipped priming, so a codex terminal agent is
        //   told how many items were left out even when no name can go on its line.
        for n in [1, 10_000] {
            let noted = crate::launch::with_note(&merged, &crate::launch::count_note(n));
            let line = CommandLine {
                instructions: Some(&noted),
                ..line
            };
            assert_eq!(check.command_line_fits(&line), Ok(vec![]), "{n}");
        }
    }

    #[test]
    fn no_shipped_folder_a_missing_one_or_one_that_cannot_be_listed_changes_nothing() {
        let setup = Setup::new(&[PRESET]);
        sync(None, &setup.copy, &setup.state);
        fs::remove_dir_all(&setup.shipped).unwrap();
        setup.sync();
        assert!(!setup.copy.exists());
        assert!(!setup.record_path().exists());
        fs::write(&setup.shipped, "a file, not a folder").unwrap();
        setup.sync();
        assert!(!setup.copy.exists());
        assert!(!setup.record_path().exists());
    }

    // FIX 3: a reset stopped after its first copy and before its record — the next start still copies every missing
    //   file; the old record's tombstones do not come back.
    #[test]
    fn a_reset_stopped_after_its_first_copy_is_still_a_reset_at_the_next_start() {
        let setup = Setup::new(&[PRESET, PRIMING]);
        setup.sync();
        setup.delete(PRIMING.0);
        setup.sync();
        assert_eq!(
            setup.record()[PRIMING.0],
            digest(PRIMING.1),
            "premise: a tombstone"
        );
        fs::remove_dir_all(&setup.copy).unwrap();
        let mut copied = 0;
        sync_until(Some(&setup.shipped), &setup.copy, &setup.state, &mut || {
            copied += 1;
            false
        });
        assert_eq!(copied, 1);
        assert_eq!(
            setup.record(),
            Entries::new(),
            "the reset is on disk before the copies"
        );
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some(PRESET.1));
        assert_eq!(setup.copy_text(PRIMING.0).as_deref(), Some(PRIMING.1));
        assert_eq!(
            setup.record(),
            Entries::from([
                (PRIMING.0.to_owned(), digest(PRIMING.1)),
                (PRESET.0.to_owned(), digest(PRESET.1)),
            ])
        );
    }

    // FIX 4 · ADR-0365: a folder of the copy that is a link is not followed — the untouched file behind it is neither
    //   read nor replaced by a new release.
    #[test]
    fn a_copy_file_below_a_linked_folder_is_left_as_it_is() {
        use engram_dashboard_platform::fs::{link_dir, unlink_dir};

        let setup = Setup::new(&[PRESET]);
        setup.sync();
        let outside = setup._temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("default.yaml"), PRESET.1).unwrap();
        let presets = setup.copy.join("presets");
        fs::remove_dir_all(&presets).unwrap();
        link_dir(&outside, &presets).unwrap();
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        let behind = fs::read_to_string(outside.join("default.yaml")).unwrap();
        unlink_dir(&presets).unwrap();
        assert_eq!(behind, PRESET.1, "not replaced through the link");
        assert_eq!(
            setup.record()[PRESET.0],
            digest(PRESET.1),
            "its entry left as it was"
        );
    }

    // FIX 4: a copy file longer than the read cap is read only up to it, so it is never taken for the bytes last copied
    //   (here a record naming its whole digest) — kept, not replaced; not recorded, it is the user's.
    #[test]
    fn a_copy_file_past_the_read_cap_is_kept_and_never_replaced() {
        let setup = Setup::new(&[PRESET]);
        let file = MountPath::parse(PRESET.0).unwrap().to_path(&setup.copy);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let long = vec![b'x'; usize::try_from(LIBRARY_READ_CAP).unwrap() + 1];
        fs::write(&file, &long).unwrap();
        setup.sync();
        assert_eq!(setup.record()[PRESET.0], None, "not recorded: the user's");

        let text = format!(
            r#"{{"schema_version":1,"files":{{"{}":"{}"}}}}"#,
            PRESET.0,
            sha256_hex(&long)
        );
        fs::write(setup.record_path(), text).unwrap();
        setup.ship(&[(PRESET.0, "v2\n")]);
        setup.sync();
        assert_eq!(
            fs::metadata(&file).unwrap().len(),
            LIBRARY_READ_CAP + 1,
            "not replaced"
        );
    }

    // FIX 4: a shipped file longer than the read cap is one the library cannot read — left out, never copied.
    #[test]
    fn a_shipped_file_past_the_read_cap_is_not_copied() {
        let setup = Setup::new(&[PRESET]);
        let long = "x".repeat(usize::try_from(LIBRARY_READ_CAP).unwrap() + 1);
        write(&setup.shipped, PRIMING.0, &long);
        setup.sync();
        assert_eq!(setup.copy_text(PRESET.0).as_deref(), Some(PRESET.1));
        assert_eq!(setup.copy_text(PRIMING.0), None);
        assert!(!setup.record().contains_key(PRIMING.0));
    }

    // FIX 7 · ADR-0291 R16: a record whose read itself fails skips the whole sync that start — nothing copied, the
    //   record neither copied aside nor overwritten — so a lock that clears before a later save cannot replace it.
    #[test]
    fn a_record_whose_read_fails_skips_the_sync_and_is_left_in_place() {
        let setup = Setup::new(&[PRESET]);
        fs::create_dir_all(setup.record_path()).unwrap();
        setup.sync();
        assert!(!setup.copy.exists(), "nothing copied");
        assert!(setup.record_path().is_dir(), "left in place");
        assert!(!setup
            .state
            .join(format!("{DIGEST_RECORD_FILE}.corrupt"))
            .exists());
    }

    // FIX 7: an entry that is neither null nor a digest makes the record corrupt — copied aside, synced as with none.
    #[test]
    fn a_record_entry_that_is_not_a_digest_makes_the_record_corrupt() {
        let setup = Setup::new(&[PRESET]);
        setup.sync();
        let text = format!(
            r#"{{"schema_version":1,"files":{{"{}":"not-a-digest"}}}}"#,
            PRESET.0
        );
        fs::write(setup.record_path(), &text).unwrap();
        setup.sync();
        assert_eq!(
            fs::read_to_string(setup.state.join(format!("{DIGEST_RECORD_FILE}.corrupt"))).unwrap(),
            text
        );
        assert_eq!(setup.record()[PRESET.0], digest(PRESET.1));
        assert!(!is_digest(&"A".repeat(64)) && is_digest(&"a".repeat(64)) && !is_digest("ab"));
    }
}

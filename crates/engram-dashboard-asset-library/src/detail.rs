//! The detail reads of the library screen (ADR-0492 decisions 1 to 7): a file's text up to [`TEXT_CAP`] with a text or
//! non-text verdict and its parse problem paired with the bytes returned, where an OS open or reveal of it may go
//! ([`OpenTarget`]), and a skill folder's every file in bounded pages ([`LibraryService::skill_members`]) with the same
//! bounded preview of one of them ([`LibraryService::skill_member`]).
//!
//! ## Rules
//!
//! - **No disk IO under the library lock** (TRD S25 §1-4): the read lock is held only to resolve the item, its mount
//!   and the mount's state ([`FileTarget`], `SkillFolder`); every resolution, listing, stat and read runs after it is
//!   released. The mount folder's own canonicalize goes through [`crate::folder::BoundedIo`] (its required budget,
//!   one call per folder at a time — the crate header's rule for a mount folder), so a mount that stops answering costs
//!   that bounded wait, not a held worker; the rest reads below it through the store, like every library file read.
//! - **Containment** (ADR-0492 decision 2): a target and a skill folder are resolved by base's containment check
//!   through the store ([`crate::store::LibraryStore::resolve_within`] — the check the app's re-check before an OS
//!   open shares), against the mount folder canonicalized as above in the same form: a link below the mount folder refuses [`PATH_THROUGH_LINK`], a canonical path outside the canonical
//!   mount folder [`OUTSIDE_MOUNT`], one named there by other names than asked (a short name) [`PATH_ALIAS`]; a
//!   preview needs a regular file. The read and the walk then go through the canonical path answered, never through
//!   the registered folder again. A skill member must lie below its skill folder, name by name
//!   ([`OUTSIDE_SKILL_FOLDER`]); the listing never enters or lists a link or a special entry.
//! - **Text verdict** (ADR-0492 decision 5): judged over every byte read, streamed in chunks — to the file's end, or,
//!   for a file longer than [`LIBRARY_READ_CAP`], over its first bytes only: clean, it answers text with
//!   `checked_to_cap`. A character left open counts as non-text only at the file's real end (the read sees the end,
//!   never the size taken at open). Only the text returned is kept, and a preset's, settings file's or hook's whole
//!   bytes, which its problem is judged on; the read stops once the bytes are found non-text (only the size is answered
//!   then). A problem's line counts by the line breaks of the parser that found it.
//! - **Pages** (ADR-0492 decision 6): a folder's entries are taken in name order (byte order) and walked depth first,
//!   each folder before what it holds. The cursor is the last entry visited, below the skill folder; a walk resumes
//!   with what comes after it in that order, so a page never repeats or skips an entry that stayed. No path order is
//!   promised to the caller. A request answers at most [`SKILL_PAGE_CAP`] rows. Every entry a listing takes from a
//!   folder — the folders on the cursor's way, listed again, and entries taken before a listing failed too — is charged
//!   to [`SKILL_ENTRY_BUDGET`]. Before its first visit a request lists only the folders on the cursor's way, at most
//!   `(SKILL_DEPTH_CAP + 1) × (SKILL_FOLDER_CAP + 1)` = 8,517 entries, which the budget holds; after it, a listing
//!   takes at most what is left of the budget (plus one entry to see there is more) and a listing that would pass it
//!   stops the request at that folder — so a request takes at most `SKILL_ENTRY_BUDGET + 1` entries from listings and
//!   every page moves on by at least one entry. A request also stops at its next visit once the budget is spent. Either
//!   end answers `partial` with the cursor, possibly with no rows. A folder holding more than [`SKILL_FOLDER_CAP`]
//!   entries (read only to one past it) or lying more than [`SKILL_DEPTH_CAP`] folders below the skill folder is not
//!   listed but named in `unlisted`.
// ADR-0365
// ADR-0492
// TRD S25 step 11a (2)

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_base::file::{Containment, EntryShape};
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::json;

use crate::backends::Backends;
use crate::catalog::{key, within, yaml_item, ItemKind};
use crate::edit::{dot_or_temp, not_found, read_refused};
use crate::folder::{FolderStatus, Need};
use crate::format::hooks::read_hooks;
use crate::format::read::{KIND_UNKNOWN, WRONG_KIND};
use crate::format::{yaml_lines, ParseError};
use crate::mounts::{admits_inside, virtual_path, MountName, MountPath};
use crate::path::LibPath;
use crate::store::{admits, EntryKind, LibraryStore};
use crate::{
    state_of, LibraryRefusal, LibraryService, RefusalClass, LIBRARY_READ_CAP, PATH_THROUGH_LINK,
};

/// The most bytes of a file's text a detail read answers; past it the text is cut and marked truncated.
// ADR-0492 decision 5
pub const TEXT_CAP: usize = 64 * 1024;

/// The most rows one [`LibraryService::skill_members`] page answers.
// ADR-0492 decision 6
pub const SKILL_PAGE_CAP: usize = 200;

/// The entries the folder listings of one [`LibraryService::skill_members`] request may take (module header): above
/// the worst case of the folders on a cursor's way, `(SKILL_DEPTH_CAP + 1) × (SKILL_FOLDER_CAP + 1)` = 8,517, so a
/// continuation always reaches a new entry; a request takes at most this plus one.
// ADR-0492 decision 6
pub const SKILL_ENTRY_BUDGET: usize = 10_000;

/// The most entries a folder below a skill folder may hold to be listed.
// ADR-0492 decision 6
pub const SKILL_FOLDER_CAP: usize = 500;

/// The deepest a folder may lie below its skill folder (in folders) to be listed — it bounds the walk's recursion and
/// the folders a continuation page lists again.
// ADR-0492 decision 6
pub const SKILL_DEPTH_CAP: usize = 16;

// The folders on a cursor's way, each listed to one past the folder cap, fit the budget with room for a new entry.
const _: () = assert!((SKILL_DEPTH_CAP + 1) * (SKILL_FOLDER_CAP + 1) < SKILL_ENTRY_BUDGET);

/// The code of a skill member that does not lie below the skill folder named with it (`args` = `{folder, path}`).
// ADR-0492 decision 2
pub const OUTSIDE_SKILL_FOLDER: &str = "outside-skill-folder";

/// The code of a target whose canonical path does not lie under its mount's canonical folder (`args` =
/// `{path, mount}`).
// ADR-0492 decision 2
pub const OUTSIDE_MOUNT: &str = "outside-mount";

/// The code of a target whose canonical names below its mount's folder are not the names asked — another spelling of
/// them, such as a Windows short name (`args` = `{path}`).
// ADR-0492 decision 2
pub const PATH_ALIAS: &str = "path-alias";

/// The code of a listing cursor that is no path below a skill folder (`args` = `{cursor, why}`).
// ADR-0492 decision 6
pub const CURSOR_INVALID: &str = "cursor-invalid";

/// A file's text as a detail read answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct FileText {
    /// The file's whole size in bytes.
    pub size: u64,
    /// The text of the bytes returned; `None` = not text (not valid UTF-8, or holding a NUL, anywhere in the bytes
    /// judged — module header) — only the size is answered.
    pub text: Option<String>,
    /// The text stops at the [`TEXT_CAP`] cut (at a character boundary).
    pub truncated: bool,
    /// `text` is answered and was judged on the first [`LIBRARY_READ_CAP`] bytes only — the file goes on past them
    /// (module header); `false` whenever `text` is `None`.
    pub checked_to_cap: bool,
    /// Why the file's bytes do not read as its kind; its line counts in `text`, `None` there when the failing line
    /// lies past the cut.
    pub problem: Option<Reason>,
    /// The problem's failing line lies past the cut, so it is marked on no line.
    pub problem_past_cut: bool,
}

/// Where an OS open or reveal of a file may go: the daemon's resolution the shell checks again before the OS call
/// (ADR-0492 decisions 2 and 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTarget {
    /// The mount's name (the built-in mount's too).
    pub mount: String,
    /// The mount's folder as registered — not canonicalized: the re-check walks from it.
    pub mount_root: PathBuf,
    /// The file's path inside the mount, `/`-separated, as the no-follow walk took it.
    pub rel: String,
    /// The file's canonical path in base `file::resolve_within`'s form (`std::fs::canonicalize` — on Windows `\\?\`-prefixed),
    /// found under the canonical mount folder: the key the app's re-check must equal in this form; it hands the OS a
    /// simplified spelling (or, when none exists, reveals the folder).
    pub target: PathBuf,
}

/// One file of a skill folder's listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillMemberRow {
    pub name: String,
    /// Its library path (its mount's name first).
    pub path: LibPath,
    /// `None` = its size could not be read.
    pub size: Option<u64>,
    /// The catalog holds an item at this path.
    pub item: bool,
}

/// One page of [`LibraryService::skill_members`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkillMembers {
    pub folder: LibPath,
    /// In walk order (module header).
    pub rows: Vec<SkillMemberRow>,
    /// Where the next request resumes; `None` = the walk ended.
    pub cursor: Option<String>,
    /// More remain (`cursor`), or a folder in it was not listed (`unlisted`).
    pub partial: bool,
    /// The folders below the skill folder this request did not list — one that could not be listed, held more than
    /// [`SKILL_FOLDER_CAP`] entries or lay deeper than [`SKILL_DEPTH_CAP`]: what they hold is not in the rows.
    pub unlisted: Vec<LibPath>,
}

/// The bounds of one [`LibraryService::skill_members`] request (module header).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub page: usize,
    pub budget: usize,
    pub folder: usize,
    pub depth: usize,
}

/// The production bounds.
pub(crate) const LIMITS: Limits = Limits {
    page: SKILL_PAGE_CAP,
    budget: SKILL_ENTRY_BUDGET,
    folder: SKILL_FOLDER_CAP,
    depth: SKILL_DEPTH_CAP,
};

/// How a file's bytes are judged for a problem — by the kind of the item read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Parse {
    /// No parse that can fail (an instruction, a skill's `SKILL.md`, a file of a skill that is no item).
    Text,
    /// A `.yaml` preset or settings file, or a broken one — the scan's own read ([`yaml_item`]).
    Yaml,
    /// A hook's `hooks.json`, named by its folder ([`read_hooks`]).
    Hooks { folder: String },
}

impl Parse {
    /// The judgement of the file an item of `kind` at `path` reads.
    pub(crate) fn of(kind: &ItemKind, path: &LibPath) -> Parse {
        match kind {
            ItemKind::Instruction | ItemKind::Skill | ItemKind::SkillFile => Parse::Text,
            ItemKind::Hook => Parse::Hooks {
                folder: path.as_str().to_owned(),
            },
            ItemKind::HookFile => Parse::Hooks {
                folder: path
                    .parent()
                    .map_or_else(String::new, |folder| folder.as_str().to_owned()),
            },
            ItemKind::Preset | ItemKind::Settings | ItemKind::Broken { .. } => Parse::Yaml,
        }
    }

    /// How many lines `text` holds through their end, by the line breaks of the parser that judges it: YAML's `\r\n`,
    /// `\n` and bare `\r` ([`yaml_lines`]), JSON's `\n`.
    fn whole_lines(&self, text: &str) -> usize {
        match self {
            Parse::Yaml => {
                let open = !text.is_empty() && !text.ends_with(['\r', '\n']);
                yaml_lines(text).count() - usize::from(open)
            }
            Parse::Text | Parse::Hooks { .. } => text.matches('\n').count(),
        }
    }
}

/// The file a detail read reads, resolved under the library lock — the read itself runs after.
#[derive(Clone, Debug)]
pub(crate) struct FileTarget {
    /// The file's library path (a skill's or hook's folder row: its `SKILL.md` or `hooks.json`).
    pub path: LibPath,
    pub mount: String,
    pub root: PathBuf,
    pub rel: MountPath,
    pub parse: Parse,
}

/// A skill folder resolved under the library lock: where it is and the kind of each catalog item below it.
struct SkillFolder {
    path: LibPath,
    mount: MountName,
    root: PathBuf,
    rel: MountPath,
    items: HashMap<PathKey, ItemKind>,
}

impl LibraryService {
    /// The detail of `target`, read outside every lock: where an OS open may go, then its text, read from there.
    pub(crate) fn read_target(
        &self,
        target: &FileTarget,
    ) -> Result<(FileText, OpenTarget), LibraryRefusal> {
        let open = self.open_target(target)?;
        let keep = match target.parse {
            Parse::Text => TEXT_CAP,
            // The whole file, as the scan reads it, so its problem is judged on the bytes the text is cut from.
            Parse::Yaml | Parse::Hooks { .. } => usize::MAX,
        };
        let mut head = Vec::new();
        let mut scan = TextScan::default();
        // ADR-0492 decision 4: what the checked path names may change before this read — the race left, accepted.
        let streamed = self
            .store
            .read_chunks(&open.target, LIBRARY_READ_CAP, &mut |chunk| {
                scan.feed(chunk);
                let room = keep.saturating_sub(head.len());
                head.extend_from_slice(&chunk[..chunk.len().min(room)]);
                // Bytes found non-text answer only the size: nothing more is read.
                !scan.not_text
            })
            .map_err(|e| read_refused(&target.path, &e))?;
        let text = scan.is_text(streamed.at_end);
        let whole = streamed.at_end && head.len() as u64 == streamed.size;
        let problem = match whole {
            true => problem_of(&head, &target.parse, &*self.values.backends),
            false => None,
        };
        let mut answer = file_text(&head, streamed.size, text, whole, problem, &target.parse);
        answer.checked_to_cap = answer.text.is_some() && !streamed.at_end;
        Ok((answer, open))
    }

    /// The open resolution of `target` ([`LibraryService::contained`]), which must be a regular file — a folder or a
    /// special entry refuses `InvalidArgument` · `wrong-kind`.
    // ADR-0492 decision 2
    fn open_target(&self, target: &FileTarget) -> Result<OpenTarget, LibraryRefusal> {
        let (canonical, shape) =
            self.contained(&target.root, &target.rel, &target.path, &target.mount)?;
        if shape != EntryShape::File {
            return Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                WRONG_KIND,
                json!({ "path": target.path.as_str() }),
            ));
        }
        Ok(OpenTarget {
            mount: target.mount.clone(),
            mount_root: target.root.clone(),
            rel: target.rel.as_str().to_owned(),
            target: canonical,
        })
    }

    /// `rel` (the library path `path`) resolved from the folder `root` of `mount` by the store's containment check
    /// (module header): its canonical path and what is there. Refusals: a link `InvalidArgument` ·
    /// [`PATH_THROUGH_LINK`]; another spelling `InvalidArgument` · [`PATH_ALIAS`]; outside `Conflict` ·
    /// [`OUTSIDE_MOUNT`]; not there (the mount folder too) `not-found`; the mount folder's canonicalize not answering
    /// within the bounded wait, or any other failure, `library-read-failed`.
    // ADR-0492 decision 2
    fn contained(
        &self,
        root: &Path,
        rel: &MountPath,
        path: &LibPath,
        mount: &str,
    ) -> Result<(PathBuf, EntryShape), LibraryRefusal> {
        let refused = |code| {
            LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                code,
                json!({ "path": path.as_str() }),
            )
        };
        let io = self.io.begin_read();
        let canonical_root = match self
            .io
            .canonical_exact_all(&io, &[(root.to_path_buf(), Need::Required)])
            .remove(&path_key(root))
        {
            Some(Ok(canonical)) => canonical,
            Some(Err(status)) => {
                let kind = match status {
                    FolderStatus::Missing => io::ErrorKind::NotFound,
                    _ => io::ErrorKind::Other,
                };
                let why = format!(
                    "the mount folder {} could not be canonicalized: {}",
                    root.display(),
                    status.why()
                );
                return Err(read_refused(path, &io::Error::new(kind, why)));
            }
            None => unreachable!("canonical_exact_all answers every path it is asked"),
        };
        match self
            .store
            .resolve_within(root, &canonical_root, rel)
            .map_err(|e| read_refused(path, &e))?
        {
            Containment::Inside { target, shape } => Ok((target, shape)),
            Containment::Link => Err(refused(PATH_THROUGH_LINK)),
            Containment::Alias(_) => Err(refused(PATH_ALIAS)),
            Containment::Outside(_) => Err(LibraryRefusal::new(
                RefusalClass::Conflict,
                OUTSIDE_MOUNT,
                json!({ "path": path.as_str(), "mount": mount }),
            )),
        }
    }

    /// One page of every file in the skill folder `folder` (module header), from `cursor` (`None` = the start) — at
    /// most [`SKILL_PAGE_CAP`] rows, the listings charged to [`SKILL_ENTRY_BUDGET`]. Refusals: the first-scan
    /// entrance's `library-unavailable`, a mount that cannot be read, no such item `not-found`, an item that is no
    /// skill `InvalidArgument` · `wrong-kind`, a bad cursor `InvalidArgument` · [`CURSOR_INVALID`], and the folder's
    /// resolution's ([`LibraryService::contained`] — not a folder there now `not-found`).
    // ADR-0492 decision 6
    pub fn skill_members(
        &self,
        folder: &LibPath,
        cursor: Option<&str>,
    ) -> Result<SkillMembers, LibraryRefusal> {
        self.skill_members_within(folder, cursor, LIMITS)
    }

    /// [`LibraryService::skill_members`] within `limits`.
    pub(crate) fn skill_members_within(
        &self,
        folder: &LibPath,
        cursor: Option<&str>,
        limits: Limits,
    ) -> Result<SkillMembers, LibraryRefusal> {
        let after = cursor.map(cursor_names).transpose()?;
        let skill = self.skill_folder(folder)?;
        let (base, shape) =
            self.contained(&skill.root, &skill.rel, &skill.path, skill.mount.as_str())?;
        if shape != EntryShape::Folder {
            return Err(not_found(skill.path.as_str()));
        }
        let mut walk = Walk {
            store: &*self.store,
            skill: &skill,
            base,
            after,
            limits,
            spent: 0,
            visited: 0,
            last: None,
            rows: Vec::new(),
            unlisted: Vec::new(),
        };
        let stopped = walk.folder(&mut Vec::new()).is_err();
        let cursor = match stopped {
            true => Some(
                walk.last
                    .take()
                    .expect("a walk stops only after a visit")
                    .join("/"),
            ),
            false => None,
        };
        Ok(SkillMembers {
            folder: skill.path.clone(),
            partial: stopped || !walk.unlisted.is_empty(),
            rows: walk.rows,
            cursor,
            unlisted: walk.unlisted,
        })
    }

    /// The bounded preview of the file `path` of the skill folder `folder` — its text as a detail read answers it,
    /// judged by its item's kind when the catalog holds it ([`Parse::of`]), and where an OS open may go. Refusals:
    /// `path` not below `folder` `InvalidArgument` · [`OUTSIDE_SKILL_FOLDER`] (before any IO); a dot or temp name
    /// `item-path-invalid`; then the resolution of `folder` [`LibraryService::skill_members`] answers and the open
    /// resolution's ([`LibraryService::contained`], a folder or special entry `wrong-kind`).
    // ADR-0492 decisions 2 and 6
    pub fn skill_member(
        &self,
        folder: &LibPath,
        path: &LibPath,
    ) -> Result<(FileText, OpenTarget), LibraryRefusal> {
        let names = |p: &LibPath| p.as_str().split('/').count();
        if !within(path, Some(folder)) || names(path) <= names(folder) {
            return Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                OUTSIDE_SKILL_FOLDER,
                json!({ "folder": folder.as_str(), "path": path.as_str() }),
            ));
        }
        if !admits_inside(path) {
            return Err(dot_or_temp(path));
        }
        let skill = self.skill_folder(folder)?;
        let mut text = skill.rel.as_str().to_owned();
        for name in path.as_str().split('/').skip(names(folder)) {
            text.push('/');
            text.push_str(name);
        }
        let rel = MountPath::parse(&text)
            .expect("the names of a library path below a mount's top are a path inside it");
        let path = virtual_path(&skill.mount, Some(&rel));
        let parse = skill
            .items
            .get(&key(&path))
            .map_or(Parse::Text, |kind| Parse::of(kind, &path));
        let target = FileTarget {
            path,
            mount: skill.mount.as_str().to_owned(),
            root: skill.root,
            rel,
            parse,
        };
        self.read_target(&target)
    }

    /// The skill folder `folder` resolved under one read lock, after the first-scan entrance and the mount check.
    fn skill_folder(&self, folder: &LibPath) -> Result<SkillFolder, LibraryRefusal> {
        // ADR-0400 decision 4: a mount's top is no item.
        if folder.parent().is_none() {
            return Err(not_found(folder.as_str()));
        }
        self.first_scan_join()
            .map_err(LibraryRefusal::unavailable)?;
        self.refuse_unusable_mount(folder)?;
        self.gate.with_read(|state| {
            let item = state
                .catalog
                .get(&key(folder))
                .ok_or_else(|| not_found(folder.as_str()))?;
            if item.kind != ItemKind::Skill {
                return Err(LibraryRefusal::new(
                    RefusalClass::InvalidArgument,
                    WRONG_KIND,
                    json!({ "path": folder.as_str() }),
                ));
            }
            let (mount, Some(rel)) = state
                .mounts
                .locate(&item.path)
                .ok_or_else(|| not_found(folder.as_str()))?
            else {
                unreachable!("a path of two names or more has a rest in its mount");
            };
            let own = key(&item.path);
            let items = state
                .catalog
                .items()
                .filter(|below| within(&below.path, Some(&item.path)))
                .map(|below| (key(&below.path), below.kind.clone()))
                .filter(|(below, _)| *below != own)
                .collect();
            Ok(SkillFolder {
                path: item.path.clone(),
                mount: mount.name.clone(),
                root: mount.folder.clone(),
                rel,
                items,
            })
        })
    }
}

/// The problem `bytes` give as `parse` judges them — the item's row state if the catalog were made from them
/// ([`state_of`]). YAML bytes that declare no `kind` (any more) answer `kind-unknown`: the scan would leave the file
/// out.
fn problem_of(bytes: &[u8], parse: &Parse, backends: &dyn Backends) -> Option<Reason> {
    match parse {
        Parse::Text => None,
        Parse::Yaml => match yaml_item(bytes, backends, None) {
            Some((_, content)) => state_of(&content),
            None => Some(ParseError::new(KIND_UNKNOWN, "no `kind`", None).to_reason()),
        },
        Parse::Hooks { folder } => read_hooks(bytes, folder).definition.err(),
    }
}

/// The text verdict of a file's bytes fed in order, a chunk at a time: text = valid UTF-8 holding no NUL. It keeps
/// only the bytes of a character a chunk's end left open.
#[derive(Default)]
struct TextScan {
    open: Vec<u8>,
    not_text: bool,
}

impl TextScan {
    fn feed(&mut self, chunk: &[u8]) {
        if self.not_text {
            return;
        }
        if chunk.contains(&0) {
            self.not_text = true;
            return;
        }
        let joined;
        let bytes = match self.open.is_empty() {
            true => chunk,
            false => {
                joined = [std::mem::take(&mut self.open).as_slice(), chunk].concat();
                &joined[..]
            }
        };
        match std::str::from_utf8(bytes) {
            Ok(_) => {}
            Err(e) if e.error_len().is_none() => self.open = bytes[e.valid_up_to()..].to_vec(),
            Err(_) => self.not_text = true,
        }
    }

    /// The verdict; `at_end` = the bytes fed reach the file's end (the read saw it), so a character left open at their
    /// end is not text — otherwise the read cap split it.
    fn is_text(&self, at_end: bool) -> bool {
        !self.not_text && (!at_end || self.open.is_empty())
    }
}

/// The text answer of `head`, the first bytes of a file of `size` bytes (`whole` = all of it) whose verdict is `text`
/// ([`TextScan`]), with the `problem` judged on those bytes: cut at [`TEXT_CAP`] (back to a character boundary), and
/// the problem's line kept only when that whole line — by `parse`'s line breaks — is in the text returned.
/// `checked_to_cap` is the caller's to set.
// ADR-0492 decision 5
pub(crate) fn file_text(
    head: &[u8],
    size: u64,
    text: bool,
    whole: bool,
    problem: Option<Reason>,
    parse: &Parse,
) -> FileText {
    let window = &head[..head.len().min(TEXT_CAP)];
    let text = match (text, std::str::from_utf8(window)) {
        (false, _) => None,
        (true, Ok(text)) => Some(text),
        // A character the cut split in two: the text stops before it.
        (true, Err(e)) => {
            Some(std::str::from_utf8(&window[..e.valid_up_to()]).expect("valid up to there"))
        }
    };
    let Some(text) = text else {
        return FileText {
            size,
            text: None,
            truncated: false,
            checked_to_cap: false,
            problem: None,
            problem_past_cut: false,
        };
    };
    let truncated = !whole || text.len() < head.len();
    // A line is in the text only through its end: the last line of a cut text may go on past the cut.
    let whole_lines = match truncated {
        true => parse.whole_lines(text),
        false => usize::MAX,
    };
    let (problem, problem_past_cut) = match problem {
        Some(mut reason) if reason.line.is_some_and(|line| line as usize > whole_lines) => {
            reason.line = None;
            (Some(reason), true)
        }
        problem => (problem, false),
    };
    FileText {
        size,
        text: Some(text.to_owned()),
        truncated,
        checked_to_cap: false,
        problem,
        problem_past_cut,
    }
}

/// The names of a cursor [`LibraryService::skill_members`] answered — a path below the skill folder by the library
/// path rules.
fn cursor_names(cursor: &str) -> Result<Vec<String>, LibraryRefusal> {
    LibPath::parse(cursor)
        .map(|path| path.as_str().split('/').map(str::to_owned).collect())
        .map_err(|why| {
            LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                CURSOR_INVALID,
                json!({ "cursor": escape_controls(cursor), "why": why.to_string() }),
            )
        })
}

/// Where an entry lies from the cursor in walk order.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// Before it and not on its way — an earlier page visited it, with everything below it.
    Before,
    /// A folder on the cursor's way — entered, not visited again.
    Ancestor,
    /// The cursor itself — not visited again; a folder is entered.
    Cursor,
    /// After it — not visited yet.
    After,
}

/// Where `names` (below the skill folder) lies from `after` in walk order: names compared one by one, a folder before
/// what it holds.
fn place(names: &[String], after: Option<&[String]>) -> Place {
    use std::cmp::Ordering;
    let Some(after) = after else {
        return Place::After;
    };
    for (name, cursor) in names.iter().zip(after) {
        match name.cmp(cursor) {
            Ordering::Less => return Place::Before,
            Ordering::Greater => return Place::After,
            Ordering::Equal => {}
        }
    }
    match names.len().cmp(&after.len()) {
        Ordering::Less => Place::Ancestor,
        Ordering::Equal => Place::Cursor,
        Ordering::Greater => Place::After,
    }
}

/// The page cap or the entry budget ended the walk.
struct Stop;

/// One request's walk of a skill folder.
struct Walk<'a> {
    store: &'a dyn LibraryStore,
    skill: &'a SkillFolder,
    /// The skill folder's canonical path, from its resolution — every listing and stat goes below it.
    base: PathBuf,
    after: Option<Vec<String>>,
    limits: Limits,
    /// The entries the listings handed over.
    spent: usize,
    visited: usize,
    /// The names of the last entry visited.
    last: Option<Vec<String>>,
    rows: Vec<SkillMemberRow>,
    unlisted: Vec<LibPath>,
}

impl Walk<'_> {
    /// The path inside the mount of the entry `names` below the skill folder (empty = the folder itself).
    fn rel(&self, names: &[String]) -> MountPath {
        let mut text = self.skill.rel.as_str().to_owned();
        for name in names {
            text.push('/');
            text.push_str(name);
        }
        MountPath::parse(&text).expect("each name passed the library path rules")
    }

    /// The disk path of the entry `names`, below the canonical skill folder.
    fn disk(&self, names: &[String]) -> PathBuf {
        names
            .iter()
            .fold(self.base.clone(), |path, name| path.join(name))
    }

    /// Names the folder `names` in `unlisted`.
    fn unlisted(&mut self, names: &[String], why: &str) {
        let path = virtual_path(&self.skill.mount, Some(&self.rel(names)));
        tracing::debug!(
            path = path.as_str(),
            "library.skillMembers: folder not listed: {why}"
        );
        self.unlisted.push(path);
    }

    /// Lists the folder `names` and walks what lies after the cursor in it, charging every entry the listing takes. A
    /// folder too deep, too large or whose listing fails is named in `unlisted` and the walk goes on past it; a listing
    /// the budget left cannot hold stops the request at this folder (module header).
    fn folder(&mut self, names: &mut Vec<String>) -> Result<(), Stop> {
        if names.len() > self.limits.depth {
            self.unlisted(names, "deeper than the depth cap");
            return Ok(());
        }
        // Before the first visit only the folders on the cursor's way are listed, which the budget holds.
        let cap = match self.visited {
            0 => self.limits.folder,
            _ => self
                .limits
                .folder
                .min(self.limits.budget.saturating_sub(self.spent)),
        };
        let mut read = 0;
        let listed = self.store.list_capped(&self.disk(names), cap, &mut read);
        self.spent += read;
        let listed = match listed {
            Ok(Some(listed)) => listed,
            Ok(None) if cap < self.limits.folder => return Err(Stop),
            Ok(None) => {
                self.unlisted(names, "more entries than the folder cap");
                return Ok(());
            }
            Err(e) => {
                self.unlisted(names, &escape_controls(&e.to_string()));
                return Ok(());
            }
        };
        // A special entry, a name no library path can hold, a dot name or a temp name is no file of the listing (the
        //   store's name rule).
        let mut entries: Vec<(String, EntryKind)> = listed
            .into_iter()
            .filter_map(|(name, kind)| match (name.into_string(), kind) {
                (Ok(name), Some(kind)) if LibPath::parse(&name).is_ok() && admits(&name) => {
                    Some((name, kind))
                }
                (Ok(_), _) => None,
                (Err(raw), _) => {
                    tracing::debug!(
                        name = %escape_controls(&raw.to_string_lossy()),
                        "library.skillMembers: left out a name that is not UTF-8"
                    );
                    None
                }
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, kind) in entries {
            names.push(name);
            match place(names, self.after.as_deref()) {
                Place::Before => {}
                Place::Ancestor | Place::Cursor => {
                    if kind == EntryKind::Folder {
                        self.folder(names)?;
                    }
                }
                Place::After => self.visit(names, kind)?,
            }
            names.pop();
        }
        Ok(())
    }

    /// Visits the entry `names`: a file becomes a row, a folder is walked, a link is skipped (never followed). Stops
    /// before it when the page is full, or the budget is spent and this request has visited an entry.
    fn visit(&mut self, names: &mut Vec<String>, kind: EntryKind) -> Result<(), Stop> {
        let spent = self.visited > 0 && self.spent >= self.limits.budget;
        if self.rows.len() >= self.limits.page || spent {
            return Err(Stop);
        }
        self.visited += 1;
        self.last = Some(names.clone());
        match kind {
            EntryKind::Link => Ok(()),
            EntryKind::Folder => self.folder(names),
            EntryKind::File => {
                let path = virtual_path(&self.skill.mount, Some(&self.rel(names)));
                let size = match self.store.tag(&self.disk(names)) {
                    Ok(tag) => Some(tag.size),
                    Err(e) => {
                        tracing::debug!(
                            path = path.as_str(),
                            "library.skillMembers: size not read: {}",
                            escape_controls(&e.to_string())
                        );
                        None
                    }
                };
                self.rows.push(SkillMemberRow {
                    name: names.last().expect("an entry has a name").clone(),
                    item: self.skill.items.contains_key(&key(&path)),
                    path,
                    size,
                });
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, OnceLock, Weak};

    use engram_dashboard_agent::launch::Reason;
    use engram_dashboard_agent::profile::{
        ProfileRegistry, ProfileStore, StoreError, StoredProfiles,
    };
    use engram_dashboard_base::sync::lock;
    use engram_dashboard_platform::fs::{link_dir, unlink_dir};
    use tempfile::TempDir;

    use super::*;
    use crate::backends::fake::Registry;
    use crate::config::{LibraryConfig, MountPlace};
    use std::time::Duration;

    use crate::folder::{
        BoundedIo, FolderListing, FolderOps, LaunchWaits, StdFolderOps, ThreadSpawn, IO_LIMIT,
        LIST_CAP, TIMEOUT,
    };
    use crate::gate::NOT_FOUND;
    use crate::store::{
        ContentTag, FsStore, LibraryStore, Listed, ScanListing, Streamed, TrashBundle,
    };
    use crate::LibraryValues;

    /// [`FsStore`] that logs each call a detail read makes (resolution, listing, stat, read) with whether a library lock
    /// was held and counts the entries the listings take; it fails the listing of the folders in `unlistable` after
    /// taking two entries, adds a special entry named `special` to every listing, answers `within_as` for a
    /// resolution while it is set, runs `after_resolve` once after the next resolution, and answers `size_as` as a
    /// streamed file's size while it is set (a size taken at open that the file no longer has).
    #[derive(Default)]
    struct Disk {
        svc: OnceLock<Weak<LibraryService>>,
        calls: Mutex<Vec<(&'static str, PathBuf, bool)>>,
        listed: Mutex<usize>,
        unlistable: Mutex<Vec<PathBuf>>,
        special: Mutex<Option<String>>,
        within_as: Mutex<Option<Containment>>,
        after_resolve: Mutex<Option<Box<dyn FnOnce() + Send>>>,
        size_as: Mutex<Option<u64>>,
        chunks: Mutex<usize>,
    }

    impl Disk {
        /// Whether a library lock (read or write) is held — the only thread here that takes one is the test's.
        fn held(&self) -> bool {
            self.svc
                .get()
                .and_then(Weak::upgrade)
                .is_some_and(|svc| svc.gate.lib().try_write().is_err())
        }

        fn note(&self, call: &'static str, path: &Path) {
            let held = self.held();
            lock(&self.calls).push((call, path.to_path_buf(), held));
        }

        fn take_calls(&self) -> Vec<(&'static str, PathBuf, bool)> {
            std::mem::take(&mut *lock(&self.calls))
        }

        fn take_listed(&self) -> usize {
            std::mem::take(&mut *lock(&self.listed))
        }
    }

    impl LibraryStore for Disk {
        fn scan(
            &self,
            root: &Path,
            under: Option<&MountPath>,
            seq: &dyn Fn() -> u64,
        ) -> io::Result<ScanListing> {
            FsStore.scan(root, under, seq)
        }
        fn first_link(&self, root: &Path, rel: &MountPath) -> io::Result<Option<MountPath>> {
            self.note("first_link", &rel.to_path(root));
            FsStore.first_link(root, rel)
        }
        fn read(&self, path: &Path, cap: u64) -> io::Result<Vec<u8>> {
            self.note("read", path);
            FsStore.read(path, cap)
        }
        fn read_chunks(
            &self,
            path: &Path,
            cap: u64,
            each: &mut dyn FnMut(&[u8]) -> bool,
        ) -> io::Result<Streamed> {
            self.note("read_chunks", path);
            let mut streamed = FsStore.read_chunks(path, cap, &mut |chunk| {
                *lock(&self.chunks) += 1;
                each(chunk)
            })?;
            if let Some(size) = *lock(&self.size_as) {
                streamed.size = size;
            }
            Ok(streamed)
        }
        fn resolve_within(
            &self,
            root: &Path,
            canonical_root: &Path,
            rel: &MountPath,
        ) -> io::Result<Containment> {
            self.note("resolve_within", &rel.to_path(root));
            let answer = match lock(&self.within_as).clone() {
                Some(answer) => Ok(answer),
                None => FsStore.resolve_within(root, canonical_root, rel),
            };
            if let Some(after) = lock(&self.after_resolve).take() {
                after();
            }
            answer
        }
        fn tag(&self, path: &Path) -> io::Result<ContentTag> {
            self.note("tag", path);
            FsStore.tag(path)
        }
        fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            FsStore.write_atomic(path, bytes)
        }
        fn create_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            FsStore.create_new(path, bytes)
        }
        fn create_dir(&self, path: &Path) -> io::Result<()> {
            FsStore.create_dir(path)
        }
        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            FsStore.rename(from, to)
        }
        fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
            FsStore.copy(from, to)
        }
        fn trash(&self, root: &Path, path: &Path, bundle: &TrashBundle) -> io::Result<PathBuf> {
            FsStore.trash(root, path, bundle)
        }
        fn exists(&self, path: &Path) -> bool {
            FsStore.exists(path)
        }
        fn stat(&self, path: &Path) -> io::Result<EntryKind> {
            self.note("stat", path);
            FsStore.stat(path)
        }
        fn list(&self, path: &Path) -> io::Result<Vec<(std::ffi::OsString, EntryKind)>> {
            self.note("list", path);
            FsStore.list(path)
        }
        fn list_capped(
            &self,
            path: &Path,
            cap: usize,
            read: &mut usize,
        ) -> io::Result<Option<Vec<Listed>>> {
            self.note("list_capped", path);
            let before = *read;
            let listed = match lock(&self.unlistable).iter().any(|failing| failing == path) {
                true => {
                    *read += 2;
                    Err(io::Error::other("injected listing failure"))
                }
                false => FsStore.list_capped(path, cap, read),
            };
            let listed = listed.map(|listed| {
                listed.map(|mut entries| {
                    if let Some(name) = lock(&self.special).clone() {
                        *read += 1;
                        entries.push((name.into(), None));
                    }
                    entries
                })
            });
            *lock(&self.listed) += *read - before;
            listed
        }
        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            FsStore.remove_dir(path)
        }
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            FsStore.remove_file(path)
        }
        fn remove_tree(&self, root: &Path, path: &Path) -> io::Result<()> {
            FsStore.remove_tree(root, path)
        }
    }

    struct NoAgents;

    impl ProfileStore for NoAgents {
        fn save(&self, _: &StoredProfiles) -> Result<(), StoreError> {
            Ok(())
        }
        fn load(&self) -> StoredProfiles {
            Vec::new().into()
        }
    }

    /// A temp folder holding the library mount `library` at `lib\`.
    struct World {
        _temp: TempDir,
        base: PathBuf,
        disk: Arc<Disk>,
        svc: Arc<LibraryService>,
        links: Mutex<Vec<PathBuf>>,
    }

    impl World {
        fn new() -> World {
            World::build(&[], Arc::new(StdFolderOps), IO_LIMIT)
        }

        /// A world whose built-in folder (`builtin\`) holds `files` — (path in it, text).
        fn with_builtin(files: &[(&str, &str)]) -> World {
            World::build(files, Arc::new(StdFolderOps), IO_LIMIT)
        }

        /// A world whose bounded folder IO runs `ops` with the read limit `limit`.
        fn with_ops(ops: Arc<dyn FolderOps>, limit: Duration) -> World {
            World::build(&[], ops, limit)
        }

        fn build(builtin: &[(&str, &str)], ops: Arc<dyn FolderOps>, limit: Duration) -> World {
            let temp = tempfile::tempdir().unwrap();
            let base = dunce::canonicalize(temp.path()).unwrap();
            fs::create_dir_all(base.join("lib")).unwrap();
            for (rel, text) in builtin {
                let file = MountPath::parse(rel)
                    .unwrap()
                    .to_path(&base.join("builtin"));
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let state = base.join("state");
            fs::create_dir_all(&state).unwrap();
            let values = LibraryValues {
                registry: Arc::new(ProfileRegistry::new(Arc::new(NoAgents))),
                backends: Arc::new(Registry::builtin_like()),
                config: LibraryConfig::usable(&state, MountPlace::Explicit(base.join("lib"))),
                default_root: base.join("default-library"),
                daemon_id: "test-daemon".to_owned(),
                root_generation_base: 7,
                builtin_dir: (!builtin.is_empty()).then(|| base.join("builtin")),
                shipped_dir: None,
                shipped_digests: Default::default(),
                launch_root: base.join("launch"),
                home: None,
                env: Arc::new(|_| None),
            };
            let io = BoundedIo::new(
                limit,
                LaunchWaits::LAUNCH,
                LIST_CAP,
                ops,
                Arc::new(ThreadSpawn),
            );
            let disk = Arc::new(Disk::default());
            let svc = Arc::new(LibraryService::new(
                values,
                Arc::clone(&disk) as Arc<dyn LibraryStore>,
                io,
            ));
            let _ = disk.svc.set(Arc::downgrade(&svc));
            World {
                _temp: temp,
                base,
                disk,
                svc,
                links: Mutex::new(Vec::new()),
            }
        }

        fn lib(&self, rel: &str) -> PathBuf {
            MountPath::parse(rel)
                .unwrap()
                .to_path(&self.base.join("lib"))
        }

        fn put(&self, rel: &str, bytes: impl AsRef<[u8]>) {
            let path = self.lib(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }

        /// A folder link at `rel` in the mount to the folder `outside` of the temp folder (made with its files).
        fn link(&self, rel: &str, outside: &str) {
            let target = self.base.join(outside);
            fs::create_dir_all(&target).unwrap();
            fs::write(target.join("x.md"), "outside").unwrap();
            let link = self.lib(rel);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            link_dir(&target, &link).unwrap();
            lock(&self.links).push(link);
        }

        fn scanned(self) -> World {
            self.svc.first_scan_join().unwrap();
            self
        }

        fn read(&self, path: &str) -> ReadAnswerText {
            let answer = self.svc.read(&lp(path), true).unwrap();
            ReadAnswerText {
                row_state: answer.row.state,
                text: answer.text.expect("text asked for"),
                open: answer.open.expect("open asked for"),
            }
        }

        /// The canonical path of `rel` in the mount — as the store's resolution answers it.
        fn canon(&self, rel: &str) -> PathBuf {
            fs::canonicalize(self.lib(rel)).unwrap()
        }

        fn page(&self, cursor: Option<&str>, limits: Limits) -> SkillMembers {
            self.svc
                .skill_members_within(&lp("library/skills/review"), cursor, limits)
                .unwrap()
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            for link in lock(&self.links).iter() {
                if let Err(e) = unlink_dir(link) {
                    eprintln!("could not remove the test link {}: {e}", link.display());
                }
            }
        }
    }

    struct ReadAnswerText {
        row_state: Option<Reason>,
        text: FileText,
        open: OpenTarget,
    }

    fn lp(path: &str) -> LibPath {
        LibPath::parse(path).unwrap()
    }

    fn refused<T: std::fmt::Debug>(answer: Result<T, LibraryRefusal>) -> (RefusalClass, Reason) {
        match answer {
            Err(LibraryRefusal::Refused { class, reason }) => (class, reason),
            other => panic!("expected a refusal: {other:?}"),
        }
    }

    fn reason(code: &str, line: Option<u32>) -> Reason {
        Reason {
            code: code.to_owned(),
            args: json!({}),
            line,
        }
    }

    fn rows(page: &SkillMembers) -> Vec<&str> {
        page.rows.iter().map(|row| row.path.as_str()).collect()
    }

    /// [`file_text`] of `bytes`, the first bytes of a file of `size` bytes, judged by a [`TextScan`] over them, as YAML.
    fn judged(bytes: &[u8], size: u64, problem: Option<Reason>) -> FileText {
        let mut scan = TextScan::default();
        scan.feed(bytes);
        let whole = bytes.len() as u64 == size;
        file_text(
            bytes,
            size,
            scan.is_text(whole),
            whole,
            problem,
            &Parse::Yaml,
        )
    }

    // ── The text answer ──

    #[test]
    fn a_text_longer_than_the_cap_is_cut_at_64_kb_and_marked_truncated() {
        let bytes = vec![b'a'; TEXT_CAP + 10];
        let text = judged(&bytes, bytes.len() as u64, None);
        assert_eq!(text.text.as_deref().map(str::len), Some(TEXT_CAP));
        assert!(text.truncated);
        assert_eq!(text.size, (TEXT_CAP + 10) as u64);
        let whole = vec![b'a'; TEXT_CAP];
        let text = judged(&whole, whole.len() as u64, None);
        assert_eq!(text.text.as_deref().map(str::len), Some(TEXT_CAP));
        assert!(!text.truncated, "a file of exactly the cap is whole");
        // Only the head was read (a text file is read up to the cap): the size still says it is longer.
        let text = judged(&whole, 1_000_000, None);
        assert!(text.truncated);
        assert_eq!(text.size, 1_000_000);
    }

    #[test]
    fn a_character_the_cut_splits_ends_the_text_before_it() {
        let mut bytes = vec![b'a'; TEXT_CAP - 1];
        bytes.extend_from_slice("é".as_bytes());
        let text = judged(&bytes, bytes.len() as u64, None);
        assert_eq!(text.text.as_deref().map(str::len), Some(TEXT_CAP - 1));
        assert!(text.truncated);
    }

    #[test]
    fn bytes_that_are_not_utf8_or_hold_a_nul_are_not_text_and_answer_only_the_size() {
        for bytes in [&b"ab\xffcd"[..], &b"ab\0cd"[..], &b"ends mid \xc3"[..]] {
            let text = judged(
                bytes,
                bytes.len() as u64,
                Some(reason("yaml-syntax", Some(1))),
            );
            assert_eq!(
                text,
                FileText {
                    size: bytes.len() as u64,
                    text: None,
                    truncated: false,
                    checked_to_cap: false,
                    problem: None,
                    problem_past_cut: false,
                },
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn a_failing_line_is_kept_inside_the_cut_and_answered_past_it_never_on_a_wrong_line() {
        // 10 000 lines of 9 bytes: line 7 281 is the last whole line before the cut, 7 282 runs past it.
        let bytes = "12345678\n".repeat(10_000).into_bytes();
        let size = bytes.len() as u64;
        let whole = judged(&bytes, size, Some(reason("yaml-syntax", Some(7_281))));
        assert_eq!(whole.problem.as_ref().and_then(|r| r.line), Some(7_281));
        assert!(!whole.problem_past_cut);
        for line in [7_282, 9_000] {
            let past = judged(&bytes, size, Some(reason("yaml-syntax", Some(line))));
            assert_eq!(
                past.problem.as_ref().map(|r| r.code.as_str()),
                Some("yaml-syntax")
            );
            assert_eq!(past.problem.as_ref().and_then(|r| r.line), None, "{line}");
            assert!(past.problem_past_cut, "{line}");
        }
        // A whole file: its last line has no newline and is still in the text.
        let short = b"a\nb";
        let kept = judged(short, 3, Some(reason("yaml-syntax", Some(2))));
        assert_eq!(kept.problem.and_then(|r| r.line), Some(2));
        assert!(!kept.problem_past_cut);
        // A problem with no line stays as it is.
        let lineless = judged(short, 3, Some(reason("hook-shape-invalid", None)));
        assert_eq!(
            lineless.problem.map(|r| r.code),
            Some("hook-shape-invalid".to_owned())
        );
        assert!(!lineless.problem_past_cut);
    }

    #[test]
    fn the_cursor_place_orders_a_folder_before_what_it_holds() {
        let names = |text: &str| -> Vec<String> { text.split('/').map(str::to_owned).collect() };
        let cursor = names("b/c");
        let at = |text: &str| place(&names(text), Some(&cursor));
        assert_eq!(at("a"), Place::Before);
        assert_eq!(at("b"), Place::Ancestor);
        assert_eq!(at("b/b"), Place::Before);
        assert_eq!(at("b/c"), Place::Cursor);
        assert_eq!(at("b/c/a"), Place::After);
        assert_eq!(at("b/d"), Place::After);
        assert_eq!(at("c"), Place::After);
        assert_eq!(place(&names("a"), None), Place::After);
    }

    // ── library.read with text ──

    /// A preset whose flow list never closes — the YAML refusal names line `at`.
    fn broken_preset(comments: usize) -> String {
        format!(
            "kind: preset\nversion: 1\n{}instructions: [a\n",
            "# c\n".repeat(comments)
        )
    }

    #[test]
    fn a_failing_line_is_paired_with_the_bytes_returned_not_with_the_catalogs() {
        let w = World::new();
        w.put("p.yaml", broken_preset(0));
        let w = w.scanned();
        let first = w.read("library/p.yaml");
        let line = first
            .text
            .problem
            .as_ref()
            .and_then(|r| r.line)
            .expect("a line");
        assert_eq!(first.row_state.as_ref().and_then(|r| r.line), Some(line));
        // Two lines more before the failure, with no refresh: the catalog's row keeps its line, the text answer moves.
        w.put("p.yaml", broken_preset(2));
        let moved = w.read("library/p.yaml");
        assert_eq!(moved.row_state.as_ref().and_then(|r| r.line), Some(line));
        assert_eq!(
            moved.text.problem.as_ref().and_then(|r| r.line),
            Some(line + 2)
        );
        assert!(!moved.text.problem_past_cut);
        assert!(moved.text.text.unwrap().starts_with("kind: preset\n"));
    }

    #[test]
    fn a_failing_line_past_the_64_kb_cut_is_answered_past_the_cut() {
        let w = World::new();
        w.put("p.yaml", broken_preset(20_000));
        let w = w.scanned();
        let read = w.read("library/p.yaml");
        assert!(read.text.truncated);
        assert_eq!(read.text.text.as_deref().map(str::len), Some(TEXT_CAP));
        let problem = read.text.problem.expect("the file still fails");
        assert_eq!(problem.line, None);
        assert!(read.text.problem_past_cut);
        assert!(read
            .row_state
            .and_then(|r| r.line)
            .is_some_and(|line| line > 16_000));
    }

    #[test]
    fn a_skill_or_hook_folder_row_reads_its_marker_file() {
        let w = World::new();
        w.put(
            "skills/review/SKILL.md",
            "---\nname: review\n---\nReview it.\n",
        );
        w.put("skills/review/run.py", "print()\n");
        w.put("hooks/notify/hooks.json", r#"{"hooks": 1}"#);
        let w = w.scanned();
        let skill = w.read("library/skills/review");
        assert_eq!(
            skill.text.text.as_deref(),
            Some("---\nname: review\n---\nReview it.\n")
        );
        assert_eq!(skill.open.rel, "skills/review/SKILL.md");
        assert_eq!(skill.open.mount, "library");
        assert_eq!(skill.open.mount_root, w.base.join("lib"));
        assert_eq!(skill.open.target, w.canon("skills/review/SKILL.md"));
        let hook = w.read("library/hooks/notify");
        assert_eq!(hook.text.text.as_deref(), Some(r#"{"hooks": 1}"#));
        assert_eq!(hook.open.rel, "hooks/notify/hooks.json");
        // The hook's shape refusal is judged on those bytes too.
        assert_eq!(
            hook.text.problem.map(|r| r.code),
            hook.row_state.map(|r| r.code)
        );
    }

    #[test]
    fn a_read_without_text_touches_no_disk_and_answers_no_text() {
        let w = World::new();
        w.put("a.md", "A");
        let w = w.scanned();
        w.disk.take_calls();
        let answer = w.svc.read(&lp("library/a.md"), false).unwrap();
        assert_eq!((answer.text, answer.open), (None, None));
        assert_eq!(w.disk.take_calls(), Vec::new());
    }

    #[test]
    fn an_instruction_holding_a_nul_answers_only_its_size() {
        let w = World::new();
        w.put("a.md", b"text\0more");
        let w = w.scanned();
        let read = w.read("library/a.md");
        assert_eq!(read.text.text, None);
        assert_eq!(read.text.size, 9);
    }

    #[test]
    fn a_canonical_target_outside_the_mount_is_refused() {
        let w = World::new();
        w.put("a.md", "A");
        let w = w.scanned();
        *lock(&w.disk.within_as) =
            Some(Containment::Outside(w.base.join("elsewhere").join("a.md")));
        let (class, reason) = refused(w.svc.read(&lp("library/a.md"), true));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::Conflict, OUTSIDE_MOUNT)
        );
        assert_eq!(
            reason.args,
            json!({ "path": "library/a.md", "mount": "library" })
        );
    }

    // ── The skill listing and preview ──

    /// The skill folder `library/skills/review` with files at three depths and a dot name, not scanned yet.
    fn skill_tree() -> World {
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        w.put("skills/review/a.txt", "a");
        w.put("skills/review/b.md", "b");
        w.put("skills/review/c/d.txt", "dd");
        w.put("skills/review/c/e/f.txt", "fff");
        w.put("skills/review/g.py", "g");
        w.put("skills/review/.hidden", "h");
        w
    }

    fn skill_world() -> World {
        skill_tree().scanned()
    }

    #[test]
    fn the_listing_answers_every_file_with_its_size_and_whether_it_is_an_item() {
        let w = skill_world();
        let page = w
            .svc
            .skill_members(&lp("library/skills/review"), None)
            .unwrap();
        assert_eq!(
            rows(&page),
            [
                "library/skills/review/SKILL.md",
                "library/skills/review/a.txt",
                "library/skills/review/b.md",
                "library/skills/review/c/d.txt",
                "library/skills/review/c/e/f.txt",
                "library/skills/review/g.py",
            ],
            "a dot name is not listed"
        );
        let row = |path: &str| {
            page.rows
                .iter()
                .find(|row| row.path.as_str() == path)
                .unwrap()
        };
        assert!(row("library/skills/review/SKILL.md").item);
        assert!(
            row("library/skills/review/b.md").item,
            "an instruction item"
        );
        assert!(!row("library/skills/review/a.txt").item);
        assert_eq!(row("library/skills/review/c/e/f.txt").size, Some(3));
        assert_eq!(row("library/skills/review/c/e/f.txt").name, "f.txt");
        assert_eq!((page.cursor, page.partial), (None, false));
    }

    #[test]
    fn pages_resume_at_the_cursor_with_no_entry_repeated_or_skipped() {
        let w = skill_world();
        let all = rows(
            &w.svc
                .skill_members(&lp("library/skills/review"), None)
                .unwrap(),
        )
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        let mut seen = Vec::new();
        let mut cursor: Option<String> = None;
        let mut pages = 0;
        loop {
            let page = w.page(
                cursor.as_deref(),
                Limits {
                    page: 2,
                    budget: 100,
                    ..LIMITS
                },
            );
            assert!(page.rows.len() <= 2);
            seen.extend(rows(&page).into_iter().map(str::to_owned));
            pages += 1;
            assert!(pages < 10, "the pages end");
            match page.cursor {
                Some(next) => {
                    assert!(page.partial, "a cursor comes with partial");
                    cursor = Some(next);
                }
                None => {
                    assert!(!page.partial);
                    break;
                }
            }
        }
        assert_eq!(seen, all);
        // The same cursor answers the same page.
        let again = w.page(
            Some("c/d.txt"),
            Limits {
                page: 2,
                budget: 100,
                ..LIMITS
            },
        );
        assert_eq!(
            rows(&again),
            rows(&w.page(
                Some("c/d.txt"),
                Limits {
                    page: 2,
                    budget: 100,
                    ..LIMITS
                }
            ))
        );
        assert_eq!(
            rows(&again),
            [
                "library/skills/review/c/e/f.txt",
                "library/skills/review/g.py"
            ]
        );
    }

    #[test]
    fn a_budget_that_ends_before_the_page_fills_answers_partial_possibly_with_no_rows() {
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        w.put("skills/review/deep/inner/x.txt", "x");
        let w = w.scanned();
        let first = w.page(
            None,
            Limits {
                page: 10,
                budget: 1,
                ..LIMITS
            },
        );
        assert_eq!(rows(&first), ["library/skills/review/SKILL.md"]);
        assert_eq!(
            (first.cursor.as_deref(), first.partial),
            (Some("SKILL.md"), true)
        );
        let second = w.page(
            first.cursor.as_deref(),
            Limits {
                page: 10,
                budget: 1,
                ..LIMITS
            },
        );
        assert_eq!(rows(&second), Vec::<&str>::new());
        assert_eq!(
            (second.cursor.as_deref(), second.partial),
            (Some("deep"), true)
        );
        let third = w.page(
            second.cursor.as_deref(),
            Limits {
                page: 10,
                budget: 1,
                ..LIMITS
            },
        );
        assert_eq!(rows(&third), Vec::<&str>::new());
        assert_eq!(
            (third.cursor.as_deref(), third.partial),
            (Some("deep/inner"), true)
        );
        let last = w.page(
            third.cursor.as_deref(),
            Limits {
                page: 10,
                budget: 1,
                ..LIMITS
            },
        );
        assert_eq!(rows(&last), ["library/skills/review/deep/inner/x.txt"]);
        assert_eq!((last.cursor, last.partial), (None, false));
    }

    #[test]
    fn a_folder_that_cannot_be_listed_is_named_and_the_page_is_partial() {
        let w = skill_world();
        lock(&w.disk.unlistable).push(w.canon("skills/review/c"));
        let page = w
            .svc
            .skill_members(&lp("library/skills/review"), None)
            .unwrap();
        assert_eq!(page.unlisted, vec![lp("library/skills/review/c")]);
        assert!(page.partial);
        assert_eq!(page.cursor, None, "nothing remains to walk");
        assert!(
            rows(&page).contains(&"library/skills/review/g.py"),
            "the walk goes on past it"
        );
        assert!(!rows(&page).iter().any(|path| path.contains("/c/")));
    }

    #[test]
    fn a_link_below_the_mount_is_skipped_from_the_listing_and_refused_as_a_target() {
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        w.link("skills/review/linked", "outside");
        let w = w.scanned();
        let page = w
            .svc
            .skill_members(&lp("library/skills/review"), None)
            .unwrap();
        assert_eq!(rows(&page), ["library/skills/review/SKILL.md"]);
        let (class, reason) = refused(w.svc.skill_member(
            &lp("library/skills/review"),
            &lp("library/skills/review/linked/x.md"),
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, PATH_THROUGH_LINK)
        );
    }

    #[test]
    fn a_member_preview_reads_the_file_inside_the_skill_folder_only() {
        let w = skill_tree();
        w.put("skills/other/SKILL.md", "---\nname: other\n---\n");
        let w = w.scanned();
        let (text, open) = w
            .svc
            .skill_member(
                &lp("library/skills/review"),
                &lp("library/skills/review/c/d.txt"),
            )
            .unwrap();
        assert_eq!(text.text.as_deref(), Some("dd"));
        assert_eq!(open.rel, "skills/review/c/d.txt");
        for path in [
            "library/skills/other/SKILL.md",
            "library/skills/review",
            "library/a.md",
        ] {
            let (class, reason) =
                refused(w.svc.skill_member(&lp("library/skills/review"), &lp(path)));
            assert_eq!(
                (class, reason.code.as_str()),
                (RefusalClass::InvalidArgument, OUTSIDE_SKILL_FOLDER),
                "{path}"
            );
        }
        let (class, reason) = refused(w.svc.skill_member(
            &lp("library/skills/review"),
            &lp("library/skills/review/none.txt"),
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::NotFound, NOT_FOUND)
        );
    }

    #[test]
    fn a_folder_that_is_no_skill_and_a_bad_cursor_are_refused() {
        let w = skill_tree();
        w.put("hooks/notify/hooks.json", r#"{"hooks": {}}"#);
        let w = w.scanned();
        let (class, reason) = refused(w.svc.skill_members(&lp("library/hooks/notify"), None));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, WRONG_KIND)
        );
        let (class, reason) = refused(w.svc.skill_members(&lp("library/none"), None));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::NotFound, NOT_FOUND)
        );
        let (class, reason) = refused(
            w.svc
                .skill_members(&lp("library/skills/review"), Some("../x")),
        );
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, CURSOR_INVALID)
        );
    }

    #[test]
    fn no_detail_read_touches_the_disk_while_a_library_lock_is_held() {
        let w = skill_tree();
        w.put("p.yaml", broken_preset(0));
        let w = w.scanned();
        w.disk.take_calls();
        w.read("library/skills/review");
        w.read("library/p.yaml");
        w.svc
            .skill_members(&lp("library/skills/review"), None)
            .unwrap();
        w.svc
            .skill_member(
                &lp("library/skills/review"),
                &lp("library/skills/review/a.txt"),
            )
            .unwrap();
        let calls = w.disk.take_calls();
        for call in ["resolve_within", "read_chunks", "list_capped", "tag"] {
            assert!(
                calls.iter().any(|(name, _, _)| *name == call),
                "{call} ran: {calls:?}"
            );
        }
        let held: Vec<_> = calls.iter().filter(|(_, _, held)| *held).collect();
        assert!(
            held.is_empty(),
            "disk calls under the library lock: {held:?}"
        );
    }

    #[test]
    fn the_lock_probe_sees_a_read_lock() {
        let w = skill_world();
        let held = w.svc.with_read(|_| w.disk.held());
        assert!(held, "the probe the lock test relies on sees a read lock");
        assert!(!w.disk.held());
    }
    // ── Review round 1 (ADR-0492) ──

    #[test]
    fn the_text_scan_joins_a_character_split_between_chunks() {
        let bytes = "aé€😀".as_bytes();
        let mut scan = TextScan::default();
        for byte in bytes {
            scan.feed(&[*byte]);
        }
        assert!(
            scan.is_text(true),
            "every character split between one-byte chunks"
        );
        let mut open = TextScan::default();
        open.feed(&bytes[..bytes.len() - 1]);
        assert!(
            !open.is_text(true),
            "a character left open at the end of the file"
        );
        assert!(open.is_text(false), "a character the read cap split");
        for late in [&b"\xff"[..], &b"\0"[..]] {
            let mut scan = TextScan::default();
            scan.feed(b"fine");
            scan.feed(late);
            assert!(!scan.is_text(false), "{late:?}");
        }
    }

    /// The verdict covers the bytes past the 64 KB the text keeps: a NUL, an invalid byte or a character left open at
    /// the end of the file there make the file non-text.
    #[test]
    fn a_byte_past_the_text_cap_decides_the_verdict() {
        let w = World::new();
        let long = |tail: &[u8]| [vec![b'a'; TEXT_CAP + 100], tail.to_vec()].concat();
        w.put("zero.md", long(b"\0"));
        w.put("invalid.md", long(b"\xfftail"));
        w.put("open.md", long(b"\xc3"));
        w.put("fine.md", long("é".as_bytes()));
        let w = w.scanned();
        for name in ["zero.md", "invalid.md", "open.md"] {
            let read = w.read(&format!("library/{name}"));
            assert_eq!(read.text.text, None, "{name}");
            assert_eq!(
                read.text.size,
                fs::metadata(w.lib(name)).unwrap().len(),
                "{name}"
            );
        }
        let fine = w.read("library/fine.md");
        assert_eq!(fine.text.text.as_deref().map(str::len), Some(TEXT_CAP));
        assert!(fine.text.truncated);
    }

    /// A CR-only YAML file counts its lines by YAML's line breaks: a failing line inside the cut keeps its number, one
    /// past it is answered past the cut.
    #[test]
    fn a_failing_line_of_a_cr_only_file_is_counted_by_yamls_line_breaks() {
        let comments = "# c\r".repeat(20_000);
        let early = format!("kind: preset\rversion: 1\rversion: 1\r{comments}");
        let late = format!("kind: preset\r{comments}version: 1\rversion: 1\r");
        let w = World::new();
        w.put("early.yaml", &early);
        w.put("late.yaml", &late);
        let w = w.scanned();
        let whole = |text: &str| {
            text.as_bytes()[..TEXT_CAP]
                .iter()
                .filter(|b| **b == b'\r')
                .count()
        };
        let read = w.read("library/early.yaml");
        let line = read.row_state.and_then(|r| r.line).expect("a line");
        assert!(line as usize <= whole(&early), "{line}");
        assert!(read.text.truncated);
        assert_eq!(read.text.problem.and_then(|r| r.line), Some(line));
        assert!(!read.text.problem_past_cut);
        let read = w.read("library/late.yaml");
        let line = read.row_state.and_then(|r| r.line).expect("a line");
        assert!(line as usize > whole(&late), "{line}");
        assert_eq!(read.text.problem.as_ref().and_then(|r| r.line), None);
        assert!(read.text.problem.is_some() && read.text.problem_past_cut);
    }

    /// Every entry a listing takes is charged — on a continuation page the folders on the cursor's way, listed again,
    /// too. After the first visit a listing takes at most the budget left (plus one): one that would pass it stops the
    /// request at that folder; before it, nothing stops.
    #[test]
    fn the_budget_charges_every_entry_a_listing_hands_over_on_first_and_continuation_pages() {
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        for name in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"] {
            w.put(&format!("skills/review/deep/{name}.txt"), name);
        }
        let w = w.scanned();
        let limits = Limits {
            page: 10,
            budget: 4,
            ..LIMITS
        };
        w.disk.take_listed();
        let first = w.page(None, limits);
        assert_eq!(
            w.disk.take_listed(),
            2 + 3,
            "the skill folder's entries, then deep's to one past the budget left"
        );
        assert_eq!(rows(&first), ["library/skills/review/SKILL.md"]);
        assert_eq!(
            (first.cursor.as_deref(), first.partial),
            (Some("deep"), true)
        );
        let second = w.page(first.cursor.as_deref(), limits);
        assert_eq!(w.disk.take_listed(), 2 + 10, "both folders listed again");
        assert_eq!(rows(&second), ["library/skills/review/deep/a.txt"]);
        assert_eq!(second.cursor.as_deref(), Some("deep/a.txt"));
    }

    /// A folder holding more entries than the folder cap is named in `unlisted`, read only to one entry past the cap.
    #[test]
    fn a_folder_holding_more_than_the_folder_cap_is_named_unlisted() {
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        for name in ["1", "2", "3"] {
            w.put(&format!("skills/review/wide/{name}.txt"), name);
        }
        let w = w.scanned();
        w.disk.take_listed();
        let page = w.page(
            None,
            Limits {
                folder: 2,
                ..LIMITS
            },
        );
        assert_eq!(w.disk.take_listed(), 2 + 3);
        assert_eq!(rows(&page), ["library/skills/review/SKILL.md"]);
        assert_eq!(page.unlisted, vec![lp("library/skills/review/wide")]);
        assert_eq!((page.cursor, page.partial), (None, true));
    }

    /// A folder deeper than the production depth cap is named in `unlisted`; the one at the cap is listed.
    #[test]
    fn a_folder_deeper_than_the_depth_cap_is_named_unlisted() {
        let at_cap = vec!["d"; SKILL_DEPTH_CAP].join("/");
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        w.put(&format!("skills/review/{at_cap}/y.txt"), "y");
        w.put(&format!("skills/review/{at_cap}/d/x.txt"), "x");
        let w = w.scanned();
        let page = w
            .svc
            .skill_members(&lp("library/skills/review"), None)
            .unwrap();
        assert_eq!(
            rows(&page),
            [
                "library/skills/review/SKILL.md".to_owned(),
                format!("library/skills/review/{at_cap}/y.txt")
            ]
        );
        assert_eq!(
            page.unlisted,
            vec![lp(&format!("library/skills/review/{at_cap}/d"))]
        );
        assert_eq!((page.cursor, page.partial), (None, true));
    }

    /// A file whose path is longer than Windows' 260-character limit lies inside its mount: the target and the mount
    /// folder are compared in one canonical form, which `open.target` answers.
    #[test]
    fn a_member_past_the_short_path_limit_is_listed_and_read() {
        let names: Vec<String> = (0..6).map(|i| format!("{i}{}", "n".repeat(45))).collect();
        let rel = format!("skills/review/{}/x.txt", names.join("/"));
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        w.put(&rel, "long");
        let w = w.scanned();
        assert!(w.lib(&rel).as_os_str().len() > 300);
        let path = format!("library/{rel}");
        let page = w
            .svc
            .skill_members(&lp("library/skills/review"), None)
            .unwrap();
        assert!(rows(&page).contains(&path.as_str()), "{:?}", rows(&page));
        let (text, open) = w
            .svc
            .skill_member(&lp("library/skills/review"), &lp(&path))
            .unwrap();
        assert_eq!(text.text.as_deref(), Some("long"));
        assert_eq!(open.target, w.canon(&rel));
    }

    /// A mount folder that is itself a link, pointed elsewhere right after the check: the bytes read are the file the
    /// check answered, the one `open.target` names.
    #[test]
    fn a_mount_folder_relinked_after_the_check_reads_the_file_the_check_answered() {
        let w = World::new();
        let (first, second) = (w.base.join("first"), w.base.join("second"));
        for (folder, text) in [(&first, "first"), (&second, "second")] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("a.md"), text).unwrap();
        }
        let lib = w.base.join("lib");
        fs::remove_dir(&lib).unwrap();
        link_dir(&first, &lib).unwrap();
        lock(&w.links).push(lib.clone());
        let w = w.scanned();
        let (from, to) = (lib.clone(), second.clone());
        *lock(&w.disk.after_resolve) = Some(Box::new(move || {
            unlink_dir(&from).unwrap();
            link_dir(&to, &from).unwrap();
        }));
        let read = w.read("library/a.md");
        assert_eq!(
            fs::read_to_string(lib.join("a.md")).unwrap(),
            "second",
            "the mount folder leads elsewhere now"
        );
        assert_eq!(read.text.text.as_deref(), Some("first"));
        assert_eq!(
            read.open.target,
            fs::canonicalize(first.join("a.md")).unwrap()
        );
    }

    /// A catalogued member answers the same problem through `library.read` and `library.skillMember` — a broken
    /// preset, and the same file edited after the scan to declare no `kind`.
    #[test]
    fn a_catalogued_member_answers_the_same_problem_through_both_entrances() {
        let w = skill_tree();
        w.put("skills/review/p.yaml", broken_preset(0));
        let w = w.scanned();
        let both = |w: &World| {
            let read = w.read("library/skills/review/p.yaml");
            let (member, _) = w
                .svc
                .skill_member(
                    &lp("library/skills/review"),
                    &lp("library/skills/review/p.yaml"),
                )
                .unwrap();
            assert_eq!(read.text, member);
            (
                read.text.problem.expect("a problem"),
                read.row_state.expect("a broken row"),
            )
        };
        let (problem, row) = both(&w);
        assert_eq!(
            (problem.code.as_str(), problem.line),
            (row.code.as_str(), row.line)
        );
        w.put("skills/review/p.yaml", "version: 1\n");
        let (problem, row) = both(&w);
        assert_eq!(problem.code, KIND_UNKNOWN);
        assert_ne!(
            row.code, KIND_UNKNOWN,
            "the catalog still holds the scan's reason"
        );
    }

    /// A special entry (a FIFO, a socket, a device) is not listed, and a preview refuses one `wrong-kind` — the
    /// store tells it (`FsStore`: not a regular file); the probe stands one in.
    #[test]
    fn a_special_entry_is_not_listed_and_its_preview_is_refused() {
        let w = skill_world();
        *lock(&w.disk.special) = Some("fifo".to_owned());
        let page = w
            .svc
            .skill_members(&lp("library/skills/review"), None)
            .unwrap();
        assert_eq!(rows(&page).len(), 6, "{:?}", rows(&page));
        assert!(!rows(&page).iter().any(|path| path.ends_with("/fifo")));
        *lock(&w.disk.within_as) = Some(Containment::Inside {
            target: w.canon("skills/review/a.txt"),
            shape: EntryShape::Special,
        });
        let (class, reason) = refused(w.svc.skill_member(
            &lp("library/skills/review"),
            &lp("library/skills/review/a.txt"),
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, WRONG_KIND)
        );
    }

    /// A target whose canonical names are not the names asked (a short name such as `GIT~1`) is refused
    /// `path-alias` — base's check finds it (its own test); the probe stands one in here.
    #[test]
    fn a_target_named_by_another_spelling_is_refused_path_alias() {
        let w = skill_world();
        *lock(&w.disk.within_as) = Some(Containment::Alias(w.canon("skills/review/a.txt")));
        let (class, reason) = refused(w.svc.skill_member(
            &lp("library/skills/review"),
            &lp("library/skills/review/a.txt"),
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, PATH_ALIAS)
        );
        assert_eq!(
            reason.args,
            json!({ "path": "library/skills/review/a.txt" })
        );
        let (class, reason) = refused(w.svc.read(&lp("library/skills/review/b.md"), true));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, PATH_ALIAS)
        );
    }

    /// Every cursor the listing answers is taken back — one name of only a no-break space too.
    #[test]
    fn every_cursor_a_listing_answers_replays() {
        let w = skill_tree();
        w.put("skills/review/\u{a0}", "nbsp");
        w.put("skills/review/\u{a0}x/y.txt", "y");
        let w = w.scanned();
        let all: Vec<String> = rows(
            &w.svc
                .skill_members(&lp("library/skills/review"), None)
                .unwrap(),
        )
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert!(all.contains(&"library/skills/review/\u{a0}".to_owned()));
        let (mut seen, mut cursor, mut cursors) = (Vec::new(), None::<String>, Vec::new());
        loop {
            let page = w.page(cursor.as_deref(), Limits { page: 1, ..LIMITS });
            seen.extend(rows(&page).into_iter().map(str::to_owned));
            match page.cursor {
                Some(next) => {
                    cursors.push(next.clone());
                    cursor = Some(next);
                }
                None => break,
            }
            assert!(cursors.len() < 20, "the pages end");
        }
        assert!(cursors.contains(&"\u{a0}".to_owned()), "{cursors:?}");
        assert_eq!(seen, all);
    }

    /// Siblings removed and added before and after the cursor between two pages: the next page starts right after
    /// the cursor, and every entry that stayed is answered once.
    #[test]
    fn siblings_changed_between_pages_never_repeat_or_skip_an_entry_that_stayed() {
        let w = skill_world();
        let limits = Limits { page: 3, ..LIMITS };
        let first = w.page(None, limits);
        assert_eq!(
            rows(&first),
            [
                "library/skills/review/SKILL.md",
                "library/skills/review/a.txt",
                "library/skills/review/b.md"
            ]
        );
        fs::remove_file(w.lib("skills/review/a.txt")).unwrap();
        w.put("skills/review/a2.txt", "before the cursor");
        fs::remove_file(w.lib("skills/review/g.py")).unwrap();
        w.put("skills/review/h.py", "after the cursor");
        let (mut rest, mut cursor) = (Vec::new(), first.cursor);
        while let Some(at) = cursor {
            let page = w.page(Some(&at), limits);
            rest.extend(rows(&page).into_iter().map(str::to_owned));
            cursor = page.cursor;
        }
        assert_eq!(
            rest,
            [
                "library/skills/review/c/d.txt",
                "library/skills/review/c/e/f.txt",
                "library/skills/review/h.py"
            ]
        );
    }

    /// `library.read --text` refuses an item whose folder became a link after the scan, and one whose file became a
    /// folder.
    #[test]
    fn a_text_read_refuses_a_path_through_a_link_and_a_file_that_became_a_folder() {
        let w = World::new();
        w.put("rules/a.md", "A");
        w.put("b.md", "B");
        let w = w.scanned();
        fs::remove_dir_all(w.lib("rules")).unwrap();
        w.link("rules", "outside");
        let (class, reason) = refused(w.svc.read(&lp("library/rules/a.md"), true));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, PATH_THROUGH_LINK)
        );
        fs::remove_file(w.lib("b.md")).unwrap();
        fs::create_dir(w.lib("b.md")).unwrap();
        let (class, reason) = refused(w.svc.read(&lp("library/b.md"), true));
        assert_eq!(
            (class, reason.code.as_str()),
            (RefusalClass::InvalidArgument, WRONG_KIND)
        );
    }

    /// A built-in reads its file in the built-in folder: `open` names the built-in mount, the file's path in it and
    /// its canonical path there; a built-in preset that does not parse answers its problem.
    #[test]
    fn a_built_in_reads_its_file_inside_the_built_in_folder() {
        let preset = "kind: preset\nversion: 1\ndescription: built in\n";
        let w = World::with_builtin(&[
            ("presets/default.yaml", preset),
            ("instructions/priming.md", "Prime.\n"),
        ]);
        let folder = fs::canonicalize(w.base.join("builtin")).unwrap();
        for (path, rel, text) in [
            (
                "built-in/presets/default.yaml",
                "presets/default.yaml",
                preset,
            ),
            (
                "built-in/instructions/priming.md",
                "instructions/priming.md",
                "Prime.\n",
            ),
        ] {
            let read = w.read(path);
            assert_eq!(read.text.text.as_deref(), Some(text), "{path}");
            assert_eq!(read.text.problem, None, "{path}");
            assert_eq!(read.open.mount, "built-in", "{path}");
            assert_eq!(read.open.rel, rel, "{path}");
            assert_eq!(read.open.mount_root, w.base.join("builtin"), "{path}");
            assert_eq!(
                read.open.target,
                MountPath::parse(rel).unwrap().to_path(&folder),
                "{path}"
            );
        }
        let broken = World::with_builtin(&[
            (
                "presets/default.yaml",
                "kind: preset\nversion: 1\ninstructions: [a\n",
            ),
            ("instructions/priming.md", "Prime.\n"),
        ]);
        let problem = broken
            .read("built-in/presets/default.yaml")
            .text
            .problem
            .expect("the preset does not parse");
        assert_eq!(problem.code, "yaml-syntax");
        assert!(problem.line.is_some());
    }
    // ── Review round 2 (ADR-0492) ──

    /// [`StdFolderOps`] whose exact canonicalize waits until `release` — a mount folder on a share that stopped
    /// answering.
    #[derive(Default)]
    struct StalledRoot {
        released: Mutex<bool>,
        wake: std::sync::Condvar,
    }

    impl StalledRoot {
        fn release(&self) {
            *lock(&self.released) = true;
            self.wake.notify_all();
        }
    }

    impl FolderOps for StalledRoot {
        fn stat(&self, p: &Path) -> FolderStatus {
            StdFolderOps.stat(p)
        }
        fn list(&self, p: &Path, cap: usize) -> Result<FolderListing, FolderStatus> {
            StdFolderOps.list(p, cap)
        }
        fn canonical(&self, p: &Path) -> io::Result<PathBuf> {
            StdFolderOps.canonical(p)
        }
        fn canonical_exact(&self, p: &Path) -> io::Result<PathBuf> {
            let mut released = lock(&self.released);
            while !*released {
                released = self
                    .wake
                    .wait(released)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            StdFolderOps.canonical_exact(p)
        }
        fn identity(&self, p: &Path) -> io::Result<engram_dashboard_platform::fs::FileIdentity> {
            StdFolderOps.identity(p)
        }
        fn read(&self, p: &Path, cap: u64) -> io::Result<String> {
            StdFolderOps.read(p, cap)
        }
    }

    /// The mount folder's canonicalize runs on the bounded folder IO: one that does not answer refuses
    /// `library-read-failed` after the read limit instead of holding the caller (ADR-0492 decision 2).
    #[test]
    fn a_mount_folder_whose_canonicalize_does_not_answer_refuses_after_the_bounded_wait() {
        let stalled = Arc::new(StalledRoot::default());
        let w = World::with_ops(
            Arc::clone(&stalled) as Arc<dyn FolderOps>,
            Duration::from_millis(200),
        );
        w.put("a.md", "A");
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        let w = w.scanned();
        w.disk.take_calls();
        let read = w.svc.read(&lp("library/a.md"), true);
        let members = w.svc.skill_members(&lp("library/skills/review"), None);
        stalled.release();
        for refused_ in [refused(read), refused(members)] {
            let (class, reason) = refused_;
            assert_eq!(
                (class, reason.code.as_str()),
                (
                    RefusalClass::Unavailable,
                    crate::launch::LIBRARY_READ_FAILED
                )
            );
            assert!(
                reason.args["why"]
                    .as_str()
                    .is_some_and(|why| why.contains(TIMEOUT)),
                "{reason:?}"
            );
        }
        assert!(
            !w.disk
                .take_calls()
                .iter()
                .any(|(call, _, _)| *call == "resolve_within"),
            "nothing below the mount folder is touched"
        );
    }

    /// A continuation below folders that hold more than 2,000 entries between them, at the production limits, lists
    /// them all again within the budget and fills a page.
    #[test]
    fn a_deep_continuation_below_ancestors_holding_more_than_two_thousand_entries_fills_a_page() {
        let w = World::new();
        w.put("skills/review/SKILL.md", "---\nname: review\n---\n");
        for (folder, files) in [("", 449), ("a/", 450), ("a/a/", 450), ("a/a/a/", 450)] {
            for i in 0..files {
                w.put(&format!("skills/review/{folder}f{i:03}.txt"), "");
            }
        }
        for i in 0..300 {
            w.put(&format!("skills/review/a/a/a/a/g{i:03}.txt"), "");
        }
        let w = w.scanned();
        w.disk.take_listed();
        let page = w
            .svc
            .skill_members(&lp("library/skills/review"), Some("a/a/a/a/g000.txt"))
            .unwrap();
        let listed = w.disk.take_listed();
        assert_eq!(
            listed,
            4 * 451 + 300,
            "every folder on the cursor's way, listed again"
        );
        assert!(listed > 2_000 && listed <= SKILL_ENTRY_BUDGET + 1);
        assert_eq!(page.rows.len(), SKILL_PAGE_CAP);
        assert_eq!(
            page.rows[0].path.as_str(),
            "library/skills/review/a/a/a/a/g001.txt"
        );
        assert_eq!(page.cursor.as_deref(), Some("a/a/a/a/g200.txt"));
    }

    /// The folders on a cursor's way at their worst fit the budget with room for a new entry — so a continuation always
    /// moves on.
    #[test]
    fn the_entry_budget_holds_the_worst_case_of_the_folders_on_a_cursors_way() {
        let worst = (SKILL_DEPTH_CAP + 1) * (SKILL_FOLDER_CAP + 1);
        assert_eq!((worst, SKILL_ENTRY_BUDGET), (8_517, 10_000));
        assert!(worst + SKILL_FOLDER_CAP + 1 <= SKILL_ENTRY_BUDGET);
    }

    /// A listing that fails part way keeps the charge of the entries it took.
    #[test]
    fn a_listing_that_fails_part_way_keeps_its_charge() {
        let w = skill_world();
        lock(&w.disk.unlistable).push(w.canon("skills/review/c"));
        w.disk.take_listed();
        let page = w.page(
            None,
            Limits {
                budget: 7,
                ..LIMITS
            },
        );
        // The skill folder's six entries, then two taken from `c` before it failed: the budget is spent at `g.py`.
        assert_eq!(w.disk.take_listed(), 6 + 2);
        assert_eq!(page.unlisted, vec![lp("library/skills/review/c")]);
        assert_eq!(
            rows(&page),
            [
                "library/skills/review/SKILL.md",
                "library/skills/review/a.txt",
                "library/skills/review/b.md"
            ]
        );
        assert_eq!(page.cursor.as_deref(), Some("c"));
    }

    /// A file longer than the read cap whose checked bytes are clean answers text, marked `checked_to_cap` — a NUL
    /// past the cap is not seen.
    #[test]
    fn a_file_past_the_read_cap_with_clean_checked_bytes_answers_text_checked_to_cap() {
        // A skill member: the scan leaves a file past the read cap out of the catalog.
        let w = skill_tree();
        let cap = usize::try_from(LIBRARY_READ_CAP).unwrap();
        w.put(
            "skills/review/big.txt",
            [vec![b'a'; cap + 10], b"\0".to_vec()].concat(),
        );
        let w = w.scanned();
        let member = |name: &str| {
            w.svc
                .skill_member(
                    &lp("library/skills/review"),
                    &lp(&format!("library/skills/review/{name}")),
                )
                .unwrap()
                .0
        };
        let big = member("big.txt");
        assert_eq!(big.text.as_deref().map(str::len), Some(TEXT_CAP));
        assert!(big.checked_to_cap && big.truncated);
        assert_eq!(big.size, LIBRARY_READ_CAP + 11);
        assert!(!member("a.txt").checked_to_cap);
    }

    /// A character left open is non-text at the file's real end, which the read sees — not decided by the size taken
    /// at open (here a larger one, as of a file that shrank).
    #[test]
    fn a_character_left_open_at_the_files_real_end_is_non_text_whatever_size_the_open_took() {
        let w = World::new();
        w.put("open.md", b"abc\xc3");
        let w = w.scanned();
        *lock(&w.disk.size_as) = Some(1_000);
        assert_eq!(w.read("library/open.md").text.text, None);
    }

    /// The read stops once the bytes are found non-text: only the size is answered.
    #[test]
    fn a_read_stops_once_the_bytes_are_found_non_text() {
        let w = World::new();
        w.put(
            "zero.md",
            [b"\0".to_vec(), vec![b'a'; 4 * TEXT_CAP]].concat(),
        );
        let w = w.scanned();
        *lock(&w.disk.chunks) = 0;
        let read = w.read("library/zero.md");
        assert_eq!(read.text.text, None);
        assert_eq!(read.text.size, 4 * TEXT_CAP as u64 + 1);
        assert_eq!(*lock(&w.disk.chunks), 1);
    }
}

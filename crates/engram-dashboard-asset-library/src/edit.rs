//! Preset views and edits: the `preset.get` view, the preset edits (`add` · `remove` · `reorder` · `setHarness` ·
//! `save`), the draft check (`check`) and the folder preview (`previewFolder`) — inherent [`LibraryService`] methods
//! answering crate-local types.
//!
//! The rules stand at the head of the file whose code they govern, all in `edit/`: `write.rs` (one edit, one change — the
//! order of its checks — and the refusals every edit can answer), `view.rs` (views read no preset file), `changes.rs` (the
//! edits), `draft.rs` (a draft made into lists, for `save` and `check`), `check.rs`, `candidates.rs` (the verdicts `check`
//! gives beside the draft) and `folder_preview.rs` (a folder path judged, for `add` and `previewFolder`).
// ADR-0338
// ADR-0341
// ADR-0400

mod candidates;
mod changes;
mod check;
mod draft;
mod folder_preview;
mod view;
mod write;

use std::collections::HashSet;
use std::io;
use std::path::Path;

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_agent::library_commands::TAG_KEY_RENAMED;
use engram_dashboard_platform::fs::{normalize_folder, path_key, PathKey};
use serde_json::json;

pub use self::candidates::{CandidateVerdict, CheckCandidates};
pub use self::changes::{AddEntries, PartialEdit, RemoveEntries};
pub use self::check::CheckAnswer;
pub(crate) use self::draft::Draft;
pub use self::draft::PresetDraft;
pub use self::folder_preview::{FolderPreview, FolderRefusal, PreviewLoad};
pub use self::view::{PresetRow, PresetView};
use crate::backends::known_id;
use crate::catalog::{key, Catalog, ItemContent, ItemKind};
use crate::folder::FolderStatus;
use crate::format::read::{
    HARNESS_TAG_NOT_ALLOWED, HARNESS_TAG_UNKNOWN, ITEM_PATH_INVALID, WRONG_KIND,
};
use crate::format::{FolderItem, ListName, PresetDoc, PresetLists, Sniff};
use crate::gate::NOT_FOUND;
use crate::launch::LIBRARY_READ_FAILED;
use crate::path::{AssetRef, FolderRef, ItemOrigin, LibPath, PresetItem};
use crate::resolve::{ref_key, Looked, Lookup, Resolution, PRESET_CYCLE};
use crate::{LibraryRefusal, LibraryService, RefusalClass};

/// The code of a `baseRev` that is not the `rev` of the bytes read inside the change, or of a file whose bytes changed
/// between that read and the write (`args` = `{rev}`, the current one — `null` for a file that no longer passes its
/// admission or cannot be read again).
// ADR-0378
pub const REV_MISMATCH: &str = "rev-mismatch";

/// The code of an edit whose file write failed; the file is as it was (`args` = `{path, why}`).
pub const LIBRARY_WRITE_FAILED: &str = "library-write-failed";

/// The code of a save refused whole for its mismatches (`args` = `{items: [{list, path, code}]}`).
// ADR-0338
pub const PRESET_SAVE_REFUSED: &str = "preset-save-refused";

/// The mismatch of one target listed twice in one list, whatever its tags, or of two folders equal after
/// normalization.
// ADR-0339
pub const ITEM_DUPLICATE: &str = "item-duplicate";

/// The code of a folder `add` refused whole (`args` = `{folders: [{path, code, why?}]}` — each bad path as given).
// ADR-0341
pub const PRESET_FOLDERS_REFUSED: &str = "preset-folders-refused";

/// The skip reason of an item or folder already in the list (`args` = `{path}`).
pub const ALREADY_PRESENT: &str = "already-present";

/// The code of a folder preview whose bounded listing gave no answer for the folder it was asked — a broken invariant
/// of `BoundedIo::list_all` (it answers every path it is asked), answered as an error rather than a panic (`args` =
/// `{path}`).
// ADR-0293
pub const FOLDER_LISTING_UNANSWERED: &str = "folder-listing-unanswered";

/// The code of a `reorder` whose order is not a permutation of the section as `preset.get` shows it (`args` =
/// `{expected}` — that section).
pub const REORDER_ORDER_MISMATCH: &str = "reorder-order-mismatch";

/// The five item lists, in file order.
pub(crate) const ITEM_LISTS: [ListName; 5] = [
    ListName::Presets,
    ListName::Instructions,
    ListName::Skills,
    ListName::Hooks,
    ListName::Settings,
];

/// One item an edit names: a reference spelling (a library path) and its backend tag (`None` = common).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewItem {
    pub path: String,
    pub backend: Option<String>,
}

/// One folder entry of a [`PresetView`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresetFolder {
    /// The normalized path; a relative entry (a line problem) as the file spells it.
    pub path: String,
    /// Its line in the file; `None` = a folder of a `check` draft.
    pub line: Option<u32>,
    /// The bounded stat's answer; `None` = not stat'ed (a relative entry, or the resolution was block ④).
    pub status: Option<FolderStatus>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Skipped {
    /// As given.
    pub item: String,
    pub reason: Reason,
}

impl LibraryService {
    /// The registry's own spelling of a known backend word.
    fn canonical_word(&self, word: &str) -> String {
        known_id(&*self.values.backends, word).unwrap_or_else(|| word.to_owned())
    }

    /// Why `target` (tagged `backend`) cannot be listed in `list` of library preset `own` — an unallowed or unknown tag,
    /// an item of another kind, a preset that reaches `own` (or is `own`); `None` = it fits. A
    /// target the lookup does not hold fits (a missing line is legal content).
    fn mismatch(
        &self,
        lookup: &dyn Lookup,
        catalog: &Catalog,
        own: &LibPath,
        list: ListName,
        target: &AssetRef,
        backend: Option<&str>,
    ) -> Option<&'static str> {
        if let Some(word) = backend {
            if !list.takes_tags() {
                return Some(HARNESS_TAG_NOT_ALLOWED);
            }
            if !self.values.backends.knows(word) {
                return Some(HARNESS_TAG_UNKNOWN);
            }
        }
        if let Looked::Present(view) = lookup.item(target) {
            if list_of(view.kind) != Some(list) {
                return Some(WRONG_KIND);
            }
        }
        if list == ListName::Presets && closes_cycle(catalog, own, target) {
            return Some(PRESET_CYCLE);
        }
        None
    }
}

/// The identity a folder entry is matched and deduplicated by: the key of its normalized path, or — a relative entry,
/// which does not normalize — its spelling.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum FolderId {
    Key(PathKey),
    Raw(String),
}

/// `raw` as a folder row shows it and its identity.
fn folder_id(raw: &str) -> (String, FolderId) {
    match normalize_folder(Path::new(raw)) {
        Ok(path) => (
            path.to_string_lossy().into_owned(),
            FolderId::Key(path_key(&path)),
        ),
        Err(_) => (raw.to_owned(), FolderId::Raw(raw.to_owned())),
    }
}

/// The own folder rows of `doc` — normalized and deduplicated, first place kept — with each row's key (`None` = a
/// relative entry); a line of 0 (a `check` draft folder) is none.
fn own_folders(doc: &PresetDoc) -> (Vec<PresetFolder>, Vec<Option<PathKey>>) {
    let mut seen = HashSet::new();
    let (mut folders, mut keys) = (Vec::new(), Vec::new());
    for entry in &doc.folders {
        let (shown, id) = folder_id_of(entry);
        if seen.insert(id) {
            keys.push(entry.normalized.as_ref().ok().map(|path| path_key(path)));
            folders.push(PresetFolder {
                path: shown,
                line: (entry.line > 0).then_some(entry.line),
                status: None,
            });
        }
    }
    (folders, keys)
}

/// Each folder row (with its key in `keys`) takes the status `resolution` stat'ed for that key.
fn attach_statuses(
    folders: &mut [PresetFolder],
    keys: &[Option<PathKey>],
    resolution: &Resolution,
) {
    for (folder, folder_key) in folders.iter_mut().zip(keys) {
        folder.status = folder_key.as_ref().and_then(|folder_key| {
            resolution
                .folders
                .iter()
                .find(|resolved| resolved.key == *folder_key)
                .and_then(|resolved| resolved.status.clone())
        });
    }
}

fn folder_id_of(entry: &FolderRef) -> (String, FolderId) {
    match &entry.normalized {
        Ok(path) => (
            path.to_string_lossy().into_owned(),
            FolderId::Key(path_key(path)),
        ),
        Err(_) => (entry.raw.clone(), FolderId::Raw(entry.raw.clone())),
    }
}

/// Whether the entry of `list` read at `origin` still carries the tag under its old key `backend` — the reader's
/// [`TAG_KEY_RENAMED`] line problem (ADR-0448).
fn old_tag_key(doc: &PresetDoc, list: ListName, origin: ItemOrigin) -> bool {
    doc.line_problems.iter().any(|problem| {
        problem.code == TAG_KEY_RENAMED
            && problem.args["list"] == list.key()
            && problem.args["index"] == origin.index
    })
}

/// The lists of `doc` as read — what every edit starts from: every modeled item with its origin, every folder entry
/// in its original spelling, nothing dropped.
pub(crate) fn as_read(doc: &PresetDoc) -> PresetLists {
    PresetLists {
        presets: doc.presets.clone(),
        instructions: doc.instructions.clone(),
        skills: doc.skills.clone(),
        hooks: doc.hooks.clone(),
        settings: doc.settings.clone(),
        folders: doc
            .folders
            .iter()
            .map(|folder| FolderItem {
                path: folder.raw.clone(),
                origin: folder.origin,
            })
            .collect(),
        unmodeled_at_index: Vec::new(),
        drop_old_tag_key: Vec::new(),
    }
}

pub(crate) fn doc_list(doc: &PresetDoc, list: ListName) -> &[PresetItem] {
    match list {
        ListName::Presets => &doc.presets,
        ListName::Instructions => &doc.instructions,
        ListName::Skills => &doc.skills,
        ListName::Hooks => &doc.hooks,
        ListName::Settings => &doc.settings,
        ListName::Folders => &[],
    }
}

fn lists_ref(lists: &PresetLists, list: ListName) -> &[PresetItem] {
    match list {
        ListName::Presets => &lists.presets,
        ListName::Instructions => &lists.instructions,
        ListName::Skills => &lists.skills,
        ListName::Hooks => &lists.hooks,
        ListName::Settings => &lists.settings,
        ListName::Folders => &[],
    }
}

/// The item list `list` of `lists` — one of [`ITEM_LISTS`].
pub(crate) fn list_mut(lists: &mut PresetLists, list: ListName) -> &mut Vec<PresetItem> {
    match list {
        ListName::Presets => &mut lists.presets,
        ListName::Instructions => &mut lists.instructions,
        ListName::Skills => &mut lists.skills,
        ListName::Hooks => &mut lists.hooks,
        ListName::Settings => &mut lists.settings,
        ListName::Folders => unreachable!("the folders list holds no items"),
    }
}

/// The list an item of `kind` goes into; a broken file goes where its claimed kind goes. `None` = it can be listed
/// nowhere (a `SKILL.md`, a `hooks.json`, or a broken file with no known kind).
pub(crate) fn list_of(kind: &ItemKind) -> Option<ListName> {
    match kind {
        ItemKind::Preset
        | ItemKind::Broken {
            claimed: Some(Sniff::Preset),
        } => Some(ListName::Presets),
        ItemKind::Settings
        | ItemKind::Broken {
            claimed: Some(Sniff::Settings),
        } => Some(ListName::Settings),
        ItemKind::Instruction => Some(ListName::Instructions),
        ItemKind::Skill => Some(ListName::Skills),
        ItemKind::Hook => Some(ListName::Hooks),
        ItemKind::SkillFile | ItemKind::HookFile | ItemKind::Broken { .. } => None,
    }
}

/// Whether listing `target` in `own`'s `presets` closes a cycle: it is `own`, or it reaches `own` through nested
/// `presets` lists in the catalog — the only lists resolution expands (a preset listed under another list is a
/// `wrong-kind` row there, not an expansion). Own's own lists are never walked: the walk ends where it reaches `own`.
pub(crate) fn closes_cycle(catalog: &Catalog, own: &LibPath, target: &AssetRef) -> bool {
    let AssetRef::Library(target) = target;
    let own = key(own);
    let mut visited = HashSet::new();
    let mut stack = vec![key(target)];
    while let Some(at) = stack.pop() {
        if at == own {
            return true;
        }
        if !visited.insert(at.clone()) {
            continue;
        }
        if let Some(ItemContent::Preset { doc, .. }) = catalog.get(&at).map(|item| &item.content) {
            stack.extend(doc.presets.iter().map(|item| ref_key(&item.target)));
        }
    }
    false
}

/// A reference spelling, or why not: `item-path-invalid` (`args` = `{path, why}`).
pub(crate) fn parse_ref(text: &str) -> Result<AssetRef, Reason> {
    AssetRef::parse(text).map_err(|why| Reason {
        code: ITEM_PATH_INVALID.to_owned(),
        args: json!({ "path": escape_controls(text), "why": why.to_string() }),
        line: None,
    })
}

/// A library path spelling a write may target, or `InvalidArgument` · `item-path-invalid` (`args` = `{path, why}`). A
/// mount's top passes, and the caller refuses it (ADR-0400 decision 5).
pub(crate) fn lib_path(text: &str) -> Result<LibPath, LibraryRefusal> {
    match parse_ref(text) {
        Ok(AssetRef::Library(path)) => Ok(path),
        Err(reason) => Err(invalid(reason)),
    }
}

/// A library path spelling a read may name, or `InvalidArgument` · `item-path-invalid`
/// (`args` = `{path, why}`; the old built-in spelling `engram:/…` with its clue).
// ADR-0400 decision 20
pub(crate) fn read_path(text: &str) -> Result<LibPath, LibraryRefusal> {
    LibPath::parse(text).map_err(|why| {
        // A spelling `LibPath` refuses is no reference either; `AssetRef` names the old built-in spelling.
        let why = AssetRef::parse(text).err().unwrap_or(why);
        invalid(Reason {
            code: ITEM_PATH_INVALID.to_owned(),
            args: json!({ "path": escape_controls(text), "why": why.to_string() }),
            line: None,
        })
    })
}

/// A skip with `code`: `args` = `{path, harness}` for a tag code (given a tag), else `{path}`.
pub(crate) fn skip(item: &str, code: &str, backend: Option<&str>) -> Skipped {
    let args = match (code, backend) {
        (HARNESS_TAG_NOT_ALLOWED | HARNESS_TAG_UNKNOWN, Some(word)) => {
            json!({ "path": escape_controls(item), "harness": escape_controls(word) })
        }
        _ => json!({ "path": escape_controls(item) }),
    };
    Skipped {
        item: item.to_owned(),
        reason: Reason {
            code: code.to_owned(),
            args,
            line: None,
        },
    }
}

fn invalid(reason: Reason) -> LibraryRefusal {
    LibraryRefusal::Refused {
        class: RefusalClass::InvalidArgument,
        reason,
    }
}

pub(crate) fn dot_or_temp(path: &LibPath) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::InvalidArgument,
        ITEM_PATH_INVALID,
        json!({ "path": path.as_str(), "why": "a dot or temp name" }),
    )
}

pub(crate) fn not_found(path: &str) -> LibraryRefusal {
    LibraryRefusal::new(RefusalClass::NotFound, NOT_FOUND, json!({ "path": path }))
}

/// A read that failed (inside an edit, or a detail read — `detail.rs`): the file or a parent missing is `not-found`,
/// anything else `library-read-failed`.
pub(crate) fn read_refused(path: &LibPath, e: &io::Error) -> LibraryRefusal {
    match e.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => not_found(path.as_str()),
        _ => LibraryRefusal::new(
            RefusalClass::Unavailable,
            LIBRARY_READ_FAILED,
            json!({ "path": path.as_str(), "why": e.to_string() }),
        ),
    }
}

#[cfg(test)]
mod tests;

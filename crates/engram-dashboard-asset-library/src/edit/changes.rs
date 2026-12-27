//! The preset edits: `add` · `remove` · `reorder` · `setHarness` · `save`. The change each runs in, the order of its checks
//! (the folders an `add` names stat'ed before it) and the refusals every edit can answer = `write.rs`, the answer view =
//! `view.rs`, what a `save` makes of its draft = `draft.rs`, the verdict on a folder an `add` names = `folder_preview.rs`,
//! why an item cannot be listed = `mismatch` in `edit.rs`.
// ADR-0338
// ADR-0341
// ADR-0378

use std::collections::{HashMap, HashSet};

use engram_dashboard_agent::launch::escape_controls;
use engram_dashboard_platform::fs::path_key;
use serde_json::{json, Value};

use super::draft::{PresetDraft, SaveMismatch};
use super::folder_preview::{FolderRefusal, FolderVerdict};
use super::view::PresetView;
use super::write::Edit;
use super::{
    as_read, doc_list, folder_id, folder_id_of, invalid, list_mut, list_of, old_tag_key, parse_ref,
    skip, FolderId, NewItem, Skipped, ALREADY_PRESENT, ITEM_LISTS, PRESET_FOLDERS_REFUSED,
    PRESET_SAVE_REFUSED, REORDER_ORDER_MISMATCH,
};
use crate::backends::known_id;
use crate::format::read::{HARNESS_TAG_NOT_ALLOWED, HARNESS_TAG_UNKNOWN, WRONG_KIND};
use crate::format::{FolderItem, ListName, PresetDoc, PresetLists};
use crate::gate::NOT_FOUND;
use crate::path::{AssetRef, LibPath, PresetItem};
use crate::resolve::{ref_key, CatalogLookup, Looked, Lookup, RefKey};
use crate::{LibraryRefusal, LibraryService, RefusalClass};

/// What an `add` adds — items or folders, never both in one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddEntries {
    /// Each goes into the list of its kind in the catalog.
    Items(Vec<NewItem>),
    /// Absolute folder paths, as given.
    Folders(Vec<String>),
}

/// What a `remove` removes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoveEntries {
    /// Reference spellings, matched by catalog key in every list.
    Items(Vec<String>),
    /// Folder paths, matched by the key of the normalized path (a relative entry by its spelling).
    Folders(Vec<String>),
}

/// A partial edit's answer (`add` items · `setHarness`): what was applied, what was skipped and why, and the view
/// after the edit. A folder `add` lists the normalized paths.
#[derive(Clone, Debug, PartialEq)]
pub struct PartialEdit {
    pub applied: Vec<String>,
    pub skipped: Vec<Skipped>,
    pub view: PresetView,
}

impl LibraryService {
    /// Adds items or folders to `preset` (partial apply): an item goes into the list of its kind in the catalog,
    /// right after the `after` anchor of that list in call order (no anchor in that list = at its end); a folder is
    /// stored normalized, after the `after` folder (any spelling). Items are skipped with a reason — not a reference
    /// (`item-path-invalid`), not in the catalog (`not-found`), in no list of its kind (`wrong-kind`), an unknown or
    /// unallowed tag, a preset of the built-in mount in the `presets` of a preset outside it,
    /// a preset that would close a cycle, or already listed ([`ALREADY_PRESENT`], by key regardless of tag). Folders
    /// are stat'ed before the change; inside it a folder already listed (by normalized key) is skipped, and then any
    /// other relative, cmd-unsafe, missing, not-a-folder, unreadable or timed-out path refuses the whole call
    /// `InvalidArgument` · [`PRESET_FOLDERS_REFUSED`] naming each bad one. Plus the refusals every edit can answer
    /// (header of `write.rs`).
    pub fn preset_add(
        &self,
        preset: &LibPath,
        entries: &AddEntries,
        after: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PartialEdit, LibraryRefusal> {
        let ((applied, skipped), pending) = match entries {
            AddEntries::Items(items) => self.edit(preset, root_generation, None, |edit| {
                Ok(self.add_items(edit, preset, items, after))
            })?,
            AddEntries::Folders(folders) => {
                self.refuse_unadmitted_target(preset)?;
                self.first_scan_join()
                    .map_err(LibraryRefusal::unavailable)?;
                // ADR-0341: the stats run here, outside every lock; the verdicts are judged inside the change.
                let verdicts = self.folder_verdicts(&self.io.begin_read(), folders);
                self.edit(preset, root_generation, None, |edit| {
                    add_folders(edit.doc, folders, &verdicts, after)
                })?
            }
        };
        Ok(PartialEdit {
            applied,
            skipped,
            view: self.settle(pending),
        })
    }

    /// Removes items (every modeled entry with the same key, in every list — an entry the reader could not model stays)
    /// or folders (every spelling of the folder) from
    /// `preset`. Idempotent and not edition-checked: removing what is not there writes nothing. A spelling that is not
    /// a reference refuses `InvalidArgument` · `item-path-invalid` before the change. Plus the refusals every edit can
    /// answer (header of `write.rs`).
    pub fn preset_remove(
        &self,
        preset: &LibPath,
        entries: &RemoveEntries,
        root_generation: Option<u64>,
    ) -> Result<PresetView, LibraryRefusal> {
        let ((), pending) = match entries {
            RemoveEntries::Items(items) => {
                let keys: HashSet<RefKey> = items
                    .iter()
                    .map(|item| parse_ref(item).map(|target| ref_key(&target)))
                    .collect::<Result<_, _>>()
                    .map_err(invalid)?;
                self.edit(preset, root_generation, None, |edit| {
                    let mut lists = as_read(edit.doc);
                    for list in ITEM_LISTS {
                        list_mut(&mut lists, list)
                            .retain(|item| !keys.contains(&ref_key(&item.target)));
                    }
                    Ok((lists, ()))
                })?
            }
            RemoveEntries::Folders(folders) => {
                let ids: HashSet<FolderId> = folders.iter().map(|raw| folder_id(raw).1).collect();
                self.edit(preset, root_generation, None, |edit| {
                    let mut lists = as_read(edit.doc);
                    lists
                        .folders
                        .retain(|entry| !ids.contains(&folder_id(&entry.path).1));
                    Ok((lists, ()))
                })?
            }
        };
        Ok(self.settle(pending))
    }

    /// Reorders one section of `preset` to `order`, which must be a permutation of the section as `preset.get` shows it
    /// (items by key, a duplicate counted as often as listed; folders normalized and deduplicated) — else
    /// `InvalidArgument` · [`REORDER_ORDER_MISMATCH`]. A `base_rev` other than the `rev` of the bytes read inside the
    /// change refuses `Conflict` · [`REV_MISMATCH`]. The folders section is written normalized and deduplicated. Plus
    /// the refusals every edit can answer (header of `write.rs`).
    ///
    /// [`REV_MISMATCH`]: super::REV_MISMATCH
    pub fn preset_reorder(
        &self,
        preset: &LibPath,
        section: ListName,
        order: &[String],
        base_rev: &str,
        root_generation: Option<u64>,
    ) -> Result<PresetView, LibraryRefusal> {
        let ((), pending) = self.edit(preset, root_generation, Some(base_rev), |edit| {
            let mut lists = as_read(edit.doc);
            match section {
                ListName::Folders => lists.folders = reorder_folders(edit.doc, order)?,
                list => {
                    let current = list_mut(&mut lists, list);
                    *current = reorder_items(current, order)?;
                }
            }
            Ok((lists, ()))
        })?;
        Ok(self.settle(pending))
    }

    /// Sets the backend tag of each item in `preset` (`None` = common), every entry with the item's key in
    /// `instructions`, `skills` and `hooks` (partial apply): an item the preset does not list is skipped `not-found`,
    /// one only in `presets` / `settings` `harness-tag-not-allowed`, a spelling that is not a reference `item-path-invalid`. A
    /// harness id the registry does not know refuses the whole call `InvalidArgument` · `harness-tag-unknown` before
    /// the change. A tag that is already set writes nothing, unless the entry still carries the old key `backend`: the
    /// call drops it (ADR-0448). Plus the refusals every edit can answer (header of `write.rs`).
    pub fn preset_set_backend(
        &self,
        preset: &LibPath,
        items: &[String],
        backend: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PartialEdit, LibraryRefusal> {
        let word = match backend {
            None => None,
            Some(word) => Some(known_id(&*self.values.backends, word).ok_or_else(|| {
                LibraryRefusal::new(
                    RefusalClass::InvalidArgument,
                    HARNESS_TAG_UNKNOWN,
                    json!({ "harness": escape_controls(word) }),
                )
            })?),
        };
        let ((applied, skipped), pending) = self.edit(preset, root_generation, None, |edit| {
            Ok(set_backend(edit.doc, items, word.as_deref()))
        })?;
        Ok(PartialEdit {
            applied,
            skipped,
            view: self.settle(pending),
        })
    }

    /// Replaces each list of `preset` the draft carries with the draft's, all or nothing: any mismatch refuses the whole
    /// save `InvalidArgument` · [`PRESET_SAVE_REFUSED`] listing every one — not a reference, an unknown or unallowed tag,
    /// a preset of the built-in mount in the `presets` of a preset outside it, one target twice in a list
    /// ([`ITEM_DUPLICATE`]), an item of another kind, a preset that would close a cycle, a relative folder, two folders equal after normalization. A missing item or folder and a
    /// cmd-unsafe folder are legal. A list the draft omits stays as it is; in a list it carries, each entry the reader
    /// could not model stays at its original index, the draft's entries fill the other places, and one past the new end
    /// goes to the end (ADR-0523). A kept item keeps its entry (its other keys survive a respelling; a leftover old tag key
    /// `backend` goes only when the draft tags the entry, ADR-0448); folders are stored
    /// normalized; keys outside the lists are never touched. A `base_rev` other than the `rev` of the bytes read inside
    /// the change refuses `Conflict` · [`REV_MISMATCH`]. Plus the refusals every edit can answer (header of `write.rs`).
    ///
    /// [`ITEM_DUPLICATE`]: super::ITEM_DUPLICATE
    /// [`REV_MISMATCH`]: super::REV_MISMATCH
    pub fn preset_save(
        &self,
        preset: &LibPath,
        draft: &PresetDraft,
        base_rev: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetView, LibraryRefusal> {
        let ((), pending) = self.edit(preset, root_generation, base_rev, |edit| {
            let lookup = CatalogLookup {
                catalog: edit.catalog,
                mounts: edit.mounts,
            };
            let (lists, refused) = self.draft_lists(draft, Some(edit.doc), preset, &lookup);
            if !refused.is_empty() {
                let items: Vec<Value> = refused.iter().map(mismatch_json).collect();
                return Err(LibraryRefusal::new(
                    RefusalClass::InvalidArgument,
                    PRESET_SAVE_REFUSED,
                    json!({ "items": items }),
                ));
            }
            Ok((lists, ()))
        })?;
        Ok(self.settle(pending))
    }

    /// The `add` of items over the file as read: each item judged and placed (see [`LibraryService::preset_add`]).
    fn add_items(
        &self,
        edit: &Edit<'_>,
        preset: &LibPath,
        items: &[NewItem],
        after: Option<&str>,
    ) -> (PresetLists, (Vec<String>, Vec<Skipped>)) {
        let lookup = CatalogLookup {
            catalog: edit.catalog,
            mounts: edit.mounts,
        };
        let anchor = after.and_then(|after| AssetRef::parse(after).ok());
        let mut lists = as_read(edit.doc);
        let mut next: HashMap<ListName, usize> = HashMap::new();
        let (mut applied, mut skipped) = (Vec::new(), Vec::new());
        for item in items {
            let target = match parse_ref(&item.path) {
                Ok(target) => target,
                Err(reason) => {
                    skipped.push(Skipped {
                        item: item.path.clone(),
                        reason,
                    });
                    continue;
                }
            };
            let list = match lookup.item(&target) {
                Looked::Present(view) => match list_of(view.kind) {
                    Some(list) => list,
                    None => {
                        skipped.push(skip(&item.path, WRONG_KIND, None));
                        continue;
                    }
                },
                _ => {
                    skipped.push(skip(&item.path, NOT_FOUND, None));
                    continue;
                }
            };
            let backend = item.backend.as_deref();
            if let Some(code) = self.mismatch(&lookup, edit.catalog, preset, list, &target, backend)
            {
                skipped.push(skip(&item.path, code, backend));
                continue;
            }
            let entries = list_mut(&mut lists, list);
            let target_key = ref_key(&target);
            if entries
                .iter()
                .any(|entry| ref_key(&entry.target) == target_key)
            {
                skipped.push(skip(&item.path, ALREADY_PRESENT, None));
                continue;
            }
            let at = next.get(&list).copied().or_else(|| {
                let anchor = anchor.as_ref().map(ref_key)?;
                let found = entries
                    .iter()
                    .position(|entry| ref_key(&entry.target) == anchor)?;
                Some(found + 1)
            });
            let new = PresetItem {
                target,
                backend: backend.map(|word| self.canonical_word(word)),
                line: 0,
                origin: None,
            };
            match at {
                Some(at) => {
                    entries.insert(at, new);
                    next.insert(list, at + 1);
                }
                None => entries.push(new),
            }
            applied.push(item.path.clone());
        }
        (lists, (applied, skipped))
    }
}

/// One entry of [`PRESET_FOLDERS_REFUSED`]'s `args.folders`.
fn refusal_json(refusal: &FolderRefusal) -> Value {
    let mut entry = json!({ "path": refusal.path, "code": refusal.code });
    if let Some(why) = &refusal.why {
        entry["why"] = json!(why);
    }
    entry
}

/// The folder `add` over the file as read, with each path's verdict judged before the change (`verdicts`, in the
/// order of `raw`): a folder already listed (by its identity) is skipped first; then any other refused verdict refuses
/// the whole call [`PRESET_FOLDERS_REFUSED`] naming each; else each path is added, normalized, after the `after` folder
/// in call order (no anchor = at the end).
fn add_folders(
    doc: &PresetDoc,
    raw: &[String],
    verdicts: &[FolderVerdict],
    after: Option<&str>,
) -> Result<(PresetLists, (Vec<String>, Vec<Skipped>)), LibraryRefusal> {
    let mut lists = as_read(doc);
    let anchor = after.map(|after| folder_id(after).1);
    let mut next: Option<usize> = None;
    let (mut applied, mut skipped, mut refused) = (Vec::new(), Vec::new(), Vec::new());
    for (raw, verdict) in raw.iter().zip(verdicts) {
        let id = match &verdict.normalized {
            Some(path) => FolderId::Key(path_key(path)),
            None => FolderId::Raw(raw.clone()),
        };
        if lists
            .folders
            .iter()
            .any(|entry| folder_id(&entry.path).1 == id)
        {
            skipped.push(skip(raw, ALREADY_PRESENT, None));
            continue;
        }
        let path = match &verdict.judged {
            Ok(path) => path,
            Err(refusal) => {
                refused.push(refusal_json(refusal));
                continue;
            }
        };
        let at = next.or_else(|| {
            let anchor = anchor.as_ref()?;
            let found = lists
                .folders
                .iter()
                .position(|entry| folder_id(&entry.path).1 == *anchor)?;
            Some(found + 1)
        });
        let shown = path.to_string_lossy().into_owned();
        let new = FolderItem {
            path: shown.clone(),
            origin: None,
        };
        match at {
            Some(at) => {
                lists.folders.insert(at, new);
                next = Some(at + 1);
            }
            None => lists.folders.push(new),
        }
        applied.push(shown);
    }
    if !refused.is_empty() {
        return Err(LibraryRefusal::new(
            RefusalClass::InvalidArgument,
            PRESET_FOLDERS_REFUSED,
            json!({ "folders": refused }),
        ));
    }
    Ok((lists, (applied, skipped)))
}

/// `current` in `order` (spellings, matched by key; a duplicate takes the next unused entry of its key), or
/// [`REORDER_ORDER_MISMATCH`] when `order` is not a permutation of it.
fn reorder_items(
    current: &[PresetItem],
    order: &[String],
) -> Result<Vec<PresetItem>, LibraryRefusal> {
    let mismatch = || {
        let expected: Vec<String> = current.iter().map(|item| item.target.spelling()).collect();
        LibraryRefusal::new(
            RefusalClass::InvalidArgument,
            REORDER_ORDER_MISMATCH,
            json!({ "expected": expected }),
        )
    };
    if order.len() != current.len() {
        return Err(mismatch());
    }
    let mut used = vec![false; current.len()];
    let mut reordered = Vec::with_capacity(current.len());
    for spelling in order {
        let wanted = AssetRef::parse(spelling)
            .map(|target| ref_key(&target))
            .map_err(|_| mismatch())?;
        let at = (0..current.len())
            .find(|&at| !used[at] && ref_key(&current[at].target) == wanted)
            .ok_or_else(mismatch)?;
        used[at] = true;
        reordered.push(current[at].clone());
    }
    Ok(reordered)
}

/// The folder section in `order` (matched by identity against the section as `preset.get` shows it), written
/// normalized and deduplicated — each folder from its first-place entry — or [`REORDER_ORDER_MISMATCH`].
fn reorder_folders(doc: &PresetDoc, order: &[String]) -> Result<Vec<FolderItem>, LibraryRefusal> {
    let mut shown: Vec<(String, FolderId, Option<crate::path::ItemOrigin>)> = Vec::new();
    for entry in &doc.folders {
        let (path, id) = folder_id_of(entry);
        if !shown.iter().any(|(_, seen, _)| *seen == id) {
            shown.push((path, id, entry.origin));
        }
    }
    let mismatch = || {
        let expected: Vec<&str> = shown.iter().map(|(path, _, _)| path.as_str()).collect();
        LibraryRefusal::new(
            RefusalClass::InvalidArgument,
            REORDER_ORDER_MISMATCH,
            json!({ "expected": expected }),
        )
    };
    if order.len() != shown.len() {
        return Err(mismatch());
    }
    let mut used = vec![false; shown.len()];
    let mut reordered = Vec::with_capacity(shown.len());
    for raw in order {
        let wanted = folder_id(raw).1;
        let at = (0..shown.len())
            .find(|&at| !used[at] && shown[at].1 == wanted)
            .ok_or_else(mismatch)?;
        used[at] = true;
        let (path, _, origin) = &shown[at];
        reordered.push(FolderItem {
            path: path.clone(),
            origin: *origin,
        });
    }
    Ok(reordered)
}

/// The `setHarness` over the file as read (see [`LibraryService::preset_set_backend`]); `word` is the registry's
/// spelling. A tag equal to the one asked, ASCII case aside, is left as written. An entry still carrying the tag under
/// its old key `backend` (the reader's [`TAG_KEY_RENAMED`] line problem) loses that key — the explicit call writes the
/// tag state, so the problem clears (ADR-0448).
///
/// [`TAG_KEY_RENAMED`]: engram_dashboard_agent::library_commands::TAG_KEY_RENAMED
fn set_backend(
    doc: &PresetDoc,
    items: &[String],
    word: Option<&str>,
) -> (PresetLists, (Vec<String>, Vec<Skipped>)) {
    let mut lists = as_read(doc);
    let mut old_tag_keys = Vec::new();
    let (mut applied, mut skipped) = (Vec::new(), Vec::new());
    for item in items {
        let wanted = match parse_ref(item) {
            Ok(target) => ref_key(&target),
            Err(reason) => {
                skipped.push(Skipped {
                    item: item.clone(),
                    reason,
                });
                continue;
            }
        };
        let mut found = false;
        for list in ITEM_LISTS.into_iter().filter(|list| list.takes_tags()) {
            for entry in list_mut(&mut lists, list) {
                if ref_key(&entry.target) != wanted {
                    continue;
                }
                found = true;
                let same = match (&entry.backend, word) {
                    (Some(have), Some(want)) => have.eq_ignore_ascii_case(want),
                    (None, None) => true,
                    _ => false,
                };
                if !same {
                    entry.backend = word.map(str::to_owned);
                }
                if let Some(origin) = entry
                    .origin
                    .filter(|&origin| old_tag_key(doc, list, origin))
                {
                    old_tag_keys.push((list, origin.index));
                }
            }
        }
        if found {
            applied.push(item.clone());
            continue;
        }
        let elsewhere = ITEM_LISTS
            .into_iter()
            .filter(|list| !list.takes_tags())
            .any(|list| {
                doc_list(doc, list)
                    .iter()
                    .any(|entry| ref_key(&entry.target) == wanted)
            });
        let code = match elsewhere {
            true => HARNESS_TAG_NOT_ALLOWED,
            false => NOT_FOUND,
        };
        skipped.push(skip(item, code, word));
    }
    lists.drop_old_tag_key = old_tag_keys;
    (lists, (applied, skipped))
}

fn mismatch_json(mismatch: &SaveMismatch) -> Value {
    json!({ "list": mismatch.list.key(), "path": mismatch.path, "code": mismatch.code })
}

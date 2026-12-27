//! A draft of a preset's lists: the lists it makes over the file as read, with its mismatches — one judgement for `save`
//! (`changes.rs`) and `check` (`check.rs`) —, and the preset a `check` stands in for the catalog item. Why an item cannot
//! be listed = `mismatch` in `edit.rs`, the change that writes the lists, every kept item keeping its origin = `write.rs`.
// ADR-0338
// ADR-0358

use std::collections::HashSet;
use std::path::Path;

use engram_dashboard_agent::launch::escape_controls;
use engram_dashboard_platform::fs::{normalize_folder, path_key, PathKey};

use super::{
    as_read, doc_list, folder_id_of, list_mut, old_tag_key, FolderId, NewItem, ITEM_DUPLICATE,
    ITEM_LISTS,
};
use crate::catalog::{key, ItemContent, ItemKind};
use crate::format::read::{FOLDER_PATH_RELATIVE, ITEM_PATH_INVALID};
use crate::format::{FolderItem, ListName, PresetDoc, PresetLists};
use crate::path::{AssetRef, FolderRef, LibPath, PresetItem};
use crate::resolve::{ref_key, CatalogLookup, ItemView, Looked, Lookup};
use crate::LibraryService;

/// The lists a `save` writes or a `check` judges. Each `None` = that list is left as it is, the entries the reader could
/// not model included — a caller that knows no hooks cannot wipe them, and an editor sends only the lists it changed.
// ADR-0420
// ADR-0523
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PresetDraft {
    pub presets: Option<Vec<NewItem>>,
    pub instructions: Option<Vec<NewItem>>,
    pub skills: Option<Vec<NewItem>>,
    pub hooks: Option<Vec<NewItem>>,
    pub settings: Option<Vec<NewItem>>,
    pub folders: Option<Vec<String>>,
}

impl PresetDraft {
    /// The item list of `list` the draft carries; `None` = left as it is (also for `Folders`, which holds no items).
    pub(super) fn items(&self, list: ListName) -> Option<&[NewItem]> {
        match list {
            ListName::Presets => self.presets.as_deref(),
            ListName::Instructions => self.instructions.as_deref(),
            ListName::Skills => self.skills.as_deref(),
            ListName::Hooks => self.hooks.as_deref(),
            ListName::Settings => self.settings.as_deref(),
            ListName::Folders => None,
        }
    }

    /// Whether the draft carries `list`.
    pub(super) fn carries(&self, list: ListName) -> bool {
        match list {
            ListName::Folders => self.folders.is_some(),
            _ => self.items(list).is_some(),
        }
    }
}

/// One mismatch of a draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SaveMismatch {
    pub(super) list: ListName,
    /// As given.
    pub(super) path: String,
    pub(super) code: &'static str,
}

/// A preset standing in for the catalog item at its path ([`LibraryService::resolve_over`] — `preset.check`).
pub(crate) struct Draft {
    pub(super) at: PathKey,
    pub(super) kind: ItemKind,
    pub(super) content: ItemContent,
}

impl Draft {
    pub(crate) fn over<'a>(&'a self, inner: &'a CatalogLookup<'a>) -> DraftLookup<'a> {
        DraftLookup { draft: self, inner }
    }
}

pub(crate) struct DraftLookup<'a> {
    draft: &'a Draft,
    inner: &'a CatalogLookup<'a>,
}

impl Lookup for DraftLookup<'_> {
    fn item(&self, r: &AssetRef) -> Looked<'_> {
        match r {
            AssetRef::Library(path) if key(path) == self.draft.at => Looked::Present(ItemView {
                kind: &self.draft.kind,
                content: &self.draft.content,
                file: self.inner.mounts.disk_path(path),
            }),
            _ => self.inner.item(r),
        }
    }
}

impl LibraryService {
    /// The lists `draft` makes over `doc` (the file as read; `None` = none known) and every mismatch, the mismatched
    /// entries left out. A kept item takes the origin of the first unused entry of its list with its key; a folder the
    /// origin of the first unused entry with its normalized key, and is written normalized. A list the draft omits =
    /// `doc`'s list as it is (ADR-0420 · ADR-0523); the unmodeled entries of a list it carries keep their index.
    pub(super) fn draft_lists(
        &self,
        draft: &PresetDraft,
        doc: Option<&PresetDoc>,
        own: &LibPath,
        lookup: &CatalogLookup<'_>,
    ) -> (PresetLists, Vec<SaveMismatch>) {
        let mut refused = Vec::new();
        let mut lists = PresetLists::default();
        let mut old_tag_keys = Vec::new();
        for list in ITEM_LISTS {
            let Some(given) = draft.items(list) else {
                *list_mut(&mut lists, list) = doc
                    .map(|doc| doc_list(doc, list).to_vec())
                    .unwrap_or_default();
                continue;
            };
            let original: &[PresetItem] = doc.map_or(&[], |doc| doc_list(doc, list));
            let mut used = HashSet::new();
            let mut seen = HashSet::new();
            let mut kept = Vec::new();
            for item in given {
                let mut refuse = |code| {
                    refused.push(SaveMismatch {
                        list,
                        path: escape_controls(&item.path),
                        code,
                    })
                };
                let Ok(target) = AssetRef::parse(&item.path) else {
                    refuse(ITEM_PATH_INVALID);
                    continue;
                };
                let backend = item.backend.as_deref();
                if let Some(code) =
                    self.mismatch(lookup, lookup.catalog, own, list, &target, backend)
                {
                    refuse(code);
                    continue;
                }
                let target_key = ref_key(&target);
                if !seen.insert(target_key.clone()) {
                    refuse(ITEM_DUPLICATE);
                    continue;
                }
                let origin = original
                    .iter()
                    .filter(|entry| ref_key(&entry.target) == target_key)
                    .find_map(|entry| entry.origin.filter(|origin| used.insert(*origin)));
                // ADR-0448: a kept entry the draft tags gets its tag written, so its leftover old key goes; an untagged
                //   one keeps it — dropping it would make the entry common (it would load into every harness).
                if let (Some(doc), Some(origin), Some(_)) = (doc, origin, backend) {
                    if list.takes_tags() && old_tag_key(doc, list, origin) {
                        old_tag_keys.push((list, origin.index));
                    }
                }
                kept.push(PresetItem {
                    target,
                    backend: backend.map(|word| self.canonical_word(word)),
                    line: 0,
                    origin,
                });
            }
            *list_mut(&mut lists, list) = kept;
        }
        lists.drop_old_tag_key = old_tag_keys;
        // ADR-0523
        lists.unmodeled_at_index = ListName::ALL
            .into_iter()
            .filter(|&list| draft.carries(list))
            .collect();
        lists.folders = match &draft.folders {
            None => doc.map(|doc| as_read(doc).folders).unwrap_or_default(),
            Some(given) => {
                let original: &[FolderRef] = doc.map_or(&[], |doc| &doc.folders);
                let mut used = HashSet::new();
                let mut seen = HashSet::new();
                let mut kept = Vec::new();
                for raw in given {
                    let mut refuse = |code| {
                        refused.push(SaveMismatch {
                            list: ListName::Folders,
                            path: escape_controls(raw),
                            code,
                        })
                    };
                    let Ok(normalized) = normalize_folder(Path::new(raw)) else {
                        refuse(FOLDER_PATH_RELATIVE);
                        continue;
                    };
                    let id = FolderId::Key(path_key(&normalized));
                    if !seen.insert(id.clone()) {
                        refuse(ITEM_DUPLICATE);
                        continue;
                    }
                    let origin = original
                        .iter()
                        .filter(|entry| folder_id_of(entry).1 == id)
                        .find_map(|entry| entry.origin.filter(|origin| used.insert(*origin)));
                    kept.push(FolderItem {
                        path: normalized.to_string_lossy().into_owned(),
                        origin,
                    });
                }
                kept
            }
        };
        (lists, refused)
    }
}

//! The catalog after an operation's disk step. After a delete, a copy = `delete.rs`, `copies.rs`.
//!
//! - **Move and rename**: The catalog follows in the same hold: the displaced
//!   ranges leave, each moved range is re-keyed by the path-key prefix mapper, what the catalog still holds in a
//!   merge's emptied source folder leaves, the moved files whose kind may have changed and the marker (`SKILL.md`, a
//!   hook's `hooks.json` — ADR-0420) of a folder item at a moved folder's new path are re-read (through no link —
//!   ADR-0365), and every folder whose direct children changed is re-classified (a skill or hook gained or lost at
//!   once).
// ADR-0365
// ADR-0409

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::Path;
use std::time::SystemTime;

use engram_dashboard_platform::fs::PathKey;

use super::reference_fix::{Moves, Pair};
use crate::catalog::{
    folder_marker, hook_file_name, key, list_marker_folders, skill_file_name, Catalog, ItemContent,
    ItemKind, ScanItem, ScanResult,
};
use crate::mounts::{virtual_path, Mount, MountPath};
use crate::path::LibPath;
use crate::store::{EntryKind, ScanEntry, ScanListing};
use crate::{Hold, LibraryService, MountsNow, LIBRARY_READ_CAP, PATH_THROUGH_LINK};

impl LibraryService {
    /// Re-classifies `folder` (`rest` in `mount`) from one no-follow listing after its direct children changed
    /// (ADR-0409 M3), by the folder-level rule ([`folder_marker`] — a `SKILL.md` makes a skill, else a `hooks.json` a
    /// hook — ADR-0420): a skill or hook whose folder no longer holds its marker is no folder item — its item goes at a
    /// number drawn from `seq`; a folder whose marker makes another kind than the catalog holds becomes that kind (the
    /// marker read as a scan reads it — [`LibraryService::reread_file`], which drops the old kind's marker item). A folder
    /// gone meanwhile has nothing to classify. Answers the keys touched; `Err` = the listing or the read failed and the
    /// catalog keeps what it knew.
    pub(super) fn reclassify(
        &self,
        catalog: &mut Catalog,
        mount: &Mount,
        rest: &MountPath,
        seq: &dyn Fn() -> u64,
    ) -> io::Result<Vec<PathKey>> {
        let folder = virtual_path(&mount.name, Some(rest));
        let held = catalog
            .get(&key(&folder))
            .map(|item| item.kind.clone())
            .filter(|kind| matches!(kind, ItemKind::Skill | ItemKind::Hook));
        let listed = match self.store.list(&rest.to_path(&mount.folder)) {
            Ok(listed) => listed,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let found = folder_marker(
            listed
                .iter()
                .filter(|(_, kind)| *kind == EntryKind::File)
                .filter_map(|(name, _)| name.to_str()),
        )
        .map(|(kind, name)| (kind, name.to_owned()));
        match (held, found) {
            (Some(held), None) => {
                if !catalog.remove(&key(&folder), seq()) {
                    return Ok(Vec::new());
                }
                tracing::info!(
                    folder = folder.as_str(),
                    kind = ?held,
                    "library folder is no folder item any more"
                );
                Ok(vec![key(&folder)])
            }
            (held, Some((kind, name))) if held.as_ref() != Some(&kind) => {
                let file = MountPath::parse(&format!("{}/{name}", rest.as_str()))
                    .expect("a listed marker name is a valid name");
                let touched = self.reread_file(catalog, mount, &file, seq)?;
                tracing::info!(folder = folder.as_str(), kind = ?kind, "library folder changed kind");
                Ok(touched)
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Re-reads the file `rest` in `mount` as a scan reads it (`ScanResult::build` over a one-file listing) and puts
    /// what it makes in place of what the catalog holds at its key: a kind changes with the name or the folder (`x.md`
    /// ↔ `SKILL.md`, a `SKILL.md` at a mount's top), and a skill's name and `folder` come from its `SKILL.md` and its
    /// folder's name (ADR-0409 M3). A `SKILL.md` makes its folder's skill item too, a `hooks.json` its hook item —
    /// unless the folder's listing holds a `SKILL.md` ([`list_marker_folders`]), when it makes nothing; a folder item
    /// of the other kind loses its marker item (ADR-0420). Answers the keys touched; `Err` = the file or the folder's
    /// listing could not be read, or a name from the mount's folder down to it is a link (ADR-0365), and the catalog
    /// keeps what it had.
    pub(crate) fn reread_file(
        &self,
        catalog: &mut Catalog,
        mount: &Mount,
        rest: &MountPath,
        seq: &dyn Fn() -> u64,
    ) -> io::Result<Vec<PathKey>> {
        // ADR-0365: `tag` and `read` follow links — a path through one is left to the next scan.
        if let Some(link) = self.store.first_link(&mount.folder, rest)? {
            return Err(io::Error::other(format!(
                "{PATH_THROUGH_LINK}: {} is a link",
                link.as_str()
            )));
        }
        let read_seq = seq();
        let tag = self.store.tag(&rest.to_path(&mount.folder))?;
        let mut listing = ScanListing {
            root: mount.folder.clone(),
            files: vec![ScanEntry {
                rel: rest.clone(),
                tag,
                seq: read_seq,
            }],
            ..ScanListing::default()
        };
        list_marker_folders(&mut listing, &|path| self.store.list(path));
        let read = |path: &Path| self.store.read(path, LIBRARY_READ_CAP);
        let result = ScanResult::build(
            listing,
            &mount.name,
            Some(rest),
            &HashMap::new(),
            &read,
            &*self.values.backends,
            None,
            SystemTime::now(),
        );
        if let Some((_, why)) = result.errors.into_iter().next() {
            return Err(io::Error::other(why));
        }
        let at = key(&virtual_path(&mount.name, Some(rest)));
        let mut touched = Vec::new();
        if catalog.remove(&at, read_seq) {
            touched.push(at);
        }
        let items: Vec<_> = result
            .entries
            .into_iter()
            .filter_map(|entry| match entry {
                ScanItem::Fresh(item) => Some(item),
                ScanItem::Unchanged(..) => None,
            })
            .collect();
        touched.extend(catalog.apply_items(items, true));
        Ok(touched)
    }

    /// The catalog after a move's disk step (ADR-0409 M3): the displaced ranges leave, each pair's range is re-keyed
    /// by the path-key prefix mapper (`LibPath::replace_prefix`) and what the catalog still holds in a merge's emptied
    /// source folder leaves; each moved file whose kind may have changed — a new name, or a `SKILL.md` or `hooks.json`
    /// name at either end — and the marker of a skill or hook at a moved folder's new path are re-read
    /// ([`LibraryService::reread_file`] — ADR-0420),
    /// then every folder whose direct children changed is re-classified ([`LibraryService::reclassify`]). A read or
    /// listing that fails leaves what the catalog had; the next scan does it.
    pub(super) fn follow_moves(
        &self,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        moves: &Moves,
        touched: &mut Vec<PathKey>,
    ) {
        let at = hold.seq();
        for gone in &moves.displaced {
            touched.extend(catalog.remove_range(gone, at));
        }
        // An exact pair moves no range: what was below its folder moved by its own pairs, and the rest is gone.
        let whole: Vec<&Pair> = moves.pairs.iter().filter(|pair| !pair.exact).collect();
        for pair in &whole {
            touched.extend(catalog.rekey_range(&pair.old, |path| {
                path.replace_prefix(&pair.old, &pair.new)
                    .expect("a path within the range has its prefix")
            }));
        }
        for gone in &moves.emptied {
            touched.extend(catalog.remove_range(gone, at));
        }
        let mut reread: Vec<LibPath> = Vec::new();
        for pair in &whole {
            match pair.kind {
                EntryKind::File
                    if pair.old.file_name() != pair.new.file_name()
                        || [&pair.old, &pair.new].into_iter().any(|path| {
                            skill_file_name(path.file_name()) || hook_file_name(path.file_name())
                        }) =>
                {
                    reread.push(pair.new.clone());
                }
                // ADR-0409 M3: a skill's name and folder come from its `SKILL.md` and its own folder's name — one below a
                //   moved folder keeps both, so only the folder item at the pair's new path re-reads its marker (a hook's
                //   too — ADR-0420).
                EntryKind::Folder => {
                    let held = catalog.get(&key(&pair.new)).map(|item| &item.content);
                    if let Some(
                        ItemContent::Skill { file_name, .. } | ItemContent::Hook { file_name, .. },
                    ) = held
                    {
                        reread.extend(
                            LibPath::parse(&format!("{}/{file_name}", pair.new.as_str())).ok(),
                        );
                    }
                }
                _ => {}
            }
        }
        let seq = || hold.seq();
        let mut seen: HashSet<PathKey> = HashSet::new();
        for file in reread.iter().filter(|file| seen.insert(key(file))) {
            let Some((mount, Some(rest))) = mounts.locate(file) else {
                continue;
            };
            match self.reread_file(catalog, mount, &rest, &seq) {
                Ok(keys) => touched.extend(keys),
                Err(e) => tracing::warn!(
                    path = file.as_str(),
                    "library: file not re-read; the next scan does it: {e}"
                ),
            }
        }
        let mut folders: Vec<LibPath> = moves.folders.clone();
        for pair in &moves.pairs {
            folders.extend(pair.old.parent());
            folders.extend(pair.new.parent());
        }
        let mut seen: HashSet<PathKey> = HashSet::new();
        for folder in folders.iter().filter(|folder| seen.insert(key(folder))) {
            // A mount's top is never a skill.
            let Some((mount, Some(rest))) = mounts.locate(folder) else {
                continue;
            };
            match self.reclassify(catalog, mount, &rest, &seq) {
                Ok(keys) => touched.extend(keys),
                Err(e) => tracing::warn!(
                    folder = folder.as_str(),
                    "library: folder not re-classified; the next scan does it: {e}"
                ),
            }
        }
    }
}

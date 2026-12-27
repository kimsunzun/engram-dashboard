//! The trash step of a hold, shared by all that moves entries into `.trash`: a delete, an overwrite, the original of a move
//! across volumes, a staging that does not take its place, and `defaults.rs`.
//!
//! - **The trash lock** (ADR-0409 decision 14): the operations take it once (a delete at its first item, a restore
//!   (`restore.rs`) before its rows, a move or a copy at its first displaced entry, original or staging),
//!   holding it to the end of their trash moves only (it is released before any preset file or agent is touched).
//! - In the hold, per mount: `.trash` checked and
//!   made without following once (unusable → every item there `trash-unusable`), one bundle id per operation (a taken id
//!   in a later mount draws a new one there), each item moved by the store's no-replace trash step into
//!   `.trash/<bundle>/<its path in the mount, as the catalog spells it when that is the same entry>`, each mount's record
//!   published after the trash moves (a failed publication leaves the moves standing — the bundle reads by its files), a
//!   bundle that received no root pruned.
// ADR-0400 decision 23
// ADR-0409

use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_platform::fs::same_path;
use serde_json::json;

use super::staging::Staged;
use super::{not_found_reason, reason, Side, TrashAddress};
use crate::edit::LIBRARY_WRITE_FAILED;
use crate::mounts::{Mount, MountPath};
use crate::path::LibPath;
use crate::store::{LibraryStore, NO_REPLACE_UNSUPPORTED};
use crate::trash::{
    check_trash_folder, ensure_trash_folder, make_bundle, prune_shell, publish_record, row_path,
    trash_unusable, BundleId, RecordRoot, TrashHeld, TrashUnavailable, TRASH_NOT_RESERVED,
};
use crate::{Hold, LibraryService, PATH_THROUGH_LINK};

#[cfg(test)]
thread_local! {
    /// The bundle id the next delete on this thread wants — a test makes it taken in one mount.
    pub(crate) static WANTED_BUNDLE: std::cell::RefCell<Option<BundleId>> =
        const { std::cell::RefCell::new(None) };
}

/// The id an operation's bundles want (ADR-0409 decision 7).
fn wanted_bundle() -> BundleId {
    #[cfg(test)]
    if let Some(id) = WANTED_BUNDLE.with(|wanted| wanted.borrow_mut().take()) {
        return id;
    }
    BundleId::new(SystemTime::now())
}

/// An operation's trash side under its hold: the trash lock taken at the first entry it trashes and kept to
/// [`Trashing::finish`] (ADR-0412 decision 5); per mount its `.trash` checked and made once and the bundles made in it.
pub(crate) struct Trashing<'h, 'a> {
    hold: &'h Hold<'a>,
    /// The trash lock and the operation's bundle id (ADR-0409 decision 7), both taken at the first entry.
    held: Option<(TrashHeld<'h>, BundleId)>,
    /// Per mount: its bundles with the roots put in each, or why its trash cannot be used.
    mounts: Vec<(Mount, Result<Vec<(BundleId, Vec<RecordRoot>)>, Reason>)>,
}

impl<'h, 'a> Trashing<'h, 'a> {
    pub(crate) fn new(hold: &'h Hold<'a>) -> Self {
        Trashing {
            hold,
            held: None,
            mounts: Vec::new(),
        }
    }

    /// Moves the entry `rest` of `mount` (at `disk`; `path` names it in a refusal) into the mount's trash: `.trash`
    /// checked and made without following at the mount's first entry (unusable → `trash-unusable` — ADR-0409 decision
    /// 5), the first of the mount's bundles that holds no root at this path (one made when none does — a path displaced
    /// twice keeps both entries; a taken id draws another), then the store's no-replace trash step. Answers the trash
    /// row and its bundle.
    pub(crate) fn put(
        &mut self,
        store: &dyn LibraryStore,
        mount: &Mount,
        rest: &MountPath,
        disk: &Path,
        path: &LibPath,
    ) -> Result<(TrashAddress, BundleId), Reason> {
        self.put_root(store, mount, rest, disk, path, None)
    }

    /// [`Trashing::put`] of a staging this operation made (a copy that failed or found its name taken), recorded as a
    /// staging row meant for `intended` — shown, never restorable (ADR-0409 decision 8 · M14).
    pub(super) fn put_staging(
        &mut self,
        store: &dyn LibraryStore,
        staged: &Staged,
    ) -> Result<(TrashAddress, BundleId), Reason> {
        let path = staged.lib();
        let intended = Some(staged.intended.clone());
        self.put_root(
            store,
            &staged.mount,
            &staged.rest,
            &staged.disk,
            &path,
            intended,
        )
    }

    fn put_root(
        &mut self,
        store: &dyn LibraryStore,
        mount: &Mount,
        rest: &MountPath,
        disk: &Path,
        path: &LibPath,
        staging: Option<MountPath>,
    ) -> Result<(TrashAddress, BundleId), Reason> {
        if self.held.is_none() {
            let held = match self.hold.take_trash() {
                Ok(held) => held,
                Err(TrashUnavailable::NotReserved) => {
                    return Err(reason(TRASH_NOT_RESERVED, json!({ "path": path.as_str() })))
                }
                Err(TrashUnavailable::AlreadyHeld) => {
                    unreachable!("an operation takes the trash lock once")
                }
            };
            self.held = Some((held, wanted_bundle()));
        }
        let (held, wanted) = self.held.as_ref().expect("taken above");
        let slot = match self
            .mounts
            .iter()
            .position(|(held_by, _)| held_by.name.key() == mount.name.key())
        {
            Some(slot) => slot,
            None => {
                let ready = ensure_trash_folder(store, &mount.folder, held)
                    .map(|()| Vec::new())
                    .map_err(|unusable| {
                        tracing::warn!(
                            mount = mount.name.as_str(),
                            "library trash step: trash unusable: {}",
                            escape_controls(&unusable.why)
                        );
                        trash_unusable(&mount.name, &unusable)
                    });
                self.mounts.push((mount.clone(), ready));
                self.mounts.len() - 1
            }
        };
        let bundles = self.mounts[slot]
            .1
            .as_mut()
            .map_err(|unusable| unusable.clone())?;
        let free = bundles.iter().position(|(_, roots)| {
            !roots
                .iter()
                .any(|root| same_path(Path::new(root.path.as_str()), Path::new(rest.as_str())))
        });
        let at = match free {
            Some(at) => at,
            None => {
                let id = make_bundle(store, &mount.folder, wanted, held).map_err(|e| {
                    reason(
                        LIBRARY_WRITE_FAILED,
                        json!({ "path": path.as_str(), "why": e.to_string() }),
                    )
                })?;
                bundles.push((id, Vec::new()));
                bundles.len() - 1
            }
        };
        let id = bundles[at].0.clone();
        store
            .trash(&mount.folder, disk, &id.bundle())
            .map_err(|e| move_failed(path, &e))?;
        bundles[at].1.push(RecordRoot {
            path: rest.clone(),
            staging,
        });
        let address = TrashAddress {
            mount: mount.name.as_str().to_owned(),
            bundle: id.as_str().to_owned(),
            path: rest.as_str().to_owned(),
        };
        Ok((address, id))
    }

    /// Moves the entry [`Trashing::put`] put in bundle `id` back to `to` (the rename onto its place failed): its root
    /// leaves the bundle's roots and the bundle shell above it is pruned — a bundle gone so is made again at need.
    pub(super) fn take_back(
        &mut self,
        store: &dyn LibraryStore,
        to: &Side,
        id: &BundleId,
    ) -> io::Result<()> {
        let (held, _) = self
            .held
            .as_ref()
            .expect("a trashed entry moved under the trash lock");
        let folder = &to.mount.folder;
        store.rename(&row_path(id, &to.rest).to_path(folder), &to.disk)?;
        let bundles = self
            .mounts
            .iter_mut()
            .find(|(mount, _)| mount.name.key() == to.mount.name.key())
            .and_then(|(_, bundles)| bundles.as_mut().ok())
            .expect("the mount the entry was trashed in");
        let at = bundles
            .iter()
            .position(|(bundle, _)| bundle.as_str() == id.as_str())
            .expect("the bundle the entry went into");
        bundles[at].1.retain(|root| root.path != to.rest);
        match prune_shell(store, folder, id, Some(&to.rest), held) {
            Ok(true) => {
                bundles.remove(at);
            }
            Ok(false) => {}
            Err(e) => tracing::debug!(
                bundle = id.as_str(),
                "library: bundle shell left after a put-back: {e}"
            ),
        }
        Ok(())
    }

    /// Ends the trash side: each bundle's record published, a bundle that kept no root pruned (ADR-0409 decisions 7
    /// and 8), then the trash lock released. Answers the mount folders whose `.trash` was made usable — their exclude
    /// line is checked after the hold.
    pub(crate) fn finish(self, store: &dyn LibraryStore) -> Vec<PathBuf> {
        let Some((held, _)) = &self.held else {
            return Vec::new();
        };
        let mut bundled = Vec::new();
        for (mount, bundles) in &self.mounts {
            let Ok(bundles) = bundles else {
                continue;
            };
            bundled.push(mount.folder.clone());
            for (id, roots) in bundles {
                if roots.is_empty() {
                    // ADR-0409 decision 7: a bundle that received no root goes again, empty-only.
                    if let Err(e) = prune_shell(store, &mount.folder, id, None, held) {
                        tracing::warn!(
                            bundle = id.as_str(),
                            "library trash step: empty bundle left: {e}"
                        );
                    }
                } else if let Err(e) = publish_record(store, &mount.folder, id, roots, held) {
                    // The moves stand; the bundle reads by its files.
                    tracing::warn!(
                        bundle = id.as_str(),
                        "library trash step: bundle record not published: {e}"
                    );
                }
            }
        }
        bundled
    }
}

/// A store failure of a trash move as an item's reason.
fn move_failed(path: &LibPath, e: &io::Error) -> Reason {
    let args = json!({ "path": path.as_str(), "why": e.to_string() });
    match e.kind() {
        io::ErrorKind::Unsupported => reason(NO_REPLACE_UNSUPPORTED, args),
        // A link or a file among the names on the way.
        io::ErrorKind::NotADirectory => reason(PATH_THROUGH_LINK, args),
        io::ErrorKind::NotFound => not_found_reason(path.as_str()),
        _ => reason(LIBRARY_WRITE_FAILED, args),
    }
}

impl LibraryService {
    /// Why `mount`'s `.trash` cannot take an overwrite's displaced entry, checked without following
    /// ([`check_trash_folder`] — absent is usable, it is made at the first displacement); `None` = usable.
    pub(super) fn unusable_trash(&self, mount: &Mount) -> Option<Reason> {
        check_trash_folder(&*self.store, &mount.folder)
            .err()
            .map(|unusable| trash_unusable(&mount.name, &unusable))
    }
}

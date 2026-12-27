//! Placing the items of a move, a rename or a copy in the hold: the checks of an item and its destination, a taken name, a
//! merge. The rules of `place_copy` and `taken_answer` ([`CROSSES_VOLUMES`](super::CROSSES_VOLUMES),
//! [`COPY_MERGE_REFUSED`](super::COPY_MERGE_REFUSED)) = the heads of `staging.rs` and `copies.rs`.
//!
//! - **Move and rename**: A merge moves the marker last and keeps it (left with the marker's own code) when an entry
//!   stayed behind, or it would take a keep-both name, or a hook's would land beside a `SKILL.md`, and the hold's plan
//!   did not name it, unless it would stay anyway (it then answers its own reason) — such a marker is never numbered, a
//!   name taken meanwhile keeps it.
//! - **Move and rename**: In the hold, per item: both mounts
//!   judged from the recorded state, the item and the destination admitted (ADR-0365), the item stat'ed without
//!   following, the destination folder a real folder (never made — ADR-0335 decision 7), then one no-replace rename —
//!   an item whose source an earlier item of the call displaced or moved another entry onto fails `not-found`. A taken
//!   name without `on_conflict` is the item's conflict `name-exists` (a rename never has one); same-name folders merge
//!   entry by entry by the same rules and a source folder emptied so is removed empty-only (one left holding anything
//!   stays; one whose removal fails is named in `left`); `Skip` leaves the entry; `KeepBoth` takes `name (2)`,
//!   `name (3)` …; `Overwrite` moves the entry there into its mount's `.trash` (bundle, record — a path displaced twice
//!   goes into a second bundle; a file onto a folder or the reverse [`KIND_MISMATCH`]) and renames the item onto the
//!   name, renaming the displaced entry back when that fails.
// ADR-0335
// ADR-0339
// ADR-0365
// ADR-0409
// ADR-0420 decision 14

use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_platform::fs::PathKey;
use serde_json::json;

use super::reference_fix::Moves;
use super::referrers::Marker;
use super::trashing::Trashing;
use super::{
    catalog_spelling, not_found_reason, reason, reason_of, Moved, OnConflict, Outcome, Request,
    Side, Skip, TrashAddress, KIND_MISMATCH, TARGET_MOUNT_CHANGED,
};
use crate::catalog::{folder_marker, key, Catalog, ItemContent, ItemKind};
use crate::create::NAME_EXISTS;
use crate::edit::LIBRARY_WRITE_FAILED;
use crate::format::read::ITEM_PATH_INVALID;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{admits_inside, MountPath};
use crate::path::LibPath;
use crate::store::{EntryKind, NameWalk, NO_REPLACE_UNSUPPORTED};
use crate::{refuse_unusable_now, LibraryService, MountsNow, PATH_THROUGH_LINK};

/// How many keep-both names (`name (2)` …) a restore, a move or a copy tries before it answers the conflict, and how many
/// copy names (` - Copy` …) a copy into its item's own folder tries.
pub(super) const KEEP_BOTH_TRIES: u32 = 1_000;

/// An item that passed the hold's checks: both sides and what the source is.
pub(super) struct Placed {
    pub(super) request: Request,
    pub(super) from: Side,
    pub(super) to: Side,
    pub(super) kind: EntryKind,
}

/// What placing one entry came to.
pub(super) enum Placement {
    Moved {
        to: Side,
        /// The entry an overwrite displaced into the trash.
        trashed: Option<TrashAddress>,
    },
    /// A same-name folder merged into; `emptied` = the source folder went (it held nothing more).
    Merged {
        emptied: bool,
    },
    /// Taken, and `on_conflict` said skip: what is at this path.
    Skipped(LibPath),
    Conflict(Reason),
    Failed(Reason),
}

/// A move's or a copy's disk step as it goes.
pub(super) struct Step<'h, 'a> {
    pub(super) trashing: Trashing<'h, 'a>,
    pub(super) moves: Moves,
    /// The marker file of each skill or hook folder the hold's judgement confirmed a merge may leave behind
    /// (`Request.leaves`).
    pub(super) leaves: Vec<PathKey>,
    /// The current item's merge: the entries left, and those an overwrite displaced.
    pub(super) left: Vec<(String, Reason)>,
    pub(super) trashed: Vec<TrashAddress>,
    /// The copies a move across volumes put in place without trashing their originals, and every copy a copy put in
    /// place — walked into the catalog after the hold (ADR-0409 M3).
    pub(super) walks: Vec<LibPath>,
}

/// `path` with its last name numbered `n` the keep-both way: `a (2).md` for a file (before its last extension), `a (2)`
/// for a folder or a name without one.
pub(super) fn numbered(path: &MountPath, n: u32, file: bool) -> MountPath {
    suffixed(path, &format!(" ({n})"), file)
}

/// `path` with `suffix` added to its last name — before its last extension for a file, at the end for a folder or a
/// name without one.
pub(super) fn suffixed(path: &MountPath, suffix: &str, file: bool) -> MountPath {
    let name = path.file_name();
    let renamed = match name
        .rsplit_once('.')
        .filter(|(stem, _)| file && !stem.is_empty())
    {
        Some((stem, extension)) => format!("{stem}{suffix}.{extension}"),
        None => format!("{name}{suffix}"),
    };
    let spelled = match path.parent() {
        Some(parent) => format!("{}/{renamed}", parent.as_str()),
        None => renamed,
    };
    MountPath::parse(&spelled).expect("a suffixed name of a valid name is valid")
}

/// The keep-both name `n` (2, 3 …) of a move's colliding entry — the one place a move's keep-both naming is decided.
fn kept_name(path: &MountPath, n: u32, file: bool) -> MountPath {
    numbered(path, n, file)
}

/// What an item that is copied before its ticket answers, before any copy, when an entry of kind `there` is at its
/// destination (the item of kind `kind`) — as the hold would answer it: no `on_conflict` `name-exists`, a same-name
/// folder `merge_refused` (nothing is merged into one), skip skipped, a file onto a folder or the reverse under
/// overwrite [`KIND_MISMATCH`]; `None` = keep-both, or an overwrite of one kind: the copy and the hold go on.
pub(super) fn taken_answer<T>(
    request: &Request,
    kind: EntryKind,
    there: EntryKind,
    on_conflict: Option<OnConflict>,
    merge_refused: &str,
) -> Option<Outcome<T>> {
    let (folder, onto_folder) = (kind == EntryKind::Folder, there == EntryKind::Folder);
    let args = json!({ "path": request.path.as_str(), "to": request.dest.as_str() });
    Some(match on_conflict {
        None => Outcome::Conflict(name_taken(&request.dest)),
        Some(_) if folder && onto_folder => Outcome::Conflict(reason(merge_refused, args)),
        Some(OnConflict::Skip) => Outcome::Skipped(Skip::Taken(request.dest.as_str().to_owned())),
        Some(OnConflict::Overwrite) if folder != onto_folder => {
            Outcome::Conflict(reason(KIND_MISMATCH, args))
        }
        Some(OnConflict::Overwrite | OnConflict::KeepBoth) => return None,
    })
}

/// `name-exists` naming what is at `to`.
pub(super) fn name_taken(to: &LibPath) -> Reason {
    reason(NAME_EXISTS, json!({ "path": to.as_str() }))
}

/// A failed no-replace rename of `from` to `to` as an item's reason (a taken name is the caller's). Another volume
/// in the hold: the volume probe found one, so the mounts changed under it.
pub(super) fn rename_failed(from: &LibPath, to: &LibPath, e: &io::Error) -> Reason {
    let args = json!({ "path": from.as_str(), "to": to.as_str(), "why": e.to_string() });
    match e.kind() {
        // ADR-0409 decision 13
        io::ErrorKind::CrossesDevices => reason(TARGET_MOUNT_CHANGED, args),
        io::ErrorKind::Unsupported => reason(NO_REPLACE_UNSUPPORTED, args),
        io::ErrorKind::NotFound => not_found_reason(from.as_str()),
        _ => reason(LIBRARY_WRITE_FAILED, args),
    }
}

impl LibraryService {
    /// The hold's checks of one item before any disk step (module header): both mounts from the recorded state, the
    /// link admission of the item and of its destination, a no-follow stat of the item (absent `not-found`), the
    /// destination folder a real folder (absent or a file `not-found`, a link `path-through-link`). The item and the
    /// destination folder are spelled as the catalog spells them when that is the same disk entry
    /// ([`LibraryService::same_entry_spelling`]); the new name stays as given.
    pub(super) fn place_request(
        &self,
        request: &Request,
        catalog: &Catalog,
        mounts: &MountsNow,
    ) -> Result<Placed, Reason> {
        refuse_unusable_now(mounts, &request.path).map_err(reason_of)?;
        refuse_unusable_now(mounts, &request.dest).map_err(reason_of)?;
        let given_disk = self.admit(mounts, &request.path).map_err(reason_of)?;
        let (spelled, disk) = self.same_entry_spelling(
            mounts,
            &request.path,
            given_disk,
            catalog_spelling(catalog, &request.path),
        );
        let Some((mount, Some(rest))) = mounts.locate(&spelled) else {
            return Err(not_found_reason(request.path.as_str()));
        };
        let kind = match self.store.stat(&disk) {
            Ok(kind) => kind,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(not_found_reason(request.path.as_str()))
            }
            Err(e) => {
                return Err(reason(
                    LIBRARY_READ_FAILED,
                    json!({ "path": request.path.as_str(), "why": e.to_string() }),
                ))
            }
        };
        let to = self.destination(request, catalog, mounts)?;
        Ok(Placed {
            request: request.clone(),
            from: Side {
                mount: mount.clone(),
                rest,
                disk,
            },
            to,
            kind,
        })
    }

    /// The hold's checks of an item's destination (as [`LibraryService::place_request`] makes them for a move): its
    /// folder checked ([`LibraryService::destination_folder`]) and spelled as the catalog spells it when that is the
    /// same disk entry; the new name stays as given. Answers the destination side.
    pub(super) fn destination(
        &self,
        request: &Request,
        catalog: &Catalog,
        mounts: &MountsNow,
    ) -> Result<Side, Reason> {
        let folder = request
            .dest
            .parent()
            .expect("a destination lies in a folder");
        let folder = match self.destination_folder(mounts, request)? {
            None => folder,
            Some(folder_disk) => {
                let respelled = catalog_spelling(catalog, &folder);
                self.same_entry_spelling(mounts, &folder, folder_disk, respelled)
                    .0
            }
        };
        let dest = LibPath::parse(&format!("{}/{}", folder.as_str(), request.dest.file_name()))
            .expect("a folder and a valid name are a valid path");
        let Some((to_mount, Some(to_rest))) = mounts.locate(&dest) else {
            return Err(not_found_reason(request.dest.as_str()));
        };
        Ok(Side {
            disk: to_rest.to_path(&to_mount.folder),
            mount: to_mount.clone(),
            rest: to_rest,
        })
    }

    /// The link admission of `request`'s destination (ADR-0365) and its folder a real folder, checked name by name
    /// without following — absent or a file `not-found` (`{path}` = the folder), a link `path-through-link`, never made
    /// (ADR-0335 decision 7). Answers the folder's disk path below its mount's top (`None` = the mount's top, whose folder
    /// is there: the mount is usable).
    pub(super) fn destination_folder(
        &self,
        mounts: &crate::mounts::Mounts,
        request: &Request,
    ) -> Result<Option<PathBuf>, Reason> {
        // ADR-0335 decision 7: a destination folder that is not there is not made.
        self.admit(mounts, &request.dest).map_err(reason_of)?;
        let folder = request
            .dest
            .parent()
            .expect("a destination lies in a folder");
        let Some((to_mount, folder_rest)) = mounts.locate(&folder) else {
            return Err(not_found_reason(folder.as_str()));
        };
        let Some(folder_rest) = folder_rest else {
            return Ok(None);
        };
        match self.store.check_names(&to_mount.folder, &folder_rest) {
            Ok(NameWalk::Present(EntryKind::Folder)) => {
                Ok(Some(folder_rest.to_path(&to_mount.folder)))
            }
            Ok(NameWalk::Present(EntryKind::Link) | NameWalk::Link(_)) => Err(reason(
                PATH_THROUGH_LINK,
                json!({ "path": folder.as_str() }),
            )),
            Ok(_) => Err(not_found_reason(folder.as_str())),
            Err(e) => Err(reason(
                LIBRARY_READ_FAILED,
                json!({ "path": folder.as_str(), "why": e.to_string() }),
            )),
        }
    }

    /// Moves one checked item ([`LibraryService::place`]) and answers it: a merge carries the entries it left and
    /// those its overwrites displaced.
    pub(super) fn move_item(
        &self,
        item: &Placed,
        on_conflict: Option<OnConflict>,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Outcome<Moved> {
        step.left.clear();
        step.trashed.clear();
        // An earlier item of this step displaced the source or moved another entry onto it: it is no longer the entry
        //   the checks saw.
        if step.moves.changed(&item.from.lib()) {
            return Outcome::Failed(not_found_reason(item.request.path.as_str()));
        }
        match self.place(
            &item.from,
            &item.to,
            item.kind,
            on_conflict,
            catalog,
            mounts,
            step,
        ) {
            Placement::Moved { to, trashed } => Outcome::Done(Moved {
                to: to.lib().as_str().to_owned(),
                trashed: trashed.into_iter().collect(),
                left: Vec::new(),
                original: None,
            }),
            Placement::Merged { .. } => Outcome::Done(Moved {
                to: item.to.lib().as_str().to_owned(),
                trashed: std::mem::take(&mut step.trashed),
                left: std::mem::take(&mut step.left),
                original: None,
            }),
            Placement::Skipped(at) => Outcome::Skipped(Skip::Taken(at.as_str().to_owned())),
            Placement::Conflict(reason) => Outcome::Conflict(reason),
            Placement::Failed(reason) => Outcome::Failed(reason),
        }
    }

    /// Places `from` (of `kind`) at `to` by the no-replace rename (ADR-0409 decision 10); a taken name follows
    /// `on_conflict`: none = a conflict; same-name folders merge ([`LibraryService::merge`]); otherwise skip, keep both
    /// ([`kept_name`]), or overwrite ([`LibraryService::overwrite`] — a file onto a folder or the reverse
    /// [`KIND_MISMATCH`], ADR-0409 M8). A link is no folder: it moves, collides and is displaced as a link.
    #[allow(clippy::too_many_arguments)]
    fn place(
        &self,
        from: &Side,
        to: &Side,
        kind: EntryKind,
        on_conflict: Option<OnConflict>,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Placement {
        match self.store.rename(&from.disk, &to.disk) {
            Ok(()) => {
                step.moves.moved(from, to, kind, false);
                return Placement::Moved {
                    to: to.clone(),
                    trashed: None,
                };
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Placement::Failed(rename_failed(&from.lib(), &to.lib(), &e)),
        }
        self.collide(from, to, kind, on_conflict, None, catalog, mounts, step)
    }

    /// A staging placed at `to` (of `kind`) as [`LibraryService::place`] places an entry — no pair, the staging's
    /// name is no library path —, except that a same-name folder there is not merged: the conflict `merge_refused`
    /// ([`CROSSES_VOLUMES`] for a move, [`COPY_MERGE_REFUSED`] for a copy).
    ///
    /// [`CROSSES_VOLUMES`]: super::CROSSES_VOLUMES
    /// [`COPY_MERGE_REFUSED`]: super::COPY_MERGE_REFUSED
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_copy(
        &self,
        staging: &Side,
        to: &Side,
        kind: EntryKind,
        on_conflict: Option<OnConflict>,
        merge_refused: &str,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Placement {
        match self.store.rename(&staging.disk, &to.disk) {
            Ok(()) => {
                return Placement::Moved {
                    to: to.clone(),
                    trashed: None,
                }
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Placement::Failed(rename_failed(&staging.lib(), &to.lib(), &e)),
        }
        let refused = Some(merge_refused);
        self.collide(
            staging,
            to,
            kind,
            on_conflict,
            refused,
            catalog,
            mounts,
            step,
        )
    }

    /// What [`LibraryService::place`] does when `to` is taken (its doc); `merge_refused` = `None`: a same-name folder
    /// there is merged into, else it is that conflict.
    #[allow(clippy::too_many_arguments)]
    fn collide(
        &self,
        from: &Side,
        to: &Side,
        kind: EntryKind,
        on_conflict: Option<OnConflict>,
        merge_refused: Option<&str>,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Placement {
        let Some(choice) = on_conflict else {
            return Placement::Conflict(name_taken(&to.lib()));
        };
        let there = match self.store.stat(&to.disk) {
            Ok(there) => there,
            Err(e) => {
                return Placement::Failed(reason(
                    LIBRARY_READ_FAILED,
                    json!({ "path": to.lib().as_str(), "why": e.to_string() }),
                ))
            }
        };
        let (folder, onto_folder) = (kind == EntryKind::Folder, there == EntryKind::Folder);
        match choice {
            _ if folder && onto_folder => match merge_refused {
                None => self.merge(from, to, choice, catalog, mounts, step),
                Some(code) => Placement::Conflict(reason(
                    code,
                    json!({ "path": from.lib().as_str(), "to": to.lib().as_str() }),
                )),
            },
            OnConflict::Skip => Placement::Skipped(to.lib()),
            OnConflict::KeepBoth => self.keep_both(from, to, kind, step),
            OnConflict::Overwrite if folder != onto_folder => Placement::Conflict(reason(
                KIND_MISMATCH,
                json!({ "path": from.lib().as_str(), "to": to.lib().as_str() }),
            )),
            OnConflict::Overwrite => self.overwrite(from, to, kind, catalog, mounts, step),
        }
    }

    /// Places `from` at the first free keep-both name of `to` (`name (2)`, `name (3)` … — [`kept_name`]).
    fn keep_both(
        &self,
        from: &Side,
        to: &Side,
        kind: EntryKind,
        step: &mut Step<'_, '_>,
    ) -> Placement {
        for n in 2..=KEEP_BOTH_TRIES {
            let next = to.at(kept_name(&to.rest, n, kind != EntryKind::Folder));
            match self.store.rename(&from.disk, &next.disk) {
                Ok(()) => {
                    step.moves.moved(from, &next, kind, false);
                    return Placement::Moved {
                        to: next,
                        trashed: None,
                    };
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Placement::Failed(rename_failed(&from.lib(), &next.lib(), &e)),
            }
        }
        Placement::Conflict(name_taken(&to.lib()))
    }

    /// Overwrites `to` with `from` (ADR-0339 decision 1): the entry at `to` — spelled as the catalog spells it when
    /// that is the same entry — goes to its mount's trash ([`Trashing::put`]), then `from` takes the name.
    /// When that rename fails the displaced entry is renamed back; when that fails too, the item fails naming the trash
    /// row it is in and the name it left.
    #[allow(clippy::too_many_arguments)]
    fn overwrite(
        &self,
        from: &Side,
        to: &Side,
        kind: EntryKind,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Placement {
        let to = self.spelled_side(to, catalog, mounts);
        let store = &*self.store;
        let put = step
            .trashing
            .put(store, &to.mount, &to.rest, &to.disk, &to.lib());
        let (address, id) = match put {
            Ok(displaced) => displaced,
            Err(reason) => return Placement::Failed(reason),
        };
        let e = match self.store.rename(&from.disk, &to.disk) {
            Ok(()) => {
                step.moves.displaced.push(to.lib());
                step.moves.moved(from, &to, kind, false);
                return Placement::Moved {
                    to,
                    trashed: Some(address),
                };
            }
            Err(e) => e,
        };
        let failed = rename_failed(&from.lib(), &to.lib(), &e);
        match step.trashing.take_back(store, &to, &id) {
            Ok(()) => Placement::Failed(failed),
            Err(back) => {
                step.moves.displaced.push(to.lib());
                tracing::warn!(
                    path = to.lib().as_str(),
                    bundle = id.as_str(),
                    "library: an overwritten entry stays in the trash: {back}"
                );
                let mut args = failed.args.clone();
                args["trashed"] = json!({
                    "mount": address.mount,
                    "bundle": address.bundle,
                    "path": address.path,
                });
                args["put_back"] = json!(back.to_string());
                Placement::Failed(Reason { args, ..failed })
            }
        }
    }

    /// `side` spelled as the catalog spells it when that is the same disk entry
    /// ([`LibraryService::same_entry_spelling`]) — the name a trash row keeps and a restore brings back.
    fn spelled_side(&self, side: &Side, catalog: &Catalog, mounts: &MountsNow) -> Side {
        let given = side.lib();
        let respelled = catalog_spelling(catalog, &given);
        let (spelled, disk) =
            self.same_entry_spelling(mounts, &given, side.disk.clone(), respelled);
        match mounts.locate(&spelled) {
            Some((mount, Some(rest))) => Side {
                mount: mount.clone(),
                rest,
                disk,
            },
            _ => side.clone(),
        }
    }

    /// Merges the folder `from` into the same-name folder `to`: each entry placed by the same rules
    /// ([`LibraryService::place`], `choice` for each collision), then `from` removed empty-only (ADR-0409 M7) — a
    /// folder left holding a skipped or failed entry stays, one whose removal fails is named in `left`. A name that is
    /// no library name stays where it is. A skill or hook folder's marker (`SKILL.md`, `hooks.json`) goes last, and
    /// stays (left [`SKILL_UNCONFIRMED`] · [`HOOK_UNCONFIRMED`]) when the judgement did not confirm that leave
    /// (`Step.leaves`) and an entry stayed behind while the file would move (its name free at `to`, or keep-both, or
    /// an overwrite of its kind), or it would take a keep-both name (T-125), or a hook's would move into a folder its
    /// arrival makes no hook (ADR-0420 decision 14); one that would stay anyway is placed and answers its own reason.
    /// Such an unconfirmed marker is placed without keep-both numbering: a name taken after the check keeps it where it
    /// is, left with its code. The checks are check-then-call (ADR-0409): a `SKILL.md` another process makes at `to`
    /// between the listing and the rename lets an unconfirmed `hooks.json` move. A folder whose entries all moved maps to `to` only when its marker became `to`'s —
    /// also when its removal fails; what the catalog still holds in it leaves only when it was removed.
    ///
    /// [`SKILL_UNCONFIRMED`]: super::SKILL_UNCONFIRMED
    /// [`HOOK_UNCONFIRMED`]: super::HOOK_UNCONFIRMED
    fn merge(
        &self,
        from: &Side,
        to: &Side,
        choice: OnConflict,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Placement {
        // A folder with a dot or temp name holds no item: nothing in it is classified.
        for side in [from, to] {
            let folder = side.lib();
            if admits_inside(&folder) {
                step.moves.folders.push(folder);
            }
        }
        let mut entries = match self.store.list(&from.disk) {
            Ok(entries) => entries,
            Err(e) => {
                return Placement::Failed(reason(
                    LIBRARY_READ_FAILED,
                    json!({ "path": from.lib().as_str(), "why": e.to_string() }),
                ))
            }
        };
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        // ADR-0339: a reference to the folder itself names its skill — it follows only where that skill's `SKILL.md`
        //   went (under keep-both, or left behind, the destination is another skill or none). ADR-0420: a hook's the
        //   same, where its `hooks.json` went.
        let marker = match catalog.get(&key(&from.lib())).map(|item| &item.content) {
            Some(ItemContent::Skill { file_name, .. }) => Some((Marker::Skill, file_name.as_str())),
            Some(ItemContent::Hook { file_name, .. }) => Some((Marker::Hook, file_name.as_str())),
            _ => None,
        };
        let marker_file = marker.map(|(_, name)| name);
        // ADR-0339 M110: the marker goes last, so whether anything stays behind is known before it leaves.
        if let Some(at) = entries
            .iter()
            .position(|(name, _)| marker_file.is_some() && name.to_str() == marker_file)
        {
            let last = entries.remove(at);
            entries.push(last);
        }
        let mut marker_moved = false;
        let mut stays = false;
        for (name, kind) in entries {
            let sides = name
                .to_str()
                .and_then(|name| Some((from.child(name)?, to.child(name)?)));
            let Some((inner, into)) = sides else {
                stays = true;
                let at = escape_controls(&format!(
                    "{}/{}",
                    from.lib().as_str(),
                    name.to_string_lossy()
                ))
                .to_string();
                let why = reason(
                    ITEM_PATH_INVALID,
                    json!({ "path": at, "why": "a name that is no library name" }),
                );
                step.left.push((at, why));
                continue;
            };
            let is_marker_file = marker_file.is_some() && name.to_str() == marker_file;
            // ADR-0339 M110 · ADR-0409 decision 2 · ADR-0420 decision 14: a skill or hook left behind that the judgement
            //   did not plan (an earlier item of the call or a failed entry changed what stays) keeps its marker —
            //   nothing unasked leaves it. A marker that stays anyway (taken under skip, a folder there under overwrite)
            //   keeps its own reason. T-125: one that would take a keep-both name unplanned stays too.
            let unconfirmed = marker
                .filter(|_| is_marker_file && !step.leaves.contains(&key(&inner.lib())))
                .map(|(marker, _)| marker.unconfirmed());
            let into_no_hook = || match marker {
                Some((Marker::Hook, file)) => !self.is_hook_folder(&to.disk, Some(file)),
                _ => false,
            };
            if let Some(code) = unconfirmed.filter(|_| {
                (stays && !self.stays_anyway(&into, kind, choice))
                    || (choice == OnConflict::KeepBoth && self.store.stat(&into.disk).is_ok())
                    || (!self.stays_anyway(&into, kind, choice) && into_no_hook())
            }) {
                stays = true;
                let at = inner.lib().as_str().to_owned();
                let why = reason(code, json!({ "path": at }));
                step.left.push((at, why));
                continue;
            }
            // ADR-0415 decision 3: an unconfirmed marker is never numbered — a name another process took since the stat
            //   above keeps it where it is.
            let kept = unconfirmed.filter(|_| choice == OnConflict::KeepBoth);
            let on_conflict = match kept {
                Some(_) => None,
                None => Some(choice),
            };
            match self.place(&inner, &into, kind, on_conflict, catalog, mounts, step) {
                Placement::Moved {
                    to: placed,
                    trashed,
                } => {
                    // Still its marker by name — keep-both may have numbered it.
                    marker_moved |= is_marker_file
                        && Marker::of_file(placed.rest.file_name())
                            == marker.map(|(marker, _)| marker);
                    step.trashed.extend(trashed);
                }
                Placement::Merged { emptied } => stays |= !emptied,
                Placement::Skipped(at) => {
                    stays = true;
                    step.left
                        .push((inner.lib().as_str().to_owned(), name_taken(&at)));
                }
                Placement::Conflict(_) if kept.is_some() => {
                    stays = true;
                    let at = inner.lib().as_str().to_owned();
                    let code = kept.expect("matched as some");
                    step.left
                        .push((at.clone(), reason(code, json!({ "path": at }))));
                }
                Placement::Conflict(why) | Placement::Failed(why) => {
                    stays = true;
                    step.left.push((inner.lib().as_str().to_owned(), why));
                }
            }
        }
        let emptied = !stays
            && match self.store.remove_dir(&from.disk) {
                Ok(()) => true,
                Err(e) => {
                    let args = json!({ "path": from.lib().as_str(), "why": e.to_string() });
                    step.left.push((
                        from.lib().as_str().to_owned(),
                        reason(LIBRARY_WRITE_FAILED, args),
                    ));
                    false
                }
            };
        if emptied {
            step.moves.emptied.push(from.lib());
        }
        // ADR-0420: a hook's `hooks.json` makes `to` a hook only when `to` holds no `SKILL.md` (a listing that fails:
        //   not known to be one — its references stay).
        if marker_moved && matches!(marker, Some((Marker::Hook, _))) {
            marker_moved = self.is_hook_folder(&to.disk, None);
        }
        // ADR-0339: everything moved and the skill's `SKILL.md` became `to`'s — the skill is `to` now, whether or
        //   not the empty folder could be removed (one left is re-classified as no skill). The same for a hook.
        if !stays && marker_moved {
            step.moves.moved(from, to, EntryKind::Folder, true);
        }
        Placement::Merged { emptied }
    }

    /// Whether the folder at `disk` is a hook by the files directly in it, with `adding` among them (a no-follow
    /// listing, `folder_marker` — a `SKILL.md` makes a skill); a listing that fails: not known to be one.
    // ADR-0420
    pub(super) fn is_hook_folder(&self, disk: &Path, adding: Option<&str>) -> bool {
        self.store.list(disk).is_ok_and(|listed| {
            let names = listed
                .iter()
                .filter(|(_, kind)| *kind == EntryKind::File)
                .filter_map(|(name, _)| name.to_str());
            matches!(
                folder_marker(names.chain(adding)),
                Some((ItemKind::Hook, _))
            )
        })
    }

    /// Whether a merge's entry `into` (of `kind`) would stay where it is under `choice` by what is at its destination
    /// (a no-follow stat): a taken name under skip, a folder onto a file or the reverse under overwrite. A stat that
    /// fails other than by absence: not known to stay.
    fn stays_anyway(&self, into: &Side, kind: EntryKind, choice: OnConflict) -> bool {
        match self.store.stat(&into.disk) {
            Ok(there) => match choice {
                OnConflict::Skip => true,
                OnConflict::KeepBoth => false,
                OnConflict::Overwrite => {
                    (kind == EntryKind::Folder) != (there == EntryKind::Folder)
                }
            },
            Err(_) => false,
        }
    }
}

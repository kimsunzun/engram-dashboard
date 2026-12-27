//! The items copied before the ticket — a move's across volumes, and every copy (`copies.rs`): the volume probe, the staging
//! copy, and what becomes of a staging. The lone-marker judgement = `moves.rs`, an item on one volume = `placing.rs`, the
//! catalog and the references after it = `catalog_update.rs`, `reference_fix.rs`.
//!
//! - **Move across volumes** (ADR-0409 decisions 5 and 12–14, M13, M14 · ADR-0400 decision 25): before the plan, a
//!   volume probe per (item's folder, destination folder) pair — none for a rename in its own folder — tells which
//!   items cross (an empty folder made under a base temp name beside the item, renamed without replacing into the
//!   destination folder, removed empty-only; `CrossesDevices` = another volume, any other failure fails the item). For
//!   such an item both mounts' `.trash` must be usable (`trash-unusable`), and a taken destination name is answered
//!   before any copy — no `on_conflict` `name-exists`, skip skipped, a kind mismatch under overwrite, and a same-name
//!   folder, which is never merged across volumes, [`CROSSES_VOLUMES`]. After the plan, outside every lock, the item is
//!   copied into a staging under a base temp name in the destination folder (`LibraryStore::copy_tree`: create-new,
//!   every entry, a link inside refuses [`LINKS_INSIDE`] with nothing copied, tags before bytes, each file read only
//!   through a handle checked to be the file listed, hashes while copying, modified times and permissions kept); then
//!   the waiting count and the ticket. In the hold: the root generation the copy was made under
//!   ([`TARGET_MOUNT_CHANGED`]), both `.trash` judged again, the item listed again and compared entry by entry and its
//!   racy files hashed again ([`SOURCE_CHANGED`], the item gone included) — a change keeps both, the staging named by
//!   its virtual path as made (`staging`) and its disk path (`staging_disk`), and so does a hash that cannot be read —;
//!   the staging placed by the no-replace rename and `on_conflict` as an item on one volume (overwrite: the entry there
//!   into its trash first, renamed back when the staging cannot take its name); then the original into its own mount's
//!   `.trash` (the answer's `original`), and the pair followed by the catalog and the references as on one volume. A
//!   copy that failed part-way (the answer naming the entry it stopped at — `not_copied`), or a staging that does not
//!   take its place (skipped: [`Skip::TakenDuringCopy`] names it), goes into the destination mount's `.trash` as a
//!   staging row (`staging_row`); one that cannot go there stays, named, with the trash step's refusal (`staging_kept`
//!   — `trash-not-reserved` …), as does a staging when an overwrite's entry could not be renamed back. A refusal of the
//!   whole call inside the hold — a stale `root_generation`, which the hold compares itself once anything was copied,
//!   or the lone-marker judgement — first does the same with every staging (one whose mount is no longer registered at
//!   the folder it was copied into stays) and names them in its `args` (`stagings`). An original that cannot be trashed
//!   leaves its copy in place: no pair, the copy walked into the catalog after the hold, both paths answered (`copy`).
//!   An item on one volume whose rename in the hold answers another volume (the probe went stale) fails
//!   [`TARGET_MOUNT_CHANGED`].
// ADR-0365
// ADR-0377
// ADR-0400 decision 25
// ADR-0409
// ADR-0416

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_base::file::temp_path;
use engram_dashboard_platform::fs::{path_key, same_path, PathKey};
use serde_json::json;

use super::placing::{name_taken, taken_answer, Placed, Placement, Step};
use super::trashing::Trashing;
use super::{
    address_json, not_found_reason, reason, reason_of, Moved, OnConflict, Outcome, Request, Side,
    Skip, TrashAddress, CROSSES_VOLUMES, LINKS_INSIDE, SOURCE_CHANGED, TARGET_MOUNT_CHANGED,
};
use crate::catalog::{is_racy, key, Catalog};
use crate::edit::LIBRARY_WRITE_FAILED;
use crate::gate::NOT_FOUND;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{virtual_path, Mount, MountPath};
use crate::path::LibPath;
use crate::store::{CopyFailure, EntryKind, TreeCopy, NO_REPLACE_UNSUPPORTED};
use crate::{Hold, LibraryRefusal, LibraryService, MountsNow, PATH_THROUGH_LINK};

/// How many base temp names a volume probe or a staging copy draws before giving up on taken names.
const TEMP_DRAWS: usize = 16;

/// The names a volume probe's and a staging's temp names are drawn from (`<base>.tmp<pid>.<n>`) — short and fixed, so an
/// item whose name is near the length limit still gets one; [`Staged::intended`] keeps the name a staging is meant for.
const PROBE_BASE: &str = "engram-probe";
const STAGING_BASE: &str = "engram-staging";

/// An item copied before its ticket — a move's across volumes, or a copy's: its staging (a base temp name in the destination folder — its mount,
/// path and disk path), the path in that mount it is meant for, the root generation the copy was made under, and what
/// the copy saw — or the failure that stopped it after the staging was made, with the entry it stopped at below the
/// item ([`CopyFailure::Failed`]'s `at`).
pub(super) struct Staged {
    pub(super) mount: Mount,
    pub(super) rest: MountPath,
    pub(super) disk: PathBuf,
    pub(super) intended: MountPath,
    generation: u64,
    copy: Result<TreeCopy, (io::Error, PathBuf)>,
}

impl Staged {
    pub(super) fn lib(&self) -> LibPath {
        virtual_path(&self.mount.name, Some(&self.rest))
    }

    /// The staging as a move's source side.
    pub(super) fn side(&self) -> Side {
        Side {
            mount: self.mount.clone(),
            rest: self.rest.clone(),
            disk: self.disk.clone(),
        }
    }
}

/// Where a staging copy reads its item ([`LibraryService::copy_source`]): the tree at `disk` below `root`, the item's
/// mount folder.
pub(super) struct Source {
    root: PathBuf,
    pub(super) disk: PathBuf,
}

/// `why` naming a staging (a move's across volumes, or a copy's) that stays where it was made ([`named_staging`]).
pub(super) fn kept(why: Reason, staged: &Staged) -> Reason {
    named_staging(why, &staged.lib(), &staged.disk)
}

/// `why` naming a staging that stays where it was made: `staging` — its virtual path `lib` as made, which after a
/// mount change may name another place or none — and `staging_disk`, its disk path, which no mount change moves.
fn named_staging(mut why: Reason, lib: &LibPath, disk: &Path) -> Reason {
    why.args["staging"] = json!(lib.as_str());
    why.args["staging_disk"] = json!(escape_controls(&disk.to_string_lossy()).to_string());
    why
}

/// The virtual path of the tree entry `rel` below the item `path` (`path` itself for an empty `rel`), control
/// characters escaped.
fn below_item(path: &LibPath, rel: &Path) -> String {
    let names: Vec<String> = rel
        .components()
        .map(|name| name.as_os_str().to_string_lossy().into_owned())
        .collect();
    let spelled = match names.is_empty() {
        true => path.as_str().to_owned(),
        false => format!("{}/{}", path.as_str(), names.join("/")),
    };
    escape_controls(&spelled).to_string()
}

impl LibraryService {
    /// The volume probe (ADR-0409 decision 13), before the ticket and holding no lock: for each item moving to another
    /// folder, once per (item's folder, destination folder) pair — none for a rename in its own folder —, an empty
    /// folder is made create-new under a base temp name beside the item, renamed without replacing into the
    /// destination folder and removed there empty-only. `CrossesDevices` marks the item `crosses` (the probe is removed
    /// beside the item); another failure fails the item with its code (a probe that cannot be removed stays — a
    /// leftover temp). An item that is not there or does not pass the link admission, or whose destination folder does
    /// not or is no real folder, is not probed: the hold answers it.
    pub(super) fn probe_volumes(
        &self,
        requests: &mut Vec<Request>,
        outcomes: &mut [Option<Outcome<Moved>>],
    ) {
        let mounts = self.gate.with_read(|state| state.mounts.clone());
        // Per (item's folder, destination folder): crosses, or the probe's failure.
        let mut probed: HashMap<(PathKey, PathKey), Result<bool, (io::ErrorKind, String)>> =
            HashMap::new();
        requests.retain_mut(|request| {
            let (from, into) = (
                request.path.parent().expect("an item lies in a folder"),
                request
                    .dest
                    .parent()
                    .expect("a destination lies in a folder"),
            );
            if key(&from) == key(&into) {
                return true;
            }
            let Ok(item) = self.admit(&mounts, &request.path) else {
                return true;
            };
            let into_disk = match into.parent() {
                None => mounts.disk_path(&into),
                Some(_) => self
                    .admit(&mounts, &into)
                    .ok()
                    .filter(|disk| matches!(self.store.stat(disk), Ok(EntryKind::Folder))),
            };
            let (Some(into_disk), Ok(_)) = (into_disk, self.store.stat(&item)) else {
                return true;
            };
            let beside = item
                .parent()
                .expect("an item's disk path lies in its folder");
            let verdict = probed
                .entry((path_key(beside), path_key(&into_disk)))
                .or_insert_with(|| {
                    self.probe(&item, &into_disk)
                        .map_err(|e| (e.kind(), e.to_string()))
                });
            match verdict {
                Ok(crosses) => {
                    request.stages = *crosses;
                    true
                }
                Err((kind, why)) => {
                    let args =
                        json!({ "path": request.path.as_str(), "to": into.as_str(), "why": why });
                    let code = match kind {
                        io::ErrorKind::Unsupported => NO_REPLACE_UNSUPPORTED,
                        _ => LIBRARY_WRITE_FAILED,
                    };
                    tracing::warn!(
                        path = request.path.as_str(),
                        "library move: volume probe failed: {}",
                        escape_controls(why)
                    );
                    outcomes[request.at] = Some(Outcome::Failed(reason(code, args)));
                    false
                }
            }
        });
    }

    /// One volume probe (module header): whether the folder `into` lies on another volume than the folder holding
    /// `item` — an empty folder made under a fresh base temp name of [`PROBE_BASE`] beside it, renamed into `into`
    /// without replacing, then removed empty-only wherever it is. A taken temp name, beside the item or in `into`, draws
    /// another.
    fn probe(&self, item: &Path, into: &Path) -> io::Result<bool> {
        for _ in 0..TEMP_DRAWS {
            let probe = temp_path(&item.with_file_name(PROBE_BASE))?;
            match self.store.create_dir(&probe) {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
            let there = into.join(probe.file_name().expect("a temp path has a name"));
            let (left, crosses) = match self.store.rename(&probe, &there) {
                Ok(()) => (there, Ok(false)),
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => (probe, Ok(true)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (probe, Err(None)),
                Err(e) => (probe, Err(Some(e))),
            };
            // ADR-0409: only what Engram made — the probe is this call's and empty.
            if let Err(e) = self.store.remove_dir(&left) {
                tracing::warn!(
                    path = %escape_controls(&left.to_string_lossy()),
                    "library move: volume probe left: {e}"
                );
            }
            match crosses {
                Ok(crosses) => return Ok(crosses),
                Err(None) => continue,
                Err(Some(e)) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "every volume probe name drawn was taken",
        ))
    }

    /// Before any copy, each item crossing volumes (ADR-0409 decisions 5 and 12): the destination mount's `.trash` (a
    /// copy that fails goes there) and the item's own mount's (its original goes there) checked without following —
    /// unusable `trash-unusable`, nothing copied —, then its destination name stat'ed without following: a taken name
    /// answers as the hold would, without a copy — no `on_conflict` `name-exists`, skip skipped, a file onto a folder or
    /// the reverse under overwrite [`KIND_MISMATCH`] — and a same-name folder is not merged across volumes
    /// [`CROSSES_VOLUMES`]. A name free, or a stat or admission that does not answer, is left to the copy and the hold.
    ///
    /// [`KIND_MISMATCH`]: super::KIND_MISMATCH
    pub(super) fn refuse_crossing(
        &self,
        requests: &mut Vec<Request>,
        outcomes: &mut [Option<Outcome<Moved>>],
        on_conflict: Option<OnConflict>,
    ) {
        let mounts = self.gate.with_read(|state| state.mounts.clone());
        requests.retain(|request| {
            if !request.stages {
                return true;
            }
            let refused = || -> Option<Outcome<Moved>> {
                let (from_mount, _) = mounts.locate(&request.path)?;
                let (to_mount, _) = mounts.locate(&request.dest)?;
                if let Some(unusable) = self
                    .unusable_trash(to_mount)
                    .or_else(|| self.unusable_trash(from_mount))
                {
                    return Some(Outcome::Failed(unusable));
                }
                let there = self
                    .store
                    .stat(&self.admit(&mounts, &request.dest).ok()?)
                    .ok()?;
                let kind = self
                    .store
                    .stat(&self.admit(&mounts, &request.path).ok()?)
                    .ok()?;
                taken_answer(request, kind, there, on_conflict, CROSSES_VOLUMES)
            };
            match refused() {
                Some(outcome) => {
                    outcomes[request.at] = Some(outcome);
                    false
                }
                None => true,
            }
        });
    }

    /// The copies of the items that stage — a move's crossing volumes, every copy's (ADR-0409 decision 12) —, before the
    /// ticket and holding no lock: each into a staging under a fresh base temp name of [`STAGING_BASE`] in the
    /// destination folder ([`LibraryService::copy_from`] — create-new, links refused, tags before bytes, files read only
    /// as listed, hashes, modified times and permissions kept); a taken temp name draws another. Links fail the item
    /// [`LINKS_INSIDE`] and a copy that failed before making anything fails it with its code (`not_copied` = the item) —
    /// nothing to clean; a copy that failed after is carried to the hold, whose trash step takes its staging. Answers
    /// each staged item's [`Staged`], by where it was given.
    pub(super) fn stage<T>(
        &self,
        requests: &mut Vec<Request>,
        outcomes: &mut [Option<Outcome<T>>],
        generation: u64,
    ) -> HashMap<usize, Staged> {
        let mounts = self.gate.with_read(|state| state.mounts.clone());
        let mut staged = HashMap::new();
        requests.retain(|request| {
            if !request.stages {
                return true;
            }
            let failed = |e: &io::Error| {
                let args =
                    json!({ "path": request.path.as_str(), "to": request.dest.as_str(), "why": e.to_string() });
                match e.kind() {
                    io::ErrorKind::NotFound => not_found_reason(request.path.as_str()),
                    // ADR-0365: a name on the way to the item became a link or no folder during the copy.
                    io::ErrorKind::NotADirectory => {
                        reason(PATH_THROUGH_LINK, json!({ "path": request.path.as_str() }))
                    }
                    _ => reason(LIBRARY_WRITE_FAILED, args),
                }
            };
            let made = || -> Result<Staged, Reason> {
                let source = self.copy_source(&mounts, &request.path)?;
                let to = self.admit(&mounts, &request.dest).map_err(reason_of)?;
                let Some((mount, Some(intended))) = mounts.locate(&request.dest) else {
                    return Err(not_found_reason(request.dest.as_str()));
                };
                for _ in 0..TEMP_DRAWS {
                    let disk = temp_path(&to.with_file_name(STAGING_BASE)).map_err(|e| failed(&e))?;
                    let copy = match self.store.copy_tree(&source.root, &source.disk, &disk) {
                        Ok(copy) => Ok(copy),
                        Err(CopyFailure::Links(links)) => {
                            let links: Vec<String> = links
                                .iter()
                                .map(|rel| below_item(&request.path, rel))
                                .collect();
                            let args = json!({ "path": request.path.as_str(), "links": links });
                            let why = reason(LINKS_INSIDE, args);
                            // A staging the copy made and could not remove again (a built-in virtual folder's) stays,
                            //   named as every kept staging is.
                            let gone = matches!(
                                self.store.stat(&disk),
                                Err(e) if e.kind() == io::ErrorKind::NotFound
                            );
                            if gone {
                                return Err(why);
                            }
                            let rest = MountPath::from_disk(&mount.folder, &disk)
                                .expect("a temp name in a folder of the mount is a path in it");
                            let lib = virtual_path(&mount.name, Some(&rest));
                            return Err(named_staging(why, &lib, &disk));
                        }
                        Err(CopyFailure::Failed {
                            error, made: false, ..
                        }) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                        Err(CopyFailure::Failed {
                            error,
                            made: false,
                            at,
                        }) => {
                            let mut why = failed(&error);
                            if why.code != NOT_FOUND {
                                why.args["not_copied"] = json!(below_item(&request.path, &at));
                            }
                            return Err(why);
                        }
                        Err(CopyFailure::Failed {
                            error,
                            made: true,
                            at,
                        }) => {
                            tracing::warn!(
                                path = request.path.as_str(),
                                at = below_item(&request.path, &at),
                                "library staging copy failed part-way: {error}"
                            );
                            Err((error, at))
                        }
                    };
                    let rest = MountPath::from_disk(&mount.folder, &disk)
                        .expect("a temp name in a folder of the mount is a path in it");
                    return Ok(Staged {
                        mount: mount.clone(),
                        rest,
                        disk,
                        intended,
                        generation,
                        copy,
                    });
                }
                let taken = io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "every staging name drawn was taken",
                );
                Err(failed(&taken))
            };
            match made() {
                Ok(made) => {
                    staged.insert(request.at, made);
                    true
                }
                Err(why) => {
                    outcomes[request.at] = Some(Outcome::Failed(why));
                    false
                }
            }
        });
        staged
    }

    /// Where a staging copy of `path` reads it (header of `ops.rs`): a library item admitted (ADR-0365) below its mount's
    /// folder.
    pub(super) fn copy_source(
        &self,
        mounts: &crate::mounts::Mounts,
        path: &LibPath,
    ) -> Result<Source, Reason> {
        let disk = self.admit(mounts, path).map_err(reason_of)?;
        let (mount, _) = mounts
            .locate(path)
            .expect("an admitted path lies in a registered mount");
        Ok(Source {
            root: mount.folder.clone(),
            disk,
        })
    }

    /// Why a staged item cannot be placed in its hold, before its checks (`None` = it can): the mount registrations
    /// changed since its copy (ADR-0377 — the copy was made where the mounts were: [`TARGET_MOUNT_CHANGED`], it stays
    /// where it is, named), or its copy failed part-way (ADR-0409 M14 · ADR-0400 decision 25 — into the destination
    /// mount's trash, the answer naming the entry it stopped at: it and what follows were not copied).
    pub(super) fn unready(
        &self,
        request: &Request,
        staging: &Staged,
        trashing: &mut Trashing<'_, '_>,
    ) -> Option<Reason> {
        if self.gate.numbers().root != staging.generation {
            let args = json!({ "path": request.path.as_str(), "to": request.dest.as_str() });
            return Some(kept(reason(TARGET_MOUNT_CHANGED, args), staging));
        }
        let Err((e, at)) = &staging.copy else {
            return None;
        };
        let args = json!({
            "path": request.path.as_str(),
            "to": request.dest.as_str(),
            "why": e.to_string(),
            "not_copied": below_item(&request.path, at),
        });
        Some(self.discard_staging(staging, trashing, reason(LIBRARY_WRITE_FAILED, args)))
    }

    /// Moves one checked item across volumes (module header): its copy verified ([`LibraryService::verify`] — a change
    /// keeps both), its staging placed at the destination ([`LibraryService::place_copy`] — `on_conflict` as a
    /// same-volume move's, never a merge), then its original moved into its own mount's trash (ADR-0400 decision 25)
    /// and the pair recorded as a same-volume move's. A staging that does not take its place goes to the destination
    /// mount's trash ([`LibraryService::discard_staging`]) — it stays when an overwrite could not put the displaced
    /// entry back (the answer names both); an original that cannot be trashed leaves the copy in place too: no pair, the
    /// copy walked into the catalog after the hold, the answer naming both paths.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_staged(
        &self,
        item: &Placed,
        staged: &Staged,
        on_conflict: Option<OnConflict>,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Outcome<Moved> {
        let Ok(copy) = &staged.copy else {
            unreachable!("a failed copy is answered before the item is placed");
        };
        let given = item.request.path.as_str();
        if step.moves.changed(&item.from.lib()) {
            let why = not_found_reason(given);
            return Outcome::Failed(self.discard_staging(staged, &mut step.trashing, why));
        }
        // ADR-0409 decision 12: any change keeps both.
        if let Err(why) = self.verify(&item.from, copy) {
            return Outcome::Failed(kept(why, staged));
        }
        let placed = self.place_copy(
            &staged.side(),
            &item.to,
            item.kind,
            on_conflict,
            CROSSES_VOLUMES,
            catalog,
            mounts,
            step,
        );
        let (to, trashed) = match self.settle_staging(placed, staged, given, &mut step.trashing) {
            Ok(placed) => placed,
            Err(outcome) => return outcome,
        };
        let from = &item.from;
        // ADR-0400 decision 25: the original goes into its own mount's trash.
        match step.trashing.put(
            &*self.store,
            &from.mount,
            &from.rest,
            &from.disk,
            &from.lib(),
        ) {
            Ok((original, _)) => {
                step.moves.moved(from, &to, item.kind, false);
                Outcome::Done(Moved {
                    to: to.lib().as_str().to_owned(),
                    trashed: trashed.into_iter().collect(),
                    left: Vec::new(),
                    original: Some(original),
                })
            }
            Err(mut why) => {
                // ADR-0409 M3: both stay — the copy's range enters the catalog by a walk and its folder is
                //   re-classified; the references stay on the original.
                tracing::warn!(
                    path = given,
                    "library move: original kept beside its copy: {}",
                    why.code
                );
                step.walks.push(to.lib());
                step.moves.folders.extend(to.lib().parent());
                why.args["copy"] = json!(to.lib().as_str());
                if let Some(row) = trashed {
                    why.args["trashed"] = address_json(&row);
                }
                Outcome::Failed(why)
            }
        }
    }

    /// A staging's placement as its item's answer: placed — the side it took and an overwrite's trash row —, or the
    /// item's outcome, the staging going into its destination mount's trash ([`LibraryService::discard_staging`];
    /// skipped: [`Skip::TakenDuringCopy`] names it), except when an overwrite could not put its displaced entry back:
    /// then the staging stays and both are named. A refusal about the staging names the item as `given`.
    pub(super) fn settle_staging<T>(
        &self,
        placed: Placement,
        staged: &Staged,
        given: &str,
        trashing: &mut Trashing<'_, '_>,
    ) -> Result<(Side, Option<TrashAddress>), Outcome<T>> {
        let named = |mut why: Reason| {
            if why.args["path"] == json!(staged.lib().as_str()) {
                why.args["path"] = json!(given);
            }
            why
        };
        Err(match placed {
            Placement::Moved { to, trashed } => return Ok((to, trashed)),
            Placement::Skipped(at) => {
                let why = self.discard_staging(staged, trashing, name_taken(&at));
                let mut staging = why.args;
                if let Some(args) = staging.as_object_mut() {
                    args.remove("path");
                }
                Outcome::Skipped(Skip::TakenDuringCopy {
                    path: at.as_str().to_owned(),
                    staging,
                })
            }
            Placement::Conflict(why) => {
                Outcome::Conflict(self.discard_staging(staged, trashing, named(why)))
            }
            // `overwrite`: the displaced entry stays in the trash — the staging stays too, both named.
            Placement::Failed(why) if why.args.get("put_back").is_some() => {
                Outcome::Failed(kept(named(why), staged))
            }
            Placement::Failed(why) => {
                Outcome::Failed(self.discard_staging(staged, trashing, named(why)))
            }
            Placement::Merged { .. } => unreachable!("a staging is never merged"),
        })
    }

    /// Whether the item at `from` is still what `copy` copied (ADR-0409 decision 12): listed again without following
    /// and compared entry by entry — an entry added or removed, a kind or a tag changed —, then each file whose tag was
    /// racy when the copy listed it (the catalog's racy rule) hashed again and compared: only those can hide a same-size
    /// edit behind an equal tag; a file no longer the one listed (`LibraryStore::content_hash` — a link on the way, its
    /// name now a link or folder, another tag) is read not at all. `Err` = [`SOURCE_CHANGED`] (the item gone
    /// included), or a listing or hash that failed `library-read-failed`.
    fn verify(&self, from: &Side, copy: &TreeCopy) -> Result<(), Reason> {
        let path = from.lib();
        let changed = || reason(SOURCE_CHANGED, json!({ "path": path.as_str() }));
        // A name on the way that is no longer a real folder (`NotADirectory`) is a change too.
        let unread = |e: io::Error| match e.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => changed(),
            _ => reason(
                LIBRARY_READ_FAILED,
                json!({ "path": path.as_str(), "why": e.to_string() }),
            ),
        };
        let root = &from.mount.folder;
        let now = self.store.list_tree(root, &from.disk).map_err(unread)?;
        let same = now.len() == copy.entries.len()
            && now
                .iter()
                .zip(&copy.entries)
                .all(|(now, copied)| *now == copied.entry);
        if !same {
            return Err(changed());
        }
        for copied in &copy.entries {
            let (Some(tag), Some(hash)) = (copied.entry.tag, copied.hash) else {
                continue;
            };
            if !is_racy(&tag, copy.read_at) {
                continue;
            }
            let now = self
                .store
                .content_hash(root, &from.disk, &copied.entry.rel, &tag);
            if now.map_err(unread)? != Some(hash) {
                return Err(changed());
            }
        }
        Ok(())
    }

    /// Puts a staging (a move's across volumes, or a copy's) that does not take its place into its destination mount's
    /// trash as a staging row (ADR-0409 M14 — [`Trashing::put_staging`]) and names the row in `why` (`staging_row`); one that
    /// cannot go there (`trash-unusable`, `trash-not-reserved` …) stays, and `why` names it ([`kept`]) and the trash
    /// step's refusal (`staging_kept`).
    pub(super) fn discard_staging(
        &self,
        staged: &Staged,
        trashing: &mut Trashing<'_, '_>,
        mut why: Reason,
    ) -> Reason {
        match trashing.put_staging(&*self.store, staged) {
            Ok((row, _)) => {
                why.args["staging_row"] = address_json(&row);
                why
            }
            Err(refused) => {
                tracing::warn!(
                    path = staged.lib().as_str(),
                    "library staging kept: {}",
                    refused.code
                );
                let mut why = kept(why, staged);
                why.args["staging_kept"] = json!({ "code": refused.code, "args": refused.args });
                why
            }
        }
    }

    /// A whole-call refusal of a hold with items copied before it — a move's across volumes, a copy's (module header):
    /// every staging goes into its destination mount's `.trash` as a staging row ([`LibraryService::discard_staging`])
    /// while that mount is still registered at the folder it was copied into — else it stays where it was made
    /// ([`kept`]) —, except a complete copy whose item is gone (a no-follow stat says `NotFound`), which stays too: it
    /// may be all that is left of it (ADR-0409 decision 12). `stagings` in the refusal's `args` names each, per item
    /// (`path` with `staging_row`, or `staging` · `staging_disk` · `staging_kept`). Answers the refusal and the mount
    /// folders whose `.trash` was made usable.
    // ADR-0409 M14
    pub(super) fn refuse_staged(
        &self,
        refusal: LibraryRefusal,
        requests: &[Request],
        staged: &HashMap<usize, Staged>,
        mounts: &MountsNow,
        hold: &Hold,
    ) -> (LibraryRefusal, Vec<PathBuf>) {
        let LibraryRefusal::Refused { class, mut reason } = refusal else {
            unreachable!("a move's hold refuses with a reason");
        };
        let mut trashing = Trashing::new(hold);
        let mut named = Vec::new();
        for request in requests {
            let Some(staging) = staged.get(&request.at) else {
                continue;
            };
            let why = Reason {
                code: reason.code.clone(),
                args: json!({ "path": request.path.as_str() }),
                line: None,
            };
            let registered = mounts
                .locate(&staging.lib())
                .is_some_and(|(mount, _)| same_path(&mount.folder, &staging.mount.folder));
            let gone = staging.copy.is_ok()
                && self.admit(mounts, &request.path).is_ok_and(|disk| {
                    matches!(self.store.stat(&disk), Err(e) if e.kind() == io::ErrorKind::NotFound)
                });
            let why = match registered && !gone {
                true => self.discard_staging(staging, &mut trashing, why),
                false => kept(why, staging),
            };
            named.push(why.args);
        }
        reason.args["stagings"] = json!(named);
        let bundled = trashing.finish(&*self.store);
        (LibraryRefusal::Refused { class, reason }, bundled)
    }
}

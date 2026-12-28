//! Restore. The entrance rules, the hold's checks per item and the wait before the ticket = `ops.rs`.
//!
//! - **Restore** (ADR-0409 decisions 5, 6 and 9): per row `{mount, bundle, path}` — a bundle name that does not parse
//!   as an id is foreign (`not-found`); the trash folder and the bundle are checked without following (a check that
//!   fails other than by absence `library-read-failed`); the row is found in the record's existing roots (a staging
//!   root `not-restorable`, a path inside a root `inside-root`, an `other` row `not-restorable`, a root behind a link
//!   `path-through-link`) or, without a readable record, among its files and empty folders (a temp name
//!   `not-restorable`; a bundle's files are walked once per call). The destination — the same path in the same mount,
//!   spelled as the bundle holds it — is checked name by name without following before anything is made (a link on the
//!   way `path-through-link`), missing parents are made with `create_dir` one name at a time (removed again,
//!   empty-only, when the move fails), and the row is moved back by the no-replace rename: a taken name is that row's
//!   conflict — with keep-both it goes back as `name (2)`, `name (3)`… — and nothing is ever overwritten. The bundle
//!   shell is pruned after each row. The catalog gains each restored range by a folder-scoped walk after the hold —
//!   from the topmost folder the restore made, so those folders are listed too (a scan classifies it — a restored
//!   `SKILL.md` makes its folder a skill), before the answer.
//! - The trash lock is taken once, before the rows, and held to the end of the hold's body (ADR-0409 decision 14 —
//!   `trashing.rs`).
// ADR-0365
// ADR-0400 decisions 6 and 23
// ADR-0409

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::escape_controls;
use engram_dashboard_platform::fs::path_key;
use serde_json::{json, Value};

use super::placing::{numbered, KEEP_BOTH_TRIES};
use super::{
    before_hold, not_found_reason, reason, reason_of, Outcome, RestoreAnswer, RestoreItem,
    TrashAddress, INSIDE_ROOT, NOT_RESTORABLE,
};
use crate::create::NAME_EXISTS;
use crate::edit::LIBRARY_WRITE_FAILED;
use crate::format::read::ITEM_PATH_INVALID;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{admits_inside, virtual_path, Mount, MountName, MountPath};
use crate::path::LibPath;
use crate::store::{EntryKind, NameWalk, NO_REPLACE_UNSUPPORTED};
use crate::trash::{
    below, check_trash_folder, fallback_rows, prune_shell, read_record, row_path, trash_unusable,
    BundleId, FallbackRow, RecordRead, RootState, TrashUnavailable, TRASH_NOT_RESERVED,
};
use crate::{
    refuse_unusable_now, Hold, LibraryRefusal, LibraryService, MountsNow, PATH_THROUGH_LINK,
};

/// One row of a restore's hold: where it was given, its outcome and — restored — the range the catalog walks.
type Restored = (usize, Outcome<String>, Option<LibPath>);

/// The rows of each bundle a restore read without its record, by `(mount folder, bundle id)` — walked once per call.
type Fallbacks = HashMap<(PathBuf, String), io::Result<Vec<FallbackRow>>>;

/// A restore row found in its bundle: its mount, what it is and its path spelled as the bundle holds it.
struct Found {
    mount: Mount,
    kind: EntryKind,
    path: MountPath,
}

/// A restore row as given: its mount name, bundle id, path in the mount and original virtual path — or the row's
/// outcome (module header).
fn restorable(
    row: &TrashAddress,
) -> Result<(MountName, BundleId, MountPath, LibPath), Outcome<String>> {
    let invalid = |why: String| {
        Outcome::Failed(reason(
            ITEM_PATH_INVALID,
            json!({ "path": escape_controls(&row.path), "why": why }),
        ))
    };
    let mount = MountName::of_trash_row(&row.mount).map_err(|why| invalid(why.to_string()))?;
    let path = MountPath::parse(&row.path).map_err(|why| invalid(why.to_string()))?;
    let original = virtual_path(&mount, Some(&path));
    // ADR-0409 decision 6: a name that is not a bundle id is foreign.
    let Some(id) = BundleId::parse(&row.bundle) else {
        return Err(Outcome::Failed(not_found_reason(original.as_str())));
    };
    // A staging name or OS litter never goes back into the library.
    if !admits_inside(&original) {
        return Err(Outcome::Failed(reason(
            NOT_RESTORABLE,
            json!({ "path": original.as_str() }),
        )));
    }
    Ok((mount, id, path, original))
}

impl LibraryService {
    /// Restores `rows` from their bundles to the same paths in the same mounts (module header). `keep_both` = a taken
    /// name restores as `name (2)`, `name (3)` … instead of answering the row's conflict. Answers per row.
    ///
    /// Refusals of the whole call, nothing applied: no first scan applied `Unavailable` · `library-unavailable`; a stale
    /// `root_generation` `Conflict` · `root-generation-stale`. Everything else answers per row.
    // ADR-0409 decisions 5, 6, 8 and 9
    pub fn restore(
        &self,
        rows: &[TrashAddress],
        keep_both: bool,
        root_generation: Option<u64>,
    ) -> Result<RestoreAnswer, LibraryRefusal> {
        let mut outcomes: Vec<Option<Outcome<String>>> = vec![None; rows.len()];
        let mut wanted: Vec<(usize, MountName, BundleId, MountPath, LibPath)> = Vec::new();
        for (at, row) in rows.iter().enumerate() {
            match restorable(row) {
                Ok((mount, id, path, original)) => wanted.push((at, mount, id, path, original)),
                Err(outcome) => outcomes[at] = Some(outcome),
            }
        }
        if !wanted.is_empty() {
            self.first_scan_join()
                .map_err(LibraryRefusal::unavailable)?;
        }
        // ADR-0400 decision 6
        wanted.retain(
            |(at, _, _, _, original)| match self.refuse_unusable_mount(original) {
                Ok(()) => true,
                Err(refusal) => {
                    outcomes[*at] = Some(Outcome::Failed(reason_of(refusal)));
                    false
                }
            },
        );
        let mut restored = 0;
        let mut walks: Vec<LibPath> = Vec::new();
        if !wanted.is_empty() {
            before_hold();
            let done = self.change_held_at(root_generation, true, |_, mounts, hold| {
                let answer: Result<Vec<Restored>, LibraryRefusal> =
                    Ok(self.restore_in(&wanted, keep_both, mounts, hold));
                (answer, Vec::new())
            })??;
            for (at, outcome, walk) in done {
                if matches!(outcome, Outcome::Done(_)) {
                    restored += 1;
                }
                walks.extend(walk);
                outcomes[at] = Some(outcome);
            }
        }
        // ADR-0409 M3: each restored range enters the catalog by a walk, classified as a scan classifies it — from the
        //   topmost folder the restore made, so the folders it made are listed too.
        for path in &walks {
            let report = self.refresh(Some(path));
            if !report.errors.is_empty() {
                tracing::warn!(
                    path = path.as_str(),
                    errors = report.errors.len(),
                    "library restore: the walk of a restored range reported errors"
                );
            }
        }
        tracing::info!(rows = rows.len(), restored, "library restore");
        Ok(RestoreAnswer {
            items: rows
                .iter()
                .zip(outcomes)
                .map(|(row, outcome)| RestoreItem {
                    row: row.clone(),
                    outcome: outcome.expect("every row answered"),
                })
                .collect(),
        })
    }

    /// The body of a restore's hold: the trash lock taken once, then each row (module header).
    fn restore_in(
        &self,
        wanted: &[(usize, MountName, BundleId, MountPath, LibPath)],
        keep_both: bool,
        mounts: &MountsNow,
        hold: &Hold,
    ) -> Vec<Restored> {
        let held = match hold.take_trash() {
            Ok(held) => held,
            Err(TrashUnavailable::NotReserved) => {
                return wanted
                    .iter()
                    .map(|(at, _, _, _, original)| {
                        let args = json!({ "path": original.as_str() });
                        (*at, Outcome::Failed(reason(TRASH_NOT_RESERVED, args)), None)
                    })
                    .collect()
            }
            Err(TrashUnavailable::AlreadyHeld) => {
                unreachable!("a restore takes the trash lock once")
            }
        };
        let mut fallbacks = Fallbacks::new();
        let mut done = Vec::new();
        for (at, name, id, path, original) in wanted {
            let found = match self.find_row(mounts, name, id, path, original, &mut fallbacks) {
                Ok(found) => found,
                Err(outcome) => {
                    done.push((*at, outcome, None));
                    continue;
                }
            };
            let (dest, made) =
                match self.put_back(&found.mount, id, &found.path, found.kind, keep_both) {
                    Ok(back) => back,
                    Err(outcome) => {
                        done.push((*at, outcome, None));
                        continue;
                    }
                };
            if let Some(Ok(rows)) =
                fallbacks.get_mut(&(found.mount.folder.clone(), id.as_str().to_owned()))
            {
                rows.retain(|row| row.path != found.path);
            }
            if let Err(e) = prune_shell(
                &*self.store,
                &found.mount.folder,
                id,
                Some(&found.path),
                &held,
            ) {
                tracing::warn!(
                    bundle = id.as_str(),
                    "library restore: bundle shell not pruned: {e}"
                );
            }
            let back = virtual_path(&found.mount.name, Some(&dest));
            let walk = made.map_or_else(
                || back.clone(),
                |top| virtual_path(&found.mount.name, Some(&top)),
            );
            done.push((*at, Outcome::Done(back.as_str().to_owned()), Some(walk)));
        }
        done
    }

    /// Finds row `path` of bundle `id` in mount `name` (module header): where it is and what, or the row's outcome. A
    /// bundle read without its record is walked once per call (`fallbacks`).
    fn find_row(
        &self,
        mounts: &MountsNow,
        name: &MountName,
        id: &BundleId,
        path: &MountPath,
        original: &LibPath,
        fallbacks: &mut Fallbacks,
    ) -> Result<Found, Outcome<String>> {
        let failed = |code: &str, args: Value| Err(Outcome::Failed(reason(code, args)));
        let Some(mount) = mounts.get(name.as_str()).cloned() else {
            return Err(Outcome::Failed(not_found_reason(original.as_str())));
        };
        if let Err(refusal) = refuse_unusable_now(mounts, original) {
            return Err(Outcome::Failed(reason_of(refusal)));
        }
        let store = &*self.store;
        match check_trash_folder(store, &mount.folder) {
            Ok(true) => {}
            Ok(false) => return Err(Outcome::Failed(not_found_reason(original.as_str()))),
            Err(unusable) => return Err(Outcome::Failed(trash_unusable(&mount.name, &unusable))),
        }
        let is = |other: &MountPath| {
            path_key(Path::new(other.as_str())) == path_key(Path::new(path.as_str()))
        };
        let not_restorable = || failed(NOT_RESTORABLE, json!({ "path": original.as_str() }));
        let read_failed = |why: String| {
            failed(
                LIBRARY_READ_FAILED,
                json!({ "path": original.as_str(), "why": why }),
            )
        };
        match read_record(store, &mount.folder, id) {
            RecordRead::NotABundle { .. } => {
                Err(Outcome::Failed(not_found_reason(original.as_str())))
            }
            RecordRead::Failed { why } => read_failed(why),
            RecordRead::Roots(roots) => {
                if let Some(root) = roots.iter().find(|root| is(&root.root.path)) {
                    if root.root.staging.is_some() {
                        return not_restorable();
                    }
                    return match &root.state {
                        // The record's spelling: the row goes back under the names it had.
                        RootState::Present(kind) => Ok(Found {
                            kind: *kind,
                            path: root.root.path.clone(),
                            mount,
                        }),
                        RootState::ThroughLink => {
                            failed(PATH_THROUGH_LINK, json!({ "path": original.as_str() }))
                        }
                        RootState::Failed(why) => read_failed(why.clone()),
                    };
                }
                if let Some(root) = roots.iter().find(|root| below(path, &root.root.path)) {
                    return failed(
                        INSIDE_ROOT,
                        json!({ "path": original.as_str(), "root": root.root.path.as_str() }),
                    );
                }
                match store.check_names(&mount.folder, &row_path(id, path)) {
                    // An `other` row.
                    Ok(NameWalk::Present(_)) => not_restorable(),
                    Ok(NameWalk::Link(_)) => {
                        failed(PATH_THROUGH_LINK, json!({ "path": original.as_str() }))
                    }
                    Ok(NameWalk::Missing(_) | NameWalk::NotAFolder(_)) => {
                        Err(Outcome::Failed(not_found_reason(original.as_str())))
                    }
                    Err(e) => read_failed(e.to_string()),
                }
            }
            RecordRead::Missing | RecordRead::Unreadable { .. } => {
                let found = fallbacks
                    .entry((mount.folder.clone(), id.as_str().to_owned()))
                    .or_insert_with(|| fallback_rows(store, &mount.folder, id));
                match found {
                    Ok(found) => match found.iter().find(|row| is(&row.path)) {
                        Some(row) if row.staging => not_restorable(),
                        Some(row) => Ok(Found {
                            kind: row.kind,
                            path: row.path.clone(),
                            mount,
                        }),
                        None => Err(Outcome::Failed(not_found_reason(original.as_str()))),
                    },
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                        ) =>
                    {
                        Err(Outcome::Failed(not_found_reason(original.as_str())))
                    }
                    Err(e) => read_failed(e.to_string()),
                }
            }
        }
    }

    /// Moves row `path` (an entry of `kind`) of bundle `id` back to `path` in `mount` (module header) — under keep-both
    /// to the first free `name (n)` — answering where it went and the topmost folder made for it, or the row's conflict
    /// or failure.
    fn put_back(
        &self,
        mount: &Mount,
        id: &BundleId,
        path: &MountPath,
        kind: EntryKind,
        keep_both: bool,
    ) -> Result<(MountPath, Option<MountPath>), Outcome<String>> {
        let original = virtual_path(&mount.name, Some(path));
        let from = row_path(id, path).to_path(&mount.folder);
        let taken = || Outcome::Conflict(reason(NAME_EXISTS, json!({ "path": original.as_str() })));
        for n in 1..=KEEP_BOTH_TRIES {
            let dest = match n {
                1 => path.clone(),
                n => numbered(path, n, kind != EntryKind::Folder),
            };
            let made = match self.make_parents(mount, &dest)? {
                Some(made) => made,
                None if keep_both => continue,
                None => return Err(taken()),
            };
            match self.store.rename(&from, &dest.to_path(&mount.folder)) {
                Ok(()) => return Ok((dest, made.into_iter().next())),
                Err(e) => {
                    self.unmake(mount, &made);
                    match e.kind() {
                        io::ErrorKind::AlreadyExists if keep_both => continue,
                        io::ErrorKind::AlreadyExists => return Err(taken()),
                        io::ErrorKind::Unsupported => {
                            return Err(Outcome::Failed(reason(
                                NO_REPLACE_UNSUPPORTED,
                                json!({ "path": original.as_str(), "why": e.to_string() }),
                            )))
                        }
                        _ => {
                            return Err(Outcome::Failed(reason(
                                LIBRARY_WRITE_FAILED,
                                json!({ "path": original.as_str(), "why": e.to_string() }),
                            )))
                        }
                    }
                }
            }
        }
        Err(taken())
    }

    /// Checks every name of `dest` in `mount` without following and makes its missing folders with `create_dir`, one name
    /// at a time: `Some(made)` = free, with the folders made, topmost first; `None` = something is at `dest`; `Err` = a
    /// link on the way (`path-through-link`), a file where a folder must be (a conflict, `name-exists`), or a failed stat
    /// or make.
    fn make_parents(
        &self,
        mount: &Mount,
        dest: &MountPath,
    ) -> Result<Option<Vec<MountPath>>, Outcome<String>> {
        let store = &*self.store;
        let mut made: Vec<MountPath> = Vec::new();
        let at_path = |at: &MountPath| virtual_path(&mount.name, Some(at)).as_str().to_owned();
        let give_up = |made: &[MountPath], outcome: Outcome<String>| {
            self.unmake(mount, made);
            Err(outcome)
        };
        // Each pass makes one missing folder (or finds it made meanwhile), so one pass per name ends the walk.
        for _ in 0..=dest.as_str().split('/').count() {
            match store.check_names(&mount.folder, dest) {
                Ok(NameWalk::Missing(at)) if at == *dest => return Ok(Some(made)),
                Ok(NameWalk::Missing(at)) => match store.create_dir(&at.to_path(&mount.folder)) {
                    Ok(()) => made.push(at),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => {
                        let args = json!({ "path": at_path(&at), "why": e.to_string() });
                        return give_up(&made, Outcome::Failed(reason(LIBRARY_WRITE_FAILED, args)));
                    }
                },
                Ok(NameWalk::Present(_)) => {
                    self.unmake(mount, &made);
                    return Ok(None);
                }
                Ok(NameWalk::Link(at)) => {
                    let args = json!({ "path": at_path(&at) });
                    return give_up(&made, Outcome::Failed(reason(PATH_THROUGH_LINK, args)));
                }
                Ok(NameWalk::NotAFolder(at)) => {
                    let args = json!({ "path": at_path(&at) });
                    return give_up(&made, Outcome::Conflict(reason(NAME_EXISTS, args)));
                }
                Err(e) => {
                    let args = json!({ "path": at_path(dest), "why": e.to_string() });
                    return give_up(&made, Outcome::Failed(reason(LIBRARY_READ_FAILED, args)));
                }
            }
        }
        let args = json!({ "path": at_path(dest), "why": "a folder kept reading as missing after it was made" });
        give_up(&made, Outcome::Failed(reason(LIBRARY_WRITE_FAILED, args)))
    }

    /// Removes the folders `made` in `mount` again, deepest first, empty-only; stops at the first that cannot go.
    fn unmake(&self, mount: &Mount, made: &[MountPath]) {
        for dir in made.iter().rev() {
            if let Err(e) = self.store.remove_dir(&dir.to_path(&mount.folder)) {
                tracing::debug!(
                    folder = virtual_path(&mount.name, Some(dir)).as_str(),
                    "library restore: folder left: {e}"
                );
                break;
            }
        }
    }
}

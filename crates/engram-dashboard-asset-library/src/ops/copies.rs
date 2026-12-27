//! Copy. The staging copy and what a move across volumes does = `staging.rs`, how a move checks and places an item =
//! `moves.rs`, `placing.rs`. The entrance rules, the hold's checks per item and the wait before the ticket = `ops.rs`.
//!
//! - **Copy** (ADR-0409 decisions 3, 12 and 14, M3, M14 · ADR-0416): every copy — one inside a mount too — goes the way
//!   of a move across volumes, without a volume probe, a source compare or a reference fix. Before the ticket, per
//!   item: the entrance rules of `ops.rs` for the destination; the item a library path below a mount's top (a mount's top
//!   `virtual-root-read-only`) with no dot or temp name; the destination folder a real
//!   folder (missing or a file `not-found` naming the folder, a link `path-through-link`); a destination inside the
//!   item [`INTO_ITSELF`] (as a move judges it); the destination mount's `.trash` usable (`trash-unusable` — a staging
//!   that does not take its place goes there); a taken destination name answered as a move across volumes answers it,
//!   except that a same-name folder is not merged [`COPY_MERGE_REFUSED`]. A copy into its item's own folder (by path
//!   key, else the folders' identities, else their canonical paths, else — nothing answering — taken as its own folder;
//!   judged once here after the generation the hold compares was read) takes the copy name instead (` - Copy`, then ` -
//!   Copy (2)` … — [`copy_name`], whatever `on_conflict` says). A stale `root_generation` refuses before anything is
//!   copied. Then the staging copy as a move across volumes makes it ([`LINKS_INSIDE`], `not_copied`), the waiting
//!   count and the ticket. In the hold: the root generation (the whole call, as a move's: every staging trashed or kept
//!   and named in `stagings`), each item's root generation since its copy ([`TARGET_MOUNT_CHANGED`], kept), a failed
//!   copy (a staging row), the destination checked as a move's and its `.trash` judged again; then the no-replace
//!   rename of the staging onto its name — `on_conflict` as a move across volumes, an overwrite's entry into its mount's
//!   `.trash` first — or onto the first free copy name; a staging that does not take its place goes into the
//!   destination mount's `.trash` as a staging row (skipped: [`Skip::TakenDuringCopy`]). The folder a copy landed in is
//!   re-classified in the hold and an overwrite's displaced range leaves the catalog; the copy itself enters the
//!   catalog by a folder-scoped walk after the hold, before the answer (ADR-0409 M3). Nothing refers to a copy and the
//!   original stays, so no reference or agent moves; the change number is raised as by every hold that applies
//!   something (`Gate::change_held_at`).
//!
//! [`INTO_ITSELF`]: super::INTO_ITSELF
//! [`LINKS_INSIDE`]: super::LINKS_INSIDE
//! [`TARGET_MOUNT_CHANGED`]: super::TARGET_MOUNT_CHANGED
// ADR-0365
// ADR-0377
// ADR-0400 decision 6
// ADR-0409
// ADR-0416

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;

use engram_dashboard_agent::launch::Reason;
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::json;

use super::moves::into_itself;
use super::placing::{
    name_taken, rename_failed, suffixed, taken_answer, Placement, Step, KEEP_BOTH_TRIES,
};
use super::reference_fix::Moves;
use super::staging::Staged;
use super::trashing::Trashing;
use super::{
    before_hold, nested, reason, reason_of, reserved, Copied, CopyAnswer, CopyItem, OnConflict,
    Outcome, Request, Side, Skip, COPY_MERGE_REFUSED,
};
use crate::catalog::{key, within, Catalog};
use crate::edit::{lib_path, read_path};
use crate::format::read::ITEM_PATH_INVALID;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{admits_inside, DiskProbe, FolderProbe, MountPath};
use crate::path::LibPath;
use crate::store::EntryKind;
use crate::{
    refuse_unusable_now, stale_root_generation, virtual_root_read_only, Hold, LibraryRefusal,
    LibraryService, MountsNow, RefusalClass,
};

#[cfg(test)]
thread_local! {
    /// Run once on the operating thread right after a copy's judgements before its ticket — a test lands a mount change
    /// there.
    pub(crate) static AFTER_JUDGEMENT: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// [`AFTER_JUDGEMENT`]'s seam; nothing outside tests.
fn after_judgement() {
    #[cfg(test)]
    if let Some(hook) = AFTER_JUDGEMENT.with(|hook| hook.borrow_mut().take()) {
        hook();
    }
}

/// What a copy's hold did.
struct Copies {
    items: Vec<(usize, Outcome<Copied>)>,
    bundled: Vec<PathBuf>,
    /// The copies put in place — walked into the catalog after the hold (ADR-0409 M3).
    walks: Vec<LibPath>,
}

/// The path a copy may take and the name its copy takes (module header): a library path below a mount's top with no dot
/// or temp name — its own name — or why not.
fn copyable(given: &str) -> Result<(LibPath, String), Reason> {
    let path = read_path(given).map_err(reason_of)?;
    // ADR-0400 decision 5
    if path.parent().is_none() {
        return Err(reason_of(virtual_root_read_only(Some(&path))));
    }
    // ADR-0320: a path under `.trash` is a dot name.
    if !admits_inside(&path) {
        return Err(reason(
            ITEM_PATH_INVALID,
            json!({ "path": path.as_str(), "why": "a dot or temp name" }),
        ));
    }
    let name = path.file_name().to_owned();
    Ok((path, name))
}

/// The copy name `n` (1, 2 …) of an item copied into its own folder — `review - Copy.md`, then `review - Copy (2).md`
/// … — the one place a copy's naming is decided: English Explorer's, whatever the UI language (UD3).
// ADR-0409 decision 3
fn copy_name(path: &MountPath, n: u32, file: bool) -> MountPath {
    match n {
        1 => suffixed(path, " - Copy", file),
        n => suffixed(path, &format!(" - Copy ({n})"), file),
    }
}

impl LibraryService {
    /// Copies `paths` into the folder `to` (module header): each keeps its name or, copied into its own folder, takes the copy name (` - Copy` …); a name taken there follows `on_conflict` (none =
    /// that item's conflict; a same-name folder is never merged). Answers per item.
    ///
    /// Refusals of the whole call, nothing applied: `to` no library path, or a dot or temp name in it `InvalidArgument` ·
    /// `item-path-invalid`; no first scan applied `Unavailable` · `library-unavailable`; a stale `root_generation` `Conflict` · `root-generation-stale` — met inside the hold, it
    /// also names the stagings (`stagings` — module header).
    // ADR-0409 decisions 3 and 12
    pub fn copy_items(
        &self,
        paths: &[&str],
        to: &str,
        on_conflict: Option<OnConflict>,
        root_generation: Option<u64>,
    ) -> Result<CopyAnswer, LibraryRefusal> {
        let to = lib_path(to)?;
        if !admits_inside(&to) {
            return Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                ITEM_PATH_INVALID,
                json!({ "path": to.as_str(), "why": "a dot or temp name" }),
            ));
        }
        let mut outcomes: Vec<Option<Outcome<Copied>>> = vec![None; paths.len()];
        let mut requests = Vec::new();
        for (at, given) in paths.iter().enumerate() {
            match copyable(given) {
                Ok((path, name)) => {
                    let dest = LibPath::parse(&format!("{}/{name}", to.as_str()))
                        .expect("an item's name is a valid name in a folder");
                    requests.push(Request {
                        at,
                        path,
                        dest,
                        marker_folder: None,
                        leaves: Vec::new(),
                        stages: true,
                        own_folder: false,
                    });
                }
                Err(why) => outcomes[at] = Some(Outcome::Failed(why)),
            }
        }
        let inside = {
            let paths: Vec<(usize, &LibPath)> = requests
                .iter()
                .map(|request| (request.at, &request.path))
                .collect();
            nested(&paths)
        };
        for (at, folder) in inside {
            outcomes[at] = Some(Outcome::Skipped(Skip::Inside(folder)));
        }
        // A copy into its own folder takes a copy name (UD3); one into itself or below it is refused.
        requests.retain(|request| {
            let into = key(&request.dest) != key(&request.path)
                && within(&request.dest, Some(&request.path));
            if into {
                outcomes[request.at] = Some(Outcome::Failed(into_itself(request)));
            }
            outcomes[request.at].is_none()
        });
        if !requests.is_empty() {
            self.first_scan_join()
                .map_err(LibraryRefusal::unavailable)?;
        }
        // ADR-0400 decision 6: nothing is copied out of or into a mount that cannot be read.
        requests.retain(|request| {
            let usable = self
                .refuse_unusable_mount(&request.path)
                .and_then(|()| self.refuse_unusable_mount(&request.dest));
            match usable {
                Ok(()) => true,
                Err(refusal) => {
                    outcomes[request.at] = Some(Outcome::Failed(reason_of(refusal)));
                    false
                }
            }
        });
        // ADR-0377: the generation the hold compares is taken before the mounts the judgements below read, so a mount
        //   change after it — which may make a spelling the item's own folder — stops the item in the hold.
        let generation = self.gate.numbers().root;
        self.refuse_into_itself(&mut requests, &mut outcomes);
        self.refuse_copying(&mut requests, &mut outcomes, on_conflict);
        after_judgement();
        let mut copied = None;
        if !requests.is_empty() {
            // ADR-0377: a stale generation refuses before anything is copied.
            if let Some(given) = root_generation.filter(|&given| given != generation) {
                return Err(stale_root_generation(Some(given), generation));
            }
            let staged = self.stage(&mut requests, &mut outcomes, generation);
            // ADR-0409 decision 14: every copy may put its staging into a trash — raised after the copies, just before
            //   the ticket. ADR-0377: every item that reaches the hold was copied, so its body compares the generation.
            let trash = reserved();
            before_hold();
            let done = match requests.is_empty() {
                true => Ok(Ok(None)),
                false => self.change_held_at(None, trash, |catalog, mounts, hold| {
                    let mut touched = Vec::new();
                    let answer = self.copy_in(
                        &requests,
                        &staged,
                        root_generation,
                        on_conflict,
                        catalog,
                        mounts,
                        hold,
                        &mut touched,
                    );
                    (answer.map(Some), touched)
                }),
            };
            copied = done?.map_err(|(refusal, bundled)| {
                for folder in bundled {
                    self.exclude_trash(folder);
                }
                refusal
            })?;
        }
        let mut walks: Vec<LibPath> = Vec::new();
        if let Some(done) = copied {
            for folder in done.bundled {
                self.exclude_trash(folder);
            }
            walks = done.walks;
            for (at, outcome) in done.items {
                outcomes[at] = Some(outcome);
            }
        }
        self.walk_copies(&walks);
        let items: Vec<CopyItem> = paths
            .iter()
            .zip(outcomes)
            .map(|(path, outcome)| CopyItem {
                path: (*path).to_owned(),
                outcome: outcome.expect("every item answered"),
            })
            .collect();
        let done = items
            .iter()
            .filter(|item| matches!(item.outcome, Outcome::Done(_)))
            .count();
        tracing::info!(items = items.len(), done, "library copy");
        Ok(CopyAnswer { items })
    }

    /// Whether `request` copies its item into the item's own folder — the copy then takes a copy name (UD3), never the
    /// item's own name. The same path key; else (another spelling — a case or short-name alias) whether the destination
    /// folder is the item's folder: by file identity, or where the volume gives none by canonical path (as
    /// `mounts::lies_within` places folders) — both asked through the bounded IO on the admitted spellings (ADR-0365:
    /// these asks follow links). When neither answers it counts as the item's own folder: a copy name never destroys
    /// anything, an overwrite of the item itself would. Asked before the ticket, holding no lock; the hold reads the answer
    /// (`Request.own_folder`).
    // ADR-0409 decision 3
    fn into_own_folder(&self, mounts: &crate::mounts::Mounts, request: &Request) -> bool {
        if key(&request.dest) == key(&request.path) {
            return true;
        }
        let (Ok(item), Ok(dest)) = (
            self.admit(mounts, &request.path),
            self.admit(mounts, &request.dest),
        ) else {
            return true;
        };
        let folders: Vec<PathBuf> = [item, dest]
            .iter()
            .map(|path| {
                path.parent()
                    .expect("an admitted path lies in a folder")
                    .to_path_buf()
            })
            .collect();
        let read = self.io.begin_read();
        let probe = DiskProbe {
            io: &self.io,
            read: &read,
        };
        if let [Ok(Some(a)), Ok(Some(b))] = probe.identity_all(&folders).as_slice() {
            return a == b;
        }
        match probe.canonical_all(&folders).as_slice() {
            [Ok(a), Ok(b)] => path_key(a) == path_key(b),
            _ => true,
        }
    }

    /// Before any copy, per item (module header): the destination mount's `.trash` checked without following (a
    /// staging that does not take its place goes there — unusable `trash-unusable`, nothing copied), the destination
    /// folder ([`LibraryService::destination_folder`] — a missing folder, a file or a link fails the item naming the
    /// folder), the item's source ([`LibraryService::copy_source`] — its refusal fails the item), then, unless the copy
    /// goes into its item's own folder ([`LibraryService::into_own_folder`] — it takes a free copy name), its destination
    /// name stat'ed without following: a taken name answers as the
    /// hold would ([`taken_answer`] — a same-name folder [`COPY_MERGE_REFUSED`]). A stat or admission that does not
    /// answer is left to the copy and the hold.
    // ADR-0409 decision 5
    fn refuse_copying(
        &self,
        requests: &mut Vec<Request>,
        outcomes: &mut [Option<Outcome<Copied>>],
        on_conflict: Option<OnConflict>,
    ) {
        let mounts = self.gate.with_read(|state| state.mounts.clone());
        requests.retain_mut(|request| {
            // `Ok(own folder)` = the copy goes on (a stat or admission that does not answer is left to it).
            let judged = || -> Result<bool, Outcome<Copied>> {
                let Some((to_mount, _)) = mounts.locate(&request.dest) else {
                    return Ok(false);
                };
                if let Some(unusable) = self.unusable_trash(to_mount) {
                    return Err(Outcome::Failed(unusable));
                }
                self.destination_folder(&mounts, request)
                    .map_err(Outcome::Failed)?;
                let source = self
                    .copy_source(&mounts, &request.path)
                    .map_err(Outcome::Failed)?;
                if self.into_own_folder(&mounts, request) {
                    return Ok(true);
                }
                let kind = match self.store.stat(&source.disk) {
                    Ok(kind) => kind,
                    Err(_) => return Ok(false),
                };
                let there = self
                    .admit(&mounts, &request.dest)
                    .ok()
                    .and_then(|disk| self.store.stat(&disk).ok());
                let Some(there) = there else {
                    return Ok(false);
                };
                match taken_answer(request, kind, there, on_conflict, COPY_MERGE_REFUSED) {
                    Some(outcome) => Err(outcome),
                    None => Ok(false),
                }
            };
            match judged() {
                Ok(own_folder) => {
                    request.own_folder = own_folder;
                    true
                }
                Err(outcome) => {
                    outcomes[request.at] = Some(outcome);
                    false
                }
            }
        });
    }

    /// The body of a copy's hold (module header): the root generation, each staged item's checks — all before the
    /// call's first rename —, then each staging placed, the trash records and the catalog.
    #[allow(clippy::too_many_arguments)]
    fn copy_in(
        &self,
        requests: &[Request],
        staged: &HashMap<usize, Staged>,
        root_generation: Option<u64>,
        on_conflict: Option<OnConflict>,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
    ) -> Result<Copies, (LibraryRefusal, Vec<PathBuf>)> {
        // ADR-0377: the gate let the call in unchecked — the generation is judged here, before any disk step.
        let current = self.gate.numbers().root;
        if let Some(given) = root_generation.filter(|&given| given != current) {
            let stale = stale_root_generation(Some(given), current);
            return Err(self.refuse_staged(stale, requests, staged, mounts, hold));
        }
        let mut items: Vec<(usize, Outcome<Copied>)> = Vec::new();
        let mut step = Step {
            trashing: Trashing::new(hold),
            moves: Moves::default(),
            leaves: Vec::new(),
            left: Vec::new(),
            trashed: Vec::new(),
            walks: Vec::new(),
        };
        // ADR-0409 decision 5: the destination mount's `.trash` judged again with each destination.
        let mut checked: Vec<(&Request, &Staged, Side)> = Vec::new();
        for request in requests {
            let staging = staged
                .get(&request.at)
                .expect("every copy that reaches its hold was staged");
            if let Some(why) = self.unready(request, staging, &mut step.trashing) {
                items.push((request.at, Outcome::Failed(why)));
                continue;
            }
            let to = refuse_unusable_now(mounts, &request.dest)
                .map_err(reason_of)
                .and_then(|()| self.destination(request, catalog, mounts))
                .and_then(|to| match self.unusable_trash(&to.mount) {
                    Some(why) => Err(why),
                    None => Ok(to),
                });
            match to {
                Ok(to) => checked.push((request, staging, to)),
                Err(why) => {
                    let why = self.discard_staging(staging, &mut step.trashing, why);
                    items.push((request.at, Outcome::Failed(why)));
                }
            }
        }
        for (request, staging, to) in checked {
            let outcome = self.copy_staged(
                request,
                staging,
                &to,
                on_conflict,
                catalog,
                mounts,
                &mut step,
            );
            items.push((request.at, outcome));
        }
        let Step {
            trashing,
            moves,
            walks,
            ..
        } = step;
        // ADR-0409 decision 14: the trash lock is released before the catalog.
        let bundled = trashing.finish(&*self.store);
        self.follow_moves(catalog, mounts, hold, &moves, touched);
        Ok(Copies {
            items,
            bundled,
            walks,
        })
    }

    /// Places one checked copy (module header): its staging renamed onto `to` by the no-replace rename — into its
    /// item's own folder onto the first free copy name ([`LibraryService::place_copy_named`]), else as
    /// [`LibraryService::place_copy`] places a staging, a same-name folder [`COPY_MERGE_REFUSED`] —; a staging that does
    /// not take its place goes into the destination mount's trash ([`LibraryService::settle_staging`]). A placed copy's
    /// folder is re-classified in the hold and its range walked into the catalog after it (ADR-0409 M3).
    #[allow(clippy::too_many_arguments)]
    fn copy_staged(
        &self,
        request: &Request,
        staging: &Staged,
        to: &Side,
        on_conflict: Option<OnConflict>,
        catalog: &Catalog,
        mounts: &MountsNow,
        step: &mut Step<'_, '_>,
    ) -> Outcome<Copied> {
        let given = request.path.as_str();
        let kind = match self.store.stat(&staging.disk) {
            Ok(kind) => kind,
            Err(e) => {
                let why = reason(
                    LIBRARY_READ_FAILED,
                    json!({ "path": given, "why": e.to_string() }),
                );
                return Outcome::Failed(self.discard_staging(staging, &mut step.trashing, why));
            }
        };
        let side = staging.side();
        let placed = match request.own_folder {
            true => self.place_copy_named(&side, to, kind),
            false => {
                let refused = COPY_MERGE_REFUSED;
                self.place_copy(&side, to, kind, on_conflict, refused, catalog, mounts, step)
            }
        };
        match self.settle_staging(placed, staging, given, &mut step.trashing) {
            Ok((to, trashed)) => {
                step.walks.push(to.lib());
                step.moves.folders.extend(to.lib().parent());
                Outcome::Done(Copied {
                    to: to.lib().as_str().to_owned(),
                    trashed,
                })
            }
            Err(outcome) => outcome,
        }
    }

    /// Places `staging` (of `kind`) at the first free copy name of `to` — its item's own path, copied into its own
    /// folder: ` - Copy`, then ` - Copy (2)` … ([`copy_name`]) — by the no-replace rename (ADR-0409 decisions 3 and 10).
    fn place_copy_named(&self, staging: &Side, to: &Side, kind: EntryKind) -> Placement {
        for n in 1..=KEEP_BOTH_TRIES {
            let next = to.at(copy_name(&to.rest, n, kind != EntryKind::Folder));
            match self.store.rename(&staging.disk, &next.disk) {
                Ok(()) => {
                    return Placement::Moved {
                        to: next,
                        trashed: None,
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Placement::Failed(rename_failed(&staging.lib(), &next.lib(), &e)),
            }
        }
        Placement::Conflict(name_taken(&to.lib()))
    }

    /// Walks each range in `walks` — copies put in place by the hold — into the catalog, as a scan classifies it
    /// (ADR-0409 M3), before the answer.
    pub(super) fn walk_copies(&self, walks: &[LibPath]) {
        for path in walks {
            let report = self.refresh(Some(path));
            if !report.errors.is_empty() {
                tracing::warn!(
                    path = path.as_str(),
                    errors = report.errors.len(),
                    "library: the walk of a copied range reported errors"
                );
            }
        }
    }
}

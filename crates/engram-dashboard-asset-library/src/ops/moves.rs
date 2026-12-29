//! Move and rename: the judgement at the call and in the hold. Placing an item and a merge = `placing.rs`, an item crossing
//! volumes = `staging.rs`, the catalog after it = `catalog_update.rs`, the references = `reference_fix.rs`.
//! The entrance rules, the hold's checks per item and the wait before the ticket = `ops.rs`, the delete's
//! `yes` / `detach_refs` / digest rule = `delete.rs`, its well-known lines = `referrers.rs`.
//!
//! - **Move and rename** (ADR-0409 decisions 2, 4 and 10, M3, M7, M8): a rename is a move to a new name in the same
//!   folder. Before the ticket, per item: the entrance rules of `ops.rs` (the destination's mount too), a move into the
//!   folder the item is in skipped (a rename only to its own spelling — a case-only rename is a rename), a destination
//!   inside the item [`INTO_ITSELF`] (by path key, and for a folder by canonical path and identity —
//!   `mounts::lies_within` —, asked only when the item and the destination folder pass the link admission: a link there
//!   is left to the hold's `path-through-link`, ADR-0414 decision 5), and with `overwrite` the destination mount's
//!   `.trash` checked without following (unusable `trash-unusable`, nothing of the item moved — judged again in the
//!   hold before the first rename). A lone marker — a skill's `SKILL.md` or a hook's `hooks.json` (the catalog's
//!   `SkillFile` · `HookFile`) — that the move takes from directly under its folder — into another folder, its own
//!   subfolder included, or to a name that is not that marker — follows the delete's `yes` / `detach_refs` / digest
//!   rule, judged at the call and again in the hold; so does a skill or hook folder a merge would leave without its
//!   marker (the file moved while an entry stays behind, or moved to a keep-both name — T-125 —, or a hook's
//!   `hooks.json` moved into a folder holding a `SKILL.md`, planned from no-follow listings and stats at the call and
//!   again in the hold, only for an item holding such a folder, and detached only when the folder, where the move's
//!   pairs put it, is no such item after the disk step). The call's one refusal is
//!   [`HOOK_UNCONFIRMED`] when only hook folders are referenced, else [`SKILL_UNCONFIRMED`] (ADR-0420 decision 14).
//!   `detach_refs` on a call with none of these is [`DETACH_REFS_INVALID`] (ADR-0339 M108 · M110). An item leaving
//!   its path (not a case-only rename) that is or holds a well-known path adds the delete's well-known lines to that
//!   plan, judged at the call and again in the hold; with no lone marker referenced the call's refusal is
//!   [`WELL_KNOWN_UNCONFIRMED`], `yes` goes on and nothing is rewritten for them (ADR-0520 decision 6).
// ADR-0339
// ADR-0365
// ADR-0377
// ADR-0400 decision 6
// ADR-0409
// ADR-0414
// ADR-0420 decision 14
// ADR-0520 decision 6

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_agent::profile::{NewAgentPreset, StoreError, StoreStatus};
use engram_dashboard_agent::profile_edit::ProfileEditPort;
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_platform::fs::PathKey;
use serde_json::json;

use super::placing::{Placed, Step};
use super::reference_fix::{agents_within, mapped, Moves};
use super::referrers::{
    classify_moves, marker_files, takes_well_known, DeletePlan, Marker, Referrers, Target,
};
use super::staging::{kept, Staged};
use super::trashing::Trashing;
use super::{
    before_hold, deletable, nested, reason, reason_of, reserved, MoveAnswer, MoveItem, Moved,
    OnConflict, Outcome, Request, Skip, Unfixed, DETACH_REFS_INVALID, HOOK_UNCONFIRMED,
    INTO_ITSELF, SKILL_UNCONFIRMED, SOURCE_CHANGED, WELL_KNOWN_UNCONFIRMED,
};
use crate::catalog::{key, within, Catalog, ItemKind};
use crate::edit::lib_path;
use crate::format::read::ITEM_PATH_INVALID;
use crate::gate::NOT_FOUND;
use crate::launch::LIBRARY_READ_FAILED;
use crate::mounts::{admits_inside, lies_within, DiskProbe, MountName};
use crate::path::LibPath;
use crate::refs::rewrite_sources;
use crate::relink::{RelinkSkip, RelinkStop};
use crate::store::EntryKind;
use crate::{stale_root_generation, Hold, LibraryRefusal, LibraryService, MountsNow, RefusalClass};

/// The paths a move or rename takes from where they are — every item but one renamed only to another spelling of
/// its own path (it stays the same path by key).
fn leaving(requests: &[Request]) -> Vec<LibPath> {
    requests
        .iter()
        .filter(|request| key(&request.dest) != key(&request.path))
        .map(|request| request.path.clone())
        .collect()
}

/// What a move's hold did.
pub(super) struct Relocated {
    items: Vec<(usize, Outcome<Moved>)>,
    mapping: Vec<(String, String, bool)>,
    pub(super) detached: Vec<String>,
    pub(super) detached_exact: Vec<String>,
    pub(super) written: Vec<String>,
    pub(super) skipped: Vec<RelinkSkip>,
    pub(super) agents: Vec<AgentId>,
    pub(super) stopped: Option<RelinkStop>,
    pub(super) unfixed: Option<Unfixed>,
    pub(super) new_agent_preset: Option<NewAgentPreset>,
    bundled: Vec<PathBuf>,
    walks: Vec<LibPath>,
}

/// The path `name` takes in `folder` — one valid library name, no dot or temp name — or `InvalidArgument` ·
/// `item-path-invalid`.
fn new_name(folder: &LibPath, name: &str) -> Result<LibPath, LibraryRefusal> {
    let invalid = |why: String| {
        LibraryRefusal::new(
            RefusalClass::InvalidArgument,
            ITEM_PATH_INVALID,
            json!({ "path": escape_controls(name), "why": why }),
        )
    };
    let dest = LibPath::parse(&format!("{}/{name}", folder.as_str()))
        .map_err(|why| invalid(why.to_string()))?;
    if dest.file_name() != name {
        return Err(invalid("a new name is one name".to_owned()));
    }
    if !admits_inside(&dest) {
        return Err(invalid("a dot or temp name".to_owned()));
    }
    Ok(dest)
}

pub(super) fn into_itself(request: &Request) -> Reason {
    reason(
        INTO_ITSELF,
        json!({ "path": request.path.as_str(), "to": request.dest.as_str() }),
    )
}

/// `Conflict` · [`SKILL_UNCONFIRMED`] or [`HOOK_UNCONFIRMED`] (`referrers`' [`Referrers::marker_code`]) with `plan`.
// ADR-0420 decision 14
fn marker_unconfirmed(referrers: &Referrers, plan: &DeletePlan) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::Conflict,
        referrers.marker_code(),
        plan.to_json(),
    )
}

impl LibraryService {
    /// Moves `paths` into the folder `to`, each keeping its name (module header). A name taken there follows
    /// `on_conflict` (none = that item's conflict). `yes` / `detach_refs` / `plan_digest` answer the conflict of a
    /// referenced skill's lone `SKILL.md` or hook's lone `hooks.json` leaving its folder, or of a merge leaving a
    /// referenced skill or hook folder without its marker, as a delete's. Answers per item, the old → new mapping and the
    /// reference fix.
    ///
    /// Refusals of the whole call, nothing applied: `to` no library path, or a dot or temp name in it `InvalidArgument` ·
    /// `item-path-invalid`; no first scan applied `Unavailable` · `library-unavailable`; `detach_refs` with neither a lone marker leaving its folder nor a merge leaving a skill or
    /// hook folder without its marker `InvalidArgument` · [`DETACH_REFS_INVALID`]; such a folder referenced without its
    /// confirmation `Conflict` · [`HOOK_UNCONFIRMED`] when only hook folders are referenced, else
    /// [`SKILL_UNCONFIRMED`], `{plan, plan_digest, forms}`; agents attaching a moved path while the agent store is
    /// read-only or the port cell is empty — that refusal; a stale `root_generation` `Conflict` ·
    /// `root-generation-stale`. Either conflict met inside the hold once items were copied across volumes also names
    /// their stagings (`stagings` — header of `staging.rs`).
    // ADR-0335
    // ADR-0339
    // ADR-0409 decisions 2 and 4
    #[allow(clippy::too_many_arguments)]
    pub fn move_items(
        &self,
        paths: &[&str],
        to: &str,
        on_conflict: Option<OnConflict>,
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<MoveAnswer, LibraryRefusal> {
        let to = lib_path(to)?;
        if !admits_inside(&to) {
            return Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                ITEM_PATH_INVALID,
                json!({ "path": to.as_str(), "why": "a dot or temp name" }),
            ));
        }
        let mut outcomes: Vec<Option<Outcome<Moved>>> = vec![None; paths.len()];
        let mut requests = Vec::new();
        for (at, given) in paths.iter().enumerate() {
            match deletable(given) {
                Ok(path) => {
                    let dest = LibPath::parse(&format!("{}/{}", to.as_str(), path.file_name()))
                        .expect("a library path's last name is a valid name in a folder");
                    requests.push(Request {
                        at,
                        path,
                        dest,
                        marker_folder: None,
                        leaves: Vec::new(),
                        stages: false,
                        own_folder: false,
                    });
                }
                Err(reason) => outcomes[at] = Some(Outcome::Failed(reason)),
            }
        }
        self.relocate(
            paths,
            outcomes,
            requests,
            on_conflict,
            false,
            (yes, detach_refs, plan_digest),
            root_generation,
        )
    }

    /// Renames the item `path` to `name` in its folder (module header) — a move to a new name: a taken name is the
    /// item's conflict `name-exists` (no `on_conflict`); a case-only rename goes through the no-replace rename like any
    /// other. `yes` / `detach_refs` / `plan_digest` as [`LibraryService::move_items`]'s, for a skill's `SKILL.md` or a
    /// hook's `hooks.json` renamed to a name that no longer makes its folder that item.
    ///
    /// Refusals of the whole call as [`LibraryService::move_items`]'s, with `name` — not one valid name, or a dot or
    /// temp name: `InvalidArgument` · `item-path-invalid` — in place of `to`.
    // ADR-0339
    // ADR-0409 decisions 2 and 4
    pub fn rename(
        &self,
        path: &str,
        name: &str,
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<MoveAnswer, LibraryRefusal> {
        let mut outcomes: Vec<Option<Outcome<Moved>>> = vec![None];
        let mut requests = Vec::new();
        match deletable(path) {
            Ok(from) => {
                let folder = from
                    .parent()
                    .expect("a deletable path lies below a mount's top");
                requests.push(Request {
                    at: 0,
                    dest: new_name(&folder, name)?,
                    path: from,
                    marker_folder: None,
                    leaves: Vec::new(),
                    stages: false,
                    own_folder: false,
                });
            }
            Err(reason) => outcomes[0] = Some(Outcome::Failed(reason)),
        }
        self.relocate(
            &[path],
            outcomes,
            requests,
            None,
            true,
            (yes, detach_refs, plan_digest),
            root_generation,
        )
    }

    /// The steps a move and a rename share (module header): `requests` passed the per-item entrance of `given`;
    /// `rename` = a rename (only its own spelling is in place — a case-only rename is not).
    #[allow(clippy::too_many_arguments)]
    fn relocate(
        &self,
        given: &[&str],
        mut outcomes: Vec<Option<Outcome<Moved>>>,
        mut requests: Vec<Request>,
        on_conflict: Option<OnConflict>,
        rename: bool,
        asked: (bool, bool, Option<&str>),
        root_generation: Option<u64>,
    ) -> Result<MoveAnswer, LibraryRefusal> {
        let (yes, detach_refs, plan_digest) = asked;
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
        requests.retain(|request| outcomes[request.at].is_none());
        requests.retain(|request| {
            let same = key(&request.dest) == key(&request.path);
            if (same && !rename) || request.dest.as_str() == request.path.as_str() {
                outcomes[request.at] = Some(Outcome::Skipped(Skip::InPlace));
                return false;
            }
            if !same && within(&request.dest, Some(&request.path)) {
                outcomes[request.at] = Some(Outcome::Failed(into_itself(request)));
                return false;
            }
            true
        });
        if !requests.is_empty() {
            self.first_scan_join()
                .map_err(LibraryRefusal::unavailable)?;
        }
        // ADR-0400 decision 6: nothing is moved out of or into a mount that cannot be read.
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
        self.refuse_into_itself(&mut requests, &mut outcomes);
        if on_conflict == Some(OnConflict::Overwrite) {
            // ADR-0409 decision 5: an overwrite's displaced entry goes to the destination mount's trash — one that cannot
            //   be used (checked without following) fails the item before any disk step, a merge's free entries included.
            let mounts = self.gate.with_read(|state| state.mounts.clone());
            requests.retain(|request| {
                let Some(unusable) = mounts
                    .locate(&request.dest)
                    .and_then(|(mount, _)| self.unusable_trash(mount))
                else {
                    return true;
                };
                outcomes[request.at] = Some(Outcome::Failed(unusable));
                false
            });
        }
        // ADR-0409 decisions 12 and 13: which items cross volumes, and what a copy needs, before the plan — the copies
        //   themselves after it, so a refused call copies nothing.
        let generation = self.gate.numbers().root;
        self.probe_volumes(&mut requests, &mut outcomes);
        self.refuse_crossing(&mut requests, &mut outcomes, on_conflict);
        self.classify_relocation(&mut requests, on_conflict);
        // ADR-0339 M108: judged by the shape of the operation, not by whether anything refers to it.
        if detach_refs && requests.iter().all(|request| request.targets().is_empty()) {
            return Err(LibraryRefusal::new(
                RefusalClass::InvalidArgument,
                DETACH_REFS_INVALID,
                json!({}),
            ));
        }
        let mut relocated = None;
        let mut walks: Vec<LibPath> = Vec::new();
        if !requests.is_empty() {
            // Relink's rule: every mount that cannot be read is walked again first; inside the hold the recorded
            //   states decide which files are skipped.
            let names: Vec<MountName> = self.gate.with_read(|state| {
                state
                    .mounts
                    .iter()
                    .map(|mount| mount.name.clone())
                    .collect()
            });
            self.rewalk_unusable(&names);
            let targets: Vec<Target> = requests.iter().flat_map(Request::targets).collect();
            let away = leaving(&requests);
            let mut detach = false;
            // ADR-0520 decision 6: a well-known path leaving its place is planned like a lone marker leaving its folder.
            if !targets.is_empty() || takes_well_known(&away) {
                let (referrers, plan) = self.delete_plan(&targets, &away);
                if !referrers.confirmed(yes, detach_refs, plan_digest) {
                    return Err(marker_unconfirmed(&referrers, &plan));
                }
                detach = yes && detach_refs && referrers.referenced();
            }
            let port = match agents_within(&rewrite_sources(&self.values.registry), &requests) {
                true => {
                    // ADR-0291 · ADR-0379: a read-only agent store refuses before anything is moved.
                    if let StoreStatus::ReadOnly(refusal) = self.values.registry.store_status() {
                        return Err(LibraryRefusal::Store(StoreError::Refused(refusal)));
                    }
                    Some(self.profile_edit()?)
                }
                false => None,
            };
            // ADR-0377: a stale generation refuses before anything is copied.
            if let Some(given) = root_generation.filter(|&given| given != generation) {
                if requests.iter().any(|request| request.stages) {
                    return Err(stale_root_generation(Some(given), generation));
                }
            }
            let staged = self.stage(&mut requests, &mut outcomes, generation);
            // ADR-0409 decision 14: of a same-volume move only an overwrite puts anything in a trash; a move across volumes
            //   may (its original, or its staging) — raised after the copies, just before the ticket.
            let trash =
                (on_conflict == Some(OnConflict::Overwrite) || !staged.is_empty()) && reserved();
            // ADR-0377: once anything was copied the hold's body compares the generation, so its refusal sees to the
            //   stagings first.
            let gate_generation = root_generation.filter(|_| staged.is_empty());
            before_hold();
            let done = match requests.is_empty() {
                true => Ok(Ok(None)),
                false => self.change_held_at(gate_generation, trash, |catalog, mounts, hold| {
                    let mut touched = Vec::new();
                    let answer = self.move_in(
                        &requests,
                        &staged,
                        root_generation,
                        on_conflict,
                        asked,
                        detach,
                        port,
                        catalog,
                        mounts,
                        hold,
                        &mut touched,
                    );
                    (answer.map(Some), touched)
                }),
            };
            let done = done?.map_err(|(refusal, bundled)| {
                for folder in bundled {
                    self.exclude_trash(folder);
                }
                refusal
            });
            match done {
                Err(LibraryRefusal::Refused { reason, .. })
                    if reason.code == SKILL_UNCONFIRMED
                        || reason.code == HOOK_UNCONFIRMED
                        || reason.code == WELL_KNOWN_UNCONFIRMED =>
                {
                    // The fresh plan classifies as the hold did; the stagings the hold named stay named.
                    self.classify_relocation(&mut requests, on_conflict);
                    let targets: Vec<Target> = requests.iter().flat_map(Request::targets).collect();
                    let (referrers, plan) = self.delete_plan(&targets, &leaving(&requests));
                    let mut fresh = marker_unconfirmed(&referrers, &plan);
                    if let (Some(stagings), LibraryRefusal::Refused { reason: asked, .. }) =
                        (reason.args.get("stagings"), &mut fresh)
                    {
                        asked.args["stagings"] = stagings.clone();
                    }
                    return Err(fresh);
                }
                done => relocated = done?,
            }
        }
        let mut answer = MoveAnswer {
            items: Vec::new(),
            mapping: Vec::new(),
            detached: Vec::new(),
            detached_exact: Vec::new(),
            written: Vec::new(),
            skipped: Vec::new(),
            trees: Vec::new(),
            agents: Vec::new(),
            stopped: None,
            unfixed: None,
            new_agent_preset: None,
        };
        if let Some(done) = relocated {
            for folder in done.bundled {
                self.exclude_trash(folder);
            }
            walks = done.walks;
            for (at, outcome) in done.items {
                outcomes[at] = Some(outcome);
            }
            answer.mapping = done.mapping;
            answer.detached = done.detached;
            answer.detached_exact = done.detached_exact;
            answer.written = done.written;
            answer.skipped = done.skipped;
            answer.agents = done.agents;
            answer.stopped = done.stopped;
            answer.unfixed = done.unfixed;
            answer.new_agent_preset = done.new_agent_preset;
            let files: Vec<&str> = answer
                .written
                .iter()
                .chain(answer.skipped.iter().map(|skip| &skip.path))
                .map(String::as_str)
                .collect();
            answer.trees = self.working_trees(&files);
        }
        // ADR-0409 M3: a copy whose original could not be trashed enters the catalog by a walk, as a scan classifies it.
        self.walk_copies(&walks);
        answer.items = given
            .iter()
            .zip(outcomes)
            .map(|(path, outcome)| MoveItem {
                path: (*path).to_owned(),
                outcome: outcome.expect("every item answered"),
            })
            .collect();
        let done = answer
            .items
            .iter()
            .filter(|item| matches!(item.outcome, Outcome::Done(_)))
            .count();
        tracing::info!(
            items = answer.items.len(),
            done,
            written = answer.written.len(),
            stopped = answer.stopped.is_some(),
            "library move"
        );
        Ok(answer)
    }

    /// The detach shapes of `requests` from the current catalog and disk, outside every lock: each lone marker
    /// (`SKILL.md`, `hooks.json`) leaving its folder ([`classify_moves`]) and each skill or hook folder a merge would
    /// leave without its marker ([`LibraryService::plan_leaves`]) — at the call for its plan, and again after the hold
    /// answered a fresh one.
    fn classify_relocation(&self, requests: &mut [Request], on_conflict: Option<OnConflict>) {
        let (markers, mounts) = self.gate.with_read(|state| {
            classify_moves(&state.catalog, requests);
            let markers = match on_conflict {
                Some(_) => marker_files(&state.catalog),
                None => HashMap::new(),
            };
            (markers, state.mounts.clone())
        });
        self.plan_leaves(requests, on_conflict, &markers, &mounts);
    }

    /// Sets each request's `leaves` (ADR-0339 M110 — a merge that takes a skill's `SKILL.md` and leaves its folder
    /// behind is a `SKILL.md` moved out; ADR-0420 decision 14 — a hook's `hooks.json` the same): with `on_conflict`, a
    /// folder item whose destination is a folder of its name merges, and each skill or hook folder in it (`markers`:
    /// folder key → (folder path, marker name)) whose marker the merge would move while the folder keeps an entry, or
    /// would move to a keep-both name (T-125 — the folder then goes and no exact pair takes its references), or — a
    /// hook's `hooks.json` — would move into a folder holding a `SKILL.md` (the destination is then a skill), is named
    /// by that file — judged from no-follow listings and stats as [`LibraryService::merge`] places entries
    /// ([`LibraryService::plan_merge`]). An item with no folder of `markers` at or below it plans nothing (no disk
    /// read). The item and the destination pass the link admission first (ADR-0365); one that does not, or a stat that
    /// fails, plans nothing (the hold answers it).
    fn plan_leaves(
        &self,
        requests: &mut [Request],
        on_conflict: Option<OnConflict>,
        markers: &HashMap<PathKey, (LibPath, String)>,
        mounts: &crate::mounts::Mounts,
    ) {
        for request in requests.iter_mut() {
            request.leaves.clear();
            // A move across volumes never merges.
            let Some(choice) = on_conflict.filter(|_| !request.stages) else {
                continue;
            };
            if !markers
                .values()
                .any(|(folder, _)| within(folder, Some(&request.path)))
            {
                continue;
            }
            let admitted = (
                self.admit(mounts, &request.path),
                self.admit(mounts, &request.dest),
            );
            let (Ok(from), Ok(to)) = admitted else {
                continue;
            };
            if matches!(
                (self.store.stat(&from), self.store.stat(&to)),
                (Ok(EntryKind::Folder), Ok(EntryKind::Folder))
            ) {
                let path = request.path.clone();
                self.plan_merge(&from, &path, &to, choice, markers, &mut request.leaves);
            }
        }
    }

    /// Whether merging the folder `from` (at `from_disk`) into the folder at `to_disk` under `choice` would leave an
    /// entry in it, as [`LibraryService::merge`] places entries (a failed listing or stat: it stays); pushes the marker
    /// file of each skill or hook folder in it that the merge would move away while that folder stays, or would move to a
    /// keep-both name, or — a hook's — would move into a folder that its arrival does not make a hook (a `SKILL.md`
    /// there, or a listing that fails).
    fn plan_merge(
        &self,
        from_disk: &Path,
        from: &LibPath,
        to_disk: &Path,
        choice: OnConflict,
        markers: &HashMap<PathKey, (LibPath, String)>,
        leaves: &mut Vec<LibPath>,
    ) -> bool {
        let Ok(entries) = self.store.list(from_disk) else {
            return true;
        };
        let marker_file = markers.get(&key(from)).map(|(_, file)| file);
        let (mut stays, mut marker_moved, mut marker_numbered) = (false, false, false);
        for (name, kind) in entries {
            let named = name.to_str().and_then(|name| {
                let inner = LibPath::parse(&format!("{}/{name}", from.as_str())).ok()?;
                Some((name, inner))
            });
            let Some((name, inner)) = named else {
                stays = true;
                continue;
            };
            let into = to_disk.join(name);
            // (moves, under a keep-both name)
            let moves = match self.store.stat(&into) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => (true, false),
                Err(_) => (false, false),
                Ok(EntryKind::Folder) if kind == EntryKind::Folder => {
                    let inner_disk = from_disk.join(name);
                    stays |= self.plan_merge(&inner_disk, &inner, &into, choice, markers, leaves);
                    continue;
                }
                Ok(there) => match choice {
                    OnConflict::Skip => (false, false),
                    OnConflict::KeepBoth => (true, true),
                    OnConflict::Overwrite => (
                        (kind == EntryKind::Folder) == (there == EntryKind::Folder),
                        false,
                    ),
                },
            };
            match moves {
                (true, numbered) if marker_file.is_some_and(|file| file == name) => {
                    marker_moved = true;
                    marker_numbered = numbered;
                }
                (true, _) => {}
                (false, _) => stays = true,
            }
        }
        // T-125: a marker moved to a keep-both name leaves its folder no item even when nothing else stays; so does a
        //   hook's moved into a folder its arrival makes no hook (ADR-0420 decision 14).
        let into_no_hook = || {
            marker_file.is_some_and(|file| {
                Marker::of_file(file) == Some(Marker::Hook)
                    && !self.is_hook_folder(to_disk, Some(file.as_str()))
            })
        };
        if let Some(file) =
            marker_file.filter(|_| marker_moved && (stays || marker_numbered || into_no_hook()))
        {
            leaves.push(
                LibPath::parse(&format!("{}/{file}", from.as_str()))
                    .expect("a marker folder and its listed marker name are a library path"),
            );
        }
        stays
    }

    /// Refuses `into-itself` each folder item whose destination folder is it or lies inside it by canonical path and
    /// identity, as `mounts::overlap` judges folders (ADR-0409) — before the ticket, holding no lock, one read budget.
    /// The catalog tells a folder (a file holds nothing). The probe follows links, so it asks only when the item and the
    /// destination folder passed the no-follow link admission (a mount's top may be a link); otherwise the item is left
    /// to the hold, which refuses it (`path-through-link` — ADR-0365 · ADR-0414 decision 5). An ask that gave no answer
    /// fails the item `library-read-failed`.
    pub(super) fn refuse_into_itself<T>(
        &self,
        requests: &mut Vec<Request>,
        outcomes: &mut [Option<Outcome<T>>],
    ) {
        let (mounts, folders): (_, Vec<bool>) = self.gate.with_read(|state| {
            let folders = requests
                .iter()
                .map(|request| {
                    let at = key(&request.path);
                    // ADR-0420: a hook folder is a folder item too.
                    state.catalog.folders().any(|folder| key(folder) == at)
                        || state.catalog.get(&at).is_some_and(|item| {
                            matches!(item.kind, ItemKind::Skill | ItemKind::Hook)
                        })
                })
                .collect();
            (state.mounts.clone(), folders)
        });
        if !folders.contains(&true) {
            return;
        }
        let read = self.io.begin_read();
        let probe = DiskProbe {
            io: &self.io,
            read: &read,
        };
        let mut folders = folders.into_iter();
        requests.retain(|request| {
            if folders.next() != Some(true) {
                return true;
            }
            let folder = request
                .dest
                .parent()
                .expect("a destination lies in a folder");
            let into = match folder.parent() {
                None => mounts.disk_path(&folder),
                Some(_) => self.admit(&mounts, &folder).ok(),
            };
            let (Ok(item), Some(into)) = (self.admit(&mounts, &request.path), into) else {
                return true;
            };
            let refused = match lies_within(&into, &item, &probe) {
                Ok(false) => return true,
                Ok(true) => into_itself(request),
                Err(why) => reason(
                    LIBRARY_READ_FAILED,
                    json!({ "path": request.path.as_str(), "why": why }),
                ),
            };
            outcomes[request.at] = Some(Outcome::Failed(refused));
            false
        });
    }

    /// The body of a move's hold (module header): the lone-marker judgement again, each item's checks, the disk step
    /// item by item, the trash records, the catalog, then the reference fix.
    #[allow(clippy::too_many_arguments)]
    fn move_in(
        &self,
        requests: &[Request],
        staged: &HashMap<usize, Staged>,
        root_generation: Option<u64>,
        on_conflict: Option<OnConflict>,
        asked: (bool, bool, Option<&str>),
        detach: bool,
        port: Option<std::sync::Arc<dyn ProfileEditPort>>,
        catalog: &mut Catalog,
        mounts: &MountsNow,
        hold: &Hold,
        touched: &mut Vec<PathKey>,
    ) -> Result<Relocated, (LibraryRefusal, Vec<PathBuf>)> {
        // ADR-0377: with copies made the gate let the call in unchecked — the generation is judged here, before any
        //   disk step.
        if !staged.is_empty() {
            let current = self.gate.numbers().root;
            if let Some(given) = root_generation.filter(|&given| given != current) {
                let stale = stale_root_generation(Some(given), current);
                return Err(self.refuse_staged(stale, requests, staged, mounts, hold));
            }
        }
        // ADR-0409 decision 2 · ADR-0414 decision 4: the lone-marker kind is read again from the hold's catalog,
        //   the merge leaves are planned again from the disk, and the plan is judged again before any disk step; what
        //   it names is the confirmed plan a detach keeps to.
        let (yes, detach_refs, plan_digest) = asked;
        let mut requests = requests.to_vec();
        classify_moves(catalog, &mut requests);
        if on_conflict.is_some() {
            self.plan_leaves(&mut requests, on_conflict, &marker_files(catalog), mounts);
        }
        let targets: Vec<Target> = requests.iter().flat_map(Request::targets).collect();
        let judged = Referrers::of(
            catalog,
            &self.values.registry.attachments(),
            &self.values.registry.new_agent_preset(),
            &targets,
            &leaving(&requests),
        );
        if !judged.confirmed(yes, detach_refs, plan_digest) {
            let refusal =
                LibraryRefusal::new(RefusalClass::Conflict, judged.marker_code(), json!({}));
            return Err(self.refuse_staged(refusal, &requests, staged, mounts, hold));
        }
        let mut items: Vec<(usize, Outcome<Moved>)> = Vec::new();
        let mut step = Step {
            trashing: Trashing::new(hold),
            moves: Moves::default(),
            leaves: requests
                .iter()
                .flat_map(|request| request.leaves.iter().map(key))
                .collect(),
            left: Vec::new(),
            trashed: Vec::new(),
            walks: Vec::new(),
        };
        let mut placed: Vec<Placed> = Vec::new();
        for request in &requests {
            let staging = staged.get(&request.at);
            let unready =
                staging.and_then(|staging| self.unready(request, staging, &mut step.trashing));
            if let Some(why) = unready {
                items.push((request.at, Outcome::Failed(why)));
                continue;
            }
            match self.place_request(request, catalog, mounts) {
                Ok(item) => placed.push(item),
                Err(why) => {
                    let gone = why.code == NOT_FOUND && why.args["path"] == request.path.as_str();
                    let why = match staging {
                        // ADR-0409 decision 12: the item gone since its copy is a change — both kept, the copy
                        //   (perhaps all that is left of it) where it was made.
                        Some(staging) if gone => {
                            let args = json!({ "path": request.path.as_str() });
                            kept(reason(SOURCE_CHANGED, args), staging)
                        }
                        Some(staging) => self.discard_staging(staging, &mut step.trashing, why),
                        None => why,
                    };
                    items.push((request.at, Outcome::Failed(why)));
                }
            }
        }
        // ADR-0409 decision 5: judged again before the call's first rename — an overwrite's destination mount, and both
        //   mounts of a move across volumes (its staging's, its original's): a `.trash` broken since the call's check
        //   fails its items with nothing of them moved, a merge's free entries included.
        let mut checked: Vec<Placed> = Vec::with_capacity(placed.len());
        for item in placed {
            let staging = staged.get(&item.request.at);
            let mut unusable = None;
            if on_conflict == Some(OnConflict::Overwrite) || staging.is_some() {
                unusable = self.unusable_trash(&item.to.mount);
            }
            if unusable.is_none() && staging.is_some() {
                unusable = self.unusable_trash(&item.from.mount);
            }
            match (unusable, staging) {
                (None, _) => checked.push(item),
                (Some(why), None) => items.push((item.request.at, Outcome::Failed(why))),
                (Some(why), Some(staging)) => {
                    let why = self.discard_staging(staging, &mut step.trashing, why);
                    items.push((item.request.at, Outcome::Failed(why)));
                }
            }
        }
        let mut gone: Vec<Target> = Vec::new();
        let mut leaving: Vec<Target> = Vec::new();
        for item in &checked {
            let outcome = match staged.get(&item.request.at) {
                Some(staging) => {
                    self.move_staged(item, staging, on_conflict, catalog, mounts, &mut step)
                }
                None => self.move_item(item, on_conflict, catalog, mounts, &mut step),
            };
            if matches!(outcome, Outcome::Done(_)) {
                gone.extend(item.request.lone());
                leaving.extend(item.request.left());
            }
            items.push((item.request.at, outcome));
        }
        let Step {
            trashing,
            moves,
            walks,
            ..
        } = step;
        // ADR-0409 decision 14: the trash lock is released before the catalog and the references.
        let bundled = trashing.finish(&*self.store);
        self.follow_moves(catalog, mounts, hold, &moves, touched);
        // A skill or hook folder a merge was to leave went only when it is no such item now where the pairs put it (its
        //   marker did move — a folder removed is none). One that merged away whole is the destination's item, one that
        //   an earlier item of the call let move whole by its own rename is the same item at its new path: either way
        //   its references follow the pairs.
        gone.extend(leaving.into_iter().filter(|target| {
            target
                .marker_folder
                .as_ref()
                .is_some_and(|(marker, folder)| {
                    let now = mapped(&moves.pairs, folder).unwrap_or_else(|| folder.clone());
                    catalog
                        .get(&key(&now))
                        .is_none_or(|item| item.kind != marker.folder_kind())
                })
        }));
        let mut relocated = Relocated {
            items,
            mapping: moves
                .pairs
                .iter()
                .map(|pair| {
                    let (old, new) = (pair.old.as_str(), pair.new.as_str());
                    (old.to_owned(), new.to_owned(), pair.exact)
                })
                .collect(),
            detached: Vec::new(),
            detached_exact: Vec::new(),
            written: Vec::new(),
            skipped: Vec::new(),
            agents: Vec::new(),
            stopped: None,
            unfixed: None,
            new_agent_preset: None,
            bundled,
            walks,
        };
        if !moves.pairs.is_empty() {
            self.follow_refs(
                &moves.pairs,
                &gone,
                detach,
                &judged,
                port,
                catalog,
                mounts,
                hold,
                touched,
                &mut relocated,
            );
        }
        Ok(relocated)
    }
}

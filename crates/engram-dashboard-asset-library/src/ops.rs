//! Step-9b file operations — inherent [`LibraryService`] methods answering crate types: delete (into the item's own mount's
//! `.trash`), restore (back out of it), and move and rename — on one volume a no-replace rename, across volumes a copy
//! whose original then goes into its trash —, and copy (a staged copy placed in the hold, no reference fix). Each runs
//! plan → execute → fix references (ADR-0335) under one `Change` hold (ADR-0409 M1).
//!
//! ## Rules (invariants)
//!
//! - **Per item** (ADR-0409): every given path answers on its own ([`Outcome`]) — done, skipped ([`Skip`]: a path given
//!   with a folder above it — only the folder counts —, a move into the folder it is in, a taken name with `on_conflict`
//!   skip), a conflict, or failed with a code — and what finished stays finished. Refused
//!   per item before the hold: a spelling that is no library path or holds a dot or temp name (a path under `.trash`
//!   included) `item-path-invalid`, a mount's top `virtual-root-read-only`, a mount
//!   that cannot be read `library-unavailable` (walked again first — ADR-0400 decision 6). Inside the hold, before any
//!   disk step: the mount judged again from the recorded state, the link admission (ADR-0365 — `path-through-link`), and
//!   a no-follow stat (absent `not-found`).
//! - **The wait before the ticket** (ADR-0409 decision 14): delete, restore and copy always may touch `.trash`, a move
//!   with `overwrite` or with an item crossing volumes; those run through [`LibraryService::change_held_at`] with the
//!   waiting count — raised just before the ticket (after a move's probes and a move's or a copy's copies), lowered after
//!   the hold or on any earlier exit. The trash lock they take in the hold = `trashing.rs`.
//!
//! The rules of one operation stand at the head of the file whose code they govern: `delete.rs`, `moves.rs`, `copies.rs`,
//! `restore.rs` — and, for a step that several operations share, `referrers.rs` (who refers to what goes), `placing.rs`
//! (an item onto its name, a merge), `staging.rs` (a copy made before the ticket), `trashing.rs`, `catalog_update.rs`,
//! `reference_fix.rs`, all in `ops/`.
// ADR-0335
// ADR-0365
// ADR-0400 decision 6
// ADR-0409

mod catalog_update;
mod copies;
mod delete;
mod moves;
mod placing;
mod reference_fix;
mod referrers;
mod restore;
mod staging;
mod trashing;

use std::path::PathBuf;

use engram_dashboard_agent::launch::Reason;
use engram_dashboard_agent::profile::NewAgentPreset;
use engram_dashboard_agent::types::AgentId;
use serde_json::{json, Value};

pub use self::referrers::{DeletePlan, Role};
use self::referrers::{Marker, Target};
pub(crate) use self::trashing::Trashing;
use crate::catalog::{key, within, Catalog};
use crate::edit::lib_path;
use crate::format::read::ITEM_PATH_INVALID;
use crate::gate::NOT_FOUND;
use crate::mounts::{admits_inside, virtual_path, Mount, MountPath, Mounts};
use crate::path::LibPath;
use crate::relink::{RelinkSkip, RelinkStop};
use crate::rename::GitTree;
use crate::{virtual_root_read_only, LibraryRefusal, LibraryService};

/// The code of a delete whose items are referenced, refused for the whole call (`Conflict`; `args` = `{plan,
/// plan_digest, forms}` — the referencing preset files and agents, and the two ways to go on: `yes` keeps the
/// references, `yes` + `detach_refs` + that `plan_digest` removes them).
// ADR-0339
// ADR-0409 decision 2
pub const DELETE_UNCONFIRMED: &str = "delete-unconfirmed";

/// The code of a trash row that is never restored (`args` = `{path}`): a staging row, an `other` row, a name with a dot
/// or in base's temp shape.
// ADR-0409 decision 8
pub const NOT_RESTORABLE: &str = "not-restorable";

/// The code of a trash row that lies inside a root of its bundle (`args` = `{path, root}`): the root is the row.
// ADR-0409 decision 8
pub const INSIDE_ROOT: &str = "inside-root";

/// The code of a move whose destination folder is the item itself or lies inside it (`args` = `{path, to}`) — judged by
/// path key and, before the ticket, by canonical path and identity as `mounts::overlap` judges folders.
// ADR-0409
pub const INTO_ITSELF: &str = "into-itself";

/// The code of a move under `overwrite` of a file onto a folder of the same name or the reverse (`args` = `{path,
/// to}`) — that entry's conflict, nothing moved.
// ADR-0409 M8
pub const KIND_MISMATCH: &str = "kind-mismatch";

/// The code of a move or rename that takes a referenced skill's lone `SKILL.md` away from directly under its skill
/// folder, or a merge that would leave a referenced skill folder without its `SKILL.md` (an entry left behind, or the
/// file to a keep-both name), refused for the whole call (`Conflict`; `args` as [`DELETE_UNCONFIRMED`]'s) — also when
/// the call takes a referenced hook's marker too. Also a merge's `left` reason (`args` = `{path}`, no plan) for a
/// `SKILL.md` kept in place because an entry stayed, or it would have taken a keep-both name, that the hold's plan did
/// not name, or whose name was taken after the check; a new call plans it afresh.
// ADR-0339 M110
// ADR-0409 decision 2
// T-125
pub const SKILL_UNCONFIRMED: &str = "skill-unconfirmed";

/// [`SKILL_UNCONFIRMED`] for a hook's `hooks.json` (a lone one renamed or moved out of its referenced hook folder, or a
/// merge leaving such a folder without it): the call's refusal when only hook folders are referenced, and a merge's
/// `left` reason for a `hooks.json` kept in place.
// ADR-0420 decision 14
pub const HOOK_UNCONFIRMED: &str = "hook-unconfirmed";

/// The code of a move or rename that takes a well-known path (or a folder holding one) away while no lone marker it
/// takes is referenced, refused for the whole call (`Conflict`; `args` as [`DELETE_UNCONFIRMED`]'s, the plan naming the
/// Default-slot agents, the unset "Preset attached to new agents" and the role lines — none rewritten, so `yes` goes on
/// and `detach_refs` has nothing to detach).
// ADR-0520 decision 6
pub const WELL_KNOWN_UNCONFIRMED: &str = "well-known-unconfirmed";

/// The code of `detach_refs` on a move or rename with no item of a detachable shape — no lone `SKILL.md` or
/// `hooks.json` leaving its folder and no merge leaving a skill or hook folder without its marker (`InvalidArgument`,
/// `args` = `{}`).
// ADR-0339 M108
// ADR-0420 decision 14
pub const DETACH_REFS_INVALID: &str = "detach-refs-invalid";

/// The code of a move onto a same-name folder on another volume (`args` = `{path, to}`) — that item's conflict, nothing
/// copied or moved: a merge is not done across volumes.
// ADR-0409 decision 12
pub const CROSSES_VOLUMES: &str = "crosses-volumes";

/// The code of a move across volumes or a copy whose item holds links (`args` = `{path, links}` — their virtual
/// paths): nothing copied or moved.
// ADR-0365
pub const LINKS_INSIDE: &str = "links-inside";

/// The code of a move across volumes whose item changed between its copy and its hold — an entry added or removed, a
/// kind or a tag changed, a racy file's bytes (`args` = `{path, staging}`): the item and its copy are both kept.
// ADR-0409 decision 12
pub const SOURCE_CHANGED: &str = "source-changed";

/// The code of a move or a copy whose mounts changed under it (`args` = `{path, to}`): a move across volumes or a copy
/// whose hold finds the mount registrations changed since its copy (the root generation moved — the copy is kept,
/// `staging` names it), or a rename in the hold answering that its destination lies on another volume although the
/// volume probe found one volume.
// ADR-0377
// ADR-0409 decision 13
pub const TARGET_MOUNT_CHANGED: &str = "target-mount-changed";

/// The code of a copy onto a same-name folder (`args` = `{path, to}`) under any `on_conflict` — that item's conflict,
/// nothing copied: a copy is not merged into a folder (as a move across volumes is not — ADR-0416 decision 5).
// ADR-0416
pub const COPY_MERGE_REFUSED: &str = "copy-merge-refused";

/// What one item or row of an operation came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome<T> {
    Done(T),
    /// Not acted on, and why.
    Skipped(Skip),
    /// A name collision — nothing replaced.
    Conflict(Reason),
    Failed(Reason),
}

/// Why an item was not acted on.
#[derive(Clone, Debug, PartialEq)]
pub enum Skip {
    /// It lies inside this folder, given in the same call: only the folder counts (P5).
    Inside(String),
    /// A move into the folder it is already in, or a rename to its own spelling (P5).
    InPlace,
    /// Something is at this destination path and `on_conflict` said skip.
    Taken(String),
    /// Something came to this destination path during a staging copy (a move across volumes, or a copy) and `on_conflict`
    /// said skip: the copy's staging, named as a failed item names it (`staging_row`, or `staging` · `staging_disk` · `staging_kept`).
    TakenDuringCopy { path: String, staging: Value },
}

/// A row of a mount's trash: the mount, the bundle and the row's path inside the bundle (its path in the mount).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrashAddress {
    pub mount: String,
    pub bundle: String,
    pub path: String,
}

/// What a reference fix that stopped part-way left as it was, besides the file its stop names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unfixed {
    /// The preset files it did not get to, in walk (path) order.
    pub presets: Vec<String>,
    /// The agents whose attachments still name an old or deleted path, in id order — the one whose write the stop is
    /// included.
    pub agents: Vec<AgentId>,
    /// "Preset attached to new agents" still names one.
    pub new_agent_preset: bool,
}

impl Unfixed {
    /// `None` when nothing is left.
    fn any(self) -> Option<Self> {
        (self != Self::default()).then_some(self)
    }
}

/// One given path of a delete and what came of it — done: where it went.
#[derive(Clone, Debug, PartialEq)]
pub struct DeleteItem {
    pub path: String,
    pub outcome: Outcome<TrashAddress>,
}

/// The answer of [`LibraryService::delete`].
#[derive(Debug)]
pub struct DeleteAnswer {
    /// In the order given.
    pub items: Vec<DeleteItem>,
    /// With `detach_refs`: the deleted paths whose references were removed (the items that went) — each path and all
    /// under it.
    pub detached: Vec<String>,
    /// With `detach_refs`: the folders whose references were removed with their lone `SKILL.md` or `hooks.json` — the
    /// folder's own path alone, never what else it holds.
    pub detached_exact: Vec<String>,
    /// The preset files written (lines dropped), in walk (path) order.
    pub written: Vec<String>,
    /// The preset files skipped, each with its refusal; a row whose path is a mount's name: that mount could not be read.
    pub skipped: Vec<RelinkSkip>,
    /// The agents whose attachments lost a deleted preset path, in id order.
    pub agents: Vec<AgentId>,
    /// Why the reference fix stopped part-way (the items stay deleted); `None` = it ran to the end or did not run.
    pub stopped: Option<RelinkStop>,
    pub unfixed: Option<Unfixed>,
    /// "Preset attached to new agents" as this call left it, when the same save changed it (re-pointed, or reset by a
    /// detach); `None` = unchanged.
    // ADR-0490 decision 6
    pub new_agent_preset: Option<NewAgentPreset>,
}

/// One given path of a delete as [`LibraryService::plan_delete`] foresees it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedDelete {
    pub path: String,
    /// As the delete's own row, `Done` = it would go.
    pub outcome: Outcome<()>,
    /// Who refers to what this path takes away; `None` = nothing does, or the path is not judged (a skip, a spelling or
    /// a mount the delete refuses).
    pub plan: Option<DeletePlan>,
}

/// The answer of [`LibraryService::plan_delete`].
#[derive(Clone, Debug, PartialEq)]
pub struct DeletePreview {
    /// In the order given.
    pub items: Vec<PlannedDelete>,
    /// The plan of the whole call — the one [`DELETE_UNCONFIRMED`] would carry, empty when nothing refers.
    pub plan: DeletePlan,
}

/// One row of a restore and what came of it — done: the virtual path it is back at.
#[derive(Clone, Debug, PartialEq)]
pub struct RestoreItem {
    pub row: TrashAddress,
    pub outcome: Outcome<String>,
}

/// The answer of [`LibraryService::restore`].
#[derive(Debug)]
pub struct RestoreAnswer {
    /// In the order given.
    pub items: Vec<RestoreItem>,
}

/// How a move or a copy answers a name taken at its destination — Explorer's three choices; none = that item's
/// conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnConflict {
    /// The entry there goes to its mount's `.trash`, then the item takes its name (ADR-0339 decision 1).
    Overwrite,
    /// The item stays where it is.
    Skip,
    /// The item takes the next free keep-both name (`name (2)`, `name (3)` …).
    KeepBoth,
}

/// What a moved item came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// The virtual path it is at now — a merged folder: the folder it merged into.
    pub to: String,
    /// The entries an overwrite moved into the trash of their mount, in move order.
    pub trashed: Vec<TrashAddress>,
    /// A move across volumes: the trash row its original went to, in its own mount's trash.
    pub original: Option<TrashAddress>,
    /// A merge: the entries left where they were, each with why (`name-exists` — skipped or colliding —,
    /// `kind-mismatch`, [`SKILL_UNCONFIRMED`] · [`HOOK_UNCONFIRMED`] — a skill's `SKILL.md` or a hook's `hooks.json`
    /// kept because an entry stayed behind, it would have taken a keep-both name, or a hook's would have landed beside
    /// a `SKILL.md`, that the judgement had not planned, or its name was taken after the check —, a failure's code); the folders holding them stay, and so does a source folder whose removal failed (named here
    /// too).
    pub left: Vec<(String, Reason)>,
}

/// One given path of a move or rename and what came of it.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveItem {
    pub path: String,
    pub outcome: Outcome<Moved>,
}

/// The answer of [`LibraryService::move_items`] and [`LibraryService::rename`].
#[derive(Debug)]
pub struct MoveAnswer {
    /// In the order given.
    pub items: Vec<MoveItem>,
    /// Every old → new pair the references followed, as spelled from the virtual root, in move order — each pair maps
    /// what the pairs before it made of a path: each item moved whole and, in a merge, each entry moved whole and each
    /// source folder emptied (removed, or named in `left` when its removal failed) whose `SKILL.md` became the
    /// destination's. `(old, new, exact)`: `exact` =
    /// only `old` itself maps, nothing below it (such an emptied folder).
    pub mapping: Vec<(String, String, bool)>,
    /// With `detach_refs`: the old paths of the `SKILL.md` and `hooks.json` files whose references were removed.
    pub detached: Vec<String>,
    /// With `detach_refs`: the skill and hook folders those files left, whose references were removed — the folder's own
    /// path alone, never what else it holds.
    pub detached_exact: Vec<String>,
    /// The preset files written, in walk (path) order.
    pub written: Vec<String>,
    /// The preset files skipped, each with its refusal; a row whose path is a mount's name: that mount could not be read.
    pub skipped: Vec<RelinkSkip>,
    /// The git working trees the files written or skipped lie in, judged from each file's folder, each `(mount, tree)`
    /// once in list order — they were rewritten whole without asking (ADR-0409 decision 4).
    pub trees: Vec<(String, GitTree)>,
    /// The agents whose attachments were re-pointed, in id order.
    pub agents: Vec<AgentId>,
    /// Why the reference fix stopped part-way (the items stay moved); `None` = it ran to the end or did not run.
    pub stopped: Option<RelinkStop>,
    pub unfixed: Option<Unfixed>,
    /// "Preset attached to new agents" as this call left it, when the same save changed it (re-pointed, or reset by a
    /// detach); `None` = unchanged.
    // ADR-0490 decision 6
    pub new_agent_preset: Option<NewAgentPreset>,
}

/// What a copied item came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Copied {
    /// The virtual path the copy is at.
    pub to: String,
    /// The entry an overwrite moved into the trash of its mount.
    pub trashed: Option<TrashAddress>,
}

/// One given path of a copy and what came of it.
#[derive(Clone, Debug, PartialEq)]
pub struct CopyItem {
    pub path: String,
    pub outcome: Outcome<Copied>,
}

/// The answer of [`LibraryService::copy_items`].
#[derive(Debug)]
pub struct CopyAnswer {
    /// In the order given.
    pub items: Vec<CopyItem>,
}

#[cfg(test)]
thread_local! {
    /// Run once on the operating thread after the call's judgement, right before its hold — a test lands a change there.
    pub(crate) static BEFORE_HOLD: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// The next move on this thread runs its hold without the trash waiting count — a test makes its trash step
    /// unexpected.
    pub(crate) static UNRESERVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// [`BEFORE_HOLD`]'s seam; nothing outside tests.
fn before_hold() {
    #[cfg(test)]
    if let Some(hook) = BEFORE_HOLD.with(|hook| hook.borrow_mut().take()) {
        hook();
    }
}

/// One item of a move, rename or copy: where it was given, where it is and where it goes; a lone marker (`SKILL.md`,
/// `hooks.json`) leaving its folder carries which and that folder (from the catalog — ADR-0339 M110 · ADR-0420
/// decision 14), a folder merging into one of its name the marker file of each skill or hook folder the merge would
/// leave without it ([`LibraryService::plan_leaves`]).
#[derive(Clone, Debug)]
struct Request {
    at: usize,
    path: LibPath,
    dest: LibPath,
    marker_folder: Option<(Marker, LibPath)>,
    leaves: Vec<LibPath>,
    /// It is copied into a staging before the ticket and never merged: a move whose destination folder lies on another
    /// volume (the volume probe), or a copy.
    stages: bool,
    /// A copy into its item's own folder ([`LibraryService::into_own_folder`], judged before the ticket): it takes a copy
    /// name.
    own_folder: bool,
}

impl Request {
    /// The detach target of a lone marker leaving its folder: its references to the folder (or the file) go with it,
    /// agents never.
    fn lone(&self) -> Option<Target> {
        self.marker_folder.clone().map(|folder| Target {
            at: self.at,
            path: self.path.clone(),
            marker_folder: Some(folder),
        })
    }

    /// The detach targets of the skill and hook folders a merge would leave without their marker, as
    /// [`Request::lone`]'s.
    fn left(&self) -> impl Iterator<Item = Target> + '_ {
        self.leaves.iter().map(|file| Target {
            at: self.at,
            path: file.clone(),
            marker_folder: Marker::of_file(file.file_name()).zip(file.parent()),
        })
    }

    /// Every detach target of this item (ADR-0339 M110).
    fn targets(&self) -> Vec<Target> {
        self.lone().into_iter().chain(self.left()).collect()
    }
}

/// One side of a move: the mount, the path in it and the disk path.
#[derive(Clone, Debug)]
struct Side {
    mount: Mount,
    rest: MountPath,
    disk: PathBuf,
}

impl Side {
    fn lib(&self) -> LibPath {
        virtual_path(&self.mount.name, Some(&self.rest))
    }

    /// The entry `name` inside this folder; `None` = no library name.
    fn child(&self, name: &str) -> Option<Side> {
        let rest = MountPath::parse(&format!("{}/{name}", self.rest.as_str())).ok()?;
        Some(Side {
            disk: self.disk.join(name),
            mount: self.mount.clone(),
            rest,
        })
    }

    /// The path `rest` in this side's mount.
    fn at(&self, rest: MountPath) -> Side {
        Side {
            disk: rest.to_path(&self.mount.folder),
            mount: self.mount.clone(),
            rest,
        }
    }
}

/// `path` spelled as the catalog spells it: its deepest leading part the catalog holds as an item or a folder takes the
/// catalog's spelling, the names below it stay as given (as given throughout when the catalog holds no part of it).
fn catalog_spelling(catalog: &Catalog, path: &LibPath) -> LibPath {
    let names: Vec<&str> = path.as_str().split('/').collect();
    for n in (2..=names.len()).rev() {
        let part =
            LibPath::parse(&names[..n].join("/")).expect("a leading part of a library path is one");
        let at = key(&part);
        let held = catalog
            .get(&at)
            .map(|item| &item.path)
            .or_else(|| catalog.folders().find(|folder| key(folder) == at));
        if let Some(held) = held {
            let rest = &names[n..];
            let spelled = match rest.is_empty() {
                true => held.as_str().to_owned(),
                false => format!("{}/{}", held.as_str(), rest.join("/")),
            };
            return LibPath::parse(&spelled).expect("a re-spelled library path is one");
        }
    }
    path.clone()
}

impl LibraryService {
    /// The path a delete acts on and its disk path: `spelled` (the catalog's spelling of `given`) when it passes the link
    /// admission too and the store's identities say both name one disk entry, else `given` (admitted by the caller as
    /// `given_disk`). Two entries can share one catalog key (a case-sensitive folder on Windows, a volume whose case table
    /// differs on rare characters), and a delete must act on the entry it was given. No identity (an error) keeps `given`.
    /// Identities follow links, so two links to one target spelled apart read as one entry (not handled).
    fn same_entry_spelling(
        &self,
        mounts: &Mounts,
        given: &LibPath,
        given_disk: PathBuf,
        spelled: LibPath,
    ) -> (LibPath, PathBuf) {
        if spelled.as_str() == given.as_str() {
            return (spelled, given_disk);
        }
        // ADR-0365: the link-following identity probe runs only on spellings the no-follow admission passed.
        let Ok(spelled_disk) = self.admit(mounts, &spelled) else {
            return (given.clone(), given_disk);
        };
        let same = matches!(
            (self.store.identity(&given_disk), self.store.identity(&spelled_disk)),
            (Ok(a), Ok(b)) if a == b
        );
        match same {
            true => (spelled, spelled_disk),
            false => (given.clone(), given_disk),
        }
    }
}

/// The library path a delete, a move or a rename may take: a library path below a mount's top with no dot or temp
/// name — or why not.
fn deletable(given: &str) -> Result<LibPath, Reason> {
    let path = lib_path(given).map_err(reason_of)?;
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
    Ok(path)
}

/// The paths given inside another given path (or given twice) — `(where given, path)` each — with the path of the one it
/// lies in: only that one counts (ADR-0409 · P5).
fn nested(paths: &[(usize, &LibPath)]) -> Vec<(usize, String)> {
    paths
        .iter()
        .enumerate()
        .filter_map(|(i, (at, path))| {
            paths
                .iter()
                .enumerate()
                .find(|(j, (_, other))| {
                    *j != i && within(path, Some(other)) && (key(path) != key(other) || *j < i)
                })
                .map(|(_, (_, other))| (*at, other.as_str().to_owned()))
        })
        .collect()
}

/// A trash row as an answer's `args` value.
pub(crate) fn address_json(row: &TrashAddress) -> Value {
    json!({ "mount": row.mount, "bundle": row.bundle, "path": row.path })
}

/// Whether a move's or a copy's hold takes the trash waiting count when it may touch `.trash` — always, outside tests
/// ([`UNRESERVED`]).
fn reserved() -> bool {
    #[cfg(test)]
    if UNRESERVED.with(|unreserved| unreserved.replace(false)) {
        return false;
    }
    true
}

pub(crate) fn reason(code: &str, args: Value) -> Reason {
    Reason {
        code: code.to_owned(),
        args,
        line: None,
    }
}

fn not_found_reason(path: &str) -> Reason {
    reason(NOT_FOUND, json!({ "path": path }))
}

/// The reason of a per-item refusal (an admission or a mount judgement — never the agent store's).
fn reason_of(refusal: LibraryRefusal) -> Reason {
    match refusal {
        LibraryRefusal::Refused { reason, .. } => reason,
        LibraryRefusal::Store(_) => unreachable!("a per-item check refuses with a reason"),
    }
}

#[cfg(test)]
mod tests;

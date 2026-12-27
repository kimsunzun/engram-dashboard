//! # engram-dashboard-asset-library — the preset library
//!
//! The library holds instruction, skill, hook, settings and preset files in the folders of its mounts. This crate reads,
//! checks and resolves them and makes the launch materials; the daemon creates the service, plugs its ports in, passes
//! it values and calls the first start and the boot scan (ADR-0311 · ADR-0382).
//!
//! ## Dependency rule (invariant)
//!
//! - Among workspace crates exactly agent · platform · command · base (ADR-0311 decision 2). agent defines the ports this
//!   crate implements or calls; agent does not know this crate. This crate calls no daemon internals.
//! - No test feature (ADR-0311 decision 4): fakes are `#[cfg(test)]` inside the crate.
//! - No network client, no process runner — settings are not schema-checked, so nothing is fetched or probed
//!   (ADR-0359).
//! - No OS `cfg`: OS behaviour comes from platform (the platform gates 4 · 6 file lists do not name this crate).
//!
//! ## Backend extensibility (invariant — TRD S25 step-7 §1-1)
//!
//! Adding a harness to the registry (its id, its launch and its settings view) must make
//! tags, raw settings fields, the selection of what an agent loads, the hand-over checks and the notices work with no
//! change here. So:
//!
//! - A backend tag and a raw-field name are strings, accepted only when the registry knows the word (ASCII
//!   case-insensitive). There is no backend enum here.
//! - The registry is reached only through [`backends::Backends`]; [`backends::AgentBackends`] is the only code here that
//!   calls the injected harness port (ADR-0441).
//! - Every per-backend difference comes from a port answer; the code never branches on a backend word, and no backend
//!   name appears in the source outside tests, doc comments describing today's port answers and built-in content.
//!
//! ## Gates
//!
//! `.github/workflows/ci.yml` holds the commands and expected values (canonical — not copied here), as steps
//! `asset-library gate 1`–`4` (ADR-0311 decision 6 numbering; gate 3 is the shared messaging step): ① the test line
//! `cargo test -p engram-dashboard-asset-library` · ② the direct workspace dependency name set {agent · asset-library ·
//! base · command · platform} and no direct `tauri*` package · ③ `asset_library` in the messaging isolation regex ·
//! ④ zero `use tauri` lines under `src/`.
//!
//! ## The service
//!
//! [`LibraryService`] owns the catalog behind the ADR-0324 gate (`gate.rs` — the lock order and the ticket rules are
//! there). Library files in a mount's folder are read with the store directly (local by assumption). Every stat, list,
//! canonicalize, file identity or read of a folder outside the library — folder entries, native skill roots, the working
//! folder, a mount's folder itself and its ancestors (`mounts::overlap`, and the detail reads' containment check, which
//! canonicalizes the mount's folder before it resolves anything below it — `detail.rs`, ADR-0492) — goes through
//! [`folder::BoundedIo`], never under the library lock — except a rename's one bounded stat of a mount folder whose file
//! reads as not found inside its hold (`rename::LibraryService::mount_gone`, ADR-0405 decision 3). The built-in copy's
//! sync (`defaults.rs`, run by the daemon) and a restore's read of the shipped originals and of the digest record
//! (`defaults.rs` — before and after its hold, never under the library lock), the launch folder (`prepare_in`, the sweep, `release`), `library.json` (`config.rs`), the
//! folder a mount command's `create` or the first start creates, and the `.git/info/exclude` line of a mount's `.trash`
//! ([`LibraryService::exclude_trash`] — a job of the service's spawner, holding no library lock) use std `fs`.
//!
//! ## The mounts
//!
//! The library is one virtual root whose top holds named mounts, each mapped to a folder (`mounts.rs` — ADR-0396 ·
//! ADR-0400). Every path the service takes, keeps or answers is virtual (`<mount>/…`); it is joined to a mount's folder
//! only at the disk boundary, through `mounts.rs`, and a path whose first name names no registered mount reads as
//! absent. The built-in mount `built-in` maps to the editable copy of the shipped originals, which the daemon syncs
//! before [`LibraryService::new`] (`defaults.rs` — ADR-0515); it is in the mount table after the registered mounts,
//! scanned into the catalog, read and written like any of them — its own `.trash` included — and never stored in
//! `library.json`; it keeps its reserved name, and a mount command naming it refuses [`MOUNT_RESERVED`] (ADR-0520
//! decisions 1, 3 and 4). The paths other features look up there are [`path::WellKnown`]. A computation that resolves judges each mount it reaches on its own (`resolve.rs` ·
//! `read_states` — ADR-0400 decision 19); what it stats or reads ahead of resolving follows references by the
//! resolution's own tag rule (`resolve::TagRule`). The mount list is persisted in `library.json` (`config.rs` — ADR-0375 ·
//! ADR-0376), read by the daemon before [`LibraryService::new`]; `new` does no disk work. The
//! mount commands ([`LibraryService::add_mount`] · [`LibraryService::remove_mount`] ·
//! [`LibraryService::relocate_mount`] · [`LibraryService::rename_mount`]) and [`LibraryService::first_start`] are the
//! only writers of the setting. Add and
//! relocate judge the folder's overlap with the other mounts (the built-in's included) and with the shipped originals
//! the built-in is copied from (ADR-0515 — they stay outside the library) and stat it on one read budget
//! (`mounts::overlap` — fail closed; a folder `create` makes is made only after the judgement passed), then walk it and
//! publish it under a `Root` ticket (`gate.rs` `Gate::change_mount`); remove drops the mount and its range, touching no
//! file; rename re-points every reference to the mount in the preset files and the agents, re-keys its range and
//! renames it, all in one `Root`-ticket write-lock hold (`rename.rs` · `Gate::rename_mount` — ADR-0400 decision 12);
//! each raises the one root generation (ADR-0400 decisions 9–16). The first start stats the default place and
//! publishes it as the mount `default_library` without a walk (ADR-0382). Each writes `library.json` — every published
//! mount, one at the default place as `"default"` — only after its publish succeeded (ADR-0381): a refused publish
//! writes nothing, and a write that fails leaves the new mounts live and the setting `unsaved` — nothing is undone, and
//! repeating the same command saves again (the list last saved tells a repeat from a mistake — ADR-0400 decision 14).
//! One mount-change mutex serializes them across the publish and the write; under it they take the gate's locks, the
//! leaf mutexes (the config's state, the held overlaps, the load judgement's state — each held for no IO), the
//! registry's read lock under the library read lock for the reference counts, and do bounded folder IO (the new
//! folder's checks, a rename plan's `.git` stats, the final status); a rename also writes preset files, stats the
//! folder of a mount whose file read as not found, and calls the profile-edit port inside its hold. A read-only
//! `library.json` refuses every mount command first. `agent.new
//! {presets}` re-checks the change number its judgement was made at inside the registry's insert
//! ([`LibraryService::change_number`] — a leaf read), so a rename's agents pass either rewrites the new agent or the
//! insert judges again (ADR-0400 decision 18).
//!
//! The daemon never walks the library before it is reachable (ADR-0382): on every start, after the first-start step,
//! it calls [`LibraryService::start_boot_scan`], which runs the first scan on a background job and returns at once.
//! Once per run, before any mount is stat'ed or changed — by that job, a reader, a launch, `status` or a mount command,
//! whichever comes first, the others waiting for it — the mounts are judged against each other: a mount overlapping an
//! earlier one is held — registered, never walked, read as unreadable naming the other — until it is relocated or
//! removed, or a mount change frees it: every hold is recomputed in mount order after each mount change, and a mount
//! it releases is walked once the change is saved (ADR-0400 decision 10). The built-in mount and
//! the shipped originals are judged first and never held: a saved mount overlapping either is (ADR-0520 decision 4).
//! Catalog readers wait for the scan at the first-scan entrance; launch checks skip the
//! entrance and do not wait.
//! Every scan stats the mounts it would walk in one bounded batch before it draws its ticket; a mount that does not stat
//! `Ok`, or whose walk fails, is not walked and is kept as that mount's last known state ([`State::seen`]) — the scan
//! still applies the others. A mount can be read only when walked and `Ok` when last seen — one rule for every reader.
//! A read or write inside one that cannot be stats it fresh (one not there takes that state without a ticket), walks
//! it again if it is back, and otherwise refuses [`LIBRARY_UNAVAILABLE`] with `mount` before any change, so a write
//! never touches its disk under the write lock; a relink skips its files. Whole-tree reads answer from the readable
//! mounts and name the others (ADR-0400 decisions 6 and 17).
//!
//! The root generation starts each run at the base the daemon draws (`LibraryValues::root_generation_base`), so a
//! generation kept from an earlier run does not match; generations are compared only for equality (ADR-0381).
//!
//! ## Preset views and edits
//!
//! `edit.rs` holds the `preset.get` view, the preset edits, the draft check and the folder preview. Each edit is one
//! [`LibraryService::change_at`]: link admission, then the read of the file's current bytes, the operation, the write
//! (skipped when nothing changed) and the per-item apply, all under the write lock; the folders an `add` names are
//! stat'ed before it, outside every lock. A preset item carries `rev`, the SHA-256 of the bytes it was made from
//! (ADR-0378), so `preset.get` reads no preset file. The rules are in the `edit.rs` header and in those of the
//! files in `edit/`.
//!
//! ## Agent-preset view and edits
//!
//! `agent_edit.rs` holds the `agent.presets` view and the attachment edits. An edit never mutates the profile
//! registry: inside one [`LibraryService::change_at`] it reads the agent, judges the request against the catalog and
//! writes through the profile-edit port, which the daemon plugs in once ([`LibraryService::plug_profile_edit`] — a
//! weak cell); an empty or dead cell refuses `profile-edit-unavailable` (ADR-0380). The rules are in the
//! `agent_edit.rs` header.
//!
//! ## Relink and create
//!
//! `relink.rs` holds `relink`: inside one [`LibraryService::change_at`] it rewrites each preset file that lists an old
//! path through the edits' per-file pipeline, then the agents once through the profile-edit port (ADR-0335); a
//! per-file refusal skips the file and an IO failure stops the walk. `create.rs` holds `newFolder` · `newFile`: inside
//! one change, the store's create refusing a taken name (never a replace) or a missing folder, the new item or folder
//! entered into the catalog.
//! The rules are in each file's header.
//!
//! ## The trash
//!
//! `trash.rs` holds what a mount's `.trash` holds and how it is touched without following a link (ADR-0409): the trash
//! lock — one for every mount, after the library lock and before the turn mutex — and its waiting count, which a step
//! that may touch `.trash` raises before its ticket ([`LibraryService::change_held_at`], a `Change` hold whose body
//! raises the change number before its agents pass — ADR-0409 M1); the trash-folder check, bundle ids, the bundle record and the
//! bundle-shell pruning; the `.git/info/exclude` line; the trash view (`LibraryService::trash_view`), which reads each
//! mount's `.trash` through the store on a bounded job (`BoundedIo::run_all`, ADR-0409 M15), holding no library lock —
//! a mount held as overlapping another is named, never read; and emptying and permanent delete
//! (`LibraryService::empty_trash` — ADR-0408), which remove the rows a caller names for good through the store
//! (`LibraryStore::remove_tree`, a link removed as a link), per bundle under the trash lock, holding no library lock and
//! no ticket.
//! The store's renames never replace (`store.rs`). The rules are in its header. `ops.rs` holds the file operations on top
//! of it — delete (each item into its own mount's `.trash`, with `yes` / `detach_refs` and the plan digest judged again
//! inside the hold, the folder it left re-classified in the same hold), restore (back to the same path, never
//! overwriting), and move and rename (no-replace renames, merge, an overwrite's displaced entry into the trash, the range
//! re-keyed and re-classified in the same hold, the references rewritten in every readable mount and the agents without
//! a plan confirmation; across volumes — found by a volume probe — a staged copy made before the ticket and checked
//! again in the hold, the original then into its own mount's trash), and copy (every copy, one inside a mount too, staged
//! before the ticket the same way and placed in the hold by the no-replace rename — into its own folder as ` - Copy` —,
//! a staging that does not take its place into the trash, the copy walked into the catalog after the hold) — each one
//! `change_held_at` hold, with the trash lock when it may touch `.trash`. The rules
//! are in its header and in those of the files in `ops/`.
//!
//! ## Detail reads
//!
//! `read` answers an item's row, references, excerpt and settings fields from the catalog with no
//! disk read. Asked for `text`, it also reads the item's file after the library lock is released, and
//! [`LibraryService::skill_members`] · [`LibraryService::skill_member`] list and preview a skill folder's files — all
//! in `detail.rs`, through the store's containment check, which the app's re-check before an OS open shares, against
//! the mount's folder canonicalized on [`folder::BoundedIo`] (ADR-0492). The rules are in its header.
//!
//! ## Refusals
//!
//! A body refuses with [`LibraryRefusal`]: a [`RefusalClass`] plus an agent `launch::Reason`, or the profile store's
//! own error passed through. `host.rs` hands it 1:1 to agent as its port refusal, and agent maps the class onto the
//! bus code (ADR-0379); a refusal that applied nothing maps onto a code that does not keep the request id, except the
//! two `INTERNAL` cases of ADR-0379 decision 5 (`profile-edit-unavailable` and a profile-store write failure).
//!
//! ## Commands
//!
//! agent declares the commands and owns their vocabulary; `host.rs` implements its `LibraryCommandHost` port: it
//! parses the spellings with the bodies' own path rules, calls one body per command and converts the answer into
//! agent's declared rows, with no second body call and no read-back (ADR-0384). Bus codes stay in agent. The port
//! carries the `library.*`, `preset.*` and agent-preset commands and the `agent.new {presets}` judgement; the daemon
//! plugs this service into the command table. Among them the file and trash commands (`library.move` …
//! `library.restore`, ADR-0419) and the shell-only `library.emptyTrash`: the daemon's entrance refuses it to every control
//! route, so only the Engram app reaches `LibraryService::empty_trash` through the port.
// ADR-0311
// ADR-0324
// ADR-0378
// ADR-0379
// ADR-0380
// ADR-0381
// ADR-0382
// ADR-0386
// ADR-0409
// ADR-0419
// ADR-0492

pub mod agent_edit;
mod agent_resolution;
pub mod backends;
pub mod catalog;
pub mod config;
pub mod create;
pub mod defaults;
pub mod detail;
pub mod edit;
pub mod excerpt;
pub mod folder;
pub mod format;
mod gate;
pub mod graph;
pub mod host;
mod item_views;
pub mod launch;
mod load_judgement;
mod mount_commands;
mod mount_stat;
pub mod mounts;
pub mod ops;
pub mod path;
pub mod refs;
pub mod relink;
pub mod rename;
pub mod resolve;
mod scanning;
pub mod store;
pub mod trash;
pub mod validate;

use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};

use engram_dashboard_agent::launch::{escape_controls, Reason};
use engram_dashboard_agent::profile::{ProfileRegistry, StoreError};
use engram_dashboard_agent::profile_edit::ProfileEditPort;
use engram_dashboard_platform::fs::PathKey;
use serde_json::json;

pub(crate) use crate::agent_resolution::link_verdict;
use crate::agent_resolution::{extra_args, output_format, Want};
use crate::backends::Backends;
use crate::catalog::Catalog;
use crate::config::{ConfigFile, LibraryConfig};
use crate::folder::BoundedIo;
use crate::gate::Gate;
pub use crate::gate::{
    ChangeAnswer, Hold, MountSeen, MountState, MountsNow, Numbers, State, NOT_FOUND,
};
pub(crate) use crate::item_views::state_of;
use crate::item_views::{is_known, row};
pub use crate::item_views::{
    FolderNode, FolderRow, FoldersAnswer, ListAnswer, ListFilter, ListRow, ReadAnswer,
    UnavailableMount,
};
use crate::load_judgement::{Held, Judgement};
use crate::mount_commands::{mount_name_invalid, mount_name_taken, mount_not_found, same_folder};
pub use crate::mount_commands::{
    FirstStart, LibraryStatus, MountAnswer, MountRow, Pointing, Removal, RemoveAnswer,
};
pub(crate) use crate::mount_stat::{
    mount_key, mount_unavailable, reached_mounts, read_states, refuse_unusable_now,
    unavailable_mounts, ReadStats,
};
use crate::mounts::Mount;
use crate::path::LibPath;
pub use crate::scanning::RefreshReport;
use crate::store::LibraryStore;

/// The largest library file a scan or the list safety net reads. A longer file is a failed read: its item is kept as
/// it was and the scan reports the error.
pub const LIBRARY_READ_CAP: u64 = 16 * 1024 * 1024;

/// The code of a path that lies at or below a link inside the library (`args` = `{path}`) — such a path is never read
/// or merged (U1).
// ADR-0365
// TRD S25 step-7 B8
pub const PATH_THROUGH_LINK: &str = "path-through-link";

/// The code of a catalog read that could not be answered — no scan of the library could be applied (`args` =
/// `{message}`), or its range lies in a mount that cannot be read (`args` = `{mount, message}` — ADR-0400 decision 6)
/// — and of the ④ row, a library item reached in a mount that cannot be used (`args` = `{mount, message}`, one row per
/// mount). A launch leaves that row out for an absent mount and refuses on it for one that exists but cannot be read
/// (ADR-0387 · ADR-0400 decision 19).
// TRD S25 step-7 B8
pub const LIBRARY_UNAVAILABLE: &str = "library-unavailable";

/// The unreadable reason of a folder stat the bounded IO gave no answer for — never expected (`BoundedIo::stat_all`
/// answers every key it is asked); answered instead of aborting the command.
// ADR-0293
// ADR-0386
pub const STAT_UNANSWERED: &str = "the bounded stat gave no answer";

/// The unreadable reason of a folder listing the bounded IO gave no answer for — never expected
/// (`BoundedIo::list_all` answers every key it is asked); answered instead of aborting the launch check.
// ADR-0293
// ADR-0386
pub const LISTING_UNANSWERED: &str = "the bounded listing gave no answer";

/// The code of an edit whose root generation is not the current one (`args` = `{given, current}`).
// ADR-0377
pub const ROOT_GENERATION_STALE: &str = "root-generation-stale";

/// The code of a mount command (remove, relocate, rename) naming the built-in mount `built-in` — its name is reserved
/// and it stays mounted (`args` = `{mount}`, as given).
// ADR-0520 decision 4
pub const MOUNT_RESERVED: &str = "mount-reserved";

/// The code of a write whose target is the virtual root or a mount's top — a path of one name, or none (`args` =
/// `{path}`, absent for none): nothing is created at the top, and a mount's top changes only through the mount
/// commands.
// ADR-0400 decision 5
pub const VIRTUAL_ROOT_READ_ONLY: &str = "virtual-root-read-only";

/// The code of an `addMount` or `relocateMount` whose folder cannot be used — it could not be created, its stat did
/// not answer `Ok`, whether it overlaps could not be judged (an ask gave no answer — fail closed), or its walk failed
/// at the folder; nothing published, `library.json` not written (`args` = `{path, why}`).
// ADR-0379
// ADR-0381
// ADR-0400 decision 10
pub const LIBRARY_ROOT_UNUSABLE: &str = "library-root-unusable";

/// The code of a mount command while `library.json` is read-only for the run — newer or unreadable at load (`args` =
/// `{why}`).
// ADR-0376
// ADR-0400 decision 15
pub const LIBRARY_CONFIG_READ_ONLY: &str = "library-config-read-only";

/// The code of a mount command whose `library.json` write was refused or failed after the change was published —
/// published but not saved: the change stays live this run, the file keeps its setting, the next start follows the
/// file that is left, and repeating the same call saves again (`args` = `{why}`, which says so).
// ADR-0379
// ADR-0381
// ADR-0400 decision 14
pub const LIBRARY_CONFIG_WRITE_FAILED: &str = "library-config-write-failed";

/// The code of a mount name the name rules refuse (`args` = `{name, why}`).
// ADR-0400 decision 2
pub const MOUNT_NAME_INVALID: &str = "mount-name-invalid";

/// The code of an `addMount` whose name is registered at another folder, or a `renameMount` whose new name is another
/// mount's (`args` = `{name}` — the registered spelling).
// ADR-0400 decisions 7 and 12
pub const MOUNT_NAME_TAKEN: &str = "mount-name-taken";

/// The code of an `addMount` or `relocateMount` whose folder is another mount's, holds one or lies inside one (`args` =
/// `{path, with, mount}`: `with` = `mount`, `mount` names it). Only mounts are judged.
// ADR-0400 decision 10
pub const MOUNT_OVERLAPS: &str = "mount-overlaps";

/// The code of a mount command naming a mount that is not registered (`args` = `{mount}`).
// ADR-0400 decision 7
pub const MOUNT_NOT_FOUND: &str = "mount-not-found";

/// The code of a `renameMount` whose mount cannot be read — absent, unreadable, held as overlapping another, or not
/// walked — so its own references could not be rewritten (`args` = `{mount, state, why}`, `state` = `missing` |
/// `unreadable`); nothing applied.
// ADR-0400 decision 12
pub const MOUNT_UNUSABLE: &str = "mount-unusable";

/// The code of a `renameMount` that would rewrite files or leave references unread (a referencing file in a mount that
/// cannot be read, or a mount never walked) and was not confirmed — no `yes`, `yes` without the `root_generation` or
/// the `plan_digest` the plan answered, or the plan is no longer the one that digest names (`args` = `{plan,
/// root_generation, plan_digest}` — the plan now); nothing applied.
// ADR-0400 decision 12
pub const MOUNT_RENAME_UNCONFIRMED: &str = "mount-rename-unconfirmed";

const MERGE_JOB: &str = "library-merge";
const BOOT_SCAN_JOB: &str = "library-boot-scan";
const EXCLUDE_JOB: &str = "library-trash-exclude";

/// The class of a [`LibraryRefusal`] — the command layer maps it onto the bus code: `Unavailable` onto `CONFLICT`,
/// the others onto their namesakes (ADR-0379 decision 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefusalClass {
    Conflict,
    NotFound,
    InvalidArgument,
    Unavailable,
    Internal,
}

/// Why a body refused. A refusal applied nothing to the library or the registry — folders a mount command's `create`
/// made before it refused [`LIBRARY_ROOT_UNUSABLE`] do not count as applied (ADR-0379 decision 4) — except
/// [`LIBRARY_CONFIG_WRITE_FAILED`], which comes after the mount change was published and still maps onto a code that
/// does not keep the request id, so a retry saves again (ADR-0381).
#[derive(Debug)]
pub enum LibraryRefusal {
    Refused {
        class: RefusalClass,
        reason: Reason,
    },
    /// The profile-edit port's store error, unchanged — answered as agent `store_command_error` answers every
    /// registry-writing command (ADR-0379 decision 2).
    Store(StoreError),
}

impl LibraryRefusal {
    fn new(class: RefusalClass, code: &str, args: serde_json::Value) -> Self {
        LibraryRefusal::Refused {
            class,
            reason: Reason {
                code: code.to_owned(),
                args,
                line: None,
            },
        }
    }

    fn unavailable(why: String) -> Self {
        Self::new(
            RefusalClass::Unavailable,
            LIBRARY_UNAVAILABLE,
            json!({ "message": why }),
        )
    }
}

/// The refusal of a root generation that is not the current one — `Conflict` · [`ROOT_GENERATION_STALE`].
// ADR-0377
pub(crate) fn stale_root_generation(given: Option<u64>, current: u64) -> LibraryRefusal {
    LibraryRefusal::new(
        RefusalClass::Conflict,
        ROOT_GENERATION_STALE,
        json!({ "given": given, "current": current }),
    )
}

/// What the daemon hands the service.
pub struct LibraryValues {
    pub registry: Arc<ProfileRegistry>,
    /// `AgentBackends` in production.
    pub backends: Arc<dyn Backends>,
    /// `library.json` as `config::load` read it — read only by `new`; after that the service's own copy is live.
    pub config: LibraryConfig,
    /// The place a mount's `"default"` path names this run (ADR-0375) — also `status`'s `suggested_new`.
    pub default_root: PathBuf,
    /// The daemon identity (`status`), owned by the daemon.
    pub daemon_id: String,
    /// The root generation this run starts at — drawn by the daemon at random below 2^52, so a generation kept from an
    /// earlier run does not match; compared only for equality (ADR-0381).
    pub root_generation_base: u64,
    /// The built-in mount's folder — the editable copy the daemon syncs before `new` (`defaults::sync`); `None` = the
    /// service has no built-in mount.
    // ADR-0515
    // ADR-0520 decision 1
    pub builtin_dir: Option<PathBuf>,
    /// The shipped originals the built-in copy is synced from (`<install root>\defaults`); `None` = none known. Never a
    /// mount: a mount at, inside or holding it is refused, and one saved there is held (ADR-0515 — the originals stay
    /// outside the library).
    // ADR-0515
    pub shipped_dir: Option<PathBuf>,
    /// The shipped files' digests as `defaults::sync` read them at start — what a built-in item is compared with
    /// (`default_state`) and which paths the missing count stats (`deleted_defaults`); `None` = not known (no shipped
    /// folder, or it could not be read). A restore replaces the service's copy with its own read.
    // ADR-0515
    pub shipped_digests: Option<defaults::ShippedDigests>,
    /// The volatile launch folder — written by the launch materials (step-7 P9).
    pub launch_root: PathBuf,
    /// The home folder handed to the backend's native skill roots (step-7 P9).
    pub home: Option<PathBuf>,
    /// The daemon's environment; a profile's env applies on top per agent (step-7 P9).
    pub env: Arc<dyn Fn(&str) -> Option<String> + Send + Sync>,
}

/// The changed port: called once per committed library write (the change number raised — a change, a mount change, a
/// mount rename), per scan apply (not a whole scan that changed nothing and left the first scan un-raised), per late
/// merge that touched an item (a re-read of identical content counts), and per mount state recorded differently from
/// the one before; never for a write refused with nothing applied. Called on the writer's thread after the library
/// write lock is released — a write's ticket may still be held — so it must not block and must not call into the library.
/// It says only that something changed (the daemon sends a bare signal; a viewer asks again).
/// ★A new path that changes what a library read answers must reach this port★ (or the agent · profile list a viewer also
/// listens to): no folder watcher and no polling covers for it — an edit made outside Engram shows after a refresh.
// ADR-0426
pub type ChangedPort = Box<dyn Fn() + Send + Sync>;

/// The library service: the catalog, its scans and its reads (module header · `gate.rs`).
pub struct LibraryService {
    values: LibraryValues,
    store: Arc<dyn LibraryStore>,
    io: BoundedIo,
    gate: Arc<Gate>,
    config: ConfigFile,
    /// Serializes the mount commands and the first start, each across its change and its save (module header).
    mount_change: Mutex<()>,
    /// The mounts held as overlapping another place at load — never walked until relocated or removed, or judged free
    /// again at a mount change ([`LibraryService::recompute_holds`]) (ADR-0400 decision 10). A leaf lock:
    /// nothing else is taken while it is held.
    overlapping: Mutex<Vec<Held>>,
    /// How far the load-time overlap judgement is ([`LibraryService::judge_at_load`]); `load_judged` wakes its waiters.
    /// A leaf held for no IO: the judgement runs outside it, never under a library lock or a ticket, and is run only
    /// before the mount-change mutex — under it (a mount command's final status) the judgement is already done.
    load_judgement: Mutex<Judgement>,
    load_judged: Condvar,
    /// The profile-edit port, plugged in once by the daemon ([`LibraryService::plug_profile_edit`]); weak, so the
    /// manager, which holds this service as its launch-kit source, makes no cycle.
    // ADR-0380
    profile_edit: OnceLock<Weak<dyn ProfileEditPort>>,
    /// Serializes the `.git/info/exclude` writes (`trash::exclude_trash`) — a leaf, taken by the exclude job alone, holding
    /// no other lock.
    // ADR-0409 M12
    exclude: Arc<Mutex<()>>,
    /// The shipped files' digests ([`LibraryValues::shipped_digests`], replaced by a restore's read once the restore
    /// passed its hold) — a leaf held for no IO, taken under the library read lock by the rows that compare with it.
    // ADR-0515
    shipped: Mutex<Option<defaults::ShippedDigests>>,
    /// The built-in copy's digest record, in the state folder `library.json` lives in (`defaults::DIGEST_RECORD_FILE`).
    digest_record: PathBuf,
    /// Serializes a restore's read and write of the digest record — a leaf, taken after the restore's hold.
    record_write: Mutex<()>,
    /// How many mount-change takes found it held — tests observe a waiter.
    #[cfg(test)]
    mount_change_blocked: std::sync::atomic::AtomicUsize,
    /// How many callers found the load judgement running and waited for it — tests observe the waiters.
    #[cfg(test)]
    load_judge_blocked: std::sync::atomic::AtomicUsize,
}

impl LibraryService {
    /// `io` bounds every folder operation outside the library and spawns the service's jobs (short merge jobs and the boot scan).
    pub fn new(mut values: LibraryValues, store: Arc<dyn LibraryStore>, io: BoundedIo) -> Self {
        let mut mounts = ConfigFile::initial_mounts(&values.config, &values.default_root);
        // ADR-0520 decision 1: the built-in mount is a mount like the registered ones, after them.
        if let Some(folder) = &values.builtin_dir {
            mounts
                .push(Mount::builtin(folder.clone()))
                .expect("no registered mount takes the built-in's reserved name");
        }
        let gate = Arc::new(Gate::new(mounts, values.root_generation_base));
        let config = ConfigFile::new(&values.config);
        let shipped = Mutex::new(std::mem::take(&mut values.shipped_digests));
        let digest_record = values.config.state_dir().join(defaults::DIGEST_RECORD_FILE);
        LibraryService {
            values,
            store,
            io,
            gate,
            config,
            mount_change: Mutex::new(()),
            overlapping: Mutex::new(Vec::new()),
            load_judgement: Mutex::new(Judgement::NotStarted),
            load_judged: Condvar::new(),
            profile_edit: OnceLock::new(),
            exclude: Arc::new(Mutex::new(())),
            shipped,
            digest_record,
            record_write: Mutex::new(()),
            #[cfg(test)]
            mount_change_blocked: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            load_judge_blocked: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Plugs in the changed port ([`ChangedPort`]) — the daemon's fanout, before any command can reach the service. Set
    /// once: a second plug is ignored and logged. Unplugged, nothing is told.
    // ADR-0426
    pub fn plug_changed(&self, port: ChangedPort) {
        self.gate.plug_changed(port);
    }

    /// Plugs in the profile-edit port the agent-preset bodies write through (`agent_edit.rs`) — the daemon's manager,
    /// right after it is built and before any command can reach the service. Set once: a second plug is ignored and
    /// logged. Until it is plugged, or once its manager is gone, those bodies refuse `profile-edit-unavailable`.
    // ADR-0380
    pub fn plug_profile_edit(&self, port: Weak<dyn ProfileEditPort>) {
        if self.profile_edit.set(port).is_err() {
            tracing::warn!("profile-edit port already plugged; second plug ignored");
        }
    }

    /// `f` over the catalog and the mounts under one read lock. `f` may read the profile registry and call pure backend
    /// port answers (no IO, no lock — TRD S25 step-7 §3-8 step 4) and nothing else outward; it must not call back into
    /// the service.
    pub fn with_read<R>(&self, f: impl FnOnce(&State) -> R) -> R {
        self.gate.with_read(f)
    }

    /// The numbers to note before a disk read whose result will be merged late ([`LibraryService::late_merge`]) — and
    /// before reading the mounts that disk read uses, or inside the same read lock ([`LibraryService::with_read`]):
    /// noted after the mounts were read, they may already include a mount change the read does not see.
    pub fn numbers(&self) -> Numbers {
        self.gate.numbers()
    }

    /// The change number now (`Numbers.change`) — read under the turn mutex alone, a leaf: what `agent.new {presets}`
    /// compares inside the registry's insert with the number its judgement was made at ([`NewPresets::change`] —
    /// ADR-0400 decision 18). It takes no library lock, so it may be asked holding the registry lock.
    ///
    /// [`NewPresets::change`]: crate::agent_edit::NewPresets::change
    // ADR-0400 decision 18
    pub fn change_number(&self) -> u64 {
        self.gate.numbers().change
    }

    /// A change inside Engram (TRD S25 step-7 §6 writer 5 — step 9a and 9b edits): its own ticket, then `f` under the
    /// write lock with the catalog, the mounts and the sequence; `f` writes per item and returns the touched keys; the
    /// change generation is raised before the lock is released. A caller that reads the catalog passes the first-scan
    /// entrance before this call. The change's disk effect must be finished inside `f` (or before the call): a reader
    /// that notes the numbers after the raise assumes it sees the new disk.
    pub fn change<R>(
        &self,
        f: impl FnOnce(&mut Catalog, &MountsNow, &dyn Fn() -> u64) -> (R, Vec<PathKey>),
    ) -> R {
        self.gate.change(f)
    }

    /// [`LibraryService::change`] for an edit that carries the root generation it read from `status` (`None` = the
    /// current mounts). The generation is compared inside the change's own write-lock take, so an edit queued behind a
    /// mount change sees it: a stale one refuses `Conflict` · [`ROOT_GENERATION_STALE`] before `f` runs, nothing
    /// applied. A body that refuses (`Err`) and applied no catalog item moves no generation ([`ChangeAnswer`]).
    // ADR-0377
    pub fn change_at<R: ChangeAnswer>(
        &self,
        root_generation: Option<u64>,
        f: impl FnOnce(&mut Catalog, &MountsNow, &dyn Fn() -> u64) -> (R, Vec<PathKey>),
    ) -> Result<R, LibraryRefusal> {
        self.gate
            .change_checked(root_generation, f)
            .map_err(|current| stale_root_generation(root_generation, current))
    }

    /// A step-9b hold (ADR-0409 M1): [`LibraryService::change_at`] whose body gets a [`Hold`] — the sequence, a `raise` of
    /// the change number to call before its agents pass (ADR-0400 decisions 18 and 25), and, when `trash`, the trash
    /// lock. `trash` = the step may touch `.trash` (every delete, restore and copy, an overwriting move, a cross-volume
    /// move): the trash waiting count is raised just before the ticket — so call this after any volume probe or copy
    /// — and the call first waits, holding no lock, until no bundle is being emptied; the count is lowered when
    /// this returns, a refusal or a panic included (ADR-0409 decision 14). Without `trash` the body's
    /// [`Hold::take_trash`] answers `Err` at once ([`trash::TRASH_NOT_RESERVED`]); with it the body takes the lock once.
    // ADR-0377
    // ADR-0409 decision 14
    pub fn change_held_at<R: ChangeAnswer>(
        &self,
        root_generation: Option<u64>,
        trash: bool,
        f: impl FnOnce(&mut Catalog, &MountsNow, &Hold) -> (R, Vec<PathKey>),
    ) -> Result<R, LibraryRefusal> {
        self.gate
            .change_held(root_generation, trash, f)
            .map_err(|current| stale_root_generation(root_generation, current))
    }

    /// Hands the `.git/info/exclude` line for the `.trash` of the mount at `mount_folder` (`trash::exclude_trash`) to a
    /// short-lived job, so the step that created a `.trash` never waits on that disk — call it after the hold, holding no
    /// lock. A skip is logged; nothing fails. A job that cannot be started is logged and the line is not written this
    /// time (the next bundle made there checks it again).
    // ADR-0400 decision 24
    pub fn exclude_trash(&self, mount_folder: PathBuf) {
        let serial = Arc::clone(&self.exclude);
        let job = Box::new(move || match trash::exclude_trash(&mount_folder, &serial) {
            trash::Excluded::Added { file } => {
                tracing::info!(
                    file = %escape_controls(&file.to_string_lossy()),
                    "library trash: exclude line added"
                );
            }
            trash::Excluded::Present { .. } | trash::Excluded::NoRepository => {}
            trash::Excluded::Skipped { why } => tracing::warn!(
                folder = %escape_controls(&mount_folder.to_string_lossy()),
                "library trash: exclude line skipped: {}",
                escape_controls(&why)
            ),
        });
        if let Err(e) = self.io.spawner().spawn(EXCLUDE_JOB, job) {
            tracing::warn!("library-trash-exclude spawn failed; exclude line not written: {e}");
        }
    }
}

/// The refusal of a write whose target is the virtual root (`None`) or a mount's top — `InvalidArgument` ·
/// [`VIRTUAL_ROOT_READ_ONLY`].
// ADR-0400 decision 5
pub(crate) fn virtual_root_read_only(path: Option<&LibPath>) -> LibraryRefusal {
    let args = match path {
        Some(path) => json!({ "path": path.as_str() }),
        None => json!({}),
    };
    LibraryRefusal::new(RefusalClass::InvalidArgument, VIRTUAL_ROOT_READ_ONLY, args)
}

#[cfg(test)]
mod tests;

//! Resolution — 「what it actually gets」: what an agent (or one preset on its own) gets from its attached presets, its
//! problem list and its notices ([`resolve`]).
//!
//! ## Invariants
//!
//! - **Pure** — no disk, no lock, no clock. Items come through [`Lookup`] (the catalog, or a launch's overlay); folder entries are only collected here, and their disk status arrives later through
//!   [`Resolution::attach_folder_status`] (phase 2 — the caller stats [`Resolution::folder_paths`] outside every lock).
//! - **Expansion** — for an agent, the default preset (its Default slot on) and then the attached presets in order; one preset =
//!   its nested `presets` first, depth first (D1), then its own instructions · settings · skills · hooks, each list's
//!   common items followed by the items tagged for the agent's backend (per preset — G51). An item reached a second time stays
//!   at its first place; a preset reached again while it is being expanded is a cycle.
//! - **Backend knowledge comes only from port answers** (TRD S25 step-7 §1-1): what a mode loads (`loads` — hooks
//!   included: a mode that loads none names them in its `hooks_omitted` notice, ADR-0420), which skill
//!   names and formats it refuses (`accepts_skill_name` · `skill_format`), which folder paths its command line cannot
//!   carry (`folder_entry_blocks`) and its notice codes (`notice_codes`). Tags and raw-field names match a backend
//!   through [`Backends::for_word`]; nothing here names a backend.
//! - **Skipped silently** (D2): an item tagged for another backend and a settings field of another backend are neither
//!   loaded nor told about.
//! - The problem rows are the launch block rows (`agent::launch::BlockReason`): the problem list, the tree ⛔ and the
//!   launch block come from the same rows. The split is by row kind: a launch leaves out every ① row (absent) and the
//!   ④ row of an absent mount ([`Resolution::skipped`]) and refuses on every other row ([`Resolution::blocked`]).
//! - **Per mount** (ADR-0400 decision 19): a library item is looked up only when its mount is usable
//!   ([`MountStates`]). A mount that is not registered or not there is absent — its items are skipped; one that exists
//!   but cannot be used stands one ④ row naming it for every item reached in it, and blocks. Other mounts expand
//!   normally.
//! - **Well-known paths** ([`WellKnown`]) never block: one that is missing, cannot be read, does not read or is of
//!   another kind than its role needs — its mount not usable included — is told once as a `builtin-unavailable` notice
//!   (`{path, why}`) and gives nothing (ADR-0361 decision 2 · ADR-0520 decision 6).
// ADR-0315
// ADR-0341
// ADR-0359
// ADR-0387
// ADR-0400
// TRD S25 step-7 §3-7

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_agent::backend::hooks::path_rule;
use engram_dashboard_agent::backend::settings_check::{
    InstructionLoad, ModeLoads, NoticeCodes, SkillFormat,
};
use engram_dashboard_agent::backend::{CallCtx, HarnessCallError, SettingsView};
use engram_dashboard_agent::launch::{
    escape_controls, BlockReason, LaunchBlocked, Notice, Reason, BUILTIN_UNAVAILABLE,
    FOLDER_ITEM_PREFIX,
};
use engram_dashboard_agent::profile::AgentOutputFormat;
use engram_dashboard_platform::fs::{path_key, PathKey};
use serde_json::{json, Map, Value};

use crate::backends::{harness_unavailable_reason, known_id, Backends, SettingsAnswer};
use crate::catalog::answered_while_loading;
use crate::catalog::{key, Catalog, ItemContent, ItemKind};
use crate::folder::FolderStatus;
use crate::format::read::{ITEM_PATH_INVALID, WRONG_KIND};
use crate::format::{conflict_key, ListName, PresetDoc, SettingsDoc};
use crate::gate::NOT_FOUND;
use crate::mounts::{MountName, Mounts};
use crate::path::{AssetRef, FolderRef, LibPath, PathError, PresetItem, WellKnown};
use crate::validate::{check_settings, check_skill, harness_unanswered, SettingsVerdict};
use crate::LIBRARY_UNAVAILABLE;

/// The code of a preset reached again while it is being expanded (`args` = `{path}`).
// TRD S25 step-7 B8
pub const PRESET_CYCLE: &str = "preset-cycle";

/// The code of a loaded skill whose name the agent's backend refuses (`args` = `{name}`).
// TRD S25 step-7 B8
pub const SKILL_NAME_INVALID: &str = "skill-name-invalid";

/// The code of a hook an agent's mode does not load while its backend names no omission notice for it (`args` =
/// `{path}`) — a ② row: an attached hook is never left out unnamed.
// ADR-0420
pub const HOOKS_NOT_LOADED: &str = "hooks-not-loaded";

/// The code of a conflict: loaded skills with one collision key (`args` = `{name}` — the key).
// TRD S25 step-7 B8
pub const SKILL_NAME_CONFLICT: &str = "skill-name-conflict";

/// The code of a folder entry whose folder is not there — missing or not a folder (`args` = `{path}`). A ① row: a
/// launch leaves the folder out.
// ADR-0341
// ADR-0387
// TRD S25 step-7 B8
pub const FOLDER_NOT_FOUND: &str = "folder-not-found";

/// The code of a folder entry whose folder exists but cannot be read or did not answer (`args` = `{path, why}` —
/// `why` = the OS error, [`crate::folder::TIMEOUT`], [`crate::folder::NOT_CHECKED`] (never stat'ed — the budget was
/// spent), [`crate::folder::SHARE_NOT_REACHABLE`], or a failed worker ("spawn failed", "worker panicked")). A ② row:
/// it blocks a launch. Its user-facing wording names no cause; `why` is for the log and an LLM caller.
// ADR-0387
pub const FOLDER_UNREADABLE: &str = "folder-unreadable";

/// The code of a folder entry the agent's command line cannot carry (`args` = `{path}`).
// TRD S25 step-7 B8
pub const FOLDER_PATH_CLI_UNSAFE: &str = "folder-path-cli-unsafe";

/// Why a mount a reference names is absent when no mount of that name is registered.
// ADR-0400 decision 19
pub const NOT_REGISTERED: &str = "not registered";

/// One problem row — the row a launch refuses on or leaves out, so the problem list and the launch block come from the
/// same rows. `item` = a
/// library path or `folder:<normalized path>` (the launch check adds `command-line:<backend word>` and
/// `working-folder:<path>` rows — `agent::launch::BlockReason`); `via` = the presets from the expansion start (for an
/// agent, the attached preset) down to the one that lists the item — empty for an attached preset itself. A conflict
/// carries every skill involved with its own chain. `reason.line` is a line of the referencing preset (`via.last()`; a row
/// for an attached preset itself has `None`) for a row about a reference — `not-found`, `wrong-kind`, `preset-cycle`,
/// `path-through-link`, a folder entry — and a line of the item's own file for a row about
/// its content when the content gives one (line problems, `yaml-syntax`, settings refusals, skill format). Rows
/// with no line: skill-name checks and conflicts, block ④ (`args` = `{mount, message}`, one per mount), an unparsed
/// attached path.
// The TRD's `Problem { kind, item, reason, via }` cannot carry a conflict's several items (parent §1-3 5).
pub type Problem = BlockReason;

/// What [`resolve`] resolves.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// The agent's backend word; `None` = one preset on its own (no agent — everything is shown).
    pub backend: Option<String>,
    /// The agent's mode; `None` with `backend: None`.
    pub mode: Option<AgentOutputFormat>,
    /// Whether the Default slot is on — the default preset ([`WellKnown::DefaultPreset`]) expands first.
    pub default_preset: bool,
    /// The attached presets, in attach order.
    pub presets: Vec<AssetRef>,
    /// Attached preset spellings that are not references, with why — each is a ② row (an attached part is
    /// required — TRD S25 §1-3 8).
    pub unparsed: Vec<(String, PathError)>,
    /// The state of each mount — decides the rows of the library items reached in a mount that cannot be used.
    pub mounts: MountStates,
}

/// A library mount's state as a computation found it — one rule for every producer ([`RootState::of`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RootState {
    /// Not registered ([`NOT_REGISTERED`]), or registered but not there — why: `missing` or `not a folder`. A launch
    /// skips its items.
    Absent(String),
    /// Registered and there but cannot be used — why: the stat's diagnostic, or why its items cannot be read. A launch
    /// refuses (block ④).
    Unreadable(String),
    Ok,
}

impl RootState {
    /// The state of a registered mount from the first-scan entrance's answer (`joined`; a launch passes `Ok`) and the
    /// mount folder's stat (`None` = not taken — the folder decides nothing): absent when the stat says missing or not a
    /// folder; unreadable when the stat says so, or — the folder being there — when the first scan failed; else `Ok`.
    // ADR-0387
    // ADR-0400 decision 19
    pub(crate) fn of(joined: &Result<(), String>, stat: Option<&FolderStatus>) -> RootState {
        match (stat, joined) {
            (Some(status @ (FolderStatus::Missing | FolderStatus::NotADirectory)), _) => {
                RootState::Absent(status.why())
            }
            (_, Err(why)) => RootState::Unreadable(why.clone()),
            (Some(FolderStatus::Unreadable(why)), Ok(())) => RootState::Unreadable(why.clone()),
            (Some(FolderStatus::Ok) | None, Ok(())) => RootState::Ok,
        }
    }
}

/// What a resolution knows of the library mounts: the registered mounts and the [`RootState`] of each one judged (a
/// registered mount not judged is usable). A first name of no registered mount is absent, [`NOT_REGISTERED`].
// ADR-0400 decision 19
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MountStates {
    mounts: Mounts,
    /// By name key.
    states: HashMap<PathKey, RootState>,
    /// How the items of an absent mount appear: `true` (a launch) — each as a ① `not-found` row, which the launch
    /// folds into one notice per mount; `false` (a read entrance) — one skipped ④ row stands for them.
    pub absent_items: bool,
}

impl MountStates {
    /// `mounts` registered, none judged yet — each usable until [`MountStates::set`].
    pub(crate) fn new(mounts: &Mounts, absent_items: bool) -> Self {
        MountStates {
            mounts: mounts.clone(),
            states: HashMap::new(),
            absent_items,
        }
    }

    /// Records the state of the registered mount `name`.
    pub(crate) fn set(&mut self, name: &MountName, state: RootState) {
        self.states.insert(name.key(), state);
    }

    /// The mount `path` lies in, as named (its registered name, or the path's first name), and its state.
    pub(crate) fn of(&self, path: &LibPath) -> (String, RootState) {
        match self.mounts.locate(path) {
            Some((mount, _)) => {
                let state = self.states.get(&mount.name.key());
                let state = state.cloned().unwrap_or(RootState::Ok);
                (mount.name.as_str().to_owned(), state)
            }
            None => {
                let first = path.as_str().split('/').next().unwrap_or_default();
                (
                    first.to_owned(),
                    RootState::Absent(NOT_REGISTERED.to_owned()),
                )
            }
        }
    }
}

/// Finds the items a resolution reaches.
pub trait Lookup {
    fn item(&self, r: &AssetRef) -> Looked<'_>;
}

pub enum Looked<'a> {
    Present(ItemView<'a>),
    Missing,
    /// It exists but cannot be read — the reason is a problem ② (e.g. `path-through-link`).
    Unreadable(Reason),
}

/// One item as [`Lookup`] holds it.
pub struct ItemView<'a> {
    pub kind: &'a ItemKind,
    pub content: &'a ItemContent,
    /// Its path on disk (a skill: its folder); `None` = its mount's folder is not known — it loads nothing.
    pub file: Option<PathBuf>,
}

/// What [`resolve`] answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Resolution {
    /// (source path as the preset spells it, disk path) of each instruction loaded, in expansion order — the priming
    /// excluded ([`Resolution::priming`]).
    pub instructions: Vec<(String, PathBuf)>,
    /// (name, skill folder on disk, via) of each skill loaded, in expansion order.
    pub skills: Vec<(String, PathBuf, Vec<String>)>,
    /// Each hook loaded, in expansion order, once — an agent whose mode loads no hooks gets none (they are named in its
    /// `hooks_omitted` notice).
    // ADR-0420
    pub hooks: Vec<ResolvedHook>,
    pub raw_settings: Vec<ResolvedSettings>,
    /// Folder entries in expansion order, each once by its normalized path's key.
    pub folders: Vec<ResolvedFolder>,
    /// The priming's file on disk, when the well-known priming ([`WellKnown::Priming`]) was reached as an instruction and
    /// loads — it goes first in the merged instructions, read at launch (an edit applies at the next launch).
    // ADR-0520 decision 2
    pub priming: Option<PathBuf>,
    /// In expansion order; rows for unparsed attached paths after the rows of the expansion, then conflicts, folder rows
    /// (phase 2 — ① `folder-not-found` or ② `folder-unreadable`) last.
    pub problems: Vec<Problem>,
    pub notices: Vec<Notice>,
    /// The absent mounts items were reached in, in first-reach order: (the mount as named, why — [`NOT_REGISTERED`],
    /// `missing` or `not a folder`). Each one's ④ row, or its items' ① rows ([`MountStates::absent_items`]), are skipped.
    // ADR-0387
    // ADR-0400 decision 19
    pub absent_mounts: Vec<(String, String)>,
    /// The settings whose stored verdict was kept while their harness loaded, that this resolution asked again and got
    /// a real answer for — the service stores them ([`crate::LibraryService::keep_rechecked`]), so the catalog and later
    /// resolutions read that answer. Not part of what a resolution shows.
    // ADR-0441
    pub(crate) rechecked: Vec<Rechecked>,
}

/// A real settings answer a resolution got for a verdict kept while the harness loaded ([`Resolution::rechecked`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Rechecked {
    /// The settings asset — a library item or `engram/settings/default`.
    pub(crate) at: AssetRef,
    /// The document the verdict judges (the stored one).
    pub(crate) doc: SettingsDoc,
    pub(crate) verdict: SettingsVerdict,
}

/// One hook loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedHook {
    /// The reference as the preset spells it.
    pub path: String,
    /// The hook folder on disk.
    pub dir: PathBuf,
    /// The `hooks` object of its `hooks.json`, as read.
    pub definition: Map<String, Value>,
    pub via: Vec<String>,
}

/// One settings value loaded.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSettings {
    /// The settings asset it came from.
    pub asset: AssetRef,
    pub via: Vec<String>,
    /// For an agent, the value of one raw field named by its backend; for one preset on its own, an object of every
    /// raw field by name.
    pub value: Value,
    /// For an agent, the line of that raw field in the settings file; `None` for one preset on its own.
    // ADR-0420
    pub line: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedFolder {
    /// Normalized absolute path.
    pub path: PathBuf,
    pub key: PathKey,
    pub via: Vec<String>,
    /// The line of its first-place entry in the last preset of `via`.
    pub line: u32,
    /// Where its instruction file goes in [`Resolution::instructions`]: the index right after the own instruction lines
    /// of the preset that lists it at its first place (parent TRD S25 §1-5 「at its place」).
    pub instructions_at: usize,
    /// Phase 2 — `None` until [`Resolution::attach_folder_status`] gets this folder's status.
    pub status: Option<FolderStatus>,
}

impl Resolution {
    /// Phase 1: the folders to stat, in expansion order.
    pub fn folder_paths(&self) -> Vec<PathBuf> {
        self.folders
            .iter()
            .map(|folder| folder.path.clone())
            .collect()
    }

    /// Phase 2: records each folder's status from `statuses` (by key) and adds a row for every folder that is not
    /// `Ok` — on every backend and mode: ① [`FOLDER_NOT_FOUND`] for one that is missing or not a folder, ②
    /// [`FOLDER_UNREADABLE`] for one that exists but cannot be read or did not answer. A folder `statuses` lacks keeps
    /// `None` and gets no row.
    // ADR-0387
    pub fn attach_folder_status(&mut self, statuses: &HashMap<PathKey, FolderStatus>) {
        for folder in &mut self.folders {
            let Some(status) = statuses.get(&folder.key) else {
                continue;
            };
            folder.status = Some(status.clone());
            let path = folder.path.to_string_lossy();
            let line = Some(folder.line);
            let (item, via) = (folder_item(&folder.path), folder.via.clone());
            self.problems.push(match status {
                FolderStatus::Ok => continue,
                FolderStatus::Missing | FolderStatus::NotADirectory => BlockReason::Missing {
                    item,
                    via,
                    reason: reason(FOLDER_NOT_FOUND, json!({ "path": path }), line),
                },
                FolderStatus::Unreadable(why) => BlockReason::Broken {
                    item,
                    via,
                    reason: reason(FOLDER_UNREADABLE, json!({ "path": path, "why": why }), line),
                },
            });
        }
    }

    /// Whether a launch leaves `problem` out instead of refusing on it: every ① row, and the block-④ row of an absent
    /// mount. The split reads only the row's kind and, for a ④ row, whether its `mount` is in
    /// [`Resolution::absent_mounts`].
    // ADR-0387
    fn skips(&self, problem: &Problem) -> bool {
        match problem {
            BlockReason::Missing { .. } => true,
            BlockReason::LibraryUnavailable { reason } => {
                let mount = reason.args.get("mount").and_then(Value::as_str);
                mount.is_some_and(|mount| self.absent_mounts.iter().any(|(name, _)| name == mount))
            }
            BlockReason::Broken { .. } | BlockReason::Conflict { .. } => false,
        }
    }

    /// The rows a launch leaves out, in problem order. With [`Resolution::blocked`] they are exactly `problems`.
    pub fn skipped(&self) -> Vec<Problem> {
        self.problems
            .iter()
            .filter(|problem| self.skips(problem))
            .cloned()
            .collect()
    }

    /// The launch block: every problem a launch refuses on (all but [`Resolution::skipped`]), ordered by reason kind
    /// (② ③ ④ — TRD S25 §1-3 8), expansion order kept within a kind. `None` = nothing blocks.
    pub fn blocked(&self) -> Option<LaunchBlocked> {
        let mut reasons: Vec<Problem> = self
            .problems
            .iter()
            .filter(|problem| !self.skips(problem))
            .cloned()
            .collect();
        if reasons.is_empty() {
            return None;
        }
        reasons.sort_by_key(|problem| match problem {
            BlockReason::Missing { .. } => 0,
            BlockReason::Broken { .. } => 1,
            BlockReason::Conflict { .. } => 2,
            BlockReason::LibraryUnavailable { .. } => 3,
        });
        Some(LaunchBlocked {
            reasons,
            launch_only: Vec::new(),
        })
    }
}

/// Resolves `target` over `lookup` (module header). A library item in a mount `target.mounts` does not hold usable is
/// not looked up — while a mount cannot be used its part of the catalog cannot be trusted: an absent mount's items are
/// skipped (one ④ row for the mount, or one ① row per item for a launch — [`MountStates::absent_items`]), and a mount
/// that exists but cannot be used is one ④ row naming it, which blocks.
// ADR-0361
// ADR-0387
// ADR-0400 decision 19
pub fn resolve(
    target: &Target,
    lookup: &dyn Lookup,
    backends: &dyn Backends,
    ctx: &CallCtx,
) -> Resolution {
    let asked = ask(target.backend.as_deref(), target.mode, backends, ctx);
    resolve_asked(target, &asked, lookup, backends, ctx)
}

/// What a resolution for `backend` in `mode` asks the harness registry before it reads any item ([`ask`]).
pub(crate) struct Asked {
    agent: Option<Agent>,
    /// The harness that could not say what its mode loads, and why.
    unanswered: Option<(String, HarnessCallError)>,
    /// Every harness the registry accepts now — asked only for a resolution without an agent (its skill conflicts).
    everyone: Vec<String>,
}

/// The registry questions of a resolution that need no item: the agent's settings view (which may wait for a loading
/// harness), what its mode loads and its notice codes — or, for one preset on its own, every harness the registry accepts.
/// A caller holding the library lock for the resolution asks them first, outside the lock, so a loading wait or these
/// guest calls never hold it (ADR-0441); [`resolve_asked`] answers exactly what [`resolve`] answers from them.
// ADR-0441
pub(crate) fn ask(
    backend: Option<&str>,
    mode: Option<AgentOutputFormat>,
    backends: &dyn Backends,
    ctx: &CallCtx,
) -> Asked {
    // ADR-0441: a harness that cannot say what its mode loads fails the resolution closed (one ② row).
    let mut unanswered = None;
    let agent = match (backend, mode) {
        (Some(word), Some(mode)) => match backends.for_word(word, ctx) {
            SettingsAnswer::Ready(check) => match check.loads(mode, ctx) {
                Ok(loads) => {
                    let codes = check.notice_codes(mode, ctx);
                    Some(Agent {
                        check,
                        mode,
                        loads,
                        codes,
                    })
                }
                Err(why) => {
                    unanswered = Some((check.backend().to_owned(), why));
                    None
                }
            },
            // ADR-0441: fail closed with the reason — a harness that cannot answer is never read as one without settings.
            SettingsAnswer::Unavailable(why) => {
                unanswered = Some((word.to_owned(), HarnessCallError::Unavailable(why)));
                None
            }
            SettingsAnswer::Unknown => None,
        },
        _ => None,
    };
    let everyone = match agent {
        Some(_) => Vec::new(),
        None => backends.all(ctx).into_iter().map(|(id, _)| id).collect(),
    };
    Asked {
        agent,
        unanswered,
        everyone,
    }
}

/// [`resolve`] over the registry answers `asked` holds — asked for `target`'s backend and mode ([`ask`]). The item
/// questions (skill format and name, folder entry) still go to the harness within `ctx`.
// ADR-0441
pub(crate) fn resolve_asked(
    target: &Target,
    asked: &Asked,
    lookup: &dyn Lookup,
    backends: &dyn Backends,
    ctx: &CallCtx,
) -> Resolution {
    let unanswered = asked.unanswered.clone();
    let mut walk = Walk {
        lookup,
        backends,
        ctx,
        agent: asked.agent.clone(),
        everyone: &asked.everyone,
        states: &target.mounts,
        unusable: HashSet::new(),
        seen: HashSet::new(),
        seen_folders: HashSet::new(),
        told: HashSet::new(),
        loaded: Vec::new(),
        omitted_instructions: Vec::new(),
        omitted_skills: Vec::new(),
        omitted_skill_paths: Vec::new(),
        omitted_hooks: Vec::new(),
        harness_failed: false,
        out: Resolution::default(),
    };
    if let Some((harness, why)) = unanswered {
        walk.answered::<()>(&harness, Err(why));
    }
    let default = AssetRef::Library(WellKnown::DefaultPreset.path());
    let roots = target
        .default_preset
        .then_some(&default)
        .into_iter()
        .chain(&target.presets);
    for root in roots {
        walk.expand(root);
    }
    for (raw, why) in &target.unparsed {
        let args = json!({ "path": escape_controls(raw), "why": why.to_string() });
        walk.broken(raw.clone(), &[], reason(ITEM_PATH_INVALID, args, None));
    }
    walk.conflicts();
    walk.omitted_notice();
    walk.finish()
}

/// What a resolution of `target` can read through a lookup, taken while that lookup's lock is held, so the walk — with its
/// harness calls — runs after the lock is released, on the same answers (ADR-0441). Take it with [`Prepared::take`] (one
/// target) or [`Snapshot::take`] (several targets over one lookup).
pub(crate) struct Snapshot {
    items: HashMap<RefKey, Taken>,
}

/// One lookup answer as a [`Snapshot`] keeps it.
enum Taken {
    Present {
        kind: ItemKind,
        content: ItemContent,
        file: Option<PathBuf>,
    },
    Missing,
    Unreadable(Reason),
}

impl Snapshot {
    /// Every item `targets` can reach through `lookup`: their attached presets (and `built-in/presets/default.yaml` for a target
    /// that takes it), then every entry of each preset reached — whatever its tag or its mount's state — so it holds every
    /// item a walk of any of them looks up, and a resolution over it answers what one over `lookup` answers.
    pub(crate) fn take<'t>(
        targets: impl IntoIterator<Item = &'t Target>,
        lookup: &dyn Lookup,
    ) -> Self {
        let default = AssetRef::Library(WellKnown::DefaultPreset.path());
        let mut todo: Vec<AssetRef> = Vec::new();
        for target in targets {
            if target.default_preset {
                todo.push(default.clone());
            }
            todo.extend(target.presets.iter().cloned());
        }
        let mut items = HashMap::new();
        while let Some(at) = todo.pop() {
            let at_key = ref_key(&at);
            if items.contains_key(&at_key) {
                continue;
            }
            let taken = match lookup.item(&at) {
                Looked::Present(view) => {
                    if let ItemContent::Preset { doc, .. } = view.content {
                        todo.extend(
                            doc.presets
                                .iter()
                                .chain(&doc.instructions)
                                .chain(&doc.skills)
                                .chain(&doc.hooks)
                                .chain(&doc.settings)
                                .map(|entry| entry.target.clone()),
                        );
                    }
                    Taken::Present {
                        kind: view.kind.clone(),
                        content: view.content.clone(),
                        file: view.file,
                    }
                }
                Looked::Missing => Taken::Missing,
                Looked::Unreadable(reason) => Taken::Unreadable(reason),
            };
            items.insert(at_key, taken);
        }
        Snapshot { items }
    }
}

impl Lookup for Snapshot {
    fn item(&self, r: &AssetRef) -> Looked<'_> {
        match self.items.get(&ref_key(r)) {
            Some(Taken::Present {
                kind,
                content,
                file,
            }) => Looked::Present(ItemView {
                kind,
                content,
                file: file.clone(),
            }),
            Some(Taken::Unreadable(reason)) => Looked::Unreadable(reason.clone()),
            Some(Taken::Missing) => Looked::Missing,
            None => {
                // `Snapshot::take` follows every entry a walk can follow, so a miss is a bug, not an absent item — logged,
                //   never a panic in a command handler (ADR-0292); the item reads as missing.
                tracing::warn!(
                    item = %escape_controls(&r.spelling()),
                    "resolution snapshot miss; item read as missing"
                );
                Looked::Missing
            }
        }
    }
}

/// A resolution taken apart at the lock: its target and the lookup answers it reads ([`Snapshot`]), resolved later outside
/// every lock ([`Prepared::resolve`]) with the same answer as [`resolve`] over the lookup at the time of the take.
pub(crate) struct Prepared {
    pub(crate) target: Target,
    snapshot: Snapshot,
}

impl Prepared {
    /// Takes what resolving `target` reads from `lookup` — call it inside the lock that guards `lookup`.
    pub(crate) fn take(target: Target, lookup: &dyn Lookup) -> Self {
        let snapshot = Snapshot::take([&target], lookup);
        Prepared { target, snapshot }
    }

    /// The resolution — every registry question and harness call here, none under the lock the take held.
    pub(crate) fn resolve(&self, backends: &dyn Backends, ctx: &CallCtx) -> Resolution {
        let asked = ask(
            self.target.backend.as_deref(),
            self.target.mode,
            backends,
            ctx,
        );
        resolve_asked(&self.target, &asked, &self.snapshot, backends, ctx)
    }
}

/// The catalog as a [`Lookup`] — an item is present when the catalog holds it and its mount is in the mounts.
pub(crate) struct CatalogLookup<'a> {
    pub(crate) catalog: &'a Catalog,
    /// The mounts the catalog was scanned from — an item's disk path is taken in its mount's folder.
    pub(crate) mounts: &'a Mounts,
}

impl Lookup for CatalogLookup<'_> {
    fn item(&self, r: &AssetRef) -> Looked<'_> {
        let AssetRef::Library(path) = r;
        match self
            .catalog
            .get(&key(path))
            .and_then(|item| Some((item, self.mounts.disk_path(&item.path)?)))
        {
            Some((item, file)) => Looked::Present(ItemView {
                kind: &item.kind,
                content: &item.content,
                file: Some(file),
            }),
            None => Looked::Missing,
        }
    }
}

/// Which backend tags a resolution takes — one rule for the resolution and for what is read or stat'ed ahead of it
/// (a launch's overlay, a read entrance's mount stats), so neither follows an entry the resolution leaves out: one
/// preset on its own takes every tag; an agent only its backend's.
#[derive(Clone)]
pub(crate) struct TagRule<'l> {
    backends: &'l dyn Backends,
    /// The agent's backend; `None` = one preset on its own.
    backend: Option<String>,
}

impl<'l> TagRule<'l> {
    /// The rule of a resolution for `backend` in `mode`, as [`resolve`] reads its target: an agent when both are given
    /// and the backend has a settings check; else one preset on its own.
    pub(crate) fn of(
        backends: &'l dyn Backends,
        backend: Option<&str>,
        mode: Option<AgentOutputFormat>,
    ) -> Self {
        let backend = match (backend, mode) {
            (Some(word), Some(_)) => known_id(backends, word),
            _ => None,
        };
        TagRule { backends, backend }
    }

    /// Whether a tag or raw field named `word` belongs to this resolution.
    pub(crate) fn takes(&self, word: &str) -> bool {
        match &self.backend {
            None => true,
            Some(backend) => known_id(self.backends, word).is_some_and(|id| id == *backend),
        }
    }

    /// The library references of `doc` a resolution under this rule follows, in [`crate::catalog::preset_refs`] order: every
    /// `presets` and `settings` entry (a tag in `settings` is a line problem — the item reads as common), and each
    /// `instructions`, `skills` and `hooks` entry that is common or carries a tag this rule takes.
    pub(crate) fn refs<'d>(&self, doc: &'d PresetDoc) -> Vec<&'d LibPath> {
        let taken = |item: &&PresetItem| item.backend.as_deref().is_none_or(|tag| self.takes(tag));
        doc.presets
            .iter()
            .chain(doc.instructions.iter().filter(taken))
            .chain(doc.skills.iter().filter(taken))
            .chain(doc.hooks.iter().filter(taken))
            .chain(&doc.settings)
            .map(|item| {
                let AssetRef::Library(path) = &item.target;
                path
            })
            .collect()
    }
}

/// The agent a resolution is for: its backend's check, its mode, what that mode loads and its notice codes (asked once,
/// read where the walk needs them).
#[derive(Clone)]
struct Agent {
    check: Arc<dyn SettingsView>,
    mode: AgentOutputFormat,
    loads: ModeLoads,
    codes: Result<NoticeCodes, HarnessCallError>,
}

/// The identity an expansion dedups by: the item's catalog key.
pub(crate) type RefKey = PathKey;

pub(crate) fn ref_key(r: &AssetRef) -> RefKey {
    let AssetRef::Library(path) = r;
    key(path)
}

/// How a resolution may use a library item's mount ([`MountStates`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum MountUse {
    Usable,
    /// Not registered or not there — its items are skipped.
    Absent,
    /// There but cannot be read — its items block.
    Unusable,
}

/// A preset being expanded.
struct Frame<'l> {
    key: RefKey,
    doc: &'l PresetDoc,
    /// The next entry of `doc.presets` to expand.
    next: usize,
    /// The chain down to and including this preset.
    via: Vec<String>,
}

/// A skill the expansion loads.
struct LoadedSkill {
    at: RefKey,
    name: String,
    key: String,
    spelling: String,
    file: PathBuf,
    via: Vec<String>,
    /// The backend word of each tag it is listed under; `None` = listed as common.
    tags: BTreeSet<Option<String>>,
}

struct Walk<'l> {
    lookup: &'l dyn Lookup,
    backends: &'l dyn Backends,
    /// The one call context of this resolution (ADR-0441).
    ctx: &'l CallCtx,
    agent: Option<Agent>,
    /// Every harness the registry accepts ([`Asked::everyone`]).
    everyone: &'l [String],
    states: &'l MountStates,
    /// The mounts whose ④ row is recorded, by name key.
    unusable: HashSet<PathKey>,
    /// Per list: an item listed again in the same list stays at its first place; in another list it is judged there.
    seen: HashSet<(ListName, RefKey)>,
    seen_folders: HashSet<PathKey>,
    /// The well-known paths told `builtin-unavailable` — once each, however spelled or reached.
    told: HashSet<WellKnown>,
    loaded: Vec<LoadedSkill>,
    /// Library instructions this mode does not load, as spelled.
    omitted_instructions: Vec<String>,
    /// Names of skills this mode does not load.
    omitted_skills: Vec<String>,
    /// The same skills as spelled, in the same order.
    // ADR-0503 d4
    omitted_skill_paths: Vec<String>,
    /// Hooks this mode does not load, as spelled.
    omitted_hooks: Vec<String>,
    /// The agent's harness failed a settings call — its one ② row is recorded.
    harness_failed: bool,
    out: Resolution,
}

impl<'l> Walk<'l> {
    /// Expands one attached preset, depth first.
    // An explicit stack, not recursion: a long chain of nested presets would overflow the thread's stack, which aborts
    //   the process.
    fn expand(&mut self, root: &AssetRef) {
        let mut stack: Vec<Frame<'l>> = Vec::new();
        if let Some(frame) = self.open(root, None, &[], &stack) {
            stack.push(frame);
        }
        while let Some(top) = stack.last_mut() {
            let doc: &'l PresetDoc = top.doc;
            match doc.presets.get(top.next) {
                Some(entry) => {
                    top.next += 1;
                    let via = top.via.clone();
                    if let Some(frame) = self.open(&entry.target, Some(entry.line), &via, &stack) {
                        stack.push(frame);
                    }
                }
                None => {
                    if let Some(frame) = stack.pop() {
                        self.own_lists(&frame);
                    }
                }
            }
        }
    }

    /// The frame of preset `at` (listed at `line` of the last preset in `via`), or `None` with its problem recorded —
    /// or nothing, when it was expanded before.
    fn open(
        &mut self,
        at: &AssetRef,
        line: Option<u32>,
        via: &[String],
        stack: &[Frame<'l>],
    ) -> Option<Frame<'l>> {
        let at_key = ref_key(at);
        if stack.iter().any(|frame| frame.key == at_key) {
            let spelling = at.spelling();
            let args = json!({ "path": spelling });
            self.broken(spelling, via, reason(PRESET_CYCLE, args, line));
            return None;
        }
        let (spelling, view) = self.look(ListName::Presets, at, line, via)?;
        let ItemContent::Preset { doc, .. } = view.content else {
            self.wrong_kind(spelling, via, ListName::Presets, line);
            return None;
        };
        for problem in &doc.line_problems {
            self.broken(spelling.clone(), via, problem.clone());
        }
        let mut chain = via.to_vec();
        chain.push(spelling);
        Some(Frame {
            key: at_key,
            doc,
            next: 0,
            via: chain,
        })
    }

    /// The item `at` points at, once per list in a resolution (a later reference to it from the same list is
    /// skipped). A missing, unreadable or broken item records its problem and answers `None`.
    fn look(
        &mut self,
        list: ListName,
        at: &AssetRef,
        line: Option<u32>,
        via: &[String],
    ) -> Option<(String, ItemView<'l>)> {
        if !self.seen.insert((list, ref_key(at))) {
            return None;
        }
        let spelling = at.spelling();
        let AssetRef::Library(path) = at;
        let lookup: &'l dyn Lookup = self.lookup;
        if let Some(known) = WellKnown::of(path) {
            return match self.well_known(known, path, lookup.item(at)) {
                Ok(view) => Some((spelling, view)),
                Err(why) => {
                    self.builtin_unavailable(known, spelling, why);
                    None
                }
            };
        }
        match self.mount_use(path) {
            MountUse::Usable => {}
            MountUse::Absent if self.states.absent_items => {
                self.not_found(spelling, via, line);
                return None;
            }
            MountUse::Absent | MountUse::Unusable => return None,
        }
        match lookup.item(at) {
            Looked::Missing => {
                self.not_found(spelling, via, line);
                None
            }
            Looked::Unreadable(why) => {
                self.broken(spelling, via, why);
                None
            }
            Looked::Present(view) => match view.content {
                ItemContent::Broken { reason: why } => {
                    self.broken(spelling, via, why.clone());
                    None
                }
                _ => Some((spelling, view)),
            },
        }
    }

    /// The well-known path `path` as `looked` found it, or why it cannot serve its role: its mount not usable, missing,
    /// unreadable, broken or of another kind (module header).
    // ADR-0361 decision 2
    // ADR-0520 decision 6
    fn well_known(
        &self,
        known: WellKnown,
        path: &LibPath,
        looked: Looked<'l>,
    ) -> Result<ItemView<'l>, String> {
        match self.states.of(path).1 {
            RootState::Ok => {}
            RootState::Absent(why) | RootState::Unreadable(why) => return Err(why),
        }
        let view = match looked {
            Looked::Missing => return Err(NOT_FOUND.to_owned()),
            Looked::Unreadable(why) => return Err(reason_text(&why)),
            Looked::Present(view) => view,
        };
        match view.content {
            ItemContent::Broken { reason: why } => Err(reason_text(why)),
            _ if *view.kind != known.kind() => Err(format!("not a {:?} item", known.kind())),
            _ => Ok(view),
        }
    }

    /// The `builtin-unavailable` notice of the well-known path `known`, spelled `spelling` where first reached (`args` =
    /// `{path, why}`), once per well-known path.
    fn builtin_unavailable(&mut self, known: WellKnown, spelling: String, why: String) {
        if self.told.insert(known) {
            let args = json!({ "path": spelling, "why": why });
            self.out
                .notices
                .push(reason(BUILTIN_UNAVAILABLE, args, None));
        }
    }

    /// How `path`'s mount may be used. On the first reach of a mount that cannot be, its state is recorded: an absent
    /// mount in [`Resolution::absent_mounts`], and — but for an absent mount of a launch, whose items are ① rows — one
    /// ④ row naming it (`args` = `{mount, message}`).
    // ADR-0400 decision 19
    fn mount_use(&mut self, path: &LibPath) -> MountUse {
        let (mount, state) = self.states.of(path);
        let (why, used) = match state {
            RootState::Ok => return MountUse::Usable,
            RootState::Absent(why) => (why, MountUse::Absent),
            RootState::Unreadable(why) => (why, MountUse::Unusable),
        };
        if !self.unusable.insert(path_key(Path::new(&mount))) {
            return used;
        }
        if used == MountUse::Absent {
            self.out.absent_mounts.push((mount.clone(), why.clone()));
            if self.states.absent_items {
                return used;
            }
        }
        let args = json!({ "mount": mount, "message": why });
        self.out.problems.push(BlockReason::LibraryUnavailable {
            reason: reason(LIBRARY_UNAVAILABLE, args, None),
        });
        used
    }

    /// A ① `not-found` row for the reference `spelling` (`args` = `{path}`).
    fn not_found(&mut self, spelling: String, via: &[String], line: Option<u32>) {
        let args = json!({ "path": spelling });
        self.out.problems.push(BlockReason::Missing {
            item: spelling,
            via: via.to_vec(),
            reason: reason(NOT_FOUND, args, line),
        });
    }

    fn own_lists(&mut self, frame: &Frame<'l>) {
        let doc = frame.doc;
        for entry in self.in_tag_order(&doc.instructions) {
            self.instruction(entry, &frame.via);
        }
        // A tag in `settings` is a line problem; the item reads as common.
        for entry in &doc.settings {
            self.settings(entry, &frame.via);
        }
        for entry in self.in_tag_order(&doc.skills) {
            self.skill(entry, &frame.via);
        }
        for entry in self.in_tag_order(&doc.hooks) {
            self.hook(entry, &frame.via);
        }
        for folder in &doc.folders {
            self.folder(folder, &frame.via);
        }
    }

    /// The items of one list this resolution takes, in load order: the common ones, then the tagged ones it loads.
    fn in_tag_order<'d>(&self, items: &'d [PresetItem]) -> Vec<&'d PresetItem> {
        let common = items.iter().filter(|item| item.backend.is_none());
        let tagged = items.iter().filter(|item| {
            item.backend
                .as_deref()
                .is_some_and(|tag| self.takes_backend(tag))
        });
        common.chain(tagged).collect()
    }

    /// Whether a tag or raw field named `word` belongs to this resolution ([`TagRule::takes`]).
    fn takes_backend(&self, word: &str) -> bool {
        TagRule {
            backends: self.backends,
            backend: self
                .agent
                .as_ref()
                .map(|agent| agent.check.backend().to_owned()),
        }
        .takes(word)
    }

    fn instruction(&mut self, entry: &PresetItem, via: &[String]) {
        let line = Some(entry.line);
        let Some((spelling, view)) = self.look(ListName::Instructions, &entry.target, line, via)
        else {
            return;
        };
        let ItemContent::Instruction { .. } = view.content else {
            return self.wrong_kind(spelling, via, ListName::Instructions, line);
        };
        let Some(file) = view.file else {
            return;
        };
        let AssetRef::Library(path) = &entry.target;
        if WellKnown::of(path) == Some(WellKnown::Priming) {
            self.out.priming = Some(file);
            return;
        }
        match self.agent.as_ref().map(|agent| agent.loads.instructions) {
            Some(InstructionLoad::BuiltinPrimingOnly) => self.omitted_instructions.push(spelling),
            Some(InstructionLoad::All) | None => self.out.instructions.push((spelling, file)),
        }
    }

    fn settings(&mut self, entry: &PresetItem, via: &[String]) {
        let line = Some(entry.line);
        let Some((spelling, view)) = self.look(ListName::Settings, &entry.target, line, via) else {
            return;
        };
        let ItemContent::Settings { doc, verdict } = view.content else {
            return self.wrong_kind(spelling, via, ListName::Settings, line);
        };
        // ADR-0441: a verdict kept while its harness was still loading is not the file's answer — asked again here (the
        //   walk holds no library lock), so it cannot outlive the load however late it was stored; a harness that still
        //   cannot answer refuses with its reason this time (fail closed) and is asked again next time.
        let rechecked;
        let verdict = if answered_while_loading(view.content) {
            rechecked = check_settings(doc, self.backends, self.ctx);
            if !harness_unanswered(&rechecked) {
                self.out.rechecked.push(Rechecked {
                    at: entry.target.clone(),
                    doc: doc.clone(),
                    verdict: rechecked.clone(),
                });
            }
            &rechecked
        } else {
            verdict
        };
        // One preset on its own shows every field; an agent loads only its backend's, and only a refusal in that
        //   field blocks it (a refusal in another backend's field shows on the asset's own row).
        let values: Vec<(Value, Option<u32>)> = match self.agent {
            None => vec![(
                Value::Object(
                    doc.raw
                        .iter()
                        .map(|field| (field.name.clone(), field.value.clone()))
                        .collect(),
                ),
                None,
            )],
            Some(_) => doc
                .raw
                .iter()
                .filter(|field| self.takes_backend(&field.name))
                .map(|field| (field.value.clone(), Some(field.line)))
                .collect(),
        };
        let refusals: Vec<Reason> = verdict
            .problems
            .iter()
            .filter(|(field, _)| self.takes_backend(field))
            .map(|(_, refusal)| refusal.clone())
            .collect();
        for (value, line) in values {
            self.out.raw_settings.push(ResolvedSettings {
                asset: entry.target.clone(),
                via: via.to_vec(),
                value,
                line,
            });
        }
        for refusal in refusals {
            self.broken(spelling.clone(), via, refusal);
        }
    }

    fn skill(&mut self, entry: &PresetItem, via: &[String]) {
        let line = Some(entry.line);
        let tag = entry
            .backend
            .as_deref()
            .and_then(|word| known_id(self.backends, word));
        let at = ref_key(&entry.target);
        // A skill listed again keeps its first place and joins the backends it is listed for there (U5).
        if let Some(loaded) = self.loaded.iter_mut().find(|skill| skill.at == at) {
            loaded.tags.insert(tag);
            return;
        }
        let Some((spelling, view)) = self.look(ListName::Skills, &entry.target, line, via) else {
            return;
        };
        let ItemContent::Skill {
            name,
            file_name,
            folder,
            text,
            ..
        } = view.content
        else {
            return self.wrong_kind(spelling, via, ListName::Skills, line);
        };
        let Some(file) = view.file else {
            return;
        };
        if let Some(agent) = self.agent.clone() {
            if !agent.loads.skills {
                self.omitted_skills.push(name.clone());
                self.omitted_skill_paths.push(spelling);
                return;
            }
            let harness = agent.check.backend();
            let format = check_skill(&*agent.check, agent.mode, file_name, folder, text, self.ctx);
            let Some(format) = self.answered(harness, format) else {
                return;
            };
            let refusal = match format {
                SkillFormat::Invalid(refusal) => Some(refusal),
                SkillFormat::Valid { .. } | SkillFormat::NotChecked => {
                    let accepted = agent.check.accepts_skill_name(name, agent.mode, self.ctx);
                    match self.answered(harness, accepted) {
                        Some(accepted) => (!accepted)
                            .then(|| reason(SKILL_NAME_INVALID, json!({ "name": name }), None)),
                        None => return,
                    }
                }
            };
            if let Some(refusal) = refusal {
                self.broken(spelling.clone(), via, refusal);
            }
        }
        self.loaded.push(LoadedSkill {
            at,
            name: name.clone(),
            key: conflict_key(name),
            spelling,
            file,
            via: via.to_vec(),
            tags: BTreeSet::from([tag]),
        });
    }

    /// A hook entry: a missing hook is a ① row (a launch skips it with a notice — ADR-0374), a broken one (its
    /// `hooks.json` failed the shape check) a ② row; an agent whose mode loads no hooks gets it named in the
    /// `hooks_omitted` notice, or — the backend naming no such notice — a ② [`HOOKS_NOT_LOADED`] row, never a silent drop.
    /// A hook that loads (or one preset judged alone) and whose folder path the placeholder rewrite would refuse is a ②
    /// row of agent's neutral path rule (`hook-path-unsafe {hook, path}`, at the entry's line).
    // ADR-0420
    fn hook(&mut self, entry: &PresetItem, via: &[String]) {
        let line = Some(entry.line);
        let Some((spelling, view)) = self.look(ListName::Hooks, &entry.target, line, via) else {
            return;
        };
        let ItemContent::Hook { definition, .. } = view.content else {
            return self.wrong_kind(spelling, via, ListName::Hooks, line);
        };
        let definition = match definition {
            Ok(definition) => definition,
            Err(why) => return self.broken(spelling, via, why.clone()),
        };
        let Some(dir) = view.file else {
            return;
        };
        if let Some(agent) = self.agent.clone().filter(|agent| !agent.loads.hooks) {
            let Some(codes) = self.answered(agent.check.backend(), agent.codes) else {
                return;
            };
            match codes.hooks_omitted {
                Some(_) => self.omitted_hooks.push(spelling),
                None => {
                    let args = json!({ "path": spelling });
                    self.broken(spelling, via, reason(HOOKS_NOT_LOADED, args, line));
                }
            }
            return;
        }
        // ADR-0420: the same rule the backends' rewrite applies, so a launch never reaches a refused rewrite.
        if let Err(refused) = path_rule(&spelling, &dir, definition) {
            let why = Reason { line, ..refused };
            return self.broken(spelling, via, why);
        }
        self.out.hooks.push(ResolvedHook {
            path: spelling,
            dir,
            definition: definition.clone(),
            via: via.to_vec(),
        });
    }

    fn folder(&mut self, folder: &FolderRef, via: &[String]) {
        // A relative entry is the preset's line problem already.
        let Ok(path) = &folder.normalized else {
            return;
        };
        let folder_key = path_key(path);
        if !self.seen_folders.insert(folder_key.clone()) {
            return;
        }
        if let Some(agent) = self.agent.clone() {
            let blocks = agent.check.folder_entry_blocks(path, self.ctx);
            if self.answered(agent.check.backend(), blocks) == Some(true) {
                let args = json!({ "path": path.to_string_lossy() });
                let refused = reason(FOLDER_PATH_CLI_UNSAFE, args, Some(folder.line));
                self.broken(folder_item(path), via, refused);
            }
        }
        self.out.folders.push(ResolvedFolder {
            path: path.clone(),
            key: folder_key,
            via: via.to_vec(),
            line: folder.line,
            // `own_lists` takes a preset's folders after its instructions, so this is the end of its own lines.
            instructions_at: self.out.instructions.len(),
            status: None,
        });
    }

    /// One row per collision key among the loaded skills that collide. For an agent every loaded skill counts; for one
    /// preset on its own a pair collides only when some backend would load both — common with common, common with a
    /// tag, and one tag with the same tag (U5 (a)); every registered backend is asked, so a new one is covered.
    fn conflicts(&mut self) {
        let loaded = &self.loaded;
        let everyone: Vec<Vec<usize>> = match self.agent {
            Some(_) => vec![(0..loaded.len()).collect()],
            None => self
                .everyone
                .iter()
                .map(|id| {
                    (0..loaded.len())
                        .filter(|&i| {
                            loaded[i]
                                .tags
                                .iter()
                                .any(|tag| tag.as_deref().is_none_or(|tag| tag == id))
                        })
                        .collect()
                })
                .collect(),
        };
        let mut colliding: HashMap<&str, BTreeSet<usize>> = HashMap::new();
        for members in &everyone {
            let mut by_key: HashMap<&str, Vec<usize>> = HashMap::new();
            for &i in members {
                by_key.entry(loaded[i].key.as_str()).or_default().push(i);
            }
            for (collision, group) in by_key {
                if group.len() >= 2 {
                    colliding.entry(collision).or_default().extend(group);
                }
            }
        }
        let mut told = HashSet::new();
        for skill in loaded {
            let collision = skill.key.as_str();
            let Some(group) = colliding.get(collision) else {
                continue;
            };
            if told.insert(collision) {
                self.out.problems.push(BlockReason::Conflict {
                    reason: reason(SKILL_NAME_CONFLICT, json!({ "name": collision }), None),
                    items: group
                        .iter()
                        .map(|&i| (loaded[i].spelling.clone(), loaded[i].via.clone()))
                        .collect(),
                });
            }
        }
    }

    /// The agent's `omitted` notice, when its mode leaves out instructions or skills it would otherwise load and the
    /// backend gives a code for it (`args` = `{instructions: [paths], skills: [names], skill_paths: [paths]}` —
    /// `skill_paths` names the same skills as spelled, so the screen matches its rows by path, not by name); then its
    /// `hooks_omitted` notice for the hooks its mode leaves out (`args` = `{hooks: [paths]}` — ADR-0420).
    // ADR-0503 d4
    fn omitted_notice(&mut self) {
        let Some(agent) = self.agent.clone() else {
            return;
        };
        let Some(codes) = self.answered(agent.check.backend(), agent.codes) else {
            return;
        };
        let left_out = !self.omitted_instructions.is_empty() || !self.omitted_skills.is_empty();
        if let (Some(code), true) = (codes.omitted, left_out) {
            let args = json!({
                "instructions": self.omitted_instructions,
                "skills": self.omitted_skills,
                "skill_paths": self.omitted_skill_paths,
            });
            self.out.notices.push(reason(code, args, None));
        }
        if let (Some(code), false) = (codes.hooks_omitted, self.omitted_hooks.is_empty()) {
            let args = json!({ "hooks": self.omitted_hooks });
            self.out.notices.push(reason(code, args, None));
        }
    }

    fn finish(self) -> Resolution {
        let mut out = self.out;
        out.skills = self
            .loaded
            .into_iter()
            .map(|skill| (skill.name, skill.file, skill.via))
            .collect();
        out
    }

    /// The answer of a settings call of this walk's agent; a harness that could not answer is one ② row
    /// ([`harness_unavailable_reason`]) for the walk and `None` — the resolution fails closed, never reads the miss as an
    /// answer.
    // ADR-0441
    fn answered<T>(&mut self, harness: &str, answer: Result<T, HarnessCallError>) -> Option<T> {
        match answer {
            Ok(value) => Some(value),
            Err(why) => {
                if !self.harness_failed {
                    self.harness_failed = true;
                    let row = harness_unavailable_reason(harness, why.reason());
                    self.broken(harness.to_owned(), &[], row);
                }
                None
            }
        }
    }

    fn broken(&mut self, item: String, via: &[String], why: Reason) {
        self.out.problems.push(BlockReason::Broken {
            item,
            via: via.to_vec(),
            reason: why,
        });
    }

    /// An entry of `list` that points at an item of another kind (`args` = `{path, list}`).
    fn wrong_kind(&mut self, spelling: String, via: &[String], list: ListName, line: Option<u32>) {
        let args = json!({ "path": spelling, "list": list.key() });
        self.broken(spelling, via, reason(WRONG_KIND, args, line));
    }
}

/// A reason as one line of text: its code, then its `message` or `why` when it carries one.
fn reason_text(why: &Reason) -> String {
    match why
        .args
        .get("message")
        .or_else(|| why.args.get("why"))
        .and_then(Value::as_str)
    {
        Some(detail) => format!("{}: {detail}", why.code),
        None => why.code.clone(),
    }
}

fn reason(code: &str, args: Value, line: Option<u32>) -> Reason {
    Reason {
        code: code.to_owned(),
        args,
        line,
    }
}

/// The `item` of a folder entry's problem, and the `path` of its instruction source (`agent::launch::SourceRef`).
pub(crate) fn folder_item(path: &Path) -> String {
    format!("{FOLDER_ITEM_PREFIX}{}", path.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::fake::{Registry, Scripted};
    use crate::catalog::harness::Lib;
    use crate::defaults::fixtures::{FILES, PRIMING};
    use crate::mounts::{Mount, MountName};
    use engram_dashboard_platform::fs::normalize_folder;

    const T: AgentOutputFormat = AgentOutputFormat::Terminal;
    const J: AgentOutputFormat = AgentOutputFormat::StreamJson;

    fn preset(lists: &str) -> String {
        format!("kind: preset\nversion: 1\n{lists}")
    }

    fn skill(name: &str, description: &str) -> String {
        format!("---\nname: {name}\ndescription: {description}\n---\nbody\n")
    }

    fn refs(presets: &[&str]) -> Vec<AssetRef> {
        presets
            .iter()
            .map(|text| AssetRef::parse(text).unwrap())
            .collect()
    }

    fn agent(word: &str, mode: AgentOutputFormat, presets: &[&str]) -> Target {
        Target {
            backend: Some(word.to_owned()),
            mode: Some(mode),
            default_preset: false,
            presets: refs(presets),
            unparsed: Vec::new(),
            mounts: usable(),
        }
    }

    fn alone(preset: &str) -> Target {
        Target {
            backend: None,
            mode: None,
            default_preset: false,
            presets: refs(&[preset]),
            unparsed: Vec::new(),
            mounts: usable(),
        }
    }

    /// The built-in mount of these tests (`/builtin`).
    fn builtin_mount() -> Mount {
        Mount::builtin(PathBuf::from("/builtin"))
    }

    /// `lib` with the built-in mount holding `files` (path inside it, text) scanned into its catalog.
    fn with_builtin(mut lib: Lib, files: &[(&str, &str)]) -> Lib {
        lib.scan_other(&builtin_mount(), files);
        lib
    }

    /// The mount `library` (the harness's — `/lib`) and `team` (`/team`, no item in the catalog) registered, then the
    /// built-in mount, each in the state given (`None` = not judged: usable — the built-in always); `absent_items` as a
    /// launch resolves.
    fn states(
        library: Option<RootState>,
        team: Option<RootState>,
        absent_items: bool,
    ) -> MountStates {
        let team_name = MountName::parse("team").unwrap();
        let mounts = Mounts::new(vec![
            Mount {
                name: MountName::library(),
                folder: PathBuf::from("/lib"),
            },
            Mount {
                name: team_name.clone(),
                folder: PathBuf::from("/team"),
            },
            builtin_mount(),
        ])
        .unwrap();
        let mut states = MountStates::new(&mounts, absent_items);
        if let Some(state) = library {
            states.set(&MountName::library(), state);
        }
        if let Some(state) = team {
            states.set(&team_name, state);
        }
        states
    }

    /// Every registered mount usable, as a read entrance.
    fn usable() -> MountStates {
        states(None, None, false)
    }

    /// The ④ row of `mount` (`args` = `{mount, message}`).
    fn block_four(mount: &str, message: &str) -> BlockReason {
        BlockReason::LibraryUnavailable {
            reason: reason(
                LIBRARY_UNAVAILABLE,
                json!({ "mount": mount, "message": message }),
                None,
            ),
        }
    }

    /// A library holding `files` (relative path, text), scanned.
    fn library(files: &[(&str, &str)]) -> Lib {
        let mut lib = Lib::new();
        for (rel, text) in files {
            lib.store.file(rel, text);
        }
        lib.scan(None);
        lib
    }

    /// `resolve` over `lib`'s catalog, its mount and the built-in mount.
    fn run(lib: &Lib, target: &Target) -> Resolution {
        let mounts = Mounts::new(vec![
            Mount {
                name: lib.mount.clone(),
                folder: lib.root.clone(),
            },
            builtin_mount(),
        ])
        .unwrap();
        let lookup = CatalogLookup {
            catalog: &lib.catalog,
            mounts: &mounts,
        };
        resolve(target, &lookup, &lib.backends, &CallCtx::capped())
    }

    /// A harness that cannot answer the resolution's settings question fails it closed with its reason: the resolution's
    ///   own acquisition of the view keeps `Unavailable` — never a resolution without the harness's rules (ADR-0441).
    // ADR-0441
    #[test]
    fn an_unavailable_harness_fails_the_resolution_closed_with_its_reason() {
        struct Busy;
        impl Backends for Busy {
            fn knows(&self, word: &str) -> bool {
                word == "gemini"
            }
            fn for_word(&self, _: &str, _: &CallCtx) -> SettingsAnswer {
                SettingsAnswer::Unavailable("gemini busy".to_owned())
            }
            fn all(&self, _: &CallCtx) -> Vec<(String, SettingsAnswer)> {
                Vec::new()
            }
        }
        let lib = library(&[]);
        let mounts = Mounts::new(vec![Mount {
            name: lib.mount.clone(),
            folder: lib.root.clone(),
        }])
        .unwrap();
        let lookup = CatalogLookup {
            catalog: &lib.catalog,
            mounts: &mounts,
        };
        let resolution = resolve(
            &agent("gemini", AgentOutputFormat::Terminal, &[]),
            &lookup,
            &Busy,
            &CallCtx::capped(),
        );
        assert_eq!(
            problems(&resolution.problems),
            [row(
                "gemini",
                engram_dashboard_agent::launch::AGENT_HARNESS_UNAVAILABLE
            )]
        );
        assert!(resolution.blocked().is_some(), "{:?}", resolution.problems);
    }

    /// The registry answers a resolution needs before any item — asked first ([`ask`]) — give exactly what [`resolve`]
    /// gives, and [`resolve_asked`] asks the registry no lookup of its own; a resolution over a [`Snapshot`] taken from
    /// the lookup ([`Prepared`] — what the library lock holds while the harness calls run after it) gives it too: an agent
    /// whose mode leaves skills out (its notice codes), one that loads them (its skill conflicts) and takes
    /// `engram/default`, a nested preset, and one preset on its own (every harness, for its skill conflicts) (ADR-0441).
    // ADR-0441
    #[test]
    fn a_resolution_over_answers_asked_first_is_the_same_and_looks_nothing_up() {
        struct KnowsOnly<'a>(&'a dyn Backends);
        impl Backends for KnowsOnly<'_> {
            fn knows(&self, word: &str) -> bool {
                self.0.knows(word)
            }
            fn for_word(&self, word: &str, _: &CallCtx) -> SettingsAnswer {
                panic!("for_word({word}) asked during the resolution")
            }
            fn all(&self, _: &CallCtx) -> Vec<(String, SettingsAnswer)> {
                panic!("all() asked during the resolution")
            }
        }
        let lib = library(&[
            (
                "P.yaml",
                &preset(
                    "presets:\n  - library/N.yaml\ninstructions:\n  - library/r.md\nskills:\n  - library/one\n  - {path: library/two, harness: gamma}\n",
                ),
            ),
            (
                "N.yaml",
                &preset("instructions:\n  - library/gone.md\nskills:\n  - {path: library/three, harness: claude}\n"),
            ),
            ("three/SKILL.md", &skill("other", "3")),
            ("r.md", "rule\n"),
            ("one/SKILL.md", &skill("same", "1")),
            ("two/SKILL.md", &skill("same", "2")),
        ]);
        let mounts = Mounts::new(vec![Mount {
            name: lib.mount.clone(),
            folder: lib.root.clone(),
        }])
        .unwrap();
        let lookup = CatalogLookup {
            catalog: &lib.catalog,
            mounts: &mounts,
        };
        for target in [
            agent("gamma", AgentOutputFormat::Terminal, &["library/P.yaml"]),
            Target {
                default_preset: true,
                ..agent("gamma", AgentOutputFormat::StreamJson, &["library/P.yaml"])
            },
            alone("library/P.yaml"),
        ] {
            let ctx = CallCtx::capped();
            let asked = ask(target.backend.as_deref(), target.mode, &lib.backends, &ctx);
            let over_asked =
                resolve_asked(&target, &asked, &lookup, &KnowsOnly(&lib.backends), &ctx);
            let asking = resolve(&target, &lookup, &lib.backends, &ctx);
            assert!(
                !asking.problems.is_empty() || !asking.notices.is_empty(),
                "premise: the codes or the conflicts show: {asking:?}"
            );
            assert_eq!(over_asked, asking, "{:?} {:?}", target.backend, target.mode);
            let prepared = Prepared::take(target.clone(), &lookup);
            assert_eq!(
                prepared.resolve(&lib.backends, &ctx),
                asking,
                "over the snapshot: {:?} {:?}",
                target.backend,
                target.mode
            );
        }
    }

    fn instructions(resolution: &Resolution) -> Vec<&str> {
        resolution
            .instructions
            .iter()
            .map(|(path, _)| path.as_str())
            .collect()
    }

    fn skill_names(resolution: &Resolution) -> Vec<&str> {
        resolution
            .skills
            .iter()
            .map(|(name, _, _)| name.as_str())
            .collect()
    }

    /// `(item, code)` of every problem; a conflict as (its paths joined by `+`, code); block ④ with an empty item.
    fn problems(found: &[Problem]) -> Vec<(String, String)> {
        found
            .iter()
            .map(|problem| match problem {
                BlockReason::Missing { item, reason, .. }
                | BlockReason::Broken { item, reason, .. } => (item.clone(), reason.code.clone()),
                BlockReason::Conflict { reason, items } => {
                    let paths: Vec<&str> = items.iter().map(|(path, _)| path.as_str()).collect();
                    (paths.join("+"), reason.code.clone())
                }
                BlockReason::LibraryUnavailable { reason } => (String::new(), reason.code.clone()),
            })
            .collect()
    }

    fn row(item: &str, code: &str) -> (String, String) {
        (item.to_owned(), code.to_owned())
    }

    fn via(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    /// An absolute folder path on this OS (under the temp folder), spelled with `/` after it.
    fn absolute(rel: &str) -> String {
        format!("{}/{rel}", std::env::temp_dir().display())
    }

    fn normalized(spelled: &str) -> PathBuf {
        normalize_folder(Path::new(spelled)).unwrap()
    }

    // ── expansion ────────────────────────────────────────────────────────────────────────────────────────

    // Parent §1-3 2: [A, B] attached, A holds C, C and B share x — x loads once, at C's place.
    #[test]
    fn nested_presets_expand_first_and_each_path_stays_at_its_first_place() {
        let lib = library(&[
            (
                "A.yaml",
                &preset("presets:\n  - library/C.yaml\ninstructions:\n  - library/a.md\n"),
            ),
            (
                "B.yaml",
                &preset("presets:\n  - library/C.yaml\ninstructions:\n  - library/x.md\n  - library/b.md\n"),
            ),
            ("C.yaml", &preset("instructions:\n  - library/x.md\n  - library/c.md\n")),
            ("a.md", "a"),
            ("b.md", "b"),
            ("c.md", "c"),
            ("x.md", "x"),
        ]);
        let resolution = run(
            &lib,
            &agent("claude", J, &["library/A.yaml", "library/B.yaml"]),
        );
        assert_eq!(
            instructions(&resolution),
            [
                "library/x.md",
                "library/c.md",
                "library/a.md",
                "library/b.md"
            ]
        );
        assert_eq!(
            resolution.instructions[0].1,
            Path::new("/lib").join("x.md"),
            "the disk path under the root"
        );
        assert!(resolution.problems.is_empty(), "{:?}", resolution.problems);
    }

    // Parent §1-3 1 (G51): [library/A, library/B], A = [common a1 · codex a2], B = [common b1 · codex b2]; A holds C.
    #[test]
    fn tagged_items_follow_their_own_presets_common_items() {
        let lib = library(&[
            (
                "A.yaml",
                &preset("presets:\n  - library/C.yaml\ninstructions:\n  - library/a1.md\n  - {path: library/a2.md, harness: codex}\n"),
            ),
            (
                "B.yaml",
                &preset("instructions:\n  - {path: library/b2.md, harness: codex}\n  - library/b1.md\n"),
            ),
            (
                "C.yaml",
                &preset("instructions:\n  - {path: library/c2.md, harness: Codex}\n  - library/c1.md\n"),
            ),
            ("a1.md", "1"),
            ("a2.md", "2"),
            ("b1.md", "1"),
            ("b2.md", "2"),
            ("c1.md", "1"),
            ("c2.md", "2"),
        ]);
        let codex = run(
            &lib,
            &agent("codex", J, &["library/A.yaml", "library/B.yaml"]),
        );
        assert_eq!(
            instructions(&codex),
            [
                "library/c1.md",
                "library/c2.md",
                "library/a1.md",
                "library/a2.md",
                "library/b1.md",
                "library/b2.md"
            ]
        );
        let claude = run(
            &lib,
            &agent("claude", J, &["library/A.yaml", "library/B.yaml"]),
        );
        assert_eq!(
            instructions(&claude),
            ["library/c1.md", "library/a1.md", "library/b1.md"]
        );
    }

    #[test]
    fn a_preset_reached_again_while_it_expands_is_a_cycle_on_that_preset() {
        let lib = library(&[
            (
                "A.yaml",
                &preset("presets:\n  - library/B.yaml\ninstructions:\n  - library/a.md\n"),
            ),
            (
                "B.yaml",
                &preset("instructions:\n  - library/b.md\npresets:\n  - library/A.yaml\n"),
            ),
            ("a.md", "a"),
            ("b.md", "b"),
        ]);
        let resolution = run(&lib, &agent("claude", J, &["library/A.yaml"]));
        assert_eq!(
            instructions(&resolution),
            ["library/b.md", "library/a.md"],
            "each once"
        );
        assert_eq!(
            resolution.problems,
            [BlockReason::Broken {
                item: "library/A.yaml".to_owned(),
                via: via(&["library/A.yaml", "library/B.yaml"]),
                reason: reason(PRESET_CYCLE, json!({ "path": "library/A.yaml" }), Some(6)),
            }]
        );
    }

    /// A leftover `backend` key on an entry (ADR-0448) refuses the launch as a broken row — the entry does not load as a
    /// common item into every harness.
    #[test]
    fn a_leftover_backend_key_refuses_the_launch() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("instructions:\n  - {path: library/a.md, backend: codex}\n"),
            ),
            ("a.md", "a"),
        ]);
        let resolution = run(&lib, &agent("claude", J, &["library/P.yaml"]));
        assert_eq!(
            problems(&resolution.problems),
            [row("library/P.yaml", "tag-key-renamed")]
        );
        assert!(
            matches!(&resolution.problems[0], BlockReason::Broken { .. }),
            "{:?}",
            resolution.problems
        );
    }

    #[test]
    fn missing_broken_wrong_kind_and_line_problems_are_rows_with_their_chain() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("presets:\n  - library/N.yaml\n  - {path: library/Q.yaml, harness: codex}\n  - library/bad.yaml\n"),
            ),
            (
                "N.yaml",
                &preset("instructions:\n  - library/gone.md\nskills:\n  - library/a.md\n"),
            ),
            ("Q.yaml", &preset("")),
            ("bad.yaml", "kind: preset\nversion: [\n"),
            ("a.md", "a"),
        ]);
        let resolution = run(
            &lib,
            &agent("claude", J, &["library/P.yaml", "library/absent.yaml"]),
        );
        assert_eq!(
            problems(&resolution.problems),
            [
                row("library/P.yaml", "harness-tag-not-allowed"),
                row("library/gone.md", NOT_FOUND),
                row("library/a.md", WRONG_KIND),
                row("library/bad.yaml", "yaml-syntax"),
                row("library/absent.yaml", NOT_FOUND),
            ]
        );
        let BlockReason::Missing {
            via: chain,
            reason: why,
            ..
        } = &resolution.problems[1]
        else {
            panic!("{:?}", resolution.problems[1])
        };
        assert_eq!(*chain, via(&["library/P.yaml", "library/N.yaml"]));
        assert_eq!(why.args, json!({ "path": "library/gone.md" }));
        assert_eq!(why.line, Some(4), "the line of the entry that names it");
        let BlockReason::Missing {
            via: chain,
            reason: why,
            ..
        } = &resolution.problems[4]
        else {
            panic!("{:?}", resolution.problems[4])
        };
        assert!(chain.is_empty(), "an attached preset has no chain");
        assert_eq!(why.line, None);
    }

    // ADR-0520 decision 2: a preset under `built-in` is an ordinary preset — a library preset may list the default
    //   preset, and the expansion keeps it once, at its first place.
    #[test]
    fn a_library_preset_may_list_the_default_preset_and_it_expands_once() {
        let lib = library(&[(
            "P.yaml",
            &preset("presets:\n  - built-in/presets/default.yaml\n"),
        )]);
        let lib = with_builtin(lib, &FILES);
        // The Default slot off: the priming and the default settings come only through the nested default preset.
        let mut target = agent("claude", J, &["library/P.yaml"]);
        let nested = run(&lib, &target);
        assert!(nested.problems.is_empty(), "{:?}", nested.problems);
        assert!(
            nested.priming.is_some(),
            "expanded through the library preset"
        );
        assert_eq!(nested.raw_settings.len(), 1);
        // The slot on as well: reached twice, expanded once.
        target.default_preset = true;
        let resolution = run(&lib, &target);
        assert!(resolution.problems.is_empty(), "{:?}", resolution.problems);
        assert!(resolution.priming.is_some());
        assert_eq!(
            resolution.raw_settings.len(),
            1,
            "the default settings once"
        );
    }

    // ── built-ins (well-known paths — ADR-0520 decisions 2 and 6) ─────────────────────────────────────────

    #[test]
    fn the_default_preset_brings_the_priming_and_its_settings_to_the_backend_that_has_a_field() {
        let lib = with_builtin(library(&[]), &FILES);
        let mut target = agent("claude", J, &[]);
        target.default_preset = true;
        let claude = run(&lib, &target);
        assert_eq!(
            claude.priming,
            Some(
                PathBuf::from("/builtin")
                    .join("instructions")
                    .join("priming.md")
            )
        );
        assert!(
            claude.instructions.is_empty(),
            "the priming is not a source"
        );
        assert_eq!(
            claude.raw_settings,
            [ResolvedSettings {
                asset: AssetRef::Library(WellKnown::DefaultSettings.path()),
                via: via(&["built-in/presets/default.yaml"]),
                value: json!({ "env": { "DISABLE_AUTOUPDATER": "1" } }),
                line: Some(3),
            }]
        );
        target.backend = Some("codex".to_owned());
        let codex = run(&lib, &target);
        assert!(codex.priming.is_some());
        assert!(codex.raw_settings.is_empty(), "no codex field");
        assert!(codex.notices.is_empty() && codex.problems.is_empty());
    }

    /// Every well-known path resolves from the built-in mount, and a preset listing them by path — in the mount
    /// `built-in` too — resolves with no row and no notice: the priming once, first, the settings once.
    #[test]
    fn a_preset_listing_the_three_well_known_paths_resolves() {
        let lib = library(&[(
            "P.yaml",
            &preset("instructions:\n  - built-in/instructions/priming.md\nsettings:\n  - built-in/settings/default.yaml\n"),
        )]);
        let mine = preset("presets:\n  - built-in/presets/default.yaml\ninstructions:\n  - built-in/instructions/priming.md\nsettings:\n  - built-in/settings/default.yaml\n");
        let mut files = FILES.to_vec();
        files.push(("presets/mine.yaml", mine.as_str()));
        let lib = with_builtin(lib, &files);
        for known in WellKnown::ALL {
            let AssetRef::Library(path) = AssetRef::parse(known.spelling()).unwrap();
            assert!(lib.catalog.get(&key(&path)).is_some(), "{known:?}");
        }
        let mut target = agent(
            "claude",
            J,
            &["library/P.yaml", "built-in/presets/mine.yaml"],
        );
        target.default_preset = true;
        let resolution = run(&lib, &target);
        assert!(resolution.problems.is_empty(), "{:?}", resolution.problems);
        assert!(resolution.notices.is_empty(), "{:?}", resolution.notices);
        assert!(resolution.priming.is_some());
        assert!(resolution.instructions.is_empty());
        assert_eq!(
            resolution.raw_settings.len(),
            1,
            "{:?}",
            resolution.raw_settings
        );
    }

    /// With the built-in mount's folder gone, every well-known path reached is told once with the mount's state and
    /// nothing blocks.
    #[test]
    fn a_missing_builtin_folder_means_no_priming_and_no_block() {
        let lib = library(&[(
            "P.yaml",
            &preset("instructions:\n  - built-in/instructions/priming.md\n"),
        )]);
        let mut target = agent("claude", J, &["library/P.yaml"]);
        target.default_preset = true;
        target.mounts.set(
            &builtin_mount().name,
            RootState::Absent("missing".to_owned()),
        );
        let resolution = run(&lib, &target);
        assert_eq!(resolution.priming, None);
        assert!(resolution.problems.is_empty(), "{:?}", resolution.problems);
        assert!(
            resolution.absent_mounts.is_empty(),
            "no ④ row and no skip for the built-in"
        );
        assert!(resolution.raw_settings.is_empty() && resolution.instructions.is_empty());
        let told = |path: &str| {
            let args = json!({ "path": path, "why": "missing" });
            reason(BUILTIN_UNAVAILABLE, args, None)
        };
        assert_eq!(
            resolution.notices,
            [
                told("built-in/presets/default.yaml"),
                told("built-in/instructions/priming.md")
            ],
            "each well-known path reached, in expansion order"
        );
    }

    /// A well-known path missing from a readable built-in mount — deleted, renamed or moved — is `builtin-unavailable`
    /// `{path, why}` once, however often it is reached, never a row; the others still serve.
    // ADR-0520 decision 6
    #[test]
    fn a_missing_well_known_path_is_told_once_and_the_others_still_serve() {
        let lib = library(&[(
            "P.yaml",
            &preset("instructions:\n  - built-in/instructions/priming.md\n  - built-in/instructions/priming.md\nsettings:\n  - built-in/settings/default.yaml\n"),
        )]);
        let lib = with_builtin(
            lib,
            &[
                (
                    "presets/default.yaml",
                    crate::defaults::fixtures::DEFAULT_PRESET,
                ),
                (
                    "settings/default.yaml",
                    crate::defaults::fixtures::DEFAULT_SETTINGS,
                ),
            ],
        );
        let mut target = agent("claude", J, &["library/P.yaml"]);
        target.default_preset = true;
        let resolution = run(&lib, &target);
        assert!(resolution.problems.is_empty(), "{:?}", resolution.problems);
        assert_eq!(resolution.priming, None);
        assert_eq!(
            resolution.notices,
            [reason(
                BUILTIN_UNAVAILABLE,
                json!({ "path": "built-in/instructions/priming.md", "why": NOT_FOUND }),
                None
            )]
        );
        assert_eq!(
            resolution.raw_settings.len(),
            1,
            "the default settings still apply"
        );
    }

    /// FIX 6: one well-known path reached from two lists under two spellings of one catalog key is told once.
    // ADR-0520 decision 6
    #[test]
    fn a_well_known_path_spelled_two_ways_is_told_once() {
        // Only a case-insensitive file system has two spellings of one catalog key.
        if path_key(Path::new("A")) != path_key(Path::new("a")) {
            return;
        }
        let lib = library(&[(
            "P.yaml",
            &preset("instructions:\n  - built-in/instructions/priming.md\nsettings:\n  - Built-In/Instructions/Priming.md\n"),
        )]);
        let lib = with_builtin(lib, &[]);
        let target = agent("claude", J, &["library/P.yaml"]);
        let resolution = run(&lib, &target);
        let told: Vec<&Notice> = resolution
            .notices
            .iter()
            .filter(|notice| notice.code == BUILTIN_UNAVAILABLE)
            .collect();
        assert_eq!(told.len(), 1, "{:?}", resolution.notices);
        assert_eq!(told[0].args["path"], "built-in/instructions/priming.md");
    }

    #[test]
    fn a_default_preset_that_does_not_parse_runs_empty_with_one_notice() {
        let lib = with_builtin(
            library(&[]),
            &[
                ("presets/default.yaml", "kind: preset\nversion: [\n"),
                ("instructions/priming.md", PRIMING),
            ],
        );
        let mut target = agent("claude", J, &[]);
        target.default_preset = true;
        let resolution = run(&lib, &target);
        assert!(resolution.problems.is_empty(), "{:?}", resolution.problems);
        assert_eq!(resolution.priming, None, "nothing from it");
        let [notice] = resolution.notices.as_slice() else {
            panic!("{:?}", resolution.notices)
        };
        assert_eq!(notice.code, BUILTIN_UNAVAILABLE);
        assert_eq!(notice.args["path"], "built-in/presets/default.yaml");
        let why = notice.args["why"].as_str().unwrap();
        assert!(why.starts_with("yaml-syntax: "), "{why}");
    }

    /// A well-known path that cannot serve its role (here: settings that do not read) is told once when reached — from
    /// two lists, the wrong one included — and not at all when unreached; it is never a row.
    #[test]
    fn a_well_known_path_that_cannot_serve_is_told_once_when_reached_and_not_at_all_when_unreached()
    {
        let lib = library(&[(
            "P.yaml",
            &preset("settings:\n  - built-in/settings/default.yaml\ninstructions:\n  - built-in/settings/default.yaml\n"),
        )]);
        let lib = with_builtin(
            lib,
            &[
                (
                    "presets/default.yaml",
                    "kind: preset\nversion: 1\ninstructions:\n  - built-in/instructions/priming.md\n",
                ),
                ("instructions/priming.md", PRIMING),
                ("settings/default.yaml", "kind: settings\nversion: [\n"),
            ],
        );
        let mut unreached = agent("claude", J, &[]);
        unreached.default_preset = true;
        let resolution = run(&lib, &unreached);
        assert!(resolution.priming.is_some());
        assert!(resolution.notices.is_empty() && resolution.problems.is_empty());
        let twice = run(&lib, &agent("claude", J, &["library/P.yaml"]));
        let told: Vec<&Value> = twice.notices.iter().map(|n| &n.args["path"]).collect();
        assert_eq!(
            told,
            ["built-in/settings/default.yaml"],
            "reached from two lists"
        );
        assert!(twice.problems.is_empty(), "{:?}", twice.problems);
    }

    /// A well-known path of another kind than its role needs is told, not used: a settings file at the priming's path.
    #[test]
    fn a_well_known_path_of_another_kind_is_told_and_gives_nothing() {
        let lib = with_builtin(
            library(&[]),
            &[
                (
                    "presets/default.yaml",
                    crate::defaults::fixtures::DEFAULT_PRESET,
                ),
                ("settings/default.yaml", "kind: preset\nversion: 1\n"),
                ("instructions/priming.md", PRIMING),
            ],
        );
        let mut target = agent("claude", J, &[]);
        target.default_preset = true;
        let resolution = run(&lib, &target);
        assert!(resolution.problems.is_empty(), "{:?}", resolution.problems);
        assert!(resolution.raw_settings.is_empty());
        let told: Vec<&Value> = resolution.notices.iter().map(|n| &n.args["path"]).collect();
        assert_eq!(told, ["built-in/settings/default.yaml"]);
    }

    // ── skills: conflicts, names and formats ─────────────────────────────────────────────────────────────

    #[test]
    fn conflicts_count_only_the_skills_the_agent_loads_and_carry_every_item_with_its_chain() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("presets:\n  - library/N.yaml\nskills:\n  - library/s1\n  - {path: library/s3, harness: codex}\n  - {path: library/s4, harness: claude}\n"),
            ),
            ("N.yaml", &preset("skills:\n  - library/s2\n")),
            ("s1/SKILL.md", &skill("dup", "one")),
            ("s2/SKILL.md", &skill("Dup", "two")),
            ("s3/SKILL.md", &skill("dup", "three")),
            ("s4/SKILL.md", &skill("solo", "four")),
        ]);
        let claude = run(&lib, &agent("claude", T, &["library/P.yaml"]));
        assert_eq!(skill_names(&claude), ["Dup", "dup", "solo"]);
        assert_eq!(
            claude.problems,
            [BlockReason::Conflict {
                reason: reason(SKILL_NAME_CONFLICT, json!({ "name": "dup" }), None),
                items: vec![
                    (
                        "library/s2".to_owned(),
                        via(&["library/P.yaml", "library/N.yaml"])
                    ),
                    ("library/s1".to_owned(), via(&["library/P.yaml"])),
                ],
            }],
            "the codex-tagged s3 is not loaded"
        );
        let codex_json = run(&lib, &agent("codex", J, &["library/P.yaml"]));
        let conflicts: Vec<_> = problems(&codex_json.problems)
            .into_iter()
            .filter(|(_, code)| code == SKILL_NAME_CONFLICT)
            .collect();
        assert_eq!(
            conflicts,
            [row("library/s2+library/s1+library/s3", SKILL_NAME_CONFLICT)]
        );
        let codex_terminal = run(&lib, &agent("codex", T, &["library/P.yaml"]));
        assert!(
            codex_terminal.skills.is_empty(),
            "the terminal loads no skills"
        );
        assert!(
            codex_terminal.problems.is_empty(),
            "nothing loaded, nothing to count"
        );
    }

    #[test]
    fn the_skill_format_and_name_are_judged_through_the_agents_port_only() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("skills:\n  - library/empty\n  - library/Upper\n  - {path: library/odd, harness: gamma}\n"),
            ),
            (
                "empty/SKILL.md",
                "---\nname: empty\ndescription: \"\"\n---\n",
            ),
            ("Upper/SKILL.md", &skill("Upper", "fine")),
            ("odd/SKILL.md", &skill("odd", "please refuse me")),
        ]);
        let codex = run(&lib, &agent("codex", J, &["library/P.yaml"]));
        assert_eq!(
            problems(&codex.problems),
            [
                row("library/empty", "codex-skill-description-empty"),
                row("library/Upper", SKILL_NAME_INVALID),
            ]
        );
        let claude = run(&lib, &agent("claude", J, &["library/P.yaml"]));
        assert!(claude.problems.is_empty(), "{:?}", claude.problems);
        let gamma = run(&lib, &agent("gamma", J, &["library/P.yaml"]));
        assert_eq!(
            problems(&gamma.problems),
            [row("library/odd", "gamma-skill-refused")]
        );
        assert_eq!(skill_names(&gamma), ["empty", "Upper", "odd"]);
        let shown = run(&lib, &alone("library/P.yaml"));
        assert!(
            shown.problems.is_empty(),
            "no format verdict without an agent"
        );
        assert_eq!(skill_names(&shown), ["empty", "Upper", "odd"]);
    }

    // U5 (a): in one preset on its own a pair collides only if some backend would load both.
    #[test]
    fn alone_a_same_name_pair_collides_only_when_some_backend_loads_both() {
        let item = |path: &str, tag: Option<&str>| match tag {
            None => format!("  - library/{path}\n"),
            Some(tag) => format!("  - {{path: library/{path}, harness: {tag}}}\n"),
        };
        for (first, second, collides) in [
            (None, None, true),
            (None, Some("claude"), true),
            (Some("codex"), Some("codex"), true),
            (Some("claude"), Some("codex"), false),
            (Some("gamma"), Some("gamma"), true),
            (None, Some("gamma"), true),
            (Some("gamma"), Some("claude"), false),
        ] {
            let lists = format!("skills:\n{}{}", item("one", first), item("two", second));
            let lib = library(&[
                ("P.yaml", &preset(&lists)),
                ("one/SKILL.md", &skill("same", "1")),
                ("two/SKILL.md", &skill("same", "2")),
            ]);
            let resolution = run(&lib, &alone("library/P.yaml"));
            let expected = if collides {
                vec![row("library/one+library/two", SKILL_NAME_CONFLICT)]
            } else {
                Vec::new()
            };
            assert_eq!(
                problems(&resolution.problems),
                expected,
                "{first:?} × {second:?}"
            );
        }
    }

    // ── settings and tags ────────────────────────────────────────────────────────────────────────────────

    #[test]
    fn an_agent_loads_only_its_backends_field_and_is_blocked_only_by_its_refusal() {
        let lib = library(&[
            ("P.yaml", &preset("settings:\n  - library/s.yaml\n")),
            (
                "s.yaml",
                "kind: settings\nversion: 1\nclaude:\n  model: m\ncodex:\n  - foo\ngamma:\n  unsafe: true\n",
            ),
        ]);
        let claude = run(&lib, &agent("claude", J, &["library/P.yaml"]));
        assert_eq!(
            claude.raw_settings,
            [ResolvedSettings {
                asset: AssetRef::parse("library/s.yaml").unwrap(),
                via: via(&["library/P.yaml"]),
                value: json!({ "model": "m" }),
                line: Some(3),
            }]
        );
        assert!(
            claude.problems.is_empty(),
            "another backend's refusal does not block"
        );
        let codex = run(&lib, &agent("codex", T, &["library/P.yaml"]));
        assert_eq!(codex.raw_settings[0].value, json!(["foo"]));
        assert_eq!(
            problems(&codex.problems),
            [row("library/s.yaml", "codex-config-line-invalid")]
        );
        let gamma = run(&lib, &agent("gamma", J, &["library/P.yaml"]));
        assert_eq!(gamma.raw_settings[0].value, json!({ "unsafe": true }));
        assert_eq!(
            problems(&gamma.problems),
            [row("library/s.yaml", "gamma-line-unsafe")]
        );
        let shown = run(&lib, &alone("library/P.yaml"));
        assert_eq!(
            shown.raw_settings[0].value,
            json!({ "claude": { "model": "m" }, "codex": ["foo"], "gamma": { "unsafe": true } })
        );
        assert_eq!(
            problems(&shown.problems),
            [
                row("library/s.yaml", "codex-config-line-invalid"),
                row("library/s.yaml", "gamma-line-unsafe"),
            ]
        );
    }

    // D2: no notice for an item tagged for another backend or a settings asset without this backend's field.
    #[test]
    fn another_backends_items_and_fields_are_skipped_without_a_notice() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("instructions:\n  - {path: library/k.md, harness: codex}\nskills:\n  - {path: library/s, harness: codex}\nsettings:\n  - library/c.yaml\n"),
            ),
            ("k.md", "k"),
            ("s/SKILL.md", &skill("s", "d")),
            ("c.yaml", "kind: settings\nversion: 1\ncodex:\n  - model=o3\n"),
        ]);
        for mode in [T, J] {
            let claude = run(&lib, &agent("claude", mode, &["library/P.yaml"]));
            assert_eq!(claude, Resolution::default(), "{mode:?}");
        }
    }

    #[test]
    fn the_terminal_mode_names_what_it_leaves_out_in_its_backends_notice() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("presets:\n  - library/N.yaml\ninstructions:\n  - library/a.md\n  - {path: library/k.md, harness: codex}\n  - {path: library/l.md, harness: claude}\nskills:\n  - library/s\n"),
            ),
            (
                "N.yaml",
                &preset("instructions:\n  - library/n.md\nskills:\n  - library/t\n"),
            ),
            ("a.md", "a"),
            ("k.md", "k"),
            ("l.md", "l"),
            ("n.md", "n"),
            ("s/SKILL.md", &skill("s", "d")),
            ("t/SKILL.md", &skill("t", "d")),
        ]);
        let lib = with_builtin(lib, &FILES);
        let mut target = agent("codex", T, &["library/P.yaml"]);
        target.default_preset = true;
        let terminal = run(&lib, &target);
        assert!(terminal.priming.is_some(), "the priming still loads");
        assert!(terminal.instructions.is_empty() && terminal.skills.is_empty());
        assert_eq!(
            terminal.notices,
            [reason(
                "codex-terminal-omitted",
                json!({
                    "instructions": ["library/n.md", "library/a.md", "library/k.md"],
                    "skills": ["t", "s"],
                    "skill_paths": ["library/t", "library/s"]
                }),
                None
            )]
        );
        target.backend = Some("claude".to_owned());
        let claude = run(&lib, &target);
        assert_eq!(
            instructions(&claude),
            ["library/n.md", "library/a.md", "library/l.md"]
        );
        assert!(claude.notices.is_empty());
    }

    /// A left-out skill is named by its `SKILL.md` name and by its spelling — the name need not be its folder's.
    // ADR-0503 d4
    #[test]
    fn the_terminal_mode_names_a_left_out_skill_by_its_spelling_too() {
        let lib = library(&[
            ("P.yaml", &preset("skills:\n  - library/folder\n")),
            ("folder/SKILL.md", &skill("other-name", "d")),
        ]);
        let terminal = run(&lib, &agent("codex", T, &["library/P.yaml"]));
        assert_eq!(
            terminal.notices,
            [reason(
                "codex-terminal-omitted",
                json!({ "instructions": [], "skills": ["other-name"], "skill_paths": ["library/folder"] }),
                None
            )]
        );
    }

    #[test]
    fn a_fake_third_backend_selects_its_tags_and_fields_through_the_registry() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("instructions:\n  - library/c.md\n  - {path: library/g.md, harness: GAMMA}\n  - {path: library/k.md, harness: claude}\nsettings:\n  - library/s.yaml\n"),
            ),
            ("c.md", "c"),
            ("g.md", "g"),
            ("k.md", "k"),
            (
                "s.yaml",
                "kind: settings\nversion: 1\nclaude: {a: 1}\nGamma: {b: 2}\n",
            ),
        ]);
        let gamma = run(&lib, &agent("gamma", J, &["library/P.yaml"]));
        assert_eq!(instructions(&gamma), ["library/c.md", "library/g.md"]);
        assert_eq!(gamma.raw_settings.len(), 1);
        assert_eq!(gamma.raw_settings[0].value, json!({ "b": 2 }));
        assert!(gamma.problems.is_empty() && gamma.notices.is_empty());
    }

    // ── folder entries ───────────────────────────────────────────────────────────────────────────────────

    #[test]
    fn folder_entries_keep_their_first_place_by_normalized_spelling_and_tell_nothing() {
        let rules = absolute("rules");
        let again = absolute("x/../rules/");
        let other = absolute("other");
        let lib = library(&[
            (
                "P.yaml",
                &preset(&format!(
                    "presets:\n  - library/N.yaml\nfolders:\n  - '{again}'\n  - '{other}'\n"
                )),
            ),
            ("N.yaml", &preset(&format!("folders:\n  - '{rules}'\n"))),
        ]);
        let resolution = run(&lib, &agent("codex", J, &["library/P.yaml"]));
        assert_eq!(
            resolution.folder_paths(),
            [normalized(&rules), normalized(&other)]
        );
        assert_eq!(
            resolution.folders[0].via,
            via(&["library/P.yaml", "library/N.yaml"])
        );
        assert_eq!(resolution.folders[0].key, path_key(&normalized(&rules)));
        assert_eq!(resolution.folders[0].status, None);
        assert!(resolution.notices.is_empty() && resolution.problems.is_empty());
    }

    /// An absent folder (missing, not a folder) is a ① `folder-not-found` row with `{path}`; one that exists but
    /// cannot be read or did not answer is a ② `folder-unreadable` row with `{path, why}` — on every backend and mode
    /// (ADR-0387).
    #[test]
    fn a_folder_that_is_not_ok_is_a_missing_or_unreadable_row_on_every_backend_and_mode() {
        let folder = absolute("f");
        let lib = library(&[("P.yaml", &preset(&format!("folders:\n  - '{folder}'\n")))]);
        let path = normalized(&folder);
        let shown = path.to_string_lossy().into_owned();
        let mut targets = vec![alone("library/P.yaml")];
        for word in ["claude", "codex", "gamma"] {
            for mode in [T, J] {
                targets.push(agent(word, mode, &["library/P.yaml"]));
            }
        }
        let item = format!("folder:{shown}");
        let missing = BlockReason::Missing {
            item: item.clone(),
            via: via(&["library/P.yaml"]),
            reason: reason(FOLDER_NOT_FOUND, json!({ "path": shown }), Some(4)),
        };
        let unreadable = |why: &str| BlockReason::Broken {
            item: item.clone(),
            via: via(&["library/P.yaml"]),
            reason: reason(
                FOLDER_UNREADABLE,
                json!({ "path": shown, "why": why }),
                Some(4),
            ),
        };
        for target in &targets {
            for (status, row) in [
                (FolderStatus::Missing, missing.clone()),
                (FolderStatus::NotADirectory, missing.clone()),
                (
                    FolderStatus::Unreadable("timeout".to_owned()),
                    unreadable("timeout"),
                ),
                (
                    FolderStatus::Unreadable(crate::folder::SHARE_NOT_REACHABLE.to_owned()),
                    unreadable(crate::folder::SHARE_NOT_REACHABLE),
                ),
            ] {
                let mut resolution = run(&lib, target);
                resolution
                    .attach_folder_status(&HashMap::from([(path_key(&path), status.clone())]));
                assert_eq!(resolution.folders[0].status, Some(status));
                assert_eq!(resolution.problems, [row], "{target:?}");
            }
            let mut healthy = run(&lib, target);
            healthy.attach_folder_status(&HashMap::from([(path_key(&path), FolderStatus::Ok)]));
            assert_eq!(healthy.folders[0].status, Some(FolderStatus::Ok));
            assert!(healthy.problems.is_empty());
        }
    }

    #[test]
    fn a_folder_the_agents_command_line_cannot_carry_is_broken_for_that_backend_only() {
        let folder = absolute("a%b");
        let lib = library(&[("P.yaml", &preset(&format!("folders:\n  - '{folder}'\n")))]);
        let shown = normalized(&folder).to_string_lossy().into_owned();
        let claude = run(&lib, &agent("claude", T, &["library/P.yaml"]));
        assert_eq!(
            claude.problems,
            [BlockReason::Broken {
                item: format!("folder:{shown}"),
                via: via(&["library/P.yaml"]),
                reason: reason(FOLDER_PATH_CLI_UNSAFE, json!({ "path": shown }), Some(4)),
            }]
        );
        assert_eq!(claude.folders.len(), 1, "still a folder entry");
        assert!(run(&lib, &agent("codex", J, &["library/P.yaml"]))
            .problems
            .is_empty());
        assert!(run(&lib, &alone("library/P.yaml")).problems.is_empty());
    }

    // ── block ④ and the block ────────────────────────────────────────────────────────────────────────────

    // ADR-0400 decision 19: block ④ stands per mount — the items reached in a mount that cannot be used are one row
    //   naming it (none of them looked up), and every other mount, the built-ins and the attached spellings resolve
    //   as they would. A launch sees an absent mount's items as ① rows instead.
    #[test]
    fn a_mount_that_cannot_be_used_is_one_block_four_row_naming_it_and_other_mounts_expand() {
        let lib = library(&[
            (
                "Q.yaml",
                &preset(
                    "instructions:\n  - library/ok.md\n  - team/a.md\n  - team/b.md\n  - old/c.md\n  - library/gone.md\n",
                ),
            ),
            ("ok.md", "ok"),
        ]);
        let raw = "../out.yaml";
        let unparsed = vec![(raw.to_owned(), AssetRef::parse(raw).unwrap_err())];
        let mut target = agent("claude", J, &["library/Q.yaml", "team/T.yaml"]);
        target.default_preset = true;
        target.unparsed = unparsed;
        let not_registered = block_four("old", NOT_REGISTERED);
        for (team, row_of_team, absent) in [
            (
                RootState::Unreadable("access denied".to_owned()),
                block_four("team", "access denied"),
                false,
            ),
            (
                RootState::Absent("missing".to_owned()),
                block_four("team", "missing"),
                true,
            ),
        ] {
            target.mounts = states(None, Some(team.clone()), false);
            let resolution = run(&lib, &target);
            assert_eq!(instructions(&resolution), ["library/ok.md"], "{team:?}");
            assert_eq!(
                resolution.notices.len(),
                1,
                "the default preset told missing"
            );
            assert_eq!(
                resolution.problems,
                [
                    row_of_team.clone(),
                    not_registered.clone(),
                    BlockReason::Missing {
                        item: "library/gone.md".to_owned(),
                        via: via(&["library/Q.yaml"]),
                        reason: reason(NOT_FOUND, json!({ "path": "library/gone.md" }), Some(8)),
                    },
                    BlockReason::Broken {
                        item: raw.to_owned(),
                        via: Vec::new(),
                        reason: reason(
                            ITEM_PATH_INVALID,
                            json!({ "path": raw, "why": PathError::DotName.to_string() }),
                            None,
                        ),
                    },
                ],
                "{team:?}: one row for team (its attached preset and both items), one for the name no mount has"
            );
            let mut absent_mounts = vec![("old".to_owned(), NOT_REGISTERED.to_owned())];
            if absent {
                absent_mounts.insert(0, ("team".to_owned(), "missing".to_owned()));
            }
            assert_eq!(resolution.absent_mounts, absent_mounts, "{team:?}");
            // ADR-0387: an absent mount's ④ row is skipped; an unreadable one's blocks.
            let blocked = resolution.blocked().expect("the unparsed spelling blocks");
            assert_eq!(blocked.reasons.contains(&row_of_team), !absent, "{team:?}");
            assert!(!blocked.reasons.contains(&not_registered));
        }

        // A launch: an absent mount's items are ① rows, its folder named once in `absent_mounts`; an unreadable
        //   mount's ④ row is the same.
        target.mounts = states(None, Some(RootState::Absent("missing".to_owned())), true);
        let launch = run(&lib, &target);
        let missing = |item: &str, via_q: bool, line: Option<u32>| BlockReason::Missing {
            item: item.to_owned(),
            via: if via_q {
                via(&["library/Q.yaml"])
            } else {
                Vec::new()
            },
            reason: reason(NOT_FOUND, json!({ "path": item }), line),
        };
        assert_eq!(
            launch.problems[..5],
            [
                missing("team/a.md", true, Some(5)),
                missing("team/b.md", true, Some(6)),
                missing("old/c.md", true, Some(7)),
                missing("library/gone.md", true, Some(8)),
                missing("team/T.yaml", false, None),
            ][..]
        );
        assert_eq!(
            launch.absent_mounts,
            [
                ("team".to_owned(), "missing".to_owned()),
                ("old".to_owned(), NOT_REGISTERED.to_owned())
            ]
        );
        target.mounts = states(None, Some(RootState::Unreadable("denied".to_owned())), true);
        assert_eq!(run(&lib, &target).problems[0], block_four("team", "denied"));

        // With its own mount unusable, the attached library preset is that one row; the built-ins still resolve.
        let mut only = agent("claude", J, &["library/Q.yaml"]);
        only.default_preset = true;
        only.mounts = states(Some(RootState::Unreadable("x".to_owned())), None, false);
        let resolution = run(&lib, &only);
        assert_eq!(resolution.problems, [block_four("library", "x")]);
        assert!(resolution.instructions.is_empty() && resolution.notices.len() == 1);
    }

    // A usable mount shows its ① ② ③ rows; with no mount registered every library preset is one skipped ④ row for its
    //   first name (ADR-0400 decision 19 — not registered is absent).
    #[test]
    fn with_no_mount_registered_a_library_preset_is_one_skipped_block_four_row() {
        let folder = absolute("f");
        let lib = library(&[
            ("P.yaml", &preset("")),
            (
                "Q.yaml",
                &preset(&format!(
                    "instructions:\n  - library/x.yaml\n  - library/gone.md\n  - library/ok.md\nskills:\n  - library/a\n  - library/b\nfolders:\n  - '{folder}'\n"
                )),
            ),
            ("x.yaml", "kind: preset\nversion: [\n"),
            ("ok.md", "ok"),
            ("a/SKILL.md", &skill("s", "1")),
            ("b/SKILL.md", &skill("s", "2")),
        ]);
        let raw = "../out.yaml";
        let unparsed = vec![(raw.to_owned(), AssetRef::parse(raw).unwrap_err())];
        // With its mount usable, Q loads items, a folder and the default preset's notice, and shows ① ② ③ rows; the
        //   attached spelling that is not a reference is a ② row too.
        let mut usable = agent("claude", J, &["library/Q.yaml"]);
        usable.default_preset = true;
        usable.unparsed = unparsed.clone();
        let shown = run(&lib, &usable);
        assert_eq!(
            problems(&shown.problems),
            [
                row("library/x.yaml", "yaml-syntax"),
                row("library/gone.md", NOT_FOUND),
                row(raw, ITEM_PATH_INVALID),
                row("library/a+library/b", SKILL_NAME_CONFLICT),
            ],
            "the rows of a usable mount"
        );
        assert_eq!(instructions(&shown), ["library/ok.md"]);
        assert_eq!(skill_names(&shown), ["s", "s"]);
        assert_eq!(shown.folders.len(), 1);
        assert_eq!(shown.notices.len(), 1, "the default preset told missing");
        // With no mount registered, every library preset is one ④ row for its first name, skipped; the built-ins
        //   alone resolve.
        let mut stale = agent("claude", J, &["library/Q.yaml", "library/P.yaml"]);
        stale.mounts = MountStates::new(&Mounts::default(), false);
        let resolution = run(&lib, &stale);
        assert_eq!(resolution.problems, [block_four("library", NOT_REGISTERED)]);
        assert_eq!(
            (resolution.skipped().len(), resolution.blocked()),
            (1, None)
        );
        let mut only_builtin = agent("claude", J, &[]);
        only_builtin.default_preset = true;
        only_builtin.mounts = MountStates::new(&Mounts::default(), false);
        assert!(
            run(&lib, &only_builtin).problems.is_empty(),
            "no library item reached"
        );
    }

    /// One rule for a registered mount (ADR-0387): a stat that says missing or not a folder is absent whatever the first scan
    /// did; a failed first scan or an unreadable stat is unreadable; no stat and a good scan is `Ok`.
    #[test]
    fn the_root_state_rule_tells_absent_from_unreadable() {
        let failed: Result<(), String> = Err("scan failed".to_owned());
        let unreadable = FolderStatus::Unreadable("denied".to_owned());
        for (joined, stat, state) in [
            (Ok(()), Some(FolderStatus::Ok), RootState::Ok),
            (Ok(()), None, RootState::Ok),
            (
                Ok(()),
                Some(FolderStatus::Missing),
                RootState::Absent("missing".to_owned()),
            ),
            (
                failed.clone(),
                Some(FolderStatus::NotADirectory),
                RootState::Absent("not a folder".to_owned()),
            ),
            (
                Ok(()),
                Some(unreadable.clone()),
                RootState::Unreadable("denied".to_owned()),
            ),
            (
                failed.clone(),
                Some(unreadable),
                RootState::Unreadable("scan failed".to_owned()),
            ),
            (
                failed.clone(),
                Some(FolderStatus::Ok),
                RootState::Unreadable("scan failed".to_owned()),
            ),
            (
                failed,
                None,
                RootState::Unreadable("scan failed".to_owned()),
            ),
        ] {
            assert_eq!(
                RootState::of(&joined, stat.as_ref()),
                state,
                "{joined:?} {stat:?}"
            );
        }
    }

    // ADR-0400 decision 19: a library item the built-in default lists is judged by its mount like any other — not found
    //   in a usable mount, one ④ row for a mount that cannot be used.
    #[test]
    fn a_library_item_the_builtin_default_lists_is_judged_by_its_mount() {
        let lib = with_builtin(
            library(&[]),
            &[(
                "presets/default.yaml",
                "kind: preset\nversion: 1\ninstructions:\n  - library/x.md\n",
            )],
        );
        let mut target = agent("claude", J, &[]);
        target.default_preset = true;
        let resolution = run(&lib, &target);
        assert_eq!(
            resolution.problems,
            [BlockReason::Missing {
                item: "library/x.md".to_owned(),
                via: via(&["built-in/presets/default.yaml"]),
                reason: reason(NOT_FOUND, json!({ "path": "library/x.md" }), Some(4)),
            }]
        );
        target.mounts = states(Some(RootState::Absent("missing".to_owned())), None, false);
        let resolution = run(&lib, &target);
        assert_eq!(resolution.problems, [block_four("library", "missing")]);
        assert_eq!(resolution.blocked(), None);
    }

    // TRD S25 §1-3 8: the block is the problem list less the skipped rows — the same rows whoever launches, ordered ②
    //   ③ ④ (block ④ per mount — a_mount_that_cannot_be_used_is_one_block_four_row_naming_it_and_other_mounts_expand).
    //   ADR-0387: the ① rows are skipped, an unreadable folder blocks; the two parts are exactly the problems.
    #[test]
    fn the_block_is_the_problem_list_less_the_skipped_rows_ordered_by_kind() {
        let (first, second) = (absolute("z-gone"), absolute("a-gone"));
        let lib = library(&[
            (
                "P.yaml",
                &preset(&format!(
                    "instructions:\n  - library/x.yaml\nskills:\n  - library/a\n  - library/b\nfolders:\n  - '{first}'\n  - '{second}'\n"
                )),
            ),
            ("x.yaml", "kind: preset\nversion: [\n"),
            ("a/SKILL.md", &skill("s", "1")),
            ("b/SKILL.md", &skill("s", "2")),
        ]);
        let mut resolution = run(&lib, &agent("claude", J, &["library/P.yaml"]));
        let (first, second) = (normalized(&first), normalized(&second));
        resolution.attach_folder_status(&HashMap::from([
            (path_key(&first), FolderStatus::Missing),
            (
                path_key(&second),
                FolderStatus::Unreadable("denied".to_owned()),
            ),
        ]));
        let blocked = resolution.blocked().expect("blocked");
        assert_eq!(
            problems(&blocked.reasons),
            [
                row("library/x.yaml", "yaml-syntax"),
                row(
                    &format!("folder:{}", second.to_string_lossy()),
                    FOLDER_UNREADABLE
                ),
                row("library/a+library/b", SKILL_NAME_CONFLICT),
            ],
            "by kind, expansion order kept within a kind"
        );
        assert_eq!(
            problems(&resolution.skipped()),
            [row(
                &format!("folder:{}", first.to_string_lossy()),
                FOLDER_NOT_FOUND
            )],
            "the absent folder is skipped"
        );
        let mut rows = blocked.reasons.clone();
        rows.extend(resolution.skipped());
        rows.sort();
        let mut found = resolution.problems.clone();
        found.sort();
        assert_eq!(
            rows, found,
            "the two parts are every problem row and nothing else"
        );
        assert_eq!(run(&lib, &agent("claude", J, &[])).blocked(), None);

        // Only skipped rows: nothing blocks.
        let only_missing = library(&[("M.yaml", &preset("instructions:\n  - library/gone.md\n"))]);
        let skipped = run(
            &only_missing,
            &agent("claude", J, &["library/M.yaml", "library/absent.yaml"]),
        );
        assert_eq!(skipped.blocked(), None);
        assert_eq!(skipped.skipped(), skipped.problems);
        assert_eq!(skipped.problems.len(), 2);
    }

    // ── review round 1 ───────────────────────────────────────────────────────────────────────────────────

    // U5 (a) with a repeated path: s1 is first reached tagged for claude, then again as common — a codex agent loads
    //   s1 and s2, so the preset on its own shows their conflict too.
    #[test]
    fn alone_a_skill_listed_again_keeps_every_backend_it_is_listed_for() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("presets:\n  - library/A.yaml\n  - library/B.yaml\n"),
            ),
            (
                "A.yaml",
                &preset("skills:\n  - {path: library/s1, harness: claude}\n"),
            ),
            (
                "B.yaml",
                &preset("skills:\n  - library/s1\n  - {path: library/s2, harness: codex}\n"),
            ),
            ("s1/SKILL.md", &skill("dup", "1")),
            ("s2/SKILL.md", &skill("dup", "2")),
        ]);
        let codex = run(&lib, &agent("codex", J, &["library/P.yaml"]));
        assert_eq!(
            problems(&codex.problems),
            [row("library/s1+library/s2", SKILL_NAME_CONFLICT)]
        );
        let shown = run(&lib, &alone("library/P.yaml"));
        assert_eq!(
            problems(&shown.problems),
            [row("library/s1+library/s2", SKILL_NAME_CONFLICT)]
        );
        assert_eq!(
            shown.skills[0].2,
            via(&["library/P.yaml", "library/A.yaml"]),
            "first place kept"
        );
    }

    #[test]
    fn the_same_path_in_two_lists_is_judged_in_each() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("instructions:\n  - library/a.md\nskills:\n  - library/a.md\n"),
            ),
            ("a.md", "a"),
        ]);
        let resolution = run(&lib, &agent("claude", J, &["library/P.yaml"]));
        assert_eq!(instructions(&resolution), ["library/a.md"]);
        assert_eq!(
            problems(&resolution.problems),
            [row("library/a.md", WRONG_KIND)]
        );
    }

    #[test]
    fn an_attached_spelling_that_is_not_a_reference_is_a_broken_row_with_its_text_escaped() {
        let lib = library(&[]);
        let raw = "../x\u{1b}.yaml".to_owned();
        let why = AssetRef::parse(&raw).unwrap_err();
        let mut target = agent("claude", J, &[]);
        target.unparsed = vec![(raw.clone(), why.clone())];
        let resolution = run(&lib, &target);
        assert_eq!(
            resolution.problems,
            [BlockReason::Broken {
                item: raw,
                via: Vec::new(),
                reason: reason(
                    ITEM_PATH_INVALID,
                    json!({ "path": "../x\\u{1b}.yaml", "why": why.to_string() }),
                    None
                ),
            }]
        );
        assert!(resolution.blocked().is_some());
    }

    #[test]
    fn a_fake_third_backend_drives_the_omitted_notice_the_name_check_and_the_folder_block() {
        let blocked = absolute("blocked");
        let lib = library(&[
            (
                "P.yaml",
                &preset(&format!(
                    "instructions:\n  - library/a.md\nskills:\n  - library/bad-one\n  - {{path: library/s, harness: gamma}}\nfolders:\n  - '{blocked}'\n"
                )),
            ),
            ("a.md", "a"),
            ("bad-one/SKILL.md", &skill("bad-one", "d")),
            ("s/SKILL.md", &skill("s", "d")),
        ]);
        let terminal = run(&lib, &agent("gamma", T, &["library/P.yaml"]));
        assert_eq!(
            terminal.notices,
            [reason(
                "gamma-omitted",
                json!({
                    "instructions": ["library/a.md"],
                    "skills": ["bad-one", "s"],
                    "skill_paths": ["library/bad-one", "library/s"]
                }),
                None
            )]
        );
        assert!(terminal.instructions.is_empty() && terminal.skills.is_empty());
        let shown = normalized(&blocked).to_string_lossy().into_owned();
        let json_mode = run(&lib, &agent("gamma", J, &["library/P.yaml"]));
        assert_eq!(
            problems(&json_mode.problems),
            [
                row("library/bad-one", SKILL_NAME_INVALID),
                row(&format!("folder:{shown}"), FOLDER_PATH_CLI_UNSAFE),
            ]
        );
        assert_eq!(
            problems(&terminal.problems),
            [row(&format!("folder:{shown}"), FOLDER_PATH_CLI_UNSAFE)]
        );
        assert!(json_mode.notices.is_empty());
        assert!(run(&lib, &alone("library/P.yaml")).problems.is_empty());
    }

    // ── hooks (ADR-0420) ─────────────────────────────────────────────────────────────────────────────────────────

    const HOOK: &str = r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "x"}]}]}}"#;

    fn hook_paths(resolution: &Resolution) -> Vec<&str> {
        resolution
            .hooks
            .iter()
            .map(|hook| hook.path.as_str())
            .collect()
    }

    /// Hooks load in expansion order — nested presets first, then the preset's common entries, then those tagged for
    /// the agent's backend — each once; a missing one is a `not-found` row, a misshapen one a `hook-shape-invalid` row,
    /// an item of another kind `wrong-kind`.
    #[test]
    fn hooks_load_in_expansion_order_once_with_tags_and_their_problems() {
        let lib = library(&[
            (
                "P.yaml",
                &preset(
                    "presets:\n  - library/N.yaml\nhooks:\n  - {path: library/h2, harness: gamma}\n  - library/h1\n  - library/h4\n  - {path: library/h3, harness: codex}\n  - library/bad\n  - library/gone\n  - library/a.md\n",
                ),
            ),
            ("N.yaml", &preset("hooks:\n  - library/h4\n")),
            ("h1/hooks.json", HOOK),
            ("h2/hooks.json", HOOK),
            ("h3/hooks.json", HOOK),
            ("h4/hooks.json", HOOK),
            ("bad/hooks.json", r#"{"hooks": {"Stop": [1]}}"#),
            ("a.md", "a"),
        ]);
        let resolution = run(&lib, &agent("gamma", J, &["library/P.yaml"]));
        assert_eq!(
            hook_paths(&resolution),
            ["library/h4", "library/h1", "library/h2"]
        );
        let h4 = &resolution.hooks[0];
        assert_eq!(h4.dir, lib.root.join("h4"));
        assert_eq!(h4.via, via(&["library/P.yaml", "library/N.yaml"]));
        assert_eq!(
            Value::Object(h4.definition.clone()),
            json!({"Stop": [{"hooks": [{"type": "command", "command": "x"}]}]})
        );
        assert_eq!(
            problems(&resolution.problems),
            [
                row("library/bad", "hook-shape-invalid"),
                row("library/gone", NOT_FOUND),
                row("library/a.md", WRONG_KIND),
            ]
        );
        assert!(resolution.notices.is_empty(), "{:?}", resolution.notices);

        // One preset on its own takes every tag.
        let shown = run(&lib, &alone("library/P.yaml"));
        assert_eq!(
            hook_paths(&shown),
            ["library/h4", "library/h1", "library/h2", "library/h3"]
        );
    }

    /// A harness that loads hooks in both modes (the codex stand-in) carries them with no notice; a mode that loads no
    /// hooks (the fake's terminal mode) carries none and names each in its backend's `hooks_omitted` notice.
    #[test]
    fn hooks_in_a_mode_that_loads_them_are_carried_and_a_mode_without_hooks_names_them() {
        let lib = library(&[
            (
                "P.yaml",
                &preset("hooks:\n  - library/h1\n  - library/h2\n"),
            ),
            ("h1/hooks.json", HOOK),
            ("h2/hooks.json", HOOK),
        ]);
        for mode in [T, J] {
            let resolution = run(&lib, &agent("codex", mode, &["library/P.yaml"]));
            assert_eq!(
                hook_paths(&resolution),
                ["library/h1", "library/h2"],
                "{mode:?}"
            );
            assert!(resolution.problems.is_empty(), "{mode:?}");
            assert!(resolution.notices.is_empty(), "{mode:?}");
        }
        let resolution = run(&lib, &agent("gamma", T, &["library/P.yaml"]));
        assert!(resolution.hooks.is_empty());
        assert!(resolution.problems.is_empty());
        assert_eq!(
            resolution.notices,
            [reason(
                "gamma-hooks-omitted",
                json!({ "hooks": ["library/h1", "library/h2"] }),
                None
            )]
        );
    }

    /// A hook whose definition uses the placeholder and whose folder path holds a `$` that does not end a component is a
    /// `hook-path-unsafe` row at its entry's line — for an agent whose mode loads hooks and for one preset alone; a `$`
    /// ending a component passes, and so does any folder of a hook without the placeholder. A mode that loads no hooks
    /// names the hook in its omission notice instead (nothing is rewritten for it).
    #[test]
    fn a_hook_folder_the_placeholder_rewrite_would_refuse_blocks_on_its_entry() {
        const USES: &str = r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "node \"${CLAUDE_PLUGIN_ROOT}/x.js\""}]}]}}"#;
        let lib = library(&[
            (
                "P.yaml",
                &preset(
                    "hooks:\n  - library/te$am/h1\n  - library/team$/h2\n  - library/te$am/h3\n",
                ),
            ),
            ("te$am/h1/hooks.json", USES),
            ("team$/h2/hooks.json", USES),
            ("te$am/h3/hooks.json", HOOK),
        ]);
        let unsafe_row = Reason {
            code: "hook-path-unsafe".to_owned(),
            args: json!({ "hook": "library/te$am/h1", "path": "/lib/te$am/h1" }),
            line: Some(4),
        };
        for target in [
            agent("gamma", J, &["library/P.yaml"]),
            alone("library/P.yaml"),
        ] {
            let resolution = run(&lib, &target);
            assert_eq!(
                hook_paths(&resolution),
                ["library/team$/h2", "library/te$am/h3"]
            );
            let [BlockReason::Broken {
                item,
                via: chain,
                reason,
            }] = &resolution.problems[..]
            else {
                panic!("{:?}", resolution.problems);
            };
            assert_eq!(
                (item.as_str(), chain, reason),
                ("library/te$am/h1", &via(&["library/P.yaml"]), &unsafe_row)
            );
        }

        let omitted = run(&lib, &agent("gamma", T, &["library/P.yaml"]));
        assert!(omitted.problems.is_empty(), "{:?}", omitted.problems);
        assert!(omitted.hooks.is_empty());
    }

    /// A mode that loads no hooks while its backend names no omission notice blocks on each hook — never a silent drop.
    #[test]
    fn a_mode_that_loads_no_hooks_and_names_no_notice_blocks_on_each_hook() {
        let mut lib = library(&[
            ("P.yaml", &preset("hooks:\n  - library/h1\n")),
            ("h1/hooks.json", HOOK),
        ]);
        let mut gamma = Scripted::new("gamma");
        gamma.hooks_omitted = None;
        lib.backends = Registry::builtin_like_and(vec![gamma]);
        let resolution = run(&lib, &agent("gamma", T, &["library/P.yaml"]));
        assert!(resolution.hooks.is_empty());
        assert_eq!(
            problems(&resolution.problems),
            [row("library/h1", HOOKS_NOT_LOADED)]
        );
        assert!(resolution.notices.is_empty(), "{:?}", resolution.notices);
    }
}

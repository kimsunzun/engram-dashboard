//! Launch materials — the library service as the agent manager's `LaunchKitSource`: the launch check, the materials
//! a launch gets, and their removal; also the folder stat `agent.setWorkspace` asks outside any launch (one read
//! budget — ADR-0360 decision 4).
//!
//! ## Rules (invariants)
//!
//! - **The working folder comes first**: a folder that is missing or is not a folder refuses the launch of every kind of
//!   agent (a program and a harness without settings included), beside whatever else the check finds; the harness's own
//!   folder rule is not asked about it. One that did not answer, or could not be read, does not refuse. Its stat spends
//!   the advisory allowance, so a folder that hangs takes nothing from the folder entries; only for one that answered
//!   `missing` does the look at the share it is on spend the required budget.
//! - **One launch, one scope**: every check, the prepare and the working-folder call of one launch share one
//!   [`LaunchScope`] — one IO context (one required budget, one advisory allowance, one answer set) and the working
//!   folder the last check decided.
//! - **The check** (TRD S25 step-7 §3-8 `check_in`): each mount the profile's library items reach is stat'ed once per
//!   launch before anything in it is read (the attached presets' mounts in one batch, then each wave of mounts their
//!   references reach), and only a mount that stats `Ok` is read; the library files the profile reaches are read
//!   fresh with the store, each in its mount's folder (the overlay — local by assumption); two brief read-lock takes —
//!   the mounts and the gate's numbers before the overlay read, then `resolve` over the overlay, then the catalog
//!   (ADR-0324 decision 5). A mount that exists but cannot be read is block ④ naming it: the launch is refused with the
//!   rows found so far — no folder-entry IO, no command-line check (ADR-0400 decision 19). No folder IO runs under the
//!   library lock. The required phase
//!   (folder-entry stats, listings and reads) runs alone; the advisory phase after it (the working-folder
//!   canonicalize, the backend's own skill roots, root canonicals) runs only when nothing blocks, on its own
//!   allowance; an advisory answer that is missing is never substituted (an unknown root is left out, an unknown
//!   working folder is the profile's own spelling).
//! - **Skips** (ADR-0387): what is absent is left out and the launch runs — a `missing` row (a library item not
//!   found, a folder entry not there), and every library item reached in a mount that is not registered or not there
//!   (its folder untouched), told as one notice per mount (ADR-0400 decision 19). Each skip is named in the plan's
//!   notices and, where the instruction channel allows it, in
//!   a launch note appended to the merged instructions (named, else counted, else none — measured with the text, so
//!   it never blocks). What exists but cannot be read or is broken still blocks.
//! - **The overlay is merged late, never removes**: the items read are handed to a short-lived merge job (the
//!   service's take-once hand-off), so the check never waits on the write lock.
//! - **The stamp** records the SHA-256 of every material source the plan uses; `prepare` re-reads exactly those with
//!   no library lock — gone or changed bytes are `Stale`, a folder read with no answer is `Failed`.
//! - **The volatile layout**: one launch's materials live in `<launch_root>\<id>-<epoch>\` — the merged instructions
//!   file [`INSTRUCTIONS_FILE`] written by `prepare`, and whatever the backend's materialize adds inside it.
//! - **Removal is best effort and bounded** ([`sweep_launch_dir`] · `release`): a depth-first walk that never follows
//!   a link — every link is detached (any depth), so a library skill folder a link points at survives — then files and
//!   folders are removed; what cannot be removed is logged and left (the boot sweep is the backstop). No wait, no
//!   retry, no lock, no panic.
// ADR-0324
// ADR-0334
// ADR-0336
// ADR-0341
// ADR-0353
// ADR-0355
// ADR-0360
// ADR-0387
// ADR-0400
// ADR-0583
// TRD S25 step-7 §3-8 · §4 · §6

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::backend::hooks::HookRef;
use engram_dashboard_agent::backend::settings_check::{
    CommandLine, ConfigOrigin, FolderLoadKind, FolderLoadSet, NativePlaces, RefusalSubject,
    UnsureWhy,
};
use engram_dashboard_agent::backend::{CallCtx, HarnessCallError, SettingsView};
use engram_dashboard_agent::launch::{
    backend_word, escape_controls, working_folder_row, BlockReason, LaunchBlocked, LaunchFs,
    LaunchKit, LaunchKitSource, LaunchPlan, LaunchScope, NoopLaunchKits, Notice, PrepareError,
    RawSetting, Reason, SkillRef, SourceRef, StdLaunchFs, AGENT_HARNESS_UNAVAILABLE,
    FOLDER_ITEM_PREFIX, FOLDER_LISTING_PARTIAL, FOLDER_LISTING_SKIPPED,
    LIBRARY_UNAVAILABLE_SKIPPED, MISSING_ITEM_SKIPPED, WORKING_FOLDER_ITEM_PREFIX,
};
use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat, AgentProfile};
use engram_dashboard_agent::types::AgentId;
use engram_dashboard_base::sync::lock;
use engram_dashboard_platform::fs::{path_key, unlink_dir, PathKey};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::backends::SettingsAnswer;
use crate::catalog::{key, Item, ItemContent, ScanItem};
use crate::folder::{slash_path, FolderListing, FolderStatus, LaunchIo, Need};
use crate::format::YamlFrontMatter;
use crate::gate::Tags;
use crate::gate::NOT_FOUND;
use crate::mounts::{admits_inside, Mount, MountName, Mounts};
use crate::path::{AssetRef, LibPath, WellKnown};
use crate::resolve::{
    self, folder_item, CatalogLookup, ItemView, Looked, Lookup, MountStates, Resolution, RootState,
    TagRule, Target,
};

use crate::{
    extra_args, output_format, LibraryService, Want, LIBRARY_READ_CAP, LISTING_UNANSWERED,
};

/// The code of a library file a launch check reached but could not read (`args` = `{path, why}`) — problem ②: the
/// launch never runs on what an earlier read held.
// Added in step-7 P9 where the TRD was silent — TRD S25 step-7 B8 · B38.
pub const LIBRARY_READ_FAILED: &str = "library-read-failed";

/// The `PrepareError::Failed` prefix of a folder file `prepare` could not get an answer for — a slow read is not a
/// changed source (`Stale`).
pub const FOLDER_TIMEOUT: &str = "folder-timeout";

/// The merged instructions file in a launch's volatile folder.
// TRD S25 step-7 B14
pub const INSTRUCTIONS_FILE: &str = "instructions.md";

/// The one merge of a launch's instructions — the built-in priming first (when given), then each source in order.
/// Each part is its text without a leading BOM and without trailing line breaks; a source part starts with the line
/// `<!-- <source path> -->`; parts are joined by one blank line and the result ends with one line break. No part =
/// the empty string. The launch check measures this text and `prepare` writes it, so the two cannot differ.
// The fixture `tests/fixtures/shipped-priming-launch-texts.json` pins this text, `with_note` and `count_note` for a
//   priming-only launch (plugin-host checks it on the built-in codex terminal line) — regenerate it on a change.
pub fn merge_instructions(priming: Option<&str>, sources: &[(&str, &str)]) -> String {
    let body = |text: &str| {
        text.trim_start_matches('\u{feff}')
            .trim_end_matches(['\r', '\n'])
            .to_owned()
    };
    let parts: Vec<String> = priming
        .map(body)
        .into_iter()
        .chain(
            sources
                .iter()
                .map(|(path, text)| format!("<!-- {path} -->\n{}", body(text))),
        )
        .collect();
    let mut merged = parts.join("\n\n");
    if !merged.is_empty() {
        merged.push('\n');
    }
    merged
}

/// `merged` (the text of [`merge_instructions`]) with the launch note `note` as its last part — after one blank line,
/// ending with one line break.
pub(crate) fn with_note(merged: &str, note: &str) -> String {
    if merged.is_empty() {
        format!("{note}\n")
    } else {
        format!("{merged}\n{note}\n")
    }
}

/// What a launch that runs leaves out: the library items of each absent mount (with why), and every other skipped row
/// — a `not-found` library item or a `folder-not-found` folder entry.
// ADR-0374
// ADR-0387
// ADR-0400 decision 19
struct Skips {
    /// Per absent mount, in first-reach order: (mount, message, its items in expansion order).
    mounts: Vec<(String, String, Vec<String>)>,
    rows: Vec<SkipRow>,
}

struct SkipRow {
    item: String,
    via: Vec<String>,
    line: Option<u32>,
}

impl Skips {
    /// The skip set of `resolution`: the `not-found` rows of a mount it found absent fold into that mount's one notice.
    fn of(resolution: &Resolution) -> Skips {
        let mut mounts: Vec<(String, String, Vec<String>)> = resolution
            .absent_mounts
            .iter()
            .map(|(mount, message)| (mount.clone(), message.clone(), Vec::new()))
            .collect();
        let mut rows = Vec::new();
        for problem in resolution.skipped() {
            let BlockReason::Missing { item, via, reason } = problem else {
                continue;
            };
            let first = item.split('/').next().unwrap_or_default();
            let absent = mounts
                .iter_mut()
                .find(|(mount, _, _)| path_key(Path::new(mount)) == path_key(Path::new(first)));
            match absent {
                Some((_, _, items)) if reason.code == NOT_FOUND => items.push(item),
                _ => rows.push(SkipRow {
                    item,
                    via,
                    line: reason.line,
                }),
            }
        }
        Skips { mounts, rows }
    }

    fn count(&self) -> usize {
        self.rows.len()
            + self
                .mounts
                .iter()
                .map(|(_, _, items)| items.len())
                .sum::<usize>()
    }

    /// The reply notices: one per absent mount first, then one per row.
    fn notices(&self) -> Vec<Notice> {
        let root = self.mounts.iter().map(|(mount, message, items)| {
            notice(
                LIBRARY_UNAVAILABLE_SKIPPED,
                json!({ "mount": mount, "message": message, "items": items }),
            )
        });
        let rows = self.rows.iter().map(|row| Reason {
            code: MISSING_ITEM_SKIPPED.to_owned(),
            args: json!({ "item": row.item, "via": row.via }),
            line: row.line,
        });
        root.chain(rows).collect()
    }

    /// The launch note that names every item; `None` = nothing was skipped.
    fn named_note(&self) -> Option<String> {
        if self.count() == 0 {
            return None;
        }
        let mut lines = Vec::new();
        if !self.rows.is_empty() {
            lines.push(
                "Engram launch note: these items your presets reference were not found and were left out of this \
                 launch:"
                    .to_owned(),
            );
            for row in &self.rows {
                let at = match row.via.last() {
                    Some(preset) => format!("listed in {}", escape_controls(preset)),
                    None => "attached to this agent".to_owned(),
                };
                lines.push(match row.item.strip_prefix(FOLDER_ITEM_PREFIX) {
                    Some(path) => format!(
                        "- folder {} (not found or not a folder; {at})",
                        escape_controls(path)
                    ),
                    None => format!("- {} ({at})", escape_controls(&row.item)),
                });
            }
        }
        for (mount, message, items) in &self.mounts {
            let items: Vec<String> = items.iter().map(|item| escape_controls(item)).collect();
            let sentence = format!(
                "The library mount {} could not be used ({}), so these library items were left out: {}",
                escape_controls(mount),
                escape_controls(message),
                items.join(", ")
            );
            lines.push(match lines.is_empty() {
                true => format!("Engram launch note: {sentence}"),
                false => sentence,
            });
        }
        Some(lines.join("\n"))
    }

    /// The launch note that only counts ([`count_note`]); `None` = nothing was skipped.
    fn count_note(&self) -> Option<String> {
        (self.count() > 0).then(|| count_note(self.count()))
    }
}

/// The launch note that only counts `n` skipped items — one fixed ASCII sentence, no name.
pub(crate) fn count_note(n: usize) -> String {
    match n {
        1 => "Engram launch note: 1 item your presets reference was not found and was left out of this launch."
            .to_owned(),
        n => format!(
            "Engram launch note: {n} items your presets reference were not found and were left out of this launch."
        ),
    }
}

/// The lowercase hex SHA-256 of `bytes` — the stamp of a source, the instructions hash and a preset's `rev`.
// ADR-0336
// TRD S25 step-7 B7 · B9
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The volatile folder of launch `(id, epoch)`.
pub(crate) fn volatile_dir(launch_root: &Path, id: AgentId, epoch: u32) -> PathBuf {
    launch_root.join(format!("{id}-{epoch}"))
}

/// One launch's state, held in its [`LaunchScope`].
struct Launch {
    io: Arc<LaunchIo>,
    /// The working folder the last check of this launch decided: (`profile.cwd` as it was given, the folder decided).
    cwd: Mutex<Option<(PathBuf, PathBuf)>>,
    /// A dry check (`agent.launchBlocks`): its library store calls are bounded by `io`'s budget too, and it hands off
    /// no catalog merge — a fresh observation touches its items, and the `library-changed` that rings would refetch the
    /// check that caused it.
    // ADR-0360 decision 4
    // ADR-0426
    dry: bool,
}

/// The library files one check read fresh (step 3), by catalog key of the path asked.
#[derive(Default)]
struct Overlay {
    /// The mounts the files were read in.
    mounts: Mounts,
    seen: HashMap<PathKey, Seen>,
    /// Every item the reads made — the late merge's positive observations.
    items: Vec<Item>,
    /// The bytes behind each item read, by the path key of the item's disk path (a skill: its folder).
    files: HashMap<PathKey, FileRead>,
}

/// The stat of each mount a launch reached, by name key — taken once per launch, before anything in it is read.
#[derive(Default)]
struct MountStats(HashMap<PathKey, (MountName, FolderStatus)>);

impl MountStats {
    /// `Some(true)` = `mount` stat'ed `Ok`; `Some(false)` = stat'ed, not `Ok`; `None` = not stat'ed yet.
    fn status(&self, mount: &Mount) -> Option<bool> {
        self.0
            .get(&mount.name.key())
            .map(|(_, status)| *status == FolderStatus::Ok)
    }

    /// The mount states a launch resolves under: each mount stat'ed judged by its stat alone ([`RootState::of`] — a
    /// launch reads the files fresh, so no first-scan answer decides), an absent one's items as ① rows
    /// ([`MountStates::absent_items`]).
    // ADR-0387
    // ADR-0400 decision 19
    fn states(&self, mounts: &Mounts) -> MountStates {
        let mut states = MountStates::new(mounts, true);
        for (name, status) in self.0.values() {
            states.set(name, RootState::of(&Ok(()), Some(status)));
        }
        states
    }
}

/// What one library path asked by the overlay turned out to be.
enum Seen {
    /// `Overlay::items[i]`.
    Item(usize),
    /// No library item at that path — gone, not admitted by the scan's name rule, at or below a link inside the
    /// library, or not a file kind the library holds.
    Absent,
    /// Its read failed, with why.
    Failed(String),
}

/// One file a check read.
struct FileRead {
    file: PathBuf,
    sha256: String,
    /// The text (not UTF-8 → U+FFFD).
    text: String,
}

/// The overlay first, then the catalog for anything the overlay did not ask.
struct OverlayLookup<'a> {
    overlay: &'a Overlay,
    catalog: CatalogLookup<'a>,
}

impl Lookup for OverlayLookup<'_> {
    fn item(&self, r: &AssetRef) -> Looked<'_> {
        let AssetRef::Library(path) = r;
        match self.overlay.seen.get(&key(path)) {
            Some(Seen::Item(i)) => {
                let item = &self.overlay.items[*i];
                Looked::Present(ItemView {
                    kind: &item.kind,
                    content: &item.content,
                    file: self.overlay.mounts.disk_path(&item.path),
                })
            }
            Some(Seen::Absent) => Looked::Missing,
            Some(Seen::Failed(why)) => Looked::Unreadable(Reason {
                code: LIBRARY_READ_FAILED.to_owned(),
                args: json!({ "path": path.as_str(), "why": why }),
                line: None,
            }),
            None => self.catalog.item(r),
        }
    }
}

/// A folder entry the required phase listed and the port read.
struct Listed {
    folder: PathBuf,
    /// [`crate::resolve::ResolvedFolder::instructions_at`].
    instructions_at: usize,
    set: FolderLoadSet,
    /// The texts the port's reads got, by folder-relative path.
    texts: HashMap<PathBuf, String>,
}

/// The reader handed to the port for one folder (folder-relative paths, joined to the folder and keyed by the
/// absolute path on the launch's budget). A read that got no answer about the file is remembered — whatever the port
/// files it as, the caller decides what it means for the folder.
pub(crate) struct FolderReads<'a> {
    svc: &'a LibraryService,
    io: &'a LaunchIo,
    root: &'a Path,
    need: Need,
    /// Every read that got no answer, with its reason ([`FolderReads::unanswered_in`]).
    unanswered: RefCell<Vec<(PathBuf, String)>>,
    texts: RefCell<HashMap<PathBuf, String>>,
}

impl<'a> FolderReads<'a> {
    pub(crate) fn new(
        svc: &'a LibraryService,
        io: &'a LaunchIo,
        root: &'a Path,
        need: Need,
    ) -> Self {
        FolderReads {
            svc,
            io,
            root,
            need,
            unanswered: RefCell::new(Vec::new()),
            texts: RefCell::new(HashMap::new()),
        }
    }

    /// The reason of the first read without an answer whose file `set` names (a load, an unsure or malformed entry, a
    ///   skill name, an omitted or carried load). A read the answer does not name gives no reason to give the folder up:
    ///   a view that is handed the whole folder before its call (a plugin harness's, ADR-0438) has every listed file
    ///   read, and one unrelated file without an answer must not cost the folder. A view that reads only what it needs
    ///   names every file whose read failed (`UnsureWhy::Unreadable`), so for it nothing changes.
    // ADR-0438
    pub(crate) fn unanswered_in(&self, set: &FolderLoadSet) -> Option<String> {
        let named = |path: &Path| {
            set.loads
                .iter()
                .chain(&set.omitted)
                .chain(&set.carried)
                .any(|load| load.path == path)
                || set.unsure.iter().any(|unsure| unsure.path == path)
                || set.malformed.iter().any(|bad| bad.path == path)
                || set.skill_names.iter().any(|skill| skill.path == path)
        };
        self.unanswered
            .borrow()
            .iter()
            .find(|(path, _)| named(path))
            .map(|(_, why)| why.clone())
    }

    pub(crate) fn read(&self, rel: &Path) -> io::Result<String> {
        let read = self
            .svc
            .io
            .read_one(self.io, &self.root.join(rel), self.need, false);
        match &read {
            Ok(text) => {
                self.texts
                    .borrow_mut()
                    .insert(rel.to_path_buf(), text.clone());
            }
            // `read_one`: no answer about the file (timeout, not checked, a failed worker) is `TimedOut`.
            Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                self.unanswered
                    .borrow_mut()
                    .push((rel.to_path_buf(), e.to_string()));
            }
            Err(_) => {}
        }
        read
    }
}

/// What `prepare` re-reads and compares (`LaunchPlan::stamp`, opaque to everyone else), and the launch note it writes.
#[derive(Serialize, Deserialize)]
struct Stamp {
    files: Vec<StampEntry>,
    /// The launch note the check measured as the last part of the merged instructions; `None` = no note.
    // ADR-0387
    #[serde(default)]
    note: Option<String>,
    /// The command-line refusal code that dropped a note the launch would have carried (both forms refused, the
    /// text without one fits) — `prepare` logs it once.
    #[serde(default)]
    dropped_note: Option<String>,
    /// The priming's file, one of `files` — `prepare` merges its re-read text first; `None` = no priming.
    // ADR-0520 decision 2
    #[serde(default)]
    priming: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StampEntry {
    file: String,
    sha256: String,
    /// The folder entry the file is in — read through the bounded folder IO; `None` = a library file, read with the
    /// store.
    folder: Option<String>,
}

impl StampEntry {
    fn library(read: &FileRead) -> Self {
        StampEntry {
            file: read.file.to_string_lossy().into_owned(),
            sha256: read.sha256.clone(),
            folder: None,
        }
    }
}

impl LaunchKitSource for LibraryService {
    fn check(&self, profile: &AgentProfile) -> Result<LaunchPlan, LaunchBlocked> {
        // ADR-0441: no activation, so no budget of its own — the call cap.
        self.check_in(&self.begin_launch(), profile, &CallCtx::capped())
    }

    fn prepare(
        &self,
        plan: LaunchPlan,
        id: AgentId,
        epoch: u32,
    ) -> Result<LaunchKit, PrepareError> {
        self.prepare_in(&self.begin_launch(), plan, id, epoch)
    }

    fn release(&self, id: AgentId, epoch: u32) {
        release_dir(&self.values.launch_root, id, epoch);
    }

    // ADR-0520 decision 6
    fn default_preset_present(&self) -> bool {
        LibraryService::default_preset_present(self)
    }

    fn begin_launch(&self) -> LaunchScope {
        LaunchScope::new(Arc::new(self.new_launch()))
    }

    fn check_in(
        &self,
        scope: &LaunchScope,
        profile: &AgentProfile,
        ctx: &CallCtx,
    ) -> Result<LaunchPlan, LaunchBlocked> {
        self.launch_check(&self.launch_of(scope), profile, ctx)
    }

    fn prepare_in(
        &self,
        scope: &LaunchScope,
        plan: LaunchPlan,
        id: AgentId,
        epoch: u32,
    ) -> Result<LaunchKit, PrepareError> {
        let Some(stamp) = plan.stamp.as_deref() else {
            return NoopLaunchKits.prepare(plan, id, epoch);
        };
        let launch = self.launch_of(scope);
        let dir = volatile_dir(&self.values.launch_root, id, epoch);
        fs::create_dir_all(&dir).map_err(|e| {
            PrepareError::Failed(format!("could not create the volatile folder {dir:?}: {e}"))
        })?;
        let stamp: Stamp = serde_json::from_str(stamp)
            .map_err(|e| PrepareError::Failed(format!("the plan's stamp does not read: {e}")))?;
        // ADR-0387: the reply notice and the log still name the skip; only the agent is not told.
        if let Some(code) = &stamp.dropped_note {
            tracing::warn!(
                agent = %id,
                epoch,
                code = %code,
                "launch note dropped; command line cannot carry it"
            );
        }
        let mut texts = HashMap::new();
        for entry in &stamp.files {
            let (sha256, text) = self.reread(&launch.io, entry)?;
            if sha256 != entry.sha256 {
                return Err(PrepareError::Stale(format!(
                    "changed since the check: {}",
                    entry.file
                )));
            }
            texts.insert(path_key(Path::new(&entry.file)), text);
        }
        let sources = plan
            .instructions
            .iter()
            .map(|source| {
                texts
                    .get(&path_key(&source.file))
                    .map(|text| (source.path.as_str(), text.as_str()))
                    .ok_or_else(|| {
                        PrepareError::Failed(format!(
                            "the check did not read the instruction source {:?}",
                            source.file
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let priming = match &stamp.priming {
            Some(file) => Some(
                texts
                    .get(&path_key(Path::new(file)))
                    .map(String::as_str)
                    .ok_or_else(|| {
                        PrepareError::Failed(format!("the check did not read the priming {file:?}"))
                    })?,
            ),
            None => None,
        };
        let parts = priming.is_some() || !sources.is_empty() || stamp.note.is_some();
        let (instructions_file, instructions_hash) = if parts {
            let merged = merge_instructions(priming, &sources);
            let merged = match &stamp.note {
                Some(note) => with_note(&merged, note),
                None => merged,
            };
            let file = dir.join(INSTRUCTIONS_FILE);
            fs::write(&file, &merged)
                .map_err(|e| PrepareError::Failed(format!("could not write {file:?}: {e}")))?;
            (Some(file), Some(sha256_hex(merged.as_bytes())))
        } else {
            (None, None)
        };
        Ok(LaunchKit {
            skills: plan.skills.clone(),
            plan,
            volatile_dir: Some(dir),
            instructions_file,
            instructions_hash,
            last_applied_instructions_hash: None,
        })
    }

    fn working_folder(&self, scope: &LaunchScope, cwd: &Path) -> PathBuf {
        let launch = self.launch_of(scope);
        let decided = lock(&launch.cwd).clone();
        match decided {
            Some((asked, decided)) if asked == cwd => decided,
            _ => self
                .canonical_cwd(&launch.io, cwd)
                .unwrap_or_else(|| cwd.to_path_buf()),
        }
    }

    // ADR-0360: a folder read outside a launch gets the 5 s read budget (decision 4) — a dead share answers `timeout`.
    // ADR-0386
    fn stat_folder(&self, folder: &Path) -> Result<(), String> {
        self.stat_words(&self.io.begin_read(), folder)
    }
}

/// The launch check's view of one harness: its settings answers within the check's one [`CallCtx`]. The first question the
///   harness cannot answer is kept, and every later one answers `None` — no step builds on a missing answer, and the check
///   fails closed with that reason ([`harness_unavailable_row`]) before it can pass.
// ADR-0441
struct Asked<'a> {
    view: &'a dyn SettingsView,
    ctx: &'a CallCtx,
    failed: RefCell<Option<HarnessCallError>>,
}

impl Asked<'_> {
    fn answer<T>(
        &self,
        question: impl FnOnce(&dyn SettingsView, &CallCtx) -> Result<T, HarnessCallError>,
    ) -> Option<T> {
        if self.failed.borrow().is_some() {
            return None;
        }
        match question(self.view, self.ctx) {
            Ok(answer) => Some(answer),
            Err(why) => {
                *self.failed.borrow_mut() = Some(why);
                None
            }
        }
    }
}

/// The ② row of a harness that could not answer the launch check — `agent harness unavailable: <reason>` (fail closed).
// ADR-0441
fn harness_unavailable_row(word: &str, why: &str) -> BlockReason {
    BlockReason::Broken {
        item: word.to_owned(),
        via: Vec::new(),
        reason: crate::backends::harness_unavailable_reason(word, why),
    }
}

/// The block of a launch check refused with `reasons`: `launch_only` = `found_here` and every row the check met only by
/// asking at that moment — a library file it could not read, a harness that did not answer. The roster summary asks for
/// itself and may find nothing, so without them the refusal would leave no mark. ★Every exit of the check that refuses goes
/// through here.★
// ADR-0582
fn launch_block(
    reasons: Vec<BlockReason>,
    found_here: impl IntoIterator<Item = BlockReason>,
) -> LaunchBlocked {
    let mut launch_only: Vec<BlockReason> = found_here.into_iter().collect();
    launch_only.extend(
        reasons
            .iter()
            .filter(|row| {
                matches!(row, BlockReason::Broken { reason, .. }
                    if [LIBRARY_READ_FAILED, AGENT_HARNESS_UNAVAILABLE].contains(&reason.code.as_str()))
            })
            .cloned(),
    );
    LaunchBlocked {
        reasons,
        launch_only,
    }
}

impl LibraryService {
    /// The launch check of `profile` outside any launch (`agent.launchBlocks`): the same check on a read computation's
    /// budget, prepares nothing.
    // ADR-0360 decision 4: a folder read outside a launch gets the read budget, not the launch's 60 s.
    pub(crate) fn dry_check(&self, profile: &AgentProfile) -> Result<LaunchPlan, LaunchBlocked> {
        let launch = Launch {
            io: self.io.begin_read(),
            cwd: Mutex::new(None),
            dry: true,
        };
        // ADR-0441: outside any activation — each harness question answers within the call cap.
        self.launch_check(&launch, profile, &CallCtx::capped())
    }

    fn new_launch(&self) -> Launch {
        Launch {
            io: self.io.begin_launch(),
            cwd: Mutex::new(None),
            dry: false,
        }
    }

    /// The launch a scope holds. A scope this service did not open is a caller bug: logged (and asserted in a debug
    /// build); a release build goes on with a fresh launch.
    fn launch_of(&self, scope: &LaunchScope) -> Arc<Launch> {
        scope.get::<Launch>().unwrap_or_else(|| {
            tracing::warn!("unknown LaunchScope; using a new LaunchIo");
            debug_assert!(false, "a launch scope this library did not open");
            Arc::new(self.new_launch())
        })
    }

    /// The launch check of `profile` on `launch` (module rules; TRD S25 step-7 §3-8 steps 1–9). Every harness question it
    /// asks answers within `ctx` — the activation's launch budget (ADR-0441).
    fn launch_check(
        &self,
        launch: &Launch,
        profile: &AgentProfile,
        ctx: &CallCtx,
    ) -> Result<LaunchPlan, LaunchBlocked> {
        let gone = self.missing_working_folder(&launch.io, &profile.cwd);
        // The answer for an agent that takes no preset.
        let without_presets = || match &gone {
            None => NoopLaunchKits.check(profile),
            Some(row) => Err(launch_block(vec![row.clone()], [row.clone()])),
        };
        // ADR-0441: a program is resolved by its kind — it takes no preset and never asks the harness registry.
        if matches!(profile.command, AgentLaunch::Program { .. }) {
            return without_presets();
        }
        let backends = &*self.values.backends;
        let word = backend_word(&profile.command);
        // ADR-0441: a harness that cannot answer fails the check closed with its reason — never read as a harness without
        //   settings (which would launch with no presets).
        // B13: a backend with no settings check takes no preset.
        let check = match backends.for_word(&word, ctx) {
            SettingsAnswer::Ready(check) => check,
            SettingsAnswer::Unknown => return without_presets(),
            SettingsAnswer::Unavailable(why) => {
                let mut rows = vec![harness_unavailable_row(&word, &why)];
                rows.extend(gone.clone());
                return Err(launch_block(rows, gone));
            }
        };
        let check = Asked {
            view: &*check,
            ctx,
            failed: RefCell::new(None),
        };
        let Some(want) = self.want_of(profile) else {
            return without_presets();
        };
        let mode = output_format(&profile.command);
        let codes = check
            .answer(|view, ctx| view.notice_codes(mode, ctx))
            .unwrap_or_default();
        let io = &*launch.io;

        // ADR-0324 decision 5: the numbers are noted in the read lock that reads the mounts the overlay reads in.
        let (noted, mounts) = self
            .gate
            .with_read(|state| (self.gate.numbers(), state.mounts.clone()));
        let mut stats = MountStats::default();
        let bound = launch.dry.then_some(io);
        let overlay = self.read_overlay(io, &mounts, &want, &mut stats, bound, ctx);
        let target = Target {
            backend: want.backend,
            mode: want.mode,
            default_preset: want.default_preset,
            presets: want.presets,
            unparsed: want.unparsed,
            mounts: stats.states(&mounts),
        };
        // ADR-0441: the read lock only takes what the resolution reads; its registry questions and harness calls run after.
        let prepared = self.gate.with_read(|state| {
            let lookup = OverlayLookup {
                overlay: &overlay,
                catalog: CatalogLookup {
                    catalog: &state.catalog,
                    mounts: &state.mounts,
                },
            };
            resolve::Prepared::take(target, &lookup)
        });
        let mut resolution = prepared.resolve(backends, ctx);
        self.keep_rechecked(&resolution);
        resolution.problems.extend(gone.clone());
        // ADR-0366
        // B26: the merge needs nothing the later steps find, so it is handed off as soon as the overlay is complete.
        // ADR-0582: before every refusal that follows the overlay read — the mark of a broken file found here comes from the catalog.
        if !overlay.items.is_empty() && !launch.dry {
            self.hand_off_merge(noted, overlay.items.clone());
        }
        // ADR-0361
        // ADR-0387 · ADR-0400 decision 19: a launch's ④ rows are mounts that exist but cannot be read (an absent
        //   mount's items are skipped rows). User decision 2026-11-12: a launch reaching one runs no folder-entry IO
        //   and no command-line judgment.
        // ADR-0583: `AgentManager::note_refused` relies on it — it keeps an older refusal's rows beside such a row, as not looked at.
        if resolution
            .problems
            .iter()
            .any(|problem| matches!(problem, BlockReason::LibraryUnavailable { .. }))
        {
            if let Some(blocked) = resolution.blocked() {
                return Err(launch_block(blocked.reasons, gone));
            }
        }
        self.mark_links(&mounts, &mut resolution, bound);

        let (listed, mut notices, unlisted) = self.folder_phase(io, &check, mode, &mut resolution);

        // B30: a launch already blocked runs no further advisory IO; its working folder is the profile's own spelling. Skipped
        //   rows do not block (ADR-0387).
        let canonical = if resolution.blocked().is_none() {
            self.canonical_cwd(io, &profile.cwd)
        } else {
            None
        };
        if let (Some(code), Some(cwd)) = (codes.same_name, &canonical) {
            let names = self.same_names(
                io,
                &check,
                mode,
                profile,
                cwd,
                &mounts,
                &resolution,
                &listed,
            );
            notices.extend(
                names
                    .into_iter()
                    .map(|(name, paths)| notice(code, json!({ "name": name, "paths": paths }))),
            );
        }
        let cwd = canonical.unwrap_or_else(|| profile.cwd.clone());

        let mut sources: Vec<(SourceRef, String)> = resolution
            .instructions
            .iter()
            .map(|(path, file)| {
                let text = overlay.read_of(file).map(|read| read.text.clone());
                let source = SourceRef {
                    path: path.clone(),
                    file: file.clone(),
                };
                (source, text.unwrap_or_default())
            })
            .collect();
        let mut stamp: Vec<StampEntry> = overlay
            .seen
            .values()
            .filter_map(|seen| match seen {
                Seen::Item(i) => Some(&overlay.items[*i]),
                Seen::Absent | Seen::Failed(_) => None,
            })
            .filter(|item| {
                matches!(
                    item.content,
                    ItemContent::Preset { .. } | ItemContent::Settings { .. }
                )
            })
            .filter_map(|item| {
                let file = overlay.mounts.disk_path(&item.path)?;
                overlay.read_of(&file)
            })
            .chain(
                resolution
                    .instructions
                    .iter()
                    .map(|(_, file)| file)
                    .chain(&resolution.priming)
                    .filter_map(|file| overlay.read_of(file)),
            )
            .chain(
                resolution
                    .skills
                    .iter()
                    .filter_map(|(_, dir, _)| overlay.read_of(dir)),
            )
            // ADR-0420: a hook's `hooks.json`, read as a skill's `SKILL.md` is.
            .chain(
                resolution
                    .hooks
                    .iter()
                    .filter_map(|hook| overlay.read_of(&hook.dir)),
            )
            .map(StampEntry::library)
            .collect();
        let mut extra_skill_roots = Vec::new();
        // Parent TRD S25 §1-5: a folder's instruction file goes right after its preset's own instruction lines. The
        //   folders come in expansion order, so each insert lands after those of earlier folders at the same place.
        let mut inserted = 0;
        for Listed {
            folder,
            instructions_at,
            set,
            texts,
        } in &listed
        {
            for row in &set.carried {
                let file = folder.join(&row.path);
                match row.kind {
                    FolderLoadKind::Instructions => {
                        // The port carries an instruction file only after reading it.
                        let text = texts.get(&row.path).cloned().unwrap_or_default();
                        stamp.push(StampEntry {
                            file: file.to_string_lossy().into_owned(),
                            sha256: sha256_hex(text.as_bytes()),
                            folder: Some(folder.to_string_lossy().into_owned()),
                        });
                        let source = SourceRef {
                            path: folder_item(folder),
                            file,
                        };
                        sources.insert(instructions_at + inserted, (source, text));
                        inserted += 1;
                    }
                    FolderLoadKind::SkillRoot => extra_skill_roots.push(file),
                    FolderLoadKind::Rule
                    | FolderLoadKind::Skill
                    | FolderLoadKind::Agent
                    | FolderLoadKind::Command => {}
                }
            }
            if let (Some(code), false) = (codes.folder_omitted, set.omitted.is_empty()) {
                let items: Vec<String> = set
                    .omitted
                    .iter()
                    .map(|row| slash_path(&row.path))
                    .collect();
                let args = json!({ "folder": folder.to_string_lossy(), "items": items });
                notices.push(notice(code, args));
            }
        }

        // ADR-0420: each argument's origin is pushed beside it, so the two lists cannot drift.
        let (mut config_args, mut config_origins) = (Vec::new(), Vec::new());
        for settings in &resolution.raw_settings {
            // A refusal is the settings asset's ② row already: its verdict ran this call on the same value.
            let Some(Ok(args)) =
                check.answer(|view, ctx| view.command_line_args(&settings.value, ctx))
            else {
                continue;
            };
            let origin = ConfigOrigin {
                source: settings.asset.spelling(),
                line: settings.line,
            };
            config_origins.extend(std::iter::repeat_n(origin, args.len()));
            config_args.extend(args);
        }
        // ADR-0520 decision 2: the priming is the overlay's read of this launch, so an edit applies at the next launch.
        let priming = resolution
            .priming
            .as_deref()
            .map(|file| overlay.read_of(file).map_or("", |read| read.text.as_str()));
        let pairs: Vec<(&str, &str)> = sources
            .iter()
            .map(|(source, text)| (source.path.as_str(), text.as_str()))
            .collect();
        let merged = merge_instructions(priming, &pairs);
        let extra = extra_args(&profile.command);
        // ADR-0420: empty for a mode that loads no hooks — resolve named them in the `hooks_omitted` notice instead.
        let hooks: Vec<HookRef> = resolution
            .hooks
            .iter()
            .map(|hook| HookRef {
                path: hook.path.clone(),
                dir: hook.dir.clone(),
                definition: hook.definition.clone(),
            })
            .collect();
        let fits = |text: &str| {
            check.answer(|view, ctx| {
                view.command_line_fits(
                    &CommandLine {
                        mode,
                        cwd: &cwd,
                        extra_args: &extra,
                        config_args: &config_args,
                        config_origins: &config_origins,
                        hooks: &hooks,
                        instructions: (!text.is_empty()).then_some(text),
                    },
                    ctx,
                )
            })
        };
        let skips = Skips::of(&resolution);
        // ADR-0387: the note is the merged text's last part, measured with it, so it never turns a skip into a block:
        //   the named form, else the count form, else none. It never opens a replacing channel by itself — with no
        //   instruction text of Engram's own (blank as codex reads it), a backend whose instructions replace the
        //   user's own (ADR-0215) gets none.
        let appends = check
            .answer(|view, ctx| view.instructions_append(mode, ctx))
            .unwrap_or(false);
        let forms = if merged.trim().is_empty() && !appends {
            Vec::new()
        } else {
            [skips.named_note(), skips.count_note()]
                .into_iter()
                .flatten()
                .collect()
        };
        // ADR-0420: only the notices of the call whose result is kept join the plan.
        let (mut note, mut refused, mut line_notices) = (None, None, Vec::new());
        for form in forms {
            match fits(&with_note(&merged, &form)) {
                Some(Ok(found)) => {
                    note = Some(form);
                    line_notices = found;
                    break;
                }
                Some(Err(reason)) => {
                    refused.get_or_insert(reason.code);
                }
                // The harness did not answer — the check fails closed below.
                None => break,
            }
        }
        let mut dropped_note = None;
        // The rows of the command line and the harness's folder rule, which a resolution of the presets does not check.
        let mut launch_only = Vec::new();
        if note.is_none() {
            // ADR-0361
            match fits(&merged) {
                Some(Err(reason)) => launch_only.push(refusal_row(&resolution, &word, reason)),
                Some(Ok(found)) => {
                    dropped_note = refused;
                    line_notices = found;
                }
                None => {}
            }
        }
        // ADR-0353: the backend's translation applies the same rule to the folder the spawn gets.
        // ADR-0361
        // ADR-0583: a folder that is not there has its own row, and nothing to judge.
        if gone.is_none() {
            if let Some(Some(reason)) =
                check.answer(|view, ctx| view.working_folder_blocks(&cwd, mode, ctx))
            {
                launch_only.push(BlockReason::Broken {
                    item: format!("{WORKING_FOLDER_ITEM_PREFIX}{}", cwd.to_string_lossy()),
                    via: Vec::new(),
                    reason,
                });
            }
        }
        *lock(&launch.cwd) = Some((profile.cwd.clone(), cwd));
        // ADR-0441: a settings question the harness did not answer fails the check closed with its reason.
        //   One row per check: the resolution may have recorded it already.
        if let Some(why) = check.failed.take() {
            let recorded = resolution.problems.iter().any(|problem| {
                matches!(problem, BlockReason::Broken { reason, .. } if reason.code == AGENT_HARNESS_UNAVAILABLE)
            });
            if !recorded {
                resolution
                    .problems
                    .push(harness_unavailable_row(&word, why.reason()));
            }
        }

        resolution.problems.extend(launch_only.iter().cloned());
        if let Some(blocked) = resolution.blocked() {
            return Err(launch_block(
                blocked.reasons,
                launch_only.into_iter().chain(unlisted).chain(gone),
            ));
        }
        // ADR-0387: skip notices first, then the resolution's, then the folder and same-name notices.
        notices.splice(0..0, skips.notices().into_iter().chain(resolution.notices));
        // ADR-0420: then the command line's own.
        notices.extend(line_notices);
        // ADR-0387: a folder entry that is not there is left out of the plan; a folder with no status stays.
        let skipped_folders: Vec<String> = skips
            .rows
            .iter()
            .filter(|row| row.item.starts_with(FOLDER_ITEM_PREFIX))
            .map(|row| row.item.clone())
            .collect();
        let stamp = serde_json::to_string(&Stamp {
            files: stamp,
            note,
            dropped_note,
            priming: resolution
                .priming
                .as_ref()
                .map(|file| file.to_string_lossy().into_owned()),
        })
        .expect("a stamp of strings serializes");
        Ok(LaunchPlan {
            backend: word,
            instructions: sources.into_iter().map(|(source, _)| source).collect(),
            skills: resolution
                .skills
                .into_iter()
                .map(|(name, dir, _)| SkillRef { name, dir })
                .collect(),
            raw_settings: resolution
                .raw_settings
                .into_iter()
                .map(|settings| RawSetting {
                    preset: settings
                        .via
                        .last()
                        .cloned()
                        .unwrap_or_else(|| settings.asset.spelling()),
                    source: settings.asset.spelling(),
                    line: settings.line,
                    value: settings.value,
                })
                .collect(),
            hooks,
            include_priming: resolution.priming.is_some(),
            notices,
            real: true,
            folders: resolution
                .folders
                .into_iter()
                .filter(|folder| !skipped_folders.contains(&folder_item(&folder.path)))
                .map(|folder| folder.path)
                .collect(),
            extra_skill_roots,
            stamp: Some(stamp),
        })
    }

    /// Step 3's library half: every library preset `want` reaches and every library file those presets list, read
    /// fresh with the store through the partial scan a refresh of that path runs — so a path is admitted exactly as
    /// the scan admits it (names, links, kinds) and each read draws its number first. References are followed by the
    /// resolution's tag rule ([`TagRule::refs`]): an entry only another backend's tag lists is neither read nor its
    /// mount stat'ed. A path is read only once its mount stats `Ok` in `stats`: the mounts not stat'ed yet are stat'ed
    /// in one batch per wave (first the attached presets', then those their references reach), and nothing in a mount
    /// that does not stat `Ok`, or in no registered mount, is read — resolution judges its items by the mount
    /// ([`MountStats::states`]).
    // ADR-0365
    // ADR-0400 decision 19
    /// `bound` = each library read on that budget ([`LibraryService::overlay_read`]).
    fn read_overlay(
        &self,
        io: &LaunchIo,
        mounts: &Mounts,
        want: &Want,
        stats: &mut MountStats,
        bound: Option<&LaunchIo>,
        ctx: &CallCtx,
    ) -> Overlay {
        let mut overlay = Overlay {
            mounts: mounts.clone(),
            ..Overlay::default()
        };
        let rule = TagRule::of(&*self.values.backends, want.backend.as_deref(), want.mode);
        let mut todo: Vec<LibPath> = want
            .presets
            .iter()
            .map(|preset| {
                let AssetRef::Library(path) = preset;
                path.clone()
            })
            .collect();
        if want.default_preset {
            todo.push(WellKnown::DefaultPreset.path());
        }
        loop {
            let mut waiting: Vec<LibPath> = Vec::new();
            while let Some(path) = todo.pop() {
                if overlay.seen.contains_key(&key(&path)) {
                    continue;
                }
                match mounts.locate(&path).map(|(mount, _)| stats.status(mount)) {
                    // Resolution looks nothing up there: a mount not registered, or one that cannot be used.
                    None | Some(Some(false)) => continue,
                    Some(None) => {
                        waiting.push(path);
                        continue;
                    }
                    Some(Some(true)) => {}
                }
                let seen = self.overlay_read(&path, &mut overlay, bound, ctx);
                if let Seen::Item(i) = &seen {
                    if let ItemContent::Preset { doc, .. } = &overlay.items[*i].content {
                        todo.extend(rule.refs(doc).into_iter().cloned());
                    }
                }
                overlay.seen.insert(key(&path), seen);
            }
            if waiting.is_empty() {
                return overlay;
            }
            let wave: Vec<Mount> = waiting
                .iter()
                .filter_map(|path| mounts.locate(path).map(|(mount, _)| mount.clone()))
                .collect();
            self.stat_wave(io, &wave, stats);
            todo = waiting;
        }
    }

    /// Stats the folders of `wave` (each mount once) as required asks on `io`, in one batch, into `stats`.
    // ADR-0360
    fn stat_wave(&self, io: &LaunchIo, wave: &[Mount], stats: &mut MountStats) {
        let mut seen = std::collections::HashSet::new();
        let wave: Vec<&Mount> = wave
            .iter()
            .filter(|mount| seen.insert(mount.name.key()))
            .collect();
        let wave: Vec<Mount> = wave.into_iter().cloned().collect();
        let statuses = self.stat_mount_list(io, &wave);
        for (mount, status) in wave.into_iter().zip(statuses) {
            stats
                .0
                .insert(mount.name.key(), (mount.name.clone(), status));
        }
    }

    /// One library path read for the overlay in its mount's folder; the items it makes and their bytes go into
    /// `overlay`. A path in no registered mount, or a mount's top, is absent (a mount's top is no item). With `bound`
    /// the walk and its reads run on that budget ([`LibraryService::scan_reading_bounded`]) — one that gives no answer in
    /// time fails the path. A settings item's harness questions answer within `ctx`, the launch's budget (ADR-0441).
    fn overlay_read(
        &self,
        path: &LibPath,
        overlay: &mut Overlay,
        bound: Option<&LaunchIo>,
        ctx: &CallCtx,
    ) -> Seen {
        // The scan never admits such a name, so the catalog never holds it either.
        if !admits_inside(path) {
            return Seen::Absent;
        }
        let Some((mount, Some(under))) = overlay.mounts.locate(path) else {
            return Seen::Absent;
        };
        let mount = mount.clone();
        let scanned = match bound {
            Some(io) => self.scan_reading_bounded(io, &mount, Some(&under), Some(ctx)),
            None => {
                let bytes = RefCell::new(HashMap::new());
                let read = |file: &Path| {
                    let read = self.store.read(file, LIBRARY_READ_CAP)?;
                    bytes.borrow_mut().insert(path_key(file), read.clone());
                    Ok(read)
                };
                self.build_scan_reading(&mount, Some(&under), &Tags::new(), &read, Some(ctx))
                    .map(|result| (result, bytes.into_inner()))
                    .map_err(|e| e.to_string())
            }
        };
        let (result, bytes) = match scanned {
            Ok(scanned) => scanned,
            Err(why) => return Seen::Failed(why),
        };
        let mut found = None;
        for entry in result.entries {
            let ScanItem::Fresh(item) = entry else {
                continue;
            };
            let Some(disk) = overlay.mounts.disk_path(&item.path) else {
                continue;
            };
            let file = match &item.content {
                ItemContent::Skill { file_name, .. } | ItemContent::Hook { file_name, .. } => {
                    disk.join(file_name)
                }
                _ => disk.clone(),
            };
            if let Some(read) = bytes.get(&path_key(&file)) {
                let text = String::from_utf8_lossy(read).into_owned();
                let read = FileRead {
                    file,
                    sha256: sha256_hex(read),
                    text,
                };
                overlay.files.insert(path_key(&disk), read);
            }
            if key(&item.path) == key(path) {
                found = Some(overlay.items.len());
            }
            overlay.items.push(item);
        }
        match (found, result.errors.first()) {
            (Some(i), _) => Seen::Item(i),
            (None, None) => Seen::Absent,
            (None, Some((_, why))) => Seen::Failed(why.clone()),
        }
    }

    /// Step 5 — the required phase: the folder entries' stats, then (when the backend needs them at launch) their
    /// listings and the port's reads of their files. A folder that is missing or not a folder is a ① row (skipped); one
    /// that cannot be read, whose listing fails for another reason than a missing folder, or one of whose reads gets no
    /// answer is a ② `folder-unreadable` row; a listing that finds the folder gone is a ① row (skipped).
    /// A file below a listed folder that the port could not read for another reason is named in that folder's
    /// `folder-listing-skipped` notice. Answers the folders listed, their listing notices and the ② rows of the listings and
    /// reads that failed — a resolution only stats the folders, so it does not find those.
    // ADR-0387
    // ADR-0582
    fn folder_phase(
        &self,
        io: &LaunchIo,
        check: &Asked<'_>,
        mode: AgentOutputFormat,
        resolution: &mut Resolution,
    ) -> (Vec<Listed>, Vec<Notice>, Vec<BlockReason>) {
        let required = |paths: Vec<PathBuf>| -> Vec<(PathBuf, Need)> {
            paths
                .into_iter()
                .map(|path| (path, Need::Required))
                .collect()
        };
        let statuses = self.io.stat_all(io, &required(resolution.folder_paths()));
        resolution.attach_folder_status(&statuses);
        // A harness that does not answer lists nothing — the check fails closed on it at the end.
        if !check
            .answer(|view, ctx| view.folder_listing_at_launch(mode, ctx))
            .unwrap_or(false)
        {
            return (Vec::new(), Vec::new(), Vec::new());
        }
        let healthy: Vec<(PathBuf, usize)> = resolution
            .folders
            .iter()
            .filter(|folder| folder.status == Some(FolderStatus::Ok))
            .map(|folder| (folder.path.clone(), folder.instructions_at))
            .collect();
        let paths = healthy.iter().map(|(folder, _)| folder.clone()).collect();
        let mut listings = self.io.list_all(io, &required(paths));
        let (mut listed, mut notices, mut failed) = (Vec::new(), Vec::new(), HashMap::new());
        for (folder, instructions_at) in healthy {
            let folder_key = path_key(&folder);
            // ADR-0293: `list_all` answers every path it is asked, but a broken answer is an unreadable folder here
            //   (a ② `folder-unreadable` row), never an abort.
            let listing = listings.remove(&folder_key).unwrap_or_else(|| {
                tracing::error!(
                    path = %escape_controls(&folder.to_string_lossy()),
                    "the bounded listing gave no answer for the path it was asked"
                );
                Err(FolderStatus::Unreadable(LISTING_UNANSWERED.to_owned()))
            });
            let listing = match listing {
                Ok(listing) => listing,
                Err(status) => {
                    failed.insert(folder_key, status);
                    continue;
                }
            };
            let reads = FolderReads::new(self, io, &folder, Need::Required);
            let Some(set) = check.answer(|view, ctx| {
                view.folder_load_set(
                    &listing.entries,
                    &|rel| reads.read(rel),
                    &YamlFrontMatter,
                    mode,
                    ctx,
                )
            }) else {
                continue;
            };
            let unanswered = reads.unanswered_in(&set);
            // ADR-0387: a file the port could not read (an answer, not a timeout) is skipped and named.
            let unreadable: Vec<String> = match unanswered {
                Some(_) => Vec::new(),
                None => set
                    .unsure
                    .iter()
                    .filter(|unsure| matches!(unsure.why, UnsureWhy::Unreadable(_)))
                    .map(|unsure| slash_path(&unsure.path))
                    .collect(),
            };
            notices.extend(listing_notices(&folder, &listing, &unreadable));
            match unanswered {
                Some(why) => {
                    failed.insert(folder_key, FolderStatus::Unreadable(why));
                }
                None => listed.push(Listed {
                    texts: reads.texts.into_inner(),
                    folder,
                    instructions_at,
                    set,
                }),
            }
        }
        let known = resolution.problems.len();
        resolution.attach_folder_status(&failed);
        let unlisted = resolution.problems[known..]
            .iter()
            .filter(|row| matches!(row, BlockReason::Broken { .. }))
            .cloned()
            .collect();
        (listed, notices, unlisted)
    }

    /// The row that refuses a launch whose working folder is not there ([`working_folder_row`]). `None` = it is there, or its
    /// stat does not say it is absent: no answer in time, an error, a share that is not reachable.
    // ADR-0583
    fn missing_working_folder(&self, io: &LaunchIo, cwd: &Path) -> Option<BlockReason> {
        let stat = |need| {
            self.io
                .stat_all(io, &[(cwd.to_path_buf(), need)])
                .remove(&path_key(cwd))
        };
        let mut status = stat(Need::Advisory)?;
        if status == FolderStatus::Missing {
            // The answer is kept, so the required ask only probes the share the folder is on (`BoundedIo::stat_all`).
            status = stat(Need::Required)?;
        }
        working_folder_row(cwd, &status.why())
    }

    /// The working folder's canonical path on the advisory allowance; `None` (logged only — B29) when it did not
    /// answer or answered an error.
    fn canonical_cwd(&self, io: &LaunchIo, cwd: &Path) -> Option<PathBuf> {
        let answer = self
            .io
            .canonical_all(io, &[(cwd.to_path_buf(), Need::Advisory)])
            .remove(&path_key(cwd));
        match answer {
            Some(Ok(canonical)) => Some(canonical),
            other => {
                tracing::warn!(
                    cwd = %escape_controls(&cwd.to_string_lossy()),
                    "cwd canonicalize unanswered or failed; using profile path: {other:?}"
                );
                None
            }
        }
    }

    /// Step 6 (b) and the same-name comparison of step 7: each skill name found in more than one place, with the
    /// places (canonical skill folders, sorted). The places = the library skills the plan carries, the skills of each
    /// listed folder entry and of each of the backend's own skill roots found from the canonical `cwd` — each root
    /// (each mount's folder too) by its canonical path, asked on the advisory allowance, and each place counted once by
    /// its path key; a root whose canonical path is unknown is left out (logged), never compared by its spelling
    /// (ADR-0355).
    #[allow(clippy::too_many_arguments)]
    fn same_names(
        &self,
        io: &LaunchIo,
        check: &Asked<'_>,
        mode: AgentOutputFormat,
        profile: &AgentProfile,
        cwd: &Path,
        mounts: &Mounts,
        resolution: &Resolution,
        listed: &[Listed],
    ) -> Vec<(String, Vec<String>)> {
        let mut roots: Vec<(PathBuf, Vec<(String, PathBuf)>)> = listed
            .iter()
            .map(|listed| {
                let names = listed
                    .set
                    .skill_names
                    .iter()
                    .map(|skill| (skill.name.clone(), skill_folder(&skill.path)))
                    .collect();
                (listed.folder.clone(), names)
            })
            .collect();
        roots.extend(self.native_roots(io, check, mode, profile, cwd));
        for mount in mounts.iter() {
            let names = resolution
                .skills
                .iter()
                .filter_map(|(name, dir, _)| {
                    let rel = dir.strip_prefix(&mount.folder).ok()?;
                    Some((name.clone(), rel.to_path_buf()))
                })
                .collect();
            roots.push((mount.folder.clone(), names));
        }
        roots.retain(|(_, names)| !names.is_empty());
        let asks: Vec<(PathBuf, Need)> = roots
            .iter()
            .map(|(root, _)| (root.clone(), Need::Advisory))
            .collect();
        let canonicals = self.io.canonical_all(io, &asks);
        // ADR-0355: one place per canonical identity — the path key, so two spellings of one folder are one place.
        let mut places: BTreeMap<String, HashMap<PathKey, PathBuf>> = BTreeMap::new();
        for (at, names) in roots {
            match canonicals.get(&path_key(&at)) {
                Some(Ok(canonical)) => {
                    for (name, rel) in names {
                        // Rebuilt from its components: a `SKILL.md` directly in a root has an empty folder, and
                        //   `join("")` adds a trailing separator that `path_key` keeps.
                        let place: PathBuf = canonical.join(rel).components().collect();
                        places
                            .entry(name)
                            .or_default()
                            .entry(path_key(&place))
                            .or_insert(place);
                    }
                }
                other => tracing::warn!(
                    root = %escape_controls(&at.to_string_lossy()),
                    "skill root canonicalize failed; left out of the same-name skill check: {other:?}"
                ),
            }
        }
        places
            .into_iter()
            .filter(|(_, at)| at.len() > 1)
            .map(|(name, at)| {
                let mut at: Vec<String> = at
                    .values()
                    .map(|path| path.to_string_lossy().into_owned())
                    .collect();
                at.sort();
                (name, at)
            })
            .collect()
    }

    /// The backend's own skill roots found from the canonical `cwd` (advisory): its fixed roots, and its per-folder
    /// roots in `cwd` and each parent up to the project root (the nearest folder holding a project marker; none =
    /// `cwd` only); each root that lists is read through the port's `root_skills`. A root that did not answer, or one
    /// of whose reads did not, is left out (logged — B24). No home folder = none looked at.
    fn native_roots(
        &self,
        io: &LaunchIo,
        check: &Asked<'_>,
        mode: AgentOutputFormat,
        profile: &AgentProfile,
        cwd: &Path,
    ) -> Vec<(PathBuf, Vec<(String, PathBuf)>)> {
        let Some(home) = self.values.home.as_deref() else {
            tracing::warn!("no home path; skipping native_skill_roots");
            return Vec::new();
        };
        let env = |name: &str| {
            profile
                .env
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
                .or_else(|| (self.values.env)(name))
        };
        let places = NativePlaces {
            home,
            cwd,
            env: &env,
            profile_env: &profile.env,
        };
        let Some(native) = check.answer(|view, ctx| view.native_skill_roots(&places, mode, ctx))
        else {
            return Vec::new();
        };
        let ancestors: Vec<&Path> = cwd.ancestors().collect();
        let markers: Vec<(PathBuf, Need)> = ancestors
            .iter()
            .flat_map(|folder| {
                native
                    .project_markers
                    .iter()
                    .map(|marker| (folder.join(marker), Need::Advisory))
            })
            .collect();
        let found = self.io.stat_all(io, &markers);
        let project = ancestors
            .iter()
            .position(|folder| {
                native.project_markers.iter().any(|marker| {
                    matches!(
                        found.get(&path_key(&folder.join(marker))),
                        Some(FolderStatus::Ok | FolderStatus::NotADirectory)
                    )
                })
            })
            .unwrap_or(0);
        let candidates: Vec<PathBuf> = native
            .fixed
            .iter()
            .cloned()
            .chain(
                ancestors[..=project]
                    .iter()
                    .flat_map(|folder| native.per_folder.iter().map(|rel| folder.join(rel))),
            )
            .collect();
        let asks: Vec<(PathBuf, Need)> = candidates
            .iter()
            .map(|root| (root.clone(), Need::Advisory))
            .collect();
        let listings = self.io.list_all(io, &asks);
        let mut roots = Vec::new();
        for root in candidates {
            let listing = match listings.get(&path_key(&root)) {
                Some(Ok(listing)) => listing,
                Some(Err(FolderStatus::Unreadable(why))) => {
                    tracing::warn!(
                        root = %escape_controls(&root.to_string_lossy()),
                        "native skill root listing failed; left out of the same-name skill check: {}",
                        escape_controls(&why)
                    );
                    continue;
                }
                _ => continue,
            };
            let reads = FolderReads::new(self, io, &root, Need::Advisory);
            let Some(set) = check.answer(|view, ctx| {
                view.root_skills(
                    &listing.entries,
                    &|rel| reads.read(rel),
                    &YamlFrontMatter,
                    ctx,
                )
            }) else {
                continue;
            };
            if let Some(why) = reads.unanswered_in(&set) {
                tracing::warn!(
                    root = %escape_controls(&root.to_string_lossy()),
                        "native skill root file read TimedOut; left out of the same-name skill check: {}",
                    escape_controls(&why)
                );
                continue;
            }
            let names = set
                .skill_names
                .into_iter()
                .map(|skill| (skill.name, skill_folder(&skill.path)))
                .collect();
            roots.push((root, names));
        }
        roots
    }

    /// One stamped file read again for `prepare`, as its stamp says: `(SHA-256, text)`. Gone (not found, not a file)
    /// = `Stale`; a folder file with no answer = `Failed` (`FOLDER_TIMEOUT`); any other error = `Failed`.
    fn reread(&self, io: &LaunchIo, entry: &StampEntry) -> Result<(String, String), PrepareError> {
        let file = Path::new(&entry.file);
        let gone = |e: &io::Error| {
            matches!(
                e.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::NotADirectory
                    | io::ErrorKind::IsADirectory
            )
        };
        let stale = |e: io::Error| {
            PrepareError::Stale(format!("gone since the check: {}: {e}", entry.file))
        };
        let failed = |e: io::Error| {
            PrepareError::Failed(format!("could not read {} again: {e}", entry.file))
        };
        match &entry.folder {
            None => match self.store.read(file, LIBRARY_READ_CAP) {
                Ok(bytes) => Ok((
                    sha256_hex(&bytes),
                    String::from_utf8_lossy(&bytes).into_owned(),
                )),
                Err(e) if gone(&e) => Err(stale(e)),
                Err(e) => Err(failed(e)),
            },
            Some(folder) => match self.io.read_one(io, file, Need::Required, true) {
                Ok(text) => Ok((sha256_hex(text.as_bytes()), text)),
                Err(e) if e.kind() == io::ErrorKind::TimedOut => {
                    Err(PrepareError::Failed(format!("{FOLDER_TIMEOUT}: {folder}")))
                }
                Err(e) if gone(&e) => Err(stale(e)),
                Err(e) => Err(failed(e)),
            },
        }
    }
}

impl Overlay {
    /// The read behind the item at disk path `file` (a skill: its folder).
    fn read_of(&self, file: &Path) -> Option<&FileRead> {
        self.files.get(&path_key(file))
    }
}

/// The notices of one folder entry's listing: entries left out — the listing's skips, then `unreadable` (files the port
/// could not read) — and a listing cut at its cap. Neither blocks.
// ADR-0363
// ADR-0387
fn listing_notices(folder: &Path, listing: &FolderListing, unreadable: &[String]) -> Vec<Notice> {
    let folder = folder.to_string_lossy();
    let mut notices = Vec::new();
    let skipped: Vec<&String> = listing.skipped.iter().chain(unreadable).collect();
    if !skipped.is_empty() {
        let args = json!({ "folder": folder, "paths": skipped });
        notices.push(notice(FOLDER_LISTING_SKIPPED, args));
    }
    if listing.truncated {
        notices.push(notice(FOLDER_LISTING_PARTIAL, json!({ "folder": folder })));
    }
    notices
}

/// The ② row of a command-line refusal, carried where [`RefusalSubject::of`] says: on the hook entry it names, on the
/// settings asset it names (at the reason's own line), else on `command-line:<word>`. A named entry the plan does not
/// hold keeps the name with no chain.
// ADR-0420
fn refusal_row(resolution: &Resolution, word: &str, reason: Reason) -> BlockReason {
    let (item, via) = match RefusalSubject::of(&reason) {
        RefusalSubject::Hook(path) => {
            let via = resolution
                .hooks
                .iter()
                .find(|hook| hook.path == path)
                .map(|hook| hook.via.clone());
            (path.to_owned(), via.unwrap_or_default())
        }
        RefusalSubject::Source(path) => {
            let via = resolution
                .raw_settings
                .iter()
                .find(|settings| settings.asset.spelling() == path)
                .map(|settings| settings.via.clone());
            (path.to_owned(), via.unwrap_or_default())
        }
        RefusalSubject::CommandLine => (format!("command-line:{word}"), Vec::new()),
    };
    BlockReason::Broken { item, via, reason }
}

fn notice(code: &str, args: Value) -> Notice {
    Reason {
        code: code.to_owned(),
        args,
        line: None,
    }
}

/// The folder of a `SKILL.md` given relative to its root.
fn skill_folder(skill_md: &Path) -> PathBuf {
    skill_md.parent().map(Path::to_path_buf).unwrap_or_default()
}

/// What one removal walk did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub folders_removed: usize,
    pub links_detached: usize,
    /// What could not be removed, with the error — left in place.
    pub left: Vec<(PathBuf, String)>,
}

/// Removes every launch's volatile folder under `launch_root` (module rules), keeping `launch_root` itself. A missing
/// `launch_root` is an empty report. The daemon calls it at boot, before the service serves any launch.
pub fn sweep_launch_dir(launch_root: &Path) -> SweepReport {
    let mut report = SweepReport::default();
    // The root gets the per-node rule too: a link is never enumerated — its target's entries are not launch folders.
    let entries = match StdLaunchFs.is_link(launch_root) {
        Ok(false) => fs::read_dir(launch_root),
        Ok(true) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the launch root is a link — not swept",
        )),
        Err(e) => Err(e),
    };
    match entries {
        Ok(entries) => {
            for entry in entries {
                match entry {
                    Ok(entry) => remove_tree(&entry.path(), &mut report),
                    Err(e) => report.left.push((launch_root.to_path_buf(), e.to_string())),
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => report.left.push((launch_root.to_path_buf(), e.to_string())),
    }
    log_left("sweep_launch_dir", &report);
    report
}

/// Removes launch `(id, epoch)`'s volatile folder (module rules) — only that one; idempotent.
pub(crate) fn release_dir(launch_root: &Path, id: AgentId, epoch: u32) -> SweepReport {
    let mut report = SweepReport::default();
    remove_tree(&volatile_dir(launch_root, id, epoch), &mut report);
    log_left("release", &report);
    report
}

// Recursion goes as deep as the volatile folder: `prepare` and the backend's materialize write shallow trees, links
//   are detached and never entered, and whatever the agent process left below is walked as deep as it goes.
fn remove_tree(path: &Path, report: &mut SweepReport) {
    match StdLaunchFs.is_link(path) {
        Ok(true) => match unlink_dir(path) {
            Ok(()) => report.links_detached += 1,
            Err(e) => report.left.push((path.to_path_buf(), e.to_string())),
        },
        Ok(false) => {
            let removed = match fs::symlink_metadata(path) {
                Ok(meta) if meta.is_dir() => {
                    match fs::read_dir(path) {
                        Ok(entries) => {
                            for entry in entries {
                                match entry {
                                    Ok(entry) => remove_tree(&entry.path(), report),
                                    Err(e) => report.left.push((path.to_path_buf(), e.to_string())),
                                }
                            }
                        }
                        Err(e) => report.left.push((path.to_path_buf(), e.to_string())),
                    }
                    fs::remove_dir(path).map(|()| report.folders_removed += 1)
                }
                Ok(_) => fs::remove_file(path),
                Err(e) => Err(e),
            };
            if let Err(e) = removed {
                if e.kind() != io::ErrorKind::NotFound {
                    report.left.push((path.to_path_buf(), e.to_string()));
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => report.left.push((path.to_path_buf(), e.to_string())),
    }
}

fn log_left(what: &str, report: &SweepReport) {
    if let Some((path, error)) = report.left.first() {
        tracing::warn!(
            op = what,
            path = %escape_controls(&path.to_string_lossy()),
            count = report.left.len(),
            "entries that failed to delete were left: {}",
            escape_controls(error)
        );
    }
}

#[cfg(test)]
mod tests {
    use engram_dashboard_platform::fs::link_dir;

    use super::*;
    use crate::mounts::MountPath;

    #[test]
    fn merge_instructions_puts_the_priming_first_and_heads_each_source_with_its_path() {
        let merged = merge_instructions(
            Some("\u{feff}priming\r\n\r\n"),
            &[("rules/a.md", "a\n"), ("folder:D:\\r", "\u{feff}b")],
        );
        assert_eq!(
            merged,
            "priming\n\n<!-- rules/a.md -->\na\n\n<!-- folder:D:\\r -->\nb\n"
        );
        assert_eq!(merge_instructions(None, &[]), "");
        assert_eq!(merge_instructions(Some("p"), &[]), "p\n");
        assert_eq!(
            merge_instructions(None, &[("a.md", "a")]),
            "<!-- a.md -->\na\n"
        );
    }

    /// The fixture the texts below are pinned in — read by plugin-host `tests/builtin.rs`, which cannot take this crate
    /// as a dependency (ADR-0439 decision 1), to run the built-in codex terminal command-line check on them.
    const SHIPPED_PRIMING_TEXTS: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/shipped-priming-launch-texts.json"
    );

    /// The instructions texts a priming-only launch hands the command-line check: the shipped priming as
    /// [`merge_instructions`] gives it, then with the count form of the launch note ([`with_note`] · [`count_note`])
    /// for 1 and 10 000 items. The priming's line ends are LF whatever the checkout wrote (the codex priming value turns
    /// CRLF and LF into the same `\n`).
    fn shipped_priming_launch_texts() -> Value {
        let priming = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../defaults/instructions/priming.md"),
        )
        .expect("the shipped priming")
        .replace("\r\n", "\n");
        let merged = merge_instructions(Some(&priming), &[]);
        json!({
            "about": "asset-library launch.rs merge_instructions / with_note / count_note on the shipped defaults/instructions/priming.md (LF line ends): what a priming-only launch hands the command-line check. Pinned by asset-library test shipped_priming_launch_texts_match_the_fixture (regenerate: ENGRAM_REGENERATE_GOLDEN=1 cargo test -p engram-dashboard-asset-library regenerate_shipped_priming_launch_texts -- --ignored); read by plugin-host tests/builtin.rs.",
            "texts": [
                { "id": "merged", "text": merged },
                { "id": "count-note-1", "text": with_note(&merged, &count_note(1)) },
                { "id": "count-note-10000", "text": with_note(&merged, &count_note(10_000)) },
            ],
        })
    }

    #[test]
    fn shipped_priming_launch_texts_match_the_fixture() {
        let pinned: Value =
            serde_json::from_str(&fs::read_to_string(SHIPPED_PRIMING_TEXTS).expect("the fixture"))
                .expect("the fixture parses");
        assert!(
            pinned == shipped_priming_launch_texts(),
            "{SHIPPED_PRIMING_TEXTS} is stale — regenerate it: ENGRAM_REGENERATE_GOLDEN=1 cargo test -p \
             engram-dashboard-asset-library regenerate_shipped_priming_launch_texts -- --ignored"
        );
    }

    /// Writes the fixture of [`shipped_priming_launch_texts`] — only with `ENGRAM_REGENERATE_GOLDEN=1`, so a run that
    /// includes ignored tests does not rewrite it.
    #[test]
    #[ignore]
    fn regenerate_shipped_priming_launch_texts() {
        if std::env::var("ENGRAM_REGENERATE_GOLDEN").as_deref() != Ok("1") {
            eprintln!(
                "skipped: set ENGRAM_REGENERATE_GOLDEN=1 to regenerate {SHIPPED_PRIMING_TEXTS}"
            );
            return;
        }
        let text =
            serde_json::to_string_pretty(&shipped_priming_launch_texts()).expect("serialize");
        fs::write(SHIPPED_PRIMING_TEXTS, format!("{text}\n")).expect("write the fixture");
    }

    #[test]
    fn the_hash_is_the_lowercase_hex_sha256_of_the_bytes() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// A volatile folder with a link at depth 1 and depth 3 into a library skill folder, and plain files.
    fn volatile_with_links(root: &Path) -> (PathBuf, PathBuf) {
        let skill = root.join("lib").join("skills").join("s");
        fs::create_dir_all(&skill).unwrap();
        fs::write(skill.join("SKILL.md"), "skill").unwrap();
        let id = AgentId::from_u128(7);
        let dir = volatile_dir(&root.join("launch"), id, 3);
        let deep = dir.join("engram").join("skills");
        fs::create_dir_all(&deep).unwrap();
        fs::write(dir.join(INSTRUCTIONS_FILE), "merged").unwrap();
        fs::write(deep.join("note.txt"), "x").unwrap();
        link_dir(&skill, &dir.join("one")).unwrap();
        link_dir(&skill, &deep.join("three")).unwrap();
        (dir, skill)
    }

    #[test]
    fn release_detaches_links_at_any_depth_keeps_the_library_skill_and_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let (dir, skill) = volatile_with_links(temp.path());
        let launch_root = temp.path().join("launch");
        let other = volatile_dir(&launch_root, AgentId::from_u128(7), 4);
        fs::create_dir_all(&other).unwrap();

        let report = release_dir(&launch_root, AgentId::from_u128(7), 3);
        assert_eq!(report.links_detached, 2);
        assert_eq!(
            report.folders_removed, 3,
            "the volatile folder, engram, skills"
        );
        assert!(report.left.is_empty(), "{:?}", report.left);
        assert!(!dir.exists());
        assert_eq!(fs::read_to_string(skill.join("SKILL.md")).unwrap(), "skill");
        assert!(other.exists(), "only that launch's folder");

        assert_eq!(
            release_dir(&launch_root, AgentId::from_u128(7), 3),
            SweepReport::default(),
            "a second release finds nothing"
        );
    }

    #[test]
    fn a_launch_root_that_is_a_link_is_reported_and_never_enumerated() {
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        fs::create_dir_all(outside.join("keep")).unwrap();
        fs::write(outside.join("keep").join("file.txt"), "x").unwrap();
        let launch_root = temp.path().join("launch");
        link_dir(&outside, &launch_root).unwrap();

        let report = sweep_launch_dir(&launch_root);
        assert_eq!((report.folders_removed, report.links_detached), (0, 0));
        assert_eq!(
            report.left.iter().map(|(path, _)| path).collect::<Vec<_>>(),
            [&launch_root]
        );
        assert!(outside.join("keep").join("file.txt").exists());
    }

    #[test]
    fn a_release_whose_launch_folder_is_a_link_detaches_it_and_keeps_the_target() {
        let temp = tempfile::tempdir().unwrap();
        let outside = temp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("file.txt"), "x").unwrap();
        let launch_root = temp.path().join("launch");
        fs::create_dir_all(&launch_root).unwrap();
        let id = AgentId::from_u128(9);
        link_dir(&outside, &volatile_dir(&launch_root, id, 1)).unwrap();

        let report = release_dir(&launch_root, id, 1);
        assert_eq!((report.folders_removed, report.links_detached), (0, 1));
        assert!(report.left.is_empty(), "{:?}", report.left);
        assert!(outside.join("file.txt").exists());
        assert!(!volatile_dir(&launch_root, id, 1).exists());
    }

    #[test]
    fn the_sweep_removes_every_volatile_folder_keeps_the_root_and_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let (dir, skill) = volatile_with_links(temp.path());
        let launch_root = temp.path().join("launch");
        let stray = launch_root.join("stray.txt");
        fs::write(&stray, "x").unwrap();

        let report = sweep_launch_dir(&launch_root);
        assert_eq!(report.links_detached, 2);
        assert_eq!(report.folders_removed, 3);
        assert!(report.left.is_empty(), "{:?}", report.left);
        assert!(!dir.exists() && !stray.exists());
        assert!(launch_root.is_dir(), "the launch root stays");
        assert_eq!(fs::read_to_string(skill.join("SKILL.md")).unwrap(), "skill");

        assert_eq!(sweep_launch_dir(&launch_root), SweepReport::default());
        assert_eq!(
            sweep_launch_dir(&temp.path().join("absent")),
            SweepReport::default()
        );
    }

    // ── the launch check: a temp library on the real store, real ports, gate-controlled real folder ops ───────────

    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::sync::{Condvar, PoisonError};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use engram_dashboard_agent::backend::materialize;
    use engram_dashboard_agent::launch::{
        BUILTIN_UNAVAILABLE, CODEX_SAME_NAME_SKILLS, CODEX_TERMINAL_OMITTED,
    };
    use engram_dashboard_agent::profile::{
        AgentLaunch, AttachedPreset, ProfileRegistry, ProfileStore, StoreError, StoredProfiles,
    };
    use engram_dashboard_base::sync::write;

    use crate::backends::fake::{Registry, Scripted};
    use crate::backends::Backends;
    use crate::folder::LIST_CAP;
    use crate::folder::{
        BoundedIo, FolderOps, LaunchWaits, SettledSpawn, Spawn, StdFolderOps, IO_LIMIT, TIMEOUT,
    };
    use crate::store::{ContentTag, FsStore, LibraryStore, ScanListing, TrashBundle};
    use crate::{LibraryValues, MERGE_JOB, PATH_THROUGH_LINK};

    const JSON: AgentOutputFormat = AgentOutputFormat::StreamJson;
    const TERMINAL: AgentOutputFormat = AgentOutputFormat::Terminal;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// Holds every op on a path.
    const EVERY_OP: &str = "*";

    #[derive(Default)]
    struct GatedState {
        /// (op or [`EVERY_OP`], path).
        held: HashSet<(&'static str, PathBuf)>,
        released_all: bool,
        /// Every op as it started.
        calls: Vec<(&'static str, PathBuf)>,
        panics: HashSet<PathBuf>,
        skipped: HashMap<PathBuf, Vec<String>>,
        /// Paths whose stat answers an access error.
        denied: HashSet<PathBuf>,
        /// Files whose read answers an access error.
        unreadable_files: HashSet<PathBuf>,
    }

    type Probe = Box<dyn Fn(&Path) + Send + Sync>;

    /// The real folder ops on the temp folders; a test can hold any path's ops (until it releases them or the world
    /// ends), make a path's op panic, add skipped entries to a listing, and count the ops.
    #[derive(Default)]
    struct Gated {
        state: Mutex<GatedState>,
        moved: Condvar,
        /// Runs as every op starts, with its path.
        probe: Mutex<Option<Probe>>,
    }

    impl Gated {
        fn hold(&self, path: &Path) {
            self.hold_op(EVERY_OP, path);
        }

        fn hold_op(&self, op: &'static str, path: &Path) {
            lock(&self.state).held.insert((op, path.to_path_buf()));
        }

        fn release_op(&self, op: &'static str, path: &Path) {
            lock(&self.state).held.remove(&(op, path.to_path_buf()));
            self.moved.notify_all();
        }

        fn release_all(&self) {
            lock(&self.state).released_all = true;
            self.moved.notify_all();
        }

        fn count(&self, op: &str, path: &Path) -> usize {
            lock(&self.state)
                .calls
                .iter()
                .filter(|(o, p)| *o == op && p == path)
                .count()
        }

        fn ops(&self, op: &str) -> usize {
            lock(&self.state)
                .calls
                .iter()
                .filter(|(o, _)| *o == op)
                .count()
        }

        fn wait_started(&self, op: &str, path: &Path) {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut state = lock(&self.state);
            while !state.calls.iter().any(|(o, p)| *o == op && p == path) {
                let now = Instant::now();
                assert!(now < deadline, "{op} {path:?} never started");
                state = self
                    .moved
                    .wait_timeout(state, deadline - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }

        fn enter(&self, op: &'static str, path: &Path) {
            if let Some(probe) = lock(&self.probe).as_ref() {
                probe(path);
            }
            let mut state = lock(&self.state);
            state.calls.push((op, path.to_path_buf()));
            self.moved.notify_all();
            let held = |state: &GatedState, by: &'static str| {
                state.held.contains(&(by, path.to_path_buf()))
            };
            while (held(&state, op) || held(&state, EVERY_OP)) && !state.released_all {
                state = self
                    .moved
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            let panics = state.panics.contains(path);
            drop(state);
            assert!(!panics, "a folder op panics on purpose");
        }
    }

    impl FolderOps for Gated {
        fn stat(&self, p: &Path) -> FolderStatus {
            self.enter("stat", p);
            if lock(&self.state).denied.contains(p) {
                return FolderStatus::Unreadable("access denied".to_owned());
            }
            StdFolderOps.stat(p)
        }

        fn list(&self, p: &Path, cap: usize) -> Result<FolderListing, FolderStatus> {
            self.enter("list", p);
            let mut listing = StdFolderOps.list(p, cap)?;
            if let Some(skipped) = lock(&self.state).skipped.get(p) {
                listing.skipped = skipped.clone();
            }
            Ok(listing)
        }

        fn canonical(&self, p: &Path) -> io::Result<PathBuf> {
            self.enter("canonical", p);
            StdFolderOps.canonical(p)
        }

        fn identity(&self, p: &Path) -> io::Result<engram_dashboard_platform::fs::FileIdentity> {
            self.enter("identity", p);
            StdFolderOps.identity(p)
        }

        fn read(&self, p: &Path, cap: u64) -> io::Result<String> {
            self.enter("read", p);
            if lock(&self.state).unreadable_files.contains(p) {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            StdFolderOps.read(p, cap)
        }
    }

    /// What the spawner does with the service's merge jobs; folder workers get a thread, or run inline before `spawn`
    /// returns when `settled_io` is set (`SettledSpawn`).
    #[derive(Clone, Copy, PartialEq)]
    enum Merges {
        Run,
        /// Kept until the test runs them.
        Defer,
        /// Refused — the job is dropped unrun.
        Fail,
    }

    type Job = Box<dyn FnOnce() + Send>;

    struct TestSpawn {
        merges: Merges,
        /// Bounded IO workers are settled ([`SettledSpawn`]); else threads.
        settled: bool,
        running: Mutex<Vec<JoinHandle<()>>>,
        /// The bounded IO worker threads.
        workers: Mutex<Vec<JoinHandle<()>>>,
        deferred: Mutex<Vec<Job>>,
    }

    impl Spawn for TestSpawn {
        fn spawn(&self, name: &str, job: Job) -> io::Result<()> {
            let merge = name == MERGE_JOB;
            match (merge, self.merges) {
                (true, Merges::Fail) => {
                    drop(job);
                    return Err(io::Error::other("no threads left"));
                }
                (true, Merges::Defer) => {
                    lock(&self.deferred).push(job);
                    return Ok(());
                }
                (false, _) if self.settled => return SettledSpawn.spawn(name, job),
                _ => {}
            }
            let handle = thread::Builder::new().name(name.to_owned()).spawn(job)?;
            if merge {
                lock(&self.running).push(handle);
            } else {
                lock(&self.workers).push(handle);
            }
            Ok(())
        }
    }

    impl TestSpawn {
        fn merges_done(&self) {
            for handle in std::mem::take(&mut *lock(&self.running)) {
                handle.join().expect("a merge job panicked");
            }
        }

        /// Joins every bounded IO worker started so far.
        fn workers_done(&self) {
            for handle in std::mem::take(&mut *lock(&self.workers)) {
                handle.join().expect("a bounded IO worker panicked");
            }
        }

        fn take_deferred(&self) -> Vec<Job> {
            std::mem::take(&mut *lock(&self.deferred))
        }
    }

    type StoreProbe = Box<dyn Fn(&Path) + Send + Sync>;

    /// The real store, with every file read logged, a probe on every op and a whole-library scan a test can park.
    #[derive(Default)]
    struct LoggedStore {
        reads: Mutex<Vec<PathBuf>>,
        first_links: AtomicUsize,
        /// Files whose read fails.
        denied: Mutex<HashSet<PathBuf>>,
        /// Runs as every scan, link probe and read starts, with its path.
        probe: Mutex<Option<StoreProbe>>,
        /// Runs as a link probe starts, with its mount folder — after `probe`.
        link_probe: Mutex<Option<StoreProbe>>,
        /// (hold whole scans, a whole scan is parked).
        park: Mutex<(bool, bool)>,
        moved: Condvar,
    }

    impl LoggedStore {
        fn hold_whole_scans(&self, hold: bool) {
            lock(&self.park).0 = hold;
            self.moved.notify_all();
        }

        fn wait_parked(&self) {
            let mut park = lock(&self.park);
            while !park.1 {
                park = self
                    .moved
                    .wait(park)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }

        fn read_any(&self, path: &Path) -> bool {
            lock(&self.reads).iter().any(|read| read == path)
        }

        fn probe(&self, path: &Path) {
            if let Some(probe) = lock(&self.probe).as_ref() {
                probe(path);
            }
        }
    }

    impl LibraryStore for LoggedStore {
        fn scan(
            &self,
            root: &Path,
            under: Option<&MountPath>,
            seq: &dyn Fn() -> u64,
        ) -> io::Result<ScanListing> {
            self.probe(root);
            if under.is_none() {
                let mut park = lock(&self.park);
                if park.0 {
                    park.1 = true;
                    self.moved.notify_all();
                    while park.0 {
                        park = self
                            .moved
                            .wait(park)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                    park.1 = false;
                }
            }
            FsStore.scan(root, under, seq)
        }

        fn first_link(&self, root: &Path, rel: &MountPath) -> io::Result<Option<MountPath>> {
            self.probe(root);
            self.first_links.fetch_add(1, Ordering::SeqCst);
            if let Some(probe) = lock(&self.link_probe).as_ref() {
                probe(root);
            }
            FsStore.first_link(root, rel)
        }

        fn read(&self, path: &Path, cap: u64) -> io::Result<Vec<u8>> {
            self.probe(path);
            lock(&self.reads).push(path.to_path_buf());
            if lock(&self.denied).contains(path) {
                return Err(io::Error::other("the file is locked"));
            }
            FsStore.read(path, cap)
        }

        fn tag(&self, path: &Path) -> io::Result<ContentTag> {
            FsStore.tag(path)
        }

        fn write_atomic(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            FsStore.write_atomic(path, bytes)
        }

        fn create_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
            FsStore.create_new(path, bytes)
        }
        fn create_dir(&self, path: &Path) -> io::Result<()> {
            FsStore.create_dir(path)
        }

        fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
            FsStore.rename(from, to)
        }

        fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
            FsStore.copy(from, to)
        }

        fn trash(&self, root: &Path, path: &Path, bundle: &TrashBundle) -> io::Result<PathBuf> {
            FsStore.trash(root, path, bundle)
        }

        fn exists(&self, path: &Path) -> bool {
            FsStore.exists(path)
        }
        fn stat(&self, path: &Path) -> io::Result<crate::store::EntryKind> {
            FsStore.stat(path)
        }
        fn list(
            &self,
            path: &Path,
        ) -> io::Result<Vec<(std::ffi::OsString, crate::store::EntryKind)>> {
            FsStore.list(path)
        }
        fn remove_dir(&self, path: &Path) -> io::Result<()> {
            FsStore.remove_dir(path)
        }
        fn remove_file(&self, path: &Path) -> io::Result<()> {
            FsStore.remove_file(path)
        }
        fn remove_tree(&self, root: &Path, path: &Path) -> io::Result<()> {
            FsStore.remove_tree(root, path)
        }
    }

    struct NoProfiles;

    impl ProfileStore for NoProfiles {
        fn save(&self, _: &StoredProfiles) -> Result<(), StoreError> {
            Ok(())
        }
        fn load(&self) -> StoredProfiles {
            Vec::new().into()
        }
    }

    struct Setup {
        backends: Arc<dyn Backends>,
        waits: LaunchWaits,
        list_cap: usize,
        merges: Merges,
        /// The built-in priming's text; `None` = no built-in folder at all.
        priming: Option<&'static str>,
        /// Whether the library root is set.
        root: bool,
        /// The name `lib\` is mounted under.
        mount: &'static str,
        /// Whether `team\` is mounted too, as `team` (with `root`).
        team: bool,
        /// Whether the bounded IO workers are settled ([`SettledSpawn`]) — for a test that counts folder ops across two
        /// asks of one folder.
        settled_io: bool,
        /// A read computation's budget ([`IO_LIMIT`] in production).
        read_limit: Duration,
        /// The network share a path is on; `None` = production's answer.
        share_root: Option<fn(&Path) -> Option<PathBuf>>,
    }

    impl Default for Setup {
        fn default() -> Self {
            Setup {
                backends: Arc::new(Registry::builtin_like()),
                waits: waits(10_000, 2_000),
                list_cap: LIST_CAP,
                merges: Merges::Run,
                priming: Some("PRIMING"),
                root: true,
                mount: "library",
                team: false,
                settled_io: false,
                read_limit: IO_LIMIT,
                share_root: None,
            }
        }
    }

    fn waits(required_ms: u64, advisory_ms: u64) -> LaunchWaits {
        LaunchWaits {
            required: ms(required_ms),
            advisory: ms(advisory_ms),
        }
    }

    /// A temp folder (canonical spelling) with `lib\` (the root), `work\` (the working folder), `home\` and, unless
    /// the setup says otherwise, `builtin\` (the default preset loads the priming).
    struct World {
        _temp: tempfile::TempDir,
        base: PathBuf,
        ops: Arc<Gated>,
        store: Arc<LoggedStore>,
        spawn: Arc<TestSpawn>,
        svc: Arc<LibraryService>,
    }

    impl World {
        fn new() -> World {
            World::with(Setup::default())
        }

        fn with(setup: Setup) -> World {
            let temp = tempfile::tempdir().unwrap();
            let base = dunce::canonicalize(temp.path()).unwrap();
            for folder in ["lib", "team", "work", "home"] {
                fs::create_dir_all(base.join(folder)).unwrap();
            }
            if let Some(priming) = setup.priming {
                put(&base, "builtin/instructions/priming.md", priming);
                put(
                    &base,
                    "builtin/presets/default.yaml",
                    "kind: preset\nversion: 1\ninstructions:\n  - built-in/instructions/priming.md\n",
                );
            }
            let ops = Arc::new(Gated::default());
            let store = Arc::new(LoggedStore::default());
            let spawn = Arc::new(TestSpawn {
                merges: setup.merges,
                settled: setup.settled_io,
                running: Mutex::default(),
                workers: Mutex::default(),
                deferred: Mutex::default(),
            });
            let values = LibraryValues {
                registry: Arc::new(ProfileRegistry::new(Arc::new(NoProfiles))),
                backends: setup.backends,
                config: match setup.root {
                    true => crate::config::LibraryConfig::mounted(
                        &base.join("state"),
                        [(setup.mount, "lib", true), ("team", "team", setup.team)]
                            .into_iter()
                            .filter(|(_, _, mounted)| *mounted)
                            .map(|(name, folder, _)| crate::config::MountSetting {
                                name: crate::mounts::MountName::parse(name).unwrap(),
                                place: crate::config::MountPlace::Explicit(base.join(folder)),
                            })
                            .collect(),
                    ),
                    false => crate::config::LibraryConfig::missing(&base.join("state")),
                },
                default_root: base.join("default-library"),
                daemon_id: "test-daemon".to_owned(),
                root_generation_base: 7,
                builtin_dir: setup.priming.map(|_| base.join("builtin")),
                shipped_dir: None,
                shipped_digests: Default::default(),
                launch_root: base.join("launch"),
                home: Some(base.join("home")),
                env: Arc::new(|_| None),
            };
            let io = BoundedIo::new(
                setup.read_limit,
                setup.waits,
                setup.list_cap,
                Arc::clone(&ops) as Arc<dyn FolderOps>,
                Arc::clone(&spawn) as Arc<dyn Spawn>,
            );
            let io = match setup.share_root {
                Some(share_root) => io.with_share_root(share_root),
                None => io,
            };
            let store_port = Arc::clone(&store) as Arc<dyn LibraryStore>;
            let svc = Arc::new(LibraryService::new(values, store_port, io));
            World {
                _temp: temp,
                base,
                ops,
                store,
                spawn,
                svc,
            }
        }

        fn at(&self, rel: &str) -> PathBuf {
            at(&self.base, rel)
        }

        fn put(&self, rel: &str, text: &str) -> PathBuf {
            put(&self.base, rel, text)
        }

        fn has(&self, rel: &str) -> bool {
            let path = LibPath::parse(rel).unwrap();
            self.svc
                .with_read(|state| state.catalog.get(&key(&path)).is_some())
        }

        /// A folder entry `rel` holding `files` (relative path, text).
        fn folder(&self, rel: &str, files: &[(&str, &str)]) -> PathBuf {
            let folder = self.at(rel);
            fs::create_dir_all(&folder).unwrap();
            for (file, text) in files {
                self.put(&format!("{rel}/{file}"), text);
            }
            folder
        }
    }

    impl Drop for World {
        fn drop(&mut self) {
            self.ops.release_all();
            self.store.hold_whole_scans(false);
        }
    }

    fn at(base: &Path, rel: &str) -> PathBuf {
        rel.split('/')
            .fold(base.to_path_buf(), |path, part| path.join(part))
    }

    fn put(base: &Path, rel: &str, text: &str) -> PathBuf {
        let path = at(base, rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn preset(
        instructions: &[&str],
        skills: &[&str],
        settings: &[&str],
        folders: &[&Path],
    ) -> String {
        let mut text = "kind: preset\nversion: 1\n".to_owned();
        for (list, items) in [
            ("instructions", instructions),
            ("skills", skills),
            ("settings", settings),
        ] {
            if !items.is_empty() {
                text += &format!("{list}:\n");
                for item in items {
                    text += &format!("  - {item}\n");
                }
            }
        }
        if !folders.is_empty() {
            text += "folders:\n";
            for folder in folders {
                text += &format!("  - '{}'\n", folder.display());
            }
        }
        text
    }

    // ADR-0400 decision 2: a valid mount name shaped like a temp file does not make its items absent to a launch.
    #[test]
    fn a_launch_reads_the_items_of_a_mount_named_like_a_temp_file() {
        let w = World::with(Setup {
            mount: "work.tmp1.2",
            ..Setup::default()
        });
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(&["work.tmp1.2/rules/a.md"], &[], &[], &[]),
        );
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["work.tmp1.2/P.yaml"], &w.at("work")))
            .unwrap();
        let sources: Vec<&str> = plan
            .instructions
            .iter()
            .map(|source| source.path.as_str())
            .collect();
        assert_eq!(sources, ["work.tmp1.2/rules/a.md"]);
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
    }

    // ── two mounts (ADR-0400 decision 19) ──────────────────────────────────────────────────────────────────────

    fn two_mounts() -> World {
        World::with(Setup {
            team: true,
            ..Setup::default()
        })
    }

    fn sources(plan: &LaunchPlan) -> Vec<(&str, PathBuf)> {
        plan.instructions
            .iter()
            .map(|source| (source.path.as_str(), source.file.clone()))
            .collect()
    }

    /// A preset in one mount reaches items in another: each file is read fresh in its own mount's folder, stamped there,
    /// and a reference at or below a link inside the other mount is probed in that mount's folder.
    #[test]
    fn a_launch_reads_each_mounts_files_in_its_own_folder_and_probes_its_links_there() {
        let w = two_mounts();
        w.put("team/rules/t.md", "T");
        w.put("team/skills/gamma/SKILL.md", &skill("gamma"));
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(
                &["team/rules/t.md", "library/rules/a.md"],
                &["team/skills/gamma"],
                &[],
                &[],
            ),
        );
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert_eq!(
            sources(&plan),
            [
                ("team/rules/t.md", w.at("team/rules/t.md")),
                ("library/rules/a.md", w.at("lib/rules/a.md")),
            ]
        );
        assert_eq!(plan.skills.len(), 1);
        assert_eq!(plan.skills[0].dir, w.at("team/skills/gamma"));
        let mut stamped = vec![
            lossy(&w.at("lib/P.yaml")),
            lossy(&w.at("lib/rules/a.md")),
            lossy(&w.at("team/rules/t.md")),
            lossy(&w.at("team/skills/gamma/SKILL.md")),
        ];
        stamped.sort();
        assert_eq!(stamp_files(&plan), stamped);
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
        assert_eq!(
            w.ops.count("stat", &w.at("team")),
            1,
            "one stat per mount per launch"
        );

        let outside = w.folder("outside", &[("x.md", "X")]);
        link_dir(&outside, &w.at("team/linked")).unwrap();
        w.put("lib/P.yaml", &preset(&["team/linked/x.md"], &[], &[], &[]));
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap_err();
        assert_eq!(codes(&blocked), [("broken", PATH_THROUGH_LINK)]);
        assert!(!w.store.read_any(&outside.join("x.md")));
    }

    /// A mount that is not there leaves out only its own items, told once with `mount`; the other mount's items load,
    /// and its own missing item keeps its own notice. Nothing in the absent mount is read or probed.
    #[test]
    fn an_absent_mount_skips_only_its_own_items_with_one_notice_and_the_other_mount_launches() {
        let w = two_mounts();
        fs::remove_dir_all(w.at("team")).unwrap();
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(
                &[
                    "library/rules/a.md",
                    "team/a.md",
                    "team/b.md",
                    "library/gone.md",
                ],
                &["team/skills/x"],
                &[],
                &[],
            ),
        );
        let plan = w
            .svc
            .check(&agent(
                codex(JSON),
                &["library/P.yaml", "team/T.yaml"],
                &w.at("work"),
            ))
            .unwrap();
        assert_eq!(
            sources(&plan),
            [("library/rules/a.md", w.at("lib/rules/a.md"))]
        );
        assert_eq!(
            plan.notices,
            [
                notice(
                    LIBRARY_UNAVAILABLE_SKIPPED,
                    json!({
                        "mount": "team",
                        "message": "missing",
                        "items": ["team/a.md", "team/b.md", "team/skills/x", "team/T.yaml"],
                    })
                ),
                skipped_item("library/gone.md", &["library/P.yaml"], Some(7)),
            ]
        );
        assert_eq!(w.ops.count("stat", &w.at("team")), 1);
        assert_eq!(
            w.store.first_links.load(Ordering::SeqCst),
            1,
            "the other mount's not-found row only"
        );
        assert!(!w.store.read_any(&w.at("team/T.yaml")));
    }

    /// A mount that exists but cannot be read is its ④ row naming it, beside the rows the other mounts give — the
    /// launch is refused before any folder IO or advisory step, and nothing in that mount is read.
    #[test]
    fn an_unreadable_mount_blocks_with_its_row_beside_the_other_mounts_rows_and_no_folder_io() {
        let w = two_mounts();
        lock(&w.ops.state).denied.insert(w.at("team"));
        let folder = w.folder("rules", &[]);
        w.put("team/T.yaml", &preset(&[], &[], &[], &[]));
        w.put("lib/bad.yaml", "kind: preset\nversion: [\n");
        w.put("lib/P.yaml", &preset(&["team/a.md"], &[], &[], &[&folder]));
        // ADR-0400 decision 10: the load-time judgement canonicalizes the mount folders first; not the check's IO.
        w.svc.judge_at_load(&w.svc.io.begin_read());
        let judged = w.ops.ops("canonical");
        let blocked = w
            .svc
            .check(&agent(
                codex(JSON),
                &["library/P.yaml", "library/bad.yaml", "team/T.yaml"],
                &w.at("work"),
            ))
            .unwrap_err();
        assert_eq!(
            blocked.reasons,
            [
                BlockReason::Broken {
                    item: "library/bad.yaml".to_owned(),
                    via: Vec::new(),
                    reason: match &blocked.reasons[0] {
                        BlockReason::Broken { reason, .. } if reason.code == "yaml-syntax" => {
                            reason.clone()
                        }
                        other => panic!("{other:?}"),
                    },
                },
                BlockReason::LibraryUnavailable {
                    reason: Reason {
                        code: crate::LIBRARY_UNAVAILABLE.to_owned(),
                        args: json!({ "mount": "team", "message": "access denied" }),
                        line: None,
                    }
                },
            ]
        );
        assert_eq!(w.ops.count("stat", &folder), 0, "no folder IO");
        assert_eq!(w.ops.ops("canonical"), judged, "no advisory phase");
        assert!(!w.store.read_any(&w.at("team/T.yaml")));
    }

    /// A mount first reached through a nested reference — the second wave of stats — is judged by its own stat as one
    /// an agent attaches directly: one that is not there skips its items with one notice, one that cannot be read
    /// blocks with its row; each mount is stat'ed once.
    #[test]
    fn a_mount_first_reached_in_a_later_wave_is_judged_by_its_own_stat() {
        for absent in [true, false] {
            let w = two_mounts();
            match absent {
                true => fs::remove_dir_all(w.at("team")).unwrap(),
                false => {
                    lock(&w.ops.state).denied.insert(w.at("team"));
                }
            }
            w.put("lib/rules/a.md", "A");
            w.put(
                "lib/P.yaml",
                &preset(&["library/rules/a.md", "team/t.md"], &[], &[], &[]),
            );
            let checked = w
                .svc
                .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")));
            match absent {
                true => {
                    let plan = checked.unwrap();
                    assert_eq!(
                        sources(&plan),
                        [("library/rules/a.md", w.at("lib/rules/a.md"))]
                    );
                    assert_eq!(
                        plan.notices,
                        [notice(
                            LIBRARY_UNAVAILABLE_SKIPPED,
                            json!({ "mount": "team", "message": "missing", "items": ["team/t.md"] })
                        )]
                    );
                }
                false => assert_eq!(
                    checked.unwrap_err().reasons,
                    [BlockReason::LibraryUnavailable {
                        reason: Reason {
                            code: crate::LIBRARY_UNAVAILABLE.to_owned(),
                            args: json!({ "mount": "team", "message": "access denied" }),
                            line: None,
                        }
                    }]
                ),
            }
            assert_eq!(
                (
                    w.ops.count("stat", &w.at("lib")),
                    w.ops.count("stat", &w.at("team"))
                ),
                (1, 1),
                "absent: {absent}"
            );
        }
    }

    /// A first name that names no mount, beside a healthy mount, is skipped as an unregistered mount — one notice with
    /// its items — and the healthy mount's items load.
    #[test]
    fn an_unregistered_name_beside_a_healthy_mount_skips_only_its_items() {
        let w = two_mounts();
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/a.md", "nowhere/x.md"], &[], &[], &[]),
        );
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert_eq!(
            sources(&plan),
            [("library/rules/a.md", w.at("lib/rules/a.md"))]
        );
        assert_eq!(
            plan.notices,
            [notice(
                LIBRARY_UNAVAILABLE_SKIPPED,
                json!({
                    "mount": "nowhere",
                    "message": crate::resolve::NOT_REGISTERED,
                    "items": ["nowhere/x.md"],
                })
            )]
        );
        assert_eq!(
            w.ops.count("stat", &w.at("team")),
            0,
            "no reference reaches team"
        );
    }

    /// The overlay follows references by the resolution's tag rule: a mount only another backend's entry reaches is
    /// never stat'ed — its share, here one that denies access, does not block the launch — and nothing in it is read
    /// (ADR-0400 decision 19).
    #[test]
    fn a_mount_only_another_backends_entry_reaches_is_not_stat_ed_by_a_launch() {
        let w = World::with(Setup {
            team: true,
            settled_io: true,
            ..Setup::default()
        });
        lock(&w.ops.state).denied.insert(w.at("team"));
        let folder = w.folder("rules", &[]);
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &format!(
                "kind: preset\nversion: 1\ninstructions:\n  - library/rules/a.md\n  - {{path: team/a.md, harness: \
                 claude}}\nskills:\n  - {{path: team/skills/x, harness: claude}}\nfolders:\n  - '{}'\n",
                folder.display()
            ),
        );
        let checked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")));
        // Before the unwrap: a stat of the denied share would otherwise show first as a blocked launch.
        assert_eq!(w.ops.count("stat", &w.at("team")), 0, "team was stat'ed");
        let plan = checked.unwrap();
        assert_eq!(
            sources(&plan),
            [("library/rules/a.md", w.at("lib/rules/a.md"))]
        );
        assert_eq!(plan.folders.len(), 1, "the folder entry was checked");
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
        assert!(!w.store.read_any(&w.at("team/a.md")));
    }

    /// The same-name skill check takes a loaded library skill at its own mount's folder: only a mount with a loaded
    /// skill is canonicalized.
    #[test]
    fn the_same_name_check_places_a_skill_in_its_own_mounts_folder() {
        let w = World::with(Setup {
            team: true,
            settled_io: true,
            ..Setup::default()
        });
        fs::create_dir_all(w.at("proj/.git")).unwrap();
        w.put("proj/.agents/skills/gamma/SKILL.md", &skill("gamma"));
        let cwd = w.folder("proj/sub", &[]);
        w.put("team/skills/gamma/SKILL.md", &skill("gamma"));
        w.put("lib/P.yaml", &preset(&[], &["team/skills/gamma"], &[], &[]));
        // ADR-0400 decision 10: the load-time judgement canonicalizes each mount folder once first; not the check's.
        w.svc.judge_at_load(&w.svc.io.begin_read());
        let (team, lib) = (
            w.ops.count("canonical", &w.at("team")),
            w.ops.count("canonical", &w.at("lib")),
        );
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &cwd))
            .unwrap();
        let mut paths = vec![
            lossy(&w.at("team/skills/gamma")),
            lossy(&w.at("proj/.agents/skills/gamma")),
        ];
        paths.sort();
        assert_eq!(
            plan.notices,
            [notice(
                CODEX_SAME_NAME_SKILLS,
                json!({ "name": "gamma", "paths": paths })
            )]
        );
        assert_eq!(w.ops.count("canonical", &w.at("team")) - team, 1);
        assert_eq!(w.ops.count("canonical", &w.at("lib")) - lib, 0);
    }

    fn skill(name: &str) -> String {
        format!("---\nname: {name}\ndescription: does {name}\n---\nbody\n")
    }

    fn codex(mode: AgentOutputFormat) -> AgentLaunch {
        AgentLaunch::harness("codex", mode, Vec::new())
    }

    fn claude(mode: AgentOutputFormat) -> AgentLaunch {
        AgentLaunch::harness("claude", mode, Vec::new())
    }

    /// An agent attaching `presets` (and not the built-in default preset) in `cwd`.
    fn agent(command: AgentLaunch, presets: &[&str], cwd: &Path) -> AgentProfile {
        let mut profile = AgentProfile::new(
            "a".to_owned(),
            command,
            cwd.to_path_buf(),
            Vec::new(),
            false,
        );
        profile.default_preset = false;
        profile.presets = presets
            .iter()
            .map(|path| AttachedPreset {
                path: (*path).to_owned(),
            })
            .collect();
        profile
    }

    fn with_default(mut profile: AgentProfile) -> AgentProfile {
        profile.default_preset = true;
        profile
    }

    fn code(reason: &BlockReason) -> (&'static str, &str) {
        match reason {
            BlockReason::Missing { reason, .. } => ("missing", reason.code.as_str()),
            BlockReason::Broken { reason, .. } => ("broken", reason.code.as_str()),
            BlockReason::Conflict { reason, .. } => ("conflict", reason.code.as_str()),
            BlockReason::LibraryUnavailable { reason } => ("library", reason.code.as_str()),
        }
    }

    fn codes(blocked: &LaunchBlocked) -> Vec<(&'static str, &str)> {
        blocked.reasons.iter().map(code).collect()
    }

    fn stamp_files(plan: &LaunchPlan) -> Vec<String> {
        let stamp: Stamp = serde_json::from_str(plan.stamp.as_deref().unwrap()).unwrap();
        let mut files: Vec<String> = stamp.files.into_iter().map(|entry| entry.file).collect();
        files.sort();
        files
    }

    fn lossy(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    /// The (required, advisory) time left to the launch `scope` holds.
    fn left(scope: &LaunchScope) -> (Duration, Duration) {
        scope
            .get::<Launch>()
            .expect("this library's scope")
            .io
            .left()
    }

    /// Waits for one signal (fails after 20 s instead of hanging).
    fn ack(rx: &mpsc::Receiver<()>) {
        rx.recv_timeout(Duration::from_secs(20))
            .expect("the acknowledgement never came");
    }

    // ── passing and blocking ────────────────────────────────────────────────────────────────────────────────────

    #[test]
    fn a_passing_check_carries_the_library_and_folder_materials_and_stamps_each_source() {
        let w = World::new();
        let folder = w.folder(
            "rules",
            &[
                ("AGENTS.md", "folder rules"),
                (".agents/skills/beta/SKILL.md", &skill("beta")),
            ],
        );
        w.put("lib/rules/a.md", "A");
        w.put("lib/skills/alpha/SKILL.md", &skill("alpha"));
        w.put(
            "lib/settings/s.yaml",
            "kind: settings\nversion: 1\ncodex:\n  - model=o3\n",
        );
        w.put(
            "lib/P.yaml",
            &preset(
                &["library/rules/a.md"],
                &["library/skills/alpha"],
                &["library/settings/s.yaml"],
                &[&folder],
            ),
        );
        let profile = with_default(agent(codex(JSON), &["library/P.yaml"], &w.at("work")));

        let plan = w.svc.check(&profile).unwrap();
        assert!(plan.real);
        assert_eq!(plan.backend, "codex");
        let sources: Vec<(&str, &Path)> = plan
            .instructions
            .iter()
            .map(|source| (source.path.as_str(), source.file.as_path()))
            .collect();
        let folder_source = folder_item(&folder);
        let agents_md = folder.join("AGENTS.md");
        let a_md = w.at("lib/rules/a.md");
        assert_eq!(
            sources,
            [
                ("library/rules/a.md", a_md.as_path()),
                (folder_source.as_str(), agents_md.as_path())
            ]
        );
        assert_eq!(
            plan.skills,
            [SkillRef {
                name: "alpha".to_owned(),
                dir: w.at("lib/skills/alpha")
            }]
        );
        assert_eq!(plan.raw_settings.len(), 1);
        assert_eq!(plan.raw_settings[0].preset, "library/P.yaml");
        assert!(plan.include_priming);
        assert_eq!(plan.folders, [folder.clone()]);
        assert_eq!(
            plan.extra_skill_roots,
            [folder.join(".agents").join("skills")]
        );
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
        let mut stamped = vec![
            lossy(&w.at("builtin/presets/default.yaml")),
            lossy(&w.at("builtin/instructions/priming.md")),
            lossy(&w.at("lib/P.yaml")),
            lossy(&w.at("lib/settings/s.yaml")),
            lossy(&a_md),
            lossy(&w.at("lib/skills/alpha/SKILL.md")),
            lossy(&agents_md),
        ];
        stamped.sort();
        assert_eq!(
            stamp_files(&plan),
            stamped,
            "native and preview-only files are not stamped"
        );

        w.spawn.merges_done();
        assert!(
            w.has("library/P.yaml") && w.has("library/rules/a.md") && w.has("library/skills/alpha")
        );
    }

    // T-107: a folder entry of a nested preset carries its instruction file right after that nested preset's own
    //   instruction lines — before the lines of the preset that lists it —, and the outer preset's own folder after
    //   the outer preset's lines.
    #[test]
    fn a_nested_presets_folder_instructions_go_right_after_its_own_lines() {
        let w = World::new();
        let inner = w.folder("inner", &[("AGENTS.md", "inner rules")]);
        let outer = w.folder("outer", &[("AGENTS.md", "outer rules")]);
        w.put("lib/rules/n.md", "N");
        w.put("lib/rules/p.md", "P");
        w.put(
            "lib/N.yaml",
            &preset(&["library/rules/n.md"], &[], &[], &[&inner]),
        );
        w.put(
            "lib/P.yaml",
            &format!(
                "{}presets:\n  - library/N.yaml\n",
                preset(&["library/rules/p.md"], &[], &[], &[&outer])
            ),
        );

        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();

        let (inner_item, outer_item) = (folder_item(&inner), folder_item(&outer));
        let sources: Vec<&str> = plan.instructions.iter().map(|s| s.path.as_str()).collect();
        assert_eq!(
            sources,
            [
                "library/rules/n.md",
                inner_item.as_str(),
                "library/rules/p.md",
                outer_item.as_str()
            ]
        );
    }

    // T-107: a folder listed by two attached presets carries its instruction file once, at its first place — right
    //   after the first preset's own lines, not after the second's.
    #[test]
    fn a_folder_listed_by_two_presets_carries_its_instructions_once_at_its_first_place() {
        let w = World::new();
        let shared = w.folder("shared", &[("AGENTS.md", "shared rules")]);
        w.put("lib/rules/p.md", "P");
        w.put("lib/rules/q.md", "Q");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/p.md"], &[], &[], &[&shared]),
        );
        w.put(
            "lib/Q.yaml",
            &preset(&["library/rules/q.md"], &[], &[], &[&shared]),
        );

        let plan = w
            .svc
            .check(&agent(
                codex(JSON),
                &["library/P.yaml", "library/Q.yaml"],
                &w.at("work"),
            ))
            .unwrap();

        let shared_item = folder_item(&shared);
        let sources: Vec<&str> = plan.instructions.iter().map(|s| s.path.as_str()).collect();
        assert_eq!(
            sources,
            [
                "library/rules/p.md",
                shared_item.as_str(),
                "library/rules/q.md"
            ]
        );
        assert_eq!(plan.folders, [shared.clone()]);
    }

    /// A missing item beside broken and conflicting ones: the refusal holds only the blocking rows, in kind order
    /// (ADR-0387).
    #[test]
    fn a_check_blocks_on_broken_and_conflicting_items_and_never_on_a_missing_one() {
        let w = World::new();
        w.put("lib/skills/a/SKILL.md", &skill("dup"));
        w.put("lib/skills/b/SKILL.md", &skill("dup"));
        w.put("lib/bad.yaml", "kind: settings\nversion: [\n");
        w.put(
            "lib/P.yaml",
            &preset(
                &["library/gone.md"],
                &["library/skills/a", "library/skills/b"],
                &["library/bad.yaml"],
                &[],
            ),
        );
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap_err();
        assert_eq!(
            codes(&blocked),
            [
                ("broken", "yaml-syntax"),
                ("conflict", "skill-name-conflict")
            ]
        );
    }

    /// The `missing-item-skipped` notice of a skipped row.
    fn skipped_item(item: &str, via: &[&str], line: Option<u32>) -> Notice {
        Reason {
            code: MISSING_ITEM_SKIPPED.to_owned(),
            args: json!({ "item": item, "via": via }),
            line,
        }
    }

    /// Every kind of missing item — an attached preset, a nested preset, an instruction, a skill, a settings file and
    /// a folder entry — is left out of the materials and named in one `missing-item-skipped` notice each, on claude
    /// and codex JSON; the folders the plan carries drop exactly the skipped folder (ADR-0387).
    #[test]
    fn missing_items_of_every_kind_are_left_out_and_each_named_once() {
        for command in [claude(JSON), codex(JSON)] {
            let w = World::new();
            let kept = w.folder("kept", &[]);
            let gone = w.at("gone");
            w.put("lib/rules/a.md", "A");
            w.put(
                "lib/P.yaml",
                &format!(
                    "{}presets:\n  - library/nested.yaml\n",
                    preset(
                        &["library/rules/a.md", "library/rules/gone.md"],
                        &["library/skills/gone"],
                        &["library/settings/gone.yaml"],
                        &[&kept, &gone],
                    )
                ),
            );
            let profile = agent(
                command.clone(),
                &["library/P.yaml", "library/absent.yaml"],
                &w.at("work"),
            );
            let plan = w.svc.check(&profile).unwrap();
            let sources: Vec<&str> = plan.instructions.iter().map(|s| s.path.as_str()).collect();
            assert_eq!(sources, ["library/rules/a.md"], "{command:?}");
            assert!(plan.skills.is_empty() && plan.raw_settings.is_empty());
            assert_eq!(plan.folders, [kept.clone()], "{command:?}");
            let gone_item = folder_item(&gone);
            assert_eq!(
                plan.notices,
                [
                    skipped_item("library/nested.yaml", &["library/P.yaml"], Some(14)),
                    skipped_item("library/rules/gone.md", &["library/P.yaml"], Some(5)),
                    skipped_item("library/settings/gone.yaml", &["library/P.yaml"], Some(9)),
                    skipped_item("library/skills/gone", &["library/P.yaml"], Some(7)),
                    skipped_item("library/absent.yaml", &[], None),
                    skipped_item(&gone_item, &["library/P.yaml"], Some(12)),
                ],
                "{command:?}"
            );
        }
    }

    /// A skill the harness's format check refuses (the codex stand-in's: an empty description) blocks the check.
    #[test]
    fn a_skill_the_harness_format_check_refuses_blocks_the_check() {
        let w = World::new();
        w.put(
            "lib/skills/e/SKILL.md",
            "---\nname: e\ndescription: ''\n---\nbody\n",
        );
        w.put("lib/P.yaml", &preset(&[], &["library/skills/e"], &[], &[]));
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap_err();
        assert!(
            matches!(&blocked.reasons[..], [BlockReason::Broken { item, .. }] if item == "library/skills/e"),
            "{blocked:?}"
        );
    }

    /// A mount that exists but cannot be read — an access error, or a stat held past the budget — is block ④ naming it,
    /// here the whole answer: no folder-entry IO, no advisory phase, no working-folder row, no library file read (ADR-0361 ·
    /// ADR-0387 · ADR-0400 decision 19).
    #[test]
    fn block_four_is_the_whole_answer_and_asks_nothing_else() {
        for held in [false, true] {
            // A codex terminal agent whose working folder the terminal line cannot carry would add a ② row.
            let w = World::with(Setup {
                waits: waits(500, 300),
                ..Setup::default()
            });
            let unsafe_cwd = w.at("a&b");
            fs::create_dir_all(&unsafe_cwd).unwrap();
            let folder = w.folder("rules", &[]);
            w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
            match held {
                true => w.ops.hold_op("stat", &w.at("lib")),
                false => {
                    lock(&w.ops.state).denied.insert(w.at("lib"));
                }
            }
            let profile = with_default(agent(codex(TERMINAL), &["library/P.yaml"], &unsafe_cwd));
            let blocked = w.svc.check(&profile).unwrap_err();
            let why = if held { TIMEOUT } else { "access denied" };
            assert_eq!(
                blocked.reasons,
                [BlockReason::LibraryUnavailable {
                    reason: Reason {
                        code: crate::LIBRARY_UNAVAILABLE.to_owned(),
                        args: json!({ "mount": "library", "message": why }),
                        line: None,
                    }
                }],
                "held: {held}"
            );
            assert_eq!(w.ops.count("stat", &w.at("lib")), 1);
            assert_eq!(w.ops.count("stat", &folder), 0, "no folder IO");
            assert_eq!(
                w.ops.count("canonical", &unsafe_cwd),
                0,
                "no advisory phase"
            );
            assert!(
                lock(&w.store.reads)
                    .iter()
                    .all(|read| !read.starts_with(w.at("lib"))),
                "no file of the mount that cannot be read is read"
            );
        }
    }

    /// A mount not registered, a removed mount folder and a mount path that is a file skip every library item in it:
    /// the launch runs on the built-ins alone, with one `library-unavailable-skipped` notice naming the mount and its
    /// items, no library file read and no link probe; an attached spelling that is not a reference still blocks
    /// (ADR-0387 · ADR-0400 decision 19).
    #[test]
    fn an_absent_or_unregistered_mount_skips_its_library_items_and_launches_on_the_built_ins() {
        let removed = World::new();
        fs::remove_dir_all(removed.at("lib")).unwrap();
        let file = World::new();
        fs::remove_dir_all(file.at("lib")).unwrap();
        file.put("lib", "not a folder");
        let unset = World::with(Setup {
            root: false,
            ..Setup::default()
        });
        for (w, message) in [
            (&removed, "missing"),
            (&file, "not a folder"),
            (&unset, crate::resolve::NOT_REGISTERED),
        ] {
            let profile = with_default(agent(
                codex(JSON),
                &["library/P.yaml", "library/Q.yaml"],
                &w.at("work"),
            ));
            let plan = w.svc.check(&profile).unwrap();
            assert!(plan.include_priming, "{message}");
            assert!(plan.instructions.is_empty() && plan.skills.is_empty());
            assert_eq!(
                plan.notices,
                [notice(
                    LIBRARY_UNAVAILABLE_SKIPPED,
                    json!({
                        "mount": "library",
                        "message": message,
                        "items": ["library/P.yaml", "library/Q.yaml"],
                    })
                )],
                "{message}"
            );
            assert!(
                lock(&w.store.reads)
                    .iter()
                    .all(|read| !read.starts_with(w.at("lib"))),
                "no file of the skipped mount read — the built-in mount's are"
            );
            assert_eq!(
                w.store.first_links.load(Ordering::SeqCst),
                0,
                "no link probe"
            );
            assert!(w.ops.ops("canonical") > 0, "the advisory phase ran");

            let unparsed = with_default(agent(
                codex(JSON),
                &["library/P.yaml", "../out.yaml"],
                &w.at("work"),
            ));
            let blocked = w.svc.check(&unparsed).unwrap_err();
            assert_eq!(
                codes(&blocked),
                [("broken", "item-path-invalid")],
                "{message}"
            );
        }
    }

    // ── the launch note (ADR-0387) ──────────────────────────────────────────────────────────────────────────────

    /// The merged instructions file `prepare` writes for `profile` (checked first), or `None`.
    fn written(w: &World, profile: &AgentProfile) -> Option<String> {
        let plan = w.svc.check(profile).unwrap();
        let kit = w.svc.prepare(plan, profile.id, 1).unwrap();
        kit.instructions_file
            .map(|file| fs::read_to_string(file).unwrap())
    }

    /// A harness whose instructions append (the claude stand-in): with no instruction text of Engram's own, the note
    /// alone is written (and carried) — the named form, one line per skipped item, the folder as a folder, an attached
    /// preset as attached.
    #[test]
    fn an_appending_harness_note_names_every_skipped_item_and_a_note_alone_is_written() {
        let w = World::new();
        let gone = w.at("gone");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/gone.md"], &[], &[], &[&gone]),
        );
        let profile = agent(
            claude(JSON),
            &["library/P.yaml", "library/absent.yaml"],
            &w.at("work"),
        );
        assert_eq!(
            written(&w, &profile).as_deref(),
            Some(
                format!(
                    "Engram launch note: these items your presets reference were not found and were left out of \
                     this launch:\n- library/rules/gone.md (listed in library/P.yaml)\n- library/absent.yaml (attached to this agent)\n- \
                     folder {} (not found or not a folder; listed in library/P.yaml)\n",
                    gone.display()
                )
                .as_str()
            )
        );
    }

    /// With its mount not registered the note names the mount, why it could not be used and the library items there.
    #[test]
    fn an_absent_mount_note_names_the_mount_and_its_items_in_its_sentence() {
        let w = World::with(Setup {
            root: false,
            ..Setup::default()
        });
        let profile = with_default(agent(
            claude(JSON),
            &["library/P.yaml", "library/Q.yaml"],
            &w.at("work"),
        ));
        assert_eq!(
            written(&w, &profile).as_deref(),
            Some(
                "PRIMING\n\nEngram launch note: The library mount library could not be used (not registered), so \
                 these library items were left out: library/P.yaml, library/Q.yaml\n"
            )
        );
    }

    /// A terminal command line (the codex stand-in's): the names go on its line when they can (named form); a name its
    /// line cannot carry gives the count form — singular and plural.
    #[test]
    fn a_terminal_note_is_named_when_the_line_carries_the_names_else_counted() {
        let w = World::new();
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/gone.md"], &[], &[], &[]),
        );
        w.put(
            "lib/Q.yaml",
            &preset(&["library/rules/it's.md"], &[], &[], &[]),
        );
        w.put(
            "lib/R.yaml",
            &preset(
                &["library/rules/it's.md", "library/rules/gone.md"],
                &[],
                &[],
                &[],
            ),
        );
        let cwd = w.at("work");
        let named = with_default(agent(codex(TERMINAL), &["library/P.yaml"], &cwd));
        assert_eq!(
            written(&w, &named).as_deref(),
            Some(
                "PRIMING\n\nEngram launch note: these items your presets reference were not found and were left \
                 out of this launch:\n- library/rules/gone.md (listed in library/P.yaml)\n"
            )
        );
        for (attached, count) in [("library/Q.yaml", 1), ("library/R.yaml", 2)] {
            let counted = with_default(agent(codex(TERMINAL), &[attached], &cwd));
            assert_eq!(
                written(&w, &counted),
                Some(format!("PRIMING\n\n{}\n", count_note(count))),
                "{attached}"
            );
        }
        assert_eq!(
            count_note(1),
            "Engram launch note: 1 item your presets reference was not found and was left out of this launch."
        );
        assert_eq!(
            count_note(2),
            "Engram launch note: 2 items your presets reference were not found and were left out of this launch."
        );
    }

    /// A harness whose instructions replace the user's own (the codex stand-in), with no instruction text of Engram's
    /// own, gets no note — none at all, or a whitespace-only priming (blank); the notice still names the skip.
    #[test]
    fn a_replacing_harness_with_no_instruction_text_of_its_own_gets_no_note() {
        let w = World::new();
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/gone.md"], &[], &[], &[]),
        );
        for mode in [JSON, TERMINAL] {
            let profile = agent(codex(mode), &["library/P.yaml"], &w.at("work"));
            let plan = w.svc.check(&profile).unwrap();
            assert_eq!(
                plan.notices,
                [skipped_item(
                    "library/rules/gone.md",
                    &["library/P.yaml"],
                    Some(4)
                )]
            );
            assert_eq!(written(&w, &profile), None, "{mode:?}");
        }
        let blank = World::with(Setup {
            priming: Some("  \n   \n"),
            ..Setup::default()
        });
        blank.put(
            "lib/P.yaml",
            &preset(&["library/rules/gone.md"], &[], &[], &[]),
        );
        for mode in [JSON, TERMINAL] {
            let profile = with_default(agent(codex(mode), &["library/P.yaml"], &blank.at("work")));
            let text = written(&blank, &profile).expect("the priming is a file");
            assert!(!text.contains("launch note"), "{mode:?}: {text:?}");
        }
    }

    /// Counts the events whose message is `message`.
    struct MessageCount(&'static str, Arc<AtomicUsize>);

    impl tracing::Subscriber for MessageCount {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
        fn event(&self, event: &tracing::Event<'_>) {
            struct Message(String);
            impl tracing::field::Visit for Message {
                fn record_debug(
                    &mut self,
                    field: &tracing::field::Field,
                    value: &dyn std::fmt::Debug,
                ) {
                    if field.name() == "message" {
                        self.0 = format!("{value:?}");
                    }
                }
            }
            let mut message = Message(String::new());
            event.record(&mut message);
            if message.0 == self.0 && *event.metadata().level() == tracing::Level::WARN {
                self.1.fetch_add(1, Ordering::SeqCst);
            }
        }
        fn enter(&self, _: &tracing::span::Id) {}
        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// The real registry behind one that answers every known harness "still loading" until `loaded` is set.
    struct LoadingUntil {
        inner: Registry,
        loaded: AtomicBool,
        /// How many times `codex` was asked for once loaded.
        asked: AtomicUsize,
    }

    impl Backends for LoadingUntil {
        fn knows(&self, word: &str) -> bool {
            self.inner.knows(word)
        }
        fn for_word(&self, word: &str, ctx: &CallCtx) -> crate::backends::SettingsAnswer {
            if !self.loaded.load(Ordering::SeqCst) && self.inner.knows(word) {
                return crate::backends::SettingsAnswer::Unavailable(
                    engram_dashboard_agent::harness_lookup::HarnessUnavailable::Loading.to_string(),
                );
            }
            if word.eq_ignore_ascii_case("codex") {
                self.asked.fetch_add(1, Ordering::SeqCst);
            }
            self.inner.for_word(word, ctx)
        }
        fn all(&self, ctx: &CallCtx) -> Vec<(String, crate::backends::SettingsAnswer)> {
            self.inner.all(ctx)
        }
    }

    /// A settings file whose verdict was answered while its harness loaded is re-read once the load is over — that file
    /// alone, its change told through the changed port; with nothing answered while loading the recheck reads nothing
    /// (ADR-0441).
    #[test]
    fn settings_answered_while_loading_are_re_read_once_the_load_is_over() {
        let backends = Arc::new(LoadingUntil {
            inner: Registry::builtin_like_and(Vec::new()),
            loaded: AtomicBool::new(false),
            asked: AtomicUsize::new(0),
        });
        let w = World::with(Setup {
            backends: backends.clone(),
            ..Setup::default()
        });
        w.put(
            "lib/s.yaml",
            "kind: settings\nversion: 1\ncodex:\n  - model=m\n",
        );
        w.put(
            "lib/other.yaml",
            "kind: settings\nversion: 1\ngamma:\n  x: 1\n",
        );
        w.svc.first_scan_join().unwrap();
        let unavailable = |rel: &str| {
            let path = LibPath::parse(rel).unwrap();
            w.svc.with_read(
                |state| match &state.catalog.get(&key(&path)).unwrap().content {
                    ItemContent::Settings { verdict, .. } => {
                        verdict.problems.iter().any(|(_, reason)| {
                            reason.code == engram_dashboard_agent::launch::AGENT_HARNESS_UNAVAILABLE
                        })
                    }
                    other => panic!("{rel}: {other:?}"),
                },
            )
        };
        assert!(
            unavailable("library/s.yaml"),
            "premise: answered while loading"
        );
        assert!(!unavailable("library/other.yaml"));

        backends.loaded.store(true, Ordering::SeqCst);
        let changes = w.svc.count_changes();
        assert_eq!(w.svc.recheck_settings_answered_while_loading(), 1);
        assert!(
            !unavailable("library/s.yaml"),
            "re-read with the loaded harness"
        );
        assert!(changes.load(Ordering::SeqCst) >= 1, "the change was told");
        assert_eq!(w.svc.recheck_settings_answered_while_loading(), 0);
    }

    /// A settings verdict kept while its harness loaded and stored after the after-load recheck collected its list (a late
    /// merge, a refresh in that window) never shows once the harness answers: a resolution over the catalog asks again,
    /// and a launch (whose overlay reads the file afresh) passes (ADR-0441).
    #[test]
    fn a_loading_verdict_stored_after_the_recheck_never_shows_once_the_harness_answers() {
        let backends = Arc::new(LoadingUntil {
            inner: Registry::builtin_like_and(Vec::new()),
            loaded: AtomicBool::new(false),
            asked: AtomicUsize::new(0),
        });
        let w = World::with(Setup {
            backends: backends.clone(),
            ..Setup::default()
        });
        w.put(
            "lib/s.yaml",
            "kind: settings\nversion: 1\ncodex:\n  - model=m\n",
        );
        w.put("lib/P.yaml", &preset(&[], &[], &["library/s.yaml"], &[]));
        w.svc.first_scan_join().unwrap();
        backends.loaded.store(true, Ordering::SeqCst);
        let path = LibPath::parse("library/s.yaml").unwrap();
        let kept = w.svc.with_read(|state| {
            crate::catalog::answered_while_loading(&state.catalog.get(&key(&path)).unwrap().content)
        });
        assert!(kept, "premise: nothing re-read the loading verdict");
        let resolution = w
            .svc
            .resolve_preset(&LibPath::parse("library/P.yaml").unwrap());
        assert!(
            !resolution.problems.iter().any(|problem| matches!(
                problem,
                BlockReason::Broken { reason, .. }
                    if reason.code == engram_dashboard_agent::launch::AGENT_HARNESS_UNAVAILABLE
            )),
            "{:?}",
            resolution.problems
        );
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let scope = w.svc.begin_launch();
        w.svc
            .check_in(&scope, &profile, &CallCtx::capped())
            .expect("the loaded harness answers the settings again");
    }

    /// A real answer a resolution gets for a loading verdict stored after the after-load recheck is written back: the list
    /// row and the preset editor's entry state read it — the first `preset.get`'s own entry states already do — and a later
    /// resolution asks the harness no more (ADR-0441).
    #[test]
    fn a_real_answer_for_a_late_loading_verdict_is_written_back() {
        let backends = Arc::new(LoadingUntil {
            inner: Registry::builtin_like_and(Vec::new()),
            loaded: AtomicBool::new(false),
            asked: AtomicUsize::new(0),
        });
        let w = World::with(Setup {
            backends: backends.clone(),
            ..Setup::default()
        });
        w.put(
            "lib/s.yaml",
            "kind: settings\nversion: 1\ncodex:\n  - model=m\n",
        );
        w.put("lib/P.yaml", &preset(&[], &[], &["library/s.yaml"], &[]));
        w.svc.first_scan_join().unwrap();
        backends.loaded.store(true, Ordering::SeqCst);
        let settings = LibPath::parse("library/s.yaml").unwrap();
        let kept_loading = || {
            w.svc.with_read(|state| {
                crate::catalog::answered_while_loading(
                    &state.catalog.get(&key(&settings)).unwrap().content,
                )
            })
        };
        assert!(kept_loading(), "premise: the loading verdict is stored");
        let loading =
            engram_dashboard_agent::harness_lookup::HarnessUnavailable::Loading.to_string();
        let preset_path = LibPath::parse("library/P.yaml").unwrap();
        let preset_ref = AssetRef::Library(preset_path.clone());
        // The first resolution (a `preset.get`) asks the settings again and gets the real answer — its entry states, in
        //   the same response, read that answer, not the stored one.
        let before = backends.asked.load(Ordering::SeqCst);
        let first_view = format!("{:?}", w.svc.preset_get(&preset_ref).unwrap());
        assert!(!first_view.contains(&loading), "{first_view}");
        let first = backends.asked.load(Ordering::SeqCst) - before;
        assert_eq!(first, 1, "the first resolution asked the settings again");
        let until = Instant::now() + Duration::from_secs(10);
        while kept_loading() {
            assert!(Instant::now() < until, "the real answer was never stored");
            thread::sleep(Duration::from_millis(10));
        }
        let rows = format!(
            "{:?}",
            w.svc
                .list(Some(&LibPath::parse("library").unwrap()))
                .unwrap()
        );
        assert!(!rows.contains(&loading), "{rows}");
        let view = format!("{:?}", w.svc.preset_get(&preset_ref).unwrap());
        assert!(!view.contains(&loading), "{view}");

        let before = backends.asked.load(Ordering::SeqCst);
        w.svc.resolve_preset(&preset_path);
        let second = backends.asked.load(Ordering::SeqCst) - before;
        assert_eq!(second, 0, "the second resolution asked the settings again");
    }

    /// The write-back replaces only the verdict of the very item its answer judged: a scan that drew its number before the
    /// write-back was queued, read an edited document and applied it before the write-back ran keeps that document and
    /// its own verdict (ADR-0441).
    #[test]
    fn a_write_back_never_overwrites_a_newer_read() {
        let backends = Arc::new(LoadingUntil {
            inner: Registry::builtin_like_and(Vec::new()),
            loaded: AtomicBool::new(false),
            asked: AtomicUsize::new(0),
        });
        let w = World::with(Setup {
            backends: backends.clone(),
            merges: Merges::Defer,
            ..Setup::default()
        });
        let file = w.put(
            "lib/s.yaml",
            "kind: settings\nversion: 1\ncodex:\n  - model=m\n",
        );
        w.put("lib/P.yaml", &preset(&[], &[], &["library/s.yaml"], &[]));
        w.svc.first_scan_join().unwrap();
        backends.loaded.store(true, Ordering::SeqCst);
        let settings = LibPath::parse("library/s.yaml").unwrap();
        let preset_path = LibPath::parse("library/P.yaml").unwrap();
        fs::write(
            &file,
            "kind: settings\nversion: 1\ncodex:\n  - model=edited\n",
        )
        .unwrap();
        // While the refresh reads the edited file (its number already drawn), a resolution queues its write-back of the
        //   old document's real answer.
        let svc = Arc::downgrade(&w.svc);
        let fired = AtomicBool::new(false);
        let probed = file.clone();
        *lock(&w.store.probe) = Some(Box::new(move |path: &Path| {
            if path == probed && !fired.swap(true, Ordering::SeqCst) {
                if let Some(svc) = svc.upgrade() {
                    svc.resolve_preset(&preset_path);
                }
            }
        }));
        w.svc.refresh(Some(&settings));
        *lock(&w.store.probe) = None;
        let content = || {
            w.svc
                .with_read(|state| state.catalog.get(&key(&settings)).unwrap().content.clone())
        };
        let ItemContent::Settings { doc, verdict } = content() else {
            panic!("settings");
        };
        assert!(
            format!("{:?}", doc.raw).contains("model=edited"),
            "premise: {doc:?}"
        );
        let jobs = w.spawn.take_deferred();
        assert!(!jobs.is_empty(), "premise: a write-back was queued");
        for job in jobs {
            job();
        }
        let ItemContent::Settings {
            doc: after,
            verdict: kept,
        } = content()
        else {
            panic!("settings");
        };
        assert_eq!(after, doc, "the newer read's document stays");
        assert_eq!(kept, verdict, "its verdict is not replaced");
    }

    /// A registry that records the deadline of every lookup it is asked.
    struct DeadlineSeen {
        inner: Registry,
        seen: Mutex<Vec<Instant>>,
    }

    impl Backends for DeadlineSeen {
        fn knows(&self, word: &str) -> bool {
            self.inner.knows(word)
        }
        fn for_word(&self, word: &str, ctx: &CallCtx) -> crate::backends::SettingsAnswer {
            self.seen.lock().unwrap().push(ctx.deadline());
            self.inner.for_word(word, ctx)
        }
        fn all(&self, ctx: &CallCtx) -> Vec<(String, crate::backends::SettingsAnswer)> {
            self.seen.lock().unwrap().push(ctx.deadline());
            self.inner.all(ctx)
        }
    }

    /// A launch check inside an activation asks the harness registry within the activation's budget it is handed — the
    /// attached settings file read into the launch overlay included — never a fresh capped one, which could run the check
    /// past the activation's deadline (ADR-0441).
    #[test]
    fn a_launch_check_asks_the_registry_within_the_budget_it_is_handed() {
        let backends = Arc::new(DeadlineSeen {
            inner: Registry::builtin_like_and(Vec::new()),
            seen: Mutex::new(Vec::new()),
        });
        let w = World::with(Setup {
            backends: backends.clone(),
            ..Setup::default()
        });
        w.put(
            "lib/s.yaml",
            "kind: settings\nversion: 1\ncodex:\n  - model=m\n",
        );
        w.put("lib/P.yaml", &preset(&[], &[], &["library/s.yaml"], &[]));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let deadline = Instant::now() + Duration::from_secs(7);
        backends.seen.lock().unwrap().clear();
        let scope = w.svc.begin_launch();
        w.svc
            .check_in(&scope, &profile, &CallCtx::until(deadline))
            .unwrap();
        let seen = backends.seen.lock().unwrap().clone();
        assert!(
            seen.len() >= 3,
            "the check, the resolution and the overlay's settings verdict asked the registry: {seen:?}"
        );
        assert!(
            seen.iter().all(|asked| *asked == deadline),
            "{seen:?} vs {deadline:?}"
        );
    }

    /// Both forms refused while the text without a note fits: the launch runs with no note, the checks (as many as a
    /// launch runs) log nothing about it, and `prepare` logs it once at `warn`; the reply notice still names the skip.
    #[test]
    fn a_dropped_note_never_blocks_and_prepare_logs_it_once() {
        let mut fake = Scripted::new("codex");
        fake.refuse_holding = Some("Engram launch note");
        let leaked: &'static Scripted = Box::leak(Box::new(fake));
        let w = World::with(Setup {
            backends: Arc::new(Registry::of(vec![leaked as &'static dyn SettingsView])),
            ..Setup::default()
        });
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/gone.md"], &[], &[], &[]),
        );
        let profile = with_default(agent(codex(JSON), &["library/P.yaml"], &w.at("work")));
        let dropped = Arc::new(AtomicUsize::new(0));
        let subscriber = MessageCount(
            "launch note dropped; command line cannot carry it",
            Arc::clone(&dropped),
        );
        let kit = tracing::subscriber::with_default(subscriber, || {
            let scope = w.svc.begin_launch();
            let mut plans: Vec<LaunchPlan> = (0..3)
                .map(|_| {
                    w.svc
                        .check_in(&scope, &profile, &CallCtx::capped())
                        .unwrap()
                })
                .collect();
            assert_eq!(dropped.load(Ordering::SeqCst), 0, "the checks log nothing");
            let plan = plans.pop().unwrap();
            assert_eq!(
                plan.notices,
                [skipped_item(
                    "library/rules/gone.md",
                    &["library/P.yaml"],
                    Some(4)
                )]
            );
            w.svc.prepare_in(&scope, plan, profile.id, 1).unwrap()
        });
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
        let text = fs::read_to_string(kit.instructions_file.unwrap()).unwrap();
        assert_eq!(text, "PRIMING\n", "no note");

        // The text without a note refused too: the launch blocks on the command line as before, and no note is
        //   dropped.
        let mut fake = Scripted::new("codex");
        fake.refuse_holding = Some("PRIMING");
        let leaked: &'static Scripted = Box::leak(Box::new(fake));
        let w = World::with(Setup {
            backends: Arc::new(Registry::of(vec![leaked as &'static dyn SettingsView])),
            ..Setup::default()
        });
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/gone.md"], &[], &[], &[]),
        );
        let blocked = w
            .svc
            .check(&with_default(agent(
                codex(JSON),
                &["library/P.yaml"],
                &w.at("work"),
            )))
            .unwrap_err();
        assert_eq!(codes(&blocked), [("broken", "codex-line-too-long")]);
    }

    /// The line's own notices join the plan once, after every other notice — those of the one call whose result is
    /// kept: the named-note form when it fits, else (both note forms refused) the call without a note. The fake's
    /// notice echoes the line it answered, so the kept call is told apart from the others.
    // ADR-0420
    #[test]
    fn the_kept_lines_notices_join_the_plan_after_the_others() {
        for (refuse, calls) in [(None, 1), (Some("Engram launch note"), 3)] {
            let mut fake = Scripted::new("codex");
            fake.refuse_holding = refuse;
            fake.fit_notice = Some("codex-line-notice");
            let lines = Arc::clone(&fake.lines);
            let leaked: &'static Scripted = Box::leak(Box::new(fake));
            let w = World::with(Setup {
                backends: Arc::new(Registry::of(vec![leaked as &'static dyn SettingsView])),
                ..Setup::default()
            });
            w.put(
                "lib/P.yaml",
                &preset(&["library/rules/gone.md"], &[], &[], &[]),
            );
            let profile = with_default(agent(codex(JSON), &["library/P.yaml"], &w.at("work")));
            let plan = w.svc.check(&profile).unwrap();
            let asked = lock(&lines).clone();
            assert_eq!(asked.len(), calls, "{refuse:?}: {asked:?}");
            let kept = asked
                .last()
                .unwrap()
                .clone()
                .expect("the priming is on the line");
            assert_eq!(
                kept.contains("Engram launch note"),
                refuse.is_none(),
                "{refuse:?}: the kept call is the named form, else the one without a note: {kept}"
            );
            if refuse.is_none() {
                assert!(kept.contains("library/rules/gone.md"), "{kept}");
            }
            assert_eq!(
                plan.notices,
                [
                    skipped_item("library/rules/gone.md", &["library/P.yaml"], Some(4)),
                    Notice {
                        code: "codex-line-notice".to_owned(),
                        args: json!({ "instructions": kept }),
                        line: None,
                    }
                ],
                "{refuse:?}"
            );
        }
    }

    // ── hooks (ADR-0420) ─────────────────────────────────────────────────────────────────────────────────────────

    fn hook_json(command: &str) -> String {
        format!(
            r#"{{"hooks": {{"Stop": [{{"hooks": [{{"type": "command", "command": "{command}"}}]}}]}}}}"#
        )
    }

    /// A world whose registry is two fakes named `codex` and `claude` (JSON loads hooks, terminal names them in
    /// `<word>-hooks-omitted`); answers the codex fake too.
    fn hook_world(codex: Scripted) -> (World, &'static Scripted) {
        let codex: &'static Scripted = Box::leak(Box::new(codex));
        let claude: &'static Scripted = Box::leak(Box::new(Scripted::new("claude")));
        let w = World::with(Setup {
            backends: Arc::new(Registry::of(vec![
                codex as &'static dyn SettingsView,
                claude as &'static dyn SettingsView,
            ])),
            ..Setup::default()
        });
        (w, codex)
    }

    /// A preset's `hooks:` written by hand reaches every mode that loads hooks (both stand-ins, both modes): each plan
    /// carries the hook with no notice.
    #[test]
    fn a_hand_written_hooks_section_reaches_every_mode_that_loads_hooks() {
        let w = World::new();
        w.put("lib/hooks/notify/hooks.json", &hook_json("node x.js"));
        w.put(
            "lib/P.yaml",
            "kind: preset\nversion: 1\nhooks:\n  - library/hooks/notify\n",
        );
        for command in [claude(JSON), claude(TERMINAL), codex(JSON), codex(TERMINAL)] {
            let what = format!("{command:?}");
            let plan = w
                .svc
                .check(&agent(command, &["library/P.yaml"], &w.at("work")))
                .unwrap();
            let carried: Vec<&str> = plan.hooks.iter().map(|hook| hook.path.as_str()).collect();
            assert_eq!(carried, ["library/hooks/notify"], "{what}");
            assert_eq!(plan.hooks[0].dir, w.at("lib/hooks/notify"), "{what}");
            assert!(plan.notices.is_empty(), "{what}: {:?}", plan.notices);
        }
    }

    /// Where the mode loads hooks, the plan carries each hook the preset reaches once, in expansion order (nested
    /// presets first, then the preset's common entries, then those tagged for the agent's backend), with its folder and
    /// its `hooks` object as read; the line check gets the same hooks and the stamp covers each `hooks.json` — a change
    /// before `prepare` is `Stale`. Where the mode loads none, the plan carries none and the notice names them.
    #[test]
    fn the_plan_carries_the_hooks_a_mode_loads_in_preset_order_and_stamps_their_files() {
        let fake = Scripted::new("codex");
        let asked = Arc::clone(&fake.hook_paths);
        let (w, _) = hook_world(fake);
        for name in ["a", "b", "c", "n"] {
            w.put(&format!("lib/hooks/{name}/hooks.json"), &hook_json(name));
        }
        w.put(
            "lib/N.yaml",
            "kind: preset\nversion: 1\nhooks:\n  - library/hooks/n\n",
        );
        w.put(
            "lib/P.yaml",
            "kind: preset\nversion: 1\npresets:\n  - library/N.yaml\nhooks:\n  - {path: library/hooks/b, harness: codex}\n  - library/hooks/a\n  - library/hooks/n\n  - {path: library/hooks/c, harness: claude}\n",
        );
        let expected = ["library/hooks/n", "library/hooks/a", "library/hooks/b"];
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let plan = w.svc.check(&profile).unwrap();
        let carried: Vec<&str> = plan.hooks.iter().map(|hook| hook.path.as_str()).collect();
        assert_eq!(carried, expected);
        assert_eq!(plan.hooks[0].dir, w.at("lib/hooks/n"));
        assert_eq!(
            serde_json::Value::Object(plan.hooks[0].definition.clone()),
            json!({"Stop": [{"hooks": [{"type": "command", "command": "n"}]}]})
        );
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
        let asked = lock(&asked).clone();
        assert!(!asked.is_empty());
        assert!(asked.iter().all(|paths| paths == &expected), "{asked:?}");
        let stamped = stamp_files(&plan);
        for name in ["a", "b", "n"] {
            let file = lossy(&w.at(&format!("lib/hooks/{name}/hooks.json")));
            assert!(stamped.contains(&file), "{file}: {stamped:?}");
        }
        assert!(!stamped.contains(&lossy(&w.at("lib/hooks/c/hooks.json"))));

        w.put("lib/hooks/a/hooks.json", &hook_json("changed"));
        assert!(matches!(
            w.svc.prepare(plan, profile.id, 1),
            Err(PrepareError::Stale(_))
        ));

        let plan = w
            .svc
            .check(&agent(codex(TERMINAL), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert!(plan.hooks.is_empty());
        assert_eq!(
            plan.notices,
            [notice("codex-hooks-omitted", json!({ "hooks": expected }))]
        );
    }

    /// A hook entry whose folder holds no `hooks.json` is left out and named in the missing-item notice (ADR-0374); one
    /// whose `hooks.json` fails the shape check blocks the launch on that entry.
    #[test]
    fn a_missing_hook_is_skipped_with_a_notice_and_a_misshapen_one_blocks() {
        let (w, _) = hook_world(Scripted::new("codex"));
        w.put("lib/hooks/gone/notes.md", "no hooks.json here");
        w.put("lib/hooks/bad/hooks.json", r#"{"hooks": []}"#);
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        w.put(
            "lib/P.yaml",
            "kind: preset\nversion: 1\nhooks:\n  - library/hooks/gone\n",
        );
        let plan = w.svc.check(&profile).unwrap();
        assert!(plan.hooks.is_empty());
        assert_eq!(
            plan.notices,
            [skipped_item(
                "library/hooks/gone",
                &["library/P.yaml"],
                Some(4)
            )]
        );

        w.put(
            "lib/P.yaml",
            "kind: preset\nversion: 1\nhooks:\n  - library/hooks/bad\n",
        );
        let blocked = w.svc.check(&profile).unwrap_err();
        assert_eq!(codes(&blocked), [("broken", "hook-shape-invalid")]);
        let BlockReason::Broken { item, via, .. } = &blocked.reasons[0] else {
            panic!("{blocked:?}");
        };
        assert_eq!(
            (item.as_str(), via.as_slice()),
            ("library/hooks/bad", &["library/P.yaml".to_owned()][..])
        );
    }

    /// A real launch whose hook uses the placeholder in a folder whose path holds a `$` that does not end a component is
    /// blocked on that entry — the check refuses what the placeholder rewrite would refuse.
    // ADR-0420
    #[test]
    fn a_real_launch_blocks_on_a_hook_whose_folder_the_placeholder_rewrite_would_refuse() {
        let w = World::new();
        w.put(
            "lib/hooks/no$tify/hooks.json",
            &hook_json("node ${CLAUDE_PLUGIN_ROOT}/x.js"),
        );
        w.put(
            "lib/P.yaml",
            "kind: preset\nversion: 1\nhooks:\n  - library/hooks/no$tify\n",
        );
        let profile = agent(claude(JSON), &["library/P.yaml"], &w.at("work"));
        let blocked = w.svc.check(&profile).unwrap_err();
        assert_eq!(codes(&blocked), [("broken", "hook-path-unsafe")]);
        let BlockReason::Broken { item, reason, .. } = &blocked.reasons[0] else {
            panic!("{blocked:?}");
        };
        assert_eq!(item, "library/hooks/no$tify");
        assert_eq!(reason.args["hook"], "library/hooks/no$tify");
        assert_eq!(reason.line, Some(4));
    }

    /// A command-line refusal is carried where its `args` say: on the hook entry it names (with that hook's chain), on
    /// the settings asset it names, else — a named entry the plan does not hold too — on `command-line:<word>`'s row or
    /// that name with no chain.
    #[test]
    fn a_command_line_refusal_lands_on_the_hook_or_settings_asset_it_names() {
        let cases = [
            (
                json!({ "hook": "library/hooks/a" }),
                "library/hooks/a",
                vec!["library/P.yaml", "library/N.yaml"],
            ),
            (
                json!({ "hook": 3, "source": "library/s.yaml" }),
                "library/s.yaml",
                vec!["library/P.yaml"],
            ),
            (
                json!({ "hook": "library/hooks/zzz" }),
                "library/hooks/zzz",
                vec![],
            ),
            (json!({ "needed": 9000 }), "command-line:codex", vec![]),
        ];
        for (args, item, via) in cases {
            let mut fake = Scripted::new("codex");
            fake.refuse_holding = Some("REFUSE ME");
            fake.refusal_args = args.clone();
            let (w, _) = hook_world(fake);
            w.put("lib/hooks/a/hooks.json", &hook_json("a"));
            w.put("lib/rules/r.md", "REFUSE ME");
            w.put(
                "lib/s.yaml",
                "kind: settings\nversion: 1\ncodex:\n  args: [-x]\n",
            );
            w.put(
                "lib/N.yaml",
                "kind: preset\nversion: 1\nhooks:\n  - library/hooks/a\n",
            );
            w.put(
                "lib/P.yaml",
                "kind: preset\nversion: 1\npresets:\n  - library/N.yaml\ninstructions:\n  - library/rules/r.md\nsettings:\n  - library/s.yaml\n",
            );
            let blocked = w
                .svc
                .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
                .unwrap_err();
            let via: Vec<String> = via.iter().map(|preset| (*preset).to_owned()).collect();
            assert_eq!(
                blocked.reasons,
                [BlockReason::Broken {
                    item: item.to_owned(),
                    via,
                    reason: Reason {
                        code: "codex-line-too-long".to_owned(),
                        args,
                        line: None,
                    },
                }]
            );
        }
    }

    /// Each raw argument reaches the line with its origin at the same index — the settings asset and its field's line —
    /// and a refused value between two good ones adds neither an argument nor an origin (it blocks the launch as its
    /// asset's own problem). The plan's raw settings carry the same origin.
    // ADR-0420
    #[test]
    fn each_config_argument_carries_its_settings_asset_and_field_line() {
        let origin = |source: &str, line: u32| ConfigOrigin {
            source: source.to_owned(),
            line: Some(line),
        };
        let expected = [
            origin("library/s1.yaml", 3),
            origin("library/s1.yaml", 3),
            origin("library/s2.yaml", 4),
        ];
        let world = |settings: &[&str]| {
            let fake = Scripted::new("codex");
            let config = Arc::clone(&fake.config);
            let leaked: &'static Scripted = Box::leak(Box::new(fake));
            let w = World::with(Setup {
                backends: Arc::new(Registry::of(vec![leaked as &'static dyn SettingsView])),
                ..Setup::default()
            });
            w.put(
                "lib/s1.yaml",
                "kind: settings\nversion: 1\ncodex:\n  args: [-x, '1']\n",
            );
            w.put(
                "lib/bad.yaml",
                "kind: settings\nversion: 1\ncodex:\n  args: [-z]\n  unsafe: true\n",
            );
            w.put(
                "lib/s2.yaml",
                "kind: settings\nversion: 1\ndescription: d\ncodex:\n  args: [-y]\n",
            );
            w.put("lib/P.yaml", &preset(&[], &[], settings, &[]));
            (w, config)
        };
        let seen_lines = |config: &Arc<Mutex<Vec<(Vec<String>, Vec<ConfigOrigin>)>>>| {
            let seen = lock(config).clone();
            assert!(!seen.is_empty());
            for (args, origins) in seen {
                assert_eq!(args, ["-x", "1", "-y"]);
                assert_eq!(origins, expected);
            }
        };

        let (w, config) = world(&["library/s1.yaml", "library/bad.yaml", "library/s2.yaml"]);
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap_err();
        assert_eq!(codes(&blocked), [("broken", "codex-line-unsafe")]);
        seen_lines(&config);

        let (w, config) = world(&["library/s1.yaml", "library/s2.yaml"]);
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        seen_lines(&config);
        let raw: Vec<(&str, &str, Option<u32>)> = plan
            .raw_settings
            .iter()
            .map(|raw| (raw.preset.as_str(), raw.source.as_str(), raw.line))
            .collect();
        assert_eq!(
            raw,
            [
                ("library/P.yaml", "library/s1.yaml", Some(3)),
                ("library/P.yaml", "library/s2.yaml", Some(4))
            ]
        );
    }

    #[test]
    fn without_a_library_preset_the_root_is_not_stat_ed() {
        let w = World::new();
        let profile = with_default(agent(codex(JSON), &[], &w.at("work")));
        let plan = w.svc.check(&profile).unwrap();
        assert!(plan.include_priming);
        assert_eq!(w.ops.count("stat", &w.at("lib")), 0);
    }

    #[test]
    fn a_backend_with_no_settings_check_gets_the_noop_plan_and_kit() {
        let w = World::new();
        let shell = AgentLaunch::Program {
            program: "sh".to_owned(),
            args: Vec::new(),
        };
        let profile = agent(shell, &["library/P.yaml"], &w.at("work"));
        let plan = w.svc.check(&profile).unwrap();
        assert_eq!(plan, NoopLaunchKits.check(&profile).unwrap());
        let kit = w.svc.prepare(plan, profile.id, 1).unwrap();
        assert_eq!(kit.volatile_dir, None);
        assert!(!w.at("launch").exists());
    }

    #[test]
    fn a_built_in_that_cannot_be_read_never_blocks_and_its_notice_reaches_the_plan() {
        let w = World::with(Setup {
            priming: None,
            ..Setup::default()
        });
        let plan = w
            .svc
            .check(&with_default(agent(codex(JSON), &[], &w.at("work"))))
            .unwrap();
        assert!(!plan.include_priming);
        let told: Vec<&Notice> = plan
            .notices
            .iter()
            .filter(|notice| notice.code == BUILTIN_UNAVAILABLE)
            .collect();
        assert_eq!(told.len(), 1, "{:?}", plan.notices);
        assert_eq!(told[0].args["path"], "built-in/presets/default.yaml");
    }

    #[test]
    fn a_reference_through_a_link_inside_the_library_is_path_through_link_and_never_read() {
        let w = World::new();
        let outside = w.folder("outside", &[("a.md", "A")]);
        link_dir(&outside, &w.at("lib/linked")).unwrap();
        w.put(
            "lib/P.yaml",
            &preset(&["library/linked/a.md"], &[], &[], &[]),
        );
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap_err();
        match &blocked.reasons[..] {
            [BlockReason::Broken { item, reason, .. }] => {
                assert_eq!(
                    (item.as_str(), reason.code.as_str()),
                    ("library/linked/a.md", PATH_THROUGH_LINK)
                );
                assert_eq!(reason.line, Some(4), "the line of the reference");
            }
            other => panic!("{other:?}"),
        }
        assert!(!w.store.read_any(&outside.join("a.md")));
        assert!(!w.store.read_any(&w.at("lib/linked/a.md")));
    }

    // ── modes and the port's answers ────────────────────────────────────────────────────────────────────────────

    #[test]
    fn a_priming_only_mode_carries_no_instructions_or_skills_and_names_them_in_its_notice() {
        let w = World::new();
        w.put("lib/rules/a.md", "A");
        w.put("lib/skills/alpha/SKILL.md", &skill("alpha"));
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/a.md"], &["library/skills/alpha"], &[], &[]),
        );
        let profile = with_default(agent(codex(TERMINAL), &["library/P.yaml"], &w.at("work")));
        let plan = w.svc.check(&profile).unwrap();
        assert!(plan.instructions.is_empty() && plan.skills.is_empty());
        assert!(plan.include_priming);
        assert_eq!(
            plan.notices,
            [Reason {
                code: CODEX_TERMINAL_OMITTED.to_owned(),
                args: json!({
                    "instructions": ["library/rules/a.md"],
                    "skills": ["alpha"],
                    "skill_paths": ["library/skills/alpha"]
                }),
                line: None,
            }]
        );
        let kit = w.svc.prepare(plan, profile.id, 1).unwrap();
        let file = kit.instructions_file.expect("the priming is always a file");
        assert_eq!(fs::read_to_string(file).unwrap(), "PRIMING\n");
    }

    #[test]
    fn a_priming_the_terminal_line_cannot_carry_is_broken() {
        let w = World::with(Setup {
            priming: Some("say \"hi\""),
            ..Setup::default()
        });
        let blocked = w
            .svc
            .check(&with_default(agent(codex(TERMINAL), &[], &w.at("work"))))
            .unwrap_err();
        assert_eq!(codes(&blocked), [("broken", "codex-priming-unsafe-char")]);
        assert!(
            matches!(&blocked.reasons[..], [BlockReason::Broken { item, .. }] if item == "command-line:codex"),
            "{blocked:?}"
        );
    }

    #[test]
    fn the_working_folder_rule_judges_the_canonical_folder() {
        let w = World::new();
        let target = w.at("a&b");
        fs::create_dir_all(&target).unwrap();
        let cwd = w.at("cwd-link");
        link_dir(&target, &cwd).unwrap();
        let blocked = w.svc.check(&agent(codex(TERMINAL), &[], &cwd)).unwrap_err();
        match &blocked.reasons[..] {
            [BlockReason::Broken { item, reason, .. }] => {
                assert_eq!(reason.code, "codex-working-folder-unsafe");
                assert_eq!(item, &format!("working-folder:{}", lossy(&target)));
            }
            other => panic!("{other:?}"),
        }
    }

    /// A program never asks the registry — even one holding a view under the program word gets the noop plan (ADR-0441).
    #[test]
    fn a_program_takes_the_noop_plan_without_asking_the_registry() {
        let w = World::with(Setup {
            backends: Arc::new(Registry::builtin_like_and(vec![Scripted::new("shell")])),
            ..Setup::default()
        });
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/a.md"], &[], &[], &[]),
        );
        let shell = AgentLaunch::Program {
            program: "sh".to_owned(),
            args: Vec::new(),
        };
        let profile = agent(shell, &["library/P.yaml"], &w.at("work"));
        assert_eq!(
            w.svc.check(&profile).unwrap(),
            NoopLaunchKits.check(&profile).unwrap()
        );
    }

    /// A harness whose settings view cannot answer fails the launch check closed with one
    /// `agent-harness-unavailable` row carrying its reason — never a launch with a guessed answer (ADR-0441).
    // ADR-0441
    #[test]
    fn a_harness_whose_settings_view_does_not_answer_fails_the_check_closed() {
        let failing: Arc<dyn SettingsView> = Arc::new(crate::backends::fake::Failing("gemini"));
        let w = World::with(Setup {
            backends: Arc::new(Registry(vec![failing])),
            ..Setup::default()
        });
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/a.md"], &[], &[], &[]),
        );
        let gemini = AgentLaunch::harness("gemini", AgentOutputFormat::Terminal, Vec::new());
        let blocked = w
            .svc
            .check(&agent(gemini, &["library/P.yaml"], &w.at("work")))
            .expect_err("fails closed");
        let rows: Vec<(&str, &Value)> = blocked
            .reasons
            .iter()
            .filter_map(|row| match row {
                BlockReason::Broken { reason, .. } if reason.code == AGENT_HARNESS_UNAVAILABLE => {
                    Some((reason.code.as_str(), &reason.args))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            rows,
            [(
                AGENT_HARNESS_UNAVAILABLE,
                &json!({ "harness": "gemini", "why": "gemini busy" })
            )],
            "{blocked:?}"
        );
    }

    /// A view handed the whole folder reads every listed file before it answers (a plugin harness's host does, ADR-0438):
    ///   an unrelated file without an answer leaves the folder usable; the file the view loads without an answer — which
    ///   the view names — still makes the folder unreadable and blocks the launch.
    // ADR-0438
    #[test]
    fn only_an_unanswered_read_of_a_file_the_view_names_makes_a_folder_unreadable() {
        for (held, blocks) in [("notes.txt", false), ("RULES.md", true)] {
            let mut view = Scripted::new("gemini");
            view.reads_every_file = true;
            let w = World::with(Setup {
                backends: Arc::new(Registry(vec![Arc::new(view)])),
                waits: waits(300, 300),
                ..Setup::default()
            });
            let folder = w.folder("rules", &[("RULES.md", "r"), ("notes.txt", "n")]);
            w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
            w.ops.hold_op("read", &folder.join(held));
            let gemini = AgentLaunch::harness("gemini", JSON, Vec::new());
            let checked = w
                .svc
                .check(&agent(gemini, &["library/P.yaml"], &w.at("work")));
            assert!(
                w.ops.count("read", &folder.join(held)) > 0,
                "{held}: premise — the view read it"
            );
            match (checked, blocks) {
                (Ok(plan), false) => assert_eq!(plan.folders, [folder.clone()], "{held}"),
                (Err(blocked), true) => assert!(
                    codes(&blocked)
                        .iter()
                        .any(|(_, code)| code.contains("folder-unreadable")),
                    "{held}: {blocked:?}"
                ),
                (other, _) => panic!("{held}: {other:?}"),
            }
        }
    }

    #[test]
    fn notice_codes_come_from_the_port_of_a_backend_no_code_here_names() {
        let w = World::with(Setup {
            backends: Arc::new(Registry::builtin_like_and(vec![Scripted::new("gemini")])),
            ..Setup::default()
        });
        let folder = w.folder("rules", &[("RULES.md", "r")]);
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/a.md"], &[], &[], &[&folder]),
        );
        let gemini = AgentLaunch::harness("gemini", AgentOutputFormat::Terminal, Vec::new());
        let plan = w
            .svc
            .check(&agent(gemini, &["library/P.yaml"], &w.at("work")))
            .unwrap();
        let told: Vec<(&str, &Value)> = plan
            .notices
            .iter()
            .map(|notice| (notice.code.as_str(), &notice.args))
            .collect();
        assert_eq!(
            told,
            [
                (
                    "gemini-omitted",
                    &json!({ "instructions": ["library/rules/a.md"], "skills": [], "skill_paths": [] })
                ),
                (
                    "gemini-folder-omitted",
                    &json!({ "folder": lossy(&folder), "items": ["RULES.md"] })
                ),
            ]
        );
        assert!(plan.instructions.is_empty());
    }

    /// A harness that reads its folder entries itself (the claude stand-in) gets the folder, carries no source from it
    /// and lists nothing.
    #[test]
    fn a_harness_that_reads_its_folders_itself_carries_no_folder_source_and_lists_nothing() {
        let w = World::new();
        let folder = w.folder("rules", &[("CLAUDE.md", "c")]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let plan = w
            .svc
            .check(&agent(claude(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert!(plan.instructions.is_empty(), "{:?}", plan.instructions);
        assert_eq!(plan.folders, [folder.clone()]);
        assert_eq!(w.ops.count("list", &folder), 0);
    }

    #[test]
    fn listing_notices_name_a_cut_and_skipped_entries_and_do_not_block() {
        let w = World::with(Setup {
            list_cap: 2,
            ..Setup::default()
        });
        let folder = w.folder(
            "rules",
            &[("a.txt", ""), ("b.txt", ""), ("c.txt", ""), ("d.txt", "")],
        );
        lock(&w.ops.state)
            .skipped
            .insert(folder.clone(), vec!["sub".to_owned()]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert_eq!(
            plan.notices,
            [
                notice(
                    FOLDER_LISTING_SKIPPED,
                    json!({ "folder": lossy(&folder), "paths": ["sub"] })
                ),
                notice(FOLDER_LISTING_PARTIAL, json!({ "folder": lossy(&folder) })),
            ]
        );
    }

    // ── folder entries: the required phase ──────────────────────────────────────────────────────────────────────

    #[test]
    fn an_unreachable_folder_blocks_the_launch_with_one_line() {
        let w = World::with(Setup {
            waits: waits(2_000, 300),
            ..Setup::default()
        });
        let folder = w.folder("rules", &[]);
        w.ops.hold(&folder);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let scope = w.svc.begin_launch();
        let blocked = w
            .svc
            .check_in(
                &scope,
                &agent(codex(JSON), &["library/P.yaml"], &w.at("work")),
                &CallCtx::capped(),
            )
            .unwrap_err();
        match &blocked.reasons[..] {
            [BlockReason::Broken { item, reason, .. }] => {
                assert_eq!(item, &folder_item(&folder));
                assert_eq!(reason.code, "folder-unreadable");
                assert_eq!(reason.args["why"], TIMEOUT);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            left(&scope).0,
            Duration::ZERO,
            "the held stat took the whole budget"
        );
    }

    #[test]
    fn a_held_file_read_in_a_folder_entry_blocks_it_and_the_check_ends_inside_the_budget() {
        let w = World::with(Setup {
            waits: waits(2_000, 300),
            ..Setup::default()
        });
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        w.ops.hold(&folder.join("AGENTS.md"));
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let began = Instant::now();
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap_err();
        assert!(began.elapsed() < ms(2_000 + 1_000), "{:?}", began.elapsed());
        match &blocked.reasons[..] {
            [BlockReason::Broken { item, reason, .. }] => {
                assert_eq!(item, &folder_item(&folder));
                assert_eq!(reason.code, "folder-unreadable");
                assert_eq!(reason.args["why"], TIMEOUT);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_read_whose_worker_failed_blocks_its_folder_like_one_that_did_not_answer() {
        let w = World::new();
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        lock(&w.ops.state).panics.insert(folder.join("AGENTS.md"));
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap_err();
        match &blocked.reasons[..] {
            [BlockReason::Broken { item, reason, .. }] => {
                assert_eq!(item, &folder_item(&folder));
                assert_eq!(reason.code, "folder-unreadable");
                assert_eq!(reason.args["why"], "worker panicked");
            }
            other => panic!("{other:?}"),
        }
    }

    /// A file below a codex folder entry that the port cannot read (an access error, not a timeout) is named in that
    /// folder's `folder-listing-skipped` notice after the listing's own skips, and the launch goes on (ADR-0387).
    #[test]
    fn an_unreadable_file_below_a_folder_entry_is_named_and_the_launch_goes_on() {
        let w = World::new();
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        lock(&w.ops.state)
            .unreadable_files
            .insert(folder.join("AGENTS.md"));
        lock(&w.ops.state)
            .skipped
            .insert(folder.clone(), vec!["sub".to_owned()]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert_eq!(
            plan.notices,
            [notice(
                FOLDER_LISTING_SKIPPED,
                json!({ "folder": lossy(&folder), "paths": ["sub", "AGENTS.md"] })
            )]
        );
        assert_eq!(plan.folders, [folder]);
        assert!(
            plan.instructions.is_empty(),
            "the unread file is not carried"
        );
    }

    // ADR-0426: the dry check (`agent.launchBlocks`) hands off no catalog merge — its fresh observation of an attached
    //   library preset would ring `library-changed`, which refetches the check; a launch's check hands one off.
    #[test]
    fn a_dry_check_hands_off_no_catalog_merge_and_rings_no_change() {
        let w = World::with(Setup {
            merges: Merges::Defer,
            ..Setup::default()
        });
        w.put("lib/P.yaml", &preset(&["library/a.md"], &[], &[], &[]));
        w.put("lib/a.md", "a");
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let changes = w.svc.count_changes();

        w.svc.dry_check(&profile).expect("no block");
        assert!(w.spawn.take_deferred().is_empty(), "no merge handed off");
        assert_eq!(changes.load(Ordering::SeqCst), 0, "no change rang");

        w.svc.check(&profile).expect("no block");
        let merges = w.spawn.take_deferred();
        assert_eq!(
            merges.len(),
            1,
            "premise: a launch's check hands its merge off"
        );
        for merge in merges {
            merge();
        }
        assert!(
            changes.load(Ordering::SeqCst) >= 1,
            "premise: that merge rings"
        );
    }

    // ADR-0360 decision 4: a dry check's library reads run on its read budget — a held store read answers a
    //   `library-read-failed` row once the budget is spent instead of holding the call.
    #[test]
    fn a_dry_check_answers_within_its_read_budget_while_a_store_read_is_held() {
        // No built-in mount: the load-time overlap check of two mounts would spend the short budget first.
        let w = World::with(Setup {
            merges: Merges::Defer,
            read_limit: ms(100),
            priming: None,
            ..Setup::default()
        });
        let p_yaml = w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        *lock(&w.store.probe) = Some(Box::new(move |path: &Path| {
            if path == p_yaml {
                let _ = lock(&held).recv();
            }
        }));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let (svc, checked) = (Arc::clone(&w.svc), profile.clone());
        let (answered, answer) = mpsc::channel();
        thread::spawn(move || answered.send(svc.dry_check(&checked)));

        let blocked = answer
            .recv_timeout(Duration::from_secs(20))
            .expect("the dry check answered while the read is held")
            .expect_err("an unread preset blocks");
        drop(release);
        let [BlockReason::Broken { item, reason, .. }] = blocked.reasons.as_slice() else {
            panic!("{blocked:?}")
        };
        assert_eq!(
            (item.as_str(), reason.code.as_str()),
            ("library/P.yaml", LIBRARY_READ_FAILED)
        );
        assert_eq!(reason.args["why"], TIMEOUT);
    }

    // ADR-0360 decision 4: a dry check's link probe of a not-found row runs on its read budget too — a held probe
    //   answers a `library-read-failed` row instead of holding the call.
    #[test]
    fn a_dry_checks_link_probe_answers_within_its_read_budget_while_held() {
        // No built-in mount: the load-time overlap check of two mounts would spend the short budget first.
        let w = World::with(Setup {
            merges: Merges::Defer,
            read_limit: ms(100),
            priming: None,
            ..Setup::default()
        });
        w.put("lib/P.yaml", &preset(&["library/gone.md"], &[], &[], &[]));
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        *lock(&w.store.link_probe) = Some(Box::new(move |_: &Path| {
            let _ = lock(&held).recv();
        }));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let (svc, checked) = (Arc::clone(&w.svc), profile.clone());
        let (answered, answer) = mpsc::channel();
        thread::spawn(move || answered.send(svc.dry_check(&checked)));

        let blocked = answer
            .recv_timeout(Duration::from_secs(20))
            .expect("the dry check answered while the probe is held")
            .expect_err("an unprobed row blocks");
        drop(release);
        let [BlockReason::Broken { item, reason, .. }] = blocked.reasons.as_slice() else {
            panic!("{blocked:?}")
        };
        assert_eq!(
            (item.as_str(), reason.code.as_str()),
            ("library/gone.md", LIBRARY_READ_FAILED)
        );
        assert!(
            w.store.first_links.load(Ordering::SeqCst) >= 1,
            "the probe started"
        );
    }

    // ADR-0360 decision 4: a dry check asked again while the worker of its scan is still held joins that worker — the
    //   timed-out worker runs on, and no second one starts for the same range.
    #[test]
    fn a_repeated_dry_check_joins_its_held_scan_instead_of_starting_another() {
        let w = World::with(Setup {
            merges: Merges::Defer,
            read_limit: ms(100),
            ..Setup::default()
        });
        let p_yaml = w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        let scans = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&scans);
        *lock(&w.store.probe) = Some(Box::new(move |path: &Path| {
            if path == p_yaml {
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = lock(&held).recv();
            }
        }));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));

        for _ in 0..2 {
            w.svc
                .dry_check(&profile)
                .expect_err("an unread preset blocks");
        }
        drop(release);
        w.spawn.workers_done();
        assert_eq!(
            scans.load(Ordering::SeqCst),
            1,
            "one worker read the held range"
        );
    }

    // ADR-0360 decision 4: a dry check asked again while its link probe is still held joins that probe's worker.
    #[test]
    fn a_repeated_dry_check_joins_its_held_link_probe_instead_of_starting_another() {
        // No built-in mount: the load-time overlap check of two mounts would spend the short budget first.
        let w = World::with(Setup {
            merges: Merges::Defer,
            read_limit: ms(100),
            priming: None,
            ..Setup::default()
        });
        w.put("lib/P.yaml", &preset(&["library/gone.md"], &[], &[], &[]));
        let (release, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        *lock(&w.store.link_probe) = Some(Box::new(move |_: &Path| {
            let _ = lock(&held).recv();
        }));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));

        for _ in 0..2 {
            w.svc
                .dry_check(&profile)
                .expect_err("an unprobed row blocks");
        }
        drop(release);
        w.spawn.workers_done();
        assert_eq!(
            w.store.first_links.load(Ordering::SeqCst),
            1,
            "one worker probed the held path"
        );
    }

    #[test]
    fn folder_io_runs_with_the_library_lock_released() {
        let w = World::with(Setup {
            merges: Merges::Defer,
            ..Setup::default()
        });
        let held = Arc::new(AtomicBool::new(false));
        let probe = |svc: std::sync::Weak<LibraryService>, held: Arc<AtomicBool>| {
            move || {
                if let Some(svc) = svc.upgrade() {
                    if svc.gate.lib().try_write().is_err() {
                        held.store(true, Ordering::SeqCst);
                    }
                }
            }
        };
        let on_ops = probe(Arc::downgrade(&w.svc), Arc::clone(&held));
        *lock(&w.ops.probe) = Some(Box::new(move |_: &Path| on_ops()));
        let on_store = probe(Arc::downgrade(&w.svc), Arc::clone(&held));
        *lock(&w.store.probe) = Some(Box::new(move |_: &Path| on_store()));
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        w.put(
            "lib/P.yaml",
            &preset(&["library/gone.md"], &[], &[], &[&folder]),
        );
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        // ADR-0387: the missing instruction is skipped, after its link probe.
        let plan = w.svc.check(&profile).unwrap();
        assert_eq!(
            plan.notices,
            [skipped_item(
                "library/gone.md",
                &["library/P.yaml"],
                Some(4)
            )]
        );
        assert!(
            w.store.first_links.load(Ordering::SeqCst) >= 1,
            "the link probe ran"
        );
        assert!(w.ops.ops("canonical") > 0, "the advisory phase ran");
        // With the file back, the check carries it, under the probe too.
        w.put("lib/gone.md", "back");
        let plan = w.svc.check(&profile).unwrap();
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
        assert!(w.ops.ops("stat") > 0 && w.ops.ops("list") > 0 && w.ops.ops("read") > 0);
        assert!(
            w.store.read_any(&w.at("lib/P.yaml")),
            "the overlay read ran"
        );
        assert!(
            !held.load(Ordering::SeqCst),
            "an IO op ran under the library lock"
        );
    }

    #[test]
    fn a_write_lock_held_across_the_overlay_step_charges_nothing_to_the_budget() {
        let w = World::with(Setup {
            merges: Merges::Defer,
            ..Setup::default()
        });
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        let p_yaml = w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        // The overlay's read of the preset waits for the test to hold the write lock: the check then needs the read
        // lock of step 4 next.
        let (reached, at_overlay) = mpsc::channel();
        let (go, wait_go) = mpsc::channel::<()>();
        let wait_go = Mutex::new(wait_go);
        let fired = AtomicBool::new(false);
        *lock(&w.store.probe) = Some(Box::new(move |path: &Path| {
            if path == p_yaml && !fired.swap(true, Ordering::SeqCst) {
                reached.send(()).unwrap();
                lock(&wait_go).recv().unwrap();
            }
        }));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let scope = w.svc.begin_launch();
        let (svc, in_scope) = (Arc::clone(&w.svc), scope.clone());
        let (answered, answer) = mpsc::channel();
        thread::spawn(move || answered.send(svc.check_in(&in_scope, &profile, &CallCtx::capped())));
        ack(&at_overlay);
        let guard = w
            .svc
            .gate
            .lib()
            .try_write()
            .expect("the check holds no library lock here");
        go.send(()).unwrap();
        assert!(
            answer.recv_timeout(ms(2_000)).is_err(),
            "the check needs the read lock"
        );
        drop(guard);
        let plan = answer
            .recv_timeout(Duration::from_secs(20))
            .expect("the check answers once the lock is free")
            .unwrap();
        assert_eq!(plan.folders, [folder]);
        let (required, _) = left(&scope);
        assert!(
            required > ms(10_000 - 1_000),
            "the 2 s lock wait was charged: {required:?} left"
        );
    }

    #[test]
    fn a_check_completes_while_a_scan_is_held_at_the_gate() {
        let w = World::new();
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        w.store.hold_whole_scans(true);
        let svc = Arc::clone(&w.svc);
        let refresh = thread::spawn(move || svc.refresh(None));
        w.store.wait_parked();
        w.svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        w.store.hold_whole_scans(false);
        refresh.join().unwrap();
    }

    // ── the advisory phase ──────────────────────────────────────────────────────────────────────────────────────

    /// B30: a check a ② row already blocks does not run the advisory phase and judges the working folder as spelled (its stat
    /// came first — ADR-0583); a skipped row does not block, so with only that the advisory phase runs (ADR-0387).
    #[test]
    fn a_blocked_check_skips_the_advisory_phase_and_judges_the_working_folder_as_spelled() {
        // No built-in mount: the load-time overlap check of two mounts would canonicalize them.
        let w = World::with(Setup {
            priming: None,
            ..Setup::default()
        });
        let target = w.folder("plain", &[]);
        let cwd = w.at("x&y");
        link_dir(&target, &cwd).unwrap();
        w.ops.hold_op("canonical", &cwd);
        w.put("lib/bad.yaml", "kind: settings\nversion: [\n");
        w.put(
            "lib/P.yaml",
            &preset(&["library/gone.md"], &[], &["library/bad.yaml"], &[]),
        );
        let blocked = w
            .svc
            .check(&agent(codex(TERMINAL), &["library/P.yaml"], &cwd))
            .unwrap_err();
        assert_eq!(
            codes(&blocked),
            [
                ("broken", "yaml-syntax"),
                ("broken", "codex-working-folder-unsafe")
            ],
            "the canonical folder would pass the rule"
        );
        assert_eq!(w.ops.ops("canonical"), 0);
        assert_eq!(w.ops.ops("list"), 0);

        let skips_only = World::new();
        skips_only.put("lib/P.yaml", &preset(&["library/gone.md"], &[], &[], &[]));
        let cwd = skips_only.at("work");
        skips_only
            .svc
            .check(&agent(codex(TERMINAL), &["library/P.yaml"], &cwd))
            .unwrap();
        assert_eq!(
            skips_only.ops.count("canonical", &cwd),
            1,
            "the advisory phase ran"
        );
    }

    #[test]
    fn an_unanswered_working_folder_launches_on_the_profiles_spelling_with_no_notice() {
        let w = World::with(Setup {
            waits: waits(10_000, 300),
            ..Setup::default()
        });
        let native = w.at("home/.agents/skills");
        w.put("home/.agents/skills/zeta/SKILL.md", &skill("zeta"));
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let cwd = w.at("work");
        w.ops.hold_op("canonical", &cwd);
        let scope = w.svc.begin_launch();
        let plan = w
            .svc
            .check_in(
                &scope,
                &agent(codex(JSON), &["library/P.yaml"], &cwd),
                &CallCtx::capped(),
            )
            .unwrap();
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
        assert_eq!(
            plan.folders,
            [folder.clone()],
            "no ① line for the healthy folder"
        );
        assert_eq!(
            w.ops.count("list", &native),
            0,
            "native roots are not looked for"
        );
        assert_eq!(w.svc.working_folder(&scope, &cwd), cwd);
        assert_eq!(
            w.ops.count("canonical", &cwd),
            1,
            "the decided folder is reused"
        );
    }

    /// The row of a launch refused because `cwd` is not there.
    fn gone_row(cwd: &Path, why: &str) -> BlockReason {
        BlockReason::Broken {
            item: format!("working-folder:{}", lossy(cwd)),
            via: Vec::new(),
            reason: Reason {
                code: "working-folder-not-found".to_owned(),
                args: json!({ "cwd": lossy(cwd), "why": why }),
                line: None,
            },
        }
    }

    fn program(args: &[&str]) -> AgentLaunch {
        AgentLaunch::Program {
            program: std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        }
    }

    /// Every kind of agent is refused with the one row, in the launch check and in the dry one: a program, a harness nobody
    /// knows, codex and claude in both modes; a missing folder and a file in its place.
    // ADR-0583
    #[test]
    fn a_working_folder_that_is_not_there_refuses_every_kind_of_agent() {
        let w = World::new();
        let gone = w.at("gone");
        let taken = w.put("taken", "a file");
        for command in [
            program(&[]),
            AgentLaunch::harness("nobody", TERMINAL, Vec::new()),
            codex(TERMINAL),
            codex(JSON),
            claude(TERMINAL),
            claude(JSON),
        ] {
            for (cwd, why) in [(&gone, "missing"), (&taken, "not a folder")] {
                let profile = agent(command.clone(), &[], cwd);
                for checked in [w.svc.check(&profile), w.svc.dry_check(&profile)] {
                    let blocked = checked.expect_err("refused");
                    assert_eq!(blocked.reasons, [gone_row(cwd, why)], "{command:?}");
                    assert_eq!(blocked.launch_only, blocked.reasons, "{command:?}");
                }
            }
            w.svc
                .check(&agent(command.clone(), &[], &w.at("work")))
                .unwrap_or_else(|e| panic!("premise: {command:?} passes in a folder: {e}"));
        }
        assert_eq!(w.ops.count("canonical", &gone), 0, "no advisory phase");
    }

    /// The row stands beside what else the launch met, at every refusing exit of the check, and is the only launch-only one of
    /// them the folder adds; the harness's own rule is not asked about a folder that is not there.
    // ADR-0583
    #[test]
    fn a_missing_working_folder_stands_beside_the_other_rows_of_the_launch() {
        // A name the codex terminal line cannot carry: in a folder that is there it is a row of its own.
        let w = World::new();
        let cwd = w.at("a&b");
        w.put("lib/bad.yaml", "kind: settings\nversion: [\n");
        w.put("lib/P.yaml", &preset(&[], &[], &["library/bad.yaml"], &[]));
        let profile = agent(codex(TERMINAL), &["library/P.yaml"], &cwd);
        let blocked = w.svc.check(&profile).unwrap_err();
        assert_eq!(
            codes(&blocked),
            [
                ("broken", "yaml-syntax"),
                ("broken", "working-folder-not-found")
            ]
        );
        assert_eq!(blocked.launch_only, [gone_row(&cwd, "missing")]);
        fs::create_dir_all(&cwd).unwrap();
        assert_eq!(
            codes(&w.svc.check(&profile).unwrap_err()),
            [
                ("broken", "yaml-syntax"),
                ("broken", "codex-working-folder-unsafe")
            ],
            "premise"
        );

        let w = World::new();
        lock(&w.ops.state).denied.insert(w.at("lib"));
        let cwd = w.at("gone");
        let blocked = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &cwd))
            .unwrap_err();
        assert_eq!(
            codes(&blocked),
            [
                ("broken", "working-folder-not-found"),
                ("library", crate::LIBRARY_UNAVAILABLE)
            ]
        );
        assert_eq!(blocked.launch_only, [gone_row(&cwd, "missing")]);

        let w = World::with(Setup {
            backends: loading(false),
            ..Setup::default()
        });
        let cwd = w.at("gone");
        let blocked = w.svc.check(&agent(codex(JSON), &[], &cwd)).unwrap_err();
        assert_eq!(
            codes(&blocked),
            [
                ("broken", AGENT_HARNESS_UNAVAILABLE),
                ("broken", "working-folder-not-found")
            ]
        );
        assert_eq!(blocked.launch_only.len(), 2, "{blocked:?}");
    }

    /// A stat that does not say the folder is absent refuses nothing: no answer in time (spending none of the folder entries'
    /// budget), an access error, and "not found" on a share that is not reachable — but "not found" on one that is refuses.
    // ADR-0387
    // ADR-0583
    #[test]
    fn a_working_folder_without_a_clear_answer_does_not_refuse() {
        let w = World::with(Setup {
            waits: waits(10_000, 300),
            ..Setup::default()
        });
        let cwd = w.at("gone");
        w.ops.hold_op("stat", &cwd);
        for command in [program(&[]), codex(TERMINAL)] {
            let scope = w.svc.begin_launch();
            w.svc
                .check_in(&scope, &agent(command, &[], &cwd), &CallCtx::capped())
                .expect("a folder that does not answer is not missing");
            assert_eq!(left(&scope).0, ms(10_000), "the required budget is whole");
        }

        let w = World::new();
        let cwd = w.at("locked");
        lock(&w.ops.state).denied.insert(cwd.clone());
        w.svc.check(&agent(program(&[]), &[], &cwd)).unwrap();

        /// Everything under a `share` folder is on a network share rooted there.
        fn share_of(path: &Path) -> Option<PathBuf> {
            path.ancestors()
                .find(|folder| folder.file_name().is_some_and(|name| name == "share"))
                .map(Path::to_path_buf)
        }
        let w = World::with(Setup {
            share_root: Some(share_of),
            ..Setup::default()
        });
        let profile = agent(program(&[]), &[], &w.at("share/gone"));
        w.svc
            .check(&profile)
            .expect("the share is not reachable, so nothing says the folder is absent");
        fs::create_dir_all(w.at("share")).unwrap();
        assert_eq!(
            w.svc.check(&profile).unwrap_err().reasons,
            [gone_row(&profile.cwd, "missing")]
        );
    }

    /// A start, new and resumed, of every kind: refused before an incarnation, no process, and the row
    /// is kept, so the roster summary the page draws from says why.
    // ADR-0583
    #[test]
    fn a_start_in_a_missing_working_folder_starts_nothing_and_keeps_its_row() {
        use engram_dashboard_agent::manager::NoticeDelivery;
        use engram_dashboard_agent::profile::SpawnMode;

        for command in [
            program(&["--list"]),
            codex(TERMINAL),
            codex(JSON),
            claude(TERMINAL),
            claude(JSON),
        ] {
            for mode in [SpawnMode::Fresh, SpawnMode::Resume] {
                let w = World::new();
                let cwd = w.at("gone");
                let profile = agent(command.clone(), &[], &cwd);
                let (manager, profiles) = manager_over(&w);
                profiles.try_upsert(profile.clone()).unwrap();
                let epoch = profiles.get(profile.id).unwrap().epoch;

                let refused =
                    manager.activate_profile_reporting(&profile, mode, NoticeDelivery::Withheld);

                assert_eq!(
                    blocked_folder(&refused.expect_err("refused")),
                    (
                        format!("working-folder:{}", lossy(&cwd)),
                        "working-folder-not-found".to_owned()
                    ),
                    "{command:?} {mode:?}"
                );
                assert!(manager.list_agents().is_empty(), "{command:?} {mode:?}");
                let after = profiles.get(profile.id).unwrap();
                assert_eq!(after.epoch, epoch, "no incarnation: {command:?} {mode:?}");
                assert_eq!(after.last_refusal, [gone_row(&cwd, "missing")]);
                let summary = summary_of(&w, profile.id);
                assert_eq!(summary.severity, "blocked", "{summary:?}");
                assert_eq!(
                    summary
                        .last_refusal
                        .iter()
                        .map(|row| (row.item.as_deref(), row.code.as_str()))
                        .collect::<Vec<_>>(),
                    [(
                        Some(format!("working-folder:{}", lossy(&cwd)).as_str()),
                        "working-folder-not-found"
                    )]
                );
            }
        }
    }

    /// Once `agent.setWorkspace` set a folder that is there, nothing says the agent cannot start: the summary and the last failure
    /// are what the page draws the mark from.
    // ADR-0583
    #[test]
    fn a_changed_working_folder_takes_the_refusal_of_the_old_one_off_the_summary() {
        let w = World::new();
        let profile = agent(program(&["--list"]), &[], &w.at("gone"));
        refused_start(&w, &profile);
        assert_eq!(summary_of(&w, profile.id).severity, "blocked", "premise");

        let (manager, profiles) = manager_over(&w);
        manager
            .try_set_workspace(profile.id, &lossy(&w.at("work")))
            .expect("asleep and never conversed");

        let summary = summary_of(&w, profile.id);
        assert_eq!(summary.severity, "none", "{summary:?}");
        assert!(summary.last_refusal.is_empty(), "{summary:?}");
        assert_eq!(profiles.get(profile.id).unwrap().last_failure, None);
    }

    /// A create in a folder that is not there is refused before the add, a program's too.
    // ADR-0348
    // ADR-0583
    #[test]
    fn a_create_in_a_missing_working_folder_registers_nothing() {
        use engram_dashboard_agent::manager::NoticeDelivery;

        for command in [program(&["--list"]), claude(JSON), codex(TERMINAL)] {
            let w = World::new();
            let (manager, profiles) = manager_over(&w);
            let profile = agent(command.clone(), &[], &w.at("gone"));

            let refused = manager
                .create_and_activate(&profile, NoticeDelivery::Withheld, &|_| true)
                .expect_err("refused");

            assert_eq!(
                blocked_folder(&refused.error).1,
                "working-folder-not-found",
                "{command:?}"
            );
            assert!(!refused.created, "{command:?}");
            assert!(profiles.get(profile.id).is_none(), "{command:?}");
            assert!(manager.list_agents().is_empty(), "{command:?}");
        }
    }

    /// The folder is looked at again at every start: one that came back starts the agent, and that start clears the kept row and
    /// the last failure. The program is this test binary, which lists its tests and ends.
    // ADR-0583
    #[test]
    fn a_working_folder_that_comes_back_starts_the_agent_and_clears_the_record() {
        use engram_dashboard_agent::profile::SpawnMode;

        let w = World::new();
        let cwd = w.at("gone");
        let profile = agent(program(&["--list"]), &[], &cwd);
        let (_, after) = refused_start(&w, &profile);
        assert_eq!(after.last_refusal.len(), 1, "premise");
        assert!(after.last_failure.is_some(), "premise");
        fs::create_dir_all(&cwd).unwrap();

        let (manager, profiles) = manager_over(&w);
        manager
            .activate_profile(&profile, SpawnMode::Fresh)
            .expect("starts in the folder that came back");

        let after = profiles.get(profile.id).unwrap();
        assert!(after.last_refusal.is_empty(), "{:?}", after.last_refusal);
        assert_eq!(after.last_failure, None);
        manager.shutdown_all();
    }

    #[test]
    fn working_folder_reuses_the_decided_folder_and_asks_once_for_another() {
        let w = World::new();
        let cwd = w.at("work");
        let other_target = w.folder("other", &[]);
        let other = w.at("other-link");
        link_dir(&other_target, &other).unwrap();
        let scope = w.svc.begin_launch();
        w.svc
            .check_in(
                &scope,
                &agent(codex(TERMINAL), &[], &cwd),
                &CallCtx::capped(),
            )
            .unwrap();
        assert_eq!(w.svc.working_folder(&scope, &cwd), cwd);
        assert_eq!(w.ops.count("canonical", &cwd), 1);
        assert_eq!(w.svc.working_folder(&scope, &other), other_target);
        assert_eq!(w.ops.count("canonical", &other), 1);
    }

    #[test]
    fn the_backends_own_skill_roots_are_found_from_the_canonical_working_folder() {
        let w = World::new();
        fs::create_dir_all(w.at("proj/.git")).unwrap();
        w.put("proj/.agents/skills/gamma/SKILL.md", &skill("gamma"));
        let sub = w.folder("proj/sub", &[]);
        let cwd = w.at("cwd-link");
        link_dir(&sub, &cwd).unwrap();
        w.put("lib/skills/gamma/SKILL.md", &skill("gamma"));
        w.put(
            "lib/P.yaml",
            &preset(&[], &["library/skills/gamma"], &[], &[]),
        );
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &cwd))
            .unwrap();
        let mut paths = vec![
            lossy(&w.at("lib/skills/gamma")),
            lossy(&w.at("proj/.agents/skills/gamma")),
        ];
        paths.sort();
        assert_eq!(
            plan.notices,
            [notice(
                CODEX_SAME_NAME_SKILLS,
                json!({ "name": "gamma", "paths": paths })
            )]
        );
    }

    #[test]
    fn same_name_skills_in_two_roots_give_one_notice_and_an_alias_of_a_root_is_the_same_place() {
        let w = World::new();
        let a = w.folder(
            "rules-a",
            &[(".agents/skills/omega/SKILL.md", &skill("omega"))],
        );
        let c = w.folder(
            "rules-c",
            &[(".agents/skills/omega/SKILL.md", &skill("omega"))],
        );
        let d = w.folder("rules-d", &[("AGENTS.md", "no skills")]);
        let b = w.at("rules-b");
        link_dir(&a, &b).unwrap();
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&a, &b, &c, &d]));
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        let paths = [
            lossy(&a.join(".agents").join("skills").join("omega")),
            lossy(&c.join(".agents").join("skills").join("omega")),
        ];
        assert_eq!(
            plan.notices,
            [notice(
                CODEX_SAME_NAME_SKILLS,
                json!({ "name": "omega", "paths": paths })
            )]
        );
        assert_eq!(
            [&a, &b, &c, &d].map(|root| w.ops.count("canonical", root)),
            [1, 1, 1, 0],
            "only roots with skills are canonicalized"
        );
    }

    #[test]
    fn two_spellings_of_one_skill_folder_are_one_place() {
        // Only a case-insensitive file system has two spellings of one folder.
        if path_key(Path::new("A")) != path_key(Path::new("a")) {
            return;
        }
        // No built-in mount: the load-time overlap check of two mounts would canonicalize the library place too.
        let w = World::with(Setup {
            priming: None,
            ..Setup::default()
        });
        w.put("lib/skills/alpha/SKILL.md", &skill("alpha"));
        w.put(
            "lib/P.yaml",
            &preset(&[], &["library/skills/ALPHA"], &[], &[]),
        );
        let mut profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        // The backend's own fixed root `<CODEX_HOME>/skills` is then the library's `skills` folder.
        profile.env = vec![("CODEX_HOME".to_owned(), lossy(&w.at("lib")))];
        let plan = w.svc.check(&profile).unwrap();
        assert_eq!(
            plan.skills[0].dir,
            w.at("lib/skills/ALPHA"),
            "the reference spelling"
        );
        assert_eq!(
            w.ops.count("list", &w.at("lib/skills")),
            1,
            "the native root was read"
        );
        assert_eq!(
            w.ops.count("canonical", &w.at("lib")),
            1,
            "the library place was compared"
        );
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
    }

    #[test]
    fn a_skill_md_directly_in_a_skill_root_is_one_place_seen_from_two_roots() {
        let w = World::new();
        let cwd = w.folder("work", &[(".agents/skills/SKILL.md", &skill("omega"))]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&cwd]));
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &cwd))
            .unwrap();
        let native = cwd.join(".agents").join("skills");
        assert_eq!(w.ops.count("list", &native), 1, "the native root was read");
        assert_eq!(w.ops.count("canonical", &native), 1, "and compared");
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
    }

    #[test]
    fn a_root_whose_canonical_path_is_unknown_is_left_out_never_compared_by_its_spelling() {
        let w = World::with(Setup {
            waits: waits(10_000, 3_000),
            ..Setup::default()
        });
        let a = w.folder(
            "rules-a",
            &[(".agents/skills/omega/SKILL.md", &skill("omega"))],
        );
        let b = w.at("rules-b");
        link_dir(&a, &b).unwrap();
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&a, &b]));
        w.ops.hold_op("canonical", &b);
        let plan = w
            .svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert_eq!(
            (w.ops.count("canonical", &a), w.ops.count("canonical", &b)),
            (1, 1)
        );
        assert!(plan.notices.is_empty(), "{:?}", plan.notices);
    }

    #[test]
    fn a_hung_native_root_waits_for_the_required_phase_and_spends_only_advisory_time() {
        // No built-in mount: the load-time overlap check of two mounts would canonicalize them.
        let w = World::with(Setup {
            waits: waits(10_000, 3_000),
            priming: None,
            ..Setup::default()
        });
        let native = w.at("home/.agents/skills");
        fs::create_dir_all(&native).unwrap();
        w.ops.hold(&native);
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        w.ops.hold_op("list", &folder);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let scope = w.svc.begin_launch();
        let (svc, in_scope) = (Arc::clone(&w.svc), scope.clone());
        let check = thread::spawn(move || svc.check_in(&in_scope, &profile, &CallCtx::capped()));
        w.ops.wait_started("list", &folder);
        assert_eq!(
            (w.ops.ops("canonical"), w.ops.count("list", &native)),
            (0, 0),
            "nothing advisory while the required listing runs"
        );
        w.ops.release_op("list", &folder);
        let plan = check.join().unwrap().unwrap();
        assert_eq!(plan.folders, [folder.clone()]);
        let calls = lock(&w.ops.state).calls.clone();
        let last_required = calls
            .iter()
            .rposition(|(op, path)| *op == "read" && path == &folder.join("AGENTS.md"))
            .unwrap();
        let native_asked = calls
            .iter()
            .position(|(op, path)| *op == "list" && path == &native)
            .expect("the native root is asked on the advisory allowance");
        assert!(
            native_asked > last_required,
            "advisory only after the required phase"
        );
        let (required, advisory) = left(&scope);
        assert_eq!(
            advisory,
            Duration::ZERO,
            "the hung root spent the allowance"
        );
        assert!(
            required > ms(10_000 - 1_500),
            "the 3 s advisory wait was charged to the required budget: {required:?} left"
        );
    }

    // ── one launch, one scope ───────────────────────────────────────────────────────────────────────────────────

    #[test]
    fn one_scope_asks_each_folder_once_across_two_checks_and_the_prepare() {
        let w = World::new();
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let scope = w.svc.begin_launch();
        w.svc
            .check_in(&scope, &profile, &CallCtx::capped())
            .unwrap();
        let plan = w
            .svc
            .check_in(&scope, &profile, &CallCtx::capped())
            .unwrap();
        w.svc.prepare_in(&scope, plan, profile.id, 1).unwrap();
        let agents_md = folder.join("AGENTS.md");
        assert_eq!(
            (
                w.ops.count("stat", &folder),
                w.ops.count("list", &folder),
                w.ops.count("canonical", &w.at("work")),
            ),
            (1, 1, 1)
        );
        assert_eq!(
            w.ops.count("read", &agents_md),
            2,
            "one read by the checks, one fresh by prepare"
        );
    }

    #[test]
    fn an_advisory_phase_that_spent_its_allowance_leaves_the_required_budget_whole() {
        let w = World::with(Setup {
            waits: waits(4_000, 1_500),
            ..Setup::default()
        });
        let native = w.at("home/.agents/skills");
        fs::create_dir_all(&native).unwrap();
        w.ops.hold(&native);
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let scope = w.svc.begin_launch();
        w.svc
            .check_in(&scope, &profile, &CallCtx::capped())
            .unwrap();
        let plan = w
            .svc
            .check_in(&scope, &profile, &CallCtx::capped())
            .unwrap();
        assert_eq!(
            w.ops.count("list", &native),
            1,
            "the native root was asked once"
        );
        let (required, advisory) = left(&scope);
        assert_eq!(advisory, Duration::ZERO, "the allowance is spent");
        assert!(
            required > ms(4_000 - 1_500),
            "the advisory wait was charged to the required budget: {required:?} left"
        );
        w.ops.hold(&folder.join("AGENTS.md"));
        let failed = w.svc.prepare_in(&scope, plan, profile.id, 1).unwrap_err();
        assert_eq!(
            failed,
            PrepareError::Failed(format!("{FOLDER_TIMEOUT}: {}", folder.display()))
        );
        assert_eq!(
            left(&scope).0,
            Duration::ZERO,
            "the read waited all the required time left"
        );
    }

    #[test]
    fn an_empty_scope_is_a_caller_bug_that_a_release_build_survives_on_a_fresh_launch() {
        let w = World::new();
        let profile = agent(codex(JSON), &[], &w.at("work"));
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            w.svc
                .check_in(&LaunchScope::default(), &profile, &CallCtx::capped())
        }));
        if cfg!(debug_assertions) {
            assert!(outcome.is_err(), "a debug build asserts");
        } else {
            assert!(outcome.unwrap().is_ok());
        }
    }

    // ── the late merge ──────────────────────────────────────────────────────────────────────────────────────────

    #[test]
    fn a_merge_job_that_cannot_start_merges_in_place_before_the_check_returns() {
        let w = World::with(Setup {
            merges: Merges::Fail,
            ..Setup::default()
        });
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        w.svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        assert!(w.has("library/P.yaml"));
    }

    #[test]
    fn a_check_answers_under_a_held_write_lock_and_its_deferred_merge_lands_once_after_release() {
        let w = World::with(Setup {
            merges: Merges::Defer,
            ..Setup::default()
        });
        let folder = w.folder("rules", &[]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        w.ops.hold_op("stat", &folder);
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let svc = Arc::clone(&w.svc);
        let (answered, answer) = mpsc::channel();
        thread::spawn(move || answered.send(svc.check(&profile)));
        // The check is in its folder phase, past the merge hand-off and holding no library lock.
        w.ops.wait_started("stat", &folder);
        let guard = w
            .svc
            .gate
            .lib()
            .try_write()
            .expect("the check holds no library lock here");
        w.ops.release_op("stat", &folder);
        answer
            .recv_timeout(Duration::from_secs(20))
            .expect("the check answers while the write lock is held")
            .expect("the check passes");
        let mut jobs = w.spawn.take_deferred();
        assert_eq!(jobs.len(), 1, "one merge job");
        let merge = thread::spawn(jobs.pop().unwrap());
        let p_yaml = key(&LibPath::parse("P.yaml").unwrap());
        assert!(
            guard.catalog.get(&p_yaml).is_none(),
            "not merged while the lock is held"
        );
        drop(guard);
        merge.join().unwrap();
        assert!(w.has("library/P.yaml"));
    }

    #[test]
    fn a_delayed_merge_after_an_outside_delete_keeps_the_file_until_the_next_scan() {
        let w = World::with(Setup {
            merges: Merges::Defer,
            ..Setup::default()
        });
        w.put("lib/rules/x.md", "X");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/x.md"], &[], &[], &[]),
        );
        w.svc
            .check(&agent(codex(JSON), &["library/P.yaml"], &w.at("work")))
            .unwrap();
        fs::remove_file(w.at("lib/rules/x.md")).unwrap();
        for job in w.spawn.take_deferred() {
            job();
        }
        assert!(w.has("library/rules/x.md"), "a check never removes (B31)");
        w.svc.refresh(None);
        assert!(!w.has("library/rules/x.md"));
    }

    // ── prepare ─────────────────────────────────────────────────────────────────────────────────────────────────

    #[test]
    fn prepare_is_stale_on_a_vanished_source_a_vanished_folder_file_and_changed_bytes_of_the_same_size_and_time(
    ) {
        let w = World::new();
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        let a_md = w.put("lib/rules/a.md", "AAAA");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/a.md"], &[], &[], &[&folder]),
        );
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));

        let plan = w.svc.check(&profile).unwrap();
        fs::remove_file(&a_md).unwrap();
        assert!(matches!(
            w.svc.prepare(plan, profile.id, 1),
            Err(PrepareError::Stale(_))
        ));

        fs::write(&a_md, "AAAA").unwrap();
        let plan = w.svc.check(&profile).unwrap();
        fs::remove_file(folder.join("AGENTS.md")).unwrap();
        assert!(matches!(
            w.svc.prepare(plan, profile.id, 2),
            Err(PrepareError::Stale(_))
        ));

        fs::write(folder.join("AGENTS.md"), "rules").unwrap();
        let plan = w.svc.check(&profile).unwrap();
        let modified = fs::metadata(&a_md).unwrap().modified().unwrap();
        fs::write(&a_md, "BBBB").unwrap();
        fs::File::options()
            .write(true)
            .open(&a_md)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(fs::metadata(&a_md).unwrap().modified().unwrap(), modified);
        assert!(matches!(
            w.svc.prepare(plan, profile.id, 3),
            Err(PrepareError::Stale(_))
        ));
    }

    #[test]
    fn a_changed_native_skill_after_the_check_does_not_make_prepare_stale() {
        let w = World::new();
        let native_skill = w.put("home/.agents/skills/zeta/SKILL.md", &skill("zeta"));
        w.put("lib/skills/zeta/SKILL.md", &skill("zeta"));
        w.put(
            "lib/P.yaml",
            &preset(&[], &["library/skills/zeta"], &[], &[]),
        );
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let plan = w.svc.check(&profile).unwrap();
        assert_eq!(
            plan.notices.len(),
            1,
            "the native skill was read for the notice"
        );
        fs::write(&native_skill, skill("zeta") + "changed").unwrap();
        w.svc.prepare(plan, profile.id, 1).unwrap();
    }

    #[test]
    fn prepare_takes_no_library_lock_and_writes_the_merged_file_with_a_stable_hash() {
        let w = World::new();
        w.put("lib/rules/a.md", "A");
        w.put(
            "lib/P.yaml",
            &preset(&["library/rules/a.md"], &[], &[], &[]),
        );
        let profile = with_default(agent(codex(JSON), &["library/P.yaml"], &w.at("work")));
        let plan = w.svc.check(&profile).unwrap();
        let guard = write(w.svc.gate.lib());
        let svc = Arc::clone(&w.svc);
        let (first, again) = (plan.clone(), plan);
        let id = profile.id;
        let kits = thread::spawn(move || {
            (
                svc.prepare(first, id, 1).unwrap(),
                svc.prepare(again, id, 2).unwrap(),
            )
        });
        let (kit, kit2) = kits.join().unwrap();
        drop(guard);
        let file = kit.instructions_file.clone().unwrap();
        let written = fs::read(&file).unwrap();
        assert_eq!(
            String::from_utf8(written.clone()).unwrap(),
            merge_instructions(Some("PRIMING"), &[("library/rules/a.md", "A")])
        );
        assert_eq!(kit.instructions_hash, Some(sha256_hex(&written)));
        assert_eq!(kit.instructions_hash, kit2.instructions_hash);
        assert_eq!(kit.last_applied_instructions_hash, None);
        assert_eq!(file.parent(), kit.volatile_dir.as_deref());
        assert_eq!(kit.volatile_dir, Some(volatile_dir(&w.at("launch"), id, 1)));
    }

    // ADR-0520 decision 2: the priming and the default preset are read from the built-in mount at each launch — an edit of
    //   either applies at the next launch with no restart; an edit between a check and its prepare is `Stale`.
    #[test]
    fn a_launch_reads_an_edited_priming_and_default_preset() {
        let w = World::new();
        w.put("lib/rules/a.md", "A");
        let profile = with_default(agent(codex(JSON), &[], &w.at("work")));
        let id = profile.id;
        let plan = w.svc.check(&profile).unwrap();
        let kit = w.svc.prepare(plan, id, 1).unwrap();
        let first = fs::read_to_string(kit.instructions_file.unwrap()).unwrap();
        assert_eq!(first, merge_instructions(Some("PRIMING"), &[]));

        w.put("builtin/instructions/priming.md", "EDITED PRIMING");
        w.put(
            "builtin/presets/default.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - built-in/instructions/priming.md\n  - library/rules/a.md\n",
        );
        let plan = w.svc.check(&profile).unwrap();
        assert!(plan.include_priming);
        let kit = w.svc.prepare(plan, id, 2).unwrap();
        let second = fs::read_to_string(kit.instructions_file.unwrap()).unwrap();
        assert_eq!(
            second,
            merge_instructions(Some("EDITED PRIMING"), &[("library/rules/a.md", "A")])
        );

        let plan = w.svc.check(&profile).unwrap();
        w.put("builtin/instructions/priming.md", "EDITED AGAIN");
        assert!(
            matches!(w.svc.prepare(plan, id, 3), Err(PrepareError::Stale(_))),
            "the priming changed since the check"
        );
    }

    #[test]
    fn the_merged_text_the_command_line_is_judged_on_is_the_file_prepare_writes() {
        let fake = Scripted::new("codex");
        let lines = Arc::clone(&fake.lines);
        let leaked: &'static Scripted = Box::leak(Box::new(fake));
        let w = World::with(Setup {
            backends: Arc::new(Registry::of(vec![leaked as &'static dyn SettingsView])),
            ..Setup::default()
        });
        let f = w.folder("f", &[("RULES.md", "F rules")]);
        let g = w.folder("g", &[("RULES.md", "G rules")]);
        w.put("lib/rules/a.md", "A");
        w.put("lib/rules/b.md", "B");
        w.put(
            "lib/P1.yaml",
            &preset(&["library/rules/a.md"], &[], &[], &[&f, &g]),
        );
        w.put(
            "lib/P2.yaml",
            &preset(&["library/rules/b.md"], &[], &[], &[]),
        );
        let profile = with_default(agent(
            codex(JSON),
            &["library/P1.yaml", "library/P2.yaml"],
            &w.at("work"),
        ));
        let plan = w.svc.check(&profile).unwrap();
        let (f_source, g_source) = (folder_item(&f), folder_item(&g));
        let sources: Vec<&str> = plan
            .instructions
            .iter()
            .map(|source| source.path.as_str())
            .collect();
        assert_eq!(
            sources,
            ["library/rules/a.md", &f_source, &g_source, "library/rules/b.md"],
            "a folder's instruction file right after its preset's own lines, folders in their order"
        );
        let kit = w.svc.prepare(plan, profile.id, 1).unwrap();
        let written = fs::read_to_string(kit.instructions_file.unwrap()).unwrap();
        let judged = lock(&lines).last().cloned().flatten();
        assert_eq!(judged.as_deref(), Some(written.as_str()));
        assert_eq!(
            written,
            merge_instructions(
                Some("PRIMING"),
                &[
                    ("library/rules/a.md", "A"),
                    (&f_source, "F rules"),
                    (&g_source, "G rules"),
                    ("library/rules/b.md", "B")
                ]
            )
        );
    }

    #[test]
    fn a_held_folder_file_read_in_prepare_fails_and_is_not_stale() {
        let w = World::with(Setup {
            waits: waits(3_000, 300),
            ..Setup::default()
        });
        let folder = w.folder("rules", &[("AGENTS.md", "rules")]);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));
        let plan = w.svc.check(&profile).unwrap();
        w.ops.hold(&folder.join("AGENTS.md"));
        assert_eq!(
            w.svc.prepare(plan, profile.id, 1),
            Err(PrepareError::Failed(format!(
                "{FOLDER_TIMEOUT}: {}",
                folder.display()
            )))
        );
    }

    /// A harness whose `materialize` writes one file into the kit's volatile folder — what a real translation leaves for
    ///   the release to take back.
    struct WritesOneFile;

    use engram_dashboard_agent::launch::LaunchArtifacts;

    impl engram_dashboard_agent::backend::AgentHarness for WritesOneFile {
        fn assigns_session_id(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn can_resume_stored_session(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn supports_control_channel(&self) -> bool {
            false
        }
        fn accepts_mcp_config(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn materialize(
            &self,
            _: &AgentLaunch,
            kit: &LaunchKit,
            _: &Path,
            fs: &dyn LaunchFs,
            _: &CallCtx,
        ) -> Result<LaunchArtifacts, engram_dashboard_agent::backend::HarnessCallError> {
            let dir = kit
                .volatile_dir
                .as_ref()
                .expect("a real kit has a volatile folder");
            fs.write_file(&dir.join("materialized"), b"x")
                .map_err(|e| {
                    engram_dashboard_agent::backend::HarnessCallError::Refused(e.to_string())
                })?;
            Ok(LaunchArtifacts {
                real: kit.plan.real,
                ..LaunchArtifacts::default()
            })
        }
        #[allow(clippy::too_many_arguments)]
        fn build_spec(
            &self,
            _: &AgentLaunch,
            _: engram_dashboard_agent::profile::SpawnMode,
            _: Option<engram_dashboard_agent::session_id::SessionId>,
            _: Option<engram_dashboard_agent::session_id::SessionId>,
            _: PathBuf,
            _: Vec<(String, String)>,
            _: Option<engram_dashboard_agent::types::ControlEndpoint>,
            _: &LaunchArtifacts,
            _: &CallCtx,
        ) -> Result<
            engram_dashboard_agent::types::CommandSpec,
            engram_dashboard_agent::backend::HarnessCallError,
        > {
            Err(engram_dashboard_agent::backend::HarnessCallError::Refused(
                "materialize only".into(),
            ))
        }
        fn capabilities(&self, _: &AgentLaunch) -> engram_dashboard_agent::types::BackendCaps {
            engram_dashboard_agent::types::BackendCaps {
                session: engram_dashboard_agent::types::SessionCaps {
                    resume: false,
                    snapshot: false,
                    cwd_env: true,
                },
                model: engram_dashboard_agent::types::ModelCaps {
                    select: false,
                    temperature: false,
                    max_tokens: false,
                },
            }
        }
    }

    #[test]
    fn a_real_kit_materializes_through_a_harness_and_release_takes_it_back() {
        for command in [claude(JSON), codex(JSON)] {
            let w = World::new();
            let skill_md = w.put("lib/skills/alpha/SKILL.md", &skill("alpha"));
            w.put("lib/rules/a.md", "A");
            w.put(
                "lib/P.yaml",
                &preset(&["library/rules/a.md"], &["library/skills/alpha"], &[], &[]),
            );
            let cwd = w.at("work");
            let profile = with_default(agent(command.clone(), &["library/P.yaml"], &cwd));
            let plan = w.svc.check(&profile).unwrap();
            let kit = w.svc.prepare(plan, profile.id, 1).unwrap();
            let artifacts = materialize(
                &WritesOneFile,
                &command,
                &kit,
                &cwd,
                &StdLaunchFs,
                &CallCtx::capped(),
            )
            .unwrap_or_else(|e| panic!("{command:?}: {e}"));
            assert!(artifacts.real, "{command:?}");
            assert!(volatile_dir(&w.at("launch"), profile.id, 1)
                .join("materialized")
                .exists());
            w.svc.release(profile.id, 1);
            assert!(!volatile_dir(&w.at("launch"), profile.id, 1).exists());
            assert!(skill_md.exists(), "the library skill survives the release");
        }
    }

    // ── the manager over this service: launch blocks at create (R4 · R4b) ──────────────────────────────────────

    struct NoStatus;

    impl engram_dashboard_agent::types::StatusSink for NoStatus {
        fn status_changed(
            &self,
            _id: AgentId,
            _status: engram_dashboard_agent::types::AgentStatus,
            _epoch: u32,
        ) {
        }
        fn agent_list_updated(&self, _agents: Vec<engram_dashboard_agent::types::AgentInfo>) {}
    }

    /// An agent manager whose launch kits are this world's service, over the service's roster.
    fn manager_over(
        w: &World,
    ) -> (
        engram_dashboard_agent::manager::AgentManager,
        Arc<ProfileRegistry>,
    ) {
        use engram_dashboard_agent::launch::LaunchPorts;
        use engram_dashboard_agent::session_tracker::{SessionTracker, TrackerConfig};

        let profiles = Arc::clone(&w.svc.values.registry);
        let tracker = Arc::new(SessionTracker::new(
            TrackerConfig {
                enabled: false,
                poll_interval: Duration::from_secs(1),
            },
            Arc::new(|_, _| {}),
        ));
        let manager = engram_dashboard_agent::manager::AgentManager::new(
            Arc::new(NoStatus),
            Arc::clone(&profiles),
            tracker,
        )
        .with_launch_ports(LaunchPorts {
            kits: Arc::clone(&w.svc) as Arc<dyn LaunchKitSource>,
            fs: Arc::new(StdLaunchFs),
        })
        .with_harnesses(Arc::new(crate::backends::fake::ViewPort));
        (manager, profiles)
    }

    /// The one unreadable-folder reason of a blocked create, as (item, code).
    fn blocked_folder(error: &engram_dashboard_agent::types::PtyError) -> (String, String) {
        match error {
            engram_dashboard_agent::types::PtyError::LaunchBlocked(blocked) => {
                match blocked.reasons.as_slice() {
                    [BlockReason::Broken { item, reason, .. }] => {
                        (item.clone(), reason.code.clone())
                    }
                    other => panic!("one broken reason expected: {other:?}"),
                }
            }
            other => panic!("a launch block expected: {other:?}"),
        }
    }

    /// R4 — a create whose library preset names a folder entry that does not answer is blocked by the pre-create
    /// check: nothing is added to the roster and nothing starts (a missing folder is skipped — ADR-0387).
    // ADR-0348
    #[test]
    fn a_create_with_an_unreadable_folder_entry_is_blocked_before_the_add() {
        use engram_dashboard_agent::manager::NoticeDelivery;

        let w = World::with(Setup {
            waits: waits(500, 300),
            ..Setup::default()
        });
        let held = w.folder("held", &[]);
        w.ops.hold_op("stat", &held);
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[&held]));
        let (manager, profiles) = manager_over(&w);
        let profile = agent(claude(JSON), &["library/P.yaml"], &w.at("work"));

        let not_started = manager
            .create_and_activate(&profile, NoticeDelivery::Withheld, &|_| true)
            .expect_err("blocked");

        assert_eq!(
            blocked_folder(&not_started.error),
            (
                folder_item(&held),
                crate::resolve::FOLDER_UNREADABLE.to_owned()
            )
        );
        assert!(!not_started.created, "nothing was added");
        assert!(profiles.get(profile.id).is_none());
        assert!(manager.list_agents().is_empty());
    }

    /// R4b — the check after the add asks a folder key the pre-create check did not: the first answer about folder `a`
    /// rewrites the preset to add a folder `b` that does not answer (the overlay re-reads presets on every check), so
    /// the prelaunch blocks after the add. The agent stays registered and asleep; `a` was asked once in the whole
    /// launch (one launch scope keeps its answer).
    // ADR-0348
    // ADR-0360
    #[test]
    fn a_folder_entry_added_between_the_checks_blocks_after_the_add() {
        use engram_dashboard_agent::manager::NoticeDelivery;

        let w = World::with(Setup {
            waits: waits(500, 300),
            ..Setup::default()
        });
        let a = w.folder("a", &[]);
        let b = w.folder("b", &[]);
        w.ops.hold_op("stat", &b);
        let preset_file = w.put("lib/P.yaml", &preset(&[], &[], &[], &[&a]));
        let rewritten = preset(&[], &[], &[], &[&a, &b]);
        let done = AtomicBool::new(false);
        let a_probe = a.clone();
        *lock(&w.ops.probe) = Some(Box::new(move |path: &Path| {
            if path == a_probe && !done.swap(true, Ordering::SeqCst) {
                fs::write(&preset_file, &rewritten).unwrap();
            }
        }));
        let (manager, profiles) = manager_over(&w);
        let profile = agent(claude(JSON), &["library/P.yaml"], &w.at("work"));

        let not_started = manager
            .create_and_activate(&profile, NoticeDelivery::Withheld, &|_| true)
            .expect_err("blocked after the add");

        assert_eq!(
            blocked_folder(&not_started.error),
            (
                folder_item(&b),
                crate::resolve::FOLDER_UNREADABLE.to_owned()
            )
        );
        assert!(not_started.created, "created asleep");
        assert!(profiles.get(profile.id).is_some());
        assert!(manager.list_agents().is_empty(), "nothing started");
        assert_eq!(w.ops.count("stat", &a), 1, "one launch, one answer per key");
        assert_eq!(w.ops.count("stat", &b), 1);
    }

    /// TRD 11a (7): the roster summary takes library rows from its own resolution, never from what a refused launch
    /// kept — after a launch refused by a broken preset, fixing the preset unblocks the row at the next fetch.
    #[test]
    fn a_fixed_preset_no_longer_blocks_the_roster_after_a_refused_launch() {
        use engram_dashboard_agent::library_commands::LibraryCommandHost;
        use engram_dashboard_agent::manager::NoticeDelivery;
        use engram_dashboard_agent::profile::SpawnMode;

        let w = World::new();
        w.put("lib/P.yaml", "kind: preset\nversion: 1\ninstructions: [\n");
        let (manager, profiles) = manager_over(&w);
        let profile = agent(claude(JSON), &["library/P.yaml"], &w.at("work"));
        profiles.try_upsert(profile.clone()).unwrap();
        let row = || {
            LibraryCommandHost::roster_summary(&*w.svc, &[profile.id])
                .unwrap()
                .remove(0)
        };

        let refused = manager.activate_profile_reporting(
            &profile,
            SpawnMode::Fresh,
            NoticeDelivery::Withheld,
        );
        assert!(
            matches!(
                refused,
                Err(engram_dashboard_agent::types::PtyError::LaunchBlocked(_))
            ),
            "premise: the broken preset blocks — {refused:?}"
        );
        w.spawn.merges_done();
        assert_eq!(row().severity, "blocked", "premise: the row is blocked");

        w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        w.svc.check(&profile).expect("the fixed preset reads");
        w.spawn.merges_done();
        let fixed = row();
        assert_ne!(fixed.severity, "blocked", "{fixed:?}");
        assert!(
            fixed.reasons.is_empty() && fixed.last_refusal.is_empty(),
            "{fixed:?}"
        );
    }

    /// TRD 11a (7): the working-folder and command-line rows the launch check adds are launch-only — not a broken library
    /// file's row, which a resolution of the presets finds again.
    #[test]
    fn a_blocks_launch_only_rows_are_its_working_folder_and_command_line_rows() {
        let w = World::with(Setup {
            priming: Some("say \"hi\""),
            ..Setup::default()
        });
        let line = w
            .svc
            .check(&with_default(agent(codex(TERMINAL), &[], &w.at("work"))))
            .unwrap_err();
        assert_eq!(
            codes(&line),
            [("broken", "codex-priming-unsafe-char")],
            "premise"
        );
        assert_eq!(line.launch_only, line.reasons, "the command-line row");

        let w = World::new();
        let target = w.at("a&b");
        fs::create_dir_all(&target).unwrap();
        let cwd = w.at("cwd-link");
        link_dir(&target, &cwd).unwrap();
        let folder = w.svc.check(&agent(codex(TERMINAL), &[], &cwd)).unwrap_err();
        assert_eq!(
            codes(&folder),
            [("broken", "codex-working-folder-unsafe")],
            "premise"
        );
        assert_eq!(folder.launch_only, folder.reasons, "the working-folder row");

        w.put(
            "lib/Bad.yaml",
            "kind: preset\nversion: 1\ninstructions: [\n",
        );
        let library = w
            .svc
            .check(&agent(claude(JSON), &["library/Bad.yaml"], &w.at("work")))
            .unwrap_err();
        assert!(
            !library.reasons.is_empty(),
            "premise: the broken preset blocks"
        );
        assert!(library.launch_only.is_empty(), "{library:?}");
    }

    /// The registry of a world whose `codex` does not answer until `loaded` is set.
    fn loading(loaded: bool) -> Arc<LoadingUntil> {
        Arc::new(LoadingUntil {
            inner: Registry::builtin_like_and(Vec::new()),
            loaded: AtomicBool::new(loaded),
            asked: AtomicUsize::new(0),
        })
    }

    /// Starts `profile` (registered here) over `w`, refused: the block, and the row the registry holds after it.
    fn refused_start(w: &World, profile: &AgentProfile) -> (LaunchBlocked, AgentProfile) {
        let (manager, profiles) = manager_over(w);
        profiles.try_upsert(profile.clone()).unwrap();
        let refused = manager.activate_profile_reporting(
            profile,
            engram_dashboard_agent::profile::SpawnMode::Fresh,
            engram_dashboard_agent::manager::NoticeDelivery::Withheld,
        );
        w.spawn.merges_done();
        match refused {
            Err(engram_dashboard_agent::types::PtyError::LaunchBlocked(blocked)) => {
                (blocked, profiles.get(profile.id).unwrap())
            }
            other => panic!("a launch block expected: {other:?}"),
        }
    }

    fn summary_of(
        w: &World,
        id: AgentId,
    ) -> engram_dashboard_agent::library_commands::RosterSummaryPortRow {
        engram_dashboard_agent::library_commands::LibraryCommandHost::roster_summary(&*w.svc, &[id])
            .unwrap()
            .remove(0)
    }

    /// What only the launch's own reading meets — a folder entry whose read fails, a library file that cannot be read at that
    /// moment, a harness that does not answer — is in `launch_only`: the roster summary finds none of it by itself, so the
    /// refused start is recorded as the last failure and its row kept.
    // ADR-0582
    #[test]
    fn what_only_the_launchs_reading_meets_is_launch_only_and_recorded() {
        use engram_dashboard_agent::failure::AgentFailureKind;

        for code in [
            crate::resolve::FOLDER_UNREADABLE,
            LIBRARY_READ_FAILED,
            AGENT_HARNESS_UNAVAILABLE,
        ] {
            let backends = loading(true);
            let w = World::with(Setup {
                backends: backends.clone(),
                ..Setup::default()
            });
            let folder = w.folder("rules", &[("AGENTS.md", "rules"), ("RULES.md", "rules")]);
            let file = w.put("lib/P.yaml", &preset(&[], &[], &[], &[&folder]));
            w.svc.first_scan_join().unwrap();
            match code {
                LIBRARY_READ_FAILED => {
                    lock(&w.store.denied).insert(file);
                }
                AGENT_HARNESS_UNAVAILABLE => backends.loaded.store(false, Ordering::SeqCst),
                _ => {
                    let mut state = lock(&w.ops.state);
                    state.panics.insert(folder.join("AGENTS.md"));
                    state.panics.insert(folder.join("RULES.md"));
                }
            }
            let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));

            let (blocked, after) = refused_start(&w, &profile);

            assert_eq!(codes(&blocked), [("broken", code)], "premise");
            assert_eq!(blocked.launch_only, blocked.reasons, "{code}");
            assert_eq!(after.last_failure, Some(AgentFailureKind::Other), "{code}");
            backends.loaded.store(true, Ordering::SeqCst);
            let summary = summary_of(&w, profile.id);
            assert!(summary.reasons.is_empty(), "premise: {code}: {summary:?}");
            assert_eq!(
                summary
                    .last_refusal
                    .iter()
                    .map(|row| row.code.as_str())
                    .collect::<Vec<_>>(),
                [code],
                "only the kept row shows it"
            );
        }
    }

    /// A harness whose settings view answers none of the check's questions, and a file unread beside a mount that cannot be read
    /// (the check's early exit), are launch-only too; the mount's row is not — the summary stats the mount itself.
    // ADR-0582
    #[test]
    fn every_refusing_exit_of_the_check_splits_off_its_launch_only_rows() {
        let failing: Arc<dyn SettingsView> = Arc::new(crate::backends::fake::Failing("gemini"));
        let w = World::with(Setup {
            backends: Arc::new(Registry(vec![failing])),
            ..Setup::default()
        });
        let gemini = AgentLaunch::harness("gemini", AgentOutputFormat::Terminal, Vec::new());
        let blocked = w.svc.check(&agent(gemini, &[], &w.at("work"))).unwrap_err();
        assert_eq!(
            codes(&blocked),
            [("broken", AGENT_HARNESS_UNAVAILABLE)],
            "premise"
        );
        assert_eq!(blocked.launch_only, blocked.reasons);

        let w = two_mounts();
        lock(&w.ops.state).denied.insert(w.at("team"));
        w.put("team/T.yaml", &preset(&[], &[], &[], &[]));
        let file = w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        lock(&w.store.denied).insert(file);
        let blocked = w
            .svc
            .check(&agent(
                codex(JSON),
                &["library/P.yaml", "team/T.yaml"],
                &w.at("work"),
            ))
            .unwrap_err();
        assert_eq!(blocked.reasons.len(), 2, "premise: {blocked:?}");
        assert_eq!(blocked.launch_only, [blocked.reasons[0].clone()]);
        assert_eq!(code(&blocked.launch_only[0]).1, LIBRARY_READ_FAILED);
    }

    /// A file broken on disk that the catalog did not know: the launch that finds it hands it to the catalog, so it is not
    /// launch-only and leaves no last failure — the roster summary shows it from then on.
    // ADR-0582
    #[test]
    fn a_broken_file_the_launch_finds_is_the_summarys_and_leaves_no_failure() {
        let w = World::new();
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        w.svc.first_scan_join().unwrap();
        w.put("lib/P.yaml", "kind: preset\nversion: 1\ninstructions: [\n");
        let profile = agent(claude(JSON), &["library/P.yaml"], &w.at("work"));

        let (blocked, after) = refused_start(&w, &profile);

        assert!(blocked.launch_only.is_empty(), "{blocked:?}");
        assert_eq!(after.last_failure, None);
        let summary = summary_of(&w, profile.id);
        assert_eq!(summary.severity, "blocked", "{summary:?}");
        assert_eq!(summary.reasons.len(), 1, "{summary:?}");
    }

    /// The broken file goes to the catalog also when the launch is refused early for a mount that exists but cannot be read: once
    /// that mount is readable again the summary still shows the file.
    // ADR-0582
    #[test]
    fn a_broken_file_found_beside_an_unreadable_mount_still_reaches_the_summary() {
        let w = two_mounts();
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        w.put("team/T.yaml", &preset(&[], &[], &[], &[]));
        w.svc.first_scan_join().unwrap();
        w.put("lib/P.yaml", "kind: preset\nversion: 1\ninstructions: [\n");
        lock(&w.ops.state).denied.insert(w.at("team"));
        let profile = agent(
            claude(JSON),
            &["library/P.yaml", "team/T.yaml"],
            &w.at("work"),
        );

        let (blocked, after) = refused_start(&w, &profile);

        assert!(
            matches!(
                blocked.reasons.as_slice(),
                [BlockReason::Broken { item, .. }, BlockReason::LibraryUnavailable { .. }]
                    if item == "library/P.yaml"
            ),
            "premise: {blocked:?}"
        );
        assert!(blocked.launch_only.is_empty(), "{blocked:?}");
        assert_eq!(after.last_failure, None);

        lock(&w.ops.state).denied.clear();
        let summary = summary_of(&w, profile.id);
        assert_eq!(summary.severity, "blocked", "{summary:?}");
        let items: Vec<Option<&str>> = summary
            .reasons
            .iter()
            .map(|row| row.item.as_deref())
            .collect();
        assert_eq!(items, [Some("library/P.yaml")], "{summary:?}");
    }

    /// A row the last refusal kept and the summary finds too shows once, in `reasons`; once the summary no longer finds it, the
    /// kept row stands alone until a start succeeds.
    // ADR-0582
    #[test]
    fn a_kept_row_the_summary_finds_too_shows_once() {
        let backends = loading(false);
        let w = World::with(Setup {
            backends: backends.clone(),
            ..Setup::default()
        });
        w.put("lib/P.yaml", &preset(&[], &[], &[], &[]));
        let profile = agent(codex(JSON), &["library/P.yaml"], &w.at("work"));

        let (_, after) = refused_start(&w, &profile);

        assert_eq!(after.last_refusal.len(), 1, "premise: the row is kept");
        let counts = || {
            let row = summary_of(&w, profile.id);
            (row.severity, row.reasons.len(), row.last_refusal.len())
        };
        assert_eq!(counts(), ("blocked".to_owned(), 1, 0));
        backends.loaded.store(true, Ordering::SeqCst);
        assert_eq!(counts(), ("blocked".to_owned(), 0, 1));
    }
}

//! The preset edit drafts — one draft per preset, keyed by (daemon identity = `library.status` `daemon_id`, opaque here; the preset's
//! virtual path), shared by every library view of that preset in every window. The shell owns it and views render it; the shell
//! performs every save over its own daemon connection.
//!
//! ## Rules (invariants)
//! - **One writer:** this store. Each command is one step under the store lock; a save holds no lock while it waits for the
//!   daemon, so writes keep landing meanwhile (last write wins — ui-rules R4). Notices go out after the lock is released.
//! - **An entry:** `rev` (one store-wide counter, raised on every change of what a view or the file holds, continued from the
//!   files after a restart), `current` · `baseline` (JSON objects in the `preset.save` wire shape the view built; absent = not
//!   loaded), `base_rev` (the file `rev` the baseline came from), `baseline_at` (the `rev` at which the baseline last changed),
//!   `baseline_unknown` (a save got no answer), `saving`. `dirty` = `current` ≠ `baseline` by JSON equality.
//! - **The shell knows no list name** — only that an object item carries its library path in `path` (`rewrite`).
//! - **Views** are counted per (window, key) from `open` / `close`; a window's destroy drops its counts; a clean entry with no
//!   view goes. A command naming a key the store no longer holds is refused [`DRAFT_GONE`] — the view opens it again.
//! - **Who hears what:** `updated` (the whole entry) to each window holding a view of the key — to the window of the view that
//!   sent the change only when it holds a second view of it; a structural rewrite's notice (with its `map`) to every window
//!   holding a view of any draft of that daemon. `changed` to every window whenever `dirty` or `saving` changes, on forget and on
//!   a re-key (old and new key).
//! - **Persistence:** a dirty entry is written about [`CHECKPOINT_DELAY`] after its last change, at most
//!   [`CHECKPOINT_MAX_INTERVAL`] after its first unwritten change, and at quit; its file goes when it turns clean. A failed write
//!   keeps the draft, is tried again at the next change or after the maximum interval, and raises `unwritten` until a write
//!   succeeds. A daemon's files are read when its id is first asked for; another daemon's stay on disk unshown.
//! - **Quit** (tray) writes every pending draft before the daemon is stopped; a dirty draft that could not be written holds the
//!   quit until the person answers for it in the main window ([`PresetDrafts::hold_quit`]): once every held draft is clean or
//!   gone the quit goes on by itself (writing again first); [Cancel] ends the hold without it.
//! - Undo is not here — each editor keeps its own (ui-rules R6). The LLM cannot reach a person's draft (G52 — invoke-only).
// ADR-0522 · ADR-0525 · ADR-0338 decisions 2 · 7 · 8 · 10

mod disk;
mod rewrite;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_base::sync;
use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::{Map, Value};
use ts_rs::TS;

pub(crate) use disk::{DirDisk, DraftDisk};
pub use rewrite::MapRow;

use disk::{file_name, DraftFile};
use rewrite::{key as path_key, rewrite_lists, within};

/// A checkpoint waits this long after a draft's last change (VS Code's hot-exit backup delay — ui-conventions C5).
pub const CHECKPOINT_DELAY: Duration = Duration::from_millis(1000);
/// During continuous editing a draft is still written at least this often; also the retry pause after a failed write.
pub const CHECKPOINT_MAX_INTERVAL: Duration = Duration::from_secs(5);
/// The largest `current` a view may write, serialized — far above a real preset's lists, and under the file cap.
const MAX_LISTS_BYTES: usize = 1024 * 1024;
const MAX_DAEMON_ID_CHARS: usize = 256;

/// The key is no longer held (forgotten or moved by another window) — open it again.
pub const DRAFT_GONE: &str = "draft-gone";
pub const INVALID_ARGUMENT: &str = "invalid-argument";
/// A write before the view's first refresh loaded the entry.
pub const NOT_LOADED: &str = "not-loaded";

// ── Wire shapes ───────────────────────────────────────────────────────────────────────────────

/// A refused draft command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftRefusal {
    pub code: String,
    pub message: String,
}

fn refused(code: &str, message: impl Into<String>) -> DraftRefusal {
    DraftRefusal {
        code: code.to_owned(),
        message: message.into(),
    }
}

fn gone(path: &str) -> DraftRefusal {
    refused(
        DRAFT_GONE,
        format!("no draft of {path:?} is held — open it again"),
    )
}

/// One draft as a view sees it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DraftSnapshot {
    pub daemon_id: String,
    pub path: String,
    #[ts(type = "number")]
    pub rev: u64,
    /// `null` = not loaded yet.
    #[ts(type = "Record<string, unknown> | null")]
    pub current: Option<Map<String, Value>>,
    #[ts(type = "Record<string, unknown> | null")]
    pub baseline: Option<Map<String, Value>>,
    pub base_rev: Option<String>,
    pub dirty: bool,
    pub saving: bool,
    pub baseline_unknown: bool,
}

impl DraftSnapshot {
    /// A key with no entry — what a displaced view is told when nothing replaced it.
    fn none(key: &Key) -> Self {
        DraftSnapshot {
            daemon_id: key.0.clone(),
            path: key.1.clone(),
            rev: 0,
            current: None,
            baseline: None,
            base_rev: None,
            dirty: false,
            saving: false,
            baseline_unknown: false,
        }
    }
}

/// One old → new key a structural rewrite moved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct MovedKey {
    pub from: String,
    pub to: String,
}

/// One structural rewrite (`draft_apply_map`) — a view applies it to its undo stack once per `op`, whatever the `rev`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct MapNotice {
    #[ts(type = "number")]
    pub op: u64,
    pub mapping: Vec<MapRow>,
    pub removed: Vec<String>,
    /// The keys that moved, old → new.
    pub moved: Vec<MovedKey>,
    /// The keys whose draft was displaced (forgotten) — their views drop their undo history and open the key again.
    pub displaced: Vec<String>,
}

/// `preset-draft:updated` — the whole entry, and the structural rewrite that caused it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DraftNotice {
    #[serde(flatten)]
    pub entry: DraftSnapshot,
    pub map: Option<MapNotice>,
}

/// `drafts:changed` — every window: one key's `dirty` · `saving` (no body).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftsChanged {
    pub daemon_id: String,
    pub path: String,
    pub dirty: bool,
    pub saving: bool,
}

/// `drafts:unwritten` — every window: drafts could not be written to disk (⚠ on "N unsaved"), until a write succeeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftsUnwritten {
    pub failed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftAddress {
    pub daemon_id: String,
    pub path: String,
}

/// `drafts:quit-held` — the main window: the quit waits on these drafts, whose final write failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct QuitHeld {
    pub drafts: Vec<DraftAddress>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RefreshAnswer {
    #[serde(flatten)]
    pub entry: DraftSnapshot,
    /// "Original changed meanwhile" — a dirty draft whose `base_rev` is not the file's `rev`.
    pub hint: bool,
}

/// What one save did.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "outcome", rename_all = "kebab-case")]
#[ts(export)]
pub enum SaveOutcome {
    /// Written; `same` = `current` still equals what was sent (nothing was edited during the save).
    Saved { same: bool },
    /// Nothing to save.
    Clean,
    /// A save of this draft is under way.
    Busy,
    /// The daemon refused it; the draft stays dirty.
    Refused {
        code: String,
        message: String,
        #[ts(type = "Record<string, unknown> | null")]
        args: Option<Map<String, Value>>,
    },
    /// No answer (timeout, link loss) — it may have been written; the next save sends every list.
    NoAnswer { message: String },
    /// The connected daemon is not the draft's.
    DaemonChanged { connected: String },
    /// The connected daemon's id could not be read.
    DaemonUnknown { message: String },
    /// A draft with no view whose file changed since its baseline — open it to save.
    ChangedMeanwhile { file_rev: String },
    /// The check read of a draft with no view failed.
    ReadFailed { message: String },
    /// The draft was forgotten during the save.
    Gone,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SaveAnswer {
    pub path: String,
    pub outcome: SaveOutcome,
    /// The entry after the save; `null` = it is gone.
    pub entry: Option<DraftSnapshot>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RevertAnswer {
    pub path: String,
    /// `false` = it was clean.
    pub reverted: bool,
    pub entry: DraftSnapshot,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ApplyMapAnswer {
    pub map: MapNotice,
    /// Keys whose new key still held another draft — they stay at the old key, dirty.
    pub stranded: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct ForgetAnswer {
    pub forgotten: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftListRow {
    pub path: String,
    pub saving: bool,
}

/// The dirty drafts of one daemon, by path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftList {
    pub drafts: Vec<DraftListRow>,
    /// Drafts could not be written to disk (the last write failed).
    pub unwritten: bool,
}

// ── Ports ─────────────────────────────────────────────────────────────────────────────────────

/// Why a daemon request ended without a usable answer.
#[derive(Debug, Clone, PartialEq)]
pub enum DaemonFailure {
    Refused {
        code: String,
        message: String,
        args: Option<Map<String, Value>>,
    },
    /// No answer (not sent, timeout, link loss, an answer that could not be read) — a write may have happened.
    NoAnswer(String),
}

impl DaemonFailure {
    fn message(&self) -> String {
        match self {
            DaemonFailure::Refused { code, message, .. } => format!("{code}: {message}"),
            DaemonFailure::NoAnswer(why) => why.clone(),
        }
    }
}

/// The daemon requests of the store — ADR-0012 seam (production = the shell's daemon connection, tests = a fake).
pub trait DraftDaemon: Send + Sync {
    /// The connected daemon's `library.status` `daemon_id`.
    fn daemon_id(&self) -> BoxFuture<'_, Result<String, DaemonFailure>>;
    /// `preset.get {path}` — its answer.
    fn preset_get<'a>(
        &'a self,
        path: &'a str,
    ) -> BoxFuture<'a, Result<Map<String, Value>, DaemonFailure>>;
    /// `preset.save` with `args` — the answered `rev`.
    fn preset_save(&self, args: Map<String, Value>)
        -> BoxFuture<'_, Result<String, DaemonFailure>>;
}

/// Where the store's notices go, and the held quit's release — ADR-0012 seam (production = Tauri events and the tray quit, tests
/// = a recorder).
pub trait DraftEvents: Send + Sync {
    fn updated(&self, windows: &[String], notice: &DraftNotice);
    fn changed(&self, change: &DraftsChanged);
    fn unwritten(&self, notice: &DraftsUnwritten);
    fn quit_held(&self, held: &QuitHeld);
    /// Every draft the quit was held for is answered (saved, reverted or gone) — the quit goes on, writing again first.
    fn quit_unblocked(&self);
}

pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

// ── The store ─────────────────────────────────────────────────────────────────────────────────

/// (daemon id, preset path).
type Key = (String, String);

struct Lists {
    current: Map<String, Value>,
    baseline: Map<String, Value>,
}

#[derive(Default)]
struct DiskState {
    /// The `rev` the file on disk holds; `Some(0)` = a file of unknown content; `None` = no file.
    written: Option<u64>,
    first_pending: Option<Instant>,
    due: Option<Instant>,
}

struct Entry {
    /// Stable across re-keys — a save finds its entry again by it.
    id: u64,
    rev: u64,
    lists: Option<Lists>,
    base_rev: Option<String>,
    baseline_at: u64,
    baseline_unknown: bool,
    saving: bool,
    /// The `rev` of the last structural rewrite of the baseline whose refresh pass is still open.
    rewrite_at: Option<u64>,
    /// Raised by every structural rewrite or re-key of this entry — a save that saw it move does not trust its sent lists.
    rewrites: u64,
    views: BTreeMap<String, u32>,
    disk: DiskState,
}

impl Entry {
    fn dirty(&self) -> bool {
        self.lists
            .as_ref()
            .is_some_and(|lists| lists.current != lists.baseline)
    }

    fn view_count(&self) -> u32 {
        self.views.values().sum()
    }

    fn state(&self) -> (bool, bool) {
        (self.dirty(), self.saving)
    }

    fn snapshot(&self, key: &Key) -> DraftSnapshot {
        DraftSnapshot {
            daemon_id: key.0.clone(),
            path: key.1.clone(),
            rev: self.rev,
            current: self.lists.as_ref().map(|lists| lists.current.clone()),
            baseline: self.lists.as_ref().map(|lists| lists.baseline.clone()),
            base_rev: self.base_rev.clone(),
            dirty: self.dirty(),
            saving: self.saving,
            baseline_unknown: self.baseline_unknown,
        }
    }

    fn file(&self, key: &Key) -> Option<DraftFile> {
        let lists = self.lists.as_ref()?;
        Some(DraftFile {
            version: 1,
            daemon_id: key.0.clone(),
            path: key.1.clone(),
            rev: self.rev,
            current: lists.current.clone(),
            baseline: lists.baseline.clone(),
            base_rev: self.base_rev.clone(),
            baseline_unknown: self.baseline_unknown,
        })
    }

    /// The disk does not hold what it should: a dirty entry's `rev`, or no file for a clean one.
    fn disk_pending(&self) -> bool {
        if self.dirty() {
            self.disk.written != Some(self.rev)
        } else {
            self.disk.written.is_some()
        }
    }

    /// `rev` := `rev` after a change at `now`, and the checkpoint rescheduled.
    fn changed_at(&mut self, rev: u64, now: Instant) {
        self.rev = rev;
        self.schedule(now);
    }

    fn schedule(&mut self, now: Instant) {
        if !self.disk_pending() {
            self.disk.first_pending = None;
            self.disk.due = None;
            return;
        }
        let first = *self.disk.first_pending.get_or_insert(now);
        self.disk.due = Some((now + CHECKPOINT_DELAY).min(first + CHECKPOINT_MAX_INTERVAL));
    }
}

#[derive(Default)]
struct Connected {
    /// Raised on every link change, so a read answered for an older link is not kept.
    epoch: u64,
    id: Option<String>,
}

#[derive(Default)]
struct Drafts {
    entries: BTreeMap<Key, Entry>,
    /// The daemons whose files were read.
    read_daemons: BTreeSet<String>,
    last_rev: u64,
    last_id: u64,
    last_op: u64,
    connected: Connected,
    /// Files no entry holds any more (forgotten, moved, read clean) — removed at the next checkpoint.
    orphans: BTreeSet<String>,
    orphans_due: Option<Instant>,
    unwritten: bool,
    removal_failing: bool,
    quit_held: Option<QuitHeld>,
}

fn bump(counter: &mut u64) -> u64 {
    *counter += 1;
    *counter
}

impl Drafts {
    fn new_entry(&mut self, key: &Key) -> Entry {
        let id = bump(&mut self.last_id);
        let rev = bump(&mut self.last_rev);
        // A file left by an earlier entry of this key (forgotten, not yet removed) is now this entry's.
        let written = self.orphans.remove(&file_name(&key.0, &key.1)).then_some(0);
        Entry {
            id,
            rev,
            lists: None,
            base_rev: None,
            baseline_at: 0,
            baseline_unknown: false,
            saving: false,
            rewrite_at: None,
            rewrites: 0,
            views: BTreeMap::new(),
            disk: DiskState {
                written,
                first_pending: None,
                due: None,
            },
        }
    }

    fn key_of_id(&self, id: u64) -> Option<Key> {
        self.entries
            .iter()
            .find(|(_, entry)| entry.id == id)
            .map(|(key, _)| key.clone())
    }

    /// The file of a removed or moved entry goes at the next checkpoint.
    fn orphan(&mut self, key: &Key, entry: &Entry, now: Instant) {
        if entry.disk.written.is_some() {
            self.orphans.insert(file_name(&key.0, &key.1));
            self.orphans_due = Some(self.orphans_due.map_or(now, |due| due.min(now)));
        }
    }

    /// A file just written for an entry that went or moved meanwhile: the live entry of that name takes it, else it goes.
    fn stray_file(&mut self, name: String, now: Instant) {
        let holder = self
            .entries
            .iter_mut()
            .find(|(key, _)| file_name(&key.0, &key.1) == name);
        match holder {
            Some((_, entry)) => {
                entry.disk.written = Some(0);
                entry.schedule(now);
            }
            None => {
                self.orphans.insert(name);
                self.orphans_due = Some(self.orphans_due.map_or(now, |due| due.min(now)));
            }
        }
    }

    fn daemon_keys(&self, daemon_id: &str) -> Vec<Key> {
        self.entries
            .keys()
            .filter(|key| key.0 == daemon_id)
            .cloned()
            .collect()
    }
}

enum Emit {
    Updated(Vec<String>, DraftNotice),
    Changed(DraftsChanged),
    Unwritten(bool),
}

fn changed_event(key: &Key, (dirty, saving): (bool, bool)) -> Emit {
    Emit::Changed(DraftsChanged {
        daemon_id: key.0.clone(),
        path: key.1.clone(),
        dirty,
        saving,
    })
}

/// `drafts:changed` when `dirty` or `saving` moved from `before`.
fn note_state(key: &Key, before: (bool, bool), entry: &Entry, out: &mut Vec<Emit>) {
    if entry.state() != before {
        out.push(changed_event(key, entry.state()));
    }
}

/// The mirror: the entry to each window holding a view of it — to `sender`'s window only when it holds a second view.
fn mirror(key: &Key, entry: &Entry, sender: Option<&str>, out: &mut Vec<Emit>) {
    let windows: Vec<String> = entry
        .views
        .iter()
        .filter(|(window, count)| Some(window.as_str()) != sender || **count > 1)
        .map(|(window, _)| window.clone())
        .collect();
    if !windows.is_empty() {
        out.push(Emit::Updated(
            windows,
            DraftNotice {
                entry: entry.snapshot(key),
                map: None,
            },
        ));
    }
}

/// One checkpoint file operation, decided under the lock and done outside it.
struct Job {
    id: u64,
    key: Key,
    name: String,
    rev: u64,
    /// `None` = remove the file (the entry turned clean).
    bytes: Option<Vec<u8>>,
}

pub struct PresetDrafts {
    state: Mutex<Drafts>,
    /// Held across every file operation — reads and checkpoints run one at a time, in the order they decided.
    io: Mutex<()>,
    daemon: Arc<dyn DraftDaemon>,
    events: Arc<dyn DraftEvents>,
    disk: Arc<dyn DraftDisk>,
    clock: Clock,
    /// Wakes the checkpoint loop after a change.
    wake: tokio::sync::Notify,
}

fn check_daemon_id(daemon_id: &str) -> Result<String, DraftRefusal> {
    let id = daemon_id.trim();
    if id.is_empty() || id.chars().count() > MAX_DAEMON_ID_CHARS || id.chars().any(char::is_control)
    {
        return Err(refused(
            INVALID_ARGUMENT,
            "daemon_id must be the library.status daemon_id",
        ));
    }
    Ok(id.to_owned())
}

fn check_path(field: &str, path: &str) -> Result<String, DraftRefusal> {
    crate::layout::library_view::virtual_path(field, path).map_err(|refusal| {
        refused(
            INVALID_ARGUMENT,
            match refusal {
                crate::layout::library_view::ViewRefused::Invalid(text) => text,
                other => format!("{other:?}"),
            },
        )
    })
}

fn check_paths(field: &str, paths: &[String]) -> Result<Vec<String>, DraftRefusal> {
    paths.iter().map(|path| check_path(field, path)).collect()
}

fn key_of(daemon_id: &str, path: &str) -> Result<Key, DraftRefusal> {
    Ok((check_daemon_id(daemon_id)?, check_path("path", path)?))
}

fn check_size(current: &Map<String, Value>) -> Result<(), DraftRefusal> {
    let bytes = serde_json::to_vec(current).map_or(usize::MAX, |bytes| bytes.len());
    if bytes > MAX_LISTS_BYTES {
        return Err(refused(
            INVALID_ARGUMENT,
            format!("current is {bytes} bytes — the limit is {MAX_LISTS_BYTES}"),
        ));
    }
    Ok(())
}

impl PresetDrafts {
    pub(crate) fn new(
        daemon: Arc<dyn DraftDaemon>,
        events: Arc<dyn DraftEvents>,
        disk: Arc<dyn DraftDisk>,
        clock: Clock,
    ) -> Self {
        PresetDrafts {
            state: Mutex::new(Drafts::default()),
            io: Mutex::new(()),
            daemon,
            events,
            disk,
            clock,
            wake: tokio::sync::Notify::new(),
        }
    }

    fn now(&self) -> Instant {
        (self.clock)()
    }

    fn emit(&self, out: Vec<Emit>) {
        for emit in out {
            match emit {
                Emit::Updated(windows, notice) => self.events.updated(&windows, &notice),
                Emit::Changed(change) => self.events.changed(&change),
                Emit::Unwritten(failed) => self.events.unwritten(&DraftsUnwritten { failed }),
            }
        }
        self.wake.notify_one();
        if self.answered_quit() {
            self.events.quit_unblocked();
        }
    }

    /// The held quit's drafts are all clean or gone: the hold ends here, once.
    // ADR-0451: no page resumes a quit — the person's answers ([Save] · [Don't save]) end the hold through the store itself.
    fn answered_quit(&self) -> bool {
        let mut s = sync::lock(&self.state);
        let Some(held) = &s.quit_held else {
            return false;
        };
        let answered = held.drafts.iter().all(|draft| {
            s.entries
                .get(&(draft.daemon_id.clone(), draft.path.clone()))
                .is_none_or(|entry| !entry.dirty())
        });
        if answered {
            s.quit_held = None;
        }
        answered
    }

    /// Reads `daemon_id`'s draft files once, the first time that id is asked for.
    fn read_files(&self, daemon_id: &str) {
        if sync::lock(&self.state).read_daemons.contains(daemon_id) {
            return;
        }
        let _io = sync::lock(&self.io);
        if sync::lock(&self.state).read_daemons.contains(daemon_id) {
            return;
        }
        let files = match self.disk.read_all() {
            Ok(files) => files,
            Err(e) => {
                tracing::warn!("draft folder unreadable; no drafts restored: {e}");
                Vec::new()
            }
        };
        let now = self.now();
        let mut out = Vec::new();
        {
            let mut s = sync::lock(&self.state);
            s.read_daemons.insert(daemon_id.to_owned());
            for (name, text) in files {
                let read = text
                    .map_err(|e| e.to_string())
                    .and_then(|text| disk::decode(&text));
                let draft = match read {
                    Ok(draft) => draft,
                    Err(e) => {
                        tracing::warn!(file = %name, "draft file unusable; left as it is: {e}");
                        continue;
                    }
                };
                if draft.daemon_id != daemon_id {
                    continue;
                }
                s.last_rev = s.last_rev.max(draft.rev);
                let key = (draft.daemon_id, draft.path);
                // A second file of one key (one of them under an old name) is left as it is.
                if s.entries.contains_key(&key) {
                    continue;
                }
                if draft.current == draft.baseline {
                    s.orphans.insert(name);
                    s.orphans_due = Some(now);
                    continue;
                }
                let proper = file_name(&key.0, &key.1) == name;
                if !proper {
                    s.orphans.insert(name);
                    s.orphans_due = Some(now);
                }
                let id = bump(&mut s.last_id);
                let mut entry = Entry {
                    id,
                    rev: draft.rev,
                    lists: Some(Lists {
                        current: draft.current,
                        baseline: draft.baseline,
                    }),
                    base_rev: draft.base_rev,
                    baseline_at: draft.rev,
                    baseline_unknown: draft.baseline_unknown,
                    saving: false,
                    rewrite_at: None,
                    rewrites: 0,
                    views: BTreeMap::new(),
                    disk: DiskState {
                        written: proper.then_some(draft.rev),
                        first_pending: None,
                        due: None,
                    },
                };
                entry.schedule(now);
                out.push(changed_event(&key, entry.state()));
                s.entries.insert(key, entry);
            }
        }
        self.emit(out);
    }

    /// `draft_open` — registers a view of `window` and answers the entry (created not loaded when absent).
    pub fn open(
        &self,
        window: &str,
        daemon_id: &str,
        path: &str,
    ) -> Result<DraftSnapshot, DraftRefusal> {
        let key = key_of(daemon_id, path)?;
        self.read_files(&key.0);
        let mut s = sync::lock(&self.state);
        if !s.entries.contains_key(&key) {
            let entry = s.new_entry(&key);
            s.entries.insert(key.clone(), entry);
        }
        let entry = s.entries.get_mut(&key).expect("inserted above when absent");
        *entry.views.entry(window.to_owned()).or_insert(0) += 1;
        Ok(entry.snapshot(&key))
    }

    /// `draft_refresh` — a view read the file (`lists` in the stored shape, `file_rev`) after seeing entry `seen_rev`. The file
    /// becomes the baseline only for a clean or unloaded entry whose baseline did not change after `seen_rev`.
    pub fn refresh(
        &self,
        window: &str,
        daemon_id: &str,
        path: &str,
        seen_rev: u64,
        lists: Map<String, Value>,
        file_rev: String,
    ) -> Result<RefreshAnswer, DraftRefusal> {
        let key = key_of(daemon_id, path)?;
        check_size(&lists)?;
        self.read_files(&key.0);
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            let Drafts {
                entries, last_rev, ..
            } = &mut *s;
            let entry = entries.get_mut(&key).ok_or_else(|| gone(&key.1))?;
            let before = entry.state();
            let mut baseline_changed = false;
            let mut changed = false;
            // ADR-0525: the order is the shell's own `rev` — file `rev`s are content hashes and cannot be ordered.
            if !entry.dirty() && entry.baseline_at <= seen_rev {
                let same = entry
                    .lists
                    .as_ref()
                    .is_some_and(|held| held.current == lists && held.baseline == lists)
                    && entry.base_rev.as_deref() == Some(file_rev.as_str())
                    && !entry.baseline_unknown;
                if !same {
                    entry.lists = Some(Lists {
                        current: lists.clone(),
                        baseline: lists,
                    });
                    entry.base_rev = Some(file_rev.clone());
                    entry.baseline_unknown = false;
                    baseline_changed = true;
                }
                entry.rewrite_at = None;
            } else if let (Some(at), Some(held)) = (entry.rewrite_at, entry.lists.as_ref()) {
                // The first read at or after a structural rewrite: a file holding just that rewrite moves `base_rev` without the
                //   hint; a read started before it does not use up the pass.
                if seen_rev >= at {
                    entry.rewrite_at = None;
                    if held.baseline == lists
                        && entry.base_rev.as_deref() != Some(file_rev.as_str())
                    {
                        entry.base_rev = Some(file_rev.clone());
                        changed = true;
                    }
                }
            }
            if baseline_changed || changed {
                let rev = bump(last_rev);
                if baseline_changed {
                    entry.baseline_at = rev;
                }
                entry.changed_at(rev, now);
                mirror(&key, entry, Some(window), &mut out);
            }
            note_state(&key, before, entry, &mut out);
            let hint = entry.dirty() && entry.base_rev.as_deref() != Some(file_rev.as_str());
            RefreshAnswer {
                entry: entry.snapshot(&key),
                hint,
            }
        };
        self.emit(out);
        Ok(answer)
    }

    /// `draft_write` — a view's whole lists; answers the entry `rev`.
    pub fn write(
        &self,
        window: &str,
        daemon_id: &str,
        path: &str,
        current: Map<String, Value>,
    ) -> Result<u64, DraftRefusal> {
        let key = key_of(daemon_id, path)?;
        check_size(&current)?;
        self.read_files(&key.0);
        let now = self.now();
        let mut out = Vec::new();
        let rev = {
            let mut s = sync::lock(&self.state);
            let Drafts {
                entries, last_rev, ..
            } = &mut *s;
            let entry = entries.get_mut(&key).ok_or_else(|| gone(&key.1))?;
            let before = entry.state();
            let lists = entry.lists.as_mut().ok_or_else(|| {
                refused(
                    NOT_LOADED,
                    format!("{:?} is not loaded — refresh it first", key.1),
                )
            })?;
            if lists.current != current {
                lists.current = current;
                let rev = bump(last_rev);
                entry.changed_at(rev, now);
                mirror(&key, entry, Some(window), &mut out);
                note_state(&key, before, entry, &mut out);
            }
            entry.rev
        };
        self.emit(out);
        Ok(rev)
    }

    /// `draft_close` — one view of `window` went; a clean entry with no view goes.
    pub fn close(&self, window: &str, daemon_id: &str, path: &str) -> Result<(), DraftRefusal> {
        let key = key_of(daemon_id, path)?;
        let now = self.now();
        let mut s = sync::lock(&self.state);
        let entry = s.entries.get_mut(&key).ok_or_else(|| gone(&key.1))?;
        if let Some(count) = entry.views.get_mut(window) {
            *count -= 1;
            if *count == 0 {
                entry.views.remove(window);
            }
        }
        if entry.view_count() == 0 && !entry.dirty() {
            let entry = s.entries.remove(&key).expect("held above");
            s.orphan(&key, &entry, now);
        }
        drop(s);
        self.wake.notify_one();
        Ok(())
    }

    /// A window was destroyed — its views go with it.
    pub fn window_destroyed(&self, window: &str) {
        let now = self.now();
        let mut s = sync::lock(&self.state);
        let mut gone_keys = Vec::new();
        for (key, entry) in s.entries.iter_mut() {
            if entry.views.remove(window).is_some() && entry.view_count() == 0 && !entry.dirty() {
                gone_keys.push(key.clone());
            }
        }
        for key in gone_keys {
            if let Some(entry) = s.entries.remove(&key) {
                s.orphan(&key, &entry, now);
            }
        }
        drop(s);
        self.wake.notify_one();
    }

    /// `draft_revert` — `current` := `baseline`.
    pub fn revert(
        &self,
        window: Option<&str>,
        daemon_id: &str,
        path: &str,
    ) -> Result<RevertAnswer, DraftRefusal> {
        let key = key_of(daemon_id, path)?;
        self.read_files(&key.0);
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            let Drafts {
                entries, last_rev, ..
            } = &mut *s;
            let entry = entries.get_mut(&key).ok_or_else(|| gone(&key.1))?;
            let before = entry.state();
            let reverted = entry.dirty();
            if let (true, Some(lists)) = (reverted, entry.lists.as_mut()) {
                lists.current = lists.baseline.clone();
                let rev = bump(last_rev);
                entry.changed_at(rev, now);
                mirror(&key, entry, window, &mut out);
                note_state(&key, before, entry, &mut out);
            }
            RevertAnswer {
                path: key.1.clone(),
                reverted,
                entry: entry.snapshot(&key),
            }
        };
        self.emit(out);
        Ok(answer)
    }

    /// `draft_discard_all` — reverts every draft of `daemon_id` dirty now.
    pub fn discard_all(&self, daemon_id: &str) -> Result<Vec<RevertAnswer>, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        self.read_files(&daemon_id);
        let dirty: Vec<String> = {
            let s = sync::lock(&self.state);
            s.entries
                .iter()
                .filter(|(key, entry)| key.0 == daemon_id && entry.dirty())
                .map(|(key, _)| key.1.clone())
                .collect()
        };
        dirty
            .iter()
            .map(|path| self.revert(None, &daemon_id, path))
            .filter(|answer| !matches!(answer, Err(refusal) if refusal.code == DRAFT_GONE))
            .collect()
    }

    /// `draft_list` — the dirty drafts of `daemon_id`.
    pub fn list(&self, daemon_id: &str) -> Result<DraftList, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        self.read_files(&daemon_id);
        let s = sync::lock(&self.state);
        Ok(DraftList {
            drafts: s
                .entries
                .iter()
                .filter(|(key, entry)| key.0 == daemon_id && entry.dirty())
                .map(|(key, entry)| DraftListRow {
                    path: key.1.clone(),
                    saving: entry.saving,
                })
                .collect(),
            unwritten: s.unwritten,
        })
    }

    // ── Save ─────────────────────────────────────────────────────────────────────────────────

    /// `draft_save` — saves one draft over the shell's daemon connection. `window` = the asking view's window (`None` = Save All).
    pub async fn save(
        &self,
        window: Option<&str>,
        daemon_id: &str,
        path: &str,
    ) -> Result<SaveAnswer, DraftRefusal> {
        let key = key_of(daemon_id, path)?;
        self.read_files(&key.0);
        let mut out = Vec::new();
        let id = {
            let mut s = sync::lock(&self.state);
            let entry = s.entries.get_mut(&key).ok_or_else(|| gone(&key.1))?;
            let outcome = if entry.saving {
                Some(SaveOutcome::Busy)
            } else if !entry.dirty() {
                Some(SaveOutcome::Clean)
            } else {
                None
            };
            if let Some(outcome) = outcome {
                return Ok(SaveAnswer {
                    path: key.1.clone(),
                    outcome,
                    entry: Some(entry.snapshot(&key)),
                });
            }
            let before = entry.state();
            entry.saving = true;
            mirror(&key, entry, window, &mut out);
            note_state(&key, before, entry, &mut out);
            entry.id
        };
        self.emit(out);
        Ok(self.save_marked(id, &key, window).await)
    }

    /// The save of a draft already marked `saving`; every way out clears the mark ([`Self::settle`]).
    async fn save_marked(&self, id: u64, key: &Key, window: Option<&str>) -> SaveAnswer {
        if let Err(outcome) = self.check_daemon(&key.0).await {
            return self.settle(id, key, window, |_, _, _| outcome);
        }
        // A draft with no view (restored, or closed earlier) is checked against its file first.
        let viewless = {
            let s = sync::lock(&self.state);
            s.key_of_id(id).and_then(|at| {
                let entry = &s.entries[&at];
                (entry.view_count() == 0).then(|| {
                    (
                        at.1.clone(),
                        entry.base_rev.clone(),
                        entry.lists.as_ref().map(|lists| lists.baseline.clone()),
                    )
                })
            })
        };
        if let Some((path, base_rev, Some(baseline))) = viewless {
            match self.daemon.preset_get(&path).await {
                Err(failure) => {
                    let message = failure.message();
                    return self.settle(id, key, window, |_, _, _| SaveOutcome::ReadFailed {
                        message,
                    });
                }
                Ok(read) => {
                    let Some(file_rev) = read.get("rev").and_then(Value::as_str).map(str::to_owned)
                    else {
                        return self.settle(id, key, window, |_, _, _| SaveOutcome::ReadFailed {
                            message: "preset.get answered no rev".to_owned(),
                        });
                    };
                    if base_rev.as_deref() != Some(file_rev.as_str()) {
                        // ADR-0525 decision 2: a file holding just a structural rewrite (or the baseline as it is) still saves.
                        let holds_baseline = rewrite::project_read(&read, &baseline) == baseline;
                        let accepted =
                            holds_baseline && self.take_base_rev(id, &baseline, &file_rev);
                        if !accepted {
                            return self.settle(id, key, window, |_, _, _| {
                                SaveOutcome::ChangedMeanwhile { file_rev }
                            });
                        }
                    }
                }
            }
        }
        // What is sent: `current` now, only the fields that differ from the baseline (every field when it is unknown).
        let sending = {
            let s = sync::lock(&self.state);
            s.key_of_id(id).and_then(|at| {
                let entry = &s.entries[&at];
                let lists = entry.lists.as_ref()?;
                let mut args = Map::new();
                args.insert("path".to_owned(), Value::String(at.1.clone()));
                for (name, value) in &lists.current {
                    if entry.baseline_unknown || lists.baseline.get(name) != Some(value) {
                        args.insert(name.clone(), value.clone());
                    }
                }
                Some((lists.current.clone(), args, entry.rewrites))
            })
        };
        let Some((sent, args, rewrites)) = sending else {
            return self.settle(id, key, window, |_, _, _| SaveOutcome::Gone);
        };
        let reply = self.daemon.preset_save(args).await;
        self.settle(id, key, window, move |entry, last_rev, now| match reply {
            Ok(rev) => {
                if let Some(lists) = entry.lists.as_mut() {
                    if entry.rewrites == rewrites {
                        lists.baseline = sent.clone();
                        entry.baseline_unknown = false;
                    } else {
                        // Moved or rewritten during the save: what the file now holds is not known.
                        entry.baseline_unknown = true;
                    }
                }
                entry.base_rev = Some(rev);
                let rev = bump(last_rev);
                entry.baseline_at = rev;
                entry.changed_at(rev, now);
                SaveOutcome::Saved {
                    same: entry.lists.as_ref().map(|lists| &lists.current) == Some(&sent),
                }
            }
            Err(DaemonFailure::Refused {
                code,
                message,
                args,
            }) => SaveOutcome::Refused {
                code,
                message,
                args,
            },
            Err(DaemonFailure::NoAnswer(message)) => {
                if !entry.baseline_unknown {
                    entry.baseline_unknown = true;
                    let rev = bump(last_rev);
                    entry.changed_at(rev, now);
                }
                SaveOutcome::NoAnswer { message }
            }
        })
    }

    /// The connected daemon is the draft's — read again when not known yet.
    async fn check_daemon(&self, wanted: &str) -> Result<(), SaveOutcome> {
        let (epoch, known) = {
            let s = sync::lock(&self.state);
            (s.connected.epoch, s.connected.id.clone())
        };
        let connected = match known {
            Some(id) => id,
            None => match self.daemon.daemon_id().await {
                Ok(id) => {
                    let mut s = sync::lock(&self.state);
                    if s.connected.epoch == epoch {
                        s.connected.id = Some(id.clone());
                    }
                    id
                }
                Err(failure) => {
                    return Err(SaveOutcome::DaemonUnknown {
                        message: failure.message(),
                    })
                }
            },
        };
        if connected == wanted {
            Ok(())
        } else {
            Err(SaveOutcome::DaemonChanged { connected })
        }
    }

    /// A viewless draft's file holds its baseline under another `rev`: that `rev` becomes `base_rev` — when the baseline is
    /// still the one compared.
    fn take_base_rev(&self, id: u64, compared: &Map<String, Value>, file_rev: &str) -> bool {
        let now = self.now();
        let mut s = sync::lock(&self.state);
        let Some(at) = s.key_of_id(id) else {
            return false;
        };
        let Drafts {
            entries, last_rev, ..
        } = &mut *s;
        let entry = entries.get_mut(&at).expect("found by id above");
        if entry.lists.as_ref().map(|lists| &lists.baseline) != Some(compared) {
            return false;
        }
        entry.base_rev = Some(file_rev.to_owned());
        let rev = bump(last_rev);
        entry.changed_at(rev, now);
        true
    }

    /// Ends a save: clears `saving`, applies `finish` to the entry (found again by id) and tells the views.
    fn settle(
        &self,
        id: u64,
        key: &Key,
        window: Option<&str>,
        finish: impl FnOnce(&mut Entry, &mut u64, Instant) -> SaveOutcome,
    ) -> SaveAnswer {
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            match s.key_of_id(id) {
                None => SaveAnswer {
                    path: key.1.clone(),
                    outcome: SaveOutcome::Gone,
                    entry: None,
                },
                Some(at) => {
                    let Drafts {
                        entries, last_rev, ..
                    } = &mut *s;
                    let entry = entries.get_mut(&at).expect("found by id above");
                    let before = entry.state();
                    entry.saving = false;
                    let rev_before = entry.rev;
                    let outcome = finish(entry, last_rev, now);
                    if entry.rev != rev_before || entry.state() != before {
                        mirror(&at, entry, window, &mut out);
                    }
                    note_state(&at, before, entry, &mut out);
                    SaveAnswer {
                        path: at.1.clone(),
                        outcome,
                        entry: Some(entry.snapshot(&at)),
                    }
                }
            }
        };
        self.emit(out);
        answer
    }

    /// `draft_save_all` — saves every dirty draft of `daemon_id` in path order; a failure leaves the others saved.
    pub async fn save_all(&self, daemon_id: &str) -> Result<Vec<SaveAnswer>, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        self.read_files(&daemon_id);
        let dirty: Vec<String> = {
            let s = sync::lock(&self.state);
            s.entries
                .iter()
                .filter(|(key, entry)| key.0 == daemon_id && entry.dirty())
                .map(|(key, _)| key.1.clone())
                .collect()
        };
        let mut answers = Vec::new();
        for path in dirty {
            match self.save(None, &daemon_id, &path).await {
                Ok(answer) => answers.push(answer),
                Err(refusal) if refusal.code == DRAFT_GONE => answers.push(SaveAnswer {
                    path,
                    outcome: SaveOutcome::Gone,
                    entry: None,
                }),
                Err(refusal) => return Err(refusal),
            }
        }
        Ok(answers)
    }

    // ── Daemon identity ──────────────────────────────────────────────────────────────────────

    /// The daemon link went down — the connected id is unknown until the next link reads it.
    pub fn link_down(&self) {
        let mut s = sync::lock(&self.state);
        s.connected.epoch += 1;
        s.connected.id = None;
    }

    /// A new daemon link: its id is read (`library.status`); a failed read leaves it unknown and a save reads it again.
    pub async fn link_up(&self) {
        let epoch = {
            let mut s = sync::lock(&self.state);
            s.connected.epoch += 1;
            s.connected.id = None;
            s.connected.epoch
        };
        match self.daemon.daemon_id().await {
            Ok(id) => {
                let mut s = sync::lock(&self.state);
                if s.connected.epoch == epoch {
                    s.connected.id = Some(id);
                }
            }
            Err(failure) => tracing::warn!(
                "library.status unread at connect; a draft save reads it again: {}",
                failure.message()
            ),
        }
    }

    // ── Structural replies ───────────────────────────────────────────────────────────────────

    /// `draft_apply_map` — one structural reply applied to every draft of `daemon_id`, open or not: drafts at `trashed` keys
    /// (equal or under) are forgotten first, then every list follows `mapping` / `removed` (`current` always, `baseline` too when
    /// the key after mapping is in `written`), then mapped keys move with their files and view counts — one whose new key still
    /// holds another draft stays where it is.
    // ADR-0525 decision 3 (amends ADR-0338 decision 8)
    pub fn apply_map(
        &self,
        daemon_id: &str,
        mapping: Vec<MapRow>,
        removed: Vec<String>,
        written: Vec<String>,
        trashed: Vec<String>,
    ) -> Result<ApplyMapAnswer, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        let mapping = mapping
            .into_iter()
            .map(|row| {
                Ok(MapRow {
                    from: check_path("mapping.from", &row.from)?,
                    to: check_path("mapping.to", &row.to)?,
                    exact: row.exact,
                })
            })
            .collect::<Result<Vec<_>, DraftRefusal>>()?;
        let removed = check_paths("removed", &removed)?;
        let written = check_paths("written", &written)?;
        let trashed = check_paths("trashed", &trashed)?;
        self.read_files(&daemon_id);
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            let op = bump(&mut s.last_op);

            // 1. The displaced drafts go first, so a draft moving onto their key keeps it.
            let mut displaced: Vec<(Key, Vec<String>)> = Vec::new();
            for key in s.daemon_keys(&daemon_id) {
                if trashed.iter().any(|gone| within(&key.1, gone)) {
                    let entry = s.entries.remove(&key).expect("listed above");
                    s.orphan(&key, &entry, now);
                    out.push(changed_event(&key, (false, false)));
                    displaced.push((key, entry.views.keys().cloned().collect()));
                }
            }

            // 2. The lists, in place.
            let mut before: BTreeMap<Key, (bool, bool)> = BTreeMap::new();
            let mut movers: BTreeMap<Key, String> = BTreeMap::new();
            {
                let Drafts {
                    entries, last_rev, ..
                } = &mut *s;
                for (key, entry) in entries.iter_mut().filter(|(key, _)| key.0 == daemon_id) {
                    before.insert(key.clone(), entry.state());
                    let new_path = rewrite::mapped(&mapping, &key.1);
                    let mut changed = false;
                    let mut baseline_changed = false;
                    if let Some(lists) = entry.lists.as_mut() {
                        let target = new_path.as_deref().unwrap_or(&key.1);
                        let file_rewritten = written
                            .iter()
                            .any(|path| path_key(path) == path_key(target));
                        if let Some(current) = rewrite_lists(&lists.current, &mapping, &removed) {
                            lists.current = current;
                            changed = true;
                        }
                        if file_rewritten {
                            if let Some(baseline) =
                                rewrite_lists(&lists.baseline, &mapping, &removed)
                            {
                                lists.baseline = baseline;
                                baseline_changed = true;
                            }
                        }
                    }
                    if changed || baseline_changed {
                        let rev = bump(last_rev);
                        if baseline_changed {
                            entry.baseline_at = rev;
                            entry.rewrite_at = Some(rev);
                        }
                        entry.rewrites += 1;
                        entry.changed_at(rev, now);
                    }
                    if let Some(new_path) = new_path {
                        movers.insert(key.clone(), new_path);
                    }
                }
            }

            // 3. A move onto a key another draft keeps (or another move took first) leaves that draft at its old key.
            let mut stranded = Vec::new();
            loop {
                let staying: BTreeSet<_> = s
                    .daemon_keys(&daemon_id)
                    .into_iter()
                    .filter(|key| !movers.contains_key(key))
                    .map(|key| path_key(&key.1))
                    .collect();
                let mut claimed = BTreeSet::new();
                let blocked: Vec<Key> = movers
                    .iter()
                    .filter(|(_, to)| {
                        let to = path_key(to);
                        staying.contains(&to) || !claimed.insert(to)
                    })
                    .map(|(key, _)| key.clone())
                    .collect();
                if blocked.is_empty() {
                    break;
                }
                for key in blocked {
                    movers.remove(&key);
                    stranded.push(key.1);
                }
            }
            stranded.sort();

            // 4. The moves, with their files and view counts.
            let mut moved = Vec::new();
            for (old, to) in movers {
                let mut entry = s.entries.remove(&old).expect("a mover is held");
                s.orphan(&old, &entry, now);
                let new = (daemon_id.clone(), to);
                entry.disk.written = s.orphans.remove(&file_name(&new.0, &new.1)).then_some(0);
                entry.disk.first_pending = None;
                entry.schedule(now);
                // The old file goes at the next checkpoint, so the new one is written in that same one.
                if entry.disk.due.is_some() {
                    entry.disk.due = Some(now);
                }
                entry.rewrites += 1;
                out.push(changed_event(&old, (false, false)));
                out.push(changed_event(&new, entry.state()));
                before.remove(&old);
                moved.push(MovedKey {
                    from: old.1.clone(),
                    to: new.1.clone(),
                });
                s.entries.insert(new, entry);
            }
            for (key, was) in &before {
                if let Some(entry) = s.entries.get(key) {
                    note_state(key, *was, entry, &mut out);
                }
            }

            // 5. Every view of this daemon hears the map — an undo stack may hold a mapped path although its draft did not move.
            let map = MapNotice {
                op,
                mapping,
                removed,
                moved,
                displaced: displaced.iter().map(|(key, _)| key.1.clone()).collect(),
            };
            for (key, entry) in s.entries.iter().filter(|(key, _)| key.0 == daemon_id) {
                if !entry.views.is_empty() {
                    out.push(Emit::Updated(
                        entry.views.keys().cloned().collect(),
                        DraftNotice {
                            entry: entry.snapshot(key),
                            map: Some(map.clone()),
                        },
                    ));
                }
            }
            for (key, windows) in displaced {
                if !windows.is_empty() {
                    let entry = s
                        .entries
                        .get(&key)
                        .map_or_else(|| DraftSnapshot::none(&key), |entry| entry.snapshot(&key));
                    out.push(Emit::Updated(
                        windows,
                        DraftNotice {
                            entry,
                            map: Some(map.clone()),
                        },
                    ));
                }
            }
            ApplyMapAnswer { map, stranded }
        };
        self.emit(out);
        Ok(answer)
    }

    /// `draft_forget` — the drafts of `daemon_id` at `paths` or under them go, with their files (a delete's `done` items).
    pub fn forget(
        &self,
        daemon_id: &str,
        paths: Vec<String>,
    ) -> Result<ForgetAnswer, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        let paths = check_paths("paths", &paths)?;
        self.read_files(&daemon_id);
        let now = self.now();
        let mut out = Vec::new();
        let mut forgotten = Vec::new();
        {
            let mut s = sync::lock(&self.state);
            for key in s.daemon_keys(&daemon_id) {
                if paths.iter().any(|path| within(&key.1, path)) {
                    let entry = s.entries.remove(&key).expect("listed above");
                    s.orphan(&key, &entry, now);
                    out.push(changed_event(&key, (false, false)));
                    forgotten.push(key.1);
                }
            }
        }
        self.emit(out);
        Ok(ForgetAnswer { forgotten })
    }

    // ── Persistence ──────────────────────────────────────────────────────────────────────────

    /// When the next checkpoint is due; `None` = nothing pending.
    pub fn next_checkpoint(&self) -> Option<Instant> {
        let s = sync::lock(&self.state);
        s.entries
            .values()
            .filter_map(|entry| entry.disk.due)
            .chain(s.orphans_due)
            .min()
    }

    /// Writes the pending drafts that are due (`everything` = all pending, at quit) and removes the files no draft holds.
    /// Answers the dirty drafts whose write failed.
    pub fn checkpoint(&self, everything: bool) -> Vec<DraftAddress> {
        let _io = sync::lock(&self.io);
        let now = self.now();
        let (jobs, orphans) = {
            let mut s = sync::lock(&self.state);
            let mut jobs = Vec::new();
            for (key, entry) in s.entries.iter_mut() {
                if !entry.disk.due.is_some_and(|at| everything || at <= now) {
                    continue;
                }
                if !entry.disk_pending() {
                    entry.schedule(now);
                    continue;
                }
                jobs.push(Job {
                    id: entry.id,
                    key: key.clone(),
                    name: file_name(&key.0, &key.1),
                    rev: entry.rev,
                    bytes: entry
                        .dirty()
                        .then(|| entry.file(key).map(|file| disk::encode(&file)))
                        .flatten(),
                });
            }
            let orphans: Vec<String> = if everything || s.orphans_due.is_some_and(|at| at <= now) {
                s.orphans_due = None;
                s.orphans.iter().cloned().collect()
            } else {
                Vec::new()
            };
            (jobs, orphans)
        };
        // Writes before removals: a moved draft's new file lands before its old one goes.
        let mut done: Vec<(&Job, io::Result<()>)> = Vec::new();
        for job in &jobs {
            if let Some(bytes) = &job.bytes {
                done.push((job, self.disk.write(&job.name, bytes)));
            }
        }
        for job in &jobs {
            if job.bytes.is_none() {
                done.push((job, self.disk.remove(&job.name)));
            }
        }
        let removed: Vec<(String, io::Result<()>)> = orphans
            .into_iter()
            .map(|name| {
                let result = self.disk.remove(&name);
                (name, result)
            })
            .collect();

        let mut out = Vec::new();
        let mut failed = Vec::new();
        {
            let mut s = sync::lock(&self.state);
            for (job, result) in done {
                let writing = job.bytes.is_some();
                let here = s
                    .key_of_id(job.id)
                    .filter(|at| file_name(&at.0, &at.1) == job.name);
                match result {
                    Ok(()) => {
                        if writing && s.unwritten {
                            s.unwritten = false;
                            tracing::info!("draft files written again");
                            out.push(Emit::Unwritten(false));
                        }
                        if !writing {
                            s.removal_failing = false;
                        }
                        match here {
                            Some(at) => {
                                let entry = s.entries.get_mut(&at).expect("found by id above");
                                entry.disk.written = writing.then_some(job.rev);
                                if !entry.disk_pending() {
                                    entry.schedule(now);
                                }
                            }
                            None if writing => s.stray_file(job.name.clone(), now),
                            None => {}
                        }
                    }
                    Err(e) => {
                        if writing {
                            if s.unwritten {
                                tracing::debug!(path = %job.key.1, "draft file write failed again: {e}");
                            } else {
                                tracing::warn!(path = %job.key.1, "draft file write failed; draft kept in memory: {e}");
                                s.unwritten = true;
                                out.push(Emit::Unwritten(true));
                            }
                        } else if s.removal_failing {
                            tracing::debug!(path = %job.key.1, "draft file removal failed again: {e}");
                        } else {
                            tracing::warn!(path = %job.key.1, "draft file removal failed: {e}");
                            s.removal_failing = true;
                        }
                        if let Some(at) = here {
                            let entry = s.entries.get_mut(&at).expect("found by id above");
                            entry.disk.first_pending = Some(now);
                            entry.disk.due = Some(now + CHECKPOINT_MAX_INTERVAL);
                            if writing && entry.dirty() {
                                failed.push(DraftAddress {
                                    daemon_id: at.0.clone(),
                                    path: at.1.clone(),
                                });
                            }
                        }
                    }
                }
            }
            let mut orphan_failed = false;
            for (name, result) in removed {
                match result {
                    Ok(()) => {
                        s.orphans.remove(&name);
                    }
                    Err(e) => {
                        orphan_failed = true;
                        if s.removal_failing {
                            tracing::debug!(file = %name, "draft file removal failed again: {e}");
                        } else {
                            tracing::warn!(file = %name, "draft file removal failed: {e}");
                            s.removal_failing = true;
                        }
                    }
                }
            }
            if orphan_failed {
                let retry = now + CHECKPOINT_MAX_INTERVAL;
                s.orphans_due = Some(s.orphans_due.map_or(retry, |due| due.min(retry)));
            }
        }
        self.emit(out);
        failed
    }

    /// The checkpoint loop: sleeps until the next due checkpoint or a change, then writes what is due. Runs for the app's life.
    pub async fn run_checkpoints(self: Arc<Self>) {
        loop {
            match self.next_checkpoint() {
                Some(at) => {
                    let wait = at.saturating_duration_since(self.now());
                    tokio::select! {
                        _ = tokio::time::sleep(wait) => {}
                        _ = self.wake.notified() => continue,
                    }
                }
                None => {
                    self.wake.notified().await;
                    continue;
                }
            }
            let store = self.clone();
            if let Err(e) = tokio::task::spawn_blocking(move || store.checkpoint(false)).await {
                tracing::error!("draft checkpoint task ended abnormally: {e}");
            }
        }
    }

    // ── Quit ─────────────────────────────────────────────────────────────────────────────────

    /// The quit's final write, before the daemon is stopped: `Ok` = every dirty draft is on disk and the quit may go on; `Err` =
    /// the quit waits — the main window asks about each listed draft (`drafts:quit-held`, also read by [`Self::quit_held`]).
    // ADR-0338 decision 10: back up, else ask (the VS Code rule) — quitting never asks while the writes succeed.
    pub fn hold_quit(&self) -> Result<(), QuitHeld> {
        let failed = self.checkpoint(true);
        let mut s = sync::lock(&self.state);
        if failed.is_empty() {
            s.quit_held = None;
            return Ok(());
        }
        let held = QuitHeld { drafts: failed };
        s.quit_held = Some(held.clone());
        drop(s);
        self.events.quit_held(&held);
        Err(held)
    }

    /// The quit hold in force, if any — the main window reads it when it mounts after the event.
    pub fn quit_held(&self) -> Option<QuitHeld> {
        sync::lock(&self.state).quit_held.clone()
    }

    /// [Cancel] in the held quit: the hold ends without the quit.
    pub fn cancel_quit(&self) {
        sync::lock(&self.state).quit_held = None;
    }
}

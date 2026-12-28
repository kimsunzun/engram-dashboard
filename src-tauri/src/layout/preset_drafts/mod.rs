//! The preset edit drafts — one draft per preset, keyed by (daemon identity = `library.status` `daemon_id`, opaque here; the
//! preset's virtual path by platform path identity — `path_key`, so two spellings of one preset are one draft, the first spelling
//! kept for display), shared by every library view of that preset in every window. The shell owns it and views render it; the
//! shell performs every save over its own daemon connection.
//!
//! ## Rules (invariants)
//! - **One writer:** this store. Each command is one step under the store lock; a save holds no lock while it waits for the
//!   daemon, so writes keep landing meanwhile (last write wins — ui-rules R4). Notices go out after the lock is released.
//! - **An entry:** `rev` (one store-wide counter, raised on every change of what a view or the file holds, continued from the
//!   files after a restart), `current` · `baseline` (JSON objects in the `preset.save` wire shape the view built; absent = not
//!   loaded), `base_rev` (the file `rev` the baseline came from), `baseline_at` (the `rev` at which the baseline last changed),
//!   `baseline_unknown` (a save got no answer), `saving`. `dirty` = `current` ≠ `baseline` by JSON equality.
//! - **Admission:** a draft's top-level fields are lists (arrays) and never one of `preset.save`'s other argument names
//!   ([`RESERVED_FIELDS`]); sizes are capped; restored files go through the same checks.
//! - **The shell knows no list name** — only that an object item carries its library path in `path` (`rewrite`).
//! - **Views** are counted per (window, key) from `open` / `close`; a window's destroy drops its counts. **An entry that is
//!   clean, has no view and is not saving goes** — checked after every command that can make it so. A command naming a key the
//!   store no longer holds is refused [`DRAFT_GONE`] — the view opens it again.
//! - **Who hears what:** `updated` (the whole entry) to each window holding a view of the key — to the window of the view that
//!   sent the change only when it holds a second view of it; a structural rewrite's notice (with its `map`) to every window
//!   holding a view of any draft of that daemon. `changed` to every window whenever `dirty` or `saving` changes, on forget and on
//!   a re-key (old and new key).
//! - **A save goes out on one daemon connection:** the daemon-id check, the check read of a viewless draft and `preset.save` are
//!   bound to the connection generation the id was read on; a reconnect between them refuses the save before anything is sent.
//! - **Persistence:** a dirty entry is written about [`CHECKPOINT_DELAY`] after its last change, at most
//!   [`CHECKPOINT_MAX_INTERVAL`] after its first unwritten change, at quit and when a phone's app is suspended; its file goes when it turns clean. **A draft's
//!   earlier file (from before a re-key, or found under an old name) is removed only once its own file holds its `rev` or it is
//!   clean.** A failed write keeps the draft and is tried again at the next change or after the maximum interval; `unwritten` is
//!   derived from the dirty drafts whose last write failed. A daemon's files are read when its id is first asked for — again on
//!   the next command while the folder or a file cannot be read, and until then that daemon's drafts are not written; a file that
//!   cannot be read or admitted is never written over or removed. Another daemon's files stay on disk unshown.
//! - **Quit** (tray) writes every pending draft before the daemon is stopped, again (bounded) for a draft that changed while it
//!   wrote, and then closes the store to further changes ([`PresetDrafts::hold_quit`] — it never waits; it runs on the main
//!   thread). A dirty draft still not on disk holds the quit until the person answers for it in the main window. A save in flight
//!   holds it unasked until the saves settle (the quit then runs again) or [`QUIT_SAVE_WAIT`] passes (it then asks, the draft
//!   marked `saving`) — the wait runs off the main thread ([`PresetDrafts::wait_out_saves`]). Each hold has an id: an asked hold
//!   goes on by itself (writing again first) only once every held draft is clean or gone and none is saving; [Cancel] ends only
//!   the hold it names, and a newer hold ends the wait of an older one.
//! - The invokes answer [`DraftRefusal`], not the bus's `CommandError` — they are screen only, never bus commands.
//! - **Known limits:** a draft file that stays unreadable keeps its daemon's restore incomplete for the session (its drafts are
//!   not written: ⚠, and quit asks); a draft near the size caps that a structural rewrite grows past them can be written but is
//!   not restored at the next start; of two files of one key (an old name and the current one) the first read wins; a draft
//!   file that could not be read when a restored draft was moved over its preset may be written over by that draft once it reads;
//!   a tray Quit during the person's own saves can wait unasked longer than [`QUIT_SAVE_WAIT`] (Save All keeps settling and
//!   renewing the hold) or ask later than at once about a draft that is both saving and failed to back up — nothing is lost and
//!   the person sees the saves (user standard 2026-12-20); a [Don't save] answered while that draft's save is still out can be
//!   undone by the save's answer and asked again.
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
use engram_dashboard_platform::fs::PathKey;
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
/// The largest list object a view may send, serialized — far above a real preset's lists, and under the file cap.
const MAX_LISTS_BYTES: usize = 1024 * 1024;
const MAX_LIST_FIELDS: usize = 32;
const MAX_LIST_ITEMS: usize = 4096;
const MAX_DAEMON_ID_CHARS: usize = 256;
const MAX_FILE_REV_CHARS: usize = 256;
/// Paths per argument of a structural reply (`mapping` · `removed` · `written` · `trashed`).
const MAX_MAP_PATHS: usize = 65_536;
/// A restored `rev` above this is not ours — keeps the counter far from overflow and exact as a webview number.
const MAX_REV: u64 = 1 << 52;
/// The quit's final writes run at most this often for drafts that changed while they wrote.
const QUIT_WRITE_ROUNDS: usize = 3;
/// How long the quit waits, unasked, for saves in flight to settle — the daemon link's request timeout (`daemon_client`
/// `REQUEST_TIMEOUT`).
const QUIT_SAVE_WAIT: Duration = Duration::from_secs(30);
/// `preset.save`'s argument names that are not lists — never a draft field.
const RESERVED_FIELDS: [&str; 3] = ["path", "base_rev", "root_generation"];
/// `DiskState::written` of a file whose content is not known (revs start at 1).
const UNKNOWN_FILE: u64 = 0;

/// The key is no longer held (forgotten or moved by another window) — open it again.
pub const DRAFT_GONE: &str = "draft-gone";
pub const INVALID_ARGUMENT: &str = "invalid-argument";
/// A write before the view's first refresh loaded the entry.
pub const NOT_LOADED: &str = "not-loaded";
/// The app is quitting: its drafts are on disk and take no more changes.
pub const QUITTING: &str = "quitting";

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
    fn none(daemon_id: &str, path: &str) -> Self {
        DraftSnapshot {
            daemon_id: daemon_id.to_owned(),
            path: path.to_owned(),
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

/// `drafts:unwritten` — every window: some dirty draft's last write failed (⚠ on "N unsaved"); `false` once none is left.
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

/// `drafts:quit-held` — the main window: the quit waits on these drafts — their final write failed, or a save of them is out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct QuitHeld {
    /// This hold — [Cancel] names it, so it cannot end a later one.
    #[ts(type = "number")]
    pub hold: u64,
    pub drafts: Vec<HeldDraft>,
}

/// One draft a quit hold waits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct HeldDraft {
    pub daemon_id: String,
    pub path: String,
    /// A save of it was still out when the hold was made ("still saving"); `false` = its file could not be written. As of the
    /// hold — the live `saving` comes with `drafts:changed`.
    pub saving: bool,
}

/// What [`PresetDrafts::hold_quit`] decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuitStep {
    /// Every dirty draft is on disk and no save is out; the store is closed — the quit goes on.
    Go,
    /// Only saves in flight keep the quit: this hold waits for them unasked ([`PresetDrafts::wait_out_saves`]).
    Waiting(u64),
    /// The person is asked about these drafts (`drafts:quit-held` went out).
    Held(QuitHeld),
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
    /// The daemon connection changed during the save — nothing was sent; save again.
    LinkChanged,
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
    /// Drafts could not be written to disk — a dirty draft whose last write failed or could not be tried.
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
    /// No answer (not sent, timeout, link loss, an answer that could not be read, the daemon's own "no outcome" codes) — a write may
    ///   have happened.
    NoAnswer(String),
    /// The connection the request was bound to is no longer the live one — nothing was sent.
    LinkChanged,
}

impl DaemonFailure {
    fn message(&self) -> String {
        match self {
            DaemonFailure::Refused { code, message, .. } => format!("{code}: {message}"),
            DaemonFailure::NoAnswer(why) => why.clone(),
            DaemonFailure::LinkChanged => "the daemon connection changed".to_owned(),
        }
    }
}

/// The daemon requests of the store — ADR-0012 seam (production = the shell's daemon connection, tests = a fake). `link` = the
/// connection generation a request is bound to: it is refused ([`DaemonFailure::LinkChanged`]) unless that connection is the live one.
pub trait DraftDaemon: Send + Sync {
    /// The connected daemon's `library.status` `daemon_id`, and the generation of the connection it was read on.
    fn daemon_id(&self) -> BoxFuture<'_, Result<(u64, String), DaemonFailure>>;
    /// `preset.get {path}` — its answer.
    fn preset_get<'a>(
        &'a self,
        link: u64,
        path: &'a str,
    ) -> BoxFuture<'a, Result<Map<String, Value>, DaemonFailure>>;
    /// `preset.save` with `args` — the answered `rev`.
    fn preset_save(
        &self,
        link: u64,
        args: Map<String, Value>,
    ) -> BoxFuture<'_, Result<String, DaemonFailure>>;
}

/// Where the store's notices go, and the held quit's release — ADR-0012 seam (production = Tauri events and the app's quit,
/// `commands::preset_drafts::HeldQuit`; tests = a recorder).
pub trait DraftEvents: Send + Sync {
    fn updated(&self, windows: &[String], notice: &DraftNotice);
    fn changed(&self, change: &DraftsChanged);
    fn unwritten(&self, notice: &DraftsUnwritten);
    fn quit_held(&self, held: &QuitHeld);
    /// Hold `hold` ended — its drafts answered (saved, reverted or gone), or, unasked, its saves settled or its wait ran out: the
    /// quit runs again unless [Cancel] names this hold first ([`PresetDrafts::take_resume`]).
    fn quit_unblocked(&self, hold: u64);
}

pub type Clock = Arc<dyn Fn() -> Instant + Send + Sync>;

// ── The store ─────────────────────────────────────────────────────────────────────────────────

/// (daemon id, the preset path's platform identity).
type Key = (String, PathKey);

fn key_for(daemon_id: &str, path: &str) -> Key {
    (daemon_id.to_owned(), path_key(path))
}

fn name_of(key: &Key) -> String {
    file_name(&key.0, &key.1.as_os_str().to_string_lossy())
}

struct Lists {
    current: Map<String, Value>,
    baseline: Map<String, Value>,
}

#[derive(Default)]
struct DiskState {
    /// The `rev` its own file holds; [`UNKNOWN_FILE`] = a file of unknown content; `None` = no file.
    written: Option<u64>,
    /// Earlier files of this draft (from before a re-key, or found under an old name) — kept until its own file holds its `rev`
    /// or it is clean.
    superseded: Vec<String>,
    /// Its last write failed or could not be tried — `unwritten` is derived from these.
    failed: bool,
    first_pending: Option<Instant>,
    due: Option<Instant>,
}

struct Entry {
    /// Stable across re-keys — a save finds its entry again by it.
    id: u64,
    /// The spelling shown — the first one opened, or the one a structural rewrite gave.
    path: String,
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
    /// A view wrote lists to it — a draft file found later is then kept apart instead of restored into it.
    edited: bool,
    /// It came from a draft file — a second file of its key is not restored over it.
    restored: bool,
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

    fn idle(&self) -> bool {
        self.view_count() == 0 && !self.dirty() && !self.saving
    }

    fn snapshot(&self, daemon_id: &str) -> DraftSnapshot {
        DraftSnapshot {
            daemon_id: daemon_id.to_owned(),
            path: self.path.clone(),
            rev: self.rev,
            current: self.lists.as_ref().map(|lists| lists.current.clone()),
            baseline: self.lists.as_ref().map(|lists| lists.baseline.clone()),
            base_rev: self.base_rev.clone(),
            dirty: self.dirty(),
            saving: self.saving,
            baseline_unknown: self.baseline_unknown,
        }
    }

    fn file(&self, daemon_id: &str) -> Option<DraftFile> {
        let lists = self.lists.as_ref()?;
        Some(DraftFile {
            version: 1,
            daemon_id: daemon_id.to_owned(),
            path: self.path.clone(),
            rev: self.rev,
            current: lists.current.clone(),
            baseline: lists.baseline.clone(),
            base_rev: self.base_rev.clone(),
            baseline_unknown: self.baseline_unknown,
        })
    }

    /// Its own file holds what a restart needs: its `rev` when dirty.
    fn durable(&self) -> bool {
        !self.dirty() || self.disk.written == Some(self.rev)
    }

    /// The disk does not hold what it should: a dirty entry's `rev`, no file for a clean one, no earlier file left over.
    fn needs_disk(&self) -> bool {
        !self.durable()
            || (!self.dirty() && self.disk.written.is_some())
            || !self.disk.superseded.is_empty()
    }

    /// `rev` := `rev` after a change at `now`, and the checkpoint rescheduled.
    fn changed_at(&mut self, rev: u64, now: Instant) {
        self.rev = rev;
        self.schedule(now);
    }

    fn schedule(&mut self, now: Instant) {
        if !self.needs_disk() {
            self.disk.first_pending = None;
            self.disk.due = None;
            return;
        }
        let first = *self.disk.first_pending.get_or_insert(now);
        self.disk.due = Some((now + CHECKPOINT_DELAY).min(first + CHECKPOINT_MAX_INTERVAL));
    }

    /// After a file operation: scheduled when the disk still lags and nothing is due yet, cleared when it does not.
    fn ensure_scheduled(&mut self, now: Instant) {
        if !self.needs_disk() || self.disk.due.is_none() {
            self.schedule(now);
        }
    }

    fn retry_later(&mut self, now: Instant) {
        self.disk.first_pending = Some(now);
        self.disk.due = Some(now + CHECKPOINT_MAX_INTERVAL);
    }
}

#[derive(Default)]
struct Connected {
    /// Raised on every link change, so a read answered for an older link is not kept.
    epoch: u64,
    /// The connected daemon's id and the connection generation it was read on.
    id: Option<(u64, String)>,
}

struct Hold {
    held: QuitHeld,
    /// The person is asked; `false` = only saves in flight keep it, waited for unasked.
    asked: bool,
    since: Instant,
}

#[derive(Default)]
struct QuitState {
    hold: Option<Hold>,
    /// The hold that ended (answered, or its saves settled or overdue) — its quit is posted and runs again unless [Cancel] names
    /// it first.
    resuming: Option<u64>,
    /// The wait for saves in flight ran out: the next run of the quit asks about drafts still saving at once.
    saves_overdue: bool,
    /// The final writes passed: the store takes no more changes.
    closing: bool,
}

#[derive(Default)]
struct Drafts {
    entries: BTreeMap<Key, Entry>,
    /// The daemons whose files were all read.
    read_daemons: BTreeSet<String>,
    /// The files already looked at (restored, protected or no draft).
    looked_at: BTreeSet<String>,
    /// Files that could not be read or admitted — never written over or removed.
    protected: BTreeSet<String>,
    last_rev: u64,
    last_id: u64,
    last_op: u64,
    last_hold: u64,
    connected: Connected,
    /// Files no draft needs any more (forgotten, displaced, retired, read clean) — removed at the next checkpoint.
    orphans: BTreeSet<String>,
    orphans_due: Option<Instant>,
    /// The `unwritten` value last told.
    unwritten_told: bool,
    removal_failing: bool,
    restore_failing: bool,
    quit: QuitState,
}

fn bump(counter: &mut u64) -> u64 {
    *counter += 1;
    *counter
}

impl Drafts {
    fn new_entry(&mut self, key: &Key, path: &str) -> Entry {
        let id = bump(&mut self.last_id);
        let rev = bump(&mut self.last_rev);
        // A file left by an earlier entry of this key (forgotten, not yet removed) is now this entry's.
        let written = self.orphans.remove(&name_of(key)).then_some(UNKNOWN_FILE);
        Entry {
            id,
            path: path.to_owned(),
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
                ..DiskState::default()
            },
            edited: false,
            restored: false,
        }
    }

    fn key_of_id(&self, id: u64) -> Option<Key> {
        self.entries
            .iter()
            .find(|(_, entry)| entry.id == id)
            .map(|(key, _)| key.clone())
    }

    fn orphan_name(&mut self, name: String, now: Instant) {
        self.orphans.insert(name);
        self.orphans_due = Some(self.orphans_due.map_or(now, |due| due.min(now)));
    }

    /// A removed entry's files go at the next checkpoint — the draft is gone or clean, so none of them is needed.
    fn drop_files(&mut self, key: &Key, entry: Entry, now: Instant) {
        if entry.disk.written.is_some() {
            self.orphan_name(name_of(key), now);
        }
        for name in entry.disk.superseded {
            self.orphan_name(name, now);
        }
    }

    /// Removes every entry that is clean, has no view and is not saving.
    // ADR-0525: a clean draft with no view is no draft — it must not linger for later structural work.
    fn retire_idle(&mut self, now: Instant) {
        let idle: Vec<Key> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.idle())
            .map(|(key, _)| key.clone())
            .collect();
        for key in idle {
            let entry = self.entries.remove(&key).expect("listed above");
            self.drop_files(&key, entry, now);
        }
    }

    /// A file just written for an entry that went or moved meanwhile: the live entry of that name takes it, else it goes.
    fn stray_file(&mut self, name: String, now: Instant) {
        let holder = self
            .entries
            .iter_mut()
            .find(|(key, _)| name_of(key) == name);
        match holder {
            Some((_, entry)) => {
                entry.disk.written = Some(UNKNOWN_FILE);
                entry.schedule(now);
            }
            None => self.orphan_name(name, now),
        }
    }

    /// The names a draft may not write: unreadable files and other drafts' earlier files.
    fn held_names(&self) -> BTreeSet<String> {
        self.entries
            .values()
            .flat_map(|entry| entry.disk.superseded.iter().cloned())
            .chain(self.protected.iter().cloned())
            .collect()
    }

    fn daemon_keys(&self, daemon_id: &str) -> Vec<Key> {
        self.entries
            .keys()
            .filter(|key| key.0 == daemon_id)
            .cloned()
            .collect()
    }

    /// The dirty drafts whose own file does not hold their `rev`.
    fn unsettled(&self) -> Vec<(DraftAddress, bool)> {
        self.entries
            .iter()
            .filter(|(_, entry)| !entry.durable())
            .map(|(key, entry)| {
                (
                    DraftAddress {
                        daemon_id: key.0.clone(),
                        path: entry.path.clone(),
                    },
                    entry.disk.failed,
                )
            })
            .collect()
    }

    fn refuse_if_closing(&self) -> Result<(), DraftRefusal> {
        if self.quit.closing {
            return Err(refused(
                QUITTING,
                "the app is quitting — drafts take no more changes",
            ));
        }
        Ok(())
    }
}

enum Emit {
    Updated(Vec<String>, DraftNotice),
    Changed(DraftsChanged),
}

fn changed_event(daemon_id: &str, path: &str, (dirty, saving): (bool, bool)) -> Emit {
    Emit::Changed(DraftsChanged {
        daemon_id: daemon_id.to_owned(),
        path: path.to_owned(),
        dirty,
        saving,
    })
}

/// `drafts:changed` when `dirty` or `saving` moved from `before`.
fn note_state(key: &Key, before: (bool, bool), entry: &Entry, out: &mut Vec<Emit>) {
    if entry.state() != before {
        out.push(changed_event(&key.0, &entry.path, entry.state()));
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
                entry: entry.snapshot(&key.0),
                map: None,
            },
        ));
    }
}

/// One checkpoint file operation, decided under the lock and done outside it.
struct Job {
    /// `None` = an orphan.
    id: Option<u64>,
    name: String,
    rev: u64,
    kind: JobKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    Write,
    /// The entry's own file — it is clean.
    RemoveOwn,
    RemoveSuperseded,
    RemoveOrphan,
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
    /// Wakes the quit's wait for saves ([`Self::wait_out_saves`]) when the hold in force ends or changes.
    quit_changed: tokio::sync::Notify,
}

// ── Admission ─────────────────────────────────────────────────────────────────────────────────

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
    if paths.len() > MAX_MAP_PATHS {
        return Err(refused(
            INVALID_ARGUMENT,
            format!("{field} holds more than {MAX_MAP_PATHS} paths"),
        ));
    }
    paths.iter().map(|path| check_path(field, path)).collect()
}

fn check_rev(field: &str, rev: &str) -> Result<(), DraftRefusal> {
    if rev.chars().count() > MAX_FILE_REV_CHARS || rev.chars().any(char::is_control) {
        return Err(refused(
            INVALID_ARGUMENT,
            format!("{field} must be a file rev"),
        ));
    }
    Ok(())
}

/// What a key's address is: (daemon id, path as spelled).
fn address(daemon_id: &str, path: &str) -> Result<(String, String), DraftRefusal> {
    Ok((check_daemon_id(daemon_id)?, check_path("path", path)?))
}

/// A list object: lists only (arrays of strings or of objects carrying a string `path`), none named as a `preset.save` argument,
/// sizes capped.
// The shell knows no list name (ADR-0270 · TRD M93); refusing the non-list argument names keeps a draft from steering the save.
fn admit_lists(field: &str, lists: &Map<String, Value>) -> Result<(), DraftRefusal> {
    let invalid = |why: String| Err(refused(INVALID_ARGUMENT, format!("{field}: {why}")));
    if lists.len() > MAX_LIST_FIELDS {
        return invalid(format!("more than {MAX_LIST_FIELDS} fields"));
    }
    for (name, value) in lists {
        if RESERVED_FIELDS.contains(&name.as_str()) {
            return invalid(format!("{name:?} is not a list"));
        }
        let Value::Array(items) = value else {
            return invalid(format!("{name:?} is not a list"));
        };
        if items.len() > MAX_LIST_ITEMS {
            return invalid(format!("{name:?} holds more than {MAX_LIST_ITEMS} items"));
        }
        let well_formed = items.iter().all(|item| match item {
            Value::String(_) => true,
            Value::Object(fields) => fields.get("path").is_some_and(Value::is_string),
            _ => false,
        });
        if !well_formed {
            return invalid(format!(
                "{name:?} holds an item that is neither a string nor an object with a string path"
            ));
        }
    }
    let bytes = serde_json::to_vec(lists).map_or(usize::MAX, |bytes| bytes.len());
    if bytes > MAX_LISTS_BYTES {
        return invalid(format!("{bytes} bytes — the limit is {MAX_LISTS_BYTES}"));
    }
    Ok(())
}

/// A restored file passes the same checks as the invokes; its `rev` is capped.
fn admit_file(draft: &DraftFile) -> Result<String, String> {
    let reason = |refusal: DraftRefusal| refusal.message;
    check_daemon_id(&draft.daemon_id).map_err(reason)?;
    let path = check_path("path", &draft.path).map_err(reason)?;
    admit_lists("current", &draft.current).map_err(reason)?;
    admit_lists("baseline", &draft.baseline).map_err(reason)?;
    if let Some(rev) = &draft.base_rev {
        check_rev("base_rev", rev).map_err(reason)?;
    }
    if draft.rev == 0 || draft.rev > MAX_REV {
        return Err(format!("rev {} is out of range", draft.rev));
    }
    Ok(path)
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
            quit_changed: tokio::sync::Notify::new(),
        }
    }

    fn now(&self) -> Instant {
        (self.clock)()
    }

    /// Sends the notices a command collected, the derived `unwritten` when it moved, and a held quit's release when its drafts
    /// are all answered.
    fn emit(&self, out: Vec<Emit>) {
        for emit in out {
            match emit {
                Emit::Updated(windows, notice) => self.events.updated(&windows, &notice),
                Emit::Changed(change) => self.events.changed(&change),
            }
        }
        let (unwritten, resume) = {
            let mut s = sync::lock(&self.state);
            let unwritten = s
                .entries
                .values()
                .any(|entry| entry.dirty() && entry.disk.failed);
            let told = (unwritten != s.unwritten_told).then_some(unwritten);
            s.unwritten_told = unwritten;
            (told, answered_quit(&mut s))
        };
        if let Some(failed) = unwritten {
            self.events.unwritten(&DraftsUnwritten { failed });
        }
        if let Some(hold) = resume {
            self.quit_changed.notify_waiters();
            self.events.quit_unblocked(hold);
        }
        self.wake.notify_one();
    }

    /// Reads `daemon_id`'s draft files — once they all read; again on the next command while the folder or a file cannot be read.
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
                let mut s = sync::lock(&self.state);
                if !s.restore_failing {
                    tracing::warn!("draft folder unreadable; drafts not restored yet: {e}");
                    s.restore_failing = true;
                }
                return;
            }
        };
        let now = self.now();
        let mut out = Vec::new();
        {
            let mut s = sync::lock(&self.state);
            let mut complete = true;
            for (name, text) in files {
                if s.looked_at.contains(&name) {
                    continue;
                }
                let text = match text {
                    Ok(text) => text,
                    Err(e) => {
                        // Not knowing whose it is, it holds every daemon's restore and is kept from being written over.
                        complete = false;
                        if !s.restore_failing {
                            tracing::warn!(file = %name, "draft file unreadable; tried again later: {e}");
                        }
                        s.protected.insert(name);
                        continue;
                    }
                };
                let draft = match disk::decode(&text) {
                    Ok(draft) => draft,
                    Err(e) => {
                        tracing::warn!(file = %name, "draft file unusable; left as it is: {e}");
                        s.protected.insert(name.clone());
                        s.looked_at.insert(name);
                        continue;
                    }
                };
                if draft.daemon_id != daemon_id {
                    continue;
                }
                s.looked_at.insert(name.clone());
                let path = match admit_file(&draft) {
                    Ok(path) => path,
                    Err(e) => {
                        tracing::warn!(file = %name, "draft file not admitted; left as it is: {e}");
                        s.protected.insert(name);
                        continue;
                    }
                };
                s.protected.remove(&name);
                let key = key_for(daemon_id, &path);
                let proper = name_of(&key) == name;
                s.last_rev = s.last_rev.max(draft.rev);
                if let Some(entry) = s.entries.get_mut(&key) {
                    if entry.restored {
                        // A second file of one key (an old name and the current one): the first read wins; this file is the
                        //   draft's to write over or remove once its own file holds it.
                        if proper {
                            entry.disk.written = Some(UNKNOWN_FILE);
                        } else {
                            entry.disk.superseded.push(name);
                        }
                        entry.schedule(now);
                        continue;
                    }
                    if entry.edited || entry.saving || entry.dirty() {
                        // A draft edited while this file could not be read: the file is kept, and that draft does not write
                        //   over it.
                        s.protected.insert(name);
                        continue;
                    }
                }
                if draft.current == draft.baseline {
                    s.orphan_name(name, now);
                    continue;
                }
                if s.entries.contains_key(&key) {
                    // Opened while this file could not be read and untouched since: the draft is restored into that entry,
                    //   its views kept and told.
                    let rev = bump(&mut s.last_rev);
                    let entry = s.entries.get_mut(&key).expect("checked above");
                    let before = entry.state();
                    entry.lists = Some(Lists {
                        current: draft.current,
                        baseline: draft.baseline,
                    });
                    entry.base_rev = draft.base_rev;
                    entry.baseline_unknown = draft.baseline_unknown;
                    entry.baseline_at = rev;
                    entry.restored = true;
                    entry.disk.written = proper.then_some(UNKNOWN_FILE);
                    if !proper {
                        entry.disk.superseded.push(name);
                    }
                    entry.changed_at(rev, now);
                    mirror(&key, entry, None, &mut out);
                    note_state(&key, before, entry, &mut out);
                    continue;
                }
                let id = bump(&mut s.last_id);
                let mut entry = Entry {
                    id,
                    path,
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
                    edited: false,
                    restored: true,
                    disk: DiskState {
                        written: proper.then_some(draft.rev),
                        // Under an old name: it stays until the draft's own file is written.
                        superseded: if proper { Vec::new() } else { vec![name] },
                        ..DiskState::default()
                    },
                };
                entry.schedule(now);
                out.push(changed_event(daemon_id, &entry.path, entry.state()));
                s.entries.insert(key, entry);
            }
            if complete {
                s.read_daemons.insert(daemon_id.to_owned());
                s.restore_failing = false;
            } else {
                s.restore_failing = true;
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
        let (daemon_id, path) = address(daemon_id, path)?;
        self.read_files(&daemon_id);
        let key = key_for(&daemon_id, &path);
        let mut s = sync::lock(&self.state);
        if !s.entries.contains_key(&key) {
            let entry = s.new_entry(&key, &path);
            s.entries.insert(key.clone(), entry);
        }
        let entry = s.entries.get_mut(&key).expect("inserted above when absent");
        *entry.views.entry(window.to_owned()).or_insert(0) += 1;
        Ok(entry.snapshot(&daemon_id))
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
        let (daemon_id, path) = address(daemon_id, path)?;
        admit_lists("lists", &lists)?;
        check_rev("rev", &file_rev)?;
        self.read_files(&daemon_id);
        let key = key_for(&daemon_id, &path);
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            s.refuse_if_closing()?;
            let Drafts {
                entries, last_rev, ..
            } = &mut *s;
            let entry = entries.get_mut(&key).ok_or_else(|| gone(&path))?;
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
            let answer = RefreshAnswer {
                entry: entry.snapshot(&daemon_id),
                hint,
            };
            s.retire_idle(now);
            answer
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
        let (daemon_id, path) = address(daemon_id, path)?;
        admit_lists("current", &current)?;
        self.read_files(&daemon_id);
        let key = key_for(&daemon_id, &path);
        let now = self.now();
        let mut out = Vec::new();
        let rev = {
            let mut s = sync::lock(&self.state);
            s.refuse_if_closing()?;
            let Drafts {
                entries, last_rev, ..
            } = &mut *s;
            let entry = entries.get_mut(&key).ok_or_else(|| gone(&path))?;
            let before = entry.state();
            let lists = entry.lists.as_mut().ok_or_else(|| {
                refused(
                    NOT_LOADED,
                    format!("{path:?} is not loaded — refresh it first"),
                )
            })?;
            if lists.current != current {
                lists.current = current;
                entry.edited = true;
                let rev = bump(last_rev);
                entry.changed_at(rev, now);
                mirror(&key, entry, Some(window), &mut out);
                note_state(&key, before, entry, &mut out);
            }
            let rev = entry.rev;
            s.retire_idle(now);
            rev
        };
        self.emit(out);
        Ok(rev)
    }

    /// `draft_close` — one view of `window` went.
    pub fn close(&self, window: &str, daemon_id: &str, path: &str) -> Result<(), DraftRefusal> {
        let (daemon_id, path) = address(daemon_id, path)?;
        let key = key_for(&daemon_id, &path);
        let now = self.now();
        {
            let mut s = sync::lock(&self.state);
            let entry = s.entries.get_mut(&key).ok_or_else(|| gone(&path))?;
            if let Some(count) = entry.views.get_mut(window) {
                *count -= 1;
                if *count == 0 {
                    entry.views.remove(window);
                }
            }
            s.retire_idle(now);
        }
        self.emit(Vec::new());
        Ok(())
    }

    /// A window was destroyed — its views go with it.
    pub fn window_destroyed(&self, window: &str) {
        let now = self.now();
        {
            let mut s = sync::lock(&self.state);
            for entry in s.entries.values_mut() {
                entry.views.remove(window);
            }
            s.retire_idle(now);
        }
        self.emit(Vec::new());
    }

    /// `draft_revert` — `current` := `baseline`.
    pub fn revert(
        &self,
        window: Option<&str>,
        daemon_id: &str,
        path: &str,
    ) -> Result<RevertAnswer, DraftRefusal> {
        let (daemon_id, path) = address(daemon_id, path)?;
        self.read_files(&daemon_id);
        self.revert_key(window, &key_for(&daemon_id, &path), &path)
    }

    fn revert_key(
        &self,
        window: Option<&str>,
        key: &Key,
        path: &str,
    ) -> Result<RevertAnswer, DraftRefusal> {
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            s.refuse_if_closing()?;
            let Drafts {
                entries, last_rev, ..
            } = &mut *s;
            let entry = entries.get_mut(key).ok_or_else(|| gone(path))?;
            let before = entry.state();
            let reverted = entry.dirty();
            if let (true, Some(lists)) = (reverted, entry.lists.as_mut()) {
                lists.current = lists.baseline.clone();
                let rev = bump(last_rev);
                entry.changed_at(rev, now);
                mirror(key, entry, window, &mut out);
                note_state(key, before, entry, &mut out);
            }
            let answer = RevertAnswer {
                path: entry.path.clone(),
                reverted,
                entry: entry.snapshot(&key.0),
            };
            s.retire_idle(now);
            answer
        };
        self.emit(out);
        Ok(answer)
    }

    /// The dirty drafts of `daemon_id` with their spelling, in key order.
    fn dirty_of(&self, daemon_id: &str) -> Vec<(Key, String)> {
        let s = sync::lock(&self.state);
        s.entries
            .iter()
            .filter(|(key, entry)| key.0 == daemon_id && entry.dirty())
            .map(|(key, entry)| (key.clone(), entry.path.clone()))
            .collect()
    }

    /// `draft_discard_all` — reverts every draft of `daemon_id` dirty now.
    pub fn discard_all(&self, daemon_id: &str) -> Result<Vec<RevertAnswer>, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        self.read_files(&daemon_id);
        let mut answers = Vec::new();
        for (key, path) in self.dirty_of(&daemon_id) {
            match self.revert_key(None, &key, &path) {
                Ok(answer) => answers.push(answer),
                Err(refusal) if refusal.code == DRAFT_GONE => {}
                Err(refusal) => return Err(refusal),
            }
        }
        Ok(answers)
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
                .map(|(_, entry)| DraftListRow {
                    path: entry.path.clone(),
                    saving: entry.saving,
                })
                .collect(),
            unwritten: s
                .entries
                .values()
                .any(|entry| entry.dirty() && entry.disk.failed),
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
        let (daemon_id, path) = address(daemon_id, path)?;
        self.read_files(&daemon_id);
        self.save_key(window, key_for(&daemon_id, &path), &path)
            .await
    }

    async fn save_key(
        &self,
        window: Option<&str>,
        key: Key,
        path: &str,
    ) -> Result<SaveAnswer, DraftRefusal> {
        let mut out = Vec::new();
        let id = {
            let mut s = sync::lock(&self.state);
            s.refuse_if_closing()?;
            let entry = s.entries.get_mut(&key).ok_or_else(|| gone(path))?;
            let outcome = if entry.saving {
                Some(SaveOutcome::Busy)
            } else if !entry.dirty() {
                Some(SaveOutcome::Clean)
            } else {
                None
            };
            if let Some(outcome) = outcome {
                return Ok(SaveAnswer {
                    path: entry.path.clone(),
                    outcome,
                    entry: Some(entry.snapshot(&key.0)),
                });
            }
            let before = entry.state();
            entry.saving = true;
            mirror(&key, entry, window, &mut out);
            note_state(&key, before, entry, &mut out);
            entry.id
        };
        self.emit(out);
        Ok(self.save_marked(id, &key, path, window).await)
    }

    /// The save of a draft already marked `saving`; every way out clears the mark ([`Self::settle`]). The id check, the viewless
    /// check read and the save are bound to one daemon connection.
    // ADR-0525 decision 2: a reconnect between the check and the send must not let the save reach another daemon.
    async fn save_marked(
        &self,
        id: u64,
        key: &Key,
        path: &str,
        window: Option<&str>,
    ) -> SaveAnswer {
        let link = match self.daemon_link(&key.0).await {
            Ok(link) => link,
            Err(outcome) => return self.settle(id, path, window, |_, _, _| outcome),
        };
        // A draft with no view (restored, or closed earlier) is checked against its file first.
        let viewless = {
            let s = sync::lock(&self.state);
            s.key_of_id(id).and_then(|at| {
                let entry = &s.entries[&at];
                (entry.view_count() == 0).then(|| {
                    (
                        entry.path.clone(),
                        entry.base_rev.clone(),
                        entry.lists.as_ref().map(|lists| lists.baseline.clone()),
                    )
                })
            })
        };
        if let Some((read_path, base_rev, Some(baseline))) = viewless {
            match self.daemon.preset_get(link, &read_path).await {
                Err(DaemonFailure::LinkChanged) => {
                    self.forget_link(link);
                    return self.settle(id, path, window, |_, _, _| SaveOutcome::LinkChanged);
                }
                Err(failure) => {
                    let message = failure.message();
                    return self.settle(id, path, window, |_, _, _| SaveOutcome::ReadFailed {
                        message,
                    });
                }
                Ok(read) => {
                    let Some(file_rev) = read.get("rev").and_then(Value::as_str).map(str::to_owned)
                    else {
                        return self.settle(id, path, window, |_, _, _| SaveOutcome::ReadFailed {
                            message: "preset.get answered no rev".to_owned(),
                        });
                    };
                    if base_rev.as_deref() != Some(file_rev.as_str()) {
                        // ADR-0525 decision 2: a file holding just a structural rewrite (or the baseline as it is) still saves.
                        let holds_baseline = rewrite::project_read(&read, &baseline) == baseline;
                        let accepted =
                            holds_baseline && self.take_base_rev(id, &baseline, &file_rev);
                        if !accepted {
                            return self.settle(id, path, window, |_, _, _| {
                                SaveOutcome::ChangedMeanwhile { file_rev }
                            });
                        }
                    }
                }
            }
        }
        // What is sent: `current` now, only the fields that differ from the baseline (every field when it is unknown); `path`
        //   last, so no field of the draft names the target.
        let sending = {
            let s = sync::lock(&self.state);
            s.key_of_id(id).and_then(|at| {
                let entry = &s.entries[&at];
                let lists = entry.lists.as_ref()?;
                let mut args = Map::new();
                for (name, value) in &lists.current {
                    if entry.baseline_unknown || lists.baseline.get(name) != Some(value) {
                        args.insert(name.clone(), value.clone());
                    }
                }
                args.insert("path".to_owned(), Value::String(entry.path.clone()));
                Some((lists.current.clone(), args, entry.rewrites))
            })
        };
        let Some((sent, args, rewrites)) = sending else {
            return self.settle(id, path, window, |_, _, _| SaveOutcome::Gone);
        };
        let reply = self.daemon.preset_save(link, args).await;
        if reply == Err(DaemonFailure::LinkChanged) {
            self.forget_link(link);
        }
        self.settle(id, path, window, move |entry, last_rev, now| match reply {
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
            Err(DaemonFailure::LinkChanged) => SaveOutcome::LinkChanged,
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

    /// The connection the save goes out on: the known id's, or one read now — only when no link change came during that read.
    async fn daemon_link(&self, wanted: &str) -> Result<u64, SaveOutcome> {
        let (epoch, known) = {
            let s = sync::lock(&self.state);
            (s.connected.epoch, s.connected.id.clone())
        };
        let (link, connected) = match known {
            Some(known) => known,
            None => match self.daemon.daemon_id().await {
                Ok((link, id)) => {
                    let mut s = sync::lock(&self.state);
                    if s.connected.epoch != epoch {
                        return Err(SaveOutcome::LinkChanged);
                    }
                    s.connected.id = Some((link, id.clone()));
                    (link, id)
                }
                Err(failure) => {
                    return Err(SaveOutcome::DaemonUnknown {
                        message: failure.message(),
                    })
                }
            },
        };
        if connected == wanted {
            Ok(link)
        } else {
            Err(SaveOutcome::DaemonChanged { connected })
        }
    }

    /// A request bound to `link` found another connection live: the id known for `link` is stale.
    fn forget_link(&self, link: u64) {
        let mut s = sync::lock(&self.state);
        if s.connected
            .id
            .as_ref()
            .is_some_and(|(known, _)| *known == link)
        {
            s.connected.id = None;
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
        path: &str,
        window: Option<&str>,
        finish: impl FnOnce(&mut Entry, &mut u64, Instant) -> SaveOutcome,
    ) -> SaveAnswer {
        let now = self.now();
        let mut out = Vec::new();
        let answer = {
            let mut s = sync::lock(&self.state);
            match s.key_of_id(id) {
                None => SaveAnswer {
                    path: path.to_owned(),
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
                    let answer = SaveAnswer {
                        path: entry.path.clone(),
                        outcome,
                        entry: Some(entry.snapshot(&at.0)),
                    };
                    s.retire_idle(now);
                    answer
                }
            }
        };
        self.emit(out);
        answer
    }

    /// `draft_save_all` — saves every dirty draft of `daemon_id` in key order; a failure leaves the others saved.
    pub async fn save_all(&self, daemon_id: &str) -> Result<Vec<SaveAnswer>, DraftRefusal> {
        let daemon_id = check_daemon_id(daemon_id)?;
        self.read_files(&daemon_id);
        let mut answers = Vec::new();
        for (key, path) in self.dirty_of(&daemon_id) {
            match self.save_key(None, key, &path).await {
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

    /// No daemon connection is open — the connected id is unknown until the next one reads it.
    pub fn link_down(&self) {
        let mut s = sync::lock(&self.state);
        s.connected.epoch += 1;
        s.connected.id = None;
    }

    /// The daemon connection of generation `link` opened: its id is read (`library.status`) and kept when it was read on that
    /// very connection; a failed read leaves it unknown and a save reads it again.
    pub async fn link_up(&self, link: u64) {
        let epoch = {
            let mut s = sync::lock(&self.state);
            s.connected.epoch += 1;
            s.connected.id = None;
            s.connected.epoch
        };
        match self.daemon.daemon_id().await {
            Ok((read_on, id)) => {
                let mut s = sync::lock(&self.state);
                if read_on == link && s.connected.epoch == epoch {
                    s.connected.id = Some((read_on, id));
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
        if mapping.len() > MAX_MAP_PATHS {
            return Err(refused(
                INVALID_ARGUMENT,
                format!("mapping holds more than {MAX_MAP_PATHS} rows"),
            ));
        }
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
            s.refuse_if_closing()?;
            let op = bump(&mut s.last_op);

            // Every key this operation touched, with the spellings it had and its state before — told once, at the end.
            let mut affected: BTreeMap<PathKey, (Vec<String>, (bool, bool))> = BTreeMap::new();

            // 1. The displaced drafts go first, so a draft moving onto their key keeps it.
            let mut displaced: Vec<(String, Vec<String>)> = Vec::new();
            for key in s.daemon_keys(&daemon_id) {
                if trashed
                    .iter()
                    .any(|gone| within(&s.entries[&key].path, gone))
                {
                    let entry = s.entries.remove(&key).expect("listed above");
                    affected
                        .entry(key.1.clone())
                        .or_insert_with(|| (Vec::new(), entry.state()))
                        .0
                        .push(entry.path.clone());
                    displaced.push((entry.path.clone(), entry.views.keys().cloned().collect()));
                    s.drop_files(&key, entry, now);
                }
            }

            // 2. The lists, in place.
            let mut movers: BTreeMap<Key, String> = BTreeMap::new();
            {
                let Drafts {
                    entries, last_rev, ..
                } = &mut *s;
                for (key, entry) in entries.iter_mut().filter(|(key, _)| key.0 == daemon_id) {
                    affected
                        .entry(key.1.clone())
                        .or_insert_with(|| (Vec::new(), entry.state()))
                        .0
                        .push(entry.path.clone());
                    let new_path = rewrite::mapped(&mapping, &entry.path);
                    let mut changed = false;
                    let mut baseline_changed = false;
                    if let Some(lists) = entry.lists.as_mut() {
                        let target = path_key(new_path.as_deref().unwrap_or(&entry.path));
                        let file_rewritten = written.iter().any(|path| path_key(path) == target);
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
                let staying: BTreeSet<PathKey> = s
                    .daemon_keys(&daemon_id)
                    .into_iter()
                    .filter(|key| !movers.contains_key(key))
                    .map(|key| key.1)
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
                    stranded.push(s.entries[&key].path.clone());
                }
            }
            stranded.sort();

            // 4. The moves, with their files and view counts — every mover taken out before any goes in, so a chain (B → C,
            //   then A → B) never lands on an entry still to move.
            let moving: Vec<(Key, String, Entry)> = movers
                .into_iter()
                .map(|(old, to)| {
                    let entry = s.entries.remove(&old).expect("a mover is held");
                    (old, to, entry)
                })
                .collect();
            let mut moved = Vec::new();
            for (old, to, mut entry) in moving {
                let new = key_for(&daemon_id, &to);
                let from = std::mem::replace(&mut entry.path, to);
                if entry.disk.written.is_some() {
                    if new == old {
                        // Same file name, another spelling inside it: written again.
                        entry.disk.written = Some(UNKNOWN_FILE);
                    } else {
                        // ADR-0525: the old file stays until the new one holds the draft.
                        entry.disk.superseded.push(name_of(&old));
                        entry.disk.written = None;
                    }
                }
                if new != old && s.orphans.remove(&name_of(&new)) {
                    entry.disk.written = Some(UNKNOWN_FILE);
                }
                // Back at a name it held before (a rename back): that earlier file is its own slot again, written over in place.
                let own = name_of(&new);
                if let Some(at) = entry.disk.superseded.iter().position(|name| *name == own) {
                    entry.disk.superseded.remove(at);
                    entry.disk.written = Some(UNKNOWN_FILE);
                }
                entry.disk.first_pending = None;
                entry.schedule(now);
                // The old file goes once the new one is written — both in the next checkpoint.
                if entry.disk.due.is_some() {
                    entry.disk.due = Some(now);
                }
                entry.rewrites += 1;
                affected
                    .entry(new.1.clone())
                    .or_insert_with(|| (Vec::new(), (false, false)));
                moved.push(MovedKey {
                    from,
                    to: entry.path.clone(),
                });
                s.entries.insert(new, entry);
            }
            // `drafts:changed` once per touched key, in its final state: the clears first (a key left empty, a spelling no longer
            //   used), then the keys that hold a draft — so a chain (B → C, A → B) never ends on a clear of B.
            let mut finals = Vec::new();
            for (path_identity, (spellings, was)) in affected {
                let key = (daemon_id.clone(), path_identity);
                let now_held = s.entries.get(&key);
                for spelling in &spellings {
                    if now_held.is_none_or(|entry| entry.path != *spelling) && was != (false, false)
                    {
                        out.push(changed_event(&daemon_id, spelling, (false, false)));
                    }
                }
                if let Some(entry) = now_held {
                    let respelled = !spellings.contains(&entry.path);
                    if entry.state() != was || respelled {
                        finals.push(changed_event(&daemon_id, &entry.path, entry.state()));
                    }
                }
            }
            out.extend(finals);

            // 5. Every view of this daemon hears the map — an undo stack may hold a mapped path although its draft did not move.
            let map = MapNotice {
                op,
                mapping,
                removed,
                moved,
                displaced: displaced.iter().map(|(path, _)| path.clone()).collect(),
            };
            for entry in s
                .entries
                .iter()
                .filter(|(key, _)| key.0 == daemon_id)
                .map(|(_, entry)| entry)
            {
                if !entry.views.is_empty() {
                    out.push(Emit::Updated(
                        entry.views.keys().cloned().collect(),
                        DraftNotice {
                            entry: entry.snapshot(&daemon_id),
                            map: Some(map.clone()),
                        },
                    ));
                }
            }
            for (path, windows) in displaced {
                if !windows.is_empty() {
                    let entry = s.entries.get(&key_for(&daemon_id, &path)).map_or_else(
                        || DraftSnapshot::none(&daemon_id, &path),
                        |entry| entry.snapshot(&daemon_id),
                    );
                    out.push(Emit::Updated(
                        windows,
                        DraftNotice {
                            entry,
                            map: Some(map.clone()),
                        },
                    ));
                }
            }
            s.retire_idle(now);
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
            s.refuse_if_closing()?;
            for key in s.daemon_keys(&daemon_id) {
                if paths.iter().any(|path| within(&s.entries[&key].path, path)) {
                    let entry = s.entries.remove(&key).expect("listed above");
                    out.push(changed_event(&daemon_id, &entry.path, (false, false)));
                    forgotten.push(entry.path.clone());
                    s.drop_files(&key, entry, now);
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

    /// Writes the drafts whose write is due (`everything` = all of them, at quit or when a phone's app is suspended), then removes the files no draft needs: a clean
    /// draft's own file, a draft's earlier files once its own holds its `rev`, and orphans. Answers the dirty drafts whose own file
    /// does not hold their `rev` afterwards.
    pub fn checkpoint(&self, everything: bool) -> Vec<DraftAddress> {
        // A daemon whose files could not all be read is read again first — its drafts are not written until they are.
        let waiting: BTreeSet<String> = {
            let s = sync::lock(&self.state);
            s.entries
                .keys()
                .filter(|key| !s.read_daemons.contains(&key.0))
                .map(|key| key.0.clone())
                .collect()
        };
        for daemon_id in waiting {
            self.read_files(&daemon_id);
        }
        let _io = sync::lock(&self.io);
        let now = self.now();
        // With `everything`, each draft the disk lags behind is taken, whether or not its checkpoint is scheduled.
        let due = |at: Option<Instant>| everything || at.is_some_and(|at| at <= now);

        // Writes.
        let writes: Vec<(Job, Vec<u8>)> = {
            let mut s = sync::lock(&self.state);
            let held = s.held_names();
            let Drafts {
                entries,
                read_daemons,
                protected,
                ..
            } = &mut *s;
            let mut jobs = Vec::new();
            for (key, entry) in entries.iter_mut() {
                if entry.durable() || !due(entry.disk.due) {
                    continue;
                }
                let name = name_of(key);
                if !read_daemons.contains(&key.0) || protected.contains(&name) {
                    // Its daemon's files are not all read, or its name holds a file that could not be read: not written over.
                    entry.disk.failed = true;
                    entry.retry_later(now);
                    continue;
                }
                if held.contains(&name) {
                    // Another draft's earlier file — it goes once that draft's own file is written.
                    entry.disk.due = Some(now + CHECKPOINT_DELAY);
                    continue;
                }
                let Some(file) = entry.file(&key.0) else {
                    continue;
                };
                jobs.push((
                    Job {
                        id: Some(entry.id),
                        name,
                        rev: entry.rev,
                        kind: JobKind::Write,
                    },
                    disk::encode(&file),
                ));
            }
            jobs
        };
        let written: Vec<(Job, io::Result<()>)> = writes
            .into_iter()
            .map(|(job, bytes)| {
                let result = self.disk.write(&job.name, &bytes);
                (job, result)
            })
            .collect();
        {
            let mut s = sync::lock(&self.state);
            for (job, result) in written {
                let here = job
                    .id
                    .and_then(|id| s.key_of_id(id))
                    .filter(|at| name_of(at) == job.name);
                match (result, here) {
                    (Ok(()), Some(at)) => {
                        let entry = s.entries.get_mut(&at).expect("found by id above");
                        entry.disk.written = Some(job.rev);
                        entry.disk.failed = false;
                        // ADR-0525: a draft that turned clean during the write now has a file to remove — scheduled here.
                        entry.ensure_scheduled(now);
                    }
                    (Ok(()), None) => s.stray_file(job.name, now),
                    (Err(e), Some(at)) => {
                        let entry = s.entries.get_mut(&at).expect("found by id above");
                        if entry.disk.failed {
                            tracing::debug!(path = %entry.path, "draft file write failed again: {e}");
                        } else {
                            tracing::warn!(path = %entry.path, "draft file write failed; draft kept in memory: {e}");
                        }
                        entry.disk.failed = true;
                        entry.retry_later(now);
                    }
                    (Err(_), None) => {}
                }
            }
        }

        // Removals — decided after the writes, so an earlier file goes only once its replacement landed.
        let removals: Vec<Job> = {
            let mut s = sync::lock(&self.state);
            let mut jobs = Vec::new();
            for entry in s.entries.values() {
                if !due(entry.disk.due) {
                    continue;
                }
                if !entry.dirty() && entry.disk.written.is_some() {
                    jobs.push(Job {
                        id: Some(entry.id),
                        name: String::new(),
                        rev: entry.rev,
                        kind: JobKind::RemoveOwn,
                    });
                }
                if entry.durable() {
                    for name in &entry.disk.superseded {
                        jobs.push(Job {
                            id: Some(entry.id),
                            name: name.clone(),
                            rev: entry.rev,
                            kind: JobKind::RemoveSuperseded,
                        });
                    }
                }
            }
            for job in jobs.iter_mut().filter(|job| job.kind == JobKind::RemoveOwn) {
                let at = s
                    .key_of_id(job.id.expect("set above"))
                    .expect("listed above");
                job.name = name_of(&at);
            }
            if everything || due(s.orphans_due) {
                s.orphans_due = None;
                let held = s.held_names();
                let live: BTreeMap<String, Key> = s
                    .entries
                    .keys()
                    .map(|key| (name_of(key), key.clone()))
                    .collect();
                for name in s.orphans.clone() {
                    if held.contains(&name) {
                        s.orphans.remove(&name);
                    } else if let Some(key) = live.get(&name) {
                        // A live draft holds this name again: the file is its own now.
                        s.orphans.remove(&name);
                        let entry = s.entries.get_mut(key).expect("listed above");
                        entry.disk.written.get_or_insert(UNKNOWN_FILE);
                        entry.ensure_scheduled(now);
                    } else {
                        jobs.push(Job {
                            id: None,
                            name,
                            rev: 0,
                            kind: JobKind::RemoveOrphan,
                        });
                    }
                }
            }
            jobs
        };
        let removed: Vec<(Job, io::Result<()>)> = removals
            .into_iter()
            .map(|job| {
                let result = self.disk.remove(&job.name);
                (job, result)
            })
            .collect();
        let unsettled = {
            let mut s = sync::lock(&self.state);
            let mut failing = false;
            for (job, result) in removed {
                let at = job.id.and_then(|id| s.key_of_id(id));
                match result {
                    Ok(()) => match job.kind {
                        JobKind::RemoveOwn => {
                            if let Some(entry) = at
                                .filter(|at| name_of(at) == job.name)
                                .and_then(|at| s.entries.get_mut(&at))
                            {
                                entry.disk.written = None;
                                entry.ensure_scheduled(now);
                            }
                        }
                        JobKind::RemoveSuperseded => {
                            s.orphans.remove(&job.name);
                            if let Some(entry) = at.and_then(|at| s.entries.get_mut(&at)) {
                                entry.disk.superseded.retain(|name| *name != job.name);
                                entry.ensure_scheduled(now);
                            }
                        }
                        JobKind::RemoveOrphan => {
                            s.orphans.remove(&job.name);
                        }
                        JobKind::Write => {}
                    },
                    Err(e) => {
                        if !s.removal_failing && !failing {
                            tracing::warn!(file = %job.name, "draft file removal failed: {e}");
                        } else {
                            tracing::debug!(file = %job.name, "draft file removal failed again: {e}");
                        }
                        failing = true;
                        match at.and_then(|at| s.entries.get_mut(&at)) {
                            Some(entry) => entry.retry_later(now),
                            None => {
                                let retry = now + CHECKPOINT_MAX_INTERVAL;
                                s.orphans_due =
                                    Some(s.orphans_due.map_or(retry, |due| due.min(retry)));
                            }
                        }
                    }
                }
            }
            s.removal_failing = failing;
            s.unsettled()
        };
        self.emit(Vec::new());
        unsettled.into_iter().map(|(draft, _)| draft).collect()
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

    /// The quit's final write, before the daemon is stopped: every pending draft is written, again (at most [`QUIT_WRITE_ROUNDS`])
    /// while a draft changed during the writes. It never waits — it runs on the main thread.
    /// - [`QuitStep::Go`]: every dirty draft is on disk and no save is out — decided under the store lock together with closing
    ///   the store, so no change lands between the check and the exit.
    /// - [`QuitStep::Waiting`]: only saves in flight keep it. The hold is not asked about: it ends when they settle (the quit then
    ///   runs again — a save changes the baseline when it answers, so its draft is judged after it), or [`Self::wait_out_saves`]
    ///   finds them still out at [`QUIT_SAVE_WAIT`] and the quit runs again and asks.
    /// - [`QuitStep::Held`]: a dirty draft could not be written (or the wait ran out) — the main window asks about each listed
    ///   draft (`drafts:quit-held`, also read by [`Self::quit_held`]); a draft still saving is listed with `saving`.
    // ADR-0338 decision 10: back up, else ask (the VS Code rule) — quitting never asks while the writes succeed.
    pub fn hold_quit(&self) -> QuitStep {
        let mut rounds = 0;
        let (held, asked) = loop {
            rounds += 1;
            self.checkpoint(true);
            let mut s = sync::lock(&self.state);
            let drafts: Vec<HeldDraft> = s
                .entries
                .iter()
                .filter(|(_, entry)| entry.saving || !entry.durable())
                .map(|(key, entry)| HeldDraft {
                    daemon_id: key.0.clone(),
                    path: entry.path.clone(),
                    saving: entry.saving,
                })
                .collect();
            if drafts.is_empty() {
                s.quit = QuitState {
                    closing: true,
                    ..QuitState::default()
                };
                return QuitStep::Go;
            }
            // Another round helps only a draft that changed while it was written — not a failed write or a save in flight.
            let failed = s
                .entries
                .values()
                .any(|entry| !entry.durable() && entry.disk.failed);
            if !failed && drafts.iter().any(|draft| !draft.saving) && rounds < QUIT_WRITE_ROUNDS {
                continue;
            }
            // Judged and held under one lock: a save settling after this ends the hold through `answered_quit`.
            let asked = std::mem::take(&mut s.quit.saves_overdue)
                || drafts.iter().any(|draft| !draft.saving);
            let held = QuitHeld {
                hold: bump(&mut s.last_hold),
                drafts,
            };
            s.quit.hold = Some(Hold {
                held: held.clone(),
                asked,
                since: self.now(),
            });
            s.quit.resuming = None;
            break (held, asked);
        };
        // A wait of an earlier hold ends.
        self.quit_changed.notify_waiters();
        if asked {
            self.events.quit_held(&held);
            QuitStep::Held(held)
        } else {
            QuitStep::Waiting(held.hold)
        }
    }

    /// The wait of unasked hold `hold` for its saves — off the main thread. It ends with the hold (its saves settled, [Cancel], or
    /// a newer hold); still in force [`QUIT_SAVE_WAIT`] after the hold was made, the hold ends and its quit runs again, asking about
    /// the drafts still saving.
    pub async fn wait_out_saves(&self, hold: u64) {
        loop {
            let changed = self.quit_changed.notified();
            tokio::pin!(changed);
            // Registered before the look below, so an end between the look and the wait is not missed.
            changed.as_mut().enable();
            let left = {
                let mut s = sync::lock(&self.state);
                let Some(since) = s
                    .quit
                    .hold
                    .as_ref()
                    .filter(|held| held.held.hold == hold && !held.asked)
                    .map(|held| held.since)
                else {
                    return;
                };
                let left = (since + QUIT_SAVE_WAIT).saturating_duration_since(self.now());
                if left.is_zero() {
                    s.quit.hold = None;
                    s.quit.resuming = Some(hold);
                    s.quit.saves_overdue = true;
                    break;
                }
                left
            };
            tokio::select! {
                _ = tokio::time::sleep(left) => {}
                _ = &mut changed => {}
            }
        }
        tracing::info!(
            hold,
            "draft saves still out at the quit's wait limit; the quit asks"
        );
        self.events.quit_unblocked(hold);
    }

    /// The quit hold the person is asked about, if any — the main window reads it when it mounts after the event.
    pub fn quit_held(&self) -> Option<QuitHeld> {
        sync::lock(&self.state)
            .quit
            .hold
            .as_ref()
            .filter(|held| held.asked)
            .map(|held| held.held.clone())
    }

    /// The posted quit of hold `hold` may go on: `true` once, and only when [Cancel] did not name it first.
    pub fn take_resume(&self, hold: u64) -> bool {
        let mut s = sync::lock(&self.state);
        if s.quit.resuming == Some(hold) {
            s.quit.resuming = None;
            return true;
        }
        false
    }

    /// [Cancel] for hold `hold`: `true` = that hold (its wait included) or its posted quit ended here; a stale or repeated one
    /// changes nothing.
    pub fn cancel_quit(&self, hold: u64) -> bool {
        let cancelled = {
            let mut s = sync::lock(&self.state);
            let cancelled = if s
                .quit
                .hold
                .as_ref()
                .is_some_and(|held| held.held.hold == hold)
            {
                s.quit.hold = None;
                true
            } else if s.quit.resuming == Some(hold) {
                s.quit.resuming = None;
                true
            } else {
                false
            };
            if cancelled {
                s.quit.saves_overdue = false;
            }
            cancelled
        };
        if cancelled {
            self.quit_changed.notify_waiters();
        }
        cancelled
    }
}

/// The hold in force is answered: it ends and its quit is posted — once. An asked hold needs every held draft clean or gone and
/// none saving; an unasked one (only saves were out) needs its saves settled — the quit then judges the drafts again.
// ADR-0451: no page resumes a quit — the person's answers ([Save] · [Don't save]) and the saves settling end the hold through
//   the store itself.
fn answered_quit(s: &mut Drafts) -> Option<u64> {
    let hold = s.quit.hold.as_ref()?;
    let answered = hold.held.drafts.iter().all(|draft| {
        s.entries
            .get(&key_for(&draft.daemon_id, &draft.path))
            .is_none_or(|entry| !entry.saving && (!hold.asked || !entry.dirty()))
    });
    if !answered {
        return None;
    }
    let hold = hold.held.hold;
    s.quit.hold = None;
    s.quit.resuming = Some(hold);
    Some(hold)
}

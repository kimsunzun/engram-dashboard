//! The wire shapes of the invokes and the events, and the refusal codes.

use serde::Serialize;
use serde_json::{Map, Value};
use ts_rs::TS;

use super::rewrite::MapRow;

/// The key is no longer held (forgotten or moved by another window) — open it again.
pub const DRAFT_GONE: &str = "draft-gone";
pub const INVALID_ARGUMENT: &str = "invalid-argument";
/// A write before the view's first refresh loaded the entry.
pub const NOT_LOADED: &str = "not-loaded";
/// The app is quitting: its drafts are on disk and take no more changes.
pub const QUITTING: &str = "quitting";

/// A refused draft command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct DraftRefusal {
    pub code: String,
    pub message: String,
}

pub(super) fn refused(code: &str, message: impl Into<String>) -> DraftRefusal {
    DraftRefusal {
        code: code.to_owned(),
        message: message.into(),
    }
}

pub(super) fn gone(path: &str) -> DraftRefusal {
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
    pub(super) fn none(daemon_id: &str, path: &str) -> Self {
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
    /// Paths whose references went, with those to anything under them.
    pub removed: Vec<String>,
    /// Paths whose references went, the path alone.
    pub removed_exact: Vec<String>,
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

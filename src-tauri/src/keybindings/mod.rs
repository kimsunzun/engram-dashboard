//! The shell's keybindings file — the user's rows, raw, and the shell's two Tauri commands over them ([`KeybindingsService`]). The
//!   frontend owns every row-level meaning; the shell never parses a row's key, area or command (ADR-0528) — it keeps the rows as JSON
//!   values in file order and reports only file-level states ([`KeybindingsFile`]).
//! - Loading is read-only: [`KeybindingsService::load`] creates or changes no file and emits no log (it runs before the logger).
//!   Writes and the load log open with [`KeybindingsService::enable_writes`], which the shell `setup` calls after the logger is up.
//! - No file watcher and no re-read on window focus (ADR-0529): [`KeybindingsService::get`] answers what the shell loaded, last wrote or
//!   last published from a write's disk check. A hand edit applies at the next start, or earlier when the next write finds it.
//! - Locks follow the settings order — disk (`io`) → notification order (`announce`) → state (`state`). `state` is a leaf; `announce`
//!   is the only lock held while the notification port runs, so notifications go out in `rev` order.
//! - `rev` = 0 at load and +1 for each change of the published file state or rows — an own write, or a reload a write's disk check
//!   publishes (`settings` rule).
// ADR-0505 · ADR-0527 · ADR-0528 · ADR-0529

mod service;
mod store;

use ts_rs::TS;

pub use service::{write_and_notify, KeybindingsEvents, KeybindingsService};
pub use store::KeybindingsFiles;

/// How the shell last read the keybindings file — the `file` field of every [`KeybindingsSnapshot`]. Wire spelling = lowercase.
/// The frontend shows a non-`ok`, non-`missing` state on its file band and in `keybindings.list`; the shell logs it at warn.
// ADR-0527 decision 2: `$version` above 1 is never overwritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum KeybindingsFile {
    Ok,
    /// No file — no user rows.
    Missing,
    /// Written by a newer version (any top-level `$version` above 1, duplicates included, also read from a file this build cannot
    /// decode) — rows not applied, never overwritten or copied aside.
    Newer,
    /// Not UTF-8, not JSON, not an object, or no `bindings` array, with no readable top-level `$version` above 1 — rows not applied;
    /// the next write that replaces the file copies the checked bytes to `keybindings.json.corrupt` once the new file is in place (or keeps them in
    /// the staged file when that move fails — the write answer's `recovery` says which).
    Unusable,
    /// Over the size cap (a bounded read, told apart from malformed text) — rows not applied; its `$version` cannot be established, so
    /// it is never overwritten or copied aside.
    Oversized,
    /// The read itself failed (IO) — the rows applied before stay applied, nothing is written.
    Unreadable,
}

/// The answer of `keybindings_get`, part of the answer of `keybindings_write` (`KeybindingsWritten`), and the payload of
/// `keybindings:changed` — always the whole published state.
/// A receiver applies a snapshot only when its `rev` is newer than the one it holds; the first one it sees is applied as is (rev 0 at
/// shell start).
#[derive(Debug, Clone, PartialEq, serde::Serialize, TS)]
#[ts(export)]
pub struct KeybindingsSnapshot {
    // The default ts-rs mapping of u64 is bigint, but serde_json carries it as a number.
    #[ts(type = "number")]
    pub rev: u64,
    pub file: KeybindingsFile,
    /// The file's rows as raw JSON in file order — empty for `missing`, `newer`, `unusable` and `oversized`; for `unreadable` the
    /// rows applied before the failed read. A write keeps each `keep` entry's stored value and writes each `row` entry as given
    /// ([`KeybindingsEntry`]).
    // ts-rs here has no serde-json-impl feature, so the raw values are typed by hand.
    #[ts(type = "unknown[]")]
    pub bindings: Vec<serde_json::Value>,
}

/// One entry of `keybindings_write`'s `rows`, in the order the new file lists them — `{ keep: i }` = row `i` of the snapshot published at
/// `expectedRev`, written as the stored original value; `{ row: … }` = a new or replaced row, written as given. An entry of any
/// other shape (both keys, neither, another key, a `keep` that is not a non-negative integer) is refused as `invalid`, as is a
/// `keep` out of range or used twice. All `keep` 0..n-1 in order and no `row` = a confirmation (nothing written).
// ADR-0528: the shell never looks into rows; a kept row is copied from the stored value, because the frontend's copy went through
//   JavaScript numbers (an integer above 2^53 comes back rounded, `1.0` comes back as `1`) and row equality cannot tell which stored
//   row was meant.
// The shell decodes the entries itself after the rev and disk checks (`service.rs` `resolve_entries`), so an invalid list never
//   masks `stale`; this type is the wire shape for the frontend.
#[derive(Debug, Clone, PartialEq, serde::Serialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum KeybindingsEntry {
    Keep {
        #[ts(type = "number")]
        keep: u64,
    },
    Row {
        #[ts(type = "unknown")]
        row: serde_json::Value,
    },
}

/// The answer of a `keybindings_write` that did not refuse — the published state after it, and what became of the recovery copy.
#[derive(Debug, Clone, PartialEq, serde::Serialize, TS)]
#[ts(export)]
pub struct KeybindingsWritten {
    pub snapshot: KeybindingsSnapshot,
    /// `null` unless this write replaced an `unusable` file.
    pub recovery: Option<RecoveryCopy>,
}

/// Where the checked bytes of the replaced `unusable` file are. `promoted: true` = at `keybindings.json.corrupt`; `false` = the move
/// over `.corrupt` failed after the new file was written, so they stay in the staged file at `path` and `.corrupt` holds an older
/// copy (if any) — point the person at `path`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export)]
pub struct RecoveryCopy {
    pub path: String,
    pub promoted: bool,
}

/// Why `keybindings_write` wrote nothing. Wire spelling = snake_case. Every kind leaves the file, the published state and `rev` as
/// they were, except that `stale`, `newer`, `oversized` and `unreadable` may follow a reload the write's disk check published (that
/// reload's `keybindings:changed` went out before the answer).
// ADR-0529 decision 3
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum KeybindingsWriteErrorKind {
    /// `expectedRev` is not the current `rev`, or the file changed since the shell last read or wrote it. Pull, recompute the same
    /// intent on the new rows and write again.
    Stale,
    /// The file was written by a newer version (any top-level `$version` above 1).
    Newer,
    /// The file on disk is over the size cap — it must be shrunk or removed by hand.
    Oversized,
    /// The new file (envelope included) would be over the size cap.
    OversizedProposal,
    /// The file could not be read right now (IO) — usually a brief lock.
    Unreadable,
    /// The entries are malformed ([`KeybindingsEntry`]) — decided only after the rev and disk checks pass.
    Invalid,
    /// The disk write (or the recovery copy) failed, or writes are not open (before shell setup, or the data folder cannot be written).
    Internal,
}

/// The typed error of `keybindings_write` — `message` is English text for the caller and the log.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, TS, thiserror::Error)]
#[error("{message}")]
#[ts(export)]
pub struct KeybindingsWriteError {
    pub kind: KeybindingsWriteErrorKind,
    pub message: String,
}

impl KeybindingsWriteError {
    fn new(kind: KeybindingsWriteErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests;

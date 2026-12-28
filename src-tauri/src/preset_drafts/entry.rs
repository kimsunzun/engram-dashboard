//! One held draft: its key, its lists and what the disk holds of it.

use std::collections::BTreeMap;
use std::time::Instant;

use engram_dashboard_platform::fs::PathKey;
use serde_json::{Map, Value};

use super::checkpoint::{CHECKPOINT_DELAY, CHECKPOINT_MAX_INTERVAL};
use super::disk::{file_name, DraftFile};
use super::rewrite::key as path_key;
use super::types::DraftSnapshot;

/// `DiskState::written` of a file whose content is not known (revs start at 1).
pub(super) const UNKNOWN_FILE: u64 = 0;

/// (daemon id, the preset path's platform identity).
pub(super) type Key = (String, PathKey);

pub(super) fn key_for(daemon_id: &str, path: &str) -> Key {
    (daemon_id.to_owned(), path_key(path))
}

pub(super) fn name_of(key: &Key) -> String {
    file_name(&key.0, &key.1.as_os_str().to_string_lossy())
}

pub(super) struct Lists {
    pub(super) current: Map<String, Value>,
    pub(super) baseline: Map<String, Value>,
}

#[derive(Default)]
pub(super) struct DiskState {
    /// The `rev` its own file holds; [`UNKNOWN_FILE`] = a file of unknown content; `None` = no file.
    pub(super) written: Option<u64>,
    /// Earlier files of this draft (from before a re-key, or found under an old name) — kept until its own file holds its `rev`
    /// or it is clean.
    pub(super) superseded: Vec<String>,
    /// Its last write failed or could not be tried — `unwritten` is derived from these.
    pub(super) failed: bool,
    pub(super) first_pending: Option<Instant>,
    pub(super) due: Option<Instant>,
}

pub(super) struct Entry {
    /// Stable across re-keys — a save finds its entry again by it.
    pub(super) id: u64,
    /// The spelling shown — the first one opened, or the one a structural rewrite gave.
    pub(super) path: String,
    pub(super) rev: u64,
    pub(super) lists: Option<Lists>,
    pub(super) base_rev: Option<String>,
    pub(super) baseline_at: u64,
    pub(super) baseline_unknown: bool,
    pub(super) saving: bool,
    /// The `rev` of the last structural rewrite of the baseline whose refresh pass is still open.
    pub(super) rewrite_at: Option<u64>,
    /// Raised by every structural rewrite or re-key of this entry — a save that saw it move does not trust its sent lists.
    pub(super) rewrites: u64,
    pub(super) views: BTreeMap<String, u32>,
    pub(super) disk: DiskState,
    /// A view wrote lists to it — a draft file found later is then kept apart instead of restored into it.
    pub(super) edited: bool,
    /// It came from a draft file — a second file of its key is not restored over it.
    pub(super) restored: bool,
}

impl Entry {
    pub(super) fn dirty(&self) -> bool {
        self.lists
            .as_ref()
            .is_some_and(|lists| lists.current != lists.baseline)
    }

    pub(super) fn view_count(&self) -> u32 {
        self.views.values().sum()
    }

    pub(super) fn state(&self) -> (bool, bool) {
        (self.dirty(), self.saving)
    }

    pub(super) fn idle(&self) -> bool {
        self.view_count() == 0 && !self.dirty() && !self.saving
    }

    pub(super) fn snapshot(&self, daemon_id: &str) -> DraftSnapshot {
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

    pub(super) fn file(&self, daemon_id: &str) -> Option<DraftFile> {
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
    pub(super) fn durable(&self) -> bool {
        !self.dirty() || self.disk.written == Some(self.rev)
    }

    /// The disk does not hold what it should: a dirty entry's `rev`, no file for a clean one, no earlier file left over.
    fn needs_disk(&self) -> bool {
        !self.durable()
            || (!self.dirty() && self.disk.written.is_some())
            || !self.disk.superseded.is_empty()
    }

    /// `rev` := `rev` after a change at `now`, and the checkpoint rescheduled.
    pub(super) fn changed_at(&mut self, rev: u64, now: Instant) {
        self.rev = rev;
        self.schedule(now);
    }

    pub(super) fn schedule(&mut self, now: Instant) {
        if !self.needs_disk() {
            self.disk.first_pending = None;
            self.disk.due = None;
            return;
        }
        let first = *self.disk.first_pending.get_or_insert(now);
        self.disk.due = Some((now + CHECKPOINT_DELAY).min(first + CHECKPOINT_MAX_INTERVAL));
    }

    /// After a file operation: scheduled when the disk still lags and nothing is due yet, cleared when it does not.
    pub(super) fn ensure_scheduled(&mut self, now: Instant) {
        if !self.needs_disk() || self.disk.due.is_none() {
            self.schedule(now);
        }
    }

    pub(super) fn retry_later(&mut self, now: Instant) {
        self.disk.first_pending = Some(now);
        self.disk.due = Some(now + CHECKPOINT_MAX_INTERVAL);
    }
}

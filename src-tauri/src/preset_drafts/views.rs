//! What a view does to its draft — open, refresh, write, close, revert — and the list of dirty drafts.

use engram_dashboard_base::sync;
use serde_json::{Map, Value};

use super::admission::{address, admit_lists, check_daemon_id, check_rev};
use super::drafts::{bump, Drafts};
use super::entry::{key_for, Key, Lists};
use super::notices::{mirror, note_state};
use super::types::{
    gone, refused, DraftList, DraftListRow, DraftRefusal, DraftSnapshot, RefreshAnswer,
    RevertAnswer, DRAFT_GONE, NOT_LOADED,
};
use super::PresetDrafts;

impl PresetDrafts {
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
    pub(super) fn dirty_of(&self, daemon_id: &str) -> Vec<(Key, String)> {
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
}

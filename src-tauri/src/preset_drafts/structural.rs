//! Following a move, rename, relink or delete in the library: the drafts it touches are rewritten, moved or forgotten. The list rule itself = `rewrite`.

use std::collections::{BTreeMap, BTreeSet};

use engram_dashboard_base::sync;
use engram_dashboard_platform::fs::PathKey;

use super::admission::{check_daemon_id, check_path, check_paths, MAX_MAP_PATHS};
use super::drafts::{bump, Drafts};
use super::entry::{key_for, name_of, Entry, Key, UNKNOWN_FILE};
use super::notices::{changed_event, Emit};
use super::rewrite::{self, key as path_key, rewrite_lists, within, MapRow};
use super::types::{
    refused, ApplyMapAnswer, DraftNotice, DraftRefusal, DraftSnapshot, ForgetAnswer, MapNotice,
    MovedKey, INVALID_ARGUMENT,
};
use super::PresetDrafts;

impl PresetDrafts {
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
}

//! Reading a daemon's draft files back — the module head's "Persistence".

use std::collections::BTreeMap;

use engram_dashboard_base::sync;

use super::admission::admit_file;
use super::disk;
use super::drafts::bump;
use super::entry::{key_for, name_of, DiskState, Entry, Lists, UNKNOWN_FILE};
use super::notices::{changed_event, mirror, note_state};
use super::PresetDrafts;

impl PresetDrafts {
    /// Reads `daemon_id`'s draft files — once they all read; again on the next command while the folder or a file cannot be read.
    pub(super) fn read_files(&self, daemon_id: &str) {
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
}

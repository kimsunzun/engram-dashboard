//! What the store lock guards: the held drafts, and the counters, files and quit beside them.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use super::daemon_link::Connected;
use super::entry::{name_of, DiskState, Entry, Key, UNKNOWN_FILE};
use super::quit::QuitState;
use super::types::{refused, DraftAddress, DraftRefusal, QUITTING};

#[derive(Default)]
pub(super) struct Drafts {
    pub(super) entries: BTreeMap<Key, Entry>,
    /// The daemons whose files were all read.
    pub(super) read_daemons: BTreeSet<String>,
    /// The files already looked at (restored, protected or no draft).
    pub(super) looked_at: BTreeSet<String>,
    /// Files that could not be read or admitted — never written over or removed.
    pub(super) protected: BTreeSet<String>,
    pub(super) last_rev: u64,
    pub(super) last_id: u64,
    pub(super) last_op: u64,
    pub(super) last_hold: u64,
    pub(super) connected: Connected,
    /// Files no draft needs any more (forgotten, displaced, retired, read clean) — removed at the next checkpoint.
    pub(super) orphans: BTreeSet<String>,
    pub(super) orphans_due: Option<Instant>,
    /// The `unwritten` value last told.
    pub(super) unwritten_told: bool,
    pub(super) removal_failing: bool,
    pub(super) restore_failing: bool,
    pub(super) quit: QuitState,
}

pub(super) fn bump(counter: &mut u64) -> u64 {
    *counter += 1;
    *counter
}

impl Drafts {
    pub(super) fn new_entry(&mut self, key: &Key, path: &str) -> Entry {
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

    pub(super) fn key_of_id(&self, id: u64) -> Option<Key> {
        self.entries
            .iter()
            .find(|(_, entry)| entry.id == id)
            .map(|(key, _)| key.clone())
    }

    pub(super) fn orphan_name(&mut self, name: String, now: Instant) {
        self.orphans.insert(name);
        self.orphans_due = Some(self.orphans_due.map_or(now, |due| due.min(now)));
    }

    /// A removed entry's files go at the next checkpoint — the draft is gone or clean, so none of them is needed.
    pub(super) fn drop_files(&mut self, key: &Key, entry: Entry, now: Instant) {
        if entry.disk.written.is_some() {
            self.orphan_name(name_of(key), now);
        }
        for name in entry.disk.superseded {
            self.orphan_name(name, now);
        }
    }

    /// Removes every entry that is clean, has no view and is not saving.
    // ADR-0525: a clean draft with no view is no draft — it must not linger for later structural work.
    pub(super) fn retire_idle(&mut self, now: Instant) {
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
    pub(super) fn stray_file(&mut self, name: String, now: Instant) {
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
    pub(super) fn held_names(&self) -> BTreeSet<String> {
        self.entries
            .values()
            .flat_map(|entry| entry.disk.superseded.iter().cloned())
            .chain(self.protected.iter().cloned())
            .collect()
    }

    pub(super) fn daemon_keys(&self, daemon_id: &str) -> Vec<Key> {
        self.entries
            .keys()
            .filter(|key| key.0 == daemon_id)
            .cloned()
            .collect()
    }

    /// The dirty drafts whose own file does not hold their `rev`.
    pub(super) fn unsettled(&self) -> Vec<(DraftAddress, bool)> {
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

    pub(super) fn refuse_if_closing(&self) -> Result<(), DraftRefusal> {
        if self.quit.closing {
            return Err(refused(
                QUITTING,
                "the app is quitting — drafts take no more changes",
            ));
        }
        Ok(())
    }
}

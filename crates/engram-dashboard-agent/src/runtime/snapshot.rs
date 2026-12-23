//! The runtime store's progress as one snapshot with a revision that only grows (ADR-0469): what `runtime.status` answers and
//! the daemon pushes. A receiver keeps the snapshot with the largest revision.
// ADR-0469

use std::path::PathBuf;

use super::lock::{check_key, LockError};

/// An adapter in the store: the plugin that names it and its key in that plugin's lock. Both parts are checked folder
/// names (the store layout joins them), so the fields stay private.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuntimeKey {
    plugin: String,
    adapter: String,
}

impl RuntimeKey {
    /// `plugin` takes the plugin host's manifest id charset (`plugin-host/src/manifest.rs` `check_id`) and `adapter` the
    /// plugin lock's key rule — the same rule, plus the Windows device names refused.
    pub fn new(plugin: &str, adapter: &str) -> Result<RuntimeKey, LockError> {
        check_key("plugin id", plugin)?;
        check_key("adapter key", adapter)?;
        Ok(RuntimeKey {
            plugin: plugin.to_owned(),
            adapter: adapter.to_owned(),
        })
    }

    pub fn plugin(&self) -> &str {
        &self.plugin
    }

    pub fn adapter(&self) -> &str {
        &self.adapter
    }
}

/// Where one entry (Node or an adapter) stands. Reasons and URLs are redacted before they get here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryState {
    /// It will not be installed in this run: no lock in this build, no Node build for this OS and arch, or prefetch off.
    Unavailable {
        reason: String,
    },
    Queued,
    Downloading {
        bytes: u64,
        total: Option<u64>,
    },
    Verifying,
    Unpacking,
    Installing,
    /// Installed in the store.
    Ready {
        path: PathBuf,
    },
    /// Found ready in the user's override folder.
    Override {
        path: PathBuf,
    },
    Failed {
        reason: String,
        /// The origin (`scheme://host[:port]`) of the download that failed — never a path; the reason names the file.
        url: Option<String>,
    },
}

impl EntryState {
    /// The one readiness predicate: only `Ready` and `Override` can be run.
    pub fn usable(&self) -> bool {
        matches!(self, EntryState::Ready { .. } | EntryState::Override { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSnapshot {
    pub revision: u64,
    pub node: EntryState,
    pub adapters: Vec<(RuntimeKey, EntryState)>,
}

/// The current states; every change bumps the revision, so two different snapshots never share one. Not `Clone`: two
/// copies would hand out different states under one revision — share one cell instead.
#[derive(Debug)]
pub struct SnapshotCell {
    current: RuntimeSnapshot,
}

impl SnapshotCell {
    pub fn new(node: EntryState) -> SnapshotCell {
        SnapshotCell {
            current: RuntimeSnapshot {
                revision: 0,
                node,
                adapters: Vec::new(),
            },
        }
    }

    pub fn snapshot(&self) -> &RuntimeSnapshot {
        &self.current
    }

    /// False (and no new revision) when `state` is what Node already had.
    pub fn set_node(&mut self, state: EntryState) -> bool {
        if self.current.node == state {
            return false;
        }
        self.current.node = state;
        self.current.revision += 1;
        true
    }

    /// Drops every adapter `keep` refuses — a plugin no longer demands it. False (and no new revision) when none was
    /// dropped.
    pub fn retain_adapters(&mut self, keep: impl Fn(&RuntimeKey) -> bool) -> bool {
        let before = self.current.adapters.len();
        self.current.adapters.retain(|(key, _)| keep(key));
        if self.current.adapters.len() == before {
            return false;
        }
        self.current.revision += 1;
        true
    }

    /// Adds the adapter at the end or replaces its state in place. False (and no new revision) when nothing changed.
    pub fn set_adapter(&mut self, key: RuntimeKey, state: EntryState) -> bool {
        match self.current.adapters.iter_mut().find(|(k, _)| *k == key) {
            Some((_, current)) if *current == state => return false,
            Some((_, current)) => *current = state,
            None => self.current.adapters.push((key, state)),
        }
        self.current.revision += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(adapter: &str) -> RuntimeKey {
        RuntimeKey::new("p", adapter).unwrap()
    }

    #[test]
    fn a_runtime_key_takes_only_checked_folder_names() {
        let key = RuntimeKey::new("node", "an-adapter").unwrap();
        assert_eq!((key.plugin(), key.adapter()), ("node", "an-adapter"));
        for (plugin, adapter) in [
            ("nul", "a"),
            ("p", "com1"),
            ("P", "a"),
            ("p", "../a"),
            ("", "a"),
            ("p", "a.b"),
        ] {
            assert!(
                matches!(RuntimeKey::new(plugin, adapter), Err(LockError::Key { .. })),
                "{plugin}/{adapter}"
            );
        }
    }

    #[test]
    fn only_ready_and_override_are_usable() {
        let path = PathBuf::from("x");
        let states = [
            (EntryState::Unavailable { reason: "r".into() }, false),
            (EntryState::Queued, false),
            (
                EntryState::Downloading {
                    bytes: 1,
                    total: Some(2),
                },
                false,
            ),
            (EntryState::Verifying, false),
            (EntryState::Unpacking, false),
            (EntryState::Installing, false),
            (EntryState::Ready { path: path.clone() }, true),
            (EntryState::Override { path }, true),
            (
                EntryState::Failed {
                    reason: "r".into(),
                    url: None,
                },
                false,
            ),
        ];
        for (state, usable) in states {
            assert_eq!(state.usable(), usable, "{state:?}");
        }
    }

    #[test]
    fn every_change_raises_the_revision_and_a_repeat_does_not() {
        let mut cell = SnapshotCell::new(EntryState::Queued);
        let mut last = cell.snapshot().revision;
        let mut step = |changed: bool, cell: &SnapshotCell| {
            let revision = cell.snapshot().revision;
            if changed {
                assert!(revision > last, "{revision} after {last}");
            } else {
                assert_eq!(revision, last);
            }
            last = revision;
        };
        let changed = cell.set_node(EntryState::Downloading {
            bytes: 1,
            total: None,
        });
        step(changed, &cell);
        let changed = cell.set_node(EntryState::Downloading {
            bytes: 2,
            total: None,
        });
        step(changed, &cell);
        let changed = cell.set_node(EntryState::Downloading {
            bytes: 2,
            total: None,
        });
        assert!(!changed);
        step(changed, &cell);
        let changed = cell.set_adapter(key("a"), EntryState::Queued);
        step(changed, &cell);
        let changed = cell.set_adapter(key("a"), EntryState::Queued);
        assert!(!changed);
        step(changed, &cell);
        let changed = cell.set_adapter(key("a"), EntryState::Verifying);
        step(changed, &cell);
        let changed = cell.set_adapter(key("b"), EntryState::Queued);
        step(changed, &cell);
        assert_eq!(cell.snapshot().revision, 5);
    }

    #[test]
    fn retain_drops_the_refused_adapters_under_a_new_revision_and_a_no_op_keeps_it() {
        let mut cell = SnapshotCell::new(EntryState::Queued);
        cell.set_adapter(key("a"), EntryState::Queued);
        cell.set_adapter(key("b"), EntryState::Queued);
        let revision = cell.snapshot().revision;
        assert!(!cell.retain_adapters(|_| true));
        assert_eq!(cell.snapshot().revision, revision);
        assert!(cell.retain_adapters(|k| k.adapter() == "b"));
        assert_eq!(cell.snapshot().revision, revision + 1);
        let keys: Vec<&str> = cell
            .snapshot()
            .adapters
            .iter()
            .map(|(k, _)| k.adapter())
            .collect();
        assert_eq!(keys, ["b"]);
    }

    #[test]
    fn set_adapter_keeps_the_first_seen_order() {
        let mut cell = SnapshotCell::new(EntryState::Queued);
        cell.set_adapter(key("b"), EntryState::Queued);
        cell.set_adapter(key("a"), EntryState::Queued);
        cell.set_adapter(key("b"), EntryState::Verifying);
        let keys: Vec<&str> = cell
            .snapshot()
            .adapters
            .iter()
            .map(|(k, _)| k.adapter.as_str())
            .collect();
        assert_eq!(keys, ["b", "a"]);
        assert_eq!(cell.snapshot().adapters[0].1, EntryState::Verifying);
    }
}

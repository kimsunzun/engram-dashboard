use super::{RuntimeAdapterRow, RuntimeEntryRow, RuntimeStateWord, RuntimeStatusOk};
use crate::runtime::snapshot::{EntryState, RuntimeSnapshot};
use crate::runtime::store::RuntimeStore;

/// What `runtime.status` answers from — the daemon's runtime store ([`RuntimeStore`]) in production; assemblies that run no
/// store pass [`NoRuntime`]. Called on a blocking pool thread; it only copies the store's current snapshot.
// ADR-0469
pub trait RuntimeStatusHost: Send + Sync {
    fn runtime_snapshot(&self) -> RuntimeSnapshot;
}

impl RuntimeStatusHost for RuntimeStore {
    fn runtime_snapshot(&self) -> RuntimeSnapshot {
        self.snapshot()
    }
}

/// The port of an assembly without a runtime store: one fixed Node entry, no adapter, revision 0, with no folder made and
/// no request sent.
// ADR-0469
pub struct NoRuntime {
    node: EntryState,
}

impl NoRuntime {
    /// Node `Unavailable` with `reason` — what a store that installs nothing would answer.
    pub fn new(reason: impl Into<String>) -> NoRuntime {
        NoRuntime {
            node: EntryState::Unavailable {
                reason: reason.into(),
            },
        }
    }

    /// Node `Failed` with `reason` and no URL — a store that should have run but could not start.
    pub fn failed(reason: impl Into<String>) -> NoRuntime {
        NoRuntime {
            node: EntryState::Failed {
                reason: reason.into(),
                url: None,
            },
        }
    }
}

impl RuntimeStatusHost for NoRuntime {
    fn runtime_snapshot(&self) -> RuntimeSnapshot {
        RuntimeSnapshot {
            revision: 0,
            node: self.node.clone(),
            adapters: Vec::new(),
        }
    }
}

/// The `runtime.status` answer for `snapshot`.
// ADR-0469
pub fn runtime_status_ok(snapshot: &RuntimeSnapshot) -> RuntimeStatusOk {
    RuntimeStatusOk {
        revision: snapshot.revision,
        node: runtime_entry_row(&snapshot.node),
        adapters: snapshot
            .adapters
            .iter()
            .map(|(key, state)| RuntimeAdapterRow {
                plugin: key.plugin().to_owned(),
                adapter: key.adapter().to_owned(),
                entry: runtime_entry_row(state),
            })
            .collect(),
    }
}

/// One entry as its word and the fields that word names; every other field is `None`.
pub(super) fn runtime_entry_row(state: &EntryState) -> RuntimeEntryRow {
    let row = |state| RuntimeEntryRow {
        state,
        reason: None,
        url: None,
        path: None,
        bytes: None,
        total: None,
    };
    match state {
        EntryState::Unavailable { reason } => RuntimeEntryRow {
            reason: Some(reason.clone()),
            ..row(RuntimeStateWord::Unavailable)
        },
        EntryState::Queued => row(RuntimeStateWord::Queued),
        EntryState::Downloading { bytes, total } => RuntimeEntryRow {
            bytes: Some(*bytes),
            total: *total,
            ..row(RuntimeStateWord::Downloading)
        },
        EntryState::Verifying => row(RuntimeStateWord::Verifying),
        EntryState::Unpacking => row(RuntimeStateWord::Unpacking),
        EntryState::Installing => row(RuntimeStateWord::Installing),
        EntryState::Ready { path } => RuntimeEntryRow {
            path: Some(path.to_string_lossy().into_owned()),
            ..row(RuntimeStateWord::Ready)
        },
        EntryState::Override { path } => RuntimeEntryRow {
            path: Some(path.to_string_lossy().into_owned()),
            ..row(RuntimeStateWord::Override)
        },
        EntryState::Failed { reason, url } => RuntimeEntryRow {
            reason: Some(reason.clone()),
            url: url.clone(),
            ..row(RuntimeStateWord::Failed)
        },
    }
}

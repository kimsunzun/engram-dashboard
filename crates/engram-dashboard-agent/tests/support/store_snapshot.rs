//! Reading the runtime store's snapshot (`tests/runtime_store.rs`, `tests/runtime_real_hosts.rs`).

use engram_dashboard_agent::runtime::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};

/// The state of adapter `key` in `snapshot`; `None` = not in it.
pub fn adapter_state(snapshot: &RuntimeSnapshot, key: &RuntimeKey) -> Option<EntryState> {
    snapshot
        .adapters
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, state)| state.clone())
}

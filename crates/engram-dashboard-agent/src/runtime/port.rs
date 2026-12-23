//! The runtime port — how the manager reaches the runtime store without knowing it: the adapter a launch needs, a retry of the
//!   failed installs, change notices and the store's unplanned end. The daemon implements it over its store; an assembly
//!   without a store plugs [`NoRuntime`].
// ADR-0469
// ADR-0475

use super::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};
use super::store::AdapterLaunch;

/// A change notice: the store's latest snapshot.
pub type RuntimeListener = Box<dyn Fn(&RuntimeSnapshot) + Send + Sync>;

/// The runtime store as the manager reads it.
pub trait AdapterRuntime: Send + Sync {
    /// The Node.js and entry script of `key` when both are usable; otherwise its state (`RuntimeStore::adapter_launch`).
    fn launch(&self, key: &RuntimeKey) -> Result<AdapterLaunch, EntryState>;

    /// Queues again every failed install of the demand set the daemon prefetched — no adapter is dropped from the demands.
    fn retry(&self);

    /// Adds `listener` to the store's change notices.
    fn subscribe(&self, listener: RuntimeListener);

    /// The reason the store's worker or notifier ended unplanned (a panic) — never a cancel; `None` while it runs.
    fn dead(&self) -> Option<String>;
}

/// The reason every key of [`NoRuntime`] is unavailable.
pub const PREFETCH_OFF: &str = "prefetch off";

/// The port of an assembly without a runtime store: every adapter is [`EntryState::Unavailable`], nothing ever changes.
pub struct NoRuntime;

impl AdapterRuntime for NoRuntime {
    fn launch(&self, _key: &RuntimeKey) -> Result<AdapterLaunch, EntryState> {
        Err(EntryState::Unavailable {
            reason: PREFETCH_OFF.to_owned(),
        })
    }

    fn retry(&self) {}

    fn subscribe(&self, _listener: RuntimeListener) {}

    fn dead(&self) -> Option<String> {
        None
    }
}

//! What the plugins ask the runtime store to install (ADR-0469): one [`RuntimeDemand`] per adapter a trusted plugin's
//! manifest names, built by the plugin host from the plugin's `runtime.lock.toml`. Plain data: the store reads and stages
//! the adapter's npm files itself ([`super::npm`]), so a demand carries where they are, not their bytes.
// ADR-0453
// ADR-0469

use std::path::PathBuf;

use super::layout::LockHash;
use super::lock::{AdapterLock, Registry};
use super::snapshot::RuntimeKey;

/// One adapter a trusted plugin's manifest names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeDemand {
    pub key: RuntimeKey,
    /// The plugin's folder; the lock's `dir` is relative to it (`npm::NpmJob::plugin_dir`).
    pub plugin_dir: PathBuf,
    pub lock: DemandLock,
    pub source: DemandSource,
}

/// Where the store may take a demanded adapter from once neither the override folder nor its own store folder has it
/// ready.
// ADR-0516
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemandSource {
    /// A download and offline npm install — third-party adapters, and every adapter of a checkout run.
    MayDownload,
    /// Only the release's bundle (`store::StoreConfig::bundle`), never a download or an npm install: a missing bundle, a
    /// bundle that lacks or mismatches the adapter, or a missing plugin lock fails the entry with the reinstall reason.
    BundledOnly,
}

/// What the plugin's lock says about a demanded adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DemandLock {
    /// The lock names it, and its `package.json` + `package-lock.json` passed `lock::validate_npm_pair` when the plugin
    /// host read them.
    Locked {
        registry: Registry,
        adapter: AdapterLock,
        /// The SHA-256 of the lockfile bytes the plugin host read — the keep set's folder for this key. Contract for the
        /// store: refuse the install when the lockfile it stages hashes otherwise, so it never installs
        /// into a folder GC was not told to keep.
        lock_hash: LockHash,
    },
    /// The plugin has no `runtime.lock.toml` — a release packaged without it.
    Missing,
    /// The lock or the adapter's npm files could not be read or are not valid, or the lock names no such adapter; the
    /// text is shown.
    Failed(String),
}

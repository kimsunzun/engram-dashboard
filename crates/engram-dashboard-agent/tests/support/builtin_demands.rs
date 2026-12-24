//! The built-in plugin's runtime demands as the plugin host builds them, and when a store has settled on them
//! (`tests/runtime_real_hosts.rs`, `tests/acp_record.rs`).

use std::path::{Path, PathBuf};

use engram_dashboard_agent::runtime::demand::{DemandLock, DemandSource, RuntimeDemand};
use engram_dashboard_agent::runtime::layout::LockHash;
use engram_dashboard_agent::runtime::lock::{validate_npm_pair, PluginLock};
use engram_dashboard_agent::runtime::snapshot::{EntryState, RuntimeKey, RuntimeSnapshot};

use super::store_snapshot::adapter_state;

pub fn repo_root() -> PathBuf {
    dunce::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .expect("the repository root")
}

pub fn builtin_plugin_dir() -> PathBuf {
    repo_root().join("plugins").join("builtin-agent-harnesses")
}

/// One demand per adapter of the built-in plugin's lock, built as the plugin host builds it: the lock parsed, the npm
/// pair validated against the lock's registry, the folder named after the lockfile's hash.
pub fn builtin_demands() -> Vec<RuntimeDemand> {
    let plugin_dir = builtin_plugin_dir();
    let manifest: toml::Table = std::fs::read_to_string(plugin_dir.join("plugin.toml"))
        .expect("read plugin.toml")
        .parse()
        .expect("plugin.toml is TOML");
    let plugin_id = manifest["id"].as_str().expect("plugin.toml id");
    let lock = PluginLock::parse(
        &std::fs::read_to_string(plugin_dir.join("runtime.lock.toml"))
            .expect("read the plugin lock"),
    )
    .expect("the plugin lock is valid");
    lock.adapters
        .iter()
        .map(|(name, adapter)| {
            let dir = plugin_dir.join(&adapter.dir);
            let package_json = std::fs::read(dir.join("package.json")).expect("package.json");
            let package_lock =
                std::fs::read(dir.join("package-lock.json")).expect("package-lock.json");
            if let Err(refusal) = validate_npm_pair(&package_json, &package_lock, &lock.registry) {
                panic!("{name}: npm pair refused: {refusal}");
            }
            RuntimeDemand {
                key: RuntimeKey::new(plugin_id, name).expect("an adapter key"),
                plugin_dir: plugin_dir.clone(),
                lock: DemandLock::Locked {
                    registry: lock.registry.clone(),
                    adapter: adapter.clone(),
                    lock_hash: LockHash::of(&package_lock),
                },
                source: DemandSource::MayDownload,
            }
        })
        .collect()
}

/// Every entry usable, or one of them stopped short of it for this run.
pub fn settled(snapshot: &RuntimeSnapshot, keys: &[RuntimeKey]) -> bool {
    let terminal = |state: &EntryState| {
        state.usable()
            || matches!(
                state,
                EntryState::Failed { .. } | EntryState::Unavailable { .. }
            )
    };
    let states: Vec<Option<EntryState>> = keys.iter().map(|k| adapter_state(snapshot, k)).collect();
    let all_usable = snapshot.node.usable()
        && states
            .iter()
            .all(|s| s.as_ref().is_some_and(EntryState::usable));
    let any_stopped = terminal(&snapshot.node) && !snapshot.node.usable()
        || states.iter().flatten().any(|s| terminal(s) && !s.usable());
    all_usable || any_stopped
}

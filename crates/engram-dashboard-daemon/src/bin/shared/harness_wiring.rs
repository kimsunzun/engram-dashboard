//! The built-in harness wiring the experiment bins share by `#[path]`: the daemon's plugin registry and the adapter runtime
//!   store, as `lib.rs` wires them. Built-in claude and codex chat runs over ACP, so a manager without both refuses the spawn.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use engram_dashboard_agent::runtime::port::AdapterRuntime;
use engram_dashboard_daemon::conn_port::FrameFanout;
use engram_dashboard_daemon::control::registry::ControlRegistry;
use engram_dashboard_daemon::harnesses::{DaemonBearers, RESERVED_IDS};
use engram_dashboard_daemon::runtime_wiring::{
    start_runtime, DaemonRuntime, RuntimeBoot, RuntimeHandle, RuntimeNeeds, RuntimePaths,
};
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, PluginFolders, PluginState, Trust,
};

/// How long the adapter runtime may take to become usable (a download on the first run) — a hang guard.
const RUNTIME_INSTALL_CAP: Duration = Duration::from_secs(15 * 60);

/// The daemon's harness registry over the repo's `plugins\` (the built-in plugin, built by `node scripts/build-plugins.mjs`),
///   its modules loaded, `control`'s live tokens as the secret check's source. The wasm cache is the temp folder
///   `engram-<tag>-wasm-cache`, kept across runs. `Err` = a built-in harness did not load.
pub fn builtin_registry(
    data_dir: &Path,
    control: Arc<ControlRegistry>,
    tag: &str,
) -> Result<Arc<HarnessRegistry>, String> {
    let registry = Arc::new(HarnessRegistry::scan_reserving(
        &PluginFolders {
            install: Some(repo_root().join("plugins")),
            data: data_dir.join("plugins"),
            data_root: data_dir.to_path_buf(),
        },
        &RESERVED_IDS,
        Trust::BuiltinOnly,
    ));
    registry.set_live_bearers(Arc::new(DaemonBearers::new(control, String::new())));
    let cache = std::env::temp_dir().join(format!("engram-{tag}-wasm-cache"));
    let engine = HostEngine::new(Some(&cache)).map_err(|e| format!("the wasm engine: {e}"))?;
    registry.load_modules(&engine);
    for id in ["claude", "codex"] {
        let state = registry.get(id).map(|h| h.state());
        if state != Some(PluginState::Ready) {
            return Err(format!(
                "the built-in {id} harness did not load ({state:?}) — run: node scripts/build-plugins.mjs"
            ));
        }
    }
    Ok(registry)
}

struct NoFanout;

impl FrameFanout for NoFanout {
    fn broadcast_text(&self, _text: String) {}
}

/// The adapter runtime store over the temp folder `engram-<tag>-runtime`, kept across runs (the first run downloads the
///   adapters), started as the daemon starts it; returns once every adapter `registry` demands is usable. `Err` = not
///   usable within [`RUNTIME_INSTALL_CAP`].
pub async fn adapter_runtime(
    registry: &HarnessRegistry,
    tag: &str,
) -> Result<(Arc<DaemonRuntime>, RuntimeHandle), String> {
    let data = std::env::temp_dir().join(format!("engram-{tag}-runtime"));
    let port = DaemonRuntime::new();
    let handle = start_runtime(
        RuntimePaths {
            root: data.join("runtime"),
            logs: data.join("logs"),
        },
        RuntimeBoot {
            host_lock: Some(repo_root().join("runtime.lock.toml")),
            prefetch: true,
            ..RuntimeBoot::off()
        },
        &port,
        Arc::new(NoFanout),
    );
    let needs = RuntimeNeeds::of(registry);
    let keys: Vec<_> = needs.demands.iter().map(|d| d.key.clone()).collect();
    handle.prefetch(needs);
    let deadline = Instant::now() + RUNTIME_INSTALL_CAP;
    while !keys.iter().all(|k| port.launch(k).is_ok()) {
        if Instant::now() >= deadline {
            let reasons: Vec<_> = keys.iter().filter_map(|k| port.launch(k).err()).collect();
            return Err(format!("the adapter runtime is not usable: {reasons:?}"));
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Ok((port, handle))
}

/// The bins run inside the source tree via `cargo run`, so `CARGO_MANIFEST_DIR` can be trusted (unlike the production daemon's
///   exe walk-up).
pub fn repo_root() -> PathBuf {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR")); // .../crates/engram-dashboard-daemon
    manifest
        .parent()
        .and_then(|p| p.parent())
        .map(|p| p.to_path_buf())
        .unwrap_or(manifest)
}

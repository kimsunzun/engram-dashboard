//! The daemon's side of the agent harness registry (ADR-0439): which folders the plugin host scans, the background
//! module load after `daemon.json` is published, and the adapter of the plugin host's registry to the agent crate's
//! read port (`HarnessListHost`, which `harness.list` reads).
// ADR-0436
// ADR-0439

use std::path::PathBuf;
use std::sync::Arc;

use engram_dashboard_agent::commands::{HarnessListHost, HarnessListState, HarnessListing};
use engram_dashboard_plugin_host::{HarnessRegistry, HostEngine, PluginFolders, PluginState};

use crate::data_dir::{find_install_plugins_dir, DataLayout};

/// The folders the scan reads: `<install>/plugins/` (wins a taken id), then `<data>/plugins/`.
pub fn plugin_folders(layout: &DataLayout) -> PluginFolders {
    PluginFolders {
        install: find_install_plugins_dir(),
        data: layout.plugins_dir(),
        data_root: layout.root().to_path_buf(),
    }
}

/// Compiles every plugin module, then reads the plugin icons, on its own thread, with wasmtime's cache under `cache_dir`
/// — start-up never waits on it; a harness is `Loading` until its module is ready, and an icon read never delays one. A
/// thread that cannot start leaves no harness `Loading`: each one fails with the reason.
pub fn spawn_module_load(registry: Arc<HarnessRegistry>, cache_dir: PathBuf) {
    let loading = registry.clone();
    let spawned = std::thread::Builder::new()
        .name("plugin-load".to_owned())
        .spawn(move || {
            let registry = loading;
            let engine = match HostEngine::new(Some(&cache_dir)) {
                Ok(engine) => engine,
                Err(e) => {
                    // Without the cache the modules still load, only slower.
                    tracing::warn!(dir = %cache_dir.display(), "wasm cache off: {e}");
                    match HostEngine::new(None) {
                        Ok(engine) => engine,
                        Err(e) => {
                            tracing::warn!("plugin modules not loaded: {e}");
                            registry.fail_loading(&e);
                            registry.load_icons();
                            return;
                        }
                    }
                }
            };
            registry.load_modules(&engine);
            registry.load_icons();
        });
    if let Err(e) = spawned {
        let why = format!("plugin load thread not started: {e}");
        tracing::warn!("{why}");
        registry.fail_loading(&why);
    }
}

/// The plugin host's registry as the agent crate's read port.
pub struct RegistryHarnesses(pub Arc<HarnessRegistry>);

impl HarnessListHost for RegistryHarnesses {
    fn list(&self) -> Vec<HarnessListing> {
        self.0
            .list()
            .into_iter()
            .map(|row| HarnessListing {
                id: row.id,
                name: row.name,
                plugin: row.plugin,
                modes: row.modes,
                folder: row.folder.display().to_string(),
                state: match row.state {
                    PluginState::Loading => HarnessListState::Loading,
                    PluginState::Ready => HarnessListState::Ready,
                    PluginState::Error(why) => HarnessListState::Error(why),
                    PluginState::Disabled(why) => HarnessListState::Disabled(why),
                },
                icon: row.icon,
            })
            .collect()
    }
}

/// The harness port of assemblies that scan no plugin folder (smoke bins · harnesses): `harness.list` answers no rows.
/// Do not plug it into production (it plugs [`RegistryHarnesses`]).
pub struct NoHarnesses;

impl HarnessListHost for NoHarnesses {
    fn list(&self) -> Vec<HarnessListing> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The adapter hands the registry's icon on as is: harnesses naming one file share one allocation, and nothing is
    /// copied for a request that asks for no icon (`harness.list` copies only what it answers).
    #[test]
    fn listed_icons_are_the_registry_s_shared_allocation() {
        let root =
            std::env::temp_dir().join(format!("engram-harnesses-icon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("plugins").join("p");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(
            folder.join("plugin.toml"),
            "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\ndisplay = { icon = \"i.svg\" }\n[[agent_harnesses]]\nid = \"b\"\nname = \"B\"\ndisplay = { icon = \"i.svg\" }\n",
        )
        .unwrap();
        std::fs::write(folder.join("i.svg"), "<svg/>").unwrap();
        let registry = Arc::new(HarnessRegistry::scan(&PluginFolders {
            install: None,
            data: root.join("plugins"),
            data_root: root.clone(),
        }));
        registry.load_icons();
        let rows = RegistryHarnesses(registry.clone()).list();
        let (a, b) = (rows[0].icon.clone().unwrap(), rows[1].icon.clone().unwrap());
        assert!(Arc::ptr_eq(&a, &b), "{rows:?}");
        assert!(Arc::ptr_eq(&a, registry.list()[0].icon.as_ref().unwrap()));
        drop(registry);
        std::fs::remove_dir_all(&root).unwrap();
    }
}

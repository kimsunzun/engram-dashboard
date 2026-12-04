//! The daemon's agent harness registry (ADR-0439 · ADR-0441): which folders the plugin host scans, the background module
//! load after `daemon.json` is published, and the one registry the stack reaches harnesses through — the native harnesses
//! first, under ids no plugin may take, then the scanned plugins — as the agent crate's port ([`HarnessLookup`]).
//!
//! S52.3a: a plugin harness is listed but cannot launch yet — the port answers it `NotYetSupported` (after its loading
//!   wait) and the doors refuse it like an unknown id.
// ADR-0436
// ADR-0439
// ADR-0441

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use engram_dashboard_agent::backend::native::{native_listings, native_registration, RESERVED_IDS};
use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::harness_lookup::{
    HarnessHandle, HarnessListState, HarnessListing, HarnessLookup, HarnessSource,
    HarnessUnavailable, LOADING_WAIT,
};
use engram_dashboard_agent::profile::fold_harness_id;
use engram_dashboard_plugin_host::{HarnessRegistry, HostEngine, PluginFolders, PluginState};

use crate::data_dir::{find_install_plugins_dir, DataLayout};

/// Why a plugin harness row is not selectable while plugin harnesses cannot launch.
const LATER_VERSION: &str = "available in a later version";

/// The folders the scan reads: `<install>/plugins/` (wins a taken id), then `<data>/plugins/`.
pub fn plugin_folders(layout: &DataLayout) -> PluginFolders {
    PluginFolders {
        install: find_install_plugins_dir(),
        data: layout.plugins_dir(),
        data_root: layout.root().to_path_buf(),
    }
}

/// Reads every plugin manifest under `layout`'s plugin folders — the built-in harness ids are reserved (a plugin claiming
/// one is that plugin's error).
// ADR-0441
pub fn scan_plugins(layout: &DataLayout) -> HarnessRegistry {
    HarnessRegistry::scan_reserving(&plugin_folders(layout), &RESERVED_IDS)
}

/// Compiles every plugin module, then reads the plugin icons, from its own `plugin-load` thread, with wasmtime's cache
/// under `cache_dir` — start-up never waits on it. The modules load in parallel, one per core at a time
/// ([`HarnessRegistry::load_modules`] joins its workers before the icons are read); a harness is `Loading` until its own
/// module is ready, so a slow plugin holds no other, and an icon read never delays one. Nobody joins the `plugin-load`
/// thread: a shutdown meanwhile makes the loads still to come fail. A thread that cannot start leaves no harness
/// `Loading`: each one fails with the reason.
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

/// The daemon's harness registry as the agent crate's port: native harnesses first, then the plugin host's registry.
// ADR-0441
#[derive(Clone)]
pub struct DaemonHarnesses(pub Arc<HarnessRegistry>);

impl HarnessLookup for DaemonHarnesses {
    fn get(&self, id: &str, ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
        let id = fold_harness_id(id);
        if let Some(native) = native_registration(&id) {
            return Ok(HarnessHandle::new(native.id, (native.harness)()));
        }
        let until = (Instant::now() + LOADING_WAIT).min(ctx.deadline());
        match self.0.wait_while_loading(&id, until) {
            None => Err(HarnessUnavailable::Unknown),
            Some(PluginState::Loading) => Err(HarnessUnavailable::Loading),
            // A loaded plugin harness cannot launch until the plugin harness implementation lands.
            Some(PluginState::Ready) => Err(HarnessUnavailable::NotYetSupported),
            Some(PluginState::Error(why)) => Err(HarnessUnavailable::Error(why)),
            Some(PluginState::Disabled(why)) => Err(HarnessUnavailable::Disabled(why)),
        }
    }

    fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
        let id = fold_harness_id(id);
        if native_registration(&id).is_some() {
            Ok(())
        } else if self.0.get(&id).is_some() {
            Err(HarnessUnavailable::NotYetSupported)
        } else {
            Err(HarnessUnavailable::Unknown)
        }
    }

    fn list(&self) -> Vec<HarnessListing> {
        let mut rows = native_listings();
        rows.extend(self.0.list().into_iter().map(|row| {
            let state = match row.state {
                PluginState::Loading => HarnessListState::Loading,
                PluginState::Ready => HarnessListState::Ready,
                PluginState::Error(why) => HarnessListState::Error(why),
                PluginState::Disabled(why) => HarnessListState::Disabled(why),
            };
            let selectable_why = match &state {
                HarnessListState::Error(why) | HarnessListState::Disabled(why) => why.clone(),
                HarnessListState::Loading | HarnessListState::Ready => LATER_VERSION.to_owned(),
            };
            HarnessListing {
                id: row.id,
                name: row.name,
                source: HarnessSource::Plugin,
                selectable: false,
                selectable_why: Some(selectable_why),
                // Only the modes the host can launch now: none for a plugin harness yet.
                modes: Vec::new(),
                plugin: Some(row.plugin),
                folder: Some(row.folder.display().to_string()),
                state,
                icon: row.icon,
            }
        }));
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_agent::harness_lookup::door_ids;

    fn temp(tag: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("engram-harnesses-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn write_plugin(root: &std::path::Path, folder: &str, manifest: &str) {
        let dir = root.join("plugins").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    }

    fn registry(root: &std::path::Path) -> Arc<HarnessRegistry> {
        Arc::new(HarnessRegistry::scan_reserving(
            &PluginFolders {
                install: None,
                data: root.join("plugins"),
                data_root: root.to_path_buf(),
            },
            &RESERVED_IDS,
        ))
    }

    /// The adapter hands the registry's icon on as is: harnesses naming one file share one allocation, and nothing is
    /// copied for a request that asks for no icon (`harness.list` copies only what it answers).
    #[test]
    fn listed_icons_are_the_registry_s_shared_allocation() {
        let root = temp("icon");
        write_plugin(
            &root,
            "p",
            "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"a\"\nname = \"A\"\ndisplay = { icon = \"i.svg\" }\n[[agent_harnesses]]\nid = \"b\"\nname = \"B\"\ndisplay = { icon = \"i.svg\" }\n",
        );
        std::fs::write(root.join("plugins").join("p").join("i.svg"), "<svg/>").unwrap();
        let registry = registry(&root);
        registry.load_icons();
        let rows = DaemonHarnesses(registry.clone()).list();
        let plugin_rows: Vec<_> = rows
            .iter()
            .filter(|r| r.source == HarnessSource::Plugin)
            .collect();
        let (a, b) = (
            plugin_rows[0].icon.clone().unwrap(),
            plugin_rows[1].icon.clone().unwrap(),
        );
        assert!(Arc::ptr_eq(&a, &b), "{rows:?}");
        assert!(Arc::ptr_eq(&a, registry.list()[0].icon.as_ref().unwrap()));
        drop(registry);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The registry answers the native harnesses first and by any spelling; a ready plugin harness is listed but not
    /// selectable and answers `NotYetSupported`; a plugin claiming a built-in id is one diagnostic row under its folder name
    /// (never a second `claude` row) and the built-in still answers; an id nobody has is unknown (ADR-0441).
    #[test]
    fn natives_come_first_and_plugin_harnesses_cannot_launch_yet() {
        let root = temp("rows");
        write_plugin(
            &root,
            "good",
            "id = \"good\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"gemini\"\nname = \"Gemini\"\n",
        );
        write_plugin(
            &root,
            "thief",
            "id = \"thief\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"claude\"\nname = \"Fake\"\n",
        );
        let harnesses = DaemonHarnesses(registry(&root));
        let ctx = CallCtx::capped();
        let rows = harnesses.list();
        assert_eq!(
            rows.iter()
                .map(|r| (r.id.as_str(), r.source))
                .collect::<Vec<_>>(),
            [
                ("claude", HarnessSource::Builtin),
                ("codex", HarnessSource::Builtin),
                ("gemini", HarnessSource::Plugin),
                ("thief", HarnessSource::Plugin),
            ]
        );
        assert_eq!(
            rows.iter().filter(|r| r.id == "claude").count(),
            1,
            "{rows:?}"
        );
        let gemini = &rows[2];
        assert!(!gemini.selectable && gemini.selectable_why.as_deref() == Some(LATER_VERSION));
        assert!(gemini.modes.is_empty(), "no mode launches yet");
        assert_eq!(
            (gemini.plugin.as_deref(), gemini.state.clone()),
            (Some("good"), HarnessListState::Ready)
        );
        let thief = &rows[3];
        assert!(matches!(&thief.state, HarnessListState::Error(why) if why.contains("built-in")));
        assert_eq!(thief.name, "thief", "nothing from the refused manifest");
        assert!(thief.modes.is_empty() && !thief.selectable);

        assert_eq!(
            harnesses.get(" Claude ", &ctx).map(|h| h.id().to_owned()),
            Ok("claude".into())
        );
        assert_eq!(harnesses.known("CODEX"), Ok(()));
        assert_eq!(
            harnesses.get("gemini", &ctx).map(|_| ()),
            Err(HarnessUnavailable::NotYetSupported)
        );
        assert_eq!(
            harnesses.known("Gemini"),
            Err(HarnessUnavailable::NotYetSupported)
        );
        assert_eq!(
            harnesses.get("nope", &ctx).map(|_| ()),
            Err(HarnessUnavailable::Unknown)
        );
        assert_eq!(harnesses.known("nope"), Err(HarnessUnavailable::Unknown));
        assert_eq!(door_ids(&harnesses), ["claude", "codex"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A loading plugin harness is waited for up to the shorter of the wait and the caller's deadline, then answers
    /// `Loading`; a failure during the wait ends it with the plugin's error.
    #[test]
    fn a_loading_plugin_harness_is_waited_for_then_answers_its_state() {
        let root = temp("loading");
        write_plugin(
            &root,
            "w",
            "id = \"w\"\nversion = \"1\"\napi = \"0.1.0\"\nwasm = \"plugin.wasm\"\n[[agent_harnesses]]\nid = \"wh\"\nname = \"W\"\n",
        );
        let registry = registry(&root);
        let harnesses = DaemonHarnesses(registry.clone());
        let started = Instant::now();
        let short = CallCtx::until(started + std::time::Duration::from_millis(100));
        assert_eq!(
            harnesses.get("wh", &short).map(|_| ()),
            Err(HarnessUnavailable::Loading)
        );
        let waited = started.elapsed();
        assert!(
            waited >= std::time::Duration::from_millis(100) && waited < LOADING_WAIT,
            "the caller's deadline bounds the wait: {waited:?}"
        );
        assert_eq!(
            harnesses.known("wh"),
            Err(HarnessUnavailable::NotYetSupported),
            "no wait at a door"
        );

        let failing = registry.clone();
        let changer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            failing.fail_loading("gave up");
        });
        let started = Instant::now();
        let answer = harnesses.get("wh", &CallCtx::capped()).map(|_| ());
        changer.join().unwrap();
        assert_eq!(answer, Err(HarnessUnavailable::Error("gave up".into())));
        assert!(
            started.elapsed() < LOADING_WAIT,
            "the change ended the wait"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}

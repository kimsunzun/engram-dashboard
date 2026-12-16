//! The daemon's agent harness registry (ADR-0439 · ADR-0441): which folders the plugin host scans, the background module
//! load after `daemon.json` is published, and the one registry the stack reaches harnesses through ([`HarnessLookup`]) —
//! the built-in plugin's harnesses first (both modes from the plugin, chat over ACP), then the other scanned plugins,
//! listed but never loaded or launched — none of their code runs — until the user can trust them (ADR-0453). Also the secret rule's live-bearer source
//! ([`DaemonBearers`]) and the usage probers of the registry's harnesses ([`usage_probes`]).
// ADR-0436
// ADR-0439
// ADR-0441
// ADR-0453

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::harness_lookup::{
    HarnessHandle, HarnessListState, HarnessListing, HarnessLookup, HarnessSource,
    HarnessUnavailable, LOADING_WAIT,
};
use engram_dashboard_agent::profile::{fold_harness_id, PROGRAM_WORD};
use engram_dashboard_agent::usage::{
    ProbeEnv, ProbeError, ProbeFailure, UsageObservation, UsagePolicy, UsageProbe, UsageVendorKey,
};
use engram_dashboard_plugin_host::{
    HarnessRegistry, HostEngine, LiveBearers, PluginFolders, PluginState, Trust,
};

use crate::control::registry::ControlRegistry;
use crate::data_dir::{find_install_plugins_dir, holds_builtin_plugin, DataLayout, RELEASE_BUILD};

/// The folders the scan reads: `<install>/plugins/` (its built-in plugin first; wins a taken id), then `<data>/plugins/`.
pub fn plugin_folders(layout: &DataLayout) -> PluginFolders {
    PluginFolders {
        install: find_install_plugins_dir(),
        data: layout.plugins_dir(),
        data_root: layout.root().to_path_buf(),
    }
}

/// Reads every plugin manifest under `layout`'s plugin folders ([`scan_plugins_in`] with [`RELEASE_BUILD`]).
pub fn scan_plugins(layout: &DataLayout) -> HarnessRegistry {
    scan_plugins_in(&plugin_folders(layout), RELEASE_BUILD)
}

/// Reads every plugin manifest under `folders` ([`scan_folders`]); an install folder without the built-in plugin is
/// logged once, so the missing built-in harnesses are visible. A release (`release`) marks the built-in plugin's runtime
/// demands bundled-only.
// ADR-0516
fn scan_plugins_in(folders: &PluginFolders, release: bool) -> HarnessRegistry {
    warn_without_builtin(folders.install.as_deref());
    scan_folders(folders).with_bundled_builtin(release)
}

/// One warning when the install plugins folder `install` (`None` = unknown) does not hold the built-in plugin.
fn warn_without_builtin(install: Option<&std::path::Path>) {
    match install {
        Some(install) if !holds_builtin_plugin(install) => tracing::warn!(
            folder = %install.display(),
            "built-in agent harness plugin missing; built-in harnesses unavailable"
        ),
        None => tracing::warn!("install folder unknown; built-in agent harness plugin not loaded"),
        Some(_) => {}
    }
}

/// The ids no plugin but the built-in one may claim: the built-in harness ids and the word `Program` launches carry. A fixed
/// list, not read from the built-in manifest — a release without the built-in plugin folder still keeps a third-party plugin
/// off these ids.
// ADR-0436
// ADR-0441
pub const RESERVED_IDS: [&str; 3] = ["claude", "codex", PROGRAM_WORD];

/// Reads every plugin manifest under `folders` — the built-in harness ids are reserved for the built-in plugin (another
/// plugin claiming one is that plugin's error), and only the built-in plugin may load.
// ADR-0441
// ADR-0453: no third-party code runs, `overrides()` at load included, until the user can trust a plugin (T-165) —
//   [`DaemonHarnesses::known`] refuses those harnesses on the same rule.
fn scan_folders(folders: &PluginFolders) -> HarnessRegistry {
    HarnessRegistry::scan_reserving(folders, &RESERVED_IDS, Trust::BuiltinOnly)
}

/// Compiles every plugin module, then reads the plugin icons, from its own `plugin-load` thread, with wasmtime's cache
/// under `cache_dir` — start-up never waits on it. The modules load in parallel, one per core at a time
/// ([`HarnessRegistry::load_modules`] joins its workers before the icons are read); a harness is `Loading` until its own
/// module is ready, so a slow plugin holds no other, and an icon read never delays one. Nobody joins the `plugin-load`
/// thread: a shutdown meanwhile makes the loads still to come fail. A thread that cannot start leaves no harness
/// `Loading`: each one fails with the reason. `loaded` runs on that thread once no harness is `Loading` any more (the
/// icons read) — not when the thread cannot start.
pub fn spawn_module_load(
    registry: Arc<HarnessRegistry>,
    cache_dir: PathBuf,
    loaded: Box<dyn FnOnce() + Send>,
) {
    let loading = registry.clone();
    let spawned = std::thread::Builder::new()
        .name("plugin-load".to_owned())
        .spawn(move || {
            let registry = loading;
            let engine = match HostEngine::new(Some(&cache_dir)) {
                Ok(engine) => Some(engine),
                Err(e) => {
                    // Without the cache the modules still load, only slower.
                    tracing::warn!(dir = %cache_dir.display(), "wasm cache off: {e}");
                    HostEngine::new(None)
                        .map_err(|e| {
                            tracing::warn!("plugin modules not loaded: {e}");
                            registry.fail_loading(&e);
                        })
                        .ok()
                }
            };
            if let Some(engine) = engine {
                registry.load_modules(&engine);
            }
            registry.load_icons();
            loaded();
        });
    if let Err(e) = spawned {
        let why = format!("plugin load thread not started: {e}");
        tracing::warn!("{why}");
        registry.fail_loading(&why);
    }
}

/// The daemon's harness registry as the agent crate's port.
// ADR-0441
#[derive(Clone)]
pub struct DaemonHarnesses(pub Arc<HarnessRegistry>);

impl HarnessLookup for DaemonHarnesses {
    fn get(&self, id: &str, ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
        let id = fold_harness_id(id);
        // ADR-0453: an untrusted harness is refused before any wait — its plugin never loads (`scan_folders`).
        self.known(&id)?;
        let until = (Instant::now() + LOADING_WAIT).min(ctx.deadline());
        match self.0.wait_while_loading(&id, until) {
            None => Err(HarnessUnavailable::Unknown),
            Some(PluginState::Loading) => Err(HarnessUnavailable::Loading),
            Some(PluginState::Ready) => self
                .0
                .agent_harness(&id)
                .map(|harness| HarnessHandle::new(id, harness))
                .ok_or(HarnessUnavailable::Unknown),
            Some(PluginState::Error(why)) => Err(HarnessUnavailable::Error(why)),
            Some(PluginState::Disabled(why)) => Err(HarnessUnavailable::Disabled(why)),
        }
    }

    fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
        let id = fold_harness_id(id);
        if self.0.get(&id).is_none() {
            Err(HarnessUnavailable::Unknown)
        } else if !self.0.is_builtin(&id) {
            // ADR-0453: a third-party plugin runs only after an explicit user act of trust, and the trust store does not
            //   exist yet (T-165) — its harnesses stay listed and refused, the built-in plugin is always on.
            Err(HarnessUnavailable::Untrusted)
        } else {
            Ok(())
        }
    }

    fn list(&self) -> Vec<HarnessListing> {
        self.0
            .list()
            .into_iter()
            .map(|row| {
                let state = match row.state {
                    PluginState::Loading => HarnessListState::Loading,
                    PluginState::Ready => HarnessListState::Ready,
                    PluginState::Error(why) => HarnessListState::Error(why),
                    PluginState::Disabled(why) => HarnessListState::Disabled(why),
                };
                let state_why = match &state {
                    HarnessListState::Ready => None,
                    HarnessListState::Loading => Some(HarnessUnavailable::Loading.to_string()),
                    HarnessListState::Error(why) | HarnessListState::Disabled(why) => {
                        Some(why.clone())
                    }
                };
                if row.admitted && row.builtin {
                    // A built-in harness reads as before plugins: built-in, no plugin or folder; only its state is the plugin's.
                    return HarnessListing {
                        modes: self
                            .0
                            .launch_modes(&row.id)
                            .into_iter()
                            .map(str::to_owned)
                            .collect(),
                        id: row.id,
                        name: row.name,
                        source: HarnessSource::Builtin,
                        selectable: state_why.is_none(),
                        selectable_why: state_why,
                        plugin: None,
                        folder: None,
                        state,
                        icon: row.icon,
                    };
                }
                // A third-party harness is never selectable now (ADR-0453); a diagnostic row carries its error.
                let selectable_why = if row.admitted {
                    HarnessUnavailable::Untrusted.to_string()
                } else {
                    state_why.unwrap_or_else(|| HarnessUnavailable::Unknown.to_string())
                };
                HarnessListing {
                    id: row.id,
                    name: row.name,
                    source: HarnessSource::Plugin,
                    selectable: false,
                    selectable_why: Some(selectable_why),
                    modes: Vec::new(),
                    plugin: Some(row.plugin),
                    folder: Some(row.folder.display().to_string()),
                    state,
                    icon: row.icon,
                }
            })
            .collect()
    }
}

/// The daemon's live bearer tokens, as the plugin host's secret check asks them (ADR-0438): every agent's control-channel
/// token and the daemon's own client token. Hand it to the registry right after the scan — before any guest call, the
/// module load's included ([`HarnessRegistry::set_live_bearers`]).
// ADR-0438
pub struct DaemonBearers {
    control: Arc<ControlRegistry>,
    daemon_token: String,
}

impl DaemonBearers {
    pub fn new(control: Arc<ControlRegistry>, daemon_token: String) -> Self {
        Self {
            control,
            daemon_token,
        }
    }
}

impl LiveBearers for DaemonBearers {
    fn appears_in(&self, text: &str) -> bool {
        (!self.daemon_token.is_empty() && text.contains(self.daemon_token.as_str()))
            || self.control.holds_live_token(text)
    }
}

/// The policy a registry prober reports until the first query has found its harness's own prober: the cooldown both
/// built-in probers use and the longer of their timeouts. A cell takes its cooldown when the usage service is built
/// (before any module loads), so a harness prober's own cooldown applies only once the usage wire is rewritten (T-223);
/// its timeout applies from the first query on ([`PortUsageProbe::query`]).
pub(crate) const DEFAULT_USAGE_POLICY: UsagePolicy = UsagePolicy {
    cooldown: Duration::from_secs(900),
    timeout: Duration::from_secs(30),
};

/// One usage prober per harness the registry accepts, in registry order — each finds its harness's own prober through
/// the port at its first query, so the usage service can be built before the modules load.
// ADR-0441
pub fn usage_probes(harnesses: &Arc<dyn HarnessLookup>) -> Vec<Arc<dyn UsageProbe>> {
    let mut ids: Vec<String> = Vec::new();
    for row in harnesses.list() {
        if !ids.contains(&row.id) && harnesses.known(&row.id).is_ok() {
            ids.push(row.id);
        }
    }
    ids.into_iter()
        .map(|id| {
            Arc::new(PortUsageProbe {
                key: UsageVendorKey::new(interned(&id)),
                id,
                port: harnesses.clone(),
                found: OnceLock::new(),
            }) as Arc<dyn UsageProbe>
        })
        .collect()
}

/// `word` as a `'static` text — each distinct word is kept once for the process (the usage keys of the admitted ids).
fn interned(word: &str) -> &'static str {
    static WORDS: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut words = WORDS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&kept) = words.get(word) {
        return kept;
    }
    let kept: &'static str = Box::leak(word.to_owned().into_boxed_str());
    words.insert(kept);
    kept
}

/// The usage prober of harness `id`, found through the port at the first query and kept. A harness that cannot be
/// reached (still loading at the query's deadline, failed, switched off, untrusted) or whose prober cannot be asked fails
/// that query — no data — and the next query asks again.
// ADR-0441
pub struct PortUsageProbe {
    id: String,
    key: UsageVendorKey,
    port: Arc<dyn HarnessLookup>,
    found: OnceLock<Arc<dyn UsageProbe>>,
}

impl PortUsageProbe {
    fn probe(&self, deadline: Instant) -> Result<Arc<dyn UsageProbe>, ProbeFailure> {
        if let Some(probe) = self.found.get() {
            return Ok(probe.clone());
        }
        let unavailable = |why: &str| -> ProbeFailure {
            ProbeError::Io(format!("agent harness unavailable: {why}")).into()
        };
        let ctx = CallCtx::until(deadline);
        // A query runs on its own thread, so it waits out a loading harness up to its own deadline — a cold start's first
        //   query would otherwise fail on the lookup's shorter wait and the cell wait out its whole cooldown. `get` itself
        //   waits while the harness loads (its contract), so the loop does not spin.
        let handle = loop {
            match self.port.get(&self.id, &ctx) {
                Err(HarnessUnavailable::Loading) if Instant::now() < deadline => continue,
                answer => break answer.map_err(|why| unavailable(&why.to_string()))?,
            }
        };
        match handle.harness().usage_probe(&ctx) {
            Ok(Some(probe)) => Ok(self.found.get_or_init(|| probe).clone()),
            Ok(None) => Err(ProbeError::Unsupported.into()),
            Err(why) => Err(unavailable(why.reason())),
        }
    }
}

impl UsageProbe for PortUsageProbe {
    fn key(&self) -> UsageVendorKey {
        self.key
    }

    fn policy(&self) -> UsagePolicy {
        self.found
            .get()
            .map_or(DEFAULT_USAGE_POLICY, |probe| probe.policy())
    }

    fn query(&self, env: &ProbeEnv<'_>) -> Result<UsageObservation, ProbeFailure> {
        let probe = self.probe(env.deadline)?;
        // A query started on the default policy still ends by the harness prober's own timeout — counted from when the
        //   prober was found, so a load wait does not eat it; the query's own deadline still bounds it.
        let deadline = env.deadline.min(Instant::now() + probe.policy().timeout);
        probe.query(&ProbeEnv {
            spawner: env.spawner,
            deadline,
            scratch_root: env.scratch_root,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engram_dashboard_agent::harness_lookup::door_ids;
    use engram_dashboard_agent::profile::{AgentLaunch, AgentOutputFormat};

    /// The reserved ids are the built-in harness ids (the repo's built-in plugin manifest) and the program word — what the
    ///   scan refuses a third-party plugin.
    #[test]
    fn the_reserved_ids_are_the_builtin_ids_and_the_program_word() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../plugins")
            .join(engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER)
            .join(engram_dashboard_plugin_host::manifest::MANIFEST_FILE);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let manifest = engram_dashboard_plugin_host::manifest::parse_manifest(&text)
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut ids: Vec<&str> = manifest
            .agent_harnesses
            .iter()
            .map(|h| h.id.as_str())
            .collect();
        ids.push(PROGRAM_WORD);
        assert_eq!(RESERVED_IDS.to_vec(), ids);
    }

    fn temp(tag: &str) -> std::path::PathBuf {
        let root =
            std::env::temp_dir().join(format!("engram-harnesses-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn write_plugin(root: &std::path::Path, folder: &str, manifest: &str) {
        write_in(&root.join("plugins"), folder, manifest);
    }

    fn write_in(dir: &std::path::Path, folder: &str, manifest: &str) {
        let dir = dir.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    }

    /// The built-in plugin's folder under `root`'s install folder.
    fn install(root: &std::path::Path) -> std::path::PathBuf {
        root.join("install").join("plugins")
    }

    fn registry(root: &std::path::Path) -> Arc<HarnessRegistry> {
        Arc::new(scan_folders(&PluginFolders {
            install: Some(install(root)),
            data: root.join("plugins"),
            data_root: root.to_path_buf(),
        }))
    }

    /// A manifest-only built-in plugin with the two built-in ids, each with a terminal table and a chat table.
    fn write_builtin(root: &std::path::Path, extra: &str) {
        let harness = |id: &str| {
            format!(
                "[[agent_harnesses]]\nid = \"{id}\"\nname = \"{id}\"\ncli = \"{id}\"\n[agent_harnesses.terminal]\nargs = []\n\
                 [agent_harnesses.chat]\nadapter = \"{id}-acp\"\n"
            )
        };
        write_in(
            &install(root),
            engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER,
            &format!(
                "id = \"builtin-agent-harnesses\"\nversion = \"1\"\napi = \"0.1.0\"\n{extra}{}{}",
                harness("claude"),
                harness("codex")
            ),
        );
    }

    /// A release missing its `plugins/` folder (ADR-0516): its install plugins folder is still the one beside the exe —
    /// never the repository's —, the missing built-in plugin is warned about, and there is no built-in harness and no
    /// runtime demand, so nothing downloads.
    #[test]
    fn a_release_without_its_plugins_folder_warns_and_has_no_builtin_harnesses_or_demands() {
        let root = temp("release-no-plugins");
        let exe = root.join("install").join("engram-dashboard-daemon.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        let folders = PluginFolders {
            install: crate::data_dir::install_plugins_dir_of(&exe, true),
            data: root.join("data").join("plugins"),
            data_root: root.join("data"),
        };
        assert_eq!(folders.install, Some(root.join("install").join("plugins")));
        let (registry, loud) = crate::log_capture::capture_loud(|| scan_plugins_in(&folders, true));
        assert!(
            loud.iter()
                .any(|line| line.contains("built-in agent harness plugin missing")),
            "{loud:?}"
        );
        for id in RESERVED_IDS {
            assert!(registry.get(id).is_none(), "{id}");
        }
        assert!(registry.runtime_demands().is_empty());
        drop(registry);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A release marks the built-in plugin's runtime demands bundled-only; a checkout build leaves them free to download.
    // ADR-0516
    #[test]
    fn only_a_release_marks_the_builtin_plugins_demands_bundled_only() {
        use engram_dashboard_agent::runtime::demand::DemandSource;
        let root = temp("bundled-marking");
        write_builtin(&root, "");
        let folders = PluginFolders {
            install: Some(install(&root)),
            data: root.join("plugins"),
            data_root: root.clone(),
        };
        for (release, want) in [
            (true, DemandSource::BundledOnly),
            (false, DemandSource::MayDownload),
        ] {
            let registry = scan_plugins_in(&folders, release);
            let sources: Vec<DemandSource> = registry
                .runtime_demands()
                .iter()
                .map(|d| d.source)
                .collect();
            assert_eq!(sources, [want, want], "release {release}");
        }
        let _ = std::fs::remove_dir_all(&root);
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

    /// The registry answers the built-in plugin's harnesses first and by any spelling, selectable in both modes and listed
    /// as built-in; a ready third-party harness is listed but not selectable and refused as untrusted — at the door and at
    /// a launch alike (ADR-0453); a plugin claiming a built-in id is one diagnostic row under its folder name (never a
    /// second `claude` row) and the built-in still answers; an id nobody has is unknown (ADR-0441).
    #[test]
    fn the_builtin_plugin_comes_first_and_third_party_harnesses_are_not_trusted_yet() {
        let root = temp("rows");
        write_builtin(&root, "");
        write_plugin(
            &root,
            "good",
            "id = \"good\"\nversion = \"1\"\napi = \"0.1.0\"\n[[agent_harnesses]]\nid = \"gemini\"\nname = \"Gemini\"\ncli = \"g\"\n[agent_harnesses.terminal]\nargs = []\n",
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
        for builtin in &rows[..2] {
            assert!(
                builtin.selectable && builtin.selectable_why.is_none(),
                "{builtin:?}"
            );
            assert_eq!(builtin.modes, ["terminal", "chat"]);
            assert_eq!(builtin.state, HarnessListState::Ready);
            assert_eq!(
                (builtin.plugin.as_deref(), builtin.folder.as_deref()),
                (None, None)
            );
        }
        let gemini = &rows[2];
        let untrusted = HarnessUnavailable::Untrusted.to_string();
        assert!(
            !gemini.selectable && gemini.selectable_why.as_deref() == Some(untrusted.as_str()),
            "{gemini:?}"
        );
        assert!(gemini.modes.is_empty(), "no mode launches");
        assert_eq!(
            (gemini.plugin.as_deref(), gemini.state.clone()),
            (
                Some("good"),
                HarnessListState::Disabled(engram_dashboard_plugin_host::NOT_TRUSTED.into())
            )
        );
        let thief = &rows[3];
        assert!(matches!(&thief.state, HarnessListState::Error(why) if why.contains("built-in")));
        assert_eq!(thief.name, "thief", "nothing from the refused manifest");
        assert!(thief.modes.is_empty() && !thief.selectable);

        let claude = harnesses
            .get(" Claude ", &ctx)
            .expect("the built-in answers");
        assert_eq!(claude.id(), "claude");
        let chat = AgentLaunch::harness("claude", AgentOutputFormat::StreamJson, Vec::new());
        let terminal = AgentLaunch::harness("claude", AgentOutputFormat::Terminal, Vec::new());
        assert_eq!(
            claude.harness().transport_shape(&chat),
            engram_dashboard_agent::backend::TransportShape::Acp,
            "the handle serves chat over ACP"
        );
        assert_ne!(
            claude.harness().transport_shape(&terminal),
            engram_dashboard_agent::backend::TransportShape::Acp,
            "and terminal from the plugin's terminal launch"
        );
        assert_eq!(harnesses.known("CODEX"), Ok(()));
        assert_eq!(
            harnesses.get("gemini", &ctx).map(|_| ()),
            Err(HarnessUnavailable::Untrusted)
        );
        assert_eq!(
            harnesses.known("Gemini"),
            Err(HarnessUnavailable::Untrusted)
        );
        assert_eq!(
            harnesses.get("nope", &ctx).map(|_| ()),
            Err(HarnessUnavailable::Unknown)
        );
        assert_eq!(harnesses.known("nope"), Err(HarnessUnavailable::Unknown));
        assert_eq!(door_ids(&harnesses), ["claude", "codex"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A loading built-in harness is waited for up to the shorter of the wait and the caller's deadline, then answers
    /// `Loading` (the door check never waits and accepts it); a failure during the wait ends it with the plugin's error,
    /// which takes the whole id down — every mode, and the row is not selectable.
    #[test]
    fn a_loading_builtin_harness_is_waited_for_then_answers_its_state() {
        let root = temp("loading");
        write_builtin(&root, "wasm = \"harnesses.wasm\"\n");
        let registry = registry(&root);
        let harnesses = DaemonHarnesses(registry.clone());
        let started = Instant::now();
        let short = CallCtx::until(started + std::time::Duration::from_millis(100));
        assert_eq!(
            harnesses.get("claude", &short).map(|_| ()),
            Err(HarnessUnavailable::Loading)
        );
        let waited = started.elapsed();
        assert!(
            waited >= std::time::Duration::from_millis(100) && waited < LOADING_WAIT,
            "the caller's deadline bounds the wait: {waited:?}"
        );
        assert_eq!(harnesses.known("claude"), Ok(()), "no wait at a door");
        let loading = &harnesses.list()[0];
        assert!(
            !loading.selectable && loading.state == HarnessListState::Loading,
            "{loading:?}"
        );

        let failing = registry.clone();
        let changer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            failing.fail_loading("gave up");
        });
        let started = Instant::now();
        let answer = harnesses.get("claude", &CallCtx::capped()).map(|_| ());
        changer.join().unwrap();
        assert_eq!(answer, Err(HarnessUnavailable::Error("gave up".into())));
        assert!(
            started.elapsed() < LOADING_WAIT,
            "the change ended the wait"
        );
        assert_eq!(
            harnesses.get("codex", &CallCtx::capped()).map(|_| ()),
            Err(HarnessUnavailable::Error("gave up".into())),
            "the plugin's state is every built-in id's"
        );
        let failed = &harnesses.list()[0];
        assert!(
            !failed.selectable && failed.selectable_why.as_deref() == Some("gave up"),
            "{failed:?}"
        );
        drop(registry);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The live-bearer source finds an agent's live control token and the daemon's own token, and nothing else — an empty
    /// daemon token matches no text.
    #[test]
    fn the_bearer_source_finds_live_control_tokens_and_the_daemon_token() {
        let control = Arc::new(ControlRegistry::new());
        control.issue(uuid::Uuid::new_v4(), 1, "agent-token-1".into(), false);
        let bearers = DaemonBearers::new(control.clone(), "daemon-token-9".into());
        assert!(bearers.appears_in("x agent-token-1 y"));
        assert!(bearers.appears_in("--auth=daemon-token-9"));
        assert!(!bearers.appears_in("agent-token-2 daemon-token"));
        let no_daemon_token = DaemonBearers::new(control, String::new());
        assert!(!no_daemon_token.appears_in("anything"));
    }

    /// A port that answers one id with one harness — or with a refusal.
    struct OneHarness(
        Result<Arc<dyn engram_dashboard_agent::backend::AgentHarness>, HarnessUnavailable>,
    );

    impl HarnessLookup for OneHarness {
        fn get(&self, id: &str, _: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            self.0
                .clone()
                .map(|harness| HarnessHandle::new(id, harness))
        }
        fn known(&self, _: &str) -> Result<(), HarnessUnavailable> {
            Ok(())
        }
        fn list(&self) -> Vec<HarnessListing> {
            let mut rows = engram_dashboard_agent::backend::stand_in::stand_in_listings();
            rows.truncate(1);
            rows
        }
    }

    /// A prober that records the deadline it was given.
    struct Recording(Mutex<Option<Instant>>);

    impl UsageProbe for Recording {
        fn key(&self) -> UsageVendorKey {
            UsageVendorKey::new("recording")
        }
        fn policy(&self) -> UsagePolicy {
            UsagePolicy {
                cooldown: Duration::from_secs(60),
                timeout: Duration::from_secs(1),
            }
        }
        fn query(&self, env: &ProbeEnv<'_>) -> Result<UsageObservation, ProbeFailure> {
            *self.0.lock().unwrap() = Some(env.deadline);
            Err(ProbeError::Unsupported.into())
        }
    }

    /// A harness whose only answer here is its usage prober.
    struct WithProbe(Arc<Recording>);

    impl engram_dashboard_agent::backend::AgentHarness for WithProbe {
        fn assigns_session_id(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn can_resume_stored_session(&self, _: &AgentLaunch) -> bool {
            false
        }
        fn supports_control_channel(&self) -> bool {
            false
        }
        fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
            false
        }
        #[allow(clippy::too_many_arguments)]
        fn build_spec(
            &self,
            _: &AgentLaunch,
            _: engram_dashboard_agent::profile::SpawnMode,
            _: Option<engram_dashboard_agent::session_id::SessionId>,
            _: Option<engram_dashboard_agent::session_id::SessionId>,
            _: PathBuf,
            _: Vec<(String, String)>,
            _: Option<engram_dashboard_agent::types::ControlEndpoint>,
            _: &engram_dashboard_agent::launch::LaunchArtifacts,
            _: &CallCtx,
        ) -> Result<
            engram_dashboard_agent::types::CommandSpec,
            engram_dashboard_agent::backend::HarnessCallError,
        > {
            Err(engram_dashboard_agent::backend::HarnessCallError::Refused(
                "unused".into(),
            ))
        }
        fn capabilities(
            &self,
            command: &AgentLaunch,
        ) -> engram_dashboard_agent::types::BackendCaps {
            engram_dashboard_agent::backend::ShellBackend.capabilities(command)
        }
        fn usage_probe(
            &self,
            _: &CallCtx,
        ) -> Result<Option<Arc<dyn UsageProbe>>, engram_dashboard_agent::backend::HarnessCallError>
        {
            Ok(Some(self.0.clone()))
        }
    }

    fn env(deadline: Instant) -> (crate::usage_service::fakes::NoChildren, PathBuf, Instant) {
        (
            crate::usage_service::fakes::NoChildren,
            std::env::temp_dir(),
            deadline,
        )
    }

    /// A registry prober is one per accepted id, keyed by the id, on the default policy until its first query finds the
    /// harness's prober; that query already ends by the harness prober's own timeout, and its policy holds after. A harness
    /// the port refuses fails the query as an io failure naming the reason — no data, never a panic (ADR-0441).
    #[test]
    fn a_registry_prober_finds_its_harness_prober_at_the_first_query() {
        let recording = Arc::new(Recording(Mutex::new(None)));
        let port: Arc<dyn HarnessLookup> =
            Arc::new(OneHarness(Ok(Arc::new(WithProbe(recording.clone())))));
        let probes = usage_probes(&port);
        assert_eq!(probes.len(), 1);
        let probe = &probes[0];
        assert_eq!(probe.key().as_str(), port.list()[0].id);
        assert_eq!(probe.policy(), DEFAULT_USAGE_POLICY);
        let (spawner, scratch, deadline) = env(Instant::now() + Duration::from_secs(30));
        let started = Instant::now();
        let _ = probe.query(&ProbeEnv {
            spawner: &spawner,
            deadline,
            scratch_root: &scratch,
        });
        let given = recording.0.lock().unwrap().expect("the harness prober ran");
        assert!(
            given <= started + Duration::from_secs(2),
            "the harness prober's own timeout bounds the first query"
        );
        assert_eq!(probe.policy().timeout, Duration::from_secs(1));

        let refused: Arc<dyn HarnessLookup> = Arc::new(OneHarness(Err(
            HarnessUnavailable::Disabled("3 traps".into()),
        )));
        let probes = usage_probes(&refused);
        let (spawner, scratch, deadline) = env(Instant::now() + Duration::from_secs(5));
        let failure = probes[0]
            .query(&ProbeEnv {
                spawner: &spawner,
                deadline,
                scratch_root: &scratch,
            })
            .expect_err("no data");
        assert!(
            matches!(&failure.error, ProbeError::Io(why) if why.contains("3 traps")),
            "{failure:?}"
        );
    }

    /// The daemon's scan never loads a third-party plugin: one with a module is switched off as not trusted from the scan
    /// on — refused at once, with no loading wait, and the module load leaves it untouched (a load would have failed on
    /// its missing module file) — while the built-in plugin answers (ADR-0453).
    #[test]
    fn a_third_party_plugin_with_a_module_never_loads() {
        let root = temp("untrusted-module");
        write_builtin(&root, "");
        write_plugin(
            &root,
            "moduled",
            "id = \"moduled\"\nversion = \"1\"\napi = \"0.1.0\"\nwasm = \"missing.wasm\"\n[[agent_harnesses]]\nid = \"gemini\"\nname = \"Gemini\"\n",
        );
        let registry = registry(&root);
        let harnesses = DaemonHarnesses(registry.clone());
        let off = HarnessListState::Disabled(engram_dashboard_plugin_host::NOT_TRUSTED.into());
        let started = Instant::now();
        assert_eq!(
            harnesses.get("gemini", &CallCtx::capped()).map(|_| ()),
            Err(HarnessUnavailable::Untrusted)
        );
        assert!(started.elapsed() < LOADING_WAIT, "no loading wait");
        registry.load_modules(&HostEngine::new(None).expect("engine"));
        let gemini = harnesses
            .list()
            .into_iter()
            .find(|row| row.id == "gemini")
            .expect("listed");
        assert_eq!(gemini.state, off, "the load never tried its module");
        assert!(!gemini.selectable, "{gemini:?}");
        assert!(harnesses.get("claude", &CallCtx::capped()).is_ok());
        drop(harnesses);
        drop(registry);
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A port whose harness is `Loading` for its first `loading` lookups (each one waiting `wait`, as the registry's lookup
    /// waits), then answers.
    struct SlowLoading {
        loading: Mutex<u32>,
        wait: Duration,
        harness: Arc<dyn engram_dashboard_agent::backend::AgentHarness>,
    }

    impl HarnessLookup for SlowLoading {
        fn get(&self, id: &str, _: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
            let mut loading = self.loading.lock().unwrap();
            if *loading > 0 {
                *loading -= 1;
                std::thread::sleep(self.wait);
                return Err(HarnessUnavailable::Loading);
            }
            Ok(HarnessHandle::new(id, self.harness.clone()))
        }
        fn known(&self, _: &str) -> Result<(), HarnessUnavailable> {
            Ok(())
        }
        fn list(&self) -> Vec<HarnessListing> {
            let mut rows = engram_dashboard_agent::backend::stand_in::stand_in_listings();
            rows.truncate(1);
            rows
        }
    }

    /// A query keeps waiting while its harness loads, up to its own deadline: a load longer than one lookup's wait (a cold
    /// start) still gets the first query its data, with the prober's whole timeout after the wait; a load past the
    /// deadline fails the query as unavailable by then.
    #[test]
    fn a_query_waits_out_a_loading_harness_until_its_own_deadline() {
        let recording = Arc::new(Recording(Mutex::new(None)));
        let port: Arc<dyn HarnessLookup> = Arc::new(SlowLoading {
            loading: Mutex::new(3),
            wait: Duration::from_millis(50),
            harness: Arc::new(WithProbe(recording.clone())),
        });
        let probes = usage_probes(&port);
        let started = Instant::now();
        let (spawner, scratch, deadline) = env(started + Duration::from_secs(10));
        let _ = probes[0].query(&ProbeEnv {
            spawner: &spawner,
            deadline,
            scratch_root: &scratch,
        });
        let given = recording
            .0
            .lock()
            .unwrap()
            .expect("the harness prober ran after the load");
        assert!(
            given >= started + Duration::from_millis(1_100),
            "the prober's own 1 s timeout counts from after the 150 ms load wait: {:?}",
            given - started
        );

        let never: Arc<dyn HarnessLookup> = Arc::new(SlowLoading {
            loading: Mutex::new(u32::MAX),
            wait: Duration::from_millis(50),
            harness: Arc::new(WithProbe(recording.clone())),
        });
        let probes = usage_probes(&never);
        let started = Instant::now();
        let (spawner, scratch, deadline) = env(started + Duration::from_millis(300));
        let failure = probes[0]
            .query(&ProbeEnv {
                spawner: &spawner,
                deadline,
                scratch_root: &scratch,
            })
            .expect_err("no data");
        assert!(
            started.elapsed() >= Duration::from_millis(300),
            "waited to the deadline: {:?}",
            started.elapsed()
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "not past it: {:?}",
            started.elapsed()
        );
        assert!(
            matches!(&failure.error, ProbeError::Io(why) if why.contains(&HarnessUnavailable::Loading.to_string())),
            "{failure:?}"
        );
    }

    /// The default policy is the built-in probers' own: the cooldown each uses and the longer of their timeouts — read off
    /// the probe specs the usage golden pins (agent `tests/fixtures/harness-golden/usage-parse.json`, which the built-in
    /// guest's tests replay; plugin-host `tests/builtin.rs` ties the loaded guest's probers to the same values).
    #[test]
    fn the_default_usage_policy_is_the_builtin_probers_policy() {
        let golden: serde_json::Value = serde_json::from_str(include_str!(
            "../../engram-dashboard-agent/tests/fixtures/harness-golden/usage-parse.json"
        ))
        .expect("the usage golden");
        let specs = golden["constants"]["probe_specs"]
            .as_object()
            .expect("probe specs");
        let ms = |spec: &serde_json::Value, field: &str| {
            Duration::from_millis(spec[field].as_u64().unwrap_or_else(|| panic!("{field}")))
        };
        let policies: Vec<UsagePolicy> = specs
            .values()
            .map(|spec| UsagePolicy {
                cooldown: ms(spec, "cooldown_ms"),
                timeout: ms(spec, "timeout_ms"),
            })
            .collect();
        assert!(!policies.is_empty());
        assert!(
            policies
                .iter()
                .all(|policy| policy.cooldown == DEFAULT_USAGE_POLICY.cooldown),
            "{policies:?}"
        );
        assert_eq!(
            policies.iter().map(|policy| policy.timeout).max(),
            Some(DEFAULT_USAGE_POLICY.timeout),
            "{policies:?}"
        );
    }

    /// The after-load hook runs once the load is over — no harness `Loading` any more, a failed module included.
    #[test]
    fn the_after_load_hook_runs_once_no_harness_is_loading() {
        let root = temp("after-load");
        write_builtin(&root, "wasm = \"missing.wasm\"\n");
        let registry = registry(&root);
        assert_eq!(
            registry.get("claude").unwrap().state(),
            PluginState::Loading
        );
        let (done, loaded) = std::sync::mpsc::channel();
        let seen = registry.clone();
        spawn_module_load(
            registry.clone(),
            root.join("cache"),
            Box::new(move || {
                let _ = done.send(seen.get("claude").unwrap().state());
            }),
        );
        let state = loaded
            .recv_timeout(Duration::from_secs(60))
            .expect("the hook ran");
        assert!(
            matches!(&state, PluginState::Error(why) if why.contains("missing.wasm")),
            "{state:?}"
        );
        drop(registry);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An install plugins folder without the built-in plugin (a dev build whose target folder is outside the repository,
    /// a release missing it) is one warning, so the missing claude and codex are visible; a folder holding it is none.
    #[test]
    fn a_missing_builtin_plugin_is_warned_once() {
        let root = temp("no-builtin");
        std::fs::create_dir_all(root.join("plugins")).unwrap();
        let (_, lines) =
            crate::log_capture::capture_loud(|| warn_without_builtin(Some(&root.join("plugins"))));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("built-in agent harness plugin missing"),
            "{lines:?}"
        );
        let (_, lines) = crate::log_capture::capture_loud(|| warn_without_builtin(None));
        assert_eq!(lines.len(), 1, "{lines:?}");
        write_builtin(&root, "");
        let (_, lines) =
            crate::log_capture::capture_loud(|| warn_without_builtin(Some(&install(&root))));
        assert!(lines.is_empty(), "{lines:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

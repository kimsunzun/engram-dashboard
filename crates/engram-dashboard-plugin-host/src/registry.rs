//! `HarnessRegistry` — harness id → harness, filled by the folder scan; there is no per-harness registration code
//! (ADR-0436 decision 3). The scan reads manifests only (fast, before `daemon.json` is published); modules compile
//! afterwards in the background — one load per plugin, as many at a time as there are cores — and a harness is `loading`
//! until its own module is ready.
//!
//! Every file a manifest names, and the manifest itself, is read through the platform handle check
//! ([`manifest::read_plugin_file`]); icons are read after every module has loaded, so an icon read never keeps a
//! module `loading`.
//!
//! Folders: `<install>/plugins/` first — its built-in plugin ([`BUILTIN_PLUGIN_FOLDER`]) before anything else — then
//! `<data>/plugins/`, each in name order. A plugin whose plugin id or one of whose harness ids an earlier plugin already
//! holds is an error for that plugin — so the built-in plugin's ids win, and the install folder wins over the data folder.
//! Only the built-in plugin may hold the ids the host reserves; it alone serves chat mode through the native chat path its
//! manifest names (`routed`). The registry is fixed after the scan (only plugin states change), so a lookup takes no lock and hands
//! out an owned [`PluginHarness`].
//!
//! Trust ([`Trust`], ADR-0453): a scan that trusts only the built-in plugin admits every other plugin `Disabled`
//! ([`NOT_TRUSTED`]) — its module is never compiled, started or asked anything, `overrides()` included.
//!
//! Runtime needs (ADR-0469, [`crate::demand`]): the first call of [`HarnessRegistry::runtime_demands`],
//! [`HarnessRegistry::runtime_keep_set`], [`HarnessRegistry::lock_errors`], [`HarnessRegistry::scan_complete`] or
//! [`HarnessRegistry::gc_blocker`] reads the admitted plugins' runtime locks; later calls answer from that read. The scan is
//! complete only when the install folder is known and the OS failed none of its steps — opening a plugins folder (a missing
//! one has no plugins, a link to a missing target is a failure), reading an entry, the metadata call on a `plugin.toml`,
//! reading a manifest, a runtime lock or an adapter's npm files — so a GC never deletes on a partial view.
// ADR-0436
// ADR-0439
// ADR-0453
// ADR-0469

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use engram_dashboard_agent::backend::{native, AgentHarness};
use engram_dashboard_agent::runtime::demand::RuntimeDemand;
use engram_dashboard_agent::runtime::layout::LockHash;
use engram_dashboard_agent::runtime::snapshot::RuntimeKey;

use crate::demand::{self, LockIssue, LockProblem, RuntimeScan};
use crate::harness::PluginHarness;
use crate::imports::PluginImports;
use crate::manifest::{self, Manifest};
use crate::routed::RoutedHarness;
use crate::runtime::{
    self, one_line, CallError, HostEngine, PluginShared, PluginState, StateSignal,
};
use crate::scan_fault::{self, ScanStep};
use crate::secret::{BearerSlot, LiveBearers};

const SHUT_DOWN_BEFORE_LOAD: &str = "the plugin host shut down before the module loaded";

/// The largest icon file sent as a data URI.
const MAX_ICON_BYTES: u64 = 256 * 1024;
/// The largest module file read. The test plugins, built like the built-in one, are 141–149 KB (measured 2026-12-03);
/// this leaves room for a guest a hundred times larger.
const MAX_WASM_BYTES: u64 = 16 * 1024 * 1024;

/// The built-in plugin's folder name under `<install>/plugins/` — `scripts/build-release.ps1` ships a folder of this name
/// and `scripts/build-plugins.mjs` builds its module.
// ADR-0436
pub const BUILTIN_PLUGIN_FOLDER: &str = "builtin-agent-harnesses";

/// The reason of a third-party plugin a [`Trust::BuiltinOnly`] scan admits switched off.
// ADR-0453
pub const NOT_TRUSTED: &str = "not trusted";

/// Which plugins a scan lets run code. The built-in plugin always may (ADR-0453 decision 3).
// ADR-0453
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trust {
    /// Every admitted plugin loads — test registries and tools.
    All,
    /// Only the built-in plugin loads; every other admitted plugin is `Disabled` ([`NOT_TRUSTED`]) from the scan on, so
    /// none of its code ever runs. The daemon's scan until the user can trust a plugin (T-165).
    BuiltinOnly,
}

/// Where plugins are looked for, and the data folder the file imports refuse.
#[derive(Debug, Clone)]
pub struct PluginFolders {
    /// `<install>/plugins/`; `None` = the install location is unknown.
    pub install: Option<PathBuf>,
    /// `<data>/plugins/`.
    pub data: PathBuf,
    /// The Engram data folder itself.
    pub data_root: PathBuf,
}

/// Which folder a plugin came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    Install,
    Data,
}

/// One listed harness (`harness.list`). A plugin whose manifest cannot be read is listed once, under its folder name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessRow {
    pub id: String,
    pub name: String,
    pub plugin: String,
    /// `terminal` and/or `chat`.
    pub modes: Vec<String>,
    pub folder: PathBuf,
    pub state: PluginState,
    /// The icon as a `data:` URI, once the icons are read ([`HarnessRegistry::load_icons`]), when the manifest names one
    /// and it could be read. Harnesses naming the same file share one.
    pub icon: Option<Arc<str>>,
    /// Whether this row is the harness the registry admitted under `id` — `false` for a row of a plugin refused for a taken
    /// or reserved id, or whose manifest could not be read.
    pub admitted: bool,
    /// Whether the row comes from the built-in plugin (its folder in the install folder).
    pub builtin: bool,
}

struct Plugin {
    shared: Arc<PluginShared>,
    folder: PathBuf,
    folder_name: String,
    manifest: Option<Manifest>,
    /// Whether the scan admitted this plugin — its plugin id and harness ids are its own in the registry. Fixed by the
    /// scan: a later load error keeps it admitted.
    admitted: bool,
    /// Whether this is the install folder's built-in plugin ([`BUILTIN_PLUGIN_FOLDER`]).
    builtin: bool,
    /// Whether the scan's [`Trust`] lets this plugin run code.
    trusted: bool,
    /// Harness id → icon data URI; set by [`HarnessRegistry::load_icons`].
    icons: OnceLock<BTreeMap<String, Arc<str>>>,
}

/// The test-support load hold ([`HarnessRegistry::hold_loads`]).
#[cfg(feature = "test-support")]
type LoadHold = Box<dyn Fn(&str) + Send + Sync>;

pub struct HarnessRegistry {
    plugins: Vec<Plugin>,
    harnesses: BTreeMap<String, PluginHarness>,
    /// The harness ids the built-in plugin admitted.
    builtin_ids: BTreeSet<String>,
    /// Every plugin's state changes ([`HarnessRegistry::revision`] · [`HarnessRegistry::on_change`]).
    signal: Arc<StateSignal>,
    data_root_final: Option<PathBuf>,
    /// Set by [`HarnessRegistry::shutdown`]: no module starts loading after it.
    shut_down: AtomicBool,
    /// The harness ids the host keeps for itself ([`HarnessRegistry::scan_reserving`]).
    reserved: Vec<String>,
    /// The daemon's live-bearer source, shared by every harness and every plugin's imports
    ///   ([`HarnessRegistry::set_live_bearers`]).
    bearers: Arc<BearerSlot>,
    /// The install folder was known and no listing, metadata or manifest read of the scan failed in the OS.
    listing_complete: bool,
    /// The admitted plugins' runtime locks, read on first use ([`HarnessRegistry::runtime_demands`]).
    runtime: OnceLock<RuntimeScan>,
    /// Test seams, set before the load ([`HarnessRegistry::hold_loads`] · [`HarnessRegistry::delay_file_imports`]).
    #[cfg(feature = "test-support")]
    load_hold: OnceLock<LoadHold>,
    #[cfg(feature = "test-support")]
    file_import_delay: OnceLock<Duration>,
}

impl HarnessRegistry {
    /// Reads every manifest under `folders` — no module is compiled. Plugins with a module that `trust` lets load are
    /// `Loading`; manifest-only plugins are `Ready`; a plugin `trust` keeps from running is `Disabled` ([`NOT_TRUSTED`]);
    /// a bad manifest, an unsupported api or a taken id is `Error`.
    // ADR-0453: no default — every caller says which plugins may run code.
    pub fn scan(folders: &PluginFolders, trust: Trust) -> Self {
        Self::scan_reserving(folders, &[], trust)
    }

    /// [`HarnessRegistry::scan`] where the harness ids in `reserved` belong to the host (its built-in harnesses): a plugin
    /// other than the built-in one claiming one is that plugin's `Error` ("taken by a built-in harness"), and its manifest
    /// supplies nothing for it.
    // ADR-0441
    // ADR-0453
    pub fn scan_reserving(folders: &PluginFolders, reserved: &[&str], trust: Trust) -> Self {
        let signal = Arc::new(StateSignal::default());
        let bearers = Arc::new(BearerSlot::default());
        let started = Instant::now();
        let mut plugins = Vec::new();
        let mut harnesses = BTreeMap::new();
        let mut builtin_ids = BTreeSet::new();
        let mut plugin_ids = BTreeSet::new();
        // One folder is scanned once: a data folder that is the install folder would list each plugin twice.
        let data_is_install = folders
            .install
            .as_ref()
            .is_some_and(|install| same_folder(install, &folders.data));
        let mut found = Vec::new();
        let mut listing_errors = Vec::new();
        match &folders.install {
            Some(install) => {
                let (mut listed, errors) = plugin_folders(install);
                // ADR-0436: the built-in manifest is admitted first, so its ids win the registry order.
                listed.sort_by_key(|f| !is_builtin_folder(f));
                found.extend(listed.into_iter().map(|f| (f, Origin::Install)));
                listing_errors.extend(errors);
            }
            // ADR-0469: the built-in plugin was not seen, so its adapters are missing from the keep set.
            None => tracing::warn!("plugin scan incomplete: install folder unknown"),
        }
        if !data_is_install {
            let (listed, errors) = plugin_folders(&folders.data);
            found.extend(listed.into_iter().map(|f| (f, Origin::Data)));
            listing_errors.extend(errors);
        }
        for e in &listing_errors {
            tracing::warn!(
                path = %one_line(&e.path.display().to_string()),
                "plugin scan incomplete: {}: {}",
                e.step,
                one_line(&e.error.to_string())
            );
        }
        let mut listing_complete = folders.install.is_some() && listing_errors.is_empty();
        for (folder, origin) in found {
            let folder_name = folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let builtin = origin == Origin::Install && is_builtin_folder(&folder);
            let trusted = builtin || trust == Trust::All;
            let (manifest, state) = match manifest::read_manifest(&folder) {
                Err(why) => {
                    if why.io_kind().is_some() {
                        listing_complete = false;
                    }
                    (None, PluginState::Error(why.into()))
                }
                Ok(manifest) => {
                    // ADR-0441: the reserved ids are the built-in plugin's.
                    let reserved = if builtin { &[][..] } else { reserved };
                    let state = match admit(&manifest, &plugin_ids, &harnesses, origin, reserved) {
                        // ADR-0453: never `Loading`, so `load_modules` never picks it up — no code of it runs.
                        PluginState::Loading | PluginState::Ready if !trusted => {
                            PluginState::Disabled(NOT_TRUSTED.to_owned())
                        }
                        state => state,
                    };
                    (Some(manifest), state)
                }
            };
            let id = manifest
                .as_ref()
                .map_or(folder_name.clone(), |m| m.id.clone());
            let shared = PluginShared::with_signal(&id, state.clone(), signal.clone());
            if manifest.as_ref().is_some_and(|m| m.wasm.is_none()) {
                // A manifest-only plugin answers every function from its manifest.
                let _ = shared.overrides.set(BTreeSet::new());
            }
            let admitted = manifest.is_some() && !matches!(state, PluginState::Error(_));
            if let Some(manifest) = manifest.as_ref().filter(|_| admitted) {
                plugin_ids.insert(manifest.id.clone());
                for harness in &manifest.agent_harnesses {
                    if builtin {
                        builtin_ids.insert(harness.id.clone());
                    }
                    harnesses.insert(
                        harness.id.clone(),
                        PluginHarness::new(
                            harness.clone(),
                            manifest.id.clone(),
                            shared.clone(),
                            bearers.clone(),
                        ),
                    );
                }
            }
            if let PluginState::Error(why) = &state {
                tracing::warn!(plugin = %id, folder = %folder.display(), "plugin load error: {why}");
            }
            plugins.push(Plugin {
                shared,
                folder,
                folder_name,
                manifest,
                admitted,
                builtin,
                trusted,
                icons: OnceLock::new(),
            });
        }
        let data_root_final = engram_dashboard_platform::fs::open_final(&folders.data_root)
            .map(|(_, path)| path)
            .map_err(|e| tracing::warn!(folder = %folders.data_root.display(), "data folder not resolved; plugin file imports refused: {e}"))
            .ok();
        tracing::info!(
            plugins = plugins.len(),
            harnesses = harnesses.len(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "plugin scan done"
        );
        Self {
            plugins,
            harnesses,
            builtin_ids,
            signal,
            data_root_final,
            shut_down: AtomicBool::new(false),
            reserved: reserved.iter().map(|id| (*id).to_owned()).collect(),
            bearers,
            listing_complete,
            runtime: OnceLock::new(),
            #[cfg(feature = "test-support")]
            load_hold: OnceLock::new(),
            #[cfg(feature = "test-support")]
            file_import_delay: OnceLock::new(),
        }
    }

    /// Reads the icons the manifests name, as data URIs — each file once per plugin. Call it off the start-up path (it
    /// reads files) and after [`HarnessRegistry::load_modules`]; until then rows carry no icon. A second call changes
    /// nothing; after [`HarnessRegistry::shutdown`] nothing is read.
    pub fn load_icons(&self) {
        if self.shut_down.load(Ordering::SeqCst) {
            return;
        }
        for plugin in &self.plugins {
            let Some(manifest) = &plugin.manifest else {
                continue;
            };
            let mut by_file: BTreeMap<&str, Option<Arc<str>>> = BTreeMap::new();
            let mut icons = BTreeMap::new();
            for harness in &manifest.agent_harnesses {
                let Some(icon) = harness.display.as_ref().and_then(|d| d.icon.as_deref()) else {
                    continue;
                };
                let uri = by_file.entry(icon).or_insert_with(|| {
                    read_icon(&plugin.folder, icon)
                        .map(Arc::from)
                        .map_err(|why| tracing::warn!(plugin = %manifest.id, harness = %harness.id, "plugin icon skipped: {why}"))
                        .ok()
                });
                if let Some(uri) = uri {
                    icons.insert(harness.id.clone(), uri.clone());
                }
            }
            let _ = plugin.icons.set(icons);
        }
    }

    /// Compiles and starts every plugin still `Loading`, then asks each for its overrides — as many plugins at a time as
    /// the machine has cores ([`HarnessRegistry::load_modules_pooled`]). Blocks until all are `Ready` or `Error` — run it
    /// off the start-up path. After [`HarnessRegistry::shutdown`] no module is compiled or started; such a plugin is
    /// `Error`.
    pub fn load_modules(&self, engine: &HostEngine) {
        let cores = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
        self.load_modules_pooled(engine, cores);
    }

    /// [`HarnessRegistry::load_modules`] with at most `pool` loads at a time (at least one). Each plugin turns `Ready` or
    /// `Error` on its own, so a slow or stuck load holds no other while a worker is free (`pool` stuck loads hold the rest).
    /// Workers claim plugins in registry order, though the loads may begin in another order; the registry order stays the
    /// scan's admission order whatever order they finish in. The calling thread is one of the workers; the
    /// others are scoped threads, all joined before this returns.
    pub fn load_modules_pooled(&self, engine: &HostEngine, pool: usize) {
        let pending: Vec<(&Plugin, &Manifest)> = self
            .plugins
            .iter()
            .filter(|plugin| plugin.shared.state() == PluginState::Loading)
            .filter_map(|plugin| Some((plugin, plugin.manifest.as_ref()?)))
            .collect();
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some((plugin, manifest)) = pending.get(next.fetch_add(1, Ordering::SeqCst)) {
                self.load_and_mark(engine, plugin, manifest);
            }
        };
        std::thread::scope(|scope| {
            for n in 1..pool.clamp(1, pending.len().max(1)) {
                let spawned = std::thread::Builder::new()
                    .name(format!("plugin-load-{n}"))
                    .spawn_scoped(scope, work);
                if let Err(e) = spawned {
                    // The workers already running, this thread included, take the rest.
                    tracing::warn!("plugin load worker not started: {e}");
                    break;
                }
            }
            work();
        });
    }

    /// Loads one plugin; on failure stops it and marks it `Error` (`load_one` marks it `Ready`).
    fn load_and_mark(&self, engine: &HostEngine, plugin: &Plugin, manifest: &Manifest) {
        let outcome = if self.shut_down.load(Ordering::SeqCst) {
            Err(SHUT_DOWN_BEFORE_LOAD.to_owned())
        } else {
            self.load_one(engine, plugin, manifest)
        };
        match outcome {
            Ok(()) => tracing::info!(plugin = %manifest.id, "plugin ready"),
            Err(why) => {
                tracing::warn!(plugin = %manifest.id, folder = %plugin.folder.display(), "plugin load error: {why}");
                plugin.shared.stop();
                plugin.shared.set_state(PluginState::Error(why));
            }
        }
    }

    fn load_one(
        &self,
        engine: &HostEngine,
        plugin: &Plugin,
        manifest: &Manifest,
    ) -> Result<(), String> {
        #[cfg(feature = "test-support")]
        if let Some(hold) = self.load_hold.get() {
            hold(&manifest.id);
        }
        let wasm = manifest.wasm.as_deref().ok_or("no wasm")?;
        let bytes = manifest::read_plugin_file(&plugin.folder, wasm, MAX_WASM_BYTES)?;
        runtime::check_api_version(&bytes, &manifest.api)?;
        // Checked again here: the read above may have outlasted a shutdown, and the imports start the plugin's log and
        //   file helper threads.
        if self.shut_down.load(Ordering::SeqCst) {
            return Err(SHUT_DOWN_BEFORE_LOAD.to_owned());
        }
        let imports = PluginImports::new(
            &manifest.id,
            &plugin.folder,
            self.data_root_final.clone(),
            self.bearers.clone(),
        );
        #[cfg(feature = "test-support")]
        if let Some(delay) = self.file_import_delay.get() {
            imports.delay_file_imports(*delay);
        }
        runtime::start(engine, &plugin.shared, &bytes, imports)?;
        let deadline = Instant::now() + runtime::CALL_CAP + Duration::from_secs(1);
        let pairs = plugin
            .shared
            .call_while_loading(deadline, |harness, store| harness.call_overrides(store))
            .map_err(|e| match e {
                CallError::Trap { message, .. } => format!("overrides() trapped: {message}"),
                other => format!("overrides(): {other}"),
            })?;
        let pairs: BTreeSet<(String, String)> = pairs.into_iter().collect();
        let _ = plugin.shared.overrides.set(pairs);
        plugin.shared.set_state(PluginState::Ready);
        Ok(())
    }

    /// Hands every harness and every plugin's imports the daemon's live bearer tokens to check guest-bound strings against
    ///   (secret rule, ADR-0438 decision 4). Until it is set the adapter refuses every guest call it checks and the imports
    ///   withhold every value and log message — so it belongs before [`HarnessRegistry::load_modules`], whose `overrides()`
    ///   call already runs guest code. The first call wins (`false` = one was already set).
    // ADR-0438
    pub fn set_live_bearers(&self, bearers: Arc<dyn LiveBearers>) -> bool {
        self.bearers.set(bearers)
    }

    /// Test seam: `hold(plugin_id)` runs on the load worker as each module load begins — a test blocks in it to hold that
    /// load. Set it before [`HarnessRegistry::load_modules`]; the first call wins (`false` = one was already set).
    #[cfg(feature = "test-support")]
    pub fn hold_loads(&self, hold: impl Fn(&str) + Send + Sync + 'static) -> bool {
        self.load_hold.set(Box::new(hold)).is_ok()
    }

    /// Test seam: every file import of a plugin loaded after this first waits `delay` on the plugin's file helper, like a
    /// slow disk; the wait counts as file-import time. The first call wins (`false` = one was already set).
    #[cfg(feature = "test-support")]
    pub fn delay_file_imports(&self, delay: Duration) -> bool {
        self.file_import_delay.set(delay).is_ok()
    }

    /// Marks every plugin still `Loading` as failed with `why` — for a host that cannot start the engine or the load
    /// thread at all.
    pub fn fail_loading(&self, why: &str) {
        for plugin in &self.plugins {
            if plugin.shared.state() == PluginState::Loading {
                plugin.shared.set_state(PluginState::Error(why.to_owned()));
            }
        }
    }

    /// The harness with this id — an owned handle, so no registry lock is held while the caller waits on it.
    pub fn get(&self, id: &str) -> Option<PluginHarness> {
        self.harnesses.get(id).cloned()
    }

    /// Whether the built-in plugin admitted harness `id`.
    pub fn is_builtin(&self, id: &str) -> bool {
        self.builtin_ids.contains(id)
    }

    /// Harness `id` as the agent crate's harness: a built-in harness whose manifest names a native chat path serves its chat
    /// mode there and every other answer from the plugin ([`crate::RoutedHarness`]); any other harness is the plugin
    /// harness alone. `None` = no admitted harness has this id.
    // ADR-0441
    pub fn agent_harness(&self, id: &str) -> Option<Arc<dyn AgentHarness>> {
        let plugin = self.get(id)?;
        Some(match self.legacy_chat(id) {
            Some(chat) => Arc::new(RoutedHarness::new(plugin, chat)),
            None => Arc::new(plugin),
        })
    }

    /// The modes harness `id` launches in through [`HarnessRegistry::agent_harness`]: `terminal` when its manifest has a
    /// terminal table, `chat` when it is served by a native chat path — the plugin harness itself has no chat mode yet.
    pub fn launch_modes(&self, id: &str) -> Vec<&'static str> {
        let Some(harness) = self.harnesses.get(id) else {
            return Vec::new();
        };
        let mut modes = Vec::new();
        if harness.manifest().terminal.is_some() {
            modes.push("terminal");
        }
        if self.legacy_chat(id).is_some() {
            modes.push("chat");
        }
        modes
    }

    /// The native chat path of built-in harness `id`, by the `legacy` key of its manifest's chat table.
    fn legacy_chat(&self, id: &str) -> Option<Arc<dyn AgentHarness>> {
        if !self.is_builtin(id) {
            return None;
        }
        let mechanism = self
            .harnesses
            .get(id)?
            .manifest()
            .chat
            .as_ref()?
            .legacy
            .as_deref()?;
        native::legacy_chat(mechanism)
    }

    /// The state of harness `id` once it is no longer `Loading`, or `Loading` when `until` comes first; `None` = no admitted
    /// harness has this id. Blocks the calling thread — never call it on an async task. A state change ends the wait.
    // ADR-0441
    pub fn wait_while_loading(&self, id: &str, until: Instant) -> Option<PluginState> {
        let harness = self.harnesses.get(id)?;
        self.signal
            .wait_while(until, || harness.state() == PluginState::Loading);
        Some(harness.state())
    }

    /// How many plugin state changes happened since the scan — it only grows.
    pub fn revision(&self) -> u64 {
        self.signal.revision()
    }

    /// Calls `listener` with the new revision after every plugin state change (loaded, failed, disabled), on the thread that
    /// changed it — keep it short and non-blocking. Changes on several threads can reach it out of revision order; only
    /// [`HarnessRegistry::revision`] is current. One listener per registry; `false` = one was already set.
    // ADR-0441
    pub fn on_change(&self, listener: impl Fn(u64) + Send + Sync + 'static) -> bool {
        self.signal.listen(Box::new(listener))
    }

    /// Every admitted harness, in scan order, with its plugin's state. A plugin that admitted nothing — its manifest could
    /// not be read, or it was refused (a taken or reserved id, an unsupported api) — is one diagnostic row carrying its
    /// error: under its folder name (its folder path when that name is a reserved or admitted harness id, or an earlier
    /// diagnostic row's id — see [`diagnostic_id`]), with no mode and nothing from its manifest. So a refused manifest — even one repeating the
    /// admitted plugin's ids — never shadows or repeats an admitted id, and no two rows share an id.
    // ADR-0441
    pub fn list(&self) -> Vec<HarnessRow> {
        let mut rows = Vec::new();
        let mut diagnostic_ids = BTreeSet::new();
        for plugin in &self.plugins {
            let state = plugin.shared.state();
            match &plugin.manifest {
                Some(manifest) if plugin.admitted => {
                    rows.extend(manifest.agent_harnesses.iter().map(|harness| {
                        HarnessRow {
                            id: harness.id.clone(),
                            name: harness.name.clone(),
                            plugin: manifest.id.clone(),
                            modes: harness.modes().into_iter().map(str::to_owned).collect(),
                            folder: plugin.folder.clone(),
                            state: state.clone(),
                            icon: plugin
                                .icons
                                .get()
                                .and_then(|icons| icons.get(&harness.id))
                                .cloned(),
                            admitted: true,
                            builtin: plugin.builtin,
                        }
                    }))
                }
                manifest => {
                    let free = |id: &str| {
                        !self.reserved.iter().any(|r| r == id)
                            && !self.harnesses.contains_key(id)
                            && !diagnostic_ids.contains(id)
                    };
                    let id = diagnostic_id(
                        &plugin.folder_name,
                        &plugin.folder.display().to_string(),
                        free,
                    );
                    diagnostic_ids.insert(id.clone());
                    rows.push(HarnessRow {
                        name: id.clone(),
                        id,
                        plugin: manifest
                            .as_ref()
                            .map_or_else(|| plugin.folder_name.clone(), |m| m.id.clone()),
                        modes: Vec::new(),
                        folder: plugin.folder.clone(),
                        state,
                        icon: None,
                        admitted: false,
                        builtin: plugin.builtin,
                    })
                }
            }
        }
        rows
    }

    /// The adapters the trusted admitted plugins' manifests name — plugins in scan order, each plugin's adapters in key
    /// order — each with what its plugin's lock says (ADR-0453: no install for a plugin whose code may not run).
    // ADR-0469
    pub fn runtime_demands(&self) -> &[RuntimeDemand] {
        &self.runtime().demands
    }

    /// The install folder to keep for each adapter any admitted plugin names — trusted or not, enabled or not: the
    /// SHA-256 of its current lockfile. An adapter whose lock or lockfile was not read has no entry; then
    /// [`HarnessRegistry::scan_complete`] or [`HarnessRegistry::lock_errors`] says so.
    // ADR-0469
    pub fn runtime_keep_set(&self) -> &BTreeMap<RuntimeKey, LockHash> {
        &self.runtime().keep
    }

    /// The admitted plugins whose runtime lock GC cannot rely on — missing while the manifest names an adapter, refused,
    /// not valid, or without an adapter the manifest names — and the npm pairs the validator refused
    /// ([`LockProblem::NpmRefused`], kept and not blocking GC).
    // ADR-0469
    pub fn lock_errors(&self) -> &[LockIssue] {
        &self.runtime().issues
    }

    /// Whether the install folder was known and the OS failed no step of the scan (module header) — one of the conditions
    /// [`HarnessRegistry::gc_blocker`] checks.
    // ADR-0469
    pub fn scan_complete(&self) -> bool {
        let runtime = self.runtime();
        self.listing_complete && runtime.complete
    }

    /// Why a GC of the runtime store must delete nothing now, or `None` when the plugin side allows it: the scan was
    /// incomplete ([`HarnessRegistry::scan_complete`]), a plugin was in error at the scan (an unreadable manifest or a
    /// refused plugin has no adapters to keep — a module load error later does not count: that plugin stays admitted and
    /// keeps its adapters), a lock GC cannot rely on ([`HarnessRegistry::lock_errors`] other than
    /// [`LockProblem::NpmRefused`], whose folder is kept), or no built-in plugin was admitted. The first that holds is
    /// named. The host lock is the store's own condition.
    // ADR-0469
    pub fn gc_blocker(&self) -> Option<String> {
        if !self.scan_complete() {
            return Some("the plugin scan was incomplete".to_owned());
        }
        if let Some(plugin) = self.plugins.iter().find(|plugin| !plugin.admitted) {
            return Some(format!(
                "plugin folder {} was in error at the scan",
                one_line(&plugin.folder_name)
            ));
        }
        let blocking = self
            .lock_errors()
            .iter()
            .find_map(|issue| match &issue.problem {
                LockProblem::Missing => {
                    Some(format!("plugin {} has no runtime lock", issue.plugin))
                }
                LockProblem::Invalid(why) => {
                    Some(format!("plugin {} runtime lock: {why}", issue.plugin))
                }
                LockProblem::NpmRefused(_) => None,
            });
        if blocking.is_some() {
            return blocking;
        }
        // ADR-0469: without the built-in plugin (install folder empty, partial or moved) its adapters would drop out of the
        //   keep set and their installs would be deleted.
        if !self
            .plugins
            .iter()
            .any(|plugin| plugin.builtin && plugin.admitted)
        {
            return Some("the scan admitted no built-in plugin".to_owned());
        }
        None
    }

    fn runtime(&self) -> &RuntimeScan {
        self.runtime.get_or_init(|| {
            demand::read_runtime(
                self.plugins
                    .iter()
                    .filter(|plugin| plugin.admitted)
                    .filter_map(|plugin| {
                        Some((
                            plugin.manifest.as_ref()?,
                            plugin.folder.as_path(),
                            plugin.trusted,
                        ))
                    }),
            )
        })
    }

    /// Shuts every plugin's queue: calls still queued are answered [`CallError::Stopped`] at once and never run, a call already
    /// running runs to its end within its budget, and a module load still running starts no thread. Joins nothing — each
    /// plugin thread ends by itself.
    pub fn shutdown(&self) {
        self.shut_down.store(true, Ordering::SeqCst);
        for plugin in &self.plugins {
            plugin.shared.stop();
        }
    }
}

impl Drop for HarnessRegistry {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The id of a diagnostic row (see [`HarnessRegistry::list`]): `folder_name` when `free`, else `folder_path`, else
/// `folder_path` numbered ` (2)`, ` (3)` … until free. Both are lossy text of the folder, so on Unix sibling folders whose
/// names differ only in an invalid UTF-8 byte read the same — a path is not unique by itself.
fn diagnostic_id(folder_name: &str, folder_path: &str, free: impl Fn(&str) -> bool) -> String {
    if free(folder_name) {
        return folder_name.to_owned();
    }
    if free(folder_path) {
        return folder_path.to_owned();
    }
    (2..)
        .map(|n| format!("{folder_path} ({n})"))
        .find(|id| free(id))
        .expect("finitely many ids are taken")
}

/// Whether a parsed manifest may join: a supported api, no harness id the host reserves and no id an earlier plugin holds.
fn admit(
    manifest: &Manifest,
    plugin_ids: &BTreeSet<String>,
    harnesses: &BTreeMap<String, PluginHarness>,
    origin: Origin,
    reserved: &[&str],
) -> PluginState {
    // ADR-0441: the built-in harnesses' ids are the host's.
    if let Some(harness) = manifest
        .agent_harnesses
        .iter()
        .find(|h| reserved.contains(&h.id.as_str()))
    {
        return PluginState::Error(format!(
            "harness id {:?} is taken by a built-in harness",
            harness.id
        ));
    }
    let taken_by = match origin {
        Origin::Install => "another plugin in the install folder",
        Origin::Data => "a plugin in the install folder or earlier in the data folder",
    };
    if plugin_ids.contains(&manifest.id) {
        return PluginState::Error(format!(
            "plugin id {:?} is already used by {taken_by}",
            manifest.id
        ));
    }
    if let Some(harness) = manifest
        .agent_harnesses
        .iter()
        .find(|h| harnesses.contains_key(&h.id))
    {
        return PluginState::Error(format!(
            "harness id {:?} is already used by {taken_by}",
            harness.id
        ));
    }
    if manifest.wasm.is_none() {
        return match runtime::check_supported(&manifest.api) {
            Ok(()) => PluginState::Ready,
            Err(why) => PluginState::Error(why),
        };
    }
    PluginState::Loading
}

/// Whether `folder` (a plugin folder of the install folder) is the built-in plugin's.
fn is_builtin_folder(folder: &Path) -> bool {
    folder
        .file_name()
        .is_some_and(|name| name == BUILTIN_PLUGIN_FOLDER)
}

/// Whether `a` and `b` name one folder — compared as canonical paths when both resolve, else as given.
fn same_folder(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// A step of a plugins-folder listing the OS failed.
struct ListingError {
    path: PathBuf,
    step: &'static str,
    error: std::io::Error,
}

/// The plugin folders directly under `dir` — subfolders holding a `plugin.toml`, in name order — and the errors that kept
/// the listing from being whole: `dir` could not be opened, an entry could not be read, or a candidate's `plugin.toml`
/// could not be checked. A missing `dir` has no plugins and no error; a link (as `dir` or as an entry) whose target cannot
/// be reached is an error, not "missing".
fn plugin_folders(dir: &Path) -> (Vec<PathBuf>, Vec<ListingError>) {
    use std::io::ErrorKind;
    let mut errors = Vec::new();
    let failed = |path: &Path, step, error| ListingError {
        path: path.to_owned(),
        step,
        error,
    };
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e)
            if e.kind() == ErrorKind::NotFound
                && matches!(manifest::probe_absent(dir), Ok(true)) =>
        {
            return (Vec::new(), errors)
        }
        Err(e) => {
            errors.push(failed(dir, "cannot open the plugins folder", e));
            return (Vec::new(), errors);
        }
    };
    let mut folders = Vec::new();
    for entry in entries {
        let path = match entry.and_then(|entry| {
            scan_fault::check(ScanStep::ListEntry, dir)?;
            Ok(entry.path())
        }) {
            Ok(path) => path,
            Err(e) => {
                errors.push(failed(dir, "cannot read an entry", e));
                continue;
            }
        };
        let manifest = path.join(manifest::MANIFEST_FILE);
        match scan_fault::check(ScanStep::StatManifest, &manifest)
            .and_then(|()| std::fs::metadata(&manifest))
        {
            Ok(metadata) if metadata.is_file() => folders.push(path),
            Ok(_) => {}
            // Not a plugin only when the entry is still there and reachable and is a file (Unix answers `NotADirectory`
            //   for `<file>/plugin.toml`), or a folder with nothing named `plugin.toml` — every probe by
            //   `manifest::probe_absent`'s rule.
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                match manifest::probe_absent(&path) {
                    Ok(true) => {
                        errors.push(failed(&path, "the entry is gone since the listing", e))
                    }
                    Err(probe) => errors.push(failed(&path, "cannot check the entry", probe)),
                    Ok(false) => match std::fs::metadata(&path) {
                        Err(unreachable) => {
                            errors.push(failed(&path, "cannot reach the entry", unreachable))
                        }
                        Ok(entry) if !entry.is_dir() => {}
                        Ok(_) => match manifest::probe_absent(&manifest) {
                            Ok(true) => {}
                            Ok(false) => {
                                errors.push(failed(&manifest, "cannot reach the plugin.toml", e))
                            }
                            Err(probe) => errors.push(failed(
                                &manifest,
                                "cannot check the plugin.toml",
                                probe,
                            )),
                        },
                    },
                }
            }
            Err(e) => errors.push(failed(&manifest, "cannot check the plugin.toml", e)),
        }
    }
    folders.sort();
    (folders, errors)
}

fn read_icon(folder: &Path, icon: &str) -> Result<String, String> {
    let mime = match Path::new(icon)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        _ => return Err(format!("{icon:?} is not an .svg or .png file")),
    };
    let bytes = manifest::read_plugin_file(folder, icon, MAX_ICON_BYTES)?;
    Ok(format!("data:{mime};base64,{}", base64(&bytes)))
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("engram-registry-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn plugin(dir: &Path, folder: &str, id: &str, harnesses: &[&str], extra: &str) {
        let mut text = format!("id = \"{id}\"\nversion = \"1\"\napi = \"0.1.0\"\n{extra}");
        for harness in harnesses {
            text.push_str(&format!(
                "[[agent_harnesses]]\nid = \"{harness}\"\nname = \"{harness}\"\n"
            ));
        }
        std::fs::create_dir_all(dir.join(folder)).unwrap();
        std::fs::write(dir.join(folder).join("plugin.toml"), text).unwrap();
    }

    fn folders(root: &Path) -> PluginFolders {
        PluginFolders {
            install: Some(root.join("install")),
            data: root.join("data").join("plugins"),
            data_root: root.join("data"),
        }
    }

    fn state_of(rows: &[HarnessRow], id: &str, plugin: &str) -> PluginState {
        rows.iter()
            .find(|r| r.id == id && r.plugin == plugin)
            .unwrap()
            .state
            .clone()
    }

    #[test]
    fn the_install_folder_wins_a_taken_plugin_or_harness_id() {
        let root = temp_dir("dup");
        let f = folders(&root);
        plugin(f.install.as_ref().unwrap(), "a", "alpha", &["one"], "");
        plugin(&f.data, "a-copy", "alpha", &["other"], "");
        plugin(&f.data, "b", "beta", &["one"], "");
        plugin(&f.data, "c", "gamma", &["two"], "");
        plugin(&f.data, "d", "delta", &["two"], "");
        let registry = HarnessRegistry::scan(&f, Trust::All);
        let rows = registry.list();
        assert_eq!(state_of(&rows, "one", "alpha"), PluginState::Ready);
        // A refused plugin is one diagnostic row under its folder name — never a second row of the id it lost.
        assert!(
            matches!(state_of(&rows, "a-copy", "alpha"), PluginState::Error(why) if why.contains("plugin id"))
        );
        assert!(
            matches!(state_of(&rows, "b", "beta"), PluginState::Error(why) if why.contains("harness id"))
        );
        assert_eq!(state_of(&rows, "two", "gamma"), PluginState::Ready);
        assert!(matches!(
            state_of(&rows, "d", "delta"),
            PluginState::Error(_)
        ));
        for id in ["one", "two"] {
            assert_eq!(
                rows.iter().filter(|r| r.id == id).count(),
                1,
                "{id}: {rows:?}"
            );
        }
        assert!(rows
            .iter()
            .all(|r| r.admitted == !matches!(r.id.as_str(), "a-copy" | "b" | "d")));
        assert_eq!(registry.get("one").unwrap().plugin_id(), "alpha");
        assert_eq!(registry.get("two").unwrap().plugin_id(), "gamma");
        let gamma = rows.iter().find(|r| r.plugin == "gamma").unwrap();
        assert!(gamma.folder.starts_with(&f.data), "{gamma:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn scan_lists_a_bad_manifest_under_its_folder_and_skips_folders_without_one() {
        let root = temp_dir("bad");
        let f = folders(&root);
        std::fs::create_dir_all(f.data.join("broken")).unwrap();
        std::fs::write(f.data.join("broken").join("plugin.toml"), "id = 3").unwrap();
        std::fs::create_dir_all(f.data.join("not-a-plugin")).unwrap();
        plugin(&f.data, "future", "future", &["fut"], "");
        std::fs::write(
            f.data.join("future").join("plugin.toml"),
            "id = \"future\"\nversion = \"1\"\napi = \"9.0.0\"\n[[agent_harnesses]]\nid = \"fut\"\nname = \"F\"\n",
        )
        .unwrap();
        let rows = HarnessRegistry::scan(&f, Trust::All).list();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].id, "broken");
        assert!(rows[0].modes.is_empty());
        assert!(matches!(&rows[0].state, PluginState::Error(_)));
        assert!(matches!(&rows[1].state, PluginState::Error(why) if why.contains("not supported")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Before its module is compiled a harness is `Loading`, and a call fails instead of taking a default.
    #[test]
    fn a_harness_whose_module_is_not_loaded_yet_fails_its_calls() {
        let root = temp_dir("loading");
        let f = folders(&root);
        plugin(&f.data, "w", "w", &["wh"], "wasm = \"plugin.wasm\"\n");
        let registry = HarnessRegistry::scan(&f, Trust::All);
        let harness = registry.get("wh").unwrap();
        assert_eq!(harness.state(), PluginState::Loading);
        let deadline = Instant::now() + Duration::from_secs(1);
        assert_eq!(
            harness.guest_resume_failure_kind("e".to_owned(), deadline),
            Some(Err(CallError::Loading))
        );
        // A module that cannot be read is a load error, not a hang.
        registry.load_modules(&HostEngine::new(None).unwrap());
        assert!(matches!(harness.state(), PluginState::Error(why) if why.contains("plugin.wasm")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A plugin claiming a reserved (built-in) harness id is that plugin's error, its other harnesses with it; the id
    /// stays free of any plugin harness (ADR-0441).
    #[test]
    fn a_plugin_claiming_a_reserved_id_is_an_error_and_admits_nothing() {
        let root = temp_dir("reserved");
        let f = folders(&root);
        plugin(&f.data, "a", "a", &["claude", "mine"], "");
        plugin(&f.data, "b", "b", &["other"], "");
        let registry = HarnessRegistry::scan_reserving(&f, &["claude", "codex"], Trust::All);
        let rows = registry.list();
        // One diagnostic row for the refused plugin, named by its folder — no row under the reserved id and nothing from
        //   its manifest.
        assert!(
            matches!(state_of(&rows, "a", "a"), PluginState::Error(why) if why.contains("built-in")),
            "{rows:?}"
        );
        assert!(
            rows.iter().all(|r| r.id != "claude" && r.id != "mine"),
            "{rows:?}"
        );
        let diagnostic = rows.iter().find(|r| r.id == "a").unwrap();
        assert!(diagnostic.modes.is_empty() && diagnostic.icon.is_none() && !diagnostic.admitted);
        assert_eq!(state_of(&rows, "other", "b"), PluginState::Ready);
        assert!(registry.get("claude").is_none() && registry.get("mine").is_none());
        assert!(registry.get("other").is_some());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A diagnostic row never takes a reserved id: a plugin folder named `claude` whose manifest cannot be read is listed
    /// under its folder path (ADR-0441).
    #[test]
    fn a_diagnostic_row_never_takes_a_reserved_id() {
        let root = temp_dir("reserved-folder");
        let f = folders(&root);
        std::fs::create_dir_all(f.data.join("claude")).unwrap();
        std::fs::write(f.data.join("claude").join("plugin.toml"), "id = 3").unwrap();
        let rows = HarnessRegistry::scan_reserving(&f, &["claude", "codex"], Trust::All).list();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].id, f.data.join("claude").display().to_string());
        assert!(matches!(&rows[0].state, PluginState::Error(_)));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A refused copy of an admitted plugin — another folder, the same plugin id and harness id — is one diagnostic row,
    /// never a second row of the admitted harness (ADR-0441).
    #[test]
    fn a_refused_copy_of_an_admitted_plugin_is_not_listed_as_admitted() {
        let root = temp_dir("same-ids");
        let f = folders(&root);
        plugin(f.install.as_ref().unwrap(), "a", "alpha", &["one"], "");
        plugin(&f.data, "a-copy", "alpha", &["one"], "");
        let rows = HarnessRegistry::scan(&f, Trust::All).list();
        assert_eq!(rows.len(), 2, "{rows:?}");
        let one: Vec<_> = rows.iter().filter(|r| r.id == "one").collect();
        assert_eq!(one.len(), 1, "{rows:?}");
        assert!(one[0].admitted && one[0].folder.starts_with(f.install.as_ref().unwrap()));
        let copy = rows.iter().find(|r| r.id == "a-copy").unwrap();
        assert!(!copy.admitted && copy.modes.is_empty(), "{copy:?}");
        assert!(matches!(&copy.state, PluginState::Error(why) if why.contains("plugin id")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Two unreadable plugin folders of one name (install and data) are two diagnostic rows with distinct ids — the second
    /// under its folder path (ADR-0441).
    #[test]
    fn unreadable_folders_of_one_name_get_distinct_diagnostic_ids() {
        let root = temp_dir("same-folder");
        let f = folders(&root);
        for dir in [f.install.clone().unwrap(), f.data.clone()] {
            std::fs::create_dir_all(dir.join("broken")).unwrap();
            std::fs::write(dir.join("broken").join("plugin.toml"), "id = 3").unwrap();
        }
        let rows = HarnessRegistry::scan(&f, Trust::All).list();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0].id, "broken");
        assert_eq!(rows[1].id, f.data.join("broken").display().to_string());
        assert!(rows
            .iter()
            .all(|r| !r.admitted && matches!(r.state, PluginState::Error(_))));
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A data folder that is the install folder (spelled differently) is scanned once: a malformed plugin in it is one
    /// diagnostic row, not two rows of one id (ADR-0441).
    #[test]
    fn a_data_folder_that_is_the_install_folder_is_scanned_once() {
        let root = temp_dir("same-root");
        let install = root.join("plugins");
        std::fs::create_dir_all(install.join("claude")).unwrap();
        std::fs::create_dir_all(root.join("x")).unwrap();
        std::fs::write(install.join("claude").join("plugin.toml"), "id = 3").unwrap();
        let f = PluginFolders {
            install: Some(install.clone()),
            data: root.join("x").join("..").join("plugins"),
            data_root: root.clone(),
        };
        let rows = HarnessRegistry::scan_reserving(&f, &["claude"], Trust::All).list();
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].id, install.join("claude").display().to_string());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The loading wait ends at the deadline with `Loading`, or earlier at the state change, which also bumps the revision
    /// and reaches the listener (ADR-0441).
    #[test]
    fn the_loading_wait_ends_at_the_deadline_or_at_the_state_change() {
        let root = temp_dir("wait");
        let f = folders(&root);
        plugin(&f.data, "w", "w", &["wh"], "wasm = \"plugin.wasm\"\n");
        let registry = Arc::new(HarnessRegistry::scan(&f, Trust::All));
        assert_eq!(registry.wait_while_loading("nope", Instant::now()), None);

        let started = Instant::now();
        let state = registry.wait_while_loading("wh", started + Duration::from_millis(100));
        assert_eq!(state, Some(PluginState::Loading));
        assert!(started.elapsed() >= Duration::from_millis(100));

        let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = heard.clone();
        assert!(registry.on_change(move |revision| sink.lock().unwrap().push(revision)));
        assert!(!registry.on_change(|_| {}), "one listener per registry");
        let before = registry.revision();
        let failing = registry.clone();
        let changer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            failing.fail_loading("gave up");
        });
        let started = Instant::now();
        let state = registry.wait_while_loading("wh", started + Duration::from_secs(30));
        changer.join().unwrap();
        assert_eq!(state, Some(PluginState::Error("gave up".to_owned())));
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the change ended the wait"
        );
        assert_eq!(registry.revision(), before + 1);
        assert_eq!(*heard.lock().unwrap(), vec![before + 1]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_missing_plugin_folder_lists_nothing() {
        let root = temp_dir("none");
        assert!(HarnessRegistry::scan(&folders(&root), Trust::All)
            .list()
            .is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A plugin `p` in the data folder with one harness per (id, icon) pair.
    fn icon_plugin(f: &PluginFolders, icons: &[(&str, &str)]) -> PathBuf {
        let mut text = "id = \"p\"\nversion = \"1\"\napi = \"0.1.0\"\n".to_owned();
        for (id, icon) in icons {
            text.push_str(&format!(
                "[[agent_harnesses]]\nid = \"{id}\"\nname = \"H\"\ndisplay = {{ icon = \"{icon}\" }}\n"
            ));
        }
        let folder = f.data.join("p");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("plugin.toml"), text).unwrap();
        folder
    }

    #[test]
    fn an_icon_is_sent_as_a_data_uri() {
        let root = temp_dir("icon");
        let f = folders(&root);
        let folder = icon_plugin(&f, &[("h", "i.svg")]);
        std::fs::write(folder.join("i.svg"), "<svg/>").unwrap();
        let registry = HarnessRegistry::scan(&f, Trust::All);
        assert_eq!(registry.list()[0].icon, None, "the scan read an icon");
        registry.load_icons();
        assert_eq!(
            registry.list()[0].icon.as_deref(),
            Some("data:image/svg+xml;base64,PHN2Zy8+")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn harnesses_naming_one_icon_share_one_data_uri() {
        let root = temp_dir("icon-shared");
        let f = folders(&root);
        let folder = icon_plugin(&f, &[("a", "i.svg"), ("b", "i.svg")]);
        std::fs::write(folder.join("i.svg"), "<svg/>").unwrap();
        let registry = HarnessRegistry::scan(&f, Trust::All);
        registry.load_icons();
        let rows = registry.list();
        let (a, b) = (rows[0].icon.clone().unwrap(), rows[1].icon.clone().unwrap());
        assert!(Arc::ptr_eq(&a, &b), "{rows:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The manifest check allows `lnk/i.svg` (plain names), but the link leads out of the plugin folder: refused by where
    /// the opened handle lands, so its bytes never reach `harness.list`.
    #[test]
    fn an_icon_reached_through_a_link_out_of_the_plugin_folder_is_refused() {
        let root = temp_dir("icon-link");
        let f = folders(&root);
        let folder = icon_plugin(&f, &[("h", "lnk/i.svg"), ("g", "own.svg")]);
        std::fs::write(folder.join("own.svg"), "<svg/>").unwrap();
        let outside = root.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("i.svg"), "<svg secret/>").unwrap();
        engram_dashboard_platform::fs::link_dir(&outside, &folder.join("lnk")).unwrap();
        assert!(
            manifest::read_plugin_file(&folder, "lnk/i.svg", MAX_ICON_BYTES)
                .unwrap_err()
                .to_string()
                .contains("outside the plugin folder")
        );
        let registry = HarnessRegistry::scan(&f, Trust::All);
        registry.load_icons();
        let rows = registry.list();
        assert_eq!(rows[0].icon, None, "{rows:?}");
        assert!(rows[1].icon.is_some(), "{rows:?}");
        engram_dashboard_platform::fs::unlink_dir(&folder.join("lnk")).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_icon_over_the_size_limit_is_refused() {
        let root = temp_dir("icon-big");
        let f = folders(&root);
        let folder = icon_plugin(&f, &[("h", "big.png"), ("g", "fits.png")]);
        std::fs::write(
            folder.join("big.png"),
            vec![0u8; MAX_ICON_BYTES as usize + 1],
        )
        .unwrap();
        std::fs::write(folder.join("fits.png"), vec![0u8; MAX_ICON_BYTES as usize]).unwrap();
        assert!(
            manifest::read_plugin_file(&folder, "big.png", MAX_ICON_BYTES)
                .unwrap_err()
                .to_string()
                .contains("limit")
        );
        let registry = HarnessRegistry::scan(&f, Trust::All);
        registry.load_icons();
        let rows = registry.list();
        assert_eq!(rows[0].icon, None, "an oversized icon was sent");
        assert!(rows[1].icon.is_some(), "an icon at the limit was refused");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_named_as_a_plugin_file_is_refused() {
        let root = temp_dir("not-regular");
        let f = folders(&root);
        let folder = icon_plugin(&f, &[("h", "dir.svg")]);
        std::fs::create_dir_all(folder.join("dir.svg")).unwrap();
        assert!(
            manifest::read_plugin_file(&folder, "dir.svg", MAX_ICON_BYTES)
                .unwrap_err()
                .to_string()
                .contains("not a regular file")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn fail_loading_turns_every_pending_plugin_into_an_error_with_the_reason() {
        let root = temp_dir("fail-loading");
        let f = folders(&root);
        plugin(&f.data, "w", "w", &["wh"], "wasm = \"plugin.wasm\"\n");
        plugin(&f.data, "m", "m", &["mh"], "");
        let registry = HarnessRegistry::scan(&f, Trust::All);
        registry.fail_loading("plugin load thread not started: test");
        let rows = registry.list();
        assert_eq!(
            state_of(&rows, "wh", "w"),
            PluginState::Error("plugin load thread not started: test".to_owned())
        );
        assert_eq!(state_of(&rows, "mh", "m"), PluginState::Ready);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn icons_are_not_read_after_shutdown() {
        let root = temp_dir("icon-after-shutdown");
        let f = folders(&root);
        let folder = icon_plugin(&f, &[("h", "i.svg")]);
        std::fs::write(folder.join("i.svg"), "<svg/>").unwrap();
        let registry = HarnessRegistry::scan(&f, Trust::All);
        registry.shutdown();
        registry.load_icons();
        assert_eq!(registry.list()[0].icon, None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn modules_do_not_load_after_shutdown() {
        let root = temp_dir("after-shutdown");
        let f = folders(&root);
        plugin(&f.data, "w", "w", &["wh"], "wasm = \"plugin.wasm\"\n");
        let registry = HarnessRegistry::scan(&f, Trust::All);
        registry.shutdown();
        registry.load_modules(&HostEngine::new(None).unwrap());
        assert!(
            matches!(registry.get("wh").unwrap().state(), PluginState::Error(why) if why.contains("shut down")),
            "{:?}",
            registry.list()
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// Three sibling folders whose lossy names and paths read the same each get their own diagnostic id.
    #[test]
    fn colliding_lossy_folder_names_get_distinct_diagnostic_ids() {
        let mut taken = BTreeSet::from(["claude".to_owned()]);
        let mut ids = Vec::new();
        for (name, path) in [
            ("p\u{FFFD}", "/plugins/p\u{FFFD}"),
            ("p\u{FFFD}", "/plugins/p\u{FFFD}"),
            ("p\u{FFFD}", "/plugins/p\u{FFFD}"),
            ("claude", "/plugins/claude"),
        ] {
            let id = diagnostic_id(name, path, |id| !taken.contains(id));
            taken.insert(id.clone());
            ids.push(id);
        }
        assert_eq!(
            ids,
            [
                "p\u{FFFD}",
                "/plugins/p\u{FFFD}",
                "/plugins/p\u{FFFD} (2)",
                "/plugins/claude"
            ]
        );
    }

    #[test]
    fn base64_pads_like_the_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
    }
}

//! The data folder — finding the root and which rule found it ([`default_data_root`]) · the write check that creates
//! the folder · the install location · the daemon's layout ([`DataLayout`], which also computes the library root
//! setting's default place from that rule).
//!
//! ★The root rule and the places of `daemon.json` · `logs\` are defined here★ — the shell does not depend on the daemon crate in production, so it keeps its own copy of those three, and tests tie that the two copies give the same paths (ADR-0271 decision 4 · ADR-0282 decision 3). Change the rule and the shell copy together, or the shell looks for `daemon.json` in a folder the daemon does not use.
//!
//! ★The OS split lives only in [`default_data_root`]★ — the layout is `Path::join` only (CLAUDE.md platform-neutrality rule).
//!
//! ★The names of the layout are a disk contract★ — renaming leaves existing folders' data unread, and no code moves it (ADR-0264 — old data is discarded).
// ADR-0271
// ADR-0264

use std::path::{Path, PathBuf};

use crate::portfile::DAEMON_FILE;
use engram_dashboard_base::writable::{probe_write_in, retry_if_vanished};

// ★ENGRAM_DATA_DIR override (test isolation escape hatch — not a deployment knob)★:
//   - The only use = data isolation for integration tests: the real-process test (`tests/ws_e2e.rs`) sends the daemon to a temp directory instead of polluting the production `<repo>/.engram-dev` with daemon.json and the profile file.
//   - Not a deployment customization knob — the deployed data location is fixed under the executable folder (ADR-0134). Do not use it as "a way for the user to change the data folder".
//   - ★Since ADR-0134★ the data folder is the single-instance scope, so splitting this env splits the instance too.
//   - It takes effect only on a daemon launched inheriting the parent environment — a WMI-launched daemon does not inherit it (the launching shell documents that limit).
const DATA_DIR_ENV: &str = "ENGRAM_DATA_DIR";

// ADR-0029: used only in the debug branch (walk-up `.engram-dev`) and its unit tests — dead_code in a release non-test build.
// ADR-0264
#[cfg_attr(not(debug_assertions), allow(dead_code))]
const LOCAL_DATA_DIR: &str = ".engram-dev";

/// ADR-0134 decision 2: release data gathers in one folder under the executable folder — scattered next to the exe it would mix with distribution files and be wiped when a new version's archive is extracted over it.
///
/// ★Do not add the `engram-` prefix (do not revive it)★: this folder is inside the distribution folder the user already named, so a prefix only repeats the parent name, and the sibling `prompts/` has none. That it differs from [`LOCAL_DATA_DIR`] is not a mistake — the debug one sits bare in a repo root with many folders and the leading dot hides it, so its prefix earns its keep. Do not make them symmetric (user decision).
const RELEASE_DATA_DIR: &str = "data";

const DAEMON_DIR: &str = "daemon";
/// What the program writes and reads again on the next run (roster).
const STATE_DIR: &str = "state";
/// What may be thrown away (lock + connection file · spawn attachment files holding tokens · temp folders).
const RUN_DIR: &str = "run";
/// ADR-0264 decision 2: the daemon's tuning values (preference files — deleting one returns to its defaults).
const CONFIG_DIR: &str = "config";
const LOGS_DIR: &str = "logs";
const MCP_CONFIG_DIR: &str = "mcp-config";
const USAGE_PROBE_DIR: &str = "usage-probe";
const LAUNCH_DIR: &str = "launch";
const LIBRARY_DIR: &str = "default_library";
// ADR-0439: agent harness plugin folders.
const PLUGINS_DIR: &str = "plugins";
const RUNTIME_DIR: &str = "runtime";
const CACHE_DIR: &str = "cache";
const WASM_CACHE_DIR: &str = "wasm";

/// The data folder [`default_data_root`] finds — the path only.
pub fn default_data_dir() -> PathBuf {
    default_data_root().0
}

/// Which rule found the data folder — the library root setting's default place depends on it
/// ([`DataLayout::default_library_root`]).
// ADR-0375
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataRootOrigin {
    /// `ENGRAM_DATA_DIR`, or a folder handed to [`DataLayout::new`].
    Given,
    /// The debug rule: `<repo>\.engram-dev` or its fallbacks.
    Dev,
    /// The release rule: `<exe>\data` or its fallback.
    Release,
}

/// The engram process's data folder (ADR-0024/0029) and the rule that found it.
///
/// Priority:
/// 1. `ENGRAM_DATA_DIR` (set + non-empty) → that path as is (test isolation escape hatch — not a deployment knob).
/// 2. Debug (`cfg!(debug_assertions)`): walk up from current_exe to the repo root (`.git` or `[workspace]` in `Cargo.toml`) → `<root>/.engram-dev`; no root → the exe directory, then cwd. Several builds (app · daemon) in one development place share one folder.
/// 3. Release (`not(debug_assertions)`): `data/` under the executable folder ([`release_data_dir`]). Deleting the distribution folder leaves no trace — fully portable (ADR-0134 decision 1).
///
/// Never panics: it always returns a PathBuf.
pub fn default_data_root() -> (PathBuf, DataRootOrigin) {
    if let Some(path) = data_dir_env_override() {
        return (path, DataRootOrigin::Given);
    }

    #[cfg(debug_assertions)]
    {
        // ★Why an exe-based walk-up★: the daemon is launched by WMI Win32_Process.Create and does not inherit the parent's cwd (a WmiPrvSE child), so cwd cannot be trusted. Dev build outputs are under the same repo's target/, so walking up from any exe converges on the same root.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(root) = find_workspace_root(&exe) {
                return (root.join(LOCAL_DATA_DIR), DataRootOrigin::Dev);
            }
            if let Some(dir) = exe.parent() {
                return (dir.join(LOCAL_DATA_DIR), DataRootOrigin::Dev);
            }
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        (cwd.join(LOCAL_DATA_DIR), DataRootOrigin::Dev)
    }

    #[cfg(not(debug_assertions))]
    {
        // The exe path is the only trustworthy reference under a WMI spawn — same reason as the debug walk-up.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                return (release_data_dir(dir), DataRootOrigin::Release);
            }
        }
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        (cwd.join(RELEASE_DATA_DIR), DataRootOrigin::Release)
    }
}

/// The `ENGRAM_DATA_DIR` override if active; an empty value is the same as unset.
fn data_dir_env_override() -> Option<PathBuf> {
    let val = std::env::var_os(DATA_DIR_ENV)?;
    if val.is_empty() {
        return None;
    }
    Some(PathBuf::from(val))
}

/// Release data folder = `<exe folder>/data` (ADR-0134 decisions 1·2).
///
/// ★No cfg on it (load-bearing)★: the caller's release branch is under `not(debug_assertions)` and tests always run in debug — hiding this function behind cfg would remove the means to assert the release rule.
pub fn release_data_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join(RELEASE_DATA_DIR)
}

/// The data folder cannot be written — any cause folds into this one; the one thing the user can do is "extract it somewhere writable".
///
/// ★The message holds the remedy (ADR-0134 decision 4)★: the daemon has no screen to show the user, so this wording in the startup failure log is all that remains. The shell's pre-check raises the same failure with the same wording (the shell-side error type).
#[derive(Debug, thiserror::Error)]
#[error(
    "cannot write to the data folder ({path}): {reason} — please extract to a writable location"
)]
pub struct DataDirUnwritable {
    path: String,
    reason: String,
}

/// Creates the data folder and checks it can really be written (ADR-0134 decision 4 — no fallback).
///
/// ★Only for the side that owns the folder (the daemon)★: it creates the folder. The shell's pre-check, which has not settled on using the folder, uses a self-check that does not create and rolls back (ADR-0271 decision 3).
///
/// An existence check is not enough: an unprivileged location (under `C:\Program Files` etc.) blocks the first write even if the folder exists.
pub fn ensure_data_dir_writable(dir: &Path) -> Result<(), DataDirUnwritable> {
    retry_if_vanished(|| {
        std::fs::create_dir_all(dir)?;
        probe_write_in(dir)
    })
    .map_err(|e| DataDirUnwritable {
        path: dir.display().to_string(),
        reason: e.to_string(),
    })
}

/// The **install / repo root** resolved from the exe, as an absolute path (any build mode) — the trusted base the
/// daemon joins relative install resources onto (`HelpSource::from_install_root` reads the `prompts/` help text from
/// it; [`find_builtin_dir`] resolves on the same anchor).
///
/// Resolution (same shape as the debug/release split of `default_data_dir`):
///   - walk up from the exe to the workspace root (`.git` or a `Cargo.toml` with `[workspace]`) and take it (dev:
///     `<repo>` — any exe under target/debug converges on the repo root);
///   - no root found → the exe's folder (release: the bundled exes are co-located, and so are the resources);
///   - the exe path cannot be read → `None` (the caller decides — `engram help` then reads only an absolute
///     `ENGRAM_HELP_FILE`).
/// ★Absolute★: `current_exe` returns an absolute path and the walk-up / parent keep it absolute.
pub fn find_install_root() -> Option<PathBuf> {
    install_root_of(&std::env::current_exe().ok()?)
}

fn install_root_of(exe: &Path) -> Option<PathBuf> {
    if let Some(root) = find_workspace_root(exe) {
        return Some(root);
    }
    exe.parent().map(|p| p.to_path_buf())
}

/// The distribution's built-in asset folder (`engram/…` — the asset library's `builtin_dir` value):
/// `<install root>\builtin`, on the same anchor as [`find_install_root`] — the repo root for a dev build, the exe's
/// folder for a release (the release zip puts `builtin\` beside the exes). An install resource, not data, so
/// `ENGRAM_DATA_DIR` does not move it. `None` = the exe path cannot be read; whether the folder exists is not checked
/// (the asset library stands in for what it cannot read).
// ADR-0092
// ADR-0361
// ADR-0368
// TRD S25 step-17
pub fn find_builtin_dir() -> Option<PathBuf> {
    builtin_dir_of(&std::env::current_exe().ok()?)
}

fn builtin_dir_of(exe: &Path) -> Option<PathBuf> {
    install_root_of(exe).map(|root| root.join(BUILTIN_DIR))
}

/// The install folder's agent harness plugins, where the built-in plugin lives: `<exe folder>\plugins` when it holds the
/// built-in plugin's folder (a release — `scripts/build-release.ps1` ships it beside the exes — wherever it is
/// unpacked); else `<repo>\plugins` for a dev build — an exe in a cargo output folder under `<workspace root>\target\`
/// ([`find_workspace_root`]'s walk-up, [`in_cargo_output`]); else `<exe folder>\plugins`. Unlike `builtin` and `prompts`, a release unpacked inside a checkout never walks
/// up — a copy missing its own built-in plugin has no claude or codex rather than trusting an ancestor's. `None` = the
/// exe path cannot be read; whether the chosen folder exists is not checked (a missing one holds no plugins —
/// [`holds_builtin_plugin`] lets the daemon say so).
// ADR-0436
// ADR-0439
// ADR-0453: the built-in plugin runs without asking, so only the dev layout may reach a folder outside the exe's own.
pub fn find_install_plugins_dir() -> Option<PathBuf> {
    install_plugins_dir_of(&std::env::current_exe().ok()?)
}

fn install_plugins_dir_of(exe: &Path) -> Option<PathBuf> {
    let beside = exe.parent()?.join(PLUGINS_DIR);
    if holds_builtin_plugin(&beside) {
        return Some(beside);
    }
    match find_workspace_root(exe) {
        Some(root) if in_cargo_output(exe, &root.join("target")) => Some(root.join(PLUGINS_DIR)),
        _ => Some(beside),
    }
}

/// Whether `exe` is cargo output under `target` (`<root>\target`): some folder between it and `target` holds the
/// `.cargo-lock` file cargo writes in each profile folder — the profile folder itself, or one below it (`deps\`, or
/// cargo 1.100's `build\<package>\<hash>\out\` where test binaries land). Not the `.fingerprint` folder: cargo 1.100
/// keeps fingerprints per unit under `build\` and writes none in the profile folder, so a fresh target has none. A
/// folder merely named under `target\` (a copied release) is not a dev build; a copy placed inside a profile folder
/// still reads as one.
fn in_cargo_output(exe: &Path, target: &Path) -> bool {
    exe.ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(target) && *dir != target)
        .any(|dir| dir.join(".cargo-lock").is_file())
}

/// Whether `plugins` (an install plugins folder) holds the built-in plugin's folder.
pub fn holds_builtin_plugin(plugins: &Path) -> bool {
    plugins
        .join(engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER)
        .is_dir()
}

/// The built-in folder's name under the install root — `scripts/build-release.ps1` ships a folder of this name beside
/// the exes.
// ADR-0368
const BUILTIN_DIR: &str = "builtin";

fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    let mut cur: Option<&Path> = if start.is_dir() {
        Some(start)
    } else {
        start.parent()
    };
    while let Some(dir) = cur {
        if is_workspace_root(dir) {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

fn is_workspace_root(dir: &Path) -> bool {
    if dir.join(".git").exists() {
        return true;
    }
    let cargo = dir.join("Cargo.toml");
    match std::fs::read_to_string(&cargo) {
        // Extreme cases like `[workspace]` embedded in a comment are ignored — the repo root is caught by .git too.
        Ok(s) => s.contains("[workspace]"),
        Err(_) => false,
    }
}

/// The daemon's layout of one data folder (`root`), with the rule that found it. It only computes paths and never
/// looks at the disk — the one exception is [`ensure_daemon_dirs`](Self::ensure_daemon_dirs); nothing here creates
/// the default library place.
///
/// ★Shell folders (`shell\…` · `webview\`) are not here★ — the shell holds them in its own layout (ADR-0271 decision 4).
///
/// ★File names used by only one store are not kept here★: the profile file name is owned by its store and attached inside the directory it was given — keeping it here would make that store (agent crate) know the daemon.
// ADR-0264
// ADR-0271
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataLayout {
    root: PathBuf,
    origin: DataRootOrigin,
}

impl DataLayout {
    /// A layout over a data folder given directly ([`DataRootOrigin::Given`]).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self::with_origin(root, DataRootOrigin::Given)
    }

    pub fn with_origin(root: impl Into<PathBuf>, origin: DataRootOrigin) -> Self {
        Self {
            root: root.into(),
            origin,
        }
    }

    /// The layout over [`default_data_root`] — the daemon's production entry point.
    pub fn resolve() -> Self {
        let (root, origin) = default_data_root();
        Self::with_origin(root, origin)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn origin(&self) -> DataRootOrigin {
        self.origin
    }

    /// The library root setting's default place (the asset library's `default_root`), the folder `default_library`:
    /// beside the data folder for the release rule (`<dist>\default_library`), inside it otherwise. Decided by the rule
    /// that found the folder, never by its name.
    // ADR-0312
    // ADR-0375
    pub fn default_library_root(&self) -> PathBuf {
        let place = match (self.origin, self.root.parent()) {
            (DataRootOrigin::Release, Some(dist)) => dist.join(LIBRARY_DIR),
            _ => self.root.join(LIBRARY_DIR),
        };
        // A relative data folder (a relative `ENGRAM_DATA_DIR`) is made absolute against the working folder, so a
        //   mount at the default place compares equal and the first start never publishes a relative folder.
        std::path::absolute(&place).unwrap_or(place)
    }

    pub fn daemon_state_dir(&self) -> PathBuf {
        self.root.join(DAEMON_DIR).join(STATE_DIR)
    }

    pub fn daemon_run_dir(&self) -> PathBuf {
        self.root.join(DAEMON_DIR).join(RUN_DIR)
    }

    /// The daemon's preference files (`daemon\config\`), such as the runtime store's `runtime.toml`. Not created here: a
    /// missing folder means every default.
    // ADR-0264
    // ADR-0469
    pub fn daemon_config_dir(&self) -> PathBuf {
        self.root.join(DAEMON_DIR).join(CONFIG_DIR)
    }

    /// The daemon's lock and connection file (ADR-0135) — the record clients read is published only here. The shell and `scripts/engram.mjs` know the same place separately.
    ///   Batch scripts hardcode the `daemon\run\daemon.json` layout too: `scripts/rebuild-run-debug.bat` (`.engram-dev\…`) and
    ///   `scripts/rebuild-run-release.bat` (`target\release\data\…`).
    pub fn daemon_file(&self) -> PathBuf {
        self.daemon_run_dir().join(DAEMON_FILE)
    }

    pub fn mcp_config_dir(&self) -> PathBuf {
        self.daemon_run_dir().join(MCP_CONFIG_DIR)
    }

    pub fn usage_probe_dir(&self) -> PathBuf {
        self.daemon_run_dir().join(USAGE_PROBE_DIR)
    }

    /// The launch materials' volatile folder — one `<id>-<epoch>` folder per live agent (the asset library's
    /// `launch_root`), swept at daemon boot.
    pub fn launch_dir(&self) -> PathBuf {
        self.daemon_run_dir().join(LAUNCH_DIR)
    }

    /// The log folder the daemon and the shell share (separate files per process — ADR-0264 decision 2). The shell has a copy too.
    pub fn logs_dir(&self) -> PathBuf {
        self.root.join(LOGS_DIR)
    }

    /// The data folder's agent harness plugins — after the install folder's in the scan, which wins a taken id.
    // ADR-0439
    pub fn plugins_dir(&self) -> PathBuf {
        self.root.join(PLUGINS_DIR)
    }

    /// The plugin runtime store (Node and adapters, S52.4).
    // ADR-0439
    pub fn runtime_dir(&self) -> PathBuf {
        self.root.join(RUNTIME_DIR)
    }

    /// wasmtime's compiled-module cache for the plugins.
    // ADR-0439
    pub fn wasm_cache_dir(&self) -> PathBuf {
        self.root.join(CACHE_DIR).join(WASM_CACHE_DIR)
    }

    /// Creates the daemon's `state` · `run` folders (no-op if present).
    pub fn ensure_daemon_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(self.daemon_state_dir())?;
        std::fs::create_dir_all(self.daemon_run_dir())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_folders_sit_under_the_data_root_and_beside_builtin() {
        let layout = DataLayout::new("/data");
        assert_eq!(layout.plugins_dir(), Path::new("/data").join("plugins"));
        assert_eq!(layout.runtime_dir(), Path::new("/data").join("runtime"));
        assert_eq!(
            layout.daemon_config_dir(),
            Path::new("/data").join("daemon").join("config")
        );
        assert_eq!(
            layout.wasm_cache_dir(),
            Path::new("/data").join("cache").join("wasm")
        );
        let install = find_install_plugins_dir().expect("the exe path reads");
        assert_eq!(install.parent(), find_builtin_dir().unwrap().parent());
        assert!(install.ends_with("plugins"));
    }

    // ── data_dir resolver ─────────────────────────────────────────────────────────────

    /// `ENGRAM_DATA_DIR` is a process-global env, so parallel tests touching it trample each other. ★Every test in this binary that changes that env holds this one lock★ — two locks could not block each other.
    // ADR-0282
    static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn data_dir_env_override_returns_path_verbatim() {
        let _g = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let prev = std::env::var_os(DATA_DIR_ENV);
        let want = std::env::temp_dir().join("engram-override-data-dir-test");
        std::env::set_var(DATA_DIR_ENV, &want);
        let got = default_data_dir();
        // Restore before asserting so the env does not leak on an assertion failure.
        match &prev {
            Some(v) => std::env::set_var(DATA_DIR_ENV, v),
            None => std::env::remove_var(DATA_DIR_ENV),
        }
        assert_eq!(
            got, want,
            "with ENGRAM_DATA_DIR set, returns that path as is"
        );
    }

    #[test]
    fn data_dir_empty_env_falls_through_to_default() {
        // Tests are always debug builds, so they take the walk-up `.engram-dev` branch.
        let _g = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let prev = std::env::var_os(DATA_DIR_ENV);
        std::env::set_var(DATA_DIR_ENV, "");
        let got = default_data_dir();
        match &prev {
            Some(v) => std::env::set_var(DATA_DIR_ENV, v),
            None => std::env::remove_var(DATA_DIR_ENV),
        }
        assert!(
            got.ends_with(LOCAL_DATA_DIR),
            "an empty env passes through to the default branch → must end in `.engram-dev`: {got:?}"
        );
    }

    #[test]
    fn default_data_dir_debug_is_local_data_dir() {
        let _g = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let prev = std::env::var_os(DATA_DIR_ENV);
        std::env::remove_var(DATA_DIR_ENV);
        let got = default_data_dir();
        if let Some(v) = &prev {
            std::env::set_var(DATA_DIR_ENV, v);
        }
        assert!(
            got.ends_with(LOCAL_DATA_DIR),
            "debug must end in the folder-local `.engram-dev`: {got:?}"
        );
    }

    /// Tests (always debug) cannot take the `not(debug_assertions)` release branch, so the rule lives in a pure helper without cfg and is asserted here (ADR-0134).
    #[test]
    fn release_data_dir_is_exe_adjacent() {
        let exe_dir = Path::new("C:\\portable\\engram");
        assert_eq!(
            release_data_dir(exe_dir),
            exe_dir.join("data"),
            "the release data folder is data under the exe folder (no `engram-` prefix — see the constant's comment)"
        );
    }

    #[test]
    fn resolve_data_dir_honors_env_override() {
        let _g = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let prev = std::env::var_os(DATA_DIR_ENV);
        let want = std::env::temp_dir().join("engram-daemon-resolve-override-test");
        std::env::set_var(DATA_DIR_ENV, &want);
        let got = DataLayout::resolve();
        match &prev {
            Some(v) => std::env::set_var(DATA_DIR_ENV, v),
            None => std::env::remove_var(DATA_DIR_ENV),
        }
        assert_eq!(
            got.root(),
            want,
            "with ENGRAM_DATA_DIR set, it must be isolated to that path"
        );
        assert_eq!(got.origin(), DataRootOrigin::Given);
        assert_eq!(got.default_library_root(), want.join("default_library"));
    }

    /// The debug rule is the branch a test build takes with no override; its default library place is inside the
    /// data folder (`<repo>\.engram-dev\default_library`). Only computed — the real folder is never touched.
    #[test]
    fn the_debug_rule_puts_the_default_library_inside_the_data_folder() {
        let _g = ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let prev = std::env::var_os(DATA_DIR_ENV);
        std::env::remove_var(DATA_DIR_ENV);
        let got = DataLayout::resolve();
        if let Some(v) = &prev {
            std::env::set_var(DATA_DIR_ENV, v);
        }
        assert_eq!(got.origin(), DataRootOrigin::Dev);
        assert_eq!(
            got.default_library_root(),
            got.root().join("default_library")
        );
    }

    /// The default place follows the rule that found the data folder, not the folder's name: a release `data` folder
    /// puts it beside, a given or debug folder named `data` keeps it inside, and a release folder with another name
    /// still puts it beside.
    #[test]
    fn the_default_library_place_follows_the_origin_never_the_folder_name() {
        // An absolute place on every OS, so the comparisons below are not made absolute against the working folder.
        let dist = &std::env::temp_dir().join("portable").join("engram");
        let release = DataLayout::with_origin(release_data_dir(dist), DataRootOrigin::Release);
        assert_eq!(release.default_library_root(), dist.join("default_library"));
        let renamed = DataLayout::with_origin(dist.join("elsewhere"), DataRootOrigin::Release);
        assert_eq!(renamed.default_library_root(), dist.join("default_library"));
        for origin in [DataRootOrigin::Given, DataRootOrigin::Dev] {
            let named_data = DataLayout::with_origin(dist.join("data"), origin);
            assert_eq!(
                named_data.default_library_root(),
                dist.join("data").join("default_library"),
                "{origin:?}"
            );
        }
        assert_eq!(
            DataLayout::new(dist.join("data")).origin(),
            DataRootOrigin::Given
        );
    }

    /// A relative data folder (a relative `ENGRAM_DATA_DIR`) gives an absolute default place, against the working
    /// folder. Only computed.
    #[test]
    fn a_relative_data_folder_gives_an_absolute_default_library_place() {
        let got = DataLayout::new("relative-data").default_library_root();
        assert!(got.is_absolute(), "{got:?}");
        assert_eq!(
            got,
            std::env::current_dir()
                .unwrap()
                .join("relative-data")
                .join("default_library")
        );
    }

    // ── data folder writability probe (ADR-0134 decision 4) ─────────────────────────────────

    /// A unique folder for the probe only (parallel tests do not collide).
    fn fresh_probe_dir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "engram-writable-probe-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Any probe leftover in the folder (the name differs per call, so count by prefix).
    fn probe_leftovers(dir: &Path) -> usize {
        use engram_dashboard_base::writable::WRITE_PROBE_PREFIX;
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .starts_with(WRITE_PROBE_PREFIX)
                    })
                    .count()
            })
            .unwrap_or(0)
    }

    #[test]
    fn writable_probe_accepts_temp_dir_and_leaves_nothing() {
        let dir = fresh_probe_dir("ok");
        ensure_data_dir_writable(&dir).expect("under temp must be writable");
        let left = probe_leftovers(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(left, 0, "must not leave probe files behind");
    }

    #[test]
    fn writable_probe_rejects_child_of_a_file() {
        // A child path of a file cannot be created — the representative case where folder creation itself is blocked.
        let file = fresh_probe_dir("blocker");
        std::fs::create_dir_all(file.parent().unwrap()).ok();
        std::fs::write(&file, b"x").expect("create blocker file");
        let err = ensure_data_dir_writable(&file.join("child")).unwrap_err();
        let _ = std::fs::remove_file(&file);
        assert!(
            err.to_string().contains("writable location"),
            "the message must hold what the user should do: {err}"
        );
    }

    // ── find_workspace_root / is_workspace_root (temp directory tree, regardless of build mode) ──────

    fn unique_tmp(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!(
            "engram-ws-root-{tag}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn find_workspace_root_detects_git_marker_walking_up() {
        let root = unique_tmp("git");
        let deep = root.join("a").join("b").join("c");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();

        let got = find_workspace_root(&deep).expect("must find the .git marker walking up");
        // The temp directory may be a symlink (e.g. macOS /var→/private), so compare after canonicalize.
        assert_eq!(
            std::fs::canonicalize(&got).unwrap(),
            std::fs::canonicalize(&root).unwrap()
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_workspace_root_detects_cargo_workspace_marker() {
        let root = unique_tmp("cargo");
        let sub = root.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(root.join("Cargo.toml"), b"[workspace]\nmembers = [\"x\"]\n").unwrap();

        let got = find_workspace_root(&sub).expect("must find the [workspace] Cargo.toml");
        assert_eq!(
            std::fs::canonicalize(&got).unwrap(),
            std::fs::canonicalize(&root).unwrap()
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_workspace_root_none_when_no_marker() {
        let root = unique_tmp("none");
        let deep = root.join("x").join("y");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(root.join("Cargo.toml"), b"[package]\nname = \"z\"\n").unwrap();

        assert!(
            find_workspace_root(&deep).is_none(),
            "no marker → None — [package] alone is not a workspace root"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_install_root_yields_absolute_path() {
        // The concrete path depends on the environment — assert only absoluteness.
        let root = find_install_root().expect("while a test runs, current_exe exists → Some");
        assert!(
            root.is_absolute(),
            "find_install_root must be an absolute path (the cwd-distrust contract): {root:?}"
        );
    }

    #[test]
    fn a_dev_build_finds_builtin_at_the_repo_root() {
        let root = unique_tmp("builtin-dev");
        let deps = root.join("target").join("debug").join("deps");
        std::fs::create_dir_all(&deps).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();

        let got = builtin_dir_of(&deps.join("engram-dashboard-daemon.exe")).unwrap();
        assert_eq!(got, root.join("builtin"));

        let _ = std::fs::remove_dir_all(&root);
    }

    // Assumes no `.git` / `[workspace]` marker above the temp dir, as find_workspace_root_none_when_no_marker does —
    // with TEMP inside a checkout the walk-up finds that checkout and this test fails.
    #[test]
    fn a_release_finds_builtin_beside_the_exe() {
        let root = unique_tmp("builtin-release");
        std::fs::create_dir_all(&root).unwrap();

        let got = builtin_dir_of(&root.join("engram-dashboard-daemon.exe")).unwrap();
        assert_eq!(
            got,
            root.join("builtin"),
            "no marker above — the exe's folder"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    /// The release puts the built-in folder beside the exes under the name this daemon looks for
    /// (`$BuiltinDirName` in `scripts/build-release.ps1` = [`BUILTIN_DIR`]) — the direction no other test sees: the
    /// tests above pin the daemon side only, so renaming the script's folder alone stays green there, and the release
    /// daemon then finds no built-in folder and every built-in stands in (ADR-0361).
    // TRD S25 step-17
    #[test]
    fn the_release_ships_builtin_under_the_folder_name_the_daemon_reads() {
        let script = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/build-release.ps1"),
        )
        .unwrap();
        let line = script
            .lines()
            .find(|line| line.trim_start().starts_with("$BuiltinDirName "))
            .expect("`$BuiltinDirName = '...'` line");
        let names: Vec<&str> = line.split('\'').skip(1).step_by(2).collect();
        assert_eq!(names, [BUILTIN_DIR], "{line}");
    }

    /// The quoted values on the release script's `<variable> = ...` line.
    fn script_values(script: &str, variable: &str) -> Vec<String> {
        let line = script
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{variable} ")))
            .unwrap_or_else(|| panic!("`{variable} = ...` line"));
        line.split('\'')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    /// The release script copies the built-in plugin's manifest and the module that manifest names into
    /// `<release>\<PLUGINS_DIR>\<BUILTIN_PLUGIN_FOLDER>` — the folder names this daemon scans and the plugin host admits
    /// first (`$PluginsDirName`, `$BuiltinPluginName`). Renaming a folder on one side alone, or a module the script does not
    /// copy, would leave a release without its built-in harnesses. A text check of the script — the copy itself runs only
    /// in a release build.
    // ADR-0436
    #[test]
    fn the_release_script_copies_the_builtin_plugin_files_into_the_folders_the_daemon_reads() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let script = std::fs::read_to_string(root.join("scripts/build-release.ps1")).unwrap();
        let quoted = |variable: &str| script_values(&script, variable);
        assert_eq!(quoted("$PluginsDirName"), [PLUGINS_DIR]);
        let builtin = engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER;
        assert_eq!(quoted("$BuiltinPluginName"), [builtin]);
        let manifest =
            std::fs::read_to_string(root.join(PLUGINS_DIR).join(builtin).join("plugin.toml"))
                .unwrap();
        let module = manifest
            .lines()
            .find_map(|line| line.trim().strip_prefix("wasm = "))
            .expect("the built-in manifest names its module")
            .trim_matches('"');
        let files = quoted("$ExpectedPluginFiles");
        assert_eq!(files[..2], ["plugin.toml", module]);
        let squashed: String = script.split_whitespace().collect();
        for step in [
            "$ReleasePlugins=Join-Path$ReleaseDir$PluginsDirName",
            "$ReleaseBuiltinPlugin=Join-Path$ReleasePlugins$BuiltinPluginName",
            "foreach($fin$ExpectedPluginFiles){$dest=Join-Path$ReleaseBuiltinPlugin$f",
            "Copy-Item-LiteralPath(Join-Path$BuiltinPluginSrc$f)-Destination$dest}",
        ] {
            assert!(squashed.contains(step), "build-release.ps1 lacks: {step}");
        }
    }

    /// A release holds every file the runtime store needs to install built-in chat's Node.js and adapters (ADR-0469): the
    ///   script copies the host lock from the repository root to the top of the release under the name this daemon reads
    ///   (`$HostLockName` = [`HOST_LOCK_FILE`]) and the built-in plugin's files that `$ExpectedPluginFiles` lists. A layout
    ///   of exactly those files (the module aside — the scan does not read it) is scanned as the daemon scans its install
    ///   folder: every adapter the manifest names is demanded locked, with no lock issue. A file the plugin host reads that
    ///   the list leaves out fails here; in a release it failed every built-in chat spawn ("no runtime.lock.toml in this
    ///   build"). A text check of the script plus a scan of the files it names — the copy itself runs only in a release build.
    // ADR-0469
    #[test]
    fn a_layout_of_the_release_script_files_holds_every_runtime_lock_the_store_reads() {
        use engram_dashboard_agent::runtime::demand::DemandLock;
        use engram_dashboard_agent::runtime::lock::HostLock;
        use engram_dashboard_plugin_host::{HarnessRegistry, PluginFolders, Trust};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let script = std::fs::read_to_string(root.join("scripts/build-release.ps1")).unwrap();
        let quoted = |variable: &str| script_values(&script, variable);
        let host_lock = crate::runtime_wiring::HOST_LOCK_FILE;
        assert_eq!(quoted("$HostLockName"), [host_lock]);
        let squashed: String = script.split_whitespace().collect();
        for step in [
            "$HostLockSrc=Join-Path$ProjectRoot$HostLockName",
            "Copy-Item-LiteralPath$HostLockSrc-Destination$ReleaseDir",
            "$ExpectedTopFiles=@($ExpectedExes+$ExpectedDocs+$HostLockName)",
        ] {
            assert!(squashed.contains(step), "build-release.ps1 lacks: {step}");
        }

        let release = unique_tmp("release-runtime");
        let text = std::fs::read_to_string(root.join(host_lock)).unwrap();
        HostLock::parse(&text).expect("the repository's host lock parses");
        std::fs::create_dir_all(&release).unwrap();
        std::fs::write(release.join(host_lock), text).unwrap();
        let builtin = engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER;
        let source = root.join(PLUGINS_DIR).join(builtin);
        let target = release.join(PLUGINS_DIR).join(builtin);
        for file in quoted("$ExpectedPluginFiles")
            .iter()
            .filter(|f| !f.ends_with(".wasm"))
        {
            let to = target.join(file);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(source.join(file), &to)
                .unwrap_or_else(|e| panic!("{file} in the repository's built-in plugin: {e}"));
        }
        let data = release.join("data");
        let registry = HarnessRegistry::scan(
            &PluginFolders {
                install: Some(release.join(PLUGINS_DIR)),
                data: data.join(PLUGINS_DIR),
                data_root: data,
            },
            Trust::BuiltinOnly,
        );
        let demands = registry.runtime_demands().to_vec();
        let issues = registry.lock_errors().to_vec();
        let complete = registry.scan_complete();
        let _ = std::fs::remove_dir_all(&release);

        assert!(issues.is_empty(), "the layout's lock issues: {issues:?}");
        assert!(complete, "every lock and npm file of the layout was read");
        assert!(!demands.is_empty(), "the built-in manifest names adapters");
        for demand in &demands {
            assert!(
                matches!(demand.lock, DemandLock::Locked { .. }),
                "{:?}: {:?}",
                demand.key,
                demand.lock
            );
        }
    }

    /// The folder beside the exe wins whenever it holds the built-in plugin — a portable release unpacked even under a
    /// checkout's `target\`; without one only a dev build (an exe in a cargo profile folder under `<repo>\target\` — one
    /// holding `.cargo-lock` — or a folder below it, as cargo 1.100 lays a target out) walks up to the repository's
    /// plugins; a copy elsewhere under `target\` does not, and a release unpacked elsewhere in a checkout (`launch\release`
    /// of `launch\build.bat`) keeps the folder beside its exes — never the repository's copy (ADR-0453).
    // ADR-0436
    #[test]
    fn only_a_dev_build_walks_up_to_the_repository_plugins() {
        let root = unique_tmp("plugins-choice");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let builtin = engram_dashboard_plugin_host::BUILTIN_PLUGIN_FOLDER;
        std::fs::create_dir_all(root.join("plugins").join(builtin)).unwrap();
        let release = root.join("launch").join("release");
        std::fs::create_dir_all(release.join("plugins").join(builtin)).unwrap();
        let debug = root.join("target").join("debug");
        let deps = debug.join("deps");
        std::fs::create_dir_all(&deps).unwrap();
        std::fs::write(debug.join(".cargo-lock"), b"").unwrap();
        // cargo 1.100: a test binary in `build\<package>\<hash>\out\` and no `.fingerprint` in the profile folder.
        let unit_out = debug
            .join("build")
            .join("engram-dashboard-daemon")
            .join("0123456789abcdef")
            .join("out");
        std::fs::create_dir_all(&unit_out).unwrap();

        assert_eq!(
            install_plugins_dir_of(&release.join("engram-dashboard-daemon.exe")),
            Some(release.join("plugins")),
            "the release's own plugins"
        );
        assert_eq!(
            install_plugins_dir_of(&deps.join("engram-dashboard-daemon.exe")),
            Some(root.join("plugins")),
            "the dev build walks up to the repository"
        );
        assert_eq!(
            install_plugins_dir_of(&unit_out.join("engram_dashboard_daemon-0123456789abcdef.exe")),
            Some(root.join("plugins")),
            "a test binary in a cargo unit folder walks up"
        );
        assert_eq!(
            install_plugins_dir_of(&debug.join("engram-dashboard-daemon.exe")),
            Some(root.join("plugins")),
            "the dev daemon in the profile folder walks up"
        );
        let profile = root.join("target").join("release");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join(".cargo-lock"), b"").unwrap();
        assert_eq!(
            install_plugins_dir_of(&profile.join("engram-dashboard-daemon.exe")),
            Some(root.join("plugins")),
            "any cargo profile under target"
        );
        let copied = root.join("target").join("copied");
        std::fs::create_dir_all(copied.join("plugins")).unwrap();
        assert_eq!(
            install_plugins_dir_of(&copied.join("engram-dashboard-daemon.exe")),
            Some(copied.join("plugins")),
            "a copy under target without its built-in and no cargo lock does not walk up"
        );
        assert!(
            !holds_builtin_plugin(&copied.join("plugins")),
            "so the start warns"
        );
        let portable = root.join("target").join("portable");
        std::fs::create_dir_all(portable.join("plugins").join(builtin)).unwrap();
        assert_eq!(
            install_plugins_dir_of(&portable.join("engram-dashboard-daemon.exe")),
            Some(portable.join("plugins")),
            "a release under target keeps its own built-in plugin"
        );
        let bare = root.join("launch").join("renamed");
        std::fs::create_dir_all(bare.join("plugins")).unwrap();
        assert_eq!(
            install_plugins_dir_of(&bare.join("engram-dashboard-daemon.exe")),
            Some(bare.join("plugins")),
            "no built-in beside the exe: no walk-up to the repository's"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_builtin_dir_hangs_off_the_install_root() {
        let got = find_builtin_dir().expect("current_exe is readable under test");
        assert_eq!(
            Some(got),
            find_install_root().map(|root| root.join("builtin"))
        );
    }

    #[test]
    fn is_workspace_root_distinguishes_markers() {
        let base = unique_tmp("is");
        let git_dir = base.join("g");
        std::fs::create_dir_all(git_dir.join(".git")).unwrap();
        assert!(is_workspace_root(&git_dir), ".git exists → true");

        let ws_dir = base.join("w");
        std::fs::create_dir_all(&ws_dir).unwrap();
        std::fs::write(ws_dir.join("Cargo.toml"), b"[workspace]\n").unwrap();
        assert!(is_workspace_root(&ws_dir), "[workspace] → true");

        let pkg_dir = base.join("p");
        std::fs::create_dir_all(&pkg_dir).unwrap();
        std::fs::write(pkg_dir.join("Cargo.toml"), b"[package]\nname=\"q\"\n").unwrap();
        assert!(!is_workspace_root(&pkg_dir), "[package] alone → false");

        let empty_dir = base.join("e");
        std::fs::create_dir_all(&empty_dir).unwrap();
        assert!(!is_workspace_root(&empty_dir), "no marker → false");

        let _ = std::fs::remove_dir_all(&base);
    }

    // ── DataLayout (daemon-side layout) ──────────────────────────────────────────────────────

    #[test]
    fn every_path_hangs_off_the_root_in_its_component_and_kind() {
        let root = PathBuf::from("R");
        let l = DataLayout::new(&root);
        assert_eq!(l.root(), root.as_path());
        assert_eq!(l.daemon_state_dir(), root.join("daemon").join("state"));
        assert_eq!(l.daemon_run_dir(), root.join("daemon").join("run"));
        assert_eq!(
            l.daemon_file(),
            root.join("daemon").join("run").join("daemon.json")
        );
        assert_eq!(
            l.mcp_config_dir(),
            root.join("daemon").join("run").join("mcp-config")
        );
        assert_eq!(
            l.usage_probe_dir(),
            root.join("daemon").join("run").join("usage-probe")
        );
        assert_eq!(
            l.launch_dir(),
            root.join("daemon").join("run").join("launch")
        );
        assert_eq!(l.logs_dir(), root.join("logs"));
    }

    #[test]
    fn ensure_daemon_dirs_creates_state_and_run_and_is_idempotent() {
        let root = std::env::temp_dir().join(format!(
            "engram-layout-ensure-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let l = DataLayout::new(&root);
        l.ensure_daemon_dirs().expect("first creation");
        l.ensure_daemon_dirs()
            .expect("success even if it already exists");
        let made = (l.daemon_state_dir().is_dir(), l.daemon_run_dir().is_dir());
        let top: Vec<_> = std::fs::read_dir(&root)
            .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name()).collect())
            .unwrap_or_default();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(made, (true, true));
        assert_eq!(
            top,
            vec![std::ffi::OsString::from("daemon")],
            "creates only the daemon folders"
        );
    }
}

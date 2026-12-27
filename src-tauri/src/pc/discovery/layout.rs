//! Data folder — root finding (the layout below the root = [`DataLayout`]).
//! The root rule is a copy of the daemon's `data_dir` — the shell has no production dependency on the daemon crate, so it keeps its own, and a same-path test binds whether the two copies yield the same path (ADR-0271 decision 4). The canonical explanation of the rule is the daemon's; changing it changes both copies in the same change.
// ADR-0271 · ADR-0282 · ADR-0264

use std::path::{Path, PathBuf};

use crate::data_layout::DataLayout;

const DATA_DIR_ENV: &str = "ENGRAM_DATA_DIR";

// ADR-0029: used only in the debug branch (walk-up `.engram-dev`) and its unit tests — the release `default_data_dir` uses only the `data` next to the exe, so in a release non-test build it is dead_code.
// ADR-0264
#[cfg_attr(not(debug_assertions), allow(dead_code))]
const LOCAL_DATA_DIR: &str = ".engram-dev";

const RELEASE_DATA_DIR: &str = "data";

/// The data directory of the engram process — a copy of the daemon's `data_dir::default_data_dir` (priority · branch explanation is on `default_data_root` there).
pub fn default_data_dir() -> PathBuf {
    if let Some(path) = data_dir_env_override() {
        return path;
    }

    #[cfg(debug_assertions)]
    {
        // Why exe-based walk-up: the daemon is launched via WMI `Win32_Process.Create` and does not inherit the parent's cwd (a WmiPrvSE child), so cwd cannot be trusted; the exe path is reliable, and development build artifacts are under the same repo's target/, so walking up from any exe converges on the same repo root.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(root) = find_workspace_root(&exe) {
                return root.join(LOCAL_DATA_DIR);
            }
            if let Some(dir) = exe.parent() {
                return dir.join(LOCAL_DATA_DIR);
            }
        }
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(LOCAL_DATA_DIR)
    }

    #[cfg(not(debug_assertions))]
    {
        // The exe path is the only reference point that stays reliable under a WMI spawn (parent cwd not inherited) — same reason as the debug branch's walk-up.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                return release_data_dir(dir);
            }
        }
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(RELEASE_DATA_DIR)
    }
}

/// The shell-side layout of this process's data folder ([`default_data_dir`]).
pub fn resolve_data_layout() -> DataLayout {
    DataLayout::new(default_data_dir())
}

/// If the `ENGRAM_DATA_DIR` override is active, that path; an empty value is unset. Single source: more than one place asks "is the override on" (e.g. the precheck of `ensure_daemon`), and diverging decisions would look at a folder the daemon does not use.
pub(crate) fn data_dir_env_override() -> Option<PathBuf> {
    let val = std::env::var_os(DATA_DIR_ENV)?;
    if val.is_empty() {
        return None;
    }
    Some(PathBuf::from(val))
}

/// Release data folder = `<exe folder>/data` (ADR-0134 decisions 1·2). No cfg on it (load-bearing): the caller [`default_data_dir`]'s release branch is under `not(debug_assertions)` while tests always run as debug — hidden behind a cfg, nothing could assert the release rule.
pub fn release_data_dir(exe_dir: &Path) -> PathBuf {
    exe_dir.join(RELEASE_DATA_DIR)
}

// Both call only the debug branch — the same reason as `LOCAL_DATA_DIR` above (the daemon's version also calls the install location, so it lacks this attribute).
#[cfg_attr(not(debug_assertions), allow(dead_code))]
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

#[cfg_attr(not(debug_assertions), allow(dead_code))]
fn is_workspace_root(dir: &Path) -> bool {
    if dir.join(".git").exists() {
        return true;
    }
    let cargo = dir.join("Cargo.toml");
    match std::fs::read_to_string(&cargo) {
        // Extreme cases such as a `[workspace]` string embedded in a comment are ignored — the repo root is also caught by .git.
        Ok(s) => s.contains("[workspace]"),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    use engram_dashboard_daemon::data_dir as daemon;

    // ── same path as the daemon source of truth (ADR-0271 decision 4) ─────────────────────────────────────────
    // Relies on the shell → (dev) daemon edge (kept — ADR-0286); on the day it is removed, this test's place is decided again. It always runs as debug, so the release-branch body of the root rule cannot be compared (only the helper `release_data_dir` is measured), and it cannot catch a copy omitting one walk-up marker — this repository's root has both markers (the marker test exists only in the daemon).
    // ADR-0271 · ADR-0282

    /// The env name is written as a literal, not a constant — a wrong spelling in either side's constant would diverge the two copies and be caught here. `_guard` = the guard of `DATA_DIR_ENV_LOCK` — it changes the process env, so do not call it outside that lock.
    fn both_data_dirs_with_env(
        _guard: &std::sync::MutexGuard<'_, ()>,
        val: Option<&OsStr>,
    ) -> (PathBuf, PathBuf) {
        let prev = std::env::var_os("ENGRAM_DATA_DIR");
        match val {
            Some(v) => std::env::set_var("ENGRAM_DATA_DIR", v),
            None => std::env::remove_var("ENGRAM_DATA_DIR"),
        }
        let ours = default_data_dir();
        let theirs = daemon::default_data_dir();
        match &prev {
            Some(v) => std::env::set_var("ENGRAM_DATA_DIR", v),
            None => std::env::remove_var("ENGRAM_DATA_DIR"),
        }
        (ours, theirs)
    }

    #[test]
    fn the_shell_copies_resolve_the_paths_the_daemon_writes() {
        let guard = crate::pc::discovery::DATA_DIR_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tmp = std::env::temp_dir().join("engram-shell-same-path-test");

        let (unset_shell, unset_daemon) = both_data_dirs_with_env(&guard, None);
        let (empty_shell, empty_daemon) = both_data_dirs_with_env(&guard, Some(OsStr::new("")));
        let (set_shell, set_daemon) = both_data_dirs_with_env(&guard, Some(tmp.as_os_str()));

        // Precondition — the three states actually took different branches. If the environment could not be changed, nothing is measured even if the two copies are the same.
        assert!(
            unset_daemon.ends_with(".engram-dev"),
            "no env: the daemon must be the debug default folder {unset_daemon:?}"
        );
        assert!(
            empty_daemon.ends_with(".engram-dev"),
            "empty env value: must be the same as unset {empty_daemon:?}"
        );
        assert_eq!(
            set_daemon, tmp,
            "env temp path: the daemon must be that path as is"
        );

        for (label, shell_root, daemon_root) in [
            ("no env", &unset_shell, &unset_daemon),
            ("empty env value", &empty_shell, &empty_daemon),
            ("env temp path", &set_shell, &set_daemon),
        ] {
            assert_eq!(shell_root, daemon_root, "{label}: roots must be the same");
            let ours = DataLayout::new(daemon_root);
            let theirs = daemon::DataLayout::new(daemon_root);
            assert_eq!(
                ours.daemon_file(),
                theirs.daemon_file(),
                "{label}: daemon.json location must be the same"
            );
            assert_eq!(
                ours.token_file("S-1-5-21-9"),
                theirs.token_file("S-1-5-21-9"),
                "{label}: the token file location must be the same"
            );
            assert_eq!(
                ours.logs_dir(),
                theirs.logs_dir(),
                "{label}: log folders must be the same"
            );
        }

        let exe_dir = Path::new("C:\\portable\\engram");
        assert_eq!(
            release_data_dir(exe_dir),
            daemon::release_data_dir(exe_dir),
            "release data folder rules must be the same"
        );
    }
}

//! Codex's home rule — `CODEX_HOME` when set, else `~/.codex` ([`codex_home_from`]) — which the settings view and the
//! usage pickup gate read.
//!
//! ★Only codex knowledge lives here★. Codex's `held-file-thread-id` layout (the writer lock the child holds, ADR-0218
//!   decision 1) is the built-in plugin's manifest since S52.3b — the terminal mode it serves is the plugin's; the
//!   vendor-neutral observer is [`crate::mechanisms::held_file`].

use std::ffi::OsString;
use std::path::PathBuf;

const CODEX_HOME_SUBDIR: &str = ".codex";

/// The env variable that moves the whole codex state directory — confirmed by measurement; it applies **only to the process that sets it**
/// (`docs/research/codex-session-id-recovery-survey-2026-09-19.md`, `CODEX_HOME` section).
pub(super) const CODEX_HOME_ENV: &str = "CODEX_HOME";

/// The codex home: `CODEX_HOME` when set and not empty, else `~/.codex` — taking the values as arguments so it can be
/// measured without touching env, and so the settings check can apply it to an agent's own env. `None` only when
/// `user_home` is `None` and no override is set.
pub(super) fn codex_home_from(
    override_var: Option<OsString>,
    user_home: Option<PathBuf>,
) -> Option<PathBuf> {
    crate::mechanisms::dir_from(override_var, &format!("~/{CODEX_HOME_SUBDIR}"), user_home)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_home_prefers_the_env_override() {
        assert_eq!(
            codex_home_from(
                Some(OsString::from("D:/alt-codex")),
                Some(PathBuf::from("C:/Users/x"))
            ),
            Some(PathBuf::from("D:/alt-codex"))
        );
    }

    #[test]
    fn an_empty_or_absent_override_falls_back_to_the_user_home() {
        assert_eq!(
            codex_home_from(Some(OsString::new()), Some(PathBuf::from("C:/Users/x"))),
            Some(PathBuf::from("C:/Users/x").join(".codex"))
        );
        assert_eq!(
            codex_home_from(None, Some(PathBuf::from("C:/Users/x"))),
            Some(PathBuf::from("C:/Users/x").join(".codex"))
        );
    }

    #[test]
    fn no_home_means_no_lock_dir() {
        assert_eq!(codex_home_from(None, None), None);
    }
}

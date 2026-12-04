//! Codex's `held-file-thread-id` layout — the codex thread id is the name of the lock file the child holds (ADR-0218 decision 1).
//!
//! ★Only codex knowledge lives here★ — the lock directory under the codex home ([`lock_dir`]), the lock extension and the codex
//!   home rule ([`codex_home_from`]). The vendor-neutral observer (the scan, the polling loop, the plan's conditions) is
//!   [`crate::mechanisms::held_file`], which a plugin harness drives with its manifest's layout.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::backend::SessionIdSink;
pub(crate) use crate::mechanisms::held_file::spawn_capture;
use crate::mechanisms::held_file::{plan_capture_in, CapturePlan, LockLayout};

/// The folder under the codex home where the writer locks live.
///
/// ★Undocumented layout★ — if upstream changes it we silently get 0 candidates instead of an error (ADR-0218 rationale, unmeasured item
///   ③); the failure mode is 「not received」, never a false detection.
const LOCK_DIR: &str = "thread-writer-locks";

const LOCK_EXTENSION: &str = "lock";

const CODEX_HOME_SUBDIR: &str = ".codex";

/// The env variable that moves the whole codex state directory — confirmed by measurement; it applies **only to the process that sets it**
/// (`docs/research/codex-session-id-recovery-survey-2026-09-19.md`, `CODEX_HOME` section).
pub(super) const CODEX_HOME_ENV: &str = "CODEX_HOME";

/// Codex's lock layout: `<CODEX_HOME or ~/.codex>/thread-writer-locks/<thread id>.lock`.
pub(crate) fn codex_layout() -> LockLayout {
    LockLayout {
        dir_env: CODEX_HOME_ENV.to_owned(),
        dir_default: format!("~/{CODEX_HOME_SUBDIR}"),
        subdir: PathBuf::from(LOCK_DIR),
        extension: LOCK_EXTENSION.to_owned(),
    }
}

/// The lock directory as seen from **our process's** environment; `None` if the home cannot be found.
///
/// ★Does not answer for a spawn carrying its own [`CODEX_HOME_ENV`]★ (profile env) — [`plan_capture`] reads the child's env
///   first.
pub(crate) fn lock_dir() -> Option<PathBuf> {
    codex_layout().our_lock_dir()
}

#[cfg(test)]
pub(crate) fn lock_dir_under(codex_home: &std::path::Path) -> PathBuf {
    codex_home.join(LOCK_DIR)
}

/// The codex home: `CODEX_HOME` when set and not empty, else `~/.codex` — taking the values as arguments so it can be
/// measured without touching env, and so the settings check can apply it to an agent's own env. `None` only when
/// `user_home` is `None` and no override is set.
pub(super) fn codex_home_from(
    override_var: Option<OsString>,
    user_home: Option<PathBuf>,
) -> Option<PathBuf> {
    crate::mechanisms::dir_from(override_var, &format!("~/{CODEX_HOME_SUBDIR}"), user_home)
}

/// [`plan_capture_in`] with codex's layout — the conditions and the child-env rule are that function's.
// ADR-0218
pub(crate) fn plan_capture(
    child_env: &[(String, String)],
    resumes_by_argv: bool,
    child_pid: Option<u32>,
    child_start_time: Option<u64>,
    sink: Option<SessionIdSink>,
    our_lock_dir: Option<PathBuf>,
) -> Option<CapturePlan> {
    plan_capture_in(
        &codex_layout(),
        child_env,
        resumes_by_argv,
        child_pid,
        child_start_time,
        sink,
        our_lock_dir,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

    use engram_dashboard_platform::env::env_key_eq;

    const WRAPPER_PID: u32 = 4242;
    const WRAPPER_START: u64 = 134_344_468_098_866_343;

    fn recording_sink() -> (SessionIdSink, Arc<Mutex<Vec<String>>>) {
        let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let write = seen.clone();
        let sink: SessionIdSink = Arc::new(move |raw: &str| {
            write.lock().expect("sink poisoned").push(raw.to_string());
        });
        (sink, seen)
    }

    // ── Path derivation ─────────────────────────────────────────────────────────────

    #[test]
    fn the_lock_dir_hangs_off_the_codex_home() {
        assert_eq!(
            lock_dir_under(Path::new("C:/Users/x/.codex")),
            PathBuf::from("C:/Users/x/.codex").join("thread-writer-locks")
        );
    }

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

    // ── Conditions to run recovery (ADR-0218 decision 5) ────────────────────────────

    const OUR_HOME: &str = "C:/Users/x/.codex";

    fn ours() -> Option<PathBuf> {
        Some(lock_dir_under(Path::new(OUR_HOME)))
    }

    fn plan(
        env: &[(&str, &str)],
        resumes_by_argv: bool,
        pid: Option<u32>,
        start: Option<u64>,
    ) -> Option<CapturePlan> {
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        plan_capture(
            &env,
            resumes_by_argv,
            pid,
            start,
            Some(recording_sink().0),
            ours(),
        )
    }

    /// ★The plan carries the **handed-over** record verb as is★ — inventing another here would lose the incarnation guard bound at the
    ///   assembly point (`manager::session_id_sink`).
    #[test]
    fn the_plan_carries_the_sink_it_was_handed() {
        let (sink, seen) = recording_sink();
        let made = plan_capture(
            &[],
            false,
            Some(WRAPPER_PID),
            Some(WRAPPER_START),
            Some(sink),
            ours(),
        )
        .expect("fresh runs");

        (made.sink)("probe");

        assert_eq!(
            *seen.lock().expect("sink poisoned"),
            vec!["probe".to_string()],
            "the plan carries a different verb"
        );
    }

    #[test]
    fn a_fresh_incarnation_gets_a_plan() {
        let made = plan(&[], false, Some(WRAPPER_PID), Some(WRAPPER_START)).expect("fresh runs");
        assert_eq!(made.child_pid, WRAPPER_PID);
        assert_eq!(made.child_start_time, WRAPPER_START);
        assert_eq!(made.lock_dir, lock_dir_under(Path::new(OUR_HOME)));
    }

    /// ★The gate looks at 「did argv actually resume」, not 「is there a handle」★; the tell-apart case (an unloadable handle) is measured by
    ///   this folder's `tests::a_handle_we_refuse_to_resume_with_is_still_captured`.
    #[test]
    fn a_resume_incarnation_never_starts_the_loop() {
        assert!(
            plan(&[], true, Some(WRAPPER_PID), Some(WRAPPER_START)).is_none(),
            "a resume incarnation already went out carrying the id as argv — there is nothing to recover"
        );
    }

    #[test]
    fn an_unknown_pid_or_start_time_never_starts_the_loop() {
        assert!(plan(&[], false, None, Some(WRAPPER_START)).is_none());
        assert!(
            plan(&[], false, Some(WRAPPER_PID), None).is_none(),
            "without the start time, only a PID-alone comparison remains"
        );
    }

    #[test]
    fn without_a_sink_or_a_lock_dir_there_is_nothing_to_run() {
        assert!(
            plan_capture(
                &[],
                false,
                Some(WRAPPER_PID),
                Some(WRAPPER_START),
                None,
                ours()
            )
            .is_none(),
            "even if received, there is nowhere to keep it"
        );
        assert!(plan_capture(
            &[],
            false,
            Some(WRAPPER_PID),
            Some(WRAPPER_START),
            Some(recording_sink().0),
            None,
        )
        .is_none());
    }

    /// ★A profile-set `CODEX_HOME` beats ours★ — it applies only to the process that sets it, so scanning our folder never sees the
    ///   child's lock (empty-handed forever, no error).
    #[test]
    fn the_lock_dir_comes_from_the_childs_environment() {
        let made = plan(
            &[("CODEX_HOME", "D:/alt-codex")],
            false,
            Some(WRAPPER_PID),
            Some(WRAPPER_START),
        )
        .expect("fresh runs");
        assert_eq!(made.lock_dir, lock_dir_under(Path::new("D:/alt-codex")));
    }

    #[test]
    fn the_childs_env_key_follows_the_os_rule_and_last_one_wins() {
        let made = plan(
            &[
                ("CODEX_HOME", "D:/first"),
                ("CODEX_HOME", "D:/second"),
                ("codex_home", "D:/third"),
            ],
            false,
            Some(WRAPPER_PID),
            Some(WRAPPER_START),
        )
        .expect("fresh runs");
        let expected = if env_key_eq("codex_home", CODEX_HOME_ENV) {
            "D:/third"
        } else {
            "D:/second"
        };
        assert_eq!(
            made.lock_dir,
            lock_dir_under(Path::new(expected)),
            "the path pushes env in order, so what the child receives is the later of those seen as the same key"
        );
    }

    #[test]
    fn an_empty_codex_home_falls_back_to_ours() {
        let made = plan(
            &[("CODEX_HOME", "")],
            false,
            Some(WRAPPER_PID),
            Some(WRAPPER_START),
        )
        .expect("fresh runs");
        assert_eq!(made.lock_dir, lock_dir_under(Path::new(OUR_HOME)));
    }
}

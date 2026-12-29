//! Host mechanisms a harness picks by name, with the vendor knowledge only in their parameters (ADR-0438 decision 6):
//! `pid-json` ([`PidJson`] — a session file per process that names the session id), `held-file-thread-id`
//! ([`HeldFileThreadId`] — the child holds a lock file named by its thread id), `osc7501` and `title-sign`
//! ([`working_report`] — the terminal's output says whether the CLI works and, by `title-sign`, that it takes input), and
//! the control-channel env every launch with a control endpoint gets ([`inject_cli_entrance`]). The native harnesses call
//! the same code with their own constants; a plugin harness calls it with its manifest's values.
//!
//! **Best-effort**: each degrades without damage — resume falls back to the id the spawn started with, and a stop that
//! sees no work does not ask. Only a sign for "takes input" that never comes costs something: mail waits in its queue until the
//! agent's first tool call.
// ADR-0004
// ADR-0218
// ADR-0438
// ADR-0590

pub(crate) mod held_file;
// ADR-0579
pub mod working_report;

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use uuid::Uuid;

use crate::backend::SessionIdSink;
use crate::session_id::SessionId;
use crate::session_tracker::{SessionIdPoll, SessionIdSource};
use crate::types::{AgentId, ControlEndpoint};
use held_file::LockLayout;

/// The folder a mechanism reads: `env_value` when set and not empty, else `dir_default` — `~` or `~/…` under
///   `user_home`, or an absolute path. `None` = no home for a `~` default, or a relative default.
pub(crate) fn dir_from(
    env_value: Option<OsString>,
    dir_default: &str,
    user_home: Option<PathBuf>,
) -> Option<PathBuf> {
    if let Some(dir) = env_value.filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if dir_default == "~" {
        return user_home;
    }
    if let Some(rest) = dir_default
        .strip_prefix("~/")
        .or_else(|| dir_default.strip_prefix("~\\"))
    {
        return user_home.map(|home| home.join(rest));
    }
    let path = PathBuf::from(dir_default);
    path.is_absolute().then_some(path)
}

/// [`dir_from`] over this process's environment and home.
fn our_dir(dir_env: &str, dir_default: &str) -> Option<PathBuf> {
    dir_from(
        std::env::var_os(dir_env),
        dir_default,
        engram_dashboard_platform::env::home_dir(),
    )
}

/// The control-channel env of a launch with a control endpoint — the bearer token, the control URL, the CLI path and the
///   PATH entry of the CLI (canonical doc = the shared injection in [`crate::backend`]). A plugin harness adds it to the
///   final launch env after the guest answered, so the token never passes through the guest (secret rule).
// ADR-0086
// ADR-0438
pub fn inject_cli_entrance(env: &mut Vec<(String, String)>, endpoint: &ControlEndpoint) {
    crate::backend::inject_cli_entrance(env, endpoint);
}

/// Whether `relative` names a place inside a folder by plain names only — `/` or `\\` between them; no empty name, `.`,
///   `..`, `:`, trailing dot or space, and no Windows device name (`con`, `nul`, `com1` … with or without an extension).
///   The same rule on every OS, so a path a guest names stays inside its folder and usable on Windows — the files a
///   plugin guest asks the host to write (`materialize` fs-ops, probe scratch files) pass it.
// ADR-0438
pub fn plain_relative_path(relative: &str) -> bool {
    let bad_name = |name: &str| {
        name.is_empty()
            || name == "."
            || name == ".."
            || name.contains(':')
            || name.ends_with(['.', ' '])
            || is_device_name(name)
    };
    !relative.is_empty()
        && !relative.split(['/', '\\']).any(bad_name)
        && Path::new(relative)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

/// A Windows device name: the part before the first `.`, trailing spaces ignored, ASCII case-insensitive. Stricter than
///   the platform's `is_reserved_device_name` (it adds `CONIN$`, `CONOUT$`, `COM0` and `LPT0`).
fn is_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        upper.strip_prefix(prefix).is_some_and(|rest| {
            matches!(
                rest,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

// ── pid-json ───────────────────────────────────────────────────────────────────────

/// `pid-json`: the harness writes `<dir>/<subdir>/<PID>.json`, an object whose `pid` field is the writer's PID and whose
///   `field` is the current session id. `dir` = the `dir_env` variable of this process, else `dir_default` ([`dir_from`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PidJson {
    pub dir_env: String,
    pub dir_default: String,
    pub subdir: String,
    pub field: String,
}

impl PidJson {
    /// The observer of one incarnation. `None` = not an observation target: the folder cannot be named (no home), or the id
    ///   handed over is not a UUID, which no session file can name ([`parse_session_json`]).
    pub fn session_id_source(
        &self,
        agent_id: AgentId,
        child_pid: u32,
        expected_sid: SessionId,
    ) -> Option<Box<dyn SessionIdSource>> {
        let expected_sid = expected_sid.as_uuid()?;
        let dir = our_dir(&self.dir_env, &self.dir_default)?.join(&self.subdir);
        Some(Box::new(PidJsonSource::new(
            dir,
            self.field.clone(),
            agent_id,
            child_pid,
            expected_sid,
        )))
    }
}

/// Number of polls before giving up when the session file is not visible (≈ the observation window of runner period × N).
pub(crate) const MAX_RESOLVE_ATTEMPTS: u32 = 15;
/// Short retries on a file read sharing violation (while the harness is writing).
const READ_RETRIES: u32 = 3;

/// What the observer reads of one session file — an unofficial file, so both fields are optional.
#[derive(Debug)]
struct SessionFile {
    pid: Option<u32>,
    session_id: Option<SessionId>,
}

/// A JSON object with an optional `pid` (a `u32`) and an optional `field` (a UUID string, read back in its canonical form).
///   Other keys are not read whatever their type (claude's `version` and `updatedAt` included); a wrong-typed `pid` or a
///   `field` that is not a UUID makes the whole file unreadable (`None`).
/// ★The id stays a UUID★: a recorded id goes back into the harness's argv on resume, which a Windows console launch hands to
///   cmd.exe unescaped (claude's `console_command`); a UUID holds none of the characters cmd.exe interprets.
// ADR-0475 decision 9
fn parse_session_json(bytes: &[u8], field: &str) -> Option<SessionFile> {
    let Value::Object(map) = serde_json::from_slice::<Value>(bytes).ok()? else {
        return None;
    };
    let typed = |key: &str| map.get(key).filter(|value| !value.is_null()).cloned();
    Some(SessionFile {
        pid: typed("pid").map(serde_json::from_value).transpose().ok()?,
        session_id: typed(field)
            .map(serde_json::from_value::<Uuid>)
            .transpose()
            .ok()?
            .map(SessionId::from),
    })
}

fn read_session_path(path: &Path, field: &str) -> Option<SessionFile> {
    for attempt in 0..READ_RETRIES {
        match fs::read(path) {
            Ok(bytes) => return parse_session_json(&bytes, field),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(_) => {
                if attempt + 1 < READ_RETRIES {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ResolveOutcome {
    /// The session id of `<child_pid>.json` matches the value we assigned — no shim (ideal).
    DirectMatch { pid: u32 },
    /// child_pid does not match, and the scan found the sid under another PID — presumed to go through a shim.
    ScanMatch { pid: u32 },
    /// Not yet created, or untraceable.
    NotFound,
}

/// Finds the real session file's PID by the (unique) `expected` sid we assigned. On Windows a harness behind a shim
///   (`claude.cmd` → cmd → node) makes our child PID differ from the file's PID, so after `<child_pid>.json` the whole folder is
///   scanned — not a guess at the latest file: our sid is unique, so the match is deterministic.
pub(crate) fn resolve_in_dir(
    dir: &Path,
    field: &str,
    child_pid: u32,
    expected: &SessionId,
) -> ResolveOutcome {
    let direct = dir.join(format!("{child_pid}.json"));
    if let Some(sf) = read_session_path(&direct, field) {
        if sf.session_id.as_ref() == Some(expected) {
            return ResolveOutcome::DirectMatch { pid: child_pid };
        }
    }

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            if let Some(sf) = read_session_path(&path, field) {
                if sf.session_id.as_ref() == Some(expected) {
                    if let Some(pid) = sf.pid {
                        return ResolveOutcome::ScanMatch { pid };
                    }
                }
            }
        }
    }

    ResolveOutcome::NotFound
}

/// The `pid-json` observer — polling instead of a folder watch (handle loss), so a format change degrades it, never
///   breaks the session.
pub(crate) struct PidJsonSource {
    dir: PathBuf,
    field: String,
    /// Only a correlation key for diagnostic logs — not used to choose what to read.
    agent_id: AgentId,
    child_pid: u32,
    /// The sid we first assigned — the key of PID learning (scan).
    expected_sid: SessionId,
    /// The actual file PID learned through the PID shim bypass. None means not yet resolved.
    pub(crate) resolved_pid: Option<u32>,
    /// The sid last observed (initially = `expected_sid`) — a difference from it counts as a change.
    last_seen_sid: SessionId,
    attempts: u32,
}

impl PidJsonSource {
    /// `expected_sid` is a UUID because a session file names its session only by one ([`parse_session_json`]); it is kept in
    ///   the canonical form the file values are read in, so a hand-edited spelling still matches.
    pub(crate) fn new(
        dir: PathBuf,
        field: String,
        agent_id: AgentId,
        child_pid: u32,
        expected_sid: Uuid,
    ) -> Self {
        let expected_sid = SessionId::from(expected_sid);
        Self {
            dir,
            field,
            agent_id,
            child_pid,
            last_seen_sid: expected_sid.clone(),
            expected_sid,
            resolved_pid: None,
            attempts: 0,
        }
    }
}

impl SessionIdSource for PidJsonSource {
    fn poll(&mut self) -> SessionIdPoll {
        match self.resolved_pid {
            // ── PID not yet resolved: try to resolve ──
            None => {
                self.attempts += 1;
                match resolve_in_dir(&self.dir, &self.field, self.child_pid, &self.expected_sid) {
                    ResolveOutcome::DirectMatch { pid } => {
                        self.resolved_pid = Some(pid);
                        self.last_seen_sid = self.expected_sid.clone();
                        tracing::info!(agent = %self.agent_id, pid, "session_tracker: PID matched directly (no shim)");
                        SessionIdPoll::Unchanged
                    }
                    ResolveOutcome::ScanMatch { pid } => {
                        self.resolved_pid = Some(pid);
                        self.last_seen_sid = self.expected_sid.clone();
                        // Early detection of a broken assumption (H-1.1): our child PID differs from the file PID = shim.
                        tracing::warn!(
                            agent = %self.agent_id,
                            child_pid = self.child_pid,
                            resolved_pid = pid,
                            "session_tracker: PID shim detected — learning the real PID by scanning"
                        );
                        SessionIdPoll::Unchanged
                    }
                    ResolveOutcome::NotFound => {
                        if self.attempts >= MAX_RESOLVE_ATTEMPTS {
                            tracing::warn!(
                                agent = %self.agent_id,
                                child_pid = self.child_pid,
                                attempts = self.attempts,
                                "session_tracker: session file not found — tracking degraded (without damage; restore works normally)"
                            );
                            return SessionIdPoll::Degraded;
                        }
                        SessionIdPoll::Unchanged
                    }
                }
            }
            // ── PID resolved: read the current sid and detect a change ──
            Some(pid) => {
                let path = self.dir.join(format!("{pid}.json"));
                let Some(sf) = read_session_path(&path, &self.field) else {
                    return SessionIdPoll::Unchanged;
                };
                // Stale defense against PID reuse: trust only when the file's pid field equals the pid we learned.
                if sf.pid != Some(pid) {
                    return SessionIdPoll::Unchanged;
                }
                let Some(current) = sf.session_id else {
                    return SessionIdPoll::Unchanged;
                };
                if current != self.last_seen_sid {
                    // The ids are peer text: their Debug prints the length only (ADR-0475 decision 9).
                    tracing::info!(
                        agent = %self.agent_id,
                        old = ?self.last_seen_sid,
                        new = ?current,
                        "session_tracker: session id change detected (/clear etc.)"
                    );
                    self.last_seen_sid = current.clone();
                    SessionIdPoll::Changed(current)
                } else {
                    SessionIdPoll::Unchanged
                }
            }
        }
    }
}

// ── held-file-thread-id ────────────────────────────────────────────────────────────

/// `held-file-thread-id`: the child holds `<dir>/<lock folder>/<thread id>.<extension>`; the observer finds the one file a
///   process of the child's tree holds and records its name (rules: [`held_file`]). `dir` = the
///   `dir_env` variable of the **child's** env (it wins), else this process's, else `dir_default` ([`dir_from`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldFileThreadId {
    layout: LockLayout,
}

impl HeldFileThreadId {
    /// `pattern` = `<lock folder>/{sid}.<extension>` relative to `dir` (`/` between folders). `Err` = another shape.
    pub fn new(dir_env: &str, dir_default: &str, pattern: &str) -> Result<Self, String> {
        let bad = || format!("lock-file pattern {pattern:?} is not <folder>/{{sid}}.<extension>");
        let (folder, file) = pattern.rsplit_once('/').ok_or_else(bad)?;
        let extension = file.strip_prefix("{sid}.").ok_or_else(bad)?;
        let subdir = PathBuf::from(folder);
        let plain_folder = !folder.is_empty()
            && !folder.contains(['{', '}'])
            && subdir
                .components()
                .all(|part| matches!(part, Component::Normal(_)));
        let plain_extension =
            !extension.is_empty() && !extension.contains(['/', '\\', '.', '{', '}']);
        if !plain_folder || !plain_extension {
            return Err(bad());
        }
        Ok(Self {
            layout: LockLayout {
                dir_env: dir_env.to_owned(),
                dir_default: dir_default.to_owned(),
                subdir,
                extension: extension.to_owned(),
            },
        })
    }

    /// Starts the observer of a terminal child that was just spawned — on its own thread; the spawn goes on whatever it
    ///   does. Nothing starts when the spawn resumed by argv, when there is no `sink` or when the child's PID, its start
    ///   time or the folder is unknown ([`held_file::plan_capture_in`]'s conditions).
    pub fn start_capture(
        &self,
        child_env: &[(String, String)],
        resumes_by_argv: bool,
        child_pid: Option<u32>,
        sink: Option<SessionIdSink>,
    ) {
        let child_start =
            child_pid.and_then(engram_dashboard_platform::process::process_creation_time);
        if let Some(plan) = held_file::plan_capture_in(
            &self.layout,
            child_env,
            resumes_by_argv,
            child_pid,
            child_start,
            sink,
            self.layout.our_lock_dir(),
        ) {
            held_file::spawn_capture(plan);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_the_variable_then_the_default_under_home_or_absolute() {
        let home = || Some(PathBuf::from("C:/Users/x"));
        assert_eq!(
            dir_from(Some(OsString::from("D:/cfg")), "~/.h", home()),
            Some(PathBuf::from("D:/cfg"))
        );
        assert_eq!(
            dir_from(Some(OsString::new()), "~/.h", home()),
            Some(PathBuf::from("C:/Users/x").join(".h")),
            "an empty variable counts as unset"
        );
        assert_eq!(dir_from(None, "~", home()), home());
        assert_eq!(dir_from(None, "~/.h", None), None);
        assert_eq!(dir_from(None, "relative/dir", home()), None);
        let absolute = std::env::temp_dir();
        assert_eq!(
            dir_from(None, absolute.to_str().unwrap(), None),
            Some(absolute)
        );
    }

    #[test]
    fn a_session_file_reads_its_pid_and_the_named_field() {
        let sid = Uuid::new_v4();
        let json = format!(r#"{{"pid":7,"sid":"{sid}","other":[1]}}"#);
        let file = parse_session_json(json.as_bytes(), "sid").expect("parsed");
        assert_eq!(
            (file.pid, file.session_id),
            (Some(7), Some(SessionId::from(sid)))
        );
        let other = parse_session_json(json.as_bytes(), "sessionId").expect("parsed");
        assert_eq!(other.session_id, None, "another field name reads nothing");
        for bad in [r#"{"pid":"7"}"#, r#"{"sid":7}"#, "[1]", "not json"] {
            assert!(parse_session_json(bad.as_bytes(), "sid").is_none(), "{bad}");
        }
    }

    /// ★The session id of a session file is a UUID, read back canonical★ — any other string makes the file unreadable, so a
    ///   recorded id never holds a character cmd.exe interprets; a hand-edited UUID spelling reads as the drawn one.
    // ADR-0475 decision 9
    #[test]
    fn a_session_file_whose_id_is_not_a_uuid_is_unreadable() {
        for bad in [
            r#"{"pid":7,"sid":"sess-7 & calc"}"#,
            r#"{"pid":7,"sid":"%PATH%"}"#,
            r#"{"pid":7,"sid":""}"#,
        ] {
            assert!(parse_session_json(bad.as_bytes(), "sid").is_none(), "{bad}");
        }
        let sid = Uuid::new_v4();
        let upper = format!(r#"{{"pid":7,"sid":"{}"}}"#, sid.to_string().to_uppercase());
        let file = parse_session_json(upper.as_bytes(), "sid").expect("parsed");
        assert_eq!(file.session_id, Some(SessionId::from(sid)));
    }

    #[test]
    fn the_pid_json_source_reads_under_the_variable_and_subfolder_with_its_field() {
        let dir = std::env::temp_dir().join(format!("engram-pid-json-{}", Uuid::new_v4().simple()));
        let sessions = dir.join("runs");
        fs::create_dir_all(&sessions).unwrap();
        let sid = SessionId::from(Uuid::new_v4());
        fs::write(
            sessions.join("41.json"),
            format!(r#"{{"pid":41,"current":"{}"}}"#, sid.as_str()),
        )
        .unwrap();
        let env_name = format!("ENGRAM_TEST_PID_JSON_{}", Uuid::new_v4().simple());
        std::env::set_var(&env_name, &dir);
        let mechanism = PidJson {
            dir_env: env_name.clone(),
            dir_default: "~/.never".into(),
            subdir: "runs".into(),
            field: "current".into(),
        };
        let mut source = mechanism
            .session_id_source(Uuid::new_v4(), 41, sid)
            .expect("a folder");
        assert_eq!(source.poll(), SessionIdPoll::Unchanged);
        let next = SessionId::from(Uuid::new_v4());
        fs::write(
            sessions.join("41.json"),
            format!(r#"{{"pid":41,"current":"{}"}}"#, next.as_str()),
        )
        .unwrap();
        assert_eq!(source.poll(), SessionIdPoll::Changed(next));
        std::env::remove_var(&env_name);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_held_file_pattern_is_a_folder_then_the_sid_and_an_extension() {
        let made = HeldFileThreadId::new("H", "~/.h", "locks/{sid}.lock").expect("valid");
        assert_eq!(made.layout.subdir, PathBuf::from("locks"));
        assert_eq!(made.layout.extension, "lock");
        let nested = HeldFileThreadId::new("H", "~/.h", "a/b/{sid}.lk").expect("valid");
        assert_eq!(nested.layout.subdir, PathBuf::from("a/b"));
        for bad in [
            "{sid}.lock",
            "locks/{sid}",
            "locks/{sid}.",
            "locks/x{sid}.lock",
            "../locks/{sid}.lock",
            "/{sid}.lock",
            "locks/{sid}.a.b",
            "{sid}/{sid}.lock",
        ] {
            assert!(HeldFileThreadId::new("H", "~/.h", bad).is_err(), "{bad}");
        }
    }
}

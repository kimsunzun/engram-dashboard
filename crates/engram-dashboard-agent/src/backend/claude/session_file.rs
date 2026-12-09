//! Observing the claude session file — claude's use of the `pid-json` mechanism ([`crate::mechanisms`]) for the
//! [`SessionIdSource`] port (ADR-0004).
//!
//! This file owns claude's constants: the folder `<claude config dir>/sessions` and the `sessionId` field of
//! `sessions/<PID>.json`. The reading, the PID-shim scan and the polling rules are the mechanism's.
//!
//! ## Why observe
//! The sid we assign with `--session-id` at spawn **changes while the process stays the same** through `/clear` · `/resume` (measured in a
//! spike). claude writes the changed value into that file in real time, so reading it by our child PID gives the current sid
//! deterministically; missing it makes the next restore revive the old session.
//!
//! ## Grade: best-effort — do not hang correctness on this
//! An unofficial internal claude file: its format and existence may change per version. If unreadable, resuming from the first assigned
//! sid survives as is; the runner's feature toggle turns it off without a code deploy if a claude update breaks the format.
//!
//! ## PID shim bypass (H-1.1)
//! On Windows, `claude` behind a shim (`claude.cmd`→cmd→node) makes our child PID ≠ the file's PID — the mechanism scans for
//! the file holding the sid we assigned and learns the actual PID.
// ADR-0004
// ADR-0438

use std::path::PathBuf;

use crate::mechanisms::PidJsonSource;
use crate::session_id::SessionId;
use crate::session_tracker::{SessionIdPoll, SessionIdSource};
use crate::types::AgentId;

/// The field of `sessions/<pid>.json` that holds the current session id.
const SESSION_ID_FIELD: &str = "sessionId";

/// `<claude config dir>/sessions`. None if neither home nor `CLAUDE_CONFIG_DIR` can be found.
fn sessions_dir() -> Option<PathBuf> {
    Some(super::config_dir()?.join("sessions"))
}

pub(super) struct ClaudeSessionIdSource(PidJsonSource);

impl ClaudeSessionIdSource {
    /// `None` = not an observation target (no damage): the sessions directory was not found, or the id is not a UUID — claude
    ///   is handed only a UUID (`build_spec` refuses any other), so no session file names another.
    pub(super) fn new(agent_id: AgentId, child_pid: u32, expected_sid: SessionId) -> Option<Self> {
        let expected_sid = expected_sid.as_uuid()?;
        Some(Self(PidJsonSource::new(
            sessions_dir()?,
            SESSION_ID_FIELD.to_owned(),
            agent_id,
            child_pid,
            expected_sid,
        )))
    }
}

impl SessionIdSource for ClaudeSessionIdSource {
    fn poll(&mut self) -> SessionIdPoll {
        self.0.poll()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use uuid::Uuid;

    use super::*;
    use crate::mechanisms::{resolve_in_dir, ResolveOutcome, MAX_RESOLVE_ATTEMPTS};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("engram-tracker-test-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_session(dir: &Path, pid: u32, sid: &SessionId) {
        write_session_text(dir, pid, sid.as_str());
    }

    fn write_session_text(dir: &Path, pid: u32, sid: &str) {
        let json = format!(r#"{{"pid":{pid},"sessionId":"{sid}","status":"idle"}}"#);
        fs::write(dir.join(format!("{pid}.json")), json).unwrap();
    }

    fn source_in(dir: &Path, child_pid: u32, sid: SessionId) -> ClaudeSessionIdSource {
        ClaudeSessionIdSource(PidJsonSource::new(
            dir.to_path_buf(),
            SESSION_ID_FIELD.to_owned(),
            Uuid::new_v4(),
            child_pid,
            sid.as_uuid().expect("a drawn id"),
        ))
    }

    #[test]
    fn resolve_direct_match() {
        let dir = temp_dir("direct");
        let sid = SessionId::from(Uuid::new_v4());
        write_session(&dir, 1000, &sid);
        assert_eq!(
            resolve_in_dir(&dir, SESSION_ID_FIELD, 1000, &sid),
            ResolveOutcome::DirectMatch { pid: 1000 }
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_scan_match_on_pid_shim() {
        let dir = temp_dir("scan");
        let sid = SessionId::from(Uuid::new_v4());
        // Our child_pid is 2000, but the actual file exists under another PID (3000) with our sid (shim).
        write_session(&dir, 3000, &sid);
        assert_eq!(
            resolve_in_dir(&dir, SESSION_ID_FIELD, 2000, &sid),
            ResolveOutcome::ScanMatch { pid: 3000 }
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_not_found() {
        let dir = temp_dir("notfound");
        assert_eq!(
            resolve_in_dir(&dir, SESSION_ID_FIELD, 1, &SessionId::from(Uuid::new_v4())),
            ResolveOutcome::NotFound
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_detects_sid_change() {
        let dir = temp_dir("change");
        let sid1 = SessionId::from(Uuid::new_v4());
        write_session(&dir, 1000, &sid1);

        let mut source = source_in(&dir, 1000, sid1);

        // ADR-0226: if the first poll emits the baseline value (the minted id) as `Changed`, the tracker persists a 0-turn id right away
        //   and D1 leaks — do not weaken.
        assert_eq!(source.poll(), SessionIdPoll::Unchanged);
        assert_eq!(source.0.resolved_pid, Some(1000));

        // /clear simulation — replace the sessionId of the same PID's file
        let sid2 = SessionId::from(Uuid::new_v4());
        write_session(&dir, 1000, &sid2);

        assert_eq!(source.poll(), SessionIdPoll::Changed(sid2));
        assert_eq!(source.poll(), SessionIdPoll::Unchanged);
        let _ = fs::remove_dir_all(&dir);
    }

    /// ★A sessionId that is not a UUID is never recorded★ — the file reads as unreadable, so the drift observer reports no
    ///   change and nothing reaches the profile (a recorded id goes into claude's `--resume` argv on the next start).
    // ADR-0475 decision 9
    #[test]
    fn a_non_uuid_session_id_in_the_session_file_is_ignored() {
        let dir = temp_dir("non-uuid");
        let sid = SessionId::from(Uuid::new_v4());
        write_session(&dir, 1000, &sid);
        let mut source = source_in(&dir, 1000, sid);
        assert_eq!(source.poll(), SessionIdPoll::Unchanged);
        assert_eq!(source.0.resolved_pid, Some(1000));

        write_session_text(&dir, 1000, "sess & calc");
        assert_eq!(source.poll(), SessionIdPoll::Unchanged);
        let _ = fs::remove_dir_all(&dir);
    }

    /// ★A hand-edited spelling of the handed-over UUID still finds its file★ — claude writes the canonical form it was given,
    ///   and the observer compares canonical forms.
    #[test]
    fn a_hand_edited_uuid_spelling_matches_the_canonical_file() {
        let dir = temp_dir("spelling");
        let sid = Uuid::new_v4();
        write_session(&dir, 1000, &SessionId::from(sid));
        let edited = SessionId::parse(sid.to_string().to_uppercase()).unwrap();
        let mut source = source_in(&dir, 1000, edited);
        assert_eq!(source.poll(), SessionIdPoll::Unchanged);
        assert_eq!(source.0.resolved_pid, Some(1000));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn poll_degrades_after_max_attempts() {
        let dir = temp_dir("degrade");
        let mut source = source_in(&dir, 1, SessionId::from(Uuid::new_v4()));
        for _ in 0..MAX_RESOLVE_ATTEMPTS - 1 {
            assert_eq!(source.poll(), SessionIdPoll::Unchanged);
        }
        assert_eq!(
            source.poll(),
            SessionIdPoll::Degraded,
            "must give up on the MAX_RESOLVE_ATTEMPTS-th attempt"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}

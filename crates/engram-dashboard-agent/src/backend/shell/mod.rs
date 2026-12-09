//! ShellBackend — the native implementation of `Program` launches: produces the CommandSpec for arbitrary programs only.
//!
//! ★The rule this folder sets = shell knowledge lives only here (ADR-0004)★. Grounds, gates and what the gates cannot see: the
//! `backend/claude/mod.rs` header (read it with names swapped). The only surface out is the one [`crate::backend::AgentHarness`] implementation.
//!
//! tauri import 0.

use std::path::PathBuf;

use crate::backend::{AgentHarness, CallCtx, HarnessCallError};
use crate::launch::LaunchArtifacts;
use crate::profile::{AgentLaunch, SpawnMode};
use crate::session_id::SessionId;
use crate::types::{BackendCaps, CommandSpec, ControlEndpoint, ModelCaps, SessionCaps};

pub struct ShellBackend;

impl AgentHarness for ShellBackend {
    /// A shell has no conversation-session concept — both axes are false.
    fn assigns_session_id(&self, _command: &AgentLaunch) -> bool {
        false
    }

    fn can_resume_stored_session(&self, _command: &AgentLaunch) -> bool {
        false
    }

    fn supports_control_channel(&self) -> bool {
        false
    }

    fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
        // provision is never called (false above), so this value is not consumed; honestly false for contract completeness.
        // ADR-0099
        false
    }

    /// ★A shell is not a reader of mail (user decision 2026-08-17)★ — an envelope reaching a shell is **executed as a command**, not read.
    /// The body is LLM free text, so `&`·`|`·`;` would make what follows a separate command. So it is left out of the recipient list
    ///   (including `@all`) entirely — not a mitigation such as dropping submit bytes.
    fn reads_messages(&self) -> bool {
        false
    }

    fn build_spec(
        &self,
        command: &AgentLaunch,
        _mode: SpawnMode,
        _session_id: Option<SessionId>,
        _resume_session_id: Option<SessionId>,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        _control: Option<ControlEndpoint>,
        _artifacts: &LaunchArtifacts,
        _ctx: &CallCtx,
    ) -> Result<CommandSpec, HarnessCallError> {
        match command {
            AgentLaunch::Program { program, args } => Ok(CommandSpec {
                program: program.clone(),
                args: args.clone(),
                env,
                cwd,
                console_line: None,
                env_remove: Vec::new(),
            }),
            AgentLaunch::Harness { .. } => {
                unreachable!("ShellBackend handles only the Program launch. dispatch bug.")
            }
        }
    }

    /// A general-purpose shell has no session-resume concept like `--resume` → resume=false (the transport once hardcoded true for every
    /// backend, wrong for shell). cwd_env=true — a shell also runs in the cwd.
    fn capabilities(&self, _command: &AgentLaunch) -> BackendCaps {
        BackendCaps {
            session: SessionCaps {
                resume: false,
                snapshot: false,
                cwd_env: true,
            },
            model: ModelCaps {
                select: false,
                temperature: false,
                max_tokens: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(command: &AgentLaunch) -> CommandSpec {
        ShellBackend
            .build_spec(
                command,
                SpawnMode::Fresh,
                None,
                None,
                PathBuf::from("."),
                vec![],
                None,
                &LaunchArtifacts::default(),
                &CallCtx::capped(),
            )
            .expect("a native harness builds its spec")
    }

    #[test]
    fn shell_passthrough() {
        let s = spec(&AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec!["/c".into(), "echo hi".into()],
        });
        assert_eq!(s.program, "cmd.exe");
        assert_eq!(s.args, vec!["/c".to_string(), "echo hi".to_string()]);
    }

    #[test]
    fn capabilities_resume_is_false() {
        let cmd = AgentLaunch::Program {
            program: "cmd.exe".into(),
            args: vec![],
        };
        assert!(!ShellBackend.capabilities(&cmd).session.resume);
    }

    #[test]
    fn cwd_and_env_are_forwarded() {
        let cwd = PathBuf::from("C:/workspace");
        let env = vec![("BAR".to_string(), "baz".to_string())];
        let s = ShellBackend
            .build_spec(
                &AgentLaunch::Program {
                    program: "bash".into(),
                    args: vec![],
                },
                SpawnMode::Fresh,
                None,
                None,
                cwd.clone(),
                env.clone(),
                None,
                &LaunchArtifacts::default(),
                &CallCtx::capped(),
            )
            .expect("a native harness builds its spec");
        assert_eq!(s.cwd, cwd);
        assert_eq!(s.env, env);
    }
}

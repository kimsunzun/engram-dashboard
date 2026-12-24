//! The test stand-in for the built-in harness ids — a plain command-line harness for tests whose promise is manager,
//!   command, output-core, daemon or asset-library behaviour, not a harness's own launch path. Compiled only for tests
//!   (`test`, `test-support`, `test-harness`); no production port registers it. The built-in ids themselves are served
//!   by the built-in plugin (terminal over a PTY, chat over ACP — plugin-host `tests/builtin.rs` tests those paths).
//!
//! What it answers, so a test can rely on it:
//!   - It launches in a PTY in both modes (`TransportShape::Pty`, the default `open_spawn`) and its program is the id
//!     itself (behind `cmd.exe /c` on Windows, so a script shim resolves), so a test puts a fake program of that name
//!     first on `PATH`.
//!   - [`Flavour::DrawsItsId`] (id `claude`) takes the id we draw: Fresh `--session-id <id>`, Resume `--resume <id>`.
//!     [`Flavour::KeepsItsOwnId`] (id `codex`) issues its own and is resumed by argv: `resume <id>`.
//!   - Both resume a stored session, take the control channel (the CLI entrance, plus `--mcp-config <path>` when the
//!     daemon wrote a config file — only `DrawsItsId` asks for one) and read mail.
//!   - With real materials it carries the merged instructions text and whether it changed against the stored hash.
//!   - A resume fails as `NoConversationToResume` on evidence holding [`NO_CONVERSATION_MARKER`].
//!   - Turns: [`classify_turn`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use engram_dashboard_platform::shell::console_command;

use crate::backend::{inject_cli_entrance, AgentHarness, CallCtx, HarnessCallError};
use crate::failure::AgentFailureKind;
use crate::harness_lookup::{
    HarnessHandle, HarnessListState, HarnessListing, HarnessLookup, HarnessSource,
    HarnessUnavailable,
};
use crate::launch::{LaunchArtifacts, LaunchFs, LaunchKit};
use crate::profile::{fold_harness_id, AgentLaunch, SpawnMode};
use crate::session_id::SessionId;
use crate::turn::{TurnEndKind, TurnSignal};
use crate::types::{
    BackendCaps, CommandSpec, ControlEndpoint, ModelCaps, OutputEvent, QueuedInputEvent,
    SessionCaps, TurnOutcome,
};

use super::TurnClassifier;

/// Who issues the session id of a stand-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavour {
    /// We draw it and hand it over (`--session-id`); resumed with `--resume <id>`.
    DrawsItsId,
    /// The program issues its own; resumed with `resume <id>`.
    KeepsItsOwnId,
}

/// The evidence text a stand-in's failed resume leaves.
pub const NO_CONVERSATION_MARKER: &str = "no conversation found";

/// One stand-in harness.
#[derive(Debug, Clone, Copy)]
pub struct StandInHarness {
    pub id: &'static str,
    pub flavour: Flavour,
}

/// The stand-ins in built-in order: `claude` draws its id, `codex` keeps its own.
pub const STAND_INS: [StandInHarness; 2] = [
    StandInHarness {
        id: "claude",
        flavour: Flavour::DrawsItsId,
    },
    StandInHarness {
        id: "codex",
        flavour: Flavour::KeepsItsOwnId,
    },
];

static DRAWS: StandInHarness = STAND_INS[0];
static KEEPS: StandInHarness = STAND_INS[1];

/// The stand-in with this id (folded), if any.
pub fn stand_in(id: &str) -> Option<&'static StandInHarness> {
    match fold_harness_id(id).as_str() {
        "claude" => Some(&DRAWS),
        "codex" => Some(&KEEPS),
        _ => None,
    }
}

/// The harness a launch runs in a test assembly — `Program` → the program implementation; a stand-in id → its stand-in;
///   any other id → `None`.
pub fn harness_for(launch: &AgentLaunch) -> Option<&'static dyn AgentHarness> {
    match launch {
        AgentLaunch::Program { .. } => super::native::native_harness(launch),
        AgentLaunch::Harness { harness, .. } => {
            stand_in(harness).map(|h| h as &'static dyn AgentHarness)
        }
    }
}

/// Turn signals of a stand-in: text, tool calls, structured lines and a delivered queued input are progress; `MessageDone`
///   and `TurnEnd` end the turn (a failed `TurnEnd` as `Failed`); everything else is no signal.
pub fn classify_turn(event: &OutputEvent) -> Option<TurnSignal> {
    match event {
        OutputEvent::TextDelta { .. }
        | OutputEvent::ToolCall { .. }
        | OutputEvent::Structured { .. }
        | OutputEvent::QueuedInput(QueuedInputEvent::Delivered { .. }) => {
            Some(TurnSignal::Progress)
        }
        OutputEvent::MessageDone { .. } => Some(TurnSignal::Ended(TurnEndKind::Clean)),
        OutputEvent::TurnEnd { outcome, .. } => Some(TurnSignal::Ended(match outcome {
            TurnOutcome::Completed => TurnEndKind::Clean,
            TurnOutcome::Failed { .. } => TurnEndKind::Failed,
            TurnOutcome::Interrupted | TurnOutcome::Unknown => TurnEndKind::Other,
        })),
        _ => None,
    }
}

impl AgentHarness for StandInHarness {
    fn assigns_session_id(&self, _command: &AgentLaunch) -> bool {
        self.flavour == Flavour::DrawsItsId
    }

    fn can_resume_stored_session(&self, _command: &AgentLaunch) -> bool {
        true
    }

    fn supports_control_channel(&self) -> bool {
        true
    }

    fn accepts_mcp_config(&self, _command: &AgentLaunch) -> bool {
        true
    }

    fn writes_mcp_config_file(&self, _command: &AgentLaunch) -> bool {
        self.flavour == Flavour::DrawsItsId
    }

    fn materialize(
        &self,
        _command: &AgentLaunch,
        kit: &LaunchKit,
        _cwd: &Path,
        _fs: &dyn LaunchFs,
        _ctx: &CallCtx,
    ) -> Result<LaunchArtifacts, HarnessCallError> {
        let instructions_text = match (kit.plan.real, kit.instructions_file.as_deref()) {
            (true, Some(path)) => Some(std::fs::read_to_string(path).map_err(|e| {
                HarnessCallError::Refused(format!("cannot read the merged instructions file: {e}"))
            })?),
            _ => None,
        };
        let instructions_changed = instructions_text.is_some()
            && kit.instructions_hash.is_some()
            && kit.instructions_hash != kit.last_applied_instructions_hash;
        Ok(LaunchArtifacts {
            real: kit.plan.real,
            instructions_text,
            instructions_changed,
            ..LaunchArtifacts::default()
        })
    }

    fn build_spec(
        &self,
        command: &AgentLaunch,
        mode: SpawnMode,
        session_id: Option<SessionId>,
        resume_session_id: Option<SessionId>,
        cwd: PathBuf,
        mut env: Vec<(String, String)>,
        control: Option<ControlEndpoint>,
        _artifacts: &LaunchArtifacts,
        _ctx: &CallCtx,
    ) -> Result<CommandSpec, HarnessCallError> {
        let AgentLaunch::Harness { extra_args, .. } = command else {
            return Err(HarnessCallError::Refused(
                "a stand-in harness launches only its own id".to_owned(),
            ));
        };
        let mut args = Vec::new();
        match self.flavour {
            Flavour::DrawsItsId => {
                if let Some(sid) = session_id {
                    args.push(
                        match mode {
                            SpawnMode::Fresh => "--session-id",
                            SpawnMode::Resume => "--resume",
                        }
                        .to_owned(),
                    );
                    args.push(sid.as_str().to_owned());
                }
            }
            Flavour::KeepsItsOwnId => {
                if let Some(sid) = resume_session_id {
                    args.push("resume".to_owned());
                    args.push(sid.as_str().to_owned());
                }
            }
        }
        if let Some(endpoint) = &control {
            inject_cli_entrance(&mut env, endpoint);
            if let Some(path) = &endpoint.config_path {
                args.push("--mcp-config".to_owned());
                args.push(path.to_string_lossy().into_owned());
            }
        }
        args.extend(extra_args.iter().cloned());
        let (program, args) = console_command(self.id, args);
        Ok(CommandSpec {
            program,
            args,
            env,
            cwd,
            console_line: None,
            env_remove: Vec::new(),
        })
    }

    fn capabilities(&self, _command: &AgentLaunch) -> BackendCaps {
        BackendCaps {
            session: SessionCaps {
                resume: true,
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

    fn turn_classifier(&self) -> TurnClassifier {
        classify_turn
    }

    fn resume_failure_kind(
        &self,
        evidence: &str,
        _ctx: &CallCtx,
    ) -> Result<Option<AgentFailureKind>, HarnessCallError> {
        Ok(evidence
            .to_lowercase()
            .contains(NO_CONVERSATION_MARKER)
            .then_some(AgentFailureKind::NoConversationToResume))
    }
}

/// The `harness.list` rows of the stand-ins, as the daemon's registry lists the built-in ids: built-in, ready, selectable,
///   terminal and chat.
pub fn stand_in_listings() -> Vec<HarnessListing> {
    STAND_INS
        .iter()
        .map(|h| HarnessListing {
            id: h.id.to_owned(),
            name: h.id.to_owned(),
            source: HarnessSource::Builtin,
            selectable: true,
            selectable_why: None,
            modes: vec!["terminal".to_owned(), "chat".to_owned()],
            plugin: None,
            folder: None,
            state: HarnessListState::Ready,
            icon: None,
        })
        .collect()
}

/// The test port over the stand-ins — every stand-in ready, every other id unknown. Tests plug it where production plugs
///   the daemon's registry (`AgentManager::with_harnesses`, the command table, the test server).
#[derive(Debug, Clone, Copy, Default)]
pub struct StandInHarnesses;

impl HarnessLookup for StandInHarnesses {
    fn get(&self, id: &str, _ctx: &CallCtx) -> Result<HarnessHandle, HarnessUnavailable> {
        stand_in(id)
            .map(|h| HarnessHandle::new(h.id, Arc::new(*h)))
            .ok_or(HarnessUnavailable::Unknown)
    }

    fn known(&self, id: &str) -> Result<(), HarnessUnavailable> {
        stand_in(id).map(|_| ()).ok_or(HarnessUnavailable::Unknown)
    }

    fn list(&self) -> Vec<HarnessListing> {
        stand_in_listings()
    }
}

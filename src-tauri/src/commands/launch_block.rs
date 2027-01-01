//! The daemon reads the show decision of the launch-block window needs (`crate::launch_block`), and the push of what it shows.
// ADR-0283 · ADR-0460

use std::sync::Arc;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};

use crate::daemon_client::protocol_state::{self, CommandFailure};
use crate::daemon_client::DaemonClient;
use crate::launch_block::{
    Attachments, BlockView, BlockViewPush, BlockedSource, DryRun, SourceRefusal, EVT_BLOCK_VIEW,
};
use crate::light_window::PortFuture;

// ── The push of a new view ─────────────────────────────────────────────────────────────────

pub(crate) struct TauriBlockViewPush {
    pub(crate) app: AppHandle,
}

impl BlockViewPush for TauriBlockViewPush {
    fn refresh(&self, label: &str, view: &BlockView) {
        if let Err(e) = self.app.emit_to(label, EVT_BLOCK_VIEW, view) {
            tracing::warn!(label, error = %e, "block window: {EVT_BLOCK_VIEW} emit failed");
        }
    }
}

// ── Daemon reads ───────────────────────────────────────────────────────────────────────────

pub(crate) struct DaemonBlockedSource {
    pub(crate) client: Arc<DaemonClient>,
}

impl DaemonBlockedSource {
    async fn read(&self, name: &str, agent: &str) -> Result<Value, SourceRefusal> {
        let cmd = protocol_state::daemon_command(name, json!({ "target": agent }))
            .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
        daemon_answer(self.client.send_command_with_origin(cmd).await)
    }
}

/// A daemon bus read's outcome: its answer value, or its refusal with the daemon's code and args.
pub(crate) fn daemon_answer(
    reply: Result<engram_dashboard_protocol::AgentEvent, CommandFailure>,
) -> Result<Value, SourceRefusal> {
    let raw = match reply {
        Ok(engram_dashboard_protocol::AgentEvent::CommandReply { reply }) => reply,
        Ok(_) => {
            return Err(SourceRefusal::Unreadable(
                "an event that is not a command reply".to_owned(),
            ))
        }
        Err(CommandFailure::Local(why)) => return Err(SourceRefusal::Unreachable(why)),
        Err(CommandFailure::Daemon { message, .. }) => {
            return Err(SourceRefusal::Refused {
                code: "INTERNAL".to_owned(),
                message,
                args: None,
            })
        }
    };
    let reply = protocol_state::reply_from_wire(&raw)
        .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
    reply.outcome.map_err(|error| SourceRefusal::Refused {
        code: error.code().as_str().to_owned(),
        message: error.message().to_owned(),
        args: error.args().cloned(),
    })
}

// Reads only `reasons` (`agent.launchBlocks`) and `name` · `presets` (`agent.presets`); the producer is the agent crate's
//   `AgentLaunchBlocksOk` · `AgentPresetsOk` (`crates/engram-dashboard-agent/src/commands.rs`). The shell does not depend on that
//   crate (ADR-0270), so a renamed field there compiles and every answer is refused here as unreadable.
impl BlockedSource for DaemonBlockedSource {
    fn launch_blocks<'a>(
        &'a self,
        agent: &'a str,
    ) -> PortFuture<'a, Result<DryRun, SourceRefusal>> {
        Box::pin(async move {
            #[derive(serde::Deserialize)]
            struct Answer {
                reasons: Vec<Value>,
            }
            let answer: Answer =
                serde_json::from_value(self.read("agent.launchBlocks", agent).await?)
                    .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
            Ok(DryRun {
                reasons: answer.reasons,
            })
        })
    }

    fn attachments<'a>(
        &'a self,
        agent: &'a str,
    ) -> PortFuture<'a, Result<Attachments, SourceRefusal>> {
        Box::pin(async move {
            #[derive(serde::Deserialize)]
            struct Answer {
                name: String,
                presets: Vec<String>,
            }
            let answer: Answer = serde_json::from_value(self.read("agent.presets", agent).await?)
                .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
            Ok(Attachments {
                name: answer.name,
                presets: answer.presets,
            })
        })
    }
}

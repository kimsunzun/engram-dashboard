//! The manager's ACP branch — a launch whose harness reports [`TransportShape::Acp`]: its host checks and the runtime gate before
//!   anything of the launch is made, and the link the bridge opens in place of `open_spawn`. The manager does not branch on mode:
//!   the harness's transport shape decides, the harness says what to run (`chat_launch`), the bridge talks.
//! Not built yet: waiting for a runtime that is still being prepared — a launch whose adapter is not usable fails at once with
//!   the store's state.
// ADR-0004
// ADR-0475

use std::sync::Arc;

use engram_dashboard_base::time::SystemClock;

use super::AgentManager;
use crate::acp::{self, ChatLaunch, McpAttachWatch};
use crate::backend::{AgentHarness, FirstTurnSink, InputEncoder, SessionIdSink, SpawnParts};
use crate::profile::{AgentLaunch, AgentProfile};
use crate::runtime::snapshot::EntryState;
use crate::runtime::store::AdapterLaunch;
use crate::session_id::SessionId;
use crate::transport::LinkSink;
use crate::types::{AgentId, MidTurnPolicy, PtyError};

#[cfg(test)]
mod tests;

/// The attach watch of an assembly without a control plane (the daemon plugs its control registry): it answers that no
///   binding was seen, so an ACP launch whose link waits for MCP attach evidence does not get it.
// ADR-0475 decision 7
pub(super) struct NoAttachWatch;

impl McpAttachWatch for NoAttachWatch {
    fn bound(&self, _agent: AgentId, _epoch: u32, _attach: &str) -> bool {
        false
    }
}

/// What one ACP incarnation's link reports through and resumes from — the manager's side of `LinkPorts`.
pub(super) struct AcpSinks {
    /// The stored session to reopen; `None` = a fresh session.
    pub(super) resume: Option<SessionId>,
    /// The launch's instructions differ from the ones the stored session last applied.
    pub(super) instructions_changed: bool,
    pub(super) session_id: SessionIdSink,
    pub(super) first_turn: FirstTurnSink,
    pub(super) link: Option<LinkSink>,
}

impl AgentManager {
    /// The checks an ACP launch passes before anything of it is registered or issued: the harness's host-only precheck, then the
    ///   runtime gate. `Ok(Some)` = the usable adapter the launch needs, `Ok(None)` = it needs none.
    // ADR-0475 decision 2
    pub(super) fn acp_preflight(
        &self,
        harness: &dyn AgentHarness,
        profile: &AgentProfile,
    ) -> Result<Option<AdapterLaunch>, PtyError> {
        harness
            .chat_precheck(&profile.command, &profile.env, &profile.cwd)
            .map_err(|e| {
                PtyError::SpawnFailed(format!("chat launch refused: {e} (agent {})", profile.id))
            })?;
        let Some(key) = harness.runtime_requirement(&profile.command) else {
            return Ok(None);
        };
        self.runtime.launch(&key).map(Some).map_err(|state| {
            PtyError::SpawnFailed(format!(
                "the runtime adapter {}/{} is not ready: {} (agent {})",
                key.plugin(),
                key.adapter(),
                not_ready(&state),
                profile.id
            ))
        })
    }

    /// Spawns the adapter of `chat` ([`acp::open`] — nothing is written to it yet) and hands the link to the session as the
    ///   spawn parts `open_spawn` would give. The link owns the turn and reports its outcome through `sinks.link`.
    // ADR-0475 decision 2
    // ADR-0475 decision 12
    pub(super) fn open_acp(
        &self,
        harness: &dyn AgentHarness,
        command: &AgentLaunch,
        env: &[(String, String)],
        chat: ChatLaunch,
        sinks: AcpSinks,
    ) -> Result<SpawnParts, PtyError> {
        let declared = harness.chat_declarations(command);
        let (link, child_pid) = acp::open(
            acp::link::AcpLaunch {
                chat,
                resume: sinks.resume,
                instructions_changed: sinks.instructions_changed,
                input_tokens: declared.input_tokens,
                first_turn_evidence: declared.first_turn_evidence,
            },
            acp::link::LinkPorts {
                session_id: Some(sinks.session_id),
                first_turn: Some(sinks.first_turn),
                link: sinks.link,
                attach: self.attach.clone(),
                guest: harness.link_guest(command, env),
                clock: Arc::new(SystemClock),
            },
        )?;
        let delivery_ack = link.delivery_ack();
        Ok(SpawnParts {
            transport: Box::new(link),
            child_pid,
            backend_caps: harness.capabilities(command),
            encoder: InputEncoder::TransportFramed,
            turn_classifier: acp::map::classify_turn,
            reads_messages: harness.reads_messages(),
            mid_turn: MidTurnPolicy::TransportOwned,
            delivery_ack,
        })
    }
}

/// Why an adapter cannot launch, in the store's words.
fn not_ready(state: &EntryState) -> String {
    match state {
        EntryState::Unavailable { reason } => format!("unavailable ({reason})"),
        EntryState::Failed { reason, .. } => format!("failed ({reason})"),
        EntryState::Queued => "queued for install".to_owned(),
        EntryState::Downloading { .. }
        | EntryState::Verifying
        | EntryState::Unpacking
        | EntryState::Installing => "still being installed".to_owned(),
        EntryState::Ready { .. } | EntryState::Override { .. } => {
            "installed, but its launch files are missing".to_owned()
        }
    }
}

//! The manager's ACP branch — a launch whose harness reports [`TransportShape::Acp`]: its host checks and the runtime gate before
//!   anything of the launch is made, and the link the bridge opens in place of `open_spawn`. The manager does not branch on mode:
//!   the harness's transport shape decides, the harness says what to run (`chat_launch`), the bridge talks.
//! An adapter still being prepared makes the launch a pending row (`preparing.rs`), not a failure.
// ADR-0004
// ADR-0475

use std::sync::Arc;

use engram_dashboard_base::time::SystemClock;

use super::AgentManager;
use crate::acp::{self, ChatLaunch, McpAttachWatch};
use crate::backend::{AgentHarness, FirstTurnSink, InputEncoder, SessionIdSink, SpawnParts};
use crate::profile::{AgentLaunch, AgentProfile};
use crate::runtime::snapshot::{EntryState, RuntimeKey};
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

/// What the runtime gate lets an ACP launch do now.
// ADR-0475
pub(super) enum AcpGate {
    /// Open now — with the usable adapter the launch needs (`None` = it needs none).
    Ready(Option<AdapterLaunch>),
    /// Its adapter is still being prepared — the launch waits as a pending row for `key` (`preparing.rs`).
    Prepare(RuntimeKey),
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
    /// The checks an ACP launch passes before anything of it is registered or issued — the harness's host-only precheck, then the
    ///   runtime gate: usable → open; `Failed` → one retry of the failed installs, then wait;
    ///   `Unavailable` → fail at once with its reason (it will not be installed in this run); a dead store → fail at once; anything
    ///   else (queued … installing) → wait. The cheap checks run first so a launch that would fail on them fails now, not after
    ///   the install. Without the `agent-preparing` thread nothing could open a waiting launch, so then every unusable adapter
    ///   fails at once.
    // ADR-0475 decision 2
    pub(super) fn acp_preflight(
        &self,
        harness: &dyn AgentHarness,
        profile: &AgentProfile,
    ) -> Result<AcpGate, PtyError> {
        harness
            .chat_precheck(&profile.command, &profile.env, &profile.cwd)
            .map_err(|e| {
                PtyError::SpawnFailed(format!("chat launch refused: {e} (agent {})", profile.id))
            })?;
        let Some(key) = harness.runtime_requirement(&profile.command) else {
            return Ok(AcpGate::Ready(None));
        };
        if let Some(why) = self.runtime.dead() {
            tracing::warn!(agent = %profile.id, "runtime store dead at launch: {why}");
            return Err(not_ready_error(
                &key,
                super::preparing::STORE_STOPPED,
                profile.id,
            ));
        }
        match self.runtime.launch(&key) {
            Ok(adapter) => Ok(AcpGate::Ready(Some(adapter))),
            Err(EntryState::Unavailable { reason }) => Err(not_ready_error(
                &key,
                &format!("unavailable ({reason})"),
                profile.id,
            )),
            Err(state) if !self.preparing_started() => {
                Err(not_ready_error(&key, &not_ready(&state), profile.id))
            }
            // A wake of an agent whose adapter failed is the retry — there is no restart verb.
            Err(EntryState::Failed { .. }) => {
                self.runtime.retry();
                Ok(AcpGate::Prepare(key))
            }
            Err(_) => Ok(AcpGate::Prepare(key)),
        }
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
                usage_cost: declared.usage_cost,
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
        Ok(SpawnParts {
            transport: Box::new(link),
            child_pid,
            backend_caps: harness.capabilities(command),
            encoder: InputEncoder::TransportFramed,
            turn_classifier: acp::map::classify_turn,
            reads_messages: harness.reads_messages(),
            mid_turn: MidTurnPolicy::TransportOwned,
            // Its handshake holds mail (`SpawnIncarnation::handshake_hold`).
            starts_unready: false,
        })
    }
}

/// A launch refused because its runtime adapter cannot be used — `why` in the store's words.
fn not_ready_error(key: &RuntimeKey, why: &str, id: AgentId) -> PtyError {
    PtyError::SpawnFailed(format!(
        "the runtime adapter {}/{} is not ready: {why} (agent {id})",
        key.plugin(),
        key.adapter(),
    ))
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

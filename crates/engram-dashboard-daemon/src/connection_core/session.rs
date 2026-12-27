use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::types::{AgentId, SinkId};
#[cfg(test)]
use engram_dashboard_command::OwnerToken;

#[cfg(test)]
use crate::command_roster::CommandRoster;
use crate::conn_port::ConnId;

// ── per-conn lifetime state (ConnectionSession) ─────────────────────────────────────────

/// The lifetime state of one connection, shared by dispatch (`on_text`) and cleanup (`on_disconnect`).
pub struct ConnectionSession {
    pub conn_id: ConnId,
    /// (agent_id → sink_id) registered by this connection — unsubscribed in cleanup.
    pub subs: Arc<Mutex<HashMap<AgentId, SinkId>>>,
    /// (agent_id, viewport_id) pairs registered by this connection — cleaned from the viewport negotiation map in cleanup.
    pub owned_viewports: Arc<Mutex<Vec<(AgentId, String)>>>,
    pub(super) claimed_owner_warned: AtomicBool,
    /// Whether this connection already warned once about a command outcome with no round trip to attach to (the `CommandOutcome` arm).
    ///
    /// The client can send this frame any number of times and the release daemon's file sink is always on
    /// (`docs/conventions/logging-conventions.md`); a per-frame `warn!` would hand log size to the other side. Same as `claimed_owner_warned`.
    pub(super) stray_outcome_warned: AtomicBool,
    /// Whether this connection already warned once about an inbound-lane saturation refusal (`AgentConnection::on_inbound_saturated`).
    ///
    /// Saturation is decided per frame, so without a latch it would flood the file log. A cancel-family command passed through is
    /// logged every time outside the latch: rare, and the only trace of what unblocked the lane.
    pub(crate) saturated_warned: AtomicBool,
}

impl ConnectionSession {
    pub fn new(conn_id: ConnId) -> Self {
        Self {
            conn_id,
            subs: Arc::new(Mutex::new(HashMap::new())),
            owned_viewports: Arc::new(Mutex::new(Vec::new())),
            claimed_owner_warned: AtomicBool::new(false),
            stray_outcome_warned: AtomicBool::new(false),
            saturated_warned: AtomicBool::new(false),
        }
    }

    /// This connection's owner token in the command roster.
    ///
    /// ★Derived from the connection id — the registration packet's `owner` field is not trusted★: it would let any connection take
    /// another's names (registration overwrites even a live owner's names — `Roster::register`). Identity is the connection the envelope
    /// came from (TRD §4-⑧ · `CommandEnvelope::owner`; TRD §3-7).
    /// Provisional: a reconnect gets a new `ConnId` and the old registration is erased on disconnect (ADR-0150 decision 3). Slice B
    /// replaces this with a client-made identifier sent in the first greeting, stable across reconnects (ADR-0150 decisions 1·2 · TRD §3-7
    /// clauses 1·5); this derivation then remains only as the fail-open branch for a connection that sends no identifier.
    /// The token is not on the wire, so a registration `owner` differing from this is normal, not a refusal (`note_claimed_owner`).
    /// That field stays ignored even after slice B — removing it is a contract change with nothing to gain (ADR-0150 Impact).
    ///
    /// ★Not the authority★: the roster uses the value `attach` stored ([`CommandRoster::attached_owner`], ADR-0154); they agree only
    /// because `attach` derives by the same rule ([`CommandRoster::owner_of`]). Only the tests that check what `attach` stores call it.
    // ADR-0150
    #[cfg(test)]
    pub(crate) fn owner_token(&self) -> OwnerToken {
        CommandRoster::owner_of(self.conn_id)
    }
}

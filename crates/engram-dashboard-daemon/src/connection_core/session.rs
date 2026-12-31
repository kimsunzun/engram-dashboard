use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use engram_dashboard_agent::types::{AgentId, PtyError, SinkId};
#[cfg(test)]
use engram_dashboard_command::OwnerToken;

use crate::command_delivery::Caller;
#[cfg(test)]
use crate::command_roster::CommandRoster;
use crate::conn_port::{ConnId, ConnOrigin};

// ── per-conn lifetime state (ConnectionSession) ─────────────────────────────────────────

/// The lifetime state of one connection, shared by dispatch (`on_text`) and cleanup (`on_disconnect`).
pub struct ConnectionSession {
    pub conn_id: ConnId,
    /// Who is at the other end. Whatever runs for this connection holds this session, or the [`Caller`] made from it — that keeps a phone's
    /// admission in the book until the last of it ended (`crate::phone::admission`).
    // ADR-0552
    pub origin: ConnOrigin,
    /// (agent or terminal id → sink_id) registered by this connection — unsubscribed in cleanup. A phone's is also what it shows ([`crate::phone::views`]).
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
    /// Whether this phone was already warned about once for a frame that is for the PC only (as `stray_outcome_warned`).
    pub(super) phone_refusal_warned: AtomicBool,
}

impl ConnectionSession {
    /// A session of this PC's app.
    #[cfg(test)]
    pub(crate) fn new(conn_id: ConnId) -> Self {
        Self::of(conn_id, ConnOrigin::App)
    }

    pub fn of(conn_id: ConnId, origin: ConnOrigin) -> Self {
        Self {
            conn_id,
            origin,
            subs: Arc::new(Mutex::new(HashMap::new())),
            owned_viewports: Arc::new(Mutex::new(Vec::new())),
            claimed_owner_warned: AtomicBool::new(false),
            stray_outcome_warned: AtomicBool::new(false),
            saturated_warned: AtomicBool::new(false),
            phone_refusal_warned: AtomicBool::new(false),
        }
    }

    /// This connection as the caller of a command it sent — the one place an origin becomes a caller, so a phone is never typed as the person at
    /// the PC.
    // ADR-0553
    pub(super) fn caller(&self) -> Caller {
        match &self.origin {
            ConnOrigin::App => Caller::Shell(self.conn_id),
            ConnOrigin::Phone(admission) => Caller::Phone(self.conn_id, admission.clone()),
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

/// The last look before a body that waited starts: `Err` = the phone was cut meanwhile and nothing may start.
/// ★The first line of every `spawn_blocking` closure of a `dispatch` arm★ that starts work for the connection, and right before the manager in
/// an arm that takes a lock first (the input lease, the profile read of a delete).
// ADR-0552
pub(super) fn may_start(origin: &ConnOrigin) -> Result<(), PtyError> {
    match origin.mark() {
        None => Ok(()),
        Some(_) => Err(PtyError::SpawnFailed(
            "this phone's access was taken away before the request started".to_string(),
        )),
    }
}

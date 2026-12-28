use std::sync::atomic::Ordering;
use std::sync::Arc;

use engram_dashboard_command::{CommandDecl, CommandError, ErrorCode, OwnerToken};
use engram_dashboard_protocol::{AgentEvent, OwnerToken as WireOwnerToken, RequestId};
use serde_json::value::RawValue;

use super::envelopes::{
    broken_decls_refusal, decls_from_wire, envelope_from_wire, owner_from_wire, reply_from_wire,
};
use super::log_text::sanitize_for_log;
use super::replies::{reply, send_error};
use super::session::ConnectionSession;
use super::{ConnectionCore, Outbound, OutboundSink};
use crate::command_delivery::OutcomeLanding;
use crate::command_roster::CommandRoster;
use crate::conn_port::ConnId;

impl ConnectionCore {
    /// A name the daemon answers by itself cannot be registered by a client — a collision is rejected with `CONFLICT`.
    ///
    /// Accepting it would report success while giving no traffic: delivery is answered first by the daemon (stage 1,
    /// `command_delivery::deliver`), so no envelope reaches that owner. ★The whole packet is rejected, not just the colliding name★
    /// (all-or-nothing like the roster's own collisions — `Roster::update` doc), decided before touching the roster. `CONFLICT`, not
    /// `INVALID_ARGUMENT`: the packet is fine, the daemon's state already holds the name.
    // ADR-0155
    fn refuse_names_i_answer(&self, decls: &[CommandDecl]) -> Result<(), CommandError> {
        // Count every colliding name: registration is once at attach (TRD §3-7 clause 1), so naming only the first costs one reconnect per name.
        // The log sanitizer is used though the destination is a response wording (canonical split: `control::agent::preview` doc): the
        // receiver is a program that flows the value into its logs/UI, so raw control characters would plant a forged entry in its log; there
        // is no original-value comparison to preserve, and truncation is marked (`…`). The quoted-name shape matches the roster disconnect
        // log (`logged_names` of `command_roster`).
        let clashing: Vec<String> = decls
            .iter()
            .filter(|decl| self.locals.claim(&decl.name).is_some())
            .map(|decl| format!("'{}'", sanitize_for_log(&decl.name)))
            .collect();
        if clashing.is_empty() {
            return Ok(());
        }
        Err(CommandError::of(
            ErrorCode::Conflict,
            format!(
                "answered by this daemon itself, so they cannot be registered: {} — pick different names; this packet was not applied",
                clashing.join(", ")
            ),
        ))
    }

    // ── command bus registration wire (ADR-0155/0156, TRD §3-7) ──────────────────────────────
    pub(super) fn handle_register_commands(
        &self,
        claimed: WireOwnerToken,
        decls: Box<RawValue>,
        catalog_version: u32,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ★Do not replace `attached_owner` with the derived `CommandRoster::owner_of` — no test catches it★: today both give the same log, and a diverging
        // state (stored ≠ derived) cannot be made at this layer (the roster table is private to `command_roster`). Replacing it would
        // quietly let impersonation through in slice B (cause = the `note_claimed_owner` comment; the three tests calling that function
        // directly bite the decision).
        // ADR-0154
        note_claimed_owner(
            session,
            &owner_from_wire(claimed),
            self.commands.attached_owner(conn_id).as_ref(),
        );
        let decls = match decls_from_wire(&decls) {
            Ok(decls) => decls,
            Err(e) => {
                reply_roster(
                    sink,
                    conn_id,
                    "register",
                    request_id,
                    Err(broken_decls_refusal(&e)),
                );
                return;
            }
        };
        // ★Do not refuse by `catalog_version`★: the generation number is per crate, so comparing it with the receiver's own is wrong —
        // it is for diagnostics (TRD §4-①).
        tracing::debug!(
            conn = conn_id,
            catalog_version,
            names = decls.len(),
            "command registration"
        );
        reply_roster(
            sink,
            conn_id,
            "register",
            request_id,
            self.refuse_names_i_answer(&decls)
                .and_then(|()| self.commands.register(conn_id, decls)),
        );
    }

    pub(super) fn handle_update_commands(
        &self,
        claimed: WireOwnerToken,
        added: Box<RawValue>,
        removed: Vec<String>,
        request_id: RequestId,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // Do not replace `attached_owner` with the derived `CommandRoster::owner_of` (see the same note in the registration arm).
        // ADR-0154
        note_claimed_owner(
            session,
            &owner_from_wire(claimed),
            self.commands.attached_owner(conn_id).as_ref(),
        );
        let added = match decls_from_wire(&added) {
            Ok(added) => added,
            Err(e) => {
                reply_roster(
                    sink,
                    conn_id,
                    "update",
                    request_id,
                    Err(broken_decls_refusal(&e)),
                );
                return;
            }
        };
        tracing::debug!(
            conn = conn_id,
            added = added.len(),
            removed = removed.len(),
            "command diff"
        );
        reply_roster(
            sink,
            conn_id,
            "update",
            request_id,
            self.refuse_names_i_answer(&added)
                .and_then(|()| self.commands.update(conn_id, added, removed)),
        );
    }

    pub(super) fn handle_list_commands(&self, request_id: RequestId, sink: &dyn OutboundSink) {
        // The owner token is not passed down — the declarer is the owner, so the grade field is gone (TRD §3-7 amendment ㉠).
        //
        // The rule for merging the two sources rides the same function as the HTTP discovery route (`/control/commands`); writing it
        // back here would split the two surfaces' lists (canonical: `control::catalog::merge`).
        let entries = crate::control::catalog::merge(self.locals.decls(), self.commands.entries());
        let _ = sink.enqueue(Outbound::event(AgentEvent::CommandList {
            request_id,
            entries,
        }));
    }

    // The reply is not given here: after the round trip the delivery task sends it to the original connection (`command_delivery::deliver`)
    // through the frame outlet the roster holds (same single-writer queue). `sink` is used only for the broken-envelope refusal below.
    // ★Waiting for the round trip here is forbidden★: a connection's frames are handled one at a time, so when the owner is this connection
    // itself the `CommandOutcome` would sit in the inbound queue behind this command and never be taken out (self-deadlock, ADR-0081
    // decision 3 amendment). Splitting socket reads from handling does not remove it (one handling lane — [`dispatch_order`]), and moving
    // this to [`DispatchOrder::Detached`] would make classification do delivery's job (TRD §3-6).
    // ADR-0154
    pub(super) fn handle_command(
        &self,
        envelope: Box<RawValue>,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ADR-0272 decision 6: a broken envelope means the number cannot be read — answer like the parse-failure branch
        //   (`Error{request_id: None}`) and keep the connection alive.
        let envelope = match envelope_from_wire(&envelope) {
            Ok(envelope) => envelope,
            Err(e) => {
                tracing::warn!(conn = conn_id, "cannot unpack the command envelope: {e}");
                send_error(sink, None, format!("invalid command envelope: {e}"));
                return;
            }
        };
        tracing::debug!(
            conn = conn_id,
            request_id = %envelope.request_id,
            name = %sanitize_for_log(&envelope.name),
            "command request — looking up the owner in the roster and delivering"
        );
        tokio::spawn(crate::command_delivery::deliver(
            self.commands.clone(),
            self.deliveries.clone(),
            Arc::clone(&self.locals),
            conn_id,
            session.caller(),
            envelope,
            crate::command_delivery::ENTRANCE_SOCKET,
        ));
    }

    // Attaches the owner's outcome to its round trip; the delivery task then sends the reply to the asking connection (`command_delivery`).
    // ★With no place to attach it, still do not stay silent★, or the sender burns its whole deadline: answer `Error{request_id: None}` — this frame
    //   has no correlation key of a request I issued (`command_request_id` gives `None`), and `CommandReply` would send that key's reply twice (TRD §4-⑤).
    // The two causes (a late outcome whose seat was reaped, an outcome nobody asked for) are not told apart: the table keeps no trace of
    //   passed keys (a growing list — why ADR-0150 dropped roster traces).
    // ADR-0154
    pub(super) fn handle_command_outcome(
        &self,
        reply: Box<RawValue>,
        session: &ConnectionSession,
        sink: &dyn OutboundSink,
    ) {
        let conn_id = session.conn_id;
        // ADR-0272 decision 6: a broken reply cannot be attached to any round trip — same disposition as the broken-envelope branch
        //   (`Error{request_id: None}` · connection lives); that round trip answers the caller at its own deadline.
        let reply = match reply_from_wire(&reply) {
            Ok(reply) => reply,
            Err(e) => {
                tracing::warn!(
                    conn = conn_id,
                    "cannot unpack the reply of the command outcome: {e}"
                );
                send_error(sink, None, format!("invalid command reply: {e}"));
                return;
            }
        };
        let request_id = reply.request_id;
        // The two causes differ in weight: "no place to attach" is a normal race (deadline passed first); "never delegated" is an impossible
        //   frame that would drown in the former's noise.
        let refusal = match self.deliveries.complete(conn_id, reply) {
            OutcomeLanding::Attached => {
                tracing::debug!(conn = conn_id, %request_id, "attached the command outcome to its round trip");
                return;
            }
            OutcomeLanding::NoSeat => "no round trip is waiting for this outcome — it may have passed its deadline, or nothing asked for it",
            OutcomeLanding::NotAsked => "this command was not sent to this connection, and only the connection it was sent to answers it",
            OutcomeLanding::NotDelegated => "this daemon answers that command itself, so it never handed it to anyone and takes no outcome for it",
        };
        // Only the first is a warn, the rest debug (latch: `stray_outcome_warned` doc).
        if !session.stray_outcome_warned.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                conn = conn_id,
                %request_id,
                refusal,
                "command outcome refused (logged once per connection)"
            );
        } else {
            tracing::debug!(conn = conn_id, %request_id, refusal, "command outcome refused (repeat)");
        }
        send_error(sink, None, refusal.to_string());
    }
}

/// Turns a roster-operation failure into a reply, carrying the code too.
///
/// `Error` has no typed field, so it goes out as the `CommandError` Display (`CODE: wording`); without the code the caller must
/// pattern-match wording (TRD §4-⑦). No reply at all would hang the sender's `request_id` wait.
/// A refusal is logged on the server too (the reply alone leaves the operator no trace); the normal path is quiet. The wording quotes a
/// client string, so it goes through `sanitize_for_log`.
fn reply_roster(
    sink: &dyn OutboundSink,
    conn_id: ConnId,
    verb: &'static str,
    request_id: RequestId,
    result: Result<(), CommandError>,
) {
    if let Err(e) = &result {
        tracing::warn!(
            conn = conn_id,
            verb,
            code = %e.code(),
            "command roster refusal: {}",
            sanitize_for_log(e.message())
        );
    }
    reply(sink, request_id, result.map_err(|e| e.to_string()));
}

/// The owner token a registration packet writes is only an advertisement, not authority — the roster's owner is the value stored when
/// that connection attached (`actual`), sourced only from [`CommandRoster::attached_owner`].
///
/// ★Do not derive `actual` here★: against a derived value, once the stored value leaves the derivation an honest client is caught while
/// impersonation passes (a connection writing the old derived form `conn-<id>` slips by the format branch; ADR-0154). `None` (not
/// attached) has nothing to compare and goes to the format branch.
/// It does not refuse: the client cannot know its token (not on the wire), so refusing on mismatch would block every normal
/// registration; the mismatch itself is not raised either. Only a client writing our token format (`conn-<id>`, which arises only
/// inside the daemon) is raised, one line per connection with its own latch (not shared with the debug branch, or one harmless packet
/// would lock out the later warning). A blank field is not a claim. The printed length is truncated (unverified client string, no frame size cap).
// ADR-0155
pub(super) fn note_claimed_owner(
    session: &ConnectionSession,
    claimed: &OwnerToken,
    actual: Option<&OwnerToken>,
) {
    if claimed.as_str().is_empty() || Some(claimed) == actual {
        return;
    }
    let conn_id = session.conn_id;
    if claimed
        .as_str()
        .starts_with(CommandRoster::OWNER_TOKEN_PREFIX)
    {
        if !session.claimed_owner_warned.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                conn = conn_id,
                claimed = %sanitize_for_log(claimed.as_str()),
                "registration wrote another connection's owner token — ignoring it and putting it up with this connection's token (logged once per connection)"
            );
        }
    } else {
        tracing::debug!(
            conn = conn_id,
            claimed = %sanitize_for_log(claimed.as_str()),
            "the owner token of a registration packet is not used"
        );
    }
}

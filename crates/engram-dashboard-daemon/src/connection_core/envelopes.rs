use engram_dashboard_command::{
    CommandDecl, CommandEnvelope, CommandError, CommandReply, OwnerToken,
};
use engram_dashboard_protocol::OwnerToken as WireOwnerToken;
use serde_json::value::RawValue;

// ADR-0310: the owner mark of a registration packet is a protocol copy, moved here into the tool-crate type the roster uses.
pub(super) fn owner_from_wire(owner: WireOwnerToken) -> OwnerToken {
    OwnerToken(owner.0)
}

/// Unpacks the envelope field (raw JSON) of a command packet into the tool-crate envelope (ADR-0272 decision 4).
///
/// `Err` = the envelope shape is wrong (ADR-0272 decision 6) — the receiver refuses with `Error{request_id: None}` (the number could not be read).
// ADR-0272
pub(crate) fn envelope_from_wire(raw: &RawValue) -> Result<CommandEnvelope, serde_json::Error> {
    serde_json::from_str(raw.get())
}

/// Re-wraps the envelope to deliver into the packet's raw field (ADR-0272 decision 6). The arguments the relay fixed (ADR-0308
/// `resolve_agent_args`) ride in these bytes — passing the received raw as is would lose that fix.
// ADR-0272
pub(crate) fn envelope_to_wire(
    envelope: &CommandEnvelope,
) -> Result<Box<RawValue>, serde_json::Error> {
    serde_json::value::to_raw_value(envelope)
}

/// Unpacks the reply field (raw JSON) of the `CommandOutcome` packet into the tool-crate reply (ADR-0272 decision 4).
///
/// `Err` = the reply shape is wrong (ADR-0272 decision 6) — the number cannot be read, so the receiver refuses with `Error{request_id: None}`.
// ADR-0272
pub(crate) fn reply_from_wire(raw: &RawValue) -> Result<CommandReply, serde_json::Error> {
    serde_json::from_str(raw.get())
}

/// Wraps the reply into the raw field of `AgentEvent::CommandReply`. The retry instruction the relay issued
/// (`command_delivery::send_reply`) rides in these bytes — passing the owner's raw as is would lose it.
// ADR-0272
pub(crate) fn reply_to_wire(reply: &CommandReply) -> Result<Box<RawValue>, serde_json::Error> {
    serde_json::value::to_raw_value(reply)
}

/// Unpacks the item-list field (raw JSON) of a registration packet (`RegisterCommands.decls` · `UpdateCommands.added`) into the
/// tool-crate registration items (ADR-0272 decision 3). `agent_args` is put on the roster here and read by the pre-relay rewrite
/// (`command_delivery::resolve_agent_args`); an old item with no such field is an empty list (ADR-0308).
///
/// `Err` = the list shape is wrong (ADR-0272 decision 6) — the receiver refuses the packet, roster untouched, with the out-of-field `request_id` (`INVALID_ARGUMENT`).
// ADR-0272
// ADR-0308
pub(crate) fn decls_from_wire(raw: &RawValue) -> Result<Vec<CommandDecl>, serde_json::Error> {
    serde_json::from_str(raw.get())
}

/// The refusal of a registration packet whose item-list field is broken (ADR-0272 decision 6). ★The number is outside the field, so
/// it answers with that packet's `request_id`★ and the sender's wait wakes at once (the shell's registration waits have no cap, so `None` would hang it until the connection drops).
/// Code is `INVALID_ARGUMENT`; the whole packet is rejected, so the roster stays as it was.
pub(super) fn broken_decls_refusal(e: &serde_json::Error) -> CommandError {
    CommandError::invalid_argument(format!(
        "invalid command declarations: {e} — this packet was not applied"
    ))
}

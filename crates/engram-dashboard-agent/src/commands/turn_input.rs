use engram_dashboard_command::{CommandError, ErrorCode};

use super::args::{reject_blanks, Blank};
use super::host::AgentCommandHost;
use super::resolve::resolve;
use super::{
    AgentCancelQueuedInputArgs, AgentCancelQueuedInputOk, AgentInterruptArgs, AgentInterruptOk,
    AgentListQueuedInputsArgs, AgentListQueuedInputsOk, QueuedInputCancel, QueuedInputRow,
};
use crate::queued_input::ListedState;
use crate::types::{CancelError, PtyError};

// ★The two verbs do not change the roster — they emit no roster notification★ (the waiting list flows through the agent output stream).
// ADR-0231
pub(super) fn verb_list_queued_inputs(
    host: &dyn AgentCommandHost,
    args: AgentListQueuedInputsArgs,
) -> Result<AgentListQueuedInputsOk, CommandError> {
    let token = args.target.as_str();
    reject_blanks(&[("target", Some(token), Blank::NeedsValue)])?;
    let id = resolve(host, token)?.id;
    let listing = host
        .list_queued_inputs(id)
        .ok_or_else(|| not_running(token))?;
    Ok(AgentListQueuedInputsOk {
        inputs: listing
            .rows
            .into_iter()
            .map(|row| QueuedInputRow {
                id: row.id,
                text: row.text,
                state: row.state.as_str().to_string(),
                cancel: match row.state {
                    ListedState::Cancelling {
                        answer,
                        vendor_closed,
                    } => Some(QueuedInputCancel {
                        answer: answer.as_str().to_string(),
                        vendor_closed,
                    }),
                    ListedState::Queued | ListedState::Sent | ListedState::Unconfirmed => None,
                },
            })
            .collect(),
        as_of_seq: listing.as_of_seq,
        epoch: listing.epoch,
        stopped_after_error: listing.stopped_after_error,
    })
}

// ADR-0231
pub(super) fn verb_cancel_queued_input(
    host: &dyn AgentCommandHost,
    args: AgentCancelQueuedInputArgs,
) -> Result<AgentCancelQueuedInputOk, CommandError> {
    let (token, input_id) = (args.target.as_str(), args.input_id.as_str());
    reject_blanks(&[
        ("target", Some(token), Blank::NeedsValue),
        ("input_id", Some(input_id), Blank::NeedsValue),
    ])?;
    // ★The text carries the roster name, not the pointing token★ — the common entry rewrites `target` as the resolved id
    //   (daemon `admit_input`), so the token arriving here is usually a UUID.
    let agent = resolve(host, token)?;
    let name = agent.name.as_str();
    match host.cancel_queued_input(agent.id, input_id) {
        Ok(outcome) => Ok(AgentCancelQueuedInputOk {
            outcome: outcome.as_str().to_string(),
        }),
        // ★「already has an outcome」 and 「asleep」 are not told apart★ — the caller has the same thing to do (look at the list again).
        Err(CancelError::NotFound) => Err(CommandError::not_found(format!(
            "'{name}' has no waiting input '{input_id}' — it was already delivered, cancelled or dropped, or the agent is not running; list its queued inputs to see what is still waiting"
        ))),
        // ★It does not guide to call again★: the entry stays pending cancel, so calling again writes nothing and returns `requested`
        //   (idempotent). The outcome is decided by the agent's own lifecycle.
        Err(CancelError::Write(e)) => Err(CommandError::internal(format!(
            "the cancel request for '{input_id}' could not be written to '{name}': {e} — the item stays in the cancelling state and calling again will not resend it; its fate now follows the agent's own lifecycle, so watch it in the queued-input list"
        ))),
    }
}

// ADR-0237
pub(super) fn verb_interrupt(
    host: &dyn AgentCommandHost,
    args: AgentInterruptArgs,
) -> Result<AgentInterruptOk, CommandError> {
    let token = args.target.as_str();
    reject_blanks(&[("target", Some(token), Blank::NeedsValue)])?;
    // The text carries the roster name — the common entry rewrites `target` as the resolved id (same as `verb_cancel_queued_input`).
    let agent = resolve(host, token)?;
    let name = agent.name.as_str();
    match host.interrupt_agent(agent.id) {
        // ★`requested` is not 「stopped」★ — it only sent the interrupt, and the stop is announced by the turn-end event.
        Ok(()) => Ok(AgentInterruptOk {
            outcome: "requested".to_string(),
        }),
        Err(PtyError::NotFound(_)) => Err(CommandError::not_found(format!(
            "'{name}' is not running, so it has no turn to interrupt"
        ))),
        // The two reasons (no turn to interrupt · a link that cannot interrupt) are not told apart — the link answers with one variant and
        //   the caller
        //   has the same thing to do.
        Err(PtyError::Unsupported(reason)) => Err(CommandError::of(
            ErrorCode::Conflict,
            format!(
                "'{name}' has no turn to interrupt, or this agent does not support interrupting: {reason}"
            ),
        )),
        Err(other) => Err(CommandError::internal(format!(
            "could not interrupt '{name}': {other}"
        ))),
    }
}

/// It is in the roster but there is no live session — only a live incarnation holds a waiting list.
fn not_running(token: &str) -> CommandError {
    CommandError::not_found(format!(
        "'{token}' is not running, so it holds no queued inputs — an asleep agent has nothing waiting"
    ))
}

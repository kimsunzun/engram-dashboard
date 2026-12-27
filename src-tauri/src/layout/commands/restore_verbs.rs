use engram_dashboard_command::{CommandError, ErrorCode};

use super::{LayoutPorts, RestoreAnswerArgs, RestoreAnswerOk, RestoreStatusOk};
use crate::state::restore::AnswerError;

pub(super) fn verb_restore_status(ports: &LayoutPorts) -> RestoreStatusOk {
    let view = ports.restore.status();
    RestoreStatusOk {
        crash_copy: view.crash_copy.as_wire().to_string(),
        saved_at_ms: view.saved_at_ms,
        windows: view.windows,
        tabs: view.tabs,
        durable: view.durable,
        saves: view.saves,
        state_file: view.state_file.as_wire().to_string(),
    }
}

/// ★A blocking body, so plug it in with [`offloaded_handler`]★: an accept creates, places and reaps windows while waiting for the event loop, and the answer waits for the writer up to the deadline (2 s, `RestoreCoordinator::answer`). The apply task runs on a client runtime worker (`RuntimeSpawner`), where calling it directly would stall the socket tasks for that long.
pub(super) fn verb_restore_answer(
    ports: &LayoutPorts,
    args: RestoreAnswerArgs,
) -> Result<RestoreAnswerOk, CommandError> {
    // ADR-0447: an accept opens windows, so it is refused with no UI before the coordinator takes its answer ticket (the copy stays `awaiting`); a decline opens none.
    if args.accept {
        ports
            .windows
            .require_ui()
            .map_err(|text| CommandError::of(ErrorCode::Conflict, text))?;
    }
    let reply = ports.restore.answer(args.accept).map_err(restore_error)?;
    Ok(RestoreAnswerOk {
        restored_windows: reply.restored_windows,
        durable: reply.durable,
    })
}

/// The restore coordinator's error kinds into codes: `Conflict` = cannot answer in the current state (no copy · already answered · another answer in progress) · `NoUi` = an accept while the UI is not built (`CONFLICT`, still `awaiting`) · `NotReady` · `Internal` = the accept failed before changing the screen (`awaiting` unchanged; can answer again).
/// ★No retry directive is carried (the code's default `never`)★: the daemon lowers every directive of the failure answers it relays to `never` (`send_reply` in `command_delivery`, ADR-0159), so one here would not reach the caller. "Answer again soon" is carried by the text of `NotReady` and the help (`prompts/engram-help.md`).
fn restore_error(error: AnswerError) -> CommandError {
    let message = error.to_string();
    match error {
        AnswerError::Conflict(_) | AnswerError::NoUi(_) => {
            CommandError::of(ErrorCode::Conflict, message)
        }
        AnswerError::NotReady | AnswerError::Internal(_) => CommandError::internal(message),
    }
}

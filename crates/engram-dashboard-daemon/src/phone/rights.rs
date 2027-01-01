//! What a phone may do — ★the one table★ (ADR-0553), asked at the entrances of a connection:
//! - raw frames: [`frame`], at the top of `ConnectionCore::dispatch`;
//! - commands by name: [`may_send`], in `command_delivery::deliver` before anything shared is touched — the names the daemon answers itself by their
//!   row, every other name not at all: a phone never runs a name another shell owns;
//! - [`may_run`] once more where the daemon's own commands are run, `control::commands::call_daemon_command`.
//!
//! ★A new frame or command is classified in the change that adds it★: [`frame`] has no wildcard arm, so a new variant stops the build, and a
//!   command without a row is refused while a test over every declared command fails.
//!
//! The table binds what comes over a phone's link, not a program the phone starts — a registered phone equals the PC account (ADR-0552). The
//!   page keeps a copy to know what to hide; this one decides.
// ADR-0553

use engram_dashboard_command::{CommandError, ErrorCode};
use engram_dashboard_protocol::AgentCommand;

/// The text of every refusal. The phone's page shows its own words; this one is for logs and other clients.
const ON_THE_PC_ONLY: &str = "this can only be done on the PC, not from a phone";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameRight {
    Allowed,
    /// Answered as done (`Ack`, where the frame carries a request id) and changes nothing.
    NoEffect,
    Refused,
}

/// The right to one raw frame. ★No `_ =>`★ (module head).
pub(crate) fn frame(cmd: &AgentCommand) -> FrameRight {
    match cmd {
        AgentCommand::Subscribe { .. }
        | AgentCommand::Unsubscribe { .. }
        | AgentCommand::WriteStdin { .. }
        | AgentCommand::Interrupt { .. }
        | AgentCommand::Kill { .. }
        | AgentCommand::ListQueuedInputs { .. }
        | AgentCommand::CancelQueuedInput { .. }
        | AgentCommand::GetSnapshot { .. }
        | AgentCommand::Spawn { .. }
        | AgentCommand::SpawnByCwd { .. }
        | AgentCommand::SpawnProfile { .. }
        | AgentCommand::ListAgents { .. }
        | AgentCommand::ListProfiles { .. }
        | AgentCommand::CreateProfile { .. }
        | AgentCommand::DeleteProfile { .. }
        | AgentCommand::RenameProfile { .. }
        | AgentCommand::ReparentProfile { .. }
        | AgentCommand::SetProfileAutoRestore { .. }
        | AgentCommand::UsageSubscribe { .. }
        | AgentCommand::RefreshUsageLimits { .. }
        | AgentCommand::ListCommands { .. }
        // Only the envelope passes here; the command in it is judged by its name.
        | AgentCommand::Command { .. }
        // ADR-0553 decision 4: it does not count as "the app takes the approval questions", and the open ones are left out of what a phone
        //   gets — both in `peer_state::PeerStateHub`.
        | AgentCommand::PeerSubscribe { .. }
        // A phone shows and closes the terminals that are open (ADR-0603).
        | AgentCommand::StartTerminal { .. }
        | AgentCommand::CloseTerminal { .. }
        | AgentCommand::TerminalsBusy { .. }
        | AgentCommand::ListTerminals { .. } => FrameRight::Allowed,

        // The names of the PC app's commands stay with it: the last shell to register wins, and takes the names away when it leaves
        //   (`Roster::register`). Answered instead of refused, or the phone's shell shows a box on every connect.
        AgentCommand::RegisterCommands { .. }
        | AgentCommand::UpdateCommands { .. }
        // One value for the daemon — the language of the PC's own dialogs.
        | AgentCommand::SetUiLanguage { .. }
        // ADR-0555: a phone never changes a terminal's size.
        | AgentCommand::Resize { .. } => FrameRight::NoEffect,

        AgentCommand::StopDaemon { .. }
        // A phone is never sent a command, so it has nothing to answer.
        | AgentCommand::CommandOutcome { .. }
        | AgentCommand::SetEnvelopeFormat { .. }
        | AgentCommand::AcquireInput { .. }
        | AgentCommand::ReleaseInput { .. }
        // ADR-0603: it picks an open one; a new one belongs to a slot of the PC.
        | AgentCommand::OpenTerminal { .. }
        // ADR-0603: the word of the app's slots; what a phone shows is its subscription.
        | AgentCommand::ShowTerminal { .. } => FrameRight::Refused,
    }
}

/// The refusal of a raw frame, as the text of an `Error` (`CODE: wording`, as every command error on that frame).
pub(crate) fn frame_refusal() -> String {
    CommandError::of(ErrorCode::Unsupported, ON_THE_PC_ONLY).to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandRight {
    Allowed,
    Refused,
}

/// The right to one command the daemon answers itself, by its full name. `None` = not classified.
fn command(name: &str) -> Option<CommandRight> {
    let right = match name {
        "agent.attachPreset"
        | "agent.cancelQueuedInput"
        | "agent.detachPreset"
        | "agent.duplicate"
        | "agent.interrupt"
        | "agent.launchBlocks"
        | "agent.list"
        | "agent.listQueuedInputs"
        | "agent.move"
        | "agent.new"
        | "agent.newAgentPreset"
        | "agent.noticesShown"
        | "agent.presets"
        | "agent.rename"
        | "agent.reorderPresets"
        | "agent.resolve"
        | "agent.rosterSummary"
        | "agent.setNewAgentPreset"
        | "agent.setWorkspace"
        | "agent.spawn"
        | "harness.list"
        | "host.folders"
        | "library.addMount"
        | "library.copy"
        | "library.delete"
        | "library.deletePlan"
        // Closed to agents (ADR-0419), but a person's command — and a phone is a person's.
        | "library.emptyTrash"
        | "library.folders"
        | "library.list"
        | "library.listTrash"
        | "library.move"
        | "library.newFile"
        | "library.newFolder"
        | "library.read"
        | "library.referenceGraph"
        | "library.refresh"
        | "library.relink"
        | "library.relocateMount"
        | "library.removeMount"
        | "library.rename"
        | "library.renameMount"
        | "library.restore"
        | "library.restoreDefault"
        | "library.restoreDeletedDefaults"
        | "library.skillMember"
        | "library.skillMembers"
        | "library.status"
        // Without the open questions (`link::peer::commands`, ADR-0553 decision 4).
        | "peer.list"
        | "peer.edit"
        | "peer.remove"
        | "peer.redial"
        | "peer.ignore"
        | "phone.list"
        | "preset.add"
        | "preset.check"
        | "preset.get"
        | "preset.harnessTags"
        | "preset.previewFolder"
        | "preset.remove"
        | "preset.reorder"
        | "preset.save"
        | "preset.setHarness"
        | "runtime.status"
        | "terminal.close"
        | "terminal.list"
        | "usage.get"
        | "usage.refresh" => CommandRight::Allowed,

        // Letting another PC in is for the person at this PC.
        "peer.add" | "peer.approve" | "peer.deny"
        // From a phone these cut the phone itself off, or open the PC.
        | "peer.setNetwork" | "peer.regenerateKey"
        // Who may use this PC as a phone is for the person at it: a phone neither lets another in nor cuts one off, itself included.
        | "phone.add" | "phone.setAccess" | "phone.rename" | "phone.remove" | "phone.ignore" => {
            CommandRight::Refused
        }

        _ => return None,
    };
    Some(right)
}

/// May a phone run `name`, a command the daemon answers itself? `Err` = the refusal to answer with.
pub(crate) fn may_run(name: &str) -> Result<(), CommandError> {
    match command(name) {
        Some(CommandRight::Allowed) => Ok(()),
        Some(CommandRight::Refused) => Err(refusal(name)),
        None => {
            tracing::error!(
                command = name,
                "a daemon command has no phone right — refused for phones"
            );
            Err(refusal(name))
        }
    }
}

fn refusal(name: &str) -> CommandError {
    CommandError::of(ErrorCode::Unsupported, format!("{name}: {ON_THE_PC_ONLY}"))
}

/// May a phone's command go any further? `ours` = the daemon answers this name itself. `shown` = the name as it may stand in a text.
pub(crate) fn may_send(name: &str, shown: &str, ours: bool) -> Result<(), CommandError> {
    if ours {
        return may_run(name);
    }
    // Another shell's name and nobody's are not told apart: a phone runs neither, and one registered a moment later must not slip through.
    Err(CommandError::of(
        ErrorCode::Unsupported,
        format!("'{shown}' is not a command of this daemon — a phone cannot run the PC app's own commands"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ★The table covers every command any crate linked into the daemon declares★ — a declaration without a row fails here.
    #[test]
    fn every_declared_command_is_classified() {
        let declared: Vec<&str> = engram_dashboard_command::command_specs()
            .map(|spec| spec.name)
            .collect();
        for family in [
            "agent.list",
            "library.list",
            "peer.list",
            "phone.list",
            "host.folders",
        ] {
            assert!(
                declared.contains(&family),
                "the declarations of every family are linked in: {family} is missing"
            );
        }
        let unclassified: Vec<&&str> = declared
            .iter()
            .filter(|name| command(name).is_none())
            .collect();
        assert!(
            unclassified.is_empty(),
            "decide what a phone may do with these (phone/rights.rs): {unclassified:?}"
        );
    }

    #[test]
    fn a_name_without_a_row_is_refused() {
        let refused = may_run("agent.spawnInto").expect_err("the PC shell's own name");
        assert_eq!(refused.code(), ErrorCode::Unsupported);
        assert!(refused.message().contains("agent.spawnInto"));
    }

    #[test]
    fn letting_others_in_and_the_network_stay_on_the_pc() {
        for name in [
            "peer.add",
            "peer.approve",
            "peer.deny",
            "peer.setNetwork",
            "peer.regenerateKey",
            "phone.add",
            "phone.setAccess",
            "phone.rename",
            "phone.remove",
            "phone.ignore",
        ] {
            assert_eq!(
                may_run(name).expect_err(name).code(),
                ErrorCode::Unsupported,
                "{name}"
            );
        }
        for name in [
            "agent.spawn",
            "library.emptyTrash",
            "peer.remove",
            "phone.list",
        ] {
            assert!(may_run(name).is_ok(), "{name}");
        }
    }

    /// ADR-0581: a phone that may delete may first see what the delete will do.
    #[test]
    fn a_phone_may_delete_in_the_library_and_ask_what_it_would_do() {
        for name in ["library.delete", "library.deletePlan"] {
            assert!(may_run(name).is_ok(), "{name}");
        }
    }
}

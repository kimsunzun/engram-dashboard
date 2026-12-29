//! Handlers of the `library.*` file and trash commands: move, rename, copy, delete and its preview, the trash list, the restores and the
//! emptying. The agents named in an answer = `answers.rs`, a refusal's code = `refusals.rs`.
//! What an answer is made of (no second body, nothing read back) = head of `library_commands.rs`.
// ADR-0384

use engram_dashboard_command::CommandError;

use super::answers::{agent_refs, named_move, named_unfixed};
use super::port::{DeletePortAnswer, LibraryCommandHost};
use super::refusals::refusal_error;
use crate::commands::{
    reject_blanks, AgentCommandHost, Blank, LibraryCopyArgs, LibraryCopyOk, LibraryDeleteArgs,
    LibraryDeleteOk, LibraryDeletePlanArgs, LibraryDeletePlanOk, LibraryEmptyTrashArgs,
    LibraryEmptyTrashOk, LibraryListTrashOk, LibraryMoveArgs, LibraryMoveOk, LibraryRenameArgs,
    LibraryRenameOk, LibraryRestoreArgs, LibraryRestoreDefaultArgs, LibraryRestoreDefaultOk,
    LibraryRestoreDeletedDefaultsArgs, LibraryRestoreDeletedDefaultsOk, LibraryRestoreOk,
};

pub(super) fn verb_move(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: LibraryMoveArgs,
) -> Result<LibraryMoveOk, CommandError> {
    let plan_digest = args.plan_digest.as_deref();
    reject_blanks(&[
        (
            "to_folder",
            Some(args.to_folder.as_str()),
            Blank::NeedsValue,
        ),
        ("plan_digest", plan_digest, Blank::OrOmit),
    ])?;
    let answer = library
        .move_items(
            &args.paths,
            &args.to_folder,
            args.on_conflict,
            args.yes.unwrap_or(false),
            args.detach_refs.unwrap_or(false),
            plan_digest,
            args.root_generation,
        )
        .map_err(|refusal| refusal_error("library.move", refusal))?;
    Ok(named_move(host, answer))
}

pub(super) fn verb_rename(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: LibraryRenameArgs,
) -> Result<LibraryRenameOk, CommandError> {
    let plan_digest = args.plan_digest.as_deref();
    reject_blanks(&[
        ("path", Some(args.path.as_str()), Blank::NeedsValue),
        ("name", Some(args.name.as_str()), Blank::NeedsValue),
        ("plan_digest", plan_digest, Blank::OrOmit),
    ])?;
    let answer = library
        .rename(
            &args.path,
            &args.name,
            args.yes.unwrap_or(false),
            args.detach_refs.unwrap_or(false),
            plan_digest,
            args.root_generation,
        )
        .map_err(|refusal| refusal_error("library.rename", refusal))?;
    Ok(named_move(host, answer).into())
}

pub(super) fn verb_copy(
    library: &dyn LibraryCommandHost,
    args: LibraryCopyArgs,
) -> Result<LibraryCopyOk, CommandError> {
    reject_blanks(&[(
        "to_folder",
        Some(args.to_folder.as_str()),
        Blank::NeedsValue,
    )])?;
    library
        .copy_items(
            &args.paths,
            &args.to_folder,
            args.on_conflict,
            args.root_generation,
        )
        .map_err(|refusal| refusal_error("library.copy", refusal))
}

pub(super) fn verb_delete(
    host: &dyn AgentCommandHost,
    library: &dyn LibraryCommandHost,
    args: LibraryDeleteArgs,
) -> Result<LibraryDeleteOk, CommandError> {
    let plan_digest = args.plan_digest.as_deref();
    reject_blanks(&[("plan_digest", plan_digest, Blank::OrOmit)])?;
    let DeletePortAnswer {
        items,
        detached,
        detached_exact,
        written,
        skipped,
        agents,
        stopped,
        unfixed,
        new_agent_preset,
    } = library
        .delete(
            &args.paths,
            args.yes.unwrap_or(false),
            args.detach_refs.unwrap_or(false),
            plan_digest,
            args.root_generation,
        )
        .map_err(|refusal| refusal_error("library.delete", refusal))?;
    let roster = host.roster();
    Ok(LibraryDeleteOk {
        items,
        detached,
        detached_exact,
        written,
        skipped,
        agents: agent_refs(&roster, agents),
        stopped,
        unfixed: unfixed.map(|left| named_unfixed(&roster, left)),
        new_agent_preset,
    })
}

// ADR-0581 decision 3
pub(super) fn verb_delete_plan(
    library: &dyn LibraryCommandHost,
    args: LibraryDeletePlanArgs,
) -> Result<LibraryDeletePlanOk, CommandError> {
    library
        .plan_delete(&args.paths, args.root_generation)
        .map_err(|refusal| refusal_error("library.deletePlan", refusal))
}

pub(super) fn verb_list_trash(
    library: &dyn LibraryCommandHost,
) -> Result<LibraryListTrashOk, CommandError> {
    library
        .list_trash()
        .map_err(|refusal| refusal_error("library.listTrash", refusal))
}

pub(super) fn verb_restore(
    library: &dyn LibraryCommandHost,
    args: LibraryRestoreArgs,
) -> Result<LibraryRestoreOk, CommandError> {
    library
        .restore(
            &args.rows,
            args.keep_both.unwrap_or(false),
            args.root_generation,
        )
        .map_err(|refusal| refusal_error("library.restore", refusal))
}

pub(super) fn verb_restore_default(
    library: &dyn LibraryCommandHost,
    args: LibraryRestoreDefaultArgs,
) -> Result<LibraryRestoreDefaultOk, CommandError> {
    library
        .restore_default(&args.path, args.root_generation)
        .map_err(|refusal| refusal_error("library.restoreDefault", refusal))
}

pub(super) fn verb_restore_deleted_defaults(
    library: &dyn LibraryCommandHost,
    args: LibraryRestoreDeletedDefaultsArgs,
) -> Result<LibraryRestoreDeletedDefaultsOk, CommandError> {
    library
        .restore_deleted_defaults(args.root_generation)
        .map_err(|refusal| refusal_error("library.restoreDeletedDefaults", refusal))
}

pub(super) fn verb_empty_trash(
    library: &dyn LibraryCommandHost,
    args: LibraryEmptyTrashArgs,
) -> Result<LibraryEmptyTrashOk, CommandError> {
    library
        .empty_trash(
            args.bundles.as_deref().unwrap_or_default(),
            args.rows.as_deref().unwrap_or_default(),
        )
        .map_err(|refusal| refusal_error("library.emptyTrash", refusal))
}

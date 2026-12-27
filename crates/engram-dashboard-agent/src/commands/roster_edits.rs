use engram_dashboard_command::{CommandError, ErrorCode};

use super::args::{reject_blanks, Blank};
use super::harness_choice::door_id;
use super::host::{AgentCommandHost, RosterChanged};
use super::new_agent::create_error;
use super::resolve::{current_name, not_found, resolve};
use super::store_errors::store_refusal;
use super::{
    AgentDuplicateArgs, AgentDuplicateOk, AgentMoveArgs, AgentMoveOk, AgentRenameArgs,
    AgentRenameOk, AgentSetWorkspaceArgs, AgentSetWorkspaceOk,
};
use crate::harness_lookup::HarnessLookup;
use crate::launch::Reason;
use crate::library_commands::{coded_error, refusal_error, PortClass, PortRefusal};
use crate::manager::{RenameOutcome, WorkspaceRefusal};
use crate::profile::{AgentLaunch, Reparent, KEPT_CHILDREN_REFUSAL, KEPT_PARENT_REFUSAL};
use crate::types::{
    AgentId, PtyError, AGENT_STATE_SLEEPING, RENAME_OUTCOME_RENAMED, RENAME_OUTCOME_UNCHANGED,
};

pub(super) fn verb_rename(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    args: AgentRenameArgs,
) -> Result<AgentRenameOk, CommandError> {
    let (token, name) = (args.target.as_str(), args.name.as_str());
    reject_blanks(&[
        ("target", Some(token), Blank::NeedsValue),
        ("name", Some(name), Blank::NeedsValue),
    ])?;
    let id = resolve(host, token)?.id;
    // ★A rename the store did not accept is an error without notification★ — the name is unchanged, so there is no change to announce
    //   (ADR-0291 D3).
    let outcome = host
        .rename_agent(id, Some(name.to_string()))
        .map_err(|e| match e {
            PtyError::Store(error) => store_refusal("rename", &error, |reason| {
                format!("could not rename '{token}': {reason} — the name was left as it is")
            }),
            other => CommandError::internal(format!("could not rename '{token}': {other}")),
        })?;
    // ★The four outcomes are not mashed★: the settled name · no change since it already holds that family · absent · name space exhausted.
    //   The first two are successes but different facts, so they are carried split by outcome.
    match outcome {
        RenameOutcome::Renamed(committed) => {
            notify.roster_changed();
            Ok(AgentRenameOk {
                agent_id: id.to_string(),
                name: committed,
                outcome: RENAME_OUTCOME_RENAMED.to_string(),
            })
        }
        RenameOutcome::Unchanged(kept) => {
            notify.roster_changed();
            Ok(AgentRenameOk {
                agent_id: id.to_string(),
                name: kept,
                outcome: RENAME_OUTCOME_UNCHANGED.to_string(),
            })
        }
        RenameOutcome::NotFound => Err(not_found(token)),
        RenameOutcome::Exhausted => Err(CommandError::of(
            ErrorCode::Conflict,
            format!("every numbered variant of that name is taken, so '{token}' was left as it is"),
        )),
    }
}

pub(super) fn verb_move(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    args: AgentMoveArgs,
) -> Result<AgentMoveOk, CommandError> {
    let token = args.target.as_str();
    // ★Absence is not 「no parent given, so detach」★ — detaching to root is the instruction `null`; folding absence would let one typo
    //   field run as a hierarchy release.
    // ★Absence over the wire cannot get here★ — the declaration macro puts no `#[serde(default)]` on this field, so deserialization
    //   rejects it with `missing field`; this branch is for code building the arguments directly.
    let Some(parent_token) = args.parent.as_ref() else {
        return Err(CommandError::invalid_argument(
            "move needs parent: a name/id to move under, or null to move it back to the top level",
        ));
    };
    let parent_token = parent_token.as_deref();
    // ★The recovery path of `parent` differs from other fields★ — answering a blank value only with 「fill in a value」 would hide, in this
    //   branch alone, the `null` branch (detach to top level) the absence text tells about. Rejecting only this field first would **hide
    //   the sibling**:
    //   with both blank the caller would hear about `target` only on the next trip. Both demands stand in the same check, different
    //   guidance per field, at once.
    reject_blanks(&[
        ("target", Some(token), Blank::NeedsValue),
        (
            "parent",
            parent_token,
            Blank::OrElse("a name/id to move under, or null to move it back to the top level"),
        ),
    ])?;
    let child = resolve(host, token)?;
    let parent = match parent_token {
        None => None,
        Some(p) => Some(resolve(host, p)?.id),
    };
    // ★A move the store did not accept is an error without notification★ — the hierarchy is unchanged, so there is no change to announce
    //   (ADR-0291 D3).
    let moved = host.reparent_agent(child.id, parent).map_err(|e| match e {
        PtyError::Store(error) => store_refusal("move", &error, |reason| {
            format!("could not move '{token}': {reason} — it was left where it was")
        }),
        other => CommandError::internal(format!("could not move '{token}': {other}")),
    })?;
    // ADR-0485: the two refusals the roster cannot explain — they come from agents this build does not show.
    let unseen = match moved {
        Reparent::RefusedForKeptChildren => Some(KEPT_CHILDREN_REFUSAL),
        Reparent::RefusedForKeptParent => Some(KEPT_PARENT_REFUSAL),
        Reparent::Moved | Reparent::Refused => None,
    };
    if let Some(why) = unseen {
        return Err(CommandError::of(
            ErrorCode::Conflict,
            format!("'{token}' cannot go there. {why}"),
        ));
    }
    if moved != Reparent::Moved {
        // ★`Refused` alone does not tell the reason★: the resolved target may have vanished in between (NOT_FOUND) or the tree structure
        //   refused it (CONFLICT) — different remedies, so the roster is looked at again (the reason list corresponds line by line to the
        //   refusal
        //   conditions of `ProfileRegistry::try_reparent`).
        // ★Name the side that vanished★: naming the child whichever vanished would, when only the parent vanished, tell the caller an
        //   agent that **is there** is missing.
        let roster = host.roster();
        let gone = |id: AgentId| !roster.iter().any(|row| row.id == id);
        if gone(child.id) {
            return Err(not_found(token));
        }
        // If parent is Some, parent_token is Some too (the match above makes the two together).
        if let Some((parent_token, parent_id)) = parent_token.zip(parent) {
            if gone(parent_id) {
                return Err(not_found(parent_token));
            }
        }
        return Err(CommandError::of(
            ErrorCode::Conflict,
            format!(
                "'{token}' cannot go there. The tree is one level deep, so: an agent cannot be its own parent; the new parent must itself be top-level; and the agent being moved must not already have children."
            ),
        ));
    }
    notify.roster_changed();
    // ★This response is **not** a one-moment snapshot (a scope left knowingly)★: the name is read from the roster after applying and
    //   `parent` is **the value this call instructed**, so a concurrent move can make 「current name + the parent this call attached」 a
    //   combination
    //   never simultaneously true — still **not false**: the requested move was applied, which is all this answer states. An atomic
    //   snapshot would need an API where the manager returns the post-apply state — not decided here. Likewise **a target that vanished
    //   after applying is
    //   also `Ok`**.
    Ok(AgentMoveOk {
        agent_id: child.id.to_string(),
        // ★The name is read again from the roster **after** applying★: the resolve-time value could, after a rename committed in between,
        //   make the response 「old name + new parent」, **a combination that never existed** (the caller types the next command with that name).
        //   Cost: one roster lookup on the success path.
        // ★If unreadable, fall back to the resolve-time name — not an empty string★: a nameless row as a success response would be read by
        //   the caller's decider as "an unreadable response".
        name: current_name(host, child.id).unwrap_or(child.name),
        parent: parent.map(|p| p.to_string()),
    })
}

/// `agent.setWorkspace`'s refusal codes — args `{cwd, why}` and `{reason}`.
// ADR-0386
pub const WORKSPACE_NOT_FOUND: &str = "workspace-not-found";
pub const WORKSPACE_LOCKED: &str = "workspace-locked";
/// The `workspace-locked` reason when another working-folder change holds the agent.
pub const WORKSPACE_CHANGING: &str = "changing";

// ADR-0321
// ADR-0386
pub(super) fn verb_set_workspace(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    args: AgentSetWorkspaceArgs,
) -> Result<AgentSetWorkspaceOk, CommandError> {
    let (token, cwd) = (args.target.as_str(), args.cwd.as_str());
    reject_blanks(&[
        ("target", Some(token), Blank::NeedsValue),
        ("cwd", Some(cwd), Blank::NeedsValue),
    ])?;
    let id = resolve(host, token)?.id;
    // A refusal changed nothing, so there is nothing to announce.
    let set = host
        .set_workspace(id, cwd)
        .map_err(|refusal| workspace_refusal(token, refusal))?;
    // ADR-0386: the tree shows the folder.
    notify.roster_changed();
    Ok(AgentSetWorkspaceOk {
        agent_id: id.to_string(),
        name: set.name,
        cwd: set.cwd,
    })
}

/// A `agent.setWorkspace` refusal as a command error — the coded ones in the `{code, args}` shape every coded refusal
/// carries ([`coded_error`]), an agent gone as the resolver's `NOT_FOUND`. A refusal that clears by itself — a stat
/// that timed out, a share not reachable, a launch preparing, another change — carries the retry directive; one only
/// a different call or a different state fixes (not absolute, missing, running, conversed) does not.
// ADR-0386 decision 14: the clearable ones answer `AfterCondition`, as the library's do.
// ADR-0387
fn workspace_refusal(token: &str, refusal: WorkspaceRefusal) -> CommandError {
    const COMMAND: &str = "agent.setWorkspace";
    let coded = |class: PortClass, code: &str, args: serde_json::Value, clearable: bool| {
        let reason = Reason {
            code: code.to_owned(),
            args,
            line: None,
        };
        coded_error(COMMAND, class, &reason, clearable)
    };
    match refusal {
        WorkspaceRefusal::FolderNotFound { cwd, why } => {
            let clearable =
                why == crate::launch::STAT_TIMED_OUT || why == crate::launch::SHARE_NOT_REACHABLE;
            coded(
                PortClass::InvalidArgument,
                WORKSPACE_NOT_FOUND,
                serde_json::json!({ "cwd": cwd, "why": why }),
                clearable,
            )
        }
        WorkspaceRefusal::Locked(lock) => coded(
            PortClass::Conflict,
            WORKSPACE_LOCKED,
            serde_json::json!({ "reason": lock.word() }),
            lock == crate::profile_edit::WorkspaceLock::Preparing,
        ),
        WorkspaceRefusal::Changing => coded(
            PortClass::Conflict,
            WORKSPACE_LOCKED,
            serde_json::json!({ "reason": WORKSPACE_CHANGING }),
            true,
        ),
        WorkspaceRefusal::NotFound => not_found(token),
        WorkspaceRefusal::Store(error) => refusal_error(COMMAND, PortRefusal::Store(error)),
    }
}

/// A creation door (④ of the doors header in `harness_choice.rs`): the original's harness must be one the registry accepts now; a `Program` original is
/// refused by its kind.
// ADR-0386
// ADR-0441
// ADR-0448
pub(super) fn verb_duplicate(
    host: &dyn AgentCommandHost,
    notify: &dyn RosterChanged,
    harnesses: &dyn HarnessLookup,
    args: AgentDuplicateArgs,
) -> Result<AgentDuplicateOk, CommandError> {
    let token = args.target.as_str();
    reject_blanks(&[("target", Some(token), Blank::NeedsValue)])?;
    let id = resolve(host, token)?.id;
    let original = host.agent_snapshot(id).ok_or_else(|| not_found(token))?;
    // ADR-0448 decision 4: both refusals stood on the removed policy before — kept by name, before the host is called.
    match &original.command {
        AgentLaunch::Program { .. } => {
            return Err(CommandError::invalid_argument(format!(
                "agent '{token}' runs a plain program, not an agent harness, so it cannot be duplicated — nothing was created"
            )));
        }
        AgentLaunch::Harness { harness, .. } => {
            door_id(harnesses, harness)?;
        }
    }
    let copy = host.duplicate_agent(id).map_err(|e| match e {
        PtyError::NotFound(_) => not_found(token),
        other => create_error(other, &original.cwd.to_string_lossy()),
    })?;
    notify.roster_changed();
    Ok(AgentDuplicateOk {
        agent_id: copy.id.to_string(),
        name: copy.canonical_name_when_live(),
        state: AGENT_STATE_SLEEPING.to_string(),
    })
}

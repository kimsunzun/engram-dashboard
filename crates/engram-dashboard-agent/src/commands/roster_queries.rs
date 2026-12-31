use engram_dashboard_command::CommandError;

use super::args::is_blank;
use super::host::AgentCommandHost;
use super::resolve::{resolve_in, state_of};
use super::{
    AgentListOk, AgentResolveArgs, AgentResolveOk, AgentRow, ResolvedAgentRow, RosterStoreRow,
    StoreRefusalWord, StoreStateWord, StoreStatusRow,
};
use crate::profile::{Refusal, StoreStatus};
use crate::types::AGENT_STATE_LIVE;

// The shell reads `agents[].id` and `agents[].name` of this answer for its tab names (`agent_list_names` in
//   `src-tauri/src/daemon_client/connection.rs`) without depending on this crate — renaming either field still compiles, and the shell then drops every answer (logged).
pub(super) fn verb_list(host: &dyn AgentCommandHost) -> Result<AgentListOk, CommandError> {
    // ★Everything is built from one roster lookup★: name · liveness · cwd · hierarchy must come from the same snapshot for the rows within
    //   one response
    //   to be consistent.
    let agents = host
        .roster()
        .into_iter()
        .map(|row| AgentRow {
            id: row.id.to_string(),
            name: row.canonical_name,
            state: state_of(row.live.as_ref()).to_string(),
            cwd: row.cwd,
            parent: row.parent.map(|p| p.to_string()),
            failed: row.failed,
        })
        .collect();
    // Not a value at the same moment as the roster sheet — the store state is as of the last save attempt, so it only matches that well to
    //   begin with.
    let store = host.store_status();
    Ok(AgentListOk {
        agents,
        store: RosterStoreRow {
            agents: store_status_row(store),
        },
    })
}

// The cap of TRD S28 §6.
pub(super) const RESOLVE_TARGETS_MAX: usize = 8;

// ADR-0307
pub(super) fn verb_resolve(
    host: &dyn AgentCommandHost,
    args: AgentResolveArgs,
) -> Result<AgentResolveOk, CommandError> {
    let count = args.targets.len();
    if !(1..=RESOLVE_TARGETS_MAX).contains(&count) {
        return Err(CommandError::invalid_argument(format!(
            "targets takes 1 to {RESOLVE_TARGETS_MAX} agent names or ids, got {count}"
        )));
    }
    // Blank words are all gathered and emitted at once — the head is only the first position, so the rest are appended at the end of the text.
    let blanks: Vec<usize> = args
        .targets
        .iter()
        .enumerate()
        .filter(|(_, target)| is_blank(Some(target)))
        .map(|(index, _)| index)
        .collect();
    if let Some((&first, rest)) = blanks.split_first() {
        let mut message = "blank value — an empty argument is usually an unset shell variable; every target needs an agent name or id".to_string();
        if !rest.is_empty() {
            let others: Vec<String> = rest
                .iter()
                .map(|index| format!("targets[{index}]"))
                .collect();
            message.push_str(&format!(" (also blank: {})", others.join(", ")));
        }
        return Err(target_failure(
            first,
            CommandError::invalid_argument(message),
        ));
    }
    // ★Resolve everything with one roster sheet★ — reading again per word would have the lines within one answer see the roster at
    //   different moments.
    let roster = host.roster();
    let mut agents = Vec::with_capacity(count);
    for (index, target) in args.targets.into_iter().enumerate() {
        let resolved =
            resolve_in(&roster, &target).map_err(|error| target_failure(index, error))?;
        let live = roster
            .iter()
            .find(|row| row.id == resolved.id)
            .is_some_and(|row| state_of(row.live.as_ref()) == AGENT_STATE_LIVE);
        agents.push(ResolvedAgentRow {
            target,
            id: resolved.id.to_string(),
            name: resolved.name,
            live,
        });
    }
    Ok(AgentResolveOk { agents })
}

/// Puts the head `targets[i]: ` of that position on a failure caused by one word — the code and retry are left as is.
// ADR-0307
fn target_failure(index: usize, mut error: CommandError) -> CommandError {
    let message = format!("targets[{index}]: {}", error.message());
    error.set_message(message);
    error
}

/// Spreads the store state (a tag enum carrying a reason) into a word + optional fields.
// ADR-0291 R17 (D6)
pub(super) fn store_status_row(status: StoreStatus) -> StoreStatusRow {
    let (state, refusal) = match status {
        StoreStatus::Writable => (StoreStateWord::Writable, None),
        StoreStatus::ReadOnly(refusal) => (StoreStateWord::ReadOnly, Some(refusal)),
        StoreStatus::Refusing(refusal) => (StoreStateWord::Refusing, Some(refusal)),
    };
    StoreStatusRow {
        state,
        reason: refusal.map(|refusal| match refusal {
            Refusal::Newer { .. } => StoreRefusalWord::Newer,
            Refusal::Unreadable => StoreRefusalWord::Unreadable,
        }),
        file_version: match refusal {
            Some(Refusal::Newer { found }) => Some(found),
            _ => None,
        },
    }
}

use engram_dashboard_command::{CommandError, ErrorCode};

use super::host::{AgentCommandHost, AgentRosterRow};
use crate::types::{
    AgentId, AgentStatus, AGENT_STATE_LIVE, AGENT_STATE_PREPARING, AGENT_STATE_SLEEPING,
};

pub(super) fn current_name(host: &dyn AgentCommandHost, id: AgentId) -> Option<String> {
    host.roster()
        .into_iter()
        .find(|row| row.id == id)
        .map(|row| row.canonical_name)
}

/// **The single mapping** of state → wire vocabulary; the predicate is [`AgentStatus::is_live`] alone (ADR-0116).
///
/// ★No literal baked in (it diverged here)★: a change verb baking `"live"` would report an agent that dies right after waking (ADR-0082 resume early exit) as alive by `spawn` and asleep by the next `list`, and the caller would write mail to a corpse.
pub(super) fn state_of(status: Option<&AgentStatus>) -> &'static str {
    match status {
        Some(s) if s.is_live() => AGENT_STATE_LIVE,
        // ADR-0475: not live — a third word, so a caller does not read a starting agent as asleep and start it again.
        Some(AgentStatus::Preparing { .. }) => AGENT_STATE_PREPARING,
        _ => AGENT_STATE_SLEEPING,
    }
}

/// Pointing token → one agent.
///
/// ★Rules (must be **the same** as the mail entry)★: ① an agent id match first — a *name* that looks like a UUID cannot hijack id pointing; ② then **exact** name match (case-sensitive · no prefix · no whitespace correction); ③ the same name two or more times → nobody chosen, refused.
/// ★Do not bring in a lenient resolver★: people and LLMs read the mail recipient token and the control pointing token as the same X; diverging resolution would make the agent that got the mail differ from the one renamed — guarded by the daemon crate's cross-check
/// test running [`resolve_in`].
// ADR-0132
pub(crate) fn resolve(
    host: &dyn AgentCommandHost,
    token: &str,
) -> Result<ResolvedAgent, CommandError> {
    resolve_in(&host.roster(), token)
}

/// The pure kernel of [`resolve`] — **the very resolution rule the control entry uses**.
///
/// ★Two reasons it is `pub`★: ① the daemon crate's cross-check test must run the real resolver to measure it is **the same rule** as the mail entry; taking the roster as an argument avoids imitating the whole `AgentCommandHost` and keeps no separate copy.
/// ② the daemon's input lease check (`control::commands::admit_input`) resolves the `target` of [`INPUT_AFFECTING`](super::INPUT_AFFECTING) commands **by the same rule** as the verb body; two resolvers would let the agent checked and the agent executed diverge.
/// ★The outcome is read by code★: absent = `NOT_FOUND` · same name two or more = `CONFLICT`. Both texts end with ` — candidates: a, b` (≤5 · sorted) — absent = names worth choosing (`none` if the roster is empty), same name = those ids. The text is prose, not a
/// contract (CLI · cross-check look only at the code).
// ADR-0132
// ADR-0155
// ADR-0231
// ADR-0307
pub fn resolve_in(roster: &[AgentRosterRow], token: &str) -> Result<ResolvedAgent, CommandError> {
    let found = |row: &AgentRosterRow| ResolvedAgent {
        id: row.id,
        name: row.canonical_name.clone(),
    };
    // ★Not compared in canonical spelling★: the daemon converts shell commands' agent fields (including the old `agent_id`) with this
    //   function (ADR-0308), so canonical-only matching would give old callers sending ids in other spellings (e.g. uppercase) `NOT_FOUND`.
    //   An id-shaped value not in the roster falls through to the name.
    if let Ok(id) = AgentId::parse_str(token) {
        if let Some(row) = roster.iter().find(|r| r.id == id) {
            return Ok(found(row));
        }
    }
    let same_name: Vec<&AgentRosterRow> = roster
        .iter()
        .filter(|r| r.canonical_name == token)
        .collect();
    match same_name.as_slice() {
        [row] => Ok(found(row)),
        [] => Err(CommandError::not_found(with_candidates(
            not_found_message(token),
            name_candidates(roster, token),
        ))),
        rows => {
            let mut ids: Vec<String> = rows.iter().map(|row| row.id.to_string()).collect();
            ids.sort_unstable();
            ids.truncate(CANDIDATES_MAX);
            Err(CommandError::of(
                ErrorCode::Conflict,
                with_candidates(
                    format!(
                        "more than one agent is called '{token}', so this command would have to guess — use the agent id instead; the roster listing shows both"
                    ),
                    ids,
                ),
            ))
        }
    }
}

// The cap of TRD S28 §5-3.
const CANDIDATES_MAX: usize = 5;

/// Name candidates for a missing word — names containing it (case-insensitive) if any, otherwise the first ones of all in name order; the same name once.
// ★Sorted★: the roster's row order is not fixed (asleep rows come from a new HashMap each time — `AgentManager::roster`); cutting in that
//   order would give the same request different candidates each call.
fn name_candidates(roster: &[AgentRosterRow], token: &str) -> Vec<String> {
    let mut names: Vec<&str> = roster
        .iter()
        .map(|row| row.canonical_name.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    let folded = token.to_lowercase();
    let containing: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| name.to_lowercase().contains(&folded))
        .collect();
    let picked = if containing.is_empty() {
        names
    } else {
        containing
    };
    picked
        .into_iter()
        .take(CANDIDATES_MAX)
        .map(str::to_string)
        .collect()
}

/// `none` if there are no candidates (an empty roster) — dropping the tail would make 「no candidates」 indistinguishable from 「a text that carries no candidates」.
fn with_candidates(message: String, candidates: Vec<String>) -> String {
    if candidates.is_empty() {
        return format!("{message} — candidates: none");
    }
    format!("{message} — candidates: {}", candidates.join(", "))
}

/// The agent the pointing pointed at — the id and **the name the roster said at that time**.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAgent {
    pub id: AgentId,
    pub name: String,
}

pub(super) fn not_found(token: &str) -> CommandError {
    CommandError::not_found(not_found_message(token))
}

pub(super) fn not_found_message(token: &str) -> String {
    format!(
        "no agent called '{token}' — names are matched exactly, with no case-folding, prefixes or trimming; the roster listing shows the names in use"
    )
}

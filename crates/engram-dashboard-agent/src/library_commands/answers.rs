//! The port's answers as the declared command answers: one shape moved into another, and the agents named. An answer is
//! mapped as its body built it (head of `library_commands.rs`).
//!
//! - **The port answers agents by id only.** `library.read`, `library.move` / `rename` and `library.delete` name them
//!   from one roster read and drop an id the roster no longer holds (a delete's plan — in a `CONFLICT` or as
//!   `library.deletePlan` answers it — carries the names the library judged its agents by, and passes through); the
//!   agent-preset commands name the agent from the `target` resolution (an agent-preset edit never renames). `library.referenceGraph` hands the port the ids of the one roster read it resolves `target`
//!   by and names its agent nodes from it (ADR-0427 — `library_verbs.rs` `named_graph`).
// ADR-0384
// ADR-0386

use super::port::{AgentPresetsPortView, MovePortAnswer, UnfixedPort};
use crate::commands::{
    AgentCommandHost, AgentDetachPresetOk, AgentPresetsOk, AgentPresetsView, AgentRefRow,
    AgentReorderPresetsOk, AgentRosterRow, LibraryAddMountOk, LibraryMoveOk,
    LibraryRelocateMountOk, LibraryRemoveMountOk, LibraryRenameMountOk, LibraryRenameOk,
    LibraryStatusOk, NewAgentPresetRow, PathReasonRow, PointingRow, PresetGetOk, PresetRemoveOk,
    PresetReorderOk, PresetSaveOk, PresetView, ProblemItemRow, ProblemRow, RelinkPairRow,
    RelinkStopRow, UnfixedRow,
};
use crate::launch::BlockReason;
use crate::types::AgentId;

/// The answers of the mount commands carry [`LibraryStatusOk`]'s fields. ★Moved by destructuring (without `..`)★ — if
/// either side gains a field, compilation stops here.
// ADR-0400 decision 7
impl From<LibraryStatusOk> for LibraryRelocateMountOk {
    fn from(status: LibraryStatusOk) -> Self {
        let LibraryStatusOk {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
        } = status;
        Self {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
        }
    }
}

impl LibraryAddMountOk {
    /// The status after the add and what already points at the name (see [`LibraryRelocateMountOk`]'s `From`).
    pub fn of(status: LibraryStatusOk, already_pointing: PointingRow) -> Self {
        let LibraryStatusOk {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
        } = status;
        Self {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
            already_pointing,
        }
    }
}

impl LibraryRenameMountOk {
    /// The status after the rename and what it did (see [`LibraryRelocateMountOk`]'s `From`).
    pub fn of(
        status: LibraryStatusOk,
        fixed: Vec<RelinkPairRow>,
        written: Vec<String>,
        skipped: Vec<PathReasonRow>,
        stopped: Option<RelinkStopRow>,
        already_pointing: PointingRow,
        new_agent_preset: Option<NewAgentPresetRow>,
    ) -> Self {
        let LibraryStatusOk {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
        } = status;
        Self {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
            fixed,
            written,
            skipped,
            stopped,
            already_pointing,
            new_agent_preset,
        }
    }
}

impl LibraryRemoveMountOk {
    /// The status after the removal, what now points at the name and the outcome word (see
    /// [`LibraryRelocateMountOk`]'s `From`).
    pub fn of(status: LibraryStatusOk, now_absent: PointingRow, outcome: &str) -> Self {
        let LibraryStatusOk {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
        } = status;
        Self {
            daemon_id,
            mounts,
            config,
            config_why,
            suggested_new,
            root_generation,
            now_absent,
            outcome: outcome.to_owned(),
        }
    }
}

/// The answers of `preset.get` and of the preset edits that answer the view alone — their fields are the same as
/// [`PresetView`]. ★Moved by destructuring (without `..`)★ — if either side gains a field, compilation stops here.
macro_rules! from_preset_view {
    ($($ok:ident),* $(,)?) => {$(
        impl From<PresetView> for $ok {
            fn from(view: PresetView) -> Self {
                let PresetView {
                    path,
                    rev,
                    description,
                    presets,
                    instructions,
                    skills,
                    hooks,
                    settings,
                    folders,
                    conflicts,
                    problems,
                    notices,
                    agents,
                } = view;
                Self {
                    path,
                    rev,
                    description,
                    presets,
                    instructions,
                    skills,
                    hooks,
                    settings,
                    folders,
                    conflicts,
                    problems,
                    notices,
                    agents,
                }
            }
        }
    )*};
}

from_preset_view!(PresetGetOk, PresetRemoveOk, PresetReorderOk, PresetSaveOk);

/// The answers of `agent.presets` and of the agent-preset edits that answer the view alone — their fields are the same
/// as [`AgentPresetsView`]. ★Moved by destructuring (without `..`)★ — if either side gains a field, compilation stops
/// here.
macro_rules! from_agent_presets_view {
    ($($ok:ident),* $(,)?) => {$(
        impl From<AgentPresetsView> for $ok {
            fn from(view: AgentPresetsView) -> Self {
                let AgentPresetsView {
                    agent_id,
                    name,
                    default_preset,
                    presets,
                    cwd,
                    workspace_lock,
                    harness,
                    mode,
                    base_rev,
                    takes_presets,
                    folders,
                    conflicts,
                    problems,
                    notices,
                } = view;
                Self {
                    agent_id,
                    name,
                    default_preset,
                    presets,
                    cwd,
                    workspace_lock,
                    harness,
                    mode,
                    base_rev,
                    takes_presets,
                    folders,
                    conflicts,
                    problems,
                    notices,
                }
            }
        }
    )*};
}

from_agent_presets_view!(AgentPresetsOk, AgentDetachPresetOk, AgentReorderPresetsOk);

/// `library.rename` answers as `library.move` does. ★Moved by destructuring (without `..`)★ — if either side gains a
/// field, compilation stops here.
// ADR-0419
impl From<LibraryMoveOk> for LibraryRenameOk {
    fn from(moved: LibraryMoveOk) -> Self {
        let LibraryMoveOk {
            items,
            mapping,
            detached,
            detached_exact,
            written,
            skipped,
            trees,
            agents,
            stopped,
            unfixed,
            new_agent_preset,
        } = moved;
        Self {
            items,
            mapping,
            detached,
            detached_exact,
            written,
            skipped,
            trees,
            agents,
            stopped,
            unfixed,
            new_agent_preset,
        }
    }
}

/// The port's view named — `name` = the agent's name from the `target` resolution (an agent-preset edit never
/// renames; a rename by another caller in between shows the name as resolved). ★Destructured (without `..`)★ — a field added to the port view stops compilation here.
// ADR-0386
pub(super) fn named(view: AgentPresetsPortView, name: String) -> AgentPresetsView {
    let AgentPresetsPortView {
        agent_id,
        default_preset,
        presets,
        cwd,
        workspace_lock,
        harness,
        mode,
        base_rev,
        takes_presets,
        folders,
        conflicts,
        problems,
        notices,
    } = view;
    AgentPresetsView {
        agent_id: agent_id.to_string(),
        name,
        default_preset,
        presets,
        cwd,
        workspace_lock,
        harness,
        mode,
        base_rev,
        takes_presets,
        folders,
        conflicts,
        problems,
        notices,
    }
}

/// A launch-block reason as the declared row — the row [`crate::launch::LaunchBlocked::to_args`] builds, with the keys
/// it leaves out sent as `null` (the command macro's `Option` has no skip).
// ADR-0386
pub fn problem_row(reason: BlockReason) -> ProblemRow {
    let (kind, item, via, items, reason) = match reason {
        BlockReason::Missing { item, via, reason } => {
            ("missing", Some(item), Some(via), None, reason)
        }
        BlockReason::Broken { item, via, reason } => {
            ("broken", Some(item), Some(via), None, reason)
        }
        BlockReason::Conflict { reason, items } => {
            let items = items
                .into_iter()
                .map(|(item, via)| ProblemItemRow { item, via })
                .collect();
            ("conflict", None, None, Some(items), reason)
        }
        BlockReason::LibraryUnavailable { reason } => {
            ("library_unavailable", None, None, None, reason)
        }
    };
    ProblemRow {
        kind: kind.to_owned(),
        item,
        via,
        items,
        code: reason.code,
        args: reason.args,
        line: reason.line,
    }
}

/// A move's port answer with its agents named. ★Destructured (without `..`)★ — a field added to the port answer stops
/// compilation here.
// ADR-0419
pub(super) fn named_move(host: &dyn AgentCommandHost, answer: MovePortAnswer) -> LibraryMoveOk {
    let roster = host.roster();
    let MovePortAnswer {
        items,
        mapping,
        detached,
        detached_exact,
        written,
        skipped,
        trees,
        agents,
        stopped,
        unfixed,
        new_agent_preset,
    } = answer;
    LibraryMoveOk {
        items,
        mapping,
        detached,
        detached_exact,
        written,
        skipped,
        trees,
        agents: agent_refs(&roster, agents),
        stopped,
        unfixed: unfixed.map(|left| named_unfixed(&roster, left)),
        new_agent_preset,
    }
}

pub(super) fn named_unfixed(roster: &[AgentRosterRow], left: UnfixedPort) -> UnfixedRow {
    let UnfixedPort {
        presets,
        agents,
        new_agent_preset,
    } = left;
    UnfixedRow {
        presets,
        agents: agent_refs(roster, agents),
        new_agent_preset,
    }
}

/// `ids` named from `roster` (one read), in their order — an id the roster no longer holds is dropped: there is no name
/// to give it.
// ADR-0386
pub(super) fn agent_refs(roster: &[AgentRosterRow], ids: Vec<AgentId>) -> Vec<AgentRefRow> {
    ids.into_iter()
        .filter_map(|id| {
            roster
                .iter()
                .find(|row| row.id == id)
                .map(|row| AgentRefRow {
                    id: id.to_string(),
                    name: row.canonical_name.clone(),
                })
        })
        .collect()
}

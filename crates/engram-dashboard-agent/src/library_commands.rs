//! `library.*`, `preset.*` and agent-preset handlers — the port asset-library implements ([`LibraryCommandHost`]) and
//! the one mapping of a port refusal onto a command error ([`refusal_error`]). The declarations are in the one
//! `declare_commands!` block of `commands.rs` (one block per module); `agent.new` judges its `presets` through the
//! same port ([`LibraryCommandHost::judge_new_presets`]) and inserts the agent only while
//! [`LibraryCommandHost::change_number`] still answers the number that judgement was made at, judging again
//! otherwise (ADR-0400 decision 18).
//!
//! ## Rules (invariants)
//!
//! - **Answers are mapped as the bodies built them** — nothing here, in no file of `library_commands/`, calls a second
//!   body or reads back (ADR-0384).
//!
//! The other rules stand at the head of the file whose code they govern: `port.rs` (what crosses the port), `answers.rs`
//! (agents cross by id and get their names), `refusals.rs` (what a refusal leaves behind and its bus code). The handlers
//! are in `library_verbs.rs`, `file_verbs.rs`, `preset_verbs.rs` and `agent_preset_verbs.rs`; `table.rs` plugs them into
//! the command table. All in `library_commands/`.
// ADR-0384
// ADR-0386

mod agent_preset_verbs;
mod answers;
#[cfg(test)]
pub(crate) mod fake;
mod file_verbs;
mod library_verbs;
mod port;
mod preset_verbs;
mod refusals;
mod table;
#[cfg(test)]
mod tests;

pub use answers::problem_row;
pub use port::{
    agent_node_id, AgentAttachPortAnswer, AgentPresetsPortView, DeletePortAnswer, GraphFocus,
    LibraryCommandHost, LibraryReadView, MovePortAnswer, NewAgentPresets, PortClass, PortRefusal,
    PresetCandidates, PresetDraftInput, PresetEntries, PresetSection, ReferenceGraphPortView,
    RosterSummaryPortRow, UnfixedPort, REMOVE_OUTCOME_REMOVED, REMOVE_OUTCOME_SAVED_ONLY,
    SEVERITY_BLOCKED, SEVERITY_NONE, SEVERITY_WARNING,
};
pub use preset_verbs::{tag_key_fix, ENTRY_LISTS, TAG_KEY_RENAMED};
pub(crate) use refusals::{coded_error, refusal_error};
pub use refusals::{relink_stop_row, PROFILE_STORE_REFUSED, RETRY_AFTER_CONDITION};
pub(crate) use table::insert;

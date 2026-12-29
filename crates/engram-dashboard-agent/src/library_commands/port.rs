//! The port asset-library implements ([`LibraryCommandHost`]) and the types that cross it.
//!
//! - **The port speaks this crate's types.** Its methods take the spellings the caller typed and answer the declared
//!   rows or a [`PortRefusal`]; asset-library parses the spellings (a path that is not a library path refuses there,
//!   `item-path-invalid`) and converts its own refusal 1:1. Bus codes are chosen in `refusals.rs`, never there.
//! - Agents cross by id only: a view here has no agent name, and how the handlers name them = `answers.rs`. A delete's plan
//!   is the exception, in a refusal and in `plan_delete`: it carries the names the library judged them by.
// ADR-0379
// ADR-0386

use crate::commands::{
    AgentFolderRow, AgentOutputFormat, DeleteItemRow, FileTextRow, GitTreeRow, GraphEdgeRow,
    GraphNodeRow, LaunchNoticeRow, LibraryAddMountOk, LibraryCopyOk, LibraryDeletePlanOk,
    LibraryEmptyTrashOk, LibraryFoldersOk, LibraryKind, LibraryListOk, LibraryListTrashOk,
    LibraryNewFileKind, LibraryOnConflict, LibraryRefreshOk, LibraryRelinkOk, LibraryRemoveMountOk,
    LibraryRenameMountOk, LibraryRestoreDefaultOk, LibraryRestoreDeletedDefaultsOk,
    LibraryRestoreOk, LibrarySkillMemberOk, LibrarySkillMembersOk, LibraryStatusOk, ListRow,
    ListedBundleArg, MoveItemRow, MovePairRow, NewAgentPresetRow, OpenTargetRow, PathReasonRow,
    PresetAddOk, PresetCheckOk, PresetEntryArg, PresetPreviewFolderOk, PresetSetHarnessOk,
    PresetView, ProblemRow, RelinkStopRow, SkippedRow, TrashAddressRow, UnavailableMountRow,
};
use crate::launch::Reason;
use crate::profile::{AgentProfile, StoreError};
use crate::profile_edit::Attachments;
use crate::types::AgentId;

/// Why a library body refused — the class picks the bus code
/// ([`refusal_error`](super::refusals::refusal_error)).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortClass {
    Conflict,
    NotFound,
    InvalidArgument,
    /// No library to answer from, or a library file or `library.json` that could not be used — `CONFLICT`.
    Unavailable,
    /// A wiring bug (`profile-edit-unavailable`) or a broken body invariant (`folder-listing-unanswered`) —
    /// `INTERNAL`, the one class that keeps the request id (on a `Write` command; a `Read` keeps none).
    Internal,
}

/// A refusal crossing the port: nothing was applied, except `library-config-write-failed` (the mount change is live but
/// not saved — ADR-0381).
#[derive(Debug)]
pub enum PortRefusal {
    Refused {
        class: PortClass,
        reason: Reason,
    },
    /// The profile store's own error, unchanged — answered as every registry-writing command answers it.
    Store(StoreError),
}

/// One item's detail as the port answers it — [`LibraryReadOk`](crate::commands::LibraryReadOk) with the agents by id.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryReadView {
    pub row: ListRow,
    pub absolute: String,
    pub presets_direct: Vec<String>,
    pub presets_indirect: Vec<String>,
    pub agents_direct: Vec<AgentId>,
    pub agents_indirect: Vec<AgentId>,
    pub new_agent_preset: bool,
    pub excerpt: Option<String>,
    pub settings_fields: Vec<String>,
    pub text: Option<FileTextRow>,
    pub open: Option<OpenTargetRow>,
}

/// What `preset.add` / `preset.remove` name — items or folders, never both in one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetEntries {
    /// Reference spellings (library paths), as typed.
    Items(Vec<String>),
    /// Folder spellings, as typed.
    Folders(Vec<String>),
}

/// A draft of a preset's lists (`preset.save` · `preset.check`), spellings as typed. Each `None` = the file's list
/// stays as it is.
// ADR-0420
// ADR-0523
#[derive(Clone, Debug, PartialEq)]
pub struct PresetDraftInput {
    pub presets: Option<Vec<PresetEntryArg>>,
    pub instructions: Option<Vec<PresetEntryArg>>,
    pub skills: Option<Vec<PresetEntryArg>>,
    pub hooks: Option<Vec<PresetEntryArg>>,
    pub settings: Option<Vec<PresetEntryArg>>,
    pub folders: Option<Vec<String>>,
}

/// The `agent.presets` view as the port answers it — [`AgentPresetsView`](crate::commands::AgentPresetsView)
/// without the agent's name, which the handler adds from its `target` resolution.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct AgentPresetsPortView {
    pub agent_id: AgentId,
    pub default_preset: bool,
    pub presets: Vec<String>,
    pub cwd: String,
    pub workspace_lock: Option<String>,
    pub harness: String,
    pub mode: AgentOutputFormat,
    pub base_rev: String,
    pub takes_presets: bool,
    pub folders: Vec<AgentFolderRow>,
    pub conflicts: Vec<ProblemRow>,
    pub problems: Vec<ProblemRow>,
    pub notices: Vec<LaunchNoticeRow>,
}

/// One `agent.rosterSummary` row as the port answers it — [`RosterSummaryRow`](crate::commands::RosterSummaryRow)
/// without the agent's name.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct RosterSummaryPortRow {
    pub agent_id: AgentId,
    pub backend: String,
    pub mode: AgentOutputFormat,
    pub takes_presets: bool,
    pub severity: String,
    pub reasons: Vec<ProblemRow>,
    pub skipped: Vec<ProblemRow>,
    pub omissions: Vec<LaunchNoticeRow>,
    #[cfg_attr(test, serde(default))]
    pub last_refusal: Vec<ProblemRow>,
}

/// `agent.rosterSummary`'s `severity` words.
pub const SEVERITY_BLOCKED: &str = "blocked";
pub const SEVERITY_WARNING: &str = "warning";
pub const SEVERITY_NONE: &str = "none";

/// `agent.attachPreset`'s answer as the port answers it — the view without the agent's name.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct AgentAttachPortAnswer {
    pub applied: Vec<String>,
    pub skipped: Vec<SkippedRow>,
    pub view: AgentPresetsPortView,
}

/// The `agent.new {presets}` judgement: the attachments to create the agent with, and the presets left out.
#[derive(Clone, Debug, PartialEq)]
pub struct NewAgentPresets {
    pub attachments: Attachments,
    pub skipped: Vec<SkippedRow>,
    /// The library's change number the judgement was made at, when it looked a library preset up — `agent.new`
    /// inserts only while [`LibraryCommandHost::change_number`] still answers it, and judges again otherwise
    /// (ADR-0400 decision 18); `None` = nothing to re-check.
    pub change: Option<u64>,
}

/// What a stopped reference fix left, as the port answers it — [`UnfixedRow`](crate::commands::UnfixedRow) with the agents
/// by id.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct UnfixedPort {
    pub presets: Vec<String>,
    pub agents: Vec<AgentId>,
    pub new_agent_preset: bool,
}

/// A move's or rename's answer as the port answers it — [`LibraryMoveOk`](crate::commands::LibraryMoveOk) with the
/// agents by id.
// ADR-0419
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct MovePortAnswer {
    pub items: Vec<MoveItemRow>,
    pub mapping: Vec<MovePairRow>,
    pub detached: Vec<String>,
    pub detached_exact: Vec<String>,
    pub written: Vec<String>,
    pub skipped: Vec<PathReasonRow>,
    pub trees: Vec<GitTreeRow>,
    /// The agents re-pointed, in id order.
    pub agents: Vec<AgentId>,
    pub stopped: Option<RelinkStopRow>,
    pub unfixed: Option<UnfixedPort>,
    pub new_agent_preset: Option<NewAgentPresetRow>,
}

/// A delete's answer as the port answers it — [`LibraryDeleteOk`](crate::commands::LibraryDeleteOk) with the agents
/// by id.
// ADR-0419
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct DeletePortAnswer {
    pub items: Vec<DeleteItemRow>,
    pub detached: Vec<String>,
    pub detached_exact: Vec<String>,
    pub written: Vec<String>,
    pub skipped: Vec<PathReasonRow>,
    /// The agents whose attachments lost a deleted preset, in id order.
    pub agents: Vec<AgentId>,
    pub stopped: Option<RelinkStopRow>,
    pub unfixed: Option<UnfixedPort>,
    pub new_agent_preset: Option<NewAgentPresetRow>,
}

/// The one node `library.referenceGraph` narrows its answer to — the chain through it.
// ADR-0427
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphFocus<'a> {
    /// The agent the handler resolved `target` to.
    Agent(AgentId),
    /// `item` as typed — a library path, or a bare file or folder name.
    Item(&'a str),
}

/// `library.referenceGraph`'s answer as the port answers it —
/// [`LibraryReferenceGraphOk`](crate::commands::LibraryReferenceGraphOk) with every agent node's `name` empty (the handler
/// names it) and `unavailable` as a plain list.
// ADR-0427
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub struct ReferenceGraphPortView {
    pub nodes: Vec<GraphNodeRow>,
    pub edges: Vec<GraphEdgeRow>,
    pub unavailable: Vec<UnavailableMountRow>,
    /// The id of the node a `target` / `item` narrowed the graph to; `None` for the whole graph.
    pub focus: Option<String>,
}

/// The node id of agent `id` in `library.referenceGraph`.
// ADR-0427
pub fn agent_node_id(id: AgentId) -> String {
    format!("agent:{id}")
}

/// A section of a preset file — `preset.reorder`'s `section`, a lowercase word checked here (the preset file's own
/// keys and the refusal arg `list`): the declaration carries a plain string, so another word is refused by the handler
/// as INVALID_ARGUMENT.
// ADR-0400 decision 22
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresetSection {
    Presets,
    Instructions,
    Skills,
    // ADR-0420
    Hooks,
    Settings,
    Folders,
}

impl PresetSection {
    /// Every section, in the order the words are listed.
    pub const ALL: [PresetSection; 6] = [
        PresetSection::Presets,
        PresetSection::Instructions,
        PresetSection::Skills,
        PresetSection::Hooks,
        PresetSection::Settings,
        PresetSection::Folders,
    ];

    /// Its word.
    pub fn word(self) -> &'static str {
        match self {
            PresetSection::Presets => "presets",
            PresetSection::Instructions => "instructions",
            PresetSection::Skills => "skills",
            PresetSection::Hooks => "hooks",
            PresetSection::Settings => "settings",
            PresetSection::Folders => "folders",
        }
    }

    /// The section `word` names, exactly; `None` = another word.
    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.word() == word)
    }
}

/// What `preset.check` also judges (its `candidates`, checked): every library item of a section (`Presets` or `Skills`) or
/// the given paths.
// ADR-0524 d5
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetCandidates {
    Section(PresetSection),
    Paths(Vec<String>),
}

/// `library.removeMount`'s `outcome` when the mount was removed now.
// ADR-0400 decision 14
pub const REMOVE_OUTCOME_REMOVED: &str = "removed";
/// `library.removeMount`'s `outcome` when the mount was already gone — a repeat of a removal whose save failed: only
/// library.json was written.
// ADR-0400 decision 14
pub const REMOVE_OUTCOME_SAVED_ONLY: &str = "saved_only";

/// **Everything** the `library.*`, `preset.*` and agent-preset handlers have the library do (a port) — the real thing
/// = asset-library `LibraryService` (`host.rs`); assemblies without a library plug the daemon's `NoLibrary`.
///
/// ★Synchronous, on a blocking pool thread★: the bodies wait at the library's first-scan entrance and on bounded
/// folder IO, so every handler is a `blocking_handler`.
/// ★Spellings go in as typed★ — the implementation parses them with its own path rules.
// ADR-0012
// ADR-0311
// ADR-0386
pub trait LibraryCommandHost: Send + Sync {
    fn status(&self) -> Result<LibraryStatusOk, PortRefusal>;
    /// `path` = an absolute folder; answers the status after the change and what already points at `name`.
    fn add_mount(
        &self,
        name: &str,
        path: &str,
        create: bool,
    ) -> Result<LibraryAddMountOk, PortRefusal>;
    /// Answers the status after the change, what now points at `mount`, and [`REMOVE_OUTCOME_REMOVED`] or
    /// [`REMOVE_OUTCOME_SAVED_ONLY`].
    fn remove_mount(&self, mount: &str) -> Result<LibraryRemoveMountOk, PortRefusal>;
    /// `path` = an absolute folder; answers the status after the change.
    fn relocate_mount(
        &self,
        mount: &str,
        path: &str,
        create: bool,
    ) -> Result<LibraryStatusOk, PortRefusal>;
    /// Renames the mount `mount` to `to` and re-points the references to it (`yes` confirms the plan,
    /// `root_generation` and `plan_digest` the ones it answered); answers the status after the rename and what it did
    /// (a stopped answer carries no plan digest — the repeat plans what is left and, when that plan needs
    /// confirmation, answers it to confirm, ADR-0407).
    // ADR-0400 decision 12
    fn rename_mount(
        &self,
        mount: &str,
        to: &str,
        yes: bool,
        root_generation: Option<u64>,
        plan_digest: Option<&str>,
    ) -> Result<LibraryRenameMountOk, PortRefusal>;
    /// The library's change number now (`Numbers.change` — raised by every library change, a mount rename before
    /// its agents pass). `agent.new {presets}` asks it inside the registry's insert, so an implementation takes no lock
    /// but a leaf (the library's turn mutex) and never the library lock (ADR-0400 decision 18). `None` = no library
    /// runs.
    fn change_number(&self) -> Option<u64>;
    fn folders(&self) -> Result<LibraryFoldersOk, PortRefusal>;
    /// Refuses only a `folder` that is not a library path — a failed scan is the report.
    fn refresh(&self, folder: Option<&str>) -> Result<LibraryRefreshOk, PortRefusal>;
    /// `kinds` empty = every kind.
    fn list(
        &self,
        folder: Option<&str>,
        query: Option<&str>,
        kinds: &[LibraryKind],
    ) -> Result<LibraryListOk, PortRefusal>;
    /// `text` = also read the item's file: its text and open resolution (ADR-0492).
    fn read(&self, path: &str, text: bool) -> Result<LibraryReadView, PortRefusal>;
    /// One page of a skill folder's files from `cursor` (`None` = the first page) — ADR-0492 decision 6.
    fn skill_members(
        &self,
        folder: &str,
        cursor: Option<&str>,
    ) -> Result<LibrarySkillMembersOk, PortRefusal>;
    /// The bounded preview of the file `path` of the skill folder `folder`.
    fn skill_member(&self, folder: &str, path: &str) -> Result<LibrarySkillMemberOk, PortRefusal>;
    /// The reference graph from memory, after the first-scan entrance; `focus` narrows it to the chain through one
    /// node. `agents` = the ids of the roster read the handler names the agent nodes from: an agent the profiles hold
    /// and `agents` does not is left out with its edges. Refusals: no first scan applied `Unavailable` ·
    /// `library-unavailable`; a focus agent the profiles do not hold, or an `item` no node is, `NotFound` ·
    /// `not-found`; a bare `item` name more than one node has `Conflict` · `item-ambiguous`; an `item` with a `/`
    /// that is not a library path `InvalidArgument` · `item-path-invalid`.
    // ADR-0427
    fn reference_graph(
        &self,
        focus: Option<GraphFocus<'_>>,
        agents: &[AgentId],
    ) -> Result<ReferenceGraphPortView, PortRefusal>;
    /// Answers the new folder's path.
    fn new_folder(
        &self,
        parent: Option<&str>,
        name: &str,
        root_generation: Option<u64>,
    ) -> Result<String, PortRefusal>;
    /// Answers the new file's path.
    fn new_file(
        &self,
        folder: Option<&str>,
        name: &str,
        kind: LibraryNewFileKind,
        root_generation: Option<u64>,
    ) -> Result<String, PortRefusal>;
    fn relink(
        &self,
        from: &str,
        to: &str,
        root_generation: Option<u64>,
    ) -> Result<LibraryRelinkOk, PortRefusal>;
    /// `path` = a library path.
    fn preset_get(&self, path: &str) -> Result<PresetView, PortRefusal>;
    /// `candidates` = also a verdict per candidate (`PresetCheckOk::candidates`).
    fn preset_check(
        &self,
        path: &str,
        draft: &PresetDraftInput,
        candidates: Option<&PresetCandidates>,
    ) -> Result<PresetCheckOk, PortRefusal>;
    /// `harness` is for every item — the handler never passes one with folders.
    fn preset_add(
        &self,
        path: &str,
        entries: &PresetEntries,
        harness: Option<&str>,
        after: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetAddOk, PortRefusal>;
    fn preset_remove(
        &self,
        path: &str,
        entries: &PresetEntries,
        root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal>;
    fn preset_reorder(
        &self,
        path: &str,
        section: PresetSection,
        order: &[String],
        base_rev: &str,
        root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal>;
    /// `harness` `None` = every harness.
    fn preset_set_harness(
        &self,
        path: &str,
        items: &[String],
        harness: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetSetHarnessOk, PortRefusal>;
    fn preset_save(
        &self,
        path: &str,
        draft: &PresetDraftInput,
        base_rev: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal>;
    /// `harness` `None` = every registered harness; `mode` `None` = both modes.
    fn preview_folder(
        &self,
        folder: &str,
        harness: Option<&str>,
        mode: Option<AgentOutputFormat>,
    ) -> Result<PresetPreviewFolderOk, PortRefusal>;
    fn agent_presets(&self, agent: AgentId) -> Result<AgentPresetsPortView, PortRefusal>;
    /// `agent.rosterSummary`'s row of each of `agents` the registry still holds, by id — one batched resolution, as a
    /// launch resolves (its disk work outside the library lock, on one read budget).
    fn roster_summary(&self, agents: &[AgentId]) -> Result<Vec<RosterSummaryPortRow>, PortRefusal>;
    /// `agent.launchBlocks` — the launch check of `agent` (`LaunchKitSource::check`, read only): the rows a start
    /// would be refused with now; empty = it would start. Prepares and starts nothing.
    // ADR-0361
    fn launch_blocks(&self, agent: AgentId) -> Result<Vec<ProblemRow>, PortRefusal>;
    /// `presets` spelled as typed; `after` = an attached preset to put them after.
    fn attach_preset(
        &self,
        agent: AgentId,
        presets: &[String],
        after: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<AgentAttachPortAnswer, PortRefusal>;
    /// `yes` confirms turning the Default slot off.
    fn detach_preset(
        &self,
        agent: AgentId,
        presets: &[String],
        yes: bool,
        root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal>;
    fn reorder_presets(
        &self,
        agent: AgentId,
        order: &[String],
        base_rev: &str,
        root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal>;
    /// The `agent.new {presets}` judgement: `presets` judged over `profile` (not in the registry yet) as
    /// [`LibraryCommandHost::attach_preset`] judges them, under one library read lock that also compares
    /// `root_generation` — nothing is written. Refuses as `attach_preset` does when a library preset is named and the
    /// library cannot be read, and on a stale root generation.
    // ADR-0386
    fn judge_new_presets(
        &self,
        profile: &AgentProfile,
        presets: &[String],
        root_generation: Option<u64>,
    ) -> Result<NewAgentPresets, PortRefusal>;
    /// Moves `paths` into `to_folder` (`on_conflict` `None` = a taken name is that item's conflict); `yes` /
    /// `detach_refs` / `plan_digest` answer a `skill-unconfirmed` or `hook-unconfirmed` plan. Answers per item and the
    /// reference fix.
    // ADR-0419
    #[allow(clippy::too_many_arguments)]
    fn move_items(
        &self,
        paths: &[String],
        to_folder: &str,
        on_conflict: Option<LibraryOnConflict>,
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<MovePortAnswer, PortRefusal>;
    /// Renames `path` to `name` in its folder — a move answered as [`LibraryCommandHost::move_items`] answers.
    // ADR-0419
    fn rename(
        &self,
        path: &str,
        name: &str,
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<MovePortAnswer, PortRefusal>;
    // ADR-0419
    fn copy_items(
        &self,
        paths: &[String],
        to_folder: &str,
        on_conflict: Option<LibraryOnConflict>,
        root_generation: Option<u64>,
    ) -> Result<LibraryCopyOk, PortRefusal>;
    /// `yes` / `detach_refs` / `plan_digest` answer a `delete-unconfirmed` plan.
    // ADR-0419
    fn delete(
        &self,
        paths: &[String],
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<DeletePortAnswer, PortRefusal>;
    /// What [`LibraryCommandHost::delete`] of the same `paths` would do; changes nothing.
    // ADR-0581 decision 3
    fn plan_delete(
        &self,
        paths: &[String],
        root_generation: Option<u64>,
    ) -> Result<LibraryDeletePlanOk, PortRefusal>;
    // ADR-0419
    fn list_trash(&self) -> Result<LibraryListTrashOk, PortRefusal>;
    /// `keep_both` = a taken name restores under the next free keep-both name instead of answering the row's conflict.
    // ADR-0419
    fn restore(
        &self,
        rows: &[TrashAddressRow],
        keep_both: bool,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreOk, PortRefusal>;
    /// Copies the shipped original of the built-in file `path` back over it, the file there into the trash first.
    // ADR-0515 decision 4
    fn restore_default(
        &self,
        path: &str,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDefaultOk, PortRefusal>;
    /// Copies back every shipped file missing from the built-in copy.
    // ADR-0515 decision 4
    fn restore_deleted_defaults(
        &self,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDeletedDefaultsOk, PortRefusal>;
    /// Removes for good the rows each of `bundles` lists (empty-all) and the rows `rows` (permanent delete); neither
    /// given refuses `InvalidArgument` `nothing-to-empty`. Who may call is the daemon's gate, not the port's.
    // ADR-0408
    // ADR-0419
    fn empty_trash(
        &self,
        bundles: &[ListedBundleArg],
        rows: &[TrashAddressRow],
    ) -> Result<LibraryEmptyTrashOk, PortRefusal>;
}

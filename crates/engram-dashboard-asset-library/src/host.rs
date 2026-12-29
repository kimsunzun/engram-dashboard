//! The library command port — `impl LibraryCommandHost for LibraryService`: the `library.*`, `preset.*` and
//! agent-preset commands agent declares and the `agent.new {presets}` judgement, answered by the bodies of this crate.
//!
//! ## Rules (invariants)
//!
//! - **One body per call, mapped as built.** Each method parses its spellings, calls its one body and converts the
//!   crate-local answer into agent's declared rows; it never calls a second body to rebuild an answer and never reads a
//!   file back (ADR-0384).
//! - **Spellings are parsed with the bodies' own rules** (`edit::lib_path` · `edit::parse_ref`) — here for `refresh` /
//!   `list` / `read` / `skillMembers` / `skillMember` and the preset `path` (`preset.get`: a library path), by the
//!   body for `newFolder` / `newFile` / `relink` and for the items and folders a preset command
//!   names: a `path` / `folder` / `parent` that is not a library path refuses `InvalidArgument` · `item-path-invalid`,
//!   nothing done.
//! - **Refusals cross 1:1.** [`LibraryRefusal`] becomes agent's `PortRefusal` with the same class and reason (or the
//!   same store error); agent picks the bus code (ADR-0379). `list`'s bare reason (`library-unavailable`) gets class
//!   `Unavailable`.
//! - **Agents cross by id.** The agent-preset views carry the agent's id and no name — agent names it from its own
//!   resolution of `target` (ADR-0386 decision 3); so do a move's, rename's and delete's answers, named from agent's
//!   roster read.
//! - **A file operation answers one flat row per item** (`library.move` … `library.restore`): the service's outcome
//!   becomes `status` plus the done fields, or the reason's `code` and `args` as built — only a skip's reason is made
//!   here, its code per [`Skip`] variant. The trash view's `restorable` is restore's own admission of a row (ADR-0419).
//!   Emptying answers every addressed row and bundle with its outcome word, a row's reason as built (ADR-0408).
// ADR-0311
// ADR-0379
// ADR-0384
// ADR-0386

use std::path::Path;

use serde_json::{json, Value};

use engram_dashboard_agent::backend::settings_check::{
    FolderLoad, FolderLoadKind, FolderLoadSet, FolderUnsure, UnsureWhy,
};
use engram_dashboard_agent::commands::{
    self as declared, launch_notice_row, new_agent_preset_row, AgentFolderRow, AgentOutputFormat,
    AgentRefRow, BuiltInRoleRow, CopyItemRow, DeleteItemRow, DeletePlanItemRow, DeletePlanRow,
    EmptiedBundleRow, EmptiedRow, FileTextRow, FolderLoadKindWord, FolderRow, GitTreeRow,
    GraphEdgeRow, GraphNodeKind, GraphNodeRow, LibraryAddMountOk, LibraryCopyOk,
    LibraryDeletePlanOk, LibraryEmptyTrashOk, LibraryFolderRow, LibraryFoldersOk, LibraryKind,
    LibraryListOk, LibraryListTrashOk, LibraryNewFileKind, LibraryOnConflict, LibraryRefreshOk,
    LibraryRelinkOk, LibraryRemoveMountOk, LibraryRenameMountOk, LibraryRestoreDefaultOk,
    LibraryRestoreDeletedDefaultsOk, LibraryRestoreOk, LibrarySkillMemberOk, LibrarySkillMembersOk,
    LibraryStatusOk, ListFolderRow, ListedBundleArg, MountStatusRow, MountTrashRow, MoveItemRow,
    MovePairRow, NewAgentPresetGoesRow, OpenTargetRow, PathReasonRow, PointingRow, PresetAddOk,
    PresetCandidateRow, PresetCheckOk, PresetEntryArg, PresetEntryRow, PresetPreviewFolderOk,
    PresetSection, PresetSetHarnessOk, PreviewItemRow, PreviewLoadRow, PreviewRefusalRow,
    PreviewSetRow, PreviewSkillNameRow, PreviewUnsureRow, ProblemRow, ReasonRow, RefreshErrorRow,
    RelinkPairRow, RestoreItemRow, SkillMemberRow, SkippedRow, TrashAddressRow, TrashBundleRow,
    TrashProblemRow, TrashViewRow, UnavailableMountRow,
};
use engram_dashboard_agent::launch::Reason;
use engram_dashboard_agent::library_commands::{
    problem_row, relink_stop_row, AgentAttachPortAnswer, AgentPresetsPortView, DeletePortAnswer,
    GraphFocus, LibraryCommandHost, LibraryReadView, MovePortAnswer, NewAgentPresets, PortClass,
    PortRefusal, PresetCandidates, PresetDraftInput, PresetEntries, ReferenceGraphPortView,
    RosterSummaryPortRow, UnfixedPort, REMOVE_OUTCOME_REMOVED, REMOVE_OUTCOME_SAVED_ONLY,
    SEVERITY_BLOCKED, SEVERITY_NONE, SEVERITY_WARNING,
};
use engram_dashboard_agent::profile::{
    AgentOutputFormat as CoreOutputFormat, AgentProfile, DEFAULT_PRESET_PATH,
};
use engram_dashboard_agent::types::AgentId;

use crate::agent_edit::{
    judge_new_presets_without_library, AgentPresetsView, NewPresets, RosterSummary,
};
use crate::catalog::ItemKind;
use crate::config::ConfigHealth;
use crate::create::{NewFileKind, NAME_EXISTS};
use crate::detail::{FileText, OpenTarget, SkillMembers};
use crate::edit::{
    lib_path, parse_ref, read_path, AddEntries, CandidateVerdict, CheckAnswer, CheckCandidates,
    FolderPreview, NewItem, PartialEdit, PresetDraft, PresetFolder, PresetRow, RemoveEntries,
    Skipped,
};
use crate::folder::{slash_path, FolderStatus};
use crate::format::ListName;
use crate::graph::{Focus, Graph, Node, NodeKind};
use crate::mounts::{admits_inside, virtual_path};
use crate::ops::{
    reason, Copied, CopyAnswer, CopyItem, DeleteAnswer, DeleteItem, DeletePlan, DeletePreview,
    MoveAnswer, MoveItem, Moved, OnConflict, Outcome, PlannedDelete, RestoreAnswer, RestoreItem,
    Skip, TrashAddress, Unfixed,
};
use crate::relink::RelinkAnswer;
use crate::rename::{GitTree, RenameAnswer};
use crate::resolve::ResolvedFolder;
use crate::store::EntryKind;
use crate::trash::{
    BundleOutcome, BundleView, Emptied, EmptiedBundle, EmptyAnswer, ListedBundle, MountTrash,
    RootState, RowKind, RowSource, TrashListing, TrashRow,
};
use crate::{
    FoldersAnswer, LibraryRefusal, LibraryService, LibraryStatus, ListAnswer, ListFilter, ListRow,
    MountState, Pointing, ReadAnswer, RefreshReport, RefusalClass, Removal, UnavailableMount,
};

impl LibraryCommandHost for LibraryService {
    fn status(&self) -> Result<LibraryStatusOk, PortRefusal> {
        Ok(status_ok(LibraryService::status(self)))
    }

    fn add_mount(
        &self,
        name: &str,
        path: &str,
        create: bool,
    ) -> Result<LibraryAddMountOk, PortRefusal> {
        LibraryService::add_mount(self, name, Path::new(path), create)
            .map(|added| {
                LibraryAddMountOk::of(status_ok(added.status), pointing_row(added.pointing))
            })
            .map_err(port)
    }

    fn remove_mount(&self, mount: &str) -> Result<LibraryRemoveMountOk, PortRefusal> {
        LibraryService::remove_mount(self, mount)
            .map(|removed| {
                let outcome = match removed.outcome {
                    Removal::Removed => REMOVE_OUTCOME_REMOVED,
                    Removal::SavedOnly => REMOVE_OUTCOME_SAVED_ONLY,
                };
                LibraryRemoveMountOk::of(
                    status_ok(removed.status),
                    pointing_row(removed.now_absent),
                    outcome,
                )
            })
            .map_err(port)
    }

    fn relocate_mount(
        &self,
        mount: &str,
        path: &str,
        create: bool,
    ) -> Result<LibraryStatusOk, PortRefusal> {
        LibraryService::relocate_mount(self, mount, Path::new(path), create)
            .map(status_ok)
            .map_err(port)
    }

    fn rename_mount(
        &self,
        mount: &str,
        to: &str,
        yes: bool,
        root_generation: Option<u64>,
        plan_digest: Option<&str>,
    ) -> Result<LibraryRenameMountOk, PortRefusal> {
        LibraryService::rename_mount(self, mount, to, yes, root_generation, plan_digest)
            .map(rename_ok)
            .map_err(port)
    }

    // ADR-0400 decision 18
    fn change_number(&self) -> Option<u64> {
        Some(LibraryService::change_number(self))
    }

    fn folders(&self) -> Result<LibraryFoldersOk, PortRefusal> {
        LibraryService::folders(self).map(folders_ok).map_err(port)
    }

    fn refresh(&self, folder: Option<&str>) -> Result<LibraryRefreshOk, PortRefusal> {
        let folder = folder.map(read_path).transpose().map_err(port)?;
        Ok(refresh_ok(LibraryService::refresh(self, folder.as_ref())))
    }

    fn list(
        &self,
        folder: Option<&str>,
        query: Option<&str>,
        kinds: &[LibraryKind],
    ) -> Result<LibraryListOk, PortRefusal> {
        let folder = folder.map(read_path).transpose().map_err(port)?;
        let kinds = kinds.iter().map(item_kind).collect();
        let filter = ListFilter {
            query: query.map(str::to_owned),
            kinds,
        };
        self.list_with(folder.as_ref(), &filter)
            .map(list_ok)
            .map_err(|reason| PortRefusal::Refused {
                class: PortClass::Unavailable,
                reason,
            })
    }

    fn read(&self, path: &str, text: bool) -> Result<LibraryReadView, PortRefusal> {
        let path = read_path(path).map_err(port)?;
        LibraryService::read(self, &path, text)
            .map(read_view)
            .map_err(port)
    }

    fn skill_members(
        &self,
        folder: &str,
        cursor: Option<&str>,
    ) -> Result<LibrarySkillMembersOk, PortRefusal> {
        let folder = read_path(folder).map_err(port)?;
        LibraryService::skill_members(self, &folder, cursor)
            .map(skill_members_ok)
            .map_err(port)
    }

    fn skill_member(&self, folder: &str, path: &str) -> Result<LibrarySkillMemberOk, PortRefusal> {
        let folder = read_path(folder).map_err(port)?;
        let path = read_path(path).map_err(port)?;
        LibraryService::skill_member(self, &folder, &path)
            .map(|(text, open)| LibrarySkillMemberOk {
                path: path.as_str().to_owned(),
                text: file_text_row(text),
                open: open_target_row(open),
            })
            .map_err(port)
    }

    fn reference_graph(
        &self,
        focus: Option<GraphFocus<'_>>,
        agents: &[AgentId],
    ) -> Result<ReferenceGraphPortView, PortRefusal> {
        let focus = focus.map(|focus| match focus {
            GraphFocus::Agent(id) => Focus::Agent(id),
            GraphFocus::Item(item) => Focus::Item(item),
        });
        LibraryService::reference_graph(self, focus, agents)
            .map(graph_view)
            .map_err(port)
    }

    fn new_folder(
        &self,
        parent: Option<&str>,
        name: &str,
        root_generation: Option<u64>,
    ) -> Result<String, PortRefusal> {
        LibraryService::new_folder(self, parent, name, root_generation)
            .map(|path| path.as_str().to_owned())
            .map_err(port)
    }

    fn new_file(
        &self,
        folder: Option<&str>,
        name: &str,
        kind: LibraryNewFileKind,
        root_generation: Option<u64>,
    ) -> Result<String, PortRefusal> {
        let kind = match kind {
            LibraryNewFileKind::Markdown => NewFileKind::Markdown,
            LibraryNewFileKind::Settings => NewFileKind::Settings,
            LibraryNewFileKind::Preset => NewFileKind::Preset,
            LibraryNewFileKind::Hook => NewFileKind::Hook,
        };
        LibraryService::new_file(self, folder, name, kind, root_generation)
            .map(|path| path.as_str().to_owned())
            .map_err(port)
    }

    fn relink(
        &self,
        from: &str,
        to: &str,
        root_generation: Option<u64>,
    ) -> Result<LibraryRelinkOk, PortRefusal> {
        LibraryService::relink(self, from, to, root_generation)
            .map(relink_ok)
            .map_err(port)
    }

    fn preset_get(&self, path: &str) -> Result<declared::PresetView, PortRefusal> {
        let preset = parse_ref(path).map_err(|reason| PortRefusal::Refused {
            class: PortClass::InvalidArgument,
            reason,
        })?;
        LibraryService::preset_get(self, &preset)
            .map(preset_view)
            .map_err(port)
    }

    fn preset_check(
        &self,
        path: &str,
        draft: &PresetDraftInput,
        candidates: Option<&PresetCandidates>,
    ) -> Result<PresetCheckOk, PortRefusal> {
        let preset = lib_path(path).map_err(port)?;
        let candidates = candidates.map(|asked| match asked {
            PresetCandidates::Section(section) => CheckCandidates::Section(list_name(*section)),
            PresetCandidates::Paths(paths) => CheckCandidates::Paths(paths.clone()),
        });
        LibraryService::preset_check(self, &preset, &preset_draft(draft), candidates.as_ref())
            .map(check_ok)
            .map_err(port)
    }

    fn preset_add(
        &self,
        path: &str,
        entries: &PresetEntries,
        harness: Option<&str>,
        after: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetAddOk, PortRefusal> {
        let preset = lib_path(path).map_err(port)?;
        let entries = match entries {
            PresetEntries::Items(items) => AddEntries::Items(
                items
                    .iter()
                    .map(|item| NewItem {
                        path: item.clone(),
                        backend: harness.map(str::to_owned),
                    })
                    .collect(),
            ),
            PresetEntries::Folders(folders) => AddEntries::Folders(folders.clone()),
        };
        LibraryService::preset_add(self, &preset, &entries, after, root_generation)
            .map(|edit| {
                let (applied, skipped, view) = partial(edit);
                PresetAddOk {
                    applied,
                    skipped,
                    view,
                }
            })
            .map_err(port)
    }

    fn preset_remove(
        &self,
        path: &str,
        entries: &PresetEntries,
        root_generation: Option<u64>,
    ) -> Result<declared::PresetView, PortRefusal> {
        let preset = lib_path(path).map_err(port)?;
        let entries = match entries {
            PresetEntries::Items(items) => RemoveEntries::Items(items.clone()),
            PresetEntries::Folders(folders) => RemoveEntries::Folders(folders.clone()),
        };
        LibraryService::preset_remove(self, &preset, &entries, root_generation)
            .map(preset_view)
            .map_err(port)
    }

    fn preset_reorder(
        &self,
        path: &str,
        section: PresetSection,
        order: &[String],
        base_rev: &str,
        root_generation: Option<u64>,
    ) -> Result<declared::PresetView, PortRefusal> {
        let preset = lib_path(path).map_err(port)?;
        let section = list_name(section);
        LibraryService::preset_reorder(self, &preset, section, order, base_rev, root_generation)
            .map(preset_view)
            .map_err(port)
    }

    fn preset_set_harness(
        &self,
        path: &str,
        items: &[String],
        harness: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetSetHarnessOk, PortRefusal> {
        let preset = lib_path(path).map_err(port)?;
        LibraryService::preset_set_backend(self, &preset, items, harness, root_generation)
            .map(|edit| {
                let (applied, skipped, view) = partial(edit);
                PresetSetHarnessOk {
                    applied,
                    skipped,
                    view,
                }
            })
            .map_err(port)
    }

    fn preset_save(
        &self,
        path: &str,
        draft: &PresetDraftInput,
        base_rev: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<declared::PresetView, PortRefusal> {
        let preset = lib_path(path).map_err(port)?;
        LibraryService::preset_save(
            self,
            &preset,
            &preset_draft(draft),
            base_rev,
            root_generation,
        )
        .map(preset_view)
        .map_err(port)
    }

    fn preview_folder(
        &self,
        folder: &str,
        harness: Option<&str>,
        mode: Option<AgentOutputFormat>,
    ) -> Result<PresetPreviewFolderOk, PortRefusal> {
        let mode = mode.map(|mode| match mode {
            AgentOutputFormat::Terminal => CoreOutputFormat::Terminal,
            AgentOutputFormat::StreamJson => CoreOutputFormat::StreamJson,
        });
        LibraryService::preview_folder(self, folder, harness, mode)
            .map(preview_ok)
            .map_err(port)
    }

    fn agent_presets(&self, agent: AgentId) -> Result<AgentPresetsPortView, PortRefusal> {
        LibraryService::agent_presets(self, agent)
            .map(agent_view)
            .map_err(port)
    }

    fn roster_summary(&self, agents: &[AgentId]) -> Result<Vec<RosterSummaryPortRow>, PortRefusal> {
        Ok(LibraryService::roster_summary(self, agents)
            .into_iter()
            .map(roster_summary_row)
            .collect())
    }

    fn launch_blocks(&self, agent: AgentId) -> Result<Vec<ProblemRow>, PortRefusal> {
        let blocked = LibraryService::launch_blocks(self, agent).map_err(port)?;
        Ok(blocked
            .map(|blocked| blocked.reasons.into_iter().map(problem_row).collect())
            .unwrap_or_default())
    }

    fn attach_preset(
        &self,
        agent: AgentId,
        presets: &[String],
        after: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<AgentAttachPortAnswer, PortRefusal> {
        LibraryService::attach_preset(self, agent, presets, after, root_generation)
            .map(|attach| AgentAttachPortAnswer {
                applied: attach.applied,
                skipped: attach.skipped.into_iter().map(skipped_row).collect(),
                view: agent_view(attach.view),
            })
            .map_err(port)
    }

    fn detach_preset(
        &self,
        agent: AgentId,
        presets: &[String],
        yes: bool,
        root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal> {
        LibraryService::detach_preset(self, agent, presets, yes, root_generation)
            .map(agent_view)
            .map_err(port)
    }

    fn reorder_presets(
        &self,
        agent: AgentId,
        order: &[String],
        base_rev: &str,
        root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal> {
        LibraryService::reorder_presets(self, agent, order, base_rev, root_generation)
            .map(agent_view)
            .map_err(port)
    }

    fn judge_new_presets(
        &self,
        profile: &AgentProfile,
        presets: &[String],
        root_generation: Option<u64>,
    ) -> Result<NewAgentPresets, PortRefusal> {
        LibraryService::judge_new_presets(self, profile, presets, root_generation)
            .map(new_presets)
            .map_err(port)
    }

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
    ) -> Result<MovePortAnswer, PortRefusal> {
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        LibraryService::move_items(
            self,
            &paths,
            to_folder,
            on_conflict.map(on_conflict_of),
            yes,
            detach_refs,
            plan_digest,
            root_generation,
        )
        .map(|answer| move_answer("library.move", answer))
        .map_err(port)
    }

    fn rename(
        &self,
        path: &str,
        name: &str,
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<MovePortAnswer, PortRefusal> {
        LibraryService::rename(
            self,
            path,
            name,
            yes,
            detach_refs,
            plan_digest,
            root_generation,
        )
        .map(|answer| move_answer("library.rename", answer))
        .map_err(port)
    }

    fn copy_items(
        &self,
        paths: &[String],
        to_folder: &str,
        on_conflict: Option<LibraryOnConflict>,
        root_generation: Option<u64>,
    ) -> Result<LibraryCopyOk, PortRefusal> {
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        LibraryService::copy_items(
            self,
            &paths,
            to_folder,
            on_conflict.map(on_conflict_of),
            root_generation,
        )
        .map(copy_ok)
        .map_err(port)
    }

    fn delete(
        &self,
        paths: &[String],
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<DeletePortAnswer, PortRefusal> {
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        LibraryService::delete(self, &paths, yes, detach_refs, plan_digest, root_generation)
            .map(delete_answer)
            .map_err(port)
    }

    // ADR-0581 decision 3
    fn plan_delete(
        &self,
        paths: &[String],
        root_generation: Option<u64>,
    ) -> Result<LibraryDeletePlanOk, PortRefusal> {
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        LibraryService::plan_delete(self, &paths, root_generation)
            .map(delete_plan_ok)
            .map_err(port)
    }

    fn list_trash(&self) -> Result<LibraryListTrashOk, PortRefusal> {
        Ok(trash_ok(LibraryService::trash_view(self)))
    }

    fn restore(
        &self,
        rows: &[TrashAddressRow],
        keep_both: bool,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreOk, PortRefusal> {
        let rows: Vec<TrashAddress> = rows.iter().map(trash_address).collect();
        LibraryService::restore(self, &rows, keep_both, root_generation)
            .map(restore_ok)
            .map_err(port)
    }

    // ADR-0515 decision 4
    fn restore_default(
        &self,
        path: &str,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDefaultOk, PortRefusal> {
        LibraryService::restore_default(self, path, root_generation)
            .map(|answer| LibraryRestoreDefaultOk {
                path: answer.path,
                trashed: answer.trashed.map(address_row),
                restored: answer.restored,
            })
            .map_err(port)
    }

    // ADR-0515 decision 4
    fn restore_deleted_defaults(
        &self,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDeletedDefaultsOk, PortRefusal> {
        LibraryService::restore_deleted_defaults(self, root_generation)
            .map(|answer| LibraryRestoreDeletedDefaultsOk {
                restored: answer.restored,
                skipped: answer
                    .skipped
                    .into_iter()
                    .map(|(path, reason)| path_reason(path, reason))
                    .collect(),
            })
            .map_err(port)
    }

    fn empty_trash(
        &self,
        bundles: &[ListedBundleArg],
        rows: &[TrashAddressRow],
    ) -> Result<LibraryEmptyTrashOk, PortRefusal> {
        let bundles: Vec<ListedBundle> = bundles
            .iter()
            .map(|listed| ListedBundle {
                mount: listed.mount.clone(),
                bundle: listed.bundle.clone(),
                rows: listed.rows.clone(),
            })
            .collect();
        let rows: Vec<TrashAddress> = rows.iter().map(trash_address).collect();
        LibraryService::empty_trash(self, &bundles, &rows)
            .map(emptied_ok)
            .map_err(port)
    }
}

/// The skip code of a path given with a folder above it in the same call — only the folder counts (`args` =
/// `{folder}`).
// ADR-0419
const INSIDE_GIVEN_FOLDER: &str = "inside-given-folder";
/// The skip code of a move into the folder the item is in, or a rename to its own spelling (`args` = `{}`).
// ADR-0419
const IN_PLACE: &str = "in-place";
/// The skip code of a name taken at the destination during a staging copy under `on_conflict` `Skip` (`args` = `{path}`
/// plus the staging's keys — `staging_row`, or `staging` · `staging_disk` · `staging_kept`).
// ADR-0416
// ADR-0419
const NAME_TAKEN_DURING_COPY: &str = "name-taken-during-copy";

/// The `agent.new {presets}` judgement of an assembly that runs no library service (the daemon's `NoLibrary`): the
/// attach rule with no catalog — a library preset refuses the whole call `Unavailable` · `library-unavailable`
/// (`message` = `why`); the default preset (the Default slot) and the other spellings are judged as the service
/// judges them.
// ADR-0386
pub fn judge_new_presets_with_no_library(
    profile: &AgentProfile,
    presets: &[String],
    why: &str,
) -> Result<NewAgentPresets, PortRefusal> {
    judge_new_presets_without_library(profile, presets, why)
        .map(new_presets)
        .map_err(port)
}

/// [`LibraryRefusal`] → the port refusal, 1:1.
fn port(refusal: LibraryRefusal) -> PortRefusal {
    match refusal {
        LibraryRefusal::Refused { class, reason } => PortRefusal::Refused {
            class: match class {
                RefusalClass::Conflict => PortClass::Conflict,
                RefusalClass::NotFound => PortClass::NotFound,
                RefusalClass::InvalidArgument => PortClass::InvalidArgument,
                RefusalClass::Unavailable => PortClass::Unavailable,
                RefusalClass::Internal => PortClass::Internal,
            },
            reason,
        },
        LibraryRefusal::Store(error) => PortRefusal::Store(error),
    }
}

/// A count as the declared `u32` — a library never holds 2^32 of anything, so the cap is never reached in practice.
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn status_ok(status: LibraryStatus) -> LibraryStatusOk {
    let (config, config_why) = match status.config {
        ConfigHealth::Ok => ("ok", None),
        ConfigHealth::ReadOnly { why } => ("read_only", Some(why)),
        ConfigHealth::Corrupt => ("corrupt", None),
        ConfigHealth::Unsaved { why } => ("unsaved", Some(why)),
    };
    LibraryStatusOk {
        daemon_id: status.daemon_id,
        mounts: status
            .mounts
            .into_iter()
            .map(|mount| {
                let (state, state_why) = mount_state_words(Some(mount.state));
                MountStatusRow {
                    name: mount.name,
                    path: mount.folder.display().to_string(),
                    default: mount.default,
                    builtin: mount.builtin,
                    // ADR-0520 decision 1: the built-in is written like a user mount; no mount is read-only.
                    writable: true,
                    state: state.unwrap_or_default(),
                    state_why,
                    deleted_defaults: mount.deleted_defaults.map(count),
                }
            })
            .collect(),
        config: config.to_owned(),
        config_why,
        suggested_new: status.suggested_new.display().to_string(),
        root_generation: status.root_generation,
    }
}

fn pointing_row(pointing: Pointing) -> PointingRow {
    PointingRow {
        presets: count(pointing.presets),
        agents: count(pointing.agents),
    }
}

fn folders_ok(answer: FoldersAnswer) -> LibraryFoldersOk {
    LibraryFoldersOk {
        folders: answer
            .folders
            .into_iter()
            .map(|folder| {
                let (state, state_why) = mount_state_words(folder.mount_state);
                LibraryFolderRow {
                    path: folder.path,
                    name: folder.name,
                    skill: folder.skill,
                    hook: folder.hook,
                    state,
                    state_why,
                }
            })
            .collect(),
        unavailable: answer
            .unavailable
            .into_iter()
            .map(unavailable_row)
            .collect(),
    }
}

/// A mount's state as the wire words of `library.status` (`ok` · `missing` · `unreadable` + why); `None` = not a
/// mount's row.
// ADR-0400 decision 4
fn mount_state_words(state: Option<MountState>) -> (Option<String>, Option<String>) {
    let Some(state) = state else {
        return (None, None);
    };
    let word = Some(state.word().to_owned());
    match state {
        MountState::Ok => (word, None),
        MountState::Missing { why } | MountState::Unreadable { why } => (word, Some(why)),
    }
}

fn unavailable_row(left: UnavailableMount) -> UnavailableMountRow {
    let (state, why) = mount_state_words(Some(left.state));
    UnavailableMountRow {
        mount: left.mount,
        state: state.unwrap_or_default(),
        why: why.unwrap_or_default(),
    }
}

fn refresh_ok(report: RefreshReport) -> LibraryRefreshOk {
    LibraryRefreshOk {
        changed: count(report.changed),
        problems: report
            .problems
            .into_iter()
            .map(|(path, reason)| path_reason(path.as_str().to_owned(), reason))
            .collect(),
        no_kind: report
            .no_kind
            .iter()
            .map(|path| path.as_str().to_owned())
            .collect(),
        skipped_links: report
            .skipped_links
            .iter()
            .map(|path| path.as_str().to_owned())
            .collect(),
        errors: report
            .errors
            .into_iter()
            .map(|(path, why)| RefreshErrorRow {
                path: path.map(|path| path.as_str().to_owned()),
                why,
            })
            .collect(),
    }
}

fn list_ok(answer: ListAnswer) -> LibraryListOk {
    LibraryListOk {
        folder: answer.folder.map(|folder| folder.as_str().to_owned()),
        rows: answer.rows.into_iter().map(list_row).collect(),
        folders: answer
            .folders
            .into_iter()
            .map(|folder| {
                let (state, state_why) = mount_state_words(folder.mount_state);
                ListFolderRow {
                    path: folder.path,
                    name: folder.name,
                    state,
                    state_why,
                }
            })
            .collect(),
        unavailable: answer
            .unavailable
            .into_iter()
            .map(unavailable_row)
            .collect(),
    }
}

fn read_view(answer: ReadAnswer) -> LibraryReadView {
    LibraryReadView {
        row: list_row(answer.row),
        absolute: answer.absolute.display().to_string(),
        presets_direct: answer.presets_direct,
        presets_indirect: answer.presets_indirect,
        agents_direct: answer.agents_direct,
        agents_indirect: answer.agents_indirect,
        new_agent_preset: answer.new_agent_preset,
        excerpt: answer.excerpt,
        settings_fields: answer.settings_fields,
        text: answer.text.map(file_text_row),
        open: answer.open.and_then(open_target_row),
    }
}

/// The schema's `maximum` of a `#[ts_number]` field: `Number.MAX_SAFE_INTEGER`, the largest integer a JSON number
/// holds exactly.
const TS_NUMBER_MAX: u64 = (1 << 53) - 1;

/// `size` held at [`TS_NUMBER_MAX`], so a reply never leaves its `#[ts_number]` schema.
fn ts_number_size(size: u64) -> u64 {
    size.min(TS_NUMBER_MAX)
}

// ADR-0492 decision 5
fn file_text_row(text: FileText) -> FileTextRow {
    FileTextRow {
        size: ts_number_size(text.size),
        text: text.text,
        truncated: text.truncated,
        checked_to_cap: text.checked_to_cap,
        problem: text.problem.map(reason_row),
        problem_past_cut: text.problem_past_cut,
    }
}

/// `None` = a path of it is not valid Unicode: a lossy spelling would name another file, so no open is answered.
// ADR-0492 decision 2
fn open_target_row(open: OpenTarget) -> Option<OpenTargetRow> {
    Some(OpenTargetRow {
        mount: open.mount,
        mount_root: open.mount_root.to_str()?.to_owned(),
        rel: open.rel,
        target: open.target.to_str()?.to_owned(),
    })
}

// ADR-0492 decision 6
fn skill_members_ok(page: SkillMembers) -> LibrarySkillMembersOk {
    LibrarySkillMembersOk {
        folder: page.folder.as_str().to_owned(),
        rows: page
            .rows
            .into_iter()
            .map(|row| SkillMemberRow {
                name: row.name,
                path: row.path.as_str().to_owned(),
                size: row.size.map(ts_number_size),
                item: row.item,
            })
            .collect(),
        cursor: page.cursor,
        partial: page.partial,
        unlisted: page
            .unlisted
            .iter()
            .map(|path| path.as_str().to_owned())
            .collect(),
    }
}

/// The graph as declared rows — an agent node with no name (agent names it); `false` as `None`, so the reply can
/// leave it out.
// ADR-0427
fn graph_view(graph: Graph) -> ReferenceGraphPortView {
    let node_row = |node: Node| GraphNodeRow {
        id: node.id,
        kind: match node.kind {
            NodeKind::Agent => GraphNodeKind::Agent,
            NodeKind::Preset => GraphNodeKind::Preset,
            NodeKind::Instruction => GraphNodeKind::Instruction,
            NodeKind::Skill => GraphNodeKind::Skill,
            NodeKind::Hook => GraphNodeKind::Hook,
            NodeKind::Settings => GraphNodeKind::Settings,
            NodeKind::Folder => GraphNodeKind::Folder,
            NodeKind::Missing => GraphNodeKind::Missing,
            NodeKind::Unknown => GraphNodeKind::Unknown,
        },
        name: node.name,
        mount: node.mount,
        builtin: node.builtin.then_some(true),
        rev: node.rev,
        problem: node.problem.map(reason_row),
        used: node.used.then_some(true),
    };
    ReferenceGraphPortView {
        nodes: graph.nodes.into_iter().map(node_row).collect(),
        edges: graph
            .edges
            .into_iter()
            .map(|edge| GraphEdgeRow {
                from: edge.from,
                to: edge.to,
                via: edge.via.word().to_owned(),
                harness: edge.backend,
                problem: edge.problem.map(reason_row),
            })
            .collect(),
        unavailable: graph.unavailable.into_iter().map(unavailable_row).collect(),
        focus: graph.focus,
    }
}

fn relink_ok(answer: RelinkAnswer) -> LibraryRelinkOk {
    LibraryRelinkOk {
        fixed: answer
            .fixed
            .into_iter()
            .map(|(from, to)| RelinkPairRow { from, to })
            .collect(),
        more: count(answer.more),
        written: answer.written,
        skipped: answer
            .skipped
            .into_iter()
            .map(|skip| path_reason(skip.path, skip.reason))
            .collect(),
        stopped: answer
            .stopped
            .map(|stop| relink_stop_row("library.relink", stop.path, port(stop.refusal))),
        new_agent_preset: answer.new_agent_preset.as_ref().map(new_agent_preset_row),
    }
}

fn rename_ok(answer: RenameAnswer) -> LibraryRenameMountOk {
    LibraryRenameMountOk::of(
        status_ok(answer.status),
        answer
            .fixed
            .into_iter()
            .map(|(from, to)| RelinkPairRow { from, to })
            .collect(),
        answer.written,
        answer
            .skipped
            .into_iter()
            .map(|skip| path_reason(skip.path, skip.reason))
            .collect(),
        answer
            .stopped
            .map(|stop| relink_stop_row("library.renameMount", stop.path, port(stop.refusal))),
        pointing_row(answer.already_pointing),
        answer.new_agent_preset.as_ref().map(new_agent_preset_row),
    )
}

fn on_conflict_of(word: LibraryOnConflict) -> OnConflict {
    match word {
        LibraryOnConflict::Overwrite => OnConflict::Overwrite,
        LibraryOnConflict::Skip => OnConflict::Skip,
        LibraryOnConflict::KeepBoth => OnConflict::KeepBoth,
    }
}

fn address_row(row: TrashAddress) -> TrashAddressRow {
    TrashAddressRow {
        mount: row.mount,
        bundle: row.bundle,
        path: row.path,
    }
}

fn trash_address(row: &TrashAddressRow) -> TrashAddress {
    TrashAddress {
        mount: row.mount.clone(),
        bundle: row.bundle.clone(),
        path: row.path.clone(),
    }
}

/// One item's outcome as a flat row's `status`, `code` and `args`, and what a `done` item came to. A non-`done` row
/// carries its reason's code and args as built — a skip's reason is made here (its code per [`Skip`] variant); a
/// per-item reason never has a `line`, so none is carried.
// ADR-0419
fn outcome_parts<T>(outcome: Outcome<T>) -> (String, Option<String>, Value, Option<T>) {
    let (status, why, done) = match outcome {
        Outcome::Done(done) => ("done", None, Some(done)),
        Outcome::Skipped(skip) => ("skipped", Some(skip_reason(skip)), None),
        Outcome::Conflict(why) => ("conflict", Some(why), None),
        Outcome::Failed(why) => ("failed", Some(why), None),
    };
    let (code, args) = match why {
        Some(Reason { code, args, .. }) => (Some(code), args),
        None => (None, Value::Null),
    };
    (status.to_owned(), code, args, done)
}

/// Why an item was skipped, as a reason: [`INSIDE_GIVEN_FOLDER`] `{folder}` · [`IN_PLACE`] `{}` · `name-exists`
/// `{path}` · [`NAME_TAKEN_DURING_COPY`] `{path, …staging}`.
// ADR-0419
fn skip_reason(skip: Skip) -> Reason {
    match skip {
        Skip::Inside(folder) => reason(INSIDE_GIVEN_FOLDER, json!({ "folder": folder })),
        Skip::InPlace => reason(IN_PLACE, json!({})),
        Skip::Taken(path) => reason(NAME_EXISTS, json!({ "path": path })),
        Skip::TakenDuringCopy { path, mut staging } => {
            staging["path"] = json!(path);
            reason(NAME_TAKEN_DURING_COPY, staging)
        }
    }
}

/// A move's or rename's answer in declared rows, the agents by id; `command` names a `stopped` row's message.
// ADR-0419
fn move_answer(command: &str, answer: MoveAnswer) -> MovePortAnswer {
    MovePortAnswer {
        items: answer
            .items
            .into_iter()
            .map(|MoveItem { path, outcome }| {
                let (status, code, args, done) = outcome_parts(outcome);
                let (to, trashed, original, left) = match done {
                    Some(Moved {
                        to,
                        trashed,
                        original,
                        left,
                    }) => (
                        Some(to),
                        trashed.into_iter().map(address_row).collect(),
                        original.map(address_row),
                        left.into_iter()
                            .map(|(path, why)| path_reason(path, why))
                            .collect(),
                    ),
                    None => (None, Vec::new(), None, Vec::new()),
                };
                MoveItemRow {
                    path,
                    status,
                    to,
                    trashed,
                    original,
                    left,
                    code,
                    args,
                }
            })
            .collect(),
        mapping: answer
            .mapping
            .into_iter()
            .map(|(from, to, exact)| MovePairRow { from, to, exact })
            .collect(),
        detached: answer.detached,
        detached_exact: answer.detached_exact,
        written: answer.written,
        skipped: answer
            .skipped
            .into_iter()
            .map(|skip| path_reason(skip.path, skip.reason))
            .collect(),
        trees: answer.trees.into_iter().map(git_tree_row).collect(),
        agents: answer.agents,
        stopped: answer
            .stopped
            .map(|stop| relink_stop_row(command, stop.path, port(stop.refusal))),
        unfixed: answer.unfixed.map(unfixed_port),
        new_agent_preset: answer.new_agent_preset.as_ref().map(new_agent_preset_row),
    }
}

fn unfixed_port(
    Unfixed {
        presets,
        agents,
        new_agent_preset,
    }: Unfixed,
) -> UnfixedPort {
    UnfixedPort {
        presets,
        agents,
        new_agent_preset,
    }
}

fn git_tree_row((mount, tree): (String, GitTree)) -> GitTreeRow {
    let (git, top) = match tree {
        GitTree::At(top) => (Some(true), Some(top.display().to_string())),
        GitTree::Outside => (Some(false), None),
        GitTree::Unknown => (None, None),
    };
    GitTreeRow { mount, git, top }
}

fn copy_ok(answer: CopyAnswer) -> LibraryCopyOk {
    LibraryCopyOk {
        items: answer
            .items
            .into_iter()
            .map(|CopyItem { path, outcome }| {
                let (status, code, args, done) = outcome_parts(outcome);
                let (to, trashed) = match done {
                    Some(Copied { to, trashed }) => {
                        (Some(to), trashed.into_iter().map(address_row).collect())
                    }
                    None => (None, Vec::new()),
                };
                CopyItemRow {
                    path,
                    status,
                    to,
                    trashed,
                    code,
                    args,
                }
            })
            .collect(),
    }
}

fn delete_answer(answer: DeleteAnswer) -> DeletePortAnswer {
    DeletePortAnswer {
        items: answer
            .items
            .into_iter()
            .map(|DeleteItem { path, outcome }| {
                let (status, code, args, done) = outcome_parts(outcome);
                DeleteItemRow {
                    path,
                    status,
                    trashed: done.map(address_row),
                    code,
                    args,
                }
            })
            .collect(),
        detached: answer.detached,
        detached_exact: answer.detached_exact,
        written: answer.written,
        skipped: answer
            .skipped
            .into_iter()
            .map(|skip| path_reason(skip.path, skip.reason))
            .collect(),
        agents: answer.agents,
        stopped: answer
            .stopped
            .map(|stop| relink_stop_row("library.delete", stop.path, port(stop.refusal))),
        unfixed: answer.unfixed.map(unfixed_port),
        new_agent_preset: answer.new_agent_preset.as_ref().map(new_agent_preset_row),
    }
}

// ADR-0581 decision 3
fn delete_plan_ok(answer: DeletePreview) -> LibraryDeletePlanOk {
    LibraryDeletePlanOk {
        items: answer
            .items
            .into_iter()
            .map(
                |PlannedDelete {
                     path,
                     outcome,
                     plan,
                 }| {
                    let (would, why) = match outcome {
                        Outcome::Done(()) => ("delete", None),
                        Outcome::Skipped(skip) => ("skip", Some(skip_reason(skip))),
                        Outcome::Conflict(why) | Outcome::Failed(why) => ("fail", Some(why)),
                    };
                    DeletePlanItemRow {
                        path,
                        would: would.to_owned(),
                        reason: why.map(reason_row),
                        plan: plan.map(delete_plan_row),
                    }
                },
            )
            .collect(),
        plan_digest: answer.plan.plan_digest.clone(),
        plan: delete_plan_row(answer.plan),
    }
}

/// A plan as declared — the keys and values of the `plan` in [`DeletePlan::to_json`], an empty line there left out here
/// empty. ★Destructured (without `..`)★ — a line added to the plan stops compilation here.
// ADR-0581 decision 3
fn delete_plan_row(plan: DeletePlan) -> DeletePlanRow {
    let DeletePlan {
        presets,
        agents,
        new_agent_preset,
        default_slot,
        new_agent_preset_unset,
        roles,
        plan_digest: _,
        detach_accepted: _,
    } = plan;
    let named = |agents: Vec<(AgentId, String)>| {
        agents
            .into_iter()
            .map(|(id, name)| AgentRefRow {
                id: id.to_string(),
                name,
            })
            .collect()
    };
    DeletePlanRow {
        presets,
        agents: named(agents),
        new_agent_preset: new_agent_preset.map(|path| NewAgentPresetGoesRow {
            path,
            detach_resets_to: DEFAULT_PRESET_PATH.to_owned(),
        }),
        default_slot: named(default_slot),
        new_agent_preset_unset,
        roles: roles
            .into_iter()
            .map(|role| BuiltInRoleRow {
                role: role.word().to_owned(),
                path: role.known().spelling().to_owned(),
            })
            .collect(),
    }
}

fn restore_ok(answer: RestoreAnswer) -> LibraryRestoreOk {
    LibraryRestoreOk {
        items: answer
            .items
            .into_iter()
            .map(|RestoreItem { row, outcome }| {
                let (status, code, args, to) = outcome_parts(outcome);
                RestoreItemRow {
                    mount: row.mount,
                    bundle: row.bundle,
                    path: row.path,
                    status,
                    to,
                    code,
                    args,
                }
            })
            .collect(),
    }
}

/// An emptying's answer as declared: each row's and bundle's outcome as its word; a row that is not gone carries its
/// reason's code and args as built (no `line` — a per-row reason has none), a bundle left untouched its reason.
// ADR-0408 decision 2
// ADR-0419
fn emptied_ok(answer: EmptyAnswer) -> LibraryEmptyTrashOk {
    let bundle_word = |outcome: BundleOutcome| match outcome {
        BundleOutcome::Gone => "gone",
        BundleOutcome::Remaining => "remaining",
        BundleOutcome::NotFound => "not_found",
    };
    LibraryEmptyTrashOk {
        rows: answer
            .rows
            .into_iter()
            .map(|crate::trash::EmptiedRow { row, outcome }| {
                let (outcome, why) = match outcome {
                    Emptied::Gone => ("gone", None),
                    Emptied::Remaining(why) => ("remaining", Some(why)),
                    Emptied::NotFound(why) => ("not_found", Some(why)),
                };
                let (code, args) =
                    why.map_or((None, Value::Null), |why| (Some(why.code), why.args));
                EmptiedRow {
                    mount: row.mount,
                    bundle: row.bundle,
                    path: row.path,
                    outcome: outcome.to_owned(),
                    code,
                    args,
                }
            })
            .collect(),
        bundles: answer
            .bundles
            .into_iter()
            .map(
                |EmptiedBundle {
                     mount,
                     bundle,
                     outcome,
                     untouched,
                 }| EmptiedBundleRow {
                    mount,
                    bundle,
                    outcome: bundle_word(outcome).to_owned(),
                    untouched: untouched.map(|why| TrashProblemRow {
                        code: why.code,
                        args: why.args,
                    }),
                },
            )
            .collect(),
    }
}

fn trash_ok(listing: TrashListing) -> LibraryListTrashOk {
    LibraryListTrashOk {
        mounts: listing.mounts.iter().map(mount_trash_row).collect(),
    }
}

fn mount_trash_row(trash: &MountTrash) -> MountTrashRow {
    let (problem, bundles) = match &trash.view {
        Ok(bundles) => (
            None,
            bundles
                .iter()
                .map(|bundle| bundle_row(trash, bundle))
                .collect(),
        ),
        Err(why) => (
            Some(TrashProblemRow {
                code: why.code.clone(),
                args: why.args.clone(),
            }),
            Vec::new(),
        ),
    };
    MountTrashRow {
        mount: trash.mount.as_str().to_owned(),
        problem,
        bundles,
    }
}

fn bundle_row(trash: &MountTrash, bundle: &BundleView) -> TrashBundleRow {
    let (source, why) = match &bundle.source {
        RowSource::Record => ("record", None),
        RowSource::NoRecord => ("no_record", None),
        RowSource::Unreadable { why } => ("record_unreadable", Some(why.clone())),
        RowSource::Unchecked => ("unchecked", None),
    };
    TrashBundleRow {
        bundle: bundle.id.as_str().to_owned(),
        deleted_at: bundle.id.deleted_at_rfc3339(),
        source: source.to_owned(),
        why,
        trouble: bundle.trouble.clone(),
        rows: bundle.rows.iter().map(|row| view_row(trash, row)).collect(),
    }
}

/// A trash row as declared — `restorable` as `library.restore` admits a row before anything else: a root or found row,
/// no staging, present, and an original that holds no dot or temp name (ops `restorable`).
// ADR-0419
fn view_row(trash: &MountTrash, row: &TrashRow) -> TrashViewRow {
    let original = trash.original(row);
    let (state, entry, why) = match &row.state {
        RootState::Present(kind) => {
            let entry = match kind {
                EntryKind::File => "file",
                EntryKind::Folder => "folder",
                EntryKind::Link => "link",
            };
            ("present", Some(entry.to_owned()), None)
        }
        RootState::ThroughLink => ("through_link", None, None),
        RootState::Failed(why) => ("failed", None, Some(why.clone())),
    };
    let kind = match row.kind {
        RowKind::Root => "root",
        RowKind::Found => "found",
        RowKind::Other => "other",
    };
    let restorable = row.kind != RowKind::Other
        && !row.staging
        && matches!(row.state, RootState::Present(_))
        && admits_inside(&original);
    TrashViewRow {
        path: row.path.as_str().to_owned(),
        original: original.as_str().to_owned(),
        kind: kind.to_owned(),
        state: state.to_owned(),
        entry,
        why,
        staging: row.staging,
        intended: row
            .intended
            .as_ref()
            .map(|path| virtual_path(&trash.mount, Some(path)).as_str().to_owned()),
        restorable,
    }
}

fn preset_view(view: crate::edit::PresetView) -> declared::PresetView {
    let entries = |rows: Vec<PresetRow>| rows.into_iter().map(entry_row).collect();
    declared::PresetView {
        path: view.path,
        rev: view.rev,
        description: view.description,
        presets: entries(view.presets),
        instructions: entries(view.instructions),
        skills: entries(view.skills),
        hooks: entries(view.hooks),
        settings: entries(view.settings),
        folders: view.folders.into_iter().map(folder_row).collect(),
        conflicts: view.conflicts.into_iter().map(problem_row).collect(),
        problems: view.problems.into_iter().map(problem_row).collect(),
        notices: view.notices.into_iter().map(launch_notice_row).collect(),
        agents: count(view.agents),
    }
}

fn entry_row(row: PresetRow) -> PresetEntryRow {
    PresetEntryRow {
        path: row.path,
        harness: row.backend,
        line: row.line,
        state: row.state.map(reason_row),
        fields: row.fields,
    }
}

fn folder_row(folder: PresetFolder) -> FolderRow {
    let (status, status_why) = status_words(folder.status);
    FolderRow {
        path: folder.path,
        line: folder.line,
        status,
        status_why,
    }
}

/// A folder stat as a word, and the reason only `unreadable` carries; `None` = not stat'ed.
fn status_words(status: Option<FolderStatus>) -> (Option<String>, Option<String>) {
    let (word, why) = match status {
        None => return (None, None),
        Some(FolderStatus::Ok) => ("ok", None),
        Some(FolderStatus::Missing) => ("missing", None),
        Some(FolderStatus::NotADirectory) => ("not_a_directory", None),
        Some(FolderStatus::Unreadable(why)) => ("unreadable", Some(why)),
    };
    (Some(word.to_owned()), why)
}

/// A partial edit's answer as the declared `{applied, skipped, view}` parts.
fn partial(edit: PartialEdit) -> (Vec<String>, Vec<SkippedRow>, declared::PresetView) {
    let skipped = edit.skipped.into_iter().map(skipped_row).collect();
    (edit.applied, skipped, preset_view(edit.view))
}

/// A skip as the declared row — the reason's `code` · `args` · `line` beside the item.
fn skipped_row(Skipped { item, reason }: Skipped) -> SkippedRow {
    SkippedRow {
        item,
        code: reason.code,
        args: reason.args,
        line: reason.line,
    }
}

/// The `agent.presets` view in declared rows, by id. ★Destructured (without `..`)★ — a field added to the body's view
/// stops compilation here instead of being dropped.
fn agent_view(view: AgentPresetsView) -> AgentPresetsPortView {
    let AgentPresetsView {
        agent,
        default_preset,
        presets,
        cwd,
        workspace_lock,
        backend,
        mode,
        base_rev,
        takes_presets,
        folders,
        conflicts,
        problems,
        notices,
    } = view;
    AgentPresetsPortView {
        agent_id: agent,
        default_preset,
        presets,
        cwd: cwd.to_string_lossy().into_owned(),
        workspace_lock: workspace_lock.map(|lock| lock.word().to_owned()),
        harness: backend,
        mode: declared_mode(mode),
        base_rev,
        takes_presets,
        folders: folders.into_iter().map(agent_folder_row).collect(),
        conflicts: conflicts.into_iter().map(problem_row).collect(),
        problems: problems.into_iter().map(problem_row).collect(),
        notices: notices.into_iter().map(launch_notice_row).collect(),
    }
}

/// An `agent.rosterSummary` row: `blocked` when a launch would refuse now or the last launch was refused, else `warning`
/// when it would skip rows or its backend and mode leave something out, else `none`. A row of the last refusal the
/// resolution finds too stands in `reasons` alone.
// ADR-0387
// ADR-0582
fn roster_summary_row(summary: RosterSummary) -> RosterSummaryPortRow {
    let RosterSummary {
        agent,
        backend,
        mode,
        resolution,
        omissions,
        mut last_refusal,
    } = summary;
    let (reasons, skipped) = match &resolution {
        Some(resolution) => (
            resolution
                .blocked()
                .map(|blocked| blocked.reasons)
                .unwrap_or_default(),
            resolution.skipped(),
        ),
        None => (Vec::new(), Vec::new()),
    };
    last_refusal.retain(|row| !reasons.contains(row));
    let severity = if !reasons.is_empty() || !last_refusal.is_empty() {
        SEVERITY_BLOCKED
    } else if !skipped.is_empty() || !omissions.is_empty() {
        SEVERITY_WARNING
    } else {
        SEVERITY_NONE
    };
    RosterSummaryPortRow {
        agent_id: agent,
        backend,
        mode: declared_mode(mode),
        takes_presets: resolution.is_some(),
        severity: severity.to_owned(),
        reasons: reasons.into_iter().map(problem_row).collect(),
        skipped: skipped.into_iter().map(problem_row).collect(),
        omissions: omissions.into_iter().map(launch_notice_row).collect(),
        last_refusal: last_refusal.into_iter().map(problem_row).collect(),
    }
}

fn agent_folder_row(folder: ResolvedFolder) -> AgentFolderRow {
    let (status, status_why) = status_words(folder.status);
    AgentFolderRow {
        path: folder.path.to_string_lossy().into_owned(),
        via: folder.via,
        line: folder.line,
        status,
        status_why,
    }
}

fn new_presets(judged: NewPresets) -> NewAgentPresets {
    NewAgentPresets {
        attachments: judged.attachments,
        skipped: judged.skipped.into_iter().map(skipped_row).collect(),
        change: judged.change,
    }
}

fn declared_mode(mode: CoreOutputFormat) -> AgentOutputFormat {
    match mode {
        CoreOutputFormat::Terminal => AgentOutputFormat::Terminal,
        CoreOutputFormat::StreamJson => AgentOutputFormat::StreamJson,
    }
}

fn check_ok(answer: CheckAnswer) -> PresetCheckOk {
    PresetCheckOk {
        save_refuses: answer.save_refuses,
        folders: answer.folders.into_iter().map(folder_row).collect(),
        conflicts: answer.conflicts.into_iter().map(problem_row).collect(),
        problems: answer.problems.into_iter().map(problem_row).collect(),
        candidates: answer.candidates.into_iter().map(candidate_row).collect(),
    }
}

/// The preset file's list a declared section word names.
fn list_name(section: PresetSection) -> ListName {
    match section {
        PresetSection::Presets => ListName::Presets,
        PresetSection::Instructions => ListName::Instructions,
        PresetSection::Skills => ListName::Skills,
        PresetSection::Hooks => ListName::Hooks,
        PresetSection::Settings => ListName::Settings,
        PresetSection::Folders => ListName::Folders,
    }
}

fn candidate_row(verdict: CandidateVerdict) -> PresetCandidateRow {
    let (code, args) = match verdict.blocked {
        Some(reason) => (Some(reason.code), reason.args),
        None => (None, Value::Null),
    };
    PresetCandidateRow {
        path: verdict.path,
        kind: verdict.kind.as_ref().and_then(library_kind),
        code,
        args,
    }
}

fn preset_draft(draft: &PresetDraftInput) -> PresetDraft {
    let items = |entries: &[PresetEntryArg]| {
        entries
            .iter()
            .map(|entry| NewItem {
                path: entry.path.clone(),
                backend: entry.harness.clone(),
            })
            .collect()
    };
    PresetDraft {
        presets: draft.presets.as_deref().map(items),
        instructions: draft.instructions.as_deref().map(items),
        skills: draft.skills.as_deref().map(items),
        hooks: draft.hooks.as_deref().map(items),
        settings: draft.settings.as_deref().map(items),
        folders: draft.folders.clone(),
    }
}

fn preview_ok(preview: FolderPreview) -> PresetPreviewFolderOk {
    PresetPreviewFolderOk {
        path: preview.path.map(|path| path.to_string_lossy().into_owned()),
        refused: preview.refused.map(|refused| PreviewRefusalRow {
            path: refused.path,
            code: refused.code.to_owned(),
            why: refused.why,
        }),
        loads: preview
            .loads
            .into_iter()
            .map(|load| PreviewLoadRow {
                harness: load.backend.to_owned(),
                mode: declared_mode(load.mode),
                predicted: load.predicted,
                set: preview_set(load.set),
                unread: load.unread,
            })
            .collect(),
        truncated: preview.truncated,
        skipped: preview.skipped,
        unlisted: preview.unlisted,
    }
}

/// The agent port's load set as rows — folder-relative paths `/`-separated, as the omission notice spells them.
fn preview_set(set: FolderLoadSet) -> PreviewSetRow {
    let items = |loads: Vec<FolderLoad>| -> Vec<PreviewItemRow> {
        loads
            .into_iter()
            .map(|load| PreviewItemRow {
                path: slash_path(&load.path),
                kind: load_kind(load.kind),
            })
            .collect()
    };
    PreviewSetRow {
        loads: items(set.loads),
        omitted: items(set.omitted),
        carried: items(set.carried),
        unsure: set.unsure.into_iter().map(unsure_row).collect(),
        malformed: set
            .malformed
            .into_iter()
            .map(|malformed| path_reason(slash_path(&malformed.path), malformed.reason))
            .collect(),
        skill_names: set
            .skill_names
            .into_iter()
            .map(|skill| PreviewSkillNameRow {
                path: slash_path(&skill.path),
                name: skill.name,
            })
            .collect(),
    }
}

fn load_kind(kind: FolderLoadKind) -> FolderLoadKindWord {
    match kind {
        FolderLoadKind::Instructions => FolderLoadKindWord::Instructions,
        FolderLoadKind::Rule => FolderLoadKindWord::Rule,
        FolderLoadKind::Skill => FolderLoadKindWord::Skill,
        FolderLoadKind::Agent => FolderLoadKindWord::Agent,
        FolderLoadKind::Command => FolderLoadKindWord::Command,
        FolderLoadKind::SkillRoot => FolderLoadKindWord::SkillRoot,
    }
}

/// The variant as a word; its payload text in `message` and the front matter's line in `line`.
fn unsure_row(unsure: FolderUnsure) -> PreviewUnsureRow {
    let (why, message, line) = match unsure.why {
        UnsureWhy::Unreadable(error) => ("unreadable", Some(error), None),
        UnsureWhy::FrontMatter(error) => ("front_matter", Some(error.message), error.line),
        UnsureWhy::Link => ("link", None, None),
        UnsureWhy::DashesInFrontMatter => ("dashes_in_front_matter", None, None),
        UnsureWhy::UnclearPaths => ("unclear_paths", None, None),
        UnsureWhy::EmptyBody => ("empty_body", None, None),
        UnsureWhy::HookKeys => ("hook_keys", None, None),
        UnsureWhy::SkillFileInCommandFolder => ("skill_file_in_command_folder", None, None),
    };
    PreviewUnsureRow {
        path: slash_path(&unsure.path),
        kind: unsure.kind.map(load_kind),
        why: why.to_owned(),
        message,
        line,
    }
}

fn list_row(row: ListRow) -> declared::ListRow {
    declared::ListRow {
        path: row.path,
        kind: row.kind.listed().as_ref().and_then(library_kind),
        name: row.name,
        state: row.state.map(reason_row),
        references: count(row.references),
        description: row.description,
        default_state: row.default_state.map(|state| state.word().to_owned()),
    }
}

fn reason_row(reason: Reason) -> ReasonRow {
    ReasonRow {
        code: reason.code,
        args: reason.args,
        line: reason.line,
    }
}

fn path_reason(path: String, reason: Reason) -> PathReasonRow {
    PathReasonRow {
        path,
        code: reason.code,
        args: reason.args,
        line: reason.line,
    }
}

/// A listed kind ([`ItemKind::listed`]) as the declared word; `Broken` has none.
fn library_kind(kind: &ItemKind) -> Option<LibraryKind> {
    match kind {
        ItemKind::Instruction => Some(LibraryKind::Instruction),
        ItemKind::Skill => Some(LibraryKind::Skill),
        ItemKind::SkillFile => Some(LibraryKind::SkillFile),
        ItemKind::Hook => Some(LibraryKind::Hook),
        ItemKind::HookFile => Some(LibraryKind::HookFile),
        ItemKind::Settings => Some(LibraryKind::Settings),
        ItemKind::Preset => Some(LibraryKind::Preset),
        ItemKind::Broken { .. } => None,
    }
}

/// The catalog kind a declared word filters by.
fn item_kind(kind: &LibraryKind) -> ItemKind {
    match kind {
        LibraryKind::Instruction => ItemKind::Instruction,
        LibraryKind::Skill => ItemKind::Skill,
        LibraryKind::SkillFile => ItemKind::SkillFile,
        LibraryKind::Hook => ItemKind::Hook,
        LibraryKind::HookFile => ItemKind::HookFile,
        LibraryKind::Settings => ItemKind::Settings,
        LibraryKind::Preset => ItemKind::Preset,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::Arc;

    use engram_dashboard_agent::launch::BlockReason;
    use engram_dashboard_agent::profile::{
        AgentLaunch, AgentProfile, AttachedPreset, NewAgentPreset, ProfileRegistry, ProfileStore,
        Refusal, StoreError, StoredProfiles,
    };
    use engram_dashboard_agent::profile_edit::{
        Attachments, PresetPathRename, ProfileEditError, ProfileEditPort, WorkspaceLock,
    };
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::backends::fake::Registry;
    use crate::config::{LibraryConfig, MountPlace};
    use crate::folder::{BoundedIo, LaunchWaits, StdFolderOps, ThreadSpawn, IO_LIMIT, LIST_CAP};
    use crate::format::read::ITEM_PATH_INVALID;
    use crate::relink::{RelinkSkip, RelinkStop};
    use crate::store::{FsStore, LibraryStore};
    use crate::{LibraryValues, LIBRARY_UNAVAILABLE, PATH_THROUGH_LINK};
    use engram_dashboard_agent::commands::{MountStatusRow, PointingRow};
    use engram_dashboard_agent::library_commands::REMOVE_OUTCOME_REMOVED;
    use engram_dashboard_platform::fs::{link_dir, unlink_dir};

    struct Fixed(Vec<AgentProfile>);

    impl ProfileStore for Fixed {
        fn save(&self, _: &StoredProfiles) -> Result<(), StoreError> {
            Ok(())
        }
        fn load(&self) -> StoredProfiles {
            self.0.clone().into()
        }
    }

    fn agent(presets: &[&str], default_preset: bool) -> AgentProfile {
        let command = AgentLaunch::Program {
            program: "sh".to_owned(),
            args: Vec::new(),
        };
        let mut profile = AgentProfile::new(
            "a".to_owned(),
            command,
            PathBuf::from("/work"),
            Vec::new(),
            false,
        );
        profile.default_preset = default_preset;
        profile.presets = presets
            .iter()
            .map(|path| AttachedPreset {
                path: (*path).to_owned(),
            })
            .collect();
        profile
    }

    /// A temp folder holding the library root `lib\` (published when `root`) over the real store, a registry over the
    /// profiles, no built-in folder and no profile-edit port.
    struct World {
        _temp: TempDir,
        base: PathBuf,
        registry: Arc<ProfileRegistry>,
        svc: Arc<LibraryService>,
    }

    impl Drop for World {
        fn drop(&mut self) {
            let link = self.base.join("lib").join("team");
            if fs::symlink_metadata(&link).is_ok_and(|meta| meta.file_type().is_symlink()) {
                if let Err(e) = unlink_dir(&link) {
                    eprintln!("could not remove the test link {}: {e}", link.display());
                }
            }
        }
    }

    impl World {
        fn new(profiles: Vec<AgentProfile>) -> World {
            World::make(profiles, true)
        }

        fn make(profiles: Vec<AgentProfile>, root: bool) -> World {
            World::build(profiles, root, None)
        }

        /// A world whose built-in mount holds the default preset (`built-in/presets/default.yaml`) as `default_preset`
        /// (the other well-known paths missing).
        fn with_default_preset(profiles: Vec<AgentProfile>, default_preset: &str) -> World {
            World::build(profiles, true, Some(default_preset))
        }

        fn build(profiles: Vec<AgentProfile>, root: bool, default_preset: Option<&str>) -> World {
            let temp = tempfile::tempdir().unwrap();
            let base = dunce::canonicalize(temp.path()).unwrap();
            fs::create_dir_all(base.join("lib")).unwrap();
            if let Some(text) = default_preset {
                let file = base.join("builtin").join("presets").join("default.yaml");
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            }
            let state = base.join("state");
            fs::create_dir_all(&state).unwrap();
            let config = match root {
                true => LibraryConfig::usable(&state, MountPlace::Explicit(base.join("lib"))),
                false => LibraryConfig::missing(&state),
            };
            let registry = Arc::new(ProfileRegistry::new(Arc::new(Fixed(profiles))));
            let values = LibraryValues {
                registry: Arc::clone(&registry),
                backends: Arc::new(Registry::builtin_like()),
                config,
                default_root: base.join("default-library"),
                daemon_id: "test-daemon".to_owned(),
                root_generation_base: 7,
                builtin_dir: default_preset.map(|_| base.join("builtin")),
                shipped_dir: None,
                shipped_digests: Default::default(),
                launch_root: base.join("launch"),
                home: None,
                env: Arc::new(|_| None),
            };
            let io = BoundedIo::new(
                IO_LIMIT,
                LaunchWaits::LAUNCH,
                LIST_CAP,
                Arc::new(StdFolderOps),
                Arc::new(ThreadSpawn),
            );
            let svc = Arc::new(LibraryService::new(
                values,
                Arc::new(FsStore) as Arc<dyn LibraryStore>,
                io,
            ));
            World {
                _temp: temp,
                base,
                registry,
                svc,
            }
        }

        /// Plugs a profile-edit port over the world's registry — keep the answer alive while the port is needed.
        fn plug(&self) -> Arc<RegistryPort> {
            let port = Arc::new(RegistryPort(Arc::clone(&self.registry)));
            let weak: std::sync::Weak<RegistryPort> = Arc::downgrade(&port);
            self.svc.plug_profile_edit(weak);
            port
        }

        fn put(&self, rel: &str, text: &str) {
            let path = self.base.join("lib").join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// Writes `rel` (`/`-separated) in the built-in mount's folder.
        fn put_builtin(&self, rel: &str, text: &str) {
            let path = crate::mounts::MountPath::parse(rel)
                .unwrap()
                .to_path(&self.base.join("builtin"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        /// The service through the port, as the daemon table holds it.
        fn port(&self) -> &dyn LibraryCommandHost {
            &*self.svc
        }

        fn list(
            &self,
            folder: Option<&str>,
            query: Option<&str>,
            kinds: &[LibraryKind],
        ) -> LibraryListOk {
            self.port()
                .list(folder, query, kinds)
                .unwrap_or_else(|e| panic!("list: {e:?}"))
        }
    }

    /// A profile-edit port that writes the attachments into the registry, as the manager does, and answers no
    /// working-folder lock.
    struct RegistryPort(Arc<ProfileRegistry>);

    impl ProfileEditPort for RegistryPort {
        fn set_attachments(&self, id: AgentId, next: Attachments) -> Result<(), ProfileEditError> {
            let present = self.0.try_update_with(id, |profile| {
                profile.default_preset = next.default_preset;
                profile.presets = next.presets;
            })?;
            match present {
                true => Ok(()),
                false => Err(ProfileEditError::NotFound(id)),
            }
        }

        fn rewrite_preset_paths(
            &self,
            _: &[PresetPathRename],
        ) -> Result<engram_dashboard_agent::profile_edit::Rewritten, ProfileEditError> {
            unreachable!("not an agent-preset command's call")
        }

        fn remove_preset_paths(&self, _: &[String]) -> Result<Vec<AgentId>, ProfileEditError> {
            unreachable!("not an agent-preset command's call")
        }

        fn reset_new_agent_preset(&self, _: &str) -> Result<bool, ProfileEditError> {
            unreachable!("not an agent-preset command's call")
        }

        fn workspace_lock(&self, id: AgentId) -> Result<Option<WorkspaceLock>, ProfileEditError> {
            match self.0.get(id) {
                Some(_) => Ok(None),
                None => Err(ProfileEditError::NotFound(id)),
            }
        }
    }

    fn refused<T: std::fmt::Debug>(answer: Result<T, PortRefusal>) -> (PortClass, Reason) {
        match answer {
            Err(PortRefusal::Refused { class, reason }) => (class, reason),
            other => panic!("expected a refusal: {other:?}"),
        }
    }

    fn paths(rows: &[declared::ListRow]) -> Vec<&str> {
        rows.iter().map(|row| row.path.as_str()).collect()
    }

    const SKILL: &str = "---\nname: s1\ndescription: Says hello\n---\n";

    /// `library.status` and the mount commands carry the bodies' answers field by field, in the declared words
    /// (ADR-0400 decision 7).
    #[test]
    fn status_and_the_mount_commands_carry_the_body_answer_field_by_field() {
        let w = World::new(vec![agent(&["team/P.yaml"], false)]);
        let body = w.svc.status();
        let out = w.port().status().expect("status");
        let library = MountStatusRow {
            name: "library".to_owned(),
            path: w.base.join("lib").display().to_string(),
            default: false,
            builtin: false,
            writable: true,
            state: "ok".to_owned(),
            state_why: None,
            deleted_defaults: None,
        };
        assert_eq!(
            out,
            LibraryStatusOk {
                daemon_id: "test-daemon".to_owned(),
                mounts: vec![library.clone()],
                config: "ok".to_owned(),
                config_why: None,
                suggested_new: w.base.join("default-library").display().to_string(),
                root_generation: body.root_generation,
            }
        );

        let other = w.base.join("other");
        let added = w
            .port()
            .add_mount("team", &other.display().to_string(), true)
            .expect("add");
        assert_eq!(
            added.already_pointing,
            PointingRow {
                presets: 0,
                agents: 1
            }
        );
        let team = MountStatusRow {
            name: "team".to_owned(),
            path: other.display().to_string(),
            ..library.clone()
        };
        assert_eq!(added.mounts, [library.clone(), team]);
        assert_eq!(added.root_generation, w.svc.status().root_generation);
        assert_ne!(added.root_generation, body.root_generation);

        let removed = w.port().remove_mount("team").expect("remove");
        assert_eq!(
            (removed.outcome.as_str(), removed.now_absent),
            (
                REMOVE_OUTCOME_REMOVED,
                PointingRow {
                    presets: 0,
                    agents: 1
                }
            )
        );
        assert_eq!(removed.mounts, [library.clone()]);

        let moved_to = w.base.join("lib2");
        let moved = w
            .port()
            .relocate_mount("library", &moved_to.display().to_string(), true)
            .expect("relocate");
        assert_eq!(moved.mounts[0].path, moved_to.display().to_string());
        assert_eq!(moved.root_generation, w.svc.status().root_generation);
    }

    /// With no mount registered the status lists only the built-in.
    #[test]
    fn with_no_mount_the_status_lists_only_the_builtin() {
        let w = World::make(Vec::new(), false);
        let out = w.port().status().expect("status");
        assert!(
            out.mounts.is_empty(),
            "a world with no built-in folder has no built-in mount"
        );
    }

    /// Every path argument that is not a library path refuses `InvalidArgument` · `item-path-invalid` with nothing
    /// done — the old built-in spelling included, its `why` naming the new one (ADR-0400 decision 20).
    #[test]
    fn every_path_argument_that_is_not_a_library_path_is_refused_item_path_invalid() {
        let w = World::new(Vec::new());
        let port = w.port();
        let (_, old) = refused(port.read("engram:/default", false));
        assert!(
            old.args["why"]
                .as_str()
                .unwrap()
                .contains("\"built-in/presets/default.yaml\""),
            "{old:?}"
        );
        let cases: Vec<(&str, (PortClass, Reason))> = vec![
            ("read", refused(port.read("../x.md", false))),
            ("read old built-in", (PortClass::InvalidArgument, old)),
            (
                "list old built-in",
                refused(port.list(Some("engram:/default"), None, &[])),
            ),
            (
                "list",
                refused(port.list(Some("library/a/../b"), None, &[])),
            ),
            ("refresh", refused(port.refresh(Some("/abs")))),
            (
                "newFolder",
                refused(port.new_folder(Some("a\\b"), "x", None)),
            ),
            (
                "newFile",
                refused(port.new_file(Some(".."), "x", LibraryNewFileKind::Markdown, None)),
            ),
            ("relink from", refused(port.relink("..", "a.md", None))),
            (
                "relink to",
                refused(port.relink("library/a.md", "b/", None)),
            ),
        ];
        for (what, (class, reason)) in cases {
            assert_eq!(
                (class, reason.code.as_str()),
                (PortClass::InvalidArgument, ITEM_PATH_INVALID),
                "{what}"
            );
        }
        for (class, reason) in [
            refused(port.add_mount("team", "relative/lib", false)),
            refused(port.relocate_mount("library", "relative/lib", false)),
        ] {
            assert_eq!(
                (class, reason.code.as_str()),
                (PortClass::InvalidArgument, ITEM_PATH_INVALID)
            );
        }
    }

    /// `list`'s bare reason gets the class `Unavailable` and names the mount; the whole-tree reads answer partially,
    /// naming the mount in `unavailable` and carrying its state on its row (ADR-0400 decisions 4 and 6).
    #[test]
    fn reads_in_a_mount_that_cannot_be_read_refuse_unavailable_and_whole_tree_reads_answer_partially(
    ) {
        let w = World::make(Vec::new(), true);
        // The mount's folder is gone before the first scan: it is not walked.
        fs::remove_dir_all(w.base.join("lib")).unwrap();
        let (class, reason) = refused(w.port().list(Some("library"), None, &[]));
        assert_eq!(
            (class, reason.code.as_str(), &reason.args["mount"]),
            (
                PortClass::Unavailable,
                LIBRARY_UNAVAILABLE,
                &json!("library")
            )
        );
        let missing = || {
            vec![UnavailableMountRow {
                mount: "library".to_owned(),
                state: "missing".to_owned(),
                why: "missing".to_owned(),
            }]
        };
        let folders = w.port().folders().expect("a partial answer");
        assert_eq!(
            folders.folders.last(),
            Some(&LibraryFolderRow {
                path: "library".to_owned(),
                name: "library".to_owned(),
                skill: false,
                hook: false,
                state: Some("missing".to_owned()),
                state_why: Some("missing".to_owned()),
            })
        );
        let paths: Vec<&str> = folders
            .folders
            .iter()
            .map(|row| row.path.as_str())
            .collect();
        assert_eq!(paths, ["library"]);
        assert_eq!(folders.unavailable, missing());
        let found = w
            .port()
            .list(None, Some("a.md"), &[])
            .expect("a partial answer");
        assert!(found.rows.is_empty());
        assert_eq!(found.unavailable, missing());
        let top = w.port().list(None, None, &[]).expect("the mounts");
        assert_eq!(top.folders[0].path, "library");
        assert_eq!(
            (top.folders[0].state.as_deref(), top.unavailable.len()),
            (Some("missing"), 0),
            "the virtual root carries the state on the mount's row"
        );
    }

    /// A refresh that cannot scan is a report, never a refusal: one `errors` row — naming the mount a whole refresh
    /// could not walk, or with no path when the folder asked for could not be scanned.
    #[test]
    fn a_refresh_that_cannot_scan_answers_one_error_row() {
        let w = World::make(Vec::new(), true);
        fs::remove_dir_all(w.base.join("lib")).unwrap();
        let out = w.port().refresh(None).expect("a report");
        assert_eq!(out.errors.len(), 1, "{out:?}");
        assert_eq!(out.errors[0].path.as_deref(), Some("library"));
        assert_eq!((out.changed, out.problems.len()), (0, 0));
        let out = w.port().refresh(Some("library/a")).expect("a report");
        assert_eq!(out.errors.len(), 1, "{out:?}");
        assert_eq!(out.errors[0].path, None);
        assert_eq!((out.changed, out.problems.len()), (0, 0));
    }

    /// The report is carried as built: each problem keeps its path, code, args and line; links, no-kind files and
    /// errors keep their paths.
    #[test]
    fn a_refresh_report_is_carried_as_built() {
        let lp = |text: &str| crate::path::LibPath::parse(text).unwrap();
        let report = RefreshReport {
            changed: 3,
            problems: vec![(
                lp("library/p.yaml"),
                Reason {
                    code: "yaml-syntax".to_owned(),
                    args: json!({ "message": "m" }),
                    line: Some(2),
                },
            )],
            no_kind: vec![lp("library/n.yaml")],
            skipped_links: vec![lp("library/team")],
            errors: vec![
                (Some(lp("library/d")), "denied".to_owned()),
                (None, "gone".to_owned()),
            ],
        };
        assert_eq!(
            refresh_ok(report),
            LibraryRefreshOk {
                changed: 3,
                problems: vec![PathReasonRow {
                    path: "library/p.yaml".to_owned(),
                    code: "yaml-syntax".to_owned(),
                    args: json!({ "message": "m" }),
                    line: Some(2),
                }],
                no_kind: vec!["library/n.yaml".to_owned()],
                skipped_links: vec!["library/team".to_owned()],
                errors: vec![
                    RefreshErrorRow {
                        path: Some("library/d".to_owned()),
                        why: "denied".to_owned(),
                    },
                    RefreshErrorRow {
                        path: None,
                        why: "gone".to_owned(),
                    },
                ],
            }
        );
    }

    /// A skill folder lists as `Skill` in its parent; its `SKILL.md` lists inside it as `SkillFile`, and `kinds`
    /// matches that row only by `SkillFile` — `Skill` does not.
    #[test]
    fn a_skill_file_row_is_matched_only_by_skill_file() {
        let w = World::new(Vec::new());
        w.put("skills/s1/SKILL.md", SKILL);
        let parent = w.list(Some("library/skills"), None, &[LibraryKind::Skill]);
        assert_eq!(paths(&parent.rows), ["library/skills/s1"]);
        assert_eq!(parent.rows[0].kind, Some(LibraryKind::Skill));
        assert_eq!(parent.rows[0].name, "s1");

        let inside = w.list(Some("library/skills/s1"), None, &[]);
        assert_eq!(paths(&inside.rows), ["library/skills/s1/SKILL.md"]);
        assert_eq!(inside.rows[0].kind, Some(LibraryKind::SkillFile));
        let by_file = w.list(Some("library/skills/s1"), None, &[LibraryKind::SkillFile]);
        assert_eq!(paths(&by_file.rows), ["library/skills/s1/SKILL.md"]);
        let by_skill = w.list(Some("library/skills/s1"), None, &[LibraryKind::Skill]);
        assert!(by_skill.rows.is_empty(), "{by_skill:?}");
    }

    /// A hook folder lists as `Hook` — named by its folder, described by its `hooks.json`'s `description`, a shape
    /// failure as its state; its `hooks.json` lists inside it as `HookFile`, matched only by `HookFile`; and
    /// `library.folders` marks the folder `hook`. A folder holding a `SKILL.md` too is a skill, not a hook.
    // ADR-0420
    #[test]
    fn a_hook_folder_lists_as_hook_and_is_marked_in_the_folder_rows() {
        let w = World::new(Vec::new());
        w.put(
            "hooks/notify/hooks.json",
            r#"{"description": "Notifies", "hooks": {}}"#,
        );
        w.put("hooks/bad/hooks.json", r#"{"hooks": []}"#);
        w.put("hooks/both/hooks.json", r#"{"hooks": {}}"#);
        w.put("hooks/both/SKILL.md", SKILL);

        let parent = w.list(Some("library/hooks"), None, &[LibraryKind::Hook]);
        assert_eq!(
            paths(&parent.rows),
            ["library/hooks/bad", "library/hooks/notify"]
        );
        let shown: Vec<(Option<LibraryKind>, &str, &str, Option<&str>)> = parent
            .rows
            .iter()
            .map(|row| {
                (
                    row.kind.clone(),
                    row.name.as_str(),
                    row.description.as_str(),
                    row.state.as_ref().map(|state| state.code.as_str()),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (
                    Some(LibraryKind::Hook),
                    "bad",
                    "",
                    Some("hook-shape-invalid")
                ),
                (Some(LibraryKind::Hook), "notify", "Notifies", None),
            ]
        );

        let inside = w.list(Some("library/hooks/notify"), None, &[]);
        assert_eq!(paths(&inside.rows), ["library/hooks/notify/hooks.json"]);
        assert_eq!(inside.rows[0].kind, Some(LibraryKind::HookFile));
        let by_file = w.list(Some("library/hooks/notify"), None, &[LibraryKind::HookFile]);
        assert_eq!(paths(&by_file.rows), ["library/hooks/notify/hooks.json"]);
        let by_hook = w.list(Some("library/hooks/notify"), None, &[LibraryKind::Hook]);
        assert!(by_hook.rows.is_empty(), "{by_hook:?}");

        let folders = w.port().folders().expect("folders");
        let marks = |path: &str| {
            let row = folders
                .folders
                .iter()
                .find(|row| row.path == path)
                .unwrap_or_else(|| panic!("{path}: {folders:?}"));
            (row.skill, row.hook)
        };
        assert_eq!(marks("library/hooks/notify"), (false, true));
        assert_eq!(marks("library/hooks/bad"), (false, true));
        assert_eq!(marks("library/hooks/both"), (true, false));
        assert_eq!(marks("library/hooks"), (false, false));
    }

    /// A query searches name and description, case-insensitively, in every item below the folder (not the folder
    /// itself), and the answer carries matching rows only — no folder lines.
    #[test]
    fn a_query_searches_every_item_below_the_folder_and_answers_no_folder_lines() {
        let w = World::new(Vec::new());
        w.put("rules/a.md", "Hello there");
        w.put("rules/deep/hello-b.md", "x");
        w.put("rules/deep/c.md", "nothing");
        w.put("other.md", "HELLO");
        w.put("skills/s1/SKILL.md", SKILL);

        let all = w.list(Some("library"), Some("hello"), &[]);
        assert_eq!(
            paths(&all.rows),
            [
                "library/other.md",
                "library/rules/a.md",
                "library/rules/deep/hello-b.md",
                "library/skills/s1"
            ]
        );
        assert!(all.folders.is_empty(), "{all:?}");

        let below = w.list(Some("library/rules/deep"), Some("HELLO"), &[]);
        assert_eq!(paths(&below.rows), ["library/rules/deep/hello-b.md"]);

        let parent = w.list(Some("library/skills"), Some("s1"), &[]);
        assert_eq!(paths(&parent.rows), ["library/skills/s1"]);
        let itself = w.list(Some("library/skills/s1"), Some("s1"), &[]);
        assert!(
            itself.rows.is_empty(),
            "the folder asked for is not its own result: {itself:?}"
        );

        let plain = w.list(Some("library/rules"), None, &[]);
        assert_eq!(paths(&plain.rows), ["library/rules/a.md"]);
        assert_eq!(
            plain.folders.len(),
            1,
            "without a query the folder lines stay"
        );
    }

    /// `kinds` keeps a broken file by the kind it claims; a broken file that claims none matches no kind.
    #[test]
    fn kinds_keep_a_broken_file_by_the_kind_it_claims() {
        let w = World::new(Vec::new());
        w.put("bad.yaml", "kind: preset\nversion: 1\ninstructions: [\n");
        w.put("odd.yaml", "kind: gadget\nversion: 1\n");
        w.put("good.yaml", "kind: preset\nversion: 1\ndescription: fine\n");
        w.put("a.md", "x");

        let every = w.list(Some("library"), None, &[]);
        let bad = every
            .rows
            .iter()
            .find(|row| row.path == "library/bad.yaml")
            .unwrap();
        assert_eq!(bad.kind, Some(LibraryKind::Preset));
        assert!(bad.state.is_some(), "a broken file carries its reason");
        let odd = every
            .rows
            .iter()
            .find(|row| row.path == "library/odd.yaml")
            .unwrap();
        assert_eq!(odd.kind, None);

        let presets = w.list(Some("library"), None, &[LibraryKind::Preset]);
        assert_eq!(
            paths(&presets.rows),
            ["library/bad.yaml", "library/good.yaml"]
        );
        let both = w.list(
            Some("library"),
            None,
            &[LibraryKind::Preset, LibraryKind::Instruction],
        );
        assert_eq!(
            paths(&both.rows),
            ["library/a.md", "library/bad.yaml", "library/good.yaml"]
        );
    }

    /// ADR-0520 decision 1: the built-in mount is listed like any mount — its row at the virtual root, its folders and its
    /// items (spelling, last name, kind, the default preset's references: the agents whose Default slot is on), under the
    /// same query and kinds; a search of the whole tree finds them too.
    #[test]
    fn the_builtin_mount_lists_its_items_and_folder_like_any_mount_under_the_same_filters() {
        let w = World::with_default_preset(
            vec![
                agent(&[], true),
                agent(&[], true),
                agent(&["library/p.yaml"], false),
            ],
            crate::defaults::fixtures::DEFAULT_PRESET,
        );
        w.put_builtin(
            "instructions/priming.md",
            crate::defaults::fixtures::PRIMING,
        );
        w.put_builtin(
            "settings/default.yaml",
            crate::defaults::fixtures::DEFAULT_SETTINGS,
        );
        w.put("default-notes.md", "x");
        let top = w.list(None, None, &[]);
        let tops: Vec<(&str, Option<&str>)> = top
            .folders
            .iter()
            .map(|row| (row.path.as_str(), row.state.as_deref()))
            .collect();
        assert_eq!(tops, [("built-in", Some("ok")), ("library", Some("ok"))]);

        let builtin = w.list(Some("built-in"), None, &[]);
        assert!(builtin.rows.is_empty(), "{:?}", builtin.rows);
        let folders: Vec<(&str, Option<&str>)> = builtin
            .folders
            .iter()
            .map(|row| (row.path.as_str(), row.state.as_deref()))
            .collect();
        assert_eq!(
            folders,
            [
                ("built-in/instructions", None),
                ("built-in/presets", None),
                ("built-in/settings", None)
            ]
        );
        let presets = w.list(Some("built-in/presets"), None, &[]);
        assert_eq!(paths(&presets.rows), ["built-in/presets/default.yaml"]);
        let row = &presets.rows[0];
        assert_eq!(
            (row.name.as_str(), row.kind.clone(), row.references),
            ("default.yaml", Some(LibraryKind::Preset), 2)
        );
        assert_eq!(row.state, None);
        let settings = w.list(Some("built-in/settings"), None, &[]);
        assert_eq!(paths(&settings.rows), ["built-in/settings/default.yaml"]);
        assert_eq!(settings.rows[0].kind, Some(LibraryKind::Settings));

        let kept = w.list(Some("built-in"), Some("DEF"), &[LibraryKind::Preset]);
        assert_eq!(paths(&kept.rows), ["built-in/presets/default.yaml"]);
        assert!(kept.folders.is_empty(), "no folder lines with a query");
        let by_kind = w.list(Some("built-in"), Some("i"), &[LibraryKind::Instruction]);
        assert_eq!(paths(&by_kind.rows), ["built-in/instructions/priming.md"]);
        assert!(w.list(Some("built-in"), Some("zzz"), &[]).rows.is_empty());
        let whole = w.list(None, Some("default"), &[]);
        assert_eq!(
            paths(&whole.rows),
            [
                "built-in/presets/default.yaml",
                "built-in/settings/default.yaml",
                "library/default-notes.md"
            ]
        );
        assert!(w.list(Some("built-in/nope"), None, &[]).rows.is_empty());
    }

    /// `library.read` carries the body's answer field by field, agents by id.
    #[test]
    fn read_carries_the_body_answer_field_by_field() {
        let attached = agent(&["library/p.yaml"], false);
        let id: AgentId = attached.id;
        let w = World::new(vec![attached]);
        w.put("rules/a.md", "Body text");
        w.put(
            "p.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - library/rules/a.md\n",
        );
        let view = w.port().read("library/rules/a.md", false).expect("read");
        let body = w
            .svc
            .read(
                &crate::path::LibPath::parse("library/rules/a.md").unwrap(),
                false,
            )
            .expect("body read");
        assert_eq!(view.absolute, body.absolute.display().to_string());
        assert_eq!(view.presets_direct, ["library/p.yaml"]);
        assert_eq!(view.presets_direct, body.presets_direct);
        assert_eq!(view.presets_indirect, body.presets_indirect);
        assert_eq!(view.agents_direct, body.agents_direct);
        assert_eq!(view.agents_indirect, [id]);
        assert_eq!(view.excerpt, body.excerpt);
        assert_eq!(view.settings_fields, body.settings_fields);
        assert_eq!(view.row.path, "library/rules/a.md");
        assert_eq!(view.row.kind, Some(LibraryKind::Instruction));
        assert_eq!(view.row.references, 1);
        assert_eq!(view.row.description, body.row.description);

        let (class, reason) = refused(w.port().read("library/rules/none.md", false));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::NotFound, crate::NOT_FOUND)
        );
    }

    /// The creates answer the path the body made, and a taken name is the body's refusal.
    #[test]
    fn creates_answer_the_path_the_body_made() {
        let w = World::new(Vec::new());
        let folder = w
            .port()
            .new_folder(Some("library"), "team", None)
            .expect("folder");
        assert_eq!(folder, "library/team");
        let file = w
            .port()
            .new_file(Some("library/team"), "p", LibraryNewFileKind::Preset, None)
            .expect("file");
        assert_eq!(file, "library/team/p.yaml");
        assert!(w.base.join("lib").join("team").join("p.yaml").is_file());
        let (class, reason) = refused(w.port().new_folder(Some("library"), "team", None));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::Conflict, crate::create::NAME_EXISTS)
        );
        let (class, reason) = refused(w.port().new_folder(Some("library"), "x", Some(1)));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::Conflict, crate::ROOT_GENERATION_STALE)
        );
    }

    /// A relink whose agents need the profile-edit port while none is plugged refuses `Internal` ·
    /// `profile-edit-unavailable` — the one class that keeps the request id.
    #[test]
    fn a_relink_with_no_profile_edit_port_refuses_internal() {
        let w = World::new(vec![agent(&["library/p.yaml"], false)]);
        w.put("p.yaml", "kind: preset\nversion: 1\n");
        w.put("q/p.yaml", "kind: preset\nversion: 1\n");
        let (class, reason) = refused(w.port().relink("library/p.yaml", "library/q/p.yaml", None));
        assert_eq!(
            (class, reason.code.as_str()),
            (
                PortClass::Internal,
                crate::agent_edit::PROFILE_EDIT_UNAVAILABLE
            )
        );
    }

    /// The relink answer is carried as built: pairs, `more`, written files, skips with their full reason, and a stop
    /// as the refusal it met — a store error as `profile-store-refused`.
    #[test]
    fn a_relink_answer_is_carried_as_built() {
        let answer = RelinkAnswer {
            fixed: vec![("a.md".to_owned(), "b/a.md".to_owned())],
            more: 1,
            written: vec!["library/p.yaml".to_owned()],
            skipped: vec![RelinkSkip {
                path: "q.yaml".to_owned(),
                reason: Reason {
                    code: "yaml-syntax".to_owned(),
                    args: json!({ "message": "m" }),
                    line: Some(3),
                },
            }],
            stopped: Some(RelinkStop {
                path: None,
                refusal: LibraryRefusal::Store(StoreError::Refused(Refusal::Unreadable)),
            }),
            new_agent_preset: Some(NewAgentPreset::Path("library/b/S.yaml".into())),
        };
        let out = relink_ok(answer);
        assert_eq!(
            out.new_agent_preset,
            Some(declared::NewAgentPresetRow {
                preset: Some("library/b/S.yaml".to_owned()),
                set: true,
            })
        );
        assert_eq!(
            out.fixed,
            [RelinkPairRow {
                from: "a.md".to_owned(),
                to: "b/a.md".to_owned(),
            }]
        );
        assert_eq!(
            (out.more, out.written.as_slice()),
            (1, ["library/p.yaml".to_owned()].as_slice())
        );
        assert_eq!(
            out.skipped,
            [PathReasonRow {
                path: "q.yaml".to_owned(),
                code: "yaml-syntax".to_owned(),
                args: json!({ "message": "m" }),
                line: Some(3),
            }]
        );
        let stop = out.stopped.expect("stopped");
        assert_eq!(stop.path, None);
        assert_eq!(
            stop.code,
            engram_dashboard_agent::library_commands::PROFILE_STORE_REFUSED
        );
    }

    /// A mount rename's stop names the command that stopped, `library.renameMount`, not the relink whose reference fix it
    /// shares (ADR-0419 — `relink_stop_row` takes the command).
    #[test]
    fn a_mount_rename_stop_names_library_rename_mount() {
        let answer = RenameAnswer {
            status: LibraryStatus {
                daemon_id: "d".to_owned(),
                mounts: Vec::new(),
                config: ConfigHealth::Ok,
                suggested_new: PathBuf::from("C:/data/library"),
                root_generation: 1,
            },
            fixed: Vec::new(),
            written: Vec::new(),
            skipped: Vec::new(),
            stopped: Some(RelinkStop {
                path: Some("a/p.yaml".to_owned()),
                refusal: LibraryRefusal::Store(StoreError::Refused(Refusal::Unreadable)),
            }),
            already_pointing: Pointing::default(),
            new_agent_preset: None,
        };
        let stop = rename_ok(answer).stopped.expect("stopped");
        assert!(
            stop.message.starts_with("library.renameMount: "),
            "{}",
            stop.message
        );
        assert_eq!(stop.path.as_deref(), Some("a/p.yaml"));
    }

    /// Each refusal the caller can clear and then repeat is in agent's `AfterCondition` list, under the code this
    /// crate answers — a renamed const would fall out of the directive silently.
    #[test]
    fn the_clearable_refusal_codes_are_in_the_after_condition_list() {
        use engram_dashboard_agent::library_commands::RETRY_AFTER_CONDITION;
        for code in [
            crate::LIBRARY_UNAVAILABLE,
            crate::edit::LIBRARY_WRITE_FAILED,
            crate::launch::LIBRARY_READ_FAILED,
            crate::LIBRARY_ROOT_UNUSABLE,
            crate::LIBRARY_CONFIG_WRITE_FAILED,
        ] {
            assert!(RETRY_AFTER_CONDITION.contains(&code), "{code}");
        }
        assert_eq!(RETRY_AFTER_CONDITION.len(), 5);
    }

    /// Every status word and reason lands in its own field: each mount's state word with its `state_why` (`ok` has
    /// none), its flags and folder, and each `config` word with its `config_why` (`corrupt` has none).
    #[test]
    fn every_status_word_lands_in_its_own_field() {
        let row = |name: &str, state: MountState| crate::MountRow {
            name: name.to_owned(),
            folder: PathBuf::from(format!("C:/{name}")),
            default: name == "a",
            builtin: name == "built-in",
            deleted_defaults: None,
            state,
        };
        let status = |config: ConfigHealth| LibraryStatus {
            daemon_id: "d".to_owned(),
            mounts: vec![
                row(
                    "a",
                    MountState::Unreadable {
                        why: "timed out".to_owned(),
                    },
                ),
                row(
                    "b",
                    MountState::Missing {
                        why: "not a folder".to_owned(),
                    },
                ),
                row("built-in", MountState::Ok),
            ],
            config,
            suggested_new: PathBuf::from("C:/data/library"),
            root_generation: 9,
        };
        let out = status_ok(status(ConfigHealth::ReadOnly {
            why: "newer".to_owned(),
        }));
        let words: Vec<(&str, &str, bool, bool, bool, &str, Option<&str>)> = out
            .mounts
            .iter()
            .map(|row| {
                (
                    row.name.as_str(),
                    row.path.as_str(),
                    row.default,
                    row.builtin,
                    row.writable,
                    row.state.as_str(),
                    row.state_why.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            words,
            [
                (
                    "a",
                    "C:/a",
                    true,
                    false,
                    true,
                    "unreadable",
                    Some("timed out")
                ),
                (
                    "b",
                    "C:/b",
                    false,
                    false,
                    true,
                    "missing",
                    Some("not a folder")
                ),
                ("built-in", "C:/built-in", false, true, true, "ok", None),
            ]
        );
        assert_eq!(
            (out.config.as_str(), out.config_why.as_deref()),
            ("read_only", Some("newer"))
        );
        let out = status_ok(status(ConfigHealth::Unsaved {
            why: "write failed".to_owned(),
        }));
        assert_eq!(
            (out.config.as_str(), out.config_why.as_deref()),
            ("unsaved", Some("write failed"))
        );
        let out = status_ok(status(ConfigHealth::Corrupt));
        assert_eq!((out.config.as_str(), out.config_why), ("corrupt", None));
    }

    /// `Settings` crosses both ways: a settings file lists as `Settings` and `kinds: [Settings]` keeps it, and
    /// `newFile {kind: Settings}` writes the settings template.
    #[test]
    fn the_settings_kind_crosses_both_ways() {
        let w = World::new(Vec::new());
        w.put("s.yaml", "kind: settings\nversion: 1\ndescription: d\n");
        w.put("p.yaml", "kind: preset\nversion: 1\n");
        let kept = w.list(Some("library"), None, &[LibraryKind::Settings]);
        assert_eq!(paths(&kept.rows), ["library/s.yaml"]);
        assert_eq!(kept.rows[0].kind, Some(LibraryKind::Settings));

        let made = w
            .port()
            .new_file(Some("library"), "fresh", LibraryNewFileKind::Settings, None)
            .expect("file");
        assert_eq!(made, "library/fresh.yaml");
        let text = fs::read_to_string(w.base.join("lib").join("fresh.yaml")).unwrap();
        assert!(text.starts_with("kind: settings\n"), "{text}");
    }

    /// `newFile {kind: Hook}` crosses to the body: `hooks.json` holding `{"hooks": {}}` makes its folder a hook, which
    /// lists as `Hook`; another name, a mount's top and a skill folder refuse `item-path-invalid`, nothing written
    /// (ADR-0420).
    #[test]
    fn the_hook_kind_crosses_to_the_body() {
        let w = World::new(Vec::new());
        w.put("notify/readme.md", "r");
        w.put("review/SKILL.md", "skill");
        let made = w
            .port()
            .new_file(
                Some("library/notify"),
                "hooks.json",
                LibraryNewFileKind::Hook,
                None,
            )
            .expect("hook");
        assert_eq!(made, "library/notify/hooks.json");
        let text =
            fs::read_to_string(w.base.join("lib").join("notify").join("hooks.json")).unwrap();
        assert_eq!(text, "{\"hooks\": {}}\n");
        let hooks = w.list(Some("library"), None, &[LibraryKind::Hook]);
        assert_eq!(paths(&hooks.rows), ["library/notify"]);

        for (folder, name) in [
            ("library/notify", "notify.json"),
            ("library", "hooks.json"),
            ("library/review", "hooks.json"),
        ] {
            let (class, reason) =
                refused(
                    w.port()
                        .new_file(Some(folder), name, LibraryNewFileKind::Hook, None),
                );
            assert_eq!(
                (class, reason.code.as_str()),
                (
                    PortClass::InvalidArgument,
                    crate::format::read::ITEM_PATH_INVALID
                ),
                "{folder} {name}"
            );
        }
        assert!(!w.base.join("lib").join("hooks.json").exists());
        assert!(!w
            .base
            .join("lib")
            .join("review")
            .join("hooks.json")
            .exists());
    }

    /// `library.folders` answers every folder with the skill flag as the body set it.
    #[test]
    fn folders_carry_the_skill_flag() {
        let w = World::new(Vec::new());
        w.put("rules/a.md", "x");
        w.put("skills/s1/SKILL.md", SKILL);
        let out = w.port().folders().expect("folders");
        let rows: Vec<(&str, &str, bool)> = out
            .folders
            .iter()
            .map(|row| (row.path.as_str(), row.name.as_str(), row.skill))
            .collect();
        assert_eq!(
            rows,
            [
                ("library", "library", false),
                ("library/rules", "rules", false),
                ("library/skills", "skills", false),
                ("library/skills/s1", "s1", true),
            ]
        );
    }

    /// A folder behind a link answers its one `path-through-link` row whatever the filters say, and still the
    /// built-in row the filters keep.
    #[test]
    fn a_folder_behind_a_link_answers_its_link_row_under_any_filter() {
        let w = World::new(Vec::new());
        let outside = w.base.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("x.md"), "x").unwrap();
        link_dir(&outside, &w.base.join("lib").join("team")).unwrap();

        let out = w
            .port()
            .list(
                Some("library/team/x.md"),
                Some("zzz"),
                &[LibraryKind::Skill],
            )
            .expect("list");
        assert_eq!(paths(&out.rows), ["library/team/x.md"]);
        assert_eq!(
            out.rows[0].state.as_ref().map(|state| state.code.as_str()),
            Some(PATH_THROUGH_LINK)
        );

        let out = w
            .port()
            .list(Some("library/team/x.md"), None, &[])
            .expect("list");
        assert_eq!(paths(&out.rows), ["library/team/x.md"]);
    }

    // ── preset.* ──

    fn entry_paths(rows: &[PresetEntryRow]) -> Vec<&str> {
        rows.iter().map(|row| row.path.as_str()).collect()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    fn empty_draft() -> PresetDraftInput {
        PresetDraftInput {
            presets: Some(Vec::new()),
            instructions: Some(Vec::new()),
            skills: Some(Vec::new()),
            hooks: None,
            settings: Some(Vec::new()),
            folders: None,
        }
    }

    fn arg(path: &str) -> PresetEntryArg {
        PresetEntryArg {
            path: path.to_owned(),
            harness: None,
        }
    }

    /// A preset with a present and a missing instruction, a folder entry, attached by one agent.
    fn preset_world() -> (World, String) {
        let w = World::new(vec![agent(&["library/p.yaml"], false)]);
        let folder = w.base.join("f");
        fs::create_dir_all(&folder).unwrap();
        let folder = folder.to_string_lossy().into_owned();
        w.put("rules/a.md", "A");
        w.put(
            "p.yaml",
            &format!(
                "kind: preset\nversion: 1\ndescription: team\ninstructions:\n  - library/rules/a.md\n  - library/rules/gone.md\nfolders:\n  - {folder}\n"
            ),
        );
        (w, folder)
    }

    /// `preset.get` answers the body's view in the declared rows: entries with their lines and states, the folder with
    /// its stat word, the missing item as a `missing` problem through the preset, the `rev` and the agent count.
    #[test]
    fn preset_get_carries_the_body_view_in_declared_rows() {
        let (w, folder) = preset_world();
        let body = w
            .svc
            .preset_get(&crate::path::AssetRef::parse("library/p.yaml").unwrap())
            .expect("body view");
        let view = w.port().preset_get("library/p.yaml").expect("view");
        assert_eq!(view.path, "library/p.yaml");
        assert_eq!(view.rev, body.rev);
        assert_eq!(view.description.as_deref(), Some("team"));
        assert_eq!(
            entry_paths(&view.instructions),
            ["library/rules/a.md", "library/rules/gone.md"]
        );
        assert_eq!(
            view.instructions[0],
            PresetEntryRow {
                path: "library/rules/a.md".to_owned(),
                harness: None,
                line: 5,
                state: None,
                fields: None,
            }
        );
        let gone = &view.instructions[1];
        assert_eq!(gone.line, 6);
        assert_eq!(
            gone.state.as_ref().map(|state| state.code.as_str()),
            Some(crate::NOT_FOUND)
        );
        assert_eq!(
            view.folders,
            [FolderRow {
                path: folder,
                line: Some(8),
                status: Some("ok".to_owned()),
                status_why: None,
            }]
        );
        let missing = view
            .problems
            .iter()
            .find(|problem| problem.kind == "missing")
            .expect("the missing item is a problem");
        assert_eq!(missing.item.as_deref(), Some("library/rules/gone.md"));
        assert_eq!(
            missing.via.as_deref(),
            Some(&["library/p.yaml".to_owned()][..])
        );
        assert_eq!(missing.items, None);
        assert!(view.conflicts.is_empty());
        assert_eq!(view.agents, 1);
        assert_eq!(
            (view.problems.len(), view.conflicts.len()),
            (body.problems.len(), body.conflicts.len())
        );
    }

    /// A settings row says which backend fields its file has, in file order; a settings row whose file is not there and
    /// a row of another list say nothing.
    // ADR-0503 d5
    #[test]
    fn preset_get_names_the_backend_fields_of_a_settings_row() {
        let w = World::new(Vec::new());
        w.put("rules/a.md", "A");
        w.put(
            "s.yaml",
            "kind: settings\nversion: 1\ncodex: {}\nclaude: {}\n",
        );
        w.put(
            "p.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - library/rules/a.md\nsettings:\n  - library/s.yaml\n  - library/gone.yaml\n",
        );
        let view = w.port().preset_get("library/p.yaml").expect("view");
        let fields: Vec<_> = view.settings.iter().map(|row| row.fields.clone()).collect();
        assert_eq!(fields, [Some(strings(&["codex", "claude"])), None]);
        assert_eq!(view.instructions[0].fields, None);
    }

    /// Every preset `path` that is not a library path refuses `InvalidArgument` · `item-path-invalid` before any body
    /// runs; `preset.get` takes a built-in spelling.
    #[test]
    fn every_preset_path_that_is_not_a_library_path_is_refused_item_path_invalid() {
        let (w, _) = preset_world();
        let port = w.port();
        let items = PresetEntries::Items(strings(&["library/rules/a.md"]));
        let cases: Vec<(&str, (PortClass, Reason))> = vec![
            ("get", refused(port.preset_get("../p.yaml"))),
            (
                "check",
                refused(port.preset_check("/p.yaml", &empty_draft(), None)),
            ),
            (
                "check built-in",
                refused(port.preset_check("engram:/default", &empty_draft(), None)),
            ),
            (
                "add",
                refused(port.preset_add("a\\p.yaml", &items, None, None, None)),
            ),
            (
                "remove",
                refused(port.preset_remove("p.yaml/", &items, None)),
            ),
            (
                "reorder",
                refused(port.preset_reorder("..", PresetSection::Presets, &[], "r", None)),
            ),
            (
                "setHarness",
                refused(port.preset_set_harness("a:b", &[], None, None)),
            ),
            (
                "save",
                refused(port.preset_save("engram:/default", &empty_draft(), None, None)),
            ),
        ];
        for (what, (class, reason)) in cases {
            assert_eq!(
                (class, reason.code.as_str()),
                (PortClass::InvalidArgument, ITEM_PATH_INVALID),
                "{what}"
            );
        }
        let builtin = port.preset_get("built-in/presets/default.yaml");
        assert!(
            !matches!(&builtin, Err(PortRefusal::Refused { reason, .. }) if reason.code == ITEM_PATH_INVALID),
            "{builtin:?}"
        );
    }

    /// ADR-0520 decision 1: the built-in mount is written like a user mount — a preset edit of a built-in preset, a
    /// create in it and a relink to a path in it go through; a write whose target is `built-in` alone is still the top
    /// of a mount (ADR-0400 decision 5).
    #[test]
    fn writes_into_the_builtin_mount_go_through_as_in_a_user_mount() {
        let w = World::with_default_preset(Vec::new(), "kind: preset\nversion: 1\n");
        w.put(
            "p.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - library/old.md\n",
        );
        let port = w.port();
        let added = port
            .preset_add(
                "built-in/presets/default.yaml",
                &PresetEntries::Items(strings(&["library/p.yaml"])),
                None,
                None,
                None,
            )
            .expect("add");
        assert_eq!(added.applied, ["library/p.yaml"]);
        assert!(
            fs::read_to_string(w.base.join("builtin").join("presets").join("default.yaml"))
                .unwrap()
                .contains("library/p.yaml")
        );
        let folder = port
            .new_folder(Some("built-in"), "notes", None)
            .expect("newFolder");
        assert_eq!(folder, "built-in/notes");
        let file = port
            .new_file(Some(&folder), "x", LibraryNewFileKind::Markdown, None)
            .expect("newFile");
        assert_eq!(file, "built-in/notes/x.md");
        assert!(w.base.join("builtin").join("notes").join("x.md").is_file());
        let relinked = port.relink("library/old.md", &file, None).expect("relink");
        assert_eq!(relinked.written, ["library/p.yaml"]);
        let (class, reason) = refused(port.preset_save("built-in", &empty_draft(), None, None));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::InvalidArgument, crate::VIRTUAL_ROOT_READ_ONLY)
        );
    }

    /// `preset.add` items applies what it can and answers the skips with their full reason beside `item`, and the
    /// view of the preset as committed.
    #[test]
    fn preset_add_answers_applied_skipped_and_the_view() {
        let (w, _) = preset_world();
        w.put("rules/b.md", "B");
        let out = w
            .port()
            .preset_add(
                "library/p.yaml",
                &PresetEntries::Items(strings(&["library/rules/b.md", "library/rules/none.md"])),
                Some("codex"),
                None,
                None,
            )
            .expect("add");
        assert_eq!(out.applied, ["library/rules/b.md"]);
        assert_eq!(
            out.skipped,
            [SkippedRow {
                item: "library/rules/none.md".to_owned(),
                code: crate::NOT_FOUND.to_owned(),
                args: json!({ "path": "library/rules/none.md" }),
                line: None,
            }]
        );
        assert_eq!(
            entry_paths(&out.view.instructions),
            [
                "library/rules/a.md",
                "library/rules/gone.md",
                "library/rules/b.md"
            ]
        );
        assert_eq!(out.view.instructions[2].harness.as_deref(), Some("codex"));
        let after = w.port().preset_get("library/p.yaml").expect("view");
        assert_eq!(out.view.rev, after.rev, "the answer is the committed file");
    }

    /// A folder `add` adds the folder normalized; a relative folder refuses the whole call.
    #[test]
    fn preset_add_folders_applies_or_refuses_whole() {
        let (w, _) = preset_world();
        let other = w.base.join("g");
        fs::create_dir_all(&other).unwrap();
        let out = w
            .port()
            .preset_add(
                "library/p.yaml",
                &PresetEntries::Folders(vec![other.to_string_lossy().into_owned()]),
                None,
                None,
                None,
            )
            .expect("add folder");
        assert_eq!(out.applied, [other.to_string_lossy().into_owned()]);
        assert_eq!(out.view.folders.len(), 2);
        let (class, reason) = refused(w.port().preset_add(
            "library/p.yaml",
            &PresetEntries::Folders(strings(&["library/rel/x"])),
            None,
            None,
            None,
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (
                PortClass::InvalidArgument,
                crate::edit::PRESET_FOLDERS_REFUSED
            )
        );
    }

    /// `preset.remove` answers the view after the change — items or folders.
    #[test]
    fn preset_remove_answers_the_view_after_the_change() {
        let (w, folder) = preset_world();
        let view = w
            .port()
            .preset_remove(
                "library/p.yaml",
                &PresetEntries::Items(strings(&["library/rules/gone.md"])),
                None,
            )
            .expect("remove");
        assert_eq!(entry_paths(&view.instructions), ["library/rules/a.md"]);
        let view = w
            .port()
            .preset_remove(
                "library/p.yaml",
                &PresetEntries::Folders(vec![folder]),
                None,
            )
            .expect("remove folder");
        assert!(view.folders.is_empty());
    }

    /// `preset.reorder` puts the section in order under the right `base_rev` and refuses a stale one.
    #[test]
    fn preset_reorder_checks_the_base_rev_and_answers_the_new_order() {
        let (w, _) = preset_world();
        let rev = w.port().preset_get("library/p.yaml").expect("view").rev;
        let order = strings(&["library/rules/gone.md", "library/rules/a.md"]);
        let (class, reason) = refused(w.port().preset_reorder(
            "library/p.yaml",
            PresetSection::Instructions,
            &order,
            "stale",
            None,
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::Conflict, crate::edit::REV_MISMATCH)
        );
        let view = w
            .port()
            .preset_reorder(
                "library/p.yaml",
                PresetSection::Instructions,
                &order,
                &rev,
                None,
            )
            .expect("reorder");
        assert_eq!(
            entry_paths(&view.instructions),
            ["library/rules/gone.md", "library/rules/a.md"]
        );
    }

    /// `preset.setHarness` tags the items it can and skips the rest; an unknown word refuses the whole call.
    #[test]
    fn preset_set_harness_tags_skips_and_refuses_an_unknown_word() {
        let (w, _) = preset_world();
        let out = w
            .port()
            .preset_set_harness(
                "library/p.yaml",
                &strings(&["library/rules/a.md", "library/rules/other.md"]),
                Some("claude"),
                None,
            )
            .expect("set harness");
        assert_eq!(out.applied, ["library/rules/a.md"]);
        assert_eq!(out.skipped.len(), 1);
        assert_eq!(out.skipped[0].item, "library/rules/other.md");
        assert_eq!(out.view.instructions[0].harness.as_deref(), Some("claude"));
        let (class, reason) = refused(w.port().preset_set_harness(
            "library/p.yaml",
            &strings(&["library/rules/a.md"]),
            Some("nobody"),
            None,
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::InvalidArgument, "harness-tag-unknown")
        );
    }

    /// `preset.save` writes the draft and answers the view; a mismatch refuses the whole save and writes nothing.
    #[test]
    fn preset_save_writes_the_draft_or_refuses_whole() {
        let (w, _) = preset_world();
        let before = fs::read(w.base.join("lib").join("p.yaml")).unwrap();
        let mut bad = empty_draft();
        bad.skills = Some(vec![arg("library/rules/a.md")]);
        let (class, reason) = refused(w.port().preset_save("library/p.yaml", &bad, None, None));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::InvalidArgument, crate::edit::PRESET_SAVE_REFUSED)
        );
        assert_eq!(fs::read(w.base.join("lib").join("p.yaml")).unwrap(), before);

        let mut good = empty_draft();
        good.instructions = Some(vec![arg("library/rules/a.md")]);
        good.folders = Some(Vec::new());
        let view = w
            .port()
            .preset_save("library/p.yaml", &good, None, None)
            .expect("save");
        assert_eq!(entry_paths(&view.instructions), ["library/rules/a.md"]);
        assert!(view.folders.is_empty());
    }

    /// `preset.check` answers `save_refuses` and each draft mismatch as a `broken` problem row with `args`
    /// `{path, list}` and no line; the file is not written.
    #[test]
    fn preset_check_answers_the_mismatch_as_a_broken_row_and_writes_nothing() {
        let (w, folder) = preset_world();
        let before = fs::read(w.base.join("lib").join("p.yaml")).unwrap();
        let mut draft = empty_draft();
        draft.skills = Some(vec![arg("library/rules/a.md")]);
        let out = w
            .port()
            .preset_check("library/p.yaml", &draft, None)
            .expect("check");
        assert!(out.save_refuses);
        let mismatch = out
            .problems
            .iter()
            .find(|problem| {
                problem.kind == "broken" && problem.item.as_deref() == Some("library/rules/a.md")
            })
            .expect("the mismatch row");
        assert_eq!(
            mismatch.via.as_deref(),
            Some(&["library/p.yaml".to_owned()][..])
        );
        assert_eq!(
            mismatch.args,
            json!({ "path": "library/rules/a.md", "list": "skills" })
        );
        assert_eq!(mismatch.line, None);
        assert_eq!(
            out.folders,
            [FolderRow {
                path: folder,
                line: Some(8),
                status: Some("ok".to_owned()),
                status_why: None,
            }],
            "an omitted folder list keeps the file's"
        );
        assert_eq!(fs::read(w.base.join("lib").join("p.yaml")).unwrap(), before);
    }

    /// A hand-written `hooks:` section shows in `preset.get` — each row with its tag and state; `preset.check` and
    /// `preset.save` without `hooks` judge and keep the section as written; with `hooks` both take the draft's list.
    // ADR-0420
    #[test]
    fn a_hand_written_hooks_section_shows_and_an_omitted_draft_list_keeps_it() {
        let w = World::new(Vec::new());
        w.put("hooks/a/hooks.json", r#"{"hooks": {}}"#);
        w.put("hooks/b/hooks.json", r#"{"hooks": {}}"#);
        w.put("rules/r.md", "r");
        w.put(
            "p.yaml",
            "kind: preset\nversion: 1\nhooks:\n  - library/hooks/a\n  - {path: library/hooks/b, harness: codex}\n  - library/hooks/gone\n  - library/rules/r.md\n",
        );
        let rows = |view: &declared::PresetView| -> Vec<(String, Option<String>, Option<String>)> {
            view.hooks
                .iter()
                .map(|row| {
                    let state = row.state.as_ref().map(|state| state.code.clone());
                    (row.path.clone(), row.harness.clone(), state)
                })
                .collect()
        };
        let written = |path: &str, backend: Option<&str>, state: Option<&str>| {
            (
                path.to_owned(),
                backend.map(str::to_owned),
                state.map(str::to_owned),
            )
        };
        let as_written = [
            written("library/hooks/a", None, None),
            written("library/hooks/b", Some("codex"), None),
            written("library/hooks/gone", None, Some("not-found")),
            written("library/rules/r.md", None, Some("wrong-kind")),
        ];
        let view = w.port().preset_get("library/p.yaml").expect("view");
        assert_eq!(rows(&view), as_written);

        let mut omitted = empty_draft();
        omitted.instructions = Some(vec![arg("library/rules/r.md")]);
        let out = w
            .port()
            .preset_check("library/p.yaml", &omitted, None)
            .expect("check");
        assert!(!out.save_refuses);
        let found: Vec<(&str, Option<&str>, &str)> = out
            .problems
            .iter()
            .map(|problem| {
                (
                    problem.kind.as_str(),
                    problem.item.as_deref(),
                    problem.code.as_str(),
                )
            })
            .collect();
        assert_eq!(
            found,
            [
                ("missing", Some("library/hooks/gone"), "not-found"),
                ("broken", Some("library/rules/r.md"), "wrong-kind"),
            ]
        );
        let view = w
            .port()
            .preset_save("library/p.yaml", &omitted, Some(&view.rev), None)
            .expect("save");
        assert_eq!(rows(&view), as_written);
        assert_eq!(entry_paths(&view.instructions), ["library/rules/r.md"]);

        let mut wrong = empty_draft();
        wrong.hooks = Some(vec![arg("library/rules/r.md")]);
        let out = w
            .port()
            .preset_check("library/p.yaml", &wrong, None)
            .expect("check");
        assert!(out.save_refuses);
        assert!(out
            .problems
            .iter()
            .any(|problem| problem.code == "wrong-kind"
                && problem.args == json!({ "path": "library/rules/r.md", "list": "hooks" })));

        let mut given = empty_draft();
        given.hooks = Some(vec![arg("library/hooks/b")]);
        let view = w
            .port()
            .preset_save("library/p.yaml", &given, None, None)
            .expect("save");
        assert_eq!(rows(&view), [written("library/hooks/b", None, None)]);
        assert!(view.instructions.is_empty());
    }

    /// `preset.previewFolder` answers the add verdict and, per backend and mode asked, the load set as typed rows.
    #[test]
    fn preview_folder_answers_the_verdict_and_typed_load_rows() {
        let w = World::new(Vec::new());
        let good = w.base.join("good");
        fs::create_dir_all(&good).unwrap();
        fs::write(good.join("AGENTS.md"), "rules").unwrap();
        let out = w
            .port()
            .preview_folder(&good.to_string_lossy(), Some("codex"), None)
            .expect("preview");
        assert_eq!(out.path, Some(good.to_string_lossy().into_owned()));
        assert_eq!(out.refused, None);
        let modes: Vec<(&str, &AgentOutputFormat)> = out
            .loads
            .iter()
            .map(|load| (load.harness.as_str(), &load.mode))
            .collect();
        assert_eq!(
            modes,
            [
                ("codex", &AgentOutputFormat::Terminal),
                ("codex", &AgentOutputFormat::StreamJson)
            ]
        );
        let json = &out.loads[1];
        assert!(!json.predicted);
        assert!(json.set.loads.contains(&PreviewItemRow {
            path: "AGENTS.md".to_owned(),
            kind: FolderLoadKindWord::Instructions,
        }));

        let one = w
            .port()
            .preview_folder(
                &good.to_string_lossy(),
                Some("codex"),
                Some(AgentOutputFormat::StreamJson),
            )
            .expect("preview");
        assert_eq!(one.loads.len(), 1);
        assert_eq!(one.loads[0].mode, AgentOutputFormat::StreamJson);

        let relative = w
            .port()
            .preview_folder("rel/x", None, None)
            .expect("preview");
        assert_eq!(relative.path, None);
        assert_eq!(
            relative.refused.map(|refused| refused.code),
            Some("folder-path-relative".to_owned())
        );
        assert!(relative.loads.is_empty());
        let (class, reason) = refused(w.port().preview_folder(
            &good.to_string_lossy(),
            Some("nobody"),
            None,
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::InvalidArgument, "harness-tag-unknown")
        );
    }

    /// `preset.reorder` reorders the section it names and no other — each `PresetSection` reaches its own list (a
    /// section mapped onto another list would refuse the order as a mismatch or reorder the wrong list).
    #[test]
    fn preset_reorder_reaches_the_list_of_each_section() {
        let w = World::new(Vec::new());
        let (f1, f2) = (w.base.join("f1"), w.base.join("f2"));
        fs::create_dir_all(&f1).unwrap();
        fs::create_dir_all(&f2).unwrap();
        let (f1, f2) = (
            f1.to_string_lossy().into_owned(),
            f2.to_string_lossy().into_owned(),
        );
        w.put("rules/a.md", "A");
        w.put("rules/b.md", "B");
        w.put(
            "skills/s1/SKILL.md",
            "---\nname: s1\ndescription: one\n---\n",
        );
        w.put(
            "skills/s2/SKILL.md",
            "---\nname: s2\ndescription: two\n---\n",
        );
        w.put("hooks/h1/hooks.json", r#"{"hooks": {}}"#);
        w.put("hooks/h2/hooks.json", r#"{"hooks": {}}"#);
        w.put("s1.yaml", "kind: settings\nversion: 1\n");
        w.put("s2.yaml", "kind: settings\nversion: 1\n");
        w.put("q.yaml", "kind: preset\nversion: 1\n");
        w.put("r.yaml", "kind: preset\nversion: 1\n");
        w.put(
            "p.yaml",
            &format!(
                "kind: preset\nversion: 1\npresets:\n  - library/q.yaml\n  - library/r.yaml\ninstructions:\n  - library/rules/a.md\n  - library/rules/b.md\nskills:\n  - library/skills/s1\n  - library/skills/s2\nhooks:\n  - library/hooks/h1\n  - library/hooks/h2\nsettings:\n  - library/s1.yaml\n  - library/s2.yaml\nfolders:\n  - {f1}\n  - {f2}\n"
            ),
        );
        let lists = |view: &declared::PresetView| -> Vec<Vec<String>> {
            let entries =
                |rows: &[PresetEntryRow]| rows.iter().map(|row| row.path.clone()).collect();
            vec![
                entries(&view.presets),
                entries(&view.instructions),
                entries(&view.skills),
                entries(&view.hooks),
                entries(&view.settings),
                view.folders.iter().map(|row| row.path.clone()).collect(),
            ]
        };
        // In `PresetSection::ALL` order, so a section word added later fails here until it is listed.
        for (index, section) in PresetSection::ALL.into_iter().enumerate() {
            let before = w.port().preset_get("library/p.yaml").expect("view");
            let mut expected = lists(&before);
            expected[index].reverse();
            let view = w
                .port()
                .preset_reorder(
                    "library/p.yaml",
                    section.clone(),
                    &expected[index],
                    &before.rev,
                    None,
                )
                .unwrap_or_else(|e| panic!("{section:?}: {e:?}"));
            assert_eq!(lists(&view), expected, "{section:?}");
        }
    }

    /// Each `FolderLoadKind` lands as its own word.
    #[test]
    fn every_folder_load_kind_lands_as_its_word() {
        let cases = [
            (
                FolderLoadKind::Instructions,
                FolderLoadKindWord::Instructions,
            ),
            (FolderLoadKind::Rule, FolderLoadKindWord::Rule),
            (FolderLoadKind::Skill, FolderLoadKindWord::Skill),
            (FolderLoadKind::Agent, FolderLoadKindWord::Agent),
            (FolderLoadKind::Command, FolderLoadKindWord::Command),
            (FolderLoadKind::SkillRoot, FolderLoadKindWord::SkillRoot),
        ];
        for (kind, word) in cases {
            assert_eq!(load_kind(kind), word, "{kind:?}");
        }
    }

    /// `preset.get built-in/presets/default.yaml` answers the built-in preset as asked: its spelling, the `rev` of the file it was
    /// read from, and how many agents have the Default slot on.
    #[test]
    fn preset_get_answers_the_builtin_default_preset() {
        let text = "kind: preset\nversion: 1\ndescription: built in\n";
        let w = World::with_default_preset(
            vec![
                agent(&[], true),
                agent(&[], true),
                agent(&["library/p.yaml"], false),
            ],
            text,
        );
        let view = w
            .port()
            .preset_get("built-in/presets/default.yaml")
            .expect("view");
        assert_eq!(view.path, "built-in/presets/default.yaml");
        assert_eq!(view.rev, crate::launch::sha256_hex(text.as_bytes()));
        assert_eq!(view.description.as_deref(), Some("built in"));
        assert_eq!(view.agents, 2);
        assert!(
            view.problems.is_empty() && view.conflicts.is_empty() && view.notices.is_empty(),
            "{view:?}"
        );
    }

    /// ADR-0520 decision 1: `library.read` of a built-in file answers its file in the built-in mount's folder as
    /// `absolute`, its row and — the default preset — the agents whose Default slot is on; the mount's top and a folder
    /// are no items; with no built-in mount a built-in path names no mount.
    #[test]
    fn read_answers_a_builtin_at_its_file_in_the_builtin_folder() {
        let (on, off) = (agent(&[], true), agent(&[], false));
        let w = World::with_default_preset(
            vec![on.clone(), off],
            "kind: preset\nversion: 1\ndescription: built in\n",
        );
        w.put_builtin(
            "instructions/priming.md",
            crate::defaults::fixtures::PRIMING,
        );
        let view = w
            .port()
            .read("built-in/presets/default.yaml", false)
            .expect("the default preset");
        let file = w.base.join("builtin").join("presets").join("default.yaml");
        assert_eq!(view.absolute, file.to_string_lossy());
        assert_eq!(view.row.path, "built-in/presets/default.yaml");
        assert_eq!(
            (
                view.row.kind,
                view.row.description.as_str(),
                view.row.references
            ),
            (Some(LibraryKind::Preset), "built in", 1)
        );
        assert_eq!(view.agents_direct, [on.id]);
        assert!(view.presets_direct.is_empty() && view.agents_indirect.is_empty());
        let priming = w
            .port()
            .read("built-in/instructions/priming.md", false)
            .expect("priming");
        assert_eq!(
            priming.absolute,
            w.base
                .join("builtin")
                .join("instructions")
                .join("priming.md")
                .to_string_lossy()
        );
        assert_eq!(priming.row.kind, Some(LibraryKind::Instruction));
        for folder in [
            "built-in",
            "built-in/presets",
            "built-in/nope",
            "built-in/default",
        ] {
            let (class, reason) = refused(w.port().read(folder, false));
            assert_eq!(
                (class, reason.code.as_str()),
                (PortClass::NotFound, crate::NOT_FOUND),
                "{folder}"
            );
        }
        // ADR-0489: the old built-in spelling names an unregistered mount and reads absent like any.
        for old in ["engram/default", "Engram/priming"] {
            let (class, reason) = refused(w.port().read(old, false));
            assert_eq!(
                (class, reason.code.as_str()),
                (PortClass::NotFound, crate::NOT_FOUND),
                "{old}"
            );
        }

        let none = World::new(Vec::new());
        let (class, reason) = refused(none.port().read("built-in/presets/default.yaml", false));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::NotFound, crate::NOT_FOUND)
        );
    }

    /// ADR-0361 · ADR-0520 decision 6: `preset.get` of the default preset tells each well-known path it lists that is
    /// missing as a `builtin-unavailable` notice, never a block.
    #[test]
    fn preset_get_of_the_default_preset_tells_a_missing_well_known_path() {
        let w = World::with_default_preset(Vec::new(), crate::defaults::fixtures::DEFAULT_PRESET);
        let view = w
            .port()
            .preset_get("built-in/presets/default.yaml")
            .expect("view");
        let notices: Vec<(&str, &serde_json::Value)> = view
            .notices
            .iter()
            .map(|notice| (notice.code.as_str(), &notice.args))
            .collect();
        assert_eq!(
            notices,
            [
                (
                    engram_dashboard_agent::launch::BUILTIN_UNAVAILABLE,
                    &json!({ "path": "built-in/instructions/priming.md", "why": crate::NOT_FOUND })
                ),
                (
                    engram_dashboard_agent::launch::BUILTIN_UNAVAILABLE,
                    &json!({ "path": "built-in/settings/default.yaml", "why": crate::NOT_FOUND })
                )
            ]
        );
        assert!(!view.notices[0].text.is_empty());
        assert!(view.problems.is_empty(), "{:?}", view.problems);
    }

    /// Each folder stat lands as its word, and only `unreadable` carries its reason.
    #[test]
    fn every_folder_status_lands_as_its_word() {
        let row = |status: Option<FolderStatus>| {
            folder_row(PresetFolder {
                path: "C:/f".to_owned(),
                line: None,
                status,
            })
        };
        let cases = [
            (None, None, None),
            (Some(FolderStatus::Ok), Some("ok"), None),
            (Some(FolderStatus::Missing), Some("missing"), None),
            (
                Some(FolderStatus::NotADirectory),
                Some("not_a_directory"),
                None,
            ),
            (
                Some(FolderStatus::Unreadable("timed out".to_owned())),
                Some("unreadable"),
                Some("timed out"),
            ),
        ];
        for (status, word, why) in cases {
            let out = row(status.clone());
            assert_eq!(
                (out.status.as_deref(), out.status_why.as_deref()),
                (word, why),
                "{status:?}"
            );
        }
    }

    /// Each `UnsureWhy` variant lands as its word, its payload text in `message` and the front matter's line in
    /// `line`; paths are `/`-separated.
    #[test]
    fn every_unsure_reason_lands_as_its_word_with_its_payload() {
        use engram_dashboard_agent::backend::settings_check::FrontMatterError;
        let cases = [
            (
                UnsureWhy::Unreadable("denied".to_owned()),
                ("unreadable", Some("denied"), None),
            ),
            (
                UnsureWhy::FrontMatter(FrontMatterError {
                    message: "bad".to_owned(),
                    line: Some(4),
                }),
                ("front_matter", Some("bad"), Some(4)),
            ),
            (UnsureWhy::Link, ("link", None, None)),
            (
                UnsureWhy::DashesInFrontMatter,
                ("dashes_in_front_matter", None, None),
            ),
            (UnsureWhy::UnclearPaths, ("unclear_paths", None, None)),
            (UnsureWhy::EmptyBody, ("empty_body", None, None)),
            (UnsureWhy::HookKeys, ("hook_keys", None, None)),
            (
                UnsureWhy::SkillFileInCommandFolder,
                ("skill_file_in_command_folder", None, None),
            ),
        ];
        for (why, (word, message, line)) in cases {
            let out = unsure_row(FolderUnsure {
                path: PathBuf::from("rules").join("x.md"),
                kind: Some(FolderLoadKind::Rule),
                why,
            });
            assert_eq!(out.path, "rules/x.md");
            assert_eq!(out.kind, Some(FolderLoadKindWord::Rule));
            assert_eq!(
                (out.why.as_str(), out.message.as_deref(), out.line),
                (word, message, line)
            );
        }
    }

    // ── agent presets ──

    fn claude_agent(presets: &[&str]) -> AgentProfile {
        let mut profile = agent(presets, true);
        profile.command = AgentLaunch::harness("claude", CoreOutputFormat::Terminal, Vec::new());
        profile
    }

    fn reason(code: &str, path: &str, line: Option<u32>) -> Reason {
        Reason {
            code: code.to_owned(),
            args: json!({ "path": path }),
            line,
        }
    }

    /// The body's `agent.presets` view crosses the port field by field in declared rows, by id: the working folder
    /// lock as its word, each folder with its stat words and chain, the problem rows, the notices with their text.
    #[test]
    fn an_agent_view_crosses_the_port_field_by_field_by_id() {
        let agent = AgentId::new_v4();
        let folder = |path: &str, status: Option<FolderStatus>| ResolvedFolder {
            path: PathBuf::from(path),
            key: engram_dashboard_platform::fs::path_key(Path::new(path)),
            via: vec!["library/P.yaml".to_owned(), "library/Q.yaml".to_owned()],
            line: 3,
            instructions_at: 0,
            status,
        };
        let missing = BlockReason::Missing {
            item: "library/m.md".to_owned(),
            via: vec!["library/P.yaml".to_owned()],
            reason: reason("not-found", "m.md", Some(5)),
        };
        let conflict = BlockReason::Conflict {
            reason: reason("c", "x", None),
            items: vec![("a.md".to_owned(), vec!["library/P.yaml".to_owned()])],
        };
        let notice = reason("omitted", "n.md", Some(2));
        let view = AgentPresetsView {
            agent,
            default_preset: false,
            presets: vec!["P.yaml".to_owned(), "Q.yaml".to_owned()],
            cwd: PathBuf::from("C:/work/bob"),
            workspace_lock: Some(WorkspaceLock::Preparing),
            backend: "codex".to_owned(),
            mode: CoreOutputFormat::Terminal,
            base_rev: "b1".to_owned(),
            takes_presets: true,
            folders: vec![
                folder(
                    "D:/docs",
                    Some(FolderStatus::Unreadable("timed out".to_owned())),
                ),
                folder("D:/gone", Some(FolderStatus::Missing)),
                folder("D:/later", None),
            ],
            conflicts: vec![conflict.clone()],
            problems: vec![missing.clone()],
            notices: vec![notice.clone()],
        };

        let out = agent_view(view);

        let row = |path: &str, status: Option<&str>, why: Option<&str>| AgentFolderRow {
            path: path.to_owned(),
            via: vec!["library/P.yaml".to_owned(), "library/Q.yaml".to_owned()],
            line: 3,
            status: status.map(str::to_owned),
            status_why: why.map(str::to_owned),
        };
        assert_eq!(
            out,
            AgentPresetsPortView {
                agent_id: agent,
                default_preset: false,
                presets: vec!["P.yaml".to_owned(), "Q.yaml".to_owned()],
                cwd: "C:/work/bob".to_owned(),
                workspace_lock: Some("preparing".to_owned()),
                harness: "codex".to_owned(),
                mode: AgentOutputFormat::Terminal,
                base_rev: "b1".to_owned(),
                takes_presets: true,
                folders: vec![
                    row("D:/docs", Some("unreadable"), Some("timed out")),
                    row("D:/gone", Some("missing"), None),
                    row("D:/later", None, None),
                ],
                conflicts: vec![problem_row(conflict)],
                problems: vec![problem_row(missing)],
                notices: vec![launch_notice_row(notice)],
            }
        );
    }

    /// Every working-folder lock lands as its own word; no lock is `null`.
    #[test]
    fn every_workspace_lock_lands_as_its_word() {
        let cases = [
            (None, None),
            (Some(WorkspaceLock::Running), Some("running")),
            (Some(WorkspaceLock::Preparing), Some("preparing")),
            (Some(WorkspaceLock::Conversed), Some("conversed")),
        ];
        for (lock, word) in cases {
            let view = AgentPresetsView {
                agent: AgentId::new_v4(),
                default_preset: true,
                presets: Vec::new(),
                cwd: PathBuf::from("/work"),
                workspace_lock: lock,
                backend: "claude".to_owned(),
                mode: CoreOutputFormat::StreamJson,
                base_rev: "b".to_owned(),
                takes_presets: false,
                folders: Vec::new(),
                conflicts: Vec::new(),
                problems: Vec::new(),
                notices: Vec::new(),
            };
            assert_eq!(agent_view(view).workspace_lock.as_deref(), word, "{lock:?}");
        }
    }

    /// Through the port, `agent.presets` answers the body's view and the edits answer what they committed: `attach`
    /// its applied presets and skips as rows, `reorder` (with the shown `base_rev`) and `detach` the view after the
    /// change — each the attachments now in the registry.
    #[test]
    fn the_agent_preset_commands_answer_the_bodies_answers_in_declared_rows() {
        let profile = claude_agent(&["library/p.yaml"]);
        let id = profile.id;
        let w = World::new(vec![profile]);
        let _port = w.plug();
        w.put("p.yaml", "kind: preset\nversion: 1\n");
        w.put("q.yaml", "kind: preset\nversion: 1\n");

        let shown = w.port().agent_presets(id).unwrap();
        assert_eq!(shown, agent_view(w.svc.agent_presets(id).unwrap()));
        assert_eq!(shown.agent_id, id);

        let attach = w
            .port()
            .attach_preset(
                id,
                &strings(&["library/q.yaml", "library/gone.yaml"]),
                None,
                None,
            )
            .unwrap();
        assert_eq!(attach.applied, strings(&["library/q.yaml"]));
        assert_eq!(
            attach.skipped,
            vec![SkippedRow {
                item: "library/gone.yaml".to_owned(),
                code: crate::NOT_FOUND.to_owned(),
                args: json!({ "path": "library/gone.yaml" }),
                line: None,
            }]
        );
        assert_eq!(
            attach.view.presets,
            strings(&["library/p.yaml", "library/q.yaml"])
        );

        let reorder = w
            .port()
            .reorder_presets(
                id,
                &strings(&["library/q.yaml", "library/p.yaml"]),
                &attach.view.base_rev,
                None,
            )
            .unwrap();
        assert_eq!(
            reorder.presets,
            strings(&["library/q.yaml", "library/p.yaml"])
        );
        let detach = w
            .port()
            .detach_preset(
                id,
                &strings(&["built-in/presets/default.yaml", "library/q.yaml"]),
                true,
                None,
            )
            .unwrap();
        assert_eq!(
            (detach.default_preset, detach.presets.clone()),
            (false, strings(&["library/p.yaml"]))
        );
        assert_eq!(
            w.registry.attachments_of(id).expect("the agent"),
            Attachments {
                default_preset: false,
                presets: vec![AttachedPreset {
                    path: "library/p.yaml".to_owned()
                }],
            }
        );
        assert_eq!(detach, agent_view(w.svc.agent_presets(id).unwrap()));
    }

    /// The agent-preset refusals cross 1:1: a stale `base_rev` `Conflict` `rev-mismatch`, the Default slot without
    /// `yes` `Conflict` `default-preset-detach`, no port `Internal` `profile-edit-unavailable`.
    #[test]
    fn the_agent_preset_refusals_cross_with_their_class() {
        let profile = claude_agent(&["library/p.yaml"]);
        let id = profile.id;
        let w = World::new(vec![profile]);
        w.put("p.yaml", "kind: preset\nversion: 1\n");
        let (class, reason) = refused(w.port().agent_presets(id));
        assert_eq!(
            (class, reason.code.as_str()),
            (
                PortClass::Internal,
                crate::agent_edit::PROFILE_EDIT_UNAVAILABLE
            )
        );

        let _port = w.plug();
        let (class, reason) =
            refused(
                w.port()
                    .reorder_presets(id, &strings(&["library/p.yaml"]), "stale", None),
            );
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::Conflict, crate::edit::REV_MISMATCH)
        );
        let (class, reason) = refused(w.port().detach_preset(
            id,
            &strings(&["built-in/presets/default.yaml"]),
            false,
            None,
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (
                PortClass::Conflict,
                crate::agent_edit::DEFAULT_PRESET_DETACH
            )
        );
    }

    /// The `agent.new {presets}` judgement crosses the port with its attachments as judged and its skips as rows; a
    /// stale root generation crosses as `Conflict` `root-generation-stale`, and no profile is added either way.
    #[test]
    fn the_new_agent_judgement_crosses_the_port_with_its_skips_as_rows() {
        let w = World::new(Vec::new());
        w.put("p.yaml", "kind: preset\nversion: 1\n");
        w.put("rules/a.md", "a");
        let new = claude_agent(&[]);
        let current = w.svc.status().root_generation;

        let judged = w
            .port()
            .judge_new_presets(
                &new,
                &strings(&[
                    "library/p.yaml",
                    "library/rules/a.md",
                    "built-in/presets/default.yaml",
                ]),
                Some(current),
            )
            .unwrap();
        assert_eq!(
            judged,
            NewAgentPresets {
                attachments: Attachments {
                    default_preset: true,
                    presets: vec![AttachedPreset {
                        path: "library/p.yaml".to_owned()
                    }],
                },
                skipped: vec![
                    SkippedRow {
                        item: "library/rules/a.md".to_owned(),
                        code: crate::format::read::WRONG_KIND.to_owned(),
                        args: json!({ "path": "library/rules/a.md" }),
                        line: None,
                    },
                    SkippedRow {
                        item: "built-in/presets/default.yaml".to_owned(),
                        code: crate::edit::ALREADY_PRESENT.to_owned(),
                        args: json!({ "path": "built-in/presets/default.yaml" }),
                        line: None,
                    },
                ],
                change: Some(w.svc.change_number()),
            }
        );
        let (class, reason) = refused(w.port().judge_new_presets(
            &new,
            &strings(&["library/p.yaml"]),
            Some(current + 1),
        ));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::Conflict, crate::ROOT_GENERATION_STALE)
        );
        assert!(w.registry.get(new.id).is_none());
    }

    /// With no library service the judgement answers in port types: a library preset `Unavailable`
    /// `library-unavailable` with the given reason; `built-in/presets/default.yaml` alone judged without it.
    #[test]
    fn the_judgement_with_no_library_answers_the_attach_rule_in_port_types() {
        let new = claude_agent(&[]);
        let (class, reason) = refused(judge_new_presets_with_no_library(
            &new,
            &strings(&["library/p.yaml"]),
            "none here",
        ));
        assert_eq!(
            (class, reason.code.as_str(), reason.args),
            (
                PortClass::Unavailable,
                LIBRARY_UNAVAILABLE,
                json!({ "message": "none here" })
            )
        );
        let judged = judge_new_presets_with_no_library(
            &new,
            &strings(&["built-in/presets/default.yaml"]),
            "none here",
        )
        .unwrap();
        assert_eq!(judged.attachments.presets, Vec::new());
        assert_eq!(judged.skipped.len(), 1);
        assert_eq!(judged.skipped[0].code, crate::edit::ALREADY_PRESENT);
    }

    // ── files and trash (ADR-0419) ───────────────────────────────────────────────────────────────────────────────

    fn address(bundle: &str, path: &str) -> TrashAddress {
        TrashAddress {
            mount: "library".to_owned(),
            bundle: bundle.to_owned(),
            path: path.to_owned(),
        }
    }

    fn address_json(bundle: &str, path: &str) -> Value {
        json!({ "mount": "library", "bundle": bundle, "path": path })
    }

    fn why(code: &str, args: Value) -> Reason {
        Reason {
            code: code.to_owned(),
            args,
            line: None,
        }
    }

    /// Every outcome lands on its flat row and every skip on its code: `done` fills the result fields and leaves
    /// `code` / `args` null; a skip's reason is made here (`inside-given-folder` `{folder}` · `in-place` `{}` ·
    /// `name-exists` `{path}` · `name-taken-during-copy` `{path, …staging}`); a conflict and a failure carry their
    /// reason as built, a staging's fields inside `args`. The mapping, the git trees, the skipped files and a stop
    /// naming the command are carried field by field, the agents by id.
    #[test]
    fn a_move_answer_lands_every_outcome_and_skip_on_its_row() {
        let staged = json!({
            "path": "library/b.md", "staging": "team/~tmp", "staging_disk": "D:/team/~tmp",
            "staging_kept": "trash-not-reserved", "not_copied": "x",
        });
        let agent_id = AgentId::new_v4();
        let answer = MoveAnswer {
            items: vec![
                MoveItem {
                    path: "library/a".to_owned(),
                    outcome: Outcome::Done(Moved {
                        to: "team/a".to_owned(),
                        trashed: vec![address("b1", "a/x.md")],
                        original: Some(address("b2", "a")),
                        left: vec![(
                            "library/a/y.md".to_owned(),
                            why(NAME_EXISTS, json!({ "path": "team/a/y.md" })),
                        )],
                    }),
                },
                MoveItem {
                    path: "library/d/e.md".to_owned(),
                    outcome: Outcome::Skipped(Skip::Inside("library/d".to_owned())),
                },
                MoveItem {
                    path: "library/f.md".to_owned(),
                    outcome: Outcome::Skipped(Skip::InPlace),
                },
                MoveItem {
                    path: "library/g.md".to_owned(),
                    outcome: Outcome::Skipped(Skip::Taken("team/g.md".to_owned())),
                },
                MoveItem {
                    path: "library/h.md".to_owned(),
                    outcome: Outcome::Skipped(Skip::TakenDuringCopy {
                        path: "team/h.md".to_owned(),
                        staging: json!({ "staging_row": address_json("b3", "~tmp") }),
                    }),
                },
                MoveItem {
                    path: "library/i.md".to_owned(),
                    outcome: Outcome::Conflict(why(NAME_EXISTS, json!({ "path": "team/i.md" }))),
                },
                MoveItem {
                    path: "library/b.md".to_owned(),
                    outcome: Outcome::Failed(why(crate::ops::SOURCE_CHANGED, staged.clone())),
                },
            ],
            mapping: vec![
                ("library/a".to_owned(), "team/a".to_owned(), false),
                ("library/s".to_owned(), "team/s".to_owned(), true),
            ],
            detached: vec!["library/s/SKILL.md".to_owned()],
            detached_exact: vec!["library/s".to_owned()],
            written: vec!["library/p.yaml".to_owned()],
            skipped: vec![RelinkSkip {
                path: "other".to_owned(),
                reason: why(LIBRARY_UNAVAILABLE, json!({ "mount": "other" })),
            }],
            trees: vec![
                ("library".to_owned(), GitTree::At(PathBuf::from("C:/lib"))),
                ("team".to_owned(), GitTree::Outside),
                ("other".to_owned(), GitTree::Unknown),
            ],
            agents: vec![agent_id],
            stopped: Some(RelinkStop {
                path: Some("library/q.yaml".to_owned()),
                refusal: LibraryRefusal::Refused {
                    class: RefusalClass::Unavailable,
                    reason: why(
                        crate::edit::LIBRARY_WRITE_FAILED,
                        json!({ "path": "library/q.yaml" }),
                    ),
                },
            }),
            unfixed: None,
            new_agent_preset: Some(NewAgentPreset::Path("team/P.yaml".into())),
        };
        let out = move_answer("library.move", answer);
        // ADR-0490: the setting the move left, as `agent.newAgentPreset` answers it.
        assert_eq!(
            out.new_agent_preset,
            Some(declared::NewAgentPresetRow {
                preset: Some("team/P.yaml".to_owned()),
                set: true,
            })
        );
        let row = |path: &str, status: &str, code: &str, args: Value| MoveItemRow {
            path: path.to_owned(),
            status: status.to_owned(),
            to: None,
            trashed: Vec::new(),
            original: None,
            left: Vec::new(),
            code: Some(code.to_owned()),
            args,
        };
        let mut taken_during_copy = json!({ "staging_row": address_json("b3", "~tmp") });
        taken_during_copy["path"] = json!("team/h.md");
        assert_eq!(
            out.items,
            [
                MoveItemRow {
                    path: "library/a".to_owned(),
                    status: "done".to_owned(),
                    to: Some("team/a".to_owned()),
                    trashed: vec![address_row(address("b1", "a/x.md"))],
                    original: Some(address_row(address("b2", "a"))),
                    left: vec![PathReasonRow {
                        path: "library/a/y.md".to_owned(),
                        code: NAME_EXISTS.to_owned(),
                        args: json!({ "path": "team/a/y.md" }),
                        line: None,
                    }],
                    code: None,
                    args: Value::Null,
                },
                row(
                    "library/d/e.md",
                    "skipped",
                    INSIDE_GIVEN_FOLDER,
                    json!({ "folder": "library/d" })
                ),
                row("library/f.md", "skipped", IN_PLACE, json!({})),
                row(
                    "library/g.md",
                    "skipped",
                    NAME_EXISTS,
                    json!({ "path": "team/g.md" })
                ),
                row(
                    "library/h.md",
                    "skipped",
                    NAME_TAKEN_DURING_COPY,
                    taken_during_copy
                ),
                row(
                    "library/i.md",
                    "conflict",
                    NAME_EXISTS,
                    json!({ "path": "team/i.md" })
                ),
                row("library/b.md", "failed", crate::ops::SOURCE_CHANGED, staged),
            ]
        );
        assert_eq!(
            out.mapping,
            [
                MovePairRow {
                    from: "library/a".to_owned(),
                    to: "team/a".to_owned(),
                    exact: false,
                },
                MovePairRow {
                    from: "library/s".to_owned(),
                    to: "team/s".to_owned(),
                    exact: true,
                },
            ]
        );
        assert_eq!(
            (
                out.detached.as_slice(),
                out.detached_exact.as_slice(),
                out.written.as_slice()
            ),
            (
                ["library/s/SKILL.md".to_owned()].as_slice(),
                ["library/s".to_owned()].as_slice(),
                ["library/p.yaml".to_owned()].as_slice()
            )
        );
        assert_eq!(
            out.skipped,
            [PathReasonRow {
                path: "other".to_owned(),
                code: LIBRARY_UNAVAILABLE.to_owned(),
                args: json!({ "mount": "other" }),
                line: None,
            }]
        );
        assert_eq!(
            out.trees,
            [
                GitTreeRow {
                    mount: "library".to_owned(),
                    git: Some(true),
                    top: Some(PathBuf::from("C:/lib").display().to_string()),
                },
                GitTreeRow {
                    mount: "team".to_owned(),
                    git: Some(false),
                    top: None,
                },
                GitTreeRow {
                    mount: "other".to_owned(),
                    git: None,
                    top: None,
                },
            ]
        );
        assert_eq!(out.agents, [agent_id]);
        let stop = out.stopped.expect("stopped");
        assert_eq!(
            (stop.path.as_deref(), stop.code.as_str()),
            (Some("library/q.yaml"), crate::edit::LIBRARY_WRITE_FAILED)
        );
        assert!(
            stop.message.starts_with("library.move: "),
            "{}",
            stop.message
        );
    }

    /// A copy, a delete and a restore map their outcomes as a move's: a copy's displaced entry as a list of none or one,
    /// a delete's trash row, a restore row keyed by its address with the path it is back at; a delete's reference fix
    /// and stop are carried, the stop naming `library.delete`.
    #[test]
    fn copy_delete_and_restore_answers_land_on_their_rows() {
        let copied = copy_ok(CopyAnswer {
            items: vec![
                CopyItem {
                    path: "library/a.md".to_owned(),
                    outcome: Outcome::Done(Copied {
                        to: "library/a - Copy.md".to_owned(),
                        trashed: None,
                    }),
                },
                CopyItem {
                    path: "library/b.md".to_owned(),
                    outcome: Outcome::Done(Copied {
                        to: "team/b.md".to_owned(),
                        trashed: Some(address("b1", "b.md")),
                    }),
                },
                CopyItem {
                    path: "library/c".to_owned(),
                    outcome: Outcome::Conflict(why(
                        crate::ops::COPY_MERGE_REFUSED,
                        json!({ "path": "library/c", "to": "team/c" }),
                    )),
                },
            ],
        });
        assert_eq!(
            copied.items,
            [
                CopyItemRow {
                    path: "library/a.md".to_owned(),
                    status: "done".to_owned(),
                    to: Some("library/a - Copy.md".to_owned()),
                    trashed: Vec::new(),
                    code: None,
                    args: Value::Null,
                },
                CopyItemRow {
                    path: "library/b.md".to_owned(),
                    status: "done".to_owned(),
                    to: Some("team/b.md".to_owned()),
                    trashed: vec![address_row(address("b1", "b.md"))],
                    code: None,
                    args: Value::Null,
                },
                CopyItemRow {
                    path: "library/c".to_owned(),
                    status: "conflict".to_owned(),
                    to: None,
                    trashed: Vec::new(),
                    code: Some(crate::ops::COPY_MERGE_REFUSED.to_owned()),
                    args: json!({ "path": "library/c", "to": "team/c" }),
                },
            ]
        );

        let agent_id = AgentId::new_v4();
        let deleted = delete_answer(DeleteAnswer {
            items: vec![
                DeleteItem {
                    path: "library/a.md".to_owned(),
                    outcome: Outcome::Done(address("b1", "a.md")),
                },
                DeleteItem {
                    path: "library/x".to_owned(),
                    outcome: Outcome::Failed(why(
                        crate::gate::NOT_FOUND,
                        json!({ "path": "library/x" }),
                    )),
                },
            ],
            detached: vec!["library/a.md".to_owned()],
            detached_exact: vec!["library/h".to_owned()],
            written: vec!["library/p.yaml".to_owned()],
            skipped: Vec::new(),
            agents: vec![agent_id],
            stopped: Some(RelinkStop {
                path: None,
                refusal: LibraryRefusal::Store(StoreError::Refused(Refusal::Unreadable)),
            }),
            unfixed: Some(Unfixed {
                presets: vec!["library/z.yaml".to_owned()],
                agents: vec![agent_id],
                new_agent_preset: true,
            }),
            new_agent_preset: Some(NewAgentPreset::Unset),
        });
        // ADR-0490: a detach's reset answers the default.
        assert_eq!(
            deleted.new_agent_preset,
            Some(declared::NewAgentPresetRow {
                preset: Some("built-in/presets/default.yaml".to_owned()),
                set: false,
            })
        );
        assert_eq!(
            deleted.items,
            [
                DeleteItemRow {
                    path: "library/a.md".to_owned(),
                    status: "done".to_owned(),
                    trashed: Some(address_row(address("b1", "a.md"))),
                    code: None,
                    args: Value::Null,
                },
                DeleteItemRow {
                    path: "library/x".to_owned(),
                    status: "failed".to_owned(),
                    trashed: None,
                    code: Some(crate::gate::NOT_FOUND.to_owned()),
                    args: json!({ "path": "library/x" }),
                },
            ]
        );
        assert_eq!(
            (
                deleted.detached.as_slice(),
                deleted.detached_exact.as_slice(),
                deleted.written.as_slice(),
                deleted.agents.as_slice()
            ),
            (
                ["library/a.md".to_owned()].as_slice(),
                ["library/h".to_owned()].as_slice(),
                ["library/p.yaml".to_owned()].as_slice(),
                [agent_id].as_slice()
            )
        );
        assert_eq!(
            deleted.unfixed,
            Some(UnfixedPort {
                presets: vec!["library/z.yaml".to_owned()],
                agents: vec![agent_id],
                new_agent_preset: true,
            })
        );
        let stop = deleted.stopped.expect("stopped");
        assert_eq!(
            stop.code,
            engram_dashboard_agent::library_commands::PROFILE_STORE_REFUSED
        );
        assert!(
            stop.message.starts_with("library.delete: "),
            "{}",
            stop.message
        );

        // ADR-0581 decision 3
        let bob = AgentId::new_v4();
        let plan = |new_agent_preset: Option<&str>, roles| DeletePlan {
            presets: vec!["library/p.yaml".to_owned()],
            agents: vec![(bob, "bob".to_owned())],
            new_agent_preset: new_agent_preset.map(str::to_owned),
            default_slot: vec![(agent_id, "ann".to_owned())],
            new_agent_preset_unset: new_agent_preset.is_none(),
            roles,
            plan_digest: "d".to_owned(),
            detach_accepted: true,
        };
        let full = plan(
            None,
            vec![crate::ops::Role::Priming, crate::ops::Role::DefaultSettings],
        );
        let named = plan(Some("library/s.yaml"), Vec::new());
        let planned = delete_plan_ok(DeletePreview {
            items: vec![
                PlannedDelete {
                    path: "library/a.md".to_owned(),
                    outcome: Outcome::Done(()),
                    plan: Some(named.clone()),
                },
                PlannedDelete {
                    path: "library/d/x.md".to_owned(),
                    outcome: Outcome::Skipped(Skip::Inside("library/d".to_owned())),
                    plan: None,
                },
                PlannedDelete {
                    path: "library/x".to_owned(),
                    outcome: Outcome::Failed(why(
                        crate::gate::NOT_FOUND,
                        json!({ "path": "library/x" }),
                    )),
                    plan: None,
                },
            ],
            plan: full.clone(),
        });
        let rows: Vec<_> = planned
            .items
            .iter()
            .map(|row| {
                let reason = row.reason.as_ref();
                (
                    row.path.as_str(),
                    row.would.as_str(),
                    reason.map(|reason| (reason.code.as_str(), reason.args.clone())),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("library/a.md", "delete", None),
                (
                    "library/d/x.md",
                    "skip",
                    Some((INSIDE_GIVEN_FOLDER, json!({ "folder": "library/d" })))
                ),
                (
                    "library/x",
                    "fail",
                    Some((crate::gate::NOT_FOUND, json!({ "path": "library/x" })))
                ),
            ]
        );
        assert_eq!(planned.plan_digest, "d");
        // The row says what the `delete-unconfirmed` plan says, an empty line said instead of left out.
        let said = |row: &DeletePlanRow| {
            let mut row = serde_json::to_value(row).unwrap();
            row.as_object_mut().unwrap().retain(|key, line| {
                ["presets", "agents"].contains(&key.as_str())
                    || ![json!([]), json!(false), Value::Null].contains(line)
            });
            row
        };
        assert_eq!(said(&planned.plan), full.to_json()["plan"]);
        let own = planned.items[0].plan.as_ref().expect("referred to");
        assert_eq!(said(own), named.to_json()["plan"]);

        let restored = restore_ok(RestoreAnswer {
            items: vec![
                crate::ops::RestoreItem {
                    row: address("b1", "a.md"),
                    outcome: Outcome::Done("library/a (2).md".to_owned()),
                },
                crate::ops::RestoreItem {
                    row: address("b1", "b.md"),
                    outcome: Outcome::Conflict(why(NAME_EXISTS, json!({ "path": "library/b.md" }))),
                },
            ],
        });
        assert_eq!(
            restored.items,
            [
                RestoreItemRow {
                    mount: "library".to_owned(),
                    bundle: "b1".to_owned(),
                    path: "a.md".to_owned(),
                    status: "done".to_owned(),
                    to: Some("library/a (2).md".to_owned()),
                    code: None,
                    args: Value::Null,
                },
                RestoreItemRow {
                    mount: "library".to_owned(),
                    bundle: "b1".to_owned(),
                    path: "b.md".to_owned(),
                    status: "conflict".to_owned(),
                    to: None,
                    code: Some(NAME_EXISTS.to_owned()),
                    args: json!({ "path": "library/b.md" }),
                },
            ]
        );
    }

    /// Through the port on a real library: a delete answers the trash row it made, the trash view lists that bundle
    /// (its id, `deleted_at` from the id, the row with its `original`, restorable), and a restore of that row puts the
    /// file back and answers where — each one body call mapped as built.
    #[test]
    fn a_delete_lists_in_the_trash_view_and_restores_through_the_port() {
        let w = World::new(Vec::new());
        w.put("rules/a.md", "A");
        let deleted = w
            .port()
            .delete(&strings(&["library/rules/a.md"]), false, false, None, None)
            .expect("delete");
        assert_eq!(deleted.items.len(), 1);
        let item = &deleted.items[0];
        assert_eq!(
            (item.path.as_str(), item.status.as_str(), &item.code),
            ("library/rules/a.md", "done", &None)
        );
        let trashed = item.trashed.clone().expect("a trash row");
        assert_eq!(
            (trashed.mount.as_str(), trashed.path.as_str()),
            ("library", "rules/a.md")
        );
        assert!(!w.base.join("lib/rules/a.md").exists());

        let view = w.port().list_trash().expect("view");
        let library = view
            .mounts
            .iter()
            .find(|mount| mount.mount == "library")
            .expect("the library mount");
        assert_eq!(library.problem, None);
        let id = crate::trash::BundleId::parse(&trashed.bundle).expect("a bundle id");
        assert_eq!(
            library.bundles,
            [TrashBundleRow {
                bundle: trashed.bundle.clone(),
                deleted_at: id.deleted_at_rfc3339(),
                source: "record".to_owned(),
                why: None,
                trouble: None,
                rows: vec![TrashViewRow {
                    path: "rules/a.md".to_owned(),
                    original: "library/rules/a.md".to_owned(),
                    kind: "root".to_owned(),
                    state: "present".to_owned(),
                    entry: Some("file".to_owned()),
                    why: None,
                    staging: false,
                    intended: None,
                    restorable: true,
                }],
            }]
        );

        let restored = w
            .port()
            .restore(&[trashed.clone()], false, None)
            .expect("restore");
        assert_eq!(
            restored.items,
            [RestoreItemRow {
                mount: trashed.mount,
                bundle: trashed.bundle,
                path: trashed.path,
                status: "done".to_owned(),
                to: Some("library/rules/a.md".to_owned()),
                code: None,
                args: Value::Null,
            }]
        );
        assert_eq!(
            fs::read_to_string(w.base.join("lib/rules/a.md")).unwrap(),
            "A"
        );
    }

    /// `deleted_at` is the bundle id's time as RFC 3339 UTC.
    #[test]
    fn deleted_at_is_the_bundle_time_in_rfc_3339() {
        let id = crate::trash::BundleId::parse("20261123T081500Z-abc123").expect("an id");
        assert_eq!(id.deleted_at_rfc3339(), "2026-11-23T08:15:00Z");
    }

    /// A bundle with no record lists its files and empty folders as `found` rows; a row whose original holds a dot name
    /// — a `.DS_Store`, a file under `.hidden/` — is not restorable, as restore itself would refuse it; a plain file is.
    #[test]
    fn a_recordless_row_under_a_dot_name_is_not_restorable() {
        let w = World::new(Vec::new());
        let bundle = "20261123T081500Z-abc123";
        w.put(&format!(".trash/{bundle}/.DS_Store"), "x");
        w.put(&format!(".trash/{bundle}/.hidden/file.md"), "x");
        w.put(&format!(".trash/{bundle}/plain.md"), "x");
        let view = w.port().list_trash().expect("view");
        let library = view
            .mounts
            .iter()
            .find(|mount| mount.mount == "library")
            .expect("the library mount");
        assert_eq!(library.bundles.len(), 1, "{:?}", library.bundles);
        let found = &library.bundles[0];
        assert_eq!(
            (
                found.bundle.as_str(),
                found.deleted_at.as_str(),
                found.source.as_str()
            ),
            (bundle, "2026-11-23T08:15:00Z", "no_record")
        );
        let rows: Vec<(&str, &str, &str, bool)> = found
            .rows
            .iter()
            .map(|row| {
                (
                    row.path.as_str(),
                    row.original.as_str(),
                    row.kind.as_str(),
                    row.restorable,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (".DS_Store", "library/.DS_Store", "found", false),
                (".hidden/file.md", "library/.hidden/file.md", "found", false),
                ("plain.md", "library/plain.md", "found", true),
            ]
        );
    }

    /// A mount whose `.trash` is not a folder is named with its problem and no bundles, not failed.
    #[test]
    fn an_unusable_trash_is_named_with_its_problem() {
        let w = World::new(Vec::new());
        w.put(".trash", "not a folder");
        let view = w.port().list_trash().expect("view");
        let library = view
            .mounts
            .iter()
            .find(|mount| mount.mount == "library")
            .expect("the library mount");
        let problem = library.problem.as_ref().expect("a problem");
        assert_eq!(
            (problem.code.as_str(), &problem.args["mount"]),
            (crate::trash::TRASH_UNUSABLE, &json!("library"))
        );
        assert!(library.bundles.is_empty());
    }

    /// Through the port on a real library: emptying a bundle of only the rows given removes those for good, a path that
    /// is no row answers `not_found` with its reason, and the bundle stays (`remaining`) while a row of it is left; the
    /// left row then goes on its own and the bundle with it (`gone`). Emptying nothing refuses `nothing-to-empty`.
    // ADR-0408
    // ADR-0419
    #[test]
    fn an_emptying_through_the_port_answers_each_row_and_bundle() {
        let w = World::new(Vec::new());
        w.put("rules/a.md", "A");
        w.put("rules/b.md", "B");
        let deleted = w
            .port()
            .delete(
                &strings(&["library/rules/a.md", "library/rules/b.md"]),
                false,
                false,
                None,
                None,
            )
            .expect("delete");
        let bundle = deleted.items[0]
            .trashed
            .clone()
            .expect("a trash row")
            .bundle;
        let row = |path: &str| TrashAddressRow {
            mount: "library".to_owned(),
            bundle: bundle.clone(),
            path: path.to_owned(),
        };

        let emptied = w
            .port()
            .empty_trash(
                &[ListedBundleArg {
                    mount: "library".to_owned(),
                    bundle: bundle.clone(),
                    rows: strings(&["rules/a.md"]),
                }],
                &[row("rules/nope.md")],
            )
            .expect("emptied");
        assert_eq!(
            emptied.rows[0],
            EmptiedRow {
                mount: "library".to_owned(),
                bundle: bundle.clone(),
                path: "rules/a.md".to_owned(),
                outcome: "gone".to_owned(),
                code: None,
                args: Value::Null,
            }
        );
        let missing = &emptied.rows[1];
        assert_eq!(
            (
                missing.path.as_str(),
                missing.outcome.as_str(),
                missing.code.as_deref()
            ),
            ("rules/nope.md", "not_found", Some(crate::NOT_FOUND))
        );
        assert_eq!(emptied.rows.len(), 2);
        assert_eq!(
            emptied.bundles,
            [EmptiedBundleRow {
                mount: "library".to_owned(),
                bundle: bundle.clone(),
                outcome: "remaining".to_owned(),
                untouched: None,
            }]
        );
        let view = w.port().list_trash().expect("view");
        let library = view
            .mounts
            .iter()
            .find(|mount| mount.mount == "library")
            .expect("the library mount");
        let left: Vec<&str> = library.bundles[0]
            .rows
            .iter()
            .map(|row| row.path.as_str())
            .collect();
        assert_eq!(left, ["rules/b.md"]);

        let emptied = w
            .port()
            .empty_trash(&[], &[row("rules/b.md")])
            .expect("emptied");
        assert_eq!(emptied.rows[0].outcome, "gone");
        assert_eq!(emptied.bundles[0].outcome, "gone");
        assert!(!w.base.join("lib/.trash").join(&bundle).exists());

        let (class, why) = refused(w.port().empty_trash(&[], &[]));
        assert_eq!(
            (class, why.code.as_str()),
            (PortClass::InvalidArgument, crate::trash::NOTHING_TO_EMPTY)
        );
    }

    /// A row left standing carries its reason as built — the OS error code inside `args` —, a row that is no row its
    /// `not-found`, and a bundle left untouched its reason as `untouched`; every outcome lands as its word.
    // ADR-0408 decision 2
    #[test]
    fn every_emptying_outcome_lands_as_its_word_with_its_reason() {
        let failed = json!({ "path": "library/d/x.md", "os_error": 5 });
        let unread = json!({ "mount": "team", "message": "m" });
        let answer = emptied_ok(EmptyAnswer {
            rows: vec![
                crate::trash::EmptiedRow {
                    row: address("b1", "a.md"),
                    outcome: Emptied::Gone,
                },
                crate::trash::EmptiedRow {
                    row: address("b1", "d"),
                    outcome: Emptied::Remaining(why("library-write-failed", failed.clone())),
                },
                crate::trash::EmptiedRow {
                    row: address("b2", "z.md"),
                    outcome: Emptied::NotFound(why("not-found", json!({ "path": "z.md" }))),
                },
            ],
            bundles: vec![
                EmptiedBundle {
                    mount: "library".to_owned(),
                    bundle: "b1".to_owned(),
                    outcome: BundleOutcome::Remaining,
                    untouched: None,
                },
                EmptiedBundle {
                    mount: "library".to_owned(),
                    bundle: "b2".to_owned(),
                    outcome: BundleOutcome::NotFound,
                    untouched: None,
                },
                EmptiedBundle {
                    mount: "team".to_owned(),
                    bundle: "b3".to_owned(),
                    outcome: BundleOutcome::Remaining,
                    untouched: Some(why("library-unavailable", unread.clone())),
                },
                EmptiedBundle {
                    mount: "library".to_owned(),
                    bundle: "b4".to_owned(),
                    outcome: BundleOutcome::Gone,
                    untouched: None,
                },
            ],
        });
        let rows: Vec<(&str, &str, Option<&str>, &Value)> = answer
            .rows
            .iter()
            .map(|row| {
                (
                    row.path.as_str(),
                    row.outcome.as_str(),
                    row.code.as_deref(),
                    &row.args,
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                ("a.md", "gone", None, &Value::Null),
                ("d", "remaining", Some("library-write-failed"), &failed),
                (
                    "z.md",
                    "not_found",
                    Some("not-found"),
                    &json!({ "path": "z.md" })
                ),
            ]
        );
        assert_eq!(answer.rows[1].bundle, "b1");
        assert_eq!(answer.rows[1].mount, "library");
        let bundles: Vec<(&str, &str, Option<&TrashProblemRow>)> = answer
            .bundles
            .iter()
            .map(|bundle| {
                (
                    bundle.bundle.as_str(),
                    bundle.outcome.as_str(),
                    bundle.untouched.as_ref(),
                )
            })
            .collect();
        let untouched = TrashProblemRow {
            code: "library-unavailable".to_owned(),
            args: unread,
        };
        assert_eq!(
            bundles,
            [
                ("b1", "remaining", None),
                ("b2", "not_found", None),
                ("b3", "remaining", Some(&untouched)),
                ("b4", "gone", None),
            ]
        );
        assert_eq!(answer.bundles[2].mount, "team");
    }

    /// Through the port on a real library: a move answers its rows and the mapping its references followed — the
    /// preset that named the item is rewritten (`written`); a move into the item's own folder is skipped `in-place`;
    /// a taken name under `Skip` is skipped `name-exists`; a rename and a copy into the item's own folder answer as
    /// built.
    #[test]
    fn move_rename_and_copy_answer_through_the_port() {
        let w = World::new(Vec::new());
        w.put("rules/a.md", "A");
        w.put("rules/b.md", "B");
        w.put("other/b.md", "taken");
        w.put(
            "p.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - library/rules/a.md\n",
        );
        let moved = w
            .port()
            .move_items(
                &strings(&[
                    "library/rules/a.md",
                    "library/rules/b.md",
                    "library/other/b.md",
                ]),
                "library/other",
                Some(LibraryOnConflict::Skip),
                false,
                false,
                None,
                None,
            )
            .expect("move");
        let rows: Vec<(&str, &str, Option<&str>, Option<&str>)> = moved
            .items
            .iter()
            .map(|row| {
                (
                    row.path.as_str(),
                    row.status.as_str(),
                    row.to.as_deref(),
                    row.code.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "library/rules/a.md",
                    "done",
                    Some("library/other/a.md"),
                    None
                ),
                ("library/rules/b.md", "skipped", None, Some(NAME_EXISTS)),
                ("library/other/b.md", "skipped", None, Some(IN_PLACE)),
            ]
        );
        assert_eq!(moved.items[1].args, json!({ "path": "library/other/b.md" }));
        assert_eq!(
            moved.mapping,
            [MovePairRow {
                from: "library/rules/a.md".to_owned(),
                to: "library/other/a.md".to_owned(),
                exact: false,
            }]
        );
        assert_eq!(moved.written, ["library/p.yaml"]);
        assert!(fs::read_to_string(w.base.join("lib/p.yaml"))
            .unwrap()
            .contains("library/other/a.md"));

        let renamed = w
            .port()
            .rename("library/other/a.md", "c.md", false, false, None, None)
            .expect("rename");
        assert_eq!(
            (
                renamed.items[0].status.as_str(),
                renamed.items[0].to.as_deref()
            ),
            ("done", Some("library/other/c.md"))
        );

        let copied = w
            .port()
            .copy_items(
                &strings(&["library/rules/b.md"]),
                "library/rules",
                None,
                None,
            )
            .expect("copy");
        assert_eq!(
            (
                copied.items[0].status.as_str(),
                copied.items[0].to.as_deref()
            ),
            ("done", Some("library/rules/b - Copy.md"))
        );
    }

    /// The `delete-unconfirmed` forms spell the wire's argument names: `forms.detach` added to the same call passes
    /// the declared entrance check and deserializes as the command's arguments, and sent back through the port it
    /// deletes and drops the reference.
    #[test]
    fn the_detach_form_fed_back_as_arguments_passes_the_entrance_check() {
        use engram_dashboard_agent::commands::{LibraryDeleteArgs, LibraryDeleteOk, COMMAND_SPECS};
        use engram_dashboard_command::{blocking_handler, CommandError, CommandTable};

        let w = World::new(Vec::new());
        w.put("rules/a.md", "A");
        w.put(
            "p.yaml",
            "kind: preset\nversion: 1\ninstructions:\n  - library/rules/a.md\n",
        );
        let paths = strings(&["library/rules/a.md"]);
        let (class, reason) = refused(w.port().delete(&paths, false, false, None, None));
        assert_eq!(
            (class, reason.code.as_str()),
            (PortClass::Conflict, crate::ops::DELETE_UNCONFIRMED)
        );
        let mut args = reason.args["forms"]["detach"].clone();
        args["paths"] = json!(paths);

        let mut table = CommandTable::new(COMMAND_SPECS);
        table
            .insert(
                "library.delete",
                blocking_handler(
                    |_: LibraryDeleteArgs| -> Result<LibraryDeleteOk, CommandError> {
                        unreachable!("only the entrance check runs")
                    },
                ),
            )
            .unwrap();
        table
            .check_args("library.delete", &args)
            .expect("the detach form passes the entrance check");
        let parsed: LibraryDeleteArgs =
            serde_json::from_value(args).expect("the detach form deserializes");

        let deleted = w
            .port()
            .delete(
                &parsed.paths,
                parsed.yes.unwrap_or(false),
                parsed.detach_refs.unwrap_or(false),
                parsed.plan_digest.as_deref(),
                None,
            )
            .expect("confirmed");
        assert_eq!(deleted.items[0].status, "done");
        assert_eq!(deleted.detached, ["library/rules/a.md"]);
        assert_eq!(deleted.written, ["library/p.yaml"]);
    }

    // ── the changed port per write family (ADR-0426) ───────────────────────────────────────────────────────────────

    fn calls(counter: &std::sync::atomic::AtomicUsize) -> usize {
        counter.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[test]
    fn the_first_scan_and_every_refresh_signal_once() {
        let w = World::new(Vec::new());
        let counter = w.svc.count_changes();
        w.list(None, None, &[]);
        assert_eq!(calls(&counter), 1, "the first scan");
        w.list(None, None, &[]);
        assert_eq!(calls(&counter), 1, "a read of the catalog");
        w.port().refresh(None).expect("refresh");
        assert_eq!(calls(&counter), 2, "a whole refresh");
        w.port().refresh(Some("library")).expect("refresh");
        assert_eq!(calls(&counter), 3, "a mount refresh");
    }

    #[test]
    fn a_create_signals_once_and_a_refused_one_not_at_all() {
        let w = World::new(Vec::new());
        w.svc.first_scan_join().unwrap();
        let counter = w.svc.count_changes();
        w.port()
            .new_folder(Some("library"), "team", None)
            .expect("folder");
        assert_eq!(calls(&counter), 1, "a new folder");
        w.port()
            .new_file(Some("library/team"), "p", LibraryNewFileKind::Preset, None)
            .expect("file");
        assert_eq!(calls(&counter), 2, "a new file");
        refused(w.port().new_folder(Some("library"), "team", None));
        refused(w.port().new_folder(Some("library"), "x", Some(1)));
        assert_eq!(
            calls(&counter),
            2,
            "a taken name and a stale root generation"
        );
    }

    #[test]
    fn a_preset_edit_signals_once_and_a_refused_one_not_at_all() {
        let (w, _) = preset_world();
        w.put("rules/b.md", "B");
        w.svc.first_scan_join().unwrap();
        let counter = w.svc.count_changes();
        w.port()
            .preset_add(
                "library/p.yaml",
                &PresetEntries::Items(strings(&["library/rules/b.md"])),
                None,
                None,
                None,
            )
            .expect("add");
        assert_eq!(calls(&counter), 1, "an add");
        w.port()
            .preset_remove(
                "library/p.yaml",
                &PresetEntries::Items(strings(&["library/rules/b.md"])),
                None,
            )
            .expect("remove");
        assert_eq!(calls(&counter), 2, "a removal");
        refused(w.port().preset_add(
            "library/p.yaml",
            &PresetEntries::Items(strings(&["library/rules/b.md"])),
            None,
            None,
            Some(1),
        ));
        assert_eq!(calls(&counter), 2, "a stale root generation");
    }

    // The Default slot (`built-in/presets/default.yaml`) changes only by attaching or detaching it, so a detach of it is one of these.
    #[test]
    fn an_agent_preset_edit_signals_once_the_default_slot_included_and_a_refused_one_not_at_all() {
        let profile = claude_agent(&["library/p.yaml"]);
        let id = profile.id;
        let w = World::new(vec![profile]);
        let _port = w.plug();
        w.put("p.yaml", "kind: preset\nversion: 1\n");
        w.put("q.yaml", "kind: preset\nversion: 1\n");
        w.svc.first_scan_join().unwrap();
        let counter = w.svc.count_changes();
        let attach = w
            .port()
            .attach_preset(id, &strings(&["library/q.yaml"]), None, None)
            .unwrap();
        assert_eq!(calls(&counter), 1, "an attach");
        let reorder = w
            .port()
            .reorder_presets(
                id,
                &strings(&["library/q.yaml", "library/p.yaml"]),
                &attach.view.base_rev,
                None,
            )
            .unwrap();
        assert_eq!(calls(&counter), 2, "a reorder");
        refused(w.port().reorder_presets(
            id,
            &strings(&["library/p.yaml", "library/q.yaml"]),
            &attach.view.base_rev,
            None,
        ));
        assert_eq!(calls(&counter), 2, "a stale base_rev");
        w.port()
            .detach_preset(id, &strings(&["built-in/presets/default.yaml"]), true, None)
            .unwrap();
        assert_eq!(calls(&counter), 3, "the Default slot detached");
        w.port()
            .detach_preset(id, &strings(&["library/q.yaml"]), false, None)
            .unwrap();
        assert_eq!(calls(&counter), 4, "a detach");
        assert_ne!(reorder.base_rev, attach.view.base_rev);
    }

    #[test]
    fn every_mount_command_signals_once_and_a_refused_one_not_at_all() {
        let w = World::new(Vec::new());
        w.svc.first_scan_join().unwrap();
        let counter = w.svc.count_changes();
        let other = w.base.join("other");
        w.port()
            .add_mount("team", &other.display().to_string(), true)
            .expect("add");
        assert_eq!(calls(&counter), 1, "an add");
        w.port()
            .add_mount("team", &other.display().to_string(), true)
            .expect("the same add again only saves");
        let third = w.base.join("third");
        refused(
            w.port()
                .add_mount("team", &third.display().to_string(), true),
        );
        assert_eq!(
            calls(&counter),
            1,
            "a repeat that only saves and a taken name"
        );
        w.port().remove_mount("team").expect("remove");
        assert_eq!(calls(&counter), 2, "a removal");
        let moved_to = w.base.join("lib2");
        w.port()
            .relocate_mount("library", &moved_to.display().to_string(), true)
            .expect("relocate");
        assert_eq!(calls(&counter), 3, "a relocation");
    }

    // A delete, a move and a rename are one hold each; a copy and a restore are a hold and then a walk of what they put
    //   in place — two commits, two signals.
    #[test]
    fn a_move_rename_or_delete_signals_once_and_a_copy_or_restore_once_per_commit() {
        let w = World::new(Vec::new());
        w.put("rules/a.md", "A");
        w.put("rules/b.md", "B");
        fs::create_dir_all(w.base.join("lib").join("other")).unwrap();
        w.svc.first_scan_join().unwrap();
        let counter = w.svc.count_changes();
        w.port()
            .move_items(
                &strings(&["library/rules/a.md"]),
                "library/other",
                None,
                false,
                false,
                None,
                None,
            )
            .expect("move");
        assert_eq!(calls(&counter), 1, "a move");
        w.port()
            .rename("library/other/a.md", "c.md", false, false, None, None)
            .expect("rename");
        assert_eq!(calls(&counter), 2, "a rename");
        w.port()
            .copy_items(
                &strings(&["library/rules/b.md"]),
                "library/other",
                None,
                None,
            )
            .expect("copy");
        assert_eq!(
            calls(&counter),
            4,
            "a copy: the hold and the walk of the copy"
        );
        let deleted = w
            .port()
            .delete(&strings(&["library/other/c.md"]), false, false, None, None)
            .expect("delete");
        assert_eq!(calls(&counter), 5, "a delete");
        let trashed = deleted.items[0].trashed.clone().expect("a trash row");
        w.port().restore(&[trashed], false, None).expect("restore");
        assert_eq!(
            calls(&counter),
            7,
            "a restore: the hold and the walk of the restored range"
        );
        refused(w.port().delete(
            &strings(&["library/rules/b.md"]),
            false,
            false,
            None,
            Some(1),
        ));
        assert_eq!(calls(&counter), 7, "a stale root generation");
    }

    /// A size past `Number.MAX_SAFE_INTEGER` is held at it in both `#[ts_number]` rows before they are serialized, so
    /// a reply stays within its schema; a size up to it passes as it is.
    #[test]
    fn ts_number_sizes_past_the_json_safe_maximum_are_held_at_it() {
        const MAX: u64 = 9_007_199_254_740_991;
        let text_row = |size| {
            file_text_row(FileText {
                size,
                text: None,
                truncated: false,
                checked_to_cap: false,
                problem: None,
                problem_past_cut: false,
            })
        };
        for (size, held) in [(u64::MAX, MAX), (MAX + 1, MAX), (MAX, MAX), (7, 7)] {
            let row = text_row(size);
            assert_eq!(row.size, held, "{size}");
            assert_eq!(serde_json::to_value(&row).unwrap()["size"], json!(held));
        }
        let lp = |text: &str| crate::path::LibPath::parse(text).unwrap();
        let member = |name: &str, size| crate::detail::SkillMemberRow {
            name: name.to_owned(),
            path: lp(&format!("library/skill/{name}")),
            size,
            item: false,
        };
        let page = skill_members_ok(SkillMembers {
            folder: lp("library/skill"),
            rows: vec![
                member("a.md", Some(u64::MAX)),
                member("b.md", Some(MAX + 1)),
                member("c.md", Some(7)),
                member("d.md", None),
            ],
            cursor: None,
            partial: false,
            unlisted: Vec::new(),
        });
        let sizes: Vec<_> = page.rows.iter().map(|row| row.size).collect();
        assert_eq!(sizes, [Some(MAX), Some(MAX), Some(7), None]);
        assert_eq!(
            serde_json::to_value(&page).unwrap()["rows"][0]["size"],
            json!(MAX)
        );
    }
}

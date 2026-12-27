//! The entry of every handler of this module in the command table. Each is a `blocking_handler`: the port waits on the
//! library and on folder IO (`port.rs` [`LibraryCommandHost`]).
// ADR-0386

use std::sync::Arc;

use engram_dashboard_command::{blocking_handler, CommandError, CommandTable};

use super::agent_preset_verbs::{
    setting_answer, verb_agent_presets, verb_attach_preset, verb_detach_preset, verb_launch_blocks,
    verb_reorder_presets, verb_roster_summary, verb_set_new_agent_preset,
};
use super::file_verbs::{
    verb_copy, verb_delete, verb_empty_trash, verb_list_trash, verb_move, verb_rename,
    verb_restore, verb_restore_default, verb_restore_deleted_defaults,
};
use super::library_verbs::{
    verb_add_mount, verb_folders, verb_list, verb_new_file, verb_new_folder, verb_read,
    verb_reference_graph, verb_refresh, verb_relink, verb_relocate_mount, verb_remove_mount,
    verb_rename_mount, verb_skill_member, verb_skill_members, verb_status,
};
use super::port::LibraryCommandHost;
use super::preset_verbs::{
    refuse_old_tag_key, verb_preset_add, verb_preset_check, verb_preset_get, verb_preset_remove,
    verb_preset_reorder, verb_preset_save, verb_preset_set_harness, verb_preview_folder, EntryArgs,
};
use crate::commands::{
    AgentAttachPresetArgs, AgentCommandHost, AgentDetachPresetArgs, AgentLaunchBlocksArgs,
    AgentNewAgentPresetArgs, AgentPresetsArgs, AgentReorderPresetsArgs, AgentRosterSummaryArgs,
    AgentSetNewAgentPresetArgs, LibraryAddMountArgs, LibraryCopyArgs, LibraryDeleteArgs,
    LibraryEmptyTrashArgs, LibraryFoldersArgs, LibraryListArgs, LibraryListTrashArgs,
    LibraryMoveArgs, LibraryNewFileArgs, LibraryNewFolderArgs, LibraryReadArgs,
    LibraryReferenceGraphArgs, LibraryRefreshArgs, LibraryRelinkArgs, LibraryRelocateMountArgs,
    LibraryRemoveMountArgs, LibraryRenameArgs, LibraryRenameMountArgs, LibraryRestoreArgs,
    LibraryRestoreDefaultArgs, LibraryRestoreDeletedDefaultsArgs, LibrarySkillMemberArgs,
    LibrarySkillMembersArgs, LibraryStatusArgs, PresetAddArgs, PresetCheckArgs, PresetGetArgs,
    PresetHarnessTagsArgs, PresetHarnessTagsOk, PresetPreviewFolderArgs, PresetRemoveArgs,
    PresetReorderArgs, PresetSaveArgs, PresetSetHarnessArgs, RosterChanged,
};
use crate::harness_lookup::{door_ids, HarnessLookup};

/// Plugs the `library.*`, `preset.*` and agent-preset handlers into `table` — the `make_table` line for the library
/// port.
pub(crate) fn insert(
    table: &mut CommandTable,
    host: &Arc<dyn AgentCommandHost>,
    library: Arc<dyn LibraryCommandHost>,
    notify: &Arc<dyn RosterChanged>,
    harnesses: &Arc<dyn HarnessLookup>,
) {
    // The insert rejects are build-decided values (`make_table` doc), so they blow up at assembly.
    let tag_ids = Arc::clone(harnesses);
    let status = Arc::clone(&library);
    table
        .insert(
            "library.status",
            blocking_handler(move |_: LibraryStatusArgs| verb_status(status.as_ref())),
        )
        .expect("could not plug library.status into the table");
    let add_mount = Arc::clone(&library);
    table
        .insert(
            "library.addMount",
            blocking_handler(move |args: LibraryAddMountArgs| {
                verb_add_mount(add_mount.as_ref(), args)
            }),
        )
        .expect("could not plug library.addMount into the table");
    let remove_mount = Arc::clone(&library);
    table
        .insert(
            "library.removeMount",
            blocking_handler(move |args: LibraryRemoveMountArgs| {
                verb_remove_mount(remove_mount.as_ref(), args)
            }),
        )
        .expect("could not plug library.removeMount into the table");
    let relocate_mount = Arc::clone(&library);
    table
        .insert(
            "library.relocateMount",
            blocking_handler(move |args: LibraryRelocateMountArgs| {
                verb_relocate_mount(relocate_mount.as_ref(), args)
            }),
        )
        .expect("could not plug library.relocateMount into the table");
    let rename_mount = Arc::clone(&library);
    table
        .insert(
            "library.renameMount",
            blocking_handler(move |args: LibraryRenameMountArgs| {
                verb_rename_mount(rename_mount.as_ref(), args)
            }),
        )
        .expect("could not plug library.renameMount into the table");
    let folders = Arc::clone(&library);
    table
        .insert(
            "library.folders",
            blocking_handler(move |_: LibraryFoldersArgs| verb_folders(folders.as_ref())),
        )
        .expect("could not plug library.folders into the table");
    let refresh = Arc::clone(&library);
    table
        .insert(
            "library.refresh",
            blocking_handler(move |args: LibraryRefreshArgs| verb_refresh(refresh.as_ref(), args)),
        )
        .expect("could not plug library.refresh into the table");
    let list = Arc::clone(&library);
    table
        .insert(
            "library.list",
            blocking_handler(move |args: LibraryListArgs| verb_list(list.as_ref(), args)),
        )
        .expect("could not plug library.list into the table");
    let read = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "library.read",
            blocking_handler(move |args: LibraryReadArgs| {
                verb_read(read.0.as_ref(), read.1.as_ref(), args)
            }),
        )
        .expect("could not plug library.read into the table");
    let skill_members = Arc::clone(&library);
    table
        .insert(
            "library.skillMembers",
            blocking_handler(move |args: LibrarySkillMembersArgs| {
                verb_skill_members(skill_members.as_ref(), args)
            }),
        )
        .expect("could not plug library.skillMembers into the table");
    let skill_member = Arc::clone(&library);
    table
        .insert(
            "library.skillMember",
            blocking_handler(move |args: LibrarySkillMemberArgs| {
                verb_skill_member(skill_member.as_ref(), args)
            }),
        )
        .expect("could not plug library.skillMember into the table");
    let reference_graph = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "library.referenceGraph",
            blocking_handler(move |args: LibraryReferenceGraphArgs| {
                verb_reference_graph(reference_graph.0.as_ref(), reference_graph.1.as_ref(), args)
            }),
        )
        .expect("could not plug library.referenceGraph into the table");
    let new_folder = Arc::clone(&library);
    table
        .insert(
            "library.newFolder",
            blocking_handler(move |args: LibraryNewFolderArgs| {
                verb_new_folder(new_folder.as_ref(), args)
            }),
        )
        .expect("could not plug library.newFolder into the table");
    let new_file = Arc::clone(&library);
    table
        .insert(
            "library.newFile",
            blocking_handler(move |args: LibraryNewFileArgs| {
                verb_new_file(new_file.as_ref(), args)
            }),
        )
        .expect("could not plug library.newFile into the table");
    let relink = Arc::clone(&library);
    table
        .insert(
            "library.relink",
            blocking_handler(move |args: LibraryRelinkArgs| verb_relink(relink.as_ref(), args)),
        )
        .expect("could not plug library.relink into the table");
    let get = Arc::clone(&library);
    table
        .insert(
            "preset.get",
            blocking_handler(move |args: PresetGetArgs| verb_preset_get(get.as_ref(), args)),
        )
        .expect("could not plug preset.get into the table");
    let check = Arc::clone(&library);
    table
        .insert(
            "preset.check",
            blocking_handler(move |args: EntryArgs<PresetCheckArgs>| {
                verb_preset_check(check.as_ref(), refuse_old_tag_key("preset.check", args)?)
            }),
        )
        .expect("could not plug preset.check into the table");
    let add = Arc::clone(&library);
    table
        .insert(
            "preset.add",
            blocking_handler(move |args: PresetAddArgs| verb_preset_add(add.as_ref(), args)),
        )
        .expect("could not plug preset.add into the table");
    let remove = Arc::clone(&library);
    table
        .insert(
            "preset.remove",
            blocking_handler(move |args: PresetRemoveArgs| {
                verb_preset_remove(remove.as_ref(), args)
            }),
        )
        .expect("could not plug preset.remove into the table");
    let reorder = Arc::clone(&library);
    table
        .insert(
            "preset.reorder",
            blocking_handler(move |args: PresetReorderArgs| {
                verb_preset_reorder(reorder.as_ref(), args)
            }),
        )
        .expect("could not plug preset.reorder into the table");
    let set_harness = Arc::clone(&library);
    table
        .insert(
            "preset.setHarness",
            blocking_handler(move |args: PresetSetHarnessArgs| {
                verb_preset_set_harness(set_harness.as_ref(), args)
            }),
        )
        .expect("could not plug preset.setHarness into the table");
    let save = Arc::clone(&library);
    table
        .insert(
            "preset.save",
            blocking_handler(move |args: EntryArgs<PresetSaveArgs>| {
                verb_preset_save(save.as_ref(), refuse_old_tag_key("preset.save", args)?)
            }),
        )
        .expect("could not plug preset.save into the table");
    let preview = Arc::clone(&library);
    table
        .insert(
            "preset.previewFolder",
            blocking_handler(move |args: PresetPreviewFolderArgs| {
                verb_preview_folder(preview.as_ref(), args)
            }),
        )
        .expect("could not plug preset.previewFolder into the table");
    let agent_presets = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "agent.presets",
            blocking_handler(move |args: AgentPresetsArgs| {
                verb_agent_presets(agent_presets.0.as_ref(), agent_presets.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.presets into the table");
    let roster_summary = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "agent.rosterSummary",
            blocking_handler(move |_: AgentRosterSummaryArgs| {
                verb_roster_summary(roster_summary.0.as_ref(), roster_summary.1.as_ref())
            }),
        )
        .expect("could not plug agent.rosterSummary into the table");
    let launch_blocks = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "agent.launchBlocks",
            blocking_handler(move |args: AgentLaunchBlocksArgs| {
                verb_launch_blocks(launch_blocks.0.as_ref(), launch_blocks.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.launchBlocks into the table");
    let new_agent_preset = Arc::clone(host);
    table
        .insert(
            "agent.newAgentPreset",
            blocking_handler(move |_: AgentNewAgentPresetArgs| {
                Ok::<_, CommandError>(setting_answer(&new_agent_preset.new_agent_preset()))
            }),
        )
        .expect("could not plug agent.newAgentPreset into the table");
    let set_new_agent_preset = (Arc::clone(host), Arc::clone(&library), Arc::clone(notify));
    table
        .insert(
            "agent.setNewAgentPreset",
            blocking_handler(move |args: AgentSetNewAgentPresetArgs| {
                verb_set_new_agent_preset(
                    set_new_agent_preset.0.as_ref(),
                    set_new_agent_preset.1.as_ref(),
                    set_new_agent_preset.2.as_ref(),
                    args,
                )
            }),
        )
        .expect("could not plug agent.setNewAgentPreset into the table");
    table
        .insert(
            "preset.harnessTags",
            // ADR-0441: the tag words are the harness ids the doors accept now (built-in first) — no closed list here.
            blocking_handler(move |_: PresetHarnessTagsArgs| {
                Ok(PresetHarnessTagsOk {
                    tags: door_ids(tag_ids.as_ref()),
                })
            }),
        )
        .expect("could not plug preset.harnessTags into the table");
    let attach = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "agent.attachPreset",
            blocking_handler(move |args: AgentAttachPresetArgs| {
                verb_attach_preset(attach.0.as_ref(), attach.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.attachPreset into the table");
    let detach = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "agent.detachPreset",
            blocking_handler(move |args: AgentDetachPresetArgs| {
                verb_detach_preset(detach.0.as_ref(), detach.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.detachPreset into the table");
    let reorder_presets = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "agent.reorderPresets",
            blocking_handler(move |args: AgentReorderPresetsArgs| {
                verb_reorder_presets(reorder_presets.0.as_ref(), reorder_presets.1.as_ref(), args)
            }),
        )
        .expect("could not plug agent.reorderPresets into the table");
    let move_items = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "library.move",
            blocking_handler(move |args: LibraryMoveArgs| {
                verb_move(move_items.0.as_ref(), move_items.1.as_ref(), args)
            }),
        )
        .expect("could not plug library.move into the table");
    let rename = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "library.rename",
            blocking_handler(move |args: LibraryRenameArgs| {
                verb_rename(rename.0.as_ref(), rename.1.as_ref(), args)
            }),
        )
        .expect("could not plug library.rename into the table");
    let copy = Arc::clone(&library);
    table
        .insert(
            "library.copy",
            blocking_handler(move |args: LibraryCopyArgs| verb_copy(copy.as_ref(), args)),
        )
        .expect("could not plug library.copy into the table");
    let delete = (Arc::clone(host), Arc::clone(&library));
    table
        .insert(
            "library.delete",
            blocking_handler(move |args: LibraryDeleteArgs| {
                verb_delete(delete.0.as_ref(), delete.1.as_ref(), args)
            }),
        )
        .expect("could not plug library.delete into the table");
    let list_trash = Arc::clone(&library);
    table
        .insert(
            "library.listTrash",
            blocking_handler(move |_: LibraryListTrashArgs| verb_list_trash(list_trash.as_ref())),
        )
        .expect("could not plug library.listTrash into the table");
    let restore = Arc::clone(&library);
    table
        .insert(
            "library.restore",
            blocking_handler(move |args: LibraryRestoreArgs| verb_restore(restore.as_ref(), args)),
        )
        .expect("could not plug library.restore into the table");
    let restore_default = Arc::clone(&library);
    table
        .insert(
            "library.restoreDefault",
            blocking_handler(move |args: LibraryRestoreDefaultArgs| {
                verb_restore_default(restore_default.as_ref(), args)
            }),
        )
        .expect("could not plug library.restoreDefault into the table");
    let restore_deleted = Arc::clone(&library);
    table
        .insert(
            "library.restoreDeletedDefaults",
            blocking_handler(move |args: LibraryRestoreDeletedDefaultsArgs| {
                verb_restore_deleted_defaults(restore_deleted.as_ref(), args)
            }),
        )
        .expect("could not plug library.restoreDeletedDefaults into the table");
    let empty_trash = library;
    table
        .insert(
            "library.emptyTrash",
            blocking_handler(move |args: LibraryEmptyTrashArgs| {
                verb_empty_trash(empty_trash.as_ref(), args)
            }),
        )
        .expect("could not plug library.emptyTrash into the table");
}

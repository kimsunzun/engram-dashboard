//! A scripted [`LibraryCommandHost`] — records each call with the values it was given and answers what the test
//! set (default: every call refuses `library-unavailable`, `refresh` answers an empty report).

use std::sync::{Arc, Mutex};

use serde_json::Value;

use super::*;
use crate::commands::{
    AgentOutputFormat, FileTextRow, LibraryAddMountOk, LibraryCopyOk, LibraryDeletePlanOk,
    LibraryEmptyTrashOk, LibraryFoldersOk, LibraryKind, LibraryListOk, LibraryListTrashOk,
    LibraryNewFileKind, LibraryOnConflict, LibraryRefreshOk, LibraryRelinkOk, LibraryRemoveMountOk,
    LibraryRenameMountOk, LibraryRestoreDefaultOk, LibraryRestoreDeletedDefaultsOk,
    LibraryRestoreOk, LibrarySkillMemberOk, LibrarySkillMembersOk, LibraryStatusOk, ListRow,
    ListedBundleArg, OpenTargetRow, PresetAddOk, PresetCheckOk, PresetPreviewFolderOk,
    PresetSetHarnessOk, PresetView, ProblemRow, TrashAddressRow,
};
use crate::launch::Reason;
use crate::profile::AgentProfile;
use crate::profile_edit::Attachments;
use crate::types::AgentId;

/// One recorded call: the method and its arguments, as a value a test compares.
pub(crate) type Call = (&'static str, Value);

#[derive(Default)]
pub(crate) struct FakeLibrary {
    pub(crate) calls: Mutex<Vec<Call>>,
    /// The next answer of any method — `Ok(value)` is deserialized into that method's answer type.
    pub(crate) next: Mutex<Option<Result<Value, PortRefusal>>>,
    /// The answers after `next`, in order.
    pub(crate) then: Mutex<std::collections::VecDeque<Result<Value, PortRefusal>>>,
    /// What `change_number` answers, one per call in order; empty = `None`.
    pub(crate) change_numbers: Mutex<std::collections::VecDeque<u64>>,
}

impl FakeLibrary {
    /// A port for tables whose tests do not reach the library.
    pub(crate) fn unplugged() -> Arc<dyn LibraryCommandHost> {
        Arc::new(FakeLibrary::default())
    }

    pub(crate) fn answering(answer: Result<Value, PortRefusal>) -> Arc<Self> {
        let fake = FakeLibrary::default();
        *fake.next.lock().unwrap() = Some(answer);
        Arc::new(fake)
    }

    pub(crate) fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    fn answer<T: serde::de::DeserializeOwned>(
        &self,
        method: &'static str,
        args: Value,
    ) -> Result<T, PortRefusal> {
        self.calls.lock().unwrap().push((method, args));
        let next = self.next.lock().unwrap().take();
        let next = next.or_else(|| self.then.lock().unwrap().pop_front());
        match next {
            Some(Ok(value)) => Ok(serde_json::from_value(value).expect("scripted answer shape")),
            Some(Err(refusal)) => Err(refusal),
            None => Err(PortRefusal::Refused {
                class: PortClass::Unavailable,
                reason: Reason {
                    code: "library-unavailable".to_owned(),
                    args: serde_json::json!({ "message": "fake" }),
                    line: None,
                },
            }),
        }
    }
}

/// A judgement as JSON — [`NewAgentPresets`] holds the agent's `Attachments`, so the fake builds it from fields.
#[derive(serde::Deserialize)]
struct NewWire {
    default_preset: bool,
    presets: Vec<String>,
    skipped: Vec<crate::commands::SkippedRow>,
    #[serde(default)]
    change: Option<u64>,
}

/// A read view as JSON — [`LibraryReadView`] is not a wire type, so the fake builds it from fields.
#[derive(serde::Deserialize)]
struct ReadWire {
    row: ListRow,
    absolute: String,
    presets_direct: Vec<String>,
    presets_indirect: Vec<String>,
    agents_direct: Vec<AgentId>,
    agents_indirect: Vec<AgentId>,
    #[serde(default)]
    new_agent_preset: bool,
    excerpt: Option<String>,
    settings_fields: Vec<String>,
    #[serde(default)]
    text: Option<FileTextRow>,
    #[serde(default)]
    open: Option<OpenTargetRow>,
}

impl LibraryCommandHost for FakeLibrary {
    fn status(&self) -> Result<LibraryStatusOk, PortRefusal> {
        self.answer("status", Value::Null)
    }
    fn add_mount(
        &self,
        name: &str,
        path: &str,
        create: bool,
    ) -> Result<LibraryAddMountOk, PortRefusal> {
        self.answer(
            "add_mount",
            serde_json::json!({ "name": name, "path": path, "create": create }),
        )
    }
    fn remove_mount(&self, mount: &str) -> Result<LibraryRemoveMountOk, PortRefusal> {
        self.answer("remove_mount", serde_json::json!({ "mount": mount }))
    }
    fn relocate_mount(
        &self,
        mount: &str,
        path: &str,
        create: bool,
    ) -> Result<LibraryStatusOk, PortRefusal> {
        self.answer(
            "relocate_mount",
            serde_json::json!({ "mount": mount, "path": path, "create": create }),
        )
    }
    fn rename_mount(
        &self,
        mount: &str,
        to: &str,
        yes: bool,
        root_generation: Option<u64>,
        plan_digest: Option<&str>,
    ) -> Result<LibraryRenameMountOk, PortRefusal> {
        self.answer(
            "rename_mount",
            serde_json::json!({
                "mount": mount, "to": to, "yes": yes, "root_generation": root_generation,
                "plan_digest": plan_digest,
            }),
        )
    }
    fn change_number(&self) -> Option<u64> {
        let answer = self.change_numbers.lock().unwrap().pop_front();
        self.calls
            .lock()
            .unwrap()
            .push(("change_number", serde_json::json!(answer)));
        answer
    }
    fn folders(&self) -> Result<LibraryFoldersOk, PortRefusal> {
        self.answer("folders", Value::Null)
    }
    fn refresh(&self, folder: Option<&str>) -> Result<LibraryRefreshOk, PortRefusal> {
        self.answer("refresh", serde_json::json!({ "folder": folder }))
    }
    fn list(
        &self,
        folder: Option<&str>,
        query: Option<&str>,
        kinds: &[LibraryKind],
    ) -> Result<LibraryListOk, PortRefusal> {
        self.answer(
            "list",
            serde_json::json!({ "folder": folder, "query": query, "kinds": kinds }),
        )
    }
    fn read(&self, path: &str, text: bool) -> Result<LibraryReadView, PortRefusal> {
        let wire: ReadWire =
            self.answer("read", serde_json::json!({ "path": path, "text": text }))?;
        Ok(LibraryReadView {
            row: wire.row,
            absolute: wire.absolute,
            presets_direct: wire.presets_direct,
            presets_indirect: wire.presets_indirect,
            agents_direct: wire.agents_direct,
            agents_indirect: wire.agents_indirect,
            new_agent_preset: wire.new_agent_preset,
            excerpt: wire.excerpt,
            settings_fields: wire.settings_fields,
            text: wire.text,
            open: wire.open,
        })
    }
    fn skill_members(
        &self,
        folder: &str,
        cursor: Option<&str>,
    ) -> Result<LibrarySkillMembersOk, PortRefusal> {
        self.answer(
            "skill_members",
            serde_json::json!({ "folder": folder, "cursor": cursor }),
        )
    }
    fn skill_member(&self, folder: &str, path: &str) -> Result<LibrarySkillMemberOk, PortRefusal> {
        self.answer(
            "skill_member",
            serde_json::json!({ "folder": folder, "path": path }),
        )
    }
    fn reference_graph(
        &self,
        focus: Option<GraphFocus<'_>>,
        agents: &[AgentId],
    ) -> Result<ReferenceGraphPortView, PortRefusal> {
        let focus = match focus {
            None => Value::Null,
            Some(GraphFocus::Agent(id)) => serde_json::json!({ "agent": id.to_string() }),
            Some(GraphFocus::Item(item)) => serde_json::json!({ "item": item }),
        };
        let agents: Vec<String> = agents.iter().map(ToString::to_string).collect();
        self.answer(
            "reference_graph",
            serde_json::json!({ "focus": focus, "agents": agents }),
        )
    }
    fn new_folder(
        &self,
        parent: Option<&str>,
        name: &str,
        root_generation: Option<u64>,
    ) -> Result<String, PortRefusal> {
        self.answer(
            "new_folder",
            serde_json::json!({
                "parent": parent, "name": name, "root_generation": root_generation,
            }),
        )
    }
    fn new_file(
        &self,
        folder: Option<&str>,
        name: &str,
        kind: LibraryNewFileKind,
        root_generation: Option<u64>,
    ) -> Result<String, PortRefusal> {
        self.answer(
            "new_file",
            serde_json::json!({
                "folder": folder, "name": name, "kind": kind, "root_generation": root_generation,
            }),
        )
    }
    fn relink(
        &self,
        from: &str,
        to: &str,
        root_generation: Option<u64>,
    ) -> Result<LibraryRelinkOk, PortRefusal> {
        self.answer(
            "relink",
            serde_json::json!({ "from": from, "to": to, "root_generation": root_generation }),
        )
    }
    fn preset_get(&self, path: &str) -> Result<PresetView, PortRefusal> {
        self.answer("preset_get", serde_json::json!({ "path": path }))
    }
    fn preset_check(
        &self,
        path: &str,
        draft: &PresetDraftInput,
        candidates: Option<&PresetCandidates>,
    ) -> Result<PresetCheckOk, PortRefusal> {
        let mut args = serde_json::json!({ "path": path, "draft": draft_json(draft) });
        if let Some(candidates) = candidates {
            args["candidates"] = serde_json::json!(format!("{candidates:?}"));
        }
        self.answer("preset_check", args)
    }
    fn preset_add(
        &self,
        path: &str,
        entries: &PresetEntries,
        harness: Option<&str>,
        after: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetAddOk, PortRefusal> {
        self.answer(
            "preset_add",
            serde_json::json!({
                "path": path, "entries": entries_json(entries), "harness": harness,
                "after": after, "root_generation": root_generation,
            }),
        )
    }
    fn preset_remove(
        &self,
        path: &str,
        entries: &PresetEntries,
        root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal> {
        self.answer(
            "preset_remove",
            serde_json::json!({
                "path": path, "entries": entries_json(entries), "root_generation": root_generation,
            }),
        )
    }
    fn preset_reorder(
        &self,
        path: &str,
        section: PresetSection,
        order: &[String],
        base_rev: &str,
        root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal> {
        self.answer(
            "preset_reorder",
            serde_json::json!({
                "path": path, "section": section.word(), "order": order, "base_rev": base_rev,
                "root_generation": root_generation,
            }),
        )
    }
    fn preset_set_harness(
        &self,
        path: &str,
        items: &[String],
        harness: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetSetHarnessOk, PortRefusal> {
        self.answer(
            "preset_set_harness",
            serde_json::json!({
                "path": path, "items": items, "harness": harness,
                "root_generation": root_generation,
            }),
        )
    }
    fn preset_save(
        &self,
        path: &str,
        draft: &PresetDraftInput,
        base_rev: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<PresetView, PortRefusal> {
        self.answer(
            "preset_save",
            serde_json::json!({
                "path": path, "draft": draft_json(draft), "base_rev": base_rev,
                "root_generation": root_generation,
            }),
        )
    }
    fn preview_folder(
        &self,
        folder: &str,
        harness: Option<&str>,
        mode: Option<AgentOutputFormat>,
    ) -> Result<PresetPreviewFolderOk, PortRefusal> {
        self.answer(
            "preview_folder",
            serde_json::json!({ "folder": folder, "harness": harness, "mode": mode }),
        )
    }
    fn agent_presets(&self, agent: AgentId) -> Result<AgentPresetsPortView, PortRefusal> {
        self.answer("agent_presets", serde_json::json!({ "agent": agent }))
    }
    fn roster_summary(&self, agents: &[AgentId]) -> Result<Vec<RosterSummaryPortRow>, PortRefusal> {
        self.answer("roster_summary", serde_json::json!({ "agents": agents }))
    }
    fn launch_blocks(&self, agent: AgentId) -> Result<Vec<ProblemRow>, PortRefusal> {
        self.answer("launch_blocks", serde_json::json!({ "agent": agent }))
    }
    fn attach_preset(
        &self,
        agent: AgentId,
        presets: &[String],
        after: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<AgentAttachPortAnswer, PortRefusal> {
        self.answer(
            "attach_preset",
            serde_json::json!({
                "agent": agent, "presets": presets, "after": after,
                "root_generation": root_generation,
            }),
        )
    }
    fn detach_preset(
        &self,
        agent: AgentId,
        presets: &[String],
        yes: bool,
        root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal> {
        self.answer(
            "detach_preset",
            serde_json::json!({
                "agent": agent, "presets": presets, "yes": yes, "root_generation": root_generation,
            }),
        )
    }
    fn reorder_presets(
        &self,
        agent: AgentId,
        order: &[String],
        base_rev: &str,
        root_generation: Option<u64>,
    ) -> Result<AgentPresetsPortView, PortRefusal> {
        self.answer(
            "reorder_presets",
            serde_json::json!({
                "agent": agent, "order": order, "base_rev": base_rev,
                "root_generation": root_generation,
            }),
        )
    }
    fn judge_new_presets(
        &self,
        profile: &AgentProfile,
        presets: &[String],
        root_generation: Option<u64>,
    ) -> Result<NewAgentPresets, PortRefusal> {
        let attached: Vec<&str> = profile
            .presets
            .iter()
            .map(|attached| attached.path.as_str())
            .collect();
        let wire: NewWire = self.answer(
            "judge_new_presets",
            serde_json::json!({
                "profile": { "default_preset": profile.default_preset, "presets": attached },
                "presets": presets, "root_generation": root_generation,
            }),
        )?;
        Ok(NewAgentPresets {
            attachments: Attachments {
                default_preset: wire.default_preset,
                presets: wire
                    .presets
                    .into_iter()
                    .map(|path| crate::profile::AttachedPreset { path })
                    .collect(),
            },
            skipped: wire.skipped,
            change: wire.change,
        })
    }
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
        self.answer(
            "move_items",
            serde_json::json!({
                "paths": paths, "to_folder": to_folder, "on_conflict": on_conflict, "yes": yes,
                "detach_refs": detach_refs, "plan_digest": plan_digest,
                "root_generation": root_generation,
            }),
        )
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
        self.answer(
            "rename",
            serde_json::json!({
                "path": path, "name": name, "yes": yes, "detach_refs": detach_refs,
                "plan_digest": plan_digest, "root_generation": root_generation,
            }),
        )
    }
    fn copy_items(
        &self,
        paths: &[String],
        to_folder: &str,
        on_conflict: Option<LibraryOnConflict>,
        root_generation: Option<u64>,
    ) -> Result<LibraryCopyOk, PortRefusal> {
        self.answer(
            "copy_items",
            serde_json::json!({
                "paths": paths, "to_folder": to_folder, "on_conflict": on_conflict,
                "root_generation": root_generation,
            }),
        )
    }
    fn delete(
        &self,
        paths: &[String],
        yes: bool,
        detach_refs: bool,
        plan_digest: Option<&str>,
        root_generation: Option<u64>,
    ) -> Result<DeletePortAnswer, PortRefusal> {
        self.answer(
            "delete",
            serde_json::json!({
                "paths": paths, "yes": yes, "detach_refs": detach_refs, "plan_digest": plan_digest,
                "root_generation": root_generation,
            }),
        )
    }
    fn plan_delete(
        &self,
        paths: &[String],
        root_generation: Option<u64>,
    ) -> Result<LibraryDeletePlanOk, PortRefusal> {
        self.answer(
            "plan_delete",
            serde_json::json!({ "paths": paths, "root_generation": root_generation }),
        )
    }
    fn list_trash(&self) -> Result<LibraryListTrashOk, PortRefusal> {
        self.answer("list_trash", Value::Null)
    }
    fn restore(
        &self,
        rows: &[TrashAddressRow],
        keep_both: bool,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreOk, PortRefusal> {
        self.answer(
            "restore",
            serde_json::json!({
                "rows": rows, "keep_both": keep_both, "root_generation": root_generation,
            }),
        )
    }
    fn restore_default(
        &self,
        path: &str,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDefaultOk, PortRefusal> {
        self.answer(
            "restore_default",
            serde_json::json!({ "path": path, "root_generation": root_generation }),
        )
    }
    fn restore_deleted_defaults(
        &self,
        root_generation: Option<u64>,
    ) -> Result<LibraryRestoreDeletedDefaultsOk, PortRefusal> {
        self.answer(
            "restore_deleted_defaults",
            serde_json::json!({ "root_generation": root_generation }),
        )
    }
    fn empty_trash(
        &self,
        bundles: &[ListedBundleArg],
        rows: &[TrashAddressRow],
    ) -> Result<LibraryEmptyTrashOk, PortRefusal> {
        self.answer(
            "empty_trash",
            serde_json::json!({ "bundles": bundles, "rows": rows }),
        )
    }
}

/// A draft as the recorded call shows it.
fn draft_json(draft: &PresetDraftInput) -> Value {
    serde_json::json!({
        "presets": draft.presets, "instructions": draft.instructions, "skills": draft.skills,
        "hooks": draft.hooks, "settings": draft.settings, "folders": draft.folders,
    })
}

/// Items or folders as the recorded call shows them.
fn entries_json(entries: &PresetEntries) -> Value {
    match entries {
        PresetEntries::Items(items) => serde_json::json!({ "items": items }),
        PresetEntries::Folders(folders) => serde_json::json!({ "folders": folders }),
    }
}

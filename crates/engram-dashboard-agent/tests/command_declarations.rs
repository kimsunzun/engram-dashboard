//! Declaration golden — pins the name set and the error set so they do not silently diverge (TRD §7 「declaration derivation」).

use engram_dashboard_agent::commands::{
    AgentAttachPresetArgs, AgentCancelQueuedInputArgs, AgentDetachPresetArgs, AgentDuplicateArgs,
    AgentInterruptArgs, AgentLaunchBlocksArgs, AgentListArgs, AgentListQueuedInputsArgs,
    AgentMoveArgs, AgentNewAgentPresetArgs, AgentNewArgs, AgentNoticesShownArgs, AgentPresetsArgs,
    AgentRenameArgs, AgentReorderPresetsArgs, AgentResolveArgs, AgentRosterSummaryArgs,
    AgentSetNewAgentPresetArgs, AgentSetWorkspaceArgs, AgentSpawnArgs, HarnessListArgs,
    LibraryAddMountArgs, LibraryCopyArgs, LibraryDeleteArgs, LibraryDeletePlanArgs,
    LibraryEmptyTrashArgs, LibraryFoldersArgs, LibraryListArgs, LibraryListTrashArgs,
    LibraryMoveArgs, LibraryNewFileArgs, LibraryNewFolderArgs, LibraryReadArgs,
    LibraryReferenceGraphArgs, LibraryRefreshArgs, LibraryRelinkArgs, LibraryRelocateMountArgs,
    LibraryRemoveMountArgs, LibraryRenameArgs, LibraryRenameMountArgs, LibraryRestoreArgs,
    LibraryRestoreDefaultArgs, LibraryRestoreDeletedDefaultsArgs, LibrarySkillMemberArgs,
    LibrarySkillMembersArgs, LibraryStatusArgs, PresetAddArgs, PresetCheckArgs, PresetGetArgs,
    PresetHarnessTagsArgs, PresetPreviewFolderArgs, PresetRemoveArgs, PresetReorderArgs,
    PresetSaveArgs, PresetSetHarnessArgs, RuntimeStatusArgs, TerminalCloseArgs, TerminalListArgs,
    UsageGetArgs, UsageRefreshArgs, COMMAND_SPECS, INPUT_AFFECTING, SHELL_ONLY,
};
use engram_dashboard_command::DeadlineClass;
use engram_dashboard_command::{
    command_specs, duplicate_command_names, lint_spec, spec_item_json, spec_of, Effect, ErrorCode,
    COMMON_ERRORS,
};
use serde_json::json;

#[test]
fn declared_names_are_the_cli_verbs() {
    let mut names: Vec<&str> = COMMAND_SPECS.iter().map(|s| s.name).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        vec![
            "agent.attachPreset",
            "agent.cancelQueuedInput",
            "agent.detachPreset",
            "agent.duplicate",
            "agent.interrupt",
            "agent.launchBlocks",
            "agent.list",
            "agent.listQueuedInputs",
            "agent.move",
            "agent.new",
            "agent.newAgentPreset",
            "agent.noticesShown",
            "agent.presets",
            "agent.rename",
            "agent.reorderPresets",
            "agent.resolve",
            "agent.rosterSummary",
            "agent.setNewAgentPreset",
            "agent.setWorkspace",
            "agent.spawn",
            "harness.list",
            "library.addMount",
            "library.copy",
            "library.delete",
            "library.deletePlan",
            "library.emptyTrash",
            "library.folders",
            "library.list",
            "library.listTrash",
            "library.move",
            "library.newFile",
            "library.newFolder",
            "library.read",
            "library.referenceGraph",
            "library.refresh",
            "library.relink",
            "library.relocateMount",
            "library.removeMount",
            "library.rename",
            "library.renameMount",
            "library.restore",
            "library.restoreDefault",
            "library.restoreDeletedDefaults",
            "library.skillMember",
            "library.skillMembers",
            "library.status",
            "preset.add",
            "preset.check",
            "preset.get",
            "preset.harnessTags",
            "preset.previewFolder",
            "preset.remove",
            "preset.reorder",
            "preset.save",
            "preset.setHarness",
            "runtime.status",
            "terminal.close",
            "terminal.list",
            "usage.get",
            "usage.refresh"
        ]
    );
}

/// Queries **are carried** in the v1 list (ADR-0156 — assumption B adopted). Without them discovery stops halfway.
#[test]
fn the_read_verb_is_in_the_v1_list() {
    let list = spec_of("agent.list").expect("agent.list is in the linked declarations");
    assert_eq!(list.effect, Effect::Read);
    assert!(
        COMMAND_SPECS
            .iter()
            .filter(|s| s.effect == Effect::Write)
            .count()
            == 35 // two were added in v6 — `agent.interrupt` · `usage.refresh`; twenty-three in v9 — `library.addMount` · `removeMount` · `relocateMount` · `renameMount` · `newFolder` · `newFile` · `relink`, `preset.add` · `remove` · `reorder` · `setBackend` (since v10 `setHarness`) · `save`, `agent.attachPreset` · `detachPreset` · `reorderPresets`, `agent.setWorkspace` · `duplicate`, `library.move` · `rename` · `copy` · `delete` · `restore` · `emptyTrash`; four in v10 — `agent.setNewAgentPreset` · `agent.noticesShown`, `library.restoreDefault` · `restoreDeletedDefaults`; one in v13 — `terminal.close`
    );
}

/// The two waiting-list verbs (ADR-0231) — the query is `Read`, the cancel is `Write`, and both came into catalog 5.
#[test]
fn the_queued_input_verbs_are_declared_with_their_effect_and_generation() {
    let list = spec_of("agent.listQueuedInputs").expect("declaration");
    assert_eq!(list.effect, Effect::Read);
    assert_eq!(list.since, 5);
    let cancel = spec_of("agent.cancelQueuedInput").expect("declaration");
    assert_eq!(cancel.effect, Effect::Write);
    assert_eq!(cancel.since, 5);
    let interrupt = spec_of("agent.interrupt").expect("declaration");
    assert_eq!(interrupt.effect, Effect::Write);
    assert_eq!(interrupt.since, 6);
}

/// The two usage verbs (TRD S21 usage-limit-slot §1-6) — the query is `Read`, the forced refresh is `Write`; both in catalog 6.
/// ★`usage.refresh` being `Write` is a contract★ — delivery holds the number by that value (a resend with the same number does not launch
/// the query again).
#[test]
fn the_usage_verbs_are_declared_with_their_effect_and_generation() {
    let get = spec_of("usage.get").expect("declaration");
    assert_eq!(get.effect, Effect::Read);
    assert_eq!(get.since, 6);
    let refresh = spec_of("usage.refresh").expect("declaration");
    assert_eq!(refresh.effect, Effect::Write);
    assert_eq!(refresh.since, 6);
}

/// The runtime store's state (ADR-0469) — a `Read` that came into catalog 10, ordinary (no launch deadline), and allowed on
/// every control route.
// ADR-0469
#[test]
fn the_runtime_status_verb_is_a_read_declared_in_generation_10() {
    let status = spec_of("runtime.status").expect("declaration");
    assert_eq!(status.effect, Effect::Read);
    assert_eq!(status.since, 10);
    assert_eq!(status.deadline, DeadlineClass::Ordinary);
    assert!(!SHELL_ONLY.contains(&"runtime.status"));
    assert!(!INPUT_AFFECTING.contains(&"runtime.status"));
}

/// The query resolving several words at once (TRD S28 §6) — it is `Read` and came into catalog 8.
// ADR-0307
#[test]
fn the_resolve_verb_is_a_read_declared_in_generation_8() {
    let resolve = spec_of("agent.resolve").expect("declaration");
    assert_eq!(resolve.effect, Effect::Read);
    assert_eq!(resolve.since, 8);
}

/// The thirteen library commands (ADR-0386 · ADR-0400 decision 7 · ADR-0427) — all in catalog 9 and ordinary (no launch deadline);
/// the seven that change the library or `library.json` are `Write`. ★`library.refresh` is `Read`★: it changes only the in-memory catalog and a
/// rerun is harmless, while a `Write` would make a same-id retry answer `ALREADY_APPLIED` with no report.
#[test]
fn the_library_verbs_are_declared_in_generation_9_with_their_effect() {
    let cases = [
        ("library.status", Effect::Read),
        ("library.addMount", Effect::Write),
        ("library.removeMount", Effect::Write),
        ("library.relocateMount", Effect::Write),
        ("library.renameMount", Effect::Write),
        ("library.folders", Effect::Read),
        ("library.refresh", Effect::Read),
        ("library.list", Effect::Read),
        ("library.read", Effect::Read),
        ("library.referenceGraph", Effect::Read),
        ("library.newFolder", Effect::Write),
        ("library.newFile", Effect::Write),
        ("library.relink", Effect::Write),
    ];
    for (name, effect) in cases {
        let spec = spec_of(name).unwrap_or_else(|| panic!("{name} declaration"));
        assert_eq!(spec.effect, effect, "{name}");
        assert_eq!(spec.since, 9, "{name}");
        assert_eq!(spec.deadline, DeadlineClass::Ordinary, "{name}");
    }
}

/// ADR-0581 decision 3: the preview of a delete is a `Read` — it deletes nothing whatever it is given, a retry of it is
/// harmless — with only the delete's paths and its root generation as arguments.
#[test]
fn the_delete_preview_is_a_read_of_generation_12_that_takes_no_confirmation() {
    let spec = spec_of("library.deletePlan").expect("declaration");
    assert_eq!(spec.effect, Effect::Read);
    assert_eq!(spec.since, 12);
    assert_eq!(spec.deadline, DeadlineClass::Ordinary);
    let schema: serde_json::Value = serde_json::from_str(spec.args_schema).expect("args schema");
    let mut args: Vec<&String> = schema["properties"]
        .as_object()
        .expect("args")
        .keys()
        .collect();
    args.sort_unstable();
    assert_eq!(args, ["paths", "root_generation"]);
}

/// The seven file and trash commands (ADR-0419) — all in catalog 9; the trash view is `Read` and ordinary (its reads are
/// bounded by the read budget), the six that move, copy, delete, restore or empty are `Write` with the launch deadline
/// class (a copy across volumes or a large emptying can outlast the ordinary wait). `on_conflict` advertises its three
/// words.
#[test]
fn the_file_verbs_are_declared_in_generation_9_with_their_effect_and_deadline() {
    let cases = [
        ("library.move", Effect::Write, DeadlineClass::Launch),
        ("library.rename", Effect::Write, DeadlineClass::Launch),
        ("library.copy", Effect::Write, DeadlineClass::Launch),
        ("library.delete", Effect::Write, DeadlineClass::Launch),
        ("library.listTrash", Effect::Read, DeadlineClass::Ordinary),
        ("library.restore", Effect::Write, DeadlineClass::Launch),
        ("library.emptyTrash", Effect::Write, DeadlineClass::Launch),
    ];
    for (name, effect, deadline) in cases {
        let spec = spec_of(name).unwrap_or_else(|| panic!("{name} declaration"));
        assert_eq!(spec.effect, effect, "{name}");
        assert_eq!(spec.since, 9, "{name}");
        assert_eq!(spec.deadline, deadline, "{name}");
    }
    for name in ["library.move", "library.copy"] {
        let schema: serde_json::Value =
            serde_json::from_str(spec_of(name).expect("declaration").args_schema)
                .expect("args schema");
        assert_eq!(
            schema["properties"]["on_conflict"]["anyOf"][0]["enum"],
            json!(["Overwrite", "Skip", "KeepBoth"]),
            "{name}: {schema}"
        );
    }
}

/// The eight preset commands (ADR-0386) — catalog 9 and ordinary, except `preset.setHarness`: the name exists since
/// catalog 10 (v9's `setBackend`, renamed — ADR-0448). The five that rewrite a preset file are `Write`, the view, the
/// draft check and the folder preview are `Read`.
#[test]
fn the_preset_verbs_are_declared_in_generation_9_or_10_with_their_effect() {
    let cases = [
        ("preset.get", Effect::Read, 9),
        ("preset.check", Effect::Read, 9),
        ("preset.add", Effect::Write, 9),
        ("preset.remove", Effect::Write, 9),
        ("preset.reorder", Effect::Write, 9),
        ("preset.setHarness", Effect::Write, 10),
        ("preset.save", Effect::Write, 9),
        ("preset.previewFolder", Effect::Read, 9),
    ];
    for (name, effect, since) in cases {
        let spec = spec_of(name).unwrap_or_else(|| panic!("{name} declaration"));
        assert_eq!(spec.effect, effect, "{name}");
        assert_eq!(spec.since, since, "{name}");
        assert_eq!(spec.deadline, DeadlineClass::Ordinary, "{name}");
    }
}

/// The S25 screen-stage additions (ADR-0490 · TRD step 11a (7) · ADR-0491) — catalog 10, ordinary; only the setting's write
/// and the notice acknowledgement are `Write`.
#[test]
fn the_screen_stage_verbs_are_declared_in_generation_10_with_their_effect() {
    let cases = [
        ("agent.newAgentPreset", Effect::Read),
        ("agent.setNewAgentPreset", Effect::Write),
        ("agent.noticesShown", Effect::Write),
        ("agent.rosterSummary", Effect::Read),
        ("agent.launchBlocks", Effect::Read),
        ("preset.harnessTags", Effect::Read),
    ];
    for (name, effect) in cases {
        let spec = spec_of(name).unwrap_or_else(|| panic!("{name} declaration"));
        assert_eq!(spec.effect, effect, "{name}");
        assert_eq!(spec.since, 10, "{name}");
        assert_eq!(spec.deadline, DeadlineClass::Ordinary, "{name}");
    }
}

/// The four agent-preset commands (ADR-0386) — all in catalog 9 and ordinary; the view is `Read`, the three edits
/// `Write`.
#[test]
fn the_agent_preset_verbs_are_declared_in_generation_9_with_their_effect() {
    let cases = [
        ("agent.presets", Effect::Read),
        ("agent.attachPreset", Effect::Write),
        ("agent.detachPreset", Effect::Write),
        ("agent.reorderPresets", Effect::Write),
        ("agent.setWorkspace", Effect::Write),
        ("agent.duplicate", Effect::Write),
    ];
    for (name, effect) in cases {
        let spec = spec_of(name).unwrap_or_else(|| panic!("{name} declaration"));
        assert_eq!(spec.effect, effect, "{name}");
        assert_eq!(spec.since, 9, "{name}");
        assert_eq!(spec.deadline, DeadlineClass::Ordinary, "{name}");
    }
}

/// `preset.reorder`'s `section` is a plain string — the handler checks the word (ADR-0400 decision 22) — so the
/// command's summary lists the six lowercase words; `preset.previewFolder` advertises the two modes.
#[test]
fn the_preset_section_words_are_documented_and_the_preview_mode_is_a_closed_vocabulary() {
    let schema = |name: &str| -> serde_json::Value {
        serde_json::from_str(spec_of(name).expect("declaration").args_schema).expect("args schema")
    };
    let section = &schema("preset.reorder")["properties"]["section"];
    assert_eq!(section["type"], json!("string"), "{section}");
    assert!(section.get("enum").is_none(), "{section}");
    let summary = spec_of("preset.reorder").expect("declaration").summary;
    for word in [
        "presets",
        "instructions",
        "skills",
        "hooks",
        "settings",
        "folders",
    ] {
        assert!(
            summary.contains(&format!("`{word}`")),
            "{word} missing from: {summary}"
        );
    }
    assert_eq!(
        schema("preset.previewFolder")["properties"]["mode"]["anyOf"][0]["enum"],
        json!(["Terminal", "StreamJson", "Chat"])
    );
}

/// The library list filter advertises the closed kind vocabulary — `SkillFile` is its own word beside `Skill`, and
/// `HookFile` beside `Hook` (ADR-0420).
#[test]
fn the_library_list_advertises_the_seven_kinds() {
    let schema: serde_json::Value =
        serde_json::from_str(spec_of("library.list").expect("declaration").args_schema)
            .expect("args schema");
    let kinds = &schema["properties"]["kinds"]["anyOf"][0]["items"]["enum"];
    assert_eq!(
        kinds,
        &json!([
            "Instruction",
            "Skill",
            "SkillFile",
            "Hook",
            "HookFile",
            "Settings",
            "Preset"
        ]),
        "{schema}"
    );
}

/// The generation is 13 now — `terminal.list` and `terminal.close` were added and `agent.newProgram`, of generation 10, removed (ADR-0603). In 12 `library.deletePlan` was added (ADR-0581). In 11 the mode arguments also take `Chat` (T-290). In 10: the built-in mount's name in the summaries (ADR-0489), `library.newFile`'s `Hook`,
/// `library.status`'s `writable` and the detail reads (ADR-0492); in the same generation the `harness`
/// fields carry harness ids, `agent.spawn` gained `harness` · `mode`, `agent.newProgram` was added and the
/// `harness.list` row grew (ADR-0441), and `runtime.status` joined (ADR-0469). It is bumped by hand when a declaration
/// changes, so the value is pinned here.
#[test]
fn the_catalog_generation_is_13() {
    assert_eq!(engram_dashboard_agent::commands::CATALOG_VERSION, 13);
}

/// A close waits for the program to end, which can outlast the ordinary seat; it names the terminal by its id only.
// ADR-0603
#[test]
fn the_terminal_verbs_are_declared_in_generation_13_with_their_effect_and_deadline() {
    for (name, effect, deadline, args) in [
        (
            "terminal.list",
            Effect::Read,
            DeadlineClass::Ordinary,
            vec![],
        ),
        (
            "terminal.close",
            Effect::Write,
            DeadlineClass::Launch,
            vec!["terminal"],
        ),
    ] {
        let spec = spec_of(name).unwrap_or_else(|| panic!("{name} declaration"));
        assert_eq!(
            (spec.effect, spec.since, spec.deadline),
            (effect, 13, deadline),
            "{name}"
        );
        let schema: serde_json::Value =
            serde_json::from_str(spec.args_schema).expect("args schema");
        let given: Vec<&String> = schema["properties"].as_object().unwrap().keys().collect();
        assert_eq!(given, args, "{name}");
        assert!(!SHELL_ONLY.contains(&name) && !INPUT_AFFECTING.contains(&name));
    }
}

/// The detail reads (ADR-0492) — the skill listing and its preview came into catalog 10, `Read` and ordinary; `library.read`
/// keeps its generation and gains the optional `text`.
#[test]
fn the_detail_reads_are_declared_in_generation_10() {
    for name in ["library.skillMembers", "library.skillMember"] {
        let spec = spec_of(name).unwrap_or_else(|| panic!("{name} declaration"));
        assert_eq!(spec.effect, Effect::Read, "{name}");
        assert_eq!(spec.since, 10, "{name}");
        assert_eq!(spec.deadline, DeadlineClass::Ordinary, "{name}");
    }
    let read = spec_of("library.read").expect("declaration");
    assert_eq!(read.since, 9, "library.read keeps its generation");
    let schema: serde_json::Value = serde_json::from_str(read.args_schema).expect("args schema");
    assert!(
        schema["properties"]["text"].is_object()
            && !schema["required"]
                .as_array()
                .is_some_and(|required| required.contains(&json!("text"))),
        "{schema}"
    );
}

/// A file size crosses the wire as a JSON number, which the webview's `JSON.parse` reads as a `number`: the schema
/// says integer up to `Number.MAX_SAFE_INTEGER` (what a JSON number holds exactly) and the TS binding `number`, not
/// ts-rs's default `bigint` (ADR-0492).
#[test]
fn the_detail_read_sizes_are_json_numbers_in_the_schema_and_the_bindings() {
    use engram_dashboard_agent::commands::{FileTextRow, SkillMemberRow};
    use ts_rs::TS;

    assert!(
        FileTextRow::decl().contains("size: number,"),
        "{}",
        FileTextRow::decl()
    );
    assert!(
        SkillMemberRow::decl().contains("size?: number | null,"),
        "{}",
        SkillMemberRow::decl()
    );
    let ok: serde_json::Value = serde_json::from_str(
        spec_of("library.skillMembers")
            .expect("declaration")
            .ok_schema,
    )
    .expect("ok schema");
    let size = &ok["properties"]["rows"]["items"]["properties"]["size"]["anyOf"];
    assert_eq!(
        size,
        &json!([{ "type": "integer", "minimum": 0, "maximum": 9007199254740991_u64 }, { "type": "null" }]),
        "{ok}"
    );
    let ok: serde_json::Value = serde_json::from_str(
        spec_of("library.skillMember")
            .expect("declaration")
            .ok_schema,
    )
    .expect("ok schema");
    assert_eq!(
        ok["properties"]["text"]["properties"]["size"],
        json!({ "type": "integer", "minimum": 0, "maximum": 9007199254740991_u64 }),
        "{ok}"
    );
    assert!(
        ok["properties"]["text"]["required"]
            .as_array()
            .is_some_and(|required| required.contains(&json!("size"))),
        "{ok}"
    );
}

/// `library.newFile` advertises the four file kinds — `Hook` makes a hook's `hooks.json` (ADR-0420).
#[test]
fn library_new_file_advertises_the_four_kinds() {
    let schema: serde_json::Value =
        serde_json::from_str(spec_of("library.newFile").expect("declaration").args_schema)
            .expect("args schema");
    assert_eq!(
        schema["properties"]["kind"]["enum"],
        json!(["Markdown", "Settings", "Preset", "Hook"]),
        "{schema}"
    );
}

/// ★The input-moving command list holds only this crate's `Write` declarations★ — a missing name or a query slipping in would make the
/// common entry's lease check block the wrong command or miss one it should block.
#[test]
fn every_input_affecting_name_is_a_declared_write_verb() {
    assert!(!INPUT_AFFECTING.is_empty());
    for name in INPUT_AFFECTING {
        let spec = COMMAND_SPECS
            .iter()
            .find(|s| s.name == *name)
            .unwrap_or_else(|| panic!("{name} must be a declaration of this block"));
        assert_eq!(spec.effect, Effect::Write, "{name}");
    }
    assert!(INPUT_AFFECTING.contains(&"agent.cancelQueuedInput"));
    assert!(INPUT_AFFECTING.contains(&"agent.interrupt"));
    assert!(!INPUT_AFFECTING.contains(&"agent.listQueuedInputs"));
}

/// ★The shell-only list holds only this crate's `Write` declarations outside the `agent` family★ (ADR-0419) — a name the
/// table does not declare would leave the gate guarding nothing, and an `agent.<verb>` name would be the one name
/// `/control/agent` can also build.
#[test]
fn every_shell_only_name_is_a_declared_write_verb_outside_the_agent_family() {
    assert_eq!(SHELL_ONLY, ["library.emptyTrash"]);
    for name in SHELL_ONLY {
        let spec = COMMAND_SPECS
            .iter()
            .find(|s| s.name == *name)
            .unwrap_or_else(|| panic!("{name} must be a declaration of this block"));
        assert_eq!(spec.effect, Effect::Write, "{name}");
        assert!(!name.starts_with("agent."), "{name}");
    }
}

#[test]
fn error_sets_are_golden() {
    let declared = |name: &str| {
        spec_of(name)
            .unwrap_or_else(|| panic!("{name} declaration"))
            .errors
            .to_vec()
    };
    assert_eq!(declared("agent.list"), vec![]);
    // If even one word misses, that word's code — absent = NOT_FOUND · same name = CONFLICT (`resolve_in`).
    assert_eq!(
        declared("agent.resolve"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    assert_eq!(
        declared("agent.spawn"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    // No field points at a target, so there is no absent target — the create verb does not advertise NOT_FOUND.
    assert_eq!(declared("agent.new"), vec![ErrorCode::Conflict]);
    assert_eq!(
        declared("agent.rename"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    assert_eq!(
        declared("agent.move"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    // If the pointing misses NOT_FOUND · two of the same name CONFLICT (`resolve_in`) — the two verbs also resolve `target`.
    assert_eq!(
        declared("agent.listQueuedInputs"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    assert_eq!(
        declared("agent.cancelQueuedInput"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    assert_eq!(
        declared("agent.interrupt"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    // A harness without a field = NOT_FOUND (the same code as wire ⟳).
    assert_eq!(declared("usage.get"), vec![ErrorCode::NotFound]);
    assert_eq!(declared("usage.refresh"), vec![ErrorCode::NotFound]);
    // ADR-0439: a listing has no target to miss and nothing to conflict with.
    assert_eq!(declared("harness.list"), Vec::<ErrorCode>::new());
    // ADR-0469: the runtime's state has no target to miss and nothing to conflict with.
    assert_eq!(declared("runtime.status"), Vec::<ErrorCode>::new());
    // ADR-0603: no such terminal · the daemon stops.
    assert_eq!(declared("terminal.list"), Vec::<ErrorCode>::new());
    assert_eq!(
        declared("terminal.close"),
        vec![ErrorCode::NotFound, ErrorCode::Conflict]
    );
    // ADR-0379: `Unavailable` and `Conflict` refusals are CONFLICT; `library.status` refuses only from a daemon with
    //   no library; a refresh never refuses (a bad spelling is INVALID_ARGUMENT, from the table's set).
    for name in [
        "library.status",
        "library.addMount",
        "library.folders",
        "library.list",
    ] {
        assert_eq!(declared(name), vec![ErrorCode::Conflict], "{name}");
    }
    // ADR-0400 decision 7: removing, relocating or renaming a mount that is not registered is NOT_FOUND
    //   `mount-not-found`.
    for name in [
        "library.removeMount",
        "library.relocateMount",
        "library.renameMount",
    ] {
        assert_eq!(
            declared(name),
            vec![ErrorCode::NotFound, ErrorCode::Conflict],
            "{name}"
        );
    }
    assert_eq!(declared("library.refresh"), vec![]);
    // A preset view or edit answers NOT_FOUND for a missing preset file; the draft check and the folder preview never
    //   do (CONFLICT `library-unavailable` only — the preview only from a daemon that runs no library).
    for name in [
        "preset.get",
        "preset.add",
        "preset.remove",
        "preset.reorder",
        "preset.setHarness",
        "preset.save",
    ] {
        assert_eq!(
            declared(name),
            vec![ErrorCode::NotFound, ErrorCode::Conflict],
            "{name}"
        );
    }
    for name in ["preset.check", "preset.previewFolder"] {
        assert_eq!(declared(name), vec![ErrorCode::Conflict], "{name}");
    }
    // ADR-0419: a file command answers per item — a missing item is its row, not the call's NOT_FOUND; the whole call
    //   refuses CONFLICT (no library, a stale root generation, an unconfirmed plan, the built-in mount); the trash view
    //   only from a daemon that runs no library.
    for name in [
        "library.move",
        "library.rename",
        "library.copy",
        "library.delete",
        "library.deletePlan",
        "library.listTrash",
        "library.restore",
    ] {
        assert_eq!(declared(name), vec![ErrorCode::Conflict], "{name}");
    }
    // ADR-0419: emptying refuses only `nothing-to-empty` itself (INVALID_ARGUMENT, from the table's set); CONFLICT from a
    //   daemon that runs no library, UNSUPPORTED `shell-only` from the daemon's gate off the socket.
    assert_eq!(
        declared("library.emptyTrash"),
        vec![ErrorCode::Conflict, ErrorCode::Unsupported]
    );
    // The agent-preset commands resolve `target` (absent = NOT_FOUND · same name = CONFLICT); their refusals are
    //   NOT_FOUND (the agent deleted meanwhile) and CONFLICT.
    for name in [
        "library.read",
        // ADR-0492: no such skill folder or file · a mount that cannot be read, a target outside its mount.
        "library.skillMembers",
        "library.skillMember",
        // ADR-0427: no such agent or item, the agent gone · the agent name taken twice, an ambiguous bare name.
        "library.referenceGraph",
        "library.newFolder",
        "library.newFile",
        "library.relink",
        "agent.presets",
        "agent.attachPreset",
        "agent.detachPreset",
        "agent.reorderPresets",
        // ADR-0386: the agent not found or deleted meanwhile; `workspace-locked`, the roster ceiling.
        "agent.setWorkspace",
        "agent.duplicate",
        // ADR-0490: a preset not in the library · a store refusal, `library-unavailable`.
        "agent.setNewAgentPreset",
        // ADR-0361: the agent not found · the target name taken twice, no library.
        "agent.launchBlocks",
    ] {
        assert_eq!(
            declared(name),
            vec![ErrorCode::NotFound, ErrorCode::Conflict],
            "{name}"
        );
    }
}

/// ★The advertised set must be everything that can actually happen★ — argument rejection and internal failure happen in any command.
#[test]
fn every_command_advertises_the_errors_the_table_can_produce() {
    for spec in COMMAND_SPECS {
        let advertised = spec.advertised_errors();
        for common in COMMON_ERRORS {
            assert!(
                advertised.contains(common),
                "{}: {common} is not in the advertisement",
                spec.name
            );
        }
    }
}

#[test]
fn no_command_name_is_declared_twice_in_this_binary() {
    assert!(
        duplicate_command_names().is_empty(),
        "duplicate declaration: {:?}",
        duplicate_command_names()
    );
}

#[test]
fn every_declaration_passes_the_schema_lint() {
    for spec in COMMAND_SPECS {
        lint_spec(spec).expect("declaration lint");
    }
}

/// ★Only fields the schema advertised as 「may be absent」 must actually be omittable★ (ADR-0156 — the advertisement is the usage).
///
/// Comparing advertisement lists with each other makes **both wrong together if the advertisement is wrong** — so real deserialization is
/// set beside it, and fields are removed one at a time to see 「whether it fails only when a required field is missing」.
#[test]
fn required_matches_what_deserialization_actually_demands() {
    fn parses<T: serde::de::DeserializeOwned>(args: serde_json::Value) -> bool {
        serde_json::from_value::<T>(args).is_ok()
    }

    let cases: &[(&str, fn(serde_json::Value) -> bool, serde_json::Value)] = &[
        ("agent.list", parses::<AgentListArgs>, json!({})),
        (
            "agent.resolve",
            parses::<AgentResolveArgs>,
            json!({ "targets": ["alpha"] }),
        ),
        (
            "agent.spawn",
            parses::<AgentSpawnArgs>,
            json!({ "target": "alpha", "cwd": "C:/work/x", "name": "beta", "presets": ["p.yaml"] }),
        ),
        (
            "agent.new",
            parses::<AgentNewArgs>,
            json!({
                "cwd": "C:/work/x",
                "name": "beta",
                "mode": "StreamJson",
                "harness": "Claude",
                "presets": ["p.yaml"],
                "root_generation": 3,
            }),
        ),
        (
            "agent.rename",
            parses::<AgentRenameArgs>,
            json!({ "target": "alpha", "name": "beta" }),
        ),
        (
            "agent.move",
            parses::<AgentMoveArgs>,
            json!({ "target": "alpha", "parent": null }),
        ),
        (
            "agent.setWorkspace",
            parses::<AgentSetWorkspaceArgs>,
            json!({ "target": "alpha", "cwd": "C:/work/y" }),
        ),
        (
            "agent.duplicate",
            parses::<AgentDuplicateArgs>,
            json!({ "target": "alpha" }),
        ),
        (
            "agent.listQueuedInputs",
            parses::<AgentListQueuedInputsArgs>,
            json!({ "target": "alpha" }),
        ),
        (
            "agent.cancelQueuedInput",
            parses::<AgentCancelQueuedInputArgs>,
            json!({ "target": "alpha", "input_id": "q1" }),
        ),
        (
            "agent.interrupt",
            parses::<AgentInterruptArgs>,
            json!({ "target": "alpha" }),
        ),
        (
            "usage.get",
            parses::<UsageGetArgs>,
            json!({ "harness": "Claude" }),
        ),
        (
            "usage.refresh",
            parses::<UsageRefreshArgs>,
            json!({ "harness": "Codex" }),
        ),
        (
            "harness.list",
            parses::<HarnessListArgs>,
            json!({ "icons": true }),
        ),
        ("runtime.status", parses::<RuntimeStatusArgs>, json!({})),
        ("terminal.list", parses::<TerminalListArgs>, json!({})),
        (
            "terminal.close",
            parses::<TerminalCloseArgs>,
            json!({ "terminal": "id" }),
        ),
        ("library.status", parses::<LibraryStatusArgs>, json!({})),
        (
            "library.addMount",
            parses::<LibraryAddMountArgs>,
            json!({ "name": "team", "path": "C:/lib", "create": true }),
        ),
        (
            "library.removeMount",
            parses::<LibraryRemoveMountArgs>,
            json!({ "mount": "team" }),
        ),
        (
            "library.relocateMount",
            parses::<LibraryRelocateMountArgs>,
            json!({ "mount": "team", "path": "C:/lib", "create": true }),
        ),
        (
            "library.renameMount",
            parses::<LibraryRenameMountArgs>,
            json!({ "mount": "team", "to": "shared", "yes": true, "root_generation": 7 }),
        ),
        ("library.folders", parses::<LibraryFoldersArgs>, json!({})),
        (
            "library.refresh",
            parses::<LibraryRefreshArgs>,
            json!({ "folder": "rules" }),
        ),
        (
            "library.list",
            parses::<LibraryListArgs>,
            json!({ "folder": "rules", "query": "x", "kinds": ["Preset"] }),
        ),
        (
            "library.read",
            parses::<LibraryReadArgs>,
            json!({ "path": "rules/a.md", "text": true }),
        ),
        (
            "library.skillMembers",
            parses::<LibrarySkillMembersArgs>,
            json!({ "folder": "team/skills/review", "cursor": "a.md" }),
        ),
        (
            "library.skillMember",
            parses::<LibrarySkillMemberArgs>,
            json!({ "folder": "team/skills/review", "path": "team/skills/review/a.md" }),
        ),
        (
            "library.referenceGraph",
            parses::<LibraryReferenceGraphArgs>,
            json!({ "target": "alpha", "item": "rules/a.md" }),
        ),
        (
            "library.newFolder",
            parses::<LibraryNewFolderArgs>,
            json!({ "parent": "rules", "name": "team", "root_generation": 3 }),
        ),
        (
            "library.newFile",
            parses::<LibraryNewFileArgs>,
            json!({ "folder": "rules", "name": "a", "kind": "Markdown", "root_generation": 3 }),
        ),
        (
            "library.relink",
            parses::<LibraryRelinkArgs>,
            json!({ "from": "a.md", "to": "b/a.md", "root_generation": 3 }),
        ),
        (
            "preset.get",
            parses::<PresetGetArgs>,
            json!({ "path": "p.yaml" }),
        ),
        (
            "preset.check",
            parses::<PresetCheckArgs>,
            json!({
                "path": "p.yaml", "presets": [], "instructions": [{ "path": "a.md", "harness": "codex" }],
                "skills": [], "settings": [], "folders": ["C:/f"],
            }),
        ),
        // ADR-0524 d5
        (
            "preset.check",
            parses::<PresetCheckArgs>,
            json!({ "path": "p.yaml", "candidates": { "section": "presets" } }),
        ),
        (
            "preset.check",
            parses::<PresetCheckArgs>,
            json!({ "path": "p.yaml", "candidates": { "paths": ["a/P.yaml"] } }),
        ),
        (
            "preset.add",
            parses::<PresetAddArgs>,
            json!({
                "path": "p.yaml", "items": ["a.md"], "harness": "codex", "folders": ["C:/f"],
                "after": "b.md", "root_generation": 3,
            }),
        ),
        (
            "preset.remove",
            parses::<PresetRemoveArgs>,
            json!({ "path": "p.yaml", "items": ["a.md"], "folders": ["C:/f"], "root_generation": 3 }),
        ),
        (
            "preset.reorder",
            parses::<PresetReorderArgs>,
            json!({
                "path": "p.yaml", "section": "skills", "order": ["a", "b"], "base_rev": "r",
                "root_generation": 3,
            }),
        ),
        (
            "preset.setHarness",
            parses::<PresetSetHarnessArgs>,
            json!({ "path": "p.yaml", "items": ["a.md"], "harness": "codex", "root_generation": 3 }),
        ),
        (
            "preset.save",
            parses::<PresetSaveArgs>,
            json!({
                "path": "p.yaml", "presets": [], "instructions": [], "skills": [], "settings": [],
                "folders": [], "base_rev": "r", "root_generation": 3,
            }),
        ),
        (
            "preset.previewFolder",
            parses::<PresetPreviewFolderArgs>,
            json!({ "folder": "C:/f", "harness": "codex", "mode": "Terminal" }),
        ),
        (
            "library.move",
            parses::<LibraryMoveArgs>,
            json!({
                "paths": ["a.md"], "to_folder": "rules", "on_conflict": "KeepBoth", "yes": true,
                "detach_refs": true, "plan_digest": "d", "root_generation": 3,
            }),
        ),
        (
            "library.rename",
            parses::<LibraryRenameArgs>,
            json!({
                "path": "a.md", "name": "b.md", "yes": true, "detach_refs": true, "plan_digest": "d",
                "root_generation": 3,
            }),
        ),
        (
            "library.copy",
            parses::<LibraryCopyArgs>,
            json!({ "paths": ["a.md"], "to_folder": "rules", "on_conflict": "Skip", "root_generation": 3 }),
        ),
        (
            "library.delete",
            parses::<LibraryDeleteArgs>,
            json!({
                "paths": ["a.md"], "yes": true, "detach_refs": true, "plan_digest": "d",
                "root_generation": 3,
            }),
        ),
        (
            "library.deletePlan",
            parses::<LibraryDeletePlanArgs>,
            json!({ "paths": ["a.md"], "root_generation": 3 }),
        ),
        (
            "library.listTrash",
            parses::<LibraryListTrashArgs>,
            json!({}),
        ),
        (
            "library.restore",
            parses::<LibraryRestoreArgs>,
            json!({
                "rows": [{ "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "a.md" }],
                "keep_both": true, "root_generation": 3,
            }),
        ),
        (
            "library.restoreDefault",
            parses::<LibraryRestoreDefaultArgs>,
            json!({ "path": "built-in/presets/default.yaml", "root_generation": 3 }),
        ),
        (
            "library.restoreDeletedDefaults",
            parses::<LibraryRestoreDeletedDefaultsArgs>,
            json!({ "root_generation": 3 }),
        ),
        (
            "library.emptyTrash",
            parses::<LibraryEmptyTrashArgs>,
            json!({
                "bundles": [{ "mount": "library", "bundle": "20261123T081500Z-abc123", "rows": ["a.md"] }],
                "rows": [{ "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "b.md" }],
            }),
        ),
        (
            "agent.presets",
            parses::<AgentPresetsArgs>,
            json!({ "target": "alpha" }),
        ),
        (
            "agent.attachPreset",
            parses::<AgentAttachPresetArgs>,
            json!({ "target": "alpha", "presets": ["p.yaml"], "after": "q.yaml", "root_generation": 3 }),
        ),
        (
            "agent.detachPreset",
            parses::<AgentDetachPresetArgs>,
            json!({ "target": "alpha", "presets": ["p.yaml"], "yes": true, "root_generation": 3 }),
        ),
        (
            "agent.reorderPresets",
            parses::<AgentReorderPresetsArgs>,
            json!({ "target": "alpha", "order": ["p.yaml"], "base_rev": "r", "root_generation": 3 }),
        ),
        (
            "agent.newAgentPreset",
            parses::<AgentNewAgentPresetArgs>,
            json!({}),
        ),
        (
            "agent.setNewAgentPreset",
            parses::<AgentSetNewAgentPresetArgs>,
            json!({ "preset": "p.yaml" }),
        ),
        (
            "agent.noticesShown",
            parses::<AgentNoticesShownArgs>,
            json!({ "target": "alpha", "token": "t-1" }),
        ),
        (
            "agent.rosterSummary",
            parses::<AgentRosterSummaryArgs>,
            json!({}),
        ),
        (
            "agent.launchBlocks",
            parses::<AgentLaunchBlocksArgs>,
            json!({ "target": "alpha" }),
        ),
        (
            "preset.harnessTags",
            parses::<PresetHarnessTagsArgs>,
            json!({}),
        ),
    ];

    for (name, parse, full) in cases {
        let schema: serde_json::Value =
            serde_json::from_str(spec_of(name).expect("declaration").args_schema)
                .expect("args schema");
        let required: Vec<&str> = schema["required"]
            .as_array()
            .expect("required array")
            .iter()
            .map(|v| v.as_str().expect("string"))
            .collect();
        let fields: Vec<String> = schema["properties"]
            .as_object()
            .expect("properties object")
            .keys()
            .cloned()
            .collect();

        assert!(parse(full.clone()), "{name}: the full set deserializes");

        for field in fields {
            let mut without = full.as_object().expect("object").clone();
            without.remove(&field);
            let parsed = parse(serde_json::Value::Object(without));
            assert_eq!(
                parsed,
                !required.contains(&field.as_str()),
                "{name}: removing `{field}` splits the advertisement (required={required:?}) from deserialization"
            );
        }
    }
}

/// ★**The advertisement** carries the way to register without a dialog★ (ADR-0156 — the advertisement is the usage).
///
/// The caller is the LLM and sees only this schema: it must carry that the working folder (`cwd`) and the harness are required and
/// that the two fields are **closed vocabularies**, for it to choose its own arguments.
/// ★`harness` is required (2026-09-08)★ — the silent claude default was removed, and `required` must carry that so the caller knows
///   before calling.
#[test]
fn the_create_verb_advertises_its_required_fields_and_closed_vocabularies() {
    let schema: serde_json::Value =
        serde_json::from_str(spec_of("agent.new").expect("declaration").args_schema)
            .expect("args schema");
    let properties = schema["properties"].as_object().expect("properties object");

    let mut fields: Vec<&str> = properties.keys().map(String::as_str).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        vec![
            "cwd",
            "harness",
            "mode",
            "name",
            "presets",
            "root_generation"
        ],
        "advertised fields: {schema}"
    );
    let required: Vec<&str> = schema["required"]
        .as_array()
        .expect("required array")
        .iter()
        .map(|value| value.as_str().expect("string"))
        .collect();
    assert_eq!(
        required,
        vec!["cwd", "harness"],
        "the required fields are `cwd` · `harness`: {schema}"
    );

    // A closed vocabulary is carried as **a value list** — a bare name would not let the caller choose what to put.
    // ★Both shapes are read★ — required = `{"enum":[…]}`, omittable = `{"anyOf":[{"enum":[…]},…]}`.
    let vocabulary = |field: &str| -> Vec<String> {
        let property = &properties[field];
        let branches = match property.get("anyOf") {
            Some(any_of) => any_of.as_array().expect("anyOf is an array").clone(),
            None => vec![property.clone()],
        };
        branches
            .iter()
            .filter_map(|branch| branch.get("enum"))
            .flat_map(|values| values.as_array().expect("enum array").clone())
            .map(|value| value.as_str().expect("string").to_string())
            .collect()
    };
    assert_eq!(vocabulary("mode"), vec!["Terminal", "StreamJson", "Chat"]);
    // ADR-0441: `harness` is a harness id — an open string the registry checks (an unknown id is refused naming the ids that
    //   work), so the schema advertises no closed list that could fall behind the registry.
    assert!(vocabulary("harness").is_empty(), "{schema}");
    assert_eq!(properties["harness"]["type"], "string", "{schema}");
}

/// ★`null` means 「detach to root」 and absence is a rejection★ — only with these three split does a single typo field not silently run as a
/// hierarchy release (the alphabet table of TRD §2-2).
#[test]
fn an_absent_option_option_field_is_refused_while_null_is_a_value() {
    let detach: AgentMoveArgs =
        serde_json::from_value(json!({ "target": "alpha", "parent": null }))
            .expect("null is a value");
    assert_eq!(detach.parent, Some(None));

    let reparent: AgentMoveArgs =
        serde_json::from_value(json!({ "target": "alpha", "parent": "beta" })).expect("value");
    assert_eq!(reparent.parent, Some(Some("beta".to_string())));

    let absent = serde_json::from_value::<AgentMoveArgs>(json!({ "target": "alpha" }))
        .expect_err("absence is rejected by deserialization");
    assert!(absent.to_string().contains("parent"), "{absent}");
}

/// Whether the linker collection scans **declarations of other crates too** — only the agent's declarations are linked into this test binary.
#[test]
fn linker_collection_sees_the_declaring_crate() {
    let mut collected: Vec<&str> = command_specs().map(|s| s.name).collect();
    collected.sort_unstable();
    let mut declared: Vec<&str> = COMMAND_SPECS.iter().map(|s| s.name).collect();
    declared.sort_unstable();
    assert_eq!(collected, declared);
}

/// The elements of the derived file and the `help` of the registration packet come from **the same one source** (ADR-0156).
#[test]
fn every_schema_item_is_valid_json_with_the_agreed_keys() {
    for spec in COMMAND_SPECS {
        let item: serde_json::Value =
            serde_json::from_str(&spec_item_json(spec)).expect("an item is one JSON");
        for key in ["name", "effect", "since", "summary", "args", "ok", "errors"] {
            assert!(
                item.get(key).is_some(),
                "{}: the {key} field is missing",
                spec.name
            );
        }
        assert!(
            !item["summary"].as_str().unwrap_or_default().is_empty(),
            "{}: summary is empty",
            spec.name
        );
    }
}

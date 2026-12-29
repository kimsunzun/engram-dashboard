use std::sync::Arc;

use engram_dashboard_command::testing::block_on;
use engram_dashboard_command::{CommandError, CommandTable, ErrorCode, RetryMode};
use serde_json::{json, Map, Value};

use super::fake::FakeLibrary;
use super::refusals::refusal_message;
use super::*;
use crate::commands::{
    store_error_reason, AgentCommandHost, AgentRosterRow, RelinkStopRow, RosterChanged,
    StartedAgent, COMMAND_SPECS,
};
use crate::harness_lookup::{door_ids, HarnessLookup};
use crate::launch::{put_reason, BlockReason, Reason};
use crate::manager::{
    Activated, LaunchOrigin, NotStarted, NoticeDelivery, RenameOutcome, WorkspaceRefusal,
    WorkspaceSet,
};
use crate::persistence::PROFILES_FILE;
use crate::profile::{AgentProfile, NewAgentPreset, Refusal, SpawnMode, StoreError, StoreStatus};
use crate::queued_input::QueuedListing;
use crate::types::{AgentId, CancelError, CancelOutcome, PtyError};

/// A host that answers only the roster — the one thing a library handler reads from the manager.
struct Roster(Vec<(AgentId, &'static str)>);

impl AgentCommandHost for Roster {
    fn roster(&self) -> Vec<AgentRosterRow> {
        self.0
            .iter()
            .map(|(id, name)| AgentRosterRow {
                id: *id,
                canonical_name: (*name).to_owned(),
                cwd: "C:/work".to_owned(),
                parent: None,
                live: None,
                failed: None,
            })
            .collect()
    }
    fn store_status(&self) -> StoreStatus {
        unreachable!("not a library call")
    }
    fn new_agent_preset(&self) -> NewAgentPreset {
        unreachable!("not a library call")
    }
    fn default_preset_present(&self) -> bool {
        unreachable!("not a library call")
    }
    fn set_new_agent_preset(
        &self,
        _: NewAgentPreset,
        _: &dyn Fn() -> bool,
    ) -> Result<Option<bool>, StoreError> {
        unreachable!("not a library call")
    }
    fn agent_snapshot(&self, _: AgentId) -> Option<AgentProfile> {
        unreachable!("not a library call")
    }
    fn create_agent(&self, _: AgentProfile) -> Result<AgentProfile, PtyError> {
        unreachable!("not a library call")
    }
    fn create_agent_if(
        &self,
        _: AgentProfile,
        _: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Option<AgentProfile>, PtyError> {
        unreachable!("not a library call")
    }
    fn activate_profile(
        &self,
        _: &AgentProfile,
        _: SpawnMode,
        _: &crate::backend::CallCtx,
    ) -> Result<StartedAgent, PtyError> {
        unreachable!("not a library call")
    }
    fn activation_mode(
        &self,
        _: &AgentProfile,
        _: &crate::backend::CallCtx,
    ) -> Result<SpawnMode, PtyError> {
        unreachable!("not a library call")
    }
    fn create_and_activate(
        &self,
        _: &AgentProfile,
        _: NoticeDelivery,
        _: LaunchOrigin,
        _: &dyn Fn(&NewAgentPreset) -> bool,
    ) -> Result<Activated, NotStarted> {
        unreachable!("not a library call")
    }
    fn rename_agent(&self, _: AgentId, _: Option<String>) -> Result<RenameOutcome, PtyError> {
        unreachable!("not a library call")
    }
    fn reparent_agent(
        &self,
        _: AgentId,
        _: Option<AgentId>,
    ) -> Result<crate::profile::Reparent, PtyError> {
        unreachable!("not a library call")
    }
    fn set_workspace(&self, _: AgentId, _: &str) -> Result<WorkspaceSet, WorkspaceRefusal> {
        unreachable!("not a library call")
    }
    fn duplicate_agent(&self, _: AgentId) -> Result<AgentProfile, PtyError> {
        unreachable!("not a library call")
    }
    fn notices_shown(&self, _: AgentId, _: &str) -> bool {
        unreachable!("not a library call")
    }
    fn list_queued_inputs(&self, _: AgentId) -> Option<QueuedListing> {
        unreachable!("not a library call")
    }
    fn cancel_queued_input(&self, _: AgentId, _: &str) -> Result<CancelOutcome, CancelError> {
        unreachable!("not a library call")
    }
    fn interrupt_agent(&self, _: AgentId) -> Result<(), PtyError> {
        unreachable!("not a library call")
    }
}

/// No roster client listens in these tables.
struct NoNotify;

impl RosterChanged for NoNotify {
    fn roster_changed(&self) {}
}

fn table(roster: Vec<(AgentId, &'static str)>, library: Arc<FakeLibrary>) -> CommandTable {
    let mut table = CommandTable::new(COMMAND_SPECS);
    let host: Arc<dyn AgentCommandHost> = Arc::new(Roster(roster));
    let notify: Arc<dyn RosterChanged> = Arc::new(NoNotify);
    let harnesses: Arc<dyn HarnessLookup> = Arc::new(crate::backend::stand_in::StandInHarnesses);
    insert(&mut table, &host, library, &notify, &harnesses);
    table
}

fn call(table: &CommandTable, name: &str, mut args: Value) -> Result<Value, CommandError> {
    block_on(table.call(name, &mut args).expect("a name in the table"))
}

fn refused(class: PortClass, code: &str, args: Value, line: Option<u32>) -> PortRefusal {
    PortRefusal::Refused {
        class,
        reason: Reason {
            code: code.to_owned(),
            args,
            line,
        },
    }
}

/// Every field distinct, so a field carried into another's place fails the comparison.
fn status_row() -> Value {
    json!({
        "daemon_id": "d1",
        "mounts": [
            {
                "name": "library", "path": "C:/lib", "default": true, "builtin": false, "writable": true,
                "state": "missing", "state_why": "the stat timed out", "deleted_defaults": null,
            },
            {
                "name": "built-in", "path": "C:/dist/defaults", "default": false, "builtin": true, "writable": false,
                "state": "ok", "state_why": null, "deleted_defaults": 2,
            },
        ],
        "config": "unsaved", "config_why": "the write failed",
        "suggested_new": "C:/data/library", "root_generation": 41,
    })
}

/// `status_row()` with `extra`'s fields added — a mount command's answer.
fn status_with(extra: Value) -> Value {
    let mut row = status_row();
    let fields = row.as_object_mut().expect("an object");
    for (key, value) in extra.as_object().expect("an object") {
        fields.insert(key.clone(), value.clone());
    }
    row
}

fn read_view(path: &str) -> Value {
    json!({
        "row": list_row(path), "absolute": "C:/lib/x", "presets_direct": [], "presets_indirect": [],
        "agents_direct": [], "agents_indirect": [], "excerpt": null, "settings_fields": [],
    })
}

fn skill_members_page() -> Value {
    json!({
        "folder": "team/skills/review",
        "rows": [{ "name": "a.py", "path": "team/skills/review/a.py", "size": 3, "item": false }],
        "cursor": "a.py", "partial": true, "unlisted": [],
    })
}

fn skill_member_preview() -> Value {
    json!({
        "path": "team/skills/review/a.py",
        "text": {
            "size": 3, "text": "abc", "truncated": false, "checked_to_cap": false, "problem": null, "problem_past_cut": false,
        },
        "open": {
            "mount": "team", "mount_root": "C:/team", "rel": "skills/review/a.py",
            "target": "C:/team/skills/review/a.py",
        },
    })
}

fn list_row(path: &str) -> Value {
    json!({
        "path": path, "kind": "Preset", "name": "p.yaml", "state": null, "references": 2,
        "description": "d", "default_state": "edited",
    })
}

/// Every verb hands the port exactly the values the caller typed — spellings unparsed (the host parses them),
/// omitted options as their stated defaults, enum words in the declared spelling.
#[test]
fn each_verb_hands_the_port_the_values_the_caller_typed() {
    let empty_report = json!({
        "changed": 0, "problems": [], "no_kind": [], "skipped_links": [], "errors": [],
    });
    let cases: Vec<(&str, Value, Value, &str, Value)> = vec![
        (
            "library.status",
            json!({}),
            status_row(),
            "status",
            Value::Null,
        ),
        (
            "library.addMount",
            json!({ "name": "team", "path": "C:/lib" }),
            status_with(json!({ "already_pointing": { "presets": 3, "agents": 1 } })),
            "add_mount",
            json!({ "name": "team", "path": "C:/lib", "create": false }),
        ),
        (
            "library.addMount",
            json!({ "name": "team", "path": "\"C:\\data\\lib\"", "create": true }),
            status_with(json!({ "already_pointing": { "presets": 0, "agents": 0 } })),
            "add_mount",
            json!({ "name": "team", "path": "C:\\data\\lib", "create": true }),
        ),
        (
            "library.removeMount",
            json!({ "mount": "team" }),
            status_with(json!({
                "now_absent": { "presets": 2, "agents": 5 }, "outcome": REMOVE_OUTCOME_SAVED_ONLY,
            })),
            "remove_mount",
            json!({ "mount": "team" }),
        ),
        (
            "library.relocateMount",
            json!({ "mount": "team", "path": "\\\\?\\D:\\lib." }),
            status_row(),
            "relocate_mount",
            json!({ "mount": "team", "path": "\\\\?\\D:\\lib.", "create": false }),
        ),
        (
            "library.relocateMount",
            json!({ "mount": "team", "path": "C:/lib", "create": true }),
            status_row(),
            "relocate_mount",
            json!({ "mount": "team", "path": "C:/lib", "create": true }),
        ),
        (
            "library.renameMount",
            json!({ "mount": "team", "to": "shared" }),
            status_with(json!({
                "fixed": [], "written": [], "skipped": [], "stopped": null,
                "already_pointing": { "presets": 1, "agents": 0 },
            })),
            "rename_mount",
            json!({
                "mount": "team", "to": "shared", "yes": false, "root_generation": null,
                "plan_digest": null,
            }),
        ),
        (
            "library.renameMount",
            json!({
                "mount": "team", "to": "Team", "yes": true, "root_generation": 7, "plan_digest": "d1",
            }),
            status_with(json!({
                "fixed": [{ "from": "team/p.yaml", "to": "Team/p.yaml" }],
                "written": ["shared/q.yaml"], "skipped": [], "stopped": null,
                "already_pointing": { "presets": 0, "agents": 0 },
            })),
            "rename_mount",
            json!({
                "mount": "team", "to": "Team", "yes": true, "root_generation": 7, "plan_digest": "d1",
            }),
        ),
        (
            "library.folders",
            json!({}),
            json!({ "folders": [], "unavailable": [] }),
            "folders",
            Value::Null,
        ),
        (
            "library.read",
            json!({ "path": "rules/a.md" }),
            read_view("rules/a.md"),
            "read",
            json!({ "path": "rules/a.md", "text": false }),
        ),
        (
            "library.read",
            json!({ "path": "rules/a.md", "text": true }),
            read_view("rules/a.md"),
            "read",
            json!({ "path": "rules/a.md", "text": true }),
        ),
        (
            "library.skillMembers",
            json!({ "folder": "team/skills/review" }),
            skill_members_page(),
            "skill_members",
            json!({ "folder": "team/skills/review", "cursor": null }),
        ),
        (
            "library.skillMembers",
            json!({ "folder": "team/skills/review", "cursor": "scripts/a.py" }),
            skill_members_page(),
            "skill_members",
            json!({ "folder": "team/skills/review", "cursor": "scripts/a.py" }),
        ),
        (
            "library.skillMember",
            json!({ "folder": "team/skills/review", "path": "team/skills/review/a.py" }),
            skill_member_preview(),
            "skill_member",
            json!({ "folder": "team/skills/review", "path": "team/skills/review/a.py" }),
        ),
        (
            "library.refresh",
            json!({}),
            empty_report.clone(),
            "refresh",
            json!({ "folder": null }),
        ),
        (
            "library.refresh",
            json!({ "folder": "rules" }),
            empty_report,
            "refresh",
            json!({ "folder": "rules" }),
        ),
        (
            "library.list",
            json!({}),
            json!({ "folder": null, "rows": [], "folders": [], "unavailable": [] }),
            "list",
            json!({ "folder": null, "query": null, "kinds": [] }),
        ),
        (
            "library.list",
            json!({ "folder": "a", "query": "x", "kinds": ["skillfile", "Preset"] }),
            json!({ "folder": "a", "rows": [], "folders": [], "unavailable": [] }),
            "list",
            json!({ "folder": "a", "query": "x", "kinds": ["SkillFile", "Preset"] }),
        ),
        (
            "library.newFolder",
            json!({ "name": "team", "root_generation": 41 }),
            json!("team"),
            "new_folder",
            json!({ "parent": null, "name": "team", "root_generation": 41 }),
        ),
        (
            "library.newFile",
            json!({ "folder": "team", "name": "p", "kind": "Preset" }),
            json!("team/p.yaml"),
            "new_file",
            json!({ "folder": "team", "name": "p", "kind": "Preset", "root_generation": null }),
        ),
        (
            "library.newFile",
            json!({ "folder": "team/notify", "name": "hooks.json", "kind": "Hook" }),
            json!("team/notify/hooks.json"),
            "new_file",
            json!({
                "folder": "team/notify", "name": "hooks.json", "kind": "Hook", "root_generation": null,
            }),
        ),
        (
            "library.relink",
            json!({ "from": "a.md", "to": "b/a.md", "root_generation": 7 }),
            json!({ "fixed": [], "more": 0, "written": [], "skipped": [], "stopped": null }),
            "relink",
            json!({ "from": "a.md", "to": "b/a.md", "root_generation": 7 }),
        ),
    ];
    for (name, args, answer, method, given) in cases {
        let library = FakeLibrary::answering(Ok(answer));
        let table = table(Vec::new(), Arc::clone(&library));
        call(&table, name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(library.calls(), vec![(method, given)], "{name}");
    }
}

/// The created path comes back as `path`.
#[test]
fn a_create_answers_the_path_the_port_made() {
    let library = FakeLibrary::answering(Ok(json!("team/p.yaml")));
    let out = call(
        &table(Vec::new(), library),
        "library.newFile",
        json!({ "name": "p", "kind": "Preset" }),
    )
    .expect("create");
    assert_eq!(out, json!({ "path": "team/p.yaml" }));
}

/// The port's answer reaches the caller as built — the handler rebuilds nothing (ADR-0384).
#[test]
fn answers_are_carried_unchanged() {
    let answer = json!({
        "folder": "a",
        "rows": [list_row("a/p.yaml")],
        "folders": [
            { "path": "a/b", "name": "b", "state": null, "state_why": null },
            { "path": "team", "name": "team", "state": "missing", "state_why": "missing" },
        ],
        "unavailable": [{ "mount": "team", "state": "missing", "why": "missing" }],
    });
    let library = FakeLibrary::answering(Ok(answer.clone()));
    let out = call(
        &table(Vec::new(), library),
        "library.list",
        json!({ "folder": "a" }),
    )
    .expect("list");
    assert_eq!(out, answer);

    let relinked = json!({
        "fixed": [{ "from": "a.md", "to": "b/a.md" }],
        "more": 1,
        "written": ["p.yaml"],
        "skipped": [{ "path": "q.yaml", "code": "yaml-syntax", "args": { "path": "q.yaml" }, "line": 3 }],
        "stopped": {
            "path": "r.yaml", "code": "library-write-failed",
            "args": { "path": "r.yaml", "why": "x" }, "message": "m",
        },
        "new_agent_preset": { "preset": "b/a.md", "set": true },
    });
    let library = FakeLibrary::answering(Ok(relinked.clone()));
    let out = call(
        &table(Vec::new(), library),
        "library.relink",
        json!({ "from": "a.md", "to": "b/a.md" }),
    )
    .expect("relink");
    assert_eq!(out, relinked);
}

/// `library.relocateMount` answers the very status row the port answered (the two declarations are one shape).
#[test]
fn relocate_mount_answers_the_status_row_the_port_answered() {
    let library = FakeLibrary::answering(Ok(status_row()));
    let out = call(
        &table(Vec::new(), library),
        "library.relocateMount",
        json!({ "mount": "team", "path": "C:/lib" }),
    )
    .expect("relocate");
    assert_eq!(out, status_row());
}

/// `preset.reorder` takes the six lowercase section words only — another spelling (a capitalized one included) is
/// INVALID_ARGUMENT before the port is called (ADR-0400 decision 22).
#[test]
fn a_section_word_outside_the_six_is_refused_before_the_port_is_called() {
    for word in ["Presets", "skill", "", "folders "] {
        let library = Arc::new(FakeLibrary::default());
        let err = call(
            &table(Vec::new(), Arc::clone(&library)),
            "preset.reorder",
            json!({ "path": "p.yaml", "section": word, "order": [], "base_rev": "r" }),
        )
        .expect_err("an unknown section word");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{word:?}");
        assert!(
            err.message()
                .contains("presets, instructions, skills, hooks, settings, folders"),
            "{word:?}"
        );
        assert!(library.calls().is_empty(), "{word:?}: the port was called");
    }
    for section in PresetSection::ALL {
        assert_eq!(PresetSection::parse(section.word()), Some(section));
    }
}

/// Each class lands on its ADR-0379 code with the reason as `{code, args, line?}` and a message naming the
/// command and the code; `Unavailable` is `CONFLICT`.
#[test]
fn each_refusal_class_maps_onto_its_bus_code_with_the_reason_as_args() {
    let cases = [
        (PortClass::Conflict, ErrorCode::Conflict),
        (PortClass::NotFound, ErrorCode::NotFound),
        (PortClass::InvalidArgument, ErrorCode::InvalidArgument),
        (PortClass::Unavailable, ErrorCode::Conflict),
        (PortClass::Internal, ErrorCode::Internal),
    ];
    for (class, code) in cases {
        let library = FakeLibrary::answering(Err(refused(
            class,
            "some-code",
            json!({ "path": "a.md", "nested": { "x": 1 } }),
            Some(4),
        )));
        let err = call(
            &table(Vec::new(), library),
            "library.read",
            json!({ "path": "a.md" }),
        )
        .expect_err("refused");
        assert_eq!(err.code(), code, "{class:?}");
        assert_eq!(
            Value::Object(err.args().expect("args").clone()),
            json!({ "code": "some-code", "args": { "path": "a.md", "nested": { "x": 1 } }, "line": 4 }),
            "{class:?}"
        );
        assert_eq!(
            err.message(),
            "library.read: some-code — path: a.md, line: 4",
            "{class:?}"
        );
    }
}

/// A refusal the caller can clear and then repeat answers `AfterCondition`; any other keeps its code's default.
#[test]
fn a_clearable_refusal_answers_retry_after_condition() {
    for code in RETRY_AFTER_CONDITION {
        let library = FakeLibrary::answering(Err(refused(
            PortClass::Unavailable,
            code,
            json!({ "why": "x" }),
            None,
        )));
        let err = call(
            &table(Vec::new(), library),
            "library.relink",
            json!({ "from": "a.md", "to": "b.md" }),
        )
        .expect_err("refused");
        assert_eq!(
            (err.code(), err.retry()),
            (ErrorCode::Conflict, RetryMode::AfterCondition),
            "{code}"
        );
    }
    for code in [
        "library-config-read-only",
        "root-generation-stale",
        "name-exists",
    ] {
        let library =
            FakeLibrary::answering(Err(refused(PortClass::Conflict, code, json!({}), None)));
        let err = call(
            &table(Vec::new(), library),
            "library.newFolder",
            json!({ "name": "x" }),
        )
        .expect_err("refused");
        assert_eq!(err.retry(), ErrorCode::Conflict.default_retry(), "{code}");
    }
}

/// A reason with no line carries no `line` key — the shape of an `args.reasons` row.
#[test]
fn a_reason_without_a_line_carries_no_line_key() {
    let library = FakeLibrary::answering(Err(refused(
        PortClass::Unavailable,
        "library-unavailable",
        json!({ "message": "no root" }),
        None,
    )));
    let err = call(&table(Vec::new(), library), "library.folders", json!({})).expect_err("refused");
    assert_eq!(
        Value::Object(err.args().expect("args").clone()),
        json!({ "code": "library-unavailable", "args": { "message": "no root" } })
    );
    assert_eq!(
        err.message(),
        "library.folders: library-unavailable — message: no root; clear the cause, then repeat the same call"
    );
}

/// The CLI prints a refusal's message and not its `retry`, so every clearable refusal says it in words — and no
/// other refusal does (a retry of the same call cannot clear it).
#[test]
fn a_clearable_refusal_message_tells_the_caller_to_repeat_the_same_call() {
    for code in RETRY_AFTER_CONDITION {
        let library = FakeLibrary::answering(Err(refused(
            PortClass::Unavailable,
            code,
            json!({ "path": "p.yaml" }),
            None,
        )));
        let err = call(
            &table(Vec::new(), library),
            "preset.remove",
            json!({ "path": "p.yaml", "items": ["a.md"] }),
        )
        .expect_err("refused");
        assert_eq!(
            err.message(),
            format!(
                "preset.remove: {code} — path: p.yaml; clear the cause, then repeat the same call"
            ),
            "{code}"
        );
    }
    for code in [
        "root-generation-stale",
        "rev-mismatch",
        "name-exists",
        "library-config-read-only",
        "profile-edit-unavailable",
    ] {
        let library =
            FakeLibrary::answering(Err(refused(PortClass::Conflict, code, json!({}), None)));
        let err = call(
            &table(Vec::new(), library),
            "preset.get",
            json!({ "path": "p.yaml" }),
        )
        .expect_err("refused");
        assert_eq!(err.message(), format!("preset.get: {code}"), "{code}");
    }
}

/// A store error answers as every registry-writing command (`store_command_error`): the agent picks the code and
/// the retry, the text says which file did not accept, and there are no args.
#[test]
fn a_store_refusal_answers_as_a_registry_writing_command() {
    let cases = [
        (
            StoreError::Refused(Refusal::Unreadable),
            ErrorCode::Conflict,
            RetryMode::AfterCondition,
        ),
        (
            StoreError::ReadOnly(Refusal::Newer { found: 3 }),
            ErrorCode::Conflict,
            ErrorCode::Conflict.default_retry(),
        ),
        (
            StoreError::Io(std::io::Error::other("disk full")),
            ErrorCode::Internal,
            ErrorCode::Internal.default_retry(),
        ),
    ];
    for (error, code, retry) in cases {
        let reason = store_error_reason(PROFILES_FILE, &error);
        let library = FakeLibrary::answering(Err(PortRefusal::Store(error)));
        let err = call(
            &table(Vec::new(), library),
            "library.relink",
            json!({ "from": "a.md", "to": "b.md" }),
        )
        .expect_err("refused");
        assert_eq!((err.code(), err.retry()), (code, retry), "{reason}");
        assert!(err.args().is_none(), "{reason}");
        assert_eq!(
            err.message(),
            format!("library.relink: {reason} — nothing was changed")
        );
    }
}

/// `library.read` names the agents from the roster and drops an id the roster no longer holds.
#[test]
fn read_names_the_agents_from_the_roster_and_drops_unknown_ids() {
    let (bob, ann, gone) = (AgentId::new_v4(), AgentId::new_v4(), AgentId::new_v4());
    let view = json!({
        "row": list_row("p.yaml"),
        "absolute": "C:/lib/p.yaml",
        "presets_direct": ["q.yaml"],
        "presets_indirect": ["r.yaml"],
        "agents_direct": [bob, gone],
        "agents_indirect": [ann],
        "new_agent_preset": true,
        "excerpt": "e",
        "settings_fields": ["f"],
    });
    let library = FakeLibrary::answering(Ok(view));
    let out = call(
        &table(vec![(bob, "bob"), (ann, "ann")], library),
        "library.read",
        json!({ "path": "p.yaml" }),
    )
    .expect("read");
    assert_eq!(
        out,
        json!({
            "row": list_row("p.yaml"),
            "absolute": "C:/lib/p.yaml",
            "presets_direct": ["q.yaml"],
            "presets_indirect": ["r.yaml"],
            "agents_direct": [{ "id": bob.to_string(), "name": "bob" }],
            "agents_indirect": [{ "id": ann.to_string(), "name": "ann" }],
            "new_agent_preset": true,
            "excerpt": "e",
            "settings_fields": ["f"],
            "text": null,
            "open": null,
        })
    );
}

/// `library.read --text true` carries the port's `text` and `open` as built (ADR-0492).
#[test]
fn read_with_text_carries_the_text_and_open_answer_unchanged() {
    let text = json!({
        "size": 70000, "text": "kind: preset\n", "truncated": true, "checked_to_cap": false,
        "problem": { "code": "yaml-syntax", "args": { "why": "w" }, "line": null }, "problem_past_cut": true,
    });
    let open = json!({
        "mount": "library", "mount_root": "C:/lib", "rel": "p.yaml", "target": "D:/real/lib/p.yaml",
    });
    let mut view = read_view("p.yaml");
    view["text"] = text.clone();
    view["open"] = open.clone();
    let library = FakeLibrary::answering(Ok(view));
    let out = call(
        &table(Vec::new(), Arc::clone(&library)),
        "library.read",
        json!({ "path": "p.yaml", "text": true }),
    )
    .expect("read");
    assert_eq!(out["text"], text);
    assert_eq!(out["open"], open);
    assert_eq!(
        library.calls(),
        vec![("read", json!({ "path": "p.yaml", "text": true }))]
    );
}

/// A cursor goes to the port as the caller gave it, one name of only a no-break space too — the body's cursor parser
/// judges it, so every cursor the listing answers replays (ADR-0492).
#[test]
fn a_skill_members_cursor_of_white_space_only_reaches_the_port() {
    let library = FakeLibrary::answering(Ok(skill_members_page()));
    call(
        &table(Vec::new(), Arc::clone(&library)),
        "library.skillMembers",
        json!({ "folder": "team/skills/review", "cursor": "\u{a0}" }),
    )
    .expect("listed");
    assert_eq!(
        library.calls(),
        vec![(
            "skill_members",
            json!({ "folder": "team/skills/review", "cursor": "\u{a0}" })
        )]
    );
}

/// A reference graph port answer: an agent node (named by the handler), a preset with a problem whose line is
/// `null`, a built-in and a missing item; an attach edge, a tagged item edge and a broken one.
fn graph_view(agent: AgentId, unavailable: Value) -> Value {
    json!({
        "nodes": [
            { "id": agent_node_id(agent), "kind": "Agent", "name": "", "mount": null, "builtin": null,
              "rev": null, "problem": null, "used": null },
            { "id": "library/p.yaml", "kind": "Preset", "name": "p.yaml", "mount": "library", "builtin": null,
              "rev": "r1", "problem": { "code": "yaml-syntax", "args": { "why": null }, "line": null },
              "used": true },
            { "id": "built-in/instructions/priming.md", "kind": "Instruction", "name": "priming", "mount": "built-in",
              "builtin": true, "rev": null, "problem": null, "used": true },
            { "id": "library/gone.md", "kind": "Missing", "name": "gone.md", "mount": "library",
              "builtin": null, "rev": null, "problem": null, "used": true },
        ],
        "edges": [
            { "from": agent_node_id(agent), "to": "library/p.yaml", "via": "attach", "harness": null,
              "problem": null },
            { "from": "library/p.yaml", "to": "built-in/instructions/priming.md", "via": "item", "harness": "codex",
              "problem": null },
            { "from": "library/p.yaml", "to": "library/gone.md", "via": "item", "harness": null,
              "problem": { "code": "not-found", "args": { "path": "library/gone.md" }, "line": 5 } },
        ],
        "unavailable": unavailable,
    })
}

/// `library.referenceGraph` hands the port the focus — the agent `target` resolves to by the roster read, or `item`
/// as typed, or none — and the ids of that same roster read.
// ADR-0427
#[test]
fn reference_graph_hands_the_port_the_focus_and_the_roster_ids() {
    let (bob, ann) = (AgentId::new_v4(), AgentId::new_v4());
    let ids = json!([bob.to_string(), ann.to_string()]);
    let cases = [
        (json!({}), json!({ "focus": null, "agents": ids })),
        (
            json!({ "target": "ann" }),
            json!({ "focus": { "agent": ann.to_string() }, "agents": ids }),
        ),
        (
            json!({ "target": bob.to_string() }),
            json!({ "focus": { "agent": bob.to_string() }, "agents": ids }),
        ),
        (
            json!({ "item": "style.md" }),
            json!({ "focus": { "item": "style.md" }, "agents": ids }),
        ),
    ];
    for (args, want) in cases {
        let library = FakeLibrary::answering(Ok(graph_view(bob, json!([]))));
        call(
            &table(vec![(bob, "bob"), (ann, "ann")], Arc::clone(&library)),
            "library.referenceGraph",
            args.clone(),
        )
        .unwrap_or_else(|e| panic!("{args}: {e:?}"));
        assert_eq!(library.calls(), [("reference_graph", want)], "{args}");
    }
}

/// The agent nodes carry the roster's name (the one `agent.list` shows); every field at its default is left out —
/// a `null` node or edge field, a problem's `null` line, an empty `unavailable`, an absent `focus` — while a
/// problem's `args` stays as built, and a `focus` the port names is carried.
// ADR-0427
#[test]
fn reference_graph_names_the_agents_from_the_roster_and_leaves_defaults_out() {
    let bob = AgentId::new_v4();
    let library = FakeLibrary::answering(Ok(graph_view(bob, json!([]))));
    let out = call(
        &table(vec![(bob, "bob")], library),
        "library.referenceGraph",
        json!({}),
    )
    .expect("graph");
    assert_eq!(
        out,
        json!({
            "nodes": [
                { "id": agent_node_id(bob), "kind": "Agent", "name": "bob" },
                { "id": "library/p.yaml", "kind": "Preset", "name": "p.yaml", "mount": "library", "rev": "r1",
                  "problem": { "code": "yaml-syntax", "args": { "why": null } }, "used": true },
                { "id": "built-in/instructions/priming.md", "kind": "Instruction", "name": "priming", "mount": "built-in",
                  "builtin": true, "used": true },
                { "id": "library/gone.md", "kind": "Missing", "name": "gone.md", "mount": "library",
                  "used": true },
            ],
            "edges": [
                { "from": agent_node_id(bob), "to": "library/p.yaml", "via": "attach" },
                { "from": "library/p.yaml", "to": "built-in/instructions/priming.md", "via": "item", "harness": "codex" },
                { "from": "library/p.yaml", "to": "library/gone.md", "via": "item",
                  "problem": { "code": "not-found", "args": { "path": "library/gone.md" }, "line": 5 } },
            ],
        })
    );

    let unavailable = json!([{ "mount": "team", "state": "missing", "why": "missing" }]);
    let library = FakeLibrary::answering(Ok(graph_view(bob, unavailable.clone())));
    let out = call(
        &table(vec![(bob, "bob")], library),
        "library.referenceGraph",
        json!({}),
    )
    .expect("graph");
    assert_eq!(out["unavailable"], unavailable);

    let mut focused = graph_view(bob, json!([]));
    focused["focus"] = json!("library/p.yaml");
    let library = FakeLibrary::answering(Ok(focused));
    let out = call(
        &table(vec![(bob, "bob")], library),
        "library.referenceGraph",
        json!({ "item": "p.yaml" }),
    )
    .expect("graph");
    assert_eq!(
        out["focus"], "library/p.yaml",
        "the port's focus is carried as is"
    );
}

/// An agent node the roster read does not hold has no name to give: it is left out with its edges — no edge
/// without a node.
// ADR-0427
#[test]
fn an_agent_node_the_roster_does_not_hold_is_left_out_with_its_edges() {
    let (bob, gone) = (AgentId::new_v4(), AgentId::new_v4());
    let mut view = graph_view(gone, json!([]));
    view["nodes"].as_array_mut().unwrap().push(
        json!({ "id": agent_node_id(bob), "kind": "Agent", "name": "", "mount": null,
                      "builtin": null, "rev": null, "problem": null, "used": null }),
    );
    let library = FakeLibrary::answering(Ok(view));
    let out = call(
        &table(vec![(bob, "bob")], library),
        "library.referenceGraph",
        json!({}),
    )
    .expect("graph");
    let ids: Vec<&str> = out["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|node| node["id"].as_str().unwrap())
        .collect();
    assert!(!ids.contains(&agent_node_id(gone).as_str()), "{out}");
    assert!(ids.contains(&agent_node_id(bob).as_str()), "{out}");
    assert!(
        out["edges"]
            .as_array()
            .unwrap()
            .iter()
            .all(|edge| edge["from"] != json!(agent_node_id(gone))),
        "{out}"
    );
    assert_eq!(out["edges"].as_array().unwrap().len(), 2, "{out}");
}

/// `target` and `item` together, a blank value, or a `target` that names no one agent are refused before the
/// port is called.
// ADR-0427
#[test]
fn a_reference_graph_call_the_handler_can_refuse_never_reaches_the_port() {
    let (bob, twin_a, twin_b) = (AgentId::new_v4(), AgentId::new_v4(), AgentId::new_v4());
    let roster = vec![(bob, "bob"), (twin_a, "twin"), (twin_b, "twin")];
    let cases = [
        (
            json!({ "target": "bob", "item": "a.md" }),
            ErrorCode::InvalidArgument,
        ),
        (json!({ "target": " " }), ErrorCode::InvalidArgument),
        (json!({ "item": "" }), ErrorCode::InvalidArgument),
        (json!({ "target": "nobody" }), ErrorCode::NotFound),
        (json!({ "target": "twin" }), ErrorCode::Conflict),
    ];
    for (args, code) in cases {
        let library = Arc::new(FakeLibrary::default());
        let err = call(
            &table(roster.clone(), Arc::clone(&library)),
            "library.referenceGraph",
            args.clone(),
        )
        .expect_err("refused");
        assert_eq!(err.code(), code, "{args}");
        assert!(library.calls().is_empty(), "{args}: the port was called");
    }
}

/// The port's refusals map as every library command's do: an agent gone meanwhile or an item no node is answers
/// NOT_FOUND, an ambiguous bare name CONFLICT with its candidates, no library CONFLICT `library-unavailable`.
// ADR-0427
#[test]
fn a_reference_graph_refusal_maps_onto_its_code_with_the_reason_as_args() {
    let bob = AgentId::new_v4();
    let cases = [
        (
            refused(
                PortClass::NotFound,
                "not-found",
                json!({ "agent": bob.to_string() }),
                None,
            ),
            json!({ "target": "bob" }),
            ErrorCode::NotFound,
        ),
        (
            refused(
                PortClass::Conflict,
                "item-ambiguous",
                json!({ "name": "a.md", "candidates": ["library/a.md", "team/a.md"] }),
                None,
            ),
            json!({ "item": "a.md" }),
            ErrorCode::Conflict,
        ),
        (
            refused(
                PortClass::Unavailable,
                "library-unavailable",
                json!({ "message": "m" }),
                None,
            ),
            json!({}),
            ErrorCode::Conflict,
        ),
    ];
    for (refusal, args, code) in cases {
        let PortRefusal::Refused { reason, .. } = &refusal else {
            unreachable!()
        };
        let want = json!({ "code": reason.code, "args": reason.args });
        let library = FakeLibrary::answering(Err(refusal));
        let err = call(
            &table(vec![(bob, "bob")], library),
            "library.referenceGraph",
            args.clone(),
        )
        .expect_err("refused");
        assert_eq!(err.code(), code, "{args}");
        assert_eq!(
            Value::Object(err.args().expect("args").clone()),
            want,
            "{args}"
        );
    }
}

/// A blank value is refused before the port is called — an unset shell variable is not a path.
#[test]
fn blank_values_are_refused_before_the_port_is_called() {
    let cases = [
        ("library.addMount", json!({ "name": "team", "path": " " })),
        ("library.addMount", json!({ "name": " ", "path": "C:/lib" })),
        ("library.removeMount", json!({ "mount": "" })),
        (
            "library.relocateMount",
            json!({ "mount": "team", "path": "" }),
        ),
        (
            "library.relocateMount",
            json!({ "mount": " ", "path": "C:/lib" }),
        ),
        ("library.renameMount", json!({ "mount": "team", "to": "" })),
        (
            "library.renameMount",
            json!({ "mount": " ", "to": "shared" }),
        ),
        ("library.refresh", json!({ "folder": "" })),
        ("library.list", json!({ "query": "  " })),
        ("library.list", json!({ "folder": "" })),
        ("library.read", json!({ "path": "" })),
        ("library.newFolder", json!({ "name": " " })),
        ("library.newFolder", json!({ "parent": "", "name": "x" })),
        ("library.newFile", json!({ "name": "", "kind": "Markdown" })),
        (
            "library.newFile",
            json!({ "folder": " ", "name": "x", "kind": "Markdown" }),
        ),
        ("library.relink", json!({ "from": "", "to": "b.md" })),
        ("library.relink", json!({ "from": "a.md", "to": " " })),
    ];
    for (name, args) in cases {
        let library = Arc::new(FakeLibrary::default());
        let err = call(&table(Vec::new(), Arc::clone(&library)), name, args.clone())
            .expect_err("blank refused");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{name} {args}");
        assert!(err.args().is_none(), "{name} {args}");
        assert!(
            library.calls().is_empty(),
            "{name} {args}: the port was called"
        );
    }
}

/// A relink stop carries the refusal it met as a refusal would: the reason's code and args and a message naming
/// the command — and a store error as `profile-store-refused` with the store's words in `why`.
#[test]
fn a_relink_stop_carries_the_refusal_it_met() {
    let stop = relink_stop_row(
        "library.relink",
        Some("r.yaml".to_owned()),
        refused(
            PortClass::Unavailable,
            "library-write-failed",
            json!({ "path": "r.yaml", "why": "denied" }),
            None,
        ),
    );
    assert_eq!(
        stop,
        RelinkStopRow {
            path: Some("r.yaml".to_owned()),
            code: "library-write-failed".to_owned(),
            args: json!({ "path": "r.yaml", "why": "denied" }),
            message: "library.relink: library-write-failed — path: r.yaml, why: denied".to_owned(),
        }
    );

    let error = StoreError::Refused(Refusal::Unreadable);
    let why = store_error_reason(PROFILES_FILE, &error);
    let stop = relink_stop_row("library.relink", None, PortRefusal::Store(error));
    assert_eq!(stop.path, None);
    assert_eq!(stop.code, PROFILE_STORE_REFUSED);
    assert_eq!(stop.args, json!({ "why": why }));
    assert_eq!(
        stop.message,
        format!("library.relink: {PROFILE_STORE_REFUSED} — why: {why}")
    );
}

/// Control characters in a caller-typed spelling are escaped in the message line.
#[test]
fn the_message_escapes_control_characters() {
    let message = refusal_message(
        "library.read",
        &Reason {
            code: "not-found".to_owned(),
            args: json!({ "path": "a\nb" }),
            line: None,
        },
    );
    assert_eq!(message, "library.read: not-found — path: a\\nb");
}

// ── preset.* ──

/// Every field distinct, so a field carried into another's place fails the comparison.
fn preset_view() -> Value {
    let entry = |path: &str, line: u32| json!({ "path": path, "harness": null, "line": line, "state": null, "fields": null });
    json!({
        "path": "team/p.yaml",
        "rev": "r1",
        "description": "d",
        "presets": [entry("q.yaml", 3)],
        "instructions": [{
            "path": "a.md", "harness": "claude", "line": 5,
            "state": { "code": "not-found", "args": { "path": "a.md" }, "line": 5 },
            "fields": null,
        }],
        "skills": [entry("s1", 7)],
        "hooks": [entry("team/hooks/h", 8)],
        "settings": [{ "path": "s.yaml", "harness": null, "line": 9, "state": null, "fields": ["claude"] }],
        "folders": [{ "path": "C:\\f", "line": 11, "status": "unreadable", "status_why": "timed out" }],
        "conflicts": [{
            "kind": "conflict", "item": null, "via": null,
            "items": [{ "item": "a.md", "via": ["team/p.yaml"] }],
            "code": "c", "args": {}, "line": null,
        }],
        "problems": [{
            "kind": "missing", "item": "a.md", "via": ["team/p.yaml"], "items": null,
            "code": "not-found", "args": { "path": "a.md" }, "line": 5,
        }],
        "notices": [{
            "code": "builtin-unavailable",
            "args": { "path": "built-in/presets/default.yaml", "why": "w" },
            "line": null,
            "text": "t",
        }],
        "agents": 2,
    })
}

fn partial_answer() -> Value {
    json!({
        "applied": ["a.md"],
        "skipped": [{ "item": "b.md", "code": "not-found", "args": { "path": "b.md" }, "line": null }],
        "view": preset_view(),
    })
}

/// Every preset verb hands the port exactly the values the caller typed — spellings unparsed, `items` or `folders`
/// as the one the caller gave, omitted options as `None`, enum words in the declared spelling.
#[test]
fn each_preset_verb_hands_the_port_the_values_the_caller_typed() {
    let entry = json!({ "path": "a.md", "harness": "codex" });
    let draft = json!({
        "presets": [], "instructions": [entry.clone()], "skills": [], "hooks": null, "settings": [],
        "folders": null,
    });
    let hook = json!({ "path": "team/hooks/h", "harness": "claude" });
    let check = json!({ "save_refuses": false, "folders": [], "conflicts": [], "problems": [], "candidates": [] });
    let preview = json!({
        "path": null, "refused": null, "loads": [], "truncated": false, "skipped": [], "unlisted": null,
    });
    let cases: Vec<(&str, Value, Value, &str, Value)> = vec![
        (
            "preset.get",
            json!({ "path": "built-in/presets/default.yaml" }),
            preset_view(),
            "preset_get",
            json!({ "path": "built-in/presets/default.yaml" }),
        ),
        (
            "preset.check",
            json!({
                "path": "p.yaml", "presets": [], "instructions": [entry.clone()], "skills": [],
                "settings": [],
            }),
            check.clone(),
            "preset_check",
            json!({ "path": "p.yaml", "draft": draft }),
        ),
        (
            "preset.check",
            json!({
                "path": "p.yaml", "presets": [], "instructions": [], "skills": [], "hooks": [hook.clone()],
                "settings": [], "folders": ["C:/f"],
            }),
            check.clone(),
            "preset_check",
            json!({ "path": "p.yaml", "draft": {
                "presets": [], "instructions": [], "skills": [], "hooks": [hook], "settings": [],
                "folders": ["C:/f"],
            } }),
        ),
        (
            "preset.check",
            json!({ "path": "p.yaml", "candidates": { "section": "skills" } }),
            check.clone(),
            "preset_check",
            json!({ "path": "p.yaml", "draft": {
                "presets": null, "instructions": null, "skills": null, "hooks": null, "settings": null,
                "folders": null,
            }, "candidates": "Section(Skills)" }),
        ),
        (
            "preset.check",
            json!({ "path": "p.yaml", "candidates": { "paths": ["a/P.yaml", "b/s"] } }),
            check,
            "preset_check",
            json!({ "path": "p.yaml", "draft": {
                "presets": null, "instructions": null, "skills": null, "hooks": null, "settings": null,
                "folders": null,
            }, "candidates": "Paths([\"a/P.yaml\", \"b/s\"])" }),
        ),
        (
            "preset.add",
            json!({ "path": "p.yaml", "items": ["a.md", "s1"], "harness": "claude", "after": "x.md" }),
            partial_answer(),
            "preset_add",
            json!({
                "path": "p.yaml", "entries": { "items": ["a.md", "s1"] }, "harness": "claude",
                "after": "x.md", "root_generation": null,
            }),
        ),
        (
            "preset.add",
            json!({ "path": "p.yaml", "folders": ["C:/f"], "root_generation": 4 }),
            partial_answer(),
            "preset_add",
            json!({
                "path": "p.yaml", "entries": { "folders": ["C:/f"] }, "harness": null,
                "after": null, "root_generation": 4,
            }),
        ),
        (
            "preset.remove",
            json!({ "path": "p.yaml", "folders": ["C:/f"] }),
            preset_view(),
            "preset_remove",
            json!({ "path": "p.yaml", "entries": { "folders": ["C:/f"] }, "root_generation": null }),
        ),
        (
            "preset.remove",
            json!({ "path": "p.yaml", "items": ["a.md"], "root_generation": 4 }),
            preset_view(),
            "preset_remove",
            json!({ "path": "p.yaml", "entries": { "items": ["a.md"] }, "root_generation": 4 }),
        ),
        (
            "preset.reorder",
            json!({ "path": "p.yaml", "section": "skills", "order": ["b", "a"], "base_rev": "r1" }),
            preset_view(),
            "preset_reorder",
            json!({
                "path": "p.yaml", "section": "skills", "order": ["b", "a"], "base_rev": "r1",
                "root_generation": null,
            }),
        ),
        (
            "preset.reorder",
            json!({ "path": "p.yaml", "section": "hooks", "order": ["h"], "base_rev": "r1" }),
            preset_view(),
            "preset_reorder",
            json!({
                "path": "p.yaml", "section": "hooks", "order": ["h"], "base_rev": "r1",
                "root_generation": null,
            }),
        ),
        (
            "preset.setHarness",
            json!({ "path": "p.yaml", "items": ["a.md"] }),
            partial_answer(),
            "preset_set_harness",
            json!({ "path": "p.yaml", "items": ["a.md"], "harness": null, "root_generation": null }),
        ),
        (
            "preset.setHarness",
            json!({ "path": "p.yaml", "items": ["a.md"], "harness": "codex", "root_generation": 4 }),
            partial_answer(),
            "preset_set_harness",
            json!({ "path": "p.yaml", "items": ["a.md"], "harness": "codex", "root_generation": 4 }),
        ),
        (
            "preset.save",
            json!({
                "path": "p.yaml", "presets": [], "instructions": [entry], "skills": [], "settings": [],
                "base_rev": "r1", "root_generation": 4,
            }),
            preset_view(),
            "preset_save",
            json!({
                "path": "p.yaml",
                "draft": {
                    "presets": [], "instructions": [{ "path": "a.md", "harness": "codex" }],
                    "skills": [], "hooks": null, "settings": [], "folders": null,
                },
                "base_rev": "r1", "root_generation": 4,
            }),
        ),
        (
            "preset.save",
            json!({ "path": "p.yaml", "skills": [{ "path": "s1" }] }),
            preset_view(),
            "preset_save",
            json!({
                "path": "p.yaml",
                "draft": {
                    "presets": null, "instructions": null, "skills": [{ "path": "s1", "harness": null }],
                    "hooks": null, "settings": null, "folders": null,
                },
                "base_rev": null, "root_generation": null,
            }),
        ),
        (
            "preset.previewFolder",
            json!({ "folder": "C:/f" }),
            preview.clone(),
            "preview_folder",
            json!({ "folder": "C:/f", "harness": null, "mode": null }),
        ),
        (
            "preset.previewFolder",
            json!({ "folder": "C:/f", "harness": "codex", "mode": "terminal" }),
            preview,
            "preview_folder",
            json!({ "folder": "C:/f", "harness": "codex", "mode": "Terminal" }),
        ),
    ];
    for (name, args, answer, method, given) in cases {
        let library = FakeLibrary::answering(Ok(answer));
        let table = table(Vec::new(), Arc::clone(&library));
        call(&table, name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(library.calls(), vec![(method, given)], "{name}");
    }
}

/// An entry carrying the tag under its old key `backend` refuses `preset.save` and `preset.check` with
/// `tag-key-renamed` before the port is asked — the bus ignores the field, so it would otherwise save untagged and
/// load into every harness (ADR-0448). The `fix` says rename in a tag list and remove elsewhere.
#[test]
fn an_entry_with_the_old_tag_key_refuses_save_and_check_before_the_port() {
    let lists = |instructions: Value, settings: Value| {
        json!({
            "path": "p.yaml", "presets": [], "instructions": instructions, "skills": [],
            "settings": settings, "base_rev": "r1",
        })
    };
    let cases = [
        (
            lists(
                json!([{ "path": "a.md" }, { "path": "b.md", "backend": "codex" }]),
                json!([]),
            ),
            json!({ "list": "instructions", "index": 1, "key": "backend", "fix": "rename the key to harness" }),
        ),
        (
            lists(json!([]), json!([{ "path": "s.yaml", "backend": "codex" }])),
            json!({ "list": "settings", "index": 0, "key": "backend", "fix": "remove the key — this list takes no tag" }),
        ),
    ];
    for name in ["preset.save", "preset.check"] {
        for (args, want) in &cases {
            let library = FakeLibrary::answering(Ok(preset_view()));
            let table = table(Vec::new(), Arc::clone(&library));
            let err = call(&table, name, args.clone()).expect_err("refused");
            assert_eq!(err.code(), ErrorCode::InvalidArgument, "{name}");
            assert_eq!(
                err.args().and_then(|a| a.get("code")),
                Some(&json!(TAG_KEY_RENAMED)),
                "{name}"
            );
            assert_eq!(err.args().and_then(|a| a.get("args")), Some(want), "{name}");
            assert!(library.calls().is_empty(), "{name}: the port was asked");
        }
    }
}

/// Every folder spelling reaches the port with one layer of quotes off and its backslashes kept — a quoted
/// `preset.remove` folder would otherwise match no listed folder and answer success with it still listed. Library
/// item spellings, and a `reorder` order of an item section, reach it untouched.
#[test]
fn folder_spellings_reach_the_port_unquoted_and_item_spellings_untouched() {
    let quoted = "\"C:\\docs\"";
    let lists = |folders: Value| {
        json!({
            "path": "p.yaml", "presets": [], "instructions": [{ "path": "\"a.md\"", "harness": null }],
            "skills": [], "hooks": [{ "path": "\"h\"", "harness": null }], "settings": [],
            "folders": folders,
        })
    };
    let draft = json!({
        "presets": [], "instructions": [{ "path": "\"a.md\"", "harness": null }], "skills": [],
        "hooks": [{ "path": "\"h\"", "harness": null }], "settings": [],
        "folders": ["C:\\docs", "'D:\\x y'"],
    });
    let check = json!({ "save_refuses": false, "folders": [], "conflicts": [], "problems": [], "candidates": [] });
    let preview = json!({
        "path": null, "refused": null, "loads": [], "truncated": false, "skipped": [], "unlisted": null,
    });
    let cases: Vec<(&str, Value, Value, &str, Value)> = vec![
        (
            "preset.remove",
            json!({ "path": "p.yaml", "folders": [quoted] }),
            preset_view(),
            "preset_remove",
            json!({ "path": "p.yaml", "entries": { "folders": ["C:\\docs"] }, "root_generation": null }),
        ),
        (
            "preset.remove",
            json!({ "path": "p.yaml", "items": ["\"a.md\""] }),
            preset_view(),
            "preset_remove",
            json!({ "path": "p.yaml", "entries": { "items": ["\"a.md\""] }, "root_generation": null }),
        ),
        (
            "preset.add",
            json!({ "path": "p.yaml", "folders": [quoted, "\\\\?\\D:\\lib"] }),
            partial_answer(),
            "preset_add",
            json!({
                "path": "p.yaml", "entries": { "folders": ["C:\\docs", "\\\\?\\D:\\lib"] },
                "harness": null, "after": null, "root_generation": null,
            }),
        ),
        (
            "preset.check",
            lists(json!([quoted, "\"'D:\\x y'\""])),
            check,
            "preset_check",
            json!({ "path": "p.yaml", "draft": draft.clone() }),
        ),
        (
            "preset.save",
            lists(json!([quoted, "\"'D:\\x y'\""])),
            preset_view(),
            "preset_save",
            json!({ "path": "p.yaml", "draft": draft, "base_rev": null, "root_generation": null }),
        ),
        (
            "preset.reorder",
            json!({ "path": "p.yaml", "section": "folders", "order": [quoted, "D:\\y"], "base_rev": "r" }),
            preset_view(),
            "preset_reorder",
            json!({
                "path": "p.yaml", "section": "folders", "order": ["C:\\docs", "D:\\y"],
                "base_rev": "r", "root_generation": null,
            }),
        ),
        (
            "preset.reorder",
            json!({ "path": "p.yaml", "section": "instructions", "order": ["\"a.md\""], "base_rev": "r" }),
            preset_view(),
            "preset_reorder",
            json!({
                "path": "p.yaml", "section": "instructions", "order": ["\"a.md\""],
                "base_rev": "r", "root_generation": null,
            }),
        ),
        (
            "preset.previewFolder",
            json!({ "folder": quoted }),
            preview,
            "preview_folder",
            json!({ "folder": "C:\\docs", "harness": null, "mode": null }),
        ),
    ];
    for (name, args, answer, method, given) in cases {
        let library = FakeLibrary::answering(Ok(answer));
        let table = table(Vec::new(), Arc::clone(&library));
        call(&table, name, args.clone()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(library.calls(), vec![(method, given)], "{name} {args}");
    }
}

/// `preset.get` and the edits that answer the view alone answer the very view the port built, flat; the partial
/// edits answer `{applied, skipped, view}` as built (ADR-0384 decision 5).
#[test]
fn preset_answers_are_carried_as_the_port_built_them() {
    let view_cases = [
        ("preset.get", json!({ "path": "team/p.yaml" })),
        (
            "preset.remove",
            json!({ "path": "team/p.yaml", "items": ["a.md"] }),
        ),
        (
            "preset.reorder",
            json!({ "path": "team/p.yaml", "section": "presets", "order": [], "base_rev": "r1" }),
        ),
        (
            "preset.save",
            json!({
                "path": "team/p.yaml", "presets": [], "instructions": [], "skills": [], "settings": [],
            }),
        ),
    ];
    for (name, args) in view_cases {
        let library = FakeLibrary::answering(Ok(preset_view()));
        let out = call(&table(Vec::new(), library), name, args).expect(name);
        assert_eq!(out, preset_view(), "{name}");
    }
    let partial_cases = [
        (
            "preset.add",
            json!({ "path": "team/p.yaml", "items": ["a.md", "b.md"] }),
        ),
        (
            "preset.setHarness",
            json!({ "path": "team/p.yaml", "items": ["a.md", "b.md"] }),
        ),
    ];
    for (name, args) in partial_cases {
        let library = FakeLibrary::answering(Ok(partial_answer()));
        let out = call(&table(Vec::new(), library), name, args).expect(name);
        assert_eq!(out, partial_answer(), "{name}");
    }

    let check = json!({
        "save_refuses": true,
        "folders": [{ "path": "C:\\f", "line": null, "status": "ok", "status_why": null }],
        "conflicts": [],
        "problems": [{
            "kind": "broken", "item": "x", "via": ["p.yaml"], "items": null,
            "code": "wrong-kind", "args": { "path": "x", "list": "skills" }, "line": null,
        }],
        "candidates": [
            { "path": "a/P.yaml", "kind": "Preset", "code": "preset-cycle", "args": { "path": "p.yaml" } },
            { "path": "gone", "kind": null, "code": null, "args": null },
        ],
    });
    let library = FakeLibrary::answering(Ok(check.clone()));
    let out = call(
        &table(Vec::new(), library),
        "preset.check",
        json!({ "path": "p.yaml", "presets": [], "instructions": [], "skills": [], "settings": [] }),
    )
    .expect("check");
    assert_eq!(out, check);

    let preview = json!({
        "path": "C:\\f",
        "refused": { "path": "C:/f", "code": "folder-path-cli-unsafe", "why": null },
        "loads": [{
            "harness": "codex", "mode": "StreamJson", "predicted": true,
            "set": {
                "loads": [{ "path": "AGENTS.md", "kind": "Instructions" }],
                "omitted": [{ "path": ".codex/skills", "kind": "SkillRoot" }],
                "carried": [],
                "unsure": [{
                    "path": "x.md", "kind": "Rule", "why": "front_matter", "message": "bad", "line": 2,
                }],
                "malformed": [{ "path": "s/SKILL.md", "code": "m", "args": {}, "line": null }],
                "skill_names": [{ "path": "s/SKILL.md", "name": "s" }],
            },
            "unread": "y.md",
        }],
        "truncated": true,
        "skipped": ["deep"],
        "unlisted": null,
    });
    let library = FakeLibrary::answering(Ok(preview.clone()));
    let out = call(
        &table(Vec::new(), library),
        "preset.previewFolder",
        json!({ "folder": "C:/f" }),
    )
    .expect("preview");
    assert_eq!(out, preview);
}

/// `preset.add` and `preset.remove` take exactly one of `items` and `folders`; `preset.add`'s `harness` goes with
/// `items` only. Each mistake is the handler's own argument error — no args, the port never called.
#[test]
fn preset_items_and_folders_are_one_of_and_harness_goes_with_items() {
    let cases = [
        (
            "preset.add",
            json!({ "path": "p.yaml", "items": ["a.md"], "folders": ["C:/f"] }),
        ),
        ("preset.add", json!({ "path": "p.yaml" })),
        (
            "preset.add",
            json!({ "path": "p.yaml", "folders": ["C:/f"], "harness": "claude" }),
        ),
        (
            "preset.remove",
            json!({ "path": "p.yaml", "items": [], "folders": [] }),
        ),
        // ADR-0524 d5: `candidates` takes one of `section` (presets · skills) and `paths`.
        (
            "preset.check",
            json!({ "path": "p.yaml", "candidates": { "section": "skills", "paths": [] } }),
        ),
        (
            "preset.check",
            json!({ "path": "p.yaml", "candidates": {} }),
        ),
        (
            "preset.check",
            json!({ "path": "p.yaml", "candidates": { "section": "instructions" } }),
        ),
        ("preset.remove", json!({ "path": "p.yaml" })),
    ];
    for (name, args) in cases {
        let library = Arc::new(FakeLibrary::default());
        let err = call(&table(Vec::new(), Arc::clone(&library)), name, args.clone())
            .expect_err("refused");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{name} {args}");
        assert!(err.args().is_none(), "{name} {args}");
        assert!(
            library.calls().is_empty(),
            "{name} {args}: the port was called"
        );
    }
}

/// ADR-0524 d5: `candidates.paths` holds at most a selection's 512 paths — 512 reach the port, 513 are refused before it. The
/// counts are the wire contract, written out rather than taken from the constant.
#[test]
fn preset_check_candidate_paths_stop_at_the_selection_cap() {
    let paths = |n: usize| (0..n).map(|i| format!("m/s{i}")).collect::<Vec<_>>();
    let check = json!({ "save_refuses": false, "folders": [], "conflicts": [], "problems": [], "candidates": [] });
    let library = FakeLibrary::answering(Ok(check));
    call(
        &table(Vec::new(), Arc::clone(&library)),
        "preset.check",
        json!({ "path": "p.yaml", "candidates": { "paths": paths(512) } }),
    )
    .expect("at the cap");
    assert_eq!(library.calls().len(), 1);
    let library = Arc::new(FakeLibrary::default());
    let err = call(
        &table(Vec::new(), Arc::clone(&library)),
        "preset.check",
        json!({ "path": "p.yaml", "candidates": { "paths": paths(513) } }),
    )
    .expect_err("over the cap");
    assert_eq!(err.code(), ErrorCode::InvalidArgument);
    assert!(library.calls().is_empty(), "the port was called");
}

/// A blank value is refused before the port is called.
#[test]
fn blank_preset_values_are_refused_before_the_port_is_called() {
    let lists = json!({ "presets": [], "instructions": [], "skills": [], "settings": [] });
    let with_lists = |extra: Value| {
        let mut args = lists.clone();
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        args
    };
    let cases = [
        ("preset.get", json!({ "path": " " })),
        ("preset.check", with_lists(json!({ "path": "" }))),
        ("preset.add", json!({ "path": "", "items": ["a.md"] })),
        (
            "preset.add",
            json!({ "path": "p.yaml", "items": ["a.md"], "harness": " " }),
        ),
        (
            "preset.add",
            json!({ "path": "p.yaml", "items": ["a.md"], "after": "" }),
        ),
        ("preset.remove", json!({ "path": " ", "items": ["a.md"] })),
        (
            "preset.reorder",
            json!({ "path": "p.yaml", "section": "skills", "order": [], "base_rev": " " }),
        ),
        (
            "preset.setHarness",
            json!({ "path": "p.yaml", "items": ["a.md"], "harness": "" }),
        ),
        (
            "preset.save",
            with_lists(json!({ "path": "p.yaml", "base_rev": "" })),
        ),
        ("preset.previewFolder", json!({ "folder": " " })),
        (
            "preset.previewFolder",
            json!({ "folder": "C:/f", "harness": "" }),
        ),
    ];
    for (name, args) in cases {
        let library = Arc::new(FakeLibrary::default());
        let err = call(&table(Vec::new(), Arc::clone(&library)), name, args.clone())
            .expect_err("blank refused");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{name} {args}");
        assert!(
            library.calls().is_empty(),
            "{name} {args}: the port was called"
        );
    }
}

/// A preset refusal maps as every library refusal: the class's code, the reason as `args`, the command in the
/// message.
#[test]
fn a_preset_refusal_maps_onto_its_code_with_the_reason_as_args() {
    let cases = [
        (
            "preset.reorder",
            json!({ "path": "p.yaml", "section": "presets", "order": [], "base_rev": "old" }),
            refused(
                PortClass::Conflict,
                "rev-mismatch",
                json!({ "rev": "new" }),
                None,
            ),
            ErrorCode::Conflict,
        ),
        (
            "preset.save",
            json!({ "path": "p.yaml", "presets": [], "instructions": [], "skills": [], "settings": [] }),
            refused(
                PortClass::InvalidArgument,
                "preset-save-refused",
                json!({ "items": [{ "list": "skills", "path": "x", "code": "wrong-kind" }] }),
                None,
            ),
            ErrorCode::InvalidArgument,
        ),
        (
            "preset.get",
            json!({ "path": "nope.yaml" }),
            refused(
                PortClass::NotFound,
                "not-found",
                json!({ "path": "nope.yaml" }),
                None,
            ),
            ErrorCode::NotFound,
        ),
        (
            "preset.previewFolder",
            json!({ "folder": "C:/f", "harness": "zzz" }),
            refused(
                PortClass::InvalidArgument,
                "harness-tag-unknown",
                json!({ "harness": "zzz" }),
                None,
            ),
            ErrorCode::InvalidArgument,
        ),
    ];
    for (name, args, refusal, code) in cases {
        let PortRefusal::Refused { reason, .. } = &refusal else {
            unreachable!("built refused")
        };
        let mut expected = Map::new();
        put_reason(&mut expected, reason);
        let library = FakeLibrary::answering(Err(refusal));
        let err = call(&table(Vec::new(), library), name, args).expect_err("refused");
        assert_eq!(err.code(), code, "{name}");
        assert_eq!(err.args(), Some(&expected), "{name}");
        assert!(err.message().starts_with(&format!("{name}: ")), "{name}");
    }
}

/// A problem row equals the row `agent.spawn` puts in `args.reasons` (`LaunchBlocked::to_args`) for every kind,
/// apart from the keys `to_args` leaves out, which the row sends as `null`.
#[test]
fn a_problem_row_is_the_launch_block_row_with_absent_keys_as_null() {
    let reason = |line: Option<u32>| Reason {
        code: "c".to_owned(),
        args: json!({ "path": "a.md" }),
        line,
    };
    let reasons = vec![
        BlockReason::Missing {
            item: "a.md".to_owned(),
            via: vec!["p.yaml".to_owned()],
            reason: reason(Some(3)),
        },
        BlockReason::Broken {
            item: "b.md".to_owned(),
            via: vec!["p.yaml".to_owned(), "q.yaml".to_owned()],
            reason: reason(None),
        },
        BlockReason::Conflict {
            reason: reason(None),
            items: vec![
                ("a.md".to_owned(), vec!["p.yaml".to_owned()]),
                ("b.md".to_owned(), vec![]),
            ],
        },
        BlockReason::LibraryUnavailable {
            reason: reason(None),
        },
    ];
    let blocked = crate::launch::LaunchBlocked {
        reasons: reasons.clone(),
        launch_only: Vec::new(),
    };
    let launch_rows = blocked.to_args()["reasons"].clone();
    let launch_rows = launch_rows.as_array().expect("rows");
    assert_eq!(launch_rows.len(), reasons.len());
    for (reason, launch_row) in reasons.into_iter().zip(launch_rows) {
        let row = serde_json::to_value(problem_row(reason)).expect("row");
        let mut row = row.as_object().expect("an object").clone();
        let absent: Vec<String> = row
            .iter()
            .filter(|(key, value)| {
                value.is_null() && !launch_row.as_object().unwrap().contains_key(*key)
            })
            .map(|(key, _)| key.clone())
            .collect();
        for key in &absent {
            row.remove(key);
        }
        assert_eq!(Value::Object(row), *launch_row);
    }
}

/// A folder add's `after` is a folder spelling, so it reaches the port with one layer of quotes off — a quoted
/// anchor would match no listed folder and the folders would land at the end with no word said. An item add's
/// `after` is a library item spelling and reaches it untouched.
#[test]
fn a_folder_adds_anchor_reaches_the_port_unquoted_and_an_item_adds_untouched() {
    let cases = [
        (
            json!({ "path": "p.yaml", "folders": ["D:\\new"], "after": "\"C:\\docs\"" }),
            json!({
                "path": "p.yaml", "entries": { "folders": ["D:\\new"] }, "harness": null,
                "after": "C:\\docs", "root_generation": null,
            }),
        ),
        (
            json!({ "path": "p.yaml", "items": ["a.md"], "after": "\"b.md\"" }),
            json!({
                "path": "p.yaml", "entries": { "items": ["a.md"] }, "harness": null,
                "after": "\"b.md\"", "root_generation": null,
            }),
        ),
    ];
    for (args, given) in cases {
        let library = FakeLibrary::answering(Ok(partial_answer()));
        call(
            &table(Vec::new(), Arc::clone(&library)),
            "preset.add",
            args.clone(),
        )
        .unwrap_or_else(|e| panic!("{args}: {e:?}"));
        assert_eq!(library.calls(), vec![("preset_add", given)], "{args}");
    }
}

// ── agent presets ──

/// The view as the port answers it — every field distinct, so a field carried into another's place fails.
fn port_view(agent: AgentId) -> Value {
    json!({
        "agent_id": agent,
        "default_preset": true,
        "presets": ["P.yaml", "Q.yaml"],
        "cwd": "C:/work/bob",
        "workspace_lock": "conversed",
        "harness": "claude",
        "mode": "StreamJson",
        "base_rev": "b1",
        "takes_presets": true,
        "folders": [{
            "path": "D:\\docs", "via": ["P.yaml"], "line": 4, "status": "unreadable",
            "status_why": "timed out",
        }],
        "conflicts": [{
            "kind": "conflict", "item": null, "via": null,
            "items": [{ "item": "a.md", "via": ["P.yaml"] }], "code": "c", "args": {}, "line": null,
        }],
        "problems": [{
            "kind": "missing", "item": "m.md", "via": ["Q.yaml"], "items": null,
            "code": "not-found", "args": { "path": "m.md" }, "line": 6,
        }],
        "notices": [{ "code": "n", "args": { "names": ["x"] }, "line": null, "text": "t" }],
    })
}

/// The declared view: the port's, with `agent_id` as text and `name` beside it.
fn named_view(agent: AgentId, name: &str) -> Value {
    let mut view = port_view(agent);
    view["agent_id"] = json!(agent.to_string());
    view["name"] = json!(name);
    view
}

/// Every agent-preset verb resolves `target` (a name or an id) and hands the port that agent's id with the values
/// the caller typed — spellings unparsed, `yes` unspecified as `false`.
#[test]
fn each_agent_preset_verb_hands_the_port_the_resolved_id_and_the_values_typed() {
    let (bob, ann) = (AgentId::new_v4(), AgentId::new_v4());
    let attach = json!({ "applied": [], "skipped": [], "view": port_view(bob) });
    let cases: Vec<(&str, Value, Value, &str, Value)> = vec![
        (
            "agent.presets",
            json!({ "target": "bob" }),
            port_view(bob),
            "agent_presets",
            json!({ "agent": bob }),
        ),
        (
            "agent.presets",
            json!({ "target": ann.to_string() }),
            port_view(ann),
            "agent_presets",
            json!({ "agent": ann }),
        ),
        (
            "agent.attachPreset",
            json!({ "target": "bob", "presets": ["R.yaml", "\"S.yaml\""], "after": "P.yaml" }),
            attach.clone(),
            "attach_preset",
            json!({
                "agent": bob, "presets": ["R.yaml", "\"S.yaml\""], "after": "P.yaml",
                "root_generation": null,
            }),
        ),
        (
            "agent.attachPreset",
            json!({ "target": "bob", "presets": [], "root_generation": 7 }),
            attach,
            "attach_preset",
            json!({ "agent": bob, "presets": [], "after": null, "root_generation": 7 }),
        ),
        (
            "agent.detachPreset",
            json!({ "target": "bob", "presets": ["built-in/presets/default.yaml"] }),
            port_view(bob),
            "detach_preset",
            json!({
                "agent": bob, "presets": ["built-in/presets/default.yaml"], "yes": false, "root_generation": null,
            }),
        ),
        (
            "agent.detachPreset",
            json!({ "target": "bob", "presets": ["P.yaml"], "yes": true, "root_generation": 7 }),
            port_view(bob),
            "detach_preset",
            json!({ "agent": bob, "presets": ["P.yaml"], "yes": true, "root_generation": 7 }),
        ),
        (
            "agent.reorderPresets",
            json!({ "target": "bob", "order": ["Q.yaml", "P.yaml"], "base_rev": "b1" }),
            port_view(bob),
            "reorder_presets",
            json!({
                "agent": bob, "order": ["Q.yaml", "P.yaml"], "base_rev": "b1", "root_generation": null,
            }),
        ),
    ];
    for (name, args, answer, method, given) in cases {
        let library = FakeLibrary::answering(Ok(answer));
        let table = table(vec![(bob, "bob"), (ann, "ann")], Arc::clone(&library));
        call(&table, name, args.clone()).unwrap_or_else(|e| panic!("{name} {args}: {e:?}"));
        assert_eq!(library.calls(), vec![(method, given)], "{name} {args}");
    }
}

/// The port answers the agent by id only; every agent-preset answer carries the name the `target` resolution found
/// — also when the caller pointed by id — beside the view as the port built it (ADR-0386 decision 3).
#[test]
fn agent_preset_answers_carry_the_name_the_target_resolution_found() {
    let bob = AgentId::new_v4();
    let flat = [
        ("agent.presets", json!({ "target": "bob" })),
        ("agent.presets", json!({ "target": bob.to_string() })),
        (
            "agent.detachPreset",
            json!({ "target": "bob", "presets": ["P.yaml"] }),
        ),
        (
            "agent.reorderPresets",
            json!({ "target": bob.to_string(), "order": [], "base_rev": "b1" }),
        ),
    ];
    for (name, args) in flat {
        let library = FakeLibrary::answering(Ok(port_view(bob)));
        let out = call(&table(vec![(bob, "bob")], library), name, args.clone())
            .unwrap_or_else(|e| panic!("{name} {args}: {e:?}"));
        assert_eq!(out, named_view(bob, "bob"), "{name} {args}");
    }

    let skipped = json!([{ "item": "M.yaml", "code": "not-found", "args": {}, "line": null }]);
    let library = FakeLibrary::answering(Ok(json!({
        "applied": ["R.yaml"], "skipped": skipped, "view": port_view(bob),
    })));
    let out = call(
        &table(vec![(bob, "bob")], library),
        "agent.attachPreset",
        json!({ "target": "bob", "presets": ["R.yaml", "M.yaml"] }),
    )
    .expect("attach");
    assert_eq!(
        out,
        json!({ "applied": ["R.yaml"], "skipped": skipped, "view": named_view(bob, "bob") })
    );
}

/// TRD 11a (7): `agent.rosterSummary` hands the port the ids of one roster read and names each row from it; a row
/// for an id the roster read does not hold is dropped.
#[test]
fn the_roster_summary_asks_the_port_by_id_and_names_its_rows() {
    let (bob, ann, gone) = (AgentId::new_v4(), AgentId::new_v4(), AgentId::new_v4());
    let row = |id: AgentId, severity: &str| {
        json!({
            "agent_id": id, "backend": "claude", "mode": "StreamJson", "takes_presets": true,
            "severity": severity, "reasons": [], "skipped": [], "omissions": [],
        })
    };
    let library = FakeLibrary::answering(Ok(json!([
        row(bob, "none"),
        row(ann, "warning"),
        row(gone, "none")
    ])));
    let out = call(
        &table(vec![(bob, "bob"), (ann, "ann")], Arc::clone(&library)),
        "agent.rosterSummary",
        json!({}),
    )
    .expect("reads");

    assert_eq!(
        library.calls(),
        vec![("roster_summary", json!({ "agents": [bob, ann] }))]
    );
    let names: Vec<(&str, &str)> = out["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap(),
                row["severity"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(names, [("bob", "none"), ("ann", "warning")]);
}

/// TRD 11a (7): `agent.launchBlocks` resolves `target` and answers the port's rows under the agent's name.
#[test]
fn launch_blocks_resolve_the_target_and_answer_the_ports_rows() {
    let bob = AgentId::new_v4();
    let reason = json!({
        "kind": "broken", "item": "working-folder:/w", "via": [], "items": null,
        "code": "codex-working-folder-unsafe", "args": { "cwd": "/w" }, "line": null,
    });
    let library = FakeLibrary::answering(Ok(json!([reason])));
    let out = call(
        &table(vec![(bob, "bob")], Arc::clone(&library)),
        "agent.launchBlocks",
        json!({ "target": "bob" }),
    )
    .expect("reads");

    assert_eq!(
        library.calls(),
        vec![("launch_blocks", json!({ "agent": bob }))]
    );
    assert_eq!(
        out,
        json!({ "agent_id": bob.to_string(), "name": "bob", "reasons": [reason] })
    );
}

/// `preset.harnessTags` answers the harness ids the doors accept, in registry order (ADR-0441).
#[test]
fn harness_tags_answer_the_registry_words() {
    let out = call(
        &table(Vec::new(), FakeLibrary::answering(Ok(json!({})))),
        "preset.harnessTags",
        json!({}),
    )
    .expect("reads");
    let words = door_ids(&crate::backend::stand_in::StandInHarnesses);
    assert_eq!(out, json!({ "tags": words }));
    assert!(!words.is_empty());
}

/// A `target` that points at no agent, or at several, is the resolver's refusal (NOT_FOUND · CONFLICT, the
/// candidates in the text); a blank one or a blank `base_rev` / `after` is an argument error — the port is never
/// called.
#[test]
fn an_agent_preset_target_that_resolves_to_no_one_agent_is_refused_before_the_port() {
    let (bob, twin_a, twin_b) = (AgentId::new_v4(), AgentId::new_v4(), AgentId::new_v4());
    let roster = vec![(bob, "bob"), (twin_a, "twin"), (twin_b, "twin")];
    let cases = [
        (
            "agent.presets",
            json!({ "target": "nobody" }),
            ErrorCode::NotFound,
        ),
        (
            "agent.presets",
            json!({ "target": "twin" }),
            ErrorCode::Conflict,
        ),
        (
            "agent.attachPreset",
            json!({ "target": "nobody", "presets": ["P.yaml"] }),
            ErrorCode::NotFound,
        ),
        (
            "agent.detachPreset",
            json!({ "target": "twin", "presets": ["P.yaml"] }),
            ErrorCode::Conflict,
        ),
        (
            "agent.reorderPresets",
            json!({ "target": "nobody", "order": [], "base_rev": "b1" }),
            ErrorCode::NotFound,
        ),
        (
            "agent.presets",
            json!({ "target": " " }),
            ErrorCode::InvalidArgument,
        ),
        (
            "agent.attachPreset",
            json!({ "target": "bob", "presets": ["P.yaml"], "after": "" }),
            ErrorCode::InvalidArgument,
        ),
        (
            "agent.detachPreset",
            json!({ "target": "", "presets": ["P.yaml"] }),
            ErrorCode::InvalidArgument,
        ),
        (
            "agent.reorderPresets",
            json!({ "target": "bob", "order": [], "base_rev": " " }),
            ErrorCode::InvalidArgument,
        ),
    ];
    for (name, args, code) in cases {
        let library = Arc::new(FakeLibrary::default());
        let err = call(
            &table(roster.clone(), Arc::clone(&library)),
            name,
            args.clone(),
        )
        .expect_err("refused");
        assert_eq!(err.code(), code, "{name} {args}");
        assert!(
            library.calls().is_empty(),
            "{name} {args}: the port was called"
        );
    }
}

/// An agent-preset refusal maps as every library refusal: the class's code (`profile-edit-unavailable` the one
/// `INTERNAL`), the reason as `args`, the command in the message; a store error as a registry-writing command.
#[test]
fn an_agent_preset_refusal_maps_onto_its_code_with_the_reason_as_args() {
    let bob = AgentId::new_v4();
    let cases = [
        (
            "agent.detachPreset",
            json!({ "target": "bob", "presets": ["built-in/presets/default.yaml"] }),
            refused(
                PortClass::Conflict,
                "default-preset-detach",
                json!({ "agent": bob.to_string() }),
                None,
            ),
            ErrorCode::Conflict,
        ),
        (
            "agent.reorderPresets",
            json!({ "target": "bob", "order": [], "base_rev": "old" }),
            refused(
                PortClass::Conflict,
                "rev-mismatch",
                json!({ "rev": "new" }),
                None,
            ),
            ErrorCode::Conflict,
        ),
        (
            "agent.attachPreset",
            json!({ "target": "bob", "presets": ["P.yaml"] }),
            refused(
                PortClass::Internal,
                "profile-edit-unavailable",
                json!({}),
                None,
            ),
            ErrorCode::Internal,
        ),
        (
            "agent.presets",
            json!({ "target": "bob" }),
            refused(
                PortClass::NotFound,
                "not-found",
                json!({ "agent": bob.to_string() }),
                None,
            ),
            ErrorCode::NotFound,
        ),
    ];
    for (name, args, refusal, code) in cases {
        let PortRefusal::Refused { reason, .. } = &refusal else {
            unreachable!("built refused")
        };
        let mut expected = Map::new();
        put_reason(&mut expected, reason);
        let library = FakeLibrary::answering(Err(refusal));
        let err = call(&table(vec![(bob, "bob")], library), name, args).expect_err("refused");
        assert_eq!(err.code(), code, "{name}");
        assert_eq!(err.args(), Some(&expected), "{name}");
        assert!(err.message().starts_with(&format!("{name}: ")), "{name}");
    }

    let library = FakeLibrary::answering(Err(PortRefusal::Store(StoreError::Io(
        std::io::Error::other("disk full"),
    ))));
    let err = call(
        &table(vec![(bob, "bob")], library),
        "agent.attachPreset",
        json!({ "target": "bob", "presets": ["P.yaml"] }),
    )
    .expect_err("refused");
    assert_eq!(err.code(), ErrorCode::Internal);
    assert!(err.args().is_none());
}

fn move_answer(agents: Vec<AgentId>) -> Value {
    json!({
        "items": [
            {
                "path": "a.md", "status": "done", "to": "rules/a.md",
                "trashed": [{ "mount": "library", "bundle": "b1", "path": "rules/a.md" }],
                "original": null,
                "left": [{ "path": "rules/x", "code": "name-exists", "args": { "path": "rules/x" }, "line": null }],
                "code": null, "args": null,
            },
            {
                "path": "c.md", "status": "skipped", "to": null, "trashed": [], "original": null, "left": [],
                "code": "in-place", "args": {},
            },
        ],
        "mapping": [{ "from": "library/a.md", "to": "library/rules/a.md", "exact": false }],
        "detached": ["library/s/SKILL.md"],
        "detached_exact": ["library/s"],
        "written": ["library/p.yaml"],
        "skipped": [{ "path": "library/q.yaml", "code": "yaml-syntax", "args": {}, "line": 2 }],
        "trees": [{ "mount": "library", "git": true, "top": "C:/lib" }],
        "agents": agents,
        "stopped": null,
        "unfixed": null,
        "new_agent_preset": { "preset": "library/rules/a.md", "set": true },
    })
}

fn delete_answer(agents: Vec<AgentId>) -> Value {
    json!({
        "items": [{
            "path": "a.md", "status": "done",
            "trashed": { "mount": "library", "bundle": "b1", "path": "a.md" },
            "code": null, "args": null,
        }],
        "detached": ["library/a.md"],
        "detached_exact": ["library/h"],
        "written": ["library/p.yaml"],
        "skipped": [],
        "agents": agents,
        "stopped": {
            "path": null, "code": "profile-store-refused", "args": { "why": "w" }, "message": "m",
        },
        "unfixed": { "presets": ["library/z.yaml"], "agents": agents, "new_agent_preset": true },
        "new_agent_preset": { "preset": "built-in/presets/default.yaml", "set": false },
    })
}

fn delete_plan_answer() -> Value {
    json!({
        "items": [
            {
                "path": "library/a.md", "would": "delete", "reason": null,
                "plan": {
                    "presets": ["library/p.yaml"], "agents": [{ "id": "x", "name": "bob" }],
                    "new_agent_preset": {
                        "path": "library/a.md", "detach_resets_to": "built-in/presets/default.yaml",
                    },
                    "default_slot": [{ "id": "y", "name": "ann" }], "new_agent_preset_unset": true,
                    "roles": [{ "role": "priming", "path": "built-in/priming/default.md" }],
                },
            },
            {
                "path": "library/d/x.md", "would": "skip",
                "reason": { "code": "inside-given-folder", "args": { "folder": "library/d" }, "line": null },
                "plan": null,
            },
        ],
        "plan": {
            "presets": [], "agents": [], "new_agent_preset": null, "default_slot": [],
            "new_agent_preset_unset": false, "roles": [],
        },
        "plan_digest": "d4",
    })
}

/// ADR-0419: every file verb hands the port exactly the values the caller typed — library paths and trash rows
/// untouched, omitted options as their stated defaults, an `on_conflict` word typed in another case as the declared
/// spelling.
#[test]
fn each_file_verb_hands_the_port_the_values_the_caller_typed() {
    let row =
        json!({ "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "rules/a.md" });
    let cases: Vec<(&str, Value, Value, &str, Value)> = vec![
        (
            "library.move",
            json!({ "paths": ["a.md", "\"b c.md\""], "to_folder": "library/rules" }),
            move_answer(Vec::new()),
            "move_items",
            json!({
                "paths": ["a.md", "\"b c.md\""], "to_folder": "library/rules", "on_conflict": null,
                "yes": false, "detach_refs": false, "plan_digest": null, "root_generation": null,
            }),
        ),
        (
            "library.move",
            json!({
                "paths": ["a.md"], "to_folder": "library/rules", "on_conflict": "keepboth", "yes": true,
                "detach_refs": true, "plan_digest": "d1", "root_generation": 7,
            }),
            move_answer(Vec::new()),
            "move_items",
            json!({
                "paths": ["a.md"], "to_folder": "library/rules", "on_conflict": "KeepBoth",
                "yes": true, "detach_refs": true, "plan_digest": "d1", "root_generation": 7,
            }),
        ),
        (
            "library.rename",
            json!({ "path": "library/a.md", "name": "b.md" }),
            move_answer(Vec::new()),
            "rename",
            json!({
                "path": "library/a.md", "name": "b.md", "yes": false, "detach_refs": false,
                "plan_digest": null, "root_generation": null,
            }),
        ),
        (
            "library.rename",
            json!({
                "path": "library/s/SKILL.md", "name": "notes.md", "yes": true, "detach_refs": true,
                "plan_digest": "d2", "root_generation": 3,
            }),
            move_answer(Vec::new()),
            "rename",
            json!({
                "path": "library/s/SKILL.md", "name": "notes.md", "yes": true, "detach_refs": true,
                "plan_digest": "d2", "root_generation": 3,
            }),
        ),
        (
            "library.copy",
            json!({ "paths": ["built-in/presets/default.yaml"], "to_folder": "library" }),
            json!({ "items": [] }),
            "copy_items",
            json!({
                "paths": ["built-in/presets/default.yaml"], "to_folder": "library", "on_conflict": null,
                "root_generation": null,
            }),
        ),
        (
            "library.copy",
            json!({
                "paths": ["library/a.md"], "to_folder": "library/b", "on_conflict": "Overwrite",
                "root_generation": 4,
            }),
            json!({ "items": [] }),
            "copy_items",
            json!({
                "paths": ["library/a.md"], "to_folder": "library/b", "on_conflict": "Overwrite",
                "root_generation": 4,
            }),
        ),
        (
            "library.delete",
            json!({ "paths": ["library/a.md"] }),
            delete_answer(Vec::new()),
            "delete",
            json!({
                "paths": ["library/a.md"], "yes": false, "detach_refs": false, "plan_digest": null,
                "root_generation": null,
            }),
        ),
        (
            "library.delete",
            json!({
                "paths": ["library/a.md", "library/d"], "yes": true, "detach_refs": true,
                "plan_digest": "d3", "root_generation": 9,
            }),
            delete_answer(Vec::new()),
            "delete",
            json!({
                "paths": ["library/a.md", "library/d"], "yes": true, "detach_refs": true,
                "plan_digest": "d3", "root_generation": 9,
            }),
        ),
        (
            "library.deletePlan",
            json!({ "paths": ["library/a.md", "\"b c.md\""] }),
            delete_plan_answer(),
            "plan_delete",
            json!({ "paths": ["library/a.md", "\"b c.md\""], "root_generation": null }),
        ),
        (
            "library.deletePlan",
            json!({ "paths": [], "root_generation": 9 }),
            delete_plan_answer(),
            "plan_delete",
            json!({ "paths": [], "root_generation": 9 }),
        ),
        (
            "library.listTrash",
            json!({}),
            json!({ "mounts": [] }),
            "list_trash",
            Value::Null,
        ),
        (
            "library.restore",
            json!({ "rows": [row.clone()] }),
            json!({ "items": [] }),
            "restore",
            json!({ "rows": [row.clone()], "keep_both": false, "root_generation": null }),
        ),
        (
            "library.restore",
            json!({ "rows": [row.clone()], "keep_both": true, "root_generation": 2 }),
            json!({ "items": [] }),
            "restore",
            json!({ "rows": [row.clone()], "keep_both": true, "root_generation": 2 }),
        ),
        (
            "library.restoreDefault",
            json!({ "path": "built-in/presets/default.yaml", "root_generation": 3 }),
            json!({ "path": "built-in/presets/default.yaml", "trashed": row.clone(), "restored": true }),
            "restore_default",
            json!({ "path": "built-in/presets/default.yaml", "root_generation": 3 }),
        ),
        (
            "library.restoreDeletedDefaults",
            json!({}),
            json!({ "restored": ["built-in/presets/default.yaml"], "skipped": [] }),
            "restore_deleted_defaults",
            json!({ "root_generation": null }),
        ),
        (
            "library.emptyTrash",
            json!({ "rows": [row.clone()] }),
            json!({ "rows": [], "bundles": [] }),
            "empty_trash",
            json!({ "bundles": [], "rows": [row.clone()] }),
        ),
        (
            "library.emptyTrash",
            json!({
                "bundles": [{ "mount": "library", "bundle": "20261123T081500Z-abc123", "rows": ["rules/a.md", "d"] }],
            }),
            json!({ "rows": [], "bundles": [] }),
            "empty_trash",
            json!({
                "bundles": [{ "mount": "library", "bundle": "20261123T081500Z-abc123", "rows": ["rules/a.md", "d"] }],
                "rows": [],
            }),
        ),
        // Neither given reaches the port as two empty lists — `nothing-to-empty` is the service's to refuse.
        (
            "library.emptyTrash",
            json!({}),
            json!({ "rows": [], "bundles": [] }),
            "empty_trash",
            json!({ "bundles": [], "rows": [] }),
        ),
    ];
    for (name, args, answer, method, expected) in cases {
        let library = FakeLibrary::answering(Ok(answer));
        call(&table(Vec::new(), Arc::clone(&library)), name, args.clone())
            .unwrap_or_else(|e| panic!("{name} {args}: {e:?}"));
        assert_eq!(library.calls(), [(method, expected)], "{name} {args}");
    }
}

/// ADR-0419: a move, a rename and a delete answer the port's rows unchanged, with the agents named from one roster
/// read and an id the roster no longer holds dropped; a copy, a delete's preview (its agents named by the library), the
/// trash view, a restore and an emptying are carried as built.
#[test]
fn file_answers_are_carried_with_the_agents_named_from_the_roster() {
    let (bob, ann, gone) = (AgentId::new_v4(), AgentId::new_v4(), AgentId::new_v4());
    let roster = || vec![(bob, "bob"), (ann, "ann")];
    let named = json!([
        { "id": ann.to_string(), "name": "ann" },
        { "id": bob.to_string(), "name": "bob" },
    ]);
    for (name, args) in [
        (
            "library.move",
            json!({ "paths": ["a.md"], "to_folder": "library/rules" }),
        ),
        (
            "library.rename",
            json!({ "path": "library/a.md", "name": "b.md" }),
        ),
    ] {
        let library = FakeLibrary::answering(Ok(move_answer(vec![ann, gone, bob])));
        let out = call(&table(roster(), library), name, args).expect("answer");
        let mut expected = move_answer(Vec::new());
        expected["agents"] = named.clone();
        assert_eq!(out, expected, "{name}");
    }

    let library = FakeLibrary::answering(Ok(delete_answer(vec![gone, ann, bob])));
    let out = call(
        &table(roster(), library),
        "library.delete",
        json!({ "paths": ["library/a.md"] }),
    )
    .expect("delete");
    let mut expected = delete_answer(Vec::new());
    expected["unfixed"]["agents"] = named.clone();
    expected["agents"] = named;
    assert_eq!(out, expected);

    let copied = json!({ "items": [{
        "path": "a.md", "status": "skipped", "to": null, "trashed": [],
        "code": "name-taken-during-copy",
        "args": { "path": "library/b/a.md", "staging_row": { "mount": "library", "bundle": "b", "path": "x" } },
    }] });
    let trash = json!({ "mounts": [
        { "mount": "team", "problem": { "code": "trash-unusable", "args": { "mount": "team", "why": "w" } }, "bundles": [] },
        { "mount": "library", "problem": null, "bundles": [{
            "bundle": "20261123T081500Z-abc123", "deleted_at": "2026-11-23T08:15:00Z", "source": "record",
            "why": null, "trouble": null,
            "rows": [{
                "path": "a.md", "original": "library/a.md", "kind": "root", "state": "present",
                "entry": "file", "why": null, "staging": false, "intended": null, "restorable": true,
            }],
        }] },
    ] });
    let restored = json!({ "items": [{
        "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "a.md", "status": "conflict",
        "to": null, "code": "name-exists", "args": { "path": "library/a.md" },
    }] });
    let emptied = json!({
        "rows": [
            { "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "a.md", "outcome": "gone", "code": null, "args": null },
            {
                "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "d", "outcome": "remaining",
                "code": "library-write-failed", "args": { "path": "d/x.md", "os_error": 5 },
            },
        ],
        "bundles": [
            { "mount": "library", "bundle": "20261123T081500Z-abc123", "outcome": "remaining", "untouched": null },
            {
                "mount": "team", "bundle": "20261123T081500Z-def456", "outcome": "remaining",
                "untouched": { "code": "library-unavailable", "args": { "mount": "team", "message": "m" } },
            },
        ],
    });
    for (name, args, answer) in [
        (
            "library.copy",
            json!({ "paths": ["library/a.md"], "to_folder": "library/b" }),
            copied,
        ),
        (
            "library.deletePlan",
            json!({ "paths": ["library/a.md"] }),
            delete_plan_answer(),
        ),
        ("library.listTrash", json!({}), trash),
        (
            "library.restore",
            json!({ "rows": [{ "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "a.md" }] }),
            restored,
        ),
        (
            "library.emptyTrash",
            json!({ "rows": [{ "mount": "library", "bundle": "20261123T081500Z-abc123", "path": "a.md" }] }),
            emptied,
        ),
    ] {
        let library = FakeLibrary::answering(Ok(answer.clone()));
        let out = call(&table(roster(), library), name, args).expect("answer");
        assert_eq!(out, answer, "{name}");
    }
}

/// ADR-0419: a file verb's refusal maps as every library refusal does — the plan, its digest and the forms of a
/// `delete-unconfirmed`, `skill-unconfirmed` or `hook-unconfirmed`, and the stagings a refusal met after copying names, reach the caller
/// untouched in `args.args`, the message naming the command; an emptying of nothing is INVALID_ARGUMENT.
#[test]
fn a_file_refusal_carries_its_plan_forms_and_stagings_untouched() {
    let plan = json!({
        "plan": { "presets": ["library/p.yaml"], "agents": [{ "id": "x", "name": "bob" }] },
        "plan_digest": "d",
        "forms": {
            "keep": { "yes": true },
            "detach": { "yes": true, "detach_refs": true, "plan_digest": "d" },
        },
    });
    let stagings = json!({
        "current": 8,
        "stagings": [{ "staging_row": { "mount": "library", "bundle": "b", "path": "x" } }],
    });
    let cases = [
        (
            "library.delete",
            json!({ "paths": ["library/a.md"] }),
            refused(
                PortClass::Conflict,
                "delete-unconfirmed",
                plan.clone(),
                None,
            ),
            ErrorCode::Conflict,
        ),
        (
            "library.move",
            json!({ "paths": ["library/s/SKILL.md"], "to_folder": "library" }),
            refused(PortClass::Conflict, "skill-unconfirmed", plan.clone(), None),
            ErrorCode::Conflict,
        ),
        (
            "library.rename",
            json!({ "path": "library/s/SKILL.md", "name": "x.md" }),
            refused(PortClass::Conflict, "skill-unconfirmed", plan, None),
            ErrorCode::Conflict,
        ),
        (
            "library.copy",
            json!({ "paths": ["library/a.md"], "to_folder": "team" }),
            refused(PortClass::Conflict, "root-generation-stale", stagings, None),
            ErrorCode::Conflict,
        ),
        (
            "library.deletePlan",
            json!({ "paths": ["library/a.md"], "root_generation": 7 }),
            refused(
                PortClass::Conflict,
                "root-generation-stale",
                json!({ "given": 7, "current": 8 }),
                None,
            ),
            ErrorCode::Conflict,
        ),
        (
            "library.move",
            json!({ "paths": ["library/a.md"], "to_folder": "library/.x" }),
            refused(
                PortClass::InvalidArgument,
                "item-path-invalid",
                json!({ "path": "library/.x", "why": "a dot or temp name" }),
                None,
            ),
            ErrorCode::InvalidArgument,
        ),
        (
            "library.restore",
            json!({ "rows": [] }),
            refused(
                PortClass::Unavailable,
                "library-unavailable",
                json!({ "message": "m" }),
                None,
            ),
            ErrorCode::Conflict,
        ),
        (
            "library.listTrash",
            json!({}),
            refused(
                PortClass::Unavailable,
                "library-unavailable",
                json!({ "message": "m" }),
                None,
            ),
            ErrorCode::Conflict,
        ),
        (
            "library.emptyTrash",
            json!({}),
            refused(
                PortClass::InvalidArgument,
                "nothing-to-empty",
                json!({}),
                None,
            ),
            ErrorCode::InvalidArgument,
        ),
        (
            "library.emptyTrash",
            json!({ "rows": [] }),
            refused(
                PortClass::Unavailable,
                "library-unavailable",
                json!({ "message": "m" }),
                None,
            ),
            ErrorCode::Conflict,
        ),
    ];
    for (name, args, refusal, code) in cases {
        let PortRefusal::Refused { reason, .. } = &refusal else {
            unreachable!("built refused")
        };
        let mut expected = Map::new();
        put_reason(&mut expected, reason);
        let library = FakeLibrary::answering(Err(refusal));
        let err = call(&table(Vec::new(), library), name, args).expect_err("refused");
        assert_eq!(err.code(), code, "{name}");
        assert_eq!(err.args(), Some(&expected), "{name}");
        assert!(err.message().starts_with(&format!("{name}: ")), "{name}");
    }
}

/// ADR-0419: a blank `to_folder`, `path`, `name` or `plan_digest` is refused before the port is called.
#[test]
fn blank_file_values_are_refused_before_the_port_is_called() {
    let cases = [
        (
            "library.move",
            json!({ "paths": ["a.md"], "to_folder": " " }),
        ),
        (
            "library.move",
            json!({ "paths": ["a.md"], "to_folder": "library", "plan_digest": "" }),
        ),
        ("library.rename", json!({ "path": "", "name": "b.md" })),
        (
            "library.rename",
            json!({ "path": "library/a.md", "name": " " }),
        ),
        (
            "library.rename",
            json!({ "path": "library/a.md", "name": "b.md", "plan_digest": " " }),
        ),
        (
            "library.copy",
            json!({ "paths": ["a.md"], "to_folder": "" }),
        ),
        (
            "library.delete",
            json!({ "paths": ["library/a.md"], "plan_digest": "" }),
        ),
    ];
    for (name, args) in cases {
        let library = Arc::new(FakeLibrary::default());
        let err = call(&table(Vec::new(), Arc::clone(&library)), name, args.clone())
            .expect_err("blank refused");
        assert_eq!(err.code(), ErrorCode::InvalidArgument, "{name} {args}");
        assert!(
            library.calls().is_empty(),
            "{name} {args}: the port was called"
        );
    }
}

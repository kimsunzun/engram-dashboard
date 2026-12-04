//! Golden of the settings view (`SettingsView` → the 13 WIT `settings-*` exports): every answer of the native claude
//! and codex views — what a mode loads, skill names, folder and working-folder guards, notice codes, folder load sets
//! (folder listings with odd entries, front-matter quirks), the skill format check, the codex `-c` guard and the command
//! line budget with the hook assembly, the native skill roots and root walks. Pinned before the policy moves into the
//! built-in plugin guest, whose tests replay `fixtures/harness-golden/settings.json` and must answer the same.
//!
//! Front matter: the view parses YAML only through the caller's `FrontMatterParser`. Each case carries the parser's
//! answer for every (call, text) the view asked (`front_matter`), and the replay answers from that list — so the golden
//! pins the view's own rules (fences, BOM, CRLF, dashes, blank bodies, the codex repair) on recorded parser answers.
//! The answers were made by a small stand-in parser (`toy_yaml` below), not the host's YAML parser: parity of a
//! guest's own YAML parser with the host's is not covered here.
//!
//! Replay = `settings_match_the_golden`; regenerate with the ignored `regenerate_settings_golden` only for an intended
//! native change.
// ADR-0359
// ADR-0420
// ADR-0441

mod harness_golden;

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use engram_dashboard_agent::backend::hooks::HookRef;
use engram_dashboard_agent::backend::native::NativeHarnesses;
use engram_dashboard_agent::backend::settings_check::{
    CommandLine, ConfigOrigin, FolderEntry, FolderLoadKind, FolderLoadSet, FrontMatterError,
    FrontMatterParser, InstructionLoad, NativePlaces, PathsFrontMatter, SkillFormat,
    SkillFrontMatter, SkillMetadata, SubagentFrontMatter, UnsureWhy,
};
use engram_dashboard_agent::backend::{CallCtx, SettingsView};
use engram_dashboard_agent::harness_lookup::HarnessLookup;
use engram_dashboard_agent::launch::Reason;
use engram_dashboard_agent::profile::AgentOutputFormat;
use engram_dashboard_platform::os::windows_paths;
use harness_golden::{
    assert_header, assert_replay, assert_same_cases, at, fill, fill_text, read_fixture,
    regenerate_requested, write_fixture, GoldenFile, Norm, Replay,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

const NAME: &str = "settings.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Case {
    id: String,
    input: Input,
    expected: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Mode {
    Terminal,
    Chat,
}

impl Mode {
    fn native(self) -> AgentOutputFormat {
        match self {
            Mode::Terminal => AgentOutputFormat::Terminal,
            Mode::Chat => AgentOutputFormat::StreamJson,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Input {
    harness: String,
    #[serde(flatten)]
    call: Call,
}

/// One settings call, named as its WIT export; the fields are the export's arguments.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "call", rename_all = "kebab-case")]
enum Call {
    SettingsLoads {
        mode: Mode,
    },
    SettingsAcceptsSkillName {
        name: String,
        mode: Mode,
    },
    SettingsFolderEntryBlocks {
        folder: String,
    },
    SettingsWorkingFolderBlocks {
        cwd: String,
        mode: Mode,
    },
    SettingsNoticeCodes {
        mode: Mode,
    },
    SettingsFolderListingAtLaunch {
        mode: Mode,
    },
    SettingsFolderLoadSet {
        folder: Listing,
        mode: Mode,
    },
    SettingsSkillFormat {
        file_name: String,
        folder_name: String,
        text: String,
        mode: Mode,
        #[serde(default)]
        front_matter: Vec<Answer>,
    },
    SettingsCommandLineArgs {
        raw: Value,
    },
    SettingsCommandLineFits {
        line: Line,
    },
    SettingsInstructionsAppend {
        mode: Mode,
    },
    SettingsNativeSkillRoots {
        places: Places,
        mode: Mode,
    },
    SettingsRootSkills {
        root: Listing,
    },
}

/// A folder as the host read it (WIT `folder-listing`), plus the parser answers the view asked for.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Listing {
    entries: Vec<Entry>,
    texts: Vec<FileText>,
    #[serde(default)]
    front_matter: Vec<Answer>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Entry {
    File(String),
    UnenteredLink(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FileText {
    path: String,
    text: TextOrError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TextOrError {
    Ok(String),
    Err(String),
}

/// One parser answer: the call (`paths` · `subagent` · `skill` · `is_yaml_value`), the front-matter text it got,
/// and what it answered (`{"ok": …}` / `{"err": {message, line}}`, a bool for `is_yaml_value`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Answer {
    call: String,
    text: String,
    answer: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Line {
    mode: Mode,
    cwd: String,
    #[serde(default)]
    extra_args: Vec<String>,
    #[serde(default)]
    config_args: Vec<String>,
    #[serde(default)]
    config_origins: Vec<Origin>,
    #[serde(default)]
    hooks: Vec<Hook>,
    #[serde(default)]
    instructions: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Origin {
    source: String,
    line: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Hook {
    path: String,
    dir: String,
    definition: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Places {
    home: String,
    cwd: String,
    /// The env the agent's process would see; a name not listed is unset.
    env: Vec<(String, String)>,
}

// ── the parser seam ──────────────────────────────────────────────────────────

/// Answers from the case's list (replay), or from [`toy_yaml`] while recording every answer given (regenerate).
struct ScriptedParser {
    answers: RefCell<Vec<Answer>>,
    record: bool,
}

impl ScriptedParser {
    fn replay(answers: &[Answer]) -> Self {
        Self {
            answers: RefCell::new(answers.to_vec()),
            record: false,
        }
    }

    fn recording() -> Self {
        Self {
            answers: RefCell::new(Vec::new()),
            record: true,
        }
    }

    fn answer(&self, call: &str, text: &str) -> Value {
        if let Some(found) = self
            .answers
            .borrow()
            .iter()
            .find(|a| a.call == call && a.text == text)
        {
            return found.answer.clone();
        }
        assert!(
            self.record,
            "the case has no front-matter answer for {call} of {text:?}"
        );
        let answer = toy_yaml::answer(call, text);
        self.answers.borrow_mut().push(Answer {
            call: call.to_owned(),
            text: text.to_owned(),
            answer: answer.clone(),
        });
        answer
    }

    fn typed<T>(
        &self,
        call: &str,
        text: &str,
        ok: impl FnOnce(&Value) -> T,
    ) -> Result<T, FrontMatterError> {
        let answer = self.answer(call, text);
        if let Some(value) = answer.get("ok") {
            return Ok(ok(value));
        }
        let err = &answer["err"];
        Err(FrontMatterError {
            message: err["message"].as_str().unwrap_or_default().to_owned(),
            line: err["line"].as_u64().map(|l| l as u32),
        })
    }
}

fn opt_value(value: &Value) -> Option<Value> {
    (!value.is_null()).then(|| value.clone())
}

fn opt_string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

impl FrontMatterParser for ScriptedParser {
    fn paths(&self, text: &str) -> Result<PathsFrontMatter, FrontMatterError> {
        self.typed("paths", text, |v| PathsFrontMatter {
            paths: opt_value(&v["paths"]),
        })
    }

    fn subagent(&self, text: &str) -> Result<SubagentFrontMatter, FrontMatterError> {
        self.typed("subagent", text, |v| SubagentFrontMatter {
            name: opt_value(&v["name"]),
            description: opt_value(&v["description"]),
            has_hooks: v["has_hooks"].as_bool().unwrap_or_default(),
            has_pre_tool_use: v["has_pre_tool_use"].as_bool().unwrap_or_default(),
            has_permission_request: v["has_permission_request"].as_bool().unwrap_or_default(),
            other: v["other"].as_object().cloned().unwrap_or_default(),
        })
    }

    fn skill(&self, text: &str) -> Result<SkillFrontMatter, FrontMatterError> {
        self.typed("skill", text, |v| SkillFrontMatter {
            name: opt_string(&v["name"]),
            description: opt_string(&v["description"]),
            metadata: SkillMetadata {
                short_description: opt_string(&v["short_description"]),
            },
        })
    }

    fn is_yaml_value(&self, text: &str) -> bool {
        self.answer("is_yaml_value", text)
            .as_bool()
            .unwrap_or_default()
    }
}

/// The stand-in YAML parser that made the recorded answers — a small subset: `key: value` lines, plain / quoted /
/// flow scalars, an indented block list or map under an empty value, `|` / `>` block scalars, comments. It refuses
/// what YAML refuses in the cases here (a line without `:`, a plain value holding `: `, a value starting with `@` or a
/// backtick, an unclosed quote or flow collection, a duplicate key), with the line in the text, from 1.
mod toy_yaml {
    use serde_json::{json, Map, Value};

    type Failure = (String, u32);

    pub fn answer(call: &str, text: &str) -> Value {
        if call == "is_yaml_value" {
            return json!(scalar(text.trim(), 1).is_ok());
        }
        let map = match document(text) {
            Ok(map) => map,
            Err((message, line)) => return json!({"err": {"message": message, "line": line}}),
        };
        let ok = match call {
            "paths" => json!({"paths": map.get("paths").cloned().unwrap_or(Value::Null)}),
            "subagent" => {
                let mut other = map.clone();
                for key in [
                    "name",
                    "description",
                    "hooks",
                    "PreToolUse",
                    "PermissionRequest",
                ] {
                    other.remove(key);
                }
                json!({
                    "name": map.get("name").cloned().unwrap_or(Value::Null),
                    "description": map.get("description").cloned().unwrap_or(Value::Null),
                    "has_hooks": map.contains_key("hooks"),
                    "has_pre_tool_use": map.contains_key("PreToolUse"),
                    "has_permission_request": map.contains_key("PermissionRequest"),
                    "other": other,
                })
            }
            "skill" => {
                let text_field = |key: &str| match map.get(key) {
                    None | Some(Value::Null) => Ok(Value::Null),
                    Some(Value::String(s)) => Ok(json!(s)),
                    Some(other) => Err(format!("{key}: invalid type: {other}, expected a string")),
                };
                let short = match map.get("metadata") {
                    None | Some(Value::Null) => Ok(Value::Null),
                    Some(Value::Object(m)) => match m.get("short-description") {
                        None | Some(Value::Null) => Ok(Value::Null),
                        Some(Value::String(s)) => Ok(json!(s)),
                        Some(other) => Err(format!(
                            "short-description: invalid type: {other}, expected a string"
                        )),
                    },
                    Some(other) => Err(format!("metadata: invalid type: {other}, expected a map")),
                };
                match (text_field("name"), text_field("description"), short) {
                    (Ok(name), Ok(description), Ok(short)) => {
                        json!({"name": name, "description": description, "short_description": short})
                    }
                    (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                        return json!({"err": {"message": e, "line": 1}})
                    }
                }
            }
            other => panic!("unknown parser call {other}"),
        };
        json!({ "ok": ok })
    }

    fn indent(line: &str) -> usize {
        line.len() - line.trim_start_matches(' ').len()
    }

    fn strip_comment(value: &str) -> &str {
        match value.find(" #") {
            Some(at) => value[..at].trim_end(),
            None if value.starts_with('#') => "",
            None => value,
        }
    }

    fn document(text: &str) -> Result<Map<String, Value>, Failure> {
        let lines: Vec<&str> = text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        let mut map = Map::new();
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let number = i as u32 + 1;
            i += 1;
            if line.trim().is_empty() || line.trim_start().starts_with('#') {
                continue;
            }
            if indent(line) > 0 {
                return Err(("bad indentation of a mapping entry".to_owned(), number));
            }
            let (key, value) = entry(line, number)?;
            let parsed = if value.is_empty() {
                let mut block = Vec::new();
                while i < lines.len() && (lines[i].trim().is_empty() || indent(lines[i]) > 0) {
                    if !lines[i].trim().is_empty() {
                        block.push((lines[i].trim(), i as u32 + 1));
                    }
                    i += 1;
                }
                nested(&block)?
            } else if value == "|" || value == ">" {
                let mut block = Vec::new();
                while i < lines.len() && (lines[i].trim().is_empty() || indent(lines[i]) > 0) {
                    block.push(lines[i].trim());
                    i += 1;
                }
                let joined = block.join(if value == "|" { "\n" } else { " " });
                json!(format!("{}\n", joined.trim_end()))
            } else {
                scalar(value, number)?
            };
            if map.insert(key.clone(), parsed).is_some() {
                return Err((format!("duplicate entry with key \"{key}\""), number));
            }
        }
        Ok(map)
    }

    fn entry(line: &str, number: u32) -> Result<(String, &str), Failure> {
        let Some((key, rest)) = line.split_once(':') else {
            return Err(("could not find expected ':'".to_owned(), number));
        };
        if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
            return Err(("could not find expected ':'".to_owned(), number));
        }
        Ok((key.trim().to_owned(), strip_comment(rest.trim())))
    }

    fn nested(block: &[(&str, u32)]) -> Result<Value, Failure> {
        if block.is_empty() {
            return Ok(Value::Null);
        }
        if block[0].0.starts_with("- ") || block[0].0 == "-" {
            return block
                .iter()
                .map(|(l, n)| match l.strip_prefix('-') {
                    Some(item) => scalar(item.trim(), *n),
                    None => Err(("expected a sequence item".to_owned(), *n)),
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array);
        }
        let mut map = Map::new();
        for (l, n) in block {
            let (key, value) = entry(l, *n)?;
            map.insert(
                key,
                if value.is_empty() {
                    Value::Null
                } else {
                    scalar(value, *n)?
                },
            );
        }
        Ok(Value::Object(map))
    }

    pub fn scalar(value: &str, number: u32) -> Result<Value, Failure> {
        let fail = |message: &str| Err((message.to_owned(), number));
        match value {
            "" | "~" | "null" => return Ok(Value::Null),
            "true" => return Ok(json!(true)),
            "false" => return Ok(json!(false)),
            _ => {}
        }
        if let Ok(n) = value.parse::<i64>() {
            return Ok(json!(n));
        }
        if let Some(rest) = value.strip_prefix('"') {
            return match rest.strip_suffix('"') {
                Some(inner) => Ok(json!(inner.replace("\\\"", "\""))),
                None => fail("unterminated double-quoted scalar"),
            };
        }
        if let Some(rest) = value.strip_prefix('\'') {
            return match rest.strip_suffix('\'') {
                Some(inner) => Ok(json!(inner.replace("''", "'"))),
                None => fail("unterminated single-quoted scalar"),
            };
        }
        if let Some(rest) = value.strip_prefix('[') {
            let Some(inner) = rest.strip_suffix(']') else {
                return fail("unclosed flow sequence");
            };
            if inner.trim().is_empty() {
                return Ok(json!([]));
            }
            return inner
                .split(',')
                .map(|item| scalar(item.trim(), number))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array);
        }
        if let Some(rest) = value.strip_prefix('{') {
            let Some(inner) = rest.strip_suffix('}') else {
                return fail("unclosed flow mapping");
            };
            let mut map = Map::new();
            for pair in inner.split(',').filter(|p| !p.trim().is_empty()) {
                let (key, v) = entry(pair.trim(), number)?;
                map.insert(key, scalar(v, number)?);
            }
            return Ok(Value::Object(map));
        }
        if value.starts_with('@') || value.starts_with('\u{60}') {
            return fail("found a character that cannot start any token");
        }
        if value.contains(": ") || value.ends_with(':') {
            return fail("mapping values are not allowed in this context");
        }
        Ok(json!(value))
    }
}

// ── replay ───────────────────────────────────────────────────────────────────

fn view(harness: &str) -> std::sync::Arc<dyn SettingsView> {
    NativeHarnesses
        .get(harness, &CallCtx::capped())
        .expect("a native harness")
        .harness()
        .settings_view(&CallCtx::capped())
        .expect("a native harness answers")
        .expect("a native harness has a settings view")
}

fn kind(kind: FolderLoadKind) -> &'static str {
    match kind {
        FolderLoadKind::Instructions => "instructions",
        FolderLoadKind::Rule => "rule",
        FolderLoadKind::Skill => "skill",
        FolderLoadKind::Agent => "agent",
        FolderLoadKind::Command => "command",
        FolderLoadKind::SkillRoot => "skill-root",
    }
}

fn why(why: &UnsureWhy) -> Value {
    match why {
        UnsureWhy::Unreadable(message) => json!({ "unreadable": message }),
        UnsureWhy::FrontMatter(e) => {
            json!({ "front-matter": { "message": e.message, "line": e.line } })
        }
        UnsureWhy::Link => json!("link"),
        UnsureWhy::DashesInFrontMatter => json!("dashes-in-front-matter"),
        UnsureWhy::UnclearPaths => json!("unclear-paths"),
        UnsureWhy::EmptyBody => json!("empty-body"),
        UnsureWhy::HookKeys => json!("hook-keys"),
        UnsureWhy::SkillFileInCommandFolder => json!("skill-file-in-command-folder"),
    }
}

fn reason(reason: &Reason, norm: &Norm) -> Value {
    // A hook-path-unsafe reason names the hook folder as forward-slash text (//localhost/golden/root/… on every OS) —
    //   kept as written, so a rewrite that kept native backslashes shows.
    let args = if reason.code == "hook-path-unsafe" {
        Norm::hooks().json(&reason.args)
    } else {
        norm.json(&reason.args)
    };
    json!({ "code": reason.code, "args": args, "line": reason.line })
}

fn load_set(set: &FolderLoadSet, norm: &Norm) -> Value {
    let loads = |rows: &[engram_dashboard_agent::backend::settings_check::FolderLoad]| {
        rows.iter()
            .map(|r| json!({ "path": norm.path(&r.path), "kind": kind(r.kind) }))
            .collect::<Vec<_>>()
    };
    json!({
        "loads": loads(&set.loads),
        "unsure": set.unsure.iter().map(|u| json!({
            "path": norm.path(&u.path),
            "kind": u.kind.map(kind),
            "why": why(&u.why),
        })).collect::<Vec<_>>(),
        "malformed": set.malformed.iter().map(|m| json!({ "path": norm.path(&m.path), "reason": reason(&m.reason, norm) })).collect::<Vec<_>>(),
        "skill_names": set.skill_names.iter().map(|n| json!({ "path": norm.path(&n.path), "name": n.name })).collect::<Vec<_>>(),
        "omitted": loads(&set.omitted),
        "carried": loads(&set.carried),
    })
}

fn entries(listing: &Listing) -> Vec<FolderEntry> {
    listing
        .entries
        .iter()
        .map(|e| match e {
            Entry::File(p) => FolderEntry::File(PathBuf::from(p)),
            Entry::UnenteredLink(p) => FolderEntry::UnenteredLink(PathBuf::from(p)),
        })
        .collect()
}

/// The text of one listed file, as the host read it; a path the listing holds no text for is a broken case.
fn reader(listing: &Listing) -> impl Fn(&Path) -> std::io::Result<String> + '_ {
    move |path: &Path| {
        let key = path.to_string_lossy();
        let found = listing
            .texts
            .iter()
            .find(|t| t.path == key)
            .unwrap_or_else(|| panic!("the listing holds no text for {key:?}"));
        match &found.text {
            TextOrError::Ok(text) => Ok(text.clone()),
            TextOrError::Err(message) => Err(std::io::Error::other(message.clone())),
        }
    }
}

fn parser(answers: &[Answer], record: bool) -> ScriptedParser {
    if record {
        ScriptedParser::recording()
    } else {
        ScriptedParser::replay(answers)
    }
}

fn hook_refs(hooks: &[Hook]) -> Vec<HookRef> {
    hooks
        .iter()
        .map(|h| HookRef {
            path: h.path.clone(),
            dir: at(&h.dir),
            definition: fill(&Value::Object(h.definition.clone()))
                .as_object()
                .cloned()
                .unwrap_or_default(),
        })
        .collect()
}

/// The view's answer, and (when `record`) every parser answer it asked for.
fn run(input: &Input, record: bool) -> (Value, Vec<Answer>) {
    let view = view(&input.harness);
    let ctx = CallCtx::capped();
    let norm = Norm::default();
    let ok = "a native view always answers";
    let mut answers = Vec::new();
    let value = match &input.call {
        Call::SettingsLoads { mode } => {
            let loads = view.loads(mode.native(), &ctx).expect(ok);
            json!({
                "instructions": match loads.instructions {
                    InstructionLoad::All => "all",
                    InstructionLoad::BuiltinPrimingOnly => "builtin-priming-only",
                },
                "skills": loads.skills,
                "hooks": loads.hooks,
            })
        }
        Call::SettingsAcceptsSkillName { name, mode } => json!(view
            .accepts_skill_name(name, mode.native(), &ctx)
            .expect(ok)),
        Call::SettingsFolderEntryBlocks { folder } => {
            json!(view.folder_entry_blocks(&at(folder), &ctx).expect(ok))
        }
        Call::SettingsWorkingFolderBlocks { cwd, mode } => {
            match view
                .working_folder_blocks(&at(cwd), mode.native(), &ctx)
                .expect(ok)
            {
                Some(r) => reason(&r, &norm),
                None => Value::Null,
            }
        }
        Call::SettingsNoticeCodes { mode } => {
            let codes = view.notice_codes(mode.native(), &ctx).expect(ok);
            json!({
                "omitted": codes.omitted,
                "folder_omitted": codes.folder_omitted,
                "same_name": codes.same_name,
                "hooks_omitted": codes.hooks_omitted,
            })
        }
        Call::SettingsFolderListingAtLaunch { mode } => json!(view
            .folder_listing_at_launch(mode.native(), &ctx)
            .expect(ok)),
        Call::SettingsFolderLoadSet { folder, mode } => {
            let p = parser(&folder.front_matter, record);
            let set = view
                .folder_load_set(&entries(folder), &reader(folder), &p, mode.native(), &ctx)
                .expect(ok);
            answers = p.answers.into_inner();
            load_set(&set, &norm)
        }
        Call::SettingsSkillFormat {
            file_name,
            folder_name,
            text,
            mode,
            front_matter,
        } => {
            let p = parser(front_matter, record);
            let format = view
                .skill_format(file_name, folder_name, text, &p, mode.native(), &ctx)
                .expect(ok);
            answers = p.answers.into_inner();
            match format {
                SkillFormat::NotChecked => json!("not-checked"),
                SkillFormat::Valid { name, description } => {
                    json!({ "valid": { "name": name, "description": description } })
                }
                SkillFormat::Invalid(r) => json!({ "invalid": reason(&r, &norm) }),
            }
        }
        Call::SettingsCommandLineArgs { raw } => {
            match view.command_line_args(&fill(raw), &ctx).expect(ok) {
                Ok(args) => json!({ "ok": args.iter().map(|a| norm.text(a)).collect::<Vec<_>>() }),
                Err(r) => json!({ "err": reason(&r, &norm) }),
            }
        }
        Call::SettingsCommandLineFits { line } => {
            let cwd = at(&line.cwd);
            let config_args: Vec<String> = line.config_args.iter().map(|a| fill_text(a)).collect();
            let config_origins: Vec<ConfigOrigin> = line
                .config_origins
                .iter()
                .map(|o| ConfigOrigin {
                    source: o.source.clone(),
                    line: o.line,
                })
                .collect();
            let hooks = hook_refs(&line.hooks);
            let command_line = CommandLine {
                mode: line.mode.native(),
                cwd: &cwd,
                extra_args: &line.extra_args,
                config_args: &config_args,
                config_origins: &config_origins,
                hooks: &hooks,
                instructions: line.instructions.as_deref(),
            };
            match view.command_line_fits(&command_line, &ctx).expect(ok) {
                Ok(notices) => {
                    json!({ "ok": notices.iter().map(|n| reason(n, &norm)).collect::<Vec<_>>() })
                }
                Err(r) => json!({ "err": reason(&r, &norm) }),
            }
        }
        Call::SettingsInstructionsAppend { mode } => {
            json!(view.instructions_append(mode.native(), &ctx).expect(ok))
        }
        Call::SettingsNativeSkillRoots { places, mode } => {
            let home = at(&places.home);
            let cwd = at(&places.cwd);
            let env = |name: &str| {
                places
                    .env
                    .iter()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| at(v).to_string_lossy().into_owned())
            };
            let roots = view
                .native_skill_roots(
                    &NativePlaces {
                        home: &home,
                        cwd: &cwd,
                        env: &env,
                        profile_env: &[],
                    },
                    mode.native(),
                    &ctx,
                )
                .expect(ok);
            json!({
                "fixed": norm.paths(&roots.fixed),
                "per_folder": norm.paths(&roots.per_folder),
                "project_markers": roots.project_markers,
            })
        }
        Call::SettingsRootSkills { root } => {
            let p = parser(&root.front_matter, record);
            let set = view
                .root_skills(&entries(root), &reader(root), &p, &ctx)
                .expect(ok);
            answers = p.answers.into_inner();
            load_set(&set, &norm)
        }
    };
    (value, answers)
}

/// The case with the parser answers its run asked for put into its input.
fn with_answers(mut input: Input, answers: Vec<Answer>) -> Input {
    match &mut input.call {
        Call::SettingsFolderLoadSet { folder: l, .. } | Call::SettingsRootSkills { root: l } => {
            l.front_matter = answers
        }
        Call::SettingsSkillFormat { front_matter, .. } => *front_matter = answers,
        _ => assert!(
            answers.is_empty(),
            "only listing and skill-format calls parse front matter"
        ),
    }
    input
}

// ── cases ────────────────────────────────────────────────────────────────────

fn s(text: &str) -> String {
    text.to_owned()
}

/// A listing: files with their text (`None` = the read fails with "access is denied"), then unentered links.
fn listing(files: &[(&str, Option<&str>)], links: &[&str]) -> Listing {
    Listing {
        entries: files
            .iter()
            .map(|(p, _)| Entry::File(s(p)))
            .chain(links.iter().map(|p| Entry::UnenteredLink(s(p))))
            .collect(),
        texts: files
            .iter()
            .map(|(p, t)| FileText {
                path: s(p),
                text: match t {
                    Some(t) => TextOrError::Ok(s(t)),
                    None => TextOrError::Err(s("access is denied")),
                },
            })
            .collect(),
        front_matter: Vec::new(),
    }
}

fn claude_folder() -> Listing {
    listing(
        &[
            ("CLAUDE.md", Some("# Team rules\n")),
            ("CLAUDE.local.md", Some("  \n<!-- only a comment -->\n")),
            ("AGENTS.md", Some("not claude's")),
            (".claude/CLAUDE.md", Some("x")),
            (".claude/settings.json", Some("{}")),
            (
                "sub/CLAUDE.md",
                Some("nested memory is not read from an added folder"),
            ),
            ("../escape/CLAUDE.md", Some("x")),
            ("./CLAUDE.md", Some("x")),
            ("/abs/CLAUDE.md", Some("x")),
            (".claude/rules/plain.md", Some("no front matter body")),
            (
                ".claude/rules/conditional.md",
                Some("---\npaths:\n  - src/**\n---\nbody"),
            ),
            (
                ".claude/rules/conditional-flow.md",
                Some("---\npaths: [src/**, docs/*.md]\n---\nbody"),
            ),
            (
                ".claude/rules/match-everything.md",
                Some("---\npaths: \"**\"\n---\nbody"),
            ),
            (
                ".claude/rules/everything-suffix.md",
                Some("---\npaths: [\"**/**\"]\n---\nbody"),
            ),
            (
                ".claude/rules/null-paths.md",
                Some("---\npaths: ~\n---\nbody"),
            ),
            (
                ".claude/rules/comma.md",
                Some("---\npaths: src/a, src/b\n---\nbody"),
            ),
            (
                ".claude/rules/brace.md",
                Some("---\npaths: src/{a,b}\n---\nbody"),
            ),
            (
                ".claude/rules/padded.md",
                Some("---\npaths: [\" src/** \"]\n---\nbody"),
            ),
            (".claude/rules/number.md", Some("---\npaths: 5\n---\nbody")),
            (
                ".claude/rules/empty-list.md",
                Some("---\npaths: []\n---\nbody"),
            ),
            (".claude/rules/nested/deep.md", Some("deep body")),
            (
                ".claude/rules/blank-after-front-matter.md",
                Some("---\npaths: ~\n---\n<!-- c -->\n  \n"),
            ),
            (
                ".claude/rules/unclosed-comment.md",
                Some("text before <!-- never closed"),
            ),
            (".claude/rules/closed-comment.md", Some("<!-- c --> kept")),
            (
                ".claude/rules/bad-yaml.md",
                Some("---\nother: 1\npaths: [src\n---\nbody"),
            ),
            (
                ".claude/rules/dashes-inside.md",
                Some("---\na: b --- c\n---\nbody"),
            ),
            (
                ".claude/rules/never-closed-with-dashes.md",
                Some("---\npaths: x\nbody --- more"),
            ),
            (
                ".claude/rules/never-closed-plain.md",
                Some("---\nno closing fence"),
            ),
            (
                ".claude/rules/fence-trailing-space.md",
                Some("---  \npaths:\n  - src/**\n---\t\nbody"),
            ),
            (
                ".claude/rules/bom.md",
                Some("\u{feff}---\npaths:\n  - src/**\n---\nbody"),
            ),
            (
                ".claude/rules/crlf.md",
                Some("---\r\npaths:\r\n  - src/**\r\n---\r\nbody\r\n"),
            ),
            (
                ".claude/rules/whitespace-front-matter.md",
                Some("---\n   \n---\nbody"),
            ),
            (".claude/rules/readme.txt", Some("not md")),
            (".claude/rules/UPPER.MD", Some("suffix compared exactly")),
            (".claude/rules/unreadable.md", None),
            (".claude/skills/s1/SKILL.md", Some("---\nname: s1\n---\n")),
            (".claude/skills/s2/SKILL.md", Some("---\npaths: [x]\n---\n")),
            (".claude/skills/s3/nested/SKILL.md", Some("too deep")),
            (".claude/skills/SKILL.md", Some("no skill folder")),
            (".claude/skills/s4/other.md", Some("not SKILL.md")),
            (".claude/skills/s5/SKILL.md", Some("no front matter at all")),
            (
                ".claude/agents/ok.md",
                Some("---\nname: helper\ndescription: helps\n---\nbody"),
            ),
            (
                ".claude/agents/no-description.md",
                Some("---\nname: x\n---\n"),
            ),
            (
                ".claude/agents/empty-name.md",
                Some("---\nname: ''\ndescription: d\n---\n"),
            ),
            (
                ".claude/agents/dash-name.md",
                Some("---\nname: -x\ndescription: d\n---\n"),
            ),
            (
                ".claude/agents/colon-name.md",
                Some("---\nname: 'a:b'\ndescription: d\n---\n"),
            ),
            (
                ".claude/agents/fullwidth-colon-name.md",
                Some("---\nname: a\u{ff1a}b\ndescription: d\n---\n"),
            ),
            (
                ".claude/agents/number-name.md",
                Some("---\nname: 123\ndescription: d\n---\n"),
            ),
            (
                ".claude/agents/list-description.md",
                Some("---\nname: l\ndescription: [d]\n---\n"),
            ),
            (
                ".claude/agents/hooks-null.md",
                Some("---\nname: h\ndescription: d\nhooks:\n---\n"),
            ),
            (
                ".claude/agents/pre-tool-use.md",
                Some("---\nname: p\ndescription: d\nPreToolUse: x\n---\n"),
            ),
            (
                ".claude/agents/nested-hook.md",
                Some("---\nname: n\ndescription: d\ntools: {PreToolUse: 1}\n---\n"),
            ),
            (
                ".claude/agents/skipped-key.md",
                Some("---\nname: m\ndescription: d\nmetadata: {hooks: 1}\n---\n"),
            ),
            (".claude/agents/no-front-matter.md", Some("just a body")),
            (
                ".claude/agents/sub/deep.md",
                Some("---\nname: deep\ndescription: d\n---\n"),
            ),
            (".claude/commands/c1.md", None),
            (".claude/commands/grp/skill.md", None),
            (".claude/commands/grp/other.md", None),
            (".claude/commands/two/SKILL.md", None),
            (".claude/commands/two/Skill.md", None),
            (".claude/commands/notes.txt", None),
        ],
        &[],
    )
}

fn claude_links() -> Listing {
    listing(
        &[],
        &[
            ".claude",
            "CLAUDE.local.md",
            ".claude/CLAUDE.md",
            ".claude/rules/shared",
            ".claude/agents/team",
            ".claude/commands/team",
            ".claude/skills",
            ".claude/skills/s9",
            ".claude/skills/s9/SKILL.md",
            ".claude/skills/a/b/c",
            ".claude/other",
            "docs",
            "../outside",
        ],
    )
}

const SKILL_OK: &str = "---\nname: a\ndescription: does a\n---\nbody";

fn codex_folder() -> Listing {
    listing(
        &[
            ("AGENTS.md", Some("agents text")),
            ("sub/AGENTS.md", Some("nested is not read")),
            ("CLAUDE.md", Some("not codex's")),
            (".agents/skills/a/SKILL.md", Some(SKILL_OK)),
            (".agents/skills/b/SKILL.md", Some("---\nname: b\n---\n")),
            (
                ".agents/skills/SKILL.md",
                Some("---\ndescription: in the root itself\n---\n"),
            ),
            (".agents/skills/.hidden/x/SKILL.md", Some(SKILL_OK)),
            (".agents/skills/c/skill.md", Some(SKILL_OK)),
            (".agents/skills/c/README.md", Some("x")),
            (
                ".agents/skills/1/2/3/4/5/6/SKILL.md",
                Some("---\ndescription: six folders down\n---\n"),
            ),
            (
                ".agents/skills/1/2/3/4/5/6/7/SKILL.md",
                Some("---\ndescription: seven folders down\n---\n"),
            ),
            (
                ".agents/skills/repair-colon/SKILL.md",
                Some("---\nname: repair-colon\ndescription: Use when: deploying\n---\n"),
            ),
            (
                ".agents/skills/repair-flow/SKILL.md",
                Some("---\nname: repair-flow\ndescription: [unclosed and more\n---\n"),
            ),
            (
                ".agents/skills/repair-at/SKILL.md",
                Some("---\nname: @at\ndescription: d\n---\n"),
            ),
            (
                ".agents/skills/repair-comment/SKILL.md",
                Some("---\nname: rc\ndescription: a: b  # note\n---\n"),
            ),
            (
                ".agents/skills/no-repair/SKILL.md",
                Some("---\nname: nr\njust text\ndescription: d\n---\n"),
            ),
            (
                ".agents/skills/block/SKILL.md",
                Some("---\nname: block\ndescription: |\n  multi: line\n  text\n---\n"),
            ),
            (
                ".agents/skills/long/SKILL.md",
                Some(&*Box::leak(
                    format!("---\nname: {}\ndescription: d\n---\n", "n".repeat(65))
                        .into_boxed_str(),
                )),
            ),
            (
                ".agents/skills/spaces/SKILL.md",
                Some("---\nname: '  My \t Skill  '\ndescription: \"  two   words \"\n---\n"),
            ),
            (
                ".agents/skills/bom/SKILL.md",
                Some("\u{feff}---\nname: bom\ndescription: d\n---\n"),
            ),
            (
                ".agents/skills/crlf/SKILL.md",
                Some("---\r\nname: crlf\r\ndescription: d\r\n---\r\n"),
            ),
            (".agents/skills/unreadable/SKILL.md", None),
            (
                ".codex/skills/d/SKILL.md",
                Some("---\ndescription: dd\n---\n"),
            ),
            (".codex/notes.md", Some("x")),
        ],
        &[
            ".agents/skills/linked",
            ".agents/skills/1/2/3/4/5/6/deep-link",
            ".agents/skills/1/2/3/4/5/link5",
            ".agents/skills/.hidden-link",
        ],
    )
}

fn hook(path: &str, dir: &str, definition: Value) -> Hook {
    let Value::Object(definition) = definition else {
        panic!("a hook definition is an object")
    };
    Hook {
        path: s(path),
        dir: s(dir),
        definition,
    }
}

fn notify_hook() -> Hook {
    hook(
        "team/hooks/notify",
        "<root>/library/team/hooks/notify",
        json!({
            "PreToolUse": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "\"${CLAUDE_PLUGIN_ROOT}/run.sh\" pre"}]}],
            "Notification": [{"hooks": [{"type": "command", "command": "x"}]}],
            "Stop": [{"hooks": [{"type": "prompt", "prompt": "p"}]}]
        }),
    )
}

fn line(mode: Mode) -> Line {
    Line {
        mode,
        // Relative on purpose: the terminal line carries the folder (`--cd`) and the budget counts each backslash, so
        //   a path under <root> would count differently per OS.
        cwd: s("work"),
        extra_args: Vec::new(),
        config_args: Vec::new(),
        config_origins: Vec::new(),
        hooks: Vec::new(),
        instructions: None,
    }
}

/// `config_args` and their origins as the launch check builds them: `-c`, line, … with the asset's origin at each index.
fn config(source: &str, field_line: u32, lines: &[&str]) -> (Vec<String>, Vec<Origin>) {
    let mut args = Vec::new();
    let mut origins = Vec::new();
    for l in lines {
        args.push(s("-c"));
        args.push(s(l));
        for _ in 0..2 {
            origins.push(Origin {
                source: s(source),
                line: Some(field_line),
            });
        }
    }
    (args, origins)
}

/// The longest single pass-through argument of `x`s a bare codex line still holds in `mode` — found by asking the native
/// view, so the golden pins both sides of the budget edge.
fn budget_edge(mode: Mode) -> usize {
    let fits = |n: usize| {
        let mut l = line(mode);
        l.extra_args = vec!["x".repeat(n)];
        let input = Input {
            harness: s("codex"),
            call: Call::SettingsCommandLineFits { line: l },
        };
        let (value, _) = run(&input, false);
        value.get("ok").is_some()
    };
    let (mut lo, mut hi) = (0usize, 20_000usize);
    assert!(
        fits(lo) && !fits(hi),
        "the budget edge lies between 0 and 20000"
    );
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// A codex line carrying one hook component whose single `Stop` command is `n` `y`s.
fn hook_edge_line(mode: Mode, n: usize) -> Line {
    let mut l = line(mode);
    l.hooks = vec![hook(
        "team/hooks/edge",
        "<root>/library/team/hooks/edge",
        json!({"Stop": [{"hooks": [{"type": "command", "command": "y".repeat(n)}]}]}),
    )];
    l
}

/// The longest such command the Windows terminal line still holds with its hook lines counted. The count includes
/// codex's session-flags source, which each OS spells with a different length, so the cases are built from the Windows
/// edge on every OS (their input stays the same) and only Windows replays them ([`OS_DEPENDENT`]); a Windows run
/// checks it is still the edge ([`hook_budget_edge`]), so an off-by-N in the hook-line count fails.
const HOOK_BUDGET_EDGE_WINDOWS: usize = 7017;

/// The edge as the native view on this OS answers it — binary search.
fn hook_budget_edge() -> usize {
    let fits = |n: usize| {
        let input = Input {
            harness: s("codex"),
            call: Call::SettingsCommandLineFits {
                line: hook_edge_line(Mode::Terminal, n),
            },
        };
        run(&input, false).0.get("ok").is_some()
    };
    let (mut lo, mut hi) = (1usize, 20_000usize);
    assert!(
        fits(lo) && !fits(hi),
        "the hook budget edge lies between 1 and 20000"
    );
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The cases whose native answer depends on the host OS: the terminal line counts the hook trust keys, which name
/// codex's session-flags source (spelled with a different length per OS).
const OS_DEPENDENT: &[&str] = &[
    "codex/command-line-fits/terminal/hooks-over-budget",
    "codex/command-line-fits/terminal/hook-budget-edge-fits",
    "codex/command-line-fits/terminal/hook-budget-edge-over",
];

fn cases() -> Vec<(String, Input)> {
    let mut out: Vec<(String, Input)> = Vec::new();
    let mut add = |harness: &str, id: String, call: Call| {
        out.push((
            format!("{harness}/{id}"),
            Input {
                harness: s(harness),
                call,
            },
        ));
    };
    let modes = [("terminal", Mode::Terminal), ("chat", Mode::Chat)];
    for harness in ["claude", "codex"] {
        for (m, mode) in modes {
            add(harness, format!("loads/{m}"), Call::SettingsLoads { mode });
            add(
                harness,
                format!("notice-codes/{m}"),
                Call::SettingsNoticeCodes { mode },
            );
            add(
                harness,
                format!("folder-listing-at-launch/{m}"),
                Call::SettingsFolderListingAtLaunch { mode },
            );
            add(
                harness,
                format!("instructions-append/{m}"),
                Call::SettingsInstructionsAppend { mode },
            );
            let long64 = "a".repeat(64);
            let long65 = "a".repeat(65);
            for (id, name) in [
                ("plain", "alpha"),
                ("digits-dash", "a-1-b"),
                ("upper", "Alpha"),
                ("underscore", "a_b"),
                ("colon", "ns:a"),
                ("space", "a b"),
                ("dot", "a.b"),
                ("non-ascii", "\u{e9}t\u{e9}"),
                ("empty", ""),
                ("len-64", long64.as_str()),
                ("len-65", long65.as_str()),
            ] {
                add(
                    harness,
                    format!("accepts-skill-name/{m}/{id}"),
                    Call::SettingsAcceptsSkillName {
                        name: s(name),
                        mode,
                    },
                );
            }
            for (id, cwd) in [
                ("plain", "<root>/work"),
                ("one-percent", "<root>/100% done"),
                ("two-percents", "<root>/%a%b"),
                ("double-quote", "<root>/a\"b"),
                ("tab", "<root>/a\tb"),
                ("ampersand-no-space", "<root>/R&D"),
                ("ampersand-space", "<root>/R & D"),
                ("caret-no-space", "<root>/a^b"),
                ("pipe-no-space", "<root>/a|b"),
                ("angle-space", "<root>/a <b>"),
            ] {
                add(
                    harness,
                    format!("working-folder-blocks/{m}/{id}"),
                    Call::SettingsWorkingFolderBlocks { cwd: s(cwd), mode },
                );
            }
        }
        for (id, folder) in [
            ("plain", "<root>/rules/team"),
            ("space", "<root>/My Rules"),
            ("percent", "<root>/100% done"),
            ("ampersand", "<root>/R&D"),
            ("caret", "<root>/a^b"),
            ("pipe", "<root>/a|b"),
            ("angle", "<root>/a<b"),
            ("paren-and-bang", "<root>/a (b)!"),
        ] {
            add(
                harness,
                format!("folder-entry-blocks/{id}"),
                Call::SettingsFolderEntryBlocks { folder: s(folder) },
            );
        }
    }

    // folder load sets
    add(
        "claude",
        s("folder-load-set/terminal/odd-folder"),
        Call::SettingsFolderLoadSet {
            folder: claude_folder(),
            mode: Mode::Terminal,
        },
    );
    add(
        "claude",
        s("folder-load-set/chat/odd-folder"),
        Call::SettingsFolderLoadSet {
            folder: claude_folder(),
            mode: Mode::Chat,
        },
    );
    add(
        "claude",
        s("folder-load-set/terminal/links"),
        Call::SettingsFolderLoadSet {
            folder: claude_links(),
            mode: Mode::Terminal,
        },
    );
    add(
        "claude",
        s("folder-load-set/terminal/empty"),
        Call::SettingsFolderLoadSet {
            folder: Listing::default(),
            mode: Mode::Terminal,
        },
    );
    for (m, mode) in modes {
        add(
            "codex",
            format!("folder-load-set/{m}/odd-folder"),
            Call::SettingsFolderLoadSet {
                folder: codex_folder(),
                mode,
            },
        );
        add(
            "codex",
            format!("folder-load-set/{m}/override-wins-even-empty"),
            Call::SettingsFolderLoadSet {
                folder: listing(
                    &[
                        ("AGENTS.md", Some("agents")),
                        ("AGENTS.override.md", Some("")),
                    ],
                    &[],
                ),
                mode,
            },
        );
        add(
            "codex",
            format!("folder-load-set/{m}/blank-agents"),
            Call::SettingsFolderLoadSet {
                folder: listing(&[("AGENTS.md", Some(" \n\t"))], &[]),
                mode,
            },
        );
        add(
            "codex",
            format!("folder-load-set/{m}/unreadable-agents"),
            Call::SettingsFolderLoadSet {
                folder: listing(&[("AGENTS.md", None)], &[]),
                mode,
            },
        );
        add(
            "codex",
            format!("folder-load-set/{m}/links"),
            Call::SettingsFolderLoadSet {
                folder: listing(
                    &[],
                    &[
                        "AGENTS.override.md",
                        "AGENTS.md",
                        ".agents",
                        ".codex/skills",
                        ".agents/skills/x",
                        ".claude",
                        "sub",
                    ],
                ),
                mode,
            },
        );
    }
    add(
        "codex",
        s("root-skills/odd-root"),
        Call::SettingsRootSkills {
            root: listing(
                &[
                    (
                        "SKILL.md",
                        Some("---\ndescription: directly in the root\n---\n"),
                    ),
                    ("a/SKILL.md", Some(SKILL_OK)),
                    ("a/notes.md", Some("x")),
                    (".hidden/SKILL.md", Some(SKILL_OK)),
                    ("x/.hidden/SKILL.md", Some(SKILL_OK)),
                    (
                        "a/b/c/d/e/f/SKILL.md",
                        Some("---\ndescription: six down\n---\n"),
                    ),
                    (
                        "a/b/c/d/e/f/g/SKILL.md",
                        Some("---\ndescription: seven down\n---\n"),
                    ),
                    ("bad/SKILL.md", Some("---\nname: bad\n---\n")),
                    ("gone/SKILL.md", None),
                    ("../escape/SKILL.md", Some(SKILL_OK)),
                ],
                &[
                    "linked",
                    ".hidden-link",
                    "a/b/c/d/e/f/deep-link",
                    "a/b/c/d/e/link5",
                ],
            ),
        },
    );
    add(
        "claude",
        s("root-skills/any"),
        Call::SettingsRootSkills {
            root: listing(&[("a/SKILL.md", Some(SKILL_OK))], &[]),
        },
    );

    // skill format
    let long65 = format!("---\nname: {}\ndescription: d\n---\n", "\u{e9}".repeat(65));
    let long64 = format!("---\nname: {}\ndescription: d\n---\n", "\u{e9}".repeat(64));
    for (id, file_name, folder_name, text) in [
        ("valid", "SKILL.md", "fold", SKILL_OK),
        ("file-name-lowercase", "skill.md", "fold", SKILL_OK),
        ("file-name-other", "README.md", "fold", SKILL_OK),
        ("no-front-matter", "SKILL.md", "fold", "# Title\nbody"),
        (
            "bom-hides-front-matter",
            "SKILL.md",
            "fold",
            "\u{feff}---\nname: a\ndescription: d\n---\n",
        ),
        ("empty-block", "SKILL.md", "fold", "---\n---\nbody"),
        (
            "never-closed",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: d\n",
        ),
        (
            "whitespace-block-folder-name",
            "SKILL.md",
            "fold er",
            "---\n  \n---\n",
        ),
        (
            "fence-with-spaces",
            "SKILL.md",
            "fold",
            "  ---  \nname: a\ndescription: d\n --- \n",
        ),
        (
            "crlf",
            "SKILL.md",
            "fold",
            "---\r\nname: a\r\ndescription: d\r\n---\r\n",
        ),
        (
            "repair-mapping-colon",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: Use when: deploying\n---\n",
        ),
        (
            "repair-flow-start",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: [not closed\n---\n",
        ),
        (
            "repair-reserved-at",
            "SKILL.md",
            "fold",
            "---\nname: @a\ndescription: d\n---\n",
        ),
        (
            "repair-backtick",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: \u{60}code\u{60} here\n---\n",
        ),
        (
            "repair-keeps-comment-outside",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: x: y   # why\n---\n",
        ),
        (
            "repair-apostrophe-doubled",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: it's: here\n---\n",
        ),
        (
            "repair-inside-block-left-alone",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: |\n  k: v here\n---\n",
        ),
        (
            "repair-indented-line",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: d\nmetadata:\n  short-description: s: t\n---\n",
        ),
        (
            "repair-no-change-error-line",
            "SKILL.md",
            "fold",
            "---\nname: a\njust text\ndescription: d\n---\n",
        ),
        (
            "repair-still-fails",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: 'open\n---\n",
        ),
        (
            "name-not-a-string",
            "SKILL.md",
            "fold",
            "---\nname: 123\ndescription: d\n---\n",
        ),
        (
            "name-whitespace-collapsed",
            "SKILL.md",
            "fold",
            "---\nname: '  My \t Skill  '\ndescription: \"  two   words \"\n---\n",
        ),
        (
            "name-blank-folder-fallback",
            "SKILL.md",
            " my  folder ",
            "---\nname: '   '\ndescription: d\n---\n",
        ),
        (
            "name-and-folder-blank",
            "SKILL.md",
            "  ",
            "---\ndescription: d\n---\n",
        ),
        ("name-64-chars", "SKILL.md", "fold", long64.as_str()),
        ("name-65-chars", "SKILL.md", "fold", long65.as_str()),
        (
            "description-missing",
            "SKILL.md",
            "fold",
            "---\nname: a\n---\n",
        ),
        (
            "description-blank",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: '  \t '\n---\n",
        ),
        (
            "description-block-scalar",
            "SKILL.md",
            "fold",
            "---\nname: a\ndescription: >\n  folded\n  text\n---\n",
        ),
    ] {
        for (m, mode) in modes {
            add(
                "codex",
                format!("skill-format/{m}/{id}"),
                Call::SettingsSkillFormat {
                    file_name: s(file_name),
                    folder_name: s(folder_name),
                    text: s(text),
                    mode,
                    front_matter: Vec::new(),
                },
            );
        }
    }
    add(
        "claude",
        s("skill-format/chat/any"),
        Call::SettingsSkillFormat {
            file_name: s("skill.md"),
            folder_name: s("x"),
            text: s("no front matter"),
            mode: Mode::Chat,
            front_matter: Vec::new(),
        },
    );

    // command-line args
    for (id, raw) in [
        (
            "pairs",
            json!(["model=o3", "model_reasoning_effort=\"high\""]),
        ),
        ("empty-list", json!([])),
        ("not-a-list", json!("model=o3")),
        ("object", json!({"model": "o3"})),
        ("item-not-a-string", json!(["model=o3", null])),
        ("no-equals", json!(["model"])),
        ("empty-key", json!(["  =v"])),
        ("leading-dash", json!(["-c"])),
        ("leading-space-dash", json!([" -x=1"])),
        ("value-with-equals", json!(["a=b=c"])),
        ("ampersand", json!(["a=b&c"])),
        ("percent-single", json!(["a=100%"])),
        ("caret", json!(["a=b^c"])),
        ("control-char", json!(["a=b\nc"])),
        ("odd-quotes", json!(["a=\"b"])),
        ("even-quotes", json!(["a=\"b\""])),
        (
            "hooks-line-with-ampersand",
            json!(["hooks.Stop=[{hooks=[{type=\"command\",command=\"a && b\"}]}]"]),
        ),
        ("hooks-line-unreadable", json!(["hooks.Stop=[{hooks=1}]"])),
        (
            "hooks-table-line",
            json!(["hooks={Stop=[{hooks=[{type=\"command\",command=\"x\"}]}]}"]),
        ),
        (
            "hooks-state-line",
            json!(["hooks.state={'{session-flags}:stop:0:0'={enabled=true}}"]),
        ),
        ("hooks-key-spaced", json!([" hooks .Stop=[]"])),
        ("hooksy-key-is-not-hooks", json!(["hooksx.Stop=a&b"])),
    ] {
        add(
            "codex",
            format!("command-line-args/{id}"),
            Call::SettingsCommandLineArgs { raw: raw.clone() },
        );
    }
    add(
        "claude",
        s("command-line-args/any"),
        Call::SettingsCommandLineArgs {
            raw: json!({"model": "opus", "x": "a&b"}),
        },
    );

    // command-line fits
    for (m, mode) in modes {
        add(
            "codex",
            format!("command-line-fits/{m}/bare"),
            Call::SettingsCommandLineFits { line: line(mode) },
        );
        let edge = budget_edge(mode);
        for (id, n) in [("budget-edge-fits", edge), ("budget-edge-over", edge + 1)] {
            let mut l = line(mode);
            l.extra_args = vec!["x".repeat(n)];
            add(
                "codex",
                format!("command-line-fits/{m}/{id}"),
                Call::SettingsCommandLineFits { line: l },
            );
        }
        let mut quoted = line(mode);
        quoted.extra_args = vec![s("say \"hi\""), s("back\\slash\\"), s(""), s("tab\there")];
        add(
            "codex",
            format!("command-line-fits/{m}/quoting-counted"),
            Call::SettingsCommandLineFits { line: quoted },
        );
        let mut wide = line(mode);
        wide.extra_args = vec!["\u{1F600}".repeat(1000)];
        add(
            "codex",
            format!("command-line-fits/{m}/utf16-surrogates-counted"),
            Call::SettingsCommandLineFits { line: wide },
        );
        let (args, origins) = config("team/codex.json", 4, &[
            "model=o3",
            "hooks.PostToolUse=[{matcher=\"Edit\",hooks=[{type=\"command\",command=\"fmt.sh\"}]}]",
            "hooks.Unknown=[{hooks=[{type=\"command\",command=\"x\"}]}]",
            "hooks.state={'/home/u/.codex/config.toml:stop:0:0'={enabled=false}, '{session-flags}:stop:0:0'={enabled=true}}",
        ]);
        let mut hooked = line(mode);
        hooked.config_args = args.clone();
        hooked.config_origins = origins.clone();
        hooked.hooks = vec![notify_hook()];
        hooked.instructions = (mode == Mode::Terminal)
            .then(|| s("You are an Engram agent.\nReply to <mail> with eg_send."));
        add(
            "codex",
            format!("command-line-fits/{m}/hooks-notices"),
            Call::SettingsCommandLineFits {
                line: hooked.clone(),
            },
        );
        let mut unnamed = hooked.clone();
        unnamed.config_origins = Vec::new();
        add(
            "codex",
            format!("command-line-fits/{m}/hooks-without-origins"),
            Call::SettingsCommandLineFits { line: unnamed },
        );
        let mut passthrough = hooked.clone();
        passthrough.extra_args = vec![s("-c"), s(" hooks.Stop =[]")];
        add(
            "codex",
            format!("command-line-fits/{m}/passthrough-hooks"),
            Call::SettingsCommandLineFits { line: passthrough },
        );
        let mut passthrough_eq = line(mode);
        passthrough_eq.hooks = vec![notify_hook()];
        passthrough_eq.extra_args = vec![s("--config=hooks={}")];
        add(
            "codex",
            format!("command-line-fits/{m}/passthrough-hooks-equals-form"),
            Call::SettingsCommandLineFits {
                line: passthrough_eq,
            },
        );
        let mut passthrough_free = line(mode);
        passthrough_free.extra_args = vec![s("-c"), s("hooks.Stop=[]")];
        add(
            "codex",
            format!("command-line-fits/{m}/passthrough-hooks-without-hook-inputs"),
            Call::SettingsCommandLineFits {
                line: passthrough_free,
            },
        );
        let mut bad_dir = line(mode);
        bad_dir.hooks = vec![hook(
            "team/hooks/odd",
            "<root>/odd\u{60}dir/odd",
            json!({"Stop": [{"hooks": [{"type": "command", "command": "${CLAUDE_PLUGIN_ROOT}/x"}]}]}),
        )];
        add(
            "codex",
            format!("command-line-fits/{m}/hook-dir-unsafe"),
            Call::SettingsCommandLineFits { line: bad_dir },
        );
        let (args, origins) = config(
            "team/codex.json",
            9,
            &["hooks.Stop=[{hooks=[{type=\"command\",command=\"x\",timeout=1.5}]}]"],
        );
        let mut unreadable = line(mode);
        unreadable.config_args = args;
        unreadable.config_origins = origins;
        add(
            "codex",
            format!("command-line-fits/{m}/raw-hooks-unreadable"),
            Call::SettingsCommandLineFits { line: unreadable },
        );
        let mut many = line(mode);
        many.hooks = vec![hook(
            "team/hooks/big",
            "<root>/library/team/hooks/big",
            json!({
                "Stop": (0..40).map(|i| json!({"hooks": [{"type": "command", "command": format!("{i}-{}", "y".repeat(200))}]})).collect::<Vec<_>>()
            }),
        )];
        add(
            "codex",
            format!("command-line-fits/{m}/hooks-over-budget"),
            Call::SettingsCommandLineFits { line: many },
        );
        let mut odd_quote_hook = line(mode);
        odd_quote_hook.hooks = vec![hook(
            "team/hooks/q",
            "<root>/library/team/hooks/q",
            json!({"Stop": [{"hooks": [{"type": "command", "command": "echo \"unbalanced"}]}]}),
        )];
        add(
            "codex",
            format!("command-line-fits/{m}/hook-odd-quotes"),
            Call::SettingsCommandLineFits {
                line: odd_quote_hook,
            },
        );
        let mut priming = line(mode);
        priming.instructions = Some(s("Don't"));
        add(
            "codex",
            format!("command-line-fits/{m}/instructions-uncarriable"),
            Call::SettingsCommandLineFits { line: priming },
        );
        let mut big_priming = line(mode);
        big_priming.instructions = Some("word ".repeat(2000));
        add(
            "codex",
            format!("command-line-fits/{m}/instructions-over-budget"),
            Call::SettingsCommandLineFits { line: big_priming },
        );
    }
    let hook_edge = HOOK_BUDGET_EDGE_WINDOWS;
    for (id, n) in [
        ("hook-budget-edge-fits", hook_edge),
        ("hook-budget-edge-over", hook_edge + 1),
    ] {
        add(
            "codex",
            format!("command-line-fits/terminal/{id}"),
            Call::SettingsCommandLineFits {
                line: hook_edge_line(Mode::Terminal, n),
            },
        );
    }
    add(
        "codex",
        s("command-line-fits/chat/hook-budget-edge-over-not-counted"),
        Call::SettingsCommandLineFits {
            line: hook_edge_line(Mode::Chat, hook_edge + 1),
        },
    );
    let mut claude_line = line(Mode::Terminal);
    claude_line.extra_args = vec!["x".repeat(20_000)];
    claude_line.hooks = vec![notify_hook()];
    add(
        "claude",
        s("command-line-fits/terminal/anything"),
        Call::SettingsCommandLineFits { line: claude_line },
    );

    // native skill roots
    for (m, mode) in modes {
        for (id, env) in [
            ("codex-home-unset", vec![]),
            (
                "codex-home-set",
                vec![(s("CODEX_HOME"), s("<root>/codex-home"))],
            ),
            ("codex-home-empty", vec![(s("CODEX_HOME"), s(""))]),
        ] {
            add(
                "codex",
                format!("native-skill-roots/{m}/{id}"),
                Call::SettingsNativeSkillRoots {
                    places: Places {
                        home: s("<root>/home/u"),
                        cwd: s("<root>/work/sub"),
                        env,
                    },
                    mode,
                },
            );
        }
    }
    add(
        "claude",
        s("native-skill-roots/chat/any"),
        Call::SettingsNativeSkillRoots {
            places: Places {
                home: s("<root>/home/u"),
                cwd: s("<root>/work"),
                env: vec![],
            },
            mode: Mode::Chat,
        },
    );
    out
}

/// Every `needed` count in `value`, wherever a reason holds one.
fn needed_counts<'a>(value: &'a Value, out: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) => {
            if let Some(needed) = map.get("needed") {
                out.push(needed);
            }
            map.values().for_each(|v| needed_counts(v, out));
        }
        Value::Array(items) => items.iter().for_each(|v| needed_counts(v, out)),
        _ => {}
    }
}

#[test]
fn settings_match_the_golden() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let results = golden
        .cases
        .iter()
        .map(|case| {
            Replay::plain(
                case.id.clone(),
                case.expected.clone(),
                run(&case.input, false).0,
            )
        })
        .collect();
    assert_replay(NAME, "regenerate_settings_golden", OS_DEPENDENT, results);
}

/// The golden holds the generator's cases — ids and inputs (front-matter answers aside, which only a regenerate
/// records) — and today's header, so a stale or cut-down golden fails. Every `needed` count is a number, every case
/// whose answer counts hook trust keys is in [`OS_DEPENDENT`], and on Windows the hook budget edge is still
/// [`HOOK_BUDGET_EDGE_WINDOWS`].
#[test]
fn the_settings_golden_holds_every_generated_case() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    assert_header(NAME, &golden, OS_DEPENDENT);
    for case in &golden.cases {
        let mut counts = Vec::new();
        needed_counts(&case.expected, &mut counts);
        for count in counts {
            assert!(
                count.is_u64(),
                "needed of case {} is a count: {count}",
                case.id
            );
        }
        let text = serde_json::to_string(&case.expected).expect("serialize");
        assert!(
            !text.contains("\"hooks_counted\":true") || OS_DEPENDENT.contains(&case.id.as_str()),
            "case {} counts hook trust keys — list it in OS_DEPENDENT",
            case.id
        );
    }
    if windows_paths() {
        assert_eq!(
            hook_budget_edge(),
            HOOK_BUDGET_EDGE_WINDOWS,
            "the Windows hook budget edge"
        );
    }
    let keyed = |id: &str, input: &Input| {
        (
            id.to_owned(),
            serde_json::to_value(with_answers(input.clone(), Vec::new())).expect("serialize"),
        )
    };
    assert_same_cases(
        NAME,
        golden
            .cases
            .iter()
            .map(|c| keyed(&c.id, &c.input))
            .collect(),
        cases().iter().map(|(id, input)| keyed(id, input)).collect(),
    );
}

/// The golden holds every one of the 13 `settings-*` exports for both native harnesses.
#[test]
fn the_settings_golden_covers_every_export_for_both_harnesses() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let calls: std::collections::BTreeSet<(String, String)> = golden
        .cases
        .iter()
        .map(|case| {
            let tagged = serde_json::to_value(&case.input).expect("serialize");
            (
                case.input.harness.clone(),
                tagged["call"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    for harness in ["claude", "codex"] {
        let per: Vec<&str> = calls
            .iter()
            .filter(|(h, _)| h == harness)
            .map(|(_, c)| c.as_str())
            .collect();
        assert_eq!(per.len(), 13, "{harness} calls in the golden: {per:?}");
    }
}

#[test]
#[ignore = "regenerates the golden — run only when a native settings view changed on purpose"]
fn regenerate_settings_golden() {
    if !regenerate_requested(NAME) {
        return;
    }
    assert_eq!(
        hook_budget_edge(),
        HOOK_BUDGET_EDGE_WINDOWS,
        "the Windows hook budget edge moved — update HOOK_BUDGET_EDGE_WINDOWS"
    );
    let cases = cases()
        .into_iter()
        .map(|(id, input)| {
            let (expected, answers) = run(&input, true);
            let input = with_answers(input, answers);
            assert_eq!(
                run(&input, false).0,
                expected,
                "case {id} replays from its recorded parser answers"
            );
            Case {
                expected,
                id,
                input,
            }
        })
        .collect();
    write_fixture(NAME, &GoldenFile::new(
        "SettingsView of the native claude and codex harnesses — one case per call, named by its WIT export \
         (settings-loads, settings-accepts-skill-name, settings-folder-entry-blocks, settings-working-folder-blocks, \
         settings-notice-codes, settings-folder-listing-at-launch, settings-folder-load-set, settings-skill-format, \
         settings-command-line-args, settings-command-line-fits, settings-instructions-append, \
         settings-native-skill-roots, settings-root-skills), with the export's arguments. A folder listing = entries \
         (file | unentered_link, paths relative to the folder as listed) + texts (the host's read of each file: ok \
         text or err message). front_matter = the parser's answer to each (call, text) the view asked — paths {ok: \
         {paths}}, subagent {ok: {name, description, has_hooks, has_pre_tool_use, has_permission_request, other}}, \
         skill {ok: {name, description, short_description}}, is_yaml_value bool; an err is {message, line} (the line \
         within the given text). The answers come from a stand-in parser, so a guest's own YAML parser is not checked \
         against the host's here. expected: the answer (reasons as {code, args, line}; load kinds and unsure reasons \
         as their WIT names). The guest must reproduce every case exactly; no case has guest rules.",
        "<root> = a fixed fake root (never on disk); every spelling of it in output is the token and the path after it \
         is written with /, except in a hook-path-unsafe reason, whose path is the hook folder as forward-slash text \
         (//localhost/golden/root/… on every OS) and kept as written; relative listed paths are written with /. \
         {session-flags} in an input string = the host OS's codex session-flags source (Windows: \
         C:\\<session-flags>\\config.toml); <session-flags> in output = that source as the recording OS spells it, in \
         any quoting (the other OS's spelling is not the token). Native skill roots: an env value under <root> is \
         given as that native path. Fixed names (CLAUDE.md, AGENTS.md, .claude, skills …) compare by the OS path rule \
         natively, so no case here differs from them only in letter case. Counts are plain numbers: a \
         command-line-too-long reason with hooks_counted holds the Windows count (it includes the session-flags \
         source of every trust key) — those cases are listed in os_dependent, and the hook budget edge cases are built \
         from the Windows edge. command-line cases use a relative cwd so the terminal --cd count is the same on every \
         OS. Guest output is compared as it is.",
        OS_DEPENDENT,
        Value::Null,
        cases,
    ));
}

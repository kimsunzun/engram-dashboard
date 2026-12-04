//! Golden replay: the claude cases of the native harness goldens (the agent crate's
//! `tests/fixtures/harness-golden/*.json`, read by relative path) answered by this crate's policy code with host-os
//! Windows — the OS the goldens were recorded on — and compared the way each fixture's `comparison` text says: the case's
//! guest rules turn the native recording into the guest expectation, the guest's raw answer (normalized like the native
//! output: the fake root and the request id become their tokens) must equal it. Cases a fixture lists in
//! `native_cases` are not replayed. The codex cases wait for the codex half of this crate.
// ADR-0436
// ADR-0441

use std::collections::BTreeSet;

use builtin_agent_harnesses::claude;
use builtin_agent_harnesses::frontmatter::{
    FrontMatterError, FrontMatterParser, PathsFrontMatter, SkillFrontMatter, SkillMetadata,
    SubagentFrontMatter,
};
use builtin_agent_harnesses::Os;
use engram_dashboard_agent_harness_api as m;
use serde_json::{json, Map, Value};

const FIXTURE_DIR: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/engram-dashboard-agent/tests/fixtures/harness-golden"
);
const HARNESS: &str = "claude";
const OS: Os = Os::Windows;

/// The fixtures' fake root as the Windows recording spelled it (agent `tests/harness_golden/mod.rs` `root`).
const ROOT: &str = r"\\localhost\golden\root";
const ROOT_TOKEN: &str = "<root>";
const REQUEST_ID_TOKEN: &str = "<request-id>";

fn read_fixture(name: &str) -> Value {
    let path = format!("{FIXTURE_DIR}/{name}");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} is not JSON: {e}"))
}

/// The claude cases of a fixture to replay, and the ids it lists as native-only.
fn claude_cases(golden: &Value) -> (Vec<&Value>, Vec<String>) {
    let native: BTreeSet<&str> = golden["native_cases"]["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut replay = Vec::new();
    let mut skipped = Vec::new();
    for case in golden["cases"].as_array().expect("cases") {
        let id = case["id"].as_str().expect("an id");
        if !id.starts_with("claude/") {
            continue;
        }
        if native.contains(id) {
            skipped.push(id.to_owned());
        } else {
            replay.push(case);
        }
    }
    (replay, skipped)
}

// ── normalization (agent `tests/harness_golden/mod.rs` `Norm`, root only — claude output never holds the codex
//    session-flags source) ───────────────────────────────────────────────────────────────

/// A fixture path as the Windows path the native replay built: `<root>/a/b` → the root joined with `a`, `b`.
fn at(text: &str) -> String {
    match text.strip_prefix(ROOT_TOKEN) {
        Some(rest) => rest
            .split('/')
            .filter(|part| !part.is_empty())
            .fold(ROOT.to_owned(), |path, part| OS.join(&path, part)),
        None => text.to_owned(),
    }
}

fn opt_at(value: &Value) -> Option<String> {
    value.as_str().map(at)
}

/// Every spelling of the root becomes its token, and after the token each run of backslashes at least as long as that
/// spelling's separator becomes `/` plus the rest of the run, up to a quote, a line end or the end.
fn norm_text(text: &str) -> String {
    let mut forms: Vec<(String, usize)> = Vec::new();
    for depth in 0..4u32 {
        let width = 1usize << depth;
        forms.push((ROOT.replace('\\', &"\\".repeat(width)), width));
        forms.push((ROOT.replace('\\', "/"), 0));
    }
    forms.sort_by_key(|form| std::cmp::Reverse(form.0.len()));
    forms.dedup();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'scan: while let Some(c) = rest.chars().next() {
        for (form, sep) in &forms {
            if let Some(after) = rest.strip_prefix(form.as_str()) {
                out.push_str(ROOT_TOKEN);
                rest = walk(after, *sep, &mut out);
                continue 'scan;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

fn walk<'a>(mut rest: &'a str, sep: usize, out: &mut String) -> &'a str {
    if sep == 0 {
        return rest;
    }
    loop {
        let Some(c) = rest.chars().next() else {
            return rest;
        };
        match c {
            '"' | '\'' | '\n' | '\r' => return rest,
            '\\' => {
                let run = rest.len() - rest.trim_start_matches('\\').len();
                if run >= sep {
                    out.push('/');
                    out.push_str(&rest[sep..run]);
                } else {
                    out.push_str(&rest[..run]);
                }
                rest = &rest[run..];
            }
            _ => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
}

/// A path field: [`norm_text`], then Windows separators as `/`.
fn norm_path(path: &str) -> String {
    norm_text(path).replace('\\', "/")
}

/// A text holding a hook folder (forward-slash text on every OS) is kept as written.
fn refusal_text(text: &str) -> String {
    if text.contains("hook-path-unsafe") {
        text.to_owned()
    } else {
        norm_text(text)
    }
}

/// A value through the JSON text form, so numbers compare the way the fixture writer printed them.
fn as_written(value: Value) -> Value {
    serde_json::from_str(&value.to_string()).expect("JSON")
}

// ── comparison (each fixture's `comparison` text) ─────────────────────────────────────────────────

fn each_string(value: &mut Value, change: &dyn Fn(&mut String)) {
    match value {
        Value::String(text) => change(text),
        Value::Array(items) => items.iter_mut().for_each(|v| each_string(v, change)),
        Value::Object(map) => map.values_mut().for_each(|v| each_string(v, change)),
        _ => {}
    }
}

fn split_pointer(at: &str) -> (&str, String) {
    let (parent, last) = at.rsplit_once('/').unwrap_or(("", at));
    (parent, last.replace("~1", "/").replace("~0", "~"))
}

fn remove_member(value: &mut Value, at: &str) {
    let (parent, member) = split_pointer(at);
    if let Some(Value::Object(map)) = value.pointer_mut(parent) {
        map.remove(&member);
    }
}

fn rule_kind(rule: &Value) -> (&str, &Value) {
    let map = rule.as_object().expect("a rule is an object");
    assert_eq!(map.len(), 1, "a rule has one kind: {rule}");
    let (kind, arg) = map.iter().next().expect("one kind");
    (kind.as_str(), arg)
}

/// The expectation: the recorded value with every rule applied in order, then the skipped members taken off. Rules
/// touch the expected side only.
fn guest_expectation(expected: &Value, rules: &[Value]) -> Value {
    let mut out = expected.clone();
    for r in rules {
        let at = r["at"].as_str().expect("a rule names a spot");
        let Some(spot) = out.pointer_mut(at) else {
            panic!("guest rule at {at} names no spot");
        };
        match rule_kind(&r["rule"]) {
            ("host_replaces", arg) => *spot = arg["guest"].clone(),
            ("strip_prefix", Value::String(prefix)) => each_string(spot, &|text| {
                if let Some(rest) = text.strip_prefix(prefix.as_str()) {
                    *text = rest.to_owned();
                }
            }),
            ("placeholder", arg) => {
                let host = arg["host_value"].as_str().expect("host_value").to_owned();
                let placeholder = arg["placeholder"].as_str().expect("placeholder").to_owned();
                each_string(spot, &|text| *text = text.replacen(&host, &placeholder, 1));
            }
            ("remove_env", Value::Array(names)) => {
                if let Value::Array(pairs) = spot {
                    pairs.retain(|pair| !names.iter().any(|n| *n == pair[0]));
                }
            }
            ("unprepend_path", Value::String(dir)) => {
                for pair in spot.as_array_mut().into_iter().flatten() {
                    if pair[0] != "PATH" {
                        continue;
                    }
                    let Some(path) = pair[1].as_str() else {
                        continue;
                    };
                    let mut entries: Vec<&str> = path.split(';').collect();
                    if entries.first() == Some(&dir.as_str()) {
                        entries.remove(0);
                        pair[1] = Value::String(entries.join(";"));
                    }
                }
            }
            ("skip", _) => {}
            (kind, _) => panic!("unknown guest rule {kind} at {at}"),
        }
    }
    for r in rules {
        if rule_kind(&r["rule"]).0 == "skip" {
            remove_member(&mut out, r["at"].as_str().expect("at"));
        }
    }
    out
}

/// Whether the guest's raw answer meets the expectation: equal, once the members a skip with `guest_may_carry` lets the
/// guest carry are taken off its answer — the only change made to the guest's side.
fn guest_matches(expectation: &Value, guest: &Value, rules: &[Value]) -> bool {
    let mut guest = guest.clone();
    for r in rules {
        if let ("skip", arg) = rule_kind(&r["rule"]) {
            if arg["guest_may_carry"] == true {
                remove_member(&mut guest, r["at"].as_str().expect("at"));
            }
        }
    }
    *expectation == guest
}

/// Replays the cases with `answer` and asserts every one matches; returns (replayed, skipped) ids.
fn replay(name: &str, answer: &dyn Fn(&Value) -> Value) -> (Vec<String>, Vec<String>) {
    let golden = read_fixture(name);
    let (cases, skipped) = claude_cases(&golden);
    assert!(!cases.is_empty(), "{name} has claude cases");
    let mut drift = Vec::new();
    let mut replayed = Vec::new();
    for case in cases {
        let id = case["id"].as_str().expect("id");
        let rules: Vec<Value> = case["guest_rules"].as_array().cloned().unwrap_or_default();
        let expectation = guest_expectation(&case["expected"], &rules);
        let guest = as_written(answer(case));
        if !guest_matches(&expectation, &guest, &rules) {
            drift.push(format!(
                "case {id}:\nexpected {}\nguest    {}",
                serde_json::to_string(&expectation).expect("json"),
                serde_json::to_string(&guest).expect("json")
            ));
        }
        replayed.push(id.to_owned());
    }
    eprintln!(
        "{name}: {} claude cases replayed, {} skipped as native-only {skipped:?}",
        replayed.len(),
        skipped.len()
    );
    assert!(
        drift.is_empty(),
        "{} of {} claude cases of {name} differ:\n{}",
        drift.len(),
        replayed.len(),
        drift.join("\n")
    );
    (replayed, skipped)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|v| v.as_str().expect("a string").to_owned())
        .collect()
}

fn opt_string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn reason_json(reason: &m::Reason) -> Value {
    json!({
        "code": reason.code,
        "args": serde_json::from_str::<Value>(&reason.args_json).expect("reason args are JSON"),
        "line": reason.line,
    })
}

// ── materialize + terminal-launch ─────────────────────────────────────────────────────────

fn skill_refs(value: &Value) -> Vec<m::SkillRef> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| m::SkillRef {
            name: s["name"].as_str().expect("name").to_owned(),
            dir: at(s["dir"].as_str().expect("dir")),
        })
        .collect()
}

fn launch_req(input: &Value, constants: &Value) -> m::LaunchReq {
    let kit = &input["kit"];
    let plan = &kit["plan"];
    let resume = input["launch"]["resume"] == true;
    let endpoint = &constants["endpoint"];
    let session = if resume {
        m::SessionRef::Resume(
            constants["stored_session_id"]
                .as_str()
                .expect("sid")
                .to_owned(),
        )
    } else {
        // claude's manifest puts {sid} in new_session_args: Engram assigns the id.
        m::SessionRef::Assigned(
            constants["fresh_session_id"]
                .as_str()
                .expect("sid")
                .to_owned(),
        )
    };
    let mail = (input["launch"]["control"] == true).then(|| m::MailAttachment {
        url: endpoint["url"].as_str().expect("url").to_owned(),
        mcp_config_file: opt_string(&endpoint["mcp_config_file"][HARNESS]),
        token_placeholder: endpoint["token_placeholder"]
            .as_str()
            .expect("placeholder")
            .to_owned(),
        token_env_placeholder: endpoint["token_env_placeholder"]
            .as_str()
            .expect("placeholder")
            .to_owned(),
        grants: endpoint["grants"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| match (g.get("mcp"), g.get("cli")) {
                (Some(t), _) => m::ToolGrant::Mcp(m::McpTool {
                    server: t["server"].as_str().expect("server").to_owned(),
                    tool: t["tool"].as_str().expect("tool").to_owned(),
                }),
                (_, Some(exe)) => m::ToolGrant::Cli(exe.as_str().expect("exe").to_owned()),
                _ => panic!("a grant is mcp or cli: {g}"),
            })
            .collect(),
        cli_mail_allowed: endpoint["mail_allowed"] == true,
        cli_exe: opt_string(&endpoint["cli_exe"]),
    });
    m::LaunchReq {
        agent_id: endpoint["agent_id"].as_str().expect("agent id").to_owned(),
        epoch: endpoint["epoch"].as_u64().expect("epoch") as u32,
        mode: match input["mode"].as_str() {
            Some("terminal") => m::LaunchMode::Terminal,
            Some("chat") => m::LaunchMode::Chat,
            other => panic!("mode {other:?}"),
        },
        cwd: at(input["cwd"].as_str().expect("cwd")),
        session,
        profile_env: serde_json::from_value(constants["profile_env"].clone()).expect("profile env"),
        extra_args: strings(&input["extra_args"]),
        user_cli_path: None,
        kit: m::LaunchKit {
            plan: m::LaunchPlan {
                instructions: plan["instructions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| m::SourceRef {
                        path: s["path"].as_str().expect("path").to_owned(),
                        file: at(s["file"].as_str().expect("file")),
                    })
                    .collect(),
                skills: skill_refs(&plan["skills"]),
                raw_settings: plan["raw_settings"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| m::RawSetting {
                        preset: r["preset"].as_str().expect("preset").to_owned(),
                        source: r["source"].as_str().expect("source").to_owned(),
                        line: r["line"].as_u64().map(|l| l as u32),
                        value_json: r["value"].to_string(),
                    })
                    .collect(),
                hooks: plan["hooks"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|h| m::HookRef {
                        path: h["path"].as_str().expect("path").to_owned(),
                        dir: at(h["dir"].as_str().expect("dir")),
                        definition_json: h["definition"].to_string(),
                    })
                    .collect(),
                include_priming: plan["include_priming"] == true,
                notices: Vec::new(),
                real: plan["real"] == true,
                folders: strings(&plan["folders"]).iter().map(|f| at(f)).collect(),
                extra_skill_roots: strings(&plan["extra_skill_roots"])
                    .iter()
                    .map(|f| at(f))
                    .collect(),
            },
            volatile_dir: opt_at(&kit["volatile_dir"]),
            instructions_file: opt_at(&kit["instructions_file"]),
            instructions_text: opt_string(&kit["instructions_text"]),
            skills: skill_refs(&kit["skills"]),
            instructions_hash: opt_string(&kit["instructions_hash"]),
            last_applied_instructions_hash: opt_string(&kit["last_applied_instructions_hash"]),
        },
        mail,
    }
}

fn artifacts_json(a: &m::Artifacts) -> Value {
    json!({
        "real": a.real,
        "args": a.args.iter().map(|x| norm_text(x)).collect::<Vec<_>>(),
        "instructions_file": a.instructions_file.as_deref().map(norm_path),
        "skill_roots": a.skill_roots.iter().map(|p| norm_path(p)).collect::<Vec<_>>(),
        "settings_file": a.settings_file.as_deref().map(norm_path),
        "add_dirs": a.add_dirs.iter().map(|p| norm_path(p)).collect::<Vec<_>>(),
        "env": a.env,
        "config_args": a.config_args.iter().map(|x| norm_text(x)).collect::<Vec<_>>(),
        "hook_args": a.hook_args,
        "hook_config": a.hook_config_json.as_deref().map(|text| serde_json::from_str::<Value>(text).expect("hook config JSON")),
        "hook_trust": a.hook_trust.iter().map(|t| json!({
            "key": norm_text(&t.key),
            "hash": t.hash,
            "from": norm_text(&t.from),
        })).collect::<Vec<_>>(),
        "instructions_override": a.instructions_override,
        "instructions_text": a.instructions_text,
        "instructions_changed": a.instructions_changed,
    })
}

/// The host's launch-folder confinement (agent `launch::place_in_volatile`): a path word that is empty, `.`, `..`, ends
/// with a dot or a space, or holds `:` is refused.
fn host_refuses_op(op: &m::FsOp) -> bool {
    let path = match op {
        m::FsOp::WriteFile(w) => &w.path,
        m::FsOp::LinkDir(l) => &l.link,
    };
    path.split('/').any(|word| {
        word.is_empty()
            || word == "."
            || word == ".."
            || word.ends_with(['.', ' '])
            || word.contains(':')
    })
}

fn materialize_answer(case: &Value, constants: &Value) -> Value {
    let req = launch_req(&case["input"], constants);
    match claude::launch::materialize(OS, &req) {
        Ok(materialized) => {
            let ops: Vec<Value> = materialized
                .ops
                .iter()
                .map(|op| match op {
                    m::FsOp::WriteFile(w) => {
                        json!({ "write_file": { "path": w.path, "contents": w.contents } })
                    }
                    m::FsOp::LinkDir(l) => {
                        json!({ "link_dir": { "link": l.link, "target": norm_path(&l.target) } })
                    }
                })
                .collect();
            let artifacts = artifacts_json(&materialized.artifacts);
            // Where the host's launch-folder confinement refuses an op it never calls terminal-launch.
            if materialized.ops.iter().any(host_refuses_op) {
                return json!({ "ops": ops, "result": { "ok": { "artifacts": artifacts } } });
            }
            let launch = match claude::launch::terminal_launch(OS, &req, &materialized.artifacts) {
                Ok(spec) => json!({ "ok": {
                    "program": norm_text(&spec.program),
                    "args": spec.args.iter().map(|a| norm_text(a)).collect::<Vec<_>>(),
                    "env": spec.env.iter().map(|(k, v)| (k.clone(), norm_text(v))).collect::<Vec<_>>(),
                    "cwd": norm_path(&spec.cwd),
                }}),
                Err(error) => json!({ "err": refusal_text(&error) }),
            };
            json!({
                "ops": ops,
                "result": { "ok": { "artifacts": artifacts, "launch": launch } },
            })
        }
        Err(error) => json!({ "ops": [], "result": { "err": refusal_text(&error) } }),
    }
}

#[test]
fn claude_materialize_and_terminal_launch_match_the_golden() {
    let golden = read_fixture("materialize.json");
    let constants = golden["constants"].clone();
    let (replayed, skipped) = replay("materialize.json", &|case| {
        materialize_answer(case, &constants)
    });
    assert!(
        replayed.iter().all(|id| id.starts_with("claude/terminal/")),
        "only terminal cases are replayed: {replayed:?}"
    );
    assert!(
        skipped.iter().all(|id| id.starts_with("claude/chat/")),
        "{skipped:?}"
    );
}

// ── resume-failure-kind ───────────────────────────────────────────────────────────────────

#[test]
fn claude_resume_failure_kind_matches_the_golden() {
    replay("resume-failure-kind.json", &|case| {
        let evidence = case["input"]["evidence"].as_str().expect("evidence");
        json!({ "kind": claude::resume_failure_kind(evidence) })
    });
}

// ── settings-* ────────────────────────────────────────────────────────────────────────────

/// The fixture's front-matter answers, keyed by (call, text): the goldens feed the checks a stand-in parser, so the
/// guest's own YAML parser is not compared here. A question the native view did not ask fails the case.
struct StandIn(Vec<(String, String, Value)>);

impl StandIn {
    fn of(value: &Value) -> Self {
        Self(
            value
                .as_array()
                .into_iter()
                .flatten()
                .map(|q| {
                    (
                        q["call"].as_str().expect("call").to_owned(),
                        q["text"].as_str().expect("text").to_owned(),
                        q["answer"].clone(),
                    )
                })
                .collect(),
        )
    }

    fn answer(&self, call: &str, text: &str) -> Result<&Value, FrontMatterError> {
        let (_, _, answer) = self
            .0
            .iter()
            .find(|(c, t, _)| c == call && t == text)
            .unwrap_or_else(|| panic!("the native view never asked {call} of {text:?}"));
        match (answer.get("ok"), answer.get("err")) {
            (Some(ok), _) => Ok(ok),
            (_, Some(err)) => Err(FrontMatterError {
                message: err["message"].as_str().expect("message").to_owned(),
                line: err["line"].as_u64().map(|l| l as u32),
            }),
            _ => panic!("a front-matter answer is ok or err: {answer}"),
        }
    }
}

impl FrontMatterParser for StandIn {
    fn paths(&self, text: &str) -> Result<PathsFrontMatter, FrontMatterError> {
        let ok = self.answer("paths", text)?;
        Ok(PathsFrontMatter {
            paths: Some(ok["paths"].clone()).filter(|v| !v.is_null()),
        })
    }

    fn subagent(&self, text: &str) -> Result<SubagentFrontMatter, FrontMatterError> {
        let ok = self.answer("subagent", text)?;
        Ok(SubagentFrontMatter {
            name: Some(ok["name"].clone()).filter(|v| !v.is_null()),
            description: Some(ok["description"].clone()).filter(|v| !v.is_null()),
            has_hooks: ok["has_hooks"] == true,
            has_pre_tool_use: ok["has_pre_tool_use"] == true,
            has_permission_request: ok["has_permission_request"] == true,
            other: ok["other"].as_object().cloned().unwrap_or_else(Map::new),
        })
    }

    fn skill(&self, text: &str) -> Result<SkillFrontMatter, FrontMatterError> {
        let ok = self.answer("skill", text)?;
        Ok(SkillFrontMatter {
            name: opt_string(&ok["name"]),
            description: opt_string(&ok["description"]),
            metadata: SkillMetadata {
                short_description: opt_string(&ok["short_description"]),
            },
        })
    }

    fn is_yaml_value(&self, text: &str) -> bool {
        self.0
            .iter()
            .find(|(c, t, _)| c == "is_yaml_value" && t == text)
            .unwrap_or_else(|| panic!("the native view never asked is_yaml_value of {text:?}"))
            .2
            == true
    }
}

fn listing(value: &Value) -> m::FolderListing {
    m::FolderListing {
        entries: value["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| match (e.get("file"), e.get("unentered_link")) {
                (Some(p), _) => m::FolderEntry::File(p.as_str().expect("path").to_owned()),
                (_, Some(p)) => m::FolderEntry::UnenteredLink(p.as_str().expect("path").to_owned()),
                _ => panic!("an entry is file or unentered_link: {e}"),
            })
            .collect(),
        texts: value["texts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| m::FileText {
                path: t["path"].as_str().expect("path").to_owned(),
                text: match (t["text"].get("ok"), t["text"].get("err")) {
                    (Some(ok), _) => Ok(ok.as_str().expect("text").to_owned()),
                    (_, Some(err)) => Err(err.as_str().expect("message").to_owned()),
                    _ => panic!("a text is ok or err: {t}"),
                },
            })
            .collect(),
    }
}

fn load_kind(kind: m::FolderLoadKind) -> &'static str {
    match kind {
        m::FolderLoadKind::Instructions => "instructions",
        m::FolderLoadKind::Rule => "rule",
        m::FolderLoadKind::Skill => "skill",
        m::FolderLoadKind::Agent => "agent",
        m::FolderLoadKind::Command => "command",
        m::FolderLoadKind::SkillRoot => "skill-root",
    }
}

fn loads_json(loads: &[m::FolderLoad]) -> Value {
    loads
        .iter()
        .map(|l| json!({ "kind": load_kind(l.kind), "path": norm_path(&l.path) }))
        .collect()
}

fn load_set_json(set: &m::FolderLoadSet) -> Value {
    json!({
        "loads": loads_json(&set.loads),
        "unsure": set.unsure.iter().map(|u| json!({
            "kind": u.kind.map(load_kind),
            "path": norm_path(&u.path),
            "why": match &u.why {
                m::UnsureWhy::Unreadable(message) => json!({ "unreadable": message }),
                m::UnsureWhy::FrontMatter(e) => json!({ "front-matter": { "message": e.message, "line": e.line } }),
                m::UnsureWhy::Link => json!("link"),
                m::UnsureWhy::DashesInFrontMatter => json!("dashes-in-front-matter"),
                m::UnsureWhy::UnclearPaths => json!("unclear-paths"),
                m::UnsureWhy::EmptyBody => json!("empty-body"),
                m::UnsureWhy::HookKeys => json!("hook-keys"),
                m::UnsureWhy::SkillFileInCommandFolder => json!("skill-file-in-command-folder"),
            },
        })).collect::<Vec<_>>(),
        "malformed": set.malformed.iter().map(|x| json!({ "path": norm_path(&x.path), "why": reason_json(&x.why) })).collect::<Vec<_>>(),
        "skill_names": set.skill_names.iter().map(|x| json!({ "path": norm_path(&x.path), "name": x.name })).collect::<Vec<_>>(),
        "omitted": loads_json(&set.omitted),
        "carried": loads_json(&set.carried),
    })
}

fn result_json<T>(result: Result<T, m::Reason>, ok: impl Fn(T) -> Value) -> Value {
    match result {
        Ok(value) => json!({ "ok": ok(value) }),
        Err(reason) => json!({ "err": reason_json(&reason) }),
    }
}

fn settings_answer(case: &Value) -> Value {
    let input = &case["input"];
    use claude::settings as s;
    match input["call"].as_str().expect("call") {
        "settings-loads" => {
            let loads = s::loads();
            json!({
                "instructions": match loads.instructions {
                    m::InstructionLoad::All => "all",
                    m::InstructionLoad::BuiltinPrimingOnly => "builtin-priming-only",
                },
                "skills": loads.skills,
                "hooks": loads.hooks,
            })
        }
        "settings-accepts-skill-name" => json!(s::accepts_skill_name()),
        "settings-folder-entry-blocks" => {
            json!(s::folder_entry_blocks(&at(input["folder"]
                .as_str()
                .expect("folder"))))
        }
        "settings-working-folder-blocks" => {
            json!(s::working_folder_blocks().as_ref().map(reason_json))
        }
        "settings-notice-codes" => {
            let codes = s::notice_codes();
            json!({
                "omitted": codes.omitted,
                "folder_omitted": codes.folder_omitted,
                "same_name": codes.same_name,
                "hooks_omitted": codes.hooks_omitted,
            })
        }
        "settings-folder-listing-at-launch" => json!(s::folder_listing_at_launch()),
        "settings-folder-load-set" => {
            let folder = &input["folder"];
            load_set_json(&s::folder_load_set(
                OS,
                &listing(folder),
                &StandIn::of(&folder["front_matter"]),
            ))
        }
        "settings-skill-format" => match s::skill_format() {
            m::SkillFormat::NotChecked => json!("not-checked"),
            m::SkillFormat::Valid(identity) => {
                json!({ "valid": { "name": identity.name, "description": identity.description } })
            }
            m::SkillFormat::Invalid(reason) => json!({ "invalid": reason_json(&reason) }),
        },
        "settings-command-line-args" => result_json(s::command_line_args(), |args| json!(args)),
        "settings-command-line-fits" => result_json(s::command_line_fits(), |notices| {
            notices.iter().map(reason_json).collect()
        }),
        "settings-instructions-append" => json!(s::instructions_append()),
        "settings-native-skill-roots" => {
            let roots = s::native_skill_roots();
            json!({
                "fixed": roots.fixed.iter().map(|p| norm_path(p)).collect::<Vec<_>>(),
                "per_folder": roots.per_folder,
                "project_markers": roots.project_markers,
            })
        }
        "settings-root-skills" => load_set_json(&s::root_skills()),
        other => panic!("unknown settings call {other}"),
    }
}

#[test]
fn claude_settings_match_the_golden() {
    let (replayed, _) = replay("settings.json", &settings_answer);
    let calls: BTreeSet<String> = read_fixture("settings.json")["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .filter(|c| replayed.iter().any(|id| c["id"] == id.as_str()))
        .map(|c| c["input"]["call"].as_str().expect("call").to_owned())
        .collect();
    assert_eq!(
        calls.len(),
        13,
        "every settings export is replayed: {calls:?}"
    );
}

// ── usage-probe-spec + usage-parse ────────────────────────────────────────────────────────

fn guest_spec() -> m::ProbeSpec {
    claude::usage::probe_spec()
}

/// The id the spec's wait-for looks for — the request id the guest wrote.
fn request_id(spec: &m::ProbeSpec) -> String {
    spec.steps
        .iter()
        .find_map(|s| match s {
            m::ProbeStep::WaitFor(w) => Some(w.text.clone()),
            _ => None,
        })
        .expect("a wait-for step")
}

fn spec_json(spec: &m::ProbeSpec) -> Value {
    let id = request_id(spec);
    let token = |text: &str| text.replace(&id, REQUEST_ID_TOKEN);
    json!({
        "program": spec.program,
        "args": spec.args,
        "env_set": spec.env_set,
        "files": spec.files.iter().map(|f| json!({ "path": f.path, "contents": f.contents })).collect::<Vec<_>>(),
        "steps": spec.steps.iter().map(|s| match s {
            m::ProbeStep::WriteLine(line) => json!({ "write-line": token(line) }),
            m::ProbeStep::WaitFor(w) => json!({ "wait-for": { "text": token(&w.text), "timeout_ms": w.timeout_ms } }),
            m::ProbeStep::CloseStdin => json!("close-stdin"),
        }).collect::<Vec<_>>(),
        "grace_ms": spec.grace_ms,
        "timeout_ms": spec.timeout_ms,
        "cooldown_ms": spec.cooldown_ms,
    })
}

#[test]
fn claude_usage_probe_spec_is_the_pinned_spec() {
    let golden = read_fixture("usage-parse.json");
    assert_eq!(
        as_written(spec_json(&guest_spec())),
        golden["constants"]["probe_specs"][HARNESS]
    );
}

/// The WIT host running `spec` against the case's scripted output (WIT `probe-spec`): the verdict and, unless the host
/// answers timeout itself, the probe-output it hands usage-parse (every WIT field). A read error gives no line; its
/// text is `read-error`.
fn host_run(spec: &m::ProbeSpec, input: &Value) -> (&'static str, Option<m::ProbeOutput>) {
    let lines = strings(&input["stdout_lines"]);
    let end_timeout = input["end"] == "timeout";
    let exit = (!input["exit"].is_null()).then(|| m::ProbeExit {
        code: input["exit"]["code"].as_i64().map(|c| c as i32),
        not_installed: input["exit"]["not_installed"] == true,
    });
    let last_wait = spec
        .steps
        .iter()
        .rposition(|s| matches!(s, m::ProbeStep::WaitFor(_)));
    let mut next = 0;
    let mut write_error = opt_string(&input["write_error"]);
    let (mut failed_write, mut eof_step, mut answered) = (None, None, false);
    'steps: for (k, step) in spec.steps.iter().enumerate() {
        match step {
            m::ProbeStep::WriteLine(_) => {
                if let Some(error) = write_error.take() {
                    failed_write = Some(error);
                    break;
                }
            }
            m::ProbeStep::CloseStdin => {}
            m::ProbeStep::WaitFor(wait) => loop {
                if let Some(line) = lines.get(next) {
                    next += 1;
                    if line.contains(wait.text.as_str()) {
                        answered = Some(k) == last_wait;
                        break;
                    }
                } else if end_timeout {
                    return ("host-timeout", None);
                } else {
                    eof_step = Some(k as u32);
                    break 'steps;
                }
            },
        }
    }
    let exit = match (end_timeout, exit) {
        (true, _) | (false, None) if !answered => return ("host-timeout", None),
        (true, _) => None,
        (false, exit) => exit,
    };
    let output = m::ProbeOutput {
        stdout_lines: lines,
        exit,
        timed_out_step: None,
        eof_step,
        write_error: failed_write,
        read_error: opt_string(&input["read_error"]),
        stderr_lines: input["stderr_lines"].as_u64().unwrap_or(0) as u32,
    };
    (
        if answered { "answered" } else { "not-answered" },
        Some(output),
    )
}

fn window_json(window: &Option<m::WindowObs>) -> Value {
    match window {
        Some(w) => json!({ "used_pct": w.used_pct, "resets_at": w.resets_at }),
        None => Value::Null,
    }
}

fn detail_json(detail: &Option<m::UsageDetail>) -> Value {
    match detail {
        Some(d) => json!({ "kind": d.kind, "code": d.code, "upstream": d.upstream }),
        None => Value::Null,
    }
}

fn usage_result_json(result: Result<m::UsageObservation, m::ProbeError>) -> Value {
    match result {
        Ok(o) => json!({ "observation": {
            "five_hour": window_json(&o.five_hour),
            "weekly": window_json(&o.weekly),
            "model_scoped": o.model_scoped.as_ref().map(|list| list.iter().map(|s| json!({
                "label": s.label,
                "window": window_json(&Some(s.window)),
            })).collect::<Vec<_>>()),
            "plan": o.plan,
            "limits_unavailable": detail_json(&o.limits_unavailable),
        }}),
        Err(e) => {
            let (kind, text, retry_after_ms) = match &e.kind {
                m::ProbeErrorKind::NotInstalled => ("not_installed", None, None),
                m::ProbeErrorKind::Unauthenticated => ("unauthenticated", None, None),
                m::ProbeErrorKind::RateLimited(after) => ("rate_limited", None, *after),
                m::ProbeErrorKind::Unsupported => ("unsupported", None, None),
                m::ProbeErrorKind::Timeout => ("timeout", None, None),
                m::ProbeErrorKind::Spawn(t) => ("spawn", Some(t.clone()), None),
                m::ProbeErrorKind::Io(t) => ("io", Some(t.clone()), None),
                m::ProbeErrorKind::Parse(t) => ("parse", Some(t.clone()), None),
                m::ProbeErrorKind::Upstream(t) => ("upstream", Some(t.clone()), None),
            };
            json!({ "error": {
                "class": { "kind": kind, "text": text, "retry_after_ms": retry_after_ms },
                "detail": detail_json(&e.detail),
            }})
        }
    }
}

fn usage_answer(case: &Value) -> Value {
    let spec = guest_spec();
    let id = request_id(&spec);
    let mut input = case["input"].clone();
    each_string(&mut input["stdout_lines"], &|line| {
        *line = line.replace(REQUEST_ID_TOKEN, &id)
    });
    let (verdict, output) = host_run(&spec, &input);
    let token = |value: Value| -> Value {
        serde_json::from_str(&value.to_string().replace(&id, REQUEST_ID_TOKEN)).expect("JSON")
    };
    let mut answer = json!({
        "host": {
            "verdict": verdict,
            "probe_output": output.as_ref().map(|o| token(json!({
                "stdout_lines": o.stdout_lines,
                "exit": o.exit.map(|e| json!({ "code": e.code, "not_installed": e.not_installed })),
                "timed_out_step": o.timed_out_step,
                "eof_step": o.eof_step,
                "write_error": o.write_error,
                "read_error": o.read_error,
                "stderr_lines": o.stderr_lines,
            }))),
        },
    });
    if let Some(output) = &output {
        answer["result"] = usage_result_json(claude::usage::parse(output));
    }
    if case["input"]["record_command"] == true {
        answer["command"] = json!({
            "program": spec.program,
            "args": spec.args,
            "env_set": spec.env_set,
            "files": spec.files.iter().map(|f| json!({ "path": f.path, "contents": f.contents })).collect::<Vec<_>>(),
        });
    }
    answer
}

#[test]
fn claude_usage_parse_matches_the_golden() {
    replay("usage-parse.json", &usage_answer);
}

/// Only chat cases (native `chat.legacy` until S52.5) stay unreplayed, every claude id a fixture lists as native-only
/// names one of its cases, and the counts are pinned: a case added to or dropped from a fixture, or a terminal case
/// moved to the native-only list, fails here until this table is updated on purpose.
#[test]
fn only_claude_chat_cases_are_skipped_and_the_counts_are_pinned() {
    // (fixture, claude cases replayed, claude cases skipped)
    const COUNTS: [(&str, usize, usize); 4] = [
        ("materialize.json", 21, 4),
        ("resume-failure-kind.json", 13, 0),
        ("settings.json", 67, 0),
        ("usage-parse.json", 43, 0),
    ];
    let mut total = (0, 0);
    for (name, replayed, skipped_count) in COUNTS {
        let golden = read_fixture(name);
        let (replay, skipped) = claude_cases(&golden);
        for id in &skipped {
            assert!(
                id.starts_with("claude/chat/"),
                "{name}: the terminal case {id} is listed native-only"
            );
        }
        let ids: BTreeSet<&str> = golden["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .filter_map(|c| c["id"].as_str())
            .collect();
        for listed in strings(&golden["native_cases"]["ids"]) {
            assert!(
                !listed.starts_with("claude/") || ids.contains(listed.as_str()),
                "{name}: native_cases lists {listed}, which is no case"
            );
        }
        assert_eq!(
            (replay.len(), skipped.len()),
            (replayed, skipped_count),
            "{name}: (replayed, skipped)"
        );
        total.0 += replay.len();
        total.1 += skipped.len();
    }
    assert_eq!(total, (144, 4), "claude total (replayed, skipped)");
}

//! Scripts for the fake ACP agent (format: the head of `src/bin/fake_acp/main.rs`) and a command that runs one. Only std and
//!   serde_json, so another test crate or a unit test can include this file by `#[path]`. The builders write the script's
//!   JSON and nothing else: what a test can say, the format says.
#![allow(dead_code)]

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Map, Value};

/// A script under construction.
#[derive(Default)]
pub struct Script {
    on_start: Vec<Value>,
    stop_reading: Option<Value>,
    rules: Vec<Value>,
    on_eof: Vec<Value>,
    record: Option<String>,
    ignore_unmatched: bool,
}

impl Script {
    pub fn new() -> Self {
        Self::default()
    }

    /// `initialize` answered with `caps` and `session/new` with `session_id`, both at once.
    pub fn handshake(self, caps: Value, session_id: &str) -> Self {
        self.on("initialize", vec![respond(initialize_result(caps))])
            .on("session/new", vec![respond(new_session_result(session_id))])
    }

    /// A rule for every occurrence of `method`.
    pub fn on(self, method: &str, actions: Vec<Value>) -> Self {
        self.rule(Rule::on(method).actions(actions))
    }

    /// A rule for the `nth` (1-based) occurrence of `method` only.
    pub fn on_nth(self, method: &str, nth: u64, actions: Vec<Value>) -> Self {
        self.rule(Rule::on(method).nth(nth).actions(actions))
    }

    /// Rules match in the order they are added.
    pub fn rule(mut self, rule: Rule) -> Self {
        self.rules.push(rule.0);
        self
    }

    pub fn on_start(mut self, actions: Vec<Value>) -> Self {
        self.on_start = actions;
        self
    }

    pub fn on_eof(mut self, actions: Vec<Value>) -> Self {
        self.on_eof = actions;
        self
    }

    /// Wait `ms` before the first read of stdin.
    pub fn stop_reading_ms(mut self, ms: u64) -> Self {
        self.stop_reading = Some(json!(ms));
        self
    }

    /// Never read stdin.
    pub fn never_read(mut self) -> Self {
        self.stop_reading = Some(json!("forever"));
        self
    }

    /// Append every incoming line to `path`.
    pub fn record(mut self, path: &Path) -> Self {
        self.record = Some(path.to_string_lossy().into_owned());
        self
    }

    /// Leave unmatched requests unanswered instead of answering `-32601`.
    pub fn ignore_unmatched(mut self) -> Self {
        self.ignore_unmatched = true;
        self
    }

    pub fn to_json(&self) -> Value {
        let mut script = Map::new();
        script.insert("on_start".into(), json!(self.on_start));
        if let Some(stall) = &self.stop_reading {
            script.insert("stop_reading".into(), stall.clone());
        }
        script.insert("rules".into(), json!(self.rules));
        script.insert("on_eof".into(), json!(self.on_eof));
        if let Some(record) = &self.record {
            script.insert("record".into(), json!(record));
        }
        if self.ignore_unmatched {
            script.insert("unmatched".into(), json!("ignore"));
        }
        Value::Object(script)
    }

    pub fn write_to(&self, path: &Path) {
        std::fs::write(path, self.to_json().to_string())
            .unwrap_or_else(|e| panic!("write the script {}: {e}", path.display()));
    }
}

/// One rule.
pub struct Rule(Value);

impl Rule {
    pub fn on(method: &str) -> Self {
        Self(json!({ "on": method, "actions": [] }))
    }

    pub fn nth(mut self, nth: u64) -> Self {
        self.0["nth"] = json!(nth);
        self
    }

    /// Stop reading stdin for `ms` right after the matched message.
    pub fn stop_reading_ms(mut self, ms: u64) -> Self {
        self.0["stop_reading"] = json!(ms);
        self
    }

    /// Never read stdin again after the matched message.
    pub fn stop_reading_forever(mut self) -> Self {
        self.0["stop_reading"] = json!("forever");
        self
    }

    pub fn actions(mut self, actions: Vec<Value>) -> Self {
        self.0["actions"] = json!(actions);
        self
    }
}

/// Finds a bin built next to the running test: `name` (with the platform's exe suffix) in an ancestor folder of the test
///   executable. For a unit test, which gets no `CARGO_BIN_EXE_*` — an integration test takes that instead. Cargo builds the
///   bins only when the run includes an integration test (not with `--lib`), so a run that builds none may find a stale one.
pub fn locate_bin(name: &str) -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .map(|dir| dir.join(&file))
        .find(|candidate| candidate.is_file())
}

/// `program` reading the script at `script`, stdio piped.
pub fn command(program: &Path, script: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

// ── Actions ───────────────────────────────────────────────────────────────────

pub fn respond(result: Value) -> Value {
    json!({ "do": "respond", "result": result })
}

/// Answers the oldest unanswered request of `method`.
pub fn respond_to(method: &str, result: Value) -> Value {
    json!({ "do": "respond", "result": result, "to": method })
}

pub fn error(code: i64, message: &str) -> Value {
    json!({ "do": "error", "code": code, "message": message })
}

/// An error whose message is built from values (`echo`, `concat`, ...).
pub fn error_with(code: i64, message: Value) -> Value {
    json!({ "do": "error", "code": code, "message": message })
}

pub fn error_to(method: &str, code: i64, message: &str) -> Value {
    json!({ "do": "error", "code": code, "message": message, "to": method })
}

/// A `session/update` in the trigger's session (or the last one the fake answered with).
pub fn update(update: Value) -> Value {
    json!({ "do": "update", "update": update })
}

pub fn update_in(session: &str, update: Value) -> Value {
    json!({ "do": "update", "update": update, "session": session })
}

pub fn notify(method: &str, params: Value) -> Value {
    json!({ "do": "notify", "method": method, "params": params })
}

pub fn request(method: &str, params: Value) -> Value {
    requests(method, params, 1)
}

pub fn requests(method: &str, params: Value, count: u64) -> Value {
    json!({ "do": "request", "method": method, "params": params, "count": count })
}

pub fn request_with_id(method: &str, params: Value, id: Value) -> Value {
    json!({ "do": "request", "method": method, "params": params, "id": id })
}

pub fn wait_answers(count: u64) -> Value {
    json!({ "do": "wait_answers", "count": count })
}

pub fn wait_for(method: &str, count: u64) -> Value {
    json!({ "do": "wait_for", "method": method, "count": count })
}

/// Waits until a file exists at `path` — a gate the test opens by creating it.
pub fn wait_file(path: &Path) -> Value {
    json!({ "do": "wait_file", "path": path.to_string_lossy() })
}

/// One line on the fake's stderr.
pub fn stderr_line(text: Value) -> Value {
    json!({ "do": "stderr", "text": text })
}

pub fn sleep(ms: u64) -> Value {
    json!({ "do": "sleep", "ms": ms })
}

pub fn exit(code: i32) -> Value {
    json!({ "do": "exit", "code": code })
}

pub fn crash() -> Value {
    json!({ "do": "crash" })
}

/// Runs `then` in the first fake process (or action) to create the file at `path`, `otherwise` in every later one.
pub fn claim(path: &Path, then: Vec<Value>, otherwise: Vec<Value>) -> Value {
    json!({ "do": "claim", "path": path.to_string_lossy(), "then": then, "otherwise": otherwise })
}

pub fn write_raw(raw: &str) -> Value {
    json!({ "do": "write", "raw": raw })
}

/// Spawns `program` with `args`.
pub fn spawn_program(tag: &str, program: &Path, args: &[&str]) -> Value {
    json!({ "do": "spawn", "tag": tag, "program": program.to_string_lossy(), "args": args })
}

/// Spawns `program` with `args`; a failed spawn is reported on stderr instead of ending the fake.
pub fn try_spawn_program(tag: &str, program: &Path, args: &[&str]) -> Value {
    json!({ "do": "try_spawn", "tag": tag, "program": program.to_string_lossy(), "args": args })
}

/// Spawns the fake as a plan child; `note` = words added to its command line and ignored.
pub fn spawn_plan(tag: &str, plan: Value, note: &[&str]) -> Value {
    json!({ "do": "spawn", "tag": tag, "plan": plan, "note": note })
}

/// A plan: start `children` (from [`plan_child`] / [`program_child`]), then sleep `sleep_ms` and exit.
pub fn plan(sleep_ms: u64, children: Vec<Value>) -> Value {
    json!({ "sleep_ms": sleep_ms, "children": children })
}

pub fn plan_child(tag: &str, plan: Value) -> Value {
    json!({ "tag": tag, "plan": plan })
}

pub fn program_child(tag: &str, program: &Path, args: &[&str]) -> Value {
    json!({ "tag": tag, "program": program.to_string_lossy(), "args": args })
}

// ── Values ────────────────────────────────────────────────────────────────────

/// The value at `pointer` in the triggering message.
pub fn echo(pointer: &str) -> Value {
    json!({ "$echo": pointer })
}

/// The value at `pointer` in the latest incoming message of `method`.
pub fn echo_from(method: &str, pointer: &str) -> Value {
    json!({ "$echo": pointer, "from": method })
}

pub fn pid(tag: &str) -> Value {
    json!({ "$pid": tag })
}

pub fn concat(parts: Vec<Value>) -> Value {
    json!({ "$concat": parts })
}

// ── ACP payloads ──────────────────────────────────────────────────────────────

/// `agentCapabilities`: `loadSession`, `sessionCapabilities.{resume, systemPrompt, additionalDirectories}`,
///   `mcpCapabilities.http`.
pub fn capabilities(
    load: bool,
    resume: bool,
    system_prompt: bool,
    additional_dirs: bool,
    mcp_http: bool,
) -> Value {
    let mut session = Map::new();
    for (key, on) in [
        ("resume", resume),
        ("systemPrompt", system_prompt),
        ("additionalDirectories", additional_dirs),
    ] {
        if on {
            session.insert(key.into(), json!({}));
        }
    }
    json!({
        "loadSession": load,
        "sessionCapabilities": session,
        "mcpCapabilities": { "http": mcp_http },
    })
}

pub fn initialize_result(caps: Value) -> Value {
    json!({ "protocolVersion": 1, "agentCapabilities": caps, "authMethods": [] })
}

pub fn new_session_result(session_id: &str) -> Value {
    json!({ "sessionId": session_id })
}

/// A `session/set_config_option` result whose options show these current values.
pub fn config_options_result(options: &[(&str, &str)]) -> Value {
    let options: Vec<Value> = options
        .iter()
        .map(|(id, value)| json!({ "id": id, "currentValue": value }))
        .collect();
    json!({ "configOptions": options })
}

/// A prompt response; `usage` = (input, output) tokens.
pub fn prompt_result(stop_reason: &str, usage: Option<(u64, u64)>) -> Value {
    let mut result = json!({ "stopReason": stop_reason });
    if let Some((input, output)) = usage {
        result["usage"] = json!({ "inputTokens": input, "outputTokens": output });
    }
    result
}

pub fn message_chunk(text: Value) -> Value {
    json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } })
}

pub fn thought_chunk(text: &str) -> Value {
    json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": text } })
}

/// A history user turn (sent before a `session/load` response).
pub fn user_chunk(text: &str) -> Value {
    json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": text } })
}

pub fn tool_call(id: &str, title: &str, kind: &str) -> Value {
    json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": title, "kind": kind, "status": "pending" })
}

pub fn tool_call_update(id: &str, status: &str) -> Value {
    json!({ "sessionUpdate": "tool_call_update", "toolCallId": id, "status": status })
}

/// The failed `mcp__<server>__startup` tool call an adapter reports for an MCP server that did not attach.
pub fn mcp_startup_failed(server: &str) -> Value {
    json!({
        "sessionUpdate": "tool_call",
        "toolCallId": format!("mcp-startup-{server}"),
        "title": format!("mcp__{server}__startup"),
        "kind": "other",
        "status": "failed",
    })
}

pub fn usage_update(meta: Value) -> Value {
    json!({ "sessionUpdate": "usage_update", "used": 0, "size": 0, "_meta": meta })
}

/// `session/request_permission` params; `options` = (optionId, kind).
pub fn permission_request(session: Value, tool_call_id: Value, options: &[(&str, &str)]) -> Value {
    let options: Vec<Value> = options
        .iter()
        .map(|(id, kind)| json!({ "optionId": id, "name": id, "kind": kind }))
        .collect();
    json!({
        "sessionId": session,
        "toolCall": { "toolCallId": tool_call_id },
        "options": options,
    })
}

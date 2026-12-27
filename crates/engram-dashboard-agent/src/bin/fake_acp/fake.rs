//! The engine of the fake ACP agent: the script, the stdin reader with rule dispatch, the actions and the plan children.
//! The script format is specified in the bin's head (`main.rs`).
// ADR-0475

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use engram_dashboard_platform::process::{process_start, ProcessStart};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use crate::acp::rpc::{self, Id, Inbound, RpcError};
use crate::acp::schema::method;

/// Where the script path comes from when no argument names it.
const SCRIPT_ENV: &str = "ENGRAM_FAKE_ACP_SCRIPT";

/// The first argument of a plan child; the second is its plan as JSON.
const CHILD_FLAG: &str = "--child";

/// A bad script, bad arguments, or an action the script cannot carry out.
const EXIT_SCRIPT_ERROR: i32 = 2;

/// A write to stdout failed — the client closed the pipe.
const EXIT_STDOUT_CLOSED: i32 = 3;

/// `crash`: the exit status Windows gives an aborted process (0xC0000409), as a plain exit — a real fault goes through Windows Error
///   Reporting, which can hold the process for tens of seconds. Elsewhere the status keeps its low byte (9).
const EXIT_CRASH: i32 = 0xC000_0409_u32 as i32;

/// The line a plan child prints after reporting its descendants.
const REPORT_DONE: &str = "done";

/// What a recorded secret is replaced with.
const RECORD_REDACTED: &str = "<redacted>";

pub(crate) fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(CHILD_FLAG) {
        plan_child(args.get(1).map(String::as_str))
    } else {
        let path = args
            .first()
            .map(PathBuf::from)
            .or_else(|| std::env::var_os(SCRIPT_ENV).map(PathBuf::from))
            .unwrap_or_else(|| die(&format!("no script: pass its path or set {SCRIPT_ENV}")));
        run(load(&path))
    }
}

/// Ends the process with [`EXIT_SCRIPT_ERROR`] and the reason on stderr.
fn die(reason: &str) -> ! {
    eprintln!("fake-acp: {reason}");
    std::process::exit(EXIT_SCRIPT_ERROR);
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    #[serde(default)]
    on_start: Vec<Action>,
    #[serde(default)]
    stop_reading: Option<Stall>,
    #[serde(default)]
    rules: Vec<Rule>,
    #[serde(default)]
    unmatched: Unmatched,
    #[serde(default)]
    on_eof: Vec<Action>,
    #[serde(default)]
    record: Option<PathBuf>,
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Unmatched {
    #[default]
    Error,
    Ignore,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    on: String,
    #[serde(default)]
    nth: Option<u64>,
    #[serde(default)]
    stop_reading: Option<Stall>,
    #[serde(default)]
    actions: Vec<Action>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(untagged)]
enum Stall {
    Ms(u64),
    Forever(Forever),
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Forever {
    Forever,
}

#[derive(Deserialize, Clone)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Respond {
        result: Value,
        #[serde(default)]
        to: Option<String>,
    },
    Error {
        code: i64,
        message: Value,
        #[serde(default)]
        data: Option<Value>,
        #[serde(default)]
        to: Option<String>,
    },
    Update {
        update: Value,
        #[serde(default)]
        session: Option<Value>,
    },
    Notify {
        method: String,
        #[serde(default = "empty_object")]
        params: Value,
    },
    Request {
        method: String,
        #[serde(default = "empty_object")]
        params: Value,
        #[serde(default = "one")]
        count: u64,
        #[serde(default)]
        id: Option<Value>,
    },
    WaitAnswers {
        count: u64,
    },
    WaitFor {
        method: String,
        #[serde(default = "one")]
        count: u64,
    },
    WaitFile {
        path: String,
    },
    Stderr {
        text: Value,
    },
    Sleep {
        ms: u64,
    },
    Spawn {
        tag: String,
        #[serde(default)]
        program: Option<String>,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default)]
        plan: Option<Plan>,
        #[serde(default)]
        note: Vec<String>,
    },
    TrySpawn {
        tag: String,
        program: String,
        #[serde(default)]
        args: Vec<String>,
    },
    Write {
        raw: String,
    },
    Exit {
        #[serde(default)]
        code: i32,
    },
    Crash,
    Claim {
        path: String,
        #[serde(default)]
        then: Vec<Action>,
        #[serde(default)]
        otherwise: Vec<Action>,
    },
}

fn empty_object() -> Value {
    Value::Object(Map::new())
}

fn one() -> u64 {
    1
}

/// What a plan child does: start its children, report them, sleep, exit.
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(deny_unknown_fields)]
struct Plan {
    #[serde(default)]
    sleep_ms: u64,
    #[serde(default)]
    children: Vec<ChildSpec>,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct ChildSpec {
    tag: String,
    #[serde(default)]
    program: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    plan: Option<Plan>,
    #[serde(default)]
    note: Vec<String>,
}

fn load(path: &Path) -> Script {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|e| die(&format!("cannot read the script {}: {e}", path.display())));
    serde_json::from_str(&text)
        .unwrap_or_else(|e| die(&format!("bad script {}: {e}", path.display())))
}

/// The message that started an action list — none for `on_start` and `on_eof`.
struct Trigger {
    method: String,
    id: Option<Id>,
    message: Value,
}

#[derive(Default)]
struct State {
    /// Incoming requests and notifications so far, by method.
    seen: HashMap<String, u64>,
    /// The latest incoming message of each method, whole.
    latest: HashMap<String, Value>,
    /// Incoming requests not yet answered, by method, oldest first.
    open: HashMap<String, VecDeque<Id>>,
    /// The id of the fake's next own request.
    next_id: i64,
    /// Answers to the fake's own requests so far.
    answers: u64,
    pids: HashMap<String, u32>,
    /// The last `sessionId` this fake answered with.
    session_id: Option<String>,
    /// Stdin has ended: a wait that is not met by now never will be.
    eof: bool,
}

struct Shared {
    out: Mutex<io::Stdout>,
    state: Mutex<State>,
    changed: Condvar,
    record: Option<Mutex<File>>,
    /// Every value seen under a `headers` or `env` key so far — replaced wherever it appears in a later record line too.
    secrets: Mutex<BTreeSet<String>>,
}

impl Shared {
    fn send(&self, line: &[u8]) {
        let mut out = lock(&self.out);
        if out.write_all(line).and_then(|()| out.flush()).is_err() {
            std::process::exit(EXIT_STDOUT_CLOSED);
        }
    }

    fn record(&self, n: u64, line: &[u8]) {
        let Some(record) = &self.record else {
            return;
        };
        let entry = match serde_json::from_slice::<Value>(line) {
            Ok(mut msg) => {
                let mut secrets = lock(&self.secrets);
                collect_secrets(&msg, &mut secrets);
                redact_secrets(&mut msg);
                // Longest first, so a value inside another does not leave the longer one's rest behind.
                let mut values: Vec<&str> = secrets.iter().map(String::as_str).collect();
                values.sort_by_key(|v| std::cmp::Reverse(v.len()));
                replace_in_strings(&mut msg, &values);
                json!({ "n": n, "msg": msg }).to_string()
            }
            // A line that is not JSON cannot be searched for its secrets, so only its size is kept.
            Err(_) => json!({ "n": n, "raw_bytes": line.len() }).to_string(),
        };
        let mut file = lock(record);
        let written = writeln!(file, "{entry}").and_then(|()| file.flush());
        if let Err(e) = written {
            die(&format!("cannot write the record: {e}"));
        }
    }

    /// Waits until `done` holds for the state; false when stdin ended first, after which it never will.
    fn wait(&self, done: impl Fn(&State) -> bool) -> bool {
        let mut state = lock(&self.state);
        while !done(&state) {
            if state.eof {
                return false;
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        true
    }
}

/// Replaces every occurrence of `values` inside the strings of `value`, keys included — not in numbers or literals, which a
///   short value such as `1` or `true` would turn into invalid JSON. A rewritten key that meets a key already in its object
///   takes a counter suffix (`<redacted>#2`, `#3`, …), so no field is lost.
fn replace_in_strings(value: &mut Value, values: &[&str]) {
    let replace = |text: &str| {
        let mut out = text.to_owned();
        for secret in values {
            if out.contains(secret) {
                out = out.replace(secret, RECORD_REDACTED);
            }
        }
        out
    };
    match value {
        Value::String(text) => *text = replace(text),
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| replace_in_strings(item, values)),
        Value::Object(fields) => {
            let entries = std::mem::take(fields);
            for (key, mut field) in entries {
                replace_in_strings(&mut field, values);
                let rewritten = replace(&key);
                let mut unique = rewritten.clone();
                let mut n = 1;
                while fields.contains_key(&unique) {
                    n += 1;
                    unique = format!("{rewritten}#{n}");
                }
                fields.insert(unique, field);
            }
        }
        _ => {}
    }
}

/// Adds every non-empty value under a `headers` or `env` key to `secrets`, and for a value of the form `<scheme> <token>`
///   (`Bearer …`) the token alone as well.
fn collect_secrets(value: &Value, secrets: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (key, field) in fields {
                if key == "headers" || key == "env" {
                    let values: Vec<&Value> = match field {
                        Value::Array(items) => items
                            .iter()
                            .map(|item| item.get("value").unwrap_or(item))
                            .collect(),
                        Value::Object(map) => map.values().collect(),
                        other => vec![other],
                    };
                    for value in values {
                        let text = match value {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        if let Some((scheme, token)) = text.split_once(' ') {
                            if scheme.chars().all(|c| c.is_ascii_alphabetic())
                                && !token.trim().is_empty()
                            {
                                secrets.insert(token.trim().to_owned());
                            }
                        }
                        if !text.is_empty() {
                            secrets.insert(text);
                        }
                    }
                } else {
                    collect_secrets(field, secrets);
                }
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect_secrets(item, secrets)),
        _ => {}
    }
}

/// Replaces every value under a `headers` or `env` key (the MCP server entries a client sends carry the bearer there).
fn redact_secrets(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                if key == "headers" || key == "env" {
                    redact_values(field);
                } else {
                    redact_secrets(field);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_secrets),
        _ => {}
    }
}

/// `[{name, value}]` → each `value`; `{name: value}` → each value.
fn redact_values(entries: &mut Value) {
    match entries {
        Value::Array(items) => {
            for item in items {
                match item.get_mut("value") {
                    Some(value) => *value = Value::from(RECORD_REDACTED),
                    None => *item = Value::from(RECORD_REDACTED),
                }
            }
        }
        Value::Object(fields) => {
            for value in fields.values_mut() {
                *value = Value::from(RECORD_REDACTED);
            }
        }
        other => *other = Value::from(RECORD_REDACTED),
    }
}

fn run(script: Script) -> ExitCode {
    let record = script.record.as_ref().map(|path| {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap_or_else(|e| die(&format!("cannot open the record {}: {e}", path.display())));
        Mutex::new(file)
    });
    let shared = Arc::new(Shared {
        out: Mutex::new(io::stdout()),
        state: Mutex::new(State {
            next_id: 1,
            ..State::default()
        }),
        changed: Condvar::new(),
        record,
        secrets: Mutex::new(BTreeSet::new()),
    });
    run_actions(&shared, None, &script.on_start);
    if let Some(stall) = script.stop_reading {
        pause(stall);
    }
    let running = read_stdin(&shared, &script.rules, script.unmatched);
    // Rules still running finish first, so a reply scripted before the EOF is not lost when the process ends.
    lock(&shared.state).eof = true;
    shared.changed.notify_all();
    for rule in running {
        let _ = rule.join();
    }
    run_actions(&shared, None, &script.on_eof);
    ExitCode::SUCCESS
}

fn pause(stall: Stall) {
    match stall {
        Stall::Ms(ms) => thread::sleep(Duration::from_millis(ms)),
        Stall::Forever(Forever::Forever) => loop {
            thread::park();
        },
    }
}

/// Reads stdin line by line until EOF, dispatching each message to its rule. Returns the rule threads still running.
fn read_stdin(shared: &Arc<Shared>, rules: &[Rule], unmatched: Unmatched) -> Vec<JoinHandle<()>> {
    let mut input = BufReader::new(io::stdin());
    let mut line = Vec::new();
    let mut n = 0;
    let mut running: Vec<JoinHandle<()>> = Vec::new();
    loop {
        line.clear();
        match input.read_until(b'\n', &mut line) {
            Ok(0) => return running,
            Ok(_) => {}
            Err(e) => die(&format!("cannot read stdin: {e}")),
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        n += 1;
        shared.record(n, &line);
        let trigger = match rpc::parse_line(&line) {
            None => continue,
            Some(Err(e)) => {
                eprintln!("fake-acp: line {n} is not a usable message: {e:?}");
                continue;
            }
            Some(Ok(Inbound::Response { .. })) => {
                lock(&shared.state).answers += 1;
                shared.changed.notify_all();
                continue;
            }
            Some(Ok(Inbound::Request { id, method, .. })) => Trigger {
                method,
                id: Some(id),
                message: serde_json::from_slice(&line).unwrap_or(Value::Null),
            },
            Some(Ok(Inbound::Notification { method, .. })) => Trigger {
                method,
                id: None,
                message: serde_json::from_slice(&line).unwrap_or(Value::Null),
            },
        };
        let nth = {
            let mut state = lock(&shared.state);
            let seen = state.seen.entry(trigger.method.clone()).or_insert(0);
            *seen += 1;
            let nth = *seen;
            state
                .latest
                .insert(trigger.method.clone(), trigger.message.clone());
            if let Some(id) = &trigger.id {
                state
                    .open
                    .entry(trigger.method.clone())
                    .or_default()
                    .push_back(id.clone());
            }
            nth
        };
        shared.changed.notify_all();
        let rule = rules
            .iter()
            .find(|r| r.on == trigger.method && r.nth.is_none_or(|k| k == nth));
        match rule {
            Some(rule) => {
                let shared = Arc::clone(shared);
                let actions = rule.actions.clone();
                running.retain(|rule| !rule.is_finished());
                running.push(thread::spawn(move || {
                    run_actions(&shared, Some(&trigger), &actions)
                }));
                if let Some(stall) = rule.stop_reading {
                    pause(stall);
                }
            }
            None if unmatched == Unmatched::Error => {
                if let Some(id) = &trigger.id {
                    answer_trigger(shared, &trigger, id, Err(RpcError::method_not_found()));
                }
            }
            None => {}
        }
    }
}

/// Runs the actions in order; a wait that stdin's end left unmet ends the list.
fn run_actions(shared: &Shared, trigger: Option<&Trigger>, actions: &[Action]) {
    for action in actions {
        if !run_action(shared, trigger, action) {
            eprintln!("fake-acp: stdin ended during a wait; the rest of the rule is skipped");
            return;
        }
    }
}

/// False when a wait can no longer be met.
fn run_action(shared: &Shared, trigger: Option<&Trigger>, action: &Action) -> bool {
    match action {
        Action::Respond { result, to } => {
            let result = substitute(shared, trigger, result);
            answer_or_die(shared, trigger, to.as_deref(), Ok(result));
        }
        Action::Error {
            code,
            message,
            data,
            to,
        } => {
            let message = match substitute(shared, trigger, message) {
                Value::String(text) => text,
                other => other.to_string(),
            };
            let error = RpcError {
                code: *code,
                message,
                data: data.as_ref().map(|d| substitute(shared, trigger, d)),
            };
            answer_or_die(shared, trigger, to.as_deref(), Err(error));
        }
        Action::Update { update, session } => {
            let session = match session {
                Some(session) => substitute(shared, trigger, session),
                None => trigger
                    .and_then(|t| t.message.pointer("/params/sessionId").cloned())
                    .or_else(|| lock(&shared.state).session_id.clone().map(Value::from))
                    .unwrap_or_else(|| Value::from("")),
            };
            let params =
                json!({ "sessionId": session, "update": substitute(shared, trigger, update) });
            send_line(
                shared,
                rpc::notification_line(method::SESSION_UPDATE, &params),
            );
        }
        Action::Notify { method, params } => {
            let params = substitute(shared, trigger, params);
            send_line(shared, rpc::notification_line(method, &params));
        }
        Action::Request {
            method,
            params,
            count,
            id,
        } => {
            for _ in 0..*count {
                let params = substitute(shared, trigger, params);
                let id = match id {
                    Some(id) => serde_json::from_value(id.clone())
                        .unwrap_or_else(|e| die(&format!("request: bad id: {e}"))),
                    None => {
                        let mut state = lock(&shared.state);
                        state.next_id += 1;
                        Id::Number(state.next_id - 1)
                    }
                };
                send_line(shared, rpc::request_line(&id, method, &params));
            }
        }
        Action::WaitAnswers { count } => return shared.wait(|state| state.answers >= *count),
        Action::WaitFor { method, count } => {
            return shared.wait(|state| state.seen.get(method).copied().unwrap_or(0) >= *count);
        }
        Action::WaitFile { path } => {
            let path = std::path::Path::new(path);
            while !path.exists() {
                if lock(&shared.state).eof {
                    return false;
                }
                thread::sleep(Duration::from_millis(10));
            }
        }
        Action::Stderr { text } => match substitute(shared, trigger, text) {
            Value::String(text) => eprintln!("{text}"),
            other => eprintln!("{other}"),
        },
        Action::Sleep { ms } => thread::sleep(Duration::from_millis(*ms)),
        Action::Spawn {
            tag,
            program,
            args,
            plan,
            note,
        } => {
            let spec = ChildSpec {
                tag: tag.clone(),
                program: program.clone(),
                args: args.clone(),
                plan: plan.clone(),
                note: note.clone(),
            };
            let started = spawn(&spec).unwrap_or_else(|e| die(&e));
            let mut state = lock(&shared.state);
            for started in started {
                eprintln!("fake-acp: pid {}", started.report());
                state.pids.insert(started.tag, started.pid);
            }
        }
        Action::TrySpawn { tag, program, args } => {
            let spec = ChildSpec {
                tag: tag.clone(),
                program: Some(program.clone()),
                args: args.clone(),
                plan: None,
                note: Vec::new(),
            };
            match spawn(&spec) {
                Ok(started) => {
                    let mut state = lock(&shared.state);
                    for started in started {
                        eprintln!("fake-acp: pid {}", started.report());
                        state.pids.insert(started.tag, started.pid);
                    }
                }
                Err(reason) => eprintln!("fake-acp: spawn failed {tag}: {reason}"),
            }
        }
        Action::Write { raw } => shared.send(raw.as_bytes()),
        Action::Exit { code } => std::process::exit(*code),
        Action::Crash => std::process::exit(EXIT_CRASH),
        Action::Claim {
            path,
            then,
            otherwise,
        } => {
            // Creating the file is atomic, so exactly one process — the first to get here — takes `then`.
            let first = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .is_ok();
            for action in if first { then } else { otherwise } {
                if !run_action(shared, trigger, action) {
                    return false;
                }
            }
        }
    }
    true
}

fn send_line(shared: &Shared, line: Result<Vec<u8>, serde_json::Error>) {
    match line {
        Ok(line) => shared.send(&line),
        Err(e) => die(&format!("cannot write a message: {e}")),
    }
}

/// Answers the trigger, or with `to` the oldest open request of that method.
fn answer_or_die(
    shared: &Shared,
    trigger: Option<&Trigger>,
    to: Option<&str>,
    outcome: Result<Value, RpcError>,
) {
    let request = trigger.and_then(|t| t.id.as_ref().map(|id| (t, id)));
    match (to, request) {
        (Some(method), _) => answer_open(shared, method, outcome),
        (None, Some((trigger, id))) => answer_trigger(shared, trigger, id, outcome),
        (None, None) => die("respond/error: the trigger is not a request"),
    }
}

fn answer_trigger(shared: &Shared, trigger: &Trigger, id: &Id, outcome: Result<Value, RpcError>) {
    if let Some(open) = lock(&shared.state).open.get_mut(&trigger.method) {
        open.retain(|o| o != id);
    }
    write_answer(shared, id, outcome);
}

fn answer_open(shared: &Shared, method: &str, outcome: Result<Value, RpcError>) {
    let id = lock(&shared.state)
        .open
        .get_mut(method)
        .and_then(VecDeque::pop_front)
        .unwrap_or_else(|| die(&format!("respond/error: no open {method} request")));
    write_answer(shared, &id, outcome);
}

fn write_answer(shared: &Shared, id: &Id, outcome: Result<Value, RpcError>) {
    let line = match &outcome {
        Ok(result) => {
            if let Some(session) = result.get("sessionId").and_then(Value::as_str) {
                lock(&shared.state).session_id = Some(session.to_owned());
            }
            rpc::response_line(id, result)
        }
        Err(error) => rpc::error_line(id, error),
    };
    send_line(shared, line);
}

/// Replaces `$echo`, `$pid` and `$concat` objects anywhere in a payload.
fn substitute(shared: &Shared, trigger: Option<&Trigger>, value: &Value) -> Value {
    match value {
        Value::Object(fields) => {
            if let Some(pointer) = fields.get("$echo") {
                let source = match fields.get("from").and_then(Value::as_str) {
                    Some(method) => lock(&shared.state).latest.get(method).cloned(),
                    None => trigger.map(|t| t.message.clone()),
                };
                let pointer = pointer
                    .as_str()
                    .unwrap_or_else(|| die("$echo: the pointer is not a string"));
                source
                    .and_then(|message| message.pointer(pointer).cloned())
                    .unwrap_or(Value::Null)
            } else if let Some(tag) = fields.get("$pid") {
                let tag = tag
                    .as_str()
                    .unwrap_or_else(|| die("$pid: the tag is not a string"));
                lock(&shared.state)
                    .pids
                    .get(tag)
                    .map_or(Value::Null, |pid| Value::from(*pid))
            } else if let Some(parts) = fields.get("$concat") {
                let parts = parts
                    .as_array()
                    .unwrap_or_else(|| die("$concat: not an array"));
                let mut text = String::new();
                for part in parts {
                    match substitute(shared, trigger, part) {
                        Value::String(s) => text.push_str(&s),
                        other => text.push_str(&other.to_string()),
                    }
                }
                Value::String(text)
            } else {
                Value::Object(
                    fields
                        .iter()
                        .map(|(k, v)| (k.clone(), substitute(shared, trigger, v)))
                        .collect(),
                )
            }
        }
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|v| substitute(shared, trigger, v))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// One process the fake started, with its start time when it could be read.
struct Started {
    tag: String,
    pid: u32,
    start: Option<u64>,
}

impl Started {
    /// Read while the spawner still holds the child's handle (Windows) or has not reaped it (POSIX), so the pid cannot
    ///   belong to another process yet.
    fn of(tag: &str, child: &Child) -> Self {
        let pid = child.id();
        let start = match process_start(pid) {
            ProcessStart::Known(start) => Some(start),
            ProcessStart::Gone | ProcessStart::Unknown => None,
        };
        Self {
            tag: tag.to_owned(),
            pid,
            start,
        }
    }

    /// `<tag> <pid> <start>`, `-` for a start time that could not be read.
    fn report(&self) -> String {
        match self.start {
            Some(start) => format!("{} {} {start}", self.tag, self.pid),
            None => format!("{} {} -", self.tag, self.pid),
        }
    }

    fn parse(line: &str) -> Result<Self, String> {
        let bad = || format!("a plan child reported {line:?}");
        let (rest, start) = line.rsplit_once(' ').ok_or_else(bad)?;
        let (tag, pid) = rest.rsplit_once(' ').ok_or_else(bad)?;
        let start = match start {
            "-" => None,
            start => Some(start.parse().map_err(|_| bad())?),
        };
        Ok(Self {
            tag: tag.to_owned(),
            pid: pid.parse().map_err(|_| bad())?,
            start,
        })
    }
}

/// Starts one child; a plan child's own descendants come back through its stdout. Returns every process started.
fn spawn(spec: &ChildSpec) -> Result<Vec<Started>, String> {
    match (&spec.program, &spec.plan) {
        (Some(_), Some(_)) => Err(format!("spawn {}: both program and plan", spec.tag)),
        (Some(_), None) if !spec.note.is_empty() => Err(format!(
            "spawn {}: note goes with a plan child, not a program",
            spec.tag
        )),
        (Some(program), None) => {
            let child = Command::new(program)
                .args(&spec.args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("spawn {}: {e}", spec.tag))?;
            Ok(vec![Started::of(&spec.tag, &child)])
        }
        (None, plan) => {
            let exe = std::env::current_exe().map_err(|e| format!("spawn {}: {e}", spec.tag))?;
            let plan = serde_json::to_string(&plan.clone().unwrap_or_default())
                .map_err(|e| format!("spawn {}: {e}", spec.tag))?;
            let mut child = Command::new(exe)
                .arg(CHILD_FLAG)
                .arg(plan)
                .args(&spec.note)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                // Its own failure reasons reach the fake's stderr.
                .stderr(Stdio::inherit())
                .spawn()
                .map_err(|e| format!("spawn {}: {e}", spec.tag))?;
            let mut started = vec![Started::of(&spec.tag, &child)];
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| format!("spawn {}: no report pipe", spec.tag))?;
            for line in BufReader::new(stdout).lines() {
                let line = line.map_err(|e| format!("spawn {}: {e}", spec.tag))?;
                if line == REPORT_DONE {
                    return Ok(started);
                }
                started.push(Started::parse(&line)?);
            }
            Err(format!(
                "spawn {}: the plan child ended before its report was done",
                spec.tag
            ))
        }
    }
}

/// A plan child: start the children, report every process started on stdout, then sleep and exit.
fn plan_child(plan: Option<&str>) -> ExitCode {
    let plan: Plan = plan
        .and_then(|p| serde_json::from_str(p).ok())
        .unwrap_or_else(|| die("--child: missing or bad plan"));
    let mut out = io::stdout();
    for spec in &plan.children {
        for started in spawn(spec).unwrap_or_else(|e| die(&e)) {
            // A parent that stopped reading only loses the report.
            let _ = writeln!(out, "{}", started.report());
        }
    }
    let _ = writeln!(out, "{REPORT_DONE}");
    let _ = out.flush();
    thread::sleep(Duration::from_millis(plan.sleep_ms));
    ExitCode::SUCCESS
}

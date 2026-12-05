//! Golden of the usage query parse (`UsageProbe::query` → WIT `usage-probe-spec` + `usage-parse`): what the native claude
//! and codex probes answer for one probe run — the stdout lines the process gave, how its stdout ended, its exit — and
//! what they wrote to its stdin on the way. Pinned before the policy moves into the built-in plugin guest, whose tests
//! replay `fixtures/harness-golden/usage-parse.json` and must answer the same observation or error class.
//!
//! The native probe drives a process through `ProbeSpawner`; here a scripted spawner plays the recorded run (the lines
//! in order whatever was written, a read error before the line it names, then end of stdout or a read that runs out of
//! time) and records the command, the scratch files and every written line.
//!
//! Replay = `usage_parse_matches_the_golden`; regenerate with the ignored `regenerate_usage_parse_golden` only for an
//! intended native change.
// ADR-0248
// ADR-0441

mod harness_golden;

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_agent::backend::usage_probe_for;
use engram_dashboard_agent::usage::{
    ExitInfo, ProbeChild, ProbeCommand, ProbeEnv, ProbeError, ProbeSpawner, UsageDetail,
    UsageObservation, WindowObs,
};
use harness_golden::{
    assert_header, assert_replay, assert_same_cases, guest_expectation, guest_matches,
    read_fixture, regenerate_requested, unwrap_console, write_fixture, GoldenFile, GuestRule, Norm,
    Replay, Rule, Skip, TempDir,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const NAME: &str = "usage-parse.json";

/// What the scripted child substitutes in a stdout line with the request id the probe wrote (claude draws a uuid).
const REQUEST_ID_TOKEN: &str = "<request-id>";
/// The token of the probe's scratch folder in recorded output.
const SCRATCH_TOKEN: &str = "<scratch>";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Case {
    id: String,
    input: Input,
    /// The spots the guest's answer is compared at differently ([`harness_golden::COMPARISON`]); every other spot
    /// binds the guest exactly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    guest_rules: Vec<GuestRule>,
    /// Why the native probe ended this run differently from the WIT host's verdict (`expected.host.verdict`) — set
    /// exactly where they differ; the guest's usage-parse answer is compared the same way either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    native_verdict_differs: Option<String>,
    expected: Value,
}

/// The guest's probe-spec for each harness (WIT `usage-probe-spec` — it does not see the run, so one per harness).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Constants {
    probe_specs: BTreeMap<String, ProbeSpec>,
}

/// WIT `probe-spec` as the guest must return it, fields in WIT order. `env-remove` / `env-remove-prefixes` are not
/// pinned (the native strip list depends on the daemon's env).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ProbeSpec {
    program: String,
    args: Vec<String>,
    env_set: Vec<(String, String)>,
    files: Vec<ProbeFile>,
    steps: Vec<Step>,
    grace_ms: u64,
    timeout_ms: u64,
    cooldown_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ProbeFile {
    path: String,
    contents: String,
}

/// WIT `probe-step`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Step {
    WriteLine(String),
    WaitFor { text: String, timeout_ms: u64 },
    CloseStdin,
}

/// One recorded probe run — the shape of WIT `probe-output` as the native probe sees it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Input {
    harness: String,
    /// stdout lines in order, line ends stripped; `<request-id>` stands for the request id the probe wrote.
    stdout_lines: Vec<String>,
    /// A stdout read error (a line over the bound, or a failed read), delivered before line `read_error_at`; reading
    /// goes on after it.
    #[serde(default)]
    read_error: Option<String>,
    /// The index in `stdout_lines` the read error comes before; `null` = after the last line. WIT `probe-output`
    /// carries no position — a case where it changes the native answer is one the guest cannot tell apart.
    #[serde(default)]
    read_error_at: Option<usize>,
    /// How stdout ends after the lines: `eof` (closed) or `timeout` (a read that runs past the deadline).
    #[serde(default)]
    end: End,
    /// The exit the host saw once stdout ended; `null` = it had not exited (a wait runs past the deadline).
    #[serde(default)]
    exit: Option<Exit>,
    /// The OS error text of the first stdin write, when that write fails.
    #[serde(default)]
    write_error: Option<String>,
    #[serde(default)]
    stderr_lines: u32,
    /// Also record the command and scratch files the probe asked for (`expected.command`).
    #[serde(default)]
    record_command: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum End {
    #[default]
    Eof,
    Timeout,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Exit {
    code: Option<i32>,
    not_installed: bool,
}

/// One thing the probe did with the child.
#[derive(Debug, Clone, PartialEq)]
enum Event {
    Write(String),
    Read,
    Close,
}

/// What the run recorded beyond the answer.
#[derive(Default)]
struct Seen {
    /// What the probe did with the child, in order, up to and including closing stdin (the reads after it drain).
    events: Vec<Event>,
    /// The time the probe gave its first read after closing stdin — the after-answer grace.
    grace: Option<Duration>,
    /// Every line the probe tried to write, the failed one included.
    attempted: Vec<String>,
    /// The lines whose write succeeded.
    written: Vec<String>,
    request_id: Option<String>,
    command: Option<Value>,
}

struct ScriptedSpawner {
    input: Input,
    seen: Arc<Mutex<Seen>>,
}

impl ProbeSpawner for ScriptedSpawner {
    fn spawn(
        &self,
        cmd: &ProbeCommand,
        _deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        let norm = Norm::with(&[(cmd.cwd.as_path(), SCRATCH_TOKEN)]);
        let (_, program, args) = unwrap_console(&cmd.program, &cmd.args);
        let mut files: Vec<(String, String)> = std::fs::read_dir(&cmd.cwd)
            .expect("the scratch folder exists at spawn")
            .map(|entry| {
                let entry = entry.expect("a scratch entry");
                (
                    entry.file_name().to_string_lossy().into_owned(),
                    std::fs::read_to_string(entry.path()).expect("a scratch file is text"),
                )
            })
            .collect();
        files.sort();
        self.seen.lock().unwrap().command = Some(json!({
            "program": norm.text(&program),
            "args": args.iter().map(|a| norm.text(a)).collect::<Vec<_>>(),
            "cwd": norm.path(&cmd.cwd),
            "env_set": cmd.env_set,
            "files": files.iter().map(|(path, contents)| json!({"path": path, "contents": contents})).collect::<Vec<_>>(),
        }));
        Ok(Box::new(ScriptedChild {
            lines: self.input.stdout_lines.clone().into(),
            read_error: self.input.read_error.clone(),
            read_error_at: self
                .input
                .read_error_at
                .unwrap_or(self.input.stdout_lines.len()),
            delivered: 0,
            end: self.input.end,
            exit: self.input.exit,
            write_error: self.input.write_error.clone(),
            stderr_lines: self.input.stderr_lines,
            seen: self.seen.clone(),
            closed: false,
        }))
    }

    fn spawn_resolved(
        &self,
        cmd: &ProbeCommand,
        deadline: Instant,
    ) -> Result<Box<dyn ProbeChild>, ProbeError> {
        self.spawn(cmd, deadline)
    }
}

struct ScriptedChild {
    lines: VecDeque<String>,
    read_error: Option<String>,
    read_error_at: usize,
    delivered: usize,
    end: End,
    exit: Option<Exit>,
    write_error: Option<String>,
    stderr_lines: u32,
    seen: Arc<Mutex<Seen>>,
    closed: bool,
}

impl ProbeChild for ScriptedChild {
    fn write_line(&mut self, line: &str, _deadline: Instant) -> Result<(), ProbeError> {
        let mut seen = self.seen.lock().unwrap();
        if seen.request_id.is_none() {
            seen.request_id = serde_json::from_str::<Value>(line).ok().and_then(|v| {
                v.get("request_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        }
        seen.attempted.push(line.to_owned());
        if !self.closed {
            seen.events.push(Event::Write(line.to_owned()));
        }
        if let Some(error) = self.write_error.take() {
            return Err(ProbeError::Io(error));
        }
        seen.written.push(line.to_owned());
        Ok(())
    }

    fn close_stdin(&mut self) {
        if !self.closed {
            self.closed = true;
            self.seen.lock().unwrap().events.push(Event::Close);
        }
    }

    fn read_line(&mut self, deadline: Instant) -> Result<Option<String>, ProbeError> {
        {
            let mut seen = self.seen.lock().unwrap();
            if !self.closed {
                seen.events.push(Event::Read);
            } else if seen.grace.is_none() {
                seen.grace = Some(deadline.saturating_duration_since(Instant::now()));
            }
        }
        if self.delivered >= self.read_error_at {
            if let Some(error) = self.read_error.take() {
                return Err(ProbeError::Io(error));
            }
        }
        if let Some(line) = self.lines.pop_front() {
            self.delivered += 1;
            let id = self
                .seen
                .lock()
                .unwrap()
                .request_id
                .clone()
                .unwrap_or_default();
            return Ok(Some(line.replace(REQUEST_ID_TOKEN, &id)));
        }
        if let Some(error) = self.read_error.take() {
            return Err(ProbeError::Io(error));
        }
        match self.end {
            End::Eof => Ok(None),
            End::Timeout => Err(ProbeError::Timeout),
        }
    }

    fn wait_exit(&mut self, _deadline: Instant) -> Result<ExitInfo, ProbeError> {
        self.exit
            .map(|exit| ExitInfo::new(exit.code, exit.not_installed))
            .ok_or(ProbeError::Timeout)
    }

    fn wait_exit_code(&mut self, _deadline: Instant) -> Result<Option<i32>, ProbeError> {
        self.exit.map(|exit| exit.code).ok_or(ProbeError::Timeout)
    }

    fn stderr_tail(&self) -> Vec<String> {
        vec!["stderr".to_owned(); self.stderr_lines as usize]
    }
}

fn window(window: &Option<WindowObs>) -> Value {
    match window {
        Some(w) => json!({ "used_pct": w.used_pct, "resets_at": w.resets_at }),
        None => Value::Null,
    }
}

fn detail(detail: &Option<UsageDetail>) -> Value {
    match detail {
        Some(d) => json!({
            "kind": d.kind,
            "code": d.code,
            "upstream": d.upstream.as_ref().map(|u| u.as_str()),
        }),
        None => Value::Null,
    }
}

fn observation(obs: &UsageObservation) -> Value {
    json!({
        "five_hour": window(&obs.five_hour),
        "weekly": window(&obs.weekly),
        "model_scoped": obs.model_scoped.as_ref().map(|list| list
            .iter()
            .map(|s| json!({ "label": s.label, "window": window(&Some(s.window)) }))
            .collect::<Vec<_>>()),
        "plan": obs.plan,
        "limits_unavailable": detail(&obs.limits_unavailable),
    })
}

/// The class word (`ProbeError::kind_word`), the class's own text, and the wait upstream asked for.
fn error(error: &ProbeError) -> Value {
    let (text, retry_after_ms) = match error {
        ProbeError::Spawn(t)
        | ProbeError::Io(t)
        | ProbeError::Parse(t)
        | ProbeError::Upstream(t) => (Some(t.clone()), None),
        ProbeError::RateLimited { retry_after } => {
            (None, retry_after.map(|d| d.as_millis() as u64))
        }
        _ => (None, None),
    };
    json!({ "kind": error.kind_word(), "text": text, "retry_after_ms": retry_after_ms })
}

/// What one scripted run gave: the answer, every line the probe tried to write and the lines that were written, what
/// it did with the child up to closing stdin (the request id as `<request-id>` throughout), the after-answer grace it
/// gave, and the command it asked for.
struct Run {
    result: Value,
    attempted: Vec<String>,
    written: Vec<String>,
    events: Vec<Event>,
    grace: Option<Duration>,
    command: Option<Value>,
}

fn probe_run(input: &Input) -> Run {
    let probe = usage_probe_for(&input.harness).expect("a native usage probe");
    let scratch_root = TempDir::new("usage");
    let seen = Arc::new(Mutex::new(Seen::default()));
    let spawner = ScriptedSpawner {
        input: input.clone(),
        seen: seen.clone(),
    };
    let env = ProbeEnv {
        spawner: &spawner,
        deadline: Instant::now() + Duration::from_secs(60),
        scratch_root: scratch_root.path(),
    };
    let result = match probe.query(&env) {
        Ok(obs) => json!({ "observation": observation(&obs) }),
        Err(failure) => {
            json!({ "error": { "class": error(&failure.error), "detail": detail(&failure.detail) } })
        }
    };
    let seen = seen.lock().unwrap();
    let token = |line: &str| match &seen.request_id {
        Some(id) => line.replace(id.as_str(), REQUEST_ID_TOKEN),
        None => line.to_owned(),
    };
    Run {
        result,
        attempted: seen.attempted.iter().map(|l| token(l)).collect(),
        written: seen.written.iter().map(|l| token(l)).collect(),
        events: seen
            .events
            .iter()
            .map(|e| match e {
                Event::Write(line) => Event::Write(token(line)),
                other => other.clone(),
            })
            .collect(),
        grace: seen.grace,
        command: seen.command.clone(),
    }
}

/// A server-request refusal the native probe writes mid-run (a WIT probe-spec never writes one).
fn is_refusal(line: &str) -> bool {
    line.contains("\"code\":-32601")
}

/// The text a WIT `wait-for` step looks for after the request `line` — the id the native probe matches its answer by:
/// claude's `request_id` (the uuid it drew, `<request-id>`), a codex JSON-RPC request's `"id":N`. `None` = not a request.
fn awaited_text(line: &str) -> Option<String> {
    let value: Value = serde_json::from_str(line).ok()?;
    if let Some(id) = value.get("request_id").and_then(Value::as_str) {
        return Some(id.to_owned());
    }
    (value.get("method").is_some() && value.get("id").is_some())
        .then(|| format!("\"id\":{}", value["id"]))
}

/// Native's after-answer grace (`usage::probe::FINISH_GRACE`, crate-private, so not readable here) — [`derive_spec`]
/// checks the run gives it.
const NATIVE_FINISH_GRACE_MS: u64 = 2000;

fn millis(duration: Duration) -> u64 {
    duration.as_millis() as u64
}

impl Constants {
    /// The probe-specs as the native probes give them ([`derive_spec`]).
    fn derived() -> Self {
        Self {
            probe_specs: ["claude", "codex"]
                .into_iter()
                .map(|h| (h.to_owned(), derive_spec(h)))
                .collect(),
        }
    }
}

/// The probe-spec a guest returns for `harness`, read off the native probe's whole answered run
/// (`<harness>/success-full`) and its policy:
/// - steps = what it did up to closing stdin, in order: each write a `write-line`, each stretch of reads a `wait-for` of
///   the id of the request written last ([`awaited_text`]) with the whole timeout (native has one deadline). The host
///   closes stdin after the answer itself, so no `close-stdin` step.
/// - grace = the time native gives the child after the answer; timeout and cooldown = the probe's `UsagePolicy`.
/// - program, args, env_set and files = its command, args with the leading `<scratch>/` taken off (WIT probe-file paths
///   are relative to the scratch folder, which is the working folder).
fn derive_spec(harness: &str) -> ProbeSpec {
    let id = format!("{harness}/success-full");
    let (_, input) = cases()
        .into_iter()
        .find(|(case, _)| *case == id)
        .expect("the success-full case");
    let run = probe_run(&input);
    assert!(run.result.get("observation").is_some(), "{id} is answered");
    let policy = usage_probe_for(harness)
        .expect("a native usage probe")
        .policy();
    let timeout_ms = millis(policy.timeout);
    let mut steps = Vec::new();
    let mut awaited: Option<String> = None;
    let mut reading = false;
    let wait = |awaited: &Option<String>| Step::WaitFor {
        text: awaited.clone().expect("a wait follows a request"),
        timeout_ms,
    };
    for event in &run.events {
        match event {
            Event::Write(line) => {
                if reading {
                    steps.push(wait(&awaited));
                    reading = false;
                }
                steps.push(Step::WriteLine(line.clone()));
                if let Some(text) = awaited_text(line) {
                    awaited = Some(text);
                }
            }
            Event::Read => reading = true,
            Event::Close => break,
        }
    }
    if reading {
        steps.push(wait(&awaited));
    }
    let grace = millis(run.grace.expect("native gives a grace after the answer"));
    // The grace is native's FINISH_GRACE (usage/probe.rs, crate-private): the reading side sees what is left of it, so it
    //   may only lie a little under the constant.
    assert!(
        (NATIVE_FINISH_GRACE_MS - 500..=NATIVE_FINISH_GRACE_MS).contains(&grace),
        "native's after-answer grace is {NATIVE_FINISH_GRACE_MS} ms (measured {grace} ms)"
    );
    let command = run.command.expect("the command");
    let strings = |v: &Value| -> Vec<String> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    };
    let scratch = format!("{SCRATCH_TOKEN}/");
    ProbeSpec {
        program: command["program"].as_str().expect("a program").to_owned(),
        args: strings(&command["args"])
            .into_iter()
            .map(|a| {
                a.strip_prefix(scratch.as_str())
                    .map(str::to_owned)
                    .unwrap_or(a)
            })
            .collect(),
        env_set: serde_json::from_value(command["env_set"].clone()).expect("env_set"),
        files: serde_json::from_value(command["files"].clone()).expect("files"),
        steps,
        grace_ms: NATIVE_FINISH_GRACE_MS,
        timeout_ms,
        cooldown_ms: millis(policy.cooldown),
    }
}

/// The verdict of the WIT host running `spec` against the case's scripted output, and the probe-output it hands
/// usage-parse (`null` when it answers timeout itself) — WIT `probe-spec`:
/// - steps in order: a write-line fails with the input's write error (the first write), which ends the steps; a
///   wait-for reads lines until one contains its text, and at the end of stdout ends the steps (eof-step); a read past
///   the deadline before the answer = the host answers timeout. A read error yields no line; probe-output carries its
///   text (`read-error`, the first one) but not where it fell among the lines.
/// - answered = the last wait-for matched: the host reads stdout to its end and waits for the exit within the grace;
///   running out is no failure (exit none). Not answered: it reads to the end and waits for the exit up to the
///   deadline; running out = the host answers timeout. Either way it has read stdout to its end, so it has seen the
///   input's read error, and it counts the stderr lines.
fn host_run(spec: &ProbeSpec, input: &Input) -> Value {
    let host_timeout = json!({ "verdict": "host-timeout", "probe_output": null });
    let lines = &input.stdout_lines;
    let last_wait = spec
        .steps
        .iter()
        .rposition(|s| matches!(s, Step::WaitFor { .. }));
    let mut next = 0;
    let mut write_error = input.write_error.clone();
    let (mut failed_write, mut eof_step, mut answered) = (None, None, false);
    'steps: for (k, step) in spec.steps.iter().enumerate() {
        match step {
            Step::WriteLine(_) => {
                if let Some(error) = write_error.take() {
                    failed_write = Some(error);
                    break;
                }
            }
            Step::CloseStdin => {}
            Step::WaitFor { text, .. } => loop {
                if let Some(line) = lines.get(next) {
                    next += 1;
                    if line.contains(text.as_str()) {
                        answered = Some(k) == last_wait;
                        break;
                    }
                } else if input.end == End::Timeout {
                    return host_timeout;
                } else {
                    eof_step = Some(k);
                    break 'steps;
                }
            },
        }
    }
    let exit = match (input.end, input.exit) {
        (End::Timeout, _) | (End::Eof, None) if !answered => return host_timeout,
        (End::Timeout, _) => None,
        (End::Eof, exit) => exit,
    };
    json!({
        "verdict": if answered { "answered" } else { "not-answered" },
        "probe_output": {
            "stdout_lines": lines,
            "exit": exit.map(|e| json!({ "code": e.code, "not_installed": e.not_installed })),
            "timed_out_step": null,
            "eof_step": eof_step,
            "write_error": failed_write,
            "read_error": input.read_error,
            "stderr_lines": input.stderr_lines,
        },
    })
}

/// How the native probe ended the run, in the WIT host's words: answered (it closed stdin after an answer), the
/// deadline before an answer (host-timeout), or neither (not-answered).
fn native_verdict(run: &Run) -> &'static str {
    if run.events.contains(&Event::Close) {
        "answered"
    } else if run.result["error"]["class"]["kind"] == "timeout" {
        "host-timeout"
    } else {
        "not-answered"
    }
}

/// The cases where the native probe ends differently from the WIT host's verdict, and why — the guest's usage-parse
/// sees the same lines and exit either way.
const VERDICT_DIFFERS: &[(&str, &str)] = &[
    (
        "claude/our-response-not-json",
        "native stops at once with a parse error on a non-JSON line holding its request id, without the \
         after-answer grace; for the WIT host the wait-for matched (answered) — usage-parse gets the same lines and \
         exit",
    ),
    (
        "codex/initialize-refused",
        "native takes the error answer to initialize as the answer and stops; the WIT host runs the remaining steps \
         and the last wait-for meets the end of stdout (not-answered) — usage-parse gets the same lines and exit",
    ),
    (
        "codex/our-id-with-result-and-error",
        "native stops at once with a parse error on a reply to its read that carries both result and error, without \
         the after-answer grace; for the WIT host the last wait-for matched (answered) — usage-parse gets the same \
         lines and exit",
    ),
];

/// The reason a case's native verdict differs from the host's, checked against [`VERDICT_DIFFERS`] both ways.
fn verdict_note(id: &str, native: &str, host: &Value) -> Option<String> {
    let host = host["verdict"].as_str().expect("a verdict");
    let listed = VERDICT_DIFFERS.iter().find(|(case, _)| *case == id);
    match (native != host, listed) {
        (true, Some((_, why))) => Some((*why).to_owned()),
        (false, None) => None,
        (true, None) => {
            panic!("case {id}: native {native}, the WIT host {host} — list it in VERDICT_DIFFERS")
        }
        (false, Some(_)) => {
            panic!("case {id} is in VERDICT_DIFFERS but native and the WIT host agree ({host})")
        }
    }
}

/// The case's native answer — the WIT host's verdict for the harness's spec, the lines native wrote, the answer and
/// (record_command) the command — and the reason native ended differently, if it did.
fn run(id: &str, input: &Input) -> (Value, Option<String>) {
    let spec = derive_spec(&input.harness);
    let run = probe_run(input);
    // The steps run in order, so what native tried and what it wrote (refusals aside) are each a start of the spec's
    //   write-lines.
    let declared: Vec<&String> = spec
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::WriteLine(line) => Some(line),
            _ => None,
        })
        .collect();
    for (what, lines) in [("tried", &run.attempted), ("wrote", &run.written)] {
        let own: Vec<&String> = lines.iter().filter(|l| !is_refusal(l)).collect();
        assert!(
            own.len() <= declared.len() && own.iter().zip(&declared).all(|(a, b)| a == b),
            "what the probe {what} is a start of the spec's write-lines: {own:?} vs {declared:?}"
        );
    }
    let host = host_run(&spec, input);
    let note = verdict_note(id, native_verdict(&run), &host);
    let mut expected = json!({ "host": host, "written": run.written, "result": run.result });
    if input.record_command {
        expected["command"] = run.command.unwrap_or(Value::Null);
    }
    (expected, note)
}

// ── cases ────────────────────────────────────────────────────────────────────

fn ok_exit() -> Option<Exit> {
    Some(Exit {
        code: Some(0),
        not_installed: false,
    })
}

fn claude_response(body: Value) -> String {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": REQUEST_ID_TOKEN, "response": body}})
        .to_string()
}

fn claude_error(error: Value) -> String {
    json!({"type": "control_response", "response": {"subtype": "error", "request_id": REQUEST_ID_TOKEN, "error": error}})
        .to_string()
}

fn claude_usage() -> Value {
    json!({
        "rate_limits_available": true,
        "rate_limits": {
            "five_hour": {"utilization": 42.5, "resets_at": "2026-12-04T10:00:00Z"},
            "seven_day": {"utilization": 7, "resets_at": "2026-12-08T00:00:00+09:00"},
            "model_scoped": [{"display_name": "Opus", "utilization": 12, "resets_at": "2026-12-08T00:00:00Z"}],
            "seven_day_opus": {"utilization": 99},
            "seven_day_sonnet": {"utilization": 3, "resets_at": "2026-12-08T00:00:00Z"}
        },
        "subscription_type": "max"
    })
}

fn codex_init() -> String {
    json!({"id": 1, "result": {"userAgent": "codex_cli_rs/0.171.0"}}).to_string()
}

fn codex_read(result: Value) -> String {
    json!({"id": 2, "result": result}).to_string()
}

fn codex_rpc_error(id: i64, code: i64, message: &str) -> String {
    json!({"id": id, "error": {"code": code, "message": message}}).to_string()
}

fn window_json(used: Value, mins: Value, resets: Value) -> Value {
    json!({"usedPercent": used, "windowDurationMins": mins, "resetsAt": resets})
}

fn codex_default_bucket() -> Value {
    json!({
        "limitId": "codex",
        "primary": window_json(json!(25), json!(300), json!(1_764_900_000)),
        "secondary": window_json(json!(60), json!(10080), json!(1_765_400_000)),
        "planType": "pro"
    })
}

fn cases() -> Vec<(String, Input)> {
    let mut out: Vec<(String, Input)> = Vec::new();
    let mut add = |harness: &str, id: &str, input: Input| {
        out.push((
            format!("{harness}/{id}"),
            Input {
                harness: harness.to_owned(),
                ..input
            },
        ));
    };
    let lines = |ls: Vec<String>| Input {
        stdout_lines: ls,
        exit: ok_exit(),
        ..Input::default()
    };
    let pipe_closed = || Some("The pipe is being closed. (os error 232)".to_owned());
    let over_bound = || Some("a stdout line is over the bound".to_owned());

    // ── claude ──
    add("claude", "success-full", Input {
        record_command: true,
        ..lines(vec![
            json!({"type": "system", "subtype": "init"}).to_string(),
            "not json at all".to_owned(),
            json!({"type": "control_response", "response": {"subtype": "success", "request_id": "someone-else"}}).to_string(),
            claude_response(claude_usage()),
            json!({"type": "result"}).to_string(),
        ])
    });
    add("claude", "success-id-at-envelope-top", lines(vec![
        json!({"type": "control_response", "request_id": REQUEST_ID_TOKEN, "response": {"subtype": "success", "response": claude_usage()}}).to_string(),
    ]));
    add(
        "claude",
        "window-values-out-of-range-and-odd",
        lines(vec![claude_response(json!({
            "rate_limits": {
                "five_hour": {"utilization": 130, "resets_at": "2026-12-04T10:00:00"},
                "seven_day": {"utilization": -5, "resets_at": "not a time"},
                "seven_day_opus": {"utilization": "50", "resets_at": 1_764_900_000},
                "seven_day_sonnet": {"utilization": 33.333_333_33},
                "seven_day_oauth_apps": null
            }
        }))]),
    );
    add(
        "claude",
        "window-reset-before-1970-and-far-future",
        lines(vec![claude_response(json!({
            "rate_limits": {
                "five_hour": {"utilization": 1, "resets_at": "1969-12-31T23:59:59Z"},
                "seven_day": {"utilization": 2, "resets_at": "9999-12-31T23:59:59Z"}
            }
        }))]),
    );
    let mut many: Vec<Value> = (0..18)
        .map(|i| json!({"display_name": format!("Model {i}"), "utilization": i, "resets_at": "2026-12-08T00:00:00Z"}))
        .collect();
    many.insert(0, json!({"display_name": "opus", "utilization": 50}));
    many.insert(1, json!({"utilization": 1}));
    many.insert(2, json!({"display_name": 7, "utilization": 1}));
    many.insert(3, json!({"display_name": "no window"}));
    many.insert(4, json!({"display_name": "L".repeat(60), "utilization": 9}));
    add(
        "claude",
        "model-scoped-dedupe-cap-and-labels",
        lines(vec![claude_response(json!({
            "rate_limits": {"model_scoped": many, "seven_day_opus": {"utilization": 99}},
            "subscription_type": "P".repeat(40)
        }))]),
    );
    add(
        "claude",
        "model-scoped-empty-limits-object",
        lines(vec![claude_response(json!({"rate_limits": {}}))]),
    );
    add(
        "claude",
        "limits-unavailable-with-null-plan",
        lines(vec![claude_response(json!({
            "rate_limits_available": false,
            "rate_limits": {"five_hour": {"utilization": 10}},
            "subscription_type": null
        }))]),
    );
    add(
        "claude",
        "limits-unavailable-without-plan-field",
        lines(vec![claude_response(json!({
            "rate_limits_available": false
        }))]),
    );
    add(
        "claude",
        "rate-limits-null-flag-true",
        lines(vec![claude_response(json!({
            "rate_limits_available": true, "rate_limits": null, "subscription_type": "pro"
        }))]),
    );
    add(
        "claude",
        "rate-limits-null-no-flag",
        lines(vec![claude_response(json!({"rate_limits": null}))]),
    );
    add(
        "claude",
        "rate-limits-null-flag-not-bool",
        lines(vec![claude_response(json!({
            "rate_limits_available": "false", "rate_limits": null
        }))]),
    );
    add(
        "claude",
        "rate-limits-missing",
        lines(vec![claude_response(json!({"subscription_type": "pro"}))]),
    );
    add(
        "claude",
        "rate-limits-a-string",
        lines(vec![claude_response(json!({"rate_limits": "none"}))]),
    );
    for (id, text) in [
        (
            "error-unsupported",
            json!("get_usage is not supported in this context"),
        ),
        (
            "error-rate-limit-words",
            json!("Rate limit exceeded, try later"),
        ),
        ("error-429", json!("HTTP 429")),
        ("error-429-inside-a-number", json!("request 14290 failed")),
        ("error-too-many-requests", json!("Too Many Requests")),
        (
            "error-not-logged-in",
            json!("You are not logged in. Please run /login"),
        ),
        ("error-invalid-api-key", json!("Invalid API key")),
        ("error-401", json!("Request failed with status 401")),
        (
            "error-oauth-endpoint-5xx",
            json!("GET /api/oauth/usage returned 500"),
        ),
        ("error-unclassified", json!("something broke")),
        ("error-object", json!({"code": 1, "message": "nope"})),
        ("error-null", Value::Null),
        ("error-blank", json!("   ")),
        (
            "error-secret-and-controls",
            json!("bad token sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcd\tline\u{7}end"),
        ),
        ("error-long", json!("x".repeat(300))),
    ] {
        add("claude", id, lines(vec![claude_error(text)]));
    }
    add("claude", "error-field-missing", lines(vec![
        json!({"type": "control_response", "response": {"subtype": "error", "request_id": REQUEST_ID_TOKEN}}).to_string(),
    ]));
    add("claude", "unknown-subtype", lines(vec![
        json!({"type": "control_response", "response": {"subtype": "pending", "request_id": REQUEST_ID_TOKEN}}).to_string(),
    ]));
    add(
        "claude",
        "envelope-without-response-object",
        lines(vec![
            json!({"type": "control_response", "request_id": REQUEST_ID_TOKEN, "response": "x"})
                .to_string(),
        ]),
    );
    add("claude", "success-without-usage-object", lines(vec![
        json!({"type": "control_response", "response": {"subtype": "success", "request_id": REQUEST_ID_TOKEN}}).to_string(),
    ]));
    add("claude", "our-response-not-json", lines(vec![
        format!("{{\"type\":\"control_response\",\"response\":{{\"request_id\":\"{REQUEST_ID_TOKEN}\",\"x\":NaN}}}}"),
    ]));
    add(
        "claude",
        "eof-without-response-exit-1",
        Input {
            stderr_lines: 3,
            exit: Some(Exit {
                code: Some(1),
                not_installed: false,
            }),
            ..lines(vec![
                json!({"type": "system", "subtype": "init"}).to_string()
            ])
        },
    );
    add(
        "claude",
        "eof-without-response-no-exit-code",
        Input {
            exit: Some(Exit {
                code: None,
                not_installed: false,
            }),
            ..lines(vec![])
        },
    );
    add(
        "claude",
        "not-installed",
        Input {
            exit: Some(Exit {
                code: Some(9009),
                not_installed: true,
            }),
            ..lines(vec![])
        },
    );
    add(
        "claude",
        "write-error-then-eof",
        Input {
            write_error: pipe_closed(),
            exit: Some(Exit {
                code: Some(1),
                not_installed: false,
            }),
            ..lines(vec![])
        },
    );
    add(
        "claude",
        "write-error-and-not-installed",
        Input {
            write_error: pipe_closed(),
            exit: Some(Exit {
                code: Some(1),
                not_installed: true,
            }),
            ..lines(vec![])
        },
    );
    add(
        "claude",
        "read-error-then-eof",
        Input {
            read_error: over_bound(),
            ..lines(vec![])
        },
    );
    add(
        "claude",
        "read-error-then-response",
        Input {
            read_error: over_bound(),
            read_error_at: Some(0),
            ..lines(vec![claude_response(claude_usage())])
        },
    );
    add(
        "claude",
        "read-times-out-before-response",
        Input {
            end: End::Timeout,
            ..lines(vec![
                json!({"type": "system", "subtype": "init"}).to_string()
            ])
        },
    );
    add(
        "claude",
        "eof-and-exit-wait-times-out",
        Input {
            exit: None,
            ..lines(vec![])
        },
    );
    add(
        "claude",
        "answer-then-read-times-out",
        Input {
            end: End::Timeout,
            exit: None,
            ..lines(vec![claude_response(claude_usage())])
        },
    );

    // ── codex ──
    let full = json!({
        "rateLimits": codex_default_bucket(),
        "rateLimitsByLimitId": {
            "codex": codex_default_bucket(),
            "codex_mini": {
                "limitId": "codex_mini",
                "limitName": "GPT-5 Codex Mini",
                "primary": window_json(json!(10), json!(10080), json!(1_765_400_000))
            },
            "codex_five_hour_only": {
                "limitName": "Five hour only",
                "primary": window_json(json!(10), json!(300), json!(1_765_400_000))
            },
            "codex_unnamed": {"secondary": window_json(json!(1), json!(10080), json!(1_765_400_000))},
            "codex_upper": {"limitName": "GPT-5 CODEX MINI", "primary": window_json(json!(2), json!(10080), Value::Null)}
        }
    });
    add(
        "codex",
        "success-full",
        Input {
            record_command: true,
            ..lines(vec![
                json!({"method": "account/rateLimits/updated", "params": {}}).to_string(),
                codex_init(),
                "not json".to_owned(),
                codex_read(full),
            ])
        },
    );
    add(
        "codex",
        "top-level-only-names-default",
        lines(vec![
            codex_init(),
            codex_read(json!({"rateLimits": codex_default_bucket()})),
        ]),
    );
    add(
        "codex",
        "top-level-only-without-limit-id",
        lines(vec![
            codex_init(),
            codex_read(json!({
                "rateLimits": {"primary": window_json(json!(5), json!(300), json!(1_764_900_000))}
            })),
        ]),
    );
    add(
        "codex",
        "top-level-mirrors-another-bucket",
        lines(vec![
            codex_init(),
            codex_read(json!({
                "rateLimits": {"limitId": "codex_mini", "primary": window_json(json!(5), json!(300), json!(1_764_900_000))}
            })),
        ]),
    );
    add(
        "codex",
        "map-without-default-top-level-default",
        lines(vec![
            codex_init(),
            codex_read(json!({
                "rateLimits": codex_default_bucket(),
                "rateLimitsByLimitId": {"codex_mini": {"primary": window_json(json!(10), json!(10080), json!(1_765_400_000))}}
            })),
        ]),
    );
    add(
        "codex",
        "map-without-default-no-top-level",
        lines(vec![
            codex_init(),
            codex_read(json!({
                "rateLimitsByLimitId": {"codex_mini": {"primary": window_json(json!(10), json!(10080), json!(1_765_400_000))}}
            })),
        ]),
    );
    add(
        "codex",
        "result-not-an-object",
        lines(vec![codex_init(), codex_read(json!(["x"]))]),
    );
    add(
        "codex",
        "windows-odd-values",
        lines(vec![
            codex_init(),
            codex_read(json!({
                "rateLimitsByLimitId": {"codex": {
                    "primary": window_json(json!("25"), json!(300), json!(0)),
                    "secondary": window_json(json!(70), json!(300), json!(1_764_900_000)),
                    "planType": 7
                }},
                "rateLimits": {"limitId": "codex", "planType": "P".repeat(40)}
            })),
        ]),
    );
    add(
        "codex",
        "windows-unknown-duration",
        lines(vec![
            codex_init(),
            codex_read(json!({
                "rateLimitsByLimitId": {"codex": {
                    "primary": window_json(json!(25), json!(60), json!(1_764_900_000)),
                    "secondary": window_json(json!(-3), Value::Null, json!(1_764_900_000))
                }}
            })),
        ]),
    );
    add(
        "codex",
        "read-error-unauthenticated",
        lines(vec![
            codex_init(),
            codex_rpc_error(2, -32000, "Not logged in. Run codex login."),
        ]),
    );
    add(
        "codex",
        "read-error-401",
        lines(vec![
            codex_init(),
            codex_rpc_error(2, -32000, "upstream answered 401"),
        ]),
    );
    add(
        "codex",
        "read-error-other",
        lines(vec![
            codex_init(),
            codex_rpc_error(2, -32603, "rate limit reached"),
        ]),
    );
    add(
        "codex",
        "read-error-blank-message",
        lines(vec![codex_init(), codex_rpc_error(2, -32603, "  ")]),
    );
    add(
        "codex",
        "initialize-refused",
        lines(vec![codex_rpc_error(1, -32600, "Already initialized")]),
    );
    add(
        "codex",
        "server-request-refused-while-waiting",
        lines(vec![
            json!({"id": "srv-1", "method": "item/commandExecution/requestApproval", "params": {}})
                .to_string(),
            codex_init(),
            json!({"id": 7, "method": "currentTime/read"}).to_string(),
            codex_read(json!({"rateLimits": codex_default_bucket()})),
        ]),
    );
    add(
        "codex",
        "our-id-with-result-and-error",
        lines(vec![
            codex_init(),
            json!({"id": 2, "result": {}, "error": {"code": 1, "message": "m"}}).to_string(),
        ]),
    );
    add(
        "codex",
        "other-id-response-ignored",
        lines(vec![
            json!({"id": 9, "result": {}}).to_string(),
            codex_init(),
            codex_read(json!({"rateLimits": codex_default_bucket()})),
        ]),
    );
    add(
        "codex",
        "eof-after-initialize-exit-1",
        Input {
            exit: Some(Exit {
                code: Some(1),
                not_installed: false,
            }),
            ..lines(vec![codex_init()])
        },
    );
    add(
        "codex",
        "not-installed",
        Input {
            exit: Some(Exit {
                code: Some(9009),
                not_installed: true,
            }),
            ..lines(vec![])
        },
    );
    add(
        "codex",
        "write-error-then-eof",
        Input {
            write_error: pipe_closed(),
            exit: Some(Exit {
                code: None,
                not_installed: false,
            }),
            ..lines(vec![])
        },
    );
    add(
        "codex",
        "read-error-before-initialize-answer-then-eof",
        Input {
            read_error: over_bound(),
            read_error_at: Some(0),
            ..lines(vec![codex_init()])
        },
    );
    add(
        "codex",
        "read-error-then-eof",
        Input {
            read_error: over_bound(),
            ..lines(vec![codex_init()])
        },
    );
    add(
        "codex",
        "read-times-out",
        Input {
            end: End::Timeout,
            ..lines(vec![codex_init()])
        },
    );
    out
}

/// The rules that turn a case's native answer into the guest expectation ([`harness_golden::COMPARISON`]).
fn guest_rules(id: &str, input: &Input, expected: &Value) -> Vec<GuestRule> {
    let mut out = vec![GuestRule::skip(
        "/written",
        Skip::HostObserved,
        false,
        if id == "codex/server-request-refused-while-waiting" {
            "the lines the host wrote: under the WIT the host writes the write-line steps of the guest's probe-spec \
             (constants.probe_specs, binding) until a write fails or the run ends; native also wrote two \
             server-request refusals mid-run (lines 1 and 4), which a WIT probe-spec cannot ask for"
        } else {
            "the lines the host wrote: under the WIT the host writes the write-line steps of the guest's probe-spec \
             (constants.probe_specs, binding) until a write fails or the run ends — the guest gives no written"
        },
    )];
    match id {
        "codex/read-error-before-initialize-answer-then-eof" | "codex/read-error-then-eof" => {
            out.push(GuestRule::skip(
                "/result",
                Skip::NativeOnly,
                true,
                "WIT probe-output carries no read-error position — these two runs give the guest the same \
                 probe-output and the native answers differ; the guest's usage-parse answer is not compared",
            ))
        }
        _ => {}
    }
    if expected["host"]["verdict"] == "host-timeout" {
        out.push(GuestRule::skip(
            "/result",
            Skip::HostAnswered,
            false,
            "the WIT host's verdict is host-timeout (host.verdict): the deadline passes before the answer, the host \
             answers timeout itself and never calls usage-parse — the guest gives no result",
        ));
    }
    if input.record_command {
        out.push(GuestRule::skip(
            "/command/cwd",
            Skip::HostSet,
            false,
            "the host runs the probe in its scratch folder (WIT probe-file: the scratch folder is the working \
             folder); a probe-spec has no cwd",
        ));
        if input.harness == "claude" {
            out.push(GuestRule::new(
                "/command/args",
                Rule::StripPrefix(format!("{SCRATCH_TOKEN}/")),
                "native passes absolute scratch paths; a WIT probe-spec names its files relative to the scratch \
                 folder, which is the working folder — the guest writes settings.json, never <scratch>/settings.json",
            ));
        }
    }
    out
}

fn constants_of(golden: &GoldenFile<Case>) -> Constants {
    serde_json::from_value(golden.constants.clone()).expect("the golden's constants")
}

#[test]
fn usage_parse_matches_the_golden() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let results = golden
        .cases
        .iter()
        .map(|case| {
            let (answer, note) = run(&case.id, &case.input);
            assert_eq!(
                case.native_verdict_differs, note,
                "the native-verdict note of case {}",
                case.id
            );
            Replay {
                id: case.id.clone(),
                expected: case.expected.clone(),
                rules: case.guest_rules.clone(),
                rules_now: guest_rules(&case.id, &case.input, &answer),
                answer,
            }
        })
        .collect();
    assert_replay(NAME, "regenerate_usage_parse_golden", &[], results);
}

/// The golden's probe-specs are what the native probes do — steps in order, grace, timeout and cooldown — and each
/// one's program, args, env_set and files are its success-full command as the guest gives it.
#[test]
fn the_probe_specs_are_what_the_native_probes_do() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let constants = constants_of(&golden);
    assert_eq!(
        constants,
        Constants::derived(),
        "the probe-specs of {NAME} — regenerate it"
    );
    for (harness, spec) in &constants.probe_specs {
        let full = golden
            .cases
            .iter()
            .find(|c| c.id == format!("{harness}/success-full"))
            .expect("the success-full case");
        let command = guest_expectation(&full.expected, &full.guest_rules)["command"].clone();
        assert_eq!(
            command,
            json!({ "program": spec.program, "args": spec.args, "env_set": spec.env_set, "files": spec.files }),
            "the {harness} probe-spec's command"
        );
    }
}

/// The golden holds the generator's cases — ids, inputs, guest rules and native-verdict notes — so a stale or cut-down
/// golden fails.
#[test]
fn the_usage_parse_golden_holds_every_generated_case() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    assert_header(NAME, &golden, &[]);
    let keyed = |id: &str, input: &Input, rules: &[GuestRule], note: &Option<String>| {
        (
            id.to_owned(),
            json!({ "input": input, "guest_rules": rules, "native_verdict_differs": note }),
        )
    };
    assert_same_cases(
        NAME,
        golden
            .cases
            .iter()
            .map(|c| keyed(&c.id, &c.input, &c.guest_rules, &c.native_verdict_differs))
            .collect(),
        cases()
            .iter()
            .map(|(id, input)| {
                let (answer, note) = run(id, input);
                keyed(id, input, &guest_rules(id, input, &answer), &note)
            })
            .collect(),
    );
}

/// A guest that does the host's work fails the comparison (no rule changes the guest's answer): an absolute scratch
/// path in a probe arg, a cwd, a written list, a result where the host answers itself — while a result the WIT lets the
/// guest give but cannot compare is not held against it.
#[test]
fn a_guest_doing_the_hosts_work_fails_the_usage_comparison() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let case = |id: &str| {
        golden
            .cases
            .iter()
            .find(|c| c.id == id)
            .expect("the case")
            .clone()
    };
    let expect = |c: &Case| guest_expectation(&c.expected, &c.guest_rules);

    let claude = case("claude/success-full");
    let right = expect(&claude);
    assert!(guest_matches(&right, &right, &claude.guest_rules));
    let mut absolute = right.clone();
    for arg in absolute["command"]["args"].as_array_mut().expect("args") {
        if arg == "settings.json" {
            *arg = json!(format!("{SCRATCH_TOKEN}/settings.json"));
        }
    }
    assert_ne!(absolute, right, "the expectation holds settings.json");
    assert!(
        !guest_matches(&right, &absolute, &claude.guest_rules),
        "an absolute scratch path"
    );
    let mut with_cwd = right.clone();
    with_cwd["command"]["cwd"] = json!(SCRATCH_TOKEN);
    assert!(
        !guest_matches(&right, &with_cwd, &claude.guest_rules),
        "a cwd"
    );
    let mut with_written = right.clone();
    with_written["written"] = claude.expected["written"].clone();
    assert!(
        !guest_matches(&right, &with_written, &claude.guest_rules),
        "a written list"
    );

    let timeout = case("codex/read-times-out");
    let right = expect(&timeout);
    let mut with_result = right.clone();
    with_result["result"] = timeout.expected["result"].clone();
    assert!(
        !guest_matches(&right, &with_result, &timeout.guest_rules),
        "a result the host answers"
    );

    let read_error = case("codex/read-error-then-eof");
    let right = expect(&read_error);
    let mut any_result = right.clone();
    any_result["result"] = json!({"observation": null});
    assert!(
        guest_matches(&right, &any_result, &read_error.guest_rules),
        "a result the WIT cannot compare"
    );
}

/// A guest probe-spec that drops or moves a wait-for step is not the expected spec (codex writing initialized and the
/// read before the initialize answer, claude with no wait-for, a claude wait-for that the init line already meets), and
/// where the scripted run shows it the host verdict differs too.
#[test]
fn a_probe_spec_with_wrong_wait_for_steps_fails() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let specs = constants_of(&golden).probe_specs;
    let case = |id: &str| {
        golden
            .cases
            .iter()
            .find(|c| c.id == id)
            .expect("the case")
            .clone()
    };

    let codex = &specs["codex"];
    let mut early = codex.clone();
    let first_wait = early
        .steps
        .iter()
        .position(|s| matches!(s, Step::WaitFor { .. }))
        .expect("a wait-for");
    let wait = early.steps.remove(first_wait);
    early.steps.insert(early.steps.len() - 1, wait);
    assert_ne!(&early, codex, "codex writes before the initialize answer");

    let claude = &specs["claude"];
    let mut no_wait = claude.clone();
    no_wait.steps.retain(|s| !matches!(s, Step::WaitFor { .. }));
    assert_ne!(&no_wait, claude, "claude without a wait-for");
    let full = case("claude/success-full");
    assert_eq!(full.expected["host"]["verdict"], "answered");
    assert_ne!(
        host_run(&no_wait, &full.input)["verdict"],
        "answered",
        "claude without a wait-for is never answered"
    );

    let mut init_line = claude.clone();
    for step in &mut init_line.steps {
        if let Step::WaitFor { text, .. } = step {
            *text = "\"subtype\":\"init\"".to_owned();
        }
    }
    assert_ne!(&init_line, claude, "a wait-for the init line meets");
    let wait_times_out = case("claude/read-times-out-before-response");
    assert_eq!(wait_times_out.expected["host"]["verdict"], "host-timeout");
    assert_ne!(
        host_run(&init_line, &wait_times_out.input)["verdict"],
        "host-timeout",
        "a wait-for on the init line answers a run that never answered"
    );
}

/// A read error reaches the guest as probe-output text: where its place among the lines does not matter, as in
/// claude/read-error-then-eof, the native answer is that text as an io error — the guest can give it from the recorded
/// probe_output.
#[test]
fn the_read_error_reaches_usage_parse_in_the_probe_output() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let case = golden
        .cases
        .iter()
        .find(|c| c.id == "claude/read-error-then-eof")
        .expect("the case");
    let output = &case.expected["host"]["probe_output"];
    assert_eq!(output["read_error"], json!(case.input.read_error));
    assert_eq!(output["stderr_lines"], json!(case.input.stderr_lines));
    assert!(
        case.guest_rules.iter().all(|r| r.at != "/result"),
        "its result binds the guest"
    );
    assert_eq!(case.expected["result"]["error"]["class"]["kind"], "io");
    assert_eq!(
        case.expected["result"]["error"]["class"]["text"],
        output["read_error"]
    );
}

#[test]
#[ignore = "regenerates the golden — run only when a native usage probe changed on purpose"]
fn regenerate_usage_parse_golden() {
    if !regenerate_requested(NAME) {
        return;
    }
    let cases = cases()
        .into_iter()
        .map(|(id, input)| {
            let (expected, note) = run(&id, &input);
            Case {
                guest_rules: guest_rules(&id, &input, &expected),
                native_verdict_differs: note,
                expected,
                id,
                input,
            }
        })
        .collect();
    write_fixture(NAME, &GoldenFile::new(
        "UsageProbe::query of the native claude and codex probes over one scripted probe run (WIT usage-probe-spec \
         + usage-parse). constants.probe_specs = per harness the whole probe-spec the guest's usage-probe-spec must \
         return, fields in WIT order (program, args, env_set, files, steps, grace_ms, timeout_ms, cooldown_ms; \
         env-remove and env-remove-prefixes are not pinned): steps = what the native probe does up to the answer — \
         each write a write-line, each wait a wait-for of the id the native probe matches its answer by, with the \
         whole timeout. input = the run as the host saw it: stdout_lines in order (<request-id> = the id the probe \
         wrote), read_error delivered before line read_error_at (null = after the last line), then end (eof | \
         timeout), the exit seen after stdout ended (null = not exited), write_error = the first stdin write fails \
         with that text. expected.host = the WIT host running the harness's probe-spec against that output: verdict \
         (answered = the last wait-for matched; not-answered = the steps ended first, usage-parse is still called; \
         host-timeout = the deadline before the answer, the host answers timeout itself) and the probe_output it \
         hands usage-parse (null for host-timeout; every WIT probe-output field — a read error gives no line, its text is read_error, \
         without its place); expected.written = the lines the \
         native probe wrote (host-observed); expected.result = {observation} or {error: {class: {kind, text, \
         retry_after_ms}, detail}}; expected.command (record_command only) = the program, args, cwd, env_set and \
         scratch files the native probe asked for. native_verdict_differs = why the native probe ended a run \
         differently from the host's verdict. A guest test compares its usage-probe-spec answer with \
         constants.probe_specs, then per case runs that spec against the input under the WIT host rules and builds \
         its answer = {host: {verdict, probe_output}, result: its usage-parse answer for that probe_output (none for \
         host-timeout), command (record_command): its spec's program, args, env_set and files}; a case's guest_rules \
         turn the native answer into the guest expectation (comparison says how).",
        "<request-id> = the request id claude's probe drew (a uuid) — the guest writes its own id there; <scratch> = \
         the probe's scratch folder, with the path after it written with /; on the native recording the host console \
         wrapping (Windows cmd.exe /c) is taken off the command — guest output is compared as it is, nothing is \
         unwrapped (the WIT launch-spec says the guest never wraps); env_remove (which daemon env keys are \
         stripped) is not recorded — it depends on the daemon's own env; grace_ms is native's after-answer grace \
         (2000 ms).",
        &[],
        serde_json::to_value(Constants::derived()).expect("serialize the constants"),
        cases,
    ));
}

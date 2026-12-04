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

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use engram_dashboard_agent::backend::usage_probe_for;
use engram_dashboard_agent::usage::{
    ExitInfo, ProbeChild, ProbeCommand, ProbeEnv, ProbeError, ProbeSpawner, UsageDetail,
    UsageObservation, WindowObs,
};
use harness_golden::{
    assert_header, assert_replay, assert_same_cases, read_fixture, regenerate_requested,
    unwrap_console, write_fixture, GoldenFile, GuestRule, Norm, Replay, Rule, Skip, TempDir,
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
    expected: Value,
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

/// What the run recorded beyond the answer.
#[derive(Default)]
struct Seen {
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
        }))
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
}

impl ProbeChild for ScriptedChild {
    fn write_line(&mut self, line: &str, _deadline: Instant) -> Result<(), ProbeError> {
        if let Some(error) = self.write_error.take() {
            return Err(ProbeError::Io(error));
        }
        let mut seen = self.seen.lock().unwrap();
        if seen.request_id.is_none() {
            seen.request_id = serde_json::from_str::<Value>(line).ok().and_then(|v| {
                v.get("request_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        }
        seen.written.push(line.to_owned());
        Ok(())
    }

    fn close_stdin(&mut self) {}

    fn read_line(&mut self, _deadline: Instant) -> Result<Option<String>, ProbeError> {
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

fn run(input: &Input) -> Value {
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
    let id = seen.request_id.clone();
    let written: Vec<String> = seen
        .written
        .iter()
        .map(|line| match &id {
            Some(id) => line.replace(id.as_str(), REQUEST_ID_TOKEN),
            None => line.clone(),
        })
        .collect();
    let mut expected = json!({ "written": written, "result": result });
    if input.record_command {
        expected["command"] = seen.command.clone().unwrap_or(Value::Null);
    }
    expected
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

/// The spots of a case's expected value the guest's answer is compared at differently ([`harness_golden::COMPARISON`]).
fn guest_rules(id: &str, input: &Input) -> Vec<GuestRule> {
    let mut out = Vec::new();
    match id {
        "codex/read-error-before-initialize-answer-then-eof" | "codex/read-error-then-eof" => {
            out.push(GuestRule::new(
                "/result",
                Rule::Skip(Skip::NativeOnly),
                "WIT probe-output carries no read-error position — these two runs give the guest the same \
                 probe-output and the native answers differ",
            ))
        }
        "codex/server-request-refused-while-waiting" => {
            for line in [1, 4] {
                out.push(GuestRule::new(
                    format!("/written/{line}"),
                    Rule::Skip(Skip::NativeOnly),
                    "a server-request refusal native writes mid-run — a WIT probe-spec cannot answer server \
                     requests; the initialize, initialized and account/rateLimits/read lines stay binding",
                ));
            }
        }
        "claude/read-times-out-before-response" | "claude/eof-and-exit-wait-times-out" | "codex/read-times-out" => {
            out.push(GuestRule::new(
                "/result",
                Rule::Skip(Skip::HostAnswered),
                "the deadline passes before the answer: under the WIT probe-spec the host answers timeout itself \
                 and never calls usage-parse; written stays binding",
            ))
        }
        _ => {}
    }
    if input.record_command {
        out.push(GuestRule::new(
            "/command/cwd",
            Rule::Skip(Skip::HostSet),
            "the host runs the probe in its scratch folder (WIT probe-file: the scratch folder is the working \
             folder); a probe-spec has no cwd",
        ));
        if input.harness == "claude" {
            out.push(GuestRule::new(
                "/command/args",
                Rule::StripPrefix(format!("{SCRATCH_TOKEN}/")),
                "native passes absolute scratch paths; a WIT probe-spec names its files relative to the scratch \
                 folder, which is the working folder — both sides lose the leading <scratch>/",
            ));
        }
    }
    out
}

#[test]
fn usage_parse_matches_the_golden() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let results = golden
        .cases
        .iter()
        .map(|case| Replay {
            id: case.id.clone(),
            expected: case.expected.clone(),
            rules: case.guest_rules.clone(),
            answer: run(&case.input),
            rules_now: guest_rules(&case.id, &case.input),
        })
        .collect();
    assert_replay(NAME, "regenerate_usage_parse_golden", &[], results);
}

/// The golden holds the generator's cases — ids, inputs and guest rules — so a stale or cut-down golden fails; a
/// native-only line is a server-request refusal.
#[test]
fn the_usage_parse_golden_holds_every_generated_case() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    assert_header(NAME, &golden, &[]);
    for case in &golden.cases {
        for rule in &case.guest_rules {
            if rule.at.starts_with("/written/") {
                let line = case
                    .expected
                    .pointer(&rule.at)
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                assert!(
                    line.contains("\"code\":-32601"),
                    "the native-only line {} of case {} is a server-request refusal: {line}",
                    rule.at,
                    case.id
                );
            }
        }
    }
    let keyed = |id: &str, input: &Input, rules: &[GuestRule]| {
        (
            id.to_owned(),
            json!({ "input": input, "guest_rules": rules }),
        )
    };
    assert_same_cases(
        NAME,
        golden
            .cases
            .iter()
            .map(|c| keyed(&c.id, &c.input, &c.guest_rules))
            .collect(),
        cases()
            .iter()
            .map(|(id, input)| keyed(id, input, &guest_rules(id, input)))
            .collect(),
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
        .map(|(id, input)| Case {
            guest_rules: guest_rules(&id, &input),
            expected: run(&input),
            id,
            input,
        })
        .collect();
    write_fixture(NAME, &GoldenFile::new(
        "UsageProbe::query of the native claude and codex probes over one scripted probe run (WIT usage-probe-spec \
         + usage-parse). The guest must reproduce every case; a case's guest_rules name the only spots compared \
         differently (comparison says how). input = the run as the host saw it: stdout_lines in order (<request-id> \
         = the id the probe wrote), read_error delivered before line read_error_at (null = after the last line), \
         then end (eof | timeout), the exit seen after stdout ended (null = not exited), write_error = the first \
         stdin write fails with that text. expected.written = every line the probe wrote to stdin, in order (the \
         guest's write-line steps); expected.result = {observation} or {error: {class: {kind, text, \
         retry_after_ms}, detail}}; expected.command (record_command only) = the program, args, cwd, env_set and the \
         scratch files the probe asked for (the guest's probe-spec program, args, env-set and files).",
        "<request-id> = the request id claude's probe drew (a uuid); <scratch> = the probe's scratch folder, with \
         the path after it written with /; on the native recording the host console wrapping (Windows cmd.exe /c) \
         is taken off the command — guest output is compared as it is, nothing is unwrapped (the WIT launch-spec \
         says the guest never wraps); env_remove (which daemon env keys are stripped) is not recorded — it depends \
         on the daemon's own env.",
        &[],
        Value::Null,
        cases,
    ));
}

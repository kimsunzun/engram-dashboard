//! claude's active usage query: [`probe_spec`] asks the host to send one `get_usage` control request line to a short-lived
//! `claude -p` (stream-json), and [`parse`] decodes what the host saw. A port of the agent crate's
//! `backend/claude/usage_probe.rs`.
//!
//! No model call — not one user message line is written: only one control request goes to stdin, kept open until the
//! response arrives (closing may end the CLI first); after the answer the host closes stdin and gives the CLI
//! [`GRACE_MS`] to end by itself — killing it right after the answer left lock and temp files in its config folder.
//! The response shape is experimental, so a wrong field drops only that field, and it is a `parse` error only when the
//! skeleton is broken. Upstream text goes only into `usage-detail.upstream`, and only values of named fields.
// ADR-0004
// ADR-0255

use chrono::DateTime;
use engram_dashboard_agent_harness_api::{
    ProbeError, ProbeErrorKind, ProbeFile, ProbeOutput, ProbeSpec, ProbeStep, ScopedWindowObs,
    UsageDetail, UsageObservation, WaitForStep, WindowObs,
};
use serde_json::{json, Map, Value};

use super::launch::NO_AUTOUPDATE_ENV;
use super::CLAUDE_PROGRAM;
use crate::usage_text::{
    display_text, has_word, non_blank_upstream_text, resets_at_from_epoch_secs, upstream_text,
    used_pct_from_percent,
};

/// Minimum interval between automatic queries — 15 minutes.
const COOLDOWN_MS: u32 = 15 * 60 * 1000;

/// Time limit of one query. Measured 1.2–1.4 s (claude 2.1.280) — a stall guard that covers slow startup and network.
const TIMEOUT_MS: u32 = 15_000;

/// The time claude gets to end by itself after the answer — it writes its global settings file meanwhile (measured
/// ~1.1 s at most).
const GRACE_MS: u32 = 2_000;

/// The core arguments that must equal the agent spawn's stream-json mode — the CLI requires this combination (without
/// `--verbose` it dies at once).
const STREAM_JSON_CORE: [&str; 7] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--replay-user-messages",
    "--verbose",
];

const SETTINGS_FILE: &str = "settings.json";
const MCP_CONFIG_FILE: &str = "mcp.json";
/// Turns off all hooks — hooks from user and project settings do not run in the query process.
const SETTINGS_JSON: &str = r#"{"disableAllHooks":true}"#;
/// No MCP servers — paired with `--strict-mcp-config`, so other MCP settings are not read.
const MCP_CONFIG_JSON: &str = r#"{"mcpServers":{}}"#;

/// Every inherited `CLAUDE*` name is removed from the query process but these two, which point at the default login —
/// removing them could query with another login than the daemon's default account. Named only: the guest never reads
/// their values (`env-keep`).
const STRIPPED_ENV_PREFIX: &str = "CLAUDE";
const KEPT_CLAUDE_ENV: [&str; 2] = ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN"];

/// env added to the query process — the first four are the measured probe combination (`MAX_THINKING_TOKENS` equals the
/// agent stream-json mode), the last is set for the same reason as on an agent spawn.
const PROBE_ENV: [(&str, &str); 5] = [
    ("MAX_THINKING_TOKENS", "8000"),
    ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
    ("CLAUDE_CODE_AUTO_CONNECT_IDE", "0"),
    ("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1"),
    NO_AUTOUPDATE_ENV,
];

/// The id of the one control request. The guest is stateless between `usage-probe-spec` and `usage-parse` (a trap
/// between the two calls builds a new instance), so the id is fixed rather than drawn per query: one query process
/// receives only this request, and a uuid this specific does not appear in another line by chance.
pub(crate) const REQUEST_ID: &str = "9d3f1c6e-2b7a-4e85-a0c4-6f1e8b2d7a53";

/// Character caps for fields holding external strings (display names — longer ones are cut).
const PLAN_MAX_CHARS: usize = 32;
const LABEL_MAX_CHARS: usize = 48;
/// Cap on the per-model window list. Today's responses have one or two.
const MODEL_SCOPED_MAX: usize = 16;

/// Named per-model weekly window fields and their display names — the response gives no name, unlike `model_scoped[]`.
const NAMED_MODEL_WINDOWS: [(&str, &str); 3] = [
    ("seven_day_opus", "Opus"),
    ("seven_day_sonnet", "Sonnet"),
    ("seven_day_oauth_apps", "OAuth apps"),
];

/// Response category words (`usage-detail.kind`) — go out on the wire and are shown untranslated.
const KIND_RATE_LIMITS_NULL: &str = "rate_limits_null";
const KIND_CLAUDE_ERROR: &str = "claude_error";
const KIND_LIMITS_UNAVAILABLE: &str = "limits_unavailable";

/// The query: the two config files in the scratch folder (the working folder, so they are named relative to it — passed
/// as file paths, not inline JSON, which the Windows console wrapping breaks), the request line, then a wait for the
/// line that carries the request id. Every inherited `CLAUDE*` name but the two login variables is removed.
pub fn probe_spec() -> ProbeSpec {
    let mut args: Vec<String> = STREAM_JSON_CORE.iter().map(|a| (*a).to_owned()).collect();
    args.push("--no-session-persistence".to_owned());
    args.push("--settings".to_owned());
    args.push(SETTINGS_FILE.to_owned());
    args.push("--strict-mcp-config".to_owned());
    // `--mcp-config` goes last — it takes several values and would absorb a following bare value.
    args.push("--mcp-config".to_owned());
    args.push(MCP_CONFIG_FILE.to_owned());
    // `--permission-mode bypassPermissions` is deliberately absent — there is no model turn to ask permission for.
    ProbeSpec {
        program: CLAUDE_PROGRAM.to_owned(),
        args,
        env_set: PROBE_ENV
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        env_remove: Vec::new(),
        env_remove_prefixes: vec![STRIPPED_ENV_PREFIX.to_owned()],
        env_keep: KEPT_CLAUDE_ENV
            .iter()
            .map(|name| (*name).to_owned())
            .collect(),
        files: vec![
            ProbeFile {
                path: MCP_CONFIG_FILE.to_owned(),
                contents: MCP_CONFIG_JSON.to_owned(),
            },
            ProbeFile {
                path: SETTINGS_FILE.to_owned(),
                contents: SETTINGS_JSON.to_owned(),
            },
        ],
        steps: vec![
            ProbeStep::WriteLine(request_line(REQUEST_ID)),
            ProbeStep::WaitFor(WaitForStep {
                text: REQUEST_ID.to_owned(),
                timeout_ms: TIMEOUT_MS,
            }),
        ],
        grace_ms: GRACE_MS,
        timeout_ms: TIMEOUT_MS,
        cooldown_ms: COOLDOWN_MS,
    }
}

fn request_line(request_id: &str) -> String {
    json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "get_usage", "skip_behaviors": true },
    })
    .to_string()
}

/// What the host saw → an observation or an error class. The first line that is our response decides; other lines
/// (init notices, other requests' responses, non-JSON) are skipped. Our response line that is not JSON is a `parse`
/// error. No response: an exit the host judged as "not installed" wins, then the read error, then the write error,
/// then "ended without a usage response" with the exit code. A run the host stopped at its deadline before the answer
/// never reaches here (the host answers `timeout`).
pub fn parse(output: &ProbeOutput) -> Result<UsageObservation, ProbeError> {
    for line in &output.stdout_lines {
        match serde_json::from_str::<Value>(line) {
            Ok(value) if is_response_to(&value, REQUEST_ID) => {
                return observation_from_response(&value)
            }
            Ok(_) => {}
            Err(_) if line.contains(REQUEST_ID) && line.contains("control_response") => {
                return Err(error(ProbeErrorKind::Parse(
                    "the claude usage response line is not JSON".to_owned(),
                )));
            }
            Err(_) => {}
        }
    }
    let Some(exit) = output.exit else {
        return Err(error(ProbeErrorKind::Timeout));
    };
    if exit.not_installed {
        return Err(error(ProbeErrorKind::NotInstalled));
    }
    if let Some(text) = output.read_error.as_ref().or(output.write_error.as_ref()) {
        return Err(error(ProbeErrorKind::Io(text.clone())));
    }
    Err(error(ProbeErrorKind::Upstream(match exit.code {
        Some(code) => format!("claude ended without a usage response (exit code {code})"),
        None => "claude ended without a usage response (no exit code)".to_owned(),
    })))
}

fn error(kind: ProbeErrorKind) -> ProbeError {
    ProbeError { kind, detail: None }
}

/// Response line = `{"type":"control_response","response":{"subtype":…,"request_id":…}}`. The request id is inside
/// `response`; accepted at the envelope's top level too.
fn is_response_to(line: &Value, request_id: &str) -> bool {
    let id_matches = |holder: Option<&Value>| {
        holder
            .and_then(|h| h.get("request_id"))
            .and_then(Value::as_str)
            == Some(request_id)
    };
    line.get("type").and_then(Value::as_str) == Some("control_response")
        && (id_matches(line.get("response")) || id_matches(Some(line)))
}

/// The response line of our request → an observation.
///
/// - `response.subtype == "error"` → [`classify_error`] · any other subtype but `success` → `parse`.
/// - On success `response.response` is the usage: `rate_limits` (`five_hour` · `seven_day` · per-model weekly windows)
///   and `subscription_type` → plan.
/// - `rate_limits_available` `false` → "no limit information" (`limits-unavailable`), windows `none` whatever
///   `rate_limits` holds; plan read as usual.
/// - Otherwise an explicit `null` `rate_limits` → `upstream` (the CLI could not fetch it — even its own 429 arrives so);
///   `rate_limits` missing or neither object nor `null` → `parse` (reading it as "no windows" would let a shape change
///   erase held values as a success).
/// - Per-model windows are `Some` even when empty once the `rate_limits` object was read — `none` would keep a vanished
///   model window on the receiver forever.
fn observation_from_response(line: &Value) -> Result<UsageObservation, ProbeError> {
    let response = line
        .get("response")
        .and_then(Value::as_object)
        .ok_or_else(|| parse_error("the response envelope has no response object"))?;
    match response.get("subtype").and_then(Value::as_str) {
        Some("success") => {}
        Some("error") => return Err(classify_error(response.get("error"))),
        _ => return Err(parse_error("unknown subtype in the response")),
    }
    let usage = response
        .get("response")
        .and_then(Value::as_object)
        .ok_or_else(|| parse_error("the success response has no usage object"))?;
    let flag = usage.get("rate_limits_available");
    let limits_unavailable =
        (flag.and_then(Value::as_bool) == Some(false)).then(|| limits_unavailable_detail(usage));
    let (five_hour, weekly, model_scoped) = if limits_unavailable.is_some() {
        (None, None, None)
    } else {
        match usage.get("rate_limits") {
            Some(Value::Null) => {
                let received = match flag {
                    Some(flag) => format!("rate_limits_available: {flag}, rate_limits: null"),
                    None => "rate_limits: null".to_owned(),
                };
                return Err(ProbeError {
                    kind: ProbeErrorKind::Upstream(
                        "claude could not fetch usage (rate_limits is null)".to_owned(),
                    ),
                    detail: Some(UsageDetail {
                        kind: KIND_RATE_LIMITS_NULL.to_owned(),
                        code: None,
                        upstream: Some(upstream_text(&received)),
                    }),
                });
            }
            Some(Value::Object(limits)) => (
                active_window(limits.get("five_hour")),
                active_window(limits.get("seven_day")),
                Some(model_scoped_windows(limits)),
            ),
            Some(_) => return Err(parse_error("rate_limits is neither an object nor null")),
            None => return Err(parse_error("the usage object has no rate_limits field")),
        }
    };
    let plan = usage
        .get("subscription_type")
        .and_then(Value::as_str)
        .and_then(|plan| display_text(plan, PLAN_MAX_CHARS));
    Ok(UsageObservation {
        five_hour,
        weekly,
        model_scoped,
        plan,
        limits_unavailable,
    })
}

fn parse_error(what: &str) -> ProbeError {
    error(ProbeErrorKind::Parse(format!(
        "claude usage response: {what}"
    )))
}

/// Grounds of "no limit information" — the decided field and `subscription_type` as received (`null` included; a missing
/// field is left out).
fn limits_unavailable_detail(usage: &Map<String, Value>) -> UsageDetail {
    let received = match usage.get("subscription_type") {
        Some(plan) => format!("rate_limits_available: false, subscription_type: {plan}"),
        None => "rate_limits_available: false".to_owned(),
    };
    UsageDetail {
        kind: KIND_LIMITS_UNAVAILABLE.to_owned(),
        code: None,
        upstream: Some(upstream_text(&received)),
    }
}

/// One window object — `utilization` already 0–100, `resets_at` an RFC 3339 string. A wrong field drops only that field;
/// a window with neither field readable is `None`.
fn active_window(value: Option<&Value>) -> Option<WindowObs> {
    let fields = value?.as_object()?;
    let window = WindowObs {
        used_pct: fields
            .get("utilization")
            .and_then(Value::as_f64)
            .and_then(used_pct_from_percent),
        resets_at: fields
            .get("resets_at")
            .and_then(Value::as_str)
            .and_then(epoch_secs_from_iso),
    };
    (window.used_pct.is_some() || window.resets_at.is_some()).then_some(window)
}

/// A time without a time zone is not accepted — converting it would draw a wrong reset.
fn epoch_secs_from_iso(text: &str) -> Option<i64> {
    let at = DateTime::parse_from_rfc3339(text).ok()?;
    resets_at_from_epoch_secs(at.timestamp())
}

/// Per-model weekly windows — `model_scoped[]` (`{display_name, utilization, resets_at}`, only entries whose name is a
/// string) first, then the named fields with values; the same name (ASCII case-insensitive) keeps only the first.
fn model_scoped_windows(limits: &Map<String, Value>) -> Vec<ScopedWindowObs> {
    let listed = limits
        .get("model_scoped")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let label = entry
                .get("display_name")
                .and_then(Value::as_str)
                .and_then(|name| display_text(name, LABEL_MAX_CHARS))?;
            Some((label, active_window(Some(entry))?))
        });
    let named = NAMED_MODEL_WINDOWS
        .iter()
        .filter_map(|(key, label)| Some(((*label).to_owned(), active_window(limits.get(*key))?)));

    let mut windows: Vec<ScopedWindowObs> = Vec::new();
    for (label, window) in listed.chain(named) {
        if windows.len() >= MODEL_SCOPED_MAX {
            break;
        }
        if windows.iter().any(|w| w.label.eq_ignore_ascii_case(&label)) {
            continue;
        }
        windows.push(ScopedWindowObs { label, window });
    }
    windows
}

/// Error response → class + grounds (`claude_error`, upstream = the `error` field). A non-string `error` uses its JSON
/// text; missing, `null` or blank → no upstream text.
fn classify_error(error: Option<&Value>) -> ProbeError {
    let text = match error {
        Some(Value::String(text)) => Some(text.clone()),
        None | Some(Value::Null) => None,
        Some(other) => Some(other.to_string()),
    };
    let kind = classify_error_text(&text.as_deref().unwrap_or_default().to_ascii_lowercase());
    ProbeError {
        kind,
        detail: Some(UsageDetail {
            kind: KIND_CLAUDE_ERROR.to_owned(),
            code: None,
            upstream: text.as_deref().and_then(non_blank_upstream_text),
        }),
    }
}

/// This text table is a guess — real limit and logout texts have not been seen. A wrong guess lands in `upstream`; not
/// reading an unknown error as a limit is intended. `text` = the error text lowercased.
fn classify_error_text(text: &str) -> ProbeErrorKind {
    const UNSUPPORTED: &str = "not supported in this context";
    const RATE_LIMITED: [&str; 5] = [
        "rate limit",
        "rate_limit",
        "rate-limit",
        "ratelimit",
        "too many requests",
    ];
    // A bare `oauth` is not a word here — a 5xx carrying the query endpoint path (`/api/oauth/usage`) would read as a
    //   login refusal.
    const UNAUTHENTICATED: [&str; 10] = [
        "not logged in",
        "logged out",
        "log in",
        "login",
        "unauthorized",
        "unauthenticated",
        "authenticat",
        "oauth token",
        "oauth_token",
        "invalid api key",
    ];
    if text.contains(UNSUPPORTED) {
        return ProbeErrorKind::Unsupported;
    }
    if RATE_LIMITED.iter().any(|w| has_word(text, w, false)) || has_word(text, "429", true) {
        return ProbeErrorKind::RateLimited(None);
    }
    if UNAUTHENTICATED.iter().any(|w| has_word(text, w, false)) || has_word(text, "401", true) {
        return ProbeErrorKind::Unauthenticated;
    }
    ProbeErrorKind::Upstream("claude refused the usage query with an unclassified error".to_owned())
}

#[cfg(test)]
mod tests {
    use engram_dashboard_agent_harness_api::ProbeExit;

    use super::*;

    fn output(lines: &[&str], exit: Option<ProbeExit>) -> ProbeOutput {
        ProbeOutput {
            stdout_lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            exit,
            timed_out_step: None,
            eof_step: None,
            write_error: None,
            read_error: None,
            stderr_lines: 0,
        }
    }

    const EXIT_0: Option<ProbeExit> = Some(ProbeExit {
        code: Some(0),
        not_installed: false,
    });

    #[test]
    fn the_spec_waits_for_its_own_request_id_and_keeps_the_login_variables() {
        let spec = probe_spec();
        assert!(spec.env_remove.is_empty());
        assert_eq!(spec.env_remove_prefixes, ["CLAUDE"]);
        assert_eq!(
            spec.env_keep,
            ["CLAUDE_CONFIG_DIR", "CLAUDE_CODE_OAUTH_TOKEN"]
        );
        let ProbeStep::WriteLine(line) = &spec.steps[0] else {
            panic!("the first step writes the request");
        };
        assert!(line.contains(REQUEST_ID));
        assert_eq!(
            spec.steps[1],
            ProbeStep::WaitFor(WaitForStep {
                text: REQUEST_ID.to_owned(),
                timeout_ms: TIMEOUT_MS
            })
        );
    }

    #[test]
    fn the_first_response_to_our_id_decides() {
        let ours = format!(
            r#"{{"type":"control_response","response":{{"request_id":"{REQUEST_ID}","subtype":"success","response":{{"rate_limits":{{"five_hour":{{"utilization":10}}}},"subscription_type":"max"}}}}}}"#
        );
        let other =
            r#"{"type":"control_response","response":{"request_id":"x","subtype":"error"}}"#;
        let observed = parse(&output(&["not json", other, &ours], EXIT_0)).unwrap();
        assert_eq!(observed.five_hour.unwrap().used_pct, Some(10.0));
        assert_eq!(observed.plan.as_deref(), Some("max"));
        assert_eq!(observed.model_scoped, Some(vec![]));
    }

    #[test]
    fn without_a_response_not_installed_then_read_then_write_errors_win() {
        let mut run = output(
            &[],
            Some(ProbeExit {
                code: Some(1),
                not_installed: true,
            }),
        );
        run.write_error = Some("w".to_owned());
        assert_eq!(parse(&run).unwrap_err().kind, ProbeErrorKind::NotInstalled);
        run.exit = Some(ProbeExit {
            code: Some(1),
            not_installed: false,
        });
        assert_eq!(
            parse(&run).unwrap_err().kind,
            ProbeErrorKind::Io("w".to_owned())
        );
        run.read_error = Some("r".to_owned());
        assert_eq!(
            parse(&run).unwrap_err().kind,
            ProbeErrorKind::Io("r".to_owned())
        );
        assert_eq!(
            parse(&output(
                &[],
                Some(ProbeExit {
                    code: None,
                    not_installed: false
                })
            ))
            .unwrap_err()
            .kind,
            ProbeErrorKind::Upstream(
                "claude ended without a usage response (no exit code)".to_owned()
            )
        );
    }

    #[test]
    fn error_texts_are_classified() {
        for (text, kind) in [
            ("Rate limit hit", ProbeErrorKind::RateLimited(None)),
            ("HTTP 429", ProbeErrorKind::RateLimited(None)),
            ("not logged in", ProbeErrorKind::Unauthenticated),
            (
                "GET /api/oauth/usage 503",
                ProbeErrorKind::Upstream(
                    "claude refused the usage query with an unclassified error".to_owned(),
                ),
            ),
            ("Not supported in this context", ProbeErrorKind::Unsupported),
        ] {
            assert_eq!(classify_error(Some(&json!(text))).kind, kind, "{text}");
        }
    }
}

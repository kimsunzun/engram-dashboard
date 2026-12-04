//! codex's active usage query: [`probe_spec`] asks the host to start a short-lived `codex app-server --stdio` and
//! exchange `initialize` → `initialized` → `account/rateLimits/read`, and [`parse`] decodes what the host saw. A port
//! of the agent crate's `backend/codex/usage_probe.rs` and the bucket rules of `backend/codex/usage.rs`.
//!
//! No model turn — no thread is opened. The response's `accountId` is never read, so it reaches no observation and no
//! error. Upstream text goes only into `usage-detail.upstream` (the RPC `error.message`) and short display names (plan,
//! bucket name). Shape source = codex-cli 0.156.1's JSON Schema (`GetAccountRateLimitsResponse`).
//!
//! Unlike the native query, a probe-spec cannot answer a server request mid-run, so a request the server sends while it
//! waits goes unrefused (the host closes stdin after the last answer); the answer is read from the lines all the same.
// ADR-0004
// ADR-0255

use engram_dashboard_agent_harness_api::{
    ProbeError, ProbeErrorKind, ProbeOutput, ProbeSpec, ProbeStep, ScopedWindowObs, UsageDetail,
    UsageObservation, WaitForStep, WindowObs,
};
use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use super::{APP_SERVER_STDIO_FLAG, APP_SERVER_SUBCOMMAND, CODEX_PROGRAM};
use crate::usage_text::{
    display_text, has_word, non_blank_upstream_text, resets_at_from_epoch_secs,
    used_pct_from_percent,
};

/// Minimum interval between automatic queries (the same value as claude) — 15 minutes.
const COOLDOWN_MS: u32 = 15 * 60 * 1000;

/// The time limit of one query. Measured total 0.74–0.94 s (0.156.1); `initialize` was once ~9.7 s right after a daemon
/// restart.
const TIMEOUT_MS: u32 = 30_000;

/// The time codex gets to end by itself after the answer (the host then ends the process tree).
const GRACE_MS: u32 = 2_000;

/// The ids of our two requests. Each `wait-for` looks for `"id":<n>` in a line — the reply to our request, which codex
/// writes compactly; a server line with an id that starts with the same digits (`"id":10`) would end the wait early,
/// and [`parse`] then waits on in the lines that follow (tracking T-163).
const INITIALIZE_ID: i64 = 1;
const READ_ID: i64 = 2;

/// The client name and version carried in `initialize` (agent `protocol.rs` `CLIENT_NAME`; the version is this
/// crate's, as native wrote its own).
const CLIENT_NAME: &str = "engram-dashboard";
const CLIENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const METHOD_INITIALIZE: &str = "initialize";
const METHOD_INITIALIZED: &str = "initialized";
const METHOD_RATE_LIMITS_READ: &str = "account/rateLimits/read";

/// Character caps for external-string fields (plan · bucket name) — display names, so anything longer is cut.
const PLAN_MAX_CHARS: usize = 32;
const LABEL_MAX_CHARS: usize = 48;
/// Cap on the per-model window list. Today's response has one non-default bucket.
const MODEL_SCOPED_MAX: usize = 16;

/// Response classification word (`usage-detail.kind`) — goes out on the wire and is shown untranslated.
const KIND_RPC_ERROR: &str = "rpc_error";

/// The `limitId` of the account default limit bucket — from the schema description, not our own measurement; if
/// wrong, the query finds no default bucket and fails rather than show another bucket's values as the account limit.
const DEFAULT_LIMIT_ID: &str = "codex";

const FIVE_HOUR_WINDOW_MINS: i64 = 5 * 60;
const WEEKLY_WINDOW_MINS: i64 = 7 * 24 * 60;

/// The query: the handshake, then one read, each request waiting for its reply before the next write. The env is the
/// daemon's as is (the default login) and the app-server takes no conversation arguments.
pub fn probe_spec() -> ProbeSpec {
    let initialize = json!({
        "id": INITIALIZE_ID,
        "method": METHOD_INITIALIZE,
        "params": { "clientInfo": { "name": CLIENT_NAME, "version": CLIENT_VERSION } },
    });
    let read = json!({ "id": READ_ID, "method": METHOD_RATE_LIMITS_READ, "params": {} });
    let wait_for = |id: i64| {
        ProbeStep::WaitFor(WaitForStep {
            text: format!("\"id\":{id}"),
            timeout_ms: TIMEOUT_MS,
        })
    };
    ProbeSpec {
        program: CODEX_PROGRAM.to_owned(),
        args: vec![
            APP_SERVER_SUBCOMMAND.to_owned(),
            APP_SERVER_STDIO_FLAG.to_owned(),
        ],
        env_set: Vec::new(),
        env_remove: Vec::new(),
        env_remove_prefixes: Vec::new(),
        env_keep: Vec::new(),
        files: Vec::new(),
        steps: vec![
            ProbeStep::WriteLine(initialize.to_string()),
            wait_for(INITIALIZE_ID),
            ProbeStep::WriteLine(json!({ "method": METHOD_INITIALIZED }).to_string()),
            ProbeStep::WriteLine(read.to_string()),
            wait_for(READ_ID),
        ],
        grace_ms: GRACE_MS,
        timeout_ms: TIMEOUT_MS,
        cooldown_ms: COOLDOWN_MS,
    }
}

/// What the host saw → an observation or an error class, read the way the native dialogue read its replies: the reply to
/// `initialize` first, then the reply to the read, each among the lines after the one before. Notifications, server
/// requests, other ids and lines unreadable as an envelope are skipped; a line with our id that is not a valid envelope
/// (`result` and `error` together, a broken error body) is a `parse` error at once. An error reply to either request
/// is the answer ([`classify_rpc_error`]). No reply: an exit the host judged as "not installed" wins, then the read
/// error, then the write error, then "ended without a usage response" with the exit code. A run the host stopped at its
/// deadline before the answer never reaches here (the host answers `timeout`).
pub fn parse(output: &ProbeOutput) -> Result<UsageObservation, ProbeError> {
    let mut waiting = INITIALIZE_ID;
    for line in &output.stdout_lines {
        match classify(line) {
            Ok(Inbound::Response { id, result }) if id == Some(waiting) => {
                if waiting == READ_ID {
                    return observation_from_result(result);
                }
                waiting = READ_ID;
            }
            Ok(Inbound::Error { id, error }) if id == Some(waiting) => {
                return Err(classify_rpc_error(&error));
            }
            Ok(_) => {}
            Err(()) if is_reply_to(line, waiting) => {
                return Err(parse_error(
                    "the response line to our request does not read as an envelope",
                ));
            }
            Err(()) => {}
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
        Some(code) => format!("codex ended without a usage response (exit code {code})"),
        None => "codex ended without a usage response (no exit code)".to_owned(),
    })))
}

fn error(kind: ProbeErrorKind) -> ProbeError {
    ProbeError { kind, detail: None }
}

fn parse_error(what: &str) -> ProbeError {
    error(ProbeErrorKind::Parse(format!(
        "codex usage response: {what}"
    )))
}

/// `JSONRPCErrorError` — the body of an error envelope; `code` is an opaque integer.
#[derive(Debug, Clone, Deserialize)]
struct RpcError {
    code: i64,
    message: String,
}

/// The envelope shapes of one server line this query tells apart (agent `protocol.rs` `Inbound`). The id is `Some`
/// only for an integer id — a string id never matches one of ours.
enum Inbound {
    /// `method` present — a request or a notification; never an answer.
    FromServer,
    /// `id` + `result` — the answer to a request.
    Response { id: Option<i64>, result: Value },
    /// `id` + `error` — the failure of a request.
    Error { id: Option<i64>, error: RpcError },
}

/// One line as an envelope (agent `protocol.rs` `classify`): `result` and `error` together is an error whatever else
/// the line holds; `method` present → from the server (a `method` that is not a string, or an id that is neither a
/// string nor an `i64`, is an error); else `result` or `error` with an id. Anything else — not JSON, not an object,
/// no shape — is an error.
fn classify(line: &str) -> Result<Inbound, ()> {
    let value: Value = serde_json::from_str(line).map_err(|_| ())?;
    let obj = value.as_object().ok_or(())?;
    if obj.contains_key("result") && obj.contains_key("error") {
        return Err(());
    }
    let id = || -> Result<Option<i64>, ()> {
        match obj.get("id") {
            Some(Value::String(_)) => Ok(None),
            Some(Value::Number(number)) => number.as_i64().map(Some).ok_or(()),
            _ => Err(()),
        }
    };
    if let Some(method) = obj.get("method") {
        if !method.is_string() || (obj.contains_key("id") && id().is_err()) {
            return Err(());
        }
        return Ok(Inbound::FromServer);
    }
    if let Some(result) = obj.get("result") {
        return Ok(Inbound::Response {
            id: id()?,
            result: result.clone(),
        });
    }
    if let Some(raw_error) = obj.get("error") {
        let id = id()?;
        let error: RpcError = serde_json::from_value(raw_error.clone()).map_err(|_| ())?;
        return Ok(Inbound::Error { id, error });
    }
    Err(())
}

/// Is it a line with no `method`, whose `id` is `id`, and that carries at least one of `result` · `error`.
fn is_reply_to(line: &str, id: i64) -> bool {
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(line) else {
        return false;
    };
    !obj.contains_key("method")
        && obj.get("id").and_then(Value::as_i64) == Some(id)
        && (obj.contains_key("result") || obj.contains_key("error"))
}

/// An error reply → its class. The phrase table is a guess (codex's not-logged-in text has not been seen); a miss falls
/// into `upstream`. The limit text is deliberately not split into `rate-limited`. Evidence is the same for every class:
/// [`KIND_RPC_ERROR`] + `error.code` + the raw `error.message` (none if only whitespace).
fn classify_rpc_error(error: &RpcError) -> ProbeError {
    const UNAUTHENTICATED: [&str; 10] = [
        "authenticat",
        "unauthenticated",
        "unauthorized",
        "not logged in",
        "logged out",
        "log in",
        "login",
        "log out",
        "sign in",
        "signed out",
    ];
    let text = error.message.to_ascii_lowercase();
    let kind = if UNAUTHENTICATED.iter().any(|w| has_word(&text, w, false))
        || has_word(&text, "401", true)
    {
        ProbeErrorKind::Unauthenticated
    } else {
        ProbeErrorKind::Upstream(format!(
            "codex refused the usage query with an error (code {})",
            error.code
        ))
    };
    ProbeError {
        kind,
        detail: Some(UsageDetail {
            kind: KIND_RPC_ERROR.to_owned(),
            code: Some(error.code),
            upstream: non_blank_upstream_text(&error.message),
        }),
    }
}

/// A snapshot of one limit bucket (schema `RateLimitSnapshot` — all fields optional · nullable). Each field fails
/// separately: a wrong-typed field becomes `None` alone. `limit_id` stays a raw value — a wrong type must not read
/// as absence (absence names the default bucket).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitSnapshot {
    #[serde(default)]
    limit_id: Option<Value>,
    #[serde(default, deserialize_with = "lenient")]
    limit_name: Option<String>,
    #[serde(default, deserialize_with = "lenient_object")]
    primary: Option<RateLimitWindow>,
    #[serde(default, deserialize_with = "lenient_object")]
    secondary: Option<RateLimitWindow>,
    #[serde(default, deserialize_with = "lenient")]
    plan_type: Option<String>,
}

/// One limit window. `primary`/`secondary` are slot names, not 5-hour/weekly — the duration tells them apart.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RateLimitWindow {
    #[serde(default, deserialize_with = "lenient")]
    used_percent: Option<f64>,
    #[serde(default, deserialize_with = "lenient")]
    window_duration_mins: Option<i64>,
    #[serde(default, deserialize_with = "lenient")]
    resets_at: Option<i64>,
}

/// One field read; a wrong shape (including `null`) is `None` for that field only.
fn lenient<'de, D, T>(de: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = Value::deserialize(de)?;
    Ok(serde_json::from_value(value).ok())
}

/// [`lenient`] for objects only — serde would also read an array in field order, a plausible fake window.
fn lenient_object<'de, D, T>(de: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = Value::deserialize(de)?;
    Ok(if value.is_object() {
        serde_json::from_value(value).ok()
    } else {
        None
    })
}

/// A snapshot slot: an object read as a snapshot, anything else absent.
fn snapshot(value: &Value) -> Option<RateLimitSnapshot> {
    value
        .is_object()
        .then(|| serde_json::from_value(value.clone()).ok())
        .flatten()
}

/// The read reply's `result` → observation.
///
/// - The default bucket is [`DEFAULT_LIMIT_ID`] in `rateLimitsByLimitId` first — the top-level `rateLimits` is a
///   "backward-compatible single-bucket view" that can mirror another bucket; it is used only when the map lacks the
///   default and its `limitId` names the default ([`names_default_bucket`]).
/// - No default bucket = `parse` — reading it as "no windows" would let other-bucket-only responses succeed and wipe
///   every held value. Also `parse` when `result` is not an object.
/// - Windows by duration ([`windows_by_duration`]). Other map buckets → per-model windows ([`model_scoped_windows`]);
///   `planType` → plan. Once the map was read, per-model windows are `Some` even when empty; no map → `None`.
fn observation_from_result(result: Value) -> Result<UsageObservation, ProbeError> {
    let Value::Object(response) = result else {
        return Err(parse_error("the response result is not an object"));
    };
    let top_level = response.get("rateLimits").and_then(snapshot);
    let buckets: Option<Vec<(String, RateLimitSnapshot)>> =
        match response.get("rateLimitsByLimitId") {
            Some(Value::Object(map)) => {
                let mut buckets: Vec<(String, RateLimitSnapshot)> = map
                    .iter()
                    .filter_map(|(id, value)| Some((id.clone(), snapshot(value)?)))
                    .collect();
                buckets.sort_by(|a, b| a.0.cmp(&b.0));
                Some(buckets)
            }
            _ => None,
        };
    let default = buckets
        .iter()
        .flatten()
        .find(|(id, _)| id == DEFAULT_LIMIT_ID)
        .map(|(_, snapshot)| snapshot)
        .or_else(|| {
            top_level
                .as_ref()
                .filter(|snapshot| names_default_bucket(snapshot.limit_id.as_ref()))
        })
        .ok_or_else(|| parse_error("there is no snapshot of the default bucket"))?;
    let (five_hour, weekly) = windows_by_duration(default);
    let plan = [Some(default), top_level.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|snapshot| snapshot.plan_type.as_deref())
        .find_map(|plan| display_text(plan, PLAN_MAX_CHARS));
    Ok(UsageObservation {
        five_hour,
        weekly,
        model_scoped: buckets.as_deref().map(model_scoped_windows),
        plan,
        limits_unavailable: None,
    })
}

/// Whether a snapshot's `limitId` names the default bucket, compared literally. Absent or `null` reads as the default
/// (the pre-split single-bucket shape has no such field); a wrong type does not.
fn names_default_bucket(limit_id: Option<&Value>) -> bool {
    match limit_id {
        None | Some(Value::Null) => true,
        Some(Value::String(id)) => id == DEFAULT_LIMIT_ID,
        Some(_) => false,
    }
}

/// The 5-hour and weekly windows of a snapshot, told apart by duration (300 / 10080 minutes; any other is dropped). Of
/// two windows with the same duration the first one carrying a value wins.
fn windows_by_duration(snapshot: &RateLimitSnapshot) -> (Option<WindowObs>, Option<WindowObs>) {
    let mut five_hour = None;
    let mut weekly = None;
    for window in [&snapshot.primary, &snapshot.secondary]
        .into_iter()
        .flatten()
    {
        let slot = match window.window_duration_mins {
            Some(FIVE_HOUR_WINDOW_MINS) => &mut five_hour,
            Some(WEEKLY_WINDOW_MINS) => &mut weekly,
            _ => continue,
        };
        if slot.is_none() {
            *slot = carried(window);
        }
    }
    (five_hour, weekly)
}

/// A window with neither field readable is `None`.
fn carried(window: &RateLimitWindow) -> Option<WindowObs> {
    let obs = WindowObs {
        used_pct: window.used_percent.and_then(used_pct_from_percent),
        resets_at: window.resets_at.and_then(resets_at_from_epoch_secs),
    };
    (obs.used_pct.is_some() || obs.resets_at.is_some()).then_some(obs)
}

/// Each non-default bucket's one weekly window — name = `limitName`, or the bucket id if unusable. Buckets with no
/// weekly window or no usable name are left out. The same name (ASCII case-insensitive): the first stays (bucket id
/// order).
fn model_scoped_windows(buckets: &[(String, RateLimitSnapshot)]) -> Vec<ScopedWindowObs> {
    let mut windows: Vec<ScopedWindowObs> = Vec::new();
    for (id, snapshot) in buckets {
        if windows.len() >= MODEL_SCOPED_MAX {
            break;
        }
        if id == DEFAULT_LIMIT_ID {
            continue;
        }
        let label = snapshot
            .limit_name
            .as_deref()
            .and_then(|name| display_text(name, LABEL_MAX_CHARS))
            .or_else(|| display_text(id, LABEL_MAX_CHARS));
        let (Some(label), (_, Some(window))) = (label, windows_by_duration(snapshot)) else {
            continue;
        };
        if windows.iter().any(|w| w.label.eq_ignore_ascii_case(&label)) {
            continue;
        }
        windows.push(ScopedWindowObs { label, window });
    }
    windows
}

#[cfg(test)]
mod tests {
    use engram_dashboard_agent_harness_api::ProbeExit;

    use super::*;

    fn output(lines: &[&str]) -> ProbeOutput {
        ProbeOutput {
            stdout_lines: lines.iter().map(|l| (*l).to_owned()).collect(),
            exit: Some(ProbeExit {
                code: Some(0),
                not_installed: false,
            }),
            timed_out_step: None,
            eof_step: None,
            write_error: None,
            read_error: None,
            stderr_lines: 0,
        }
    }

    #[test]
    fn the_read_reply_counts_only_after_the_initialize_reply() {
        let read = r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":5,"windowDurationMins":300}}}}"#;
        let early = parse(&output(&[read, r#"{"id":1,"result":{}}"#])).unwrap_err();
        assert!(
            matches!(early.kind, ProbeErrorKind::Upstream(_)),
            "{early:?}"
        );
        let observed = parse(&output(&[r#"{"id":1,"result":{}}"#, read])).unwrap();
        assert_eq!(observed.five_hour.and_then(|w| w.used_pct), Some(5.0));
    }

    #[test]
    fn a_string_id_and_a_server_request_are_not_our_reply() {
        let lines = [
            r#"{"id":"1","result":{}}"#,
            r#"{"id":1,"method":"x"}"#,
            r#"{"error":{"code":-1,"message":"login required"},"id":1}"#,
        ];
        let error = parse(&output(&lines)).unwrap_err();
        assert_eq!(error.kind, ProbeErrorKind::Unauthenticated);
    }

    #[test]
    fn the_spec_waits_for_each_reply_and_names_no_env() {
        let spec = probe_spec();
        let waits: Vec<&str> = spec
            .steps
            .iter()
            .filter_map(|s| match s {
                ProbeStep::WaitFor(w) => Some(w.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(waits, ["\"id\":1", "\"id\":2"]);
        assert!(spec.env_remove.is_empty() && spec.env_keep.is_empty());
    }
}

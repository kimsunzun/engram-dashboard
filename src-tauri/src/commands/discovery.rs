//! discovery commands — thin wrappers by which the LLM/frontend calls daemon discovery (§5 control surface). ADR-0029: mode removed → no AppState; data_dir comes from `default_data_dir()` (no arguments; debug = repo root walk-up, release = `data` under the exe folder), the same folder as the daemon (daemon.json shared).

use std::sync::Arc;
use std::time::Duration;

use crate::daemon_client::shutdown::{StopOrigin, StopOutcome, StopPlan, StopReason, StopResult};
use crate::daemon_client::start::{SpawnOptions, StartOrigin};
use crate::daemon_client::{ConnectionStatus, DaemonClient};
use crate::discovery;

/// The daemon's address as handed to the WebView by `discover_daemon` · `daemon_start` · `read_daemon_info`.
///
/// Never carries the daemon token: any script in the WebView (`csp: null`) can read a command's result, and the token
/// would let it leave the WebView (another process · a direct socket). The shell reads the token from `daemon.json`
/// for its own link; the WebView never needs it.
// ADR-0310: D23 ① — the token stays out of this DTO; do not add it back.
#[derive(serde::Serialize)]
pub struct DaemonInfoDto {
    pub pid: u32,
    pub host: String,
    pub port: u16,
    pub protocol_version: u32,
}

impl From<engram_dashboard_protocol::DaemonInfo> for DaemonInfoDto {
    fn from(i: engram_dashboard_protocol::DaemonInfo) -> Self {
        Self {
            pid: i.pid,
            host: i.host,
            port: i.port,
            protocol_version: i.protocol_version,
        }
    }
}

/// The live daemon's address, or an error when none runs — it never spawns (ADR-0442: only the one start does). Only caller: `WsTransport.start` (the test/trace carrier).
#[tauri::command]
pub fn discover_daemon() -> Result<DaemonInfoDto, String> {
    discovery::read_live_daemon(&discovery::default_data_dir())
        .map(DaemonInfoDto::from)
        .ok_or_else(|| NO_DAEMON.to_owned())
}

/// `discover_daemon`'s answer when no live daemon is recorded.
const NO_DAEMON: &str = "no daemon running — start it with daemon_start or the tray";

// Decided by daemon.json + PID liveness.
#[derive(serde::Serialize)]
pub struct DaemonStatusDto {
    pub alive: bool,
    pub pid: Option<u32>,
    pub port: Option<u16>,
}

// ADR-0442: an explicit start request (origin `Request`) — the shell's one start: attach (return its connection info) if a daemon runs, else spawn it, serialized with every other start and through the launch admission; `console=true` spawns with a console window (debug logs visible), `timeout_ms` bounds the wait for a new daemon (default 5 s, at most 60 s). Callers: the band 「Reconnect」, the LLM in-page `connection.reconnect`, cdp `__ENGRAM_DAEMON__.start()` (all `DaemonControl.start`). No window path starts the daemon on its own; the reconnect loop never calls this.
#[tauri::command]
pub async fn daemon_start(
    client: tauri::State<'_, Arc<DaemonClient>>,
    timeout_ms: Option<u64>,
    console: Option<bool>,
) -> Result<DaemonInfoDto, String> {
    request_start(client.inner(), timeout_ms, console).await
}

/// The longest wait for a new daemon's record a `daemon_start` request may ask for — a longer one is cut to it. The start holds the
///   process-wide start serialization (and the tray item shows "starting") for that long, so a caller cannot pin it indefinitely.
const REQUEST_TIMEOUT_MAX: Duration = Duration::from_secs(60);

/// The wait a request start uses: `timeout_ms`, at most [`REQUEST_TIMEOUT_MAX`]; none given → the start's own bound.
fn request_timeout(timeout_ms: Option<u64>) -> Duration {
    let Some(ms) = timeout_ms else {
        return crate::daemon_client::start::START_TIMEOUT;
    };
    let asked = Duration::from_millis(ms);
    if asked > REQUEST_TIMEOUT_MAX {
        tracing::debug!(
            timeout_ms = ms,
            max_secs = REQUEST_TIMEOUT_MAX.as_secs(),
            "daemon_start: timeout cut to the maximum"
        );
        return REQUEST_TIMEOUT_MAX;
    }
    asked
}

/// The body of `daemon_start`: the token is taken on entry.
async fn request_start(
    client: &DaemonClient,
    timeout_ms: Option<u64>,
    console: Option<bool>,
) -> Result<DaemonInfoDto, String> {
    let token = client.start_token();
    let options = SpawnOptions {
        console: console.unwrap_or(false),
        timeout: request_timeout(timeout_ms),
    };
    client
        .start(token, StartOrigin::Request, options)
        .await
        .map(DaemonInfoDto::from)
        // Security: the error message has no token (`DiscoveryError` holds none); the start already logged it.
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn daemon_status() -> Result<DaemonStatusDto, String> {
    let data_dir = discovery::default_data_dir();
    let s = discovery::daemon_status(&data_dir);
    Ok(DaemonStatusDto {
        alive: s.alive,
        pid: s.pid,
        port: s.port,
    })
}

// Reads the live daemon's address from daemon.json. Never spawns (ADR-0021: reconnect never wakes a daemon — it only follows one that moved to a new address). No daemon or a dead one → None. For hot-swap tracking on reconnect: when stop → daemon_start (full replacement) or a crash respawn brings the daemon up on a new port, the frontend reconnect loop (wsTransport) re-reads daemon.json through this command instead of its cached old address. daemon.json missing/broken/dead PID/version mismatch → Ok(None) (conservative); a live compatible daemon → Ok(Some(DTO)).
#[tauri::command]
pub fn read_daemon_info() -> Result<Option<DaemonInfoDto>, String> {
    let data_dir = discovery::default_data_dir();
    Ok(discovery::read_live_daemon(&data_dir).map(DaemonInfoDto::from))
}

// T7c: the TauriTransport.start() entry point — attach-only (ADR-0442: no window path starts the daemon; `daemon_start` is the explicit start).
#[tauri::command]
pub async fn daemon_connect(client: tauri::State<'_, Arc<DaemonClient>>) -> Result<(), String> {
    client.connect().await.map_err(|e| e.to_string())
}

// T7c: the TauriTransport.ensureReady() entry point (attach-only, no-spawn) — the frontend calls it with invoke (corresponds to WsTransport.ensureReady()).
#[tauri::command]
pub async fn daemon_ensure(
    client: tauri::State<'_, std::sync::Arc<crate::daemon_client::DaemonClient>>,
) -> Result<(), String> {
    client.ensure().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn daemon_close(client: tauri::State<'_, std::sync::Arc<crate::daemon_client::DaemonClient>>) {
    client.close();
}

// Reload self-heal pull (Fix-D). The Rust DaemonClient emits `daemon-connection-state` only on status changes — connect()/ensure() on an already connected link answers Ok with no emit (the driver's routing emits on changes only). So after a webview reload (TauriTransport recreated, _state='down') the new window cannot learn "already connected", cannot register its output Channel, and replay/live are cut off (a per-window blind spot); the frontend self-heal pulls this command once after registering its listeners. It returns the `daemon-connection-state` payload itself (`ConnectionStatus`), so the frontend feeds it through the event handler's path.
#[tauri::command]
pub fn daemon_connection_state(client: tauri::State<'_, Arc<DaemonClient>>) -> ConnectionStatus {
    client.status()
}

/// The reply of `daemon_shutdown` (TRD S21 trd-3-2-u5 §4-4): how the stop ended — the stop result only. The link's
/// status is not in it (user decision 2026-11-09): a stop sets no band, and the caller reads the status separately.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[ts(export)]
pub struct DaemonShutdownReply {
    pub outcome: StopOutcome,
    /// Why a `no_target` or `timeout` ended so; `null` for `closed` · `killed`.
    pub reason: Option<StopReason>,
}

impl From<StopResult> for DaemonShutdownReply {
    fn from(end: StopResult) -> Self {
        Self {
            outcome: end.outcome,
            reason: end.reason,
        }
    }
}

// The user's daemon stop from the LLM `daemon.stop` — the shell's one stop path (`daemon_client::shutdown`, plan `User`: graceful, then the identity-checked kill). Joins a stop already in flight. No confirm (TRD S21 trd-3-2-u5 D5); the band has no stop button (ADR-0356).
#[tauri::command]
pub async fn daemon_shutdown(
    client: tauri::State<'_, Arc<DaemonClient>>,
) -> Result<DaemonShutdownReply, String> {
    let end = client
        .stop_daemon_with_reason(StopPlan::User, StopOrigin::Command)
        .await;
    Ok(end.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dto_from_maps_all_fields() {
        // start_time is internal-IPC only so it is not carried in the DTO (the frontend does not use it for liveness decisions).
        let info = engram_dashboard_protocol::DaemonInfo {
            pid: 4321,
            host: "127.0.0.1".into(),
            port: 51000,
            token: engram_dashboard_protocol::Secret::new("c".repeat(64)),
            protocol_version: 7,
            start_time: 999,
        };
        let dto = DaemonInfoDto::from(info);
        assert_eq!(dto.pid, 4321);
        assert_eq!(dto.host, "127.0.0.1");
        assert_eq!(dto.port, 51000);
        assert_eq!(dto.protocol_version, 7);
    }

    // ADR-0310: D23 ① — pins the three commands' return type to `DaemonInfoDto`; returning anything else (e.g. the protocol `DaemonInfo`, which serializes the token) stops this module compiling.
    #[test]
    fn the_three_commands_return_the_tokenless_dto() {
        let _: fn() -> Result<DaemonInfoDto, String> = discover_daemon;
        // `daemon_start` answers what `request_start` answers.
        fn returns_dto<'a, Fut>(_: fn(&'a DaemonClient, Option<u64>, Option<bool>) -> Fut)
        where
            Fut: std::future::Future<Output = Result<DaemonInfoDto, String>>,
        {
        }
        returns_dto(request_start);
        let _: fn() -> Result<Option<DaemonInfoDto>, String> = read_daemon_info;
    }

    #[test]
    fn a_request_waits_at_most_60_s_for_a_new_daemon() {
        assert_eq!(
            request_timeout(None),
            crate::daemon_client::start::START_TIMEOUT
        );
        assert_eq!(request_timeout(Some(1_500)), Duration::from_millis(1_500));
        assert_eq!(request_timeout(Some(60_000)), Duration::from_secs(60));
        assert_eq!(request_timeout(Some(60_001)), Duration::from_secs(60));
        assert_eq!(request_timeout(Some(u64::MAX)), Duration::from_secs(60));
    }

    // TRD S21 trd-3-2-u5 §4-4: the reply `daemon.stop` hands the LLM — outcome word and optional reason, no status.
    #[test]
    fn the_shutdown_reply_carries_the_outcome_word_and_the_reason_only() {
        for (outcome, word) in [
            (StopOutcome::Closed, "closed"),
            (StopOutcome::Killed, "killed"),
            (StopOutcome::Timeout, "timeout"),
            (StopOutcome::NoTarget, "no_target"),
        ] {
            let reply = DaemonShutdownReply::from(StopResult {
                outcome,
                reason: None,
            });
            assert_eq!(
                serde_json::to_value(reply).unwrap(),
                serde_json::json!({"outcome": word, "reason": null})
            );
        }
        for (reason, word) in [
            (StopReason::NoRecord, "no_record"),
            (StopReason::RecordUnreadable, "record_unreadable"),
            (StopReason::RecordBroken, "record_broken"),
            (StopReason::RecordBusy, "record_busy"),
            (StopReason::DeadPid, "dead_pid"),
            (StopReason::NewerDaemon, "newer_daemon"),
            (StopReason::NoIdentity, "no_identity"),
            (StopReason::StillRunning, "still_running"),
            (StopReason::FlightExpired, "flight_expired"),
            (StopReason::StopFailed, "stop_failed"),
        ] {
            let reply = DaemonShutdownReply::from(StopResult {
                outcome: StopOutcome::Timeout,
                reason: Some(reason),
            });
            assert_eq!(serde_json::to_value(reply).unwrap()["reason"], word);
        }
    }

    // ADR-0310: D23 ① — all three commands (`discover_daemon` · `daemon_start` · `read_daemon_info`) return this DTO, so its serialized form is what the WebView receives.
    #[test]
    fn serialized_dto_carries_no_token() {
        let token = "c".repeat(64);
        let info = engram_dashboard_protocol::DaemonInfo {
            pid: 4321,
            host: "127.0.0.1".into(),
            port: 51000,
            token: engram_dashboard_protocol::Secret::new(token.clone()),
            protocol_version: 7,
            start_time: 999,
        };
        let json = serde_json::to_value(DaemonInfoDto::from(info)).expect("DTO serializes");
        let fields = json.as_object().expect("DTO serializes to an object");
        assert!(!fields.contains_key("token"), "token field leaked: {json}");
        assert!(
            !json.to_string().contains(&token),
            "token value leaked: {json}"
        );
        let mut keys: Vec<&str> = fields.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["host", "pid", "port", "protocol_version"]);
    }
}

//! Daemon link commands — the page's transport (`TauriTransport`) attaches to, closes and reads the one link of [`DaemonClient`]. None of them starts a daemon (ADR-0442).

use std::sync::Arc;

use ts_rs::TS;

use crate::daemon_client::{ConnectionStatus, DaemonClient};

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

/// The answer of `daemon_status`, an invoke each side has of its own. A side that sees no process of the daemon leaves `pid` and `port` empty.
// ADR-0551
#[derive(Debug, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export)]
pub struct DaemonStatusDto {
    pub alive: bool,
    pub pid: Option<u32>,
    pub port: Option<u16>,
}

//! Webview read of the last peer state the shell relayed (ADR-0468) — main reads it once after its `peer-state-updated` listener is
//!   registered, so a question the daemon pushed before the page listened still reaches the approval popup. A copy of the shell's cache
//!   (`daemon_client::peer_cache`): no daemon round trip and no `peer.*` call, so it never makes this PC's ID (ADR-0389 d3).

use std::sync::Arc;

use engram_dashboard_protocol::PeerState;
use tauri::State;

use crate::daemon_client::DaemonClient;

/// `null` = nothing relayed on the open connection (none open, or no push yet).
#[tauri::command]
pub fn peer_state_cached(client: State<'_, Arc<DaemonClient>>) -> Option<PeerState> {
    client.peer_state_cached()
}

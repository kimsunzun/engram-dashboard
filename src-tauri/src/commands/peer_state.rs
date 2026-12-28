//! Webview reads of what the shell last relayed about the other PCs: the peer state (ADR-0468) and their agent rows (ADR-0550). A page
//!   reads each once after its `peer-state-updated` / `peer-agents-updated` listener is registered, so a copy the daemon pushed before
//!   the page listened still reaches main's approval popup and the agent tree. Copies of the shell's cache (`daemon_client::peer_cache`):
//!   no daemon round trip and no `peer.*` call, so they never make this PC's ID (ADR-0389 d3).

use std::sync::Arc;

use engram_dashboard_protocol::{PeerAgents, PeerState};
use tauri::State;

use crate::daemon_client::DaemonClient;

/// `null` = nothing relayed on the open connection (none open, or no push yet).
#[tauri::command]
pub fn peer_state_cached(client: State<'_, Arc<DaemonClient>>) -> Option<PeerState> {
    client.peer_state_cached()
}

/// `null` = as [`peer_state_cached`].
#[tauri::command]
pub fn peer_agents_cached(client: State<'_, Arc<DaemonClient>>) -> Option<PeerAgents> {
    client.peer_agents_cached()
}

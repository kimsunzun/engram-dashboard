//! The launch-block window's webview invokes (`crate::launch_block`) — the human show request with its anchor and the page's read of its content.

use std::sync::Arc;

use tauri::{State, WebviewWindow};

use crate::launch_block::{
    asked_agent, BlockView, LaunchBlocks, ShowBlockedAnswer, ShowBlockedRefusal,
};
use crate::light_window::{Asker, BlockAnchor};

/// The human path of `agentPresets.showBlocked`: the agent tree's launch reply handler asks it after a refused double-click,
/// with the row's rectangle in the calling window (`anchor`). Activates the window it shows (a person is waiting —
/// failure-reporting rule a); the bus path does not.
#[tauri::command]
pub async fn show_launch_blocked(
    window: WebviewWindow,
    blocks: State<'_, Arc<LaunchBlocks>>,
    agent_id: String,
    anchor: Option<BlockAnchor>,
) -> Result<ShowBlockedAnswer, ShowBlockedRefusal> {
    let agent = asked_agent(&agent_id)?;
    let asker = Asker {
        window: Some(window.label().to_owned()),
        anchor: anchor
            .map(BlockAnchor::checked)
            .transpose()
            .map_err(ShowBlockedRefusal::invalid)?,
        focus: true,
    };
    blocks
        .show(&agent, &asker)
        .await
        .map(ShowBlockedAnswer::from)
        .map_err(ShowBlockedRefusal::from)
}

/// The calling block window's content — `Err` when the caller is not an open block window.
#[tauri::command]
pub fn launch_blocked_view(
    window: WebviewWindow,
    blocks: State<'_, Arc<LaunchBlocks>>,
) -> Result<BlockView, String> {
    blocks
        .view_of(window.label())
        .ok_or_else(|| format!("{} is not an open block window", window.label()))
}

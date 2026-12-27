//! The launch-block window's webview invokes (`crate::launch_block`) — the human show request with its anchor, the page's read of its content and its close (× · Esc).

use std::sync::Arc;

use tauri::{State, WebviewWindow};

use crate::launch_block::{
    is_block_label, BlockAnchor, BlockView, LaunchBlocks, ShowBlockedAnswer, ShowBlockedRefusal,
};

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
    let invalid = |message: String| ShowBlockedRefusal {
        code: "INVALID_ARGUMENT".to_owned(),
        message,
        args: None,
    };
    let agent = uuid::Uuid::parse_str(agent_id.trim()).map_err(|_| {
        invalid(format!(
            "agent_id must be an agent id (a UUID), got {agent_id:?}"
        ))
    })?;
    let anchor = anchor
        .map(|anchor| {
            anchor
                .checked()
                .map(|anchor| (window.label().to_owned(), anchor))
        })
        .transpose()
        .map_err(invalid)?;
    blocks
        .show(&agent.to_string(), anchor, true)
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

/// Closes the calling block window (its × and Esc). Only a block window closes itself here — the injected window is the
/// sole authority, so a page cannot close another window by naming it.
#[tauri::command]
pub fn close_launch_blocked(
    window: WebviewWindow,
    blocks: State<'_, Arc<LaunchBlocks>>,
) -> Result<(), String> {
    if !is_block_label(window.label()) {
        return Err(format!("{} is not a block window", window.label()));
    }
    // `destroy` only posts and `Destroyed` comes later — the entry leaves now, so a show in that gap finds it gone
    //   (`raise_on_main`) and opens a fresh window instead of answering `Reused` for this dying one.
    blocks.forget_window(window.label());
    window.destroy().map_err(|e| e.to_string())
}

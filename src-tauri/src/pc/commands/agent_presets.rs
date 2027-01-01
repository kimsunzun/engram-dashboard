//! The person's way to an agent's preset window (`crate::agent_presets_window`).
// ADR-0591

use std::sync::Arc;

use engram_dashboard_command::CommandError;
use tauri::{State, WebviewWindow};
use uuid::Uuid;

use crate::agent_presets_window;
use crate::layout::LayoutState;
use crate::light_window::{Asker, BlockAnchor, LightWindows};

/// The agent tree's "Presets…", with the row's rectangle in the calling window (`anchor`). Activates the window it shows; the bus
/// `agentPresets.open`, the LLM's way to the same function, does not.
#[tauri::command]
pub async fn show_agent_presets(
    window: WebviewWindow,
    windows: State<'_, Arc<LightWindows>>,
    layout: State<'_, LayoutState>,
    agent: Uuid,
    anchor: Option<BlockAnchor>,
) -> Result<(), CommandError> {
    let asker = Asker {
        window: Some(window.label().to_owned()),
        anchor: anchor
            .map(BlockAnchor::checked)
            .transpose()
            .map_err(CommandError::invalid_argument)?,
        focus: true,
    };
    agent_presets_window::show(&windows, &layout, agent, &asker).await?;
    Ok(())
}

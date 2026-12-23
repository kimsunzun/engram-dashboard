//! The Tauri side of the launch-block window (`crate::launch_block`): the daemon reads the show decision needs, the block
//! window itself (built through the one runtime builder, owned by main, frameless) and the webview invokes — the human
//! show request with its anchor, the page's read of its content and its close (× · Esc).
// ADR-0283 · ADR-0460

use std::sync::Arc;
use std::time::Instant;

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow};

use crate::daemon_client::protocol_state::{self, CommandFailure};
use crate::daemon_client::DaemonClient;
use crate::launch_block::{
    is_block_label, place_block_window, Attachments, BlockAnchor, BlockView, BlockWindowHost,
    BlockedSource, ClientFrame, DryRun, LaunchBlocks, OpenBlockWindow, PortFuture,
    ShowBlockedAnswer, ShowBlockedRefusal, SourceRefusal, BLOCK_WINDOW_SIZE, BLOCK_WINDOW_URL,
    EVT_BLOCK_VIEW,
};
use crate::layout::MAIN_WINDOW_LABEL;
use crate::output_channel::WindowChannelRegistry;
use crate::state::placement::MonitorArea;

// ── Daemon reads ───────────────────────────────────────────────────────────────────────────

pub(crate) struct DaemonBlockedSource {
    pub(crate) client: Arc<DaemonClient>,
}

impl DaemonBlockedSource {
    async fn read(&self, name: &str, agent: &str) -> Result<Value, SourceRefusal> {
        let cmd = protocol_state::daemon_command(name, json!({ "target": agent }))
            .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
        daemon_answer(self.client.send_command_with_origin(cmd).await)
    }
}

/// A daemon bus read's outcome: its answer value, or its refusal with the daemon's code and args.
pub(crate) fn daemon_answer(
    reply: Result<engram_dashboard_protocol::AgentEvent, CommandFailure>,
) -> Result<Value, SourceRefusal> {
    let raw = match reply {
        Ok(engram_dashboard_protocol::AgentEvent::CommandReply { reply }) => reply,
        Ok(_) => {
            return Err(SourceRefusal::Unreadable(
                "an event that is not a command reply".to_owned(),
            ))
        }
        Err(CommandFailure::Local(why)) => return Err(SourceRefusal::Unreachable(why)),
        Err(CommandFailure::Daemon { message, .. }) => {
            return Err(SourceRefusal::Refused {
                code: "INTERNAL".to_owned(),
                message,
                args: None,
            })
        }
    };
    let reply = protocol_state::reply_from_wire(&raw)
        .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
    reply.outcome.map_err(|error| SourceRefusal::Refused {
        code: error.code().as_str().to_owned(),
        message: error.message().to_owned(),
        args: error.args().cloned(),
    })
}

// Reads only `reasons` (`agent.launchBlocks`) and `name` · `presets` (`agent.presets`); the producer is the agent crate's
//   `AgentLaunchBlocksOk` · `AgentPresetsOk` (`crates/engram-dashboard-agent/src/commands.rs`). The shell does not depend on that
//   crate (ADR-0270), so a renamed field there compiles and every answer is refused here as unreadable.
impl BlockedSource for DaemonBlockedSource {
    fn launch_blocks<'a>(
        &'a self,
        agent: &'a str,
    ) -> PortFuture<'a, Result<DryRun, SourceRefusal>> {
        Box::pin(async move {
            #[derive(serde::Deserialize)]
            struct Answer {
                reasons: Vec<Value>,
            }
            let answer: Answer =
                serde_json::from_value(self.read("agent.launchBlocks", agent).await?)
                    .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
            Ok(DryRun {
                reasons: answer.reasons,
            })
        })
    }

    fn attachments<'a>(
        &'a self,
        agent: &'a str,
    ) -> PortFuture<'a, Result<Attachments, SourceRefusal>> {
        Box::pin(async move {
            #[derive(serde::Deserialize)]
            struct Answer {
                name: String,
                presets: Vec<String>,
            }
            let answer: Answer = serde_json::from_value(self.read("agent.presets", agent).await?)
                .map_err(|e| SourceRefusal::Unreadable(e.to_string()))?;
            Ok(Attachments {
                name: answer.name,
                presets: answer.presets,
            })
        })
    }
}

// ── The window ─────────────────────────────────────────────────────────────────────────────

pub(crate) struct TauriBlockWindows {
    pub(crate) app: AppHandle,
}

impl TauriBlockWindows {
    /// The client frame of window `label` — `None` when it cannot be read, is minimized or has no size (a minimized window
    /// reads about (-32000, -32000) and 0×0 on Windows); [`place_block_window`] then centres on the primary monitor.
    fn frame_of(&self, label: &str) -> Option<ClientFrame> {
        let window = self.app.get_webview_window(label)?;
        if window.is_minimized().unwrap_or(true) {
            return None;
        }
        let (pos, size) = (window.inner_position().ok()?, window.inner_size().ok()?);
        Some(ClientFrame {
            x: pos.x,
            y: pos.y,
            w: size.width,
            h: size.height,
            scale: window.scale_factor().ok()?,
        })
    }
}

impl BlockWindowHost for TauriBlockWindows {
    fn require_ui(&self) -> Result<(), String> {
        crate::ui_host::require_ui(&self.app)
    }

    fn open(&self, request: &OpenBlockWindow) -> Result<(), String> {
        let opened = Instant::now();
        let main = self
            .app
            .get_webview_window(MAIN_WINDOW_LABEL)
            .ok_or_else(|| {
                "the main window is not open — the block window has no owner".to_owned()
            })?;
        // The anchor stands only with a readable frame of its window; else main's frame, unanchored.
        let (anchor, frame) = request
            .anchor
            .as_ref()
            .and_then(|(label, anchor)| {
                self.frame_of(label)
                    .map(|frame| (Some(*anchor), Some(frame)))
            })
            .unwrap_or_else(|| (None, self.frame_of(MAIN_WINDOW_LABEL)));
        let monitors = crate::state::placement::monitors(&self.app);
        let primary = self
            .app
            .primary_monitor()
            .ok()
            .flatten()
            .map(|m| MonitorArea {
                x: m.position().x,
                y: m.position().y,
                w: m.size().width,
                h: m.size().height,
                scale: m.scale_factor(),
            });
        let place = place_block_window(anchor, frame, &monitors, primary, BLOCK_WINDOW_SIZE);
        let first_scale = frame.map_or(1.0, |frame| frame.scale);
        let title = crate::ui_text::launch_blocked_title(
            crate::ui_language::current(&self.app),
            &request.agent_name,
        );
        let window = crate::commands::popout::build_runtime_webview(
            &self.app,
            &request.label,
            BLOCK_WINDOW_URL.to_owned(),
            |builder| {
                let builder = builder
                    .title(title)
                    .inner_size(BLOCK_WINDOW_SIZE.0, BLOCK_WINDOW_SIZE.1)
                    // After the finish, so it wins over the frame the finish chose: a tooltip-like panel, closed with × · Esc only.
                    .decorations(false)
                    .resizable(false)
                    .maximizable(false)
                    .minimizable(false)
                    .focused(request.focus)
                    // Owned by main (on Windows an owner window — kept above main, not above other apps), never global always-on-top.
                    .parent(&main)
                    .map_err(|e| {
                        format!("the block window could not take main as its owner: {e}")
                    })?;
                Ok(match place {
                    // The builder unfolds a logical place with the first fitting monitor's scale (head of `popout::build_runtime_window`) —
                    //   the exact physical place is set after the build.
                    Some((x, y)) => {
                        builder.position(f64::from(x) / first_scale, f64::from(y) / first_scale)
                    }
                    None => builder,
                })
            },
        )?;
        if let Some((x, y)) = place {
            if let Err(failed) =
                crate::state::placement::move_steps(&window.as_ref().window(), Some((x, y)), None)
            {
                tracing::warn!(
                    label = request.label,
                    error = failed.error,
                    "block window: exact place not applied; left where the builder put it"
                );
            }
        }
        // Shown at its page's first paint: activated for a person, raised without activation for an LLM (ADR-0302 decision 5).
        crate::first_paint::hold_built(&window, request.focus, opened);
        Ok(())
    }

    // Awaits the main thread: `LaunchBlocks::show` is its only caller, and its callers (the async invoke `show_launch_blocked`, the
    //   bus handler run on the connection's runtime) never run on the main thread or block it on a show.
    fn raise<'a>(&'a self, label: &'a str, focus: bool) -> PortFuture<'a, bool> {
        Box::pin(async move {
            let (done, raised) = tokio::sync::oneshot::channel();
            let app = self.app.clone();
            let label = label.to_owned();
            if let Err(e) = self.app.run_on_main_thread(move || {
                let _ = done.send(raise_on_main(&app, &label, focus));
            }) {
                tracing::warn!(error = %e, "block window: raise not posted to the main thread");
                return false;
            }
            // Dropped unrun = the event loop ended: nothing was raised.
            raised.await.unwrap_or(false)
        })
    }

    fn close(&self, label: &str) {
        if let Some(window) = self.app.get_webview_window(label) {
            if let Err(e) = window.destroy() {
                tracing::warn!(label, error = %e, "block window: destroy failed");
            }
        }
    }

    fn refresh(&self, label: &str, view: &BlockView) {
        if let Err(e) = self.app.emit_to(label, EVT_BLOCK_VIEW, view) {
            tracing::warn!(label, error = %e, "block window: {EVT_BLOCK_VIEW} emit failed");
        }
    }
}

/// [`BlockWindowHost::raise`] on the main thread — where `close_launch_blocked` (a sync command) and the `Destroyed` arm run, so
/// the window cannot go between the check and the raise.
fn raise_on_main(app: &AppHandle, label: &str, focus: bool) -> bool {
    let held = app
        .try_state::<Arc<LaunchBlocks>>()
        .is_some_and(|blocks| blocks.view_of(label).is_some());
    let Some(window) = app.get_webview_window(label).filter(|_| held) else {
        return false;
    };
    // Still waiting for its first paint: the first-paint gate shows it — a person's request turns an LLM's raise-only
    //   reveal into an activating one, so the person's focus survives.
    if crate::first_paint::is_held(app, label) {
        if focus {
            crate::first_paint::activate_on_reveal(app, label);
        }
        return true;
    }
    if focus {
        let _ = window.show();
        let _ = window.unminimize();
        if let Err(e) = window.set_focus() {
            tracing::debug!(label, error = %e, "block window: could not take focus");
        }
    } else {
        crate::first_paint::raise_without_activation(&window.as_ref().window());
    }
    true
}

/// The `Destroyed` arm's part (`lib.rs`): a gone block window leaves the ledger, so the next show of its agent opens anew, and
/// its output Channel is withdrawn (its page's daemon link registers one — `subscribe_output`; only the pop-outs' cleanup
/// withdraws theirs).
pub(crate) fn on_window_destroyed(app: &AppHandle, label: &str) {
    forget_block_window(
        label,
        app.try_state::<Arc<LaunchBlocks>>()
            .as_deref()
            .map(Arc::as_ref),
        app.try_state::<WindowChannelRegistry>().as_deref(),
    );
}

/// [`on_window_destroyed`] apart from Tauri; a state not managed (an extreme init failure) is skipped.
fn forget_block_window(
    label: &str,
    blocks: Option<&LaunchBlocks>,
    channels: Option<&WindowChannelRegistry>,
) {
    if !is_block_label(label) {
        return;
    }
    if let Some(blocks) = blocks {
        blocks.forget_window(label);
    }
    if let Some(channels) = channels {
        crate::output_channel::unregister_window(channels, label);
    }
}

// ── Webview invokes ────────────────────────────────────────────────────────────────────────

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

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use tauri::ipc::Channel;

    use super::*;

    fn registry_with(labels: &[&str]) -> WindowChannelRegistry {
        let registry: WindowChannelRegistry = Arc::new(Mutex::new(HashMap::new()));
        for label in labels {
            crate::output_channel::register_window(
                &registry,
                (*label).to_owned(),
                Channel::new(|_| Ok(())),
            );
        }
        registry
    }

    fn registered(registry: &WindowChannelRegistry) -> Vec<String> {
        let mut labels: Vec<String> = registry.lock().unwrap().keys().cloned().collect();
        labels.sort_unstable();
        labels
    }

    #[test]
    fn a_destroyed_block_window_withdraws_its_output_channel_and_only_its_own() {
        let registry = registry_with(&["launch-blocked-1", "launch-blocked-2", "main"]);
        forget_block_window("launch-blocked-1", None, Some(&registry));
        assert_eq!(registered(&registry), ["launch-blocked-2", "main"]);
    }

    #[test]
    fn another_window_destroyed_leaves_the_channels_to_its_own_cleanup() {
        let registry = registry_with(&["main", "slot-popup-3"]);
        for label in ["main", "slot-popup-3"] {
            forget_block_window(label, None, Some(&registry));
        }
        assert_eq!(registered(&registry), ["main", "slot-popup-3"]);
    }
}

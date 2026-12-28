//! The launch-block window itself (`crate::launch_block`) — built through the one runtime builder, owned by main, frameless — and where it is placed.
// ADR-0283 · ADR-0460

use std::sync::Arc;
use std::time::Instant;

use tauri::{AppHandle, Emitter, Manager};

use crate::launch_block::{
    is_block_label, BlockAnchor, BlockView, BlockWindowHost, LaunchBlocks, OpenBlockWindow,
    PortFuture, BLOCK_WINDOW_SIZE, BLOCK_WINDOW_URL, EVT_BLOCK_VIEW,
};
use crate::layout::MAIN_WINDOW_LABEL;
use crate::output_channel::WindowChannelRegistry;
use crate::state::landing::MonitorArea;

/// The window px between the anchoring row and the window.
const ANCHOR_GAP: f64 = 4.0;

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
        crate::pc::windows::ui_host::require_ui(&self.app)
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
        let monitors = crate::pc::windows::placement::monitors(&self.app);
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
        let title = crate::pc::ui_text::launch_blocked_title(
            crate::ui_language::current(&self.app),
            &request.agent_name,
        );
        let window = crate::pc::windows::popout::build_runtime_webview(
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
            if let Err(failed) = crate::pc::windows::placement::move_steps(
                &window.as_ref().window(),
                Some((x, y)),
                None,
            ) {
                tracing::warn!(
                    label = request.label,
                    error = failed.error,
                    "block window: exact place not applied; left where the builder put it"
                );
            }
        }
        // Shown at its page's first paint: activated for a person, raised without activation for an LLM (ADR-0302 decision 5).
        crate::pc::windows::first_paint::hold_built(&window, request.focus, opened);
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
    if crate::pc::windows::first_paint::is_held(app, label) {
        if focus {
            crate::pc::windows::first_paint::activate_on_reveal(app, label);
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
        crate::pc::windows::first_paint::raise_without_activation(&window.as_ref().window());
    }
    true
}

/// The `Destroyed` arm's part (`pc::run`): a gone block window leaves the ledger, so the next show of its agent opens anew, and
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

// ── Placement ──────────────────────────────────────────────────────────────────────────────

/// A window's client area in physical px and its scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientFrame {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f64,
}

fn usable(m: &MonitorArea) -> bool {
    m.scale.is_finite() && m.scale > 0.0 && m.w > 0 && m.h > 0
}

fn holds(m: &MonitorArea, (x, y): (f64, f64)) -> bool {
    x >= f64::from(m.x)
        && x < f64::from(m.x) + f64::from(m.w)
        && y >= f64::from(m.y)
        && y < f64::from(m.y) + f64::from(m.h)
}

/// The usable monitor holding `point`, else the one nearest to it.
fn nearest(monitors: &[MonitorArea], point: (f64, f64)) -> Option<MonitorArea> {
    let distance = |m: &MonitorArea| {
        let dx = (f64::from(m.x) - point.0)
            .max(point.0 - (f64::from(m.x) + f64::from(m.w)))
            .max(0.0);
        let dy = (f64::from(m.y) - point.1)
            .max(point.1 - (f64::from(m.y) + f64::from(m.h)))
            .max(0.0);
        dx * dx + dy * dy
    };
    let usable = monitors.iter().filter(|m| usable(m));
    usable
        .clone()
        .find(|m| holds(m, point))
        .or_else(|| usable.min_by(|a, b| distance(a).total_cmp(&distance(b))))
        .copied()
}

/// The physical top-left of a block window of logical `size`, always inside a monitor (`None` = no usable monitor known — the
/// builder's own place stands).
/// - With a usable `frame` and an `anchor`: on the monitor of the row's own rectangle (nearest if none holds it), right of the
///   row, or left of it when that monitor has no room on the right; top aligned with the row.
/// - With a usable `frame` and no anchor: centred on the frame.
/// - With no usable frame — none given, a minimized window (its client area reads about (-32000, -32000) and 0×0) or one no
///   monitor holds: centred on `primary` (else the first usable monitor), and the anchor is dropped with its frame.
/// The anchor unfolds with the frame's scale; the window is sized with its monitor's scale, so a row on a monitor with another
/// DPI than the frame's is still met. Last, the window is clamped into its monitor — a huge but finite anchor lands at an edge.
pub fn place_block_window(
    anchor: Option<BlockAnchor>,
    frame: Option<ClientFrame>,
    monitors: &[MonitorArea],
    primary: Option<MonitorArea>,
    size: (f64, f64),
) -> Option<(i32, i32)> {
    let frame = frame.filter(|f| {
        let centre = (
            f64::from(f.x) + f64::from(f.w) / 2.0,
            f64::from(f.y) + f64::from(f.h) / 2.0,
        );
        f.w > 0
            && f.h > 0
            && f.scale.is_finite()
            && f.scale > 0.0
            && monitors.iter().any(|m| usable(m) && holds(m, centre))
    });
    let (monitor, at) = match frame {
        Some(f) => {
            let s = f.scale;
            match anchor {
                Some(a) => {
                    let left = f64::from(f.x) + a.x * s;
                    let right = f64::from(f.x) + (a.x + a.w) * s;
                    let top = f64::from(f.y) + a.y * s;
                    let m = nearest(monitors, ((left + right) / 2.0, top + a.h * s / 2.0))?;
                    let pw = size.0 * m.scale;
                    let gap = ANCHOR_GAP * s;
                    let x = if right + gap + pw <= f64::from(m.x) + f64::from(m.w) {
                        right + gap
                    } else {
                        left - gap - pw
                    };
                    (m, (x, top))
                }
                None => {
                    let centre = (
                        f64::from(f.x) + f64::from(f.w) / 2.0,
                        f64::from(f.y) + f64::from(f.h) / 2.0,
                    );
                    let m = nearest(monitors, centre)?;
                    let at = (
                        centre.0 - size.0 * m.scale / 2.0,
                        centre.1 - size.1 * m.scale / 2.0,
                    );
                    (m, at)
                }
            }
        }
        None => {
            let m = primary
                .filter(usable)
                .or_else(|| monitors.iter().find(|m| usable(m)).copied())?;
            let at = (
                f64::from(m.x) + (f64::from(m.w) - size.0 * m.scale) / 2.0,
                f64::from(m.y) + (f64::from(m.h) - size.1 * m.scale) / 2.0,
            );
            (m, at)
        }
    };
    let (pw, ph) = (size.0 * monitor.scale, size.1 * monitor.scale);
    let (left, top) = (f64::from(monitor.x), f64::from(monitor.y));
    let x = at.0.min(left + f64::from(monitor.w) - pw).max(left);
    let y = at.1.min(top + f64::from(monitor.h) - ph).max(top);
    Some((x.round() as i32, y.round() as i32))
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

    // ── Placement ──

    fn monitor(x: i32, y: i32, w: u32, h: u32, scale: f64) -> MonitorArea {
        MonitorArea { x, y, w, h, scale }
    }

    const FRAME: ClientFrame = ClientFrame {
        x: 100,
        y: 50,
        w: 1200,
        h: 800,
        scale: 1.0,
    };
    const SIZE: (f64, f64) = BLOCK_WINDOW_SIZE;

    fn screen() -> MonitorArea {
        monitor(0, 0, 1920, 1080, 1.0)
    }

    fn row_at(x: f64, y: f64, w: f64) -> BlockAnchor {
        BlockAnchor { x, y, w, h: 24.0 }
    }

    #[test]
    fn an_anchored_window_sits_right_of_the_row_top_aligned() {
        let at = place_block_window(
            Some(row_at(0.0, 200.0, 250.0)),
            Some(FRAME),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((100 + 250 + 4, 50 + 200)));
    }

    #[test]
    fn an_anchored_window_with_no_room_on_the_right_goes_left_of_the_row() {
        let frame = ClientFrame {
            x: 1000,
            w: 800,
            ..FRAME
        };
        let at = place_block_window(
            Some(row_at(500.0, 0.0, 200.0)),
            Some(frame),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((1000 + 500 - 4 - 420, 50)));
    }

    // A row ending at the monitor's right edge: the monitor is the row's own, so the window flips left and stays on screen.
    #[test]
    fn a_row_ending_at_the_monitors_right_edge_flips_the_window_left_on_that_monitor() {
        let frame = ClientFrame {
            x: 0,
            y: 0,
            w: 1920,
            h: 1040,
            scale: 1.0,
        };
        let at = place_block_window(
            Some(row_at(1700.0, 300.0, 218.0)),
            Some(frame),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((1700 - 4 - 420, 300)));
    }

    #[test]
    fn without_an_anchor_the_window_is_centred_on_the_frame() {
        let at = place_block_window(None, Some(FRAME), &[screen()], None, SIZE);
        assert_eq!(at, Some((100 + 600 - 210, 50 + 400 - 260)));
    }

    // DPI: the anchor is unfolded with the frame's scale, the window is sized with the scale of the monitor it lands on.
    #[test]
    fn the_anchor_uses_the_frames_scale_and_the_size_the_landing_monitors() {
        let frame = ClientFrame {
            scale: 1.5,
            ..FRAME
        };
        let monitors = [
            monitor(0, 0, 1920, 1080, 1.5),
            monitor(1920, 0, 1920, 1080, 1.0),
        ];
        let at = place_block_window(
            Some(row_at(0.0, 100.0, 200.0)),
            Some(frame),
            &monitors,
            None,
            SIZE,
        );
        assert_eq!(at, Some((100 + 306, 50 + 150)));

        let frame = ClientFrame {
            scale: 2.0,
            ..FRAME
        };
        let (_, y) = place_block_window(
            Some(row_at(0.0, 950.0, 200.0)),
            Some(frame),
            &[monitor(0, 0, 3840, 2160, 2.0)],
            None,
            SIZE,
        )
        .unwrap();
        assert_eq!(y, 2160 - 1040);
    }

    // A minimized main reads about (-32000, -32000) and 0×0: treated as no frame — centred on the primary monitor, on screen.
    #[test]
    fn a_minimized_or_unheld_frame_centres_the_window_on_the_primary_monitor() {
        let primary = monitor(1920, 0, 2560, 1440, 1.0);
        let monitors = [screen(), primary];
        let centred = Some((1920 + (2560 - 420) / 2, (1440 - 520) / 2));
        let minimized = ClientFrame {
            x: -32000,
            y: -32000,
            w: 0,
            h: 0,
            scale: 1.0,
        };
        let anchor = Some(row_at(10.0, 10.0, 100.0));
        assert_eq!(
            place_block_window(anchor, Some(minimized), &monitors, Some(primary), SIZE),
            centred
        );
        let unheld = ClientFrame {
            x: -32000,
            y: -32000,
            ..FRAME
        };
        assert_eq!(
            place_block_window(None, Some(unheld), &monitors, Some(primary), SIZE),
            centred
        );
        assert_eq!(
            place_block_window(None, None, &monitors, Some(primary), SIZE),
            centred
        );
        // No primary known: the first usable monitor.
        assert_eq!(
            place_block_window(None, None, &monitors, None, SIZE),
            Some(((1920 - 420) / 2, (1080 - 520) / 2))
        );
        assert_eq!(place_block_window(None, None, &[], None, SIZE), None);
    }

    #[test]
    fn a_huge_but_finite_anchor_is_clamped_into_the_nearest_monitor() {
        let at = place_block_window(
            Some(row_at(1.0e7, 1.0e7, 10.0)),
            Some(FRAME),
            &[screen()],
            None,
            SIZE,
        );
        assert_eq!(at, Some((1920 - 420, 1080 - 520)));
        let frame = ClientFrame {
            x: 0,
            y: 10,
            w: 100,
            h: 100,
            scale: 1.0,
        };
        assert_eq!(
            place_block_window(
                None,
                Some(frame),
                &[monitor(0, 0, 1000, 1000, 1.0)],
                None,
                SIZE
            ),
            Some((0, 0))
        );
    }
}

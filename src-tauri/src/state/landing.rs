//! Where a saved window placement lands — pure computation over a placement and the monitors, no window and no Tauri. Reading and applying a window's placement = `pc::windows::placement`.
//! - Position = physical outer position (`outer_position` as is), size = logical inner size divided by the window's scale factor. A logical position is ambiguous when monitors of different scale factors are mixed (150% right of 100%: the logical x 1280..1920 band points at two monitors), so the window would restore on the other monitor — do not turn the position back into logical. Writing the position physical equals tauri-plugin-window-state (which writes the size physical too); a logical size keeps the visible size across scale changes and goes straight into the popout builder's (logical) size argument.
//! - The monitor a window actually sits on is decided by its physical position — the one [`locate`] picks is used only to decide whether to discard and for the popout builder's first placement.

use crate::layout::{WindowBounds, WindowPlace};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorArea {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
}

/// The monitor the saved placement goes to. For each monitor take the physical rectangle for "the window on that monitor" (saved position as is · logical size × that monitor's scale factor) and pick the one it overlaps most (the first enumerated if equal). `None` = overlaps no monitor (zero-area contact included) — that placement is discarded and the window opens at the default placement (§6-5 ⑧ ⑨ · user decision F8). A monitor whose scale factor is not a finite positive number is treated as absent.
pub fn locate(bounds: WindowBounds, monitors: &[MonitorArea]) -> Option<Landing> {
    let (left, top) = (bounds.x(), bounds.y());
    let mut best: Option<(f64, f64)> = None;
    for m in monitors {
        if !(m.scale.is_finite() && m.scale > 0.0) {
            continue;
        }
        let (mx, my) = (f64::from(m.x), f64::from(m.y));
        let (mr, mb) = (mx + f64::from(m.w), my + f64::from(m.h));
        let w = (left + bounds.w() * m.scale).min(mr) - left.max(mx);
        let h = (top + bounds.h() * m.scale).min(mb) - top.max(my);
        if w > 0.0 && h > 0.0 {
            let area = w * h;
            if best.is_none_or(|(widest, _)| area > widest) {
                best = Some((area, m.scale));
            }
        }
    }
    best.map(|(_, scale)| Landing {
        x: to_px(left),
        y: to_px(top),
        scale,
    })
}

fn to_px(v: f64) -> i32 {
    v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// Getter values (physical outer position · physical inner size · the window's scale factor) → a placement to record — the position as is, the size divided by the scale factor (module header). `None` if the scale factor is not a finite positive number or [`WindowBounds::new`] rejects it (size 0 — minimized, etc.).
pub fn saved_bounds(x: i32, y: i32, w: u32, h: u32, scale: f64) -> Option<WindowBounds> {
    if !(scale.is_finite() && scale > 0.0) {
        return None;
    }
    WindowBounds::new(
        f64::from(x),
        f64::from(y),
        f64::from(w) / scale,
        f64::from(h) / scale,
    )
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Fallback {
    DefaultPlace,
    StayPut,
}

pub(crate) fn land(
    label: &str,
    bounds: WindowBounds,
    monitors: &[MonitorArea],
    fallback: Fallback,
) -> Option<Landing> {
    let at = locate(bounds, monitors);
    if at.is_none() {
        match fallback {
            Fallback::DefaultPlace => tracing::info!(
                module = "state",
                label,
                "the saved window position overlaps no monitor and was discarded — opening at the default position"
            ),
            Fallback::StayPut => tracing::info!(
                module = "state",
                label,
                "the saved window position overlaps no monitor and was discarded — the window stays at its current position"
            ),
        }
    }
    at
}

/// Only a logical size with two finite positive numbers — otherwise `None` (the caller's default size · no size step).
pub(crate) fn usable_size(size: Option<(f64, f64)>) -> Option<(f64, f64)> {
    size.filter(|&(w, h)| WindowBounds::new(0.0, 0.0, w, h).is_some())
}

/// Test the placement docking picked against the monitors — if the rectangle of `at.pos` plus the size (`at.size`, `default_size` if unusable) overlaps a monitor, that normal placement and landing ([`locate`]). `None` with no position or no overlap; for one overlapping nothing [`land`] leaves the `fallback` wording.
pub(crate) fn resolve_place(
    label: &str,
    at: &WindowPlace,
    default_size: (f64, f64),
    monitors: &[MonitorArea],
    fallback: Fallback,
) -> Option<(WindowBounds, Landing)> {
    let (x, y) = at.pos?;
    let (w, h) = usable_size(at.size).unwrap_or(default_size);
    let bounds = WindowBounds::new(f64::from(x), f64::from(y), w, h)?;
    land(label, bounds, monitors, fallback).map(|landing| (bounds, landing))
}

/// Widen and pull in (TRD S26-window-chrome §7-7 · D14) — when the window is opened and when its minimum width grows (`pc::chrome::book`): if the normal placement `bounds` is narrower than the minimum width `min_w` the web reported (logical inner px), widen it to that width; if the widened window's visible right edge goes past the right of the work area `work` (the work area of the monitor the window sits on — physical px · `scale` = that window's scale factor), pull it into the work area; if the work area is narrower than the window, put the visible left edge at its left end (R20). `frame` = outer width − inner width (physical px — a window with the OS frame removed keeps an invisible resize border). Visible edge = inward from the outer edge by one side of that border (`frame` / 2 — tao 0.35.3 puts the same thickness on left and right · `calculate_insets_for_dpi`), so with outer edges aligned the visible window sits that far (about 8 px at 100 %) from the work-area edge.
/// With nothing to widen it returns as is — even a placement straddling off-screen is not moved (not widen-and-pull's job). Height · vertical position are left alone. A scale factor that is not a finite positive number only widens, no pull.
// ADR-0303
pub(crate) fn fit_min_width(
    bounds: WindowBounds,
    min_w: f64,
    work: MonitorArea,
    frame: f64,
) -> WindowBounds {
    // A `min_w` that is NaN is filtered out here too.
    if !(bounds.w() < min_w) {
        return bounds;
    }
    let x = if work.scale.is_finite() && work.scale > 0.0 {
        let side = frame.max(0.0) / 2.0;
        let left = f64::from(work.x);
        let right = left + f64::from(work.w);
        // The range of outer x — visible right (x + side + inner width) ≤ work-area right · visible left (x + side) ≥ work-area left. Fit the right first and the left wins — if both cannot be met (narrow work area), the visible left end.
        let max_x = (right - side - min_w * work.scale).floor();
        let min_x = (left - side).ceil();
        bounds.x().min(max_x).max(min_x)
    } else {
        bounds.x()
    };
    WindowBounds::new(x, bounds.y(), min_w, bounds.h()).unwrap_or(bounds)
}

#[cfg(test)]
pub(crate) mod tests {
    use tauri::LogicalSize;

    use super::*;

    fn monitor(x: i32, y: i32, w: u32, h: u32, scale: f64) -> MonitorArea {
        MonitorArea { x, y, w, h, scale }
    }

    pub(crate) fn rect(x: f64, y: f64, w: f64, h: f64) -> WindowBounds {
        WindowBounds::new(x, y, w, h).unwrap()
    }

    pub(crate) fn landing(x: i32, y: i32, scale: f64) -> Option<Landing> {
        Some(Landing { x, y, scale })
    }

    pub(crate) const PRIMARY: MonitorArea = MonitorArea {
        x: 0,
        y: 0,
        w: 1920,
        h: 1080,
        scale: 1.0,
    };

    /// A 150% monitor to the right of PRIMARY — in logical x it starts at 1280, so it overlaps PRIMARY's [1280, 1920).
    pub(crate) const RIGHT: MonitorArea = MonitorArea {
        x: 1920,
        y: 0,
        w: 2560,
        h: 1440,
        scale: 1.5,
    };

    // ── Picking a monitor ──

    #[test]
    fn a_rect_on_a_monitor_keeps_its_physical_position() {
        assert_eq!(
            locate(rect(80.0, 60.0, 1280.0, 800.0), &[PRIMARY]),
            landing(80, 60, 1.0)
        );
        // Overlapping even in part counts as overlapping.
        assert_eq!(
            locate(rect(-1000.0, 100.0, 1280.0, 800.0), &[PRIMARY]),
            landing(-1000, 100, 1.0)
        );
    }

    #[test]
    fn a_rect_off_every_monitor_is_discarded() {
        let both = [PRIMARY, RIGHT];
        assert_eq!(locate(rect(-3000.0, 100.0, 800.0, 600.0), &both), None);
        assert_eq!(
            locate(rect(100.0, 1500.0, 800.0, 600.0), &both),
            None,
            "below"
        );
        // If only the edges touch, the area is 0 — it does not overlap.
        assert_eq!(locate(rect(4480.0, 0.0, 800.0, 600.0), &both), None);
        assert_eq!(locate(rect(-800.0, 0.0, 800.0, 600.0), &both), None);
        assert_eq!(
            locate(rect(0.0, 0.0, 800.0, 600.0), &[]),
            None,
            "no monitors"
        );
    }

    #[test]
    fn the_rect_on_each_monitor_is_its_logical_size_times_that_monitors_scale() {
        // At the logical size as is it is 1800..1900 and does not reach RIGHT; scaled up with RIGHT's scale factor it is 1800..1950 and overlaps.
        assert_eq!(
            locate(rect(1800.0, 100.0, 100.0, 300.0), &[RIGHT]),
            landing(1800, 100, 1.5)
        );
        // Area is measured with the scaled-up rectangle too — PRIMARY = 220 × 300 · RIGHT = 380 × 450 (unscaled it would be 180 × 300 and PRIMARY
        //   wins). The position is the saved physical position either way.
        assert_eq!(
            locate(rect(1700.0, 100.0, 400.0, 300.0), &[PRIMARY, RIGHT]),
            landing(1700, 100, 1.5)
        );
    }

    #[test]
    fn monitors_with_an_unusable_scale_are_ignored() {
        let rect = rect(80.0, 60.0, 400.0, 300.0);
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert_eq!(locate(rect, &[monitor(0, 0, 1920, 1080, scale)]), None);
        }
    }

    #[test]
    fn negative_coordinates_and_fractional_positions() {
        let left = monitor(-2560, 0, 2560, 1440, 1.5);
        let above = monitor(0, -1440, 2560, 1440, 1.25);
        let all = [PRIMARY, left, above];
        assert_eq!(
            locate(rect(-2000.0, 200.0, 800.0, 600.0), &all),
            landing(-2000, 200, 1.5)
        );
        assert_eq!(
            locate(rect(100.0, -1000.0, 800.0, 600.0), &all),
            landing(100, -1000, 1.25)
        );
        // A fractional position in a hand-edited file is rounded (halves go to the side away from 0).
        assert_eq!(
            locate(rect(10.6, -10.5, 800.0, 600.0), &[PRIMARY]),
            landing(11, -11, 1.0)
        );
    }

    // ── Getter values → placement to record ──

    #[test]
    fn the_position_stays_physical_and_the_size_is_divided_by_the_window_scale() {
        assert_eq!(
            saved_bounds(3000, 150, 1200, 900, 1.5),
            Some(rect(3000.0, 150.0, 800.0, 600.0))
        );
        assert_eq!(
            saved_bounds(-7, 0, 1001, 800, 1.25),
            Some(rect(-7.0, 0.0, 800.8, 640.0))
        );
    }

    #[test]
    fn a_zero_size_or_an_unusable_scale_gives_no_bounds() {
        assert_eq!(saved_bounds(-32000, -32000, 0, 0, 1.0), None, "minimized");
        for scale in [0.0, -2.0, f64::NAN] {
            assert_eq!(saved_bounds(0, 0, 100, 100, scale), None);
        }
    }

    // ── The recorded placement comes back to the same monitor ──

    #[test]
    fn a_window_entirely_on_either_monitor_lands_back_on_that_monitor() {
        // (physical outer position · physical inner size · that monitor) — the second and fourth would have fallen in the [1280, 1920) band if they were logical positions, pointing at both
        //   monitors.
        let cases = [
            (1000, 100, 800, 600, PRIMARY),
            (1300, 100, 400, 400, PRIMARY),
            (3000, 300, 1200, 900, RIGHT),
            (2100, 300, 1200, 900, RIGHT),
            (1920, 0, 600, 450, RIGHT),
        ];
        for (x, y, w, h, on) in cases {
            let saved = saved_bounds(x, y, w, h, on.scale).unwrap();
            for order in [[PRIMARY, RIGHT], [RIGHT, PRIMARY]] {
                assert_eq!(
                    locate(saved, &order),
                    landing(x, y, on.scale),
                    "({x}, {y}) {w}x{h} · {order:?}"
                );
            }
            let size = LogicalSize::new(saved.w(), saved.h()).to_physical::<u32>(on.scale);
            assert_eq!(
                (size.width, size.height),
                (w, h),
                "the size also comes back in the same physical px"
            );
        }
    }

    // ── Widen and pull in (TRD S26-window-chrome §7-7 · D14) ──

    /// Work area = PRIMARY minus the 48 px taskbar below. Outer frame = invisible borders of 8 px on each of left and right.
    const WORK: MonitorArea = MonitorArea {
        x: 0,
        y: 0,
        w: 1920,
        h: 1032,
        scale: 1.0,
    };
    const FRAME: f64 = 16.0;

    #[test]
    fn a_narrow_saved_width_is_widened_to_the_min_in_place() {
        assert_eq!(
            fit_min_width(rect(300.0, 200.0, 200.0, 500.0), 286.0, WORK, FRAME),
            rect(300.0, 200.0, 286.0, 500.0),
            "if the widened window is inside the work area, the position is unchanged"
        );
    }

    #[test]
    fn a_wide_enough_window_is_left_alone_even_off_the_work_area() {
        let off = rect(1800.0, 200.0, 600.0, 500.0);
        assert_eq!(fit_min_width(off, 286.0, WORK, FRAME), off);
        let exact = rect(1700.0, 200.0, 286.0, 500.0);
        assert_eq!(fit_min_width(exact, 286.0, WORK, FRAME), exact);
    }

    #[test]
    fn a_widened_window_past_the_work_area_right_edge_is_pulled_back_in() {
        // So that the visible right end = outer x + 8 + 286 = 1920, outer x = 1626 (the invisible right border of 8 px is outside the work area).
        assert_eq!(
            fit_min_width(rect(1800.0, 200.0, 120.0, 500.0), 286.0, WORK, FRAME),
            rect(1626.0, 200.0, 286.0, 500.0)
        );
    }

    #[test]
    fn the_pull_uses_the_window_scale_for_the_visible_width() {
        // 150 % — visible width = 286 × 1.5 = 429 · one-side border = 24 / 2 = 12 → fitting the visible right end 1920 + 2560 = 4480, outer x = 4480 − 12 − 429 = 4039.
        let work = monitor(1920, 0, 2560, 1392, 1.5);
        assert_eq!(
            fit_min_width(rect(4400.0, 100.0, 200.0, 400.0), 286.0, work, 24.0),
            rect(4039.0, 100.0, 286.0, 400.0)
        );
    }

    #[test]
    fn a_work_area_narrower_than_the_min_aligns_the_visible_left_edge() {
        let tiny = monitor(-640, 0, 280, 480, 1.0);
        assert_eq!(
            fit_min_width(rect(-500.0, 40.0, 120.0, 300.0), 286.0, tiny, FRAME),
            rect(-648.0, 40.0, 286.0, 300.0),
            "visible width 286 > work area 280 — the visible left edge (outer x + 8) = the work area's left edge"
        );
    }

    #[test]
    fn a_window_left_of_the_work_area_is_pulled_to_the_visible_left_edge() {
        assert_eq!(
            fit_min_width(rect(-300.0, 200.0, 120.0, 500.0), 286.0, WORK, FRAME),
            rect(-8.0, 200.0, 286.0, 500.0),
            "when widening, a position off to the left is also pulled so the visible left edge = the work area's left edge"
        );
    }

    #[test]
    fn an_odd_frame_keeps_the_visible_edges_inside_the_work_area() {
        // One-side border = 8.5 — the right range rounds down and the left range rounds up, so half a px does not go outside the work area.
        assert_eq!(
            fit_min_width(rect(1800.0, 200.0, 120.0, 500.0), 286.0, WORK, 17.0),
            rect(1625.0, 200.0, 286.0, 500.0)
        );
        let tiny = monitor(-640, 0, 280, 480, 1.0);
        assert_eq!(
            fit_min_width(rect(-500.0, 40.0, 120.0, 300.0), 286.0, tiny, 17.0),
            rect(-648.0, 40.0, 286.0, 300.0)
        );
    }

    #[test]
    fn an_unusable_scale_widens_without_pulling() {
        let broken = monitor(0, 0, 1920, 1032, f64::NAN);
        assert_eq!(
            fit_min_width(rect(1800.0, 200.0, 120.0, 500.0), 286.0, broken, FRAME),
            rect(1800.0, 200.0, 286.0, 500.0)
        );
    }

    #[test]
    fn only_finite_positive_sizes_are_usable() {
        assert_eq!(usable_size(Some((300.0, 200.0))), Some((300.0, 200.0)));
        for bad in [
            (0.0, 200.0),
            (300.0, -1.0),
            (f64::NAN, 200.0),
            (300.0, f64::INFINITY),
        ] {
            assert_eq!(usable_size(Some(bad)), None, "{bad:?}");
        }
        assert_eq!(usable_size(None), None);
    }

    #[test]
    fn a_dock_place_on_a_monitor_lands_with_its_size_or_the_default() {
        let at = WindowPlace {
            pos: Some((1700, 100)),
            size: Some((400.0, 300.0)),
        };
        assert_eq!(
            resolve_place(
                "slot-popup-1",
                &at,
                (720.0, 500.0),
                &[PRIMARY, RIGHT],
                Fallback::DefaultPlace
            ),
            Some((
                rect(1700.0, 100.0, 400.0, 300.0),
                Landing {
                    x: 1700,
                    y: 100,
                    scale: 1.5
                }
            ))
        );
        for size in [None, Some((0.0, 300.0))] {
            let at = WindowPlace {
                pos: Some((80, 60)),
                size,
            };
            assert_eq!(
                resolve_place(
                    "slot-popup-1",
                    &at,
                    (720.0, 500.0),
                    &[PRIMARY],
                    Fallback::DefaultPlace
                ),
                Some((
                    rect(80.0, 60.0, 720.0, 500.0),
                    Landing {
                        x: 80,
                        y: 60,
                        scale: 1.0
                    }
                )),
                "{size:?} — default size"
            );
        }
    }

    // A move that chose no size measures overlap with the size the window will carry (`kept_size` of `move_window`) — the popout default size would decide a smaller window overlaps and place it off-screen.
    #[test]
    fn a_small_window_left_of_the_monitor_does_not_land_though_the_default_size_would() {
        let at = WindowPlace {
            pos: Some((-650, 100)),
            size: None,
        };
        let land_with =
            |size| resolve_place("slot-popup-1", &at, size, &[PRIMARY], Fallback::StayPut);
        assert_eq!(
            land_with((300.0, 200.0)),
            None,
            "measured by the window size it is off screen"
        );
        assert!(
            land_with((720.0, 500.0)).is_some(),
            "premise: measured by the default size it overlaps"
        );
    }

    #[test]
    fn a_dock_place_off_every_monitor_or_without_a_position_does_not_land() {
        let off = WindowPlace {
            pos: Some((-3000, 100)),
            size: Some((400.0, 300.0)),
        };
        let unplaced = WindowPlace {
            pos: None,
            size: Some((400.0, 300.0)),
        };
        for at in [off, unplaced] {
            for fallback in [Fallback::DefaultPlace, Fallback::StayPut] {
                assert_eq!(
                    resolve_place(
                        "slot-popup-1",
                        &at,
                        (720.0, 500.0),
                        &[PRIMARY, RIGHT],
                        fallback
                    ),
                    None,
                    "{at:?}"
                );
            }
        }
    }
}

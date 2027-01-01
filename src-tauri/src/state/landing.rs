//! Where a saved window placement lands — pure computation over a placement and the monitors, no window and no Tauri. Reading and applying a window's placement = `pc::windows::placement`.
//! - Position = physical outer position (`outer_position` as is), size = logical inner size divided by the window's scale factor. A logical position is ambiguous when monitors of different scale factors are mixed (150% right of 100%: the logical x 1280..1920 band points at two monitors), so the window would restore on the other monitor — do not turn the position back into logical. Writing the position physical equals tauri-plugin-window-state (which writes the size physical too); a logical size keeps the visible size across scale changes and goes straight into the popout builder's (logical) size argument.
//! - The monitor a window actually sits on is decided by its physical position — the one [`locate`] picks is used only to decide whether to discard and for the popout builder's first placement.

use crate::layout::manager::WindowLabel;
use crate::layout::settings_window::SETTINGS_WINDOW_MIN;
use crate::layout::{ViewManager, WindowBounds, WindowPlace, MAIN_WINDOW_LABEL};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorArea {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub scale: f64,
}

impl MonitorArea {
    pub(crate) fn usable(self) -> bool {
        self.scale.is_finite() && self.scale > 0.0
    }

    pub(crate) fn rect(self) -> PhysicalRect {
        PhysicalRect {
            x: f64::from(self.x),
            y: f64::from(self.y),
            w: f64::from(self.w),
            h: f64::from(self.h),
        }
    }
}

/// One monitor: all of it, and the part the taskbar leaves free.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub monitor: MonitorArea,
    pub work: MonitorArea,
}

/// What placing a settings window or a light window (`crate::light_window`) needs to know of the screens — read outside every lock.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Desk {
    pub displays: Vec<Display>,
    /// Index of the primary one in `displays`.
    pub primary: usize,
    /// Outer − inner width and height of our windows, logical px: the invisible resize border (0 = not known). Half the width is one side's, and the same is at the bottom; the rest of the height is at the top.
    pub frame: (f64, f64),
}

impl Desk {
    /// Monitors whose work area is not known: the whole monitor counts.
    pub fn of_monitors(monitors: Vec<MonitorArea>) -> Self {
        Desk {
            displays: monitors
                .into_iter()
                .map(|monitor| Display {
                    monitor,
                    work: monitor,
                })
                .collect(),
            primary: 0,
            frame: (0.0, 0.0),
        }
    }

    pub fn monitors(&self) -> Vec<MonitorArea> {
        self.displays.iter().map(|d| d.monitor).collect()
    }

    /// The primary display, else the first usable one.
    pub(crate) fn primary(&self) -> Option<Display> {
        let usable = |d: &&Display| d.work.usable();
        self.displays
            .get(self.primary)
            .filter(usable)
            .or_else(|| self.displays.iter().find(usable))
            .copied()
    }

    /// The display a rectangle lies on most ([`most_on`]).
    pub(crate) fn under(
        &self,
        x: f64,
        y: f64,
        size: impl Fn(f64) -> (f64, f64),
    ) -> Option<Display> {
        most_on((x, y), size, self.displays.iter().map(|d| d.monitor))
            .and_then(|(i, _)| self.displays.get(i))
            .copied()
    }

    fn frame_at(&self, scale: f64) -> (f64, f64) {
        (self.frame.0 * scale, self.frame.1 * scale)
    }
}

/// Physical screen px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PhysicalRect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) w: f64,
    pub(crate) h: f64,
}

/// The share of the free height that stands above a window centred over another (ui-conventions C61).
const ABOVE_MIDDLE: f64 = 0.45;

/// The top left of a window of physical size `w` × `h` over the middle of `over`; it can lie off the work area.
pub(crate) fn over_middle(over: PhysicalRect, (w, h): (f64, f64)) -> (f64, f64) {
    (
        over.x + (over.w - w) / 2.0,
        over.y + (over.h - h) * ABOVE_MIDDLE,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub x: i32,
    pub y: i32,
    pub scale: f64,
}

/// The monitor the saved placement goes to. For each monitor take the physical rectangle for "the window on that monitor" (saved position as is · logical size × that monitor's scale factor) and pick the one it overlaps most (the first enumerated if equal). `None` = overlaps no monitor (zero-area contact included) — that placement is discarded and the window opens at the default placement (§6-5 ⑧ ⑨ · user decision F8). A monitor whose scale factor is not a finite positive number is treated as absent.
pub fn locate(bounds: WindowBounds, monitors: &[MonitorArea]) -> Option<Landing> {
    most_on(
        (bounds.x(), bounds.y()),
        |scale| (bounds.w() * scale, bounds.h() * scale),
        monitors.iter().copied(),
    )
    .map(|(_, monitor)| Landing {
        x: to_px(bounds.x()),
        y: to_px(bounds.y()),
        scale: monitor.scale,
    })
}

/// The monitor (and its index) a rectangle overlaps most, the first one if equal; `None` = none, touching edges included. `size` = the rectangle's physical size on a monitor of that scale. A monitor with an unusable scale is left out.
fn most_on(
    (left, top): (f64, f64),
    size: impl Fn(f64) -> (f64, f64),
    monitors: impl Iterator<Item = MonitorArea>,
) -> Option<(usize, MonitorArea)> {
    let mut best: Option<(f64, usize, MonitorArea)> = None;
    for (index, m) in monitors.enumerate().filter(|(_, m)| m.usable()) {
        let on = m.rect();
        let (width, height) = size(m.scale);
        let w = (left + width).min(on.x + on.w) - left.max(on.x);
        let h = (top + height).min(on.y + on.h) - top.max(on.y);
        if w > 0.0 && h > 0.0 {
            let area = w * h;
            if best.is_none_or(|(widest, ..)| area > widest) {
                best = Some((area, index, m));
            }
        }
    }
    best.map(|(_, index, monitor)| (index, monitor))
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
    let x = if work.usable() {
        pull_x(bounds.x(), min_w, work, frame.max(0.0) / 2.0)
    } else {
        bounds.x()
    };
    WindowBounds::new(x, bounds.y(), min_w, bounds.h()).unwrap_or(bounds)
}

// Outer x with the window (logical inner width `w`, one side's border `side`) inside the work area: visible right (x + side + inner width) ≤ work-area right · visible left (x + side) ≥ work-area left. Fit the right first and the left wins — if both cannot be met (narrow work area), the visible left end.
fn pull_x(x: f64, w: f64, work: MonitorArea, side: f64) -> f64 {
    let area = work.rect();
    let max_x = (area.x + area.w - side - w * work.scale).floor();
    let min_x = (area.x - side).ceil();
    x.min(max_x).max(min_x)
}

// ── The settings window (rules: ADR-0587) ──
//
// `work` = the work area it goes to, with that monitor's scale; `frame` = [`Desk::frame`] in physical px there.

// The borders of one side and of the top, from [`Desk::frame`]'s sums.
fn borders((frame_w, frame_h): (f64, f64)) -> (f64, f64) {
    let side = frame_w.max(0.0) / 2.0;
    (side, (frame_h - side).max(0.0))
}

// The largest logical inner size that is whole in the work area.
fn room(work: MonitorArea, frame: (f64, f64)) -> (f64, f64) {
    let (_, top) = borders(frame);
    let area = work.rect();
    (
        area.w.floor() / work.scale,
        (area.h - top).floor() / work.scale,
    )
}

/// Cut to the work area and pulled into it, by the visible edges.
fn whole_in(bounds: WindowBounds, work: MonitorArea, frame: (f64, f64)) -> WindowBounds {
    if !work.usable() {
        return bounds;
    }
    let (side, top) = borders(frame);
    let (max_w, max_h) = room(work, frame);
    let (w, h) = (bounds.w().min(max_w), bounds.h().min(max_h));
    let area = work.rect();
    let max_y = (area.y + area.h - top - h * work.scale).floor();
    WindowBounds::new(
        pull_x(bounds.x(), w, work, side),
        bounds.y().min(max_y).max(area.y),
        w,
        h,
    )
    .unwrap_or(bounds)
}

/// The minimum of a settings window, cut to its work area: a larger one would keep the window from ever being whole.
pub(crate) fn settings_min(min: (f64, f64), work: MonitorArea, frame: (f64, f64)) -> (f64, f64) {
    if !work.usable() {
        return min;
    }
    let (max_w, max_h) = room(work, frame);
    (min.0.min(max_w), min.1.min(max_h))
}

/// [`fit_min_width`] for a settings window: grows it to `min` ([`settings_min`]'s) in both directions, and a window that grew is whole in the work area. One that is large enough is not touched.
pub(crate) fn fit_settings_min(
    bounds: WindowBounds,
    min: (f64, f64),
    work: MonitorArea,
    frame: (f64, f64),
) -> WindowBounds {
    let (w, h) = (bounds.w().max(min.0), bounds.h().max(min.1));
    if (w, h) == (bounds.w(), bounds.h()) {
        return bounds;
    }
    WindowBounds::new(bounds.x(), bounds.y(), w, h)
        .map_or(bounds, |grown| whole_in(grown, work, frame))
}

/// The window a settings window is asked from, as it is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Asking {
    /// Visible at normal size: its outer rectangle.
    Shown(PhysicalRect),
    /// Maximized or in full screen: the rectangle tells its monitor, whose work area it stands for. Not the normal place, which can lie on another monitor.
    Filling(PhysicalRect),
    /// Minimized or hidden: its normal place.
    Unseen(WindowBounds),
    /// No window, or no place known.
    Nowhere,
}

/// The place of a settings window of logical size `size` that opens over `asking`: centred on it ([`over_middle`]), whole in the work area of the monitor `asking` lies on most, cut to it if larger. An `asking` on no monitor counts as the primary work area. `None` = no monitor is known.
pub(crate) fn place_settings_window(
    asking: Asking,
    size: (f64, f64),
    desk: &Desk,
) -> Option<WindowBounds> {
    // The normal place knows no border, so it gets the one our windows have.
    let outer = |bounds: WindowBounds, scale: f64| {
        let (frame_w, frame_h) = desk.frame_at(scale);
        (bounds.w() * scale + frame_w, bounds.h() * scale + frame_h)
    };
    let (on, over) = match asking {
        Asking::Shown(rect) => (desk.under(rect.x, rect.y, |_| (rect.w, rect.h)), Some(rect)),
        Asking::Filling(rect) => (desk.under(rect.x, rect.y, |_| (rect.w, rect.h)), None),
        Asking::Unseen(bounds) => {
            let on = desk.under(bounds.x(), bounds.y(), |scale| outer(bounds, scale));
            let over = on.map(|display| {
                let (w, h) = outer(bounds, display.work.scale);
                PhysicalRect {
                    x: bounds.x(),
                    y: bounds.y(),
                    w,
                    h,
                }
            });
            (on, over)
        }
        Asking::Nowhere => (None, None),
    };
    let work = on.or_else(|| desk.primary())?.work;
    let over = over.filter(|_| on.is_some()).unwrap_or_else(|| work.rect());
    let frame = desk.frame_at(work.scale);
    let (max_w, max_h) = room(work, frame);
    let w = size.0.max(SETTINGS_WINDOW_MIN.0).min(max_w);
    let h = size.1.max(SETTINGS_WINDOW_MIN.1).min(max_h);
    let (x, y) = over_middle(over, (w * work.scale + frame.0, h * work.scale + frame.1));
    WindowBounds::new(x.round(), y.round(), w, h).map(|bounds| whole_in(bounds, work, frame))
}

/// What the window port is given for a placed settings window.
pub(crate) fn port_place(bounds: WindowBounds) -> WindowPlace {
    WindowPlace {
        pos: Some((to_px(bounds.x()), to_px(bounds.y()))),
        size: Some((bounds.w(), bounds.h())),
    }
}

/// What the window port is given for a window whose visible part is to stand at physical `(x, y)` with logical inner size `size`: the port places the outer corner, which lies outside of it by the invisible border.
// ADR-0594
pub(crate) fn port_place_seen(desk: &Desk, (x, y): (i32, i32), size: (f64, f64)) -> WindowPlace {
    let on = desk.under(f64::from(x), f64::from(y), |scale| {
        (size.0 * scale, size.1 * scale)
    });
    let (side, top) = on.map_or((0.0, 0.0), |d| borders(desk.frame_at(d.work.scale)));
    WindowPlace {
        pos: Some((to_px(f64::from(x) - side), to_px(f64::from(y) - top))),
        size: Some(size),
    }
}

/// The settings windows of a model whose pop-outs are about to be opened again, and what placing one anew takes.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct SettingsWindows {
    labels: Vec<WindowLabel>,
    main: Option<WindowBounds>,
    new_size: (f64, f64),
}

impl SettingsWindows {
    pub(crate) fn of(mgr: &ViewManager) -> Self {
        SettingsWindows {
            labels: mgr
                .windows
                .keys()
                .filter(|label| mgr.is_settings_window(label))
                .cloned()
                .collect(),
            main: mgr
                .window_attrs(MAIN_WINDOW_LABEL)
                .ok()
                .and_then(|attrs| attrs.bounds),
            new_size: mgr.new_settings_window_size(),
        }
    }
}

/// Where a pop-out of a saved screen opens again — the one way for a restart, Close windows and an accepted crash copy. As saved, or `None` = at its default place. A settings window is also pulled whole into the work area and cut to it, and one with no place on any monitor is placed as new, over main's normal place.
// ADR-0587
pub(crate) fn land_popout(
    label: &str,
    saved: Option<WindowBounds>,
    settings: &SettingsWindows,
    desk: &Desk,
) -> Option<(WindowBounds, Landing)> {
    let monitors = desk.monitors();
    if !settings.labels.iter().any(|l| l == label) {
        let bounds = saved?;
        return land(label, bounds, &monitors, Fallback::DefaultPlace).map(|at| (bounds, at));
    }
    let on = saved.and_then(|bounds| {
        let size = |scale: f64| (bounds.w() * scale, bounds.h() * scale);
        desk.under(bounds.x(), bounds.y(), size)
            .map(|display| (bounds, display.work))
    });
    let bounds = match on {
        Some((bounds, work)) => whole_in(bounds, work, desk.frame_at(work.scale)),
        None => {
            let main = settings.main.map_or(Asking::Nowhere, Asking::Unseen);
            let size = saved.map_or(settings.new_size, |bounds| (bounds.w(), bounds.h()));
            place_settings_window(main, size, desk)?
        }
    };
    locate(bounds, &monitors).map(|at| (bounds, at))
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

    // ── The settings window (ADR-0587) ──

    const RIGHT_WORK: MonitorArea = MonitorArea {
        x: 1920,
        y: 0,
        w: 2560,
        h: 1368,
        scale: 1.5,
    };
    const NEW: (f64, f64) = (970.0, 750.0);

    fn desk() -> Desk {
        Desk {
            displays: vec![
                Display {
                    monitor: PRIMARY,
                    work: WORK,
                },
                Display {
                    monitor: RIGHT,
                    work: RIGHT_WORK,
                },
            ],
            primary: 0,
            frame: (16.0, 9.0),
        }
    }

    fn one_display(w: u32, h: u32, work_h: u32, scale: f64) -> Desk {
        Desk {
            displays: vec![Display {
                monitor: monitor(0, 0, w, h, scale),
                work: monitor(0, 0, w, work_h, scale),
            }],
            ..desk()
        }
    }

    fn px(x: f64, y: f64, w: f64, h: f64) -> PhysicalRect {
        PhysicalRect { x, y, w, h }
    }

    #[test]
    fn a_settings_window_is_centred_on_the_asking_window_and_whole_on_its_monitor() {
        use Asking::{Filling, Nowhere, Shown, Unseen};
        // Where the values come from, at 100 %: outer = 986 x 759, one side's border 8, the top's 1.
        let cases = [
            (
                "over main",
                Shown(px(300.0, 100.0, 1296.0, 809.0)),
                (455, 123),
            ),
            (
                "over main on the monitor at 150 %",
                Shown(px(2100.0, 200.0, 1944.0, 1214.0)),
                (2333, 234),
            ),
            (
                "a small main: it sticks out on every side",
                Shown(px(800.0, 400.0, 416.0, 309.0)),
                (515, 198),
            ),
            (
                "main in the corner, a little on the next monitor",
                Shown(px(1700.0, 800.0, 416.0, 309.0)),
                (942, 281),
            ),
            (
                "main off the top left",
                Shown(px(-300.0, -100.0, 1296.0, 809.0)),
                (-8, 0),
            ),
            (
                "main maximized on the other monitor",
                Filling(px(1908.0, -12.0, 2584.0, 1392.0)),
                (2461, 103),
            ),
            (
                "main minimized: its normal place",
                Unseen(rect(2100.0, 200.0, 1280.0, 800.0)),
                (2333, 234),
            ),
            (
                "minimized, its normal place on no monitor",
                Unseen(rect(-5000.0, 0.0, 1280.0, 800.0)),
                (467, 123),
            ),
            (
                "shown on no monitor",
                Shown(px(-5000.0, 0.0, 1296.0, 809.0)),
                (467, 123),
            ),
            ("no window", Nowhere, (467, 123)),
        ];
        for (case, asking, pos) in cases {
            assert_eq!(
                place_settings_window(asking, NEW, &desk()).map(port_place),
                Some(WindowPlace {
                    pos: Some(pos),
                    size: Some(NEW)
                }),
                "{case}"
            );
        }
    }

    // The border is 8 at the side and 1 at the top, times the scale of the monitor the window goes to.
    #[test]
    fn a_window_placed_by_what_is_seen_of_it_gets_its_outer_corner() {
        let at = |x, y| port_place_seen(&desk(), (x, y), NEW);
        let place = |x, y| WindowPlace {
            pos: Some((x, y)),
            size: Some(NEW),
        };
        assert_eq!(at(0, 0), place(-8, -1));
        assert_eq!(at(1920, 100), place(1908, 99));
        let no_border = Desk {
            frame: (0.0, 0.0),
            ..desk()
        };
        assert_eq!(port_place_seen(&no_border, (5, 6), NEW), place(5, 6));
    }

    #[test]
    fn a_settings_window_larger_than_the_work_area_is_cut_to_it() {
        let place = |desk: &Desk| place_settings_window(Asking::Nowhere, NEW, desk).map(port_place);
        assert_eq!(
            place(&one_display(1280, 720, 672, 1.0)),
            Some(WindowPlace {
                pos: Some((147, 0)),
                size: Some((970.0, 671.0))
            })
        );
        // Both ways, on a monitor of another scale: 1000 x 800 at 200 % = 500 x 400, less 1 at the top.
        assert_eq!(
            place(&one_display(1000, 860, 800, 2.0)),
            Some(WindowPlace {
                pos: Some((-16, 0)),
                size: Some((500.0, 399.0))
            })
        );
    }

    #[test]
    fn a_remembered_size_is_used_as_it_is_but_not_under_the_minimum() {
        let size = |size| {
            place_settings_window(Asking::Nowhere, size, &desk())
                .map(|b| (b.w(), b.h()))
                .unwrap()
        };
        assert_eq!(size((1200.0, 900.0)), (1200.0, 900.0));
        assert_eq!(size((300.0, 900.0)), (580.0, 900.0));
    }

    #[test]
    fn with_no_usable_monitor_there_is_no_place_and_the_primary_need_not_be_the_first() {
        let place = |desk: &Desk| place_settings_window(Asking::Nowhere, NEW, desk);
        assert_eq!(place(&Desk::default()), None);
        assert_eq!(place(&one_display(1920, 1080, 1032, f64::NAN)), None);
        let second = Desk {
            primary: 1,
            ..desk()
        };
        assert_eq!(
            place(&second).map(|b| (b.x(), b.y())),
            Some((2461.0, 103.0))
        );
    }

    #[test]
    fn a_settings_window_under_its_minimum_grows_both_ways_and_is_pulled_in() {
        let frame = (16.0, 9.0);
        let min = settings_min((580.0, 480.0), WORK, frame);
        assert_eq!(min, (580.0, 480.0));
        assert_eq!(
            fit_settings_min(rect(1700.0, 900.0, 325.0, 300.0), min, WORK, frame),
            rect(1332.0, 551.0, 580.0, 480.0)
        );
        // Wide enough: only the height grows, and the bottom stays in.
        assert_eq!(
            fit_settings_min(rect(300.0, 700.0, 970.0, 300.0), min, WORK, frame),
            rect(300.0, 551.0, 970.0, 480.0)
        );
        let off = rect(1800.0, 900.0, 580.0, 480.0);
        assert_eq!(fit_settings_min(off, min, WORK, frame), off);

        let tiny = monitor(0, 0, 500, 400, 1.0);
        let min = settings_min((580.0, 480.0), tiny, frame);
        assert_eq!(min, (500.0, 399.0));
        assert_eq!(
            fit_settings_min(rect(40.0, 40.0, 325.0, 300.0), min, tiny, frame),
            rect(-8.0, 0.0, 500.0, 399.0)
        );
    }

    // The place and the minimum report that follows agree: nothing moves a second time.
    #[test]
    fn a_new_settings_window_needs_no_growing_to_its_minimum() {
        for desk in [
            desk(),
            one_display(1280, 720, 672, 1.0),
            one_display(1000, 860, 800, 2.0),
        ] {
            let placed = place_settings_window(Asking::Nowhere, (100.0, 100.0), &desk).unwrap();
            let work = desk.displays[0].work;
            let frame = desk.frame_at(work.scale);
            let min = settings_min(SETTINGS_WINDOW_MIN, work, frame);
            assert_eq!(fit_settings_min(placed, min, work, frame), placed);
        }
    }

    #[test]
    fn a_restored_settings_window_is_pulled_in_and_another_popout_is_not() {
        let (settings, other) = ("slot-popup-1", "slot-popup-2");
        let mut mgr = ViewManager::new();
        let view = mgr.create_window(settings).unwrap();
        mgr.create_window(other).unwrap();
        let slot = crate::layout::tree::first_slot_id(&mgr.snapshot(view).unwrap().layout);
        let content = crate::layout::SlotContent::Settings {
            tab: "general".to_string(),
        };
        mgr.set_slot_content(view, slot, content).unwrap();
        let main = crate::layout::WindowPlacement {
            minimized: false,
            maximized: false,
            fullscreen: false,
            scale: 1.5,
            bounds: Some(rect(2100.0, 200.0, 1280.0, 800.0)),
        };
        mgr.observe_window_placement(MAIN_WINDOW_LABEL, main)
            .unwrap();
        let windows = SettingsWindows::of(&mgr);
        let land = |label, saved| land_popout(label, saved, &windows, &desk());
        let on = |bounds, x, y, scale| Some((bounds, Landing { x, y, scale }));

        let corner = rect(960.0, 600.0, 970.0, 750.0);
        assert_eq!(land(other, Some(corner)), on(corner, 960, 600, 1.0));
        assert_eq!(
            land(settings, Some(corner)),
            on(rect(942.0, 281.0, 970.0, 750.0), 942, 281, 1.0)
        );
        let tall = rect(100.0, 50.0, 1200.0, 1300.0);
        assert_eq!(
            land(settings, Some(tall)),
            on(rect(100.0, 0.0, 1200.0, 1031.0), 100, 0, 1.0)
        );
        let inside = rect(300.0, 100.0, 970.0, 750.0);
        assert_eq!(land(settings, Some(inside)), on(inside, 300, 100, 1.0));

        // On no monitor any more: as new over main, in the size it had.
        let off = rect(-5000.0, 0.0, 970.0, 750.0);
        assert_eq!(land(other, Some(off)), None);
        for saved in [Some(off), None] {
            assert_eq!(
                land(settings, saved),
                on(rect(2333.0, 234.0, 970.0, 750.0), 2333, 234, 1.5),
                "{saved:?}"
            );
        }
        assert_eq!(land(other, None), None);
    }
}

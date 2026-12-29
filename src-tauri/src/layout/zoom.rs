//! The zoom of one window: its level, the factor it stands for, and the one way it is changed (the keys through invoke `zoom_window`, an LLM through the bus `window.setZoom`).
//! The level lives in the window's entry ([`super::WindowAttrs::zoom_level`]) and goes with it into `state.json`. The OS window gets it from [`WindowControl::apply_zoom`], a new one as it is built.
//! The default zoom (setting `zoom.default`) is where a reset goes and where a window that is not made from another one starts. The model holds its level ([`super::ViewManager::default_zoom`]); [`change_default_zoom`] alone changes it once the app is up. A window "follows the default" when it has the same level: nothing else marks it.
// ADR-0578
// ADR-0589

use ts_rs::TS;

use super::manager::LayoutError;
use super::window_ctl::WindowControl;
use super::LayoutState;

/// 1.2^-3 = 58% to 1.2^6 = 299% (herdr-app: 0.5 to 3).
const LEVELS: std::ops::RangeInclusive<i64> = -3..=6;

/// The level nearest to `level` that a window can have. Every level that comes from outside goes through here: the runtime's `set_zoom` reports no failure.
pub fn clamp_level(level: i64) -> i8 {
    level.clamp(*LEVELS.start(), *LEVELS.end()) as i8
}

/// Window pixels per page pixel at `level` (VS Code: 20% a step).
pub fn zoom_factor(level: i8) -> f64 {
    1.2_f64.powi(i32::from(level))
}

/// One window's zoom — `level` from -3 to 6 (0 = 100%), `percent` = the size of its page at that level, `default_level` = the default zoom, `changed` = whether this call changed the window's (never for a read).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export)]
pub struct WindowZoom {
    pub level: i8,
    pub percent: u32,
    pub default_level: i8,
    pub changed: bool,
}

/// The size of a page at `level`, as a person reads it.
fn percent(level: i8) -> u32 {
    (zoom_factor(level) * 100.0).round() as u32
}

/// The level of a stored `zoom.default`, which is a step written as its percentage ("120"). Anything else counts as 100%.
pub fn level_of_setting(stored: Option<String>) -> i8 {
    stored
        .and_then(|text| {
            let size: u32 = text.parse().ok()?;
            LEVELS
                .map(|level| level as i8)
                .find(|level| percent(*level) == size)
        })
        .unwrap_or(0)
}

/// One press of a zoom key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ZoomStep {
    In,
    Out,
    Reset,
}

impl ZoomStep {
    fn from_level(self, level: i8, default: i8) -> i64 {
        match self {
            ZoomStep::In => i64::from(level) + 1,
            ZoomStep::Out => i64::from(level) - 1,
            ZoomStep::Reset => i64::from(default),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ZoomError {
    #[error(transparent)]
    Window(#[from] LayoutError),
    #[error("the layout lock is poisoned")]
    Poisoned,
}

pub fn window_zoom(state: &LayoutState, label: &str) -> Result<WindowZoom, ZoomError> {
    let mgr = state.0.lock().map_err(|_| ZoomError::Poisoned)?;
    let level = mgr.window_attrs(label)?.zoom_level;
    Ok(WindowZoom {
        level,
        percent: percent(level),
        default_level: mgr.default_zoom(),
        changed: false,
    })
}

/// Sets the level of window `label` (clamped) and hands it to the OS window. The answer is the level the model holds now.
pub fn set_window_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    level: i64,
) -> Result<WindowZoom, ZoomError> {
    change(state, control, label, |_, _| level)
}

/// One step from the level the window has now; at either end nothing changes.
pub fn step_window_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    step: ZoomStep,
) -> Result<WindowZoom, ZoomError> {
    change(state, control, label, |level, default| {
        step.from_level(level, default)
    })
}

/// Takes what `stored` answers as the default zoom and moves the windows that stand at the old one, hidden ones included; a window with another level keeps it.
/// `stored` reads the setting under the layout lock, so of two changes the later value stands whichever call runs last.
// ADR-0589
pub fn change_default_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    stored: impl FnOnce() -> i8,
) -> Result<(), ZoomError> {
    let moved = {
        let mut mgr = state.0.lock().map_err(|_| ZoomError::Poisoned)?;
        mgr.set_default_zoom(stored())
    }; // ← layout lock dropped: the port takes it again
    for label in moved {
        control.apply_zoom(&label);
    }
    Ok(())
}

fn change(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    to: impl FnOnce(i8, i8) -> i64,
) -> Result<WindowZoom, ZoomError> {
    let zoom = {
        let mut mgr = state.0.lock().map_err(|_| ZoomError::Poisoned)?;
        let before = mgr.window_attrs(label)?.zoom_level;
        let default_level = mgr.default_zoom();
        let level = clamp_level(to(before, default_level));
        mgr.set_window_zoom(label, level)?;
        WindowZoom {
            level,
            percent: percent(level),
            default_level,
            changed: level != before,
        }
    }; // ← layout lock dropped: the port takes it again
    control.apply_zoom(label);
    Ok(zoom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_a_fifth_more_than_the_one_below_it() {
        for (level, size) in [(-3, 58), (-2, 69), (-1, 83), (0, 100), (1, 120), (6, 299)] {
            assert_eq!(percent(level), size);
        }
        assert_eq!(zoom_factor(0), 1.0);
    }

    #[test]
    fn a_level_outside_the_range_becomes_the_nearest_end() {
        for (given, level) in [
            (i64::MIN, -3),
            (-4, -3),
            (-3, -3),
            (6, 6),
            (7, 6),
            (i64::MAX, 6),
        ] {
            assert_eq!(clamp_level(given), level, "{given}");
        }
    }

    #[test]
    fn a_step_goes_from_the_level_there_is() {
        assert_eq!(ZoomStep::In.from_level(2, -1), 3);
        assert_eq!(ZoomStep::Out.from_level(2, -1), 1);
        assert_eq!(ZoomStep::Reset.from_level(2, -1), -1);
    }

    #[test]
    fn a_stored_default_is_a_steps_percentage_and_anything_else_is_100_percent() {
        for level in LEVELS.map(|level| level as i8) {
            let stored = percent(level).to_string();
            assert_eq!(level_of_setting(Some(stored)), level);
        }
        for bad in ["110", "120%", "1", ""] {
            assert_eq!(level_of_setting(Some(bad.to_owned())), 0, "{bad:?}");
        }
        assert_eq!(level_of_setting(None), 0);
    }

    // The words the page sends (`src/commands/zoomCommands.ts`).
    #[test]
    fn the_steps_and_the_answer_spell_the_wire_names() {
        let steps: Vec<ZoomStep> =
            serde_json::from_value(serde_json::json!(["in", "out", "reset"])).unwrap();
        assert_eq!(steps, [ZoomStep::In, ZoomStep::Out, ZoomStep::Reset]);
        assert_eq!(
            serde_json::to_value(WindowZoom {
                level: 1,
                percent: 120,
                default_level: -1,
                changed: true
            })
            .unwrap(),
            serde_json::json!({ "level": 1, "percent": 120, "default_level": -1, "changed": true })
        );
    }
}

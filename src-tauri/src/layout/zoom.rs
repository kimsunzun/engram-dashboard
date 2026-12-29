//! The zoom of one window: its level, the factor it stands for, and the one way it is changed (the keys through invoke `zoom_window`, an LLM through the bus `window.setZoom`).
//! The level lives in the window's entry ([`super::WindowAttrs::zoom_level`]) and goes with it into `state.json`. The OS window gets it from [`WindowControl::apply_zoom`], a new one as it is built.
// ADR-0578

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

/// One window's zoom — `level` from -3 to 6 (0 = 100%), `percent` = the size of its page at that level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export)]
pub struct WindowZoom {
    pub level: i8,
    pub percent: u32,
}

impl WindowZoom {
    fn at(level: i8) -> Self {
        Self {
            level,
            percent: (zoom_factor(level) * 100.0).round() as u32,
        }
    }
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
    fn from_level(self, level: i8) -> i64 {
        match self {
            ZoomStep::In => i64::from(level) + 1,
            ZoomStep::Out => i64::from(level) - 1,
            ZoomStep::Reset => 0,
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
    Ok(WindowZoom::at(mgr.window_attrs(label)?.zoom_level))
}

/// Sets the level of window `label` (clamped) and hands it to the OS window. The answer is the level the model holds now.
pub fn set_window_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    level: i64,
) -> Result<WindowZoom, ZoomError> {
    change(state, control, label, |_| level)
}

/// One step from the level the window has now; at either end nothing changes.
pub fn step_window_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    step: ZoomStep,
) -> Result<WindowZoom, ZoomError> {
    change(state, control, label, |level| step.from_level(level))
}

fn change(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    to: impl FnOnce(i8) -> i64,
) -> Result<WindowZoom, ZoomError> {
    let level = {
        let mut mgr = state.0.lock().map_err(|_| ZoomError::Poisoned)?;
        let level = clamp_level(to(mgr.window_attrs(label)?.zoom_level));
        mgr.set_window_zoom(label, level)?;
        level
    }; // ← layout lock dropped: the port takes it again
    control.apply_zoom(label);
    Ok(WindowZoom::at(level))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_level_is_a_fifth_more_than_the_one_below_it() {
        for (level, percent) in [(-3, 58), (-2, 69), (-1, 83), (0, 100), (1, 120), (6, 299)] {
            assert_eq!(WindowZoom::at(level), WindowZoom { level, percent });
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
        assert_eq!(ZoomStep::In.from_level(2), 3);
        assert_eq!(ZoomStep::Out.from_level(2), 1);
        assert_eq!(ZoomStep::Reset.from_level(2), 0);
    }

    // The words the page sends (`src/commands/zoomCommands.ts`).
    #[test]
    fn the_steps_and_the_answer_spell_the_wire_names() {
        let steps: Vec<ZoomStep> =
            serde_json::from_value(serde_json::json!(["in", "out", "reset"])).unwrap();
        assert_eq!(steps, [ZoomStep::In, ZoomStep::Out, ZoomStep::Reset]);
        assert_eq!(
            serde_json::to_value(WindowZoom::at(1)).unwrap(),
            serde_json::json!({ "level": 1, "percent": 120 })
        );
    }
}

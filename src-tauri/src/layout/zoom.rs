//! The zoom of one window: a step of Chrome's list ([`Zoom`]) and the one way it is changed (the keys, the wheel and the zoom box through invoke `zoom_window`, an LLM through the bus `window.setZoom`).
//! The zoom lives in the window's entry ([`super::WindowAttrs::zoom`]) and goes with it into `state.json`. The OS window gets it from [`WindowControl::apply_zoom`], a new one as it is built.
//! The default zoom (setting `zoom.default`) is where a reset goes and where a window that is not made from another one starts. The model holds it ([`super::ViewManager::default_zoom`]); [`change_default_zoom`] alone changes it once the app is up. A window "follows the default" when it has the same step: nothing else marks it.
// ADR-0578
// ADR-0589
// ADR-0596

use ts_rs::TS;

use super::manager::LayoutError;
use super::window_ctl::WindowControl;
use super::LayoutState;

/// The zoom of a page: one of the steps, in percent. The factor and every written form come from it.
// ADR-0596
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct Zoom(u16);

macro_rules! steps {
    ($($percent:literal),+ $(,)?) => {
        /// Every zoom there is, smallest first.
        pub const STEPS: &'static [Zoom] = &[$(Zoom($percent)),+];
        /// [`Self::STEPS`] as the setting `zoom.default` writes them.
        pub const STEPS_WRITTEN: &'static [&'static str] = &[$(stringify!($percent)),+];
    };
}

impl Zoom {
    // Chrome `third_party/blink/common/page/page_zoom.cc`, whose 33% and 67% are a third and two thirds. The page has the same list (`src/commands/zoomSteps.ts`), held to this one by a test there.
    steps![25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500];

    /// `None` = no step has that percentage.
    pub fn step(percent: i64) -> Option<Self> {
        Self::STEPS
            .iter()
            .copied()
            .find(|step| i64::from(step.0) == percent)
    }

    /// The step nearest to `percent`, the smaller one of two equally near.
    pub fn nearest(percent: i64) -> Self {
        Self::STEPS
            .iter()
            .copied()
            .min_by_key(|step| i64::from(step.0).abs_diff(percent))
            .unwrap_or_default()
    }

    /// The step a stored `zoom.default` names ("125"); anything else counts as 100%.
    pub fn of_setting(stored: Option<String>) -> Self {
        stored
            .and_then(|text| Self::step(text.parse().ok()?))
            .unwrap_or_default()
    }

    pub fn percent(self) -> u32 {
        u32::from(self.0)
    }

    /// Window pixels per page pixel.
    pub fn factor(self) -> f64 {
        f64::from(self.0) / 100.0
    }

    /// The next step up; the largest one stays.
    fn larger(self) -> Self {
        let next = Self::STEPS.iter().find(|step| **step > self);
        next.copied().unwrap_or(self)
    }

    /// The next step down; the smallest one stays.
    fn smaller(self) -> Self {
        let next = Self::STEPS.iter().rev().find(|step| **step < self);
        next.copied().unwrap_or(self)
    }
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom(100)
    }
}

/// One window's zoom — `percent` = the size of its page, one of the zoom steps, `default_percent` = the default zoom, `changed` = whether this call changed the window's (never for a read).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export)]
pub struct WindowZoom {
    pub percent: u32,
    pub default_percent: u32,
    pub changed: bool,
}

/// One step of a window's zoom: a zoom key, a notch of Ctrl+wheel or a button of the zoom box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ZoomStep {
    In,
    Out,
    Reset,
}

impl ZoomStep {
    fn from(self, zoom: Zoom, default: Zoom) -> Zoom {
        match self {
            ZoomStep::In => zoom.larger(),
            ZoomStep::Out => zoom.smaller(),
            ZoomStep::Reset => default,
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
    Ok(WindowZoom {
        percent: mgr.window_attrs(label)?.zoom.percent(),
        default_percent: mgr.default_zoom().percent(),
        changed: false,
    })
}

/// Sets the zoom of window `label` and hands it to the OS window. The answer is the zoom the model holds now.
pub fn set_window_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    zoom: Zoom,
) -> Result<WindowZoom, ZoomError> {
    change(state, control, label, |_, _| zoom)
}

/// One step from the zoom the window has now; at either end nothing changes.
pub fn step_window_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    label: &str,
    step: ZoomStep,
) -> Result<WindowZoom, ZoomError> {
    change(state, control, label, |zoom, default| {
        step.from(zoom, default)
    })
}

/// Takes what `stored` answers as the default zoom and moves the windows that stand at the old one, hidden ones included; a window with another zoom keeps it.
/// `stored` reads the setting under the layout lock, so of two changes the later value stands whichever call runs last.
// ADR-0589
pub fn change_default_zoom(
    state: &LayoutState,
    control: &dyn WindowControl,
    stored: impl FnOnce() -> Zoom,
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
    to: impl FnOnce(Zoom, Zoom) -> Zoom,
) -> Result<WindowZoom, ZoomError> {
    let answer = {
        let mut mgr = state.0.lock().map_err(|_| ZoomError::Poisoned)?;
        let before = mgr.window_attrs(label)?.zoom;
        let default = mgr.default_zoom();
        let zoom = to(before, default);
        mgr.set_window_zoom(label, zoom)?;
        WindowZoom {
            percent: zoom.percent(),
            default_percent: default.percent(),
            changed: zoom != before,
        }
    }; // ← layout lock dropped: the port takes it again
    control.apply_zoom(label);
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PERCENTS: [u32; 17] = [
        25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500,
    ];

    // ADR-0596
    #[test]
    fn the_steps_are_chromes_seventeen_and_each_is_its_factor() {
        let percents: Vec<u32> = Zoom::STEPS.iter().map(|step| step.percent()).collect();
        assert_eq!(percents, PERCENTS);
        assert_eq!(Zoom::STEPS_WRITTEN, PERCENTS.map(|p| p.to_string()));
        for (percent, factor) in [(25, 0.25), (33, 0.33), (67, 0.67), (100, 1.0), (500, 5.0)] {
            assert_eq!(Zoom::step(percent).unwrap().factor(), factor);
        }
        assert_eq!(Zoom::step(100), Some(Zoom::default()));
        assert_eq!(Zoom::step(120), None);
    }

    #[test]
    fn a_percentage_that_is_no_step_becomes_the_nearest_one() {
        for (given, percent) in [
            (i64::MIN, 25),
            (0, 25),
            (29, 25),
            (30, 33),
            (100, 100),
            (120, 125),
            (144, 150),
            (450, 400),
            (451, 500),
            (i64::MAX, 500),
        ] {
            assert_eq!(Zoom::nearest(given).percent(), percent, "{given}");
        }
    }

    #[test]
    fn a_press_goes_to_the_neighbour_in_the_list_and_stays_at_the_ends() {
        let default = Zoom::nearest(125);
        let walk = |step: ZoomStep, start: u32| {
            let mut seen = vec![start];
            let mut zoom = Zoom::nearest(start.into());
            for _ in 0..PERCENTS.len() {
                zoom = step.from(zoom, default);
                seen.push(zoom.percent());
            }
            seen
        };
        let up = walk(ZoomStep::In, 25);
        assert_eq!((&up[..17], up[17]), (&PERCENTS[..], 500));
        let mut down = walk(ZoomStep::Out, 500);
        assert_eq!(down.pop(), Some(25));
        down.reverse();
        assert_eq!(down, PERCENTS);
        assert_eq!(ZoomStep::Reset.from(Zoom::nearest(300), default), default);
    }

    #[test]
    fn a_stored_default_is_a_steps_percentage_and_anything_else_is_100_percent() {
        for (step, written) in Zoom::STEPS.iter().zip(Zoom::STEPS_WRITTEN) {
            assert_eq!(Zoom::of_setting(Some((*written).to_owned())), *step);
        }
        for bad in ["120", "125%", "1", "", "-25"] {
            let zoom = Zoom::of_setting(Some(bad.to_owned()));
            assert_eq!(zoom, Zoom::default(), "{bad:?}");
        }
        assert_eq!(Zoom::of_setting(None), Zoom::default());
    }

    // The words the page sends (`src/commands/zoomCommands.ts`).
    #[test]
    fn the_steps_and_the_answer_spell_the_wire_names() {
        let steps: Vec<ZoomStep> =
            serde_json::from_value(serde_json::json!(["in", "out", "reset"])).unwrap();
        assert_eq!(steps, [ZoomStep::In, ZoomStep::Out, ZoomStep::Reset]);
        assert_eq!(
            serde_json::to_value(WindowZoom {
                percent: 110,
                default_percent: 90,
                changed: true
            })
            .unwrap(),
            serde_json::json!({ "percent": 110, "default_percent": 90, "changed": true })
        );
    }
}

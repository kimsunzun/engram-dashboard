//! The window ports of an app that has one window, which the system shows and hides: no other window opens, and what a command asks of the one there is changes nothing.
// ADR-0551 · ADR-0558

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::layout::apply::{MoveFailed, MoveStep, WindowPlace, ONE_WINDOW};
use crate::layout::window_ctl::{
    Activation, Applied, HideOrigin, NoAnswer, OsWindowState, ShowAll, UnloadAll, WindowAction,
    WindowControl,
};
use crate::layout::{SpareClaim, WindowBounds, WindowHost, MAIN_WINDOW_LABEL};
use crate::light_window::{
    CloseAsk, LedgerStep, LightWindowHost, OpenLightWindow, PortFuture, TitleStep,
};
use crate::state::landing::{Landing, MonitorArea};
use crate::state::restore::RestoreWindows;

/// Whether the app is on screen — from `Resumed` until `Suspended`. On at the start: the window is built while the app comes up.
pub(super) struct Shown(AtomicBool);

impl Default for Shown {
    fn default() -> Self {
        Self(AtomicBool::new(true))
    }
}

impl Shown {
    pub(super) fn set(&self, shown: bool) {
        self.0.store(shown, Ordering::SeqCst);
    }

    fn get(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

pub(super) struct OneWindow;

impl WindowHost for OneWindow {
    fn can_open(&self) -> bool {
        false
    }

    fn open(&self, _label: &str, _zoom_level: i8) -> Result<(), String> {
        Err(ONE_WINDOW.to_owned())
    }

    fn open_at(
        &self,
        _label: &str,
        _at: &WindowPlace,
        _activate: bool,
        _zoom_level: i8,
    ) -> Result<(), String> {
        Err(ONE_WINDOW.to_owned())
    }

    fn close(&self, _label: &str) {}

    fn is_open(&self, label: &str) -> bool {
        label == MAIN_WINDOW_LABEL
    }

    fn move_window(&self, _label: &str, _at: &WindowPlace) -> Result<(), MoveFailed> {
        Err(MoveFailed {
            step: MoveStep::Position,
            error: "a window on a phone has no position".to_owned(),
        })
    }

    fn claim_spare(&self) -> Option<SpareClaim> {
        None
    }

    fn committed(&self, _claim: &SpareClaim) {}

    fn release_spare(&self, _claim: &SpareClaim) {}

    fn require_ui(&self) -> Result<(), String> {
        Ok(())
    }
}

pub(super) struct PhoneWindow {
    pub(super) shown: Arc<Shown>,
}

impl WindowControl for PhoneWindow {
    fn apply(&self, _label: &str, action: WindowAction) -> Result<Applied, String> {
        // ADR-0580
        if matches!(
            action,
            WindowAction::EnterFullScreen
                | WindowAction::ExitFullScreen
                | WindowAction::ToggleFullScreen
        ) {
            return Err("the window has no full screen on a phone".to_owned());
        }
        Ok(Applied {
            focused: self.shown.get(),
            ..Applied::default()
        })
    }

    fn show_all(&self, _how: Activation) -> ShowAll {
        ShowAll::Shown {
            focused: self.shown.get(),
        }
    }

    fn hide_all(&self, _origin: HideOrigin) {}

    fn unload_all(&self) -> UnloadAll {
        UnloadAll::NoAnswer(NoAnswer {
            timed_out: false,
            text: "a phone has no windows to close; nothing was closed".to_owned(),
        })
    }

    // The page of a phone has one size: the invoke refuses (`super::invokes::zoom_window`), and no bus verb gets here.
    fn apply_zoom(&self, _label: &str) {}

    fn state(&self, label: &str) -> Option<OsWindowState> {
        let shown = self.shown.get();
        (label == MAIN_WINDOW_LABEL).then(|| OsWindowState {
            visible: shown,
            focused: shown,
            ..OsWindowState::default()
        })
    }
}

/// No small windows of their own either: what a PC shows in one, the page shows (`super::invokes::show_launch_blocked`), and a command that asks for the window is
/// refused.
pub(super) struct NoLightWindows;

impl LightWindowHost for NoLightWindows {
    fn require_ui(&self) -> Result<(), String> {
        Err(ONE_WINDOW.to_owned())
    }

    fn zoom_level(&self, _window: &str) -> i8 {
        0
    }

    fn agent_name(&self, _agent: &str) -> Option<String> {
        None
    }

    fn owner_state(&self, _owner: &str) -> Option<OsWindowState> {
        None
    }

    fn raise_owner(&self, _owner: &str) -> Result<(), String> {
        Err(ONE_WINDOW.to_owned())
    }

    fn open(&self, _request: &OpenLightWindow) -> Result<(), String> {
        Err(ONE_WINDOW.to_owned())
    }

    fn raise<'a>(
        &'a self,
        _label: &'a str,
        _focus: bool,
        _held: LedgerStep,
    ) -> PortFuture<'a, bool> {
        Box::pin(async { false })
    }

    fn retitle(&self, _label: &str, _named: TitleStep) {}

    fn ask_close(&self, _label: &str, _ask: CloseAsk) {}

    fn destroy(&self, _label: &str, _leaves: LedgerStep) {}
}

pub(super) struct OneWindowRestore;

impl RestoreWindows for OneWindowRestore {
    fn app_has_focus(&self) -> bool {
        true
    }

    fn monitors(&self) -> Vec<MonitorArea> {
        Vec::new()
    }

    fn open_hidden(
        &self,
        _label: &str,
        _at: Option<(WindowBounds, Landing)>,
        _maximized: bool,
        _zoom_level: i8,
    ) -> Result<(), String> {
        Err(ONE_WINDOW.to_owned())
    }

    fn visibility(&self, label: &str) -> Option<bool> {
        (label == MAIN_WINDOW_LABEL).then_some(true)
    }

    fn place_main(&self, _at: Option<(WindowBounds, Landing)>, _maximized: bool, _zoom_level: i8) {}

    fn set_shown(&self, _label: &str, _shown: bool) {}

    fn record_placement(&self, _label: &str) {}

    fn focus(&self, _label: &str) {}

    fn destroy(&self, _label: &str) -> Result<(), String> {
        Ok(())
    }

    fn require_built(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_second_window_opens_by_any_way() {
        let place = WindowPlace {
            pos: None,
            size: None,
        };
        assert!(!OneWindow.can_open());
        assert_eq!(
            OneWindow.open("slot-popup-1", 0),
            Err(ONE_WINDOW.to_owned())
        );
        assert_eq!(
            OneWindow.open_at("slot-popup-1", &place, true, 0),
            Err(ONE_WINDOW.to_owned())
        );
        assert_eq!(OneWindow.claim_spare(), None);
        assert!(OneWindow.is_open(MAIN_WINDOW_LABEL));
        assert!(!OneWindow.is_open("slot-popup-1"));
        assert_eq!(NoLightWindows.require_ui(), Err(ONE_WINDOW.to_owned()));
        assert_eq!(
            OneWindowRestore.open_hidden("slot-popup-1", None, false, 0),
            Err(ONE_WINDOW.to_owned())
        );
    }

    #[test]
    fn the_window_is_shown_and_focused_between_resumed_and_suspended_whatever_a_command_asks() {
        let shown = Arc::new(Shown::default());
        let window = PhoneWindow {
            shown: shown.clone(),
        };
        let seen = || {
            let state = window.state(MAIN_WINDOW_LABEL).expect("main");
            (state.visible, state.focused, state.maximized)
        };
        assert_eq!(seen(), (true, true, false));

        window
            .apply(MAIN_WINDOW_LABEL, WindowAction::Maximize)
            .expect("accepted");
        window
            .apply(MAIN_WINDOW_LABEL, WindowAction::Minimize)
            .expect("accepted");
        window.hide_all(HideOrigin::Command);
        for action in [
            WindowAction::EnterFullScreen,
            WindowAction::ExitFullScreen,
            WindowAction::ToggleFullScreen,
        ] {
            assert_eq!(
                window.apply(MAIN_WINDOW_LABEL, action),
                Err("the window has no full screen on a phone".to_owned())
            );
        }
        assert_eq!(seen(), (true, true, false));

        shown.set(false);
        assert_eq!(seen(), (false, false, false));
        assert_eq!(
            window.show_all(Activation::NoSteal),
            ShowAll::Shown { focused: false }
        );
        shown.set(true);
        assert_eq!(seen(), (true, true, false));
        assert_eq!(window.state("slot-popup-1"), None);
    }
}

//! The PC's [`ShellSurface`]: the OS window titles (`crate::pc::chrome` · `crate::pc::windows::light_window`) and the tray menu (`crate::pc::tray`). It gets the `AppHandle` once,
//! first thing in the boot plugin's setup ([`DesktopSurface::attach`]); a call before that does nothing — no window and no tray
//! exists yet.
// ADR-0551

use std::sync::OnceLock;

use tauri::AppHandle;

use crate::layout::WindowTabsPayload;
use crate::shell_surface::ShellSurface;
use crate::ui_text::Lang;

/// What the surface drives — ADR-0012 seam (production = the `AppHandle`, tests = a recorder).
pub(crate) trait TitlesAndTray: Send + Sync {
    fn push_title(&self, tabs: &WindowTabsPayload);
    fn render_tray(&self);
    fn render_tray_in(&self, lang: Lang);
    /// The light windows' titles are no tab notices, so a language change brings them no [`Self::push_title`].
    fn retitle_light_windows(&self);
}

impl TitlesAndTray for AppHandle {
    fn push_title(&self, tabs: &WindowTabsPayload) {
        crate::pc::chrome::push_title(self, tabs);
    }

    fn render_tray(&self) {
        crate::pc::tray::post_render(self);
    }

    fn render_tray_in(&self, lang: Lang) {
        crate::pc::tray::post_render_in(self, lang);
    }

    fn retitle_light_windows(&self) {
        crate::pc::windows::light_window::retitle_all(self);
    }
}

pub(crate) struct DesktopSurface<T = AppHandle> {
    target: OnceLock<T>,
}

impl<T> DesktopSurface<T> {
    pub(crate) fn new() -> Self {
        Self {
            target: OnceLock::new(),
        }
    }

    /// The first call decides; a later one changes nothing.
    pub(crate) fn attach(&self, target: T) {
        let _ = self.target.set(target);
    }
}

impl<T: TitlesAndTray> ShellSurface for DesktopSurface<T> {
    fn tabs_changed(&self, payload: &WindowTabsPayload) {
        if let Some(target) = self.target.get() {
            target.push_title(payload);
        }
    }

    fn status_changed(&self) {
        if let Some(target) = self.target.get() {
            target.render_tray();
        }
    }

    fn language_changed(&self, lang: Lang) {
        if let Some(target) = self.target.get() {
            target.render_tray_in(lang);
            target.retitle_light_windows();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use engram_dashboard_base::sync;

    use super::*;
    use crate::layout::{LayoutState, MAIN_WINDOW_LABEL};

    #[derive(Clone, Default)]
    struct Recorder(Arc<Mutex<Vec<String>>>);

    impl Recorder {
        fn note(&self, call: String) {
            sync::lock(&self.0).push(call);
        }

        fn seen(&self) -> Vec<String> {
            sync::lock(&self.0).clone()
        }
    }

    impl TitlesAndTray for Recorder {
        fn push_title(&self, tabs: &WindowTabsPayload) {
            self.note(format!("title:{}:{}", tabs.label, tabs.version));
        }

        fn render_tray(&self) {
            self.note("render".into());
        }

        fn render_tray_in(&self, lang: Lang) {
            self.note(format!("render:{}", lang.code()));
        }

        fn retitle_light_windows(&self) {
            self.note("light titles".into());
        }
    }

    fn main_tabs() -> WindowTabsPayload {
        let layout = LayoutState::new();
        let mgr = sync::lock(&layout.0);
        WindowTabsPayload::from(mgr.list_tabs(MAIN_WINDOW_LABEL).unwrap())
    }

    // ADR-0551: calls from before the handle are dropped, not kept for later, and each later call reaches its own target once.
    #[test]
    fn a_push_before_the_handle_does_nothing_and_each_one_after_it_reaches_its_target() {
        let surface = DesktopSurface::new();
        let recorder = Recorder::default();
        let tabs = main_tabs();

        surface.tabs_changed(&tabs);
        surface.status_changed();
        surface.language_changed(Lang::Ko);
        surface.attach(recorder.clone());
        assert!(recorder.seen().is_empty(), "{:?}", recorder.seen());

        surface.tabs_changed(&tabs);
        surface.status_changed();
        surface.language_changed(Lang::Ko);
        assert_eq!(
            recorder.seen(),
            [
                format!("title:{MAIN_WINDOW_LABEL}:{}", tabs.version),
                "render".to_owned(),
                "render:ko".to_owned(),
                "light titles".to_owned(),
            ]
        );
    }
}

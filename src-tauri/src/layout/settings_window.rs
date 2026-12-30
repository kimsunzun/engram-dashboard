//! The settings window: a pop-out whose only tab holds only the settings slot. Which window is one, the size a new one gets, and the size a person gave the last one (saved in `state.json`). Where it is placed = `crate::state::landing`; settings docked into another window follow nothing here.
//! - A person's size is told from the shell's by what the shell last gave the window ([`SizeWatch`]); after the first one every size is the person's, also the given one again, until the shell gives another. ★Whoever gives a window of the model another size marks it with [`ViewManager::set_shell_sizing`]★ (on the PC `pc::windows::placement::sized_by_shell`), else that size is remembered as a person's.
// ADR-0587

use std::collections::HashMap;

use super::manager::{
    ViewId, ViewManager, WindowBounds, WindowPlacement, WindowTabs, MAIN_WINDOW_LABEL,
};
use super::types::{LayoutNode, SlotContent, View};

/// The size (logical inner) of a settings window until a person resizes one: the settings page grows no wider than that.
pub const SETTINGS_WINDOW_SIZE: (f64, f64) = crate::window_size::WindowSize::Large.logical();

/// The page's own minimum for a settings window at zoom level 0 (`SETTINGS_WINDOW_MIN` in `src/components/layout/titleRow/metrics.ts` — change both). The page reports the one that is applied; this copy keeps a new window from opening smaller and being widened right after, at level 0 only: a default zoom (ADR-0589) can still widen it.
pub const SETTINGS_WINDOW_MIN: (f64, f64) = (580.0, 480.0);

/// A size this close to the one the shell gave (logical px) is the same size after rounding to pixels.
const SAME_SIZE_PX: f64 = 2.0;

/// What tells a person's resize of one window from a size the shell gave it. Not saved.
#[derive(Debug, Clone, Default)]
pub(crate) struct SizeWatch {
    // `None` = the next size read at normal state is the given one.
    given: Option<GivenSize>,
    // Above 0 while the shell gives the window a size: what is read meanwhile is the shell's.
    shell_sizing: u32,
    // The read just before, if it was one at normal state.
    last: Option<LastRead>,
}

#[derive(Debug, Clone, Copy)]
struct GivenSize {
    size: (f64, f64),
    scale: f64,
    // A person has resized the window since.
    resized: bool,
}

// A place at normal state, and what stood before the first of the reads in a row that found the window there.
#[derive(Debug, Clone, Copy)]
struct LastRead {
    bounds: WindowBounds,
    given: Option<GivenSize>,
    // `None` = those reads wrote no size.
    remembered: Option<Option<(f64, f64)>>,
}

impl SizeWatch {
    /// One read of the window. In a settings window (`settings`) a size at normal state that differs from the given one is written to `remembered`, and so is every later one, the given one included. A size counts as given: the first one read, one read while the shell sizes the window, one on another scale (the OS resizes it there), and every one of a window that is no settings window.
    pub(crate) fn see(
        &mut self,
        seen: WindowPlacement,
        settings: bool,
        remembered: &mut Option<(f64, f64)>,
    ) {
        let last = self.last.take();
        let Some(bounds) = seen.bounds else {
            return;
        };
        if seen.minimized || seen.fullscreen {
            return;
        }
        let last = last.filter(|last| last.bounds == bounds);
        if seen.maximized {
            // Maximizing reports the maximized rectangle at normal state before the marker is set (`WindowAttrs::observe`): what that read changed is undone.
            if let Some(before) = last {
                self.given = before.given;
                if let Some(size) = before.remembered {
                    *remembered = size;
                }
            }
            return;
        }
        let mut before = last.unwrap_or(LastRead {
            bounds,
            given: self.given,
            remembered: None,
        });
        let size = (bounds.w(), bounds.h());
        match &mut self.given {
            Some(given) if settings && self.shell_sizing == 0 && given.scale == seen.scale => {
                let apart = |a: f64, b: f64| (a - b).abs() > SAME_SIZE_PX;
                if given.resized || apart(size.0, given.size.0) || apart(size.1, given.size.1) {
                    given.resized = true;
                    before.remembered.get_or_insert(*remembered);
                    *remembered = Some(size);
                }
            }
            _ => {
                self.given = Some(GivenSize {
                    size,
                    scale: seen.scale,
                    resized: false,
                })
            }
        }
        self.last = Some(before);
    }
}

pub(crate) fn holds_only_settings(views: &HashMap<ViewId, View>, window: &WindowTabs) -> bool {
    match window.tabs.as_slice() {
        [only] => views.get(only).is_some_and(|view| {
            matches!(
                view.layout,
                LayoutNode::Slot {
                    content: SlotContent::Settings { .. },
                    ..
                }
            )
        }),
        _ => false,
    }
}

impl ViewManager {
    /// Whether window `label` is a settings window (module head); `false` for main and for a window not in the model.
    pub fn is_settings_window(&self, label: &str) -> bool {
        label != MAIN_WINDOW_LABEL
            && self
                .windows
                .get(label)
                .is_some_and(|window| holds_only_settings(&self.views, window))
    }

    /// The size (logical inner) a person last gave a settings window — `None` = never resized.
    pub fn settings_window_size(&self) -> Option<(f64, f64)> {
        self.settings_window_size
    }

    /// The size a new settings window opens with.
    pub fn new_settings_window_size(&self) -> (f64, f64) {
        self.settings_window_size.unwrap_or(SETTINGS_WINDOW_SIZE)
    }

    /// Takes the remembered size of a read file.
    pub fn restore_settings_window_size(&mut self, size: Option<(f64, f64)>) {
        self.settings_window_size = size;
        self.attrs_changed();
    }

    /// `on` = the shell starts giving window `label` a size, `false` = it has, and the size it got was read (`observe_window_placement`). If it could not be read (minimized, or its maximize is deferred), the next size read at normal state is the one it got. Calls pair up and may overlap. `true` = it is a settings window.
    pub fn set_shell_sizing(&mut self, label: &str, on: bool) -> bool {
        let settings = self.is_settings_window(label);
        if let Some(window) = self.windows.get_mut(label) {
            let watch = &mut window.size_watch;
            if on {
                watch.given = None;
                watch.shell_sizing = watch.shell_sizing.saturating_add(1);
            } else {
                watch.shell_sizing = watch.shell_sizing.saturating_sub(1);
            }
        }
        settings
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{tree, SplitDir};

    const POP: &str = "slot-popup-1";

    fn with_settings_window() -> ViewManager {
        let mut mgr = ViewManager::new();
        let view = mgr.create_window(POP).unwrap();
        let slot = tree::first_slot_id(&mgr.snapshot(view).unwrap().layout);
        mgr.set_slot_content(view, slot, settings()).unwrap();
        mgr
    }

    fn settings() -> SlotContent {
        SlotContent::Settings {
            tab: "general".to_string(),
        }
    }

    fn normal(w: f64, h: f64) -> WindowPlacement {
        WindowPlacement {
            minimized: false,
            maximized: false,
            fullscreen: false,
            scale: 1.0,
            bounds: WindowBounds::new(100.0, 100.0, w, h),
        }
    }

    fn see(mgr: &mut ViewManager, seen: WindowPlacement) -> Option<(f64, f64)> {
        mgr.observe_window_placement(POP, seen).unwrap();
        mgr.settings_window_size()
    }

    #[test]
    fn a_settings_window_is_a_popout_with_one_tab_of_only_the_settings_slot() {
        let mut mgr = with_settings_window();
        assert!(mgr.is_settings_window(POP));
        assert!(!mgr.is_settings_window("slot-popup-9"), "not in the model");

        let main_view = mgr.windows[MAIN_WINDOW_LABEL].active;
        let slot = tree::first_slot_id(&mgr.views[&main_view].layout);
        mgr.set_slot_content(main_view, slot, settings()).unwrap();
        assert!(!mgr.is_settings_window(MAIN_WINDOW_LABEL), "docked in main");

        let second = mgr.create_tab(POP, None).unwrap();
        assert!(!mgr.is_settings_window(POP), "a second tab");
        mgr.close_tab(POP, second).unwrap();
        assert!(mgr.is_settings_window(POP));

        let view = mgr.windows[POP].active;
        let slot = tree::first_slot_id(&mgr.views[&view].layout);
        mgr.split_slot(view, slot, SplitDir::LeftRight).unwrap();
        assert!(!mgr.is_settings_window(POP), "a second slot");
    }

    #[test]
    fn the_first_size_read_and_two_pixels_beside_it_are_the_shells() {
        let mut mgr = with_settings_window();
        assert_eq!(mgr.new_settings_window_size(), SETTINGS_WINDOW_SIZE);
        // Cut to a small work area: not the size a person wants the next time.
        assert_eq!(see(&mut mgr, normal(970.0, 671.0)), None);
        assert_eq!(see(&mut mgr, normal(972.0, 669.0)), None);
        assert_eq!(mgr.new_settings_window_size(), SETTINGS_WINDOW_SIZE);
    }

    #[test]
    fn a_persons_resize_is_remembered_at_once_and_raises_the_writers_number() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        let rev = mgr.attrs_rev();
        assert_eq!(see(&mut mgr, normal(970.0, 752.5)), Some((970.0, 752.5)));
        assert_eq!(see(&mut mgr, normal(1100.0, 800.0)), Some((1100.0, 800.0)));
        assert!(mgr.attrs_rev() > rev);

        mgr.close_window(POP).unwrap();
        assert_eq!(mgr.new_settings_window_size(), (1100.0, 800.0));
    }

    #[test]
    fn a_size_brought_back_to_the_given_one_is_the_persons() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        see(&mut mgr, normal(1200.0, 750.0));
        assert_eq!(see(&mut mgr, normal(1100.0, 750.0)), Some((1100.0, 750.0)));
        assert_eq!(see(&mut mgr, normal(971.0, 750.0)), Some((971.0, 750.0)));
        assert_eq!(see(&mut mgr, normal(970.0, 750.0)), Some((970.0, 750.0)));
    }

    #[test]
    fn a_snapped_window_let_go_leaves_the_size_from_before_the_snap() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        // A snap is no maximize: both its reads are at normal state, the first with the old size.
        let at = |x, y, w, h| WindowPlacement {
            bounds: WindowBounds::new(x, y, w, h),
            ..normal(w, h)
        };
        see(&mut mgr, at(0.0, 0.0, 970.0, 750.0));
        see(&mut mgr, at(0.0, 0.0, 960.0, 1040.0));
        see(&mut mgr, at(0.0, 0.0, 960.0, 1040.0));
        assert_eq!(see(&mut mgr, normal(970.0, 750.0)), Some((970.0, 750.0)));
    }

    #[test]
    fn a_window_opened_at_the_remembered_size_and_brought_back_to_it_keeps_it() {
        let mut mgr = with_settings_window();
        mgr.restore_settings_window_size(Some((1200.0, 900.0)));
        let remembered = Some((1200.0, 900.0));
        assert_eq!(see(&mut mgr, normal(1200.0, 900.0)), remembered);
        assert_eq!(see(&mut mgr, normal(800.0, 600.0)), Some((800.0, 600.0)));
        assert_eq!(see(&mut mgr, normal(1200.0, 900.0)), remembered);
    }

    #[test]
    fn a_size_the_shell_gave_that_was_not_read_is_the_next_one_at_normal_state() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        let persons = Some((1200.0, 900.0));
        assert_eq!(see(&mut mgr, normal(1200.0, 900.0)), persons);
        let maximized = WindowPlacement {
            maximized: true,
            ..normal(1920.0, 1032.0)
        };
        see(&mut mgr, maximized);

        // Opened again where the work area is smaller, its maximize deferred: nothing is read.
        mgr.set_shell_sizing(POP, true);
        mgr.set_shell_sizing(POP, false);
        see(&mut mgr, maximized);
        assert_eq!(see(&mut mgr, normal(1200.0, 671.0)), persons);
        assert_eq!(see(&mut mgr, normal(1100.0, 671.0)), Some((1100.0, 671.0)));
    }

    #[test]
    fn what_the_shell_gives_later_is_not_a_persons_and_the_next_resize_is() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        assert!(mgr.set_shell_sizing(POP, true));
        assert_eq!(see(&mut mgr, normal(1010.0, 750.0)), None);
        assert_eq!(see(&mut mgr, normal(1010.0, 800.0)), None);
        mgr.set_shell_sizing(POP, false);
        assert_eq!(see(&mut mgr, normal(1010.0, 800.0)), None);
        assert_eq!(see(&mut mgr, normal(1000.0, 800.0)), Some((1000.0, 800.0)));
    }

    #[test]
    fn overlapping_shell_sizings_end_with_the_last() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        mgr.set_shell_sizing(POP, true);
        mgr.set_shell_sizing(POP, true);
        mgr.set_shell_sizing(POP, false);
        assert_eq!(see(&mut mgr, normal(1010.0, 800.0)), None);
        mgr.set_shell_sizing(POP, false);
        assert_eq!(see(&mut mgr, normal(900.0, 800.0)), Some((900.0, 800.0)));
    }

    #[test]
    fn a_move_to_another_scale_is_not_a_resize() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        let on = |scale, w| WindowPlacement {
            scale,
            ..normal(w, 750.0)
        };
        assert_eq!(see(&mut mgr, on(1.5, 960.0)), None);
        assert_eq!(see(&mut mgr, on(1.5, 990.0)), Some((990.0, 750.0)));
    }

    #[test]
    fn a_maximized_minimized_or_full_screen_size_is_not_remembered() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        let big = normal(1920.0, 1032.0);
        for seen in [
            WindowPlacement {
                maximized: true,
                ..big
            },
            WindowPlacement {
                minimized: true,
                ..big
            },
            WindowPlacement {
                fullscreen: true,
                ..big
            },
        ] {
            assert_eq!(see(&mut mgr, seen), None, "{seen:?}");
        }
        // Maximizing: the rectangle comes once as a normal one before the marker is set.
        see(&mut mgr, big);
        let maximized = WindowPlacement {
            maximized: true,
            ..big
        };
        assert_eq!(see(&mut mgr, maximized), None);
        assert_eq!(see(&mut mgr, normal(970.0, 750.0)), None);

        // Its minimum can be cut again between the two, for the work area it is maximized on.
        see(&mut mgr, normal(1100.0, 800.0));
        let persons = Some((1100.0, 800.0));
        see(&mut mgr, big);
        mgr.set_shell_sizing(POP, true);
        see(&mut mgr, big);
        mgr.set_shell_sizing(POP, false);
        assert_eq!(see(&mut mgr, maximized), persons);
        assert_eq!(see(&mut mgr, normal(1100.0, 800.0)), persons);
    }

    #[test]
    fn a_window_maximized_while_another_tab_is_there_comes_back_at_no_persons_size() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        let other = mgr.create_tab(POP, None).unwrap();
        let big = normal(1920.0, 1032.0);
        see(&mut mgr, big);
        see(
            &mut mgr,
            WindowPlacement {
                maximized: true,
                ..big
            },
        );
        mgr.close_tab(POP, other).unwrap();
        assert_eq!(see(&mut mgr, normal(970.0, 750.0)), None);
    }

    #[test]
    fn a_resize_while_another_tab_is_there_is_not_remembered() {
        let mut mgr = with_settings_window();
        see(&mut mgr, normal(970.0, 750.0));
        let other = mgr.create_tab(POP, None).unwrap();
        assert_eq!(see(&mut mgr, normal(1300.0, 900.0)), None);
        mgr.close_tab(POP, other).unwrap();
        assert_eq!(see(&mut mgr, normal(1300.0, 900.0)), None);
        assert_eq!(see(&mut mgr, normal(1200.0, 900.0)), Some((1200.0, 900.0)));
    }
}

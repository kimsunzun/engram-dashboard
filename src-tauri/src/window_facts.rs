//! What the shell tells a webview about its own window: the window fact `window:frame` ([`WindowFrame`] — its computation [`frame_insets`] and the emit-only-on-change [`push_frame`] over [`FrameBook`]) and the window's role ([`WindowRoleReply`]). ts-rs bakes the wire types into `src-tauri/bindings/`. Reading the window and emitting are the callers'.
//! Lock discipline: the [`FrameBook`] lock is a leaf; while holding it, take no layout lock, emit or call a window.
// ADR-0296 · TRD S21-slot-docking §3-8 · §3-9

use std::collections::HashMap;
use std::sync::Mutex;

use engram_dashboard_base::sync;
use ts_rs::TS;

use crate::layout::bands::SizeCss;
use crate::layout::geometry::Insets;
use crate::layout::zoom::zoom_factor;
use crate::layout::WindowAttrs;

/// Window fact — shell → that window's event `window:frame` (only when the value changes) · the answer of `window_frame`, pulled at mount.
///
/// - `restored`: that window's normal (restored) inner size — even while maximized it is the size before maximize. `null` if not yet known.
/// - `maximized`: is it maximized; in full screen, whether leaving gives a maximized window.
/// - `fullscreen`: does it cover its monitor — the page hides the title row then.
/// - `insets`: window frame = outer rectangle − inner rectangle (window px — divided by that window's scale factor · including the invisible resize border).
/// - `zoom`: window px per page px of that window's page (1 = 100%). `restored` and `insets` are window px: the page multiplies its own measures
///   by `zoom` before it adds them to these or sends them to the shell.
/// - `focused`: is that window the OS foreground window (for dimming the title bar — TRD S26-window-chrome §6-5). The value pushed by that window's focus event is
///   that event's value, and a pull · any other push is the OS foreground-window decision at that time — the two values may briefly disagree (unverified · S12).
/// - `caption`: the title-bar chrome shape — an OS constant, so the same for every window · throughout a run.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
// ADR-0303 — Chrome-style title bar
pub struct WindowFrame {
    pub restored: Option<SizeCss>,
    pub maximized: bool,
    // ADR-0580
    pub fullscreen: bool,
    pub insets: Insets,
    pub focused: bool,
    pub caption: CaptionChrome,
    // ADR-0578
    pub zoom: f64,
}

/// The title-bar chrome shape (TRD S26-window-chrome §3-2 · §7-11).
///
/// - `buttons`: the web draws the minimize · maximize · close buttons. False = the OS draws them (macOS's share — always true for now).
/// - `leading_inset`: the width the web leaves empty at the left of the title bar (CSS px — the OS draws buttons there · always 0 for now).
/// - `snap_overlay`: is this a build where the shell turned on the snap-layout overlay — only when true does the web report the maximize-button rectangle (only a build made with the shell feature
///   `snap-overlay` is true · off by default · §8-4).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize, TS)]
#[ts(export)]
pub struct CaptionChrome {
    pub buttons: bool,
    pub leading_inset: f64,
    pub snap_overlay: bool,
}

// ── Window fact `window:frame` (TRD S21-slot-docking §3-8) ──────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameGeom {
    pub outer_pos: (i32, i32),
    pub outer_size: (u32, u32),
    pub inner_pos: (i32, i32),
    pub inner_size: (u32, u32),
    pub scale: f64,
}

/// Window frame = outer rectangle − inner rectangle (per side · window px — divided by that window's scale factor, whatever its zoom). `window:frame`'s `insets` and the new-window placement's `inset_dip` (`tab_drop::source_frame`) use this. `None` if the scale factor is not a finite positive number.
// TRD S21-slot-docking §3-5 · §3-8
pub fn frame_insets(g: &FrameGeom) -> Option<Insets> {
    if !(g.scale.is_finite() && g.scale > 0.0) {
        return None;
    }
    let (ox, oy) = (f64::from(g.outer_pos.0), f64::from(g.outer_pos.1));
    let (ow, oh) = (f64::from(g.outer_size.0), f64::from(g.outer_size.1));
    let (ix, iy) = (f64::from(g.inner_pos.0), f64::from(g.inner_pos.1));
    let (iw, ih) = (f64::from(g.inner_size.0), f64::from(g.inner_size.1));
    Some(Insets {
        t: (iy - oy) / g.scale,
        r: (ox + ow - (ix + iw)) / g.scale,
        b: (oy + oh - (iy + ih)) / g.scale,
        l: (ix - ox) / g.scale,
    })
}

pub(crate) const NO_INSETS: Insets = Insets {
    t: 0.0,
    r: 0.0,
    b: 0.0,
    l: 0.0,
};

pub fn window_frame(seen: &FrameSeen, insets: Insets) -> WindowFrame {
    WindowFrame {
        restored: seen.attrs.bounds.map(|b| SizeCss { w: b.w(), h: b.h() }),
        maximized: seen.attrs.maximized,
        fullscreen: seen.fullscreen,
        insets,
        focused: seen.focused,
        caption: seen.caption,
        zoom: zoom_factor(seen.attrs.zoom_level),
    }
}

/// One window as read now — `minimized` · `fullscreen` · `geom` are getters (read holding no lock), `attrs` is that window's model value, `focused` is that window's focus event value or the OS foreground-window decision, `caption` is an OS constant (TRD S26-window-chrome §6-5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameSeen {
    pub minimized: bool,
    pub fullscreen: bool,
    pub attrs: WindowAttrs,
    pub geom: Option<FrameGeom>,
    pub focused: bool,
    pub caption: CaptionChrome,
}

/// The last `window:frame` emitted per window — emitted only when the value changes. Leaf lock. A closed window's entry is deleted by [`FrameBook::forget`].
#[derive(Debug, Default)]
pub struct FrameBook {
    last: Mutex<HashMap<String, WindowFrame>>,
}

impl FrameBook {
    fn last(&self, label: &str) -> Option<WindowFrame> {
        sync::lock(&self.last).get(label).copied()
    }

    /// Forget that window's last value after it vanishes — a restored popout reopens with its saved label, and a left entry would suppress the first value when it equals the old window's.
    pub fn forget(&self, label: &str) {
        sync::lock(&self.last).remove(label);
    }
}

/// Called after the placement-recording path (`Moved` · `Resized` · the window port's `record_placement`) wrote to the model, and by that window's focus event (`Focused`): only when that window's value (the front window included) differs from the last emitted, it calls `emit` once after releasing the table lock. While minimized or when the geometry could not be read it neither emits nor records (a getter while minimized gives an off-screen value). The burst of `Moved` while dragging a title bar has the same value and is not emitted.
// TRD S21-slot-docking §3-8 · TRD S26-window-chrome §6-5
pub fn push_frame(book: &FrameBook, label: &str, seen: FrameSeen, emit: impl FnOnce(&WindowFrame)) {
    if seen.minimized {
        return;
    }
    let Some(insets) = seen.geom.as_ref().and_then(frame_insets) else {
        return;
    };
    let frame = window_frame(&seen, insets);
    let changed = {
        let mut last = sync::lock(&book.last);
        let changed = last.get(label) != Some(&frame);
        if changed {
            last.insert(label.to_owned(), frame);
        }
        changed
    }; // ← table lock dropped
    if changed {
        emit(&frame);
    }
}

/// The answer of `window_frame`, pulled at mount — restored size · maximize are model values, the frame is computed with the current getters. While minimized or when geometry could not be read it carries the last frame emitted for that window (0 if none). Not recorded in the table.
pub fn pull_frame(book: &FrameBook, label: &str, seen: FrameSeen) -> WindowFrame {
    let fresh = if seen.minimized {
        None
    } else {
        seen.geom.as_ref().and_then(frame_insets)
    };
    let insets = fresh
        .or_else(|| book.last(label).map(|f| f.insets))
        .unwrap_or(NO_INSETS);
    window_frame(&seen, insets)
}

// ── Window role (TRD S21-slot-docking §3-9) ──────────────────────────

/// Current role of the calling window (the answer of `window_role`).
///
/// - `model`: a window of the tab model — drawn normally.
/// - `spare`: a window of the spare window pool (hidden spare window) — drawn in waiting mode (empty frame · 0-tab self-close off · no drag-in retry ·
///   measurement reports as they are). The change to normal mode after that is announced by `spare:adopted`.
/// - `unknown`: in neither the tab model nor the pool (a popout the model deleted first on a close request · a prewarmed window that the shell removes from the pool and closes because it could not set up listening for `spare:adopted`
///   (`adoptable: false`), etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum WindowRole {
    Model,
    Spare,
    Unknown,
}

/// The answer of `window_role`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, TS)]
#[ts(export)]
pub struct WindowRoleReply {
    pub role: WindowRole,
    /// If it is `model` and a window waiting to be shown after adoption, that adoption number (I26 — a page that missed `spare:adopted` announces first paint with this number).
    /// Otherwise `null`.
    pub generation: Option<u32>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::layout::{WindowBounds, MAIN_WINDOW_LABEL};
    use crate::tab_drop::plan::SourceFrame;
    use crate::tab_drop::source_frame;

    const MAIN: &str = MAIN_WINDOW_LABEL;

    #[test]
    fn the_window_frame_spells_the_wire_names() {
        assert_eq!(
            serde_json::to_value(WindowFrame {
                restored: Some(SizeCss { w: 640.0, h: 480.0 }),
                maximized: true,
                fullscreen: true,
                insets: Insets {
                    t: 31.0,
                    r: 8.0,
                    b: 8.0,
                    l: 8.0
                },
                focused: true,
                caption: CaptionChrome {
                    buttons: true,
                    leading_inset: 0.0,
                    snap_overlay: false,
                },
                zoom: 1.2,
            })
            .unwrap(),
            json!({
                "restored": { "w": 640.0, "h": 480.0 }, "maximized": true, "fullscreen": true,
                "insets": { "t": 31.0, "r": 8.0, "b": 8.0, "l": 8.0 },
                "focused": true,
                "caption": { "buttons": true, "leading_inset": 0.0, "snap_overlay": false },
                "zoom": 1.2,
            })
        );
    }

    // Words the webview (`spareMode.ts`) reads — if only one side changes, the spare window is silently drawn in normal mode.
    #[test]
    fn the_role_reply_carries_snake_case_words_and_the_adoption_number() {
        for (role, word) in [
            (WindowRole::Model, "model"),
            (WindowRole::Spare, "spare"),
            (WindowRole::Unknown, "unknown"),
        ] {
            assert_eq!(
                serde_json::to_value(WindowRoleReply {
                    role,
                    generation: None
                })
                .unwrap(),
                json!({ "role": word, "generation": null })
            );
        }
        assert_eq!(
            serde_json::to_value(WindowRoleReply {
                role: WindowRole::Model,
                generation: Some(3)
            })
            .unwrap(),
            json!({ "role": "model", "generation": 3 })
        );
    }

    // ── ⑥ `window:frame` ───────────────────────────────────────────────────────

    // Outer (100, 50) 816 × 639 · inner (108, 81) 800 × 600 — frame = top 31 · the rest 8.
    const GEOM: FrameGeom = FrameGeom {
        outer_pos: (100, 50),
        outer_size: (816, 639),
        inner_pos: (108, 81),
        inner_size: (800, 600),
        scale: 1.0,
    };

    fn attrs(maximized: bool) -> WindowAttrs {
        WindowAttrs {
            theme: None,
            bounds: WindowBounds::new(100.0, 50.0, 800.0, 600.0),
            maximized,
            zoom_level: 0,
        }
    }

    const CAPTION: CaptionChrome = CaptionChrome {
        buttons: true,
        leading_inset: 0.0,
        snap_overlay: false,
    };

    fn seen(maximized: bool, geom: Option<FrameGeom>) -> FrameSeen {
        FrameSeen {
            minimized: false,
            fullscreen: false,
            attrs: attrs(maximized),
            geom,
            focused: false,
            caption: CAPTION,
        }
    }

    #[test]
    fn frame_insets_are_outer_minus_inner_divided_by_the_scale() {
        assert_eq!(
            frame_insets(&GEOM),
            Some(Insets {
                t: 31.0,
                r: 8.0,
                b: 8.0,
                l: 8.0
            })
        );
        let scaled = FrameGeom {
            outer_pos: (0, 0),
            outer_size: (1020, 799),
            inner_pos: (10, 39),
            inner_size: (1000, 750),
            scale: 1.25,
        };
        assert_eq!(
            frame_insets(&scaled),
            Some(Insets {
                t: 31.2,
                r: 8.0,
                b: 8.0,
                l: 8.0
            })
        );
        for bad in [0.0, -1.0, f64::NAN] {
            assert_eq!(frame_insets(&FrameGeom { scale: bad, ..GEOM }), None);
        }
    }

    #[test]
    fn the_frame_goes_out_only_when_it_changes() {
        let book = FrameBook::default();
        let mut sent = Vec::new();
        let mut push = |s: FrameSeen| push_frame(&book, MAIN, s, |f| sent.push(*f));
        push(seen(false, Some(GEOM)));
        // The burst of `Moved` while moving by the title bar — size · frame · maximize are the same.
        for x in 0..5 {
            push(seen(
                false,
                Some(FrameGeom {
                    outer_pos: (100 + x, 50),
                    inner_pos: (108 + x, 81),
                    ..GEOM
                }),
            ));
        }
        push(seen(true, Some(GEOM)));
        push(seen(true, Some(GEOM)));
        let thicker = FrameGeom {
            inner_pos: (110, 81),
            outer_size: (820, 639),
            ..GEOM
        };
        push(seen(true, Some(thicker)));
        assert_eq!(
            sent,
            [
                window_frame(&seen(false, None), frame_insets(&GEOM).unwrap()),
                window_frame(&seen(true, None), frame_insets(&GEOM).unwrap()),
                window_frame(&seen(true, None), frame_insets(&thicker).unwrap()),
            ]
        );
        assert_eq!(sent[0].restored, Some(SizeCss { w: 800.0, h: 600.0 }));
    }

    // If the front window changes it is emitted even if the other fields are the same — a burst of focus events with the same value is not emitted (TRD S26-window-chrome §6-5).
    #[test]
    fn a_focus_change_alone_sends_the_frame_once() {
        let book = FrameBook::default();
        let mut sent = Vec::new();
        let focused = |on: bool| FrameSeen {
            focused: on,
            ..seen(false, Some(GEOM))
        };
        for on in [false, true, true, false, false] {
            push_frame(&book, MAIN, focused(on), |f| sent.push(f.focused));
        }
        assert_eq!(sent, [false, true, false]);
        assert_eq!(
            pull_frame(&book, MAIN, focused(true)).caption,
            CAPTION,
            "a pull carries the chrome shape too"
        );
    }

    #[test]
    fn a_forgotten_window_sends_its_first_frame_again_and_others_are_kept() {
        let book = FrameBook::default();
        let mut sent = Vec::new();
        for label in ["slot-popup-1", MAIN] {
            push_frame(&book, label, seen(false, Some(GEOM)), |_| sent.push(label));
        }
        book.forget("slot-popup-1");
        // A restored popout is reopened with the same label — it is emitted even if the first value equals the old window's value.
        for label in ["slot-popup-1", MAIN] {
            push_frame(&book, label, seen(false, Some(GEOM)), |_| sent.push(label));
        }
        assert_eq!(sent, ["slot-popup-1", MAIN, "slot-popup-1"]);
        assert_eq!(
            pull_frame(&book, "slot-popup-1", seen(false, None)).insets,
            frame_insets(&GEOM).unwrap()
        );
        book.forget("slot-popup-1");
        assert_eq!(
            pull_frame(&book, "slot-popup-1", seen(false, None)).insets,
            NO_INSETS,
            "a pull of a forgotten window has frame 0"
        );
    }

    // ADR-0578: the restored size and the insets are window px, whatever the zoom.
    #[test]
    fn a_zoom_step_goes_out_with_the_factor_and_leaves_the_window_pixels_alone() {
        let book = FrameBook::default();
        let plain = window_frame(&seen(false, Some(GEOM)), frame_insets(&GEOM).unwrap());
        for (level, zoom) in [(-3, 0.5787), (-1, 0.8333), (0, 1.0), (1, 1.2), (6, 2.9860)] {
            let zoomed = FrameSeen {
                attrs: WindowAttrs {
                    zoom_level: level,
                    ..attrs(false)
                },
                ..seen(false, Some(GEOM))
            };
            let mut sent = Vec::new();
            for _ in 0..2 {
                push_frame(&book, MAIN, zoomed, |f| sent.push(*f));
            }
            assert_eq!(sent.len(), 1, "level {level} goes out once");
            assert!(
                (sent[0].zoom - zoom).abs() < 1e-4,
                "{level}: {}",
                sent[0].zoom
            );
            assert_eq!(
                WindowFrame {
                    zoom: plain.zoom,
                    ..sent[0]
                },
                plain
            );
            assert_eq!(pull_frame(&book, MAIN, zoomed), sent[0]);
        }
    }

    // ADR-0580: the page is told of both ends, and that leaving gives a maximized window.
    #[test]
    fn full_screen_goes_out_with_the_window_there_was_before_it() {
        let book = FrameBook::default();
        let at = |fullscreen| FrameSeen {
            fullscreen,
            ..seen(true, Some(GEOM))
        };
        let mut sent = Vec::new();
        for on in [false, true, true, false] {
            push_frame(&book, MAIN, at(on), |f| sent.push(*f));
        }
        let facts: Vec<_> = sent
            .iter()
            .map(|f| (f.fullscreen, f.maximized, f.restored))
            .collect();
        let restored = Some(SizeCss { w: 800.0, h: 600.0 });
        assert_eq!(
            facts,
            [
                (false, true, restored),
                (true, true, restored),
                (false, true, restored)
            ]
        );
        assert!(pull_frame(&book, MAIN, at(true)).fullscreen);
    }

    #[test]
    fn no_frame_goes_out_while_minimized_or_unreadable() {
        let book = FrameBook::default();
        let mut sent = 0;
        let minimized = FrameSeen {
            minimized: true,
            ..seen(false, Some(GEOM))
        };
        push_frame(&book, MAIN, minimized, |_| sent += 1);
        push_frame(&book, MAIN, seen(false, None), |_| sent += 1);
        assert_eq!(sent, 0);
        // It was not recorded either — the first value after it is released is emitted.
        push_frame(&book, MAIN, seen(false, Some(GEOM)), |_| sent += 1);
        assert_eq!(sent, 1);
        // A value that could not be read during minimize does not change the table, so after release the same value is not emitted again.
        push_frame(&book, MAIN, minimized, |_| sent += 1);
        push_frame(&book, MAIN, seen(false, Some(GEOM)), |_| sent += 1);
        assert_eq!(sent, 1);
    }

    #[test]
    fn the_frame_is_emitted_outside_the_table_lock_and_per_window() {
        let book = FrameBook::default();
        let mut sent = Vec::new();
        for label in [MAIN, "slot-popup-1"] {
            push_frame(&book, label, seen(false, Some(GEOM)), |_| {
                assert!(
                    book.last.try_lock().is_ok(),
                    "emitted after the table lock is released"
                );
                sent.push(label);
            });
        }
        assert_eq!(
            sent,
            [MAIN, "slot-popup-1"],
            "counted separately per window"
        );
    }

    #[test]
    fn the_pull_answers_the_model_values_with_fresh_insets_and_does_not_touch_the_table() {
        let book = FrameBook::default();
        assert_eq!(
            pull_frame(&book, MAIN, seen(true, Some(GEOM))),
            WindowFrame {
                restored: Some(SizeCss { w: 800.0, h: 600.0 }),
                maximized: true,
                fullscreen: false,
                insets: frame_insets(&GEOM).unwrap(),
                focused: false,
                caption: CAPTION,
                zoom: 1.0,
            }
        );
        let unknown = FrameSeen {
            attrs: WindowAttrs::default(),
            ..seen(false, Some(GEOM))
        };
        assert_eq!(pull_frame(&book, MAIN, unknown).restored, None);
        // While minimized · unreadable = the last frame emitted (0 if none).
        let minimized = FrameSeen {
            minimized: true,
            ..seen(false, Some(GEOM))
        };
        assert_eq!(pull_frame(&book, MAIN, minimized).insets, NO_INSETS);
        let mut sent = 0;
        push_frame(&book, MAIN, seen(false, Some(GEOM)), |_| sent += 1);
        assert_eq!(
            pull_frame(&book, MAIN, minimized).insets,
            frame_insets(&GEOM).unwrap()
        );
        assert_eq!(
            pull_frame(&book, MAIN, seen(false, None)).insets,
            frame_insets(&GEOM).unwrap()
        );
        // A pull does not change the table — even after pulling a different value, a push of the same value is not emitted.
        let _ = pull_frame(&book, MAIN, seen(true, Some(GEOM)));
        push_frame(&book, MAIN, seen(false, Some(GEOM)), |_| sent += 1);
        assert_eq!(sent, 1);
    }

    #[test]
    fn the_new_window_inset_and_the_pushed_frame_insets_come_from_one_function() {
        let book = FrameBook::default();
        let mut pushed = None;
        push_frame(&book, MAIN, seen(false, Some(GEOM)), |f| {
            pushed = Some(f.insets)
        });
        let source = source_frame(Some(&GEOM));
        assert_eq!(Some(source.insets), pushed);
        assert_eq!(source.scale, GEOM.scale);
        assert_eq!(
            source_frame(None),
            SourceFrame {
                insets: NO_INSETS,
                scale: 1.0
            }
        );
    }
}

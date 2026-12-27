//! The one finish of every window the PC builds ([`finish`]): the webview environment (`WebviewEnv::finish`), then the caption styling — a window built past it keeps the OS frame.
//! - Caption styling: on an OS where the app draws the title bar · window buttons (platform `drawn_buttons` of `window::caption_style`) the OS frame (title bar · buttons) is lifted: `decorations(false)` · `shadow(true)` (TRD S26-window-chrome §8-1) — in one place, not per window, and not in the window declaration of `tauri.conf.json` (this module's test looks at the config).
// ADR-0054 · ADR-0303

use engram_dashboard_platform::window::{self as os, CaptionStyle};
use tauri::{Manager, Runtime, WebviewWindowBuilder};

use crate::webview_env::{Backdrop, WebviewEnv};

/// [`WebviewEnv::finish`], then the caption styling (module header) — all window-creating code of the PC passes here before `build()`.
pub(crate) fn finish<'a, R: Runtime, M: Manager<R>>(
    env: &WebviewEnv,
    builder: WebviewWindowBuilder<'a, R, M>,
    backdrop: Backdrop,
) -> WebviewWindowBuilder<'a, R, M> {
    style(env.finish(builder, backdrop), os::caption_style())
}

// What the styling attaches — a real builder has no way to read back what was attached, so the test uses a fake builder to see what was attached.
trait FrameOptions: Sized {
    fn decorated(self, on: bool) -> Self;
    fn shadowed(self, on: bool) -> Self;
}

impl<'a, R: Runtime, M: Manager<R>> FrameOptions for WebviewWindowBuilder<'a, R, M> {
    fn decorated(self, on: bool) -> Self {
        self.decorations(on)
    }

    // Keep the shadow · rounded corners · 1 px border on a borderless window (Windows 11 — the look is QA S10). tao puts an invisible resize border around it (tao 0.35.3 `WM_NCCALCSIZE` · `calculate_insets_for_dpi`).
    fn shadowed(self, on: bool) -> Self {
        self.shadow(on)
    }
}

fn style<B: FrameOptions>(builder: B, caption: CaptionStyle) -> B {
    // An OS where the app does not draw buttons (macOS's share — none for now) leaves the OS frame as is (TRD S26-window-chrome §7-11).
    // ADR-0303
    if caption.drawn_buttons {
        builder.decorated(false).shadowed(true)
    } else {
        builder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Attached {
        Decorations(bool),
        Shadow(bool),
    }

    #[derive(Default)]
    struct Recorder(Vec<Attached>);

    impl FrameOptions for Recorder {
        fn decorated(mut self, on: bool) -> Self {
            self.0.push(Attached::Decorations(on));
            self
        }

        fn shadowed(mut self, on: bool) -> Self {
            self.0.push(Attached::Shadow(on));
            self
        }
    }

    /// An OS where the app draws window buttons (every OS for now — platform `caption_style`).
    const DRAWN: CaptionStyle = CaptionStyle {
        drawn_buttons: true,
        leading_inset: 0.0,
    };

    /// Lift the OS frame and keep the shadow (TRD S26-window-chrome §8-1).
    fn frameless() -> [Attached; 2] {
        [Attached::Decorations(false), Attached::Shadow(true)]
    }

    /// If the app draws window buttons, lift the OS frame and keep the shadow; an OS that does not (macOS's share — none for now) leaves it as is (TRD S26-window-chrome §7-11 · §8-1).
    #[test]
    fn the_os_frame_is_dropped_only_where_the_app_draws_the_caption_buttons() {
        let drawn = style(Recorder::default(), DRAWN).0;
        assert_eq!(
            drawn,
            frameless(),
            "the shadow is left after the frame is removed"
        );

        let native = CaptionStyle {
            drawn_buttons: false,
            leading_inset: 72.0,
        };
        let kept = style(Recorder::default(), native).0;
        assert!(kept.is_empty(), "{kept:?}");
    }

    /// The OS frame is decided in one place, the finishing step — a config window declaration writing `decorations` · `shadow` would make two sources (TRD S26-window-chrome §8-1). Config JSON cannot carry comments, so the reason is here.
    #[test]
    fn config_windows_leave_the_os_frame_to_finish() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../tauri.conf.json")).unwrap();
        for value in conf["app"]["windows"].as_array().unwrap() {
            for key in ["decorations", "shadow"] {
                assert!(
                    value.get(key).is_none(),
                    "window {} key {key}",
                    value["label"]
                );
            }
        }
    }
}

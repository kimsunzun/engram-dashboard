//! The screen theme as a value ([`UiTheme`]) — its spelling and the window background that goes with it. Which window has which theme = `crate::theme`.

/// The screen theme — the three values are all there is.
///
/// ★Do not remove `EInk`★: e-ink is not a brightness variant but a separate intent that **neutralizes color**, so it does not
/// fold into dark/light (ADR-0062).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTheme {
    Dark,
    Light,
    EInk,
}

impl UiTheme {
    pub const ALL: [UiTheme; 3] = [UiTheme::Dark, UiTheme::Light, UiTheme::EInk];

    /// The string the frontend sets as is into `data-theme` of `document.documentElement`.
    ///
    /// ★It must have the **same spelling** as the `:root[data-theme='…']` selectors in `src/styles/theme.css`★ — if they diverge, the styles
    /// simply do not attach without a single error, and from the screen alone you cannot tell whether the spelling is wrong or the file was not read.
    pub const fn as_wire(self) -> &'static str {
        match self {
            UiTheme::Dark => "dark",
            UiTheme::Light => "light",
            UiTheme::EInk => "e-ink",
        }
    }

    /// The inverse of [`Self::as_wire`] — accepts only those three spellings (case-sensitive).
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw {
            "dark" => Some(UiTheme::Dark),
            "light" => Some(UiTheme::Light),
            "e-ink" => Some(UiTheme::EInk),
            _ => None,
        }
    }

    /// The color (RGB) the shell paints on the window · webview background — the color seen before the page is first painted (`webview_env::Backdrop`).
    ///
    /// ★It must be the same value as that theme's `--bg` in `src/styles/theme.css` (the page background — `html, body, #root` in `src/index.css`)★ —
    /// if they diverge, the background is seen to change once when the window appears. This module's test reads that file and puts them side by side.
    pub const fn page_background(self) -> (u8, u8, u8) {
        match self {
            UiTheme::Dark => (0x1f, 0x1f, 0x1f),
            UiTheme::Light => (0xff, 0xff, 0xff),
            UiTheme::EInk => (0xff, 0xff, 0xff),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All three values must stay alive — if e-ink is folded into dark/light, that theme's intent (neutralizing color) disappears (ADR-0062).
    #[test]
    fn every_theme_name_round_trips() {
        for (raw, expected) in [
            ("dark", UiTheme::Dark),
            ("light", UiTheme::Light),
            ("e-ink", UiTheme::EInk),
        ] {
            assert_eq!(UiTheme::from_wire(raw), Some(expected));
            // The spelling the frontend sets in `data-theme` = the selectors of `src/styles/theme.css`.
            assert_eq!(expected.as_wire(), raw);
        }
    }

    /// A theme only one side knows gets no colours in the page or cannot be chosen.
    #[test]
    fn the_theme_names_of_the_page_are_the_variants_of_this_enum() {
        // `ALL` is written by hand, so its length is held against the enum itself.
        let variants = include_str!("ui_theme.rs")
            .split_once("pub enum UiTheme {")
            .and_then(|(_, rest)| rest.split_once('}'))
            .map(|(body, _)| body.lines().filter(|l| l.trim().ends_with(',')).count());
        assert_eq!(variants, Some(UiTheme::ALL.len()));

        let names = UiTheme::ALL
            .map(|theme| format!("'{}'", theme.as_wire()))
            .join(", ");
        assert!(
            include_str!("../../src/store/themeStore.ts")
                .contains(&format!("export const THEME_NAMES = [{names}] as const")),
            "THEME_NAMES in src/store/themeStore.ts is not [{names}]"
        );
    }

    #[test]
    fn the_page_background_is_the_themes_bg_token_in_theme_css() {
        let css = include_str!("../../src/styles/theme.css");
        for theme in UiTheme::ALL {
            let selector = format!(":root[data-theme='{}']", theme.as_wire());
            let token = css
                .lines()
                .filter(|line| line.starts_with(&selector))
                .find_map(|line| line.split("--bg:").nth(1))
                .and_then(|rest| rest.split(';').next())
                .unwrap_or_else(|| panic!("no --bg in the {selector} block"))
                .trim();
            let (r, g, b) = theme.page_background();
            assert_eq!(
                token.to_ascii_lowercase(),
                format!("#{r:02x}{g:02x}{b:02x}"),
                "{selector}"
            );
        }
    }
}

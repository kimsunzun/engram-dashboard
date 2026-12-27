//! Which characters of an upstream string must not be shown on screen as they are.
//!
//! ★No tool moving an upstream string into logs · [`super::ProbeError`] messages is placed here★ — upstream messages may carry account
//!   information. The only path carrying an error message's original text is [`super::UpstreamText`] (a dedicated field that cannot be
//!   printed to logs).

/// Characters that must not be shown on screen as is — control characters (including `\n` · `\t` · ESC) + [`is_invisible_format`]. The
/// original-text field replaces them with a blank or U+FFFD so it stays traceable (rule = [`super::UpstreamText::new`]).
pub(super) fn is_unprintable(c: char) -> bool {
    c.is_control() || is_invisible_format(c)
}

/// Unicode general category Cf (format — bidirectional overrides · zero-width characters · tags etc.) + line/paragraph separators
///   (U+2028·U+2029).
/// ★A hand-carried table because std has no category API★ — all of Unicode 16.0's Cf (checked against Python `unicodedata` 16.0.0,
///   2026-09-27). Characters added to Cf later are not filtered.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061C}'
            | '\u{06DD}'
            | '\u{070F}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08E2}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{110BD}'
            | '\u{110CD}'
            | '\u{13430}'..='\u{1343F}'
            | '\u{1BCA0}'..='\u{1BCA3}'
            | '\u{1D173}'..='\u{1D17A}'
            | '\u{E0001}'
            | '\u{E0020}'..='\u{E007F}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_and_invisible_format_characters_are_unprintable() {
        for hidden in [
            '\u{7}',
            '\n',
            '\u{202E}',
            '\u{202A}',
            '\u{2066}',
            '\u{2069}',
            '\u{061C}',
            '\u{200B}',
            '\u{200D}',
            '\u{200F}',
            '\u{2060}',
            '\u{2064}',
            '\u{FEFF}',
            '\u{00AD}',
            '\u{E0041}',
            '\u{2028}',
            '\u{2029}',
        ] {
            assert!(is_unprintable(hidden), "{hidden:?}");
        }
        // Just outside the range is not filtered.
        for plain in ['\u{2027}', '\u{2030}', '\u{2065}', '\u{E0080}', '·'] {
            assert!(!is_unprintable(plain), "{plain:?}");
        }
    }
}

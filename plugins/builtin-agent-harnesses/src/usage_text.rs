//! Tools a usage parser uses on upstream values. The upstream-text rule is also the host's (the agent crate's
//! `usage/{detail,text}.rs`, with base `logging::mask_secrets`), which may apply it to an upstream text again; masking,
//! replacing and truncating are idempotent.
// ADR-0255

/// Character bound of one upstream text.
const UPSTREAM_MAX_CHARS: usize = 200;

/// Decimal places carried in the usage-rate field (10^4 = fourth place) — 0–1 × 100 attaches binary error.
const PCT_SCALE: f64 = 10_000.0;

/// Upper bound of epoch seconds accepted as a reset time — 9999-12-31T23:59:59Z.
const MAX_EPOCH_SECS: i64 = 253_402_300_799;

/// An upstream text as it may be shown: token shapes masked first (so a token straddling the bound is still seen whole),
/// then whitespace-class control characters turned into one blank and every other unprintable character into U+FFFD,
/// then cut to 200 characters.
pub fn upstream_text(text: &str) -> String {
    mask_secrets(text)
        .chars()
        .map(|c| match c {
            c if !is_unprintable(c) => c,
            c if c.is_whitespace() => ' ',
            _ => '\u{FFFD}',
        })
        .take(UPSTREAM_MAX_CHARS)
        .collect()
}

/// `None` if blank ([`str::trim`]), otherwise [`upstream_text`].
pub fn non_blank_upstream_text(text: &str) -> Option<String> {
    (!text.trim().is_empty()).then(|| upstream_text(text))
}

/// External string → display field value: trimmed, `None` if empty or holding an unprintable character, cut to
/// `max_chars` characters.
pub fn display_text(text: &str, max_chars: usize) -> Option<String> {
    let text = text.trim();
    if text.is_empty() || text.chars().any(is_unprintable) {
        return None;
    }
    Some(text.chars().take(max_chars).collect())
}

/// Whether `piece` is at a word head in `text` (the preceding character is not ASCII alphanumeric); with `whole` the
/// end must be a word boundary too. Case is compared as is.
pub fn has_word(text: &str, piece: &str, whole: bool) -> bool {
    text.match_indices(piece).any(|(at, _)| {
        let before = text.get(..at).and_then(|head| head.chars().next_back());
        let after = text
            .get(at + piece.len()..)
            .and_then(|tail| tail.chars().next());
        !before.is_some_and(|c| c.is_ascii_alphanumeric())
            && !(whole && after.is_some_and(|c| c.is_ascii_alphanumeric()))
    })
}

/// Usage rate already in 0–100 units → field value: non-finite → `None`, clamped to [0, 100], rounded to the fourth
/// decimal place, `-0` folded to `0`.
pub fn used_pct_from_percent(percent: f64) -> Option<f64> {
    if !percent.is_finite() {
        return None;
    }
    let rounded = (percent.clamp(0.0, 100.0) * PCT_SCALE).round() / PCT_SCALE;
    Some(if rounded == 0.0 { 0.0 } else { rounded })
}

/// Epoch seconds → reset-time field value: 1970 and below and above [`MAX_EPOCH_SECS`] → `None` (0 is a common
/// "no value" placeholder).
pub fn resets_at_from_epoch_secs(secs: i64) -> Option<i64> {
    (1..=MAX_EPOCH_SECS).contains(&secs).then_some(secs)
}

/// Control characters plus the invisible format characters (Unicode 16.0 general category Cf and U+2028 · U+2029).
fn is_unprintable(c: char) -> bool {
    c.is_control() || is_invisible_format(c)
}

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

/// The token shapes base `logging::mask_secrets` masks, matched the way its two regexes match (leftmost first, each
/// match replaced, the scan going on after it): `Bearer\s+\S{10,}` → `Bearer ***`, then
/// `sk-(?:proj-)?[A-Za-z0-9_-]{20,}` · `AKIA[A-Z0-9]{16}` · `(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{36}` ·
/// `github_pat_[A-Za-z0-9_]{20,}` · `AIza[0-9A-Za-z_-]{35}` → `***`.
fn mask_secrets(text: &str) -> String {
    let step1 = replace_matches(text, "Bearer ***", bearer_at);
    replace_matches(&step1, "***", key_at)
}

/// `text` with every match `matcher` finds (it answers the match end for a start, or `None`) replaced by `with`.
fn replace_matches(text: &str, with: &str, matcher: fn(&str) -> Option<usize>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    'scan: while !rest.is_empty() {
        for (at, _) in rest.char_indices() {
            if let Some(len) = matcher(&rest[at..]) {
                out.push_str(&rest[..at]);
                out.push_str(with);
                rest = &rest[at + len..];
                continue 'scan;
            }
        }
        out.push_str(rest);
        break;
    }
    out
}

/// `Bearer\s+\S{10,}` at the start of `text`: the match length.
fn bearer_at(text: &str) -> Option<usize> {
    let after = text.strip_prefix("Bearer")?;
    let spaces: usize = after
        .chars()
        .take_while(|c| c.is_whitespace())
        .map(char::len_utf8)
        .sum();
    if spaces == 0 {
        return None;
    }
    let word = &after[spaces..];
    let chars = word.chars().take_while(|c| !c.is_whitespace()).count();
    if chars < 10 {
        return None;
    }
    let bytes: usize = word
        .chars()
        .take_while(|c| !c.is_whitespace())
        .map(char::len_utf8)
        .sum();
    Some("Bearer".len() + spaces + bytes)
}

/// The key alternation at the start of `text`: the match length. A fixed-width shape reads at most its width: reading
/// the whole run instead made a text of repeated heads (`AKIAAKIA…`) quadratic — and fuel traps count toward
/// disabling the plugin.
fn key_at(text: &str) -> Option<usize> {
    let run = |s: &str, ok: fn(u8) -> bool| s.bytes().take_while(|&b| ok(b)).count();
    let run_of = |s: &str, ok: fn(u8) -> bool, width: usize| {
        s.bytes().take(width).take_while(|&b| ok(b)).count() == width
    };
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let alnum = |b: u8| b.is_ascii_alphanumeric();
    let upper_digit = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit();
    let alnum_underscore = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    // `(?:proj-)?` adds nothing: `proj-` is inside the class, so the run after `sk-` decides.
    if let Some(rest) = text.strip_prefix("sk-") {
        let n = run(rest, word);
        return (n >= 20).then_some(3 + n);
    }
    if let Some(rest) = text.strip_prefix("AKIA") {
        return run_of(rest, upper_digit, 16).then_some(4 + 16);
    }
    for head in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        if let Some(rest) = text.strip_prefix(head) {
            return run_of(rest, alnum, 36).then_some(head.len() + 36);
        }
    }
    if let Some(rest) = text.strip_prefix("github_pat_") {
        let n = run(rest, alnum_underscore);
        return (n >= 20).then_some(11 + n);
    }
    if let Some(rest) = text.strip_prefix("AIza") {
        return run_of(rest, word, 35).then_some(4 + 35);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_shapes_are_masked_like_the_host_masks_them() {
        assert_eq!(
            upstream_text(
                "denied for sk-ant-abcdefghijklmnopqrstuvwxyz0123 with Bearer abcdefghijklmnop"
            ),
            "denied for *** with Bearer ***"
        );
        assert_eq!(
            mask_secrets("sk-short and Bearer short"),
            "sk-short and Bearer short"
        );
        assert_eq!(
            mask_secrets(&format!("x AKIA{}Z", "A".repeat(16))),
            "x ***Z"
        );
        assert_eq!(mask_secrets(&format!("ghp_{}", "a".repeat(40))), "***aaaa");
        assert_eq!(
            mask_secrets(&format!("github_pat_{}", "a_".repeat(12))),
            "***"
        );
        assert_eq!(mask_secrets(&format!("AIza{}!", "-".repeat(35))), "***!");
        assert_eq!(mask_secrets("Bearer\t0123456789 tail"), "Bearer *** tail");
    }

    /// Long runs of repeated fixed-width key heads mask to the exact expected text. On the host this checks the result,
    /// not the running time.
    #[test]
    fn long_runs_of_repeated_key_heads_mask_exactly() {
        assert_eq!(mask_secrets(&"AKIA".repeat(50_000)), "***".repeat(10_000));
        // `AIza` + 35 word chars = 39; the next head starts one char later, so each match leaves one `a`.
        assert_eq!(mask_secrets(&"AIza".repeat(100_000)), "***a".repeat(10_000));
    }

    #[test]
    fn a_secret_straddling_the_cap_is_masked_before_the_cut() {
        let head = "x".repeat(UPSTREAM_MAX_CHARS - 10);
        let text = upstream_text(&format!("{head} sk-abcdefghijklmnopqrstuvwxyz"));
        assert!(text.ends_with("***"), "{text}");
    }

    #[test]
    fn unprintable_characters_become_a_blank_or_a_replacement_char() {
        assert_eq!(
            upstream_text("a\tb\u{7}c\u{202E}d"),
            "a b\u{FFFD}c\u{FFFD}d"
        );
        assert_eq!(non_blank_upstream_text(" \n "), None);
        assert_eq!(display_text("  plus \n", 32).as_deref(), Some("plus"));
        assert_eq!(display_text("a\nb", 32), None);
    }

    #[test]
    fn a_display_text_is_refused_when_blank_and_cut_by_characters() {
        assert_eq!(display_text("", 32), None);
        assert_eq!(display_text("   ", 32), None);
        // hangul-ok-begin
        assert_eq!(display_text(&"가".repeat(10), 3).as_deref(), Some("가가가"));
        // hangul-ok-end
    }

    #[test]
    fn a_display_text_holding_a_control_or_invisible_format_character_is_refused() {
        for hidden in [
            '\u{7}',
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
            assert_eq!(
                display_text(&format!("pl{hidden}us"), 32),
                None,
                "{hidden:?}"
            );
        }
        // Just outside the ranges is not refused.
        for plain in ['\u{2027}', '\u{2030}', '\u{2065}', '\u{E0080}', '·'] {
            assert_eq!(
                display_text(&format!("pl{plain}us"), 32),
                Some(format!("pl{plain}us")),
                "{plain:?}"
            );
        }
    }

    #[test]
    fn word_matching_needs_a_word_head() {
        assert!(has_word("hit a rate limit", "rate limit", false));
        assert!(!has_word("moderate limit", "rate limit", false));
        assert!(!has_word("req_14290a", "429", true));
        assert!(has_word("error 429", "429", true));
        assert!(has_word("run /login", "login", false));
        assert!(!has_word("bloglogin", "login", false));
        assert!(!has_word("catalog index", "log in", false));
    }

    #[test]
    fn a_whole_word_match_needs_a_word_end_too() {
        assert!(has_word("status=429", "429", true));
        assert!(!has_word("4290", "429", true));
        assert!(has_word("4290", "429", false));
    }

    #[test]
    fn window_values_are_normalized() {
        assert_eq!(used_pct_from_percent(42.123456), Some(42.1235));
        assert_eq!(used_pct_from_percent(-0.0), Some(0.0));
        assert_eq!(used_pct_from_percent(150.0), Some(100.0));
        assert_eq!(used_pct_from_percent(f64::NAN), None);
        assert_eq!(resets_at_from_epoch_secs(0), None);
        assert_eq!(resets_at_from_epoch_secs(MAX_EPOCH_SECS + 1), None);
    }
}

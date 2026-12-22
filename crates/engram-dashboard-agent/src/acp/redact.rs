//! The secrets one link issued (the MCP bearer and the `ENGRAM_TOKEN` value of its spawn env): their exact-value
//!   redaction — the one implementation behind the mapper's error and tool text and the link's log lines (a bare token has
//!   no `Bearer` prefix or key shape for the pattern masker, `mask_secrets`, to find) — and the guest-input screen ([`Secrets::appears_in`]), which keeps a live payload holding one
//!   away from the guest. Both find a value's exact text only, not an encoded or split one; a text cut at its end can also
//!   lose a trailing start of a value ([`Secrets::mask_cut`]), so the part before a cut is never published.
// ADR-0475
// ADR-0476

use std::fmt;

use engram_dashboard_base::logging::mask_secrets;
use serde_json::Value;

/// What an exact value is replaced with — the pattern masker's mark.
const REDACTED: &str = "***";

/// The exact values one link issued.
#[derive(Clone, Default)]
pub(crate) struct Secrets {
    /// Longest first, no empties, no duplicates.
    values: Vec<String>,
}

impl Secrets {
    /// Empty values are dropped: replacing an empty string would put the mark between every character.
    pub(crate) fn new(values: impl IntoIterator<Item = String>) -> Self {
        let mut values: Vec<String> = values.into_iter().filter(|v| !v.is_empty()).collect();
        // Longest first: replacing a shorter value inside a longer one first would leave the longer one's rest in the text.
        values.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        values.dedup();
        Self { values }
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    /// Every occurrence of each value replaced by `***`.
    pub(crate) fn redact(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for value in &self.values {
            if out.contains(value.as_str()) {
                out = out.replace(value.as_str(), REDACTED);
            }
        }
        out
    }

    /// [`Self::redact`], then the pattern masker. Exact values go first: the masker can rewrite part of a token (a key-shaped
    ///   prefix), after which the exact value is no longer there to find and its rest would stay in the text.
    pub(crate) fn mask(&self, text: &str) -> String {
        mask_secrets(&self.redact(text))
    }

    /// [`Self::mask`] for a text cut at its end, whose rest may come later or never: a trailing part that is the start of an
    ///   issued value is replaced by `***` too, so the text holds no piece of one. Only for a cut text — a whole text often
    ///   ends in a character that also starts a value.
    pub(crate) fn mask_cut(&self, text: &str) -> String {
        let mut redacted = self.redact(text);
        let partial = self
            .values
            .iter()
            .filter_map(|value| {
                (1..value.len())
                    .rev()
                    .find(|&n| value.is_char_boundary(n) && redacted.ends_with(&value[..n]))
            })
            .max();
        if let Some(n) = partial {
            redacted.truncate(redacted.len() - n);
            redacted.push_str(REDACTED);
        }
        mask_secrets(&redacted)
    }

    /// Whether any string or object key in `value` holds an issued value — the screen before a live payload (a permission
    ///   request, a usage `_meta`) goes to the guest.
    // ADR-0475 decision 3
    pub(crate) fn appears_in(&self, value: &Value) -> bool {
        let holds = |text: &str| self.values.iter().any(|v| text.contains(v.as_str()));
        match value {
            Value::String(text) => holds(text),
            Value::Array(items) => items.iter().any(|item| self.appears_in(item)),
            Value::Object(fields) => fields
                .iter()
                .any(|(key, field)| holds(key) || self.appears_in(field)),
            Value::Null | Value::Bool(_) | Value::Number(_) => false,
        }
    }
}

/// The values print as a count.
impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secrets(count={})", self.values.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acp::MARKER;

    #[test]
    fn every_occurrence_of_an_issued_value_is_replaced() {
        let secrets = Secrets::new(vec!["tok_9f8e7d6c5b4a".to_owned()]);
        assert_eq!(
            secrets.redact("a tok_9f8e7d6c5b4a b tok_9f8e7d6c5b4a c"),
            "a *** b *** c"
        );
    }

    #[test]
    fn an_empty_value_is_ignored() {
        let secrets = Secrets::new(vec![String::new()]);
        assert_eq!(secrets.len(), 0);
        assert_eq!(secrets.redact("plain text"), "plain text");
    }

    #[test]
    fn a_value_that_contains_another_is_replaced_whole() {
        let secrets = Secrets::new(vec!["abc".to_owned(), "xxabcyy".to_owned()]);
        assert_eq!(secrets.redact("[xxabcyy] [abc]"), "[***] [***]");
    }

    #[test]
    fn mask_replaces_exact_values_before_the_pattern_masker_runs() {
        // The masker rewrites the key-shaped head of this token and would leave ".tail9" behind if it ran first.
        let token = "sk-0123456789abcdefghijk.tail9";
        assert_eq!(mask_secrets(&format!("t={token}")), "t=***.tail9");
        let secrets = Secrets::new(vec![token.to_owned()]);
        assert_eq!(secrets.mask(&format!("t={token}")), "t=***");
    }

    #[test]
    fn mask_still_runs_the_pattern_masker() {
        let secrets = Secrets::new(vec!["tok_issued_1234".to_owned()]);
        assert_eq!(
            secrets.mask("tok_issued_1234 then Bearer abcdefghijklmnop"),
            "*** then Bearer ***"
        );
    }

    #[test]
    fn a_cut_text_loses_a_trailing_start_of_an_issued_value_and_a_whole_one() {
        let secrets = Secrets::new(vec!["tok_9f8e7d6c5b4a".to_owned(), "zz".to_owned()]);
        assert_eq!(secrets.mask_cut("out tok_9f8e"), "out ***");
        assert_eq!(secrets.mask_cut("a tok_9f8e7d6c5b4a b t"), "a *** b ***");
        assert_eq!(secrets.mask_cut("ends in z"), "ends in ***");
        assert_eq!(secrets.mask_cut("plain"), "plain");
        assert_eq!(
            secrets.mask("out tok_9f8e"),
            "out tok_9f8e",
            "the whole-text mask keeps it"
        );
    }

    #[test]
    fn the_screen_finds_an_issued_value_in_any_nested_string_or_key() {
        let secrets = Secrets::new(vec![MARKER.to_owned()]);
        let inside = |value: serde_json::Value| secrets.appears_in(&value);
        assert!(inside(
            serde_json::json!({ "a": [{ "b": format!("x{MARKER}y") }] })
        ));
        assert!(inside(serde_json::json!({ "a": { MARKER: 1 } })));
        assert!(!inside(serde_json::json!({ "a": ["MRK7", 7, null, true] })));
        assert!(!Secrets::default().appears_in(&serde_json::json!(MARKER)));
    }

    #[test]
    fn debug_prints_only_the_count() {
        let secrets = Secrets::new(vec![MARKER.to_owned()]);
        let printed = format!("{secrets:?}");
        assert_eq!(printed, "Secrets(count=1)");
        assert!(!printed.contains(MARKER));
    }
}

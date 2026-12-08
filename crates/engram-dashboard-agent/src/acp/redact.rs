//! Exact-value redaction of the secrets one link issued (the MCP bearer) — the one implementation behind the mapper's error
//!   text and the link's log lines. A bare token has no `Bearer` prefix or key shape for the pattern masker (`mask_secrets`)
//!   to find, so agent text bound for a log or an event goes through [`Secrets::mask`].
//! Not here: the screen that keeps a live guest input holding an issued value away from the guest — the link's worker owns it.
// ADR-0475
// ADR-0476

use std::fmt;

use engram_dashboard_base::logging::mask_secrets;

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
    fn debug_prints_only_the_count() {
        let secrets = Secrets::new(vec![MARKER.to_owned()]);
        let printed = format!("{secrets:?}");
        assert_eq!(printed, "Secrets(count=1)");
        assert!(!printed.contains(MARKER));
    }
}

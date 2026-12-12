//! The claude policy — launch materials, the terminal command line, the ACP chat launch and its live usage, the
//! resume-failure word, the settings checks and the usage query. The terminal side is ported from the agent crate's
//! `backend/claude` and guarded by its goldens (`crates/engram-dashboard-agent/tests/fixtures/harness-golden`, replayed by
//! `tests/golden.rs`); the native copy stays, unreached in production since S52.5 U5b-2, until U7 removes it, so a change to
//! one side that is not a change to the goldens is drift. The chat side (`chat.rs`, `live_usage.rs`) serves the ACP bridge (ADR-0475).
// ADR-0004
// ADR-0436
// ADR-0441

pub mod chat;
pub mod launch;
pub mod live_usage;
pub mod settings;
pub mod usage;

/// The CLI name the manifest gives (`cli` in `plugin.toml`) — used when the profile sets no CLI path.
const CLAUDE_PROGRAM: &str = "claude";

/// Lowercase fragment of the text claude emits when `--resume <sid>` cannot find the conversation (measured: `No
/// conversation found with session ID: …`, exit 1). A failed match leaves the failure to the host's "early exit right
/// after resume", which is retryable (ADR-0172 fail-open). claude emits it only when a resume failed.
// ADR-0172
const NO_CONVERSATION_MARKER: &str = "no conversation found";

/// The failure word for the host's no-conversation-to-resume kind.
const NO_CONVERSATION_TO_RESUME: &str = "NoConversationToResume";

/// The exports this module answers for claude (every one but `permission-answer`, which stays with the host's default).
pub const OVERRIDES: [&str; 20] = [
    "materialize",
    "terminal-launch",
    "chat-launch",
    "usage-from-meta",
    "resume-failure-kind",
    "usage-probe-spec",
    "usage-parse",
    "settings-loads",
    "settings-accepts-skill-name",
    "settings-folder-entry-blocks",
    "settings-working-folder-blocks",
    "settings-notice-codes",
    "settings-folder-listing-at-launch",
    "settings-folder-load-set",
    "settings-skill-format",
    "settings-command-line-args",
    "settings-command-line-fits",
    "settings-instructions-append",
    "settings-native-skill-roots",
    "settings-root-skills",
];

/// The failure word for a resume that failed with `evidence` (console tail and stderr tail merged); `None` = the text
/// does not settle it.
pub fn resume_failure_kind(evidence: &str) -> Option<String> {
    evidence
        .to_lowercase()
        .contains(NO_CONVERSATION_MARKER)
        .then(|| NO_CONVERSATION_TO_RESUME.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_whole_marker_in_any_case_settles_a_resume_failure() {
        assert_eq!(
            resume_failure_kind("Error: NO CONVERSATION FOUND with session ID: x").as_deref(),
            Some(NO_CONVERSATION_TO_RESUME)
        );
        assert_eq!(resume_failure_kind("No conversation\nfound"), None);
        assert_eq!(resume_failure_kind("no rollout found for thread id"), None);
    }
}

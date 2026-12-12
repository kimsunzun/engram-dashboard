//! The codex policy — launch materials (the preset `-c` lines, the hook assembly, the priming), the terminal command line
//! and its budget, the ACP chat launch, the resume-failure word, the settings checks and the usage query. The terminal side
//! is ported from the agent crate's `backend/codex` and guarded by its goldens
//! (`crates/engram-dashboard-agent/tests/fixtures/harness-golden`, replayed by `tests/golden.rs`); the native copy stays,
//! unreached in production since S52.5 U5b-2, until U7 removes it, so a change to one side that is not a change to the
//! goldens is drift. The chat side (`chat.rs`) serves the ACP bridge (ADR-0475).
//!
//! codex takes no file Engram writes for its settings: in terminal mode everything rides on the command line as
//! `-c key=value` overrides, which share one `cmd.exe` line of 8191 UTF-16 units with the pass-through and the priming — so
//! the launch and the settings check count the same assembled line (`cmdline.rs`); in chat the adapter's own `app-server`
//! command line carries the hooks, counted by `chat.rs`.
// ADR-0004
// ADR-0337
// ADR-0420
// ADR-0436

pub mod chat;
pub mod cmdline;
mod hook_assembly;
pub mod launch;
pub mod settings;
pub mod usage;

use engram_dashboard_agent_harness_api::{self as m, MailAttachment, ToolGrant};
use serde_json::Value;

/// The CLI name the manifest gives (`cli` in `plugin.toml`) — used when the profile sets no CLI path.
pub(crate) const CODEX_PROGRAM: &str = "codex";

/// The peer wording that means "there is no record of that thread" (lower-case comparison), verbatim from a measured
/// response (`-32600` + `no rollout found for thread id`). The wording, not the code, decides: the same code also
/// comes for a config error, a second `initialize` and resuming a child thread.
// ADR-0172
const NO_ROLLOUT_MARKER: &str = "no rollout found";

/// The failure word for the host's no-conversation-to-resume kind.
const NO_CONVERSATION_TO_RESUME: &str = "NoConversationToResume";

/// The flag through which codex receives the folder it trusts and edits as its workspace — separate from the process
/// working folder, though both get the same value.
pub(crate) const CD_FLAG: &str = "--cd";
/// Sandbox mode — the model's commands may write, inside the working folder.
pub(crate) const SANDBOX_FLAG: &str = "-s";
pub(crate) const SANDBOX_WORKSPACE_WRITE: &str = "workspace-write";
/// Approval mode — a person is asked only about actions outside the sandbox.
pub(crate) const APPROVAL_FLAG: &str = "-a";
pub(crate) const APPROVAL_ON_REQUEST: &str = "on-request";

/// The subcommand that resumes a stored session — not a flag; the id is its first positional argument
/// (`codex resume [OPTIONS] [SESSION_ID] [PROMPT]`), and the three policies above still parse after it.
pub(crate) const RESUME_SUBCOMMAND: &str = "resume";

/// The flag that overrides one codex setting from the command line — the only way to give codex settings without a
/// file on the user's machine. Passing the same key twice, the last one wins (measured 0.155.0).
pub(crate) const CONFIG_OVERRIDE_FLAG: &str = "-c";

/// The internal upstream variable codex writes verbatim into the `originator` field of the session record — a
/// diagnostic marker of the incarnation, with no reader (ADR-0218 decision 8).
// ADR-0217
const ORIGINATOR_ENV: &str = "CODEX_INTERNAL_ORIGINATOR_OVERRIDE";

/// The key of the config override that attaches the daemon MCP server: this prefix and the server's logical name.
pub(crate) const MCP_SERVER_OVERRIDE_PREFIX: &str = "mcp_servers.";
/// The daemon MCP server's logical name (agent `types.rs` `MCP_SERVER_NAME`) — also the server a send grant names.
pub(crate) const MCP_SERVER_NAME: &str = "engram";
/// The MCP server field that takes the name of the variable holding the bearer token, never the token itself — an
/// inline token would sit in argv, readable by any same-user process.
const MCP_BEARER_ENV_KEY: &str = "bearer_token_env_var";
/// The variable the host sets to the bearer token on a launch with the control channel (WIT `mail-attachment`). The
/// launch writes the placeholder the host gives in its place; the command-line count counts this name, which is what
/// the line holds once the host substituted it.
// ADR-0208
const TOKEN_ENV: &str = "ENGRAM_TOKEN";
/// The field that removes the tool-call approval prompt for this one MCP server entry (`auto` does not; only
/// `approve` does — measured 2026-09-20). Approval is not turned off globally.
const MCP_APPROVAL_MODE_KEY: &str = "default_tools_approval_mode";
const MCP_APPROVAL_MODE_VALUE: &str = "approve";

/// The config key that appends the priming after codex's default instructions (`model_instructions_file` would
/// replace them; the key has no `*_file` form, so the text itself rides on the line).
// ADR-0215
pub(crate) const DEVELOPER_INSTRUCTIONS_KEY: &str = "developer_instructions";

/// The two characters (backslash + `n`) that stand in for a line break on the command line — a real LF makes
/// `cmd` cut the line there with no error.
// ADR-0215
pub(crate) const NEWLINE_REPLACEMENT: &str = "\\n";

/// The total command-line length `cmd.exe` accepts, in UTF-16 code units — shared by the policy flags, the
/// pass-through and every override, so the check counts the whole assembled line (`cmdline::assembled`).
// ADR-0215
pub(crate) const CMD_LINE_LIMIT_UTF16: usize = 8191;

/// The most a control channel URL may cost on the codex command line, in `cmdline::units`. The daemon's URL is
/// `http://127.0.0.1:<port>/mcp` (at most 26); a longer one is refused by [`mcp_attachment`], so the bound the
/// command-line count uses is never below the real value.
// ADR-0337
pub(crate) const MCP_URL_BUDGET: usize = 128;

/// Whether built-in codex chat runs over ACP — the chat line [`cmdline::assembled`] counts. True since S52.5 U5b-2 dropped the
/// manifest's `chat.legacy` key that routed codex chat to the native app-server path
/// (`tests::the_chat_route_switch_follows_the_manifests_legacy_key` pins the two together); the native chat count goes
/// with that path in U7.
// ADR-0483
pub(crate) const CHAT_OVER_ACP: bool = true;

/// The subcommand of the resident JSON server and its transport — the JSON mode and the usage query.
pub(crate) const APP_SERVER_SUBCOMMAND: &str = "app-server";
pub(crate) const APP_SERVER_STDIO_FLAG: &str = "--stdio";

/// The exports this module answers for codex (every one but `permission-answer` and `usage-from-meta`, which stay with the
/// host's defaults).
pub const OVERRIDES: [&str; 19] = [
    "materialize",
    "terminal-launch",
    "chat-launch",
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

/// A reason as the codex checks build it, its arguments as a JSON value; [`Reason::into_wit`] gives the WIT record.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Reason {
    pub(crate) code: String,
    pub(crate) args: Value,
    pub(crate) line: Option<u32>,
}

impl Reason {
    pub(crate) fn new(code: &str, args: Value, line: Option<u32>) -> Self {
        Self {
            code: code.to_owned(),
            args,
            line,
        }
    }

    pub(crate) fn into_wit(self) -> m::Reason {
        m::Reason {
            code: self.code,
            args_json: self.args.to_string(),
            line: self.line,
        }
    }

    /// `<code> <args as JSON>` — the form a launch refusal text carries.
    pub(crate) fn described(&self) -> String {
        format!("{} {}", self.code, self.args)
    }
}

/// The failure word for a resume that failed with `evidence`; `None` = the text does not settle it. The wording is
/// emitted by the peer only when it refuses a request, so it cannot come from the conversation body.
// ADR-0172
pub fn resume_failure_kind(evidence: &str) -> Option<String> {
    evidence
        .to_lowercase()
        .contains(NO_ROLLOUT_MARKER)
        .then(|| NO_CONVERSATION_TO_RESUME.to_owned())
}

/// Whether to attach the daemon MCP server to a launch — the one decision the terminal launch reads (agent
/// `backend/codex/mod.rs` `mcp_attachment`, which both the spawn precheck and the argv read).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum McpAttachment {
    /// Attach — the value to carry after `-c`.
    Attach(String),
    /// No attachment, the normal state: no control channel, or no send grant on the daemon MCP server (the operator
    /// turned MCP mail off).
    NotWanted,
    /// Should attach but cannot (the reason) — the only state that fails the launch: otherwise the agent would sit on
    /// the delivery roster with no send entrance.
    Unrepresentable(String),
}

/// The attachment for `mail`. The URL goes in a TOML literal string (no escapes), so a `'`, whitespace or a control
/// character cannot be held, `%` is expanded by cmd even inside quotes, and a `"` or one of `& ^ | < >` would break
/// the line — each makes the attachment unrepresentable rather than escaped. The token variable's name is the
/// placeholder the host substitutes after the call.
// ADR-0004
// ADR-0128
// ADR-0209
// ADR-0337
pub(crate) fn mcp_attachment(mail: Option<&MailAttachment>) -> McpAttachment {
    let Some(mail) = mail else {
        return McpAttachment::NotWanted;
    };
    let grants_mcp_send = mail
        .grants
        .iter()
        .any(|grant| matches!(grant, ToolGrant::Mcp(tool) if tool.server == MCP_SERVER_NAME));
    if !grants_mcp_send {
        return McpAttachment::NotWanted;
    }
    let url = mail.url.as_str();
    if let Some(bad) = url.chars().find(|c| {
        *c == '\''
            || *c == '%'
            || c.is_control()
            || c.is_whitespace()
            || *c == '"'
            || !crate::os::text_is_cli_safe(c.encode_utf8(&mut [0; 4]))
    }) {
        return McpAttachment::Unrepresentable(format!(
            "cannot attach the codex MCP server — the control channel address has a character that cannot be carried ({bad:?}): {url}"
        ));
    }
    // ADR-0337: the command-line count holds the URL to this bound.
    if cmdline::units(url) > MCP_URL_BUDGET {
        return McpAttachment::Unrepresentable(format!(
            "codex MCP server cannot be attached — the control channel URL is over its command-line bound ({MCP_URL_BUDGET} units): {url}"
        ));
    }
    McpAttachment::Attach(mcp_override_value(url, &mail.token_env_placeholder))
}

/// Whether `args` hold a `-c` whose value starts with `key` — a value our later override of that key replaces (the
/// last `-c` wins), which the launch reports rather than overwriting silently (ADR-0216). Only the `-c <value>`
/// spelling is read, as the native copy reads it.
// ADR-0216
pub(crate) fn passthrough_overrides_key(args: &[String], key: &str) -> bool {
    args.windows(2)
        .any(|pair| pair[0] == CONFIG_OVERRIDE_FLAG && pair[1].starts_with(key))
}

/// The `-c` value that attaches the daemon MCP server at `url`, naming `token_env` as the token variable.
pub(crate) fn mcp_override_value(url: &str, token_env: &str) -> String {
    format!(
        "{MCP_SERVER_OVERRIDE_PREFIX}{MCP_SERVER_NAME}={{url='{url}',{MCP_BEARER_ENV_KEY}='{token_env}',{MCP_APPROVAL_MODE_KEY}='{MCP_APPROVAL_MODE_VALUE}'}}"
    )
}

/// The diagnostic marker of one incarnation (the value of [`ORIGINATOR_ENV`]): `engram-<agent id>-<epoch>` with
/// every character outside `[a-z0-9-]` (after ASCII lowercasing) turned into one `-`.
// ADR-0217
// ADR-0218
pub(crate) fn originator_marker(agent_id: &str, epoch: u32) -> String {
    format!("engram-{agent_id}-{epoch}")
        .chars()
        .map(|c| {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The stored session id as the positional argument of `codex resume`, or `None` when it cannot be carried: only
/// a canonical hyphenated uuid (any case) that is not nil, written in lowercase — the native id is a `Uuid`. A
/// value codex cannot read as a thread id is taken as a session name and quietly opens a new conversation, so such a
/// value launches as a new conversation instead.
// ADR-0218
pub(crate) fn resume_argument(sid: &str) -> Option<String> {
    let groups: Vec<&str> = sid.split('-').collect();
    let canonical = groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.bytes().all(|b| b.is_ascii_hexdigit()));
    let nil = sid.bytes().all(|b| b == b'0' || b == b'-');
    (canonical && !nil).then(|| sid.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use engram_dashboard_agent_harness_api::McpTool;

    use super::*;

    /// ADR-0483: the chat line the check counts ([`CHAT_OVER_ACP`]) follows the route the manifest gives built-in codex chat — the
    ///   native app-server path while its chat table names `legacy`, ACP once it does not.
    // ADR-0483
    #[test]
    fn the_chat_route_switch_follows_the_manifests_legacy_key() {
        let manifest: toml::Table = toml::from_str(include_str!("../../plugin.toml")).unwrap();
        let codex = manifest["agent_harnesses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|harness| harness["id"].as_str() == Some(crate::CODEX))
            .expect("the codex harness");
        let legacy = codex["chat"].get("legacy").is_some();
        assert_eq!(CHAT_OVER_ACP, !legacy);
    }

    #[test]
    fn only_the_rollout_wording_in_any_case_settles_a_resume_failure() {
        assert_eq!(
            resume_failure_kind("thread/resume failed: No Rollout Found for thread id x")
                .as_deref(),
            Some(NO_CONVERSATION_TO_RESUME)
        );
        assert_eq!(resume_failure_kind("no conversation found"), None);
    }

    #[test]
    fn the_marker_keeps_only_lowercase_letters_digits_and_dashes() {
        assert_eq!(originator_marker("Ab_C", 7), "engram-ab-c-7");
        assert_eq!(originator_marker("ä", 0), "engram---0");
    }

    #[test]
    fn only_a_canonical_non_nil_uuid_is_resumed() {
        assert_eq!(
            resume_argument("2222AAAA-2222-4222-8222-222222222222").as_deref(),
            Some("2222aaaa-2222-4222-8222-222222222222")
        );
        for odd in [
            "00000000-0000-0000-0000-000000000000",
            "22222222222242228222222222222222",
            "{22222222-2222-4222-8222-222222222222}",
            "my-session",
            "",
        ] {
            assert_eq!(resume_argument(odd), None, "{odd}");
        }
    }

    fn mail(url: &str, server: &str) -> MailAttachment {
        MailAttachment {
            url: url.to_owned(),
            mcp_config_file: None,
            token_placeholder: "{mcp_token:n}".to_owned(),
            token_env_placeholder: "{mcp_token_env:n}".to_owned(),
            grants: vec![ToolGrant::Mcp(McpTool {
                server: server.to_owned(),
                tool: "eg_send".to_owned(),
            })],
            cli_mail_allowed: false,
            cli_exe: None,
        }
    }

    #[test]
    fn the_attachment_names_the_placeholder_and_needs_a_send_grant() {
        assert_eq!(
            mcp_attachment(Some(&mail("http://127.0.0.1:1/mcp", MCP_SERVER_NAME))),
            McpAttachment::Attach(
                "mcp_servers.engram={url='http://127.0.0.1:1/mcp',bearer_token_env_var='{mcp_token_env:n}',default_tools_approval_mode='approve'}".to_owned()
            )
        );
        assert_eq!(mcp_attachment(None), McpAttachment::NotWanted);
        assert_eq!(
            mcp_attachment(Some(&mail("http://127.0.0.1:1/mcp", "other"))),
            McpAttachment::NotWanted
        );
        for bad in [
            "http://h/a'b",
            "http://h/%x%",
            "http://h/a b",
            "http://h/a&b",
        ] {
            assert!(
                matches!(
                    mcp_attachment(Some(&mail(bad, MCP_SERVER_NAME))),
                    McpAttachment::Unrepresentable(_)
                ),
                "{bad}"
            );
        }
        let long = format!("http://h/{}", "u".repeat(MCP_URL_BUDGET));
        assert!(matches!(
            mcp_attachment(Some(&mail(&long, MCP_SERVER_NAME))),
            McpAttachment::Unrepresentable(_)
        ));
    }
}

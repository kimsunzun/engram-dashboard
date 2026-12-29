//! The ACP v1 bridge — the client side of the Agent Client Protocol that carries every harness's chat mode.
//!
//! [`schema`] holds our serde types for the subset we speak, [`rpc`] the JSON-RPC 2.0 line framing, and [`map`] the pure
//!   mapping onto [`crate::types::OutputEvent`] with the ACP turn classifier, [`redact`] the exact replacement of the
//!   secrets a link issued and the guest-input screen. [`link`] is the transport of one chat incarnation ([`open`]); [`worker`] its
//!   stdout pump, stdin writer and guest-call worker, [`session`] the handshake and the link restart, [`turn`] the queue, the
//!   cancel hold and the turn-signal door, [`permission`] the permission settlement table and answer policy, [`births`] the
//!   adapter group's birth record and its port listener, `sweep` the leftover sweep of a cancelled turn. The bridge names no
//!   harness: vendor `_meta` keys pass through as raw JSON for the harness to read.
//! Debug rule (every unit keeps it): no type in `acp/` that holds a peer-controlled string or JSON value, or a secret,
//!   derives `Debug` — its hand-written `Debug` prints only kind names, byte lengths, counts, numeric ids and the ACP method
//!   names of [`schema::method::ALL`], so no Debug print can carry peer text or a secret into a log or a test report.
// ADR-0475

/// One test per type: a marker fed through every peer-controlled field must not appear in the value's Debug print.
#[cfg(test)]
macro_rules! debug_hides_peer_data {
    ($($test:ident: $value:expr;)*) => {$(
        #[test]
        fn $test() {
            let value = $value;
            let printed = format!("{value:?}");
            assert!(!printed.contains(crate::acp::MARKER), "{printed}");
        }
    )*};
}

#[macro_use]
mod debug;
pub(crate) mod births;
pub(crate) mod link;
pub(crate) mod map;
mod permission;
pub(crate) mod redact;
pub(crate) mod rpc;
pub(crate) mod schema;
mod session;
mod sweep;
#[cfg(test)]
mod tests;
mod turn;
mod worker;

pub(crate) use debug::{json_len, Len, MethodName, Shape};
pub(crate) use link::open;
pub use link::{ChatDeclarations, ChatLaunch, McpAttachWatch, McpHttp};
pub use map::{InputTokens, UsageCost};
pub use schema::RequestPermissionRequest;
pub(crate) use session::ACP_HANDSHAKE_BUDGET;
pub use session::ATTACH_HEADER;
pub use sweep::{CliMatch, LaunchRoles};
pub use turn::FirstTurnEvidence;
pub use worker::LinkGuest;

/// The marker the Debug tests feed through peer-controlled fields.
#[cfg(test)]
pub(crate) const MARKER: &str = "MRK7peer";

/// The ACP logs under `tests/fixtures/acp/<harness>/`: one JSON object per line, `{"dir": "out" | "in", "msg": <one JSON-RPC
///   message>}`, `out` = client → agent. Recordings of the pinned adapters by the sanitizing recorder (`tests/acp_record.rs`),
///   except `claude/error.jsonl`, hand-written to the ACP v1 shapes (an overloaded API is not reproducible on demand).
#[cfg(test)]
pub(crate) mod fixtures {
    use serde_json::Value;

    pub(crate) struct Line {
        pub(crate) out: bool,
        pub(crate) msg: Value,
    }

    pub(crate) const ALL: [(&str, &str); 11] = [
        (
            "claude/session-new.jsonl",
            include_str!("../../tests/fixtures/acp/claude/session-new.jsonl"),
        ),
        (
            "claude/session-load.jsonl",
            include_str!("../../tests/fixtures/acp/claude/session-load.jsonl"),
        ),
        (
            "claude/session-resume.jsonl",
            include_str!("../../tests/fixtures/acp/claude/session-resume.jsonl"),
        ),
        (
            "claude/prompt-turn.jsonl",
            include_str!("../../tests/fixtures/acp/claude/prompt-turn.jsonl"),
        ),
        (
            "claude/tool-refused.jsonl",
            include_str!("../../tests/fixtures/acp/claude/tool-refused.jsonl"),
        ),
        (
            "claude/cancel.jsonl",
            include_str!("../../tests/fixtures/acp/claude/cancel.jsonl"),
        ),
        (
            "claude/error.jsonl",
            include_str!("../../tests/fixtures/acp/claude/error.jsonl"),
        ),
        (
            "codex/session-new.jsonl",
            include_str!("../../tests/fixtures/acp/codex/session-new.jsonl"),
        ),
        (
            "codex/prompt-tools.jsonl",
            include_str!("../../tests/fixtures/acp/codex/prompt-tools.jsonl"),
        ),
        (
            "codex/codex-acp-2.13.0-cache-hit.jsonl",
            include_str!("../../tests/fixtures/acp/codex/codex-acp-2.13.0-cache-hit.jsonl"),
        ),
        (
            "codex/permission.jsonl",
            include_str!("../../tests/fixtures/acp/codex/permission.jsonl"),
        ),
    ];

    pub(crate) fn lines(name: &str) -> Vec<Line> {
        let (_, text) = ALL
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no fixture {name}"));
        text.lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| {
                let mut line: Value =
                    serde_json::from_str(l).unwrap_or_else(|e| panic!("{name}: {e}: {l}"));
                let out = match line["dir"].as_str() {
                    Some("out") => true,
                    Some("in") => false,
                    other => panic!("{name}: dir {other:?}"),
                };
                Line {
                    out,
                    msg: line["msg"].take(),
                }
            })
            .collect()
    }

    /// The first client → agent message of `method` in the fixture.
    pub(crate) fn sent(name: &str, method: &str) -> Value {
        lines(name)
            .into_iter()
            .find(|l| l.out && l.msg["method"] == method)
            .map(|l| l.msg)
            .unwrap_or_else(|| panic!("{name}: no sent {method}"))
    }

    #[test]
    fn every_fixture_file_is_listed() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/acp");
        let mut on_disk = Vec::new();
        for harness in std::fs::read_dir(&root).unwrap() {
            let harness = harness.unwrap();
            for file in std::fs::read_dir(harness.path()).unwrap() {
                let file = file.unwrap();
                on_disk.push(format!(
                    "{}/{}",
                    harness.file_name().to_string_lossy(),
                    file.file_name().to_string_lossy()
                ));
            }
        }
        on_disk.sort();
        let mut listed: Vec<String> = ALL.iter().map(|(n, _)| n.to_string()).collect();
        listed.sort();
        assert_eq!(on_disk, listed);
    }
}

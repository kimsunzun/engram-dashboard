//! The ACP v1 bridge — the client side of the Agent Client Protocol that carries every harness's chat mode.
//!
//! [`schema`] holds our serde types for the subset we speak, [`rpc`] the JSON-RPC 2.0 line framing, and [`map`] the pure
//!   mapping onto [`crate::types::OutputEvent`] with the ACP turn classifier. The bridge names no harness: vendor `_meta` keys
//!   pass through as raw JSON for the harness to read.
//! Debug rule (every unit keeps it): no type in `acp/` that holds a peer-controlled string or JSON value, or a secret,
//!   derives `Debug` — its hand-written `Debug` prints only kind names, byte lengths, counts, numeric ids and the ACP method
//!   names of [`schema::method::ALL`], so no Debug print can carry peer text or a secret into a log or a test report.
// ADR-0475

use std::fmt;

use serde::Serialize;
use serde_json::Value;

/// The Debug of a schema type that carries peer text: `TypeName(len=N)`, N = the byte length of its JSON form.
macro_rules! opaque_debug {
    ($($name:ident),* $(,)?) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, concat!(stringify!($name), "(len={})"), crate::acp::json_len(self))
            }
        }
    )*};
}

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

pub(crate) mod map;
pub(crate) mod rpc;
pub(crate) mod schema;

/// The marker the Debug tests feed through peer-controlled fields.
#[cfg(test)]
pub(crate) const MARKER: &str = "MRK7peer";

/// The byte length of a value's JSON form; 0 when it cannot be written.
pub(crate) fn json_len<T: Serialize + ?Sized>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(0, |bytes| bytes.len())
}

/// A byte length in a Debug print, in place of the text.
pub(crate) struct Len(pub(crate) usize);

impl fmt::Debug for Len {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "len={}", self.0)
    }
}

/// A method name in a Debug print: one of ours as written, any other as its length.
pub(crate) struct MethodName<'a>(pub(crate) &'a str);

impl fmt::Debug for MethodName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if schema::method::ALL.contains(&self.0) {
            write!(f, "{}", self.0)
        } else {
            write!(f, "<other len={}>", self.0.len())
        }
    }
}

/// A JSON value's kind and size in a Debug print, in place of its content.
pub(crate) struct Shape<'a>(pub(crate) &'a Value);

impl fmt::Debug for Shape<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Value::Null => write!(f, "<null>"),
            Value::Bool(_) => write!(f, "<bool>"),
            Value::Number(_) => write!(f, "<number>"),
            Value::String(s) => write!(f, "<string len={}>", s.len()),
            Value::Array(items) => write!(f, "<array of {}>", items.len()),
            Value::Object(fields) => write!(f, "<object of {}>", fields.len()),
        }
    }
}

/// The ACP logs under `tests/fixtures/acp/<harness>/`: one JSON object per line, `{"dir": "out" | "in", "msg": <one JSON-RPC
///   message>}`, `out` = client → agent. These lines are hand-written to the ACP v1 shapes (the 2026-12-02 spike kept no raw
///   logs); the sanitizing recorder replaces them with recordings of the pinned adapters.
#[cfg(test)]
pub(crate) mod fixtures {
    use serde_json::Value;

    pub(crate) struct Line {
        pub(crate) out: bool,
        pub(crate) msg: Value,
    }

    pub(crate) const ALL: [(&str, &str); 10] = [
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
            "codex/cache-hit.jsonl",
            include_str!("../../tests/fixtures/acp/codex/cache-hit.jsonl"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_method_names_print_as_written() {
        assert_eq!(
            format!("{:?}", MethodName("session/update")),
            "session/update"
        );
        assert_eq!(
            format!("{:?}", MethodName(MARKER)),
            format!("<other len={}>", MARKER.len())
        );
    }

    #[test]
    fn a_json_shape_prints_no_content() {
        let value = serde_json::json!({ MARKER: [MARKER, { "k": MARKER }] });
        assert_eq!(format!("{:?}", Shape(&value)), "<object of 1>");
        assert_eq!(
            format!("{:?}", Shape(&Value::from(MARKER))),
            format!("<string len={}>", MARKER.len())
        );
    }
}

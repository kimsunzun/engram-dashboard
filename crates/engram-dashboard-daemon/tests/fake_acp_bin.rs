//! The daemon's copy of the fake ACP agent (`src/bin/fake_acp.rs`) is built for this crate's tests and runs its script — the
//!   script builder is the agent crate's, shared by `#[path]`.
#![cfg(feature = "test-harness")]

#[path = "../../engram-dashboard-agent/tests/support/fake_acp.rs"]
mod fake_acp;

use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use fake_acp::{capabilities, command, initialize_result, respond, Script};
use serde_json::{json, Value};

#[test]
fn the_daemon_copy_of_the_fake_acp_agent_answers_as_scripted() {
    let dir = std::env::temp_dir().join(format!("engram-daemon-fake-acp-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("script.json");
    Script::new()
        .on(
            "initialize",
            vec![respond(initialize_result(capabilities(
                true, false, true, false, true,
            )))],
        )
        .write_to(&script);
    let mut child = command(
        Path::new(env!("CARGO_BIN_EXE_engram-daemon-fake-acp")),
        &script,
    )
    .spawn()
    .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    writeln!(
        stdin,
        "{}",
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })
    )
    .unwrap();
    drop(stdin);
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let reply: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(reply["id"], 1);
    assert_eq!(reply["result"]["protocolVersion"], 1);
    assert_eq!(child.wait().unwrap().code(), Some(0), "stdin EOF ends it");
    let _ = std::fs::remove_dir_all(&dir);
}

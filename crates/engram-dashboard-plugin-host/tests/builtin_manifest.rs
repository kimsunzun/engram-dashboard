//! The built-in plugin's manifest (`plugins/builtin-agent-harnesses/plugin.toml`, ADR-0436) read by the real parser: a
//! load error there disables every harness the built-in plugin serves at once, so it is checked here, where the parser
//! lives, and not only by the guest crate's own tests.
// ADR-0436
// ADR-0438

use std::path::Path;

use engram_dashboard_agent_harness_api::API_VERSION;
use engram_dashboard_plugin_host::manifest::{
    parse_manifest, InputReady, InputTokens, Manifest, SessionIdSource, SignRange, UsageCost,
    WorkingReport, MANIFEST_FILE,
};

fn builtin_manifest() -> Manifest {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../plugins/builtin-agent-harnesses")
        .join(MANIFEST_FILE);
    let text =
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    parse_manifest(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_builtin_manifest_parses_and_names_its_module() {
    let manifest = builtin_manifest();
    assert_eq!(manifest.id, "builtin-agent-harnesses");
    assert_eq!(manifest.api, API_VERSION);
    assert_eq!(manifest.wasm.as_deref(), Some("harnesses.wasm"));
    let ids: Vec<&str> = manifest
        .agent_harnesses
        .iter()
        .map(|harness| harness.id.as_str())
        .collect();
    assert_eq!(ids, ["claude", "codex"]);
    for harness in &manifest.agent_harnesses {
        let terminal = harness.terminal.as_ref().expect("a terminal table");
        let source = terminal
            .session_id_source
            .as_ref()
            .unwrap_or_else(|| panic!("{}: no session_id_source", harness.id));
        // claude writes a pid-named session file; codex holds a lock file named by its thread id.
        let expected_kind = matches!(
            (harness.id.as_str(), source),
            ("claude", SessionIdSource::PidJson { .. })
                | ("codex", SessionIdSource::HeldFileThreadId { .. })
        );
        assert!(
            expected_kind,
            "{}: session_id_source {source:?}",
            harness.id
        );
        let chat = harness.chat.as_ref().expect("a chat table");
        assert!(chat.adapter.is_some(), "{}: chat.adapter", harness.id);
    }
}

/// `\u{2800}` is the blank braille pattern: it looks like a space, and an editor may have turned it into one.
// ADR-0579
#[test]
fn each_builtin_terminal_says_how_its_output_tells_that_it_works() {
    for harness in builtin_manifest().agent_harnesses {
        let expected = match harness.id.as_str() {
            "claude" => WorkingReport::TitleSign {
                signs: vec![
                    SignRange {
                        from: '\u{25D0}',
                        to: '\u{25D3}',
                    },
                    SignRange {
                        from: '\u{2800}',
                        to: '\u{28FF}',
                    },
                ],
            },
            _ => WorkingReport::Osc7501 {},
        };
        let terminal = harness.terminal.expect("a terminal table");
        assert_eq!(terminal.working_report, Some(expected), "{}", harness.id);
    }
}

/// Claude says it by its title; codex has no such key, because it keeps what it gets before it is ready.
// ADR-0590
#[test]
fn only_the_builtin_claude_terminal_names_a_sign_that_it_takes_input() {
    let range = |from, to| SignRange { from, to };
    for harness in builtin_manifest().agent_harnesses {
        let expected = (harness.id == "claude").then(|| InputReady::TitleSign {
            signs: vec![
                range('\u{2733}', '\u{2733}'),
                range('\u{25D0}', '\u{25D3}'),
                range('\u{2800}', '\u{28FF}'),
            ],
        });
        let terminal = harness.terminal.expect("a terminal table");
        assert_eq!(terminal.input_ready, expected, "{}", harness.id);
    }
}

/// The codex chat table: the guest sets `CODEX_PATH` from the resolved CLI, a profile with extra args is refused (fork F7), the
///   shown input number keeps the cache reads (token parity), and every variable codex-acp reads to shape the app-server
///   command line — plus `ComSpec` — is removed from inheritance (ADR-0475 decision 3's effective-environment rule).
// ADR-0475 decision 10
// ADR-0475 decision 20
#[test]
fn the_codex_chat_table_names_its_cli_variable_takes_no_extra_args_and_counts_the_cache() {
    let manifest = builtin_manifest();
    let codex = manifest
        .agent_harnesses
        .iter()
        .find(|harness| harness.id == "codex")
        .expect("codex");
    let chat = codex.chat.as_ref().expect("a chat table");
    assert_eq!(chat.cli_env.as_deref(), Some("CODEX_PATH"));
    assert!(!chat.extra_args);
    assert_eq!(chat.input_tokens, InputTokens::WithCache);
    assert_eq!(
        chat.env_remove,
        [
            "MODEL_PROVIDER",
            "CODEX_CONFIG",
            "DEFAULT_AUTH_REQUEST",
            "ComSpec"
        ]
    );
}

/// Only claude-agent-acp marks the end of its work with a cost (read in its 0.115.0 source); codex-acp sends none.
#[test]
fn only_the_claude_chat_table_takes_a_cost_as_the_end_of_work() {
    for harness in builtin_manifest().agent_harnesses {
        let chat = harness.chat.expect("a chat table");
        let expected = match harness.id.as_str() {
            "claude" => UsageCost::EndsWork,
            _ => UsageCost::Figure,
        };
        assert_eq!(chat.usage_cost, expected, "{}", harness.id);
    }
}

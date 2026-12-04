//! Golden of the resume-failure classification (`AgentHarness::resume_failure_kind` → WIT `resume-failure-kind`): which
//! text the native claude and codex harnesses read as a resume that found no conversation, and which they leave
//! undecided. Pinned before the policy moves into the built-in plugin guest, whose tests replay
//! `fixtures/harness-golden/resume-failure-kind.json` and must answer the same.
//!
//! Replay = `resume_failure_kind_matches_the_golden`; regenerate with the ignored `regenerate_resume_failure_kind_golden`
//! only for an intended native change.
// ADR-0172
// ADR-0441

mod harness_golden;

use engram_dashboard_agent::backend::native::NativeHarnesses;
use engram_dashboard_agent::backend::CallCtx;
use engram_dashboard_agent::harness_lookup::HarnessLookup;
use harness_golden::{
    assert_header, assert_replay, assert_same_cases, read_fixture, regenerate_requested,
    write_fixture, GoldenFile, Replay,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const NAME: &str = "resume-failure-kind.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Case {
    id: String,
    input: Input,
    /// `{"kind": <AgentFailureKind variant name> | null}` — `null` = not settled from this text.
    expected: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Input {
    harness: String,
    evidence: String,
}

fn run(input: &Input) -> Value {
    let handle = NativeHarnesses
        .get(&input.harness, &CallCtx::capped())
        .expect("a native harness");
    let kind = handle
        .harness()
        .resume_failure_kind(&input.evidence, &CallCtx::capped())
        .expect("a native harness always answers");
    // The wire spelling is the variant name (`protocol::AgentFailureKind`, `stringify!` of the variant).
    json!({ "kind": kind.map(|k| format!("{k:?}")) })
}

fn cases() -> Vec<(String, Input)> {
    let mut out = Vec::new();
    let mut add = |harness: &str, id: &str, evidence: &str| {
        out.push((
            format!("{harness}/{id}"),
            Input {
                harness: harness.to_owned(),
                evidence: evidence.to_owned(),
            },
        ));
    };
    for harness in ["claude", "codex"] {
        add(harness, "empty", "");
        add(harness, "whitespace", " \n\t ");
        add(
            harness,
            "unrelated-error",
            "Error: connect ECONNREFUSED 127.0.0.1:443",
        );
        add(
            harness,
            "ansi-noise",
            "\u{1b}[2J\u{1b}[H\u{1b}[31mfatal\u{1b}[0m",
        );
    }
    // claude's marker and its near misses.
    add(
        "claude",
        "marker",
        "No conversation found with session ID: 2222",
    );
    add(
        "claude",
        "marker-upper",
        "NO CONVERSATION FOUND WITH SESSION ID: 2222",
    );
    add(
        "claude",
        "marker-mid-tail",
        "line 1\r\nline 2\r\nError: No conversation found with session ID: x\r\n> ",
    );
    add(
        "claude",
        "marker-split-by-line-break",
        "No conversation\nfound with session ID",
    );
    add("claude", "marker-bare", "No conversation found");
    add("claude", "marker-partial", "No conversation");
    add(
        "claude",
        "marker-extra-space",
        "No conversation  found with session ID",
    );
    add(
        "claude",
        "codex-marker",
        "thread/resume failed: no rollout found for thread id 2222",
    );
    add(
        "claude",
        "non-ascii-before-marker",
        "\u{130}\u{130} no conversation found with session id: 1",
    );
    // codex's marker and its near misses.
    add(
        "codex",
        "marker",
        "Error: thread/resume failed: no rollout found for thread id 2222",
    );
    add(
        "codex",
        "marker-upper",
        "NO ROLLOUT FOUND FOR THREAD ID 2222",
    );
    add(
        "codex",
        "marker-in-stderr-tail",
        "2026-12-04T00:00:00Z ERROR codex_core: No rollout found for thread id abc\n",
    );
    add("codex", "marker-bare", "no rollout found");
    add("codex", "marker-partial", "no rollout");
    add(
        "codex",
        "claude-marker",
        "No conversation found with session ID: 2222",
    );
    add(
        "codex",
        "non-ascii-before-marker",
        "\u{130} no rollout found for thread id 1",
    );
    out
}

#[test]
fn resume_failure_kind_matches_the_golden() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    let results = golden
        .cases
        .iter()
        .map(|case| Replay::plain(case.id.clone(), case.expected.clone(), run(&case.input)))
        .collect();
    assert_replay(NAME, "regenerate_resume_failure_kind_golden", &[], results);
}

/// The golden holds the generator's cases (ids and inputs) — a stale or cut-down golden fails.
#[test]
fn the_resume_failure_kind_golden_holds_every_generated_case() {
    let golden: GoldenFile<Case> = read_fixture(NAME);
    assert_header(NAME, &golden, &[]);
    assert_same_cases(
        NAME,
        golden
            .cases
            .iter()
            .map(|c| (c.id.clone(), json!(c.input)))
            .collect(),
        cases()
            .into_iter()
            .map(|(id, input)| (id, json!(input)))
            .collect(),
    );
}

#[test]
#[ignore = "regenerates the golden — run only when the native classification changed on purpose"]
fn regenerate_resume_failure_kind_golden() {
    if !regenerate_requested(NAME) {
        return;
    }
    let cases = cases()
        .into_iter()
        .map(|(id, input)| Case {
            expected: run(&input),
            id,
            input,
        })
        .collect();
    write_fixture(
        NAME,
        &GoldenFile::new(
            "AgentHarness::resume_failure_kind (WIT resume-failure-kind) of the native claude and codex harnesses: \
                    input = harness id + the evidence text (console tail and stderr tail merged); expected.kind = the \
                    AgentFailureKind variant name, or null when the text does not settle it. The guest must reproduce \
                    every case.",
            "none — inputs and outputs are plain text; guest output is compared as it is",
            &[],
            Value::Null,
            cases,
        ),
    );
}

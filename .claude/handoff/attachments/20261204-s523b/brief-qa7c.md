You are a subagent — this brief is the canonical instruction. You are the QA EXECUTOR (/engram-qa) for stage S52.3b chunk 7c (native settings views removed from the agent crate; chat-used pieces moved; asset-library tests on a Scripted stand-in; new plugin-host replays through the real wasm) of the Engram Dashboard.
Before anything read: C:/Users/kimsunzun/.claude/skills/engram-qa/references/flow.md (follow it), C:/Users/kimsunzun/.claude/skills/_shared/skill-format.md, the binding I:/Engram/apps/engram-dashboard-wt3/.claude/skill-bindings/qa.md (+ qa-verify.md). Report in English.
Repo root: I:/Engram/apps/engram-dashboard-wt3 — ALWAYS cd there explicitly in every Bash call; never run anything in I:/Engram/apps/engram-dashboard-wt3/.review-c7c/ (reviewers' frozen copy). Branch v0.5.0/feat/agent-harness-plugins, HEAD bae4fb65, chunk 7c UNCOMMITTED in the working tree. Nobody else writes this tree while you run; working-tree mutation allowed if the binding's hook check passes.

## Target
- Review baseline = bae4fb65. Target files (git diff --name-only bae4fb65 + untracked, handoff excluded):
  - .github/workflows/ci.yml
  - crates/engram-dashboard-agent/src/backend/claude/launch.rs
  - crates/engram-dashboard-agent/src/backend/claude/mod.rs
  - crates/engram-dashboard-agent/src/backend/claude/settings.rs
  - crates/engram-dashboard-agent/src/backend/codex/cmdline.rs
  - crates/engram-dashboard-agent/src/backend/codex/hook_assembly.rs
  - crates/engram-dashboard-agent/src/backend/codex/launch.rs
  - crates/engram-dashboard-agent/src/backend/codex/mod.rs
  - crates/engram-dashboard-agent/src/backend/codex/settings.rs
  - crates/engram-dashboard-agent/src/backend/codex/thread_lock.rs
  - crates/engram-dashboard-agent/src/backend/codex/usage.rs
  - crates/engram-dashboard-agent/src/backend/harness.rs
  - crates/engram-dashboard-agent/src/backend/mod.rs
  - crates/engram-dashboard-agent/src/backend/native.rs
  - crates/engram-dashboard-agent/src/backend/settings_check.rs
  - crates/engram-dashboard-agent/tests/harness_golden/mod.rs
  - crates/engram-dashboard-agent/tests/settings_golden.rs
  - crates/engram-dashboard-asset-library/src/agent_edit.rs
  - crates/engram-dashboard-asset-library/src/backends.rs
  - crates/engram-dashboard-asset-library/src/builtin.rs
  - crates/engram-dashboard-asset-library/src/catalog.rs
  - crates/engram-dashboard-asset-library/src/create.rs
  - crates/engram-dashboard-asset-library/src/edit.rs
  - crates/engram-dashboard-asset-library/src/format/frontmatter.rs
  - crates/engram-dashboard-asset-library/src/format/read.rs
  - crates/engram-dashboard-asset-library/src/host.rs
  - crates/engram-dashboard-asset-library/src/launch.rs
  - crates/engram-dashboard-asset-library/src/lib.rs
  - crates/engram-dashboard-asset-library/src/ops.rs
  - crates/engram-dashboard-asset-library/src/relink.rs
  - crates/engram-dashboard-asset-library/src/resolve.rs
  - crates/engram-dashboard-asset-library/src/validate.rs
  - crates/engram-dashboard-daemon/src/bin/roundtrip_smoke.rs
  - crates/engram-dashboard-daemon/src/lib.rs
  - crates/engram-dashboard-plugin-host/tests/builtin.rs
  - docs/reference/architecture.md
  - docs/testing-strategy.md
  - plugins/builtin-agent-harnesses/src/claude/settings.rs
  - plugins/builtin-agent-harnesses/src/codex/settings.rs
  - scripts/harness-word-gate.mjs
  - scripts/harness-word-gate.txt
  - src/util/harnessWordGate.test.ts
  - crates/engram-dashboard-agent/src/backend/codex/chat_golden.rs
  - crates/engram-dashboard-asset-library/tests/fixtures/shipped-priming-launch-texts.json
  - plugins/builtin-agent-harnesses/tests/codex_settings.rs
  - plugins/builtin-agent-harnesses/tests/codex_skill_rows.rs
- Change map: I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c7c-handoff.md; fix round 1 added agent src/backend/codex/chat_golden.rs (50 chat golden cases replayed against native chat functions), asset-library tests/fixtures/shipped-priming-launch-texts.json (+ fixture test), guest tests additions, stand-in code renames.

## Pre-decided by main
- The vitest timeout in src/util/harnessWordGate.test.ts under full-suite load (T-163, ADR-0038) is "넘어감(잠정)" if it recurs with the same symptom — label it and continue to lanes/mutation/GUI; any OTHER unlabelled failure stops per the binding.

## What to run (binding table)
- ① Full regression (CI three jobs locally per qa-verify incl. ci.yml extra steps: build-plugins, guest crate tests + fmt, harness-word gate, platform gates 4/6, plugin-host release-graph gate). Note the daemon production_wiring tests now load the built-in wasm (~66 s cold) and plugin-host builtin target ~90 s.
- Lanes: claude ON, codex ON (paths: agent backend/claude/**, backend/codex/**, backend/mod.rs, asset-library src/**, daemon src/lib.rs). Binding lane commands exactly. Additionally (cost-free): run the daemon roundtrip_smoke bin once if the binding/qa-verify names a way; otherwise report "not run — no recipe".
- ② GUI ON (smoke — chat materialize pieces moved and the settings views are gone from the native path): debug recipe if 1420 free or this worktree's vite holds it, else release. Scenes (dark): (a) harness.list claude/codex Ready; (b) launch a claude CHAT and a codex CHAT agent with a preset that carries settings + skills (use the built-in default preset if that is what the UI offers) and a claude TERMINAL agent; each reaches a ready pane; stop them; (c) open the library screen and confirm presets/skills list without new problem rows compared to what the built-in assets should show (report the problems panel text). Evidence: DOM text / invoke results / logs.
- Mutation: 1–2 lines covered by new/changed tests (e.g. agent codex/launch.rs accepts_skill_name length cap or cmdline config_lines condition against chat_golden; asset-library merge/with_note against shipped_priming_launch_texts_match_the_fixture).

## Return
Per flow §4: overall PASS / FAIL / PARTIAL; per-stage evidence; tree fingerprint (HEAD + TREE using the target list above); lane versions + live session ids left; broken-test labels; GUI evidence; mutation results; binding/ci drift; cleanup (STATUS_SAME, worktree list, leftover processes naming QA_TMP); most expensive step. Bash hygiene: one bounded wait loop per Bash call (well under 10 minutes), no orphan background tasks; keep QA state in files under $QA_TMP so a restart can resume.
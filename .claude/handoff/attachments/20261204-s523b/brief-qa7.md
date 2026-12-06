You are a subagent — this brief is the canonical instruction. You are the QA EXECUTOR (/engram-qa) for stage S52.3b chunk 7 (native shrink: native usage probers and native terminal policy removed from the agent crate; terminal mode served only by the built-in wasm plugin; native chat.legacy kept; store-limit measurements; gate list) of the Engram Dashboard.
Before anything read: C:/Users/kimsunzun/.claude/skills/engram-qa/references/flow.md (follow it), C:/Users/kimsunzun/.claude/skills/_shared/skill-format.md, the binding I:/Engram/apps/engram-dashboard-wt3/.claude/skill-bindings/qa.md (+ qa-verify.md for the full regression and the GUI recipe). Report in English.
Repo root: I:/Engram/apps/engram-dashboard-wt3 — ALWAYS cd there explicitly in every Bash call (a reviewer worktree exists at I:/Engram/apps/engram-dashboard-wt3/.review-c7/tree; never run anything there and never touch it). Branch v0.5.0/feat/agent-harness-plugins, HEAD e2db90b4, chunk 7 UNCOMMITTED in the working tree.

## Target
- Review baseline = e2db90b4. Target files = this list (from git diff --name-only e2db90b4 + untracked; exclude .claude/handoff/** which are docs rows):
  - .claude/skill-bindings/qa.md
  - .github/workflows/ci.yml
  - Cargo.lock
  - crates/engram-dashboard-agent/Cargo.toml
  - crates/engram-dashboard-agent/src/backend/claude/launch.rs
  - crates/engram-dashboard-agent/src/backend/claude/mod.rs
  - crates/engram-dashboard-agent/src/backend/claude/usage_probe.rs
  - crates/engram-dashboard-agent/src/backend/codex/launch.rs
  - crates/engram-dashboard-agent/src/backend/codex/mod.rs
  - crates/engram-dashboard-agent/src/backend/codex/thread_lock.rs
  - crates/engram-dashboard-agent/src/backend/codex/usage_probe.rs
  - crates/engram-dashboard-agent/src/backend/harness.rs
  - crates/engram-dashboard-agent/src/backend/mod.rs
  - crates/engram-dashboard-agent/src/backend/native.rs
  - crates/engram-dashboard-agent/src/backend/settings_check.rs
  - crates/engram-dashboard-agent/src/commands.rs
  - crates/engram-dashboard-agent/src/manager.rs
  - crates/engram-dashboard-agent/src/manager/prelaunch.rs
  - crates/engram-dashboard-agent/src/mechanisms/held_file.rs
  - crates/engram-dashboard-agent/src/usage/mod.rs
  - crates/engram-dashboard-agent/src/usage/probe.rs
  - crates/engram-dashboard-agent/tests/activation.rs
  - crates/engram-dashboard-agent/tests/backend_contract.rs
  - crates/engram-dashboard-agent/tests/codex_launch_live.rs
  - crates/engram-dashboard-agent/tests/launch_argv_golden.rs
  - crates/engram-dashboard-agent/tests/materialize_golden.rs
  - crates/engram-dashboard-agent/tests/usage_parse_golden.rs
  - crates/engram-dashboard-agent/tests/usage_probe_smoke.rs
  - crates/engram-dashboard-daemon/src/agent_conn.rs
  - crates/engram-dashboard-daemon/src/connection_core.rs
  - crates/engram-dashboard-daemon/src/control/commands.rs
  - crates/engram-dashboard-daemon/src/control/mod.rs
  - crates/engram-dashboard-daemon/src/harnesses.rs
  - crates/engram-dashboard-daemon/src/lib.rs
  - crates/engram-dashboard-daemon/src/usage_service/book.rs
  - crates/engram-dashboard-daemon/src/usage_service/fakes.rs
  - crates/engram-dashboard-daemon/src/usage_service/mod.rs
  - crates/engram-dashboard-daemon/src/usage_service/watch.rs
  - crates/engram-dashboard-daemon/tests/launch_kits_live.rs
  - crates/engram-dashboard-daemon/tests/mcp_manager_lifecycle.rs
  - crates/engram-dashboard-plugin-host/src/harness.rs
  - crates/engram-dashboard-plugin-host/src/lib.rs
  - crates/engram-dashboard-plugin-host/src/routed.rs
  - crates/engram-dashboard-plugin-host/src/runtime.rs
  - crates/engram-dashboard-plugin-host/tests/builtin.rs
  - docs/reference/architecture.md
  - scripts/harness-word-gate.mjs
  - scripts/harness-word-gate.txt
  - crates/engram-dashboard-plugin-host/tests/usage_probe_smoke.rs
- Change map: I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c7-handoff.md (7a/7b), I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/brief-c7d.md (7d goals); after those, review-fix rounds changed tests only (launch_kits_live codex_l8: canonical path, OSC 7501 readiness, order check, raw + component hook trust via hooks/list with a TOML key decoder; backend_contract terminal rows wrapped via resolve_program + launch_command, Q10 descendant only for console-wrapped launches, preflight via resolve_program; mcp_manager_lifecycle provisioning test in chat mode asserting "injected provision failure"; usage_probe_smoke per-process install folder + cleanup only of verified ended installs; builtin.rs capture tests with OwnTree teardown and a structural resume check, settings test pinning 13 exports) plus comment-only edits by main.
- Also covered by this QA: commit e2db90b4 (daemon data_dir in_cargo_output looks for .cargo-lock instead of .fingerprint — cargo 1.100 layout; it was committed "[qa pending]"). The full regression's daemon lib run covers its tests.
- Nobody else writes this tree while you run. Working-tree mutation allowed if the binding's hook check passes.

## What main decided to run (binding table)
- ① Full regression (CI three jobs locally per qa-verify, incl. ci.yml extra steps: build-plugins, guest crate tests + fmt, harness-word gate, platform gates 4/6, plugin-host test-support release-graph gate).
- Lanes: claude ON and codex ON (path hits: agent backend/claude/**, backend/codex/**, backend/mod.rs, usage/**, daemon src/lib.rs, launch_kits_live.rs, usage_probe_smoke.rs, backend_contract.rs, codex_launch_live.rs). Use the binding's lane commands exactly (note they now point at plugin-host usage_probe_smoke). Report each scene's result. Specifically report: codex_l8 (command line observed, OSC idle reached, order check, hooks/list trust result for the raw PermissionRequest and the component PreToolUse keys), backend_contract Q-tests (incl. Q10/Q11 with the production console line), usage smoke for both ids, claude L8. Record lanes.tsv per the binding on PASS. List the live session ids left in ~/.codex and note ~/.claude/projects sessions.
- ② GUI ON (smoke — the native launch code changed even though production terminal launches go to the plugin): debug recipe if 1420 is free or this worktree's vite holds it, else release. Scenes (dark theme): (a) harness.list shows claude and codex Ready; (b) launch one claude TERMINAL and one codex TERMINAL agent (through the plugin) and one claude CHAT (stream-json) and one codex CHAT (app-server) agent — from the UI or the bus via forward_daemon_command; confirm each reaches a live terminal / a ready chat pane (no model turn needed beyond what launch itself does), then stop them; (c) the usage slot shows real numbers or a normal state within ~30 s (not a failure). Attach evidence (DOM text / invoke results / log lines).
- Mutation (tests were added): pick 1–2 lines, e.g. the condition in agent backend/mod.rs refuse_native_terminal (its refusal test), agent backend/mod.rs usage_vendor_key case-fold/trim (its key tests), or the resumes_by_argv / capture-start decision in agent mechanisms/held_file.rs against plugin-host builtin.rs a_resume_builtin_codex_terminal_spawn_starts_no_capture (the coder asked QA to confirm that test fails when the capture is wrongly started).

## Return
Per flow §4: overall PASS / FAIL / PARTIAL; per-stage evidence; tree fingerprint (HEAD + TREE per the binding, using the target list above); lane versions + live session ids left; broken-test labels; GUI evidence; mutation results; binding/ci drift; cleanup (STATUS_SAME, worktree list, leftover processes naming QA_TMP); most expensive step. Bash hygiene: one bounded wait loop per Bash call, no orphan background tasks.
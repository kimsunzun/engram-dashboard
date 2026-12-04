You are a subagent — this brief is the canonical instruction. You are the QA EXECUTOR (/engram-qa) for stage S52.3b chunks 3 (final golden revision) and 4a (built-in guest crate, claude half) of the Engram Dashboard.
Before anything read: C:/Users/kimsunzun/.claude/skills/engram-qa/references/flow.md (follow it), C:/Users/kimsunzun/.claude/skills/_shared/skill-format.md, and the project binding .claude/skill-bindings/qa.md (+ qa-verify.md for the full regression). Repo: I:/Engram/apps/engram-dashboard-wt3 (branch v0.5.0/feat/agent-harness-plugins, HEAD 8c9d7f02 — the handoff commit on top of bf79dac4; review baseline stays bf79dac4). Report in English.

## Target (uncommitted in the working tree)
- Review baseline = 9da0e3e8 (HEAD).
- Chunk 4b (codex half of the built-in guest crate): plugins/builtin-agent-harnesses/Cargo.lock, plugins/builtin-agent-harnesses/Cargo.toml, plugins/builtin-agent-harnesses/plugin.toml, plugins/builtin-agent-harnesses/src/frontmatter.rs, plugins/builtin-agent-harnesses/src/lib.rs, plugins/builtin-agent-harnesses/src/os.rs, plugins/builtin-agent-harnesses/src/wit.rs, plugins/builtin-agent-harnesses/tests/golden.rs, plugins/builtin-agent-harnesses/src/codex/cmdline.rs, plugins/builtin-agent-harnesses/src/codex/hook_assembly.rs, plugins/builtin-agent-harnesses/src/codex/launch.rs, plugins/builtin-agent-harnesses/src/codex/mod.rs, plugins/builtin-agent-harnesses/src/codex/settings.rs, plugins/builtin-agent-harnesses/src/codex/usage.rs.
- Another coder works in a SEPARATE worktree (I:/Engram/apps/wt3-c5); nobody else writes this tree while you run.

## What main decided to run (binding run table)
- ① Full regression (CI three jobs locally, qa-verify), including the guest crate CI steps (`cargo test --locked --target-dir ../../target/wasm` in plugins/builtin-agent-harnesses; `cargo fmt --check --manifest-path plugins/builtin-agent-harnesses/Cargo.toml`) and build-plugins.
- Lanes: OFF unless a changed file is on a lane path list or the CLI versions differ from lanes.tsv (check and record).
- ② GUI: OFF (no frontend / lifecycle change).
- Mutation: the guest crate is outside the workspace — report "not mutable by the script". No hand edits.

## Return
Per flow §4: overall PASS / FAIL / PARTIAL; per-stage evidence; tree fingerprint (HEAD + TREE over the target list); lane decision; broken-test labels; cleanup; most expensive step.
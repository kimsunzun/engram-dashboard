You are a subagent — this brief is the canonical instruction. You act as the CODER for a QA-found defect in chunk 6 (switch-over) of stage S52.3b of the Engram Dashboard.
Repo: I:/Engram/apps/engram-dashboard-wt3 (git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD 70c8a896 with chunk 6 UNCOMMITTED in the working tree — QA measured tree 8dc42976e86ebb59c687ddb551362817fc68b409). Do not cd elsewhere. Never use bare git stash. You are the only writer.

## Must read
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c6-handoff.md (chunk 6 module map) and I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c5-handoff.md (chunk 5: probe runner, ProbeReq, resolved CLI, host vs guest work rules).
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md (design principles: OS branching only in platform ADR-0266; host does host work; comments in English), C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md, .claude/skill-bindings/code-conventions.md.

## Defect (QA GUI, real machine)
With the built-in plugin the usage slot shows "Not installed" for both claude and codex. Daemon log: `usage::process: usage query: program not found program=claude` (and codex). On this PC both CLIs are npm .cmd shims (`where` lists npm\claude, npm\claude.cmd, npm\codex, npm\codex.cmd). QA's reading (verify in code): the guest's usage_probe_spec (plugins/builtin-agent-harnesses/src/wit.rs:~106) ignores ProbeReq.resolved_cli and the specs (claude/usage.rs:~109, codex/usage.rs:~84) pass the bare program name; OsProbeChild::spawn (crates/engram-dashboard-agent/src/usage/process.rs) does Command::new("claude"), which on Windows only finds claude.exe. The native prober wraps with console_command (cmd.exe) and works; terminal launches through the plugin resolve correctly (npm\claude.CMD through the console line).

## Goal
Usage probes through the plugin start the same program the terminal launch would start, including .cmd/.bat shims, on every OS. Decide the smallest correct fix consistent with chunk 5's rules (host does resolution and OS-specific wrapping; guest output is not trusted to do host work; secret rule unchanged). Expected shape (confirm in code): the host probe runner resolves the spec's program the same way the terminal launch resolves its CLI (or uses the resolved CLI the host already passed in ProbeReq), and runs shims through the platform's console-line spawn like launches do — OS branching only inside the platform crate. If the guest must change (e.g. to use resolved_cli), the guest goldens must still pass. Before coding, count the call sites and say which side you change and why.
Tests: a test that fails today — a probe whose program is only reachable as a .cmd shim (Windows) is started (use a temp folder on PATH with a tiny shim, or the existing probe test seams); keep non-Windows behaviour pinned. Do not run live lanes (QA does).

## Run
node scripts/build-plugins.mjs; cargo test for every crate touched (qa.md module lines; -- --test-threads=4 for agent/daemon/platform); guest crate tests if touched (cd plugins/builtin-agent-harnesses && cargo test --locked --target-dir ../../target/wasm) and guest fmt; node scripts/harness-word-gate.mjs; cargo fmt --all --check; ci.yml platform gate lists if you add OS cfg outside platform.

## Rules
Forbidden: spawning subagents, git commit/push/stash/reset/checkout, editing ADRs or docs/tracking.md. Order edits so the build stands. Promise comments right above code that could break them. Temp files prefixed C6U- and removed.

## Return (English)
Root cause confirmed or corrected (with file:line); change summary + files; tests (commands, counts, test-name diff lost 0 / added N); self-check and doubts; differences from this brief; most expensive step.
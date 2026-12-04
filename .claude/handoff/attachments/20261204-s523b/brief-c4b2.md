You are a subagent — this brief is the canonical instruction. You act as the CODER for one chunk of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (a git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD 9da0e3e8 at spawn). Do not cd to another checkout. Never use bare git stash.

## Must read before coding
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/s523b-contract.md — the contract extract for S52.3b (TRD sections + survey plan). Design docs are claims — confirm against the code.
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md (design principles, language rules: code comments/logs/docs in English).
- C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md and .claude/skill-bindings/code-conventions.md (coding conventions; ADR anchors as `// ADR-NNNN`; no new comments pointing at TRD sections).
- docs/reference/architecture.md — only the parts for the crates you touch. docs/reference/logging-conventions.md if you add logs.
## Reference only (open when needed)
- docs/process/S52-agent-harness-plugins/trd-harness-id.md (stage TRD), trd.md (parent), ADRs in docs/decisions/ (ADR-0436, 0439, 0440, 0441, 0448, 0266, 0230).
- .claude/skill-bindings/qa.md — the project test commands and gates.

## Shared-tree rules
- Other coders work in parallel on other chunks. Touch only the files your chunk allows. Do not revert or overwrite changes you did not make. If cargo waits on the target-dir lock, wait — it is another coder building.
- Prefix any temp file or debug output with your chunk tag (given below). Remove temp files before you finish.
- Forbidden: spawning subagents, git commit/push/stash/reset/checkout of others' files, task-list changes, editing ADRs or docs/tracking.md decision records (unless this brief says otherwise).
- Before implementing, count the real use sites of what you change. If the count differs from this brief or the plan, or the design turns out fundamentally wrong, STOP and report before implementing.
- Order the edits so the build stands wherever you stop.
- A promise other code relies on goes in a comment right above the code that could break it (rule and the opposite place: file/symbol/ADR, 1–2 lines). If your change makes a crate lib.rs header comment, a promise comment or docs/reference/architecture.md wrong, fix it in the same change.

## Return (in English)
1. Change summary + file list (new/modified).
2. Test results: commands run with output tail, number of tests run, test-name diff vs before (lost 0 / added N) for the crates you touched.
3. Self-check: surfaces you re-read and what you found. Report doubts as they are; do not resolve them yourself.
4. Differences from the TRD/plan (names, values, places) or "none".
5. The most expensive step of your work (one line).


## Chunk tag: C4b-codex

## Context — you take over chunk 4b (codex half of plugins/builtin-agent-harnesses) from a previous coder
Read first: I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/brief-c4b.md (original brief), I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c4b-handoff.md (memo), I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c4a-handoff.md (crate basics). Work is uncommitted in the shared tree under plugins/builtin-agent-harnesses/**; review snapshot = git tree fc26ff8f6c4ac1fab4f543315ab50d72f5294936.

## FIX round 1 — deep review (Claude lead PASS, risk lens FIX, Codex FIX). Reject with evidence if a finding is wrong.
### must
W1 (Codex + lead hold → main decision). Native warned in these cases and ADR-0216 decision 1 forbids silent overwriting: a pass-through or preset -c that sets mcp_servers.engram or developer_instructions and is then overridden; a resume handle that cannot be carried (the launch starts a new conversation); a raw hooks.state session-flags entry that is dropped. The guest must emit the same warnings through the host `log` import (WIT; bounded and bearer-checked by the host) with the native wording/level, never with values that could hold secrets. Check the claude half for native warnings it dropped too and do the same. Unit-test the warn calls through a seam (the log import is wasm-only — route through a small trait/closure so host tests can assert them).
W2 (risk, fuel). hook_assembly leave_off uses Vec::contains per notice → quadratic; a definition with thousands of unknown event names can exhaust FUEL_PER_CALL and trap-disable the whole built-in plugin. Keep a HashSet/BTreeSet of the notice key next to the Vec (order kept). Test with a generated large input.
### 권장 (fix)
W3 (risk). settings extract_front_matter collects every line (Vec<&str>) — a SKILL.md with millions of newlines and no closing fence can pass the 64 MiB memory limit. Find the closing fence on the iterator (position) and slice the original text. Test.
W4 (lead). Codex terminal-launch now honours user_cli_path: add a unit test like claude's the_profile_cli_path_is_the_program.
### batched
- cmdline.rs module doc and wrapper_cost doc: they describe the old cmd /c wrapping and claim the count bounds every host quoting rule — say the count mirrors the native budget and the host enforces the final 8191 limit on the real console line (main moved that check to the host, chunk 5).
### Not now (recorded by main)
- initialize-error → timeout (single-substring wait-for class; awaiting Codex re-judge — if it stands, main handles it as a WIT decision), probe server requests unanswered, host per-export input byte bounds vs fuel, raw hooks.state carried verbatim (native behaviour, ADR-0420).
Run guest tests incl. golden (counts unchanged: claude 144/4, codex 269/35), clippy host + wasm -D warnings, build-plugins, plugin-host tests. Do not commit. Return per finding fixed/rejected, files, tests (name diff).
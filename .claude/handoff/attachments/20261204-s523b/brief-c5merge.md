You are a subagent — this brief is the canonical instruction. You act as the CODER for one chunk of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (a git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD 6208c332 at spawn, with a merge of branch s523b-c5 IN PROGRESS (staged, not committed)). Do not cd to another checkout. Never use bare git stash.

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


## Chunk tag: C5-merge

## Goal — integrate chunk 5 (branch s523b-c5, reviewed PASS) into this branch; the merge is already started (`git merge --no-commit --no-ff s523b-c5`) and staged.
Read first: I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c5-handoff.md (chunk 5 module map) and I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c4a-handoff.md (WIT env-keep from chunk 4a).
1. Resolve the one conflict in crates/engram-dashboard-agent-harness-api/wit/agent-harness.wit (lines: 119:<<<<<<< HEAD, 131:>>>>>>> s523b-c5). Both sides only edited doc comments plus 4a's new `env-keep` field: keep 4a's env-keep field and its doc; keep the stricter/newer wording from both (4a: env-remove/env-keep names ASCII case-insensitive on every OS; host sets ENGRAM_* only when it found the CLI; session args written by an overriding guest; resume words. chunk 5: launch-req fields at materialize vs terminal launch, no write-file substitution, empty agent id / epoch 0 without control, stderr-lines lower bound, steps ≤ 32). No contradictions may remain — read the whole merged doc of probe-spec, probe-output, launch-req, mail-attachment, session-ref.
2. Wire env-keep on the host: chunk 5's convert::probe_script set env_keep empty with a comment; now pass the guest's env_keep through to the probe runner, which already honours it (names compare ASCII case-insensitively; env-keep protects against removal only). An ENGRAM_* name in env_keep must be ignored (the host always removes ENGRAM_* — chunk 5 rule). Add/adjust a test.
3. Build and test the integrated tree: node scripts/build-plugins.mjs; cargo test -p engram-dashboard-plugin-host; -p engram-dashboard-agent -- --test-threads=4; -p engram-dashboard-asset-library; -p engram-dashboard-daemon -- --test-threads=4; the guest crate tests (cd plugins/builtin-agent-harnesses && cargo test --locked --target-dir ../../target/wasm) incl. golden; node scripts/harness-word-gate.mjs; cargo fmt --check. Fix only integration breakage (compile errors, test expectations changed by the other side); report anything that looks like a real conflict of behaviour instead of resolving it by guess.
Do NOT commit (main commits the merge). Do not touch files outside what the merge or the env-keep wiring needs.
Return: conflict resolution summary (quote the final doc lines that combine both sides), env-keep wiring, files touched beyond the merge, test results with counts.
You are a subagent — this brief is the canonical instruction. You act as the CODER for one chunk of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (a git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD cbb5aec6 at spawn). Do not cd to another checkout. Never use bare git stash.

## Must read before coding
- C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/s523b-contract.md — the contract extract for S52.3b (TRD sections + survey plan). Design docs are claims — confirm against the code.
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

## Chunk tag: C1-runtime

## Goal — chunk 1 (plan item A): plugin-host runtime leftovers
Done when all of these hold and `cargo test -p engram-dashboard-plugin-host` (all features the crate tests with, see qa.md) and `cargo test -p engram-dashboard-daemon` are green:
1. Epoch ticker only while a call is in flight (today `HostEngine::new` starts a `plugin-epoch` thread that ticks every 10 ms for the engine's life). Deadline/epoch semantics of calls must stay the same; keep the existing budget tests green and add a test that the ticker is idle with no call in flight (via a seam/counter, not timing).
2. At shutdown (`HarnessRegistry::shutdown` → `PluginShared::stop`), queued (not yet started) calls answer `CallError::Stopped` instead of running to the end. The in-flight call keeps its existing behaviour. Update the doc comment that says "once its queued calls are answered". Test it.
3. Parallel module loading: `load_modules` runs one load per plugin, bounded by core count (`std::thread::available_parallelism`), with the pool size as a parameter the test sets. Each row turns Ready/Error on its own. The built-in manifest stays admitted first (registry order = admission order, not load-finish order). Daemon `harnesses.rs` `spawn_module_load` (today one `plugin-load` thread) uses the pool. Test from the TRD: with the pool sized to at least two, one plugin held in its load does not keep another from turning Ready (use a hold seam, not sleeps-as-sync).
4. A `test-support` cargo feature on plugin-host with a file-import delay hook (in `imports.rs`), plus an integration test that drives a slow guest-issued file import through `Runtime::run` into `trap_counts` (proves end to end that the recorded file time reaches the trap-count exception). Use an existing test plugin under tests/plugins if one issues a file import; if none does, report before building a new wasm test plugin.
5. CI: add a release-graph gate step in .github/workflows/ci.yml that plugin-host `test-support` stays out of the daemon (and shell/cli) production graph, in the same form as the existing base/platform/transport `test-support` gate steps (~lines 803-960, 1220-1260). Keep the existing plugin-host gates working.
Allowed files: crates/engram-dashboard-plugin-host/** (runtime.rs, registry.rs, imports.rs, Cargo.toml, tests/**), crates/engram-dashboard-daemon/src/harnesses.rs (+ its tests), .github/workflows/ci.yml (only the new gate step and plugin-host test invocations if the feature needs it), Cargo.lock only if cargo changes it. Not allowed: crates/engram-dashboard-agent/**, crates/engram-dashboard-platform/** (other coders).
Risk area: concurrency and process shutdown — be explicit in comments about who joins which thread and what a queued caller sees.
You are a subagent — this brief is the canonical instruction. You act as the CODER for one chunk of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (a git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD bf79dac4 at spawn). Do not cd to another checkout. Never use bare git stash.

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


## Chunk tag: C4a-guest

Also must read: C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/parent-trd-3.md (parent TRD §2 boundaries, §3.1 WIT, §3.3 plugin.toml manifest — the manifest shape is defined there), crates/engram-dashboard-agent-harness-api/wit/agent-harness.wit and the api crate's `guest` feature / `export_harness_plugin!`, scripts/build-plugins.mjs (its WORKSPACES list already notes the built-in case), ADR-0436, 0438, 0441.

## Goal — chunk 4a (plan item C, claude half): the built-in guest crate `plugins/builtin-agent-harnesses`
- New crate (wasm32-wasip2, NOT a workspace member, its own Cargo.lock, built with --locked): Cargo.toml/lock, `plugin.toml` per parent §3.3 (ids `claude`, `codex`; chat mechanism `legacy`; terminal table; `session_id_source` = the pid-json mechanism for claude, the held-file-thread-id capture for codex — use the manifest field names §3.3 defines), `overrides()`.
- claude exports ported from native (main decided: copy/port the native logic, guarded by the goldens — no shared pure crate): materialize, terminal-launch (size args assuming Windows console wrapping), resume-failure-kind, the 13 `settings-*`, `usage-probe-spec` / `usage-parse`; its own `FrontMatterParser` (the host keeps its own). Sources: agent `backend/claude/{mod,launch,settings,usage_probe}.rs`, `backend/settings_check.rs` and what they call. The codex exports are chunk 4b — leave them not overridden.
- `scripts/build-plugins.mjs`: the single-folder (non-workspace) case, output `plugins/builtin-agent-harnesses/harnesses.wasm`, built under `target/wasm` (keep the existing LNK1104 path rule the script follows); `.gitignore` the built wasm.
- CI: guest host-target unit tests (`--locked`, outside the workspace) and the wasm build; every job that tests daemon or plugin-host already runs build-plugins — make sure the new crate builds there too (ci.yml and cross-platform.yml). Another coder (chunk 5, separate worktree) edits ci.yml plugin-host gate lists — keep your ci.yml edits in NEW separate steps, do not reflow existing ones.
- Golden replay (guest host tests): replay the claude TERMINAL cases of crates/engram-dashboard-agent/tests/fixtures/harness-golden/*.json by relative path, applying the fixture header's guest_rules. IMPORTANT: the rule semantics are being revised right now by the chunk-3 coder (new rule S8: every rule touches the expected/native side only; the guest output is compared exactly; chat cases marked chat.legacy; probe declared steps vs host-observed writes). Build the crate, manifest, build script, CI and the exports FIRST; write the replay harness LAST, and before writing it re-read the fixture header `comparison` text (main will tell you when the revised fixtures have landed in the tree; if they have not when you get there, stop and report).
Done when: the guest crate builds to wasm via build-plugins; its host unit tests pass, including the golden replay of every claude terminal case not marked native-only/host-side/chat.legacy; CI steps added; workspace build unaffected. Count and list the claude golden cases you replay vs skip.
Allowed files: plugins/builtin-agent-harnesses/**, scripts/build-plugins.mjs, .gitignore, .github/workflows/ci.yml and cross-platform.yml (new steps only). Not allowed: crates/** (read only), the golden fixtures (read only).
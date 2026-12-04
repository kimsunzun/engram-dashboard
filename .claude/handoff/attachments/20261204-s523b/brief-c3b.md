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

## Chunk tag: C3-golden

## Context — you take over chunk 3 (golden recordings) from a previous coder
Read first: C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/brief-c3.md (the original chunk-3 brief — its goal, location and allowed files still hold) and the previous coder's handoff memo C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/c3-handoff.md. The work is uncommitted in the shared tree: crates/engram-dashboard-agent/tests/{harness_golden/mod.rs, materialize_golden.rs, settings_golden.rs, usage_parse_golden.rs, resume_failure_kind_golden.rs, fixtures/harness-golden/*.json}. Snapshot of the current state = git tree 6a5fe514e8544f10cdf3c19d9903d381e2acd312.
Two review rounds found that the golden fixtures exempt too much: whole fields excluded by marks or masked by normalization, so a wrong guest re-implementation can pass. Main decided to close this STRUCTURALLY instead of patching cases. Rules (apply everywhere):

S1. No whole-field exclusion. A mark may only (a) name exact lines/entries by index or key, or (b) state a transform the guest test applies to BOTH sides before an exact compare. Never drop an array or object from comparison.
S2. native_only — allowed only where the WIT cannot carry the native behaviour: the codex read-error pair `result` (no read-error position in WIT probe-output) and, in codex/server-request-refused-while-waiting, ONLY the two refusal lines of `written` (by index); initialize / initialized / account/rateLimits/read lines stay binding. The three timeout cases: the host answers timeout itself under the WIT and never calls usage-parse — reword their mark as host-answered (not "guest cannot reproduce"), keep `written` binding.
S3. Usage probe command (claude/success-full, codex/success-full): compare program, args, env_set and files exactly, after projecting the absolute scratch paths to their relative form (e.g. `<scratch>/settings.json`) on both sides; exclude only `cwd` (host sets it). codex has no scratch paths, so its command compares fully.
S4. Materialize host-side parts: record the guest-level expectation, not an exclusion. For args/env in control launches, list the exact entries the host adds or substitutes (by env key, e.g. ENGRAM_TOKEN / ENGRAM_CONTROL_URL / ENGRAM_CLI_EXE, the CLI folder prepended to PATH, the token placeholder in a codex arg) and define the transform (remove host-added env keys, undo the PATH prepend, substitute the placeholder) applied to both sides; everything else in args/env compares exactly (resume args, profile env, --mcp-config, --allowedTools, --disallowedTools, mcp_servers.engram=…, CODEX_INTERNAL_ORIGINATOR_OVERRIDE …).
S5. claude/terminal/skill-empty-name: the refusal is host-side (dispatch confinement) but the guest must still produce the operation the host rejects — record the guest ops (the link op) instead of `ops: []`, and mark only the refusal text as host-side.
S6. OS: goldens are recorded on Windows and CI runs these tests on Windows only. Remove masked comparison: on Windows every case compares exactly (including hook-counted `needed`, both hook-edge verdicts, the chat contrast case); on other OSes, OS-dependent cases are SKIPPED explicitly (a named list, counted and printed), never compared through masks. The input-equality check (cases() vs golden) must pass on every OS: generate OS-dependent inputs from Windows constants or skip them with the same list. A string `needed` must never compare equal to a number.
S7. Keep: constants object, regenerate env-var guard + Windows assert, the four id/input guard tests, \\localhost root, raw hook text, one OS predicate. The fixture header must state these rules in plain words for the guest-crate author.

Not in scope (waits for the user): stand-in YAML parser answers, codex initialize clientInfo.version pin. Do not touch launch_argv_golden.rs or its fixture (note: running with --include-ignored would regenerate it; do not).
Done when: golden tests + launch_argv_golden pass on Windows; regeneration twice is byte-identical; `cargo test --target x86_64-unknown-linux-gnu --no-run` (or cargo check --tests for linux) compiles; and you can show, per S-rule, one mutation of a fixture expected value in a previously exempted spot that now makes the replay fail (list them).
Allowed files: the chunk-3 test files and fixtures listed above only.
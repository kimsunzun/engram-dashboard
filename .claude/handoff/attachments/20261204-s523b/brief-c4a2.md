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

## Context — you take over chunk 4a (built-in guest crate plugins/builtin-agent-harnesses, claude half) from a previous coder
Read first: C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/brief-c4a.md (the original brief — goal, allowed files), the previous coder's memo C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/c4a-handoff.md, C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/parent-trd-3.md. The work is uncommitted in the shared tree (plugins/builtin-agent-harnesses/**, scripts/build-plugins.mjs, .gitignore, ci.yml/cross-platform.yml steps, the WIT env-keep field + api crate + plugin-host convert.rs carry line). Review snapshot = git tree b88c4c0bad04b574552c538574965038896999e1. The chunk-3 golden fixtures in the tree are final for now (main commits them before your chunk).

## FIX round 1 — code review (deep: Claude lead + risk lens + Codex) of chunk 4a. If a finding is wrong, reject it with evidence instead of implementing.
### must
M1. CRLF: the test the_manifest_names_the_module_and_the_overridden_harness (src/lib.rs) checks plugin.toml with contains("\nwasm = …\n"); on a CRLF checkout (core.autocrlf, Windows CI) it fails. Compare line by line (`.lines()`) or normalize CRLF first. Check every other include_str!/text test in the crate for the same.
### 권장 (fix these)
R1 (all three reviewers). WIT doc: env-keep and env-remove name matching is ASCII case-insensitive (native keeps CLAUDE_CONFIG_DIR / CLAUDE_CODE_OAUTH_TOKEN with eq_ignore_ascii_case on every OS); say so like env-remove-prefixes; and say env-keep protects against removal only (env-set still applies after).
R2. WIT doc of resume-failure-kind: list the known words and their spelling (the agent AgentFailureKind variant names the guest returns, e.g. NoConversationToResume) so the host mapping cannot silently turn them into "other".
R3. A plugin-host test that parses ../../plugins/builtin-agent-harnesses/plugin.toml with the real manifest parser (plugin-host manifest.rs parse_manifest) — a typo there disables claude and codex at once. (plugin-host test files are allowed for this one test.)
R4. CI: cargo fmt --check for the guest crate (`--manifest-path plugins/builtin-agent-harnesses/Cargo.toml`) next to the workspace fmt step; rename the "plugin-host: build the test plugins" step text (ci.yml ~135-143 and cross-platform.yml) since it also builds the built-in module.
R5. Tests that cannot fail: every_claude_case_is_replayed_or_listed_native_only is true by construction. Assert skipped ids ⊆ claude/chat/ for every fixture and pin the replayed/skipped counts (144/4).
R6. claude/launch.rs unit tests: user_cli_path → program (main decided: honour user_cli_path as the WIT doc says; record the difference from native "claude" in the report), and SessionRef::Fresh — neither is exercised by the goldens.
R7. settings_* exports in src/wit.rs answer claude policy for any harness id; guard on the claude id like materialize/terminal-launch, and fix the module header wording.
R8. Input limits (fuel traps count toward disabling the whole built-in plugin): (a) usage_text::key_at scans whole character runs for fixed-width patterns (AKIA{16}, gh*_{36}, AIza{35}) — O(n²) on repeated runs; cap each run at the width it needs. (b) settings::folder_load_set does a linear texts.iter().find per entry — build a map once. Add a test with a large input for each.
R9. serde_json float_roundtrip in the guest Cargo.toml (the daemon has it through feature unification), so raw-settings floats round-trip identically.
R10. Measure the built harnesses.wasm against the plugin-host store limits now (MAX_TABLE_ELEMENTS = 10,000 and memory limit in plugin-host runtime.rs): report the module's initial table size and memory (wasm-tools or wasmparser via a small script). If over a limit, stop and report — do not change plugin-host limits.
### batched (wording — do these too, they are in your files)
- WIT mail-attachment: the host sets ENGRAM_CLI_EXE and the PATH entry only when it found the CLI (native backend/mod.rs ~87).
- lib.rs CLAUDE doc "The harness ids" → singular; plugin.toml note that new_session_args / resume_args must agree with terminal_launch.

### Not to fix (main decided)
- claude probe wait-for matching an echo line, and the codex "id":1 prefix: same class — the WIT wait-for takes one substring; recorded as a decision for chunk 4b/5.
- link-dir target check, Windows device names in link names, fuel on hostile front matter, codex lock-file pattern grammar, non-UTF-8 paths: host-side, handed to chunk 5.
- is_yaml_value parity: chunk 4b. Dev builds showing an Error row for the built-in plugin until the switch-over (chunk 6): accepted.

Allowed files: as the original brief, plus the WIT file and api crate (doc/record only), plugin-host convert.rs (no change expected) and one new plugin-host test for R3. Run: guest tests (host target) incl. golden, guest clippy (host + wasm), build-plugins, api crate tests, plugin-host tests (after build-plugins). Return: per finding fixed/rejected, files, tests (counts + name diff), R10 measurements, doubts.
After this round you will likely continue with chunk 4b (codex half) — main will send that brief.
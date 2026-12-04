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

Must read also: I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/brief-c4a.md (original guest-crate brief), I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c4a-handoff.md (crate layout, golden replay, gotchas, what a codex port needs), I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/parent-trd-3.md, the WIT. Chunks 3 and 4a are committed (the guest crate plugins/builtin-agent-harnesses exists with the claude half; goldens final).

## Goal — chunk 4b (plan item C, codex half): port the native codex terminal policy into the built-in guest crate
- codex exports: materialize, terminal-launch (command-line budget sized assuming Windows console wrapping, hook assembly, -c guards, priming), resume-failure-kind, the 13 settings-* (incl. hooks, skills, CODEX_HOME rules — the guest gets native places from the host), usage-probe-spec (must equal constants.probe_specs.codex in usage-parse.json) / usage-parse. Sources: agent backend/codex/{mod,launch,settings,cmdline,hook_assembly,usage_probe,usage}.rs and what they call (backend/settings_check.rs, hooks.rs, usage/*). Add the codex pairs to overrides(); replace the non-claude settings fallbacks in wit.rs with the codex policy.
- is_yaml_value parity: the host version parses into its Node type and refuses {a: 1, a: 2}, @scope/pkg and others (asset-library frontmatter tests) — make the guest refuse the same; add unit rows.
- Golden replay: extend tests/golden.rs to every codex TERMINAL case not listed in native_cases (chat cases skipped), including the new codex/terminal/caller-literal-engram-token-with-control; port the codex session-flags normalization the fixtures use ({session-flags} in inputs, <session-flags> in outputs — see harness_golden/mod.rs in the agent tests). Pin the codex replayed/skipped counts like the claude ones.
- Main decided (record in your report): the codex wait-for texts stay "id":1 / "id":2 as the golden pins them (risk of "id":10… accepted for now; T-163).
- Keep the claude half unchanged; guest unit tests + golden + clippy (host and wasm, -D warnings) + build-plugins + plugin-host tests (builtin_manifest) green. Re-measure the module size and table/memory against the store limits.
Size: hook_assembly (~2.3k), settings (~2k), cmdline (~1k) are large — order the work so the crate builds after each export; if it grows beyond one coder's reach, stop and report a split (settings vs launch+usage).
Allowed files: plugins/builtin-agent-harnesses/** only (crates/** read only). Do not commit.
You are a subagent — this brief is the canonical instruction. You act as the CODER for chunk 7c of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD bae4fb65, pushed; working tree clean apart from untracked handoff attachments). ALWAYS cd to I:/Engram/apps/engram-dashboard-wt3 explicitly in each Bash call. Do not cd to another checkout. Never git stash/commit/reset/checkout. You are the only code writer in this tree.

## Context
Chunk 6 moved terminal mode of claude/codex into the built-in wasm plugin; chunk 7 (commit e7156c45, ADR-0459) removed the native terminal policy and native usage probers but KEPT the native settings views (claude settings.rs ClaudeSettingsCheck, codex settings.rs view, each backend's settings_view) because (a) the asset-library tests use them as their oracle (AgentBackends::native() at ~40 sites, shared fixtures in lib.rs, ops.rs, host.rs, launch.rs, create.rs, edit.rs, agent_edit.rs, relink.rs) and (b) chat materialize still calls pieces of those files (claude settings.rs merge / merge_two / without_repeats; codex CODEX_SETTINGS_CHECK.accepts_skill_name / command_line_fits / MAX_SKILL_NAME_CHARS; codex settings.rs reason / config_lines / split_config_line used by cmdline.rs), and six codex flag constants (CD_FLAG, SANDBOX_FLAG, SANDBOX_WORKSPACE_WRITE, APPROVAL_FLAG, APPROVAL_ON_REQUEST, RESUME_SUBCOMMAND) are read only through counted_args_with's terminal arm reached from the view's line count. In production RoutedHarness asks the PLUGIN for settings_view in both modes, so the native views are dead in production.
Chunk 7c (ADR-0459 consequence): delete the native settings views and everything only they reach; move the chat-used pieces out (or keep them where they are under an S52.5 gate entry if moving is not worth it — say which); switch the asset-library tests (and any other tests) off the native views onto another oracle; end state: no harness-word gate entry with until=S52.3b remains.

## Must read
- I:/Engram/apps/engram-dashboard-wt3/docs/decisions/0459-native-backends-keep-only-chatlegacy-and-the-named.md (decisions 1–5, consequences).
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c7-handoff.md (module map of chunk 7a/7b) — later rounds: OwnTree/structural resume test in plugin-host builtin.rs, codex_l8 hook trust, usage smoke cleanup.
- I:/Engram/apps/engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/trd-harness-id.md §3 gate rule (line ~75) and §3.7.
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md; C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md and I:/Engram/apps/engram-dashboard-wt3/.claude/skill-bindings/code-conventions.md; I:/Engram/apps/engram-dashboard-wt3/docs/reference/architecture.md (I13 etc.).
## Reference only
- I:/Engram/apps/engram-dashboard-wt3/.claude/skill-bindings/qa.md (test commands); docs/tracking.md T-163 (chunk 7 lines ~745); ADR-0438 (settings view contract / FolderReads), ADR-0441, ADR-0458.

## Work in two steps
STEP 1 — survey, then STOP and return (no edits):
(a) the real removal list (file + symbol, counted) and the kept-and-moved list with each piece's production caller;
(b) every test that uses the native views as oracle (count per file) and your proposal for the replacement oracle. Candidates: a test-support settings view in asset-library (or agent) backed by the harness-golden settings fixtures; the real built-in plugin through plugin-host (dependency direction! asset-library must not depend on plugin-host if it does not today — check Cargo.toml); a small scripted fake where the test only needs shape. Prefer the option that keeps each test's property meaningful and adds the least code; say per test group which you would use;
(c) gate list end state;
(d) size and, if more than ~30 files, a sequential split along file overlap, each part ending green;
(e) anything where removal would change production behaviour, or where the plan and code disagree;
(f) which existing tests/goldens prove the plugin's settings answers equal what the native views gave (guest replay of settings.json) so coverage is not lost.
STEP 2 — after main's reply, implement; order edits so the build stands wherever you stop; run node scripts/build-plugins.mjs; cargo test for touched crates (per qa.md module lines, -- --test-threads=4 where the binding says); node scripts/harness-word-gate.mjs; platform gates 4/6 as ci.yml runs them; cargo fmt --all --check.

## Shared-tree rules
- Count real use sites before deleting; if counts differ from this brief or deletion would change production behaviour, STOP and report.
- A promise other code relies on goes in a comment right above the code that could break it (rule + opposite place, 1–2 lines). If your change makes a lib.rs header, promise comment or architecture.md wrong, fix it in the same change; search the whole doc set for the same fact.
- Forbidden: spawning subagents, git commit/push/stash/reset/checkout, task-list changes, editing ADRs or docs/tracking.md. Bash: one bounded command per call, no orphan background processes. Temp files prefixed C7C-, removed with bash ~/.claude/references/recycle.sh before you finish.

## Return (English)
Step 1: (a)–(f). Step 2: change summary + files; test results (commands + tail, counts, test-name diff vs HEAD: lost with where each now lives / added); self-check and doubts; differences from plan or "none"; most expensive step.
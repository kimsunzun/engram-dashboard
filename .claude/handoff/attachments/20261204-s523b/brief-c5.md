You are a subagent — this brief is the canonical instruction. You act as the CODER for one chunk of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: YOUR OWN worktree I:/Engram/apps/wt3-c5 (branch s523b-c5, created by main at bf79dac4 from v0.5.0/feat/agent-harness-plugins). Start EVERY shell command with `cd I:/Engram/apps/wt3-c5 &&` — your shell starts in another checkout. Never touch I:/Engram/apps/engram-dashboard-wt3 (other coders work there). Never use bare git stash.

## Must read before coding
- C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/s523b-contract.md — the contract extract for S52.3b (TRD sections + survey plan). Design docs are claims — confirm against the code.
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md (design principles, language rules: code comments/logs/docs in English).
- C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md and .claude/skill-bindings/code-conventions.md (coding conventions; ADR anchors as `// ADR-NNNN`; no new comments pointing at TRD sections).
- docs/reference/architecture.md — only the parts for the crates you touch. docs/reference/logging-conventions.md if you add logs.
## Reference only (open when needed)
- docs/process/S52-agent-harness-plugins/trd-harness-id.md (stage TRD), trd.md (parent), ADRs in docs/decisions/ (ADR-0436, 0439, 0440, 0441, 0448, 0266, 0230).
- .claude/skill-bindings/qa.md — the project test commands and gates.

## Shared-tree rules
- You are alone in your worktree. Touch only the files your chunk allows.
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


## Chunk tag: C5-adapter

Also must read: C:/Users/kimsunzun/AppData/Local/Temp/claude/7522b230960dd03b/547fd7b4-0d6d-4d25-bf45-0803c429f2cc/scratchpad/parent-trd-3.md (parent TRD module boundaries + contracts §3.1 WIT, §3.2 runtime limits, §3.3 manifest), crates/engram-dashboard-agent-harness-api/wit/agent-harness.wit, ADR-0436, 0438, 0439, 0440, 0441, 0266. First run `node scripts/build-plugins.mjs` in your worktree (test plugins).

## Goal — chunk 5 (plan item D): `PluginHarness` implements the agent crate's `AgentHarness` from manifest defaults + guest overrides — built and tested, NOT yet wired into the daemon registry (the daemon keeps answering NotYetSupported for plugins; routing is chunk 6).
Main decided (design; follow unless the code proves it wrong — then stop and report):
D1. plugin-host gains a dependency on the agent crate (`AgentHarness`, `LaunchKit`/`LaunchPlan`, `CommandSpec`, `LaunchFs`, `CallCtx`, `HarnessCallError`). The agent crate still never depends on plugin-host. Update the crate map line in docs/reference/architecture.md and the CI lists that pin plugin-host's graph (plugin-host gate 2 list, release-graph lists — add the agent crate). Keep the shell free of plugin-host (shell gate 1).
D2. New plugin-host modules (names are a default): `agent_impl.rs` (the AgentHarness impl), `convert.rs` additions (LaunchKit/LaunchPlan → WIT launch-req; WIT results → agent types), `settings_view.rs`, `usage.rs`, `secret.rs`. Terminal mode only: trait methods that only chat mode uses answer a typed "not supported by this harness" error — never panic (chat stays native chat.legacy until S52.5; the per-id composite is chunk 6).
D3. materialize: run the guest materialize, then apply its fs-ops through `LaunchFs` (host-side confinement as today). terminal-launch: after the call, substitute the per-launch nonce placeholders (`{mcp_token:<nonce>}` etc. per the WIT) on the host side, resolve the program, call `platform::shell::launch_command` and build the spec with `CommandSpec::from_launch` (exists from chunk 2).
D4. Secret rule (security): before the first launch call, check every guest-bound string (args, env results, meta-json — everything the host sends INTO the guest) against the live bearer values and refuse if one appears; the token reaches the child only through host substitution after the call. Tests for each refusal path.
D5. settings_view adapter: the host reads the folder listings BEFORE the call and passes them as arguments (no file import inside settings calls); cap the whole serialized `folder-listing` record (entries, paths, texts, error strings) at 8 MiB per call with a partial notice in the answer; an end-to-end test runs a settings call with a full-size listing and asserts it finishes far under the 5 s cap.
D6. `SettingsView::backend()` returns `&str` (borrowed from self) instead of `&'static str`, so a plugin view can carry its runtime id. Update its implementors/callers (count them first).
D7. usage_probe adapter: a generic probe-spec runner in the agent crate (`usage/probe.rs`) over the existing `ProbeSpawner`: steps write-line / wait-for, env set/remove (prefix removal), scratch files; honour `ProbeEnv` deadline and kill rules (`finish_after_answer`); a deadline before the answer is answered by the host as timeout WITHOUT calling usage-parse; then call usage-parse with the probe output. Never hand a console-line spec to the probe (usage has its own command type).
D8. Mechanisms export from the agent crate: make `claude/session_file.rs` `ClaudeSessionIdSource` (pid-json) and `codex/thread_lock.rs` `plan_capture`/`lock_dir` (held-file-thread-id) available as named mechanisms parametrized by the manifest's `dir_env` / `dir_default` / `subdir` / `field` (no vendor literals at the plugin-host call site). The native claude/codex code calls the same functions with its own constants — no behaviour change; native tests stay green.
Done when (this chunk): plugin-host tests pass with the test plugins (add a minimal test plugin under tests/plugins if none overrides materialize / terminal-launch / settings / usage — built by build-plugins), including: secret-rule refusals, placeholder substitution, fs-ops through LaunchFs, the 8 MiB end-to-end settings call, probe-spec runner (scripted spawner), a not-overridden export falling back to manifest defaults; agent and daemon tests stay green; CI gate lists updated. Tests against the real built-in wasm come later (chunk 4a builds it) — mark them as that chunk's.
Size guard: the plan estimates 18–25 files. If it grows past ~30 files, stop and report a split proposal before going on.
Allowed files: crates/engram-dashboard-plugin-host/**, crates/engram-dashboard-agent/src/{usage/probe.rs, backend/claude/session_file.rs, backend/codex/thread_lock.rs, backend/settings_check.rs, backend/harness.rs, lib.rs, types.rs} and the SettingsView implementors/callers you counted, a new agent mechanisms module, docs/reference/architecture.md (crate map line), .github/workflows/ci.yml (only the plugin-host gate / release-graph list lines), Cargo.toml/Cargo.lock. Not allowed: daemon harnesses.rs routing (chunk 6), plugins/** (chunk 4a), agent tests/fixtures/harness-golden (chunk 3).
When done and green: ONE local commit on s523b-c5 (authorized; never push): `S52: feat(plugin-host): PluginHarness implements AgentHarness (S52.3b chunk 5) [review pending]` ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Report the SHA.
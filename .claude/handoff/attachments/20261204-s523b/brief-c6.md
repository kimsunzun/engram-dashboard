You are a subagent — this brief is the canonical instruction. You act as the CODER for chunk 6 (switch-over) of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (a git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD 70c8a896 at spawn, working tree clean apart from untracked handoff attachments). Do not cd to another checkout. Never use bare git stash. You are the only writer in this tree.

## Must read before coding
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/s523b-contract.md — contract extract for S52.3b (TRD §3.7, test plan, risks, survey plan). Design docs are claims — confirm against the code.
- I:/Engram/apps/engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/s523b-plan.md — row F (switch-over), §3 open design points 3, 6, 7, 11, 13, §4 risks (latency on the launch path / boot restore Busy, size).
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c5-handoff.md — chunk 5 module map (PluginHarness, secret rule, settings view, probe runner, mechanisms).
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md (design principles, language rules: comments/logs/docs in English).
- C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md and .claude/skill-bindings/code-conventions.md.
- docs/reference/architecture.md — the parts for the crates you touch; docs/reference/logging-conventions.md if you add logs.
## Reference only
- docs/process/S52-agent-harness-plugins/trd-harness-id.md (stage TRD, reviewed), ADR-0436, 0438, 0439, 0440, 0448, 0452, 0453, 0266, 0230, 0311; docs/tracking.md T-163 (lines ~720-740: all chunk leftovers), T-102.
- .claude/skill-bindings/qa.md — test commands and gates (daemon/plugin-host tests need `node scripts/build-plugins.mjs` first).

## Goal (chunk 6 = plan row F)
The registry serves the built-in plugin (plugins/builtin-agent-harnesses) for TERMINAL mode under ids `claude`/`codex`; CHAT mode goes to native `chat.legacy` (one id, one place per concern). Built-in manifest admitted first; modules load in parallel. A disabled built-in disables the whole id, chat included. `NotYetSupported` goes. `Backends::all()` = admitted ids in registry order. The usage service takes probes from the registry. Terminal mode must behave as before (existing tests + live lanes, AC11).
Chunk-5 hand-overs that belong here (from T-163 and the handoff):
1. set_live_bearers before load_modules and before boot restore (secret rule must know live bearers before any guest call).
2. Usage errors from the plugin probe → "no data" (same as native today).
3. Per-id chat composition: chat stays native chat.legacy; materialize in chat mode must route to native.
4. Profile ENGRAM_* re-adding (host owns ENGRAM_*; see c5-handoff).
5. continues_conversation derived from the resume decision, not `resume_session_id.is_some()` (manager.rs ~1818; T-163 chunk-5 final review (a)).
6. Settings view: under 8 MiB the host reads every listed file and one timed-out unrelated read marks the folder Unreadable — fix by a relevance filter or by skipping timed-out unrelated reads (T-163 (c)); pick the smaller change.
7. A built-in wasm fuel test over the large-listing / masking paths.
8. The shim wrapping becomes `cmd.exe /d /v:off /s /c "…"` at the switch-over (T-163 line ~730).
9. Release shipping (plan §3 point 6): scripts/build-release.ps1 must ship plugins/builtin-agent-harnesses (built wasm + plugin.toml) next to the exes, else claude/codex become Error rows in a release. Check how the daemon finds <install>/plugins/.
Main's defaults (user questions held for the final report — do not ask, do not change these):
- Token placeholder stays where chunk 5 put it (no change to how the bearer reaches the CLI).
- No new UI: a disabled built-in has no new notification/restart action in this chunk (TRD "No new UI").
- Internal design point 7 (where per-id routing lives: a composite AgentHarness in the daemon or in plugin-host; how the non-WIT trait methods open_spawn/transport_shape/capabilities/input_encoder/turn_classifier/session_id_source are answered from the manifest + named mechanisms): you propose in step 1; keep agent crate free of Tauri/transport knowledge (ADR-0003/0004) and keep vendor knowledge out of manager/transport.
Out of chunk 6 (chunk 6b, later): the S52.3a review hand-overs — early_activation_verdict busy/late, LaunchKitSource::check threading the activation CallCtx, second settings-view acquisition keeping fail-closed Unavailable, no Loading wait under the library read lock (for_word) — UNLESS one of them is needed for the switch-over to work; then say so in step 1.
Out of S52.3b chunk 6 entirely: deleting native terminal policy (chunk 7), store-limit re-measure (chunk 7), UI rows (chunk 8), ADR-0453 trust store / T-165.

## Work in two steps
STEP 1 — survey, then STOP and return (no edits): (a) the real use sites you will change (file list with symbols; count), (b) your proposal for design point 7, (c) whether the total fits ≤ ~30 files; if not, a split 6 / 6b along file overlap (sequential, each ending green), (d) any place where the TRD/plan and the code disagree or the design looks fundamentally wrong, (e) which existing tests and goldens prove "terminal behaves as before" and which new tests you will add. Main answers by message; then STEP 2.
STEP 2 — implement the agreed part. Order the edits so the build stands wherever you stop. Run: node scripts/build-plugins.mjs; cargo test for every crate you touched (per qa.md module lines; -- --test-threads=4 where the binding says); guest crate tests if touched (cd plugins/builtin-agent-harnesses && cargo test --locked --target-dir ../../target/wasm); node scripts/harness-word-gate.mjs; cargo fmt --check; and the ci.yml platform/plugin-host gate lists if you add OS cfg or crate edges.

## Shared-tree rules
- Before implementing, count the real use sites; if the count differs from the plan or the design is fundamentally wrong, STOP and report.
- A promise other code relies on goes in a comment right above the code that could break it (rule + the opposite place: file/symbol/ADR, 1–2 lines). If your change makes a crate lib.rs header, a promise comment or docs/reference/architecture.md wrong, fix it in the same change. Update scripts/harness-word-gate.txt entries only as the gate requires, with reasons per TRD §3 rules.
- Forbidden: spawning subagents, git commit/push/stash/reset/checkout, task-list changes, editing ADRs or docs/tracking.md decision records.
- Prefix temp files with C6- and remove them before you finish.

## Return (in English)
Step 1: items (a)-(e).
Step 2: 1. change summary + file list (new/modified); 2. test results: commands with output tail, tests run, test-name diff vs before (lost 0 / added N) per touched crate; 3. self-check: surfaces re-read and what you found, doubts as they are; 4. differences from the TRD/plan (names, values, places) or "none"; 5. most expensive step (one line).
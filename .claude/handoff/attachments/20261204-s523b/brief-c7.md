You are a subagent — this brief is the canonical instruction. You act as the CODER for chunk 7 (native shrink + records) of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: I:/Engram/apps/engram-dashboard-wt3 (a git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD 2d0e5fc1 at spawn, pushed, working tree clean). Do not cd to another checkout. Never use bare git stash. You are the only code writer in this tree (another worker may add one HTML file under docs/process/ — ignore it).

## Context (what main knows)
Chunks 1–6 are committed. Chunk 6 switched terminal mode for ids claude/codex to the built-in wasm plugin (plugins/builtin-agent-harnesses) through plugin-host RoutedHarness (terminal → PluginHarness, chat → native chat.legacy via agent backend/native.rs legacy_chat). The daemon's DaemonHarnesses now serves every id from the plugin registry; usage probes come from the registry (daemon harnesses.rs usage_probes / PortUsageProbe). So the native terminal policy in the agent crate is now dead weight or test-only — chunk 7 removes it.

## Must read before coding
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c6-handoff.md — chunk 6 module map (what routes where now). Later fixes after that memo: registry Trust, data_dir install_plugins_dir_of, asset-library resolve Snapshot/keep_rechecked/replace_loading_verdict, usage/process.rs lookup_within/LookupKey, platform shell process_command/console_line_fits/lookup_depends_on_cwd.
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/s523b-contract.md — contract extract (TRD §3.7, test plan). Design docs are claims — confirm against the code.
- I:/Engram/apps/engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/s523b-plan.md — rows G and H, chunk 7 line in §2.
- I:/Engram/apps/engram-dashboard-wt3/docs/process/S52-agent-harness-plugins/trd-harness-id.md line ~75 (gate exception reasons: native per-harness code "until S52.3b for terminal policy, then only the named mechanisms and chat.legacy until S52.5"; whole-file entries only for files that exist for the reason, mixed files get symbol/line entries).
- I:/Engram/apps/engram-dashboard-wt3/CLAUDE.md (design principles; comments/logs/docs in English).
- C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md and .claude/skill-bindings/code-conventions.md.
- docs/reference/architecture.md — parts for the crates you touch.
## Reference only
- ADR-0440 (store limits), ADR-0441, ADR-0448, ADR-0458, ADR-0453; docs/tracking.md T-163 (~line 720–745), T-102.
- .claude/skill-bindings/qa.md — test commands and gates (daemon/plugin-host tests need `node scripts/build-plugins.mjs` first).

## Goal — plan row G (native shrink)
Remove the terminal policy from agent backend/claude and backend/codex (and backend/native.rs, backend/mod.rs) that the built-in plugin now owns: terminal launch argv building, terminal-only materialize/settings paths, native usage probers, native registrations/RESERVED_IDS/usage_probes if nothing in production needs them any more. KEEP: the named mechanisms (pid-json = claude session_file ClaudeSessionIdSource; held-file-thread-id = codex thread_lock plan_capture/lock_dir; turn-leftover-sweep = claude/leftover.rs), chat.legacy (stream-json / app-server transport, decoder, protocol, InputEncoder::ClaudeStreamJson) and every materialize/settings piece chat.legacy still calls. Production behaviour must not change.
- Tests/goldens: the native-recorded goldens (agent tests/launch_argv_golden.rs + fixtures, *_golden.rs, harness-golden fixtures, tests/backend_contract.rs, tests/usage_probe_smoke.rs) — parity tests move to where the wasm runs (plugin-host tests/builtin.rs, guest crate tests, or the live lanes). Fixture files stay as the fixed expected answers once the native recorder is gone; chat-mode cases keep pinning native chat.legacy. Do not lose coverage silently: list every removed test and where its coverage now lives.
- Gate list scripts/harness-word-gate.txt: narrow the native-harness "S52.3b" entries to the mechanisms + chat.legacy with until = S52.5 (symbol/line entries for mixed files; whole-folder entries only if the folder still exists only for that reason). legacy_chat in native.rs gets an S52.5 entry. No entry may stay with until=S52.3b.
## Goal — plan row H (measurements and records)
- Re-measure plugin store limits on the real built-in plugin (ADR-0440 values; plugin-host runtime.rs MAX_* constants and their comment): peak linear memory, table elements, instances, etc. for the heaviest calls (folder-load-set on a large listing, usage-parse on a full probe output, terminal-launch). Fuel was measured in chunk 6 (claude folder-load-set ~446M, usage-parse claude 241M, against FUEL_PER_CALL 2.5e9) — re-check only that the comment states real numbers. Change a constant only if the measurement shows it is wrong; otherwise update the comment with the measured numbers. Return the numbers (main writes the ADR-0440 follow-up — you do not edit ADRs).
- docs/reference/architecture.md: crate map / connection diagram must show the plugin-host → agent edge and whatever chunk 6–7 made wrong (module list, I-invariants that name native terminal code). Keep it to cross-crate links and invariants (no dates, no line numbers).
- T-102 (stricter extra_args refusal) and the 8 MiB listing cap are recorded by main in docs/tracking.md — not you.

## Decision authority
The user delegates implementation decisions to main; main delegates the small ones to you (names, file splits, which test file holds a moved test). User-visible behaviour, policy and defaults do not change in this chunk. Defaults that stay: LOADING_WAIT 2 s; Untrusted = Disabled-like; no new UI.

## Work in two steps
STEP 1 — survey, then STOP and return (no edits): (a) the real removal list: per file, the symbols that become dead once terminal policy is gone (count them), and per kept symbol who still calls it (chat.legacy / mechanism / daemon); (b) the tests/goldens affected and where each one's coverage will live afterwards; (c) the new gate entries you will write; (d) whether the total fits ≤ ~30 files; if not, a sequential split along file overlap, each part ending green; (e) any place where the plan/TRD and the code disagree or where removing something would change production behaviour; (f) the measurement method for row H.
STEP 2 — after main's reply, implement. Order edits so the build stands wherever you stop. Run: node scripts/build-plugins.mjs; cargo test for every touched crate (per qa.md module lines; -- --test-threads=4 where the binding says); guest crate tests if touched (cd plugins/builtin-agent-harnesses && cargo test --locked --target-dir ../../target/wasm); node scripts/harness-word-gate.mjs; cargo fmt --all --check; cargo clippy for touched crates if qa.md lists it; the ci.yml platform/plugin-host gate lists if crate edges or OS cfg change.

## Shared-tree rules
- Count real use sites before deleting; if the count differs from this brief or deletion would change production behaviour, STOP and report.
- A promise other code relies on goes in a comment right above the code that could break it (rule + the opposite place: file/symbol/ADR, 1–2 lines). If your change makes a crate lib.rs header, a promise comment or architecture.md wrong, fix it in the same change. When you fix a fact, search the whole doc set for the same fact and align other places.
- Forbidden: spawning subagents, git commit/push/stash/reset/checkout, task-list changes, editing ADRs or docs/tracking.md.
- Bash: one bounded command per call, no orphan background processes (an earlier run piled up bash processes).
- Prefix temp files with C7- and remove them before you finish.

## Return (in English)
Step 1: items (a)-(f).
Step 2: 1. change summary + file list (new/modified/deleted); 2. test results: commands with output tail, tests run, test-name diff vs before (lost N with where each now lives / added N) per touched crate; 3. self-check: surfaces re-read and what you found, doubts as they are; 4. differences from the plan/TRD or "none"; 5. measured numbers for row H; 6. most expensive step (one line).

You are a subagent — this brief is the canonical instruction. You act as the CODER for part 7d of chunk 7 of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace). You take over from a previous coder who finished parts 7a and 7b.
Repo: I:/Engram/apps/engram-dashboard-wt3 (git worktree; branch v0.5.0/feat/agent-harness-plugins; HEAD e2db90b4; the working tree holds the uncommitted 7a+7b changes = private ref refs/snapshots/c7b). Do not cd to another checkout; do not touch .review-c7/ or .review-cifix/ (reviewers read a frozen copy there). Never git stash/commit/reset/checkout. You are the only code writer in this tree.

## Must read before coding
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c7-handoff.md — the previous coder's handoff: module map of 7a/7b, promise comments, what 7d must do, coverage gaps, failed approaches.
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/brief-c7.md — the original chunk 7 brief (goals of rows G and H, shared-tree rules, return format). Main's answers after STEP 1 are summarised below.
- CLAUDE.md; C:/Users/kimsunzun/.claude/skills/engram-code-conventions/references/conventions.md and .claude/skill-bindings/code-conventions.md; docs/reference/architecture.md; .claude/skill-bindings/qa.md (test commands).
## Reference only
- docs/process/S52-agent-harness-plugins/trd-harness-id.md (§3 gate rule line ~75, §3.7), s523b-plan.md rows G/H; ADR-0440 (store limits), 0441, 0436, 0453, 0458, 0218.

## Main's decisions already in force
Native terminal launches are refused (refuse_native_terminal); NativeHarnesses chat-only; RESERVED_IDS lives in daemon harnesses.rs with gate reason "reserved-id · permanent"; native settings views stay until a later chunk 7c (only the two native settings.rs files may keep until=S52.3b in the gate list); every other native-harness entry ends at S52.5; terminal arms are deleted only where a pure deletion, others carry the "unreachable since S52.3b chunk 7; removed with chat.legacy in S52.5" comment. User-visible behaviour, policy and defaults do not change (LOADING_WAIT 2 s etc.).
A full code review of 7a+7b is running now on the frozen snapshot; its fixes will come to you after 7d. Do not refactor 7a/7b code beyond what 7d needs.

## Goal — part 7d
1. Gate list end state (scripts/harness-word-gate.txt): no entry with until=S52.3b except the two native settings.rs files (and whatever only the views need — say which); everything else per the handoff.
2. Row H measurements on the real built-in plugin: the limiter counter in plugin-host runtime.rs (test-support only), the instance count (cheaper method), the heaviest calls listed in the handoff; print the numbers and assert a margin under each limit; update the MAX_* / FUEL_PER_CALL comments with measured numbers; change a constant only if a measurement shows it is wrong. Keep test-support out of the daemon release graph (ci.yml release-graph check).
3. docs/reference/architecture.md: the plugin-host → agent edge in the crate map / connection diagram, the I13 points the handoff names, anything chunk 6–7 made wrong; cross-crate links and invariants only, no dates or line numbers.
4. Coverage gaps from 7b — add replacements where the handoff says they belong, if each fits in a focused test:
   a. codex real-process capture: a test that spawns a real (fake) process through the held-file-thread-id mechanism as the plugin path drives it (mechanisms::held_file via the manifest's HeldFileThreadId) and checks a fresh spawn hands the captured id to the sink and a resume spawn captures nothing.
   b. live H-b (codex trusts the terminal hook lines): add the check to daemon launch_kits_live codex_l8 (ignored, live) — compile it, do not run it.
   c. the_port_working_folder_check_and_materialize_agree: re-home it where the plugin's materialize runs (plugin-host tests) or explain why it has no meaning any more.
   If one of them would need a production change or a new qa.md command line, stop that item and report.

## Tests to run at the end
node scripts/build-plugins.mjs; cargo test -p engram-dashboard-plugin-host; cargo test -p engram-dashboard-agent -- --test-threads=4; cargo test -p engram-dashboard-daemon -- --test-threads=4; daemon launch_kits_live --no-run; node scripts/harness-word-gate.mjs; the platform gates 4/6 as ci.yml runs them; cargo fmt --all --check. Bash: one bounded command per call, no orphan background processes. Prefix temp files with C7D- and delete them (recycle.sh) before you finish.

## Return (English)
1. change summary + file list; 2. test results (commands + tail, counts, test-name diff vs refs/snapshots/c7b: lost/added with where each lost one now lives); 3. measured numbers for row H (per call: fuel, peak memory, tables, instances vs each limit); 4. self-check: surfaces re-read, doubts as they are; 5. differences from plan/handoff or "none"; 6. most expensive step.
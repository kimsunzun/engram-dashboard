You are a subagent — this brief is the canonical instruction. You act as the CODER for one chunk of stage S52.3b of the Engram Dashboard (Tauri v2 + React + Rust workspace).
Repo: YOUR OWN worktree I:/Engram/apps/wt3-c5 (branch s523b-c5, created by main at bf79dac4 from v0.5.0/feat/agent-harness-plugins). Start EVERY shell command with `cd I:/Engram/apps/wt3-c5 &&` — your shell starts in another checkout. Never touch I:/Engram/apps/engram-dashboard-wt3 (other coders work there). Never use bare git stash.

## Must read before coding
- I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/s523b-contract.md — the contract extract for S52.3b (TRD sections + survey plan). Design docs are claims — confirm against the code.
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

## Context — you take over chunk 5 from a previous coder
Read first: I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/brief-c5.md (original brief: goal, design D1–D8, allowed files), the previous coder's memo I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/c5-handoff.md, I:/Engram/apps/engram-dashboard-wt3/.claude/handoff/attachments/20261204-s523b/parent-trd-3.md, the WIT. Work = commit 5f0b566a on branch s523b-c5 in YOUR worktree I:/Engram/apps/wt3-c5 (start every shell command with `cd I:/Engram/apps/wt3-c5 &&`). When green make ONE local commit (authorized; never push) `S52: fix(plugin-host): chunk 5 review fixes (S52.3b chunk 5) [review pending]` with the Co-Authored-By trailer; report the SHA.

## FIX round 1 — deep review (Claude lead + risk lens + Codex). Reject a finding with evidence if it is wrong. Order the edits so the build stands wherever you stop.
### must
M1 (lead + risk, security). A live token can reach a refusal text: build_spec substitutes the token into args (agent_impl.rs ~425-431) BEFORE launch_command (~437); for a .cmd/.bat shim, platform console_line_refusal quotes the whole argument → HarnessCallError::Refused → PtyError::SpawnFailed text (logged, shown in the UI). Run launch_command on the args while they still hold placeholders, then substitute; and as defence in depth replace any live token in error texts. Test with a shim program and a token-bearing arg that triggers the refusal.
M2 (risk, security). The usage probe passes the daemon's ENGRAM_* env to the probe child (whose stdout then enters the guest). In convert::probe_script always add "ENGRAM_" to the removal prefixes, refuse or drop ENGRAM_* names in env_set (and never let env_keep re-admit them once that field lands). Test.
M3 (Codex + lead, security). The raw guest-call methods in harness.rs (`guest_call!`, e.g. usage_from_meta) are pub and bypass the bearer check. Make them pub(crate) (or test-support only) so every outside call goes through the checked AgentHarness path; resolve the name clash with the trait methods.
M4 (Codex + risk, security). Host import gaps: (a) env imports admit values while no bearer source is set — withhold/refuse them until set (guest code runs at load: overrides()); (b) read-file / list-dir results go into the guest unchecked — check them against live bearers like every guest-bound string; (c) the guest log import is queued without a check — check it. Tests.
M5 (lead). settings_view reads every listed file on every call: room = CAP - used + partial_text is always > fixed, so the "not read" branch never runs (unit tests pin reads == texts.len()). Stop reading once the budget is spent (check the size first / read with a cap equal to the remaining room); fix the doc and the tests.
M6 (Codex). The 8 MiB accounting undercounts the canonical-ABI size (file-text element fixed bytes 20 vs 16 charged; the top-level record starts at 0). Compute the real lowered size (or a safe upper bound) and test against an actual serialized record, not a re-derivation of the same formula.
M7 (Codex). The host must itself guarantee the partial-listing notice: when it cut texts or entries, the answer carries the notice whatever the guest returns (today it depends on the guest turning text errors into unsure rows). Test with a guest that ignores those errors.
M8 (lead + Codex). native skill roots: settings_view sends profile_env: Vec::new(); the WIT promises the profile env minus ENGRAM_* and codex reads CODEX_HOME from it. Give NativePlaces the profile env as a list (its production caller asset-library launch.rs ~1418 has profile.env) and pass it. Keep native behaviour identical.
M9 (Codex). An answered probe can lose its result: usage-parse gets the already-expired process deadline. Give usage-parse its own bounded budget (e.g. the normal per-call cap) after an answered run. Test.
M10 (Codex). ProbeOutput.stderr_lines reports the retained tail length; count the total lines written.
M11 (Codex). On Unix, case-insensitive dedupe of removals drops a differently cased second inherited name; remove every inherited spelling that matches (names compare ASCII case-insensitively per the WIT, but each actual inherited key must be removed). Fix the unit test that asserts the dedupe.
### Main decision (contract) — do it
D9. The trait does not give materialize the launch context (agent id, epoch, session, profile env, mail) nor build_spec the kit. Main decided NOT to widen the trait now (the built-in policies do not need it); instead amend the WIT docs to what the host provides: at materialize the launch-req carries the kit, command and cwd and the other fields are empty/none; placeholders exist only in terminal-launch/chat-launch outputs, and write-file contents are never substituted. Edit the WIT doc lines (mail-attachment ~119-120, launch-req doc) accordingly. NOTE: the shared tree (chunk 4a) also edits the WIT; edit only those doc lines so main can merge.
### 권장 (fix these too)
R1. bound! macro (secret.rs ~113-122): destructure every field without `..` so a new WIT string field fails to compile instead of skipping the check.
R2. word() interner (convert.rs ~320-338): a per-plugin budget instead of one global cap of 1024.
R3. open_spawn resumes_by_argv: treat a nil resume id as no resume, like native resume_argument (ADR-0218).
R4. materialize: check every op path and link target before writing anything (no partial writes on a later refusal); test the "link s → kit skill folder, then write s/x" sequence and a valid-then-invalid sequence.
R5. Probe stdout: cap the total kept bytes (well under the guest memory limit) before copying into the guest.
R6. Guest-returned env: strip ENGRAM_* names the guest set before the host adds its own control env (the WIT says the guest never sets them).
### batched (in your files)
- thread_lock.rs ~241 (lock_dir_under now test-only) and ~266 (codex_home gone); convert.rs ~816 and tests/adapter.rs header chunk references; settings_view.rs ~128-131 wrong reason for a left-out non-Unicode path; usage.rs ~48 to_string_lossy (refuse instead); place_script_file device-name / ":" rule like inside_launch_folder; secret.rs header wording (it refuses mode-only settings calls too while unset); doc that pid-json parse no longer fails on wrong-typed version/updatedAt.

### Not in this round (chunk 6 / user)
- set_live_bearers wiring (before load_modules and boot restore), usage error mapping to "no data", per-id chat composition, profile ENGRAM_* re-adding, env-keep field merge from the shared tree.
- User policy (main asks): guest-named programs can run anything as the user (trust model); token placeholder allowed in args (visible on the command line); credentials in profile env reach the guest.

Size guard: this round touches plugin-host + agent probe + asset-library NativePlaces; if it grows past ~30 files, stop and report. Run plugin-host (after build-plugins), agent (--test-threads=4), asset-library, daemon tests; harness-word gate. Return per finding fixed/rejected, files, tests (name diff), commit SHA.

NOTE: a previous coder for this round stopped before changing anything (PC reboot); wt3-c5 is clean at 5f0b566a. Its planned approach (use or improve): M3 rename unchecked guest calls to guest_* and make them crate-only (a test-support public resume_failure_kind for tests/registry.rs); M4 pass the bearer slot into PluginImports::new and hold env/file/log imports until set; M1 run launch_command while args hold placeholders, then substitute, and strip tokens from error texts; M8 add profile_env list to NativePlaces (3 construction sites: asset-library launch.rs, a codex settings test, tests/settings_golden.rs).
# S52 agent-harness plugins — S52.2 landed (CI green); S52.3 stage TRD reviewed + ADR-0441; S52.3a Rust coder died at its context limit, partial work parked on a WIP branch

## Read first
- The user is away (외출, said at ~10:27). Rule for this run: 「쭉쭉 진행해」 — keep going without asking; questions go to the end report with defaults applied.
- Explain to the user with a scene first (who does what → what happens), one name per thing, C++/UE analogies when useful; first line = the answer. They were confused three times this session by bare terms (「비활성 횟수」, 「링크」) — recorded in global-feedback.
- S52.3a is too big for one coder: the Rust coder edited 104 files and died with "Prompt is too long". Split by ~30 files per coder, sequential, each chunk building.
- Review rule that saved rounds again: when one class keeps producing new cases (grep-gate exception list, time budgets), close it structurally or move it to the stage that can test it.

## One-line state · next first action
- State: S52.1, S52.2 implemented, reviewed, QA PASS, pushed; GitHub CI green on a80e7409 (S52.2 fix). S52.3 stage TRD `trd-harness-id.md` v4 reviewed (deep, PASS), ADR-0441 written; S52.3a coding started and parked.
- Next first action: decide how to resume S52.3a — (a) a fresh coder takes over the parked branch `wip/s523a-rust-partial` (bbd24674, 104 files, ~13 failing tests: catalog/version goldens, ts_export, connection_core/control tests, control_agent listing, protocol version test; the dead coder was on "the shell edits: relay HarnessesChanged and the spawn changes"), reviewing the diff first; or (b) restart S52.3a from 49678249 in ~30-file sequential chunks (rename+port → ids/doors → profile/wire → bus → asset library → shell → frontend). Main leaning (unverified estimate): (a) with a narrow brief "finish + make tests green", then deep review of the whole diff. Then the frontend coder (src/, harness-display, menu, grep gate file + CI step), deep review, QA (full regression, claude+codex lanes both modes, creation doors real run, GUI dark), commit.

## Repo state (measured at save, 20261203-210055)
- Branch `v0.5.0/feat/agent-harness-plugins`, HEAD 49678249, 0 ahead / 0 behind origin before this handoff commit, working tree clean.
- Local only (not pushed): `wip/s523a-rust-partial` = 49678249 + one WIP commit bbd24674 (not reviewed, tests failing — do not merge as is).
- I:/Engram master: c81b262 two global-feedback rows (not pushed).

## Verification state
- S52.2: QA PASS twice (cargo test --workspace 7232, gates 37/37, frontend 3043, claude+codex lanes, mutation 4/4 caught, real daemon AC7 with isolated data folder, Linux type-check of platform). GitHub CI green on a80e7409. Re-run: `gh run list -b v0.5.0/feat/agent-harness-plugins -L 3`.
- WIP branch: compiles; failing tests at the coder's last run (log was in the scratchpad, gone with the session): agent command_declarations (4: declared names, catalog generation 9, create verb fields, read verb list), ts_export (1), daemon --lib (6: both_ws_activation_sites…, create_profile_without_a_backend…, list_commands_merges…, a_table_without_usage_limits…, the_daemon_table_holds_every_cli_agent_verb, a_waiting_bus_request…), control_agent the_listing_carries_both_sources…, protocol library_changed…version_is_9. Not verified: nothing of S52.3a is reviewed or QA'd.

## Failed approaches (do not repeat)
- One coder for all of S52.3a's Rust side → context limit at 104 files.
- Giving reviewers a survey file written from an un-awaited Agent result (the file held launch receipts only) — await the result before writing it.
- A QA test whose premise depends on disk speed (S52.2 list-dir-loop counting) passed locally and failed on CI — test pure decision functions with fixed numbers instead.

## Resume command
`git log --oneline -3 && git log --oneline -2 wip/s523a-rust-partial && git diff --stat 49678249 wip/s523a-rust-partial | tail -1`

## Decisions
User decided:
- 재시작 전까지 끄기 · 상황: plugin traps 3 a minute → disabled until daemon restart · 선택지 A 재시작까지 끔 ★ / B reload 명령 / C backoff · 고른 것 「재시작 전까지 끄는건 맞는데」 · 같음
- 호출자 deadline 끊김을 비활성 횟수에 셀지 · 상황: ADR-0439 decision 6 does not count them · 선택지 안 센다 ★ / 센다 · 고른 것 「A는 맞고」 · 같음 · 근거: VS Code counts only real crashes (survey) · 조건: 「꺼지는 순간 하네스 처리 자체가 복잡해 보여서」 → disabled harness treated like uninstalled + one notification (S52.3 TRD §3.5)
- 링크를 통한 SMB 접촉 잔여 · 상황: a user-made symlink/junction to a share is refused only after open · 선택지 그대로 ★ / 완전 차단 · 고른 것 「그대로 두면 될것같은데」 · 같음 · 근거: survey (cap-std refuses before open; Deno does not check targets; forced-NTLM cases are remote-attacker files) — tracking T-134
- qa-verify wasm 단계 · 상황: CI-only step missing in the local QA list · 선택지 추가 / 생략 ★ · 고른 것 「CI에서 잡힌다는거지 어차피? 그런건 할필요없지 시간아깝게」 + 「wasm은 보고하지 않는다고」 · 같음 → note in qa-verify (e0f1f160)
- S52.3 시작 · 고른 것 「시작은 하고」 · 추천과 —
Claude decided (recorded): ADR-0439 (plugin-host crate; per-plugin thread; no blocking WASI; busy answers), ADR-0440 (local disks only; store-total memory; icons after modules; cmd.exe /d /v:off /s /c), ADR-0441 (injected HarnessLookup, owned handles, case-folded ids, reserved ids claude/codex/shell, door refusals with today's wording, CallCtx/Result trait shape, llm_create from the admitted entry, grep gate with a checked-in exception file); S52.3 split into S52.3a/S52.3b; bus flag names kept in S52.3a.
Open (ask the user; defaults applied):
- `agent.spawn --cwd` without `--backend` keeps creating claude (default) vs requiring it — note the user's 2026-09-07/08 rules against silent defaults.
- Rename `--backend`/`--output_format` → `--harness`/`--mode` (default: keep).
- Whether a plugin's `llm_create = false` also blocks human creation doors — before S52.3b makes plugin harnesses selectable.
- Unfixed S52.2 recommendations: epoch ticker wakes 100×/s while idle; modules load one by one (~3 s per trapping plugin); queued calls run to the end at shutdown; the sleep test covers clock waits only. Proposal given to the user: a and c in S52.3b (already listed in the TRD §3.7), b later, d skip — no answer yet.
- Still open from before: Claude chat `settingSources`; terms gate before shipping (who confirms); T-159 numbering.

## References
- `docs/process/S52-agent-harness-plugins/trd-harness-id.md` (S52.3 stage TRD v4), `trd.md` (parent v9), ADR-0439/0440/0441, `docs/tracking.md` T-134.
- Code entry points for S52.3a: `crates/engram-dashboard-agent/src/backend/mod.rs` (`AgentBackend`, `backend_for`), `commands.rs` (`AgentBackend` enum, `LLM_BACKEND_POLICY`, `backend_command`, `verb_spawn`), `launch.rs` (`backend_word`), `profile.rs` (`AgentCommand`), protocol `domain.rs` (`AgentBackendKind`, `AgentSpawnCommand`), daemon `connection_core.rs` (`spawn_command_for`, `SpawnByCwd`/`SpawnProfile` arms), asset-library `backends.rs`, src-tauri `layout/apply.rs` `parse_backend`; on the WIP branch new `agent/src/harness_lookup.rs`, `backend/harness.rs`, `backend/native.rs`.

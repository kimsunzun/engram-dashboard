# S55 tray follow-ups — merged to master (Quit defaults to Cancel); next: fix T-188 load flakes at home

## First, know this
- S55 is integrated: master `712aae03` (pushed) carries U1–U4, ADR-0460, ADR-0470 (Quit confirmation defaults to Cancel) and the pid-suffixed agent test folders. Earlier merge `35bc0fef` carried U1–U4.
- The user left work (자리 비움) and said to fix the load flakes at home: 「일단 나 퇴근하니깐 진행 계속하고 집가면 고치자」. Next session = likely another PC; the flakes are environment-load related, so they may not reproduce there.
- Manual tray checks (Quit dialog incl. Cancel default, tray menu label, Close windows, greyed item) are rows in `docs/unverified-tests.md` — run only when the user asks.
- Other sessions run heavy `cargo test --workspace` on this PC (wt3, main checkout); a leftover QA baseline worktree at `C:/Users/kimsunzun/AppData/Local/Temp/engram-qa-20261207-192134/base` (f2fedb83 = wt3's HEAD) is NOT ours — do not remove it.

## One-line state · next first action
- State: nothing in progress. Branch `v0.5.0/feat/tray-followups` = `dd35046f`, merged into master `712aae03`.
- Next first action (proposal): fix T-188 (docs/tracking.md) on a new `v0.5.0/chore/misc`-style branch from master per CLAUDE.md: (1) vitest `src/util/checkHangul.test.ts` "checks only the tracked files … (git ls-files)" and `src/components/layout/tabStrip/layout.test.ts` "invariant — width = …" time out at 5000 ms under load (layout takes ~4.5 s even unloaded) — per-test timeout or a cheaper test; (2) `engram-dashboard-agent --test activation` `d1_a_fresh_claude_persists_its_minted_id_only_after_the_first_submission` failed once in the workspace run (panic `tests/activation.rs:1110` "resuming an id without a conversation was reported as success: Ok(AgentInfo { … status: Running … })") — cause NOT diagnosed (미검 추정: timing under load; temp paths already use a Uuid).

## Repo state (measured 20261207-200527, before this handoff commit)
- Worktree I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/feat/tray-followups`, HEAD `dd35046f`, 0 ahead / 0 behind its upstream; master = origin/master = `712aae03` (merge of dd35046f).
- Working tree clean (tracked). Untracked on purpose: `.claude/handoff/attachments/**`, repo-root `bindings/` (pre-existing).
- `src-tauri/bindings/*.ts` may show LF-only rewrites after test runs — `git checkout -- src-tauri/bindings`.

## Verification state
- Ran:
  - CI (GitHub, push) green on `e213386f` (backend, gates, frontend); `dd35046f` adds docs/tracking.md only (path-filtered, no run) — merged under the handbook's docs-only exception.
  - ADR-0470 change (dialog.rs `nDefaultButton = IDCANCEL`): light code review (1 reviewer) FIX for doc-only points → fixed by main (ADR cites T-168 for H11, both fallback triggers named, comment rewrapped). Local: fmt, build, platform dialog test.
  - Pid-suffix test helpers (persistence/mod.rs `temp_dir`, backend/claude/session_file.rs `temp_dir`): light review PASS (+ its 권장 applied = the session_file fix). Local: persistence:: 23 passed, session_file 5 passed.
  - /engram-qa full regression on `e213386f`: FAIL — only the three T-188 tests (unlabelled; pass at baseline 95d5a00a; other worktrees were loading the PC). Everything else: workspace build, per-crate lines all green (agent 1995, lib_unit 1743, …), gates 34/34, tsc, vitest 3046/3048, ts-rs sync.
- Unverified: the Cancel default itself (no test can see it — tray click; checklist row); claude lane not run (session_file.rs is on the lane path; test-only change; QA held it because unlabelled failures remained).
- Labels: everything committed and merged. 게이트: QA FAIL (T-188, judged environment load, not the change) — merged on the user's go with CI green.
- Re-run: `npx vitest run src/util/checkHangul.test.ts` · `npx vitest run src/components/layout/tabStrip/layout.test.ts` · `cargo test -p engram-dashboard-agent --test activation -- --test-threads=4 --exact d1_a_fresh_claude_persists_its_minted_id_only_after_the_first_submission`.

## Failed approaches (do-not)
- Do not rerun-to-pass the T-188 tests (ADR-0038); diagnose or fix.
- Do not chase load flakes with a full local regression while other sessions run `cargo test --workspace` — one run took ~35 min and a new timeout appeared each time; the user paused once because the PC lagged (「일시 중지해봐 뭔가 끊기네」).
- `$` with `%(refname)` or PowerShell `$_` breaks in the REPL shell (bash eats them) — pass format strings as ${} values, use the PowerShell tool for `$_`.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -8 master` and read `docs/tracking.md` T-188.

## Decisions
User decided (this session):
- (묻지 않음) manual tray checks → user checklist · 상황: U3/U4 tray clicks unmeasured, user busy · 선택지 없음 · 고른 것 「어쨋든 내가 테스트할때까지 여기 대기시켰는데 바빠서 테스트를 못해서 항목을 만들었어. 넌 하던작업 쭉 이어서 하면됨.」 · 추천과 — · 근거: 「바빠서 테스트를 못해서」
- checklist branch reaching master · 상황: docs/unverified-tests.md only on another session's branch · 선택지 merge it myself ★ / wait for that session · 고른 것 「마스터에 올릴때까지 기다리던가해 그럼. ci 끝나면 마스터에 올리는걸로 알고있는데.」 · 추천과 갈림
- (묻지 않음) research the Quit default button · 상황: coder set Quit as default, not in TRD/ADR · 선택지 없음 · 고른 것 「이건 리서치 해보면 될것같은데.」 · 추천과 —
- H11 Quit dialog default · 상황: Enter stopped daemon and agents, no undo · 선택지 Cancel ★ / Quit · 고른 것 「ㅇㅇ 그럼 리서치대로 하고 쭉쭉 진행하고 커밋푸쉬까지해. 테스트는 목록화되면 내가 시간날때 할게.」 · 추천과 같음 · 근거(Claude): MS Windows UX guide (no destructive default without undo), GNOME HIG, qBittorrent setDefaultButton(noBtn)
- (묻지 않음) pause the QA run · 상황: PC lagging during full regression · 선택지 없음 · 고른 것 「일시 중지해봐 뭔가 끊기네」 · 추천과 — · 근거: 「뭔가 끊기네」
- T-188 flakes · 상황: QA FAIL on 3 unrelated tests under load, CI green · 선택지 merge now + track ★ / fix first · 고른 것 「일단 나 퇴근하니깐 진행 계속하고 집가면 고치자」 · 추천과 같음 · 근거: 「나 퇴근하니깐」
Claude decided:
- U3/U4 commit titles rewritten locally before the first push (dropped "QA PARTIAL, gate not passed"; bodies say the tray checks were deferred to the checklist) — cherry-pick chain, tree identical.
- ADR-0470 as a partial supersede of ADR-0456 decision 2; the plugin fallback box keeps its own default (not the normal path; plugin option not checked — weak).
- Fixed the persistence-test temp-folder collision now (T-169 direction 「뭔가 가금 실패하는 테스트는 지금 수정하고 넘어가.」) plus the same pattern in session_file.rs (review 권장); light review for both (small, test-only / one constant).
- Accepted holds: the Cancel default has no automated guard (anchor comment + checklist row); per-pid temp folders from failed test runs accumulate (small, failure-only).
Undecided: holds H1–H6, H8–H10 (T-168, defaults applied) · T-168 unfixed recommendations · T-188 · QA executor suggestion: add `--no-fail-fast` to the qa binding's local workspace command (binding change needs the user).

## In progress
- Nothing running from this session. The skill-factory session may still hold the unit-test timing-rule request from S55 (진행 중 — 이 문서보다 나중 산출물이 있다).

## Reference paths
- docs/tracking.md T-188, T-168 · docs/decisions/0470-the-quit-confirmation-defaults-to-cancel-so-enter-does-not.md · docs/unverified-tests.md (S55 rows) · docs/handbook/branch-commit.md (integration)
- crates/engram-dashboard-platform/src/dialog.rs (`confirm_with_opt_out`) · crates/engram-dashboard-agent/tests/activation.rs (`d1_a_fresh_claude_persists_its_minted_id_only_after_the_first_submission`)

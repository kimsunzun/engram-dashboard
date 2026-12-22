# S55 tray follow-ups — U1–U4 coded and reviewed; U3/U4 wait for the user's manual tray checks (debug build)

## First, know this
- **U3 (Close windows, ADR-0460) and U4 (first-hide notice + Quit confirmation, ADR-0456) are committed as LOCAL SNAPSHOTS marked "QA PARTIAL, gate not passed"** (3689e8a4 U4, a0e32567 U3). Everything automated passed; only tray-click checks were not measured (the session was locked while the user was out). Do not push or merge before the user's manual check.
- **The user will test with a DEBUG build and talk about the results in the next session** (「테스트는 거기서 얘기하지뭐」). Debug uses the real data folder `.engram-dev`; a Quit test stops that debug daemon and its agents — say so before they test.
- The user's release app (PID 20552) and daemon (PID 9608) run from `target/release` — never kill them. Another session asked to kill the app for its own QA; this session has no process depending on it. Killing the daemon stops the user's agents.
- Branch not pushed: 28 commits ahead of upstream (plus this handoff commit).

## One-line state · next first action
- State: U1 (per-install sign-in), U2 (status-text padding), T-169 fix — implemented, QA PASS, committed. U3/U4 — code review deep PASS, QA PARTIAL (tray clicks not measurable), committed as ungated snapshots. TRD §5–§6 rewritten 0.7→0.9 and reviewed deep PASS after the user's H7 decision; ADR-0460 written.
- Next first action (proposal): ask the user for the results of the manual tray checks below. If both pass: rewrite the U3/U4 commit titles (drop "QA PARTIAL, gate not passed"; local history only), mark U3/U4 `— Implemented` in TRD §11, then integration per `docs/handbook/branch-commit.md` (push → CI green → --no-ff merge; push only with the user's go). If something fails: fix through /engram-implement (fresh coder; previous U3 coder handoff memo in attachments).
- Manual checks (debug build, tray):
  1. Quit → native task dialog with "Don't ask again" (not the plain OK/Cancel fallback); Cancel → nothing; second click while open → ignored; confirm without check → app + daemon stop; confirm with check → stops, settings.json has `app.confirmQuit=false`, next Quit has no dialog; `settings.set app.confirmQuit true` → dialog again (AC10, AC11).
  2. Tray menu: first item label flips "Hide main window"/"Open main window"; "Close windows" → all windows gone, tray stays; "Open main window" → layout and pop-outs back (AC7, AC8). "Close windows" greyed while a crash-copy question is open.
- Open question to the user (asked, unanswered): H11 — the Quit dialog's default button is "Quit" (Enter quits); Claude recommended switching the default to Cancel.

## Repo state (measured 20261206-213104, before this handoff commit)
- Worktree I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/feat/tray-followups`, HEAD `a7286527`, upstream 0 behind / 28 ahead (not pushed).
- Working tree clean (tracked). Untracked on purpose: `.claude/handoff/attachments/**` (incl. new `s55-u3u4-2026-12-06/`), repo-root `bindings/` (pre-existing, not ours).
- `src-tauri/bindings/*.ts` may show LF-only rewrites after test runs — `git checkout -- src-tauri/bindings`.

## Verification state
- Ran:
  - T-169: diagnosis (race: clock advanced before the retry gap's sleep was registered; 5/100 isolated failures at base); fix = `ManualClock::sleeper_due_in`; light review PASS; 50/50 repeats in QA.
  - U1+U2: QA round 4 PASS (workspace 7382, gates 34/34, vitest 3044, tsc, mutation reconcile.rs:541/:559 caught, GUI incl. real HKCU scenarios with backup-identical restore).
  - U4: code review deep (lead, FFI/quit lens, Codex) → PASS round 3. QA PARTIAL: build, workspace 7410, gates, vitest 3048, tsc, ts-rs, mutation 3/3 caught, GUI AC9 PASS; AC10 not measured, AC11 bus part only.
  - U3: TRD deep review 0.7→0.9 PASS; code review deep → FIX round 1 (no-client fallback dropped pop-outs, double ports read in restore answer, show reply, main first-paint hold, log fields) → PASS round 2. QA PARTIAL: workspace 7442, gates, vitest, tsc, mutation ui_host.rs:226 + popout.rs:565 caught; GUI over the bus: unload with an agent running (windows and WebView2 8→0, daemon/agent alive), reopen restores labels/tabs, immediate reopen 22× and relaunch-after-Absent 41× without failure, CONFLICT replies (Building, crash-copy question). Not measured: tray clicks; daemon-side subscription after Absent (no observation route).
- Re-run commands: `/engram-qa` with `.claude/handoff/attachments/s55-u3u4-2026-12-06/qa-u3-brief.md` (base 3689e8a4) / `qa-u4-brief.md` (base 733e4127); shell unit tests `cargo test -p engram-dashboard --test lib_unit`.
- Labels: U3/U4 = committed (local) + 게이트 미통과 (QA PARTIAL — manual tray checks pending). U1/U2/T-169 = committed, gate passed.

## Failed approaches (do-not)
- Do not re-add edge-case machinery to Close windows (generation fence, roll back to Built, wait box, per-label unloading set) — rejected by the user's direction and the survey (`docs/research/ui-teardown-close-windows-2026-12-06.md`).
- Do not patch restore-vs-unload cases one by one — closed structurally: unload refused while the crash-copy question is unresolved; restore accept requires Built (ports read once).
- Do not claim the builders already re-check the phase on completion — they did not; the re-check was added in `build_window` (I stated the opposite once to the user and corrected it).
- Running the U4/U3 review snapshot via `GIT_INDEX_FILE` in a `$` command failed with a harness quoting error (`bash: -c: line 46: unexpected EOF while looking for matching '`) — used `git diff HEAD` + copied untracked files instead.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -12` and read `docs/tracking.md` T-168 (manual checks, H11, unfixed recommendations).

## Decisions
User decided (this session):
- T-169 handling · 상황: QA gate blocked by a flaky shell test S55 did not touch · 선택지 (a) fix first ★ / (b) rerun QA and commit · 고른 것 「뭔가 가금 실패하는 테스트는 지금 수정하고 넘어가.」 · 추천과 같음
- (묻지 않음) unit-test sample check and rule wording via skill-factory · 상황: no test-writing rule review for months · 선택지 없음 · 고른 것 「표본 몇개만 확인해보면 되지 싶은데 … 보강해야될 내용이 있으면 해당것을 스킬팩토리 에이전트에게 전달해서 개선문구를 추가하면 된다고 생각되는데」 · 추천과 — · 조건: 「일단 이거 기다리면 시간이 너무 오래걸리니깐 스킬팩토리에게 넘기고 리서치하라고해. 너는 그냥 하던거 하고」
- H7 how Close windows works · 상황: 0.6 in-process design kept growing edge cases, process-restart alternative blinks the tray · 선택지 A in-process unload / B end process and relaunch --hidden ★ · 고른 것 「아니 내가 원하는건 앱 프로세스는 놔두고 우리 아이콘 떠도 UI를 최초에 생성 안하잖아. 그 단위로 아이콘은 놔두고 UI만 파괴했다가 살리고 하면 되는거잖아.」 · 추천과 갈림 · 근거: 「넌 뭔 이상한 소리를 하고있어 아이콘을 왜 종료해」
- (묻지 않음) follow mature apps for start/stop edge cases · 상황: many teardown exceptions in the design · 선택지 없음 · 고른 것 「리서치해봐. 지금 예전부터 그랬는데 뭔가 종료하거나 시작하는거에 예외가 무지 많아 보이는데 성숙한 것들 보고 무시할건 무시하고 말건 말고 그래야될듯?」 · 추천과 — 
- Keep pop-outs on unload: skip the model drop vs skip saving · 상황: X-close path removes a pop-out from the layout · 선택지 skip model drop ★ / skip save · 고른 것 「둘중 하나인데 그렇게 하던가 저장을 안쓰던가 어쨋든 이부분은 너가 좋은 방향으로 하면 될듯.」 · 추천과 같음
- (묻지 않음) continue while away without handoff · 상황: user went out mid-pipeline · 선택지 없음 · 고른 것 「핸드오프는 하지말고 쭉해.」 · 추천과 —
- (묻지 않음) manual test with debug, then handoff · 상황: tray checks pending, user back from lunch later · 선택지 없음 · 고른 것 「아니 디버그로 실행하면 될것같은데」 / 「근데 너 핸드오프하면 될듯? 테스트는 거기서 얘기하지뭐.」 · 추천과 갈림 (Claude proposed a separate release build with its own data folder)
Claude decided:
- Close windows design 0.9 (one Unloading phase in the existing gate, build_window re-check, Destroyed keeps live model pop-outs incl. the no-client fallback, Absent at the empty-store ExitRequested, window.unloadAll replies at once) — grounds: survey + code facts + deep reviews; discarded: 0.6 machinery, waiting reply.
- Restore/unload class closed by the never-overlap rule after it recurred two rounds (same-class rule) instead of per-case fixes.
- U4 before U3; both committed as ungated local snapshots so U3 could build on U4 (local commits are reversible; titles say "gate not passed").
- Review strength deep for TRD 0.7–0.9, U4 (Quit path, FFI, settings) and U3; T-169 light.
- Codex one-sided musts re-asked with facts: spare in-flight drain (withdrawn), raw invoke human-mark forgery (withdrawn; trust documented at the invoke).
- U3 coder replaced at ~513k context with a handoff memo.
- Unit-test timing rule: sample review found the timing gap (P1 advance before the timer is armed, P2 real-time upper bounds, P3 absence after a fixed pause); draft line sent to the skill-factory session, which queued it behind its KO/EN A/B test.
Undecided (ask one at a time): H11 Quit default button · manual tray checks result · H1–H6, H8–H10 (T-168) · unfixed recommendations listed in T-168 · ~11 other fixed-pause-then-advance test sites (not diagnosed; fix if one fails) · push/merge after the checks.

## In progress
- Nothing running in this session. The skill-factory session holds the unit-test timing-rule request (its result lands in engram-code-conventions conventions.md or the dashboard binding — 진행 중 — 이 문서보다 나중 산출물이 있다).

## Worker threads
- None to continue (all codex threads ended PASS).

## Stop conditions
- Do not push/merge or rewrite U3/U4 titles before the user reports the manual checks.
- Do not kill PIDs 20552 / 9608.

## Reference paths
- docs/process/S55-tray-followups/{README.md,trd.md (§5–§6 0.9),u3-code-facts.md} · docs/decisions/0455-*, 0456-*, 0457-*, 0460-* · docs/tracking.md T-168, T-169 · docs/research/ui-teardown-close-windows-2026-12-06.md
- .claude/handoff/attachments/s55-u3u4-2026-12-06/ (coder handoff/report, review outputs, QA briefs and evidence)
- src-tauri/src/ui_host.rs (UiPhase::Unloading, request_unload, windows_gone) · src-tauri/src/commands/popout.rs (build_window/keep_if_ui, drop_window_in_model) · src-tauri/src/tray/{quit.rs,notices.rs,core.rs}

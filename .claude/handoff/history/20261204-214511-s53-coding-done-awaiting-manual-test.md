# S53 tray-only launch — coding done (U1–U9 + tray flicker fix + ADR-0451); waiting for the user's manual test, then push → CI → merge

## First, know this
- **Do not push or merge until the user says so.** The user decided (2026-12-04): test manually first, then merge — 「테스트 이후 머지하는게 좋겠지?」 → Claude agreed; 「ㅇㅇ 직접 테스트 할때 얘기해」. When the user starts testing, give them the checklist below; push the branch only when they ask.
- The user is irritated by repeated questions on decided topics; internal timing/race review classes are decided by main and closed as accepted residuals (never asked) — see Decisions.
- All commits are local (ahead 60 at save time, before this handoff commit).

## One-line state · next first action
- State: S53 implemented and committed — U4 `f81c9f5a`, U5 `a2a6673a` (QA partial, user OK), U6 `bed6f1dc`, U7 `87b09426`, tray flicker fix `4fee3a80` + `d08454be`, ADR-0450 `92b50e37`, U9 docs `b01a2e6c`, ADR-0451 + daemon.stop removal `b508f209`/`b322f053`/`2c9a6f6f`, CLAUDE.md LLM-first exception line `eea7d46c`. TRD all units Implemented.
- Next first action (proposal): when the user says they will test, offer a release build (`scripts/rebuild-run-release.bat`, or build via build-release.ps1 ~25 min) and give the manual checklist: engram-tray.exe → tray only, no window; tray icon click / 「메인 창 열기」 opens and brings main to front; menu text en/ko; daemon item 「켜는 중…」→「데몬 끄기」 and Start/Stop clicks work; the two check items toggle as clicked; 「종료」 also ends the daemon. Then on the user's word: push → CI green → `--no-ff` merge (docs/handbook/branch-commit.md).

## Repo state (measured 20261204 21:45, before this handoff commit)
- Worktree I:/Engram/apps/engram-dashboard-wt2, branch `v0.5.0/feat/tray-only-launch`, HEAD `eea7d46c`, vs upstream behind 0 / ahead 60, tracked changes: none. Untracked: old handoff attachments/history (pre-existing), root `bindings/` (pre-existing), `.claude/handoff/attachments/s53-trd-review-2026-12-03/` and `.claude/handoff/attachments/s53-coding-2026-12-04/` (QA reports, coder summaries — untracked on purpose).
- Test runs rewrite `src-tauri/bindings/*.ts` with line endings only; revert with the qa binding's cleanup snippet (filter "warning" lines from git output).
- Also committed in I:/Engram: feedback rows — engram-implement/feedback.md (`95e9069`, gate scope by entry path), engram-qa/feedback.md (`c97dd4d`, no qa recipe for tray-only scenes).

## Verification state
- Ran (each unit: deep code review — Claude lead + Claude risk axis + GPT codex — then full regression QA via qa workers): last full regression on `b322f053`'s tree: workspace 7318, gates 34/34, npm 3037, claude lane 5/5×3, stop_smoke 4/4, mutation caught. GUI QA (release, 2026-12-04): G1–G5, G7, G9–G12, G14 PASS (Quit with idle agents 609–913 ms); real_wmi 2/2; tray Stop 1.9 s / Quit 2.1 s via a menu-command driver; flicker fix verified (hidden boot + band Reconnect render Starting → Stop). Re-run: qa binding 「전체 회귀」 (.claude/skill-bindings/qa-verify.md); reports in `.claude/handoff/attachments/s53-coding-2026-12-04/`.
- Not verified: real tray mouse clicks and native menu text (no tray driver; a menu-command driver posted WM_COMMAND), window focus after a show (locked session / user in foreground), pre-UI bus commands in the real app (no bus client without a webview — qa binding gap), G13 (Quit inside the ~150 ms start window), G6 memory before/after medians.
- Uncommitted: none. Gate-not-passed diffs: none.
- Flaky (tracked T-160, ADR-0038): `two_concurrent_starts_spawn_once_and_the_second_attaches` (U3 test; failed 3× in coder runs, passed in every QA run); asset-library `a_mount_only_another_backends_entry_reaches_is_not_stat_ed_by_a_launch` (500 ms test budget under load; U7 QA committed as 넘어감(잠정)).

## Failed approaches (do-not)
- Do not re-open: refusal vs hidden materialize (ADR-0447, user); minimal form (one check per port, existing error types); agents stopping the daemon (ADR-0451, user); the closed residual classes below.
- Do not patch recurring review classes case by case — after two rounds of new cases of the same class, decide as main and record an accepted residual (done for: Failed residual pop-out; LLM show/raise reply during Quit; tray Start cause routing; tray liveness ordering).
- The tray-cause "person start exemption" (U6 r1) reopened the stale-cause case — reverted; keep the U3 filter.
- Coder workers near 300–480k tokens: use a fresh fix coder for review rounds; codex threads past 200k tokens → new call.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -15` and read `docs/tracking.md` T-160.

## Decisions
User decided (2026-12-04):
- Pre-UI command gate · 상황: tray-only mode, commands needing a window/webview arrive with no UI; survey of 8 apps found no app building the app UI hidden for a command, Orca refuses (renderer_unavailable) · 선택지 build hidden first ★ (TRD at the time) / show visibly / refuse · 고른 것 「그냥 거절할까? 생각해보면 유저가 더블클릭해서 보지도 않았는데 띄우는게 이상한것같기도하고」 · 추천과 갈림 · 조건: 「열려있지 않은 이유를 ai한테 보내면 ai가 열라고 하거나 아니면 그냥 가만히 있겠지. window.ShowAll로 띄우라 그래」 → ADR-0447.
- Refusal implementation form · 상황: refusal points spread over ports; Claude showed a C++ sketch with a token layer · 선택지 minimal (check at each port's start, existing error types) ★ / UiAccess token layer · 고른 것 「최소안으로 해서 고쳐」 · 추천과 같음.
- U5 commit with QA partial · 상황: GUI focus/visibility unmeasurable (locked session) · 선택지 rerun GUI now / commit labelled ★ · 고른 것 「ㅇㅇ 쭉 진행해.」 · 추천과 같음.
- Agents cannot stop the daemon · 상황: after U7 an LLM could stop the daemon via the bus except while a band shows · 선택지 (1) keep / (2) agents never stop it ★ · 고른 것 「에이전트는 데몬을 못끄는걸로 해야될듯. 예외사항으로 처리.」 · 추천과 같음 → ADR-0451; CLAUDE.md exception line (answer 「ㅇㅇ」 to that question).
- Test before merge · 고른 것 「일단 테스트 머지되고 테스트해도 되긴하는데 테스트 이후 머지하는게 좋겠지?」 · 추천과 같음 · 조건: 「ㅇㅇ 직접 테스트 할때 얘기해」.
Claude decided:
- H6 root-cause fix (⑨ skips labels already open + re-check under the layout lock) instead of a Building refusal (CLAUDE.md: no policy around a bug).
- Accepted residuals (recurring classes): pop-out a command opened during ⑧ when main then fails (no cleanup sweep — it raced and lost slot content); LLM show/raise reply during Quit; tray Start cause lost if it began before a stop's re-add (exemption reverted); tray liveness ordering (equal instants, find stamped after search, no op-watch thread) — all self-heal ≤3 s, clicks harmless.
- Ordering of tray liveness facts by read time (ADR-0450), ShownWindows as the visibility source (T-160 hold), one reveal (Reveal removed).
- Removed quit_app invoke and refused webview StopDaemon (codex musts under ADR-0451).
Undecided:
- Band 「다시 연결」 label when the daemon is off — convention (Podman Desktop "Run …", SyncTrayzor "Start Syncthing", Syncthing Tray Start/Connect) names a start; the shell cannot tell off vs lost today → needs a new status field. Not urgent; ask later.
- Push/merge timing — on the user's word after manual testing.

## In progress
- None running.

## Worker threads
- None to continue (all review targets closed; codex threads near/over budget).

## Stop conditions
- Pushing/merging without the user's word.
- Any change to user-visible behavior not covered above (e.g. the band label).

## Reference paths
- docs/process/S53-tray-only-launch/{prd.md, trd.md, README.md} · docs/decisions/0442–0447, 0450, 0451 · docs/research/ui-absent-command-handling-2026-12-04.md · docs/tracking.md T-160 (open items, 권장 not fixed, flakes) · .claude/handoff/attachments/s53-coding-2026-12-04/

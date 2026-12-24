# S73 merged to master; S72 (tray follow-ups) ready, waits for one mouse check before its merge

## What to know first
- **S72 is not merged on purpose.** The user approved the merge on the condition "reviews and QA pass and CI is green". QA ended PARTIAL: the PC was locked, so a real mouse drag of the window with a dialog open was never done. Everything else passed. Ask the user for that one check (or for a merge without it); do not merge on your own reading of the condition.
- The user finds long lists tiring and wants one question at a time.

## One-line status · next first action
- Status: S73 build output cleanup is on master (9f8796fa, pushed). S72 is implemented, reviewed (PASS), pushed, master merged in.
- Next: read the CI of S72's head (`gh run list -w ci.yml -b v0.5.0/fix/tray-test-followups`), then ask the user to do the drag check: Settings › PC connection › Add PC (link off), drag the top row by its empty part and by a tab head → the window moves, the tab does not switch, the dialog stays. When it holds: move that row of docs/unverified-tests.md to Done and merge (docs/handbook/branch-commit.md).

## Repo state (measured 20261224-0710)
- I:/Engram/apps/engram-dashboard-wt2: branch v0.5.0/fix/tray-test-followups at 11cbff81 + this handoff commit, level with origin before it; 0 behind origin/master (9f8796fa); no tracked changes. Untracked: old handoff attachments, .claude/explain/2026-12-23-tray-test-structure.html (one-off explanation page), bindings/ at the root (generated files in the wrong place, not from this session).
- The S73 worktree (engram-dashboard-wt5) was removed after the merge.

## Verification state
- S72 at d96bf890: workspace 8704 passed, frontend 5362 passed, 45 gate steps, stop_smoke real-daemon lane 6 passed, GUI scenes by injected input (band, title row under a dialog, restore question, picker, logs, pointer), mutation 2 of 2 caught. After d96bf890 only docs and the merge of master came (tsc and src/util tests run again: green). CI: green on 29d35462; the run on 11cbff81 was queued at save time — unverified.
- S72 unverified: 5 rows in docs/unverified-tests.md marked S72 (mouse drag; 1 s hold after a tray show; a held quit brought back by tray Quit; tray log lines; the look of the band). Nothing run on Linux or macOS.
- S73: CI green on f8b67a09, QA pass (real chain through run-detached.ps1, a cleaning started by a build, repeated builds compile nothing). Unverified: a build-started cleaning of real output older than a day, and the time to delete tens of GB. Check `target/debug/.engram-build-output/log.txt` in a worktree in use after a day or two.
- Seen once: LibraryListPane test under load (T-292).

## Failed approaches
- Cleaning only while no cargo runs on the PC: with several sessions building, it never got a quiet moment. Recording builds by running each command a second time: waits for other builds and re-links their files. Both are in ADR-0543.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline -5; gh run list -w ci.yml -b v0.5.0/fix/tray-test-followups -L 2`

## Decisions
User:
- 팝업이 떠 있을 때 창 이동·최소화 · 상황: 승인 팝업의 배경이 제목 줄까지 덮어 창을 못 옮기고 최소화도 못 했고, 창이 화면 밖에 걸치면 버튼을 못 누름, 관례(Win32·WinUI)는 막는 쪽 · 선택지 풀기 ★ / 지금대로 막기 · 고른 것 「어쨋든 최소화 이동은 되는게 맞음.」 · 추천과 같음 · 근거(Claude): 이 팝업은 에이전트가 갑자기 띄우고 혼자 옮길 수 없음
- 빌드 폴더를 지우는 기준 · 상황: 워크트리마다 target 이 60~120G 까지 쌓임, 증분 캐시와 라이브러리가 설정별로 여러 벌 · 선택지 60G 넘으면 지우기 ★ / 다음 빌드가 쓸 것만 남기고 삭제 · 고른 것 「새로 컴파일만 안되게 캐싱된거(폴더단위인가?) 보관하고 나머지는 필요없으니 삭제하면 됨.」 · 추천과 갈림 · 근거: 「결국 활용될 빌드는 남기는게 좋지 않음?」
- 빌드 폴더 정리를 무엇이 시작하나 · 상황: cargo 에는 자동 정리와 빌드 훅이 없음 · 선택지 Windows 작업 스케줄러 ★ / 빌드 스크립트 · 고른 것 「윈도우 자동 스퀘줄러보다는 engram 빌드나 뭐나 어쨋든 그쪽에서 트리거 되서 동작되게 하는게 좋아보이는데?」 · 추천과 갈림
- 막힌 버튼의 금지 커서 · 상황: 1초 막기 중 버튼 위에서 not-allowed 커서가 나옴, 앱마다 관례가 갈림 · 선택지 빼기 ★ / 두기 · 고른 것 「금지 커서 빼 뭔 관례도 아닌 니 상상속의 구현 우겨넣고 있어.」 · 추천과 같음 · 근거: 「뭔가 걸리적거리는데?」
- (묻지 않음) 여러 곳이 쓰는 창 동작의 위치 · 상황: 창 보이기·숨기기 함수가 tray 폴더에 있고 에이전트 명령도 그걸 거침, 동작은 안 바뀜 · 선택지 없음 · 고른 것 「공용 커맨드? 그게 트레이에 있으면 안될것같은데.」 · 추천과 —
- (지적) 「왜 코드로 하면 되는걸 자꾸 문서로 남겨서 버그의 여지를 남기는거지?」 → 트레이의 OS별 차이를 tracking 메모 대신 platform 크레이트의 OS별 값으로 만듦
- 트레이의 OS별 경계를 만드는 순서 · 상황: 트레이 등록은 Tauri 가 대신해 빈 함수로 잡히지 않음 · 선택지 TRD 후 구현 ★ / 안 함 · 고른 것 「테스트 후 TRD로 모양을 잡고 진행하면 되긴하는데」 · 추천과 같음
- 밤사이 끝난 브랜치의 master 머지 · 상황: 트레이 수정과 빌드 정리 두 브랜치, 조건은 리뷰·QA 통과와 CI green · 선택지 머지 ★ / 안 함 · 고른 것 「ㅇㅇ 다 끝나면 마스터에 머지하고 핸드오프 하면 될듯.」 · 추천과 같음
Claude (defaults the user has not seen — ask when they look):
- The look of the notice band: red tint, line above and below, icon, Reconnect after the text (ADR-0542, decision pending). Screenshot: C:/Users/kimsunzun/AppData/Local/Temp/claude/84f3b99300f99da6/3dfc8206-7d7a-4a05-a835-0917d6364a6f/scratchpad/notice-band-dark-2026-12-24.png (temporary folder). Basis: WinUI, Fluent, Primer, Firefox. Rejected: keeping the left bar, the action at the far edge.
- S73 forgets a build nobody ran for 14 days (T-294). The user named no limit; without one, records of one-off builds stay until the toolchain moves.
- A pop-out's ✕ stays blocked while a dialog is open in it (typed input would be lost); main's hide button works.
- macOS: a click on the tray icon opens the menu; Linux: menu only (ADR-0541).
- The tray notice's new text (en / ko) as shown to the user in the chat.
Open, not started: T-289 (agents after a daemon restart — the user wants to talk about it), T-290, T-291 (approval question's content, in the PC-link session), T-293.

## Stop conditions
- Merging S72 without the drag check or the user's word.

## Reference paths
- docs/process/S72-tray-test-followups/trd.md · docs/decisions/0540–0543 · docs/unverified-tests.md (rows "S72") · docs/tracking.md T-289 to T-294 · scripts/README.md (build output cleanup)

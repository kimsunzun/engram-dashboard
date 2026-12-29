# S90 shortcuts: F11 is built and tested, master must be merged in once more, then its merge; next the library's F2 and Del

## What to know first
- **Nothing is half done and no worker runs.** The user asked to stop here (context), not because of a problem.
- **A key or a behaviour needs a widely known product that does the same** (Windows, Chrome, Edge, VS Code, Windows Terminal); Orca and herdr are the apps of the same kind the user looks at. No such product: ask, do not build. Where products differ, VS Code decides (ADR-0568).
- **The app may be run only so that it does not disturb the user**: no real keyboard or mouse input, no window on their desktop, nothing in the foreground. Way that worked: the production bundle with an own identifier on a separate Windows desktop (CreateDesktopW, STARTUPINFO.lpDesktop), keys through CDP, a watcher on the user's desktop. GetForegroundWindow is always 0 there and there is no taskbar. In the first GUI run a test window showed for 17 s and one took the foreground for 2.7 s; the user was told.
- One build or test run at a time, cargo jobs 3, VITEST_MAX_WORKERS=4, --test-threads=4, no test that starts the real claude or codex (skip the six as CI does).
- Bash `$` in a script merges stderr into stdout: take the LAST line of a git write-tree, git warnings come first.

## One-line status · next first action
- On master since cddd88641: default keys for tabs and settings with the focus rules (e1f08fad0), F6 and one slot over the whole tab (e7c8af98e), zoom (714dc4356), and S93 / S94 of the other session, merged from here with the user's word (55be22c13).
- **Next first action (proposal):** in wt3 on `v0.5.0/feat/full-screen` merge origin/master again (S92, 9c6a5b241). A dry run showed conflicts in src/components/layout/titleRow/TitleRow.tsx and its test, docs/tracking.md, docs/decisions/0303-*.md and README.md. Then a light review of both merges (the first one, d9eb51115, joined keybindings.ts and ShownTabFocus.ts and is **not reviewed**), a short look in the app at F6, Ctrl+Shift+Enter and F11 together with S93, S94 and S92 (**never looked at together**), `node scripts/integrate.mjs start`, merge.

## Then, in this order (the user: finish every shortcut by convention, then optimisation)
1. F2 and Del in the library list: `docs/process/S90-shell-refactor/trd-library-rename-delete.md` (ADR-0581), reviewed PASS, no code. Unit 1 is a bug fix on its own: a rename to a taken name counts as done and selects the other file (`newItem.ts`).
2. Terminal copy and paste (Ctrl+C with a selection, Ctrl+V, the multi-line warning): `trd-view-keys.md` does not cover it; precedents with the exact texts in `docs/research/focus-zoom-fullscreen-2026-12-28.md` F. TerminalSlot.tsx is free since 55be22c13. Traps: a keymap run always prevents the default, so the browser's own paste does not come; an unbind row hands Ctrl+V to xterm, which sends 0x16 (PSReadLine pastes by itself today).
3. F2 and Del in the agent tree (AgentList.tsx is free since S92 is on master): F2 on the focused row = `beginEdit`; Del asks as the menu does and does nothing for a running agent.
4. Item 13 of the S90 README: a streaming chat renders once per frame. Then look for further optimisations and clean-ups, without asking for each.

## Verification state
- F11 at 1d529078e: review full, two rounds, PASS; QA PASS, ten scenes in the app. At the merge d9eb51115: tsc, 7290 page tests, 2769 shell tests, 41 gates pass; daemon and cli tests not run there, no full CI run, no review, no look in the app.
- All reviews by one family (the user's setting), labelled so in the commits.
- **Not verified:** real keys in WebView2, a real taskbar, the Korean IME with F6 and F11, two real monitors: the first row of `docs/unverified-tests.md`; the user tests it later and wants no other rows cut before that.
- Re-run: `node scripts/affected-tests.mjs`; CI `node scripts/integrate.mjs start`.

## Failed approaches (do not)
- Full screen straight from maximized loses the normal window place for good; entering while minimized breaks the window (`measured-zoom-fullscreen.md`).
- `--hidden` makes no page, so it is no way to test the page hidden.
- `git switch -c` to a branch name that exists fails, and a merge typed after it then runs on the branch that was checked out: check the branch first.
- Printing a conflict of docs/unverified-tests.md: the whole file conflicts by line ends and is huge; let a worker do it.

## Repo state (measured 20261229-110757, before this handoff's commits)
- wt3: v0.5.0/feat/full-screen at d9eb51115, level with its origin, clean; 6 ahead of and 21 behind origin/master (9c6a5b241).
- wt6: v0.5.0/fix/small-tracking-bugs at 05661d606, merged, clean, no longer needed. I: has 162 GB free.
- A release app and daemon from wt2 (pids 21724, 7004 at 10:18) are not ours.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline --first-parent -4 origin/master; git -C I:/Engram/apps/engram-dashboard-wt3 rev-list --left-right --count origin/master...HEAD`

## Decisions
User decided:
- (묻지 않음) 단축키와 화면 동작의 근거 기준 · 상황: 기본 단축키 구현 직전, 이름 없는 프로젝트도 조사 근거에 섞여 있었음 · 선택지 없음 · 고른 것 「뭐든것은 오픈소스나 어디 대형 소프트웨어 사례가 있어야 진행하고 없으면 물어봐야될듯. 어디 구석에 있는 이름도 모르는 그런게 있다고 진행하지 말고」 · 추천과 —
- F11 전체 화면에서 탭 줄을 숨길지 · 상황: 없던 기능, 제품마다 다름, 되돌리기 쉬움 · 선택지 숨김 ★ / 유지 · 고른 것 「안쓰는모드긴하는데 그러면 확대하고 차이가 없잖아. 터미널 같이 하면 될것같은데」 · 추천과 같음 · 근거: 최대화와 차이가 없음
- 앱을 띄워 키를 눌러 확인해도 될지 · 상황: 사용자가 PC를 쓰는 중, 자동 테스트로는 키가 먹는지 모름 · 선택지 띄워 확인 ★ / 안 함 · 고른 것 「쭉쭉 알아서해. 근데 키 누르는게 내 입력? 에 방해되는건아니지?」 · 추천과 같음 · 조건: 「내 입력? 에 방해되는건아니지?」
- 실제 키보드 확인을 누가 할지 · 상황: 앱 내부로 보낸 키로는 증명되지 않음 · 선택지 미상 · 고른 것 「ㅇㅇ 그건 나중에 내가 테스트할게.」 · 추천과 같음
- 테스트 목록 162줄을 다시 나눌지 · 상황: 확인을 기다리는 줄이 계속 늘어남 · 선택지 다시 나누기 ★ / 안 함 · 고른 것 「아냐 일단 써놓고 내가 실 테스트할때 줄일게」 · 추천과 갈림
- 라이브러리 목록에 F2 이름 변경과 Del 삭제를 만들지 · 상황: 화면 기능부터 없음, Del은 먼저 묻는 안 · 선택지 만들기 ★ / 안 함 · 고른 것 「단축키 싹 정리하고 최적화 쪽으로 넘어가면 될듯. 어차피 단축키는 관례가 있어서 그 방향으로 다 하고 관례 벗어나지 말고.」 · 추천과 같음 · 조건: 「관례 벗어나지 말고」
- (묻지 않음) 끝난 뒤 할 일 · 상황: 단축키 구현 중 · 선택지 없음 · 고른 것 「어쨋든 다 하면 다른 거 최적화나 뭐 그런거 없나 쭉 물색하면 될듯.」 · 추천과 —
- (묻지 않음) 단축키 시스템의 구조와 테스트를 나중에 함께 보기 (T-369) · 상황: 사용자가 아직 구조를 보지 않음 · 선택지 없음 · 고른 것 「단축키도 나중에 시스템 한번 봐야되긴함. 아직 테스트나 구조도 안봄.」 · 추천과 —
- 다른 세션의 끝난 브랜치(S93, S94)를 머지할지 · 상황: 전체 CI 통과, 사용자 답을 기다리던 상태 · 선택지 머지 ★ / 안 함 · 고른 것 「머지는 알아서 하고, 어쨋든 단축키 기계적으로 들어가는거라서 나중에 구조 봐주고 문제있으면 수정요청하면될듯」 · 추천과 같음
- (묻지 않음) 어디서 끊을지 · 상황: 컨텍스트 25% 남음, F11 합치는 중 · 선택지 없음 · 고른 것 「무리하게 하지말고 끊을수 있는 타이밍에 ㄱㄱ」 · 추천과 —
Claude decided:
- One slot over the whole tab (Ctrl+Shift+Enter, ADR-0574) is **decision pending**: offered with a recommendation, the user said 「쭉쭉 알아서해」 without naming it. It is on master; f5ee6436d is its commit.
- Ctrl+Shift+W closes the focused slot, not the tab (Windows Terminal, Konsole). In a terminal the app keeps F6, F11, Ctrl+1 to 9 and zoom (VS Code). F11 works under a dialog (Chrome by its code; the user's rule that a window stays movable under one).
- Zoom scales the title row too below 100% (herdr-app; VS Code does not): the other way needs two pixel units in the page.
- No "Do not ask me again" on a library delete until the trash view exists.
Open for the user: whether to keep Ctrl+Shift+Enter; a zoom indicator (pictures first); T-340 (8) of the other session.

## Stop conditions
- A key or behaviour without a known product; a delete that could reach a file the person did not mean; anything on the user's desktop.
- Merging S90 work: allowed once review, QA and the full CI run pass (the user, 2026-12-28 and 2026-12-29).

## Reference paths
- docs/process/S90-shell-refactor/README.md, trd-view-keys.md, trd-library-rename-delete.md, measured-zoom-fullscreen.md · docs/decisions/0568, 0569, 0571, 0574, 0577, 0578, 0580, 0581 · docs/tracking.md T-368 (small things left open), T-369

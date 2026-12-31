# S90/S103: the eight changes wait for one fix, a scroll tidy-up and the merge; then plain terminals leave the agents

## What to know first
- **The user has gone to sleep and ordered all of it** (「ㅇㅋㅇㅋ 핸드오프해 쭉 작업하자.」, 2027-01-01, to the page `docs/process/S103-terminal-slot/spec-brief.html` and the order below). So on `load 쭉 진행` start at once and do not stop between the steps. It is an away session: save by itself at the level of the rules.
- **Merging `v0.5.0/feat/zoom-buttons` into master and pushing is approved** once steps 1 and 2 are in it and review, QA and full CI are green. **The terminal branch is NOT to be merged**: build it, test it, put its result page on the QA list, show it.
- The user is tired of long answers and of words they do not know (「뭔가 글이 많아서 햇깔리네」): short plain Korean, the answer first. No English texts for them to check (「내가 영어는 모르니 영어 문장 갖고 QA 확인해달라고 안해도됨」).
- Research: web pages and docs are enough for "does it or not", no source digging (「그냥 된다 안된다는 웹상에도 많고 하지 않나?」).
- The app runs only where it does not disturb: headless Edge, no window or console on the desktop, never their clipboard, never claude or codex, never their app and daemon (pids 21724 and 7004 on 2026-12-31, measure again). `scripts/run-detached.ps1` opens a console: do not use it.
- QA result pages live in `I:/Engram/apps/engram-dashboard-qa` now (`result-list.mjs view / add / answer`, engram-qa flow section 4). Nothing about them goes into the code repository.
- wt2 (S102, small windows) is another session's. Its page's answer 「탭 개선이 필요」 is theirs.

## One-line status · next first action
The eight changes of S90 are built, reviewed, tested, full CI green (run 52852581984 at 0c887a123), not merged. **Next: step 1 on this branch.**

## The steps
1. **The zoom box never moves** (「ㅇㅇ 띠가 생기든 뭘하던 확대축소 UI가 이동되면 안됨.」; answer to item 17). It takes its place under the title row when it comes up and keeps it on the screen until it goes: not for a band, not for further zoom steps, not for the pointer. It may cover a band's X or, after a long turn of the wheel, the window's close button: accepted, it goes in 1.5 s (5 s after a button).
   - In `src/components/layout/ZoomPercent.tsx`: out go `belowNotices()` for its place, the `resize` listener, `onZoomBeside` with its wheel listener, and what only they need (`isZoomTurn` can go back into `zoomWheel.ts`; `noticeLayer.ts` `NOTICE_LAYER` is also used by `ShownTabFocus.ts`). Suggestion, not tried: the hold on the screen (`held`, `window.screenX/Y` read each frame) from the moment it comes up instead of from the first pointer contact. That hold must stay: the shell moves the window at the screen edge when a larger zoom widens it (a review `must`).
   - Documents: ADR-0595 decision 4 and its first consequence ("must leave room") by a new ADR or amendment, ui-rules R52, T-400 (2) and (3), the zoom row of `docs/unverified-tests.md`.
   - T-400 (1) is decided: a typed value whose save failed keeps its line under the field (item 18 answered 「확인」 after it was explained). Take "decision pending" out of ADR-0598 and T-400.
2. **Scroll bars** (「스크롤이 계속 보여야되는거하고 아닌걸 구분하는것도 중요한데 어쨋든 정리가 필요할듯」, 「잠깐 나오다 사라지는건 공용룰로 하면 좋을듯」). ADR-0053 says every scroll surface uses `src/components/ui/scroll-area.tsx` (shows only while scrolling, goes 0.5 s after). Used by: chat, DomSlot, monitoring picker, usage, notice bands, bottom right column, folder pickers. Own copy: xterm. **Not used by**: settings, library (tree, list, detail), preset editor, dialogs (`Modal.tsx`), `ContextMenu.tsx`, launch notices, queued inputs, the agent tree (a component of its own, look at how it scrolls), and more: `rg "overflow(-y|-x)?-(auto|scroll)|overflowY?: 'auto'" src`.
   - One research worker, short: where do Chrome, VS Code, Windows, Slack and agent apps keep a bar visible and where not. Make the table surface by surface, a rule in ui-rules with its source, apply what the conventions agree on; where products split leave the surface as it is and list it for the user.
3. **Merge** (approved): merge origin/master into the branch, take master's deletion of `docs/qa/` and of the old test-result pages, `git rm docs/process/S90-shell-refactor/test-result-zoom-terminal-settings.html` (it is in the QA repository), solve `docs/tracking.md` and `docs/unverified-tests.md` by hand (a dry merge conflicted in these and in `docs/qa/rows.js`). Review the new changes, QA, update items 16 and 17 of the page in the QA repository and add the scroll bars, `node scripts/integrate.mjs start` / `status` / `merge`.
4. **S103, plain terminals** on a new branch from master (`v0.5.0/feat/terminal-slot`): everything decided and what the TRD must settle = `docs/process/S103-terminal-slot/README.md`. ADR first, then `trd.md`, its review (first design review of a feature: the user binding calls for the cross-family reviewer), then build. The user approved the design on the page; stop only if the TRD changes what they saw. The split of `AgentSession` comes first and alone, proven unchanged.

## Repo state (measured 20270101-034550, before this handoff's commit)
- wt3: `v0.5.0/feat/zoom-buttons` at e770bd657, pushed, clean; 24 ahead of and 6 behind origin/master.
- After the CI run only docs were added (S103 folder, one research report).
- `I:/Engram` has the unpushed commit 44cacd8 (feedback row), beside other sessions' work.

## Verification state
- Run on 0c887a123: whole-task review passed (one family: no cross-family check, the user's setting), QA 18 of 18 scenes in headless Edge with a stand-in for the shell, frontend 8389 and shell 2813 tests, full CI. The user answered the page: 17 「확인」, item 17 「문제 있음」 (step 1).
- **Not run:** nothing of steps 1 to 4 exists yet. Never seen by anyone: the real window, a real wheel, a real Korean IME, the real clipboard, light and e-ink themes.
- The answers to `test-result-terminal-copy-paste.html` are **not saved** (the user stopped that call; item 11 was to become 「보류」, since it is mended). They paste them again if they want to.
- Re-run: `npm test`, `npx tsc --noEmit`, `cargo test -p engram-dashboard`, `node scripts/affected-tests.mjs`.

## Failed approaches (do not)
- Moving the zoom box out of the way of bands and buttons: three rounds of fixes, and the user wants it still.
- Ending the hold on a pointer leave: Chromium may send one to a resting pointer when the page zooms under it.
- Device metrics to imitate the zoom in headless Edge draw the box too tall at 200 and 500 %: use Edge's own page zoom (as in the harness below).
- `msedge --headless --screenshot` hangs on this PC: take pictures over CDP.
- Edge 159 crashes when a Ctrl key is sent over CDP with `nativeVirtualKeyCode`.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline -4; git -C I:/Engram/apps/engram-dashboard-wt3 rev-list --left-right --count origin/master...HEAD`

## Decisions
User decided:
- (지적) 「다른데 확인해봐 저 확대축소가 움직이지는 않을것같은데? 그리고 어차피 놔두면 사라질거라서 x하고 구지 겹치는거 신경 안써도 되고」 → 비율 상자를 띠 아래로 내리던 처리를 빼고 고정하기로 함, 「ㅇㅇ 띠가 생기든 뭘하던 확대축소 UI가 이동되면 안됨.」
- (지적) 「터미널창이 에이전트 트리가 추가되는건 아니잖아. 그냥 슬롯에 띄울 수 있는 기능? 정도로 접근해야되지 않음?」 → cmd와 PowerShell을 에이전트에서 빼는 새 작업(S103)이 생김
- 데몬을 껐다 켰을 때 터미널 칸 · 상황: 조사한 에이전트 프로그램 10개 중 8개가 칸을 되살림, 아직 안 만든 기능 · 선택지 같은 폴더에서 새 셸을 엶 ★ / 빈 칸으로 둠 · 고른 것 「그래 그냥 그렇게해.」 · 추천과 같음 · 근거(Claude): 예전 글자까지 저장하면 비밀번호나 키가 파일에 남을 수 있음
- (묻지 않음) 폰에서 터미널 입력 · 상황: 입력되면 밖에서 PC에 명령을 실행할 수 있음, 지금도 허용한 폰은 에이전트를 띄우고 말을 걸 수 있음 · 선택지 입력까지 됨 ★ / 보기만 · 고른 것 「폰도 다 입력되게 해야지.」 · 추천과 같음 · 근거: 「모바일에서도 사용해야되니 데몬쪽에 있어야되나?」
- 터미널 코드의 자리 · 상황: 공통 코드가 전부 agent 모듈 안에 있음 · 선택지 agent 모듈 안에서 폴더로 나눔 ★ / 새 모듈로 옮김 · 고른 것 「ㅇㅇ 폴더로 분리해.」 · 추천과 같음 · 근거: 「옮기면 애매해지나?」
- 터미널 분리의 화면 1~6번과 코드 구조, 밤사이 순서와 master 머지 · 상황: HTML 브리핑을 여러 번 고쳐 보여 준 뒤, 확대 작업은 합치고 터미널은 합치지 않는 순서 · 선택지 그대로 진행 ★ / 번호로 고침 · 고른 것 「ㅇㅋㅇㅋ 핸드오프해 쭉 작업하자.」 · 추천과 같음 · 근거(Claude): 다른 에이전트 프로그램과 Windows Terminal의 방식
- (묻지 않음) 에이전트가 실패했을 때 그 칸에 터미널을 띄우기 · 상황: 칸 내용만 바꿔 끼우면 되는 구조, 열 때 폴더를 받게만 준비 · 선택지 구조만 준비 / 이번에 만듦 · 고른 것 「구조만 준비해두면됨.」 · 추천과 같음 · 근거: 「나중 구조 생각해야될것같은데」
- (묻지 않음) 스크롤 막대 · 상황: 공용 규칙(ADR-0053)이 있는데 설정과 라이브러리 등 여러 화면이 안 지킴 · 선택지 다른 앱을 조사해 나눠서 적용 ★ / 모두 숨김으로 통일 · 고른 것 「스크롤이 계속 보여야되는거하고 아닌걸 구분하는것도 중요한데 어쨋든 정리가 필요할듯.」 · 추천과 같음 · 근거: 「잠깐 나오다 사라지는건 공용룰로 하면 좋을듯.」
- (묻지 않음) 영어 문구의 확인 · 상황: 결과 페이지 두 항목에 영어 화면이 들어감 · 선택지 없음 · 고른 것 「어쨋든 내가 영어는 모르니 영어 문장 갖고 QA 확인해달라고 안해도됨.」 · 추천과 — · 근거: 「내가 영어는 모르니」
- 화면이 1.5초 멈춘 동안 친 빈칸이 늘어나는 것 · 상황: 터미널 부품 xterm의 문제, 드묾 · 선택지 보류 ★ / 수정 · 고른 것 「사용하는데 크게 차이없으면 확인으로 하고 넘길게」 · 추천과 같음 · 조건: 「크게 차이없으면」

Claude decided (told to the user, no objection):
- The minimum size of every window is cut to its work area, and it is never smaller than the zoom box (400 and 500 % ask for more than a small screen has).
- The band's time also stands still under an open dialog, as the launch notice's (ADR-0503).
- S103: PowerShell and Command Prompt both in the menu; a question before closing only while something runs; agents may open, close and list terminals but not read or type.

## Stop conditions
- The TRD of S103 would change what the page showed · existing cmd agents of a released version would lose something · a merge the permission check refuses · anything on the user's desktop or clipboard.

## Reference paths
- `docs/process/S103-terminal-slot/README.md`, `spec-brief.html` · `docs/research/terminal-in-agent-apps-2027-01-01.md` · `docs/process/S90-shell-refactor/README.md` · `docs/decisions/0595` to `0598`, 0053 · `docs/tracking.md` T-387, T-400
- Harness and page maker of the last QA (may be cleared): `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/549659349608/scratchpad/qa-rerun`, `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/549659349608/scratchpad/qa-final`, terminal scenes `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/549659349608/scratchpad/coder-terminal/qa`; briefs `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/549659349608/scratchpad/qa-brief.md`, `C:/Users/kimsunzun/AppData/Local/Temp/claude/s/549659349608/scratchpad/review-all.md`.

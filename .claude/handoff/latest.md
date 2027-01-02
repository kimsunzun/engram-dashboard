# S90/S103: three things are decided and ordered (top bar keeps its size, one shared scroll bar, open terminals under the agent tree), then the shared tooltip

## What to know first
- **The user decided everything below and said to hand over and build** (「ㅇㅇ 그렇게해. 결정 할것들 다 되면 핸드오프 하면 될듯.」, 「일단 이거 하고 공용툴팁도 끼워서 하면 딱 적당하지?」). On `load` propose the first step; "이어서 진행해" is the start.
- **Nothing of S90 / S103 is in master**: the zoom box, the scroll bars and the plain terminals of the night of 2027-01-01 wait. The merge was approved then, but auto mode's permission check refused it twice; since then master moved by 75 commits. Now everything goes in together at the end, after the new QA page is answered (ADR-0605 on master: the merge waits for a closed qa). Ask for the merge then.
- **Merging origin/master into the branch is the first work and a real one**: conflicts in about 30 files, code among them (see Repo state). S102 (light windows) and S104 / S105 changed the title row, `TabBar.tsx`, `layout/apply`, `bus/mod.rs`; both sides raised the bus catalogue number and added ADR rows, R and C numbers.
- ★**The user is annoyed when a proposal comes before the cases.**★ 「내가 먼저 사례들 보고 제안하랬지?」, 「다른사례 보고 제안을 했어야지? 매번 내 필터에 자꾸 걸리냐」. Every question: first what known apps do (only what was seen in a source, never an inferred cell), then the proposal. Also 「넌 조사를 뭐이렇게 많이함?」: one batch of research, no more. Short plain Korean.
- Both QA pages are answered and saved. Terminals: 12 of 12 확인. Zoom page: 16 and 19 문제 있음, mended by items 1 and 2 below.

## One-line status · next first action
Decided, nothing of it built. **Next: merge origin/master into `v0.5.0/feat/terminal-slot`, get it green, then write the decisions down (ADR, rules), then build 1 to 3.**

## The steps
0. Merge master in; tests and full CI green before anything new.
1. **The top bar keeps its size when zooming** (S90). Constant: title row with tabs and window buttons, zoom box, the label of a dragged tab. Grows: all below, notice bands too. How: keep the WebView2 zoom, CSS `zoom: 1/f` on the row, f from `devicePixelRatio` in a `resize` handler (0 wrong frames in headless Edge; `window:frame` jumps). Keep the minimum window at 325 x f wide, else small windows break at 300 %. The shell should send the screen's scale. Measure in the real window or say that it was not. Facts: `docs/research/zoom-top-bar-code-facts-2027-01-02.md`; prototype patch: `.claude/handoff/attachments/20270102-zoom-proto/proto-a.patch`. Replaces part of ADR-0578 (decision 2 and its rejected alternative); see whether ADR-0601's frame loop can go.
2. **One shared scroll bar for the whole app but the terminal** (S90). Two kinds, each place says which:
   - *hides* (the default): drawn over the content, takes no room; comes on scrolling or when the pointer is within 30 px of its place, stays while the pointer is on it or drags it, goes 2 s after. Chat, file text, agent tree, library, right-click menus, drop-downs, usage popup, reasoning in the chat, wide code and tables, text fields.
   - *always in view*: takes its own room, covers nothing. Settings, dialogs, small boxes cut to a few lines.
   - Rule in the user's words: hide unless one cannot tell that there is more, and the settings.
   - The native bars of today keep a 10 px strip; the trees and the table own their scrollers (react-window, virtualizer), so draw an own bar over them (as T-147 (B) plans). `onScrollbar()` relies on the bar's width. A textarea cannot be wrapped: say what it gets. Replaces parts of ADR-0602, ADR-0053 (0.5 s), R61. The thumb's contrast (T-402 (1)) is still the user's: not asked again.
3. **「터미널」 under the agents in the agent tree's slot** (S103). All open terminals of this PC: icon, shell, folder, 「칸에 없음」 when no slot shows it; a count; the heading folds, the fold is remembered; no terminals, no heading. A press goes to its slot, or opens it again. Not an agent's row: no name, mail, state dot. Picture "가" of `docs/process/S103-terminal-slot/terminal-list-mocks.html`. The menu entry "Open terminals…" stays (Claude's choice). Phone: not talked about; leave its picker.
4. Review, QA with new pages or items, full CI, the user's answers, merge.
5. **Shared tooltip, T-391** (on master), its own branch and number: cases and mocks first, the user decides (delay, look, place, shortcut, keyboard), then build, agent tree's row first. Its research may run while 1 to 3 are built.

## Repo state (measured 20270103-000057, before this handoff's commit)
- wt3: `v0.5.0/feat/terminal-slot` at c95079217, clean; 75 behind origin/master (49523a301), about 60 ahead. It contains `v0.5.0/feat/zoom-buttons` (0b4f4cda3): merging this branch brings both.
- A dry merge conflicts in: docs (conventions, decisions/README, tracking, tracking-archive, handoff), `prompts/engram-help.md`, `src-tauri/gen/schemas/capabilities.json`, `src-tauri/src/{bus/mod,bus/window_verbs,commands/layout,daemon_client/events,daemon_client/test_support,layout/apply,layout/apply/{ports,settings_screen,show,windows},layout/manager,pc/run,pc/windows/placement}.rs`, `src-tauri/tests/layout_{apply,commands}.rs`, `src/App.tsx`, `src/commands/{tabCommands,terminalCommands}.ts`, `src/pages/LaunchBlockedPage.tsx` and tests.
- S102 on master writes the layout and opens windows in new ways: each must pass the function that notes closed terminals (ADR-0603, TRD 3.3).
- Left behind, deletion was refused to a worker: `I:/engram-qa/engram-qa-20270101-070020`, `target/tmp/*.log`. The user has the command.

## Verification state
- The terminal branch before the merge: every unit reviewed, QA round 2 PASS, full CI green at 141399f6f (run 53097006169); after it docs only.
- **Not run:** anything of steps 0 to 5; the real app window, a real phone, IME, clipboard, claude or codex on the split session (rows in `docs/unverified-tests.md`).
- Re-run: `npm test`, `npx tsc --noEmit`, `cargo test -p engram-dashboard`, `node scripts/affected-tests.mjs` (master changed where tests run: ADR-0605, read the qa binding again).

## Failed approaches (do not)
- Zooming only the content by CSS with WebView2 at 100 %: xterm blurs and misses the pointer, popups are misplaced, three libraries mix units.
- Taking the zoom for the bar from `window:frame`: it jumps for up to 78 frames.
- Comparing the set of terminals each client shows to decide what ends (design review of S103).
- `grep -r` over a scratch folder with shallow clones: hangs for minutes.

## Resume command
`git -C I:/Engram/apps/engram-dashboard-wt3 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt3 status -sb | head -3; git -C I:/Engram/apps/engram-dashboard-wt3 log --oneline -4; git -C I:/Engram/apps/engram-dashboard-wt3 rev-list --left-right --count origin/master...HEAD`

## Decisions
User decided (2027-01-02), not yet in ADRs or rules:
- 확대할 때 무엇이 커지나 · 상황: 지금은 탑바까지 창 전체가 커짐, 크롬은 탑바가 그대로, 에이전트 앱들은 창 전체를 키움, 시험 화면에서 새로 깨지는 곳 없음 · 선택지 탑바와 확대 상자만 고정하고 알림 띠까지 나머지는 모두 커짐 ★ / 창 전체 · 고른 것 「1번은 일단제안대로해.」 · 추천과 같음 · 근거: 「탑바 크기가 변경되는데 크롬은 안그럼.」
- (지적) 「탑바는 맞는데 알림띠는 같이 줄어드는거 아님?」 → 알림 띠를 고정하자던 제안을 거두고 내용과 함께 커지게 함
- 트리와 목록의 스크롤 막대가 사라지는 시간 · 상황: 지금 0.5초, 다른 앱은 0.5초에서 2.5초 · 선택지 1초 ★ / 2초 · 고른 것 「2번은 2초로 하고」 · 갈림 · 근거: 「0.5초면 순식간에 사라지는데」
- (묻지 않음) 숨는 막대가 자리를 차지하는지 · 상황: 트리와 라이브러리는 안 보일 때도 10픽셀을 비워 둠, 채팅은 내용 위에 덮음, VS Code와 GitHub Desktop과 맥은 덮음 · 선택지 덮음 ★ / 비워 둠 · 고른 것 「그냥 점거는 안하고 위로 덮어서 나왔다 사라지는게 이상적이어 보이는데?」 · 추천과 같음
- (묻지 않음) 스크롤 막대의 공용 기준 · 상황: 채팅용과 트리용이 따로 있어 동작이 다름 · 선택지 터미널만 빼고 전체 공용 ★ / 화면마다 · 고른 것 「터미널은 그냥 터미널 룰대로 하면 되고」 「무조건 덮는 형태만 있는건 아니고 항송 보이는 스크롤일때는 안덮고 어쨋든 공용 기준이 있으면 좋긴 하겠네.」 · 추천과 같음
- 어느 화면의 막대를 숨기나 · 상황: 메뉴, 설정, 팝업은 앱마다 갈림 · 선택지 읽고 훑는 곳은 숨기고 설정과 팝업과 잘리는 작은 상자는 항상 보임 ★ / 모두 숨김 · 고른 것 「기준은 가급적이면 스크롤이 없는게 맞는데 유저가 알딸딸하거나 옵션같이 명확하게 필요한부분은(예를들어 드랍다운에 스크롤이 있으면 지저분하잖아) 넣으면 될듯.」 · 추천과 같음 · 근거: 「유저가 그냥 봐서는 스크롤이 있는지없는지 판단이 안되니깐」
- 열린 터미널을 어디에 보여 주나 · 상황: 칸에 없는 터미널을 빈 칸의 메뉴에서만 찾을 수 있음, 트리 아래에 두는 사례는 없고 따로 목록을 두는 앱은 셋 · 선택지 에이전트 트리 아래 「터미널」 항목 ★ / 따로 여는 칸 / 탑바 개수 · 고른 것 「ㅇㅇ 그렇게해.」 · 추천과 같음 · 근거: 「에이전트 식으로 보여주는건 안되고 에이전트 트리에 아래 터미널만 보여주는 항목만 더 있거나」
- 다른 PC의 터미널도 보여 주나 · 상황: 지금 PC 사이에는 메일과 에이전트 목록만 오감, 터미널을 넘기면 저쪽 PC에서 명령을 실행할 수 있음 · 선택지 이 PC 것만 ★ / 다른 PC 것도 · 고른 것 「ㅇㅇ」 · 추천과 같음 · 근거(Claude): T-385를 만들 때 함께 정하면 됨
- 다음 세션의 묶음 · 상황: 세 가지는 정해졌고 툴팁은 시안부터 · 선택지 세 가지를 만들고 툴팁을 이어서 ★ / 세 가지만 · 고른 것 「일단 이거 하고 공용툴팁도 끼워서 하면 딱 적당하지?」 · 추천과 같음

Claude decided: the minimum width stays as today; the "Open terminals…" menu entry stays; code and tables in the chat count as "one sees that they are cut"; the tooltip gets its own branch.

Open: T-402 (1) thumb contrast · T-403 (10) which console host agents and terminals run on · S90's rest (README of S90): how a tab shows that one slot fills it, one refusal-to-text function, then a search for optimisations.

## Stop conditions
- The merge of master changes what the user saw or decided · a merge into master (ask) · a tag · the tooltip before the user has seen mocks.

## Reference paths
- Decision page `docs/process/S90-shell-refactor/zoom-scroll-terminals.html` (its blue boxes are proposals: the decisions above win: 2 s instead of 1 s, the menu's and dialogs' rule, terminals under the tree instead of the top bar) · `docs/process/S103-terminal-slot/{README,trd}.md`, `terminal-list-mocks.html`
- `docs/research/*-2027-01-02.md` (six) · ADR-0578, 0601 to 0604, 0053 · `docs/tracking.md` T-147, T-391 (master), T-400, T-402, T-403

# S102 is built, reviewed and tested; the user looks at the QA page, then it is merged into master

## What to know first
- **Nothing is left to build.** The user's order (their words are the last line of "Decisions / User"): this handoff first, then they look at the QA page, then the merge. Merge only on their yes.
- **Do not read the code or the documents again to get into the topic.** For the merge this file is enough. For a change asked for on the page: `docs/process/S102-light-windows/trd.md`, its head and the decision concerned (D17 the graph that docks, D18 the title row), then only the function to change. The last main session burnt a third of its context by printing whole files.
- The user's answers come as text pasted from the page (「테스트 결과: …」): `node ~/.claude/skills/engram-qa/scripts/result-list.mjs answer <file>`. Items to look at: 4 (how the graph docks) and 8 (height, icon and × of the title row); 1, 2, 3, 5, 6 and 7 are confirmed.
- **The user works over Remote Desktop.** A LogonUI process belongs to the physical console's session and does not mean that the desktop is locked; compare session ids (`.claude/skill-bindings/qa-verify.md`, about line 163). Main got this wrong once and told the user that the PC was locked.
- Speak plainly, answer the question asked, look up `docs/conventions/ui-rules.md` before offering a choice.
- The repository is public: made-up names, no accounts, no home paths.

## One-line status · next first action
- Status: branch pushed, all reviews passed, full CI passed, QA without a failure, merge dry run clean.
- **Next: ask whether the QA page is fine, then merge:** `node scripts/integrate.mjs merge v0.5.0/feat/light-windows --run 53013206312 --message docs/process/S102-light-windows/merge-message.txt`. If master moved outside the paths CI ignores, merge origin/master in, push, `node scripts/integrate.mjs start`, wait, then merge with the new run id. After the merge `merge-message.txt` may go.
- After it, not ordered yet: T-391, one shared tooltip for the app; its sizes stand in D16 (`tooltip` at most 320 wide, `card` 360).

## Repo state (measured 20270101-034132; the handoff commit follows)
- I:/Engram/apps/engram-dashboard-wt2, branch v0.5.0/feat/light-windows at b8b8dfdf8; against its origin 0 ahead, 0 behind; against origin/master (aaffc1f6e) 40 ahead, 0 behind. Tracked changes: 0. Untracked: 167 entries, old, of several sessions, and bindings/ (since October); leave them out of commits.
- QA page: I:/Engram/apps/engram-dashboard-qa/S102-light-windows/test-result.html (its own repository, committed).
- Two feedback commits of this session (skills engram-handoff and engram-explain) are local in I:/Engram, not pushed: that repository was behind its origin and held changes of other sessions.
- Numbers used last here: ADR-0599, T-401, R60, C82.

## Verification state
- Full CI 53013206312 passed on 936fac660; after it only documents changed. Re-run = `node scripts/integrate.mjs start`.
- QA of 2027-01-01 on 936fac660: nothing failed; coming to the front by the menu passed, mutations caught 2 of 2. QA of the docking graph on a0f6f8d02: all passed.
- Reviews: design (Claude and Codex, D17 Claude alone), units 1, 3 and 4 deep (both), unit 2 light, title row Claude alone (단독 family 리뷰 — cross-family 교차검증 없음, 사용자 설정); all PASS after fixes.
- **Not verified:** whether the graph's title flashes dimmed when it opens; tearing a tab off with a real mouse; moving and resizing by the edges; the taskbar; two monitors with different scaling; another program keeping the foreground; a real phone. Rows are in docs/unverified-tests.md.
- Known and left: T-394 (a stalled tree and "Go to location"), T-395 (wrong `mode` answers INTERNAL), T-401 (dimming after a reload; hovered + and tab × in an unfocused window), T-392 (the phone keeps its slots); a graph popped out by the slot menu is 720 x 500; its selection is gone after an app restart.

## Failed approaches (do not)
- A light graph window that cannot dock: built, then replaced on the user's word.
- Storing the graph's request before its window exists: the slot does not exist yet (D17 "Order for a new window").
- mutate.mjs in wt2 stops at old marker records under .claude/handoff: use a detached copy without the untracked files.
- CDP cannot tear a tab off a window or move a window.

## Resume command
- `git -C I:/Engram/apps/engram-dashboard-wt2 fetch -q; git -C I:/Engram/apps/engram-dashboard-wt2 status -sb | head -1; git -C I:/Engram/apps/engram-dashboard-wt2 log --oneline --first-parent HEAD..origin/master; cd I:/Engram/apps/engram-dashboard-wt2 && node scripts/integrate.mjs status 53013206312`

## Decisions
User:
- (묻지 않음) 그래프 창을 도킹되게 할지 · 상황: 2026-12-30에 고른 도킹 안 되는 작은 창으로 다 만들어 QA까지 통과한 뒤, 시안에 도킹이 안 된다고 적지 않았음 · 선택지 도킹되는 일반 창 ★ / 지금의 작은 창 · 고른 것 「탭이 끌어지고 도킹이 되면 될듯.」 · 추천과 같음 · 근거: 「참조그래프는 메인 기능이잖아」 · 조건: 「구지 탭 지저분하게 없어도 될것같아서.」
- (묻지 않음) 프리셋 창에 탭을 둘지 · 상황: 그래프를 도킹되게 바꾸면서 같이 나온 이야기 · 선택지 없음 · 고른 것 「에이전트에서 프리셋 팝업은 탭이 있는게 이상함.」 · 추천과 — · 근거: 「애초에 그냥 잠깐 보는거니깐」
- (묻지 않음) 창과 툴팁의 크기를 정하는 방법 · 상황: 창마다 크기를 따로 정하고 있었음 · 선택지 없음 · 고른 것 「기본은 잡혀있는게 좋겠다는 생각.」, 「툴팁 띄울때 해당 enum? 값 같은걸로 넣으면 통일되잖아.」 · 추천과 — · 근거: 「매번 크기를 선택하는게 번거로워 보여서」
- 크기 표(320 · 360 · 400 · 420x520 · 720x500 · 970x750)를 확정할지 · 상황: 실제 창이 아직 없어 그림으로만 봄, 숫자는 표 한 곳에 있어 바꾸기 쉬움 · 선택지 확정하고 나중에 고침 ★ / 실제 예시로 보고 정함 · 고른 것 「그냥 이대로 픽스하고 나중에 보고 이상하면 수정하던가」 · 추천과 같음 · 근거(Claude): 곧 진짜 창이 나옴
- (묻지 않음) 제목 줄 모양 · 상황: 기능은 다 됐고 회색 띠에 글자만 있던 모양 · 선택지 크롬 방식 ★ / 윈도우 11 방식 / VS Code 방식 · 고른 것 「어쨋든 공용룰로 하면 될것같아.」 · 추천과 같음 · 근거: 「뭔가 좀 이뻐야 되지 않을까?」 · 조건: 「기능은 그대로 가져가고」
- 제목 줄의 높이 · 상황: Claude가 탭 줄과 같은 40을 제안함 · 선택지 40 ★ / 더 얇게 · 고른 것 「뭔가 뚱뚱해서 맘에 안들었는데 어쨋든 공용룰로 처리하면 될듯.」 → 32 · 추천과 갈림
- 제목 줄의 색 띠를 없앨지 · 상황: Claude가 띠 없는 모양으로 코딩을 시작한 직후 · 선택지 띠 없음 ★ / 띠 있음 · 고른 것 「위에 바에 색칠? 되어있고 확실히 구분되는게 난 괜찮다고 생각되는데」 · 추천과 갈림
- (지적) 「야 기존에 만들어둔룰 있잖아. 지금 골라야되?」 → 시안 고르기를 거두고 UI 규칙 R30(크롬 모양 하나)대로 정함
- (지적) 「결국 테스트하는 목적이 없는거 아냐? 속빈강정?」, 「기대결과 실제결과? 뭔가 중복되는거 아냐?」 → 결과 페이지를 테스트한 이유 · 순서 · 결과 한 줄 · 봐 주실 것으로 바꿈
- (지적) 「다음세션도 그럴가능성이 크다는거잖아.」 → 설계 문서 맨 위에 읽을 것과 다시 읽지 말 것을 적음, 핸드오프 스킬 피드백으로 올림
- 작은 창에서 확대 단축키가 되게 할지 · 상황: 프리셋과 실행 막힘 창에서는 안 되고 뜰 때 부른 창의 비율을 따름 · 선택지 그대로 ★ / 되게 함 · 고른 것 「구지 건들필요는 없을듯.」 · 추천과 같음 · 근거(Claude): 그 창들에는 앱 단축키를 넣지 않음
- (묻지 않음) S101 결과 페이지 14번(손가락 화면의 이유 표시) · 상황: 이름과 이유가 함께 잘려 보임, 폰 화면은 아직 다듬기 전 · 선택지 없음 · 고른 것 「아 폰화면 다듬을때 하는거니깐 그냥 넘길게.」 · 추천과 —
- (묻지 않음) 핸드오프와 머지의 순서 · 상황: 제목 줄 작업이 리뷰 중 · 선택지 없음 · 고른 것 「핸드오프 한다음에 QA 확인하고 머지하면 될듯」 · 추천과 —

Claude (told to the user, not objected to):
- D10, D11, D14: an agent's request uses the graph touched last and changes nothing else that is open; × of a preset window waits for a change on its way, a second press closes at once; "Go to location" asks the calling window, main, then the others.
- D17: the graph keeps selection, search and filters when it is docked (the shell keeps them per slot, memory only); a tab dropped on the title joins only within the title (ADR-0303 d6).
- D18: the icon, the round × and the hover fill on the graph's title; with a second tab the usual 40 px row returns and the content moves by 8 px. ui-rules R60: a window of its own has a coloured band, what is drawn inside a window has none.
- The confirm dialogs stay 400 wide although the research proposed 480.

Open, none urgent, as before S102:
1. T-389 (1): claude's window title switched off = letters wait until the agent used an Engram tool once. Keep, or write at once.
2. Helper programs of the QA (csc.exe): drop window measuring that CDP cannot do ★, or keep one tool with source and hash; `qa-verify.md` still tells workers to build them. The user reworks the QA skill in skill-factory.
3. T-289, T-349, T-367 with T-374 (3) and (4): waiting by the user's word.

## Left on this PC
- As before: do not delete anything under I:/engram-qa or I:/demo, nor Claude's session records, until the user says so. E:/demo-trust (empty) was left to the user.
- mutate-* record folders of the QA runs in the user's Temp folder.

## Stop conditions
- The merge into master needs the user's yes, after they have looked at the QA page.
- An answer 「문제 있음」 on the page = fix on this branch, then review, QA of that part, a new full CI run.

## Reference paths
- docs/process/S102-light-windows/trd.md (head, D17, D18) · merge-message.txt there · docs/decisions/0591, 0594, 0599 · docs/conventions/ui-rules.md R60
